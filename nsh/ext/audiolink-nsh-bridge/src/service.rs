//! Background service hosting the real AudioLink engine for the NSH shell.
//!
//! The UI calls synchronous bridge functions which never block on audio or
//! network I/O: commands go through an unbounded channel to a dedicated thread
//! with its own Tokio runtime, and the UI polls a lock-protected snapshot built
//! from real engine accessors. WASAPI objects stay on the engine's own audio
//! threads (COM MTA is initialized there by `audiolink-audio`), so NSH's Win32
//! UI thread and the audio/COM threads never share a thread.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use audiolink_audio::{CaptureSource, CodecConfig, PlayoutSink};
use audiolink_discovery::{Advertiser, Browser};
use audiolink_engine::{DEFAULT_JITTER_MAX_MS, Engine, EngineConfig};
use audiolink_proto::discovery::DiscoveryBeacon;
use audiolink_types::{Caps, DEFAULT_QUIC_PORT, NodeId, StreamStats};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::watch;

use crate::meter::{AudioMeter, InstrumentedCapture, InstrumentedPlayout};
use crate::model::{
    CoreSnapshot, DiscoveredSnapshot, LoopbackSnapshot, MetricsSnapshot, PeerSnapshot,
    ShutdownResult,
};
use crate::rollog;
use crate::settings;

/// Shared device description written when a WASAPI endpoint is actually opened.
type SharedText = Arc<Mutex<String>>;

/// The engine's capture factory type, threaded through unchanged.
use audiolink_engine::CaptureFactory;

/// Commands sent from TSX to the service thread.
enum Command {
    /// Modify one connected peer channel's jitter policy (120 / 250 ms), sync it
    /// to the remote peer, and persist the returned revision/origin.
    SetPeerJitterPriority {
        /// Full fingerprint (hex) or short id of the connected peer.
        peer_id: String,
        /// Requested latency/stability priority.
        priority: settings::JitterPriority,
    },
    /// Connect to a peer address (`ip` or `ip:port`).
    Connect(String),
    /// Disconnect a peer identified by full/short fingerprint.
    Disconnect(String),
    /// Start the built-in real loopback peer.
    StartLoopback,
    /// Stop the built-in real loopback peer.
    StopLoopback,
    /// Stop loopback/discovery/engine and end the service thread.
    Shutdown(SyncSender<ShutdownResult>),
}

/// Internal completion events from spawned async tasks.
enum Internal {
    ConnectDone {
        generation: u64,
        addr: String,
        result: Result<NodeId, String>,
    },
    SendStarted {
        generation: u64,
        session: u64,
        peer: NodeId,
        result: Result<(), String>,
    },
    DisconnectDone {
        generation: u64,
        peer: NodeId,
        result: Result<bool, String>,
    },
    LoopbackStarted {
        generation: u64,
        result: Result<LoopbackRun, String>,
    },
    LoopbackStopped {
        generation: u64,
        result: Result<u64, String>,
    },
}

/// State owned by the service thread for one running loopback peer.
struct LoopbackRun {
    engine: Arc<Engine>,
    peer_on_main: NodeId,
    addr: SocketAddr,
    started: Instant,
}

/// Optional loopback self-test started from `AUDIOLINK_NSH_SELFTEST`.
struct SelfTest {
    duration: Duration,
    started: bool,
    stopping: bool,
    done: bool,
}

/// Writes one JSON snapshot line per refresh to `AUDIOLINK_NSH_EVIDENCE`.
struct EvidenceWriter {
    file: std::fs::File,
}

impl EvidenceWriter {
    fn open() -> Option<Self> {
        let path = std::env::var("AUDIOLINK_NSH_EVIDENCE").ok()?;
        let path = path.trim();
        if path.is_empty() {
            return None;
        }
        if let Some(parent) = std::path::Path::new(path).parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = std::fs::create_dir_all(parent);
        }
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .ok()?;
        Some(Self { file })
    }

    fn write(&mut self, snapshot: &CoreSnapshot) {
        if let Ok(line) = serde_json::to_string(snapshot) {
            let _ = writeln!(self.file, "{line}");
            let _ = self.file.flush();
        }
    }
}

/// Process-global bridge handle. A new handle is created if the previous
/// service thread exited after an explicit shutdown (for example the next app
/// opened in a headless test process, or a future re-open action).
#[derive(Clone)]
struct ServiceHandle {
    commands: UnboundedSender<Command>,
    requested_broadcast: watch::Sender<bool>,
    snapshot: Arc<Mutex<CoreSnapshot>>,
    alive: Arc<AtomicBool>,
}

static SERVICE: OnceLock<Mutex<Option<ServiceHandle>>> = OnceLock::new();

fn service_slot() -> &'static Mutex<Option<ServiceHandle>> {
    SERVICE.get_or_init(|| Mutex::new(None))
}

fn current_handle() -> Option<ServiceHandle> {
    let guard = match service_slot().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard
        .as_ref()
        .filter(|handle| handle.alive.load(Ordering::SeqCst))
        .cloned()
}

/// Starts the service thread if it is not running; keeps an alive service.
pub fn ensure_service() {
    crate::paths::capture_app_data_root();
    if current_handle().is_some() {
        return;
    }
    let mut guard = match service_slot().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if guard
        .as_ref()
        .is_some_and(|handle| handle.alive.load(Ordering::SeqCst))
    {
        return;
    }
    if let Ok(mut previous) = LAST_SHUTDOWN.lock() {
        *previous = None;
    }
    let (commands, command_rx) = unbounded_channel();
    let (requested_broadcast, role_rx) = watch::channel(true);
    let initial = CoreSnapshot {
        phase: "starting".into(),
        updated_unix_ms: unix_ms(),
        ..CoreSnapshot::default()
    };
    let snapshot = Arc::new(Mutex::new(initial));
    let thread_snapshot = Arc::clone(&snapshot);
    let alive = Arc::new(AtomicBool::new(true));
    let thread_alive = Arc::clone(&alive);
    let spawned = std::thread::Builder::new()
        .name("audiolink-nsh-service".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_multi_thread()
                .worker_threads(4)
                .thread_name("audiolink-nsh-rt")
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    store_snapshot(
                        &thread_snapshot,
                        CoreSnapshot {
                            phase: "error".into(),
                            error: format!("创建引擎运行时失败：{error}"),
                            updated_unix_ms: unix_ms(),
                            ..CoreSnapshot::default()
                        },
                    );
                    thread_alive.store(false, Ordering::SeqCst);
                    return;
                }
            };
            runtime.block_on(run_service(command_rx, role_rx, thread_snapshot));
            thread_alive.store(false, Ordering::SeqCst);
        });
    if let Err(error) = spawned {
        alive.store(false, Ordering::SeqCst);
        store_snapshot(
            &snapshot,
            CoreSnapshot {
                phase: "error".into(),
                error: format!("启动引擎线程失败：{error}"),
                updated_unix_ms: unix_ms(),
                ..CoreSnapshot::default()
            },
        );
    }
    *guard = Some(ServiceHandle {
        commands,
        requested_broadcast,
        snapshot,
        alive,
    });
}

/// Current snapshot (or an idle default before the service is started).
pub fn snapshot() -> CoreSnapshot {
    match current_handle().or_else(|| service_slot().lock().ok().and_then(|guard| guard.clone())) {
        Some(handle) => handle
            .snapshot
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_else(|poisoned| poisoned.into_inner().clone()),
        None => CoreSnapshot::default(),
    }
}

/// Sends a command to the service thread only when the service is already
/// alive. Unlike [`send`], this never starts a stopped service: a preference
/// changed before the service starts is picked up by `Service::new`.
fn send_if_alive(command: Command) {
    let Some(handle) = current_handle() else {
        return;
    };
    if let Err(error) = handle.commands.send(command)
        && let Ok(mut guard) = handle.snapshot.lock()
    {
        guard.error = format!("内核服务不可用：{error}");
    }
}

/// Asks the running service to change one peer channel's jitter policy.
/// Non-blocking; the service applies it live, syncs to the peer, and persists
/// the resulting revision/origin.
pub fn set_peer_jitter_priority(peer_id: String, priority: settings::JitterPriority) {
    send_if_alive(Command::SetPeerJitterPriority { peer_id, priority });
}

/// Sends a command to the service thread, starting it if needed.
fn send(command: Command) {
    ensure_service();
    if let Some(handle) = current_handle()
        && let Err(error) = handle.commands.send(command)
        && let Ok(mut guard) = handle.snapshot.lock()
    {
        guard.error = format!("内核服务不可用：{error}");
    }
}

/// Starts (or keeps) the engine service. Idempotent.
pub fn start() {
    ensure_service();
}

/// Selects the broadcast or receive role.
pub fn set_broadcast(on: bool) {
    ensure_service();
    if let Some(handle) = current_handle() {
        handle.requested_broadcast.send_replace(on);
    }
}

/// Connects to a LAN peer address.
pub fn connect(addr: String) {
    send(Command::Connect(addr));
}

/// Disconnects a connected peer by fingerprint.
pub fn disconnect(peer_id: String) {
    send(Command::Disconnect(peer_id));
}

/// Starts the built-in real WASAPI loopback test peer.
pub fn start_loopback() {
    send(Command::StartLoopback);
}

/// Stops the built-in loopback test peer.
pub fn stop_loopback() {
    send(Command::StopLoopback);
}

static LAST_SHUTDOWN: Mutex<Option<ShutdownResult>> = Mutex::new(None);

/// Stops loopback, discovery and the engine, waiting up to `grace_ms` for the
/// service thread to confirm audio threads have exited. Idempotent: repeated
/// calls return the first recorded result without sending another command.
pub fn shutdown(grace_ms: u32) -> ShutdownResult {
    if let Ok(guard) = LAST_SHUTDOWN.lock()
        && let Some(previous) = guard.clone()
    {
        return previous;
    }
    let Some(handle) = current_handle() else {
        let result = ShutdownResult {
            ran: false,
            elapsed_ms: 0,
            timed_out: false,
            phase: "stopped".into(),
            error: String::new(),
        };
        remember_shutdown(&result);
        rollog::info(
            "service",
            "shutdown requested before service start (nothing to stop)",
        );
        return result;
    };
    let (reply_tx, reply_rx) = sync_channel(1);
    let grace = Duration::from_millis(u64::from(grace_ms.max(1)));
    let result = if handle.commands.send(Command::Shutdown(reply_tx)).is_err() {
        // Service thread already exited (a previous shutdown finished).
        ShutdownResult {
            ran: false,
            elapsed_ms: 0,
            timed_out: false,
            phase: "stopped".into(),
            error: String::new(),
        }
    } else {
        match reply_rx.recv_timeout(grace) {
            Ok(result) => result,
            Err(_) => {
                rollog::error(
                    "service",
                    &format!("shutdown timed out after {} ms", grace.as_millis()),
                );
                ShutdownResult {
                    ran: true,
                    elapsed_ms: u64::try_from(grace.as_millis()).unwrap_or(u64::MAX),
                    timed_out: true,
                    phase: "stopping".into(),
                    error: format!("引擎收尾超过 {} ms", grace.as_millis()),
                }
            }
        }
    };
    remember_shutdown(&result);
    result
}

fn remember_shutdown(result: &ShutdownResult) {
    if let Ok(mut guard) = LAST_SHUTDOWN.lock() {
        *guard = Some(result.clone());
    }
}

pub(crate) fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

fn store_snapshot(slot: &Arc<Mutex<CoreSnapshot>>, snapshot: CoreSnapshot) {
    if let Ok(mut guard) = slot.lock() {
        *guard = snapshot;
    }
}

/// Resolves where persistent identity files live, without touching product directories.
fn resolve_data_dir() -> PathBuf {
    crate::paths::core_data_dir()
}

/// The low-latency switch was removed: NSH always runs the 10 ms Opus profile.
fn codec_config() -> CodecConfig {
    CodecConfig::m1_low_delay_tight()
}

/// Node display name from the machine name (override: `AUDIOLINK_NSH_NODE_NAME`).
fn resolve_node_name() -> String {
    if let Ok(value) = std::env::var("AUDIOLINK_NSH_NODE_NAME") {
        let value = value.trim();
        if !value.is_empty() {
            return value.to_string();
        }
    }
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "PC".to_string())
}

/// Requested QUIC listen port (`AUDIOLINK_NSH_LISTEN_PORT`, default 58290; `0` = ephemeral).
fn resolve_listen_port() -> u16 {
    std::env::var("AUDIOLINK_NSH_LISTEN_PORT")
        .ok()
        .and_then(|value| value.trim().parse::<u16>().ok())
        .unwrap_or(DEFAULT_QUIC_PORT)
}

/// Parses `ip` / `ip:port` for manual connection (default port = `DEFAULT_QUIC_PORT`).
pub fn parse_connect_addr(text: &str) -> Result<SocketAddr, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("地址不能为空".into());
    }
    if let Ok(addr) = trimmed.parse::<SocketAddr>() {
        return Ok(addr);
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return Ok(SocketAddr::new(ip, DEFAULT_QUIC_PORT));
    }
    Err(format!("地址无效：{trimmed}（应为 IP 或 IP:端口）"))
}

/// Human-readable codec summary from the real codec configuration.
pub fn format_codec_summary(codec: &CodecConfig) -> String {
    format!(
        "48 kHz · 2 ch · Opus {} kbps · {} ms",
        codec.bitrate_bps / 1000,
        codec.frame_ms
    )
}

/// Parses `AUDIOLINK_NSH_SELFTEST` (`loopback:<seconds>` or `<seconds>`).
pub fn parse_selftest_duration(raw: &str) -> Option<Duration> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let seconds_text = trimmed.strip_prefix("loopback:").unwrap_or(trimmed).trim();
    let seconds = seconds_text.parse::<u64>().ok()?;
    Some(Duration::from_secs(seconds.max(1)))
}

#[cfg(windows)]
fn capture_factory_windows(meter: Arc<AudioMeter>, label: SharedText) -> Option<CaptureFactory> {
    use audiolink_audio::wasapi::{DeviceSelector, LoopbackCapture};
    Some(Arc::new(move || {
        let capture = LoopbackCapture::open(&DeviceSelector::Default, 20)?;
        if let Ok(mut slot) = label.lock() {
            let info = capture.device_info();
            *slot = format!("{} · {}", info.name, info.format_text);
        }
        Ok(
            Box::new(InstrumentedCapture::new(capture, Arc::clone(&meter)))
                as Box<dyn CaptureSource>,
        )
    }))
}

#[cfg(not(windows))]
fn capture_factory_windows(_meter: Arc<AudioMeter>, _label: SharedText) -> Option<CaptureFactory> {
    None
}

#[cfg(windows)]
fn playout_factory_windows(
    meter: Arc<AudioMeter>,
    label: SharedText,
    attenuation: f32,
) -> Option<audiolink_engine::PlayoutFactory> {
    use audiolink_audio::wasapi::{DeviceSelector, RenderSink};
    Some(Arc::new(move || {
        let render = RenderSink::open(&DeviceSelector::Default, 20)?;
        if let Ok(mut slot) = label.lock() {
            let info = render.device_info();
            *slot = format!("{} · {}", info.name, info.format_text);
        }
        Ok(Box::new(InstrumentedPlayout::with_attenuation(
            render,
            Arc::clone(&meter),
            attenuation,
        )) as Box<dyn PlayoutSink>)
    }))
}

#[cfg(not(windows))]
fn playout_factory_windows(
    _meter: Arc<AudioMeter>,
    _label: SharedText,
    _attenuation: f32,
) -> Option<audiolink_engine::PlayoutFactory> {
    None
}

/// Separate thread/function so the async task state stays self-contained.
async fn start_loopback_task(
    main_engine: Arc<Engine>,
    main_id: NodeId,
    data_dir: PathBuf,
    meter: Arc<AudioMeter>,
    label: SharedText,
    node_name: String,
) -> Result<LoopbackRun, String> {
    #[cfg(not(windows))]
    {
        let _ = (main_engine, main_id, data_dir, meter, label, node_name);
        return Err("本机回环使用 WASAPI 采集/播放，仅在 Windows 上可用".into());
    }
    #[cfg(windows)]
    {
        let dir = data_dir.join("loopback-peer");
        std::fs::create_dir_all(&dir).map_err(|error| format!("创建回环身份目录失败：{error}"))?;
        let mut config = EngineConfig::new(format!("{node_name} · 回环"), dir);
        config.listen = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        config.codec = codec_config();
        config.jitter_max_ms = DEFAULT_JITTER_MAX_MS;
        // 2% attenuation on the loopback peer's sink avoids runaway acoustic
        // feedback while keeping the render path real WASAPI.
        config.playout = playout_factory_windows(meter, label, 0.02);
        let peer = Engine::start(config)
            .await
            .map_err(|error| format!("启动回环对端失败：{error}"))?;
        let _accept = peer.spawn_accept_loop();
        let addr = peer.local_addr();
        let peer_on_main = match main_engine.connect(addr).await {
            Ok(id) => id,
            Err(error) => {
                peer.shutdown().await;
                return Err(format!("回环对端连接失败：{error}"));
            }
        };
        if let Err(error) = main_engine.start_send(peer_on_main).await {
            let _ = main_engine.disconnect(peer_on_main).await;
            peer.shutdown().await;
            return Err(format!("回环开流失败：{error}"));
        }
        let _ = main_id;
        Ok(LoopbackRun {
            engine: peer,
            peer_on_main,
            addr,
            started: Instant::now(),
        })
    }
}

struct Service {
    snapshot: Arc<Mutex<CoreSnapshot>>,
    data_dir: PathBuf,
    node_name: String,
    requested_port: u16,
    /// Persisted per-peer jitter policies keyed by full peer id hex; refreshed
    /// from `settings.json` at startup; updated when local/remote changes land.
    peer_policies: HashMap<String, settings::PeerJitterPolicyRecord>,
    /// Peers whose persisted policy has already been restored in this session.
    seeded_peers: HashSet<NodeId>,
    codec_summary: String,
    /// Invalidates in-flight async results when the engine is restarted.
    engine_generation: u64,
    engine: Option<Arc<Engine>>,
    browser: Option<Browser>,
    advertiser: Option<Advertiser>,
    capture_meter: Arc<AudioMeter>,
    playout_meter: Arc<AudioMeter>,
    loopback_meter: Arc<AudioMeter>,
    capture_device: SharedText,
    playout_device: SharedText,
    loopback_device: SharedText,
    broadcasting: bool,
    sending: HashSet<NodeId>,
    // A reconnect can replace the session without the node ever disappearing
    // from peers(). Each new session needs its own OPEN_STREAM.
    send_attempts: HashMap<NodeId, u64>,
    connect_pending: HashSet<String>,
    disconnect_pending: HashSet<NodeId>,
    loopback: Option<LoopbackRun>,
    loopback_pending: bool,
    loopback_stopping: bool,
    loopback_phase: String,
    loopback_error: String,
    loopback_last_stop_ms: u64,
    last_error: String,
    notice: String,
    selftest: Option<SelfTest>,
    evidence: Option<EvidenceWriter>,
}

impl Service {
    fn new(snapshot: Arc<Mutex<CoreSnapshot>>) -> Self {
        let selftest = std::env::var("AUDIOLINK_NSH_SELFTEST")
            .ok()
            .and_then(|raw| parse_selftest_duration(&raw))
            .map(|duration| SelfTest {
                duration,
                started: false,
                stopping: false,
                done: false,
            });
        let data_dir = resolve_data_dir();
        let peer_policies: HashMap<_, _> = settings::read_peer_jitter_policies(&data_dir)
            .into_iter()
            .collect();
        Self {
            snapshot,
            data_dir,
            node_name: resolve_node_name(),
            requested_port: resolve_listen_port(),
            peer_policies,
            seeded_peers: HashSet::new(),
            codec_summary: format_codec_summary(&codec_config()),
            engine_generation: 0,
            engine: None,
            browser: None,
            advertiser: None,
            capture_meter: Arc::new(AudioMeter::default()),
            playout_meter: Arc::new(AudioMeter::default()),
            loopback_meter: Arc::new(AudioMeter::default()),
            capture_device: Arc::new(Mutex::new(String::new())),
            playout_device: Arc::new(Mutex::new(String::new())),
            loopback_device: Arc::new(Mutex::new(String::new())),
            broadcasting: true,
            sending: HashSet::new(),
            send_attempts: HashMap::new(),
            connect_pending: HashSet::new(),
            disconnect_pending: HashSet::new(),
            loopback: None,
            loopback_pending: false,
            loopback_stopping: false,
            loopback_phase: "off".into(),
            loopback_error: String::new(),
            loopback_last_stop_ms: 0,
            last_error: String::new(),
            notice: String::new(),
            selftest,
            evidence: EvidenceWriter::open(),
        }
    }

    async fn start_engine(&mut self) {
        let identity_dir = self.data_dir.join("identity");
        rollog::info(
            "service",
            &format!(
                "starting engine: node={:?} data_dir={} default_jitter_max_ms={} broadcasting={} codec={:?} requested_port={}",
                self.node_name,
                self.data_dir.display(),
                DEFAULT_JITTER_MAX_MS,
                self.broadcasting,
                self.codec_summary,
                self.requested_port
            ),
        );
        if let Err(error) = std::fs::create_dir_all(&identity_dir) {
            rollog::error("service", &format!("create identity dir failed: {error}"));
            self.phase_error(format!("创建身份目录失败：{error}"));
            return;
        }
        let ports: Vec<u16> = if self.requested_port == 0 {
            vec![0]
        } else {
            vec![self.requested_port, 0]
        };
        let mut last_error = String::new();
        for (index, port) in ports.iter().enumerate() {
            let mut config = EngineConfig::new(self.node_name.clone(), identity_dir.clone());
            config.listen = SocketAddr::from((Ipv4Addr::UNSPECIFIED, *port));
            config.codec = codec_config();
            // 新对端默认延迟优先 120 ms；每通道的设置由 peer policy 独立同步与持久化。
            config.jitter_max_ms = DEFAULT_JITTER_MAX_MS;
            if self.broadcasting {
                config.capture = capture_factory_windows(
                    Arc::clone(&self.capture_meter),
                    Arc::clone(&self.capture_device),
                );
            } else {
                config.playout = playout_factory_windows(
                    Arc::clone(&self.playout_meter),
                    Arc::clone(&self.playout_device),
                    1.0,
                );
            }
            match Engine::start(config).await {
                Ok(engine) => {
                    let actual_port = engine.local_addr().port();
                    if index > 0 && self.requested_port != 0 {
                        self.notice = format!(
                            "默认端口 {} 不可用，已改用临时端口 {}",
                            self.requested_port, actual_port
                        );
                        rollog::warn(
                            "service",
                            &format!(
                                "default port {} unavailable, fell back to ephemeral port {}",
                                self.requested_port, actual_port
                            ),
                        );
                    }
                    let info = engine.info();
                    rollog::info(
                        "service",
                        &format!(
                            "engine started: id={} addr={} platform={:?} codec={:?}",
                            info.id.short(),
                            engine.local_addr(),
                            info.platform.as_str(),
                            self.codec_summary
                        ),
                    );
                    if self.broadcasting && info.caps.contains(Caps::CAN_SEND) {
                        let _accept = engine.spawn_accept_loop();
                        let beacon = DiscoveryBeacon::new(
                            info.id.short(),
                            info.name.clone(),
                            info.platform,
                            info.caps,
                            actual_port,
                        );
                        match Advertiser::start(beacon) {
                            Ok(advertiser) => {
                                self.advertiser = Some(advertiser);
                                rollog::info(
                                    "discovery",
                                    &format!("advertiser started on port {actual_port}"),
                                );
                            }
                            Err(error) => {
                                rollog::warn("discovery", &format!("advertiser failed: {error}"));
                                append_notice(
                                    &mut self.notice,
                                    format!("局域网广播不可用：{error}"),
                                );
                            }
                        }
                    } else if !self.broadcasting {
                        engine.refuse_incoming();
                        match Browser::start(Some(info.id.short())) {
                            Ok(browser) => {
                                self.browser = Some(browser);
                                rollog::info("discovery", "browser started");
                            }
                            Err(error) => {
                                rollog::warn("discovery", &format!("browser failed: {error}"));
                                append_notice(
                                    &mut self.notice,
                                    format!("局域网发现不可用：{error}"),
                                );
                            }
                        }
                    }
                    self.engine = Some(engine);
                    return;
                }
                Err(error) => {
                    rollog::warn(
                        "service",
                        &format!("engine start on port {port} failed: {error}"),
                    );
                    last_error = error.to_string();
                }
            }
        }
        rollog::error("service", &format!("engine failed to start: {last_error}"));
        self.phase_error(format!("引擎启动失败：{last_error}"));
    }

    fn phase_error(&mut self, message: String) {
        self.last_error = message;
    }

    async fn select_role(&mut self, requested: &mut watch::Receiver<bool>) {
        let broadcasting = *requested.borrow_and_update();
        if self.broadcasting == broadcasting && self.engine.is_some() {
            return;
        }
        // Retire the endpoint too. A pending connect or the receiver's reconnect
        // supervisor can otherwise finish dialing after switching to broadcast.
        self.engine_generation += 1;
        self.broadcasting = broadcasting;
        store_snapshot(
            &self.snapshot,
            CoreSnapshot {
                phase: "restarting".into(),
                broadcasting,
                updated_unix_ms: unix_ms(),
                ..CoreSnapshot::default()
            },
        );
        shutdown_service(self).await;
        self.capture_meter.reset();
        self.playout_meter.reset();
        self.loopback_meter.reset();
        for device in [
            &self.capture_device,
            &self.playout_device,
            &self.loopback_device,
        ] {
            if let Ok(mut label) = device.lock() {
                label.clear();
            }
        }
        self.connect_pending.clear();
        self.disconnect_pending.clear();
        self.send_attempts.clear();
        self.seeded_peers.clear();
        self.loopback_pending = false;
        self.loopback_stopping = false;
        self.loopback_phase = "off".into();
        self.loopback_error.clear();
        self.last_error.clear();
        self.notice.clear();
        // Several clicks can arrive while the old endpoint is draining. Only
        // start the latest role and consume all intermediate requests at once.
        self.broadcasting = *requested.borrow_and_update();
        self.start_engine().await;
    }

    async fn handle_command(&mut self, command: Command, internal_tx: &UnboundedSender<Internal>) {
        match command {
            Command::SetPeerJitterPriority { peer_id, priority } => {
                self.set_peer_jitter_priority(peer_id, priority).await;
            }
            Command::Connect(text) => {
                if self.broadcasting {
                    return;
                }
                let addr = match parse_connect_addr(&text) {
                    Ok(addr) => addr,
                    Err(error) => {
                        rollog::warn("connect", &format!("invalid address {text:?}: {error}"));
                        self.last_error = error;
                        return;
                    }
                };
                rollog::info("connect", &format!("connecting to {addr}"));
                let key = addr.to_string();
                if self.connect_pending.contains(&key) {
                    return;
                }
                let Some(engine) = self.engine.clone() else {
                    self.last_error = "内核尚未运行，无法连接".into();
                    return;
                };
                self.last_error.clear();
                self.connect_pending.insert(key.clone());
                let tx = internal_tx.clone();
                let generation = self.engine_generation;
                tokio::spawn(async move {
                    let result = engine
                        .connect(addr)
                        .await
                        .map_err(|error| error.to_string());
                    let _ = tx.send(Internal::ConnectDone {
                        generation,
                        addr: key,
                        result,
                    });
                });
            }
            Command::Disconnect(peer_id) => {
                rollog::info("connect", &format!("disconnect requested: {peer_id}"));
                let Some(engine) = self.engine.clone() else {
                    self.last_error = "内核尚未运行，无法断开".into();
                    return;
                };
                let trimmed = peer_id.trim();
                let found = engine
                    .peers()
                    .into_iter()
                    .find(|peer| {
                        peer.id.to_hex() == trimmed.to_ascii_lowercase()
                            || peer.id.short() == trimmed.to_ascii_lowercase()
                    })
                    .map(|peer| peer.id);
                let Some(peer) = found else {
                    self.last_error = format!("未找到该设备会话：{trimmed}");
                    return;
                };
                if self.disconnect_pending.contains(&peer) {
                    return;
                }
                self.last_error.clear();
                self.disconnect_pending.insert(peer);
                let tx = internal_tx.clone();
                let generation = self.engine_generation;
                tokio::spawn(async move {
                    let result = engine
                        .disconnect(peer)
                        .await
                        .map_err(|error| error.to_string());
                    let _ = tx.send(Internal::DisconnectDone {
                        generation,
                        peer,
                        result,
                    });
                });
            }
            Command::StartLoopback => self.begin_loopback(internal_tx),
            Command::StopLoopback => self.stop_loopback(internal_tx),
            Command::Shutdown(_) => {}
        }
    }

    fn begin_loopback(&mut self, internal_tx: &UnboundedSender<Internal>) {
        if !self.broadcasting
            || self.loopback.is_some()
            || self.loopback_pending
            || self.loopback_stopping
        {
            return;
        }
        let Some(engine) = self.engine.clone() else {
            self.loopback_phase = "error".into();
            self.loopback_error = "内核尚未运行，无法启动本机回环".into();
            return;
        };
        self.loopback_error.clear();
        self.loopback_phase = "starting".into();
        self.loopback_pending = true;
        rollog::info("loopback", "starting local loopback peer");
        let tx = internal_tx.clone();
        let data_dir = self.data_dir.clone();
        let meter = Arc::clone(&self.loopback_meter);
        let label: SharedText = Arc::clone(&self.loopback_device);
        if let Ok(mut slot) = label.lock() {
            slot.clear();
        }
        let node_name = self.node_name.clone();
        let main_id = engine.info().id;
        let generation = self.engine_generation;
        tokio::spawn(async move {
            let result =
                start_loopback_task(engine, main_id, data_dir, meter, label, node_name).await;
            let _ = tx.send(Internal::LoopbackStarted { generation, result });
        });
    }

    fn stop_loopback(&mut self, internal_tx: &UnboundedSender<Internal>) {
        if self.loopback_stopping {
            return;
        }
        let Some(run) = self.loopback.take() else {
            return;
        };
        self.loopback_stopping = true;
        self.loopback_phase = "stopping".into();
        rollog::info("loopback", "stopping local loopback peer");
        self.sending.remove(&run.peer_on_main);
        let Some(engine) = self.engine.clone() else {
            self.loopback_stopping = false;
            self.loopback_phase = "error".into();
            self.loopback_error = "内核已停止，无法关闭回环对端".into();
            return;
        };
        let tx = internal_tx.clone();
        let generation = self.engine_generation;
        tokio::spawn(async move {
            let started = Instant::now();
            let _ = engine.stop_send(run.peer_on_main).await;
            let _ = engine.disconnect(run.peer_on_main).await;
            run.engine.shutdown().await;
            let stop_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
            let _ = tx.send(Internal::LoopbackStopped {
                generation,
                result: Ok(stop_ms),
            });
        });
    }

    fn handle_internal(&mut self, event: Internal) {
        let stale = match &event {
            Internal::ConnectDone { generation, .. }
            | Internal::SendStarted { generation, .. }
            | Internal::DisconnectDone { generation, .. }
            | Internal::LoopbackStarted { generation, .. }
            | Internal::LoopbackStopped { generation, .. } => *generation != self.engine_generation,
        };
        if stale {
            // A loopback task that finished after the main engine restarted
            // owns a standalone peer engine; shut it down instead of leaking
            // its audio threads.
            if let Internal::LoopbackStarted {
                result: Ok(run), ..
            } = event
            {
                tokio::spawn(async move {
                    run.engine.shutdown().await;
                });
            }
            return;
        }
        match event {
            Internal::ConnectDone { addr, result, .. } => {
                self.connect_pending.remove(&addr);
                match result {
                    Ok(id) => {
                        rollog::info("connect", &format!("connected {addr} peer={}", id.short()));
                        self.last_error.clear();
                    }
                    Err(error) => {
                        rollog::warn("connect", &format!("connect {addr} failed: {error}"));
                        self.last_error = format!("连接 {addr} 失败：{error}");
                    }
                }
            }
            Internal::SendStarted {
                peer,
                session,
                result,
                ..
            } => {
                if self.send_attempts.get(&peer) != Some(&session) {
                    return;
                }
                match result {
                    Ok(()) => {
                        rollog::info("stream", &format!("started sending to {}", peer.short()));
                        self.sending.insert(peer);
                    }
                    Err(error) => {
                        rollog::warn(
                            "stream",
                            &format!("start sending to {} failed: {error}", peer.short()),
                        );
                        self.last_error = format!("开始广播失败：{error}");
                    }
                }
            }
            Internal::DisconnectDone { peer, result, .. } => {
                self.disconnect_pending.remove(&peer);
                match result {
                    Ok(_) => {
                        rollog::info("connect", &format!("disconnected {}", peer.short()));
                        self.sending.remove(&peer);
                        self.send_attempts.remove(&peer);
                    }
                    Err(error) => {
                        rollog::warn("connect", &format!("disconnect failed: {error}"));
                        self.last_error = format!("断开失败：{error}");
                    }
                }
            }
            Internal::LoopbackStarted { result, .. } => {
                self.loopback_pending = false;
                match result {
                    Ok(run) => {
                        rollog::info("loopback", &format!("loopback running at {}", run.addr));
                        self.sending.insert(run.peer_on_main);
                        self.loopback = Some(run);
                        self.loopback_phase = "running".into();
                        self.loopback_error.clear();
                    }
                    Err(error) => {
                        rollog::error("loopback", &format!("loopback start failed: {error}"));
                        self.loopback_phase = "error".into();
                        self.loopback_error = error;
                    }
                }
            }
            Internal::LoopbackStopped { result, .. } => {
                self.loopback_stopping = false;
                match result {
                    Ok(stop_ms) => {
                        rollog::info("loopback", &format!("loopback stopped in {stop_ms} ms"));
                        self.loopback_phase = "off".into();
                        self.loopback_last_stop_ms = stop_ms;
                    }
                    Err(error) => {
                        rollog::error("loopback", &format!("loopback stop failed: {error}"));
                        self.loopback_phase = "error".into();
                        self.loopback_error = error;
                    }
                }
            }
        }
    }

    fn tick(&mut self, internal_tx: &UnboundedSender<Internal>) {
        self.tick_selftest(internal_tx);
        self.reconcile(internal_tx);
    }

    fn tick_selftest(&mut self, internal_tx: &UnboundedSender<Internal>) {
        let Some(selftest) = self.selftest.as_ref() else {
            return;
        };
        if selftest.done {
            return;
        }
        if !selftest.started {
            if self.engine.is_some() {
                if let Some(selftest) = self.selftest.as_mut() {
                    selftest.started = true;
                }
                self.begin_loopback(internal_tx);
            }
            return;
        }
        if selftest.stopping {
            if self.loopback.is_none() && !self.loopback_pending && !self.loopback_stopping {
                if let Some(selftest) = self.selftest.as_mut() {
                    selftest.done = true;
                }
            }
            return;
        }
        let duration = selftest.duration;
        let elapsed = self
            .loopback
            .as_ref()
            .map(|run| run.started.elapsed())
            .unwrap_or_default();
        let failed = self.loopback_phase == "error";
        if elapsed >= duration || failed {
            if let Some(selftest) = self.selftest.as_mut() {
                selftest.stopping = true;
            }
            if self.loopback.is_some() {
                self.stop_loopback(internal_tx);
            }
        }
    }

    fn reconcile(&mut self, internal_tx: &UnboundedSender<Internal>) {
        let Some(engine) = self.engine.clone() else {
            return;
        };
        let peers = engine.peers();
        let live: HashSet<NodeId> = peers.iter().map(|peer| peer.id).collect();
        self.sending.retain(|id| live.contains(id));
        self.send_attempts.retain(|id, _| live.contains(id));
        // Restore persisted per-peer jitter policies once per connection: the
        // engine only adopts a saved record when it is strictly newer by LWW,
        // then announces it to the remote peer. On reconnect the peer id
        // disappears from `live` briefly and is seeded again.
        self.seeded_peers.retain(|id| live.contains(id));
        for peer in &peers {
            if !self.seeded_peers.insert(peer.id) {
                continue;
            }
            if let Some(saved) = self.peer_policies.get(&peer.id.to_hex()).copied() {
                let engine = Arc::clone(&engine);
                let id = peer.id;
                tokio::spawn(async move {
                    if let Err(error) = engine.apply_peer_jitter_policy(id, saved.to_engine()).await
                    {
                        rollog::warn(
                            "settings",
                            &format!(
                                "apply saved jitter policy to {} failed: {error}",
                                id.short()
                            ),
                        );
                    }
                });
            }
        }
        if !self.broadcasting {
            return;
        }
        for peer in &peers {
            // The local loopback check opens its own outbound stream.
            if peer.initiated_locally
                || !peer.state.is_streaming()
                || self.disconnect_pending.contains(&peer.id)
            {
                continue;
            }
            let id = peer.id;
            let Some(session) = engine.session_generation(id) else {
                continue;
            };
            if self.send_attempts.get(&id) == Some(&session) {
                continue;
            }
            self.send_attempts.insert(id, session);
            self.sending.remove(&id);
            let engine = Arc::clone(&engine);
            let tx = internal_tx.clone();
            let generation = self.engine_generation;
            tokio::spawn(async move {
                let result = engine
                    .start_broadcast(session)
                    .await
                    .map_err(|error| error.to_string());
                let _ = tx.send(Internal::SendStarted {
                    generation,
                    session,
                    peer: id,
                    result,
                });
            });
        }
    }

    /// Applies one connected peer channel's jitter policy live (no engine
    /// restart): asks the engine to update the target peer, syncs the new
    /// revision to the remote side, and persists the returned record keyed by
    /// the peer's full certificate fingerprint. Failure is reported honestly.
    async fn set_peer_jitter_priority(
        &mut self,
        peer_id: String,
        priority: settings::JitterPriority,
    ) {
        let Some(engine) = self.engine.clone() else {
            self.last_error = "内核尚未运行，无法设置通道抖动策略".into();
            return;
        };
        let trimmed = peer_id.trim();
        let found = engine
            .peers()
            .into_iter()
            .find(|peer| {
                peer.id.to_hex() == trimmed.to_ascii_lowercase()
                    || peer.id.short() == trimmed.to_ascii_lowercase()
            })
            .map(|peer| peer.id);
        let Some(peer) = found else {
            self.last_error = format!("未找到已连接设备：{trimmed}");
            rollog::warn(
                "settings",
                &format!("set peer jitter priority failed: unknown peer {trimmed:?}"),
            );
            return;
        };
        match engine
            .set_peer_jitter_max_ms(peer, priority.jitter_max_ms())
            .await
        {
            Ok(policy) => {
                let key = peer.to_hex();
                let record = settings::PeerJitterPolicyRecord::from_engine(policy);
                match settings::set_peer_jitter_policy(&self.data_dir, &key, record) {
                    Ok(()) => {
                        self.peer_policies.insert(key, record);
                    }
                    Err(error) => {
                        rollog::error(
                            "settings",
                            &format!("persist peer jitter policy failed: {error}"),
                        );
                        self.last_error = format!("保存通道抖动策略失败：{error}");
                    }
                }
                self.last_error.clear();
                rollog::info(
                    "settings",
                    &format!(
                        "peer {} jitter priority set to {} ({} ms, rev {})",
                        peer.short(),
                        priority.as_str(),
                        policy.jitter_max_ms,
                        policy.rev
                    ),
                );
            }
            Err(error) => {
                self.last_error = format!("设置通道抖动策略失败：{error}");
                rollog::warn(
                    "settings",
                    &format!(
                        "set peer jitter priority failed for {}: {error}",
                        peer.short()
                    ),
                );
            }
        }
    }

    fn refresh_snapshot(&mut self) {
        let mut next = CoreSnapshot {
            phase: if self.engine.is_some() {
                "running"
            } else {
                "error"
            }
            .into(),
            node_name: self.node_name.clone(),
            codec_summary: self.codec_summary.clone(),
            capture_backend: if self.broadcasting && cfg!(windows) {
                "wasapi-loopback".into()
            } else {
                "none".into()
            },
            playout_backend: if !self.broadcasting && cfg!(windows) {
                "wasapi-render".into()
            } else {
                "none".into()
            },
            broadcasting: self.broadcasting,
            error: self.last_error.clone(),
            notice: self.notice.clone(),
            updated_unix_ms: unix_ms(),
            shutdown_ms: 0,
            shutdown_timed_out: false,
            ..CoreSnapshot::default()
        };
        next.capture_device = lock_text(&self.capture_device);
        next.playout_device = lock_text(&self.playout_device);
        next.capture = self.capture_meter.take_snapshot();
        next.playout = self.playout_meter.take_snapshot();
        let loopback_meter = self.loopback_meter.take_snapshot();

        if let Some(engine) = self.engine.clone() {
            let info = engine.info();
            next.node_name = info.name.clone();
            next.node_id_short = info.id.short();
            next.node_id_hex = info.id.to_hex();
            next.platform = info.platform.as_str().to_string();
            next.listen_addr = engine.local_addr().to_string();
            next.lan_addr = engine
                .lan_addrs()
                .first()
                .map(ToString::to_string)
                .unwrap_or_default();
            next.proto_version = format!("0x{:04X}", info.proto_version);

            let loopback_id = self.loopback.as_ref().map(|run| run.peer_on_main);
            let mut peers = Vec::new();
            let mut primary: Option<(u8, PeerSnapshot, StreamStats)> = None;
            for status in engine.peers() {
                let is_loopback = Some(status.id) == loopback_id;
                let streaming = status.state.is_streaming();
                let sending = self.sending.contains(&status.id);
                // Sender side: the peer's 1 Hz STREAM_STATS carries its playout
                // buffer/underrun/loss view; local telemetry carries RTT/bitrate.
                // Receiver side: local telemetry is the playout view.
                let remote_fresh = engine.fresh_peer_stats(status.id, PEER_FEEDBACK_TTL);
                let local = engine.telemetry(status.id).unwrap_or(status.stats);
                let stats = effective_stats(local, remote_fresh, sending);
                let negotiated_frame_ms =
                    u32::from(engine.negotiated_frame_ms(status.id).unwrap_or(0));
                let frame_ms = effective_frame_ms(
                    streaming,
                    negotiated_frame_ms,
                    u32::from(stats.codec.frame_ms),
                );
                let metrics_available =
                    peer_metrics_available(streaming, sending, remote_fresh.is_some());
                let buffer_frames = if metrics_available {
                    buffer_frames(stats.buffer_level_us, frame_ms).unwrap_or(0)
                } else {
                    0
                };
                let breakdown = engine.underrun_breakdown(status.id).unwrap_or_default();
                // Persist peer-channel policy changes that arrived via remote
                // sync (`SET_JITTER_POLICY`) or local changes; defaults (rev 0)
                // never overwrite an already saved record.
                let policy = settings::PeerJitterPolicyRecord {
                    jitter_max_ms: status.jitter_max_ms,
                    rev: status.jitter_policy_rev,
                    origin: status.jitter_policy_origin,
                };
                let policy_key = status.id.to_hex();
                if policy.rev > 0 && self.peer_policies.get(&policy_key) != Some(&policy) {
                    match settings::set_peer_jitter_policy(&self.data_dir, &policy_key, policy) {
                        Ok(()) => {
                            self.peer_policies.insert(policy_key, policy);
                        }
                        Err(error) => rollog::error(
                            "settings",
                            &format!("persist peer jitter policy failed: {error}"),
                        ),
                    }
                }
                let snapshot = PeerSnapshot {
                    id_short: status.id.short(),
                    id_hex: status.id.to_hex(),
                    name: status.name.clone(),
                    addr: status.addr.to_string(),
                    state: status.state.name().to_string(),
                    streaming,
                    sending,
                    is_loopback,
                    negotiated_frame_ms,
                    frame_ms,
                    metrics_available,
                    buffer_frames,
                    rtt_us: stats.rtt_us,
                    jitter_us: stats.jitter_us,
                    jitter_p95_us: stats.jitter_p95_us,
                    loss_pct_x100: u32::from(stats.loss_pct_x100),
                    bitrate_bps: stats.bitrate_bps,
                    buffer_level_us: stats.buffer_level_us,
                    underruns: stats.underruns,
                    plc_count: stats.plc_count,
                    late_drops: stats.late_drops,
                    e2e_latency_us: stats.e2e_latency_us,
                    depth_drops: engine.depth_drops(status.id).unwrap_or(0),
                    schedule_slips: breakdown.schedule_slips,
                    queue_rejects: breakdown.queue_rejects,
                    stream_id: stats.stream_id,
                    jitter_max_ms: status.jitter_max_ms,
                    jitter_priority: settings::JitterPriority::from_jitter_max_ms(
                        status.jitter_max_ms,
                    )
                    .as_str()
                    .to_string(),
                    jitter_policy_rev: status.jitter_policy_rev,
                    jitter_policy_origin: status
                        .jitter_policy_origin
                        .map(NodeId::to_hex)
                        .unwrap_or_default(),
                };
                if streaming {
                    let priority = match (sending, is_loopback) {
                        (true, false) => 4,
                        (true, true) => 3,
                        (false, false) => 2,
                        (false, true) => 1,
                    };
                    if primary.as_ref().is_none_or(|(best, _, _)| priority > *best) {
                        primary = Some((priority, snapshot.clone(), stats));
                    }
                }
                peers.push(snapshot);
            }
            peers.sort_by(|left, right| {
                let rank = |peer: &PeerSnapshot| {
                    if peer.is_loopback {
                        2
                    } else if peer.streaming {
                        0
                    } else {
                        1
                    }
                };
                rank(left)
                    .cmp(&rank(right))
                    .then_with(|| left.name.cmp(&right.name))
                    .then_with(|| left.id_short.cmp(&right.id_short))
            });

            next.broadcast_targets = peers
                .iter()
                .filter(|peer| peer.sending && peer.streaming && !peer.is_loopback)
                .count() as u32;
            next.streaming_peers = peers
                .iter()
                .filter(|peer| peer.streaming && !peer.is_loopback)
                .count() as u32;
            next.receiving = !self.broadcasting
                && peers.iter().any(|peer| {
                    peer.streaming && peer.negotiated_frame_ms > 0 && !peer.is_loopback
                });
            let loopback_streaming = peers
                .iter()
                .any(|peer| peer.is_loopback && peer.streaming && peer.sending);
            next.audio_flowing = next.broadcast_targets > 0 || loopback_streaming || next.receiving;
            next.capture_active = !self.sending.is_empty();

            if let Some((_, peer, stats)) = primary {
                next.metrics = MetricsSnapshot {
                    has_stream: true,
                    peer_id_short: peer.id_short.clone(),
                    peer_name: if peer.is_loopback {
                        String::new()
                    } else {
                        peer.name.clone()
                    },
                    rtt_us: stats.rtt_us,
                    jitter_us: stats.jitter_us,
                    jitter_p95_us: stats.jitter_p95_us,
                    loss_pct_x100: u32::from(stats.loss_pct_x100),
                    bitrate_bps: stats.bitrate_bps,
                    buffer_level_us: stats.buffer_level_us,
                    underruns: stats.underruns,
                    plc_count: stats.plc_count,
                    late_drops: stats.late_drops,
                    e2e_latency_us: stats.e2e_latency_us,
                    frame_ms: u32::from(stats.codec.frame_ms),
                    channels: u32::from(stats.codec.channels),
                    stream_id: stats.stream_id,
                };
            }
            next.peers = peers;
        }

        if let Some(browser) = &self.browser {
            match browser.hosts() {
                Ok(hosts) => {
                    next.discovered = hosts
                        .into_iter()
                        .map(|host| {
                            let connected = next.peers.iter().any(|peer| peer.addr == host.addr);
                            DiscoveredSnapshot {
                                id_short: host.id_short,
                                name: host.name,
                                addr: host.addr,
                                platform: host.platform,
                                compatible: host.compatible,
                                connected,
                            }
                        })
                        .collect();
                }
                Err(error) => append_notice(&mut next.notice, format!("发现服务读取失败：{error}")),
            }
        }

        let elapsed_ms = self
            .loopback
            .as_ref()
            .map(|run| u64::try_from(run.started.elapsed().as_millis()).unwrap_or(u64::MAX))
            .unwrap_or(0);
        next.loopback = LoopbackSnapshot {
            active: self.loopback.is_some(),
            phase: self.loopback_phase.clone(),
            elapsed_ms,
            peer_addr: self
                .loopback
                .as_ref()
                .map(|run| run.addr.to_string())
                .unwrap_or_default(),
            error: self.loopback_error.clone(),
            last_stop_ms: self.loopback_last_stop_ms,
            played_frames: loopback_meter.frames,
            playout_peak: loopback_meter.peak,
            playout_device: lock_text(&self.loopback_device),
        };

        if let Some(evidence) = self.evidence.as_mut() {
            evidence.write(&next);
        }
        store_snapshot(&self.snapshot, next);
    }
}

fn lock_text(slot: &SharedText) -> String {
    slot.lock().map(|guard| guard.clone()).unwrap_or_default()
}

/// Freshness window for the peer's 1 Hz `STREAM_STATS` report. Reports older
/// than this are treated as missing feedback, not as zero loss/buffer.
const PEER_FEEDBACK_TTL: Duration = Duration::from_secs(5);

fn effective_frame_ms(streaming: bool, negotiated_frame_ms: u32, codec_frame_ms: u32) -> u32 {
    if !streaming {
        return 0;
    }
    if negotiated_frame_ms > 0 {
        negotiated_frame_ms
    } else {
        codec_frame_ms
    }
}

fn peer_metrics_available(streaming: bool, sending: bool, remote_fresh: bool) -> bool {
    streaming && (!sending || remote_fresh)
}

/// Converts a playout buffer level in microseconds to whole frames for the
/// stream's effective frame length. `None` when the frame length is unknown.
fn buffer_frames(buffer_level_us: u32, frame_ms: u32) -> Option<u32> {
    if frame_ms == 0 {
        return None;
    }
    let frame_us = frame_ms.saturating_mul(1_000);
    Some(buffer_level_us.saturating_add(frame_us / 2) / frame_us)
}

/// Merges local telemetry with the peer's latest 1 Hz `STREAM_STATS`.
///
/// On the sending side the receiver's report is the one with playout buffer,
/// underruns, loss and e2e; local telemetry provides RTT/bitrate. On the
/// receiving side local telemetry is the playout view and the peer report only
/// fills missing RTT/bitrate. `remote` is `None` when the peer report is stale
/// or has never arrived, so missing feedback never turns into fake zeros.
fn effective_stats(local: StreamStats, remote: Option<StreamStats>, sending: bool) -> StreamStats {
    match (sending, remote) {
        (true, Some(remote)) => {
            let mut merged = remote;
            if local.rtt_us > 0 {
                merged.rtt_us = local.rtt_us;
            }
            if merged.bitrate_bps == 0 {
                merged.bitrate_bps = local.bitrate_bps;
            }
            if merged.stream_id == 0 {
                merged.stream_id = local.stream_id;
            }
            if merged.codec.frame_ms == 0 {
                merged.codec = local.codec;
            }
            merged
        }
        (false, Some(remote)) => {
            let mut merged = local;
            if merged.rtt_us == 0 {
                merged.rtt_us = remote.rtt_us;
            }
            if merged.bitrate_bps == 0 {
                merged.bitrate_bps = remote.bitrate_bps;
            }
            if merged.codec.frame_ms == 0 {
                merged.codec = remote.codec;
            }
            merged
        }
        (_, None) => local,
    }
}

fn append_notice(slot: &mut String, message: String) {
    if slot.is_empty() {
        *slot = message;
    } else {
        slot.push_str("；");
        slot.push_str(&message);
    }
}

/// Stops the loopback peer (if any), discovery, active sends and the main
/// engine, waiting for their threads to exit. Returns the elapsed milliseconds.
async fn shutdown_service(service: &mut Service) -> (u64, String) {
    let started = Instant::now();
    rollog::info(
        "service",
        &format!(
            "shutdown begin: engine={} loopback={} sending={} peers={}",
            service.engine.is_some(),
            service.loopback.is_some(),
            service.sending.len(),
            service
                .engine
                .as_ref()
                .map(|engine| engine.peers().len())
                .unwrap_or(0)
        ),
    );
    let error = String::new();
    let main_engine = service.engine.clone();
    if let Some(run) = service.loopback.take() {
        let loopback_started = Instant::now();
        if let Some(engine) = &main_engine {
            let _ = engine.stop_send(run.peer_on_main).await;
            let _ = engine.disconnect(run.peer_on_main).await;
        }
        run.engine.shutdown().await;
        let loopback_ms = u64::try_from(loopback_started.elapsed().as_millis()).unwrap_or(u64::MAX);
        rollog::info(
            "loopback",
            &format!("loopback shut down during exit in {loopback_ms} ms"),
        );
        service.loopback_phase = "off".into();
        service.loopback_last_stop_ms = loopback_ms;
    }
    // Drop discovery beacons/listeners before closing the endpoint so peers
    // stop seeing this node while shutdown is in progress.
    let advertiser = service.advertiser.take();
    let browser = service.browser.take();
    drop(advertiser);
    drop(browser);
    if let Some(engine) = service.engine.take() {
        for id in service.sending.drain() {
            if let Err(error) = engine.stop_send(id).await {
                rollog::warn(
                    "stream",
                    &format!("stop_send during shutdown failed: {error}"),
                );
            }
        }
        for peer in engine.peers() {
            if let Err(error) = engine.disconnect(peer.id).await {
                rollog::warn(
                    "connect",
                    &format!("disconnect during shutdown failed: {error}"),
                );
            }
        }
        let engine_started = Instant::now();
        engine.shutdown().await;
        rollog::info(
            "service",
            &format!(
                "engine shutdown completed in {} ms",
                engine_started.elapsed().as_millis()
            ),
        );
    }
    let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    rollog::info("service", &format!("shutdown complete in {elapsed_ms} ms"));
    (elapsed_ms, error)
}

async fn run_service(
    mut command_rx: UnboundedReceiver<Command>,
    mut role_rx: watch::Receiver<bool>,
    snapshot: Arc<Mutex<CoreSnapshot>>,
) {
    let (internal_tx, mut internal_rx) = unbounded_channel::<Internal>();
    let mut service = Service::new(Arc::clone(&snapshot));
    rollog::info(
        "service",
        &format!(
            "service thread starting: log_dir={} core_log={}",
            crate::paths::log_dir().display(),
            crate::paths::core_log_file().display()
        ),
    );
    service.broadcasting = *role_rx.borrow_and_update();
    service.start_engine().await;
    service.tick(&internal_tx);
    service.refresh_snapshot();

    let mut ticker = tokio::time::interval(Duration::from_millis(200));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            biased;
            // Apply role changes before handling a connect from the new tab.
            Ok(()) = role_rx.changed() => service.select_role(&mut role_rx).await,
            command = command_rx.recv() => {
                match command {
                    Some(Command::Shutdown(reply)) => {
                        let (elapsed_ms, error) = shutdown_service(&mut service).await;
                        if let Ok(mut guard) = snapshot.lock() {
                            guard.phase = "stopped".into();
                            guard.shutdown_ms = elapsed_ms;
                            guard.shutdown_timed_out = false;
                            guard.updated_unix_ms = unix_ms();
                        }
                        // Mark the handle dead before replying so a subsequent
                        // Core.start creates a fresh service.
                        if let Ok(guard) = service_slot().lock()
                            && let Some(handle) = guard.as_ref()
                        {
                            handle.alive.store(false, Ordering::SeqCst);
                        }
                        let _ = reply.send(ShutdownResult {
                            ran: true,
                            elapsed_ms,
                            timed_out: false,
                            phase: "stopped".into(),
                            error,
                        });
                        break;
                    }
                    Some(command) => service.handle_command(command, &internal_tx).await,
                    None => break,
                }
            }
            event = internal_rx.recv() => {
                if let Some(event) = event {
                    service.handle_internal(event);
                }
            }
            _ = ticker.tick() => {}
        }
        service.tick(&internal_tx);
        service.refresh_snapshot();
    }
}

#[cfg(test)]
mod tests {
    // Tests assert; panic on failure is normal test behaviour.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn connect_addr_defaults_to_quic_port() {
        assert_eq!(
            parse_connect_addr("192.168.3.21"),
            Ok("192.168.3.21:58290".parse().unwrap())
        );
        assert_eq!(
            parse_connect_addr(" 192.168.3.21:60000 "),
            Ok("192.168.3.21:60000".parse().unwrap())
        );
        assert!(parse_connect_addr("").is_err());
        assert!(parse_connect_addr("not-an-ip").is_err());
    }

    #[test]
    fn selftest_duration_accepts_plain_and_prefixed_seconds() {
        assert_eq!(parse_selftest_duration("15"), Some(Duration::from_secs(15)));
        assert_eq!(
            parse_selftest_duration("loopback:8"),
            Some(Duration::from_secs(8))
        );
        assert_eq!(
            parse_selftest_duration("loopback:0"),
            Some(Duration::from_secs(1))
        );
        assert_eq!(parse_selftest_duration(""), None);
        assert_eq!(parse_selftest_duration("fast"), None);
    }

    #[test]
    fn codec_summary_uses_real_config_values() {
        let always_low_delay = codec_config();
        assert_eq!(always_low_delay.frame_ms, 10);
        assert_eq!(
            format_codec_summary(&always_low_delay),
            "48 kHz · 2 ch · Opus 160 kbps · 10 ms"
        );
    }

    #[tokio::test]
    async fn broadcast_waits_for_inbound_sessions_and_opens_audio_on_each_connection() {
        use audiolink_audio::{NullPlayout, SyntheticCapture};

        let dir = std::env::temp_dir().join(format!("audiolink-nsh-role-{}", std::process::id()));
        let mut service = Service::new(Arc::new(Mutex::new(CoreSnapshot::default())));
        service.data_dir = dir.clone();
        service.requested_port = 0;
        let mut host = EngineConfig::new("host", dir.join("host"));
        host.listen = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        host.capture = Some(Arc::new(|| Ok(Box::new(SyntheticCapture::new(10, 440.0)?))));
        let engine = Engine::start(host).await.unwrap();
        let _accept = engine.spawn_accept_loop();
        service.engine = Some(engine.clone());
        let (tx, mut rx) = unbounded_channel();
        let mut listener = EngineConfig::new("listener", dir.join("listener"));
        listener.listen = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        listener.playout = Some(Arc::new(|| Ok(Box::new(NullPlayout::new(60)))));
        let receiver = Engine::start(listener).await.unwrap();

        assert!(service.broadcasting);
        service
            .handle_command(Command::Connect(receiver.local_addr().to_string()), &tx)
            .await;
        assert!(service.connect_pending.is_empty());

        for _ in 0..2 {
            let id = receiver.connect(engine.local_addr()).await.unwrap();
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    service.reconcile(&tx);
                    while let Ok(event) = rx.try_recv() {
                        service.handle_internal(event);
                    }
                    if !service.sending.is_empty() && receiver.negotiated_frame_ms(id).is_some() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap();
            receiver.disconnect(id).await.unwrap();
        }
        receiver.shutdown().await;
        let (role, mut requested) = watch::channel(false);
        service.select_role(&mut requested).await;
        assert!(service.browser.is_some() && service.advertiser.is_none());
        assert!(service.sending.is_empty());
        assert!(
            !service
                .engine
                .as_ref()
                .unwrap()
                .info()
                .caps
                .contains(Caps::CAN_SEND)
        );
        role.send_replace(true);
        service.select_role(&mut requested).await;
        assert!(service.browser.is_none());
        assert_eq!(service.advertiser.is_some(), cfg!(windows));
        shutdown_service(&mut service).await;
        let _ = std::fs::remove_dir_all(dir);
    }

    fn stats(
        stream_id: u32,
        rtt_us: u32,
        loss_pct_x100: u16,
        bitrate_bps: u32,
        frame_ms: u8,
        buffer_level_us: u32,
        underruns: u32,
    ) -> StreamStats {
        StreamStats {
            stream_id,
            rtt_us,
            loss_pct_x100,
            bitrate_bps,
            codec: audiolink_types::CodecStats {
                frame_ms,
                channels: 2,
                complexity: 10,
            },
            buffer_level_us,
            underruns,
            ..StreamStats::default()
        }
    }

    #[test]
    fn effective_stats_keeps_per_peer_sending_feedback_isolated() {
        let local_a = stats(1, 8_000, 0, 96_000, 20, 0, 0);
        let remote_a = stats(1, 30_000, 250, 128_000, 10, 90_000, 3);
        let local_b = stats(1, 15_000, 0, 80_000, 20, 0, 0);
        let remote_b = stats(1, 40_000, 0, 160_000, 20, 40_000, 1);

        let a = effective_stats(local_a, Some(remote_a), true);
        let b = effective_stats(local_b, Some(remote_b), true);
        assert_eq!(a.rtt_us, 8_000, "sending RTT comes from local telemetry");
        assert_eq!(a.loss_pct_x100, 250);
        assert_eq!(a.buffer_level_us, 90_000);
        assert_eq!(a.underruns, 3);
        assert_eq!(a.codec.frame_ms, 10);
        assert_eq!(b.rtt_us, 15_000);
        assert_eq!(b.loss_pct_x100, 0);
        assert_eq!(b.buffer_level_us, 40_000);
        assert_eq!(b.underruns, 1);
        assert_eq!(b.codec.frame_ms, 20);
        // Peer A's remote values never leak into B.
        assert_ne!(b.buffer_level_us, a.buffer_level_us);
        assert_ne!(b.underruns, a.underruns);
    }

    #[test]
    fn effective_stats_receiving_uses_local_playout_and_fills_missing_rtt() {
        let local = stats(1, 0, 300, 0, 10, 80_000, 2);
        let remote = stats(1, 42_000, 900, 144_000, 20, 999_000, 77);
        let merged = effective_stats(local, Some(remote), false);
        assert_eq!(
            merged.buffer_level_us, 80_000,
            "receiving keeps local buffer"
        );
        assert_eq!(merged.underruns, 2, "receiving keeps local underruns");
        assert_eq!(merged.loss_pct_x100, 300, "receiving keeps local loss");
        assert_eq!(merged.codec.frame_ms, 10, "receiving keeps local codec");
        assert_eq!(
            merged.rtt_us, 42_000,
            "missing local RTT falls back to peer"
        );
        assert_eq!(merged.bitrate_bps, 144_000);

        // A stale/missing peer report leaves local playout metrics untouched.
        let stale = effective_stats(local, None, false);
        assert_eq!(stale.buffer_level_us, 80_000);
        assert_eq!(stale.underruns, 2);
        assert_eq!(stale.rtt_us, 0);
    }

    #[test]
    fn missing_sending_feedback_does_not_show_fake_playout_zeros() {
        let local = stats(1, 12_000, 0, 120_000, 20, 0, 0);
        assert!(!peer_metrics_available(true, true, false));
        assert!(peer_metrics_available(true, true, true));
        assert!(peer_metrics_available(true, false, false));
        assert!(!peer_metrics_available(false, false, true));
        let fallback = effective_stats(local, None, true);
        assert_eq!(fallback.rtt_us, 12_000);
        assert_eq!(fallback.bitrate_bps, 120_000);
    }

    #[test]
    fn frame_length_and_buffer_frames_are_per_stream() {
        assert_eq!(effective_frame_ms(false, 10, 20), 0);
        assert_eq!(effective_frame_ms(true, 10, 20), 10);
        assert_eq!(effective_frame_ms(true, 0, 20), 20);
        assert_eq!(effective_frame_ms(true, 0, 0), 0);
        assert_eq!(buffer_frames(90_000, 10), Some(9));
        assert_eq!(buffer_frames(80_000, 20), Some(4));
        assert_eq!(buffer_frames(0, 20), Some(0));
        assert_eq!(buffer_frames(90_000, 0), None);
        // Unknown frame length stays unknown instead of guessing 20 ms.
        let frame = effective_frame_ms(true, 0, 0);
        assert_eq!(buffer_frames(90_000, frame), None);
    }

    #[test]
    fn terminated_snapshot_before_start_is_honest() {
        let snapshot = CoreSnapshot::default();
        assert_eq!(snapshot.phase, "");
        assert!(!snapshot.metrics.has_stream);
        assert!(!snapshot.audio_flowing);
        assert!(snapshot.peers.is_empty());
    }

    fn wait_until(timeout: Duration, check: impl Fn(&CoreSnapshot) -> bool) -> CoreSnapshot {
        let deadline = Instant::now() + timeout;
        loop {
            let snap = snapshot();
            if check(&snap) {
                return snap;
            }
            assert!(
                Instant::now() < deadline,
                "timed out; last snapshot: {snap:?}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Real WASAPI capture → Opus → QUIC → WASAPI render loopback (manual run).
    #[test]
    #[ignore = "requires a real Windows WASAPI endpoint"]
    fn loopback_real_wasapi() {
        ensure_service();
        wait_until(Duration::from_secs(15), |s| s.phase == "running");
        start_loopback();
        let running = wait_until(Duration::from_secs(10), |s| {
            s.loopback.phase == "running" || s.loopback.phase == "error"
        });
        assert_eq!(
            running.loopback.phase, "running",
            "{}",
            running.loopback.error
        );
        let with_stream = wait_until(Duration::from_secs(8), |s| s.metrics.has_stream);
        std::thread::sleep(Duration::from_secs(3));
        let live = snapshot();
        println!("{}", serde_json::to_string(&live).unwrap());
        assert!(with_stream.metrics.has_stream || live.metrics.has_stream);
        assert!(live.capture.frames > 0, "capture delivered no frames");
        assert!(
            live.loopback.played_frames > 0,
            "loopback playout wrote no frames"
        );
        stop_loopback();
        let stopped = wait_until(Duration::from_secs(10), |s| {
            s.loopback.phase == "off" || s.loopback.phase == "error"
        });
        assert_eq!(stopped.loopback.phase, "off", "{}", stopped.loopback.error);
        assert!(stopped.loopback.last_stop_ms > 0);
    }
}

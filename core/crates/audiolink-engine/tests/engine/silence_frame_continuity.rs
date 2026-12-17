//! 静音期保持音频帧节奏的端到端验证（docs/88）。
//!
//! 真实双 Engine + QUIC + Opus 链路：
//! 1. 采集源始终空闲（`Ok(None)`）时，10/20 ms 档接收端仍连续收到可播放帧，
//!    `plc_count` / `underruns` / `loss_pct_x100` 不因静音增加；
//! 2. 真实音调 → 静音切换后接收端持续收到静音帧，不中断、不触发 PLC；
//! 3. 静音期人为丢弃数据报：接收端通过序号缺口产生掩盖计数，并在 1 Hz 丢包率里可见
//!    —— 这正是「静音时也能区分发送端静音与网络丢包」的诊断目标。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use audiolink_audio::{
    AudioError, CaptureSource, CaptureStats, CapturedPacket, CodecConfig, DeviceFormat,
    NullPlayout, PlayoutSink, PlayoutStats, SampleFormat,
};
use audiolink_engine::{Engine, EngineConfig, SessionState};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;

fn unified_format() -> DeviceFormat {
    DeviceFormat::new(48_000, 2, SampleFormat::F32)
}

fn codec_for(frame_ms: u32) -> CodecConfig {
    if frame_ms == 10 {
        CodecConfig::m1_low_delay_tight()
    } else {
        CodecConfig::m1_default()
    }
}

/// 始终空闲的采集源：阻塞到 timeout 后返回 `Ok(None)`（WASAPI loopback 无渲染活动时的形状）。
struct AlwaysIdleCapture {
    frame_ms: u32,
    stats: CaptureStats,
}

impl AlwaysIdleCapture {
    fn new(frame_ms: u32) -> Self {
        Self {
            frame_ms,
            stats: CaptureStats::default(),
        }
    }
}

impl CaptureSource for AlwaysIdleCapture {
    fn device_format(&self) -> DeviceFormat {
        unified_format()
    }

    fn requested_buffer_ms(&self) -> u32 {
        self.frame_ms
    }

    fn effective_buffer_ms(&self) -> u32 {
        self.frame_ms
    }

    fn read(
        &mut self,
        dst: &mut Vec<f32>,
        timeout: Duration,
    ) -> Result<Option<CapturedPacket>, AudioError> {
        dst.clear();
        std::thread::sleep(timeout);
        self.stats.read_timeouts += 1;
        Ok(None)
    }

    fn stats(&self) -> CaptureStats {
        self.stats
    }

    fn stop(&mut self) {}

    fn backend_name(&self) -> &'static str {
        "idle-capture"
    }
}

/// 真实音调先按帧周期到达若干帧，随后进入空闲（`Ok(None)`）。
struct ToneThenIdleCapture {
    format: DeviceFormat,
    frame_ms: u32,
    frame_samples_per_channel: usize,
    stats: CaptureStats,
    remaining_real: u32,
    next_due: Option<Instant>,
    phase: f64,
}

impl ToneThenIdleCapture {
    fn new(frame_ms: u32, real_frames: u32) -> Self {
        Self {
            format: unified_format(),
            frame_ms,
            frame_samples_per_channel: (frame_ms * 48) as usize,
            stats: CaptureStats::default(),
            remaining_real: real_frames,
            next_due: None,
            phase: 0.0,
        }
    }
}

impl CaptureSource for ToneThenIdleCapture {
    fn device_format(&self) -> DeviceFormat {
        self.format
    }

    fn requested_buffer_ms(&self) -> u32 {
        self.frame_ms
    }

    fn effective_buffer_ms(&self) -> u32 {
        self.frame_ms
    }

    fn read(
        &mut self,
        dst: &mut Vec<f32>,
        timeout: Duration,
    ) -> Result<Option<CapturedPacket>, AudioError> {
        dst.clear();
        if self.remaining_real == 0 {
            std::thread::sleep(timeout);
            self.stats.read_timeouts += 1;
            return Ok(None);
        }
        let now = Instant::now();
        let target = self.next_due.unwrap_or(now);
        if now < target {
            let wait = target - now;
            if wait > timeout {
                std::thread::sleep(timeout);
                self.stats.read_timeouts += 1;
                return Ok(None);
            }
            std::thread::sleep(wait);
        }
        let sent_at = Instant::now();
        let step = 440.0 / 48_000.0;
        for _ in 0..self.frame_samples_per_channel {
            let value = (self.phase * std::f64::consts::TAU).sin() as f32 * 0.25;
            self.phase = (self.phase + step) % 1.0;
            dst.push(value);
            dst.push(value);
        }
        self.stats.packets += 1;
        self.stats.frames += self.frame_samples_per_channel as u64;
        self.remaining_real = self.remaining_real.saturating_sub(1);
        self.next_due = if self.remaining_real == 0 {
            None
        } else {
            Some(sent_at + Duration::from_millis(u64::from(self.frame_ms)))
        };
        Ok(Some(CapturedPacket {
            frames: self.frame_samples_per_channel,
            device_timestamp_100ns: None,
            read_at: sent_at,
            silent: false,
            discontinuity: false,
        }))
    }

    fn stats(&self) -> CaptureStats {
        self.stats
    }

    fn stop(&mut self) {}

    fn backend_name(&self) -> &'static str {
        "tone-then-idle"
    }
}

#[derive(Debug, Clone, Copy)]
struct WriteRecord {
    at: Instant,
    samples: usize,
    peak: f32,
}

struct RecordingSink {
    inner: NullPlayout,
    writes: mpsc::UnboundedSender<WriteRecord>,
}

impl PlayoutSink for RecordingSink {
    fn device_format(&self) -> DeviceFormat {
        self.inner.device_format()
    }

    fn requested_buffer_ms(&self) -> u32 {
        self.inner.requested_buffer_ms()
    }

    fn effective_buffer_ms(&self) -> u32 {
        self.inner.effective_buffer_ms()
    }

    fn buffered_frames(&mut self) -> u32 {
        self.inner.buffered_frames()
    }

    fn write(&mut self, samples: &[f32]) -> Result<(), AudioError> {
        self.inner.write(samples)?;
        let peak = samples
            .iter()
            .fold(0.0f32, |acc, value| acc.max(value.abs()));
        let _ = self.writes.send(WriteRecord {
            at: Instant::now(),
            samples: samples.len(),
            peak,
        });
        Ok(())
    }

    fn stats(&self) -> PlayoutStats {
        self.inner.stats()
    }

    fn stop(&mut self) {
        self.inner.stop();
    }

    fn backend_name(&self) -> &'static str {
        "recording-null"
    }
}

struct TestRig {
    sender: Arc<Engine>,
    receiver: Arc<Engine>,
    accept: tokio::task::JoinHandle<()>,
    receiver_id: audiolink_types::NodeId,
    sender_id: audiolink_types::NodeId,
    writes_rx: mpsc::UnboundedReceiver<WriteRecord>,
    sender_events: tokio::sync::broadcast::Receiver<audiolink_engine::EngineEvent>,
    receiver_events: tokio::sync::broadcast::Receiver<audiolink_engine::EngineEvent>,
}

async fn start_idle_rig(
    frame_ms: u32,
    capture: impl Fn() -> Box<dyn CaptureSource> + Send + Sync + 'static,
    connect_addr: Option<SocketAddr>,
) -> TestRig {
    let dir = tempfile::TempDir::new().expect("临时目录");
    let codec = codec_for(frame_ms);
    let mut send_config = EngineConfig::new("sender", dir.path().join("sender"));
    send_config.listen = "127.0.0.1:0".parse().unwrap();
    send_config = send_config.with_codec(codec);
    send_config.capture = Some(Arc::new(move || Ok(capture())));

    let (writes_tx, writes_rx) = mpsc::unbounded_channel();
    let mut recv_config = EngineConfig::new("receiver", dir.path().join("receiver"));
    recv_config.listen = "127.0.0.1:0".parse().unwrap();
    recv_config = recv_config.with_codec(codec);
    recv_config.playout = Some(Arc::new(move || {
        Ok(Box::new(RecordingSink {
            inner: NullPlayout::new(60),
            writes: writes_tx.clone(),
        }) as Box<dyn PlayoutSink>)
    }));

    let sender = Engine::start(send_config).await.expect("发送引擎");
    let receiver = Engine::start(recv_config).await.expect("接收引擎");
    let accept = receiver.spawn_accept_loop();
    let receiver_id = receiver.info().id;
    let sender_id = sender.info().id;
    let sender_events = sender.subscribe();
    let receiver_events = receiver.subscribe();

    let target = connect_addr.unwrap_or_else(|| receiver.local_addr());
    tokio::time::timeout(Duration::from_secs(10), async {
        sender.connect(target).await.expect("连接应当成功");
        while !sender
            .peers()
            .iter()
            .any(|peer| peer.id == receiver_id && peer.state == SessionState::Streaming)
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        sender.start_send(receiver_id).await.expect("开流");
    })
    .await
    .expect("10 s 内应连接并开流");

    TestRig {
        sender,
        receiver,
        accept,
        receiver_id,
        sender_id,
        writes_rx,
        sender_events,
        receiver_events,
    }
}

fn take_error_events(
    sender_events: &mut tokio::sync::broadcast::Receiver<audiolink_engine::EngineEvent>,
    receiver_events: &mut tokio::sync::broadcast::Receiver<audiolink_engine::EngineEvent>,
) -> Vec<String> {
    let mut errors = Vec::new();
    while let Ok(event) = sender_events.try_recv() {
        if let audiolink_engine::EngineEvent::Error { code, context } = event {
            errors.push(format!("sender #{code}: {context}"));
        }
    }
    while let Ok(event) = receiver_events.try_recv() {
        if let audiolink_engine::EngineEvent::Error { code, context } = event {
            errors.push(format!("receiver #{code}: {context}"));
        }
    }
    errors
}

async fn shutdown(mut rig: TestRig) {
    let errors = take_error_events(&mut rig.sender_events, &mut rig.receiver_events);
    assert!(errors.is_empty(), "链路报错：{errors:?}");
    rig.sender.shutdown().await;
    rig.receiver.shutdown().await;
    rig.accept.abort();
}

async fn request_writes(
    rx: &mut mpsc::UnboundedReceiver<WriteRecord>,
    count: usize,
    timeout: Duration,
) -> Vec<WriteRecord> {
    tokio::time::timeout(timeout, async {
        let mut writes = Vec::with_capacity(count);
        while writes.len() < count {
            writes.push(rx.recv().await.expect("播放回调仍在"));
        }
        writes
    })
    .await
    .unwrap_or_else(|_| panic!("等待 {count} 次播放写入超时"))
}

async fn idle_stream_case(frame_ms: u32) {
    let expected_samples = (frame_ms * 48 * 2) as usize;
    let mut rig = start_idle_rig(
        frame_ms,
        move || Box::new(AlwaysIdleCapture::new(frame_ms)) as Box<dyn CaptureSource>,
        None,
    )
    .await;
    let writes = request_writes(&mut rig.writes_rx, 30, Duration::from_secs(8)).await;
    assert_eq!(writes.len(), 30);
    for (index, write) in writes.iter().enumerate() {
        assert_eq!(
            write.samples, expected_samples,
            "{frame_ms} ms 静音帧样本长度不对（第 {index} 次写入）"
        );
        assert!(
            write.peak < 0.05,
            "{frame_ms} ms 静音帧解码峰值过高：{}（第 {index} 次）",
            write.peak
        );
        if index > 0 {
            let gap = write.at.saturating_duration_since(writes[index - 1].at);
            assert!(
                gap <= Duration::from_millis(u64::from(frame_ms) * 10),
                "{frame_ms} ms 静音播放出现异常长间隔 {gap:?}"
            );
        }
    }

    let recv_stats = rig
        .receiver
        .telemetry(rig.sender_id)
        .expect("接收端遥测仍在");
    let send_stats = rig
        .sender
        .telemetry(rig.receiver_id)
        .expect("发送端遥测仍在");
    assert_eq!(
        u32::from(recv_stats.codec.frame_ms),
        frame_ms,
        "接收侧遥测帧长不对"
    );
    assert_eq!(u32::from(send_stats.codec.frame_ms), frame_ms);
    assert_eq!(
        recv_stats.plc_count, 0,
        "{frame_ms} ms 纯静音流不应触发 PLC"
    );
    assert_eq!(
        recv_stats.underruns, 0,
        "{frame_ms} ms 纯静音流播放不应欠载"
    );
    assert_eq!(recv_stats.late_drops, 0);
    assert_eq!(recv_stats.loss_pct_x100, 0, "静音帧连续到达时丢包率应为 0");
    shutdown(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn idle_capture_keeps_frames_flowing_at_10ms_and_20ms() {
    idle_stream_case(10).await;
    idle_stream_case(20).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tone_to_silence_transition_stays_continuous_without_plc() {
    for frame_ms in [10_u32, 20_u32] {
        let expected_samples = (frame_ms * 48 * 2) as usize;
        let real_frames = 12_u32;
        let mut rig = start_idle_rig(
            frame_ms,
            move || {
                Box::new(ToneThenIdleCapture::new(frame_ms, real_frames)) as Box<dyn CaptureSource>
            },
            None,
        )
        .await;
        let mut writes = Vec::new();
        let mut real = 0usize;
        let mut quiet = 0usize;
        let deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < deadline && (real < real_frames as usize || quiet < 20) {
            let record = tokio::time::timeout(Duration::from_millis(500), rig.writes_rx.recv())
                .await
                .unwrap_or_else(|_| {
                    panic!("{frame_ms} ms 音调→静音后播放流中断（real={real} quiet={quiet}）")
                })
                .expect("播放回调仍在");
            assert_eq!(record.samples, expected_samples);
            if record.peak > 0.05 {
                real += 1;
            } else {
                quiet += 1;
            }
            writes.push(record);
        }
        assert!(
            real >= real_frames as usize,
            "{frame_ms} ms 真实音调帧不足：{real}"
        );
        assert!(
            quiet >= 20,
            "{frame_ms} ms 静音补帧未持续到达接收端：quiet={quiet}"
        );
        // 静音阶段的连续写入间隔不应出现断层（允许宽裕的调度抖动）。
        let max_gap = writes
            .windows(2)
            .map(|pair| pair[1].at.saturating_duration_since(pair[0].at))
            .max()
            .unwrap_or_default();
        assert!(
            max_gap <= Duration::from_millis(u64::from(frame_ms) * 12),
            "{frame_ms} ms 切换后出现 {max_gap:?} 的播放间隔"
        );
        let recv_stats = rig
            .receiver
            .telemetry(rig.sender_id)
            .expect("接收端遥测仍在");
        assert_eq!(
            recv_stats.plc_count, 0,
            "{frame_ms} ms 真实→静音切换不应触发 PLC"
        );
        assert_eq!(
            recv_stats.underruns, 0,
            "{frame_ms} ms 真实→静音切换不应欠载"
        );
        assert_eq!(recv_stats.late_drops, 0);
        assert_eq!(recv_stats.loss_pct_x100, 0);
        shutdown(rig).await;
    }
}

/// 可分别丢弃两个方向 UDP 数据报的中继：用来在静音流上人为制造序号缺口，
/// 并暂时挡掉接收端发往发送端的 NACK，确保缺口无法靠重传补回、从而可被观测。
struct DropRelay {
    addr: SocketAddr,
    drop_forward: Arc<AtomicBool>,
    drop_reverse: Arc<AtomicBool>,
    dropped_forward: Arc<AtomicU64>,
    dropped_reverse: Arc<AtomicU64>,
    task: tokio::task::JoinHandle<()>,
}

impl DropRelay {
    async fn start(upstream: SocketAddr) -> Self {
        let socket = UdpSocket::bind("127.0.0.1:0").await.expect("中继绑定");
        let addr = socket.local_addr().expect("中继地址");
        let socket = Arc::new(socket);
        let drop_forward = Arc::new(AtomicBool::new(false));
        let drop_reverse = Arc::new(AtomicBool::new(false));
        let dropped_forward = Arc::new(AtomicU64::new(0));
        let dropped_reverse = Arc::new(AtomicU64::new(0));
        let (df, dr, cf, cr) = (
            Arc::clone(&drop_forward),
            Arc::clone(&drop_reverse),
            Arc::clone(&dropped_forward),
            Arc::clone(&dropped_reverse),
        );
        let task = tokio::spawn(async move {
            let mut buf = vec![0u8; 4096];
            let mut client: Option<SocketAddr> = None;
            while let Ok((len, from)) = socket.recv_from(&mut buf).await {
                let client_to_server = from != upstream;
                let to = if client_to_server {
                    client = Some(from);
                    upstream
                } else {
                    match client {
                        Some(client) => client,
                        None => continue,
                    }
                };
                if client_to_server {
                    if df.load(Ordering::Relaxed) {
                        cf.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                } else if dr.load(Ordering::Relaxed) {
                    cr.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                let _ = socket.send_to(&buf[..len], to).await;
            }
        });
        Self {
            addr,
            drop_forward,
            drop_reverse,
            dropped_forward,
            dropped_reverse,
            task,
        }
    }

    fn set_drop_forward(&self, on: bool) {
        self.drop_forward.store(on, Ordering::Relaxed);
    }

    fn set_drop_reverse(&self, on: bool) {
        self.drop_reverse.store(on, Ordering::Relaxed);
    }

    fn dropped_forward(&self) -> u64 {
        self.dropped_forward.load(Ordering::Relaxed)
    }

    fn dropped_reverse(&self) -> u64 {
        self.dropped_reverse.load(Ordering::Relaxed)
    }
}

impl Drop for DropRelay {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dropped_silence_frames_are_observable_as_loss_and_plc() {
    let frame_ms = 20_u32;
    // 先建接收端拿到地址，再开中继，再以中继地址启动发送端。
    let receiver_dir = tempfile::TempDir::new().expect("接收端目录");
    let (writes_tx, mut writes_rx) = mpsc::unbounded_channel();
    let mut recv_config = EngineConfig::new("receiver", receiver_dir.path().join("receiver"));
    recv_config.listen = "127.0.0.1:0".parse().unwrap();
    recv_config = recv_config.with_codec(codec_for(frame_ms));
    recv_config.playout = Some(Arc::new(move || {
        Ok(Box::new(RecordingSink {
            inner: NullPlayout::new(60),
            writes: writes_tx.clone(),
        }) as Box<dyn PlayoutSink>)
    }));
    let receiver = Engine::start(recv_config).await.expect("接收引擎");
    let accept = receiver.spawn_accept_loop();
    let relay = DropRelay::start(receiver.local_addr()).await;

    let sender_dir = tempfile::TempDir::new().expect("发送端目录");
    let mut send_config = EngineConfig::new("sender", sender_dir.path().join("sender"));
    send_config.listen = "127.0.0.1:0".parse().unwrap();
    send_config = send_config.with_codec(codec_for(frame_ms));
    send_config.capture = Some(Arc::new(move || {
        Ok(Box::new(AlwaysIdleCapture::new(frame_ms)) as Box<dyn CaptureSource>)
    }));
    let sender = Engine::start(send_config).await.expect("发送引擎");
    let receiver_id = receiver.info().id;
    let sender_id = sender.info().id;
    let mut receiver_events = receiver.subscribe();

    tokio::time::timeout(Duration::from_secs(10), async {
        sender.connect(relay.addr).await.expect("经中继连接");
        while !sender
            .peers()
            .iter()
            .any(|peer| peer.id == receiver_id && peer.state == SessionState::Streaming)
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        sender.start_send(receiver_id).await.expect("开流");
    })
    .await
    .expect("10 s 内应经中继建立流");

    // 先确认静音流正常在播放、无丢包/掩盖基线。
    let _ = request_writes(&mut writes_rx, 6, Duration::from_secs(8)).await;
    let baseline = receiver.telemetry(sender_id).expect("接收端遥测仍在");
    assert_eq!(baseline.plc_count, 0, "丢包注入前不应已有掩盖");

    // 两个方向同时静默 150 ms：发送端的静音帧到不了接收端；
    // 随后只开放发送→接收方向，同时挡住 NACK 方向，让序号缺口不可被重传补回。
    relay.set_drop_forward(true);
    relay.set_drop_reverse(true);
    tokio::time::sleep(Duration::from_millis(150)).await;
    relay.set_drop_forward(false);
    assert!(
        relay.dropped_forward() > 0,
        "中继应确实丢弃了发送→接收方向的数据报"
    );

    let observe_plc = tokio::time::timeout(Duration::from_millis(1_500), async {
        loop {
            let stats = receiver.telemetry(sender_id).expect("接收端遥测仍在");
            if stats.plc_count > baseline.plc_count {
                return stats;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    // 一旦缺口已被接收端判定并计数，立刻恢复正常反向链路，避免触发 3 s 链路静默重连。
    relay.set_drop_reverse(false);
    let after_gap = observe_plc.expect("挡掉 NACK 后静音期缺口必须被接收端掩盖计数观测到");
    assert!(
        after_gap.plc_count > baseline.plc_count,
        "plc_count 应因静音期丢帧增加：{} -> {}",
        baseline.plc_count,
        after_gap.plc_count
    );
    assert!(
        relay.dropped_reverse() > 0,
        "中继应确实丢弃了反向 NACK/反馈方向的数据报"
    );

    // 1 Hz 遥测窗口结算后，丢包率读数应出现 > 0（在下一次归零窗口前轮询捕获）。
    let loss_seen = tokio::time::timeout(Duration::from_millis(2_500), async {
        loop {
            if let Some(stats) = receiver.telemetry(sender_id)
                && stats.loss_pct_x100 > 0
            {
                return stats;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("静音期丢帧应在 1 Hz 遥测丢包率中可见");
    assert!(
        loss_seen.loss_pct_x100 > 0,
        "静音期人为丢帧必须体现为可观测丢包率"
    );

    // 不要求链路/引擎报错；正常收尾。
    let errors: Vec<_> = std::iter::from_fn(|| receiver_events.try_recv().ok())
        .filter_map(|event| match event {
            audiolink_engine::EngineEvent::Error { code, context } => {
                Some(format!("receiver #{code}: {context}"))
            }
            _ => None,
        })
        .collect();
    assert!(errors.is_empty(), "链路报错：{errors:?}");

    sender.shutdown().await;
    receiver.shutdown().await;
    accept.abort();
    drop(relay);
}

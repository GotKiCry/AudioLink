//! 引擎运行时：把 `net`（QUIC）与 `audio`（采集/编解码/播放）拼成一条会说话的链路
//!
//! 对外 API 见 `docs/11-m1-contract.md` §5。
//!
//! # 线程模型（`docs/02-architecture.md` §4 的落地）
//!
//! ```text
//! ┌─ 采集线程 ──────────────┐   ┌─ 会话任务（tokio）───────────────┐   ┌─ 播放线程 ───────────┐
//! │ 拥有 CaptureSource      │   │ 拥有 Connection + ControlChannel  │   │ 拥有 PlayoutSink      │
//! │ 组帧 → Opus 编码         │──►│ 收控制帧 → 握手/状态机             │──►│ 一帧一写 sink         │
//! │ 编码帧走有界广播环       │   │ 收数据报 → Opus 解码               │   │ 超时 = 欠载，补静音    │
//! └─────────────────────────┘   └──────────────────────────────────┘   └───────────────────────┘
//! ```
//!
//! **为什么采集与播放必须各在自己的 OS 线程里、且只能由工厂函数创建**：
//! `CaptureSource` / `PlayoutSink` 都是 `!Send`（WASAPI 的 COM 对象线程绑定，
//! 见 `audiolink-audio::source` 的文档）。所以引擎不能持有对象再搬给别的线程，
//! 只能持有**工厂**（`Fn() -> Result<Box<dyn ...>>`），由目标线程自己去建。
//! 这是 ADR-010「内核不持有平台音频线程」的直接推论，不是实现细节。
//!
//! # 能力边界（M2 / M3 / M4 已落地；仍未做的写在最后）
//!
//! - **抖动缓冲**：20--60 ms 自适应目标深度 + 一帧有界重排（`docs/18`）。
//! - **时钟同步（「算」offset）与 §7 预约播放（「用」offset 排播）**：**两者都已接线** ——
//!   收发节奏见 [`crate::clock`]，排播见 [`crate::epoch`]；估计结果写进
//!   `StreamStats.clock_offset_us` / `drift_ppm`，`buffer_level_us` 是「队列里的帧数 × 帧长」的换算值。
//!   （这里特意区分两件事：算得出 offset **不等于**按 offset 排播，后者是 §7 的 epoch 驱动路径。）
//! - **冗余双发 / NACK / PCM 掩盖 / 自适应码率**：均已落地 —— 副本都丢时按 §8.1 请求重传
//!   （重试 ≤ 5 次 / 间隔 10 ms / 窗口 1 s，按实际播放余量给出的往返预算门控），
//!   窗口内补不回来由 PCM 掩盖兜底；
//!   码率由 [`crate::adaptive`] 按对端 `STREAM_STATS` 升降级（`docs/19` / `21` / `17` / `23`）。
//! - **仍未做（记账，不假装）**：立体声→单声道、20 ms→10 ms 帧长（都要动音频路径的全局形状，
//!   见 `docs/23` 的「未做」）；DAC 延迟补偿（见 [`crate::epoch`] 的模块文档）；**多个发送端之间的
//!   采样级对齐**（公共时间基准已在 M4 落地，逐源对齐没有，见 `docs/38` / `39`）。
//!
//! # 实时纪律
//!
//! 采集线程与播放线程的**稳态路径**里没有 `unwrap` / `expect` / 日志 / 堆分配；
//! 错误一律上报并触发状态机迁移，绝不静默停止（架构 §4）。

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::future::Future;
use std::sync::atomic::{
    AtomicBool, AtomicI32, AtomicI64, AtomicU32, AtomicU64, AtomicUsize, Ordering,
};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use audiolink_audio::mixer::{MixFormat, PcmMixer};
use audiolink_audio::{
    AudioError, CONCEAL_FADE_MS, CaptureSource, CodecConfig, FrameChunker, OpusDecoder,
    OpusEncoder, PcmConcealer, PlayoutSink, SampleStats,
};
use audiolink_identity::{IdentityError, NodeIdentity};
use audiolink_net::{
    AudioLinkEndpoint, ClockEstimate, Connection, ControlChannel, EndpointConfig, NetError,
};
use audiolink_proto::{AudioDatagram, AudioDatagramHeader, NackList};
use audiolink_types::{
    AudioLinkError, Capabilities, Caps, ClockQuality, DATAGRAM_MAX_LEN, DEFAULT_QUIC_PORT,
    ErrorCode, Flags, NodeId, NodeInfo, Platform, Ptype, StreamStats,
};
use crossbeam_channel::{Receiver, Sender};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio_util::task::TaskTracker;

use crate::adaptive::AdaptiveBitrate;
use crate::clock::{
    ClockProbeState, ClockProbeStats, STEADY_INTERVAL_MS, now_monotonic_us, publish_clock,
};
use crate::dispatch::{ControlRequest, DispatchStats, dispatch_into};
use crate::epoch::{EpochSchedule, PlayoutAction};
use crate::format_guard::require_unified_format;
use crate::gain::{GainState, combine_local_and_remote, gain_x1000_from_f32};
use crate::handshake::{Handshake, HandshakeEvent, HandshakeStep, Outgoing, Role};
use crate::measure::MeasurementTap;
use crate::payload::{
    CloseStreamPayload, CodecPref, GroupCreatePayload, GroupEpochPayload, GroupJoinPayload,
    GroupLeavePayload, OpenStreamAckPayload, OpenStreamPayload, SetGainPayload,
    SetJitterPolicyPayload, SourceKind,
};
use crate::runtime::backlog::{BacklogAction, PlayoutBacklog};
use crate::runtime::jitter::{
    AdaptiveJitterDepth, ArrivalPeakWindow, EncodedAudioPacket, INITIAL_TARGET_MS, MIN_TARGET_MS,
    PacketReorderBuffer, PlayoutDepthAction, PlayoutDepthState, ReorderBatch,
    conceal_ceiling_frames, frames_for_ms, playback_queue_frames, publish_target,
    rescale_depth_frames, rise_target_for_measured_gap,
};
use crate::runtime::nack::{
    MissingTracker, RetransmitBuffer, retransmit_request_allowed, retransmit_wait_budget,
};
use crate::runtime::sink_watchdog::SinkWatchdog;
use crate::session::{SessionEvent, SessionMachine, SessionState};
use crate::silence::{SilenceSegment, SilenceSnapshot, frame_peak};
use crate::telemetry::{TelemetryAggregator, UnderrunBreakdown};

/// 采集源工厂：**在采集线程内**调用；返回值全程不跨线程（`CaptureSource` 是 `!Send`）。
///
/// 用 `Arc<dyn Fn>` 而不是 `Box<dyn Fn>`：每路流都要自己建一个采集源，
/// 而 `Box<dyn Fn>` 不可克隆 —— 那样第二个会话就没法再建源了。
pub type CaptureFactory =
    Arc<dyn Fn() -> Result<Box<dyn CaptureSource>, AudioError> + Send + Sync + 'static>;

/// 播放输出工厂：**在播放线程内**调用（理由同上）。
pub type PlayoutFactory =
    Arc<dyn Fn() -> Result<Box<dyn PlayoutSink>, AudioError> + Send + Sync + 'static>;

// 播放队列容量由 `playback_queue_frames` 按帧长与抖动上限换算
// （延迟优先 120 ms 档 = 300 ms 墙钟口径，下限 16 帧；稳定优先 250 ms 档 = 430 ms）。
// 满了拒收新帧并标记缺口（播放端跳队头恢复，见 docs/75）—— 与「宁可丢一帧，也不延迟出声」
// 同一条原则（§7 第 1 条）。批式到达为什么不撞顶：见 `tests/engine/queue_reject_burst.rs`。

/// FR-12：本地增益变更的渐变时长（ms）。
///
/// 与「对端下发」那层同量级（桌面端下发用 200 ms）：硬切增益就是爆音，这一层同样不能例外。
const LOCAL_GAIN_RAMP_MS: u32 = 200;

/// FR-12：把本地增益的 ramp 折算成「每帧最多变多少」时假定的帧长（ms）。
///
/// 为什么用常量而不是会话里的真实帧长：设置本地音量**可以在开流之前发生**（那时还没有会话、
/// 更没有帧长）。当前链路帧长固定 20 ms（零重采样 48 kHz 下的唯一帧长），写死一个显式常量
/// 比「先猜一个、之后再纠正」更诚实 —— 猜错最多让渐变时长差几帧，不影响最终增益值。
const LOCAL_GAIN_FRAME_MS: u32 = 20;

/// 本地增益的默认值（千分点）：1.0 = 原声。
const LOCAL_GAIN_DEFAULT_X1000: u32 = 1_000;

/// 编码帧队列深度（帧数）。采集线程比网络快时，满队列意味着积压 —— 丢最旧而不是阻塞采集。
const ENCODE_QUEUE_FRAMES: usize = 8;

/// 接收抖动上限的默认值（ms）：「延迟优先」档（[`EngineConfig::jitter_max_ms`]）。
pub const DEFAULT_JITTER_MAX_MS: u32 = 120;
/// 接收抖动上限的「稳定优先」值（ms）：覆盖实测 218 ms 到达停顿峰值并留余量。
pub const STABLE_JITTER_MAX_MS: u32 = 250;
/// [`EngineConfig::jitter_max_ms`] 允许的下限（ms）。
pub const MIN_JITTER_MAX_MS: u32 = 60;
/// [`EngineConfig::jitter_max_ms`] 允许的上限（ms）。
pub const MAX_JITTER_MAX_MS: u32 = 500;

/// 单个对端连接通道的抖动策略记录（`SET_JITTER_POLICY` 双向同步的本地状态）。
///
/// 新对端通道从 [`EngineConfig::jitter_max_ms`]（默认 120 ms）起算，`rev = 0`、`origin = None`。
/// 本地修改时 `rev = 旧 rev + 1`、`origin = Some(本机 NodeId)`；收到远端同步且远端更新时，
/// `origin = Some(对端 NodeId)`。冲突规则（LWW）：`rev` 高者胜；同 `rev` 时 `origin`
/// 的 `NodeId` 大者胜（`Some` 大于 `None`，但 `rev > 0` 的记录恒有 `origin`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerJitterPolicy {
    /// 接收抖动上限（ms），合法范围 [`MIN_JITTER_MAX_MS`]..=[`MAX_JITTER_MAX_MS`]。
    pub jitter_max_ms: u32,
    /// 修订号（本地每次修改 +1）。
    pub rev: u64,
    /// 最后写入该修订的来源节点。
    pub origin: Option<NodeId>,
}

impl PeerJitterPolicy {
    /// 新通道的默认记录（只影响本端当前会话；不广播，除非本地修改或恢复持久化记录）。
    pub const fn new_default(jitter_max_ms: u32) -> Self {
        Self {
            jitter_max_ms,
            rev: 0,
            origin: None,
        }
    }
}

/// LWW 比较：`candidate` 是否严格新于 `current`。
pub(crate) fn jitter_policy_is_newer(
    candidate: &PeerJitterPolicy,
    current: &PeerJitterPolicy,
) -> bool {
    if candidate.rev != current.rev {
        return candidate.rev > current.rev;
    }
    match (candidate.origin, current.origin) {
        (Some(left), Some(right)) => left > right,
        (Some(_), None) => true,
        _ => false,
    }
}

fn validate_jitter_max_ms(jitter_max_ms: u32) -> Result<(), AudioLinkError> {
    if !(MIN_JITTER_MAX_MS..=MAX_JITTER_MAX_MS).contains(&jitter_max_ms) {
        return Err(AudioLinkError::bad_request_owned(format!(
            "jitter_max_ms {} is outside {}..={}",
            jitter_max_ms, MIN_JITTER_MAX_MS, MAX_JITTER_MAX_MS
        )));
    }
    Ok(())
}

fn jitter_policy_payload(
    policy: &PeerJitterPolicy,
) -> Result<crate::payload::SetJitterPolicyPayload, AudioLinkError> {
    let jitter_max_ms = u16::try_from(policy.jitter_max_ms)
        .map_err(|_| AudioLinkError::bad_request("jitter_max_ms does not fit in u16"))?;
    Ok(crate::payload::SetJitterPolicyPayload {
        jitter_max_ms,
        rev: policy.rev,
    })
}

/// §5 握手的**非配对阶段**死线：10 s（[`EngineConfig::handshake_timeout`] 的默认值）。
///
/// 对端要是连 `HELLO` 都发不全，就不值得占着一条会话 —— 半开连接必须能被回收。
pub const DEFAULT_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// QUIC 空闲超时的默认值（[`EngineConfig::idle_timeout`]）。
///
/// # 为什么是 30 s 而不是 10 s
///
/// `docs/05-roadmap.md` 的 M2 验收写的是「拔网 10 s 后 ≤ 3 s 恢复」。空闲超时一旦先于
/// 「拔网 + 恢复预算」结束，连接就被判死，而引擎**没有**重拨路径（会话循环直接进
/// `SessionState::Failed`，见 `report_peer_gone`）—— 插回网线也救不回来。
///
/// 旧值 10 s 正好卡在验收那条线上：2026-09-17 的实测（`tests/engine/network_outage.rs`）
/// 拔网 10 s 后 8 s 观测窗内**完全没有恢复**，两侧会话表里连对端都被移除了。
/// 30 s = 10 s（最长可容忍断网）+ 3 s（恢复预算）再留 2 倍余量，也给移动网络下的
/// 切换/弱信号留出喘息。
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// QUIC 保活探测间隔的默认值（[`EngineConfig::keep_alive`]）。
///
/// # 为什么是 1 s 而不是 3 s
///
/// 拔网期间没有任何包能出去；插回后链路要等**下一次保活探测**才被重新点亮，
/// 于是「恢复延迟」的上界就是保活间隔本身。旧值 3 s 时实测恢复延迟呈**双峰**
/// （597 / 3417 / 3310 ms，见 `tests/engine/network_outage.rs`），峰值直接压过验收的 3 s 预算。
/// 降到 1 s 后上界 ≈ 1 s，余量充足；代价是每个会话每秒一个几十字节的探测包。
pub const DEFAULT_KEEP_ALIVE: Duration = Duration::from_secs(1);

/// 断链重连的总预算（FR-27）：从收到重连请求算起，超过它即判 ReconnectFailed。
///
/// 20 s 的依据是 M2 的验收形状：**拔网 10 s** 要能回来，另外留 10 s 给「插回后第一次握手真正
/// 成功」的余量（移动网络切换时首次握手可能要多试几次）。
pub const DEFAULT_RECONNECT_BUDGET: Duration = Duration::from_secs(20);

/// 单次重连尝试的超时。**必须远小于总预算**：断网期间每次拨号都挂在握手等待上，一次尝试若吃掉
/// 十几秒，退避循环会退化成「只试一两次」，插回网线时正好卡在尝试中间 —— 那等于没有重连。
const RECONNECT_ATTEMPT_TIMEOUT: Duration = Duration::from_millis(800);

/// 重连退避的起点与上限。
///
/// 上限不放大是为了守住 M2 的 3 s：最坏恢复 ≈ 一次尝试超时 + 一次退避 = 800 + 400 = **1.2 s**，
/// 还得留余量给「重连后再等第一帧音频」。上一版用 1.5 s + 1.0 s，最坏 2.5 s 已贴着验收线，
/// 叠上握手与抖动就会越线（队友在 docs/50 §2.7 算过这笔账）。
const RECONNECT_BACKOFF_MIN: Duration = Duration::from_millis(150);
const RECONNECT_BACKOFF_MAX: Duration = Duration::from_millis(400);

/// 会话「多久没听到对端任何包」就认定链路需要重建（FR-27 的触发阈值）。
///
/// **必须明显大于时钟探测的稳态间隔**（`STEADY_INTERVAL_MS` = 1 s，双方互发）—— 这个判据的适用对象
/// 是**发起方**，而发起方在单向推流里几乎收不到业务包，它的「心跳」就是对端那 1 s 一次的探测。
/// 第一版取 1 s，结果是**正常推流也会误报**：一发一收刚好贴着阈值，于是反复重建连接、音频永远不稳
/// （实测症状：恢复延迟 None，15 s 窗口内没声音，但两侧会话表都显示 Streaming）。
/// 3 s = 三次探测都没来，才认定对方真的不在了；相对 20 s 的重连预算也留足了触发余量。
const LINK_STALL_THRESHOLD_MS: u64 = 3_000;

/// 断链重连请求（FR-27）。
struct ReconnectRequest {
    resume_capture: bool,
    /// 对端地址（重拨用）。
    addr: std::net::SocketAddr,
    /// 对端身份；新会话必须还是它，否则说明重拨连到了别的设备。
    peer: NodeId,
    /// 投递这个请求的那条会话。
    ///
    /// 带着它走是为了两件事：① 单飞门（`reconnect_in_flight`）挂在这条会话上，重连终局时
    /// 必须由**同一个对象**清位 —— 摘表之后从 `peers` 里已经找不到它了；
    /// ② 预算耗尽要落 `ReconnectFailed` 时也有对象可落。
    session: Arc<PeerSession>,
}

/// 引擎配置。
pub struct EngineConfig {
    /// 用户可见的节点名（仅展示，不参与身份判定）。
    pub node_name: String,
    /// 身份材料目录（`cert.pem` / `key.pem`）。
    pub identity_dir: std::path::PathBuf,
    /// QUIC 监听地址（`0.0.0.0:DEFAULT_QUIC_PORT` 即全网卡）。
    pub listen: std::net::SocketAddr,
    /// 编码参数（默认 20 ms / 160 kbps / VBR / 48 kHz）。
    pub codec: CodecConfig,
    /// 接收端自适应抖动上限（ms）；默认 [`DEFAULT_JITTER_MAX_MS`]（120 ms = 延迟优先），
    /// 稳定优先传 [`STABLE_JITTER_MAX_MS`]（250 ms）。合法范围 [`MIN_JITTER_MAX_MS`]..=[`MAX_JITTER_MAX_MS`]。
    ///
    /// 它只控制接收侧抖动深度上限（以及随之派生的队列容量 / 掩盖上限 / 重排 target），
    /// 不改变编码帧长或发送节奏。
    pub jitter_max_ms: u32,
    /// 采集源工厂；纯接收端为 `None`。
    pub capture: Option<CaptureFactory>,
    /// 播放输出工厂；纯发送端为 `None`。
    pub playout: Option<PlayoutFactory>,
    /// 端到端测量探针；仅本机验收使用（见 [`MeasurementTap`] 的文档 —— 跨机不适用）。
    pub measurement: Option<Arc<MeasurementTap>>,
    /// §5 握手死线；默认 [`DEFAULT_HANDSHAKE_TIMEOUT`]（10 s）。
    ///
    /// 测试可以调小它（真实 I/O 下 tokio 的时钟暂停不可靠，改常量比 pause/advance 更诚实）。
    pub handshake_timeout: Duration,
    /// §13 能力协商：本端声明的能力位图；默认 [`audiolink_types::Capabilities::CURRENT`]。
    ///
    /// **为什么要可注入**：`CURRENT` 说的是「**内核**能做到什么」，而真实设备还有平台差异 ——
    /// Windows 有 WASAPI loopback（系统内录），Android 侧也已接上 `AudioPlaybackCapture` 与麦克风
    /// （`a0158a2` 起由 FFI 层把这些位传进来）。平台侧在构造引擎时声明自己的能力，能力协商才有意义；
    /// 把它写死成常量，等于让所有设备都说自己一样。
    pub capabilities: u32,
    /// QUIC 空闲超时；默认 [`DEFAULT_IDLE_TIMEOUT`]（30 s）。
    ///
    /// **这个值决定「拔网多久还能自愈」** —— 它必须大于「最长可容忍断网 + 恢复预算」，
    /// 理由见 [`DEFAULT_IDLE_TIMEOUT`] 的文档与 `tests/engine/network_outage.rs` 的实测。
    /// `Duration::ZERO` = 关闭空闲超时（QUIC 层面永不因静默判死）。
    pub idle_timeout: Duration,
    /// QUIC 保活探测间隔；默认 [`DEFAULT_KEEP_ALIVE`]（1 s）。
    ///
    /// 拔网期间没有任何包能出去，插回后链路要等**下一次保活探测**才被重新点亮 ——
    /// 恢复延迟的上界就是它。`Duration::ZERO` = 关闭保活。
    pub keep_alive: Duration,
    /// **仅测试用**：覆盖 `OPEN_STREAM.codec_prefs` 里报出的帧长。
    ///
    /// # 为什么要有它
    ///
    /// 生产路径上 `codec_prefs` 恒等于本端 `codec`（见 `open_stream_payload`），所以
    /// 「对端报了一个**非法**帧长」这个分支在真链路上永远走不到 —— 但它正是版本错配
    /// （对端比我们新）与载荷损坏时的真实处境，必须被测到。
    ///
    /// 只覆盖**报出去的值**，不影响本端实际编码帧长（采集与编码仍按 `codec`）——
    /// 那样才构成「发送端声称 15 ms、实际 20 ms」这种最坏输入。
    ///
    /// 用 `#[doc(hidden)]` + 单独命名而不是 `cfg(test)`：集成测试是**另一个 crate**，
    /// `cfg(test)` 的字段在那里看不见。它不出现在任何文档与契约里，生产调用点不设置即为 `None`。
    #[doc(hidden)]
    pub test_advertised_frame_ms: Option<u8>,
}

impl EngineConfig {
    /// 常用默认值（身份材料落在 `dir` 下，监听全网卡默认端口）。
    pub fn new(node_name: impl Into<String>, dir: impl Into<std::path::PathBuf>) -> Self {
        let dir = dir.into();
        Self {
            node_name: node_name.into(),
            identity_dir: dir,
            listen: std::net::SocketAddr::from(([0, 0, 0, 0], DEFAULT_QUIC_PORT)),
            codec: CodecConfig::m1_default(),
            jitter_max_ms: DEFAULT_JITTER_MAX_MS,
            capture: None,
            playout: None,
            measurement: None,
            handshake_timeout: DEFAULT_HANDSHAKE_TIMEOUT,
            capabilities: audiolink_types::Capabilities::CURRENT,
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
            keep_alive: DEFAULT_KEEP_ALIVE,
            test_advertised_frame_ms: None,
        }
    }

    /// 声明本端能力（见 [`EngineConfig::capabilities`]）。
    #[must_use]
    pub const fn with_capabilities(mut self, capabilities: u32) -> Self {
        self.capabilities = capabilities;
        self
    }

    /// 覆盖编码档位（标准 20 ms / 低延迟 10 ms，见 [`CodecConfig`] 的两个预设）。
    ///
    /// 这是**发送方向**的档位：本机推流时用它编码，`OPEN_STREAM.codec_prefs` 里报出的也是它。
    /// **接收方向**已经按帧长联动跟随发送端（见 [`Engine::negotiated_frame_ms`]）——
    /// 两端不同档也能正常工作，本地档只决定「本机作为发送端时用什么帧长」。
    ///
    /// 为什么做成 builder 而不是让调用方直接改字段：字段是 `pub`，直接赋值当然也行，
    /// 但「档位」是与 `with_capabilities` / `with_link_timeouts` 同级的**策略选择**，
    /// 用同一个形状表达，调用点（FFI 层）读起来才知道自己选的是档位而不是随手塞了个参数。
    #[must_use]
    pub const fn with_codec(mut self, codec: CodecConfig) -> Self {
        self.codec = codec;
        self
    }

    /// 覆盖接收端抖动上限（见 [`EngineConfig::jitter_max_ms`]）。
    #[must_use]
    pub const fn with_jitter_max_ms(mut self, jitter_max_ms: u32) -> Self {
        self.jitter_max_ms = jitter_max_ms;
        self
    }

    /// 覆盖链路层的两个时间参数（见 [`EngineConfig::idle_timeout`] / [`EngineConfig::keep_alive`]）。
    ///
    /// 成对覆盖：这两个值只有**一起**看才有意义 —— 空闲超时必须大于「最长可容忍断网」，
    /// 保活间隔决定插回网线后多久被重新点亮。
    #[must_use]
    pub const fn with_link_timeouts(
        mut self,
        idle_timeout: Duration,
        keep_alive: Duration,
    ) -> Self {
        self.idle_timeout = idle_timeout;
        self.keep_alive = keep_alive;
        self
    }
}

/// `Duration` → QUIC 的毫秒字段（0 = 关闭该机制，与 `EndpointConfig` 的语义一致）。
fn quic_ms(value: Duration) -> u32 {
    u32::try_from(value.as_millis()).unwrap_or(u32::MAX)
}

/// 对端会话快照（UI 与验收报告的数据源）。
#[derive(Debug, Clone)]
pub struct PeerStatus {
    /// 对端身份（证书指纹）。
    pub id: NodeId,
    /// 对端展示名（对端自报，**不参与身份判定**）。
    pub name: String,
    /// 对端地址。
    pub addr: std::net::SocketAddr,
    /// 本机发起连接：外壳作为接收端，不自动回传声音。
    pub initiated_locally: bool,
    /// 会话状态。
    pub state: SessionState,
    /// 遥测快照。
    pub stats: StreamStats,
    /// §13 能力协商结果；`None` = 还没走完能力交换。
    pub capabilities: Option<PeerCapabilities>,
    /// 这条会话成功重连过几次（审计 §2.6-④ 的回执读数）。
    ///
    /// 为什么必须出现在**快照**里：`ReconnectOk` 只活在会话状态机里，而 UI 能读到的只有
    /// `Engine::peers()` 拿到的这份快照。计数不在这里暴露，"重连成功"在界面上就没有回执。
    pub reconnects: u64,
    /// 当前通道生效的接收抖动上限（ms，120 = 延迟优先，250 = 稳定优先）。
    pub jitter_max_ms: u32,
    /// 当前抖动策略修订号（LWW）。
    pub jitter_policy_rev: u64,
    /// 当前抖动策略最后写入的来源节点。
    pub jitter_policy_origin: Option<NodeId>,
}

/// §13 能力协商结果（一个对端一份）。
///
/// 位图本身是 [`audiolink_types::Capabilities`] 的裸 `u32`；这里不解释语义，只保证
/// 「本端 / 对端 / 交集」三者**一起**到达界面 —— 少一个就说不清「为什么这个功能用不了」。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerCapabilities {
    /// 本端声明。
    pub local: u32,
    /// 对端声明。
    pub peer: u32,
    /// 双方交集（真正可用的能力）。
    pub agreed: u32,
}

impl PeerCapabilities {
    /// 对端**缺**的、而本端有的能力（界面据此置灰并说明原因）。
    #[must_use]
    pub const fn missing_on_peer(&self) -> u32 {
        self.local & !self.peer
    }
}

/// M4 观测：一路流「最近一帧的样本编号 ↔ 到达时刻」。
///
/// 为什么需要它：共同时间基准（`RECEIVER_EPOCH`）落地之后，「两路到底有没有对齐」需要一个**直接读数**。
/// 有了这一对值，就能用**同一个**「现在」推算两路各自的编号：编号已对齐时两个值应当相等（差 < 1 帧）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamAxis {
    /// 对端身份。
    pub peer: NodeId,
    /// 最近一帧的 `sample_index`；`None` = 本会话还没收到过音频数据报。
    pub sample_index: Option<u32>,
    /// 那一帧到达本端的时刻（本端单调时钟，毫秒）。
    pub at_ms: u32,
}

impl StreamAxis {
    /// 用**同一个**「现在」推算这一路当前的样本编号。
    ///
    /// 两路编号已经对齐到共同基准时，这个值应当相等（差 < 1 帧）；否则差值就是两路的时间轴错位。
    /// 采样率按 48 kHz（1 ms = 48 样本）—— 它要回答的是「差了几十毫秒，还是差不多零」。
    pub fn index_at(&self, now_ms: u32) -> Option<u32> {
        let index = self.sample_index?;
        let elapsed_ms = now_ms.saturating_sub(self.at_ms);
        Some(index.wrapping_add(elapsed_ms.saturating_mul(48)))
    }
}

/// 引擎事件（UI 订阅；遥测类由外壳按 500 ms 节流转发，见架构 §4）。
#[derive(Debug, Clone)]
pub enum EngineEvent {
    /// 对端状态变化（连接 / 状态迁移）。
    PeerUpdated(Box<PeerStatus>),
    /// 对端断开。
    PeerDisconnected {
        /// 对端身份。
        id: NodeId,
        /// 断开原因。
        reason: String,
    },
    /// 遥测（约 1 Hz 产出）。
    Telemetry(Box<StreamStats>),
    /// §8 自适应码率生效（降级 / 恢复）—— 验收「自适应生效」就看这条时间线。
    CodecAdapted {
        /// 变更前的目标码率（bps）。
        from_bps: i32,
        /// 变更后的目标码率（bps）。
        to_bps: i32,
        /// 触发原因（人类可读）。
        reason: String,
    },
    /// §7 同步组变化（建组 / 成员加入退出）：成员表与基准的可见来源。
    GroupUpdated {
        /// 组 ID。
        group_id: u32,
        /// 组基准标识。
        epoch_id: u64,
        /// 当前成员数。
        members: u32,
    },
    /// §7 预约播放生效（接收端按 epoch 排播）：组内同步的验收时间线就看它。
    PlayoutScheduled {
        /// 组基准标识。
        epoch_id: u64,
        /// 该帧首样本在本机时钟轴上的目标时刻（µs）。
        target_local_us: i64,
        /// 触发时的等待量（µs；0 = 正好赶上）。
        wait_us: u64,
    },
    /// M2：「长断音」—— 一段**连续静音**刚刚结束。
    ///
    /// 为什么只在段结束时发（而不是每拍 / 每秒一次）：事件总线是广播式的、有容量上限，一段持续
    /// 数分钟的静音会把 UI 真正关心的事件挤掉。「现在正在静音」由
    /// [`Engine::silence_report`] 的 `current_ms` 回答（外壳每 500 ms 轮询一次遥测）。
    SilenceDetected {
        /// 对端身份（**带 id**：`Telemetry` 不带对端 id 是多对端下的已知缺陷，新事件不重复它）。
        peer: NodeId,
        /// 这一段的完整账（长度、内容 / 补静音拆分、段内峰值）。
        segment: SilenceSegment,
    },
    /// 会话级错误（不致命；致命路径走 `PeerDisconnected`）。
    Error {
        /// §11 错误码。
        code: u16,
        /// 详情。
        context: String,
    },
}

/// §7 组管理帧（发送方 → 成员）。
#[derive(Debug, Clone)]
enum GroupFrame {
    Create(GroupCreatePayload),
    Join(GroupJoinPayload),
    Leave(GroupLeavePayload),
}

/// 应用 → 会话任务的指令。
#[derive(Debug)]
enum SessionCommand {
    /// 向对端开流（发送方向）。
    StartSend(oneshot::Sender<Result<(), AudioLinkError>>),
    /// 关闭当前流（保留连接）。
    CloseStream {
        /// 关闭原因。
        reason: String,
    },
    /// 关闭整个会话。
    Shutdown,
    /// §7：向对端广播组基准（发送方 → `GROUP_EPOCH`）。
    AnnounceGroupEpoch(GroupEpochPayload),
    /// M4：把**接收端**广播的共同基准转给对端（接收端 → 发送端，`RECEIVER_EPOCH`）。
    BroadcastReceiverEpoch(GroupEpochPayload),
    /// §4.1：向对端下发音量变更（发送方 →）。
    SetGain {
        /// 目标增益（0.0–2.0，与协议一致）。
        gain: f32,
        /// 渐变时长（ms）。
        ramp_ms: u32,
        /// 完成回执。
        reply: oneshot::Sender<Result<(), AudioLinkError>>,
    },
    /// §7：向对端发送组管理帧（`GROUP_CREATE` / `GROUP_JOIN` / `GROUP_LEAVE`）。
    SendGroupFrame(GroupFrame),
    /// §7：给接收侧设置（或清除）预约播放基准；`None` 表示回到本地游标排播。
    SchedulePlayout {
        /// 组基准；`None` = 关闭预约。
        schedule: Option<EpochSchedule>,
        /// 完成回执。
        reply: oneshot::Sender<Result<(), AudioLinkError>>,
    },
    /// 向对端发送本通道的抖动策略同步帧（`SET_JITTER_POLICY`）。
    SetJitterPolicy {
        /// 载荷（`jitter_max_ms, rev`）；origin 由对端从连接身份推断。
        payload: SetJitterPolicyPayload,
        /// 完成回执。
        reply: oneshot::Sender<Result<(), AudioLinkError>>,
    },
}

/// 会话表项：控制面与应用共享的句柄。
struct PeerSession {
    initiated_locally: bool,
    id: NodeId,
    /// 会话世代号：每次 `create_session` 取一个全局递增值。
    ///
    /// 为什么需要它：对端进程被杀后立刻重连时，旧连接要等 idle_timeout 才判死，新连接以
    /// **同一身份**进表、原位顶替旧表项（`peers.insert`），peer 不消失、无断开事件、
    /// `reconnects` 也归新会话所有 —— 外壳没有任何现有读数能发现「这已经是另一条会话」。
    /// 但旧会话上的推流已随旧任务死亡：不知道世代变了，外壳会把「推流中」的阴影标记
    /// 一直挂在新会话上（桌面端 `Cache::sending` 曾因此把已死的推流显示成活着，
    /// 自动推流被自己的记账永久挡住）。世代号是「会话实例换了没有」的确定性判据。
    ///
    /// 与 `addr` 的分工：两端 endpoint 都绑**固定端口**，重连前后 `ip:port` 不变，
    /// 地址做不了这个判据。
    generation: u64,
    name: Mutex<String>,
    addr: std::net::SocketAddr,
    machine: Mutex<SessionMachine>,
    telemetry: Arc<Mutex<TelemetryAggregator>>,
    /// §6 的时钟探测状态（估计器 + 未决探测表 + 计数 + RTT 环）。**每个对端一份**。
    clock: Mutex<ClockProbeState>,
    /// 对端最近一次 1 Hz `STREAM_STATS` 快照（**对端视角**）。按 `peer` 隔离，多对端不串流。
    peer_stats: Mutex<Option<(StreamStats, Instant)>>,
    commands: mpsc::Sender<SessionCommand>,
    state: Mutex<SessionState>,
    /// M4 观测：最近一帧的（到达毫秒 << 32 | 编号）。一次 64 位原子写，读者不会读到撕裂组合。
    rx_axis: Arc<AtomicU64>,
    /// FR-27：对端最近一次「有任何包到达」的本机单调时刻（µs）。0 = 还没听到过。
    ///
    /// 为什么需要它：拔网时 QUIC **不会报错** —— 它只是收不到回包，直到 idle_timeout（30 s）才把
    /// 连接判死。所以「链路是不是断了」不能等读写报错，必须自己数「多久没听到对端」。
    last_rx_us: AtomicU64,
    /// FR-27：本会话是否已有一条重连在飞（**单飞门**）。
    ///
    /// 重连请求至少有三个来源：两个链路错误出口 + 静默看门狗。两套 `reconnect_once` 并发时
    /// 会互相摘掉对方刚插进表里的会话，症状是「接上又断」—— 所以投递前先在这里抢一次，
    /// 终局（成功、失败、引擎关闭）时清位。
    reconnect_in_flight: AtomicBool,
    /// §13 能力协商结果（`None` = 还没协商完）。
    capabilities: Mutex<Option<PeerCapabilities>>,
    /// §7：**待应用**的组基准 —— 收到 `GROUP_EPOCH` 时若播放句柄还没建好（流没开），先存这里，
    /// `OpenStream` 建好句柄后立刻应用。
    ///
    /// 为什么必须有这个槽位（第 58 轮定位的真缺陷）：`GROUP_EPOCH` 常常**先于开流**到达，
    /// 而那一分支原先只在 `playback` 已存在时才 `set_schedule`，否则静默跳过 —— 排播从未生效，
    /// 接收端退回本地游标，组内同步形同虚设。
    pending_schedule: Mutex<Option<EpochSchedule>>,
    /// 本端作为**接收端**时本条流协商生效的帧长（ms）；`None` = 尚未开流 / 尚未协商。
    ///
    /// 用互斥量而不是原子：读它的只有快照与 UI（秒级频率），写它的只有 `OPEN_STREAM`
    /// 那一处；原子反而要为「`Option<u8>` 怎么塞进整数」编一套哨兵值，得不偿失。
    negotiated_frame_ms: Mutex<Option<u8>>,
    /// 本通道的抖动策略记录（LWW 同步状态）。每个对端一份，多设备互不影响。
    jitter_policy: Mutex<PeerJitterPolicy>,
    /// 本通道当前生效的抖动上限（ms）。会话循环与播放线程每拍/每分支读取，
    /// 本地修改或远端同步都只更新这个原子量（不重启引擎、不影响其他会话）。
    jitter_max_ms: Arc<AtomicU32>,
}

impl PeerSession {
    /// M4 观测：记下「最近一帧的编号 ↔ 到达时刻」。
    ///
    /// 距离「最后一次听到对端任何包」过去了多少毫秒。
    ///
    /// 一次都没听到过时返回 0：刚建好的会话不该被判成静默，否则重连会在握手期就自己触发。
    fn silent_for_ms(&self) -> u64 {
        let last = self.last_rx_us.load(Ordering::Relaxed);
        if last == 0 {
            return 0;
        }
        now_monotonic_us().saturating_sub(last) / 1_000
    }

    /// 打包成**一次** 64 位原子写（高 32 位 = 毫秒时刻，低 32 位 = 编号），于是读者不会读到
    /// 「新编号 + 旧时刻」这种撕裂组合；单次 relaxed 存储，实时路径不加锁、不分配。
    fn note_rx_axis(&self, sample_index: u32) {
        let at_ms = u32::try_from(now_monotonic_us() / 1000).unwrap_or(u32::MAX);
        self.rx_axis.store(
            u64::from(at_ms) << 32 | u64::from(sample_index),
            Ordering::Relaxed,
        );
    }

    /// 记下本条流的协商帧长（帧长联动契约）。
    ///
    /// `None` = 本条流还没开 / 已关闭（关流时清空，免得 UI 把上一次的读数当成当前值）。
    fn set_negotiated_frame_ms(&self, frame_ms: Option<u8>) {
        if let Ok(mut slot) = self.negotiated_frame_ms.lock() {
            *slot = frame_ms;
        }
    }

    /// 本条流协商生效的帧长（ms）；`None` = 尚未协商 / 已关流。
    fn negotiated_frame_ms(&self) -> Option<u8> {
        self.negotiated_frame_ms
            .lock()
            .map(|value| *value)
            .unwrap_or(None)
    }

    /// 记下一次能力协商结果（§13）。
    fn set_capabilities(&self, local: u32, peer: u32, agreed: u32) {
        if let Ok(mut slot) = self.capabilities.lock() {
            *slot = Some(PeerCapabilities {
                local,
                peer,
                agreed,
            });
        }
    }

    fn snapshot(&self) -> PeerStatus {
        PeerStatus {
            id: self.id,
            initiated_locally: self.initiated_locally,
            name: self
                .name
                .lock()
                .map(|n| n.clone())
                .unwrap_or_else(|_| "unknown".into()),
            addr: self.addr,
            state: self
                .state
                .lock()
                .map(|s| *s)
                .unwrap_or(SessionState::Failed),
            capabilities: self.capabilities.lock().map(|caps| *caps).unwrap_or(None),
            reconnects: self
                .machine
                .lock()
                .map(|machine| machine.reconnects())
                .unwrap_or(0),
            jitter_max_ms: self.jitter_max_ms.load(Ordering::Relaxed),
            jitter_policy_rev: self
                .jitter_policy
                .lock()
                .map(|policy| policy.rev)
                .unwrap_or(0),
            jitter_policy_origin: self
                .jitter_policy
                .lock()
                .ok()
                .and_then(|policy| policy.origin),
            stats: self
                .telemetry
                .lock()
                .map(|t| t.snapshot())
                .unwrap_or_default(),
        }
    }

    fn set_state(&self, state: SessionState) {
        if let Ok(mut current) = self.state.lock() {
            *current = state;
        }
    }

    /// 更新对端展示名（来自 `HELLO.node_info.name`；**仅展示**，不参与信任判定）。
    fn set_name(&self, name: &str) {
        if let Ok(mut current) = self.name.lock() {
            *current = name.to_string();
        }
    }

    fn apply(&self, event: SessionEvent) {
        if let Ok(mut machine) = self.machine.lock() {
            let _ = machine.apply(event);
        }
    }

    /// 状态机当前状态。
    ///
    /// 与 [PeerSession::set_state] 写的那个 `state` 快照字段**不是一回事**：这个由**被接受的
    /// 事件**驱动（计数也挂在迁移成功之后），快照字段只是给 UI 读的最近值。重连回执要走状态机，
    /// 所以得先看清它现在站在哪一格。
    fn machine_state(&self) -> SessionState {
        self.machine
            .lock()
            .map(|machine| machine.state())
            .unwrap_or(SessionState::Failed)
    }
}

/// 引擎内部共享状态。
struct Inner {
    local: NodeInfo,
    endpoint: AudioLinkEndpoint,
    config: EngineConfig,
    peers: Mutex<HashMap<NodeId, Arc<PeerSession>>>,
    events: broadcast::Sender<EngineEvent>,
    shutdown: AtomicBool,
    /// 注册任务与关闭入口共用此锁，停止后不能再生成漏出清理范围的任务。
    tasks: Mutex<TaskTracker>,
    listen_addr: std::net::SocketAddr,
    /// §7 临时同步组的账本（发送侧写、查询用）：组 ID → 基准与成员。
    groups: Mutex<HashMap<u32, GroupState>>,
    /// M3 多会话：引擎级共享采集枢纽（第一个会话启流时创建，最后一个停止时摘掉）。
    capture_hub: Mutex<Option<Arc<CaptureHub>>>,
    /// M4 汇聚：引擎级混音器（第一个接收会话创建 sink，后续会话把自己的帧混进来）。
    ///
    /// FR-27：槽位里除了混音器还带着「谁在真正持有播放设备」—— 见 [`PlayoutMixSlot`]。
    /// 这个槽**从第一次建起永不置空**（这是 M4 多路汇聚的前提），所以「槽里有没有东西」
    /// 绝不能当作「我是不是 owner」的判据。
    playout_mixer: Mutex<Option<Arc<PlayoutMixSlot>>>,
    /// FR-12：本机对每台设备的**本地**播放增益（本机用户调的那一层）。
    ///
    /// # 为什么放在引擎级表里，而不是塞进会话
    ///
    /// 播放句柄是**会话任务栈上的局部变量**，会话一结束就没了；而「用户给这台设备设的本地音量」
    /// 必须跨开流、跨重连活着。放在这里有两个直接好处：先调音量再接入也生效；断开重连之后
    /// 用户看到的还是自己设过的值。
    ///
    /// 表里存的是 `Arc<Mutex<GainState>>` —— 播放线程拿到的是**同一个句柄**，于是「会话任务外的
    /// 设置」与「播放线程里的逐帧推进」共享同一个渐变状态机（ramp 不会被切成两段）。
    ///
    /// 与对端下发的那层（`PlayoutHandle::gain`）是**两份独立状态**，播放时相乘 ——
    /// 见 [`crate::gain::combine_local_and_remote`]。
    local_gains: Mutex<HashMap<NodeId, Arc<Mutex<GainState>>>>,
    /// FR-27 断链重连请求：会话任务退出前把「这条会话说要重拨」交给监督任务。
    ///
    /// 为什么用通道而不是原地重连：会话任务的连接是**参数**，它一旦因链路错误退出就换不了连接；
    /// 而重拨 + 重新握手 + 重新开流需要对整个引擎操作。通道把这两件事分开。
    reconnect_tx: mpsc::UnboundedSender<ReconnectRequest>,
    /// FR-27：关闭通知。重连监督任务阻塞在 `recv()` 上，而引擎关闭时**没有人会 drop
    /// 发送端**（`Inner` 自己持着 `reconnect_tx`），`recv()` 便永不返回 —— 那个任务留在
    /// `TaskTracker` 里，`Engine::shutdown()` 的 `tasks.wait()` 就会一直等下去（实测：
    /// 验收测试在收尾处挂到超时，断言却已全绿）。
    shutdown_notify: tokio_util::sync::CancellationToken,
}

impl Inner {
    /// 取（必要时创建）某台设备的本地增益状态机（FR-12）。
    ///
    /// 为什么挂在 [`Inner`] 而不是 [`Engine`]：播放线程手里是 `&Arc<Inner>`，用户设置从 `Engine`
    /// 进来 —— 两边都必须一次就拿到**同一个**句柄，归属自然落在共享状态这一层。
    ///
    /// 为什么用 `entry().or_insert_with()` 而不是「先查再插」：设置路径与播放线程会并发调用它，
    /// 分两步写就会出现两条各自的状态机 —— 那时 ramp 被切成两段，而且**后建的那条会覆盖用户刚
    /// 设的值**（症状：调完音量下一拍又弹回 1.0）。
    fn local_gain_state(&self, peer: NodeId) -> Arc<Mutex<GainState>> {
        let mut table = self
            .local_gains
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        Arc::clone(
            table
                .entry(peer)
                .or_insert_with(|| Arc::new(Mutex::new(GainState::new(LOCAL_GAIN_DEFAULT_X1000)))),
        )
    }

    fn spawn<T: Send + 'static>(
        &self,
        future: impl Future<Output = T> + Send + 'static,
    ) -> Result<tokio::task::JoinHandle<T>, AudioLinkError> {
        let tasks = self.tasks.lock().unwrap_or_else(|e| e.into_inner());
        if self.shutdown.load(Ordering::Relaxed) {
            return Err(AudioLinkError::bad_request("engine is stopping or stopped"));
        }
        Ok(tasks.spawn(future))
    }
}

/// 一个临时同步组的账本条目（§7 / FR-22）。
#[derive(Debug, Clone)]
struct GroupState {
    epoch: EpochSchedule,
    lead_ms: u32,
    members: BTreeSet<NodeId>,
}

/// 组内一个成员及其同步质量（§6.5 / §7）。
///
/// 质量必须随成员表一起出去：§7 明写「若某成员 Poor 质量 → UI 必须明示该设备同步质量差」——
/// 而 UI 要判断这件事，只能靠这里给出的分级，不能自己去猜 RTT。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroupMember {
    /// 成员（证书指纹）。
    pub id: NodeId,
    /// §6.5 的时钟质量分级；还没有时钟估计时按 Poor 处理。
    pub quality: ClockQuality,
    /// 时钟偏移估计（对端 − 本机，µs）；还没有估计时为 None。
    pub offset_us: Option<i64>,
}

/// 同步组快照（UI 与验收报告的数据源）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupSnapshot {
    /// 组 ID。
    pub group_id: u32,
    /// 组基准标识。
    pub epoch_id: u64,
    /// 预约提前量（ms）。
    pub lead_ms: u32,
    /// 成员及其同步质量（按指纹排序）。
    pub members: Vec<GroupMember>,
}

/// AudioLink 引擎：一个进程一个实例，管理全部对端会话。
pub struct Engine {
    inner: Arc<Inner>,
}

impl Engine {
    /// 启动引擎：加载/生成本机身份与信任库，绑定 QUIC 端点。
    ///
    /// **不**自动开始监听 —— 调用方需显式 [`Engine::spawn_accept_loop`]。
    /// 让「谁在听」这件事在代码里可见，而不是藏在 `start` 的副作用里。
    pub async fn start(config: EngineConfig) -> Result<Arc<Self>, AudioLinkError> {
        validate_jitter_max_ms(config.jitter_max_ms)?;
        let identity = NodeIdentity::load_or_create(&config.identity_dir, &config.node_name)
            .map_err(|e| identity_error(&e))?;

        let endpoint = AudioLinkEndpoint::bind(EndpointConfig {
            bind: config.listen,
            cert_der: identity.cert_der().to_vec(),
            key_der_pkcs8: identity.key_der_pkcs8().to_vec(),
            idle_timeout_ms: quic_ms(config.idle_timeout),
            keep_alive_ms: quic_ms(config.keep_alive),
        })
        .await
        .map_err(|e| net_error(&e))?;

        let listen_addr = endpoint.local_addr().map_err(|e| net_error(&e))?;

        // 能力位只由「有没有对应工厂」决定 —— 这是唯一诚实的来源，
        // 否则 UI 会告诉用户「可以收」，而实际没有播放路径。
        let mut caps = Caps::NONE;
        if config.capture.is_some() {
            caps |= Caps::CAN_SEND;
        }
        if config.playout.is_some() {
            caps |= Caps::CAN_RECEIVE;
        }
        let platform = if cfg!(windows) {
            Platform::Windows
        } else {
            Platform::Android
        };
        let local = NodeInfo::new(identity.id(), config.node_name.clone(), platform, caps);

        let (events, _) = broadcast::channel(256);

        let (reconnect_tx, reconnect_rx) = mpsc::unbounded_channel();

        let engine = Arc::new(Self {
            inner: Arc::new(Inner {
                local,
                endpoint,
                config,
                peers: Mutex::new(HashMap::new()),
                groups: Mutex::new(HashMap::new()),
                capture_hub: Mutex::new(None),
                playout_mixer: Mutex::new(None),
                local_gains: Mutex::new(HashMap::new()),
                events,
                shutdown: AtomicBool::new(false),
                tasks: Mutex::new(TaskTracker::new()),
                listen_addr,
                reconnect_tx,
                shutdown_notify: tokio_util::sync::CancellationToken::new(),
            }),
        });
        engine.spawn_reconnect_supervisor(reconnect_rx);
        Ok(engine)
    }

    /// 断链重连监督任务（FR-27）：串行收请求，每条交给一个引擎任务去退避重拨。
    ///
    /// 持 `Weak` 而不是 `Arc`：这个任务跑在引擎自己的任务表里，强引用会构成自我引用环、让引擎
    /// 永远回收不掉。升级失败即代表引擎已释放，退出即可。
    ///
    /// 子任务走 `inner.spawn` 而不是裸 `tokio::spawn`：只有前者登记在 `TaskTracker` 里，
    /// 引擎关闭时才回收得到（队友在 docs/50 §2.9 指出上一版漏了这点）。
    fn spawn_reconnect_supervisor(
        self: &Arc<Self>,
        mut requests: mpsc::UnboundedReceiver<ReconnectRequest>,
    ) {
        let weak = Arc::downgrade(self);
        let _ = self.inner.spawn(async move {
            while let Some(engine) = weak.upgrade() {
                if engine.inner.shutdown.load(Ordering::Relaxed) {
                    break;
                }
                // **不能裸等 `recv()`**：引擎关闭时没有任何人会 drop 发送端（`Inner` 自己
                // 持着 `reconnect_tx`），`recv()` 永不返回 ⇒ 本任务留在 `TaskTracker` 里，
                // `Engine::shutdown()` 的 `tasks.wait()` 会一直等下去。所以同时等关闭通知。
                let request = tokio::select! {
                    request = requests.recv() => request,
                    () = engine.inner.shutdown_notify.cancelled() => break,
                };
                let Some(request) = request else { break };
                let _ = engine
                    .inner
                    .spawn(reconnect_once(Arc::clone(&engine), request));
            }
        });
    }

    /// 本机节点描述。
    pub fn info(&self) -> NodeInfo {
        self.inner.local.clone()
    }

    /// QUIC 实际监听地址。
    pub fn local_addr(&self) -> std::net::SocketAddr {
        self.inner.listen_addr
    }

    /// 本机**对端可以直接填写**的候选地址（`ip:port`，IPv4 优先、顺序稳定；没有可用网卡时为空）。
    ///
    /// 与 [`Engine::local_addr`] 的分工是刻意分开的：那个是**监听**地址，`bind` 到通配地址时
    /// 它恒为 `0.0.0.0:58290`（诊断/状态条用得上，但对端填了必然连不上）；这个是**门牌号**。
    /// 两者不能互相替代 —— 桌面端曾把前者直接印给用户，手机抄过去连不上。
    ///
    /// 端口取自实际监听端口（`bind` 传 `:0` 时也就是系统分配的那个），不硬编码；
    /// 探测零依赖：`UdpSocket::connect()` 只做路由查表、不发包（见 `audiolink_net::local_addr`）。
    pub fn lan_addrs(&self) -> Vec<std::net::SocketAddr> {
        audiolink_net::reachable_endpoints(self.inner.listen_addr)
    }

    /// 订阅引擎事件。
    /// M3 多会话：一次给多台接收端同时开流（≥8 台也走这一条路径）。
    ///
    /// 采集是**引擎级共享**的：所有会话拿到的是同一串帧、同一套 seq / sample_index，
    /// 所以各接收端按同一 epoch 播放时的偏差不会被采集端偷偷加上去。
    /// 每台的结果各自返回 —— 一台失败不影响其它：调用方按设备逐条报错。
    pub async fn start_send_many(
        &self,
        peers: &[NodeId],
    ) -> Result<Vec<(NodeId, Result<(), AudioLinkError>)>, AudioLinkError> {
        let mut results = Vec::with_capacity(peers.len());
        for peer in peers {
            let (ready_tx, ready_rx) = oneshot::channel();
            let outcome = self
                .send_command(*peer, SessionCommand::StartSend(ready_tx))
                .await;
            let result = match outcome {
                Ok(()) => ready_rx
                    .await
                    .unwrap_or_else(|_| Err(AudioLinkError::bad_request("session task is gone"))),
                Err(error) => Err(error),
            };
            results.push((*peer, result));
        }
        Ok(results)
    }

    /// §7 同步组：创建临时组并把组基准广播给成员（发送方）。
    ///
    /// 返回组 ID。已有采集流时沿用其样本零点，成员各自换算到本机轴后排播 ——
    /// 这正是「组内 ±10 ms」的机制部分（偏差本身的测量用 tools/sync-measure）。
    pub async fn create_group(
        &self,
        members: &[NodeId],
        lead_ms: u32,
    ) -> Result<u32, AudioLinkError> {
        let unique: BTreeSet<NodeId> = members.iter().copied().collect();
        if unique.is_empty() {
            return Err(AudioLinkError::bad_request(
                "a group needs at least one member",
            ));
        }
        // §13 可选能力的内核兜底：向**不支持** §7 排播的成员建组，等于静默建一个不会同步的组
        // （对端要么忽略这条通知，要么按自己的时间轴走）。判定必须放在写账本与发帧**之前** ——
        // 拒绝要零副作用。
        let missing = members_without_group_epoch(&self.inner, &unique);
        if !missing.is_empty() {
            return Err(group_epoch_required_error(&missing));
        }
        let group_id = (random_u64() as u32).max(1);
        let epoch_id = random_u64().max(1);
        let epoch_local_us = self
            .inner
            .capture_hub
            .lock()
            .ok()
            .and_then(|slot| {
                slot.as_ref()
                    .filter(|hub| !hub.is_stopped())
                    .map(|hub| hub.sample_origin_us.load(Ordering::Acquire))
            })
            .filter(|origin| *origin != u64::MAX)
            .unwrap_or_else(now_monotonic_us);
        let epoch = EpochSchedule::new(epoch_id, epoch_local_us, lead_ms);
        {
            let mut table = self
                .inner
                .groups
                .lock()
                .map_err(|_| AudioLinkError::bad_request("group table poisoned"))?;
            table.insert(
                group_id,
                GroupState {
                    epoch,
                    lead_ms,
                    members: unique.clone(),
                },
            );
        }
        let payload = GroupCreatePayload {
            group_id,
            epoch_id,
            epoch_local_us,
            lead_ms,
            members: unique.iter().copied().collect(),
        };
        for member in &unique {
            self.send_command(
                *member,
                SessionCommand::SendGroupFrame(GroupFrame::Create(payload.clone())),
            )
            .await?;
        }
        let _ = self.inner.events.send(EngineEvent::GroupUpdated {
            group_id,
            epoch_id,
            members: u32::try_from(unique.len()).unwrap_or(u32::MAX),
        });
        Ok(group_id)
    }

    /// §7 同步组：成员动态加入（运行中的其它成员不受影响）。
    ///
    /// 新成员除了收到 JOIN，还会补一条 GROUP_EPOCH —— 它需要组基准才能排播。
    pub async fn join_group(&self, member: NodeId, group_id: u32) -> Result<(), AudioLinkError> {
        // 同一个兜底的**第二个入口**：动态加入也要给新成员补发 `GROUP_EPOCH`，所以同样要求它支持
        // §7 排播。位置在最前面 —— 拒绝必须发生在账本被改动（下面的 `members.insert`）之前。
        if agreed_caps_of(&self.inner, member) & Capabilities::GROUP_EPOCH == 0 {
            return Err(group_epoch_required_error(&[member]));
        }
        // **整份组基准都要复用**，包括 `epoch_local_us`：它是「样本序号 0 在发送端时钟上的时刻」，
        // 新成员拿它 + 自己的样本序号才换算得出正确的目标时刻。
        //
        // 第 61 轮修的真缺陷：这里原本只复用 `epoch_id`，`epoch_local_us` 却取了**当前时刻** ——
        // 于是新成员的目标时刻 = now + sample_index/48000 + lead，而 `sample_index` 是流开始以来累计的
        // （加入时已经是个大数），目标被推到未来好几秒。实测第 3 台在 4 s 里只写出 0.32 s 的音频，
        // 而 A、B 各 4 s —— 「加入了、也排播了，但几乎不出声」。
        let (epoch_id, epoch_local_us, lead_ms, count) = {
            let mut table = self
                .inner
                .groups
                .lock()
                .map_err(|_| AudioLinkError::bad_request("group table poisoned"))?;
            let state = table
                .get_mut(&group_id)
                .ok_or_else(|| AudioLinkError::bad_request("unknown group"))?;
            state.members.insert(member);
            let count = u32::try_from(state.members.len()).unwrap_or(u32::MAX);
            (
                state.epoch.epoch_id,
                state.epoch.epoch_local_us,
                state.lead_ms,
                count,
            )
        };
        self.send_group_frame(
            group_id,
            GroupFrame::Join(GroupJoinPayload { group_id, member }),
        )
        .await?;
        self.send_command(
            member,
            SessionCommand::AnnounceGroupEpoch(GroupEpochPayload {
                epoch_id,
                epoch_local_us,
                lead_ms,
            }),
        )
        .await?;
        let _ = self.inner.events.send(EngineEvent::GroupUpdated {
            group_id,
            epoch_id,
            members: count,
        });
        Ok(())
    }

    /// §7 同步组：成员退出（其余成员继续）。组空了就把账本条目删掉。
    pub async fn leave_group(&self, member: NodeId, group_id: u32) -> Result<(), AudioLinkError> {
        self.send_group_frame(
            group_id,
            GroupFrame::Leave(GroupLeavePayload { group_id, member }),
        )
        .await?;
        let (epoch_id, count) = {
            let mut table = self
                .inner
                .groups
                .lock()
                .map_err(|_| AudioLinkError::bad_request("group table poisoned"))?;
            let state = table
                .get_mut(&group_id)
                .ok_or_else(|| AudioLinkError::bad_request("unknown group"))?;
            state.members.remove(&member);
            let epoch_id = state.epoch.epoch_id;
            let count = u32::try_from(state.members.len()).unwrap_or(u32::MAX);
            if state.members.is_empty() {
                table.remove(&group_id);
            }
            (epoch_id, count)
        };
        let _ = self.inner.events.send(EngineEvent::GroupUpdated {
            group_id,
            epoch_id,
            members: count,
        });
        Ok(())
    }

    /// M4：引擎级混音器的累计观测（没有混音器时返回 None）。
    ///
    /// FR-27 判据 ⑨：重连 n 次后 `sources` 不得单调增长 —— 停止与让位都要把源号还回去，
    /// 否则反复重连会撞上 FR-12 的 8 路上限。
    pub fn mixer_stats(&self) -> Option<audiolink_audio::mixer::MixSnapshot> {
        let slot = self.inner.playout_mixer.lock().ok()?;
        let slot = slot.as_ref()?;
        let guard = slot.mixer.lock().ok()?;
        Some(guard.snapshot())
    }

    /// 同步组快照（组 ID 升序）。
    ///
    /// 成员的同步质量取自**每个会话自己的**时钟估计：所以这里先放掉组表锁再去查会话表，
    /// 避免「组表 ⇄ 对端表」两把锁被同时持有（那是最容易锁死的地方）。
    pub fn groups(&self) -> Vec<GroupSnapshot> {
        let raw: Vec<(u32, u64, u32, Vec<NodeId>)> = self
            .inner
            .groups
            .lock()
            .map(|table| {
                table
                    .iter()
                    .map(|(group_id, state)| {
                        (
                            *group_id,
                            state.epoch.epoch_id,
                            state.lead_ms,
                            state.members.iter().copied().collect(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();

        let peers = self
            .inner
            .peers
            .lock()
            .map(|table| table.clone())
            .unwrap_or_default();

        let mut list: Vec<GroupSnapshot> = raw
            .into_iter()
            .map(|(group_id, epoch_id, lead_ms, members)| GroupSnapshot {
                group_id,
                epoch_id,
                lead_ms,
                members: members
                    .into_iter()
                    .map(|id| {
                        let estimate = peers.get(&id).and_then(clock_estimate_of);
                        GroupMember {
                            id,
                            quality: estimate.map_or(ClockQuality::Poor, |value| value.quality),
                            offset_us: estimate.map(|value| value.offset_us),
                        }
                    })
                    .collect(),
            })
            .collect();
        list.sort_by_key(|snapshot| snapshot.group_id);
        list
    }

    /// 把一帧组管理消息发给组内全部成员。
    async fn send_group_frame(
        &self,
        group_id: u32,
        frame: GroupFrame,
    ) -> Result<(), AudioLinkError> {
        let members = {
            let table = self
                .inner
                .groups
                .lock()
                .map_err(|_| AudioLinkError::bad_request("group table poisoned"))?;
            table
                .get(&group_id)
                .map(|state| state.members.iter().copied().collect::<Vec<_>>())
                .unwrap_or_default()
        };
        for member in members {
            self.send_command(member, SessionCommand::SendGroupFrame(frame.clone()))
                .await?;
        }
        Ok(())
    }

    /// §4.1：向对端下发音量变更（发送方 →）。
    ///
    /// 音量状态在**接收端的播放侧**、每会话一份 —— 所以多会话时每台可以各自调音量，
    /// 而采样时间轴仍然共享（M3 交付物 1 的「每会话独立音量」）。
    pub async fn set_peer_gain(
        &self,
        peer: NodeId,
        gain: f32,
        ramp_ms: u32,
    ) -> Result<(), AudioLinkError> {
        let (reply, wait) = oneshot::channel();
        self.send_command(
            peer,
            SessionCommand::SetGain {
                gain,
                ramp_ms,
                reply,
            },
        )
        .await?;
        wait.await
            .map_err(|_| AudioLinkError::bad_request("session task is gone"))?
    }

    /// FR-12：设置**本机**对某台设备的播放增益（本地层，**一个字节都不发出去**）。
    ///
    /// # 与 [`Engine::set_peer_gain`] 的分工（方向相反，别混用）
    ///
    /// - `set_peer_gain`：发送方 → 对端，让**对端**调它播放**本机音频**的音量（§4.1 的 `SET_GAIN`，走网络）；
    /// - 本函数：本机再叠一层「**我**听这台设备的音量」，只影响本机混音，不发帧。
    ///
    /// 两者合成是**相乘**（最终 = 本地 × 对端下发）—— 见 [`crate::gain::combine_local_and_remote`]。
    ///
    /// # 为什么没有会话也成功
    ///
    /// 用户是在设备列表上给「**这台设备**」设音量，而不是给「当前这一刻的流」设音量：
    /// 还没开流、甚至本机是发送端时也该设得进去（值在下次开流时自然生效）。
    /// 参数非法（NaN / 负数 / 超 2.0）则当场拒绝 —— 与对端下发那条路径同一套判据。
    ///
    /// 返回设置后的**目标值**（千分点），便于调用方直接回显。
    pub fn set_local_peer_gain(&self, peer: NodeId, gain: f32) -> Result<u32, AudioLinkError> {
        let target = gain_x1000_from_f32(gain)
            .map_err(|error| AudioLinkError::bad_request_owned(format!("invalid gain: {error}")))?;
        let state = self.inner.local_gain_state(peer);
        let mut guard = state.lock().unwrap_or_else(|error| error.into_inner());
        guard
            .set_target(target, LOCAL_GAIN_RAMP_MS, LOCAL_GAIN_FRAME_MS)
            .map_err(|error| AudioLinkError::bad_request_owned(format!("invalid gain: {error}")))?;
        Ok(guard.target_x1000())
    }

    /// FR-12：读回本机对该设备的本地增益（千分点目标值）。
    ///
    /// `None` = 用户**从没设过**（等价 1.0，但如实区分「没设过」与「设成了 1.0」——
    /// 界面据此决定要不要给这台设备的滑块打「已调整」标记）。
    ///
    /// 返回**整数千分点**而不是浮点，与内核内部口径一致（`gain.rs` 的说明：浮点会让
    /// 「有没有变化」不可复现），也正好是界面滑块的离散取值（0–2000）。
    pub fn local_peer_gain(&self, peer: NodeId) -> Option<u32> {
        // 先取出 Arc 再放表锁：状态机自己的锁与表锁不嵌套，谁都不会等谁。
        let state = {
            let table = self
                .inner
                .local_gains
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            Arc::clone(table.get(&peer)?)
        };
        Some(
            state
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .target_x1000(),
        )
    }

    fn session_handle(&self, peer: NodeId) -> Result<Arc<PeerSession>, AudioLinkError> {
        self.inner
            .peers
            .lock()
            .ok()
            .and_then(|peers| peers.get(&peer).cloned())
            .ok_or_else(|| AudioLinkError::no_peer("unknown peer"))
    }

    /// 读取某个已连接对端通道当前的抖动策略记录（未连接 → `None`）。
    pub fn peer_jitter_policy(&self, peer: NodeId) -> Option<PeerJitterPolicy> {
        let session = self.session_handle(peer).ok()?;
        session.jitter_policy.lock().ok().map(|policy| *policy)
    }

    /// 本地修改某个对端通道的接收抖动上限（`120` = 延迟优先，`250` = 稳定优先）。
    ///
    /// 只影响目标 peer 的当前会话：更新该通道的共享原子量（会话循环与播放线程下一拍读取，
    /// 立即生效，不重启引擎、不影响其他设备），`rev += 1`、`origin = 本机 NodeId`，
    /// 并通过 `SET_JITTER_POLICY` 同步到对端。对端未连接时返回明确错误（持久化由桥接/宿主层
    /// 负责，并在下次连接后通过 [`Engine::apply_peer_jitter_policy`] 恢复并发送）。
    pub async fn set_peer_jitter_max_ms(
        &self,
        peer: NodeId,
        jitter_max_ms: u32,
    ) -> Result<PeerJitterPolicy, AudioLinkError> {
        validate_jitter_max_ms(jitter_max_ms)?;
        let session = self.session_handle(peer)?;
        let policy = {
            let mut guard = session
                .jitter_policy
                .lock()
                .map_err(|_| AudioLinkError::bad_request("peer jitter policy poisoned"))?;
            if guard.jitter_max_ms == jitter_max_ms {
                return Ok(*guard);
            }
            let next = PeerJitterPolicy {
                jitter_max_ms,
                rev: guard.rev.saturating_add(1),
                origin: Some(self.inner.local.id),
            };
            *guard = next;
            session
                .jitter_max_ms
                .store(jitter_max_ms, Ordering::Relaxed);
            next
        };
        let snapshot = session.snapshot();
        let _ = self
            .inner
            .events
            .send(EngineEvent::PeerUpdated(Box::new(snapshot)));
        self.send_jitter_policy(peer, jitter_policy_payload(&policy)?)
            .await?;
        Ok(policy)
    }

    /// 把宿主持久化的抖动策略记录恢复到某个已连接对端通道。
    ///
    /// 恢复本身不改 `rev`/`origin`；只有持久化记录按 LWW **严格新于**会话当前记录时才采纳、
    /// 立即应用到该通道并发送一次同步帧；否则保持当前记录（若远端同步先到，返回当前记录供宿主
    /// 覆盖旧盘），相等时不重发，避免每次轮询形成消息风暴。对端未连接时返回明确错误。
    pub async fn apply_peer_jitter_policy(
        &self,
        peer: NodeId,
        saved: PeerJitterPolicy,
    ) -> Result<PeerJitterPolicy, AudioLinkError> {
        validate_jitter_max_ms(saved.jitter_max_ms)?;
        let session = self.session_handle(peer)?;
        let (policy, announce) = {
            let mut guard = session
                .jitter_policy
                .lock()
                .map_err(|_| AudioLinkError::bad_request("peer jitter policy poisoned"))?;
            if jitter_policy_is_newer(&saved, &guard) {
                *guard = saved;
                session
                    .jitter_max_ms
                    .store(saved.jitter_max_ms, Ordering::Relaxed);
                (saved, true)
            } else {
                (*guard, false)
            }
        };
        if !announce {
            return Ok(policy);
        }
        let snapshot = session.snapshot();
        let _ = self
            .inner
            .events
            .send(EngineEvent::PeerUpdated(Box::new(snapshot)));
        self.send_jitter_policy(peer, jitter_policy_payload(&policy)?)
            .await?;
        Ok(policy)
    }

    async fn send_jitter_policy(
        &self,
        peer: NodeId,
        payload: SetJitterPolicyPayload,
    ) -> Result<(), AudioLinkError> {
        let (reply, wait) = oneshot::channel();
        self.send_command(peer, SessionCommand::SetJitterPolicy { payload, reply })
            .await?;
        wait.await
            .map_err(|_| AudioLinkError::bad_request("session task is gone"))?
    }

    /// §7 同步组：向某个对端广播组基准（发送方 → `GROUP_EPOCH`）。
    ///
    /// `epoch_local_us` 取本机 `now_monotonic_us()`；接收端用各自的时钟偏移换算到本机轴后排播，
    /// 因此两台接收端会在**同一个组时刻**起播 —— 这正是「组内 ±10 ms」的定义。
    pub async fn announce_group_epoch(
        &self,
        peer: NodeId,
        epoch_id: u64,
        lead_ms: u32,
    ) -> Result<(), AudioLinkError> {
        let payload = GroupEpochPayload {
            epoch_id,
            epoch_local_us: now_monotonic_us(),
            lead_ms,
        };
        self.send_command(peer, SessionCommand::AnnounceGroupEpoch(payload))
            .await
    }

    /// M4 共同基准的当前值（本端单调 µs）；`None` = 本机没有采集枢纽，`i64::MIN` = 有枢纽但还没收到广播。
    ///
    /// 为什么要把它暴露出来：`broadcast_epoch` 那条链路（接收端广播 → 各发送端对齐编号）此前
    /// **没有任何当场可读的观测点** —— 对齐与否只体现在事后混音音频的编号对不对得上，验收只能靠听。
    /// 有了它，回环测试可以直接断言「广播前两端都是未对齐、广播后两端是同一个原点」。
    pub fn capture_epoch_us(&self) -> Option<i64> {
        let hub = self.inner.capture_hub.lock().ok()?.clone()?;
        Some(hub.epoch_us_value())
    }

    /// M4 共同基准：本机作为**接收端**（混音方），把所有发送端共用的时间原点广播出去。
    ///
    /// 与 [`Engine::announce_group_epoch`]（发送端指定、接收端排播）是**反方向**的：
    /// 「同一发送端 → 多台接收端」用 `0x43` 对齐；「多台发送端 → 一台接收端混音」只能由接收端
    /// 广播基准（`0x44`），否则两个发送端各自从启流瞬间编号，接收端按编号混音就错着几十毫秒。
    ///
    /// `epoch_local_us` 取**本机**单调时刻加 `lead_ms` 的余量：各发送端要等这个时刻到点才开始编号，
    /// 所以提前量是它们的准备时间。返回成功发出的会话数。
    pub async fn broadcast_epoch(&self, lead_ms: u32) -> Result<u32, AudioLinkError> {
        let peers: Vec<NodeId> = {
            let table = self
                .inner
                .peers
                .lock()
                .map_err(|_| AudioLinkError::bad_request("peer table poisoned"))?;
            table.keys().copied().collect()
        };
        if peers.is_empty() {
            return Err(AudioLinkError::bad_request("no connected peer to align"));
        }
        let payload = GroupEpochPayload {
            epoch_id: random_u64().max(1),
            epoch_local_us: now_monotonic_us().saturating_add(u64::from(lead_ms) * 1000),
            lead_ms,
        };
        let mut sent = 0u32;
        for peer in peers {
            self.send_command(peer, SessionCommand::BroadcastReceiverEpoch(payload))
                .await?;
            sent = sent.saturating_add(1);
        }
        Ok(sent)
    }

    /// §7 预约播放：给某个接收侧会话设置组基准（`None` = 回到本地游标排播）。
    ///
    /// 发送端在 `GROUP_EPOCH` 里给出 epoch 与提前量后由上层调用；只有本机是接收端
    /// （配了播放输出）时才真正生效。生效后起播时刻不再由「队列攒够」决定，而由 epoch 决定；
    /// 首次排播会发一条 [`EngineEvent::PlayoutScheduled`] 作为验收时间线。
    pub async fn schedule_playout(
        &self,
        peer: NodeId,
        schedule: Option<EpochSchedule>,
    ) -> Result<(), AudioLinkError> {
        let (reply, wait) = oneshot::channel();
        self.send_command(peer, SessionCommand::SchedulePlayout { schedule, reply })
            .await?;
        wait.await
            .map_err(|_| AudioLinkError::bad_request("session task is gone"))?
    }

    pub fn subscribe(&self) -> broadcast::Receiver<EngineEvent> {
        self.inner.events.subscribe()
    }

    /// 已连接对端快照。
    /// M4 观测：每路流「最近一帧的编号 ↔ 到达时刻」。
    ///
    /// 与 [`Engine::broadcast_epoch`] 配套：一个负责让两路对齐，一个负责**证明**它对齐了。
    pub fn stream_axes(&self) -> Vec<StreamAxis> {
        let Ok(table) = self.inner.peers.lock() else {
            return Vec::new();
        };
        let mut axes: Vec<StreamAxis> = table
            .values()
            .map(|session| {
                let packed = session.rx_axis.load(Ordering::Relaxed);
                StreamAxis {
                    peer: session.id,
                    sample_index: if packed == u64::MAX {
                        None
                    } else {
                        Some(packed as u32)
                    },
                    at_ms: (packed >> 32) as u32,
                }
            })
            .collect();
        axes.sort_by_key(|axis| axis.peer);
        axes
    }

    /// 本端单调时钟（毫秒）。给「用同一个 now 比较两路编号」用（见 [`StreamAxis::index_at`]）。
    pub fn monotonic_ms(&self) -> u32 {
        u32::try_from(now_monotonic_us() / 1000).unwrap_or(u32::MAX)
    }

    pub fn peers(&self) -> Vec<PeerStatus> {
        self.inner
            .peers
            .lock()
            .map(|peers| peers.values().map(|p| p.snapshot()).collect())
            .unwrap_or_default()
    }

    /// 指定对端**本条流协商生效**的 Opus 帧长（ms）；`None` = 还没开流 / 还没协商 / 对端不存在。
    ///
    /// # 契约（帧长联动）
    ///
    /// 本端作为**接收端**时，这个值由发送端 `OPEN_STREAM.codec_prefs` 里的第一个 `Opus` 项
    /// 决定，接收端跟随它解码；非法 / 缺失时回退本地档。本端作为**发送端**时它恒为 `None`
    /// —— 发送方向永远用本地 `EngineConfig.codec`（采集是引擎级共享的，见 `start_send_pipeline`）。
    ///
    /// # 为什么不放进 `PeerStatus`
    ///
    /// `PeerStatus` 是**所有字段都 pub** 的结构体，外部（desktop 侧）用它做测试夹具的结构体字面量；
    /// 加字段会让那些字面量编译失败，而帧长联动不该强迫外壳改一行代码。这个值只对
    /// 「接收端的这一路流」有意义，做成**按 peer 查询**的访问器反而更贴合它的语义。
    ///
    /// 界面上它是「协商到底生效了没有」的唯一直接读数：帧长不一致的典型症状是听感发闷/断续
    /// 而遥测全绿，光看 `telemetry.frame_ms`（本端**本地**档位）分辨不出来。
    pub fn negotiated_frame_ms(&self, peer: NodeId) -> Option<u8> {
        self.inner
            .peers
            .lock()
            .ok()?
            .get(&peer)
            .and_then(|session| session.negotiated_frame_ms())
    }

    /// 指定对端**当前表项**的会话世代号；对端不存在 → `None`。
    ///
    /// 用途只有一个：让外壳分辨「这条会话还是不是我当初推流的那一条」。对端进程被杀后
    /// 立刻重连时，新连接以同一身份**原位顶替**旧表项（peer 不消失、无断开事件），
    /// 而旧会话上的推流已随旧任务死亡 —— 记下推流开始时的世代号、之后每次快照比对一次，
    /// 变了就说明那条推流已经死了，阴影标记必须作废。
    ///
    /// # 为什么不放进 `PeerStatus`
    ///
    /// 与 [`Self::negotiated_frame_ms`] 同一纪律：`PeerStatus` 是全 pub 字面量结构体，
    /// 外壳测试夹具直接构造它，加字段会打破那些字面量；世代号只对「是否正在推流」的
    /// 判定有意义，按 peer 查询的访问器更贴合语义。
    pub fn session_generation(&self, peer: NodeId) -> Option<u64> {
        self.inner
            .peers
            .lock()
            .ok()?
            .get(&peer)
            .map(|session| session.generation)
    }

    /// 指定对端的遥测（**本机视角**：本机聚合的 1 Hz 快照，含本机算出的时钟估计）。
    pub fn telemetry(&self, peer: NodeId) -> Option<StreamStats> {
        let peers = self.inner.peers.lock().ok()?;
        let telemetry = peers.get(&peer)?.telemetry.lock().ok()?;
        Some(telemetry.snapshot())
    }

    /// **降档主动丢帧**的累计拍数（本机视角，按 `peer` 隔离）；对端不存在 → `None`。
    ///
    /// 与 [`Self::telemetry`] 快照里的 `late_drops` 是两个口径（第 85 轮拆分）：
    /// `late_drops` = 帧到得太晚、来不及播（网络 / 调度质量问题）；本计数 = 抖动深度降档那一拍
    /// 控制器主动丢最旧帧换更低延迟（`PlayoutDepthAction::DropOldest`，设计上每次降档必现）。
    ///
    /// **为什么不在 `StreamStats` 里**：那是 1 Hz `STREAM_STATS` 的 postcard 载荷，字段顺序即
    /// wire 顺序，解码端拒绝尾随字节 —— 追加字段会打断旧版本节点（§13 兼容）。所以它是
    /// **进程内可读**的观测口径：同进程的 soak-runner 靠它把「主动丢帧」与「真迟到」分开报告。
    pub fn depth_drops(&self, peer: NodeId) -> Option<u32> {
        let peers = self.inner.peers.lock().ok()?;
        let telemetry = peers.get(&peer)?.telemetry.lock().ok()?;
        Some(telemetry.depth_drops())
    }

    /// `underruns` 三个独立写入源的分量账（本机视角，按 `peer` 隔离）；对端不存在 → `None`。
    ///
    /// docs/73 §2 的 P0 诊断口径：A 线播放节拍超时 / B 线满队列拒收 / C 线游标追赶分开计数，
    /// 现场直接给出各自份额，不再凭聚合值反推机制（v1 的教训，见 docs/73 §3）。
    ///
    /// **为什么不在 `StreamStats` 里**：同 [`Self::depth_drops`]，那是冻结的 wire 载荷。
    pub fn underrun_breakdown(&self, peer: NodeId) -> Option<UnderrunBreakdown> {
        let peers = self.inner.peers.lock().ok()?;
        let telemetry = peers.get(&peer)?.telemetry.lock().ok()?;
        Some(telemetry.underrun_breakdown())
    }

    /// **连续静音**（「长断音」）统计快照（本机视角，按 `peer` 隔离）；对端不存在 → `None`。
    ///
    /// 回答的是「最长连续静音多久、此刻是否正在静音」—— 累计计数（`underruns` / `plc_count`）
    /// 推不出这个量：静音总占比 1% 可能是一次 600 ms 的断音，也可能是 30 个听不出来的散拍
    /// （`docs/22-m2-soak-runner.md` §11.5 的遗留）。
    ///
    /// **为什么不在 `StreamStats` 里**：同 [`Self::depth_drops`]，那是冻结的 wire 载荷。
    pub fn silence_report(&self, peer: NodeId) -> Option<SilenceSnapshot> {
        let peers = self.inner.peers.lock().ok()?;
        let telemetry = peers.get(&peer)?.telemetry.lock().ok()?;
        Some(telemetry.silence())
    }

    /// §6 的当前时钟估计；`None` = 对端不存在，或**有效样本 < 8 尚未收敛**。
    ///
    /// 绝不返回「样本不足但看起来像真的」的偏移：调用方拿到 `None` 就该明确呈现「未收敛/未测」。
    /// 跨机端到端延迟靠它把本机时刻换算到对端时基：
    /// `e2e = 本地出声时刻 − (对端采集时刻 + offset_us)`（`docs/10-handoff.md` §4.2）。
    pub fn clock_estimate(&self, peer: NodeId) -> Option<ClockEstimate> {
        let peers = self.inner.peers.lock().ok()?;
        let clock = peers.get(&peer)?.clock.lock().ok()?;
        clock.estimate()
    }

    /// 对端最近一次 1 Hz `STREAM_STATS` 快照（**对端视角**；本机视角见 [`Engine::telemetry`]）。
    ///
    /// 从未收到过对端的 `STREAM_STATS` 时返回 `None` —— 消费方必须能区分「对端没发」与
    /// 「对端发了但值就是 0」，否则会把「没测到」呈现成「测到了 0」。
    ///
    /// 按 `peer` 隔离：每个会话各存自己那份最近快照（`EngineEvent::Telemetry` 不带对端 id，
    /// 多对端时它无法区分来源，所以存储必须按 peer 分开 —— 见契约 §5 的已知局限）。
    pub fn peer_stats(&self, peer: NodeId) -> Option<StreamStats> {
        let peers = self.inner.peers.lock().ok()?;
        let session = peers.get(&peer)?;
        session.peer_stats.lock().ok()?.map(|(stats, _)| stats)
    }

    /// 指定对端的新鲜反馈；过期与尚未上报都返回 None，不能冒充零丢包。
    pub fn fresh_peer_stats(&self, peer: NodeId, max_age: Duration) -> Option<StreamStats> {
        let peers = self.inner.peers.lock().ok()?;
        let session = peers.get(&peer)?;
        session
            .peer_stats
            .lock()
            .ok()?
            .filter(|(_, at)| at.elapsed() < max_age)
            .map(|(stats, _)| stats)
    }

    /// §6 探针收发计数 + RTT 分位数（对端不存在 → `None`；会话刚建立 → 全 0 / 分位数 `None`）。
    pub fn clock_probe_stats(&self, peer: NodeId) -> Option<ClockProbeStats> {
        let peers = self.inner.peers.lock().ok()?;
        let clock = peers.get(&peer)?.clock.lock().ok()?;
        Some(clock.stats())
    }

    /// 启动入站接受循环。
    ///
    /// **启动失败必须可见**（2026-09-18 真机定位）：上一版把 `Inner::spawn` 的错误用
    /// `.unwrap_or_else(|_| tokio::spawn(async {}))` 静默换成一个**空任务** —— 一旦引擎的
    /// `shutdown` 标志已置真（或别的原因让 spawn 失败），接受循环就永久空转，
    /// 而症状是「端口在监听、TLS 握手能完成、却永远没有人 accept」，日志里**一行都不留**。
    /// 现在失败会打 `error!`，并让调用方看到它仍然拿到了一个（空的）句柄。
    pub fn spawn_accept_loop(self: &Arc<Self>) -> tokio::task::JoinHandle<()> {
        let inner = Arc::clone(&self.inner);
        let spawned = self.inner.spawn(async move {
            while let Some(result) = inner
                .shutdown_notify
                .run_until_cancelled(inner.endpoint.accept())
                .await
            {
                match result {
                    Ok(connection) => {
                        let inner = Arc::clone(&inner);
                        let addr = connection.remote_addr();
                        let peer_id = match connection.peer_id() {
                            Ok(peer_id) => peer_id,
                            Err(error) => {
                                tracing::warn!("inbound without cert: {}", error.context());
                                continue;
                            }
                        };
                        // 可观测性（2026-09-18 真机定位的真缺陷）：这一行之前**不存在**，
                        // 于是「入站连接到底有没有被受理」在日志里无法区分 —— 空转的接受循环
                        // 与正常工作的接受循环长得一模一样。任何入站会话问题的排查都要先看它。
                        tracing::info!(
                            addr = %addr,
                            peer = %peer_id.short(),
                            "受理入站连接（Responder 会话即将建立）"
                        );
                        let (session, commands) = create_session(&inner, peer_id, addr, false);
                        let _ = inner.spawn(run_session(
                            Arc::clone(&inner),
                            connection,
                            session,
                            commands,
                            Role::Responder,
                            None,
                        ));
                    }
                    Err(error) => {
                        if inner.shutdown.load(Ordering::Relaxed) {
                            return;
                        }
                        tracing::warn!("accept failed: {}", error.context());
                    }
                }
            }
        });
        match spawned {
            Ok(handle) => handle,
            Err(error) => {
                tracing::error!(
                    context = error.context(),
                    "入站接受循环未能启动：本机不会受理任何入站连接"
                );
                tokio::spawn(async {})
            }
        }
    }

    /// 接收模式与接受循环互斥。只拒绝入站握手，不为旧广播地址上的重拨创建会话。
    pub fn refuse_incoming(&self) {
        let inner = Arc::clone(&self.inner);
        let _ = self
            .inner
            .spawn(async move { inner.endpoint.refuse_incoming().await });
    }

    /// 主动连接（`docs/03-protocol.md` §5）：QUIC + 握手。
    ///
    /// 成功返回对端身份。无认证之后**连接成功即握手完成**（`HELLO` / `HELLO_ACK` 一次往返），
    /// 没有后续的 PIN 提交或挑战应答要推进。
    pub async fn connect(
        self: &Arc<Self>,
        addr: std::net::SocketAddr,
    ) -> Result<NodeId, AudioLinkError> {
        let engine = Arc::clone(self);
        self.inner
            .spawn(async move { engine.connect_inner(addr).await })?
            .await
            .map_err(|_| AudioLinkError::bad_request("connect task ended unexpectedly"))?
    }

    async fn connect_inner(
        self: &Arc<Self>,
        addr: std::net::SocketAddr,
    ) -> Result<NodeId, AudioLinkError> {
        let connection = self
            .inner
            .shutdown_notify
            .run_until_cancelled(self.inner.endpoint.connect(addr, "audiolink"))
            .await
            .ok_or_else(|| AudioLinkError::bad_request("engine is stopping or stopped"))?
            .map_err(|e| net_error(&e))?;
        let peer_id = connection.peer_id().map_err(|e| net_error(&e))?;

        // 同一个地址重复 connect 必须挡住：会话表按 `NodeId` 键，新会话会**覆盖**旧表项，
        // 而旧会话任务仍在后台跑着收数据报 —— 那条会话从此再也无法被 UI 触达（关不掉、看不到），
        // 变成一条静默泄漏的后台任务。宁可明确回 1009 BUSY，让 UI 提示「已在连接中」。
        let duplicate = self
            .inner
            .peers
            .lock()
            .map(|peers| peers.values().any(|session| session.addr == addr))
            .unwrap_or(false);
        if duplicate {
            connection.close(0, "duplicate connect");
            return Err(AudioLinkError::busy(
                "a session to this address already exists",
            ));
        }

        let (session, commands) = create_session(&self.inner, peer_id, addr, true);

        let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
        self.inner.spawn(run_session(
            Arc::clone(&self.inner),
            connection,
            session,
            commands,
            Role::Initiator,
            Some(ready_tx),
        ))?;

        // 外层再设一道超时：会话任务自己也有握手死线，但任务若在建立控制流时卡住，
        // 这道兜底能保证 `connect()` 一定会返回，而不是让 UI 永久转圈。
        match tokio::time::timeout(Duration::from_secs(15), ready_rx).await {
            Ok(Ok(Ok(()))) => Ok(peer_id),
            Ok(Ok(Err(error))) => Err(error),
            Ok(Err(_)) => Err(AudioLinkError::bad_request(
                "session task ended before the handshake finished",
            )),
            Err(_) => Err(AudioLinkError::bad_request("connect timed out")),
        }
    }

    /// 向已连接对端开流（发送方向）。
    /// 等采集设备与编码器初始化、OPEN_STREAM 写出后返回；不代表对端已开始播放。
    pub async fn start_send(&self, peer: NodeId) -> Result<(), AudioLinkError> {
        self.start_send_on(self.session_handle(peer)?).await
    }

    /// 自动广播只向指定代次的入站会话开流。取到句柄后直接使用它的命令通道，
    /// 避免同一设备重连时，旧请求和新请求都给新会话发送 OPEN_STREAM。
    pub async fn start_broadcast(&self, generation: u64) -> Result<(), AudioLinkError> {
        let session = self
            .inner
            .peers
            .lock()
            .map_err(|_| AudioLinkError::bad_request("peer table poisoned"))?
            .values()
            .find(|s| s.generation == generation && !s.initiated_locally)
            .cloned()
            .ok_or_else(|| AudioLinkError::no_peer("receiver session has ended"))?;
        if !session.state.lock().is_ok_and(|state| state.is_streaming()) {
            return Err(AudioLinkError::no_peer("receiver session is not ready"));
        }
        self.start_send_on(session).await
    }

    async fn start_send_on(&self, session: Arc<PeerSession>) -> Result<(), AudioLinkError> {
        let (ready_tx, ready_rx) = oneshot::channel();
        self.send_to_session(&session, SessionCommand::StartSend(ready_tx))
            .await?;
        ready_rx.await.map_err(|_| {
            AudioLinkError::bad_request("session ended or is not ready to start capture")
        })?
    }

    /// 关闭与对端的流（保留连接与信任）。
    pub async fn stop_send(&self, peer: NodeId) -> Result<(), AudioLinkError> {
        self.send_command(
            peer,
            SessionCommand::CloseStream {
                reason: "user stop".to_string(),
            },
        )
        .await
    }

    /// 断开与某台设备的会话（无认证后这是「断开某设备」的唯一入口）。
    ///
    /// # 对端会看到什么（别承诺做不到的事）
    ///
    /// 本机结束会话、连接随之关闭，对端按**链路丢失**处理。因此**不能**保证「对方从此安静」：
    /// 若对端是**发起方且正在推流**，它有自己的 FR-27 重拨逻辑（判据见 `report_peer_gone`），
    /// 会重新连回来 —— 无认证之后它会直接连上，本端没有「拒绝它再连」的手段。
    ///
    /// 幂等：没有这条会话时返回 `Ok(false)`（调用方的意图「现在别连着」已成立）——
    /// UI 不必先查会话表。
    pub async fn disconnect(&self, peer: NodeId) -> Result<bool, AudioLinkError> {
        let existing = self
            .inner
            .peers
            .lock()
            .ok()
            .and_then(|peers| peers.get(&peer).cloned());
        let Some(session) = existing else {
            return Ok(false);
        };
        // **先请会话任务收尾（停流、让出播放 owner），再摘表并广播 `PeerDisconnected`** ——
        // UI 从事件里读到「断开」时，那条连接的资源已经在回收路上了。
        let _ = session.commands.send(SessionCommand::Shutdown).await;
        drop_session(&self.inner, &session, "local disconnect");
        Ok(true)
    }

    /// 关闭引擎（幂等），等待接受/连接/会话任务、音频线程和 UDP 套接字释放。
    /// 返回后同端口可立即重启，保留旧 Engine 句柄不会继续占用端口。
    pub async fn shutdown(&self) {
        let tasks = {
            let tasks = self.inner.tasks.lock().unwrap_or_else(|e| e.into_inner());
            self.inner.shutdown.store(true, Ordering::Relaxed);
            // 同时唤醒尚未进入会话表的握手、重连监督和退避等待。
            self.inner.shutdown_notify.cancel();
            tasks.close();
            tasks.clone()
        };

        let sessions: Vec<Arc<PeerSession>> = self
            .inner
            .peers
            .lock()
            .map(|peers| peers.values().cloned().collect())
            .unwrap_or_default();
        for session in sessions {
            let _ = session.commands.try_send(SessionCommand::Shutdown);
        }

        self.inner.endpoint.close(0, "engine shutdown");
        tasks.wait().await;
        if let Ok(mut peers) = self.inner.peers.lock() {
            peers.clear();
        }
        self.inner.endpoint.shutdown().await;
    }

    async fn send_command(
        &self,
        peer: NodeId,
        command: SessionCommand,
    ) -> Result<(), AudioLinkError> {
        let session = self.session_handle(peer)?;
        self.send_to_session(&session, command).await
    }

    async fn send_to_session(
        &self,
        session: &PeerSession,
        command: SessionCommand,
    ) -> Result<(), AudioLinkError> {
        if self.inner.shutdown.load(Ordering::Relaxed) {
            return Err(AudioLinkError::bad_request("engine is stopping or stopped"));
        }
        session
            .commands
            .send(command)
            .await
            .map_err(|_| AudioLinkError::bad_request("session task is gone"))
    }
}

// ---------------------------------------------------------------------------
// 错误映射（契约 §2.3：在 engine 边界收敛为 AudioLinkError）
// ---------------------------------------------------------------------------

fn net_error(error: &NetError) -> AudioLinkError {
    AudioLinkError::owned(error.code(), error.context().to_string())
}

fn audio_error(error: &AudioError) -> AudioLinkError {
    AudioLinkError::owned(error.code(), error.context().to_string())
}

fn identity_error(error: &IdentityError) -> AudioLinkError {
    AudioLinkError::owned(error.code(), error.context().to_string())
}

// ---------------------------------------------------------------------------
// 会话驱动
// ---------------------------------------------------------------------------

/// 会话任务：**握手阶段 + 会话阶段**合成一个任务。
///
/// 会话任务从第一帧 `HELLO` 起就同时监听控制流与命令通道（会话期的指令走同一个通道）；
/// [`Engine::connect`] 通过 `ready` 一次性拿到「握手成了没有」的结果。
async fn run_session(
    inner: Arc<Inner>,
    connection: Connection,
    session: Arc<PeerSession>,
    mut commands: mpsc::Receiver<SessionCommand>,
    role: Role,
    ready: Option<tokio::sync::oneshot::Sender<Result<(), AudioLinkError>>>,
) {
    let peer_id = session.id;
    let mut ready = ready;
    // 本地档位（发送方向**永远**用它；接收方向只借用它的其余参数，帧长跟随对端）。
    let codec = inner.config.codec;
    // 本条流的**有效帧长**（接收方向）。
    //
    // # 契约（帧长联动）
    //
    // 发送方向永远用本地 `codec` —— 采集是引擎级共享的，同一引擎内所有会话必须同帧长
    // （见 `start_send_pipeline` 的校验），所以本端推流时不跟随对端。
    // 接收方向则**跟随发送端**：`OPEN_STREAM.codec_prefs` 里第一个 `Opus` 项的 `frame_ms`
    // 就是本条流真实使用的帧长，协商结果写回这里。
    //
    // 为什么这是必须的：解码器、掩盖器、PCM 缓冲长度、重排窗口周期全都由帧长派生。
    // 一端 10 ms、另一端 20 ms 时，每个真实包对解码器来说都「不是它期望的那一帧」，
    // 会被当作 PLC 掩盖 —— 链路上一切正常（会话 Streaming、包也在到），**只有听感是坏的**。
    // 这是「发闷 / 断续且不报错」的根本原因。
    //

    // **状态机的起点**：会话任务开始跑，就代表「连接已发起（本端是发起方）」或
    // 「入站连接已被接受（本端是应答方）」。
    //
    // 缺了这一步，`SessionMachine` 会永远停在 `Idle`：`mark_streaming` 里的 `HandshakeOk`
    // 从 `Idle` 是**非法迁移**（迁移表只认 `Handshaking → Streaming`），于是 `handshakes` /
    // `reconnects` / `degradations` 三个计数**全是死的**，UI 看到的「状态」只是
    // `set_state` 写的快照字段，与状态机彻底脱钩。
    //
    // 审计 §2.6-④ 的「重连没有回执」有一半就来自这里：`ReconnectOk` 只在 `Reconnecting` 上
    // 合法，而这条会话的状态机从来没能离开 `Idle`。
    session.apply(match &role {
        Role::Initiator => SessionEvent::ConnectRequested,
        Role::Responder => SessionEvent::AcceptedInbound,
    });

    // §6：控制流 #0 的获取在**服务端**是 `accept_bi()` —— 对端必须先往 #0 写第一个字节
    // （QUIC 的 `open_bi()` 是惰性的，见 `audiolink-net::Connection::open_control` 的文档）。
    // 而纯数据报的测量客户端（`audiolink-tools` 的 `latency-probe`）**永远不会**开控制流。
    // 所以这一步绝不能挡在「应答时钟探测」前面：那样会话任务会卡在这里，一个探测都答不了，
    // 真机验收量「PC→手机网络 RTT」的路就断了。两者必须**并行等**。
    let mut opening = Box::pin(connection.open_control());

    let mut rx_buf = vec![0u8; DATAGRAM_MAX_LEN];
    // 握手死线：按 handshake_timeout（默认 10 s）回收半开连接。
    // 无认证之后握手只有 `HELLO` / `HELLO_ACK` 一次往返（机器时间），10 s 绰绰有余。
    let deadline = tokio::time::Instant::now() + inner.config.handshake_timeout;
    // 握手死线到点、但这条连接已经在应答时钟探测时，死线不再收回连接（测量连接专用，见下）。
    let mut serving_probes = false;
    let mut probes_answered: u64 = 0;

    // ---- 阶段零：拿到控制流之前，只做一件事 —— 应答 §6 的时钟探测 ----
    let mut control = loop {
        tokio::select! {
            command = commands.recv() => {
                match command {
                    Some(SessionCommand::Shutdown) | None => {
                        finish_ready(&mut ready, Err(AudioLinkError::bad_request("cancelled by local side")));


                        drop_session(&inner, &session, "shutdown before the control stream");
                        return;
                    }
                    // 握手还没开始，其余指令（开流、增益…）都要等控制流起来之后才轮得到。
                    _ => {}
                }
            }

            opened = &mut opening => {
                match opened {
                    Ok(control) => break control,
                    Err(error) => {
                        let error = net_error(&error);
                        finish_ready(&mut ready, Err(error.clone()));
                        drop_session(&inner, &session, error.context());
                        return;
                    }
                }
            }

            // §6：应答 CLOCK_PROBE **不依赖 §5 会话状态** —— 阶段零（连控制流都还没有）就在回包。
            //
            // 为什么必须这样：`audiolink-tools` 的 `latency-probe`（M0 交付物、
            // `docs/05-roadmap.md` M1 验收点名的跨机测量手段）只用数据报、不跑 §5 握手。
            //
            // 安全口径（Lead 已认可）：这里不额外要求 §5 认证 —— TLS 握手已经保证「对端可达且能完成
            // 握手」，且 12 B 进 → 28 B 出（放大 2.33×，还必须先完成 TLS 才到得了这一层），不构成
            // 源地址伪造的放大面。§5 认证保护的是「能不能收音频」，不是「能不能问时间」。
            //
            // 一条连接**只能有一个数据报读者**，所以这里与阶段一/二共用同一个读循环 ——
            // 另起一个「时钟任务」会与音频路径抢数据报（表现为偶发丢帧，最难查的那种症状）。
            datagram = connection.read_datagram_into(&mut rx_buf) => {
                match answer_probe_datagram(&connection, &session, datagram, &rx_buf).await {
                    ProbeStep::Replied => probes_answered = probes_answered.saturating_add(1),
                    ProbeStep::Ignored => {} // §1.1：忽略并计数，不断流
                    ProbeStep::SendFailed(error) => report_error(&inner, &session, &error),
                    ProbeStep::LinkLost(error) => {
                        finish_ready(&mut ready, Err(error.clone()));
                        drop_session(&inner, &session, error.context());
                        return;
                    }
                }
            }

            _ = tokio::time::sleep_until(deadline), if !serving_probes => {
                if !handshake_deadline_expired(&inner, &session, &mut ready, probes_answered) {
                    return;
                }
                serving_probes = true;
            }
        }
    };

    // §13：握手带上**本机声明的**能力（默认是内核能力，平台侧可覆写，见 `EngineConfig::capabilities`）。
    let mut handshake = Handshake::new(role, inner.local.clone(), peer_id)
        .with_capabilities(inner.config.capabilities);
    let mut queue: VecDeque<Outgoing> = VecDeque::new();
    enqueue(&mut queue, handshake.start());
    if let Err(error) = flush_control(&mut control, &mut queue).await {
        finish_ready(&mut ready, Err(error.clone()));
        drop_session(&inner, &session, error.context());
        return;
    }

    // ---------------------------------------------------------------
    // 阶段一：握手（期间继续应答 §6 的时钟探测）
    // ---------------------------------------------------------------
    loop {
        tokio::select! {
            command = commands.recv() => {
                match command {
                    Some(SessionCommand::Shutdown) | None => {
                        finish_ready(&mut ready, Err(AudioLinkError::bad_request("cancelled by local side")));
                        drop_session(&inner, &session, "shutdown during handshake");
                        return;
                    }
                    _ => {}
                }
            }

            message = control.recv() => {
                let message = match message {
                    Ok(message) => message,
                    Err(error) => {
                        let error = net_error(&error);
                        finish_ready(&mut ready, Err(error.clone()));
                        drop_session(&inner, &session, error.context());
                        return;
                    }
                };

                let mut stats = DispatchStats::default();
                let (request, _) = dispatch_into(message.op, &message.payload, &mut stats);
                let Some(request) = request else {
                    continue; // §1.1：未知 / 载荷非法的帧忽略并计数，不断流
                };

                let step = handshake.on_control(&request);
                if let Some(peer) = handshake.peer() {
                    session.set_name(&peer.name);
                }
                enqueue(&mut queue, step.clone());
                if let Err(error) = flush_control(&mut control, &mut queue).await {
                    finish_ready(&mut ready, Err(error));
                    drop_session(&inner, &session, "control stream failed");
                    return;
                }

                match step.event {
                    HandshakeEvent::Established {
                        peer,
                        local_caps,
                        peer_caps,
                        agreed_caps,
                    } => {
                        // §13：把能力协商结果落到会话上 —— 界面要能回答「这台对端能做什么」。
                        session.set_capabilities(local_caps, peer_caps, agreed_caps);
                        session.set_name(&peer.name);
                        mark_streaming(&inner, &session);
                        finish_ready(&mut ready, Ok(()));
                        break;
                    }
                    HandshakeEvent::Rejected { error } => {
                        finish_ready(&mut ready, Err(error.clone()));
                        report_peer_gone(&inner, &session, &error, None);
                        drop_session(&inner, &session, error.context());
                        return;
                    }
                    _ => {}
                }
            }

            // 握手期间继续应答 §6 的探测（理由与安全口径见阶段零的注释）。
            datagram = connection.read_datagram_into(&mut rx_buf) => {
                match answer_probe_datagram(&connection, &session, datagram, &rx_buf).await {
                    ProbeStep::Replied => probes_answered = probes_answered.saturating_add(1),
                    ProbeStep::Ignored => {}
                    ProbeStep::SendFailed(error) => report_error(&inner, &session, &error),
                    ProbeStep::LinkLost(error) => {
                        finish_ready(&mut ready, Err(error.clone()));
                        drop_session(&inner, &session, error.context());
                        return;
                    }
                }
            }

            _ = tokio::time::sleep_until(deadline), if !serving_probes => {
                if !handshake_deadline_expired(&inner, &session, &mut ready, probes_answered) {
                    return;
                }
                serving_probes = true;
            }
        }
    }

    // ---------------------------------------------------------------
    // 阶段二：会话（控制面 + 音频收发 + 应用指令）
    // ---------------------------------------------------------------
    // 连接建立后的首次同步：若本通道已有非默认策略记录（rev > 0），主动发送一次。
    // 新会话默认 rev = 0，不发送；宿主恢复持久化记录时由 `apply_peer_jitter_policy` 发送。
    let established_policy = session
        .jitter_policy
        .lock()
        .map(|policy| *policy)
        .unwrap_or_else(|error| *error.into_inner());
    if established_policy.rev > 0
        && let Ok(payload) = jitter_policy_payload(&established_policy)
        && let Err(error) =
            send_control(&mut control, &ControlRequest::SetJitterPolicy(payload)).await
    {
        tracing::warn!(%error, "发送初始 SET_JITTER_POLICY 失败");
    }
    // ------------------------------------------------------------------
    // 接收态的「帧长派生量」：一律按**有效帧长**建，而不是本地档
    // ------------------------------------------------------------------
    //
    // # 时序取舍（为什么先按本地档建、协商后重建）
    //
    // 接收态的创建点有两个候选：
    //
    // (a) 推迟到 `OPEN_STREAM` 到达之后再建；
    // (b) 现在先按本地档建，协商时按新帧长重建（本实现选的这条）。
    //
    // 选 (b) 的理由是**竞态**：`OPEN_STREAM` 走控制流，音频走数据报，两者不保证先后 ——
    // 发送端先发出第一批音频包、控制帧后到是完全正常的。若选 (a)，那段先到数据报的处置只剩
    // 「丢弃并计数」，而丢掉的正是**开流瞬间的头几帧**（听感上就是每次开流都缺一声）。
    // 选 (b) 时先到的那几帧按本地档解掉：如果帧长本来就一致（绝大多数情况）它们是完全正确的音频；
    // 即使真的混档，最坏也只是把几帧解成噪声/PLC，随后重建解码态即可 —— 「可能有一点杂音」明显
    // 优于「稳定地丢开头」。
    //
    // 重建的正确性依据：`AudioReceiver::new` 只依赖 `CodecConfig`，Opus 解码器与掩盖器都能
    // 从零重建；重排窗口重建后序号游标退回「下一包即基准」，与中途换档的语义一致（见
    // `PacketReorderBuffer::new` 的文档）。重建点见 `negotiate_stream_frame_ms`。
    // 初始按本地档建；`OPEN_STREAM` 协商后整体重建（理由见上面时序取舍那段）。
    let jitter_max_ms = u64::from(session.jitter_max_ms.load(Ordering::Relaxed));
    let mut rx_state = match StreamRxState::new(codec, codec.frame_ms, jitter_max_ms) {
        Ok(state) => state,
        Err(error) => {
            report_error(&inner, &session, &audio_error(&error));
            drop_session(&inner, &session, "decoder init failed");
            return;
        }
    };

    let mut dispatch_stats = DispatchStats::default();

    // 共享抖动目标的**起步**值 = 起步档（见 jitter.rs 的 INITIAL_TARGET_MS）。
    let jitter_depth = Arc::new(AtomicUsize::new(frames_for_ms(
        INITIAL_TARGET_MS,
        rx_state.frame_ms,
    )));
    let mut adaptive_jitter = AdaptiveJitterDepth::new(rx_state.frame_ms, jitter_max_ms);
    let mut arrival_jitter = SampleStats::new(256);
    let mut arrival_peak = ArrivalPeakWindow::default();
    let mut last_adaptive_underruns = 0u32;
    // docs/73 P0：underruns 三分量的上次读数（变化门控的 1 Hz 日志用；健康链路零噪声）。
    let mut last_breakdown = UnderrunBreakdown::default();
    let mut playback: Option<PlayoutHandle> = None;
    let mut next_stream_id: u32 = 1;

    let mut capture: Option<CaptureHandle> = None;
    let mut pending_redundant: Option<EncodedFrame> = None;
    let send_queue_budget =
        Duration::from_millis(u64::from(codec.frame_ms)) * ENCODE_QUEUE_FRAMES as u32;
    let mut stream_id: Option<u32> = None;
    // FR-27：静默触发只做一次 —— 重连是整条连接的重建，反复触发只会互相打断。
    let mut reconnect_started = false;
    let mut epoch_id: u64 = 0;

    // §8.1 辅助抗丢包：接收侧的缺失跟踪 + 发送侧的重传窗口。
    let mut missing = MissingTracker::new();
    let mut retransmit = RetransmitBuffer::new();

    let mut ticker = tokio::time::interval(Duration::from_secs(1));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    // §8 自适应码率的决策器（1 Hz）。时钟基准取会话循环的起始时刻：策略只需要"单调推进的秒数"。
    let session_started = Instant::now();
    let mut adaptive_bitrate = AdaptiveBitrate::new(codec.bitrate_bps);

    // §6：会话可通信后立刻开始探测（首次到期即发），此后按 probe_interval() 推进：
    // 前 50 次 100 ms（首连快速同步 ≈ 5 s 收敛），之后 1 Hz 持续采样。
    let mut probe_deadline = tokio::time::Instant::now();

    loop {
        // 本通道当前生效的抖动上限（每拍读取：本地修改/远端同步即时生效，只影响本通道）。
        let jitter_max_ms = u64::from(session.jitter_max_ms.load(Ordering::Relaxed));
        adaptive_jitter.set_max_target_ms(jitter_max_ms);
        rx_state.packet_reorder.set_max_target_ms(jitter_max_ms);
        let depth_now = jitter_depth.load(Ordering::Relaxed);
        let depth_clamped = depth_now.clamp(
            frames_for_ms(MIN_TARGET_MS, rx_state.frame_ms),
            frames_for_ms(jitter_max_ms, rx_state.frame_ms),
        );
        if depth_clamped != depth_now {
            let _ = jitter_depth.compare_exchange(
                depth_now,
                depth_clamped,
                Ordering::Relaxed,
                Ordering::Relaxed,
            );
        }
        let reorder_deadline = rx_state.reorder_deadline(playback.as_ref());
        // NACK 重试由独立 deadline 驱动：可用窗口容不下往返时不挂分支，
        // 避免每次循环空转到点；next_due 在无洞/窗口过期/5 次用尽时返回 None。
        let nack_deadline = if nack_request_allowed_now(&connection, playback.as_ref(), &rx_state) {
            missing
                .next_due(Instant::now())
                .map(tokio::time::Instant::from_std)
        } else {
            None
        };
        tokio::select! {
            command = commands.recv() => {
                let Some(command) = command else { break; };
                match command {
                    SessionCommand::StartSend(ready) => {
                        if ready.is_closed() {
                            continue;
                        }
                        if capture.is_some() {
                            let _ = ready.send(Err(AudioLinkError::owned(
                                ErrorCode::Busy, "capture is already running".to_string(),
                            )));
                            continue;
                        }
                        match start_send_pipeline(&inner, &codec) {
                            Ok((handle, epoch)) => {
                                capture = Some(handle);
                                pending_redundant = None;
                                epoch_id = epoch;
                                stream_id = Some(1);
                                // 新流开始：上一轮的洞与重传窗口都作废（§8.1 的 1 s 窗口跨流没有意义）。
                                missing.clear();
                                retransmit.clear();
                                let result = send_control(
                                    &mut control,
                                    &ControlRequest::OpenStream(open_stream_payload(
                                        &codec,
                                        inner.config.test_advertised_frame_ms,
                                    )),
                                ).await;
                                if let Err(error) = &result {
                                    stop_capture(&mut capture).await;
                                    stream_id = None;
                                    report_error(&inner, &session, error);
                                }
                                let _ = ready.send(result);
                            }
                            Err(error) => {
                                report_error(&inner, &session, &error);
                                let _ = ready.send(Err(error));
                            }
                        }
                    }
                    SessionCommand::CloseStream { reason } => {
                        if let Some(id) = stream_id.take() {
                            let _ = send_control(
                                &mut control,
                                &ControlRequest::CloseStream(CloseStreamPayload {
                                    stream_id: id,
                                    reason,
                                }),
                            ).await;
                        }
                        stop_capture(&mut capture).await;
                        pending_redundant = None;
                        missing.clear();
                        retransmit.clear();
                    }
                    SessionCommand::AnnounceGroupEpoch(payload) => {
                        // §7：epoch_local_us 由调用方取「本机单调时刻」，接收端各自换算到本机轴。
                        let request = ControlRequest::GroupEpoch(payload);
                        match send_control(&mut control, &request).await {
                            Ok(()) => tracing::info!(
                                epoch_id = payload.epoch_id,
                                lead_ms = payload.lead_ms,
                                "§7 已广播 GROUP_EPOCH"
                            ),
                            Err(error) => report_error(&inner, &session, &error),
                        }
                    }
                    SessionCommand::BroadcastReceiverEpoch(payload) => {
                        // M4：接收端 → 发送端。这里的 epoch_local_us 是**接收端**的本机时刻，
                        // 发送端收到后用自己的时钟偏移换算到本端轴，再把编号 0 点钉到它。
                        let request = ControlRequest::ReceiverEpoch(payload);
                        match send_control(&mut control, &request).await {
                            Ok(()) => tracing::info!(
                                epoch_id = payload.epoch_id,
                                lead_ms = payload.lead_ms,
                                "M4 已广播 RECEIVER_EPOCH（共同基准）"
                            ),
                            Err(error) => report_error(&inner, &session, &error),
                        }
                    }
                    SessionCommand::SetGain { gain, ramp_ms, reply } => {
                        // 参数在这里先验一次：非法值不该发到线上，更不该让对方以为生效了。
                        let result = if gain_x1000_from_f32(gain).is_err() {
                            Err(AudioLinkError::bad_request("invalid gain value"))
                        } else {
                            let payload = SetGainPayload {
                                stream_id: crate::payload::STREAM_ID_ALL,
                                gain,
                                ramp_ms: u16::try_from(ramp_ms).unwrap_or(u16::MAX),
                            };
                            send_control(&mut control, &ControlRequest::SetGain(payload)).await
                        };
                        let _ = reply.send(result);
                    }
                    SessionCommand::SendGroupFrame(frame) => {
                        let request = match frame {
                            GroupFrame::Create(payload) => ControlRequest::GroupCreate(payload),
                            GroupFrame::Join(payload) => ControlRequest::GroupJoin(payload),
                            GroupFrame::Leave(payload) => ControlRequest::GroupLeave(payload),
                        };
                        if let Err(error) = send_control(&mut control, &request).await {
                            report_error(&inner, &session, &error);
                        }
                    }
                    SessionCommand::SchedulePlayout { schedule, reply } => {
                        // 播放句柄还没建好时**暂存**而不是报错：显式 API 与组基准同一条原则 ——
                        // 「先建组、再推流」是正常用法，回 `cap_unsupported` 等于把正常用法说成不支持
                        // （第 58 轮定位的真缺陷）。
                        let result = match schedule {
                            Some(schedule) => {
                                if apply_schedule(&session, &playback, schedule, rx_state.frame_ms) {
                                    Ok(())
                                } else {
                                    stash_schedule(&session, schedule);
                                    Ok(())
                                }
                            }
                            None => {
                                clear_stashed_schedule(&session);
                                if let Some(handle) = playback.as_ref() {
                                    let offset_us = clock_estimate_of(&session)
                                        .map(|estimate| estimate.offset_us)
                                        .unwrap_or(0);
                                    let frame_samples = rx_state.frame_ms.max(1) * 48;
                                    let _ = handle.set_schedule(None, offset_us, frame_samples);
                                }
                                Ok(())
                            }
                        };
                        let _ = reply.send(result);
                    }
                    SessionCommand::SetJitterPolicy { payload, reply } => {
                        let request = ControlRequest::SetJitterPolicy(payload);
                        let result = send_control(&mut control, &request).await;
                        let _ = reply.send(result);
                    }
                    SessionCommand::Shutdown => break,
                }
            }

            message = control.recv() => {
                let message = match message {
                    Ok(message) => message,
                    Err(error) => {
                        report_peer_gone(
                            &inner,
                            &session,
                            &net_error(&error),
                            (matches!(&role, Role::Initiator) && stream_id.is_some())
                                .then_some(capture.is_some()),
                        );
                        break;
                    }
                };
                let (request, _) = dispatch_into(message.op, &message.payload, &mut dispatch_stats);
                let Some(request) = request else { continue; };
                if matches!(request, ControlRequest::OpenStream(_)) && playback.is_none() {
                    missing.clear();
                    arrival_peak.reset();
                }
                handle_control(
                    &inner,
                    &session,
                    &mut control,
                    request,
                    &mut playback,
                    &mut capture,
                    &mut stream_id,
                    &mut next_stream_id,
                    &codec,
                    &jitter_depth,
                    &mut adaptive_jitter,
                    &mut rx_state,
                ).await;
            }

            datagram = connection.read_datagram_into(&mut rx_buf) => {
                match datagram {
                    Ok(len) => {
                        // FR-27：任何一个包到达都算「听到对端」—— 静默看门狗全靠这个时刻。
                        session
                            .last_rx_us
                            .store(now_monotonic_us(), Ordering::Relaxed);
                        let Some(slice) = rx_buf.get(..len) else { continue; };
                        let Ok(datagram) = AudioDatagram::decode(slice) else {
                            continue; // §1.1：非法数据报忽略并计数，不断流
                        };

                        // §6 的两种时钟数据报与音频共用**同一个读循环**（一条连接只有一个读者；
                        // 另起任务会把音频数据报抢走，表现为「偶发丢帧」这种最难查的症状）。
                        match datagram.header.ptype {
                            Ptype::Audio if playback.is_none() || datagram.header.stream_id != next_stream_id.saturating_sub(1) => continue,
                            Ptype::Audio => {
                                // M4 观测：记下「最近一帧的编号 ↔ 到达时刻」。放在分派最前面，
                                // 因为这里才是「包真的到了」的时刻 —— 后面的重排窗口会等、也会丢。
                                session.note_rx_axis(datagram.header.sample_index);
                                // 帧长交叉校验：包的 `FRAME_10MS` 位与本条流有效帧长是否自洽。
                                // 未开流 / 未协商时有效帧长 = 本地档（`StreamRxState::new` 的起点）。
                                //
                                // 处置口径：**只计数 + warn，不中断、不断流、不报错给用户**。
                                // 帧长是软约定 —— 一旦不一致，硬断开只会把一条本来还能听的流
                                // 变成彻底没声音；而这两项到底谁对，接收端从单包上看不出来。
                                if !rx_state.observe_frame_flag(datagram.header.flags) {
                                    tracing::warn!(
                                        peer = %session.id.short(),
                                        stream_frame_ms = rx_state.frame_ms,
                                        declared_10ms = datagram.header
                                            .flags
                                            .contains(Flags::FRAME_10MS),
                                        mismatches = rx_state.flag_mismatches,
                                        "音频包的 FRAME_10MS 与协商帧长不符（已计数，不断流）"
                                    );
                                }
                            }
                            Ptype::ClockProbe => {
                                match respond_clock_probe(&connection, &session, &datagram).await {
                                    Ok(_) => {}
                                    Err(error) => report_error(&inner, &session, &error),
                                }
                                continue;
                            }
                            Ptype::ClockReply => {
                                // t4 必须在**收到包的那一刻**取：等互斥量的时间不算网络延迟。
                                let t4_us = now_monotonic_us();
                                let outcome = match session.clock.lock() {
                                    Ok(mut clock) => clock.on_reply(&datagram, t4_us),
                                    Err(_) => continue,
                                };
                                match outcome {
                                    // 每记一个样本就把估计写进遥测：快速阶段 10 次/秒，
                                    // 只在 1 Hz 的 roll 里写会让面板看不到收敛过程。
                                    Ok(Some(_sample)) => publish_clock_to_telemetry(&session),
                                    Ok(None) => {} // 配不上的应答（已计入 unmatched）
                                    Err(_) => {}   // §1.1：非法载荷忽略并计数，不断流
                                }
                                continue;
                            }
                            Ptype::Nack => {
                                // §8.1 辅助重传：只用窗口内还留着的副本回应，缺的静默忽略（§1.1）。
                                let Ok(list) = NackList::decode(datagram.payload) else {
                                    continue; // 载荷非法：忽略并计数，不断流（§1.1）
                                };
                                let Some(id) = stream_id else { continue };
                                let now = Instant::now();
                                retransmit.expire(now);
                                for seq in list.seqs() {
                                    // 拷贝一次再 await：重传是低频路径，换来的是借用关系的清爽。
                                    let Some((sample_index, payload)) = retransmit
                                        .find(*seq)
                                        .map(|(index, bytes)| (index, bytes.to_vec()))
                                    else {
                                        continue; // 窗口外 / 从未发过这个序号
                                    };

                                    // NACK 重传走的是**同一条流**，所以帧长标志必须与主包一致：
                                    // 重传是丢包时唯一还在到的东西，它要是漏了 `FRAME_10MS`，
                                    // 接收端的交叉校验就会对「本来正确的那一半包」报不一致。
                                    if let Err(error) = send_audio_frame(
                                        &connection,
                                        id,
                                        epoch_id,
                                        *seq,
                                        sample_index,
                                        &payload,
                                        stream_flags(&codec),
                                    )
                                    .await
                                    {
                                        report_error(&inner, &session, &error);
                                        break;
                                    }
                                }
                                continue;
                            }
                            // FEC / KEEPALIVE 的处理仍属后续 M2。
                            _ => continue,
                        }

                        let now = Instant::now();
                        // 到达（主包与冗余副本都算）即视为该序号已补上；新出现的洞据此建立（§8.1）。
                        missing.observe(datagram.header.seq, now);
                        missing.expire(now);
                        // 等重传窗口与 NACK 门控由**实际播放余量**决定：
                        //   grace = min(2×RTT+5 ms, headroom − 10 ms 安全垫, 60 ms 上限)；
                        // 预算容不下一次往返就既不等也不发，避免把队列抽空制造欠载。
                        // 是否真的有洞只影响重排等待：无洞时 grace 必须是 0（不拖连续流）。
                        let nack_budget =
                            nack_wait_budget(&connection, playback.as_ref(), rx_state.frame_ms);
                        let nack_allowed = nack_request_allowed_now(
                            &connection,
                            playback.as_ref(),
                            &rx_state,
                        );
                        let grace = if missing.pending() > 0 {
                            nack_budget
                        } else {
                            Duration::ZERO
                        };
                        rx_state.packet_reorder.set_retransmit_grace(grace);
                        if let Ok(mut telemetry) = session.telemetry.lock() {
                            telemetry.record_received(datagram.payload.len());
                        }
                        rx_state.packet_reorder.set_target_frames(
                            jitter_depth.load(Ordering::Relaxed),
                        );
                        if let Some(handle) = playback.as_ref() {
                            handle.note_stream_base(
                                datagram.header.seq,
                                datagram.header.sample_index,
                            );
                        }
                        let batch = rx_state.packet_reorder.push(
                            datagram.header.seq,
                            datagram.payload.to_vec(),
                            now,
                        );

                        // 到达间隔抖动只按每个序号的首个有效副本计算。冗余副本通常与下一主包
                        // 背靠背到达，把它纳入会人为制造约 20 ms 的“抖动”。
                        if batch.accepted_new_seq {
                            let nominal_us = rx_state.frame_ms.saturating_mul(1_000);
                            let arrival_interval = arrival_peak.record(now, nominal_us);
                            if let Some(interval_us) = arrival_interval {
                                // 相对迟到量 = 本次唯一新序号到达间隔的正向偏差。
                                // 不等 1 Hz 聚合窗口：相对迟到立即按同一单调映射抬升目标，
                                // 只升不降（回落交给 1 Hz 的 5 窗口稳定滞回）。
                                let late_us = interval_us.saturating_sub(nominal_us);
                                if late_us > 0 {
                                    let desired = adaptive_jitter
                                        .observe_relative_lateness(late_us, rx_state.frame_us);
                                    let observed = jitter_depth.load(Ordering::Relaxed);
                                    if desired > observed {
                                        let target = publish_target(
                                            &jitter_depth,
                                            observed,
                                            desired,
                                            rx_state.frame_ms,
                                            jitter_max_ms,
                                        );
                                        adaptive_jitter.raise_to(target);
                                        rx_state.packet_reorder.set_target_frames(target);
                                    } else {
                                        // 播放线程可能已即时抬得更高：只同步控制器，不能用旧值回写。
                                        adaptive_jitter.raise_to(observed);
                                    }
                                }
                            }
                            let jitter_us = arrival_interval
                                .map(|interval_us| interval_us.abs_diff(nominal_us));
                            if let Some(jitter_us) = jitter_us {
                                arrival_jitter.push(jitter_us);
                            }
                            if let Ok(mut telemetry) = session.telemetry.lock() {
                                telemetry.rx_unique.record(datagram.header.seq, now_monotonic_us());
                                if let Some(jitter_us) = jitter_us {
                                    telemetry.record_jitter(jitter_us);
                                }
                            }
                        }
                        deliver_reordered_audio(
                            &session,
                            &mut rx_state.audio_receiver,
                            &playback,
                            conceal_ceiling_frames(
                                jitter_depth.load(Ordering::Relaxed),
                                rx_state.frame_ms,
                            ),
                            batch,
                        );

                        // §8.1：把洞变成 `NACK`。与音频包到达路径共用 helper 与同一门控：
                        // 预算足以容纳一次重传往返才发；重试节奏则由下方独立 deadline 分支驱动，
                        // 不依赖后续音频包继续到达。
                        flush_nack_requests(
                            &inner,
                            &session,
                            &connection,
                            &mut missing,
                            now,
                            nack_allowed,
                        )
                        .await;
                    }
                    Err(error) => {
                        report_peer_gone(
                            &inner,
                            &session,
                            &net_error(&error),
                            (matches!(&role, Role::Initiator) && stream_id.is_some())
                                .then_some(capture.is_some()),
                        );
                        break;
                    }
                }
            }

            _ = wait_for_optional_deadline(reorder_deadline) => {
                let batch = rx_state.packet_reorder.release_gap(Instant::now());
                deliver_reordered_audio(
                    &session,
                    &mut rx_state.audio_receiver,
                    &playback,
                    conceal_ceiling_frames(
                        jitter_depth.load(Ordering::Relaxed),
                        rx_state.frame_ms,
                    ),
                    batch,
                );
            }

            _ = wait_for_optional_deadline(nack_deadline) => {
                let now = Instant::now();
                let allowed = nack_request_allowed_now(
                    &connection,
                    playback.as_ref(),
                    &rx_state,
                );
                flush_nack_requests(
                    &inner,
                    &session,
                    &connection,
                    &mut missing,
                    now,
                    allowed,
                )
                .await;
            }

            frame = next_encoded(&mut capture, send_queue_budget, &session.telemetry) => {
                let Some(frame) = frame else {
                    stop_capture(&mut capture).await;
                    pending_redundant = None;
                    retransmit.clear();
                    let error = AudioLinkError::codec_unsupported("session encoder stopped");
                    report_error(&inner, &session, &error);
                    if let Some(id) = stream_id.take() {
                        let close = ControlRequest::CloseStream(CloseStreamPayload {
                            stream_id: id,
                            reason: error.context().to_string(),
                        });
                        let _ = send_control(&mut control, &close).await;
                    }
                    continue;
                };
                let Some(id) = stream_id else { continue; };

                if let Some(tap) = inner.config.measurement.as_ref() {
                    tap.record_sealed(frame.seq, frame.sealed_at);
                }

                let sealed_at = Instant::now();
                let primary = transmit_audio(
                    &connection,
                    id,
                    epoch_id,
                    &frame,
                    &session,
                    AudioCopy::Primary,
                    &codec,
                ).await;
                match primary {
                    Ok(()) => {
                        // §8.1：只有真发出去的帧才进重传窗口（对端 NACK 时按序号取回）。
                        retransmit.record(frame.seq, frame.sample_index, &frame.payload, sealed_at);
                    }
                    Err(error) => report_error(&inner, &session, &error),
                }
                if let Some(redundant) = pending_redundant.replace(frame)
                    && redundant.sealed_at.elapsed() < send_queue_budget
                    && let Err(error) = transmit_audio(
                        &connection,
                        id,
                        epoch_id,
                        &redundant,
                        &session,
                        AudioCopy::Redundant,
                        &codec,
                    ).await
                {
                    report_error(&inner, &session, &error);
                }
            }

            _ = tokio::time::sleep_until(probe_deadline) => {
                // §6 的探测：t1 取在**紧邻发送前**，否则本地排队时间会被算进网络单程里。
                let now_us = now_monotonic_us();
                let (probe, interval) = match session.clock.lock() {
                    Ok(mut clock) => {
                        // 先问间隔再组包：build_probe 会推进计数，顺序反了这一拍就提前进稳态。
                        let interval = clock.probe_interval();
                        (clock.build_probe(now_us), interval)
                    }
                    Err(_) => (
                        Err(AudioLinkError::bad_request("clock state poisoned")),
                        Duration::from_millis(STEADY_INTERVAL_MS),
                    ),
                };

                match probe {
                    Ok(bytes) => {
                        if let Err(error) = connection.send_datagram(&bytes).await {
                            report_error(&inner, &session, &net_error(&error));
                        }
                    }
                    // 编码失败只可能是实现缺陷（定长 12 B），仍按「显式报错 + 计数」处置。
                    Err(error) => report_error(&inner, &session, &error),
                }
                probe_deadline = tokio::time::Instant::now() + interval;
            }

            _ = ticker.tick() => {
                // FR-27 静默看门狗：拔网时 QUIC 不报错（它只是收不到回包，直到 idle_timeout 30 s
                // 才判连接死），所以「链路断了」必须由自己数「多久没听到对端」来发现 —— 否则重连
                // 只能等 idle_timeout，远迟于 M2 的 3 s 预算。
                // 只有连接发起方重拨；是否恢复本端发送单独记账。
                if !reconnect_started
                    && stream_id.is_some()
                    && matches!(&role, Role::Initiator)
                    && session.silent_for_ms() >= LINK_STALL_THRESHOLD_MS
                {
                    reconnect_started = true;
                    report_peer_gone(
                        &inner,
                        &session,
                        &AudioLinkError::bad_request("link went silent while streaming"),
                        Some(capture.is_some()),
                    );
                }
                if capture.is_some() || playback.is_some() {
                    let flow = session.telemetry.lock().ok().map(|mut telemetry| {
                        let now = now_monotonic_us();
                        (telemetry.tx_primary.sample(now), telemetry.rx_unique.sample(now),
                         telemetry.rx_queued.sample(now), std::mem::take(&mut telemetry.tx_queue_drops))
                    });
                    if let Some((tx, rx, queued, dropped)) = flow {
                        let hub = capture.as_ref().and_then(|handle| handle.hub.as_ref()).map(|hub| hub.id);
                        log::info!(target: "audiolink_supply",
                            "supply peer={} stream={stream_id:?} hub={hub:?} tx_primary=[{tx}] tx_queue_drops={dropped} rx_unique=[{rx}] rx_queued=[{queued}]",
                            session.id.short());
                    }
                }
                let estimate = clock_estimate_of(&session);
                let adaptive_burst_peak = arrival_peak.take_peak();
                let adaptive_jitter_p95 = arrival_jitter.summary().map(|summary| summary.p95);
                arrival_jitter.clear();
                let (snapshot, breakdown, depth_drops) = match session.telemetry.lock() {
                    Ok(mut telemetry) => {
                        // rtt_us 只有一种口径：**QUIC 平滑 RTT**（`docs/03-protocol.md` §10 的定义），
                        // 收敛与否都一样。§6 的代表 RTT / quality / 分位数走 clock_estimate() 与
                        // clock_probe_stats() 两个正式出口，不往这个冻结字段里塞第二种统计口径（task-9）。
                        telemetry.set_rtt_us(u32::try_from(connection.rtt_us()).unwrap_or(u32::MAX));
                        publish_clock(&mut telemetry, estimate);
                        // 水位 = 待播队列深度 × 帧长（口径见 `PlayoutHandle::depth_frames`）。
                        if let Some(handle) = playback.as_ref() {
                            let depth = u32::try_from(handle.depth_frames()).unwrap_or(u32::MAX);
                            telemetry.set_buffer_level_us(
                                depth.saturating_mul(rx_state.frame_ms).saturating_mul(1_000),
                            );
                        }
                        telemetry.roll();
                        let snapshot = telemetry.snapshot();
                        let breakdown = telemetry.underrun_breakdown();
                        (snapshot, breakdown, telemetry.depth_drops())
                    }
                    Err(_) => (StreamStats::default(), UnderrunBreakdown::default(), 0),
                };

                // docs/73 P0：三分量只在「有增量」时打一行 —— 健康链路全程静默，
                // 病态链路 1 Hz 可见；现场走这条日志读数（desktop 经 tauri-plugin-log 可见）。
                if breakdown != last_breakdown {
                    tracing::info!(
                        peer = %session.id.short(),
                        underruns = snapshot.underruns,
                        schedule_slip = breakdown.schedule_slips,
                        queue_reject = breakdown.queue_rejects,
                        cursor_catchup = breakdown.cursor_catchups,
                        depth_drops,
                        buffer_level_us = snapshot.buffer_level_us,
                        "欠载分量（A 节拍超时 / B 满队拒收 / C 游标追赶，docs/73 P0）"
                    );
                    last_breakdown = breakdown;
                }

                let new_underruns = snapshot.underruns.saturating_sub(last_adaptive_underruns);
                last_adaptive_underruns = snapshot.underruns;
                let observed_target = jitter_depth.load(Ordering::Relaxed);
                adaptive_jitter.raise_to(observed_target);
                let desired_target = adaptive_jitter.observe_with_peak(
                    adaptive_jitter_p95,
                    adaptive_burst_peak,
                    new_underruns,
                    rx_state.frame_us,
                );
                let target_frames = publish_target(
                    &jitter_depth,
                    observed_target,
                    desired_target,
                    rx_state.frame_ms,
                    jitter_max_ms,
                );
                adaptive_jitter.raise_to(target_frames);
                rx_state.packet_reorder.set_target_frames(target_frames);
                let batch = rx_state.packet_reorder.flush_expired(Instant::now());
                deliver_reordered_audio(
                    &session,
                    &mut rx_state.audio_receiver,
                    &playback,
                    conceal_ceiling_frames(target_frames, rx_state.frame_ms),
                    batch,
                );

                // §8 自适应码率：判据必须用**对端**的遥测 —— 丢包与欠载只有接收侧看得见，
                // 它 1 Hz 用 `STREAM_STATS` 把数字送过来，这里是发送侧唯一能看到真实链路的地方。
                let peer_view = session.peer_stats.lock().ok().and_then(|slot| {
                    slot.filter(|(_, at)| at.elapsed() < Duration::from_secs(3))
                        .map(|(stats, _)| stats)
                });
                if let Some(peer_stats) = peer_view
                    && let Some(change) = adaptive_bitrate.observe(
                        session_started.elapsed(),
                        peer_stats.loss_pct_x100,
                        peer_stats.rtt_us,
                    )
                {
                    if let Some(handle) = capture.as_ref() {
                        handle
                            .target_bitrate_bps
                            .store(change.to_bps, Ordering::Relaxed);
                    }
                    let _ = inner.events.send(EngineEvent::CodecAdapted {
                        from_bps: change.from_bps,
                        to_bps: change.to_bps,
                        reason: change.reason.describe(),
                    });
                }

                // §10：`STREAM_STATS` 是**双方互发**的 1 Hz 上报，不是「只发本地事件」。
                // 漏掉这一条发送的后果很具体：推流端的面板永远看不到 e2e 延迟、播放环水位、
                // 欠载次数 —— 而那三个量**只有接收侧才量得到**。
                if let Err(error) = send_control(&mut control, &ControlRequest::StreamStats(snapshot)).await {
                    report_error(&inner, &session, &error);
                }

                let _ = inner.events.send(EngineEvent::Telemetry(Box::new(snapshot)));
            }
        }
    }

    stop_capture(&mut capture).await;
    stop_playout(&mut playback).await;
    drop_session(&inner, &session, "session closed");
}

/// 向 `connect()` 回报握手结果（只回报一次）。
fn finish_ready(
    ready: &mut Option<tokio::sync::oneshot::Sender<Result<(), AudioLinkError>>>,
    outcome: Result<(), AudioLinkError>,
) {
    if let Some(sender) = ready.take() {
        let _ = sender.send(outcome);
    }
}

/// 从会话表里摘掉，并广播断开。
fn drop_session(inner: &Arc<Inner>, session: &Arc<PeerSession>, reason: &str) {
    if let Ok(mut peers) = inner.peers.lock() {
        // 重连可能已换成同一身份的新会话；旧任务退出不能摘掉新会话或广播假断开。
        if !peers
            .get(&session.id)
            .is_some_and(|current| Arc::ptr_eq(current, session))
        {
            return;
        }
        peers.remove(&session.id);
    }
    let _ = inner.events.send(EngineEvent::PeerDisconnected {
        id: session.id,
        reason: reason.to_string(),
    });
}

/// 组一条 `OPEN_STREAM`。
///
/// `advertised_frame_ms` 只被测试用来构造「对端报了一个非法帧长」的输入
/// （见 [`EngineConfig::test_advertised_frame_ms`]）；生产路径恒为 `None`，
/// 此时报出去的就是本端 `codec` 的真实帧长。
fn open_stream_payload(codec: &CodecConfig, advertised_frame_ms: Option<u8>) -> OpenStreamPayload {
    let pref = match advertised_frame_ms {
        Some(frame_ms) => match codec_pref(codec) {
            CodecPref::Opus {
                bitrate_kbps,
                fec,
                vbr,
                ..
            } => CodecPref::Opus {
                frame_ms,
                bitrate_kbps,
                fec,
                vbr,
            },
            other => other,
        },
        None => codec_pref(codec),
    };
    OpenStreamPayload {
        session_id: 1,
        source: SourceKind::SystemLoopback,
        codec_prefs: vec![pref],
        target_rate_kbps: u32::try_from(codec.bitrate_bps / 1_000).unwrap_or(160),
        channels: 2,
        group: None,
    }
}

/// 会话世代号的全局计数器（每建一条会话取一个值；只增不减，回绕无实际风险）。
static NEXT_SESSION_GENERATION: AtomicU64 = AtomicU64::new(1);

/// 建会话表项。对端展示名在收到 `HELLO` 之前只能用**短指纹**占位 ——
/// 展示名是对端自报的，在拿到证书指纹之前任何名字都不可信。
fn create_session(
    inner: &Arc<Inner>,
    peer_id: NodeId,
    addr: std::net::SocketAddr,
    initiated_locally: bool,
) -> (Arc<PeerSession>, mpsc::Receiver<SessionCommand>) {
    let (commands, command_rx) = mpsc::channel(16);
    let session = Arc::new(PeerSession {
        initiated_locally,
        id: peer_id,
        generation: NEXT_SESSION_GENERATION.fetch_add(1, Ordering::Relaxed),
        name: Mutex::new(peer_id.short()),
        addr,
        machine: Mutex::new(SessionMachine::new()),
        telemetry: Arc::new(Mutex::new(TelemetryAggregator::new(
            1,
            inner.config.codec.telemetry(),
        ))),
        clock: Mutex::new(ClockProbeState::new()),
        peer_stats: Mutex::new(None),
        commands,
        state: Mutex::new(SessionState::Handshaking),
        rx_axis: Arc::new(AtomicU64::new(u64::MAX)),
        last_rx_us: AtomicU64::new(0),
        reconnect_in_flight: AtomicBool::new(false),
        capabilities: Mutex::new(None),
        pending_schedule: Mutex::new(None),
        negotiated_frame_ms: Mutex::new(None),
        jitter_policy: Mutex::new(PeerJitterPolicy::new_default(inner.config.jitter_max_ms)),
        jitter_max_ms: Arc::new(AtomicU32::new(inner.config.jitter_max_ms)),
    });

    let previous = inner
        .peers
        .lock()
        .ok()
        .and_then(|mut peers| peers.insert(peer_id, Arc::clone(&session)));
    if let Some(previous) = previous {
        let _ = inner.spawn(async move {
            let _ = previous.commands.send(SessionCommand::Shutdown).await;
        });
    }
    (session, command_rx)
}

fn mark_streaming(inner: &Arc<Inner>, session: &Arc<PeerSession>) {
    session.apply(SessionEvent::HandshakeOk);
    session.set_state(SessionState::Streaming);
    let _ = inner
        .events
        .send(EngineEvent::PeerUpdated(Box::new(session.snapshot())));
}

fn enqueue(queue: &mut VecDeque<Outgoing>, step: HandshakeStep) {
    queue.extend(step.send);
}

async fn flush_control(
    control: &mut ControlChannel,
    queue: &mut VecDeque<Outgoing>,
) -> Result<(), AudioLinkError> {
    while let Some(outgoing) = queue.pop_front() {
        let body = outgoing.request.encode_body()?;
        control
            .send(outgoing.request.op(), outgoing.request_id, &body)
            .await
            .map_err(|e| net_error(&e))?;
    }
    Ok(())
}

/// 采集管线：建立采集线程并启动编码。
///
/// 返回 `(句柄, epoch_id)`；调用方拿到句柄后再发 `OPEN_STREAM` 并把 ACK 里的 `stream_id` 填进发送路径。
///
/// 失败时**什么都不会启动**：采集源的「零重采样」断言与编码器初始化都在线程内完成、
/// 通过 `ready` 一次性回报，所以「推流已开始」这件事不会在失败时被谎报给你。
fn start_send_pipeline(
    inner: &Arc<Inner>,
    codec: &CodecConfig,
) -> Result<(CaptureHandle, u64), AudioLinkError> {
    // M3 多会话：采集是**引擎级共享**的，所以同一引擎内所有会话必须用同一帧长
    // （枢纽按引擎默认帧长切片，各会话编码器拿到的输入长度必须与它一致）。
    if codec.frame_ms != inner.config.codec.frame_ms {
        return Err(AudioLinkError::bad_request(
            "all sessions on one engine must share the same frame length",
        ));
    }
    let hub = acquire_capture_hub(inner)?;
    let handle = spawn_session_encoder(
        Arc::clone(&hub),
        *codec,
        inner.events.clone(),
        new_stop_flag(),
        Arc::new(AtomicI32::new(codec.bitrate_bps)),
    )
    .inspect_err(|_| hub.release())?;

    Ok((handle, random_u64()))
}

/// 取得（必要时创建）引擎级采集枢纽，并把本会话登记成一个使用中的订阅者。
fn acquire_capture_hub(inner: &Arc<Inner>) -> Result<Arc<CaptureHub>, AudioLinkError> {
    let mut slot = inner
        .capture_hub
        .lock()
        .map_err(|_| AudioLinkError::bad_request("capture hub poisoned"))?;
    if let Some(hub) = slot.as_ref() {
        if !hub.is_stopped() {
            hub.subscribers.fetch_add(1, Ordering::AcqRel);
            return Ok(Arc::clone(hub));
        }
        // 上一轮的枢纽已经随最后一个会话停掉了：摘掉它，下面重建一个。
        *slot = None;
    }
    let factory = inner.config.capture.clone().ok_or_else(|| {
        AudioLinkError::cap_unsupported("this node has no capture source configured")
    })?;
    let hub = Arc::new(start_capture_hub(
        factory,
        inner.config.measurement.clone(),
        inner.config.codec.frame_ms,
    )?);
    hub.subscribers.fetch_add(1, Ordering::AcqRel);
    *slot = Some(Arc::clone(&hub));
    Ok(hub)
}

/// 每会话一个编码线程：订阅共享采集帧 → 用**本会话**的 codec 编码 → 交给会话循环发送。
///
/// 编码留在会话侧有两个好处：各会话可以有自己的码率（§8 的自适应按对端丢包各自决策），
/// 而采样时间轴仍然是全组共享的。
fn spawn_session_encoder(
    hub: Arc<CaptureHub>,
    codec: CodecConfig,
    events: broadcast::Sender<EngineEvent>,
    stop: Arc<AtomicBool>,
    target_bitrate_bps: Arc<AtomicI32>,
) -> Result<CaptureHandle, AudioLinkError> {
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), AudioLinkError>>();
    let (frame_tx, frame_rx) = broadcast::channel::<EncodedFrame>(ENCODE_QUEUE_FRAMES);
    let thread_stop = Arc::clone(&stop);
    let hub_frames = hub.frames.subscribe();
    let owned_hub = Arc::clone(&hub);
    let thread_bitrate = Arc::clone(&target_bitrate_bps);

    let join = std::thread::Builder::new()
        .name("audiolink-encode".to_string())
        .spawn(move || {
            session_encoder_main(
                hub_frames,
                codec,
                events,
                thread_stop,
                thread_bitrate,
                frame_tx,
                ready_tx,
            );
        })
        .map_err(|_| AudioLinkError::bad_request("failed to spawn session encoder thread"))?;

    match ready_rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(())) => Ok(CaptureHandle {
            frames: frame_rx,
            stop,
            join: Some(join),
            target_bitrate_bps,
            hub: Some(owned_hub),
        }),
        Ok(Err(error)) => Err(error),
        Err(_) => {
            stop.store(true, Ordering::Release);
            Err(AudioLinkError::bad_request(
                "session encoder did not report readiness in time",
            ))
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn session_encoder_main(
    mut hub_frames: broadcast::Receiver<HubFrame>,
    codec: CodecConfig,
    events: broadcast::Sender<EngineEvent>,
    stop: Arc<AtomicBool>,
    target_bitrate_bps: Arc<AtomicI32>,
    frame_tx: broadcast::Sender<EncodedFrame>,
    ready_tx: std::sync::mpsc::Sender<Result<(), AudioLinkError>>,
) {
    // 2 ms 轮询采集枢纽：Windows 默认定时器粒度（15.6 ms）下 sleep(2 ms) 实际会睡到
    // 15.6 ms，醒来一次把积压帧整批编码发出，接收侧的到达间隔因此成簇。与播放线程同一口径
    // 把粒度提到 1 ms（见 docs/70）。
    #[cfg(windows)]
    let _timer_resolution = TimerResolutionGuard::new();
    boost_audio_thread_priority();
    let mut encoder = match OpusEncoder::new(codec) {
        Ok(encoder) => encoder,
        Err(error) => {
            let _ = ready_tx.send(Err(audio_error(&error)));
            return;
        }
    };
    let _ = ready_tx.send(Ok(()));

    let mut opus_buf = vec![0u8; audiolink_types::DATAGRAM_MAX_PAYLOAD];
    let mut applied_bitrate_bps = codec.bitrate_bps;
    let mut recovering = false;

    while !stop.load(Ordering::Relaxed) {
        let frame = match hub_frames.try_recv() {
            Ok(frame) => frame,
            Err(broadcast::error::TryRecvError::Empty) => {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
            // 慢会话被采集甩开：丢旧帧（与「不阻塞采集」同一条纪律），继续处理最新的。
            Err(broadcast::error::TryRecvError::Lagged(_)) => continue,
            Err(broadcast::error::TryRecvError::Closed) => break,
        };

        let requested_bps = target_bitrate_bps.load(Ordering::Relaxed);
        if requested_bps != applied_bitrate_bps {
            match encoder.set_bitrate(requested_bps) {
                Ok(()) => applied_bitrate_bps = requested_bps,
                // 非法取值只可能来自实现缺陷：拒绝这次变更并保持原码率，绝不中断编码。
                Err(_) => applied_bitrate_bps = encoder.config().bitrate_bps,
            }
        }

        let written = match encoder.encode_into(&frame.pcm, &mut opus_buf) {
            Ok(written) => {
                recovering = false;
                written
            }
            Err(error) => {
                // 保留采集订阅与全组帧号。连续坏帧只重建并上报一次，
                // 下一帧有效输入仍可恢复，避免错误风暴。
                if !recovering {
                    let _ = events.send(EngineEvent::Error {
                        code: error.code().as_u16(),
                        context: error.context().to_owned(),
                    });
                    let Ok(rebuilt) = OpusEncoder::new(encoder.config()) else {
                        break;
                    };
                    encoder = rebuilt;
                    recovering = true;
                }
                continue;
            }
        };
        if written == 0 {
            // 当前档位不启用 DTX：静音补帧是普通的全零 PCM，正常编码路径必须产出非空报文，
            // 且 seq / sample_index 必须随帧推进。若未来开启 DTX，这里不能静默 `continue`
            // 把帧号跳过 —— 否则接收端会把静音期看成序号黑洞/丢包。
            continue;
        }
        let packet = EncodedFrame {
            seq: frame.seq,
            sample_index: frame.sample_index,
            payload: Arc::from(&opus_buf[..written]),
            sealed_at: frame.sealed_at,
        };
        if frame_tx.send(packet).is_err() {
            break;
        }
    }
}

/// 采集枢纽（M3 多会话）：**一路采集** → N 个会话共享同一串 PCM 帧。
///
/// 为什么必须共享（不是优化，而是正确性）：每个会话各自开一路采集，读取起点不同、
/// 丢样各不同，于是各会话的 seq / sample_index 时间轴彼此错开几十毫秒。接收端按**同一个
/// epoch** 播放时，这点错位会原封不动加到组内偏差上 —— 而 M3 的验收是「组内 ±10 ms」。
/// 共享采集把「同一帧编号」变成全组公共的起点。
struct CaptureHub {
    id: u64,
    // Sender clock time corresponding to sample zero of the current capture timeline.
    sample_origin_us: Arc<AtomicU64>,
    /// 广播给所有会话的编码线程；容量按「几帧」算，慢会话丢旧帧而不是拖住采集。
    frames: broadcast::Sender<HubFrame>,
    stop: Arc<AtomicBool>,
    join: Mutex<Option<std::thread::JoinHandle<()>>>,
    /// 还在用这路采集的会话数：降到 0 就停采集线程、并把枢纽从引擎上摘掉。
    subscribers: AtomicUsize,
    /// M4 共同基准：接收端广播来的「编号 0 点」（**本端**单调 µs）；i64::MIN = 未收到。
    /// 采集线程每帧前读一次原子量 —— 实时路径不加锁、不分配。
    epoch_us: Arc<AtomicI64>,
}

impl CaptureHub {
    /// 一个会话放手；最后一个会话放手才真正停采集。
    ///
    /// 采集线程自己会在这之后退出，这里只放下它的句柄（detach）—— 不在会话停止的路径上
    /// 阻塞等采集线程收尾：它可能正卡在一次有界读取里（读超时已缩短到不超过一帧周期 + 一帧宽限），
    /// 而会话该走就走。
    fn release(&self) {
        if self.subscribers.fetch_sub(1, Ordering::AcqRel) != 1 {
            return;
        }
        self.stop.store(true, Ordering::Relaxed);
        if let Ok(mut guard) = self.join.lock() {
            let _ = guard.take();
        }
    }

    /// M4：当前共同基准（本端单调 µs）；`i64::MIN` = 还没收到接收端广播。
    fn epoch_us_value(&self) -> i64 {
        self.epoch_us.load(Ordering::Relaxed)
    }

    /// M4：接收端广播的共同基准到达 —— 采集线程下一帧前就会读到并据此对齐编号。
    fn apply_epoch(&self, epoch_us: u64) {
        let value = i64::try_from(epoch_us).unwrap_or(i64::MAX);
        self.epoch_us.store(value, Ordering::Relaxed);
    }

    /// 采集线程是否已经停了（最后一个会话放手之后为 true，新的会话要重建枢纽）。
    fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// 共享采集帧：seq / sample_index 由枢纽**统一分配**，这就是「同一根时间轴」。
#[derive(Clone)]
struct HubFrame {
    seq: u32,
    sample_index: u32,
    pcm: Arc<Vec<f32>>,
    sealed_at: Instant,
}

/// 帧编号分配器（枢纽里唯一被所有会话共享的状态；单独成类型是为了能单测）。
#[derive(Debug, Clone, Copy, Default)]
struct HubClock {
    seq: u32,
    sample_index: u32,
    /// M4 共同基准：本端单调时钟上的「编号 0 点」（µs）。None = 未对齐，
    /// 沿用「本机启流瞬间」作原点。见 HubClock::align_epoch。
    start_at_us: Option<u64>,
}

impl HubClock {
    /// 接收端广播的共同基准落到本端时钟之后，把编号的 0 点钉到它。
    ///
    /// 为什么需要：两台发送端各自启流，sample_index 的原点就是各自启流的瞬间，
    /// 于是**同一个采样**在两条流上的编号差着几十毫秒；接收端按编号混音时，两路取到的
    /// 就不是同一时刻的声音。对齐之后两路的 sample_index = 0 落在同一个绝对时刻。
    fn align_epoch(&mut self, start_at_us: u64) {
        self.start_at_us = Some(start_at_us);
        self.sample_index = 0;
    }

    /// 取下一帧的编号并推进；序号回绕按 u32 语义（接收侧本来就按回绕判丢包）。
    ///
    /// 返回 None = 共同起点还没到：**这一帧不该发**。发出去它的编号在接收端是
    /// 「epoch 之前的时间」，会和另一路同样错位的帧混在一起 —— 那正是要修掉的东西。
    fn next(&mut self, frame_samples: u32, now_us: u64) -> Option<(u32, u32)> {
        if let Some(start) = self.start_at_us {
            if now_us < start {
                return None;
            }
            // 到点：编号从 0 起算（seq 继续递增 —— 它只管丢包检测，不承担时间轴语义）。
            self.start_at_us = None;
        }
        let current = (self.seq, self.sample_index);
        self.seq = self.seq.wrapping_add(1);
        self.sample_index = self.sample_index.wrapping_add(frame_samples);
        Some(current)
    }
}

/// 采集空闲时补静音帧的壁钟节拍器。
///
/// # 为什么在采集枢纽而不是 WASAPI 源里做
///
/// 「没有新 PCM」不只发生在 Windows loopback 的空闲端点：Android 采集源、合成源和测试源都
/// 可能连续返回 `Ok(None)` / 不足一帧。放在枢纽这一层，所有平台共用同一条**序号与样本时间轴**，
/// 且 `HubClock::next` 仍由同一处推进，多会话共享的 seq / sample_index 不会被拆成两套。
///
/// # 计时口径
///
/// `fill_due` 是「下一帧必须由零 PCM 补齐的判定时刻」：
/// - **有真实数据**：`on_real_samples` 按当前未满帧还缺多少样本，把判定点放在「这帧样本按
///   48 kHz 实时补齐所需时间」之后，再加一整帧宽限。设备事件/调度抖动在宽限内到达就不算静音，
///   不会插入虚假零帧。
/// - **无数据**：读超时正好落在 `fill_due`，此时只补「当前帧缺的样本数」，不预填下一帧；
///   下一判定点在原网格上加一帧周期，所以稳态静音严格按 `frame_ms` 产帧。
/// - **长停顿**：若线程被抢占到落后超过一帧，保留原网格会让下一拍立刻再补一次（突发）；
///   这里退回「现在 + 一帧周期」，保证最多每帧周期补一帧，恢复后不批量追赶。
#[derive(Debug, Clone, Copy)]
struct SilencePacer {
    period: Duration,
    grace: Duration,
    fill_due: Instant,
}

impl SilencePacer {
    fn new(frame_ms: u32, now: Instant) -> Self {
        let period = Duration::from_millis(u64::from(frame_ms.max(1)));
        // 半帧宽限只能是「接近」，整帧宽限才能吸收真正迟到一帧的设备事件/调度抖动：
        // 宽限只推迟进入静音后的第一帧与判定点，稳态静音补帧仍严格按一帧周期推进
        // （`on_silence_frame` 沿原网格加一帧，`read_timeout` 不再重复加宽限）。
        let grace = period;
        Self {
            period,
            grace,
            fill_due: now + period + grace,
        }
    }

    /// 采集源重建后重新对齐节拍（丢弃旧截止点，从头等一帧 + 宽限）。
    fn reset(&mut self, now: Instant) {
        self.fill_due = now + self.period + self.grace;
    }

    /// 下次读取最多阻塞到判定时刻；若已到点也至少等 1 ms，把机会留给刚到的真实数据。
    fn read_timeout(&self, now: Instant) -> Duration {
        let remaining = self.fill_due.saturating_duration_since(now);
        if remaining < Duration::from_millis(1) {
            Duration::from_millis(1)
        } else {
            remaining
        }
    }

    fn fill_due(&self) -> Instant {
        self.fill_due
    }

    /// 补帧判定点减掉一帧宽限，得到该帧按帧网格应封口的时刻。
    fn seal_time(&self, due: Instant) -> Instant {
        due.checked_sub(self.grace).unwrap_or(due)
    }

    /// 真实 PCM 进入组帧器后按「剩余样本数 × 帧周期 / 整帧样本数 + 宽限」重排判定点。
    fn on_real_samples(&mut self, now: Instant, buffered_samples: usize, frame_len: usize) {
        let len = u32::try_from(frame_len).unwrap_or(1).max(1);
        let need = u32::try_from(frame_len.saturating_sub(buffered_samples)).unwrap_or(len);
        let remaining = self.period * need / len;
        self.fill_due = now + remaining + self.grace;
    }

    /// 刚补完一帧零 PCM：默认沿原网格推进一帧；落后超过一帧时重置到「现在 + 一帧」。
    fn on_silence_frame(&mut self, now: Instant) {
        let next = self.fill_due + self.period;
        self.fill_due = if next <= now { now + self.period } else { next };
    }
}

/// 小步等待到指定时刻，期间检查和响应停止标志（避免一次睡满整个帧周期拖慢停流）。
fn wait_until(stop: &AtomicBool, target: Instant) {
    loop {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let now = Instant::now();
        if now >= target {
            return;
        }
        let step = (target - now).min(Duration::from_millis(5));
        std::thread::sleep(step);
    }
}

/// 共享采集帧在广播里的排队上限（帧数）。
const HUB_QUEUE_FRAMES: usize = 8;

/// 采集线程句柄。
struct CaptureHandle {
    frames: broadcast::Receiver<EncodedFrame>,
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
    /// §8 自适应码率的目标值：会话循环（1 Hz）写，采集线程在**下一次编码前**读到就生效。
    ///
    /// 用 `AtomicI32` 而不是 channel：采集线程是实时线程，读一个原子量不会阻塞也不会分配；
    /// 丢一拍读到的旧值最多让新码率晚 20 ms 生效，没有别的代价。
    target_bitrate_bps: Arc<AtomicI32>,
    /// M3 多会话：本会话挂在哪个共享采集枢纽上（停止时用来放手）。
    hub: Option<Arc<CaptureHub>>,
}

/// 采集线程产出的一个已编码帧。
#[derive(Clone)]
struct EncodedFrame {
    seq: u32,
    sample_index: u32,
    payload: Arc<[u8]>,
    sealed_at: Instant,
}

/// 播放线程要消费的一帧 PCM（48 kHz / f32 / 2ch 交错）。
struct PlaybackFrame {
    seq: u32,
    samples: Vec<f32>,
}

/// 接收侧排播状态（§7 预约播放）：组基准 + 换算用的时钟偏移 + 首帧样本基准。
#[derive(Debug, Clone, Copy, Default)]
struct PlayoutSync {
    /// 本地自由播放已起播后的下一拍；起步攒帧期间没有播放截止。
    next_tick: Option<Instant>,
    /// 发送端给的组基准；`None` = 不启用预约播放（走 M1 / M2 的本地游标）。
    schedule: Option<EpochSchedule>,
    /// 设置排播时的时钟偏移快照（对端 − 本机，µs）。
    offset_us: i64,
    /// 每帧样本数（48 kHz × frame_ms）。
    frame_samples: u32,
    /// 本流首个数据报的 (seq, sample_index)：序号 → 样本序号的换算基准。
    base: Option<(u32, u32)>,
}

impl PlayoutSync {
    /// 该序号对应的负载首样本序号（发送端按 48 kHz 单调递增，可由首帧推算）。
    fn sample_index_of(&self, seq: u32) -> Option<u32> {
        let (base_seq, base_sample) = self.base?;
        let frames = u64::from(seq.wrapping_sub(base_seq));
        let advance = frames.saturating_mul(u64::from(self.frame_samples));
        Some(base_sample.wrapping_add(advance as u32))
    }
}

/// 排播状态的共享句柄（会话任务写、播放线程读）。
type PlayoutSyncHandle = Arc<Mutex<PlayoutSync>>;

/// 播放管线句柄：发送端（会话任务）+ 停止标志 + 线程句柄 + §7 排播状态。
struct PlayoutHandle {
    frames: Sender<PlaybackFrame>,
    /// 「没进队」序号（满队列拒收或占位帧让位）的多槽位标记集 —— 播放游标据此跳队头恢复。
    rejected_marks: Arc<RejectedMarks>,
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
    sync: PlayoutSyncHandle,
    /// §4.1 音量：**每会话一份**（多会话各调各的），播放线程每帧取一次并走一个步长。
    gain: Arc<Mutex<GainState>>,
    /// M4 汇聚：本会话挂在哪台混音器上、用的是哪个源号（停止时要把这一路摘掉）。
    mixer: Option<PlayoutMix>,
    mix_source: Option<u32>,
    /// M4/FR-27：本会话的混音器槽位凭据 —— `Drop` 里据此让位（见下方 `Drop` 实现）。
    ///
    /// **每一路都持有它**（不再只有 owner 才拿）：接管是**懒**的，guest 随时可能成为 owner，
    /// 而每次成为 owner 都要有凭据让位。
    mix_slot: Arc<PlayoutMixSlot>,
}

impl PlayoutHandle {
    /// §7：记下本流首个数据报的序号与样本序号（只有第一次生效）。
    ///
    /// 之后所有包的样本序号都由它推算 —— 发送端按 48 kHz 单调递增，序号与样本序号只差一个常数。
    fn note_stream_base(&self, seq: u32, sample_index: u32) {
        if let Ok(mut sync) = self.sync.lock()
            && sync.base.is_none()
        {
            sync.base = Some((seq, sample_index));
        }
    }

    /// §4.1：把 SET_GAIN 落到本会话的播放上。
    ///
    /// 非法值（NaN / 负数 / 超上限）在这里就被拒绝 —— 上层据此记一条警告，
    /// 而不是让用户以为「音量调了但没反应」。
    fn set_gain(
        &self,
        gain: f32,
        ramp_ms: u32,
        frame_ms: u32,
    ) -> Result<u32, crate::gain::GainError> {
        let target = gain_x1000_from_f32(gain)?;
        let mut state = self.gain.lock().unwrap_or_else(|e| e.into_inner());
        state.set_target(target, ramp_ms, frame_ms)?;
        Ok(state.target_x1000())
    }

    /// §7：设置（或清除）预约播放基准，并返回是否真的启用了排播。
    fn set_schedule(
        &self,
        schedule: Option<EpochSchedule>,
        offset_us: i64,
        frame_samples: u32,
    ) -> bool {
        let Ok(mut sync) = self.sync.lock() else {
            return false;
        };
        sync.schedule = schedule;
        sync.offset_us = offset_us;
        sync.frame_samples = frame_samples.max(1);
        schedule.is_some()
    }

    /// 待播队列深度（帧数）。
    ///
    /// # 口径说明（别把它读成「播放器里积压了多少」）
    ///
    /// 这是**已解码、还没被播放线程取走**的帧数 —— 也就是引擎抖动缓冲本身。
    /// 起步按自适应目标攒 1--3 帧，此后每拍取走一帧；水位受调度抖动与收发速率差影响，
    /// 上限为 [`playback_queue_frames`]（按本条流的帧长换算）。它不包含 sink、Android PCM 环或
    /// AudioTrack 的水位。
    /// 曾经试过改用 `PlayoutSink::buffered_frames()`（播放器内部积压），但那是个**实现自定义**的量：
    /// 真实 WASAPI sink 与合成 sink 的语义不同，同一份遥测在两端会给出不可比的数字。
    /// 与其发布一个语义漂移的指标，不如发布一个定义精确的。
    fn depth_frames(&self) -> usize {
        self.frames.len()
    }

    fn limit_reorder_deadline(&self, deadline: Instant, period: Duration) -> Instant {
        let Ok(sync) = self.sync.lock() else {
            return deadline;
        };
        if sync.schedule.is_some() {
            return deadline;
        }
        let Some(next_tick) = sync.next_tick else {
            return deadline;
        };
        // 队列中的每帧可再供一拍；在缺帧拍前给定时器唤醒、PLC 和解码留出 2 ms。
        let queued = u32::try_from(self.depth_frames()).unwrap_or(u32::MAX);
        let due = next_tick + period.saturating_mul(queued);
        deadline.min(due.checked_sub(Duration::from_millis(2)).unwrap_or(due))
    }

    /// 队列是否不该再收掩盖占位帧 —— 接收侧占位帧据此**让位**（不进队，缺口标记给播放端）。
    ///
    /// 为什么占位帧要让位（优先级倒置修复）：`AudioReceiver::receive` 对一个长度为 N 的洞
    /// 会连发 N 帧掩盖、**最后**才是真实帧；若不加区分，占位帧会一路把队列顶到容量上限，
    /// 把真实音频拒掉 —— 占位帧不进队，播放端对那个洞自己会掩盖；真实帧被挤掉才是真丢音频。
    ///
    /// 让位线有两条，先到先让：
    /// ① 水位已达 `ceiling`（目标深度 + 一个重排窗，见 [`conceal_ceiling_frames`]）——
    ///    占位帧的职责只是防止播放端走到洞时欠载，水位已够时它是纯压载；
    /// ② 只剩最后一格 —— 兜底，把最后一格留给随后的真实帧。
    ///
    /// 单生产者（只有会话任务投递）：检查与投递之间队列只会被播放线程取短，没有反向竞态。
    fn should_yield_conceal(&self, ceiling: usize) -> bool {
        let len = self.frames.len();
        len >= ceiling.max(1)
            || self
                .frames
                .capacity()
                .is_some_and(|capacity| len + 1 >= capacity)
    }

    /// 主动不进队的占位帧：把缺口标记给播放端（与满队列拒收同一条 [`RejectedMarks`] 恢复路径），
    /// 游标走到缺口时一次跳到队头，而不是逐拍补掩盖。
    fn note_dropped_seq(&self, seq: u32) {
        self.rejected_marks.mark(seq);
    }

    /// 非阻塞投递一帧；返回 `false` 表示队列已满（调用方负责计 `late_drops`）。
    fn try_push(&self, frame: PlaybackFrame) -> bool {
        let seq = frame.seq;
        match self.frames.try_send(frame) {
            Ok(()) => true,
            Err(crossbeam_channel::TrySendError::Full(_)) => {
                self.rejected_marks.mark(seq);
                false
            }
            Err(crossbeam_channel::TrySendError::Disconnected(_)) => false,
        }
    }
}

/// 被拒/让位缺口的**多槽位**标记集（docs/75 的单槽 `rejected_seq` 的继任者）。
///
/// 为什么单槽不够（2026-10-13 真机，docs/76）：播放游标比接收前沿落后「水位深度」
/// （300 ms 容量下最多 30 个序号），单槽在这段窗口里只记得到一个缺口；而占位帧让位
/// （`push_playback_frame`）与满队列拒收在弱网波动期**成簇**出现 —— 槽位被占时后到的
/// 缺口标记被丢弃，播放端对它只能走「逐拍追赶（C 线）+ 深度 +1 升档 + Hold 补水」的
/// 贵路径，听感卡顿与水位爬升由此而来（现场 1324 s：C 459 / B 1065）。
///
/// 写侧只有会话任务（单生产者），读侧只有播放线程（单消费者），全原子、免锁。
/// 16 槽的依据：在窗缺口 ≤ 「队列容量 30 + 重排在飞 ~18」个序号里的洞数，
/// 正常丢包形态远远装得下；槽满时轮转覆盖最旧 —— 被覆盖的那个洞退回贵路径，
/// 与单槽时代的最坏行为相同，不会更糟。
struct RejectedMarks {
    slots: [AtomicU64; REJECTED_MARK_SLOTS],
    /// 槽位全满时的轮转覆盖游标（设计上不该走到，见上）。
    next_overwrite: AtomicUsize,
}

/// 见 [`RejectedMarks`]：覆盖「队列容量 30 + 重排在飞 18」的全部在窗序号，再留一倍余量。
///
/// docs/78 §B（2026-10-22 真机）：原值 16 的设计前提是「在窗**缺口数**不会超过队列容量」，
/// 现场实测 `catchupGaps=1209 / queueRejects=5104` —— 缺口数比队列容量高两个数量级，
/// 槽位被反复轮转覆盖，绝大多数缺口因此拿不到标记、只能退回逐拍追赶。
/// 扩到 64 让散点缺口仍走已验收的跳队头快路径；雪崩场景由 `CATCHUP_JUMP_DISTANCE` 兜底。
const REJECTED_MARK_SLOTS: usize = 64;

/// docs/78 §A：队头帧超前游标多少帧时，放弃逐拍追赶、**一次跳队头**。
///
/// 为什么是 2 而不是「队列容量量级」：
/// - `missing_tick_advances_cursor_and_late_frame_is_never_played` 与
///   `full_queue_rejection_marks_every_gap_and_recovers_at_each_accepted_frame`
///   两个守护用例都只钉住 `distance == 1` 必须逐拍掩盖 ⇒ 2 是安全下界；
/// - 真机现场 `catchupFrames / catchupGaps = 4751 / 1209 ≈ 3.9`，平均缺口才 4 帧；
///   取 30 会一个都跳不到，A 形同虚设。
///
/// 代价：时间轴前移 `distance` 帧。非排播（单机收发）下无外显代价；
/// 排播模式下本函数收到的 `rejected_marks` 恒为 `None`，A 不生效（见调用点门控）。
const CATCHUP_JUMP_DISTANCE: u32 = 2;

impl RejectedMarks {
    fn new() -> Self {
        Self {
            slots: std::array::from_fn(|_| AtomicU64::new(0)),
            next_overwrite: AtomicUsize::new(0),
        }
    }

    /// 标记一个「不会进队」的序号。优先占空槽；槽满时轮转覆盖最旧（那个洞退回贵路径）。
    ///
    /// 高位是有效标记：避免序号 0 与空槽混淆。
    fn mark(&self, seq: u32) {
        let value = (1u64 << 32) | u64::from(seq);
        for slot in &self.slots {
            if slot
                .compare_exchange(0, value, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
            {
                return;
            }
        }
        let slot = self.next_overwrite.fetch_add(1, Ordering::Relaxed) % REJECTED_MARK_SLOTS;
        self.slots[slot].store(value, Ordering::Relaxed);
    }

    /// 播放游标眼前的缺口 `[expected, expected+distance)` 是否包含被标记的序号。
    ///
    /// 顺手做两件清洁：命中的槽清掉（缺口已被跳过，标记不得影响后面的洞）；
    /// 落在游标**身后**的陈旧标记（永远等不到游标的洞）也清掉，槽位还给大家。
    fn covers_gap(&self, expected: u32, distance: u32) -> bool {
        let mut covered = false;
        for slot in &self.slots {
            let marked = slot.load(Ordering::Relaxed);
            if marked >> 32 == 0 {
                continue;
            }
            let rejected_distance = (marked as u32).wrapping_sub(expected);
            if rejected_distance >= (1 << 31) {
                slot.store(0, Ordering::Relaxed); // 已在游标身后：陈旧标记
            } else if !covered && rejected_distance < distance {
                slot.store(0, Ordering::Relaxed);
                covered = true;
            }
        }
        covered
    }

    #[cfg(test)]
    fn is_marked(&self, seq: u32) -> bool {
        self.slots
            .iter()
            .any(|slot| slot.load(Ordering::Relaxed) == (1u64 << 32) | u64::from(seq))
    }
}

/// 句柄被 drop 即收工：停线程、还混音源号、owner 让位。
///
/// # 为什么把这三件事放在 `Drop` 里（FR-27 审计 §4 的清单）
///
/// 播放句柄的退出路径不止「正常停止」一条：会话收尾（`stop_playout`）、`CloseStream`、
/// 建立播放管线失败、句柄被替换、引擎关闭……只在 `stop_playout` 里做清理，别的路径就会
/// 留下「线程还活着 + 源号没还 + owner 标志还立着」—— 后者的后果很具体：下一个会话抢不到
/// owner，于是又落回「有混音器但没人写设备」的哑状态。
impl Drop for PlayoutHandle {
    fn drop(&mut self) {
        // ① 让播放线程在下一拍退出（幂等：正常停止时 `stop_playout` 已经置过）。
        self.stop.store(true, Ordering::Relaxed);
        // ② M4：把这一路从混音器里摘掉 —— 停了就不该再占路数（否则重连几次就撞上 8 路上限）。
        if let (Some(mixer), Some(source)) = (self.mixer.as_ref(), self.mix_source)
            && let Ok(mut guard) = mixer.lock()
        {
            guard.remove_source(source);
        }
        // ③ M4/FR-27：owner **立刻**让位，不等播放线程 join 完。
        //    让位必须发生在别的会话尝试接管之前，否则它们一直抢不到 owner。
        //    世代 CAS：只有「仍是当前 owner」的这一路清得掉，旧 owner 迟到的退出不会误清新 owner。
        if let Some(source) = self.mix_source {
            release_playout_owner(&self.mix_slot, source);
        }
    }
}

/// 播放线程侧的 owner 让位守卫（FR-27）。
///
/// owner 线程自己也会死：设备被拔、写失败、建 sink 失败、线程 panic。三种情况都不经过
/// `PlayoutHandle`，所以线程必须自带一份让位凭据 —— `Drop` 保证**任何**退出路径都让位。
struct PlayoutOwnerGuard {
    slot: Arc<PlayoutMixSlot>,
    /// 本路的源号（世代凭据）。
    source: u32,
}

impl Drop for PlayoutOwnerGuard {
    fn drop(&mut self) {
        release_playout_owner(&self.slot, self.source);
    }
}

async fn stop_capture(handle: &mut Option<CaptureHandle>) {
    if let Some(handle) = handle.take() {
        handle.stop.store(true, Ordering::Relaxed);
        join_audio_thread(handle.join).await;
        // 放手共享采集：最后一个会话放手时采集线程才会停（M3 多会话）。
        if let Some(hub) = handle.hub.as_ref() {
            hub.release();
        }
    }
}

/// 停止并等待播放线程退出；先断开帧通道唤醒接收，再在阻塞池 join。
/// 会话退出即代表其平台回调已停止，不再把旧回调带入下一次引擎启动。
///
/// 「置 stop / 摘路数 / owner 让位」三件事都集中在 `PlayoutHandle::drop`（见其文档）：
/// 这里只负责把线程句柄取出来，**先 drop 句柄再 join** —— 让位必须立刻生效，
/// 等 join 会让重连后的新会话抢不到 owner，落回「有混音器但没人写设备」。
async fn stop_playout(handle: &mut Option<PlayoutHandle>) {
    if let Some(mut handle) = handle.take() {
        let join = handle.join.take();
        drop(handle);
        join_audio_thread(join).await;
    }
}

async fn join_audio_thread(join: Option<std::thread::JoinHandle<()>>) {
    if let Some(join) = join {
        let _ = tokio::task::spawn_blocking(move || join.join()).await;
    }
}

/// 取下一帧编码结果；没有采集管线时永久挂起（`select!` 需要一个永不就绪的分支）。
async fn next_encoded(
    handle: &mut Option<CaptureHandle>,
    budget: Duration,
    telemetry: &Mutex<TelemetryAggregator>,
) -> Option<EncodedFrame> {
    let Some(handle) = handle else {
        return std::future::pending().await;
    };
    next_fresh_encoded(&mut handle.frames, budget, telemetry).await
}

async fn next_fresh_encoded(
    frames: &mut broadcast::Receiver<EncodedFrame>,
    budget: Duration,
    telemetry: &Mutex<TelemetryAggregator>,
) -> Option<EncodedFrame> {
    loop {
        let dropped = match frames.recv().await {
            Ok(frame) if frame.sealed_at.elapsed() < budget => return Some(frame),
            Ok(_) => 1,
            Err(broadcast::error::RecvError::Lagged(skipped)) => skipped,
            Err(broadcast::error::RecvError::Closed) => return None,
        };
        if let Ok(mut stats) = telemetry.lock() {
            stats.record_tx_queue_drop(dropped);
            stats.record_late_drops(u32::try_from(dropped).unwrap_or(u32::MAX));
        }
    }
}

/// 采集枢纽线程：**在本线程内**创建 `CaptureSource`（`!Send`，谁用谁建）。
///
/// 它只干一件事：把采集到的 PCM 切成固定帧长、编号、广播出去。编码留给各会话自己 ——
/// 于是「同一串帧、同一套编号」被全组共享，而每会话仍可各用自己的码率。
fn start_capture_hub(
    factory: CaptureFactory,
    tap: Option<Arc<MeasurementTap>>,
    frame_ms: u32,
) -> Result<CaptureHub, AudioLinkError> {
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), AudioLinkError>>();
    let (frames, _rx) = broadcast::channel::<HubFrame>(HUB_QUEUE_FRAMES);
    let frames_tx = frames.clone();
    let stop = new_stop_flag();
    let thread_stop = Arc::clone(&stop);
    // M4：共同基准由会话线程写、采集线程读（i64::MIN = 还没收到接收端广播）。
    let epoch_us = Arc::new(AtomicI64::new(i64::MIN));
    let thread_epoch = Arc::clone(&epoch_us);
    let sample_origin_us = Arc::new(AtomicU64::new(u64::MAX));
    let thread_origin = Arc::clone(&sample_origin_us);
    let id = now_monotonic_us();
    let meter = Arc::new(crate::supply::CaptureMeter::default());
    let observer = Arc::downgrade(&meter);

    let join = std::thread::Builder::new()
        .name("audiolink-capture-hub".to_string())
        .spawn(move || {
            hub_main(
                factory.as_ref(),
                tap,
                frame_ms,
                thread_stop,
                frames_tx,
                ready_tx,
                thread_epoch,
                thread_origin,
                meter,
            );
        })
        .map_err(|_| AudioLinkError::bad_request("failed to spawn capture hub thread"))?;

    // 等采集源建好并过了「零重采样」断言再返回 —— 否则调用方会以为推流已经开始，
    // 而失败只留在一条日志里（旧版「异常即永久静音」的复发路径）。
    match ready_rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(())) => {
            tokio::spawn(crate::supply::log_capture(observer, id));
            Ok(CaptureHub {
                id,
                sample_origin_us,
                frames,
                stop,
                join: Mutex::new(Some(join)),
                subscribers: AtomicUsize::new(0),
                epoch_us,
            })
        }
        Ok(Err(error)) => Err(error),
        Err(_) => Err(AudioLinkError::bad_request(
            "capture source did not report readiness in time",
        )),
    }
}

/// 把组帧器里已就绪的帧编号、记录探针并广播出去。
///
/// 真实数据帧的 `sealed_at` 沿用原位（取当前时刻）；静音补出的帧传入其应封口时刻
/// `sealed_at_override` —— 它可能比实际补帧时刻早一帧宽限，下游据此看到的仍是正常节拍。
#[allow(clippy::too_many_arguments)]
fn publish_ready_frames(
    chunker: &mut FrameChunker,
    clock: &mut HubClock,
    applied_epoch: &mut i64,
    epoch_us: &AtomicI64,
    frame_samples: u32,
    tap: Option<&Arc<MeasurementTap>>,
    sample_origin_us: &AtomicU64,
    meter: &crate::supply::CaptureMeter,
    frames: &broadcast::Sender<HubFrame>,
    sealed_at_override: Option<Instant>,
) {
    while let Some(frame) = chunker.next_frame() {
        // M4：接收端广播的共同基准一到，编号就对到同一条时间轴上（只在这儿改一次）。
        let want_epoch = epoch_us.load(Ordering::Relaxed);
        if want_epoch != *applied_epoch {
            *applied_epoch = want_epoch;
            if let Ok(start_at_us) = u64::try_from(want_epoch) {
                clock.align_epoch(start_at_us);
                tracing::info!(start_at_us, "M4 发送端已对齐接收端广播的共同基准");
            }
        }
        let sealed_at = sealed_at_override.unwrap_or_else(Instant::now);
        let now_us = now_monotonic_us();
        let Some((seq, sample_index)) = clock.next(frame_samples, now_us) else {
            // 共同起点还没到：这一帧不发（它的编号在接收端没有可比性）。
            continue;
        };
        // 探针记在枢纽这一层：一帧只封口一次，多会话不会各记一遍。
        if let Some(tap) = tap.as_ref() {
            tap.record_sealed(seq, sealed_at);
        }
        sample_origin_us.store(
            now_us.saturating_sub(u64::from(sample_index) * 1_000_000 / 48_000),
            Ordering::Release,
        );
        meter.sealed.record(seq, now_us);
        let hub_frame = HubFrame {
            seq,
            sample_index,
            pcm: Arc::new(frame.to_vec()),
            sealed_at,
        };
        // 没有订阅者时发送会失败（旧的帧被丢掉）—— 那是「会话都停了、采集还没停」的正常瞬态。
        let _ = frames.send(hub_frame);
    }
}

/// 采集枢纽线程：**在本线程内**创建 `CaptureSource`（`!Send`，谁用谁建）。
///
/// 它只干一件事：把采集到的 PCM 切成固定帧长、编号、广播出去。编码留给各会话自己 ——
/// 于是「同一串帧、同一套编号」被全组共享，而每会话仍可各用自己的码率。
///
/// # 静音期间保持帧节奏（docs/88）
///
/// 采集源空闲（WASAPI loopback 端点无渲染活动时事件超时返回 `Ok(None)`）并不等于没有流：
/// 若此时停止产帧，发送端 seq / sample_index 冻结，接收端无法用序号连续性区分「发送端静音」
/// 与「网络丢包/延迟」。所以枢纽在 **没有真实 PCM 到达时按 `frame_ms` 节奏补零 PCM**，
/// 让每一帧仍走正常组帧 → 编号 → 各会话 Opus 编码路径（默认 DTX 关闭，全零输入产出的仍是
/// 非空有效 Opus 静音帧）。
///
/// 关键时序约束：
/// - 读取超时跟着 `SilencePacer` 的判定时刻走（最多一帧周期 + 一帧宽限），不再用 200 ms，
///   停止标志最迟在一个判定窗口内被看到；
/// - 真实数据到时只补「当前帧缺的零样本」，绝不预填下一帧，真实→静音→真实切换的样本与
///   序号都连续；
/// - 判定加一整帧宽限吸收设备事件/调度抖动，活跃真实流不会因为一次迟到被插入多余零帧；
/// - 掉落/长停顿后不批量追赶，最多每帧周期补一帧，避免接收端成批到达。
#[allow(clippy::too_many_arguments)]
fn hub_main(
    factory: &(dyn Fn() -> Result<Box<dyn CaptureSource>, AudioError> + Send + Sync),
    tap: Option<Arc<MeasurementTap>>,
    frame_ms: u32,
    stop: Arc<AtomicBool>,
    frames: broadcast::Sender<HubFrame>,
    ready_tx: std::sync::mpsc::Sender<Result<(), AudioLinkError>>,
    epoch_us: Arc<AtomicI64>,
    sample_origin_us: Arc<AtomicU64>,
    meter: Arc<crate::supply::CaptureMeter>,
) {
    // 补静音帧要按 10/20 ms 准点唤醒；Windows 默认 15.6 ms 粒度会把 10 ms 帧拖成 15.6 ms，
    // 与编码/播放线程同一口径把粒度提到 1 ms（docs/70）。
    #[cfg(windows)]
    let _timer_resolution = TimerResolutionGuard::new();
    boost_audio_thread_priority();
    let open_capture = || {
        let source = factory().map_err(|error| audio_error(&error))?;
        require_unified_format("capture", source.backend_name(), source.device_format())?;
        Ok::<_, AudioLinkError>(source)
    };
    let mut capture = match open_capture() {
        Ok(source) => source,
        Err(error) => {
            let _ = ready_tx.send(Err(error));
            return;
        }
    };

    let mut chunker = match FrameChunker::new(frame_ms, HUB_QUEUE_FRAMES * 2) {
        Ok(chunker) => chunker,
        Err(error) => {
            let _ = ready_tx.send(Err(audio_error(&error)));
            return;
        }
    };

    let _ = ready_tx.send(Ok(()));

    // 编号由枢纽统一分配：这是「全组同一根时间轴」的唯一来源。
    let mut clock = HubClock::default();
    let mut applied_epoch = i64::MIN;
    let frame_samples = frame_ms.saturating_mul(48_000) / 1000;
    let frame_len = chunker.frame_len();
    // 静音补帧用的全零缓冲：开局分配一次，稳态零分配。
    let zero_pcm = vec![0.0f32; frame_len];
    let mut pacer = SilencePacer::new(frame_ms, Instant::now());
    let mut samples: Vec<f32> =
        Vec::with_capacity(usize::try_from(frame_samples.saturating_mul(8)).unwrap_or(7_680));

    while !stop.load(Ordering::Relaxed) {
        let timeout = pacer.read_timeout(Instant::now());
        let mut idle = false;
        match capture.read(&mut samples, timeout) {
            Ok(Some(packet)) => {
                if packet.discontinuity {
                    meter.discontinuities.fetch_add(1, Ordering::Relaxed);
                }
                if samples.is_empty() {
                    // 空包不推进样本时间轴，但也不能按「有新数据」重排截止点。
                    idle = true;
                } else {
                    let before = chunker.ready_frames();
                    chunker.push(&samples);
                    let completed = chunker.ready_frames().saturating_sub(before);
                    meter
                        .real_frames
                        .fetch_add(completed as u64, Ordering::Relaxed);
                    pacer.on_real_samples(Instant::now(), chunker.buffered_samples(), frame_len);
                    publish_ready_frames(
                        &mut chunker,
                        &mut clock,
                        &mut applied_epoch,
                        &epoch_us,
                        frame_samples,
                        tap.as_ref(),
                        &sample_origin_us,
                        &meter,
                        &frames,
                        None,
                    );
                }
            }
            Ok(None) => {
                let stats = capture.stats();
                meter
                    .read_timeouts
                    .store(stats.read_timeouts, Ordering::Relaxed);
                meter
                    .empty_wakeups
                    .store(stats.empty_wakeups, Ordering::Relaxed);
                // 空闲端点零数据不是错误（坑清单 #12）：绝不报错断流；由下面的静音补帧保持节奏。
                idle = true;
            }
            Err(error) => {
                tracing::warn!(%error, "capture lost; reopening the selected endpoint");
                capture.stop();
                drop(capture);
                chunker.reset();
                let mut backoff_ms = 250;
                loop {
                    std::thread::sleep(Duration::from_millis(backoff_ms));
                    if stop.load(Ordering::Acquire) {
                        return;
                    }
                    if let Ok(source) = open_capture() {
                        capture = source;
                        pacer.reset(Instant::now());
                        break;
                    }
                    backoff_ms = (backoff_ms * 2).min(2_000);
                }
                continue;
            }
        }

        if !idle || stop.load(Ordering::Relaxed) {
            continue;
        }

        let due = pacer.fill_due();
        let now = Instant::now();
        if now < due {
            // 采集源未按超时阻塞（立即返回 `Ok(None)` / 空包）：睡到判定时刻，避免忙等。
            wait_until(&stop, due);
            if stop.load(Ordering::Relaxed) {
                break;
            }
        }
        // 没有订阅者（会话还没订阅编码帧或正在收尾的瞬态）：不补静音帧、不推进编号；
        // 只按周期等待，等订阅者出现后下一帧再恢复节奏。
        if frames.receiver_count() == 0 {
            pacer.on_silence_frame(Instant::now());
            continue;
        }
        // 到点仍无真实 PCM：只补当前未满帧缺的零样本（不预填下一帧），走正常组帧/编号/编码。
        let need = frame_len.saturating_sub(chunker.buffered_samples());
        let before = chunker.ready_frames();
        if need > 0 {
            chunker.push(&zero_pcm[..need]);
        }
        let completed = chunker.ready_frames().saturating_sub(before);
        meter
            .filled_frames
            .fetch_add(completed as u64, Ordering::Relaxed);
        pacer.on_silence_frame(Instant::now());
        publish_ready_frames(
            &mut chunker,
            &mut clock,
            &mut applied_epoch,
            &epoch_us,
            frame_samples,
            tap.as_ref(),
            &sample_origin_us,
            &meter,
            &frames,
            Some(pacer.seal_time(due)),
        );
    }

    capture.stop();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AudioCopy {
    Primary,
    Redundant,
}

/// 把一帧编码音频封成 `AUDIO` 数据报并发出（**不含遥测**）。
///
/// 抽出来是为了 NACK 重传能复用同一条编码路径：重传不是「新的一帧」，绝不能进 `expected` 分母
/// （否则丢包率会被自己的重传擦干净 —— 那是最糟的一类自欺）。
async fn send_audio_frame(
    connection: &Connection,
    stream_id: u32,
    epoch_id: u64,
    seq: u32,
    sample_index: u32,
    payload: &[u8],
    flags: Flags,
) -> Result<(), AudioLinkError> {
    let budget = connection.max_audio_payload();

    // 单帧超过预算说明码率档与 MTU 不匹配（架构 §12 技术债：应用层分片属 M2+）。
    // 明确拒绝并把这一帧丢掉，而不是发出去让对端解不出来 —— 后者会表现成「对端一直没声音」，
    // 而这里至少会留下一条带具体字节数的错误。
    if payload.len() > budget {
        return Err(AudioLinkError::owned(
            ErrorCode::CodecUnsupported,
            format!(
                "opus frame of {} B exceeds the {} B datagram budget; \
                 lower the bitrate or shorten the frame",
                payload.len(),
                budget
            ),
        ));
    }

    let header = AudioDatagramHeader {
        version: audiolink_types::PROTO_MAJOR,
        ptype: Ptype::Audio,
        flags,
        stream_id,
        seq,
        sample_index,
        epoch_id,
    };
    let bytes = AudioDatagram { header, payload }.encode_to_vec()?;
    connection
        .send_datagram(&bytes)
        .await
        .map_err(|e| net_error(&e))?;
    Ok(())
}

/// 发送一个主音频数据报或延迟一帧的冗余副本（含本机**发送侧**遥测）。
async fn transmit_audio(
    connection: &Connection,
    stream_id: u32,
    epoch_id: u64,
    frame: &EncodedFrame,
    session: &Arc<PeerSession>,
    copy: AudioCopy,
    codec: &CodecConfig,
) -> Result<(), AudioLinkError> {
    // flags 由**本端档位**决定（发送方向永远用本地 codec，见 `stream_flags` 的契约）。
    let flags = with_copy(stream_flags(codec), copy);
    send_audio_frame(
        connection,
        stream_id,
        epoch_id,
        frame.seq,
        frame.sample_index,
        &frame.payload,
        flags,
    )
    .await?;

    if let Ok(mut telemetry) = session.telemetry.lock() {
        if copy == AudioCopy::Primary {
            telemetry.tx_primary.record(frame.seq, now_monotonic_us());
            telemetry.record_expected();
        }
        telemetry.record_received(frame.payload.len());
    }
    Ok(())
}

/// 收到一个音频数据报：解码 → 推给播放线程。
///
/// # 收费口径（为什么这里每一处计数都不能省）
///
/// 接收侧是**唯一**能看见「真实丢包」的地方：`expected = received + lost`，
/// 分母必须把丢掉的包也算进去，否则丢包率会系统性偏低，而 M2 的自适应码率就建在这个数字上。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct ReceiveReport {
    expected: u32,
    lost: u32,
    plc: u32,
    late_drops: u32,
    /// B 线分量（docs/73 §2 P0）：`late_drops` 里「因待播队列满被 `try_push` 拒收」的那部分
    /// （`late_drops` 还包含「包本身就迟到」的另一部分，两者必须能分开数）。
    ///
    /// 口径说明：掩盖占位帧在队列只剩一格时**主动让位**（见 [`Emission`] 与
    /// `receive_audio`），让位不算拒收、不进这个计数 —— 这里的每次计数都有真音频损失。
    queue_rejects: u32,

    // docs/77 §7.7：把 `queue_rejects` 按**被拒的帧类**拆开。
    /// 被拒的是掩盖占位帧：说明让位线（`conceal_ceiling`）该下调，没有真音频损失。
    reject_conceal: u32,
    /// 被拒的是真实解码帧：这才是**真丢音频**，高则说明洞太大或容量不够。
    reject_real: u32,
}

/// `AudioReceiver::receive` 投递的帧类：接收侧掩盖占位帧 / 真实解码帧。
///
/// 为什么要分开标：对长度为 N 的序号洞，`receive` 连发 N 帧掩盖、**最后**才是真实帧。
/// 队列只剩最后一格时占位帧必须让位（占位帧不进队，播放端对那个洞自己掩盖；真实帧被挤掉
/// 才是真丢音频）—— 不加区分的话，占位帧会占掉最后的空位、把真实帧拒掉（优先级倒置）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Emission {
    /// 接收侧掩盖生成的占位帧（可让位）。
    Conceal,
    /// 真实解码帧（队列的最后一格永远留给它）。
    Real,
    /// **超掩盖上限的洞**（docs/77 §S1）：`frame.seq` 是洞的首序号、`samples` 为空。
    ///
    /// 为什么要有它：`receive` 在 `gap > max_conceal_frames` 时**已经重建了解码器**（判定为
    /// 时间轴重建），但播放侧不知情，只能逐拍补掩盖 —— 那一串拍不消费队列，净增 D-1 帧，
    /// 撞满容量后就是 docs/77 §3.3 的水位棘轮。这个变体把「接收侧已判定的大洞」交给播放侧，
    /// 让它走已有的 `ReadyAfterRejectedGap` 快路径（D 拍压成 1 拍）。
    ///
    /// 让位 ≠ 拒收：它不进队、不记 `queue_rejects`，只 `note_dropped_seq` 标记缺口。
    Hole,
}

/// 接收方向**由帧长派生**的全部状态，打包成一个可以整体重建的单元。
///
/// # 为什么要打包（而不是散在会话循环里的局部变量）
///
/// 帧长联动要求「协商出新的帧长后，下面这些**同时**换档」：
///
/// - `audio_receiver`：解码器 / 掩盖器 / PCM 缓冲长度 / 最大掩盖帧数；
/// - `packet_reorder`：重排窗口的等待周期就是帧长；
/// - `frame_period` / `frame_us`：播放节奏与自适应抖动的换算基准。
///
/// 散着写时「换档」要改五个变量，漏一个就是**半换档** —— 那种状态比不换更隐蔽：
/// 解码按新帧长、重排窗口还按旧帧长等，症状是「偶发丢帧」而不是整段发闷。
/// 打包之后只有一条路径能换档（[Self::retarget]），漏改在这种形状下写不出来。
struct StreamRxState {
    /// 有效帧长（ms）：本条流**真实使用**的帧长，由 `OPEN_STREAM` 协商得到。
    frame_ms: u32,
    /// 一拍的长度（重排窗口 / 播放节奏）。
    frame_period: Duration,
    /// 一拍的长度（µs，自适应抖动的换算基准）。
    frame_us: u32,
    /// 接收解码态（解码器 + 掩盖器 + 缓冲）。
    audio_receiver: AudioReceiver,
    /// 一帧有界重排窗口。
    packet_reorder: PacketReorderBuffer,
    /// `FRAME_10MS` 标志位与有效帧长**不符**的音频包数（本会话累计）。
    ///
    /// 为什么要有这个计数：这项不一致**不中断、不断流、不报错给用户**（帧长是软约定，
    /// 硬断开只会把一条本来还能听的流变成彻底没声音），但「两端档位不一致」必须留下可查的
    /// 证据 —— 否则它又是一个「只有听感是坏的、遥测全绿」的坑。形状沿用现有累计计数。
    flag_mismatches: u64,
}

impl StreamRxState {
    fn reorder_deadline(&self, playback: Option<&PlayoutHandle>) -> Option<tokio::time::Instant> {
        let network = self.packet_reorder.next_deadline()?;
        let deadline = playback.map_or(network, |handle| {
            handle.limit_reorder_deadline(network, self.frame_period)
        });
        Some(tokio::time::Instant::from_std(deadline))
    }

    /// 按给定有效帧长建一整套接收态。
    fn new(codec: CodecConfig, frame_ms: u32, max_target_ms: u64) -> Result<Self, AudioError> {
        let frame_ms = frame_ms.max(1);
        let effective = effective_codec(codec, frame_ms);
        Ok(Self {
            frame_ms,
            frame_period: Duration::from_millis(u64::from(frame_ms)),
            frame_us: frame_ms.saturating_mul(1_000),
            audio_receiver: AudioReceiver::new(effective)?,
            packet_reorder: PacketReorderBuffer::new(
                Duration::from_millis(u64::from(frame_ms)),
                max_target_ms,
            ),
            flag_mismatches: 0,
        })
    }

    /// 换到新的有效帧长：全部派生量**一起**重建。
    ///
    /// 重建而不是「改字段」：`OpusDecoder` 的帧长在构造时就固定了，中途改长度只会让解码
    /// 失败并静默走掩盖 —— 那正是本次要根治的症状。返回错误时解码态保持原样（帧长没变），
    /// 调用方据此决定是否降级处理。
    fn retarget(
        &mut self,
        codec: CodecConfig,
        frame_ms: u32,
        max_target_ms: u64,
    ) -> Result<(), AudioError> {
        let frame_ms = frame_ms.max(1);
        let effective = effective_codec(codec, frame_ms);
        let receiver = AudioReceiver::new(effective)?;
        self.audio_receiver = receiver;
        self.packet_reorder =
            PacketReorderBuffer::new(Duration::from_millis(u64::from(frame_ms)), max_target_ms);
        self.frame_ms = frame_ms;
        self.frame_period = Duration::from_millis(u64::from(frame_ms));
        self.frame_us = frame_ms.saturating_mul(1_000);
        // 计数不清零：它是「这一段会话里发生过多少次不一致」的累计口径，
        // 换档之后仍然该看得到换档前的那些。
        Ok(())
    }

    /// 本包 `FRAME_10MS` 位与有效帧长是否一致；不一致时计数。
    ///
    /// # 契约
    ///
    /// `FRAME_10MS`（bit2）冻结的语义是「**该流**使用 10 ms 帧长」，它描述的是**流**而不是
    /// 单个包。所以校验口径是「这一位 ⇔ 本条流的有效帧长是 10 ms」，两边必须同真同假：
    ///
    /// - 有效帧长 10 ms + 位已置 → 一致；
    /// - 有效帧长 ≠ 10 ms + 位未置 → 一致；
    /// - 其余两种组合 → 不一致（记数 + `warn`，**不断流**）。
    ///
    /// 用 `Flags::contains` 而不是 `bits() & 4`：它是「全部包含」语义，与本仓库其它
    /// flags 判定（`FEC_REDUNDANT`）保持同一读法。
    fn observe_frame_flag(&mut self, flags: Flags) -> bool {
        let expects_10ms = self.frame_ms == 10;
        let declared_10ms = flags.contains(Flags::FRAME_10MS);
        if declared_10ms == expects_10ms {
            return true;
        }
        self.flag_mismatches = self.flag_mismatches.saturating_add(1);
        false
    }
}

/// 把「本地档位」与「本条流的有效帧长」合成接收侧真正要用的 codec。
///
/// # 契约
///
/// **只有 `frame_ms` 跟随发送端**，其余参数（码率 / 复杂度 / 应用模式 / FEC / VBR）保持本地 ——
/// 它们描述的是**本端**的解码能力与偏好，不是对端的编码选择；把它们一起改了等于让对端悄悄
/// 决定本端的解码配置，那不在「帧长联动」的契约里。
fn effective_codec(local: CodecConfig, frame_ms: u32) -> CodecConfig {
    CodecConfig {
        frame_ms: frame_ms.max(1),
        ..local
    }
}

/// 从 `OPEN_STREAM.codec_prefs` 选出本条流的有效帧长（ms）。
///
/// # 契约
///
/// 取**第一个** `Opus` 项的 `frame_ms`（prefs 按优先级降序，见 `OpenStreamPayload` 的文档）；
/// 合法值 ∈ {10, 20, 40, 60}（`is_supported_frame_ms`）。以下情况**一律回退本地档**：
///
/// - prefs 里没有 `Opus` 项（只有 `Pcm16`，或干脆是空的）；
/// - 第一个 `Opus` 项的 `frame_ms` 不在合法集合里（对端版本更新 / 载荷损坏）。
///
/// 回退而不是拒绝：帧长不合法时最可能的解释是「对端比我们新」，而本地档一定自洽，
/// 继续用本地档解出来的音频至少有声音；拒绝开流则会让用户完全听不到。
fn negotiated_frame_ms(prefs: &[CodecPref], local_frame_ms: u32) -> u32 {
    for pref in prefs {
        if let CodecPref::Opus { frame_ms, .. } = pref {
            let candidate = u32::from(*frame_ms);
            if audiolink_audio::is_supported_frame_ms(candidate) {
                return candidate;
            }
            // 第一个 Opus 项就是非法的：**不再往后找**。继续找等于用第二优先级覆盖发送端的
            // 首选，而首选非法本身就说明这次协商的前提已经坏了 —— 回退本地档是更诚实的处置。
            tracing::warn!(
                frame_ms = candidate,
                local_frame_ms,
                "OPEN_STREAM 的帧长非法，回退本地档"
            );
            return local_frame_ms.max(1);
        }
    }
    local_frame_ms.max(1)
}

/// 单路接收解码状态：序号时间轴、Opus 状态与 PCM 掩盖历史必须一起推进。
struct AudioReceiver {
    decoder: OpusDecoder,
    concealer: PcmConcealer,
    pcm: Vec<f32>,
    expected_seq: Option<u32>,
    max_conceal_frames: u32,
}

impl AudioReceiver {
    fn new(codec: CodecConfig) -> Result<Self, AudioError> {
        let frame_ms = usize::try_from(codec.frame_ms).unwrap_or(20).max(1);
        Ok(Self {
            decoder: OpusDecoder::new(codec)?,
            concealer: PcmConcealer::new(codec.frame_ms)?,
            pcm: vec![0.0; codec.interleaved_frame()],
            expected_seq: None,
            max_conceal_frames: u32::try_from(CONCEAL_FADE_MS.div_ceil(frame_ms))
                .unwrap_or(u32::MAX),
        })
    }

    fn receive(
        &mut self,
        seq: u32,
        payload: &[u8],
        mut emit: impl FnMut(PlaybackFrame, Emission) -> bool,
    ) -> ReceiveReport {
        let mut report = ReceiveReport::default();
        // docs/77 §S1：进入本包前的接收游标 = 洞首。下面 `self.expected_seq` 会被推进，先留一份。
        let hole_start = self.expected_seq.unwrap_or(seq);
        let gap = match self.expected_seq {
            None => 0,
            Some(expected) => {
                let forward = seq.wrapping_sub(expected);
                if forward >= (1 << 31) {
                    report.late_drops = 1;
                    return report;
                }
                if forward >= 1_000 {
                    // 同一条 M1 流不应跳过 20 s 以上。把它当时间轴重建，避免一次异常包触发
                    // 上千次解码和分配；新包成为新的基准，平台播放游标仍会按序号补静音。
                    if let Ok(decoder) = OpusDecoder::new(self.decoder.config()) {
                        self.decoder = decoder;
                    }
                    self.concealer.reset();
                    0
                } else {
                    forward
                }
            }
        };
        self.expected_seq = Some(seq.wrapping_add(1));
        report.expected = gap.saturating_add(1);
        report.lost = gap;

        let conceal_frames = gap.min(self.max_conceal_frames);
        for missing in 0..conceal_frames {
            if self.decoder.concealment_is_real() {
                let _ = self.decoder.conceal_into(&mut self.pcm);
            }
            if self.concealer.conceal_into(&mut self.pcm).is_err() {
                self.pcm.fill(0.0);
            }
            let missing_seq = seq.wrapping_sub(gap - missing);
            if !emit(
                PlaybackFrame {
                    seq: missing_seq,
                    samples: self.pcm.clone(),
                },
                Emission::Conceal,
            ) {
                report.late_drops = report.late_drops.saturating_add(1);
                report.queue_rejects = report.queue_rejects.saturating_add(1);
                report.reject_conceal = report.reject_conceal.saturating_add(1);
            }
            report.plc = report.plc.saturating_add(1);
        }
        if gap > conceal_frames {
            // 自建掩盖已经淡出到静音；剩余空洞由播放游标补静音。重建 Opus 状态，
            // 但保留 concealer 的静音尾部，让真实包回来时仍能从 0 平滑淡入。
            if let Ok(decoder) = OpusDecoder::new(self.decoder.config()) {
                self.decoder = decoder;
            }
            // docs/77 §S1：同一个判据、同一时刻把这个大洞交给播放侧跳队头。
            // 洞内本来就没有帧，跳过的不是音频；D 拍的「逐拍追赶」由此压成 1 拍。
            let _ = emit(
                PlaybackFrame {
                    seq: hole_start,
                    samples: Vec::new(),
                },
                Emission::Hole,
            );
        }

        let decoded = match self.decoder.decode_into(payload, &mut self.pcm) {
            Ok(decoded) if decoded == self.pcm.len() => {
                let _ = self.concealer.process_good(&mut self.pcm);
                decoded
            }
            Ok(_) | Err(_) => {
                if self.decoder.concealment_is_real() {
                    let _ = self.decoder.conceal_into(&mut self.pcm);
                }
                if self.concealer.conceal_into(&mut self.pcm).is_err() {
                    self.pcm.fill(0.0);
                }
                report.plc = report.plc.saturating_add(1);
                self.pcm.len()
            }
        };
        if !emit(
            PlaybackFrame {
                seq,
                samples: self.pcm[..decoded].to_vec(),
            },
            Emission::Real,
        ) {
            report.late_drops = report.late_drops.saturating_add(1);
            report.queue_rejects = report.queue_rejects.saturating_add(1);
            report.reject_real = report.reject_real.saturating_add(1);
        }
        report
    }
}

/// 把一帧推进待播队列：掩盖占位帧在水位达到 `conceal_ceiling` 后让位（见 [`Emission`]）。
///
/// 让位不算拒收：返回 `true`（不进 `queue_rejects`），但缺口经 `note_dropped_seq` 标记给
/// 播放端 —— 游标到点时跳队头，既不误记欠载也不拖长掩盖。
fn push_playback_frame(
    handle: &PlayoutHandle,
    frame: PlaybackFrame,
    emission: Emission,
    conceal_ceiling: usize,
) -> bool {
    // docs/77 §S1：大洞标记不是音频，不进队；把洞首交给播放端跳队头。
    // 与掩帧让位同一条纪律 —— 返回 true，不污染 `queue_rejects`。
    if emission == Emission::Hole {
        handle.note_dropped_seq(frame.seq);
        return true;
    }
    if emission == Emission::Conceal && handle.should_yield_conceal(conceal_ceiling) {
        handle.note_dropped_seq(frame.seq);
        return true;
    }
    handle.try_push(frame)
}

fn receive_audio(
    session: &Arc<PeerSession>,
    receiver: &mut AudioReceiver,
    playback: &Option<PlayoutHandle>,
    conceal_ceiling: usize,
    seq: u32,
    payload: &[u8],
) {
    let mut queued = false;
    let report = receiver.receive(seq, payload, |frame, emission| {
        let accepted = playback
            .as_ref()
            .is_none_or(|handle| push_playback_frame(handle, frame, emission, conceal_ceiling));
        queued |= playback.is_some() && emission == Emission::Real && accepted;
        accepted
    });

    if let Ok(mut telemetry) = session.telemetry.lock() {
        if queued {
            telemetry.rx_queued.record(seq, now_monotonic_us());
        }
        telemetry.record_expected_frames(report.expected);
        telemetry.record_lost(report.lost);
        telemetry.record_plc_frames(report.plc);
        telemetry.record_late_drops(report.late_drops);
        telemetry.record_queue_rejects(report.queue_rejects);
        // docs/77 §7.7：B 线按帧类拆开 + 洞大小入桶（`lost` 就是 gap）。
        telemetry.record_reject_by_kind(report.reject_conceal, report.reject_real);
        if report.lost > 0 {
            telemetry.record_hole(report.lost);
        }
    }
}

fn deliver_reordered_audio(
    session: &Arc<PeerSession>,
    receiver: &mut AudioReceiver,
    playback: &Option<PlayoutHandle>,
    conceal_ceiling: usize,
    batch: ReorderBatch,
) {
    if batch.late_drops > 0
        && let Ok(mut telemetry) = session.telemetry.lock()
    {
        telemetry.record_late_drops(batch.late_drops);
    }
    for EncodedAudioPacket { seq, payload, .. } in batch.ready {
        receive_audio(session, receiver, playback, conceal_ceiling, seq, &payload);
    }
}

/// 当前播放链路还能撑到下一次欠载的墙钟余量（µs）。
///
/// 口径与 [`PlayoutHandle::limit_reorder_deadline`] 一致：下一拍之前的时间 +
/// 待播队列帧数 × 帧长 —— 队列即使暂时为空，距离下一拍欠载也还有 `next_tick - now`
/// 的真实余量（例如刚取走一帧后 `depth_frames() == 0`，但下一拍在 ~20 ms 后）。
/// 只数队列帧会把「刚好取走」误判成零余量，导致本可赶在下一拍前回来的重传被整段拒绝。
fn playback_headroom_us(playback: Option<&PlayoutHandle>, frame_ms: u32) -> u64 {
    let Some(handle) = playback else {
        return 0;
    };
    let period_us = u64::from(frame_ms.max(1)).saturating_mul(1_000);
    let queued_us = u64::try_from(handle.depth_frames())
        .unwrap_or(u64::MAX)
        .saturating_mul(period_us);
    let until_next_tick_us = handle
        .sync
        .lock()
        .ok()
        .and_then(|sync| sync.next_tick)
        .and_then(|tick| {
            u64::try_from(tick.saturating_duration_since(Instant::now()).as_micros()).ok()
        })
        .unwrap_or(0);
    until_next_tick_us.saturating_add(queued_us)
}

/// 当前 NACK 重排等待预算；0 表示余量容不下一次往返等待，不额外等重传。
fn nack_wait_budget(
    connection: &Connection,
    playback: Option<&PlayoutHandle>,
    frame_ms: u32,
) -> Duration {
    retransmit_wait_budget(
        connection.rtt_us(),
        playback_headroom_us(playback, frame_ms),
    )
}

/// 当前 NACK 请求门控：重排窗实际可保留洞的窗口（固有等待与 grace 预算取大）足以覆盖往返。
fn nack_request_allowed_now(
    connection: &Connection,
    playback: Option<&PlayoutHandle>,
    rx_state: &StreamRxState,
) -> bool {
    let hold_window = rx_state
        .packet_reorder
        .base_gap_wait()
        .max(nack_wait_budget(connection, playback, rx_state.frame_ms));
    retransmit_request_allowed(connection.rtt_us(), hold_window)
}

/// 统一的 NACK 发送路径（音频包到达路径与定时到期分支共用）。
///
/// 先按 `allowed` 门控并清理过期条目；`due_batch` 会当场推进重试计数并推进 `next_at`，
/// 因此无论本轮有没有发出去，定时分支下一次都只会在真正的下次到期时刻醒来。
async fn flush_nack_requests(
    inner: &Arc<Inner>,
    session: &Arc<PeerSession>,
    connection: &Connection,
    missing: &mut MissingTracker,
    now: Instant,
    allowed: bool,
) {
    missing.expire(now);
    if !allowed {
        return;
    }
    let requests = missing.due_batch(now);
    if requests.is_empty() {
        return;
    }
    let Ok(list) = NackList::from_slice(&requests) else {
        return;
    };
    match list.to_datagram_bytes() {
        Ok(bytes) => {
            if let Err(error) = connection.send_datagram(&bytes).await {
                report_error(inner, session, &net_error(&error));
            } else if let Ok(mut telemetry) = session.telemetry.lock() {
                telemetry.record_nack();
            }
        }
        Err(error) => report_error(inner, session, &error),
    }
}

async fn wait_for_optional_deadline(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

// ---------------------------------------------------------------------------
// §6 时钟同步（数据报路径）
// ---------------------------------------------------------------------------

/// 读到一个数据报之后、**会话建立之前**该做的事：只认 §6 的 `CLOCK_PROBE`。
///
/// 握手前不处理音频 / FEC / NACK：还没有会话就没有流，收到的一切都不该被当成数据
/// （阶段零与阶段一共用本函数，保证两处的判据完全一致）。
enum ProbeStep {
    /// 回了一个 `CLOCK_REPLY`。
    Replied,
    /// 不是探测、或载荷非法：按 §1.1 忽略并计数，不断流。
    Ignored,
    /// 回包失败（对端已走 / 连接已关）。
    SendFailed(AudioLinkError),
    /// 读数据报失败：连接已经不可用。
    LinkLost(AudioLinkError),
}

/// 见 `ProbeStep`：读一个数据报 → 需要的话回一个 `CLOCK_REPLY`。
async fn answer_probe_datagram(
    connection: &Connection,
    session: &Arc<PeerSession>,
    read: Result<usize, NetError>,
    buf: &[u8],
) -> ProbeStep {
    let len = match read {
        Ok(len) => len,
        Err(error) => return ProbeStep::LinkLost(net_error(&error)),
    };
    let Some(slice) = buf.get(..len) else {
        return ProbeStep::Ignored;
    };
    let Ok(datagram) = AudioDatagram::decode(slice) else {
        return ProbeStep::Ignored; // §1.1：非法数据报忽略并计数，不断流
    };
    if datagram.header.ptype != Ptype::ClockProbe {
        return ProbeStep::Ignored;
    }

    match respond_clock_probe(connection, session, &datagram).await {
        Ok(true) => ProbeStep::Replied,
        Ok(false) => ProbeStep::Ignored,
        Err(error) => ProbeStep::SendFailed(error),
    }
}

/// 握手死线到点的统一处置（阶段零与阶段一共用，两处判据必须一致）。
///
/// 返回 `false` = 调用方应立刻放弃这条连接（既没握手、也没探测：10 s 无事发生的连接不值得留着）；
/// 返回 `true` = 已放开死线，继续服务到对端收工（对端一停，QUIC 的空闲超时会让读数据报返回 Err）。
fn handshake_deadline_expired(
    inner: &Arc<Inner>,
    session: &Arc<PeerSession>,
    ready: &mut Option<tokio::sync::oneshot::Sender<Result<(), AudioLinkError>>>,
    probes_answered: u64,
) -> bool {
    if probes_answered == 0 {
        let error = AudioLinkError::bad_request("handshake timed out");
        finish_ready(ready, Err(error));
        drop_session(inner, session, "handshake timed out");
        return false;
    }

    // 已经答过 §6 的探测：这是一条测量连接（或一个先探测后握手的对端），不该被握手死线收回。
    tracing::info!(
        "handshake deadline released: {} clock probes served before the session was established",
        probes_answered
    );
    true
}

/// 应答一个 `CLOCK_PROBE`：**立即**回 `CLOCK_REPLY{t2 = t3 = 本机单调 µs}`（§6）。
///
/// 返回 `Ok(true)` = 已回包；`Ok(false)` = 载荷非法（§1.1：忽略并计数，不断流）；
/// `Err` = 回包失败（对端已走 / 连接已关）。
///
/// 只做「取时刻 → 编码 → 送出去」三步，中间不加任何处理：§6 的 `t3 = t2` 把应答侧处理延迟
/// 主动归零，剩下的误差项才是要量的网络单程。**不依赖 §5 会话状态**，握手前也照回（理由见调用点）。
async fn respond_clock_probe(
    connection: &Connection,
    session: &Arc<PeerSession>,
    datagram: &AudioDatagram<'_>,
) -> Result<bool, AudioLinkError> {
    let now_us = now_monotonic_us();
    let bytes = {
        let mut clock = session
            .clock
            .lock()
            .map_err(|_| AudioLinkError::bad_request("clock state poisoned"))?;
        match clock.on_probe(datagram, now_us) {
            Ok(bytes) => bytes,
            // 载荷非法：按 §1.1 忽略并计数（互斥量中毒与否都不该升级成断流）。
            Err(_) => return Ok(false),
        }
    };

    connection
        .send_datagram(&bytes)
        .await
        .map_err(|error| net_error(&error))?;
    Ok(true)
}

/// 当前时钟估计（互斥量中毒时当作「还没有估计」—— 不 panic、不假装收敛）。
fn clock_estimate_of(session: &Arc<PeerSession>) -> Option<ClockEstimate> {
    session.clock.lock().ok()?.estimate()
}

/// §7：把一份组基准写到播放句柄上（顺带取**当时**的时钟偏移快照）。
///
/// 返回 `false` = 还没有播放句柄（流没开）。调用方据此决定「暂存」还是「应用」——
/// **不能丢**：组基准常常先于开流到达（第 58 轮定位的真缺陷）。
fn apply_schedule(
    session: &Arc<PeerSession>,
    playback: &Option<PlayoutHandle>,
    schedule: EpochSchedule,
    frame_ms: u32,
) -> bool {
    let Some(handle) = playback.as_ref() else {
        return false;
    };
    let offset_us = clock_estimate_of(session)
        .map(|estimate| estimate.offset_us)
        .unwrap_or(0);
    let frame_samples = frame_ms.max(1) * 48;
    handle.set_schedule(Some(schedule), offset_us, frame_samples)
}

/// §7：暂存「还没法应用」的组基准，等 `OpenStream` 建好播放句柄再补上。
fn stash_schedule(session: &Arc<PeerSession>, schedule: EpochSchedule) {
    if let Ok(mut slot) = session.pending_schedule.lock() {
        *slot = Some(schedule);
    }
}

/// §7：取出并清空暂存的组基准。
fn take_stashed_schedule(session: &Arc<PeerSession>) -> Option<EpochSchedule> {
    session
        .pending_schedule
        .lock()
        .ok()
        .and_then(|mut slot| slot.take())
}

/// §7：清空暂存的组基准（显式清除排播时用）。
fn clear_stashed_schedule(session: &Arc<PeerSession>) {
    if let Ok(mut slot) = session.pending_schedule.lock() {
        *slot = None;
    }
}

/// 把当前估计写进遥测：样本 < 8 时保持 0（见 [`publish_clock`]）。
fn publish_clock_to_telemetry(session: &Arc<PeerSession>) {
    let estimate = clock_estimate_of(session);
    if let Ok(mut telemetry) = session.telemetry.lock() {
        publish_clock(&mut telemetry, estimate);
    }
}

// ---------------------------------------------------------------------------
// 控制面
// ---------------------------------------------------------------------------

/// 处理一条会话期控制命令。
///
/// 参数是「会话当前的可变状态」—— 每个 `&mut` 都代表一条生命周期横跨整轮会话的资源，
/// 打包成一个结构体只是把同样的可变借用藏进字段里，不会降低耦合。
#[allow(clippy::too_many_arguments)]
async fn handle_control(
    inner: &Arc<Inner>,
    session: &Arc<PeerSession>,
    control: &mut ControlChannel,
    request: ControlRequest,
    playback: &mut Option<PlayoutHandle>,
    capture: &mut Option<CaptureHandle>,
    stream_id: &mut Option<u32>,
    next_stream_id: &mut u32,
    codec: &CodecConfig,
    jitter_depth: &Arc<AtomicUsize>,
    adaptive_jitter: &mut AdaptiveJitterDepth,
    rx_state: &mut StreamRxState,
) {
    match request {
        ControlRequest::OpenStream(open) => {
            // 接收端：开播放线程并把流 ID 回给发送端。
            if playback.is_some() {
                // M1 一个对端只接一路流；多路混音属 M4。明确拒绝而不是默默覆盖 ——
                // 默默覆盖会让第一路流永远收不到音频，而发送端还以为一切正常。
                let _ = send_control(
                    control,
                    &ControlRequest::CloseStream(CloseStreamPayload {
                        stream_id: stream_id.unwrap_or(0),
                        reason: "M1 supports a single stream per peer".to_string(),
                    }),
                )
                .await;
                return;
            }

            let id = *next_stream_id;
            *next_stream_id = next_stream_id.saturating_add(1);
            *stream_id = Some(id);

            // ---------------------------------------------------------------
            // 帧长协商（本条流）
            // ---------------------------------------------------------------
            //
            // 发送端在 `codec_prefs` 里给出它**真正会用**的帧长；接收端的解码态必须跟着它走，
            // 否则每个真实包对解码器来说都「不是它期望的那一帧」，会被当 PLC 掩盖 ——
            // 链路上一切正常、只有听感是发闷/断续的，正是本契约要根治的那个坑。
            //
            // 只跟随帧长，其余保持本地（见 `effective_codec`）；非法/缺失回退本地档并记 warn
            // （见 `negotiated_frame_ms`），绝不因此拒绝开流。
            let negotiated = negotiated_frame_ms(&open.codec_prefs, codec.frame_ms);
            let switched = negotiated != rx_state.frame_ms;
            let jitter_max_ms = u64::from(session.jitter_max_ms.load(Ordering::Relaxed));
            {
                let previous_frame_ms = rx_state.frame_ms;
                match rx_state.retarget(*codec, negotiated, jitter_max_ms) {
                    Ok(()) => {
                        tracing::info!(
                            negotiated_frame_ms = rx_state.frame_ms,
                            local_frame_ms = codec.frame_ms,
                            "OPEN_STREAM：本条流按发送端帧长解码"
                        );
                        // 换档后抖动深度按墙钟水位重换算到新帧长（20 ms ↔ 10 ms 互切时
                        // 帧数余量不跟着帧长缩水/翻倍出错）。
                        if switched {
                            adaptive_jitter.set_frame_ms(rx_state.frame_ms);
                        }
                        // 此刻播放线程还没建（playback 为 None 才会走到这里），store 不与
                        // 播放线程的欠载升档竞争；1 Hz 控制器与本分支同属会话任务，也不穿插。
                        jitter_depth.store(
                            rescale_depth_frames(
                                jitter_depth.load(Ordering::Relaxed),
                                previous_frame_ms,
                                rx_state.frame_ms,
                                jitter_max_ms,
                            ),
                            Ordering::Relaxed,
                        );
                    }
                    Err(error) => {
                        // 协商出的帧长**建不出解码器**（例如 40/60 ms 与本地 RESTRICTED_LOWDELAY
                        // 冲突，见 `CodecConfig::validate`）：保持本地档继续，**不断流** ——
                        // 用本地档至少还能解出一部分声音，拒绝开流则会让用户完全没声音。
                        // `retarget` 失败时接收态按约定保持不变，这里只需如实报错。
                        report_error(inner, session, &audio_error(&error));
                        tracing::warn!(
                            requested_frame_ms = negotiated,
                            local_frame_ms = rx_state.frame_ms,
                            "协商帧长无法解码，保持本地档"
                        );
                    }
                }
            }

            // 遥测里的 `codec` 也必须换成**有效**档位：它是用户与验收报告读到的帧长，
            // 停在本地档会让「协商到底生效了没有」在唯一能看见的数字上撒谎
            // （听感已经跟着对端走了，遥测还写着本地档）。
            let effective = effective_codec(*codec, rx_state.frame_ms);
            if let Ok(mut telemetry) = session.telemetry.lock() {
                telemetry.set_codec(effective.telemetry());
            }

            // 播放线程用**有效帧长**建：它的排队深度、掩盖器、PCM 长度同样由帧长派生。
            match spawn_playout_thread(inner, session, &effective, Arc::clone(jitter_depth)) {
                Ok(handle) => *playback = Some(handle),
                Err(error) => {
                    report_error(inner, session, &error);
                    return;
                }
            }

            // §7：流开之前收到的组基准在这里补上 —— 否则那次 `GROUP_EPOCH` 就被静默丢掉了。
            if let Some(schedule) = take_stashed_schedule(session) {
                let applied = apply_schedule(session, playback, schedule, rx_state.frame_ms);
                tracing::info!(
                    epoch_id = schedule.epoch_id,
                    lead_ms = schedule.lead_ms,
                    applied,
                    "§7 开流后补应用先前暂存的组基准"
                );
            }

            // 协商结果写进快照：本端作为**接收端**时「本条流协商生效的帧长」就是它。
            // 未开流时快照里这个字段是 `None`（见 `PeerSession::snapshot`），
            // 所以这里必须显式写入 —— 否则 FFI 侧永远看不到协商结果。
            session
                .set_negotiated_frame_ms(Some(u8::try_from(rx_state.frame_ms).unwrap_or(u8::MAX)));

            let ack = ControlRequest::OpenStreamAck(OpenStreamAckPayload {
                session_id: open.session_id,
                stream_id: id,
                // 回给发送端的是**实际生效**的档位，而不是本地配置：帧长联动之后这两个值
                // 可能不同（本端跟随了发送端的帧长），回错会让发送端以为对端没跟上。
                codec_chosen: codec_pref(&effective),
                epoch_id: 1,
                epoch_local_us: 0,
            });
            let _ = send_control(control, &ack).await;
            let _ = inner
                .events
                .send(EngineEvent::PeerUpdated(Box::new(session.snapshot())));
        }

        ControlRequest::OpenStreamAck(ack) => {
            // 发送端：协商完成。推流在 `start_send` 里已经起来了，这里只把流 ID 对齐到对端给的编号。
            *stream_id = Some(ack.stream_id);
            let _ = inner
                .events
                .send(EngineEvent::PeerUpdated(Box::new(session.snapshot())));
        }

        ControlRequest::GroupCreate(payload) => {
            // §7：建组帧同时携带组基准 —— 接收侧据此排播，并让上层知道「我在哪个组」。
            //
            // 播放句柄还没建好（流没开）时**暂存**而不是跳过：`create_group` 只发这一帧
            // （`GROUP_EPOCH` 只用于动态加入），而「先建组、再推流」正是正常用法 ——
            // 跳过就等于排播从未生效、两端各自退回本地游标（第 58 轮定位的真缺陷，实测 20% 起播差一帧）。
            let schedule =
                EpochSchedule::new(payload.epoch_id, payload.epoch_local_us, payload.lead_ms);
            if !apply_schedule(session, playback, schedule, codec.frame_ms) {
                stash_schedule(session, schedule);
                tracing::info!(
                    epoch_id = payload.epoch_id,
                    lead_ms = payload.lead_ms,
                    group_id = payload.group_id,
                    "§7 GROUP_CREATE：播放句柄尚未就绪，组基准已暂存，开流后补应用"
                );
            }
            let _ = inner.events.send(EngineEvent::GroupUpdated {
                group_id: payload.group_id,
                epoch_id: payload.epoch_id,
                members: u32::try_from(payload.members.len()).unwrap_or(u32::MAX),
            });
        }
        ControlRequest::GroupJoin(payload) => {
            tracing::info!(
                group_id = payload.group_id,
                member = %payload.member.short(),
                "§7 有成员加入同步组"
            );
        }
        ControlRequest::GroupLeave(payload) => {
            tracing::info!(
                group_id = payload.group_id,
                member = %payload.member.short(),
                "§7 有成员退出同步组"
            );
        }
        ControlRequest::GroupEpoch(payload) => {
            // §7：发送端指定组基准 → 接收侧据此排播。
            //
            // 播放句柄还没建好（流没开）时**暂存**而不是丢掉：`GROUP_EPOCH` 常常先于开流到达，
            // 丢掉就等于排播从未生效、接收端退回本地游标（第 58 轮定位的真缺陷）。
            let schedule =
                EpochSchedule::new(payload.epoch_id, payload.epoch_local_us, payload.lead_ms);
            if apply_schedule(session, playback, schedule, codec.frame_ms) {
                tracing::info!(
                    epoch_id = payload.epoch_id,
                    lead_ms = payload.lead_ms,
                    "§7 GROUP_EPOCH：接收侧排播已生效"
                );
            } else {
                stash_schedule(session, schedule);
                tracing::info!(
                    epoch_id = payload.epoch_id,
                    lead_ms = payload.lead_ms,
                    "§7 GROUP_EPOCH：播放句柄尚未就绪，排播已暂存，开流后补应用"
                );
            }
        }
        ControlRequest::ReceiverEpoch(payload) => {
            // M4：本机是**发送端**，接收端广播了共同基准 —— 把自己的编号 0 点钉到它。
            let offset_us = clock_estimate_of(session)
                .map(|estimate| estimate.offset_us)
                .unwrap_or(0);
            // offset_us = 对端（接收端）时钟 − 本端时钟 → 本端时刻 = 接收端时刻 − offset_us。
            let local_epoch_us = i64::try_from(payload.epoch_local_us)
                .unwrap_or(i64::MAX)
                .saturating_sub(offset_us);
            match capture.as_ref().and_then(|handle| handle.hub.as_ref()) {
                Some(hub) => {
                    hub.apply_epoch(u64::try_from(local_epoch_us).unwrap_or(0));
                    tracing::info!(
                        epoch_id = payload.epoch_id,
                        remote_epoch_us = payload.epoch_local_us,
                        local_epoch_us,
                        offset_us,
                        "M4 RECEIVER_EPOCH：发送端已对齐共同基准"
                    );
                }
                None => tracing::warn!(
                    epoch_id = payload.epoch_id,
                    "M4 RECEIVER_EPOCH：本会话没有采集枢纽，无法对齐"
                ),
            }
        }
        ControlRequest::CloseStream(_) => {
            stop_capture(capture).await;
            stop_playout(playback).await;
            *stream_id = None;
            // 流没了，「本条流协商生效的帧长」也就不存在了 —— 留着它会让 UI 显示一个
            // 已经不成立的读数（下一个 `OPEN_STREAM` 会重新写入）。
            session.set_negotiated_frame_ms(None);
            let _ = inner
                .events
                .send(EngineEvent::PeerUpdated(Box::new(session.snapshot())));
        }

        ControlRequest::Bye(_) => {
            session.apply(SessionEvent::LinkLost);
            session.set_state(SessionState::Reconnecting);
        }

        ControlRequest::StreamStats(stats) => {
            // 对端视角的遥测：① 存成该 peer 的最近快照（Engine::peer_stats，按 peer 隔离）；
            // ② 透传给 UI。**自适应决策不在这里** —— 它在发送侧：由 [`AdaptiveBitrate`]
            // 按对端丢包 / RTT 升降码率（`crate::adaptive`、`docs/23`）。
            //
            // 存储必须按 peer 分开：EngineEvent::Telemetry **不带对端 id**（契约 §5 的已知局限，
            // M3 修），事件本身区分不了来源，多对端时共用一份快照就会串流。
            if let Ok(mut slot) = session.peer_stats.lock() {
                *slot = Some((stats, Instant::now()));
            }
            let _ = inner.events.send(EngineEvent::Telemetry(Box::new(stats)));
        }

        ControlRequest::Error(payload) => {
            let error = AudioLinkError::owned(
                audiolink_types::ErrorCode::from_u16(payload.code)
                    .unwrap_or(audiolink_types::ErrorCode::BadRequest),
                payload.message,
            );
            report_error(inner, session, &error);
        }

        ControlRequest::SetGain(payload) => {
            // §4.1：音量属于**会话的播放侧** —— 每会话一份状态，多会话各调各的。
            let applies = payload.stream_id == crate::payload::STREAM_ID_ALL
                || Some(payload.stream_id) == *stream_id;
            if !applies {
                tracing::debug!(stream_id = payload.stream_id, "SET_GAIN 指向别的流，忽略");
            } else if let Some(handle) = playback.as_ref() {
                match handle.set_gain(payload.gain, u32::from(payload.ramp_ms), codec.frame_ms) {
                    Ok(target) => tracing::info!(
                        target_x1000 = target,
                        ramp_ms = payload.ramp_ms,
                        "§4.1 音量已更新"
                    ),
                    Err(error) => tracing::warn!(%error, "SET_GAIN 参数非法，已拒绝"),
                }
            }
        }

        ControlRequest::SetMute(payload) => {
            let applies = payload.stream_id == crate::payload::STREAM_ID_ALL
                || Some(payload.stream_id) == *stream_id;
            if applies && let Some(handle) = playback.as_ref() {
                let gain = if payload.mute { 0.0 } else { 1.0 };
                // 50 ms 渐变：静音/恢复都不该有咔哒声。
                let _ = handle.set_gain(gain, 50, codec.frame_ms);
            }
        }

        ControlRequest::SetJitterPolicy(payload) => {
            // 按连接通道双向同步：origin 由已认证连接的对端 NodeId 推断。
            let remote = PeerJitterPolicy {
                jitter_max_ms: u32::from(payload.jitter_max_ms),
                rev: payload.rev,
                origin: Some(session.id),
            };
            let (current, remote_wins) = {
                let mut guard = match session.jitter_policy.lock() {
                    Ok(guard) => guard,
                    Err(error) => error.into_inner(),
                };
                let current = *guard;
                if jitter_policy_is_newer(&remote, &current) {
                    *guard = remote;
                    session
                        .jitter_max_ms
                        .store(remote.jitter_max_ms, Ordering::Relaxed);
                    (current, true)
                } else {
                    (current, false)
                }
            };
            if remote_wins {
                let current_ms = u64::from(remote.jitter_max_ms);
                let max_frames = frames_for_ms(current_ms, rx_state.frame_ms);
                let min_frames = frames_for_ms(MIN_TARGET_MS, rx_state.frame_ms);
                let depth_now = jitter_depth.load(Ordering::Relaxed);
                let clamped = depth_now.clamp(min_frames, max_frames);
                if clamped != depth_now {
                    let _ = jitter_depth.compare_exchange(
                        depth_now,
                        clamped,
                        Ordering::Relaxed,
                        Ordering::Relaxed,
                    );
                }
                adaptive_jitter.set_max_target_ms(current_ms);
                rx_state.packet_reorder.set_max_target_ms(current_ms);
                tracing::info!(
                    peer = %session.id.short(),
                    jitter_max_ms = remote.jitter_max_ms,
                    rev = remote.rev,
                    "SET_JITTER_POLICY：已应用对端同步的通道抖动上限"
                );
                let _ = inner
                    .events
                    .send(EngineEvent::PeerUpdated(Box::new(session.snapshot())));
            } else if jitter_policy_is_newer(&current, &remote) {
                // 本地记录更新：回发一次本地状态帮助对端收敛；相等则忽略，避免消息风暴。
                if let Ok(payload) = jitter_policy_payload(&current)
                    && let Err(error) =
                        send_control(control, &ControlRequest::SetJitterPolicy(payload)).await
                {
                    tracing::warn!(%error, "回发本地 SET_JITTER_POLICY 失败");
                }
            }
        }

        // 其余控制帧（ClockResult / Ping / Pong 等）：**本分支明确不处理**，忽略而不是假装接受 ——
        // 时钟同步走 `clock.rs` 的**数据报**路径（`ClockReply`），不经过控制帧。
        // 音量这两条现在已经真的生效（见上面两个分支）。
        _ => {}
    }
}

async fn send_control(
    control: &mut ControlChannel,
    request: &ControlRequest,
) -> Result<(), AudioLinkError> {
    let body = request.encode_body()?;
    control
        .send(request.op(), 0, &body)
        .await
        .map_err(|e| net_error(&e))
}

/// 重连单飞门（FR-27）：请求在飞期间挡住重复投递，本函数的**任何**退出路径都会放门。
///
/// 放在 `Drop` 里而不是每个 `return` 前面：`reconnect_once` 有成功、预算耗尽、引擎关闭
/// 三条出口，漏掉任何一条都会让那条会话**永远**发不出重连请求（门再也没人放）。
struct ReconnectFlightGuard(Arc<PeerSession>);

impl Drop for ReconnectFlightGuard {
    fn drop(&mut self) {
        self.0.reconnect_in_flight.store(false, Ordering::SeqCst);
    }
}

/// 对端协商结果里的**交集**位图；`0` = 还没有协商结果（或表里没有这条会话）。
fn agreed_caps_of(inner: &Arc<Inner>, peer: NodeId) -> u32 {
    current_session(inner, peer)
        .and_then(|session| session.capabilities.lock().ok().map(|caps| *caps))
        .flatten()
        .map(|caps| caps.agreed)
        .unwrap_or(0)
}

/// 一组对端里**不支持 §7 同步组排播**（`GROUP_EPOCH`）的那些。
///
/// 判据取**协商结果**（`PeerCapabilities::agreed`）而不是本端声明：交集里没有这一位，
/// 就说明这个组员不会按 epoch 排播 —— 「组内 ±10 ms」的前提根本不成立。
///
/// 协商结果还没到位（会话刚建、`HELLO_ACK` 尚未处理完）时按**不支持**处理：同步组的前提是
/// 「**已知**支持」，未知不能当成支持。
fn members_without_group_epoch(inner: &Arc<Inner>, members: &BTreeSet<NodeId>) -> Vec<NodeId> {
    members
        .iter()
        .filter(|member| agreed_caps_of(inner, **member) & Capabilities::GROUP_EPOCH == 0)
        .copied()
        .collect()
}

/// §13 可选能力缺失时的**功能调用**拒绝（第 103 轮审计清单 B 的内核兜底）。
///
/// # 为什么这里报错，而不是继续降级
///
/// `GROUP_EPOCH` 是「组内排播」的**硬前提** —— 界面侧早已据此把建组复选框置灰
/// （`desktop/src/components/GroupPanel.tsx` 的 `agreedKeys.includes("group_epoch")`）。
/// 缺了它建出来的组**不会同步**，放行等于让调用方拿着一个成功回执去期待一个不会发生的效果。
///
/// 这不改变 §13 的连接语义：那一处判定（`handshake.rs` 的 `missing_required`）管的是**连接**，
/// 缺可选位时连接照旧建立；这里管的是**一次功能调用**，前提不满足就该拒绝。
/// 顺带：这也让「非 UI 调用方」（FFI / CLI / 测试）不必自己去读 `peers()` 的能力位才发现踩坑。
///
/// 载荷必须**能让人行动**：点名是哪个成员（`NodeId.short()`）缺哪一位。
fn group_epoch_required_error(missing: &[NodeId]) -> AudioLinkError {
    let names = missing
        .iter()
        .map(|member| member.short())
        .collect::<Vec<_>>()
        .join("、");
    AudioLinkError::owned(
        ErrorCode::CapUnsupported,
        format!(
            "同步组排播（§7 {}）需要每个成员都支持：{} 的协商结果里没有这一位",
            Capabilities::describe(Capabilities::GROUP_EPOCH),
            names
        ),
    )
}

/// 取对端在**当前会话表里**的那条会话。
///
/// 为什么不能用手边的 `Arc<PeerSession>`：重连会把表项**换成人** —— 旧对象已摘表并收到
/// `Shutdown`，而 UI 读的永远是表里这一条。回执落在旧对象上等于没有回执（审计 §2.6-④）。
fn current_session(inner: &Arc<Inner>, peer: NodeId) -> Option<Arc<PeerSession>> {
    inner
        .peers
        .lock()
        .ok()
        .and_then(|peers| peers.get(&peer).cloned())
}

/// 收掉一次失败尝试留下的会话：摘表 + 明确 `Shutdown`（不留孤儿）。
async fn discard_stale_session(engine: &Arc<Engine>, peer: NodeId) {
    let stale = engine
        .inner
        .peers
        .lock()
        .ok()
        .and_then(|mut peers| peers.remove(&peer));
    if let Some(stale) = stale {
        let _ = stale.commands.send(SessionCommand::Shutdown).await;
    }
}

/// 一次断链重连：摘掉旧会话 → 退避重拨 → 成功后把流接回去。
///
/// 四条纪律：
///
/// 1. **旧会话必须先摘掉**：`connect_inner` 会按地址查重，对同地址的第二次连接直接回 1009 BUSY，
///    不摘就是「重连必然失败」。
/// 2. **重拨必须走完整的 `connect_inner`**：连接建立、握手、摘表的路径与首次连接完全一致，
///    重连不允许有首次连接没有的捷径。
/// 3. **预算用尽要明确落 `ReconnectFailed`**：绝不留一条「看起来在重连」的僵尸状态。
/// 4. **接流失败不能吞**：上一版用 `let _ =` 吞掉，队友指出那会让「重连成功但没声音」变成静默故障。
/// 5. **回执必须落在表里当前那条会话上**：重连会把表项**换成人**（旧会话摘表 + Shutdown、
///    新会话插表），而 UI 读的永远是 `peers()` 表里的那一条 —— 把 `ReconnectOk` 打在旧对象上
///    等于没有回执（审计 §2.6-④）。
async fn reconnect_once(engine: Arc<Engine>, request: ReconnectRequest) {
    // 单飞门由**投递请求的那条会话**持有：本函数无论从哪条路径退出（成功、预算耗尽、
    // 引擎关闭、早退），门都要放掉 —— 否则这条会话再也发不出重连请求。
    let _flight = ReconnectFlightGuard(Arc::clone(&request.session));
    let deadline = Instant::now() + DEFAULT_RECONNECT_BUDGET;
    let mut backoff = RECONNECT_BACKOFF_MIN;
    let mut last_error: Option<AudioLinkError> = None;

    while Instant::now() < deadline {
        if engine.inner.shutdown.load(Ordering::Relaxed) {
            return;
        }

        // 每轮都重摘一次：上一轮尝试可能已经把新会话插进了表里。
        if let Some(stale) = engine
            .inner
            .peers
            .lock()
            .ok()
            .and_then(|mut peers| peers.remove(&request.peer))
        {
            // 摘表**之前/同时**必须让它收工：只摘表不发 Shutdown 会留下活着的僵尸会话 ——
            // 它攥着旧连接与采集枢纽一直跑到 QUIC idle_timeout（30 s），期间还会二次投递
            // 重连请求（审计 §2.6-①）。显式收工让「采集枢纽交接」变成确定行为。
            //
            // 除此之外**不要**再用这条旧会话做任何事：它已经不在表里，任何回执都到不了 UI。
            let _ = stale.commands.send(SessionCommand::Shutdown).await;
        }

        match tokio::time::timeout(
            RECONNECT_ATTEMPT_TIMEOUT,
            engine.connect_inner(request.addr),
        )
        .await
        {
            Ok(Ok(peer)) if peer == request.peer => {
                // 回执落在**表里当前那条会话**上（审计 §2.6-④）。
                //
                // 为什么不是手边的旧对象：`connect_inner` 建的是全新对象并插表，旧对象已在上面
                // 摘表 + 收到 Shutdown —— 把 `ReconnectOk` 打在它身上，`reconnects()` 记在了谁
                // 也看不到的地方，UI 通过 `peers()` 永远读到 0。
                if let Some(current) = current_session(&engine.inner, request.peer) {
                    // 两步迁移是刻意的：新会话在握手完成时已是 Streaming（`mark_streaming`），
                    // 而迁移表只承认 `(Reconnecting, ReconnectOk)` —— 先把它带回 Reconnecting
                    // （它确实刚经历一次链路丢失），`ReconnectOk` 才是合法迁移、计数才真的累加。
                    // 只在它确实处于 Streaming 时做这次往返：状态机若已被别的事件驱动，
                    // 就交给下面的 `set_state` 兜底，绝不硬把计数塞进去。
                    if current.machine_state() == SessionState::Streaming {
                        current.apply(SessionEvent::LinkLost);
                        current.apply(SessionEvent::ReconnectOk);
                    }
                    current.set_state(SessionState::Streaming);
                    // 拉取式读数之外，也让订阅方（UI 事件流）立刻看到这一次变化。
                    let _ = engine
                        .inner
                        .events
                        .send(EngineEvent::PeerUpdated(Box::new(current.snapshot())));
                }
                if request.resume_capture
                    && let Err(error) = engine.start_send(request.peer).await
                {
                    // 「重连成功但流接不回来」是这一环最容易静默失败的地方：事件不订阅、
                    // 状态已是 Streaming，只有日志能把根因留在现场。
                    tracing::warn!(
                        peer = %request.peer.short(),
                        "重连成功，但恢复推流失败：{}",
                        error.context()
                    );
                    let _ = engine.inner.events.send(EngineEvent::Error {
                        code: error.code().as_u16(),
                        context: format!(
                            "reconnect succeeded but resuming the stream failed: {}",
                            error.context()
                        ),
                    });
                }
                return;
            }
            Ok(Ok(_)) => {
                last_error = Some(AudioLinkError::bad_request(
                    "reconnected peer identity does not match the session being restored",
                ));
            }
            // 主机明确拒绝接入时，结束原会话的重拨，避免稍后恢复广播时自行连回。
            Ok(Err(error))
                if matches!(error.code(), ErrorCode::NoPeer | ErrorCode::CapUnsupported) =>
            {
                request.session.apply(SessionEvent::ReconnectFailed);
                request.session.set_state(SessionState::Failed);
                return;
            }
            Ok(Err(error)) => last_error = Some(error),
            Err(_) => {
                // 800 ms 只是**外层 future** 的截止：`connect_inner` 在此之前已经
                // `create_session` 插表并 spawn 了会话任务，丢弃外层 future 收不掉它
                // （审计 §2.6-③）。它若继续跑，会照旧握手、把自己标成 Streaming，而这一轮
                // 已被判失败 —— 下一轮摘表又不给它收尾，僵尸 +1（还可能占掉一路混音源号）。
                discard_stale_session(&engine, request.peer).await;
                last_error = Some(AudioLinkError::bad_request("reconnect attempt timed out"));
            }
        }

        tokio::select! {
            () = engine.inner.shutdown_notify.cancelled() => return,
            () = tokio::time::sleep(backoff) => {}
        }
        backoff = (backoff * 2).min(RECONNECT_BACKOFF_MAX);
    }

    // 终局同样要落在**看得见的那条会话**上：表里此刻通常没有它（每轮都摘表），于是退回投递
    // 请求的那条会话 —— 无论如何不留一条「看起来还在重连」的僵尸状态。
    let session = current_session(&engine.inner, request.peer)
        .unwrap_or_else(|| Arc::clone(&request.session));
    session.apply(SessionEvent::ReconnectFailed);
    session.set_state(SessionState::Failed);
    let detail = last_error
        .map(|error| error.context().to_string())
        .unwrap_or_else(|| String::from("reconnect budget exhausted without a single attempt"));
    let _ = engine.inner.events.send(EngineEvent::PeerDisconnected {
        id: request.peer,
        reason: format!(
            "reconnect gave up after {} s: {detail}",
            DEFAULT_RECONNECT_BUDGET.as_secs()
        ),
    });
}

fn report_error(inner: &Arc<Inner>, session: &Arc<PeerSession>, error: &AudioLinkError) {
    session.apply(SessionEvent::LinkDegraded);
    let _ = inner.events.send(EngineEvent::Error {
        code: error.code().as_u16(),
        context: error.context().to_string(),
    });
}

/// 报告一条会话的对端已经不在（链路错误；对端主动 BYE 走的是状态机的另一条边）。
///
/// 只有连接发起方负责重拨。Some(true) 还要恢复本端发送，Some(false) 只恢复接收连接。
fn report_peer_gone(
    inner: &Arc<Inner>,
    session: &Arc<PeerSession>,
    error: &AudioLinkError,
    resume_capture: Option<bool>,
) {
    session.apply(SessionEvent::LinkLost);
    let _ = inner.events.send(EngineEvent::PeerDisconnected {
        id: session.id,
        reason: format!("{}: {}", error.code().as_u16(), error.context()),
    });

    if let Some(resume_capture) = resume_capture
        && !inner.shutdown.load(Ordering::Relaxed)
    {
        // 迁移表（session.rs）：Streaming/Degraded --LinkLost--> Reconnecting。
        session.set_state(SessionState::Reconnecting);
        // **单飞**（审计 §2.6-②）：请求至少有三个来源（两个链路错误出口 + 静默看门狗），
        // 两套 `reconnect_once` 并发时会互相摘掉对方刚插进表里的会话，症状是「接上又断」。
        // `swap` 返回旧值：已经有一条在飞就什么都不做，状态仍留在 Reconnecting。
        if !session.reconnect_in_flight.swap(true, Ordering::SeqCst) {
            let request = ReconnectRequest {
                resume_capture,
                addr: session.addr,
                peer: session.id,
                session: Arc::clone(session),
            };
            if inner.reconnect_tx.send(request).is_err() {
                // 监督任务已经没了（引擎正在关）：放门并落终局，不留「看起来在重连」的假状态。
                session.reconnect_in_flight.store(false, Ordering::SeqCst);
                session.set_state(SessionState::Failed);
            }
        }
    } else {
        session.set_state(SessionState::Failed);
    }
}

// ---------------------------------------------------------------------------
// 播放线程
// ---------------------------------------------------------------------------

/// 播放线程：**在本线程内**创建 `PlayoutSink`（`!Send`）。
/// 引擎级混音器句柄（M4 汇聚）。
type PlayoutMix = Arc<Mutex<PcmMixer>>;

/// 混音源号的全局计数器（混音器按 id 认路，不能让不同会话撞号）。
static NEXT_MIX_SOURCE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

/// 混音路数超过 FR-12 上限时的错误上下文。
const MIXER_FULL: &str = "mixer is full (FR-12 allows 8 sources)";

/// 引擎级混音槽（M4）：混音器 + 「谁在真正持有播放设备」的世代标记。
///
/// # 为什么必须有它（FR-27 审计 §2.2 定位的断点）
///
/// 这个槽**从第一次建起永不置空**（M4 多路汇聚靠的就是复用同一个混音器），而旧代码把
/// 「槽里已经有东西」当成了「我不是 owner」：接收侧第一条会话结束、重连后的第二条会话建立
/// 播放管线时，新会话必然拿到 `is_owner = false` ⇒ 不建 sink ⇒ 每帧只把 PCM 混进混音器、
/// **一个字节都不写设备**。表现就是两侧状态都显示 `Streaming`、恢复延迟却是 `None`。
///
/// 断点的本质是：owner 是一个**身份**，却被记成了「槽里有没有东西」这种**一次性事实**。
/// 把 owner 变成可让位、可接管的状态，重连后的新会话就会重新打开设备并把混音输出接回
/// 扬声器，而 `PcmMixer` 对象继续复用 —— 多路混音语义不变。
struct PlayoutMixSlot {
    /// 多路汇聚的混音器（owner 与 guest 共用这一个对象）。
    mixer: PlayoutMix,
    frame_samples: usize,
    /// 当前 owner 的**源号**（0 = 无人持有播放设备）。
    ///
    /// 用源号当世代、而不是一个裸布尔：源号由 `NEXT_MIX_SOURCE` 全局单调分配、永不重复，
    /// 于是「让位」可以写成一次 `compare_exchange(我的源号 → 0)` —— **只有仍是当前 owner 的
    /// 那一路清得掉**。裸布尔做不到这一点：旧 owner 迟到的退出会把刚接管的新 owner 的标志
    /// 清成 false，第三个会话随后就能抢到 owner，同一台设备被两路同时写。
    owner: AtomicU32,
}

impl PlayoutMixSlot {
    /// FR-27：当前是否真有人持有播放设备（观测用；测试的判据 ⑧ 想知道的就是它）。
    #[allow(dead_code)]
    fn owner_alive(&self) -> bool {
        self.owner.load(Ordering::SeqCst) != 0
    }
}

/// 一路会话在引擎级混音器上的登记结果。
struct PlayoutAssignment {
    /// 引擎级混音器（owner 与 guest 共用同一个对象）。
    mixer: PlayoutMix,
    /// 本路的源号（停止时用它 `remove_source`）。
    source: u32,
    /// 本路的槽位凭据。**每一路都有** —— 谁抢到 owner 谁写设备，而谁能抢到是运行期决定的。
    slot: Arc<PlayoutMixSlot>,
}

/// 取得（必要时创建）引擎级混音器，并给本会话分配一个源号。
///
/// 只有 owner 会真的打开播放设备，其余会话把解码后的 PCM 混进来 —— 这就是 M4 的
/// 「同一接收端多路混音」。路数超过 FR-12 的上限时明确报 STREAM_LIMIT，而不是悄悄丢掉一路。
///
/// # 这里**不**决定谁是 owner（M4/FR-27 懒接管）
///
/// 早先的版本在这里做一次 `compare_exchange(0 → 本路源号)` 定 owner，只在建立播放管线
/// （收到 `OPEN_STREAM`）时被调用一次。它有两个漏：
///
/// 1. **已经在混音的 guest 没有任何通路重新走这里** —— owner 退出后它只能永远哑着混音；
/// 2. 首路的 owner 身份与「这一次调用」绑死，运行期再无可让位/接管的时机。
///
/// 所以 owner 的取得与让出都挪进播放循环（见 `playout_main` 的接管块）：谁在运行期抢到谁写设备。
fn acquire_playout_mixer(
    inner: &Arc<Inner>,
    codec: &CodecConfig,
) -> Result<PlayoutAssignment, AudioLinkError> {
    let mut slot = inner
        .playout_mixer
        .lock()
        .map_err(|_| AudioLinkError::bad_request("playout mixer poisoned"))?;
    let source = NEXT_MIX_SOURCE.fetch_add(1, Ordering::Relaxed);
    // 协议 §3 锁定 48 kHz / 2ch：多路混音的前提就是同一时间轴、同一格式（NFR-13）。
    let format = MixFormat {
        sample_rate: 48_000,
        channels: 2,
    };
    let slot = mixer_slot_for_frame(
        &mut slot,
        format,
        codec.frame_samples(),
        // 队列/混音器容量按允许的最大上限一次分配：运行中按 peer 从 120 调到 250 不重建队列。
        u64::from(MAX_JITTER_MAX_MS),
    )?;
    {
        let mut guard = slot.mixer.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .add_source(source)
            .map_err(|_| AudioLinkError::stream_limit(MIXER_FULL))?;
    }
    Ok(PlayoutAssignment {
        mixer: Arc::clone(&slot.mixer),
        source,
        slot,
    })
}

fn mixer_slot_for_frame(
    slot: &mut Option<Arc<PlayoutMixSlot>>,
    format: MixFormat,
    frame_samples: usize,
    max_target_ms: u64,
) -> Result<Arc<PlayoutMixSlot>, AudioLinkError> {
    if let Some(existing) = slot.as_ref() {
        if existing.frame_samples == frame_samples {
            return Ok(Arc::clone(existing));
        }
        let guard = existing
            .mixer
            .lock()
            .map_err(|_| AudioLinkError::bad_request("playout mixer poisoned"))?;
        if guard.source_count() != 0 {
            return Err(AudioLinkError::cap_unsupported(
                "simultaneous streams with different frame lengths are not supported",
            ));
        }
    }

    let fresh = Arc::new(PlayoutMixSlot {
        // 混音器每路缓冲与待播通道同一条容量口径（通道能装下的，混音器也必须装得下；
        // 它溢出时丢最旧，不报错 —— 容量若比通道小就会静默丢音频）。
        mixer: Arc::new(Mutex::new(PcmMixer::new(
            format,
            frame_samples,
            playback_queue_frames(
                u32::try_from(frame_samples / 48).unwrap_or(20).max(1),
                max_target_ms,
            ),
        ))),
        frame_samples,
        owner: AtomicU32::new(0),
    });
    *slot = Some(Arc::clone(&fresh));
    Ok(fresh)
}

/// 设备打开失败后的重试间隔（M4/FR-27 懒接管）。
///
/// 为什么必须有退避：`factory()` 在设备忙、权限不足、音频服务没起来时会失败，而播放拍是
/// 20 ms 一拍 —— 不退避就是每秒 50 次打开设备尝试，既把设备句柄与 CPU 打满，也把日志刷成噪声。
/// 250 ms 足以让瞬时故障过去，又不至于让接管明显迟到（验收给接管的窗口是秒级）。
const OWNER_TAKEOVER_RETRY: Duration = Duration::from_millis(250);

/// 抢 owner：成功 = 本路接下来负责把混音结果写进设备。
///
/// owner 里存的是**源号**（0 = 无人持有），所以「让位」能写成一次
/// `compare_exchange(我的源号 → 0)` —— 只有仍是当前 owner 的那一路清得掉，旧 owner 迟到的
/// 退出不会误清新 owner。CAS 也保证并发接管只有一个赢家：不会两路同时写同一台设备。
fn claim_playout_owner(slot: &PlayoutMixSlot, source: u32) -> bool {
    slot.owner
        .compare_exchange(0, source, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
}

/// 让位（幂等）：对「已经不是 owner」的调用者是空操作。
fn release_playout_owner(slot: &PlayoutMixSlot, source: u32) {
    let _ = slot
        .owner
        .compare_exchange(source, 0, Ordering::SeqCst, Ordering::SeqCst);
}

/// 打开播放设备，并把「零重采样」硬闸（NFR-13）过一遍。
///
/// 失败时**不动**已经打开的 sink：调用方自己决定是「保留旧的」（看门狗重建失败）还是
/// 「本来就没有」（接管失败，让位后重试）。
fn open_playout_sink(
    factory: &(dyn Fn() -> Result<Box<dyn PlayoutSink>, AudioError> + Send + Sync),
    sink: &mut Option<Box<dyn PlayoutSink>>,
) -> Result<(), AudioLinkError> {
    let open = factory().map_err(|error| audio_error(&error))?;
    require_unified_format("playout", open.backend_name(), open.device_format())?;
    *sink = Some(open);
    Ok(())
}

/// 一拍的提交结果。
///
/// 三态而不是 `bool`，是因为「设备写失败」与「结构性错误」要分开：
/// 前者是 FR-28 的看门狗要接手的现场（**不终止**播放线程，否则一次异常就永久静音），
/// 后者（混音器锁中毒 / 推入失败）说明别处已经不对了，继续跑没有意义。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FrameWrite {
    /// 成功（含非 owner：只混进引擎级混音器）。
    Ok,
    /// 设备侧写失败：由看门狗计时，到点重建 sink。
    SinkFailed,
    /// 结构性失败：调用方终止播放循环。
    Fatal,
}

/// 写出一帧。
///
/// 没接混音器时就是直通 sink（M1 起的行为）；接上之后本路先把样本混进去，
/// 只有 owner（**运行期抢到设备**的那一路）才把混音结果写出去 —— 于是多路只开一次设备。
///
/// 这里不看「建会话时我是不是 owner」：本路此时有没有 `sink` 就是答案（懒接管的全部状态
/// 只有这一个 `Option`）。没有 sink 只说明别人持有设备，帧照样要混进去。
fn write_frame(
    sink: &mut Option<Box<dyn PlayoutSink>>,
    mixer: &Option<Arc<Mutex<PcmMixer>>>,
    mix_source: u32,
    samples: &[f32],
    mixed: &mut Vec<f32>,
) -> FrameWrite {
    let Some(mixer) = mixer.as_ref() else {
        // 没有引擎级混音器：M1 的直通语义（本路直接写设备；没有设备就无处输出）。
        return match sink.as_mut() {
            None => FrameWrite::Ok,
            Some(open) => write_into(open, samples),
        };
    };
    let Ok(mut guard) = mixer.lock() else {
        return FrameWrite::Fatal;
    };
    if guard.push(mix_source, samples).is_err() {
        return FrameWrite::Fatal;
    }
    let Some(open) = sink.as_mut() else {
        return FrameWrite::Ok; // 还不是 owner：混进去就完事
    };
    guard.mix_frame(mixed);
    write_into(open, mixed)
}

/// sink 账本里的累计提交帧数（本路不持有设备时为 0）。
///
/// FR-28 的「有没有真的输出」就看它的增量：`PlayoutSink::write` 成功但账本不长的 sink
/// 与写失败的 sink 在这里是同一种事实。
fn sink_written_frames(sink: &Option<Box<dyn PlayoutSink>>) -> u64 {
    sink.as_ref().map_or(0, |open| open.stats().frames_written)
}

/// 把「这一拍写出去的 PCM」喂给连续静音统计，并在**一段连续静音结束**时发事件。
///
/// `synthetic = true` 表示引擎生成的输出（排播静音 / 升档 Hold 与欠载的掩盖），
/// `false` 表示这是真实帧内容 —— 后者才是「有流但没声音」，也是现有遥测看不到的那一半。
fn note_playout_beat(
    telemetry: &Arc<Mutex<TelemetryAggregator>>,
    events: &broadcast::Sender<EngineEvent>,
    peer: NodeId,
    samples: &[f32],
    frame_ms: u32,
    synthetic: bool,
    queue_depth: usize,
) {
    let peak = frame_peak(samples);
    let segment = match telemetry.lock() {
        // docs/77 §7.7：水位峰值**搭这一趟已有的锁**。播放循环里绝不许为它再抢一次 ——
        // 实测（2026-10-20）：单独抢锁会把播放线程拖慢，直接把
        // `queue_reject_burst::queue_rejects_under_wifi_style_bursts` 的硬零断言打红（B=4~8）。
        Ok(mut telemetry) => {
            telemetry.note_queue_depth(queue_depth);
            telemetry.record_playout_beat(peak, frame_ms, synthetic)
        }
        // 锁中毒（某处 panic）不该让播放线程跟着倒下：丢一段静音账，比整条链路哑掉强。
        Err(_) => None,
    };
    if let Some(segment) = segment {
        let _ = events.send(EngineEvent::SilenceDetected { peer, segment });
    }
}

/// FR-28：把坏掉的播放 sink 换掉 —— 停掉旧的（幂等），再向工厂要一个新的。
///
/// 失败时**保留**旧 sink 并返回错误：看门狗会退避后再来；放弃等于把「一次异常永久静音」
/// 换成「一次异常永久不看门」，那正是这条需求要根治的东西。
fn reopen_playout_sink(
    factory: &(dyn Fn() -> Result<Box<dyn PlayoutSink>, AudioError> + Send + Sync),
    sink: &mut Option<Box<dyn PlayoutSink>>,
) -> Result<(), AudioError> {
    if let Some(open) = sink.as_mut() {
        open.stop();
    }
    let next = factory()?;
    *sink = Some(next);
    Ok(())
}

/// 提交给设备，并把失败区分为「设备写失败」而不是结构性错误。
fn write_into(open: &mut Box<dyn PlayoutSink>, samples: &[f32]) -> FrameWrite {
    match open.write(samples) {
        Ok(()) => FrameWrite::Ok,
        Err(error) => {
            // 不在这里刷日志：2 s 的判定窗口里会连续失败 100 次，刷日志只会把真正的原因埋掉。
            // 需要留痕的是「看门狗决定重建」那一次（见 rebuild_playout_sink）。
            tracing::debug!(%error, "播放 sink 写入失败（FR-28 看门狗开始计时）");
            FrameWrite::SinkFailed
        }
    }
}

fn spawn_playout_thread(
    inner: &Arc<Inner>,
    session: &Arc<PeerSession>,
    codec: &CodecConfig,
    jitter_depth: Arc<AtomicUsize>,
) -> Result<PlayoutHandle, AudioLinkError> {
    let Some(factory) = inner.config.playout.as_ref() else {
        return Err(AudioLinkError::cap_unsupported(
            "this node has no playout sink configured",
        ));
    };

    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), AudioLinkError>>();
    let jitter_max_ms = Arc::clone(&session.jitter_max_ms);
    // 队列容量按允许的最大上限（500 ms）一次分配：运行中按 peer 动态调整上限（120 ↔ 250）
    // 不需要重建队列；实际生效上限由 playout_main / 会话循环每拍读取当前 peer 值控制。
    let (frame_tx, frame_rx) = crossbeam_channel::bounded(playback_queue_frames(
        codec.frame_ms,
        u64::from(MAX_JITTER_MAX_MS),
    ));
    let rejected_marks = Arc::new(RejectedMarks::new());
    let thread_rejected_marks = Arc::clone(&rejected_marks);
    let stop = new_stop_flag();
    let thread_stop = Arc::clone(&stop);
    // §7 排播状态：会话任务写、播放线程读；默认关闭（没有组基准时一切照旧）。
    let sync: PlayoutSyncHandle = Arc::new(Mutex::new(PlayoutSync::default()));
    let thread_sync = Arc::clone(&sync);
    // §4.1：音量状态每会话一份；起始 1.0（不做渐变起步）。
    let gain: Arc<Mutex<GainState>> = Arc::new(Mutex::new(GainState::new(1_000)));
    let thread_gain = Arc::clone(&gain);
    // FR-12：本地增益（本机用户给这台设备设的那一层）。取的是**引擎级表里的共享句柄**，
    // 不是新建一个：先设音量、后开流要生效，断开重连之后用户设的值也得还在。
    let thread_local_gain = inner.local_gain_state(session.id);
    let events = inner.events.clone();
    // M2：静音账与事件都要挂对端 id（`EngineEvent::Telemetry` 的已知缺陷不再重演）。
    let peer = session.id;

    let telemetry = Arc::clone(&session.telemetry);
    let tap = inner.config.measurement.clone();
    let frame_ms = u64::from(codec.frame_ms.max(1));
    let pcm = codec.interleaved_frame();

    // M4 汇聚：混音器是**引擎级**的。owner 真正打开 sink，其余会话把自己的帧混进来 ——
    // 同一台设备只被打开一次，多路在软件侧求和 + 软限幅。
    // FR-27：owner 是**可让位、可接管**的，所以重连后的新会话也会在这里抢到 owner 并重新开设备。
    let PlayoutAssignment {
        mixer,
        source: mix_source,
        slot,
    } = acquire_playout_mixer(inner, codec)?;
    let thread_mixer = Some(mixer.clone());
    // M4 懒接管：**每一路**都拿着工厂与槽位 —— 谁在运行期抢到 owner 谁写设备。
    // 所以不能再按「建会话时是不是 owner」裁剪工厂：那正是「已经在混音的 guest」哑掉的第二个原因
    // （它连打开设备的工具都没有）。
    let thread_factory = Arc::clone(factory);
    let thread_slot = Arc::clone(&slot);
    // 让位守卫跟着播放线程走：线程自己死掉（设备被拔、写失败、建 sink 失败、panic）也必须让位，
    // 否则引擎会永远以为「还有人持有设备」，别的路数一直抢不到。
    let owner_guard = PlayoutOwnerGuard {
        slot: Arc::clone(&slot),
        source: mix_source,
    };

    let join = std::thread::Builder::new()
        .name("audiolink-playout".to_string())
        .spawn(move || {
            // 守卫活到闭包结束：**所有**退出路径（含早期 return 与 panic）都会在 drop 时让位。
            let _owner_guard = owner_guard;
            playout_main(
                thread_factory.as_ref(),
                frame_ms,
                pcm,
                telemetry,
                tap,
                thread_stop,
                jitter_depth,
                jitter_max_ms,
                thread_sync,
                events,
                peer,
                thread_gain,
                thread_local_gain,
                thread_mixer.clone(),
                mix_source,
                thread_slot,
                frame_rx,
                thread_rejected_marks,
                ready_tx,
            );
        })
        .map_err(|_| AudioLinkError::bad_request("failed to spawn playout thread"))?;

    // 与采集侧同理：等播放器建好并过了「零重采样」断言再返回 ——
    // 否则发送端会以为对端已经在放音，而失败只留在一条日志里。
    match ready_rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(())) => Ok(PlayoutHandle {
            frames: frame_tx,
            rejected_marks,
            stop,
            join: Some(join),
            sync,
            gain,
            mixer: Some(mixer),
            mix_source: Some(mix_source),
            mix_slot: slot,
        }),
        // 线程自己报的错：它已经在退出路径上让位了（线程侧的守卫）。
        Ok(Err(error)) => Err(error),
        Err(_) => {
            // 超时：线程可能还活着，甚至已经抢到 owner。置 stop 让它下一拍退出，
            // 由它自己的守卫让位 —— 不留下「线程还在、owner 标志还立着」的孤儿。
            stop.store(true, Ordering::Relaxed);
            Err(AudioLinkError::bad_request(
                "playout sink did not report readiness in time",
            ))
        }
    }
}

/// 播放节拍与编码轮询期间把 Windows 系统定时器粒度提到 1 ms：默认 15.6 ms 粒度下
/// `std::thread::sleep` 的误差会超过一整个 10 ms 帧（见 docs/70）。离开作用域即还原。
#[cfg(windows)]
struct TimerResolutionGuard;

#[cfg(windows)]
impl TimerResolutionGuard {
    fn new() -> Self {
        // 1 ms 定时器粒度，见 docs/70。无指针参数，与 Drop 里的 timeEndPeriod 成对。
        #[allow(unsafe_code)]
        unsafe {
            windows::Win32::Media::timeBeginPeriod(1);
        }
        Self
    }
}

#[cfg(windows)]
impl Drop for TimerResolutionGuard {
    fn drop(&mut self) {
        // 1 ms 定时器粒度，见 docs/70。与 new() 里的 timeBeginPeriod(1) 对称。
        #[allow(unsafe_code)]
        unsafe {
            windows::Win32::Media::timeEndPeriod(1);
        }
    }
}

/// Android：把音频实时线程（采集枢纽 / 编码 / 播放）的内核调度优先级提到
/// `THREAD_PRIORITY_URGENT_AUDIO`（nice −19，与 Kotlin 侧 `LowLatencyPlayer` 播放线程同档）。
///
/// 默认优先级下这些线程与普通后台任务同级，会被抢占 —— 2026-10 真机现场的 A 线节拍超时
/// 与其引起的播放环供给欠载同源于此。Windows 不需要这条：节拍精度由 [`TimerResolutionGuard`]
/// 解决，WASAPI 自己的线程走 MMCSS。
///
/// 失败不致命（warn 后继续）：优先级是调度优化，不是正确性前提。
#[cfg(target_os = "android")]
fn boost_audio_thread_priority() {
    // SAFETY：`setpriority(PRIO_PROCESS, 0, …)` 只作用于调用线程自身的调度属性，
    // 不涉及任何内存访问；非零返回由下方显式处理。
    #[allow(unsafe_code)]
    let rc = unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, -19) };
    if rc != 0 {
        tracing::warn!(rc, "音频线程提优先级失败，按默认优先级继续");
    }
}

#[cfg(not(target_os = "android"))]
fn boost_audio_thread_priority() {}

#[allow(clippy::too_many_arguments)]
fn playout_main(
    factory: &(dyn Fn() -> Result<Box<dyn PlayoutSink>, AudioError> + Send + Sync),
    frame_ms: u64,
    pcm_len: usize,
    telemetry: Arc<Mutex<TelemetryAggregator>>,
    tap: Option<Arc<MeasurementTap>>,
    stop: Arc<AtomicBool>,
    jitter_depth: Arc<AtomicUsize>,
    jitter_max_ms: Arc<AtomicU32>,
    sync: PlayoutSyncHandle,
    events: broadcast::Sender<EngineEvent>,
    // M2：这一段静音账挂在哪个对端名下（事件带 id，多对端下不串流）。
    peer: NodeId,
    gain_state: Arc<Mutex<GainState>>,
    // FR-12：本地那一层增益（与上面这层相乘，见取帧分支）。
    local_gain_state: Arc<Mutex<GainState>>,
    mixer: Option<PlayoutMix>,
    mix_source: u32,
    mix_slot: Arc<PlayoutMixSlot>,
    frames: Receiver<PlaybackFrame>,
    rejected_marks: Arc<RejectedMarks>,
    ready_tx: std::sync::mpsc::Sender<Result<(), AudioLinkError>>,
) {
    #[cfg(windows)]
    let _timer_resolution = TimerResolutionGuard::new();
    boost_audio_thread_priority();
    let frame_ms_u32 = u32::try_from(frame_ms).unwrap_or(20);
    // 接收侧掩盖要等后续包到达才能发现洞；WiFi 暂停送包时，必须在播放截止时刻兜底。
    // 历史保存于增益之前，欠载时也重新应用当前音量，避免静音命令被旧音频绕过。
    let mut playout_concealer = match PcmConcealer::new(frame_ms_u32) {
        Ok(concealer) => concealer,
        Err(error) => {
            let _ = ready_tx.send(Err(audio_error(&error)));
            return;
        }
    };
    let mut concealed_pcm = vec![0.0; pcm_len];
    // M4 懒接管：本路有没有设备**不是**建会话时定下的，而是运行期抢来的 —— 所以这里
    // 一开始可以是 None，循环里再抢（见下方的接管块）。
    let mut sink: Option<Box<dyn PlayoutSink>> = None;
    // FR-28 看门狗只在「本路真的持有设备」时存在：非 owner 的「没有输出」是它的正常状态。
    let mut watchdog: Option<SinkWatchdog> = None;
    // 接管失败后的退避截止时刻（见 `OWNER_TAKEOVER_RETRY`）；初始为「现在」= 立即可试。
    let mut owner_retry_after = Instant::now();

    // 首次接管尝试：**每一条路都走这里**。首路必然抢到（owner 初值 0），后续路数抢不到就只混音。
    //
    // 为什么这一次要同步做完并把结果交给 `ready_tx`：建立播放管线那一步必须能回答「对端开流
    // 成功了吗」—— 抢到 owner 却打不开设备是**失败**，要上报，而不是安静地降级成 guest。
    if claim_playout_owner(&mix_slot, mix_source) {
        match open_playout_sink(factory, &mut sink) {
            Ok(()) => watchdog = Some(SinkWatchdog::new(Instant::now())),
            Err(error) => {
                // 打不开就不能占着 owner：让回，让别的路数去试。
                release_playout_owner(&mix_slot, mix_source);
                let _ = ready_tx.send(Err(error));
                return;
            }
        }
    }

    let _ = ready_tx.send(Ok(()));

    let period = Duration::from_millis(frame_ms);
    let silence = vec![0f32; pcm_len];
    let mut primed = false;
    let initial_jitter_max_ms = u64::from(jitter_max_ms.load(Ordering::Relaxed));
    let mut depth_state = PlayoutDepthState::new(
        jitter_depth.load(Ordering::Relaxed),
        frame_ms_u32,
        initial_jitter_max_ms,
    );
    let mut backlog = PlayoutBacklog::default();
    let mut next_write = Instant::now();
    let mut expected_seq: Option<u32> = None;
    let mut pending: Option<PlaybackFrame> = None;
    let mut playout_gap = PlayoutGapState::default();
    // 进入本次缺口前的目标深度：恢复时按「实测缺口（缺失拍数）+ 相对迟到量」
    // 抬到 base + missing_beats（封顶配置的 jitter_max_ms），不依赖下一次 1 Hz 观测。
    let mut gap_base_target: usize = 0;
    let mut refill_after_underrun = false;
    let mut scheduled_reported = false;
    let mut mixed: Vec<f32> = Vec::new();
    // docs/77 §7.7：当前是否处在「追赶序列」中 —— 一个洞只记一次洞数（`catchup_gaps`）。
    let mut catchup_active = false;

    'playout: while !stop.load(Ordering::Relaxed) {
        // 每个播放拍读取该通道当前生效的抖动上限（120 ↔ 250 动态生效，只影响本通道）。
        let jitter_max_ms = u64::from(jitter_max_ms.load(Ordering::Relaxed));
        depth_state.set_max_target_ms(jitter_max_ms);
        if primed && let Ok(mut state) = sync.lock() {
            state.next_tick = Some(next_write);
        }
        // 睡到下一个提交时刻。节奏必须由**本地时钟**决定，数据到没到只影响
        // 「这一拍写什么」，不影响「什么时候写」—— 否则每一个网络到达抖动都会直接
        // 变成出声时间抖动，§7 的「由 epoch 驱动而非到达时间驱动」就落空了。
        let now = Instant::now();
        if next_write > now {
            // sleep 的精度不兜底（Windows 默认定时器粒度 15.6 ms，超过一整个 10 ms 帧）：
            // 先睡到死线前 1 ms，再自旋校准到准确时刻。
            let remaining = next_write - now;
            if remaining > Duration::from_millis(1) {
                std::thread::sleep(remaining - Duration::from_millis(1));
            }
            while Instant::now() < next_write {
                std::hint::spin_loop();
            }
        }

        // 后端阻塞或系统抢占超过一帧时，那些播放拍已经过去，不能通过随后慢慢提交旧帧来
        // “补回来”：那会把一次短暂停顿变成余下整段音频的固定延迟。推进序号游标，随后由
        // take_due_frame 丢掉这些过期帧；保留当前所在的时钟相位，避免追赶式突发写入。
        let current = Instant::now();
        if primed && current > next_write {
            let missed = current.duration_since(next_write).as_nanos() / period.as_nanos();
            if missed > 0 {
                let missed = u32::try_from(missed).unwrap_or(u32::MAX);
                if let Some(seq) = expected_seq.as_mut() {
                    *seq = seq.wrapping_add(missed);
                }
                if let Ok(mut telemetry) = telemetry.lock() {
                    telemetry.record_underruns(missed);
                    // A 线分量（docs/73 §2 P0）：节拍超时 —— 与 underruns 同事件、分开记账。
                    telemetry.record_schedule_slips(missed);
                }
                next_write += period.saturating_mul(missed);
            }
        }
        next_write += period;

        // M4/FR-27 懒接管：owner 退出后，**已经在混音的 guest** 没有任何别的通路能重新拿到设备
        // ——它不会再收到一次 `OPEN_STREAM`，所以接管动作必须长在每一拍上。
        //
        // 抢到就开设备（成为 owner），抢不到就说明别人正持有 —— CAS 单赢家，不会两路同写一台设备。
        // 只在 `sink.is_none()`（本路还没有设备）时才试，且失败要退避，绝不每拍试开。
        if sink.is_none() && now >= owner_retry_after && claim_playout_owner(&mix_slot, mix_source)
        {
            match open_playout_sink(factory, &mut sink) {
                Ok(()) => {
                    watchdog = Some(SinkWatchdog::new(Instant::now()));
                    tracing::info!(
                        source = mix_source,
                        "M4 混音器 owner 接管：本路重新打开播放设备"
                    );
                }
                Err(error) => {
                    // 打开失败**必须让回**并退避（见 `OWNER_TAKEOVER_RETRY`）：
                    // 占着 owner 不放会让整台引擎永远没有设备写；每拍都试开则会把设备句柄与
                    // CPU 一起打满，还会把日志刷成噪声。
                    release_playout_owner(&mix_slot, mix_source);
                    owner_retry_after = Instant::now() + OWNER_TAKEOVER_RETRY;
                    tracing::warn!(
                        source = mix_source,
                        context = error.context(),
                        "M4 混音器 owner 接管失败，已让回并退避重试"
                    );
                    let _ = events.send(EngineEvent::Error {
                        code: ErrorCode::SinkRebuild.as_u16(),
                        context: format!(
                            "混音器 owner 接管失败（已让回，{} ms 后重试）：{}",
                            OWNER_TAKEOVER_RETRY.as_millis(),
                            error.context()
                        ),
                    });
                }
            }
        }

        // 起步攒帧：不足当前目标深度就继续等。这一拍**不补静音也不算欠载** ——
        // 还没开始播，谈不上「欠」；把攒帧期算成欠载会让欠载率失去意义。
        if !primed {
            let target = jitter_depth.load(Ordering::Relaxed).clamp(
                frames_for_ms(MIN_TARGET_MS, frame_ms_u32),
                frames_for_ms(jitter_max_ms, frame_ms_u32),
            );
            if frames.len() >= target {
                depth_state = PlayoutDepthState::new(target, frame_ms_u32, jitter_max_ms);
                primed = true;
                // §7 起播对齐：有排播时**首拍直接落在该帧的 target 上**，没有排播时才退回全局帧网格。
                //
                // 为什么必须锚到 target 本身（2026-09-17 第三层修复，两次尝试的结论）：
                // ① 拍点原本锚在**全局**帧网格（相位 0），而 target 也被向上取整到同一个全局网格 ——
                //    两端的时钟估计只差 ε，各自取整就可能落到**相邻两格**，整段音频差一帧（实测 20~40%）；
                // ② 把拍点改成「该帧 target 的相位」也**不够**：相位点可能落在 target **之前**，这一端
                //    要多等一拍（+20 ms）才播，另一端恰好 ≥ target 立刻播 —— 依然差一帧（实测 10 轮 2 轮）。
                // 锚到 target 之后，两端的首拍只差各自的 ε（回环约 2 ms），此后每拍 +frame 与 target 序列同步。
                // 详见 docs/49-m3-group-start-phase.md。
                let now_us = i64::try_from(now_monotonic_us()).unwrap_or(i64::MAX);
                let (anchor_us, sched_frame_us) = playout_start_anchor(&sync);
                if sched_frame_us > 0 {
                    let wait_us = anchor_us.saturating_sub(now_us).max(0);
                    next_write = Instant::now() + Duration::from_micros(wait_us as u64);
                } else {
                    let frame_us = i64::try_from(period.as_micros()).unwrap_or(20_000).max(1);
                    let remainder = now_us.rem_euclid(frame_us);
                    next_write =
                        Instant::now() + Duration::from_micros((frame_us - remainder) as u64);
                }
                // 这一拍只用来对齐起拍，不写数据；下一拍起就在 target 序列上，与对端一致。
                continue;
            } else {
                continue;
            }
        }

        // FR-28：链路还在给音频、设备却连续 2 s 一帧都没接走 → 换一个 sink。
        //
        // 为什么在这里判（而不是在写失败的那一拍直接重建）：一次写失败很常见（设备忙、缓冲瞬时满），
        // 直接重建等于抖动一下就把设备重开一遍；需求要的是「持续 2 s 没有输出」，
        // 所以计时器只认「真实音频这一拍有没有真的进到 sink 账本里」。
        if let Some(watchdog) = watchdog.as_mut()
            && let Some(stall) = watchdog.poll(now)
        {
            let attempt = watchdog.attempts().saturating_add(1);
            let reopened = reopen_playout_sink(factory, &mut sink);
            let rebuilt = reopened.is_ok();
            watchdog.note_rebuild_attempt(Instant::now(), rebuilt);

            // 2002 SINK_REBUILD：这是「自愈动作真的发生过」的唯一可见证据
            // （UI 的错误横幅、日志、验收测试都看它）。
            let _ = events.send(EngineEvent::Error {
                code: ErrorCode::SinkRebuild.as_u16(),
                context: match reopened {
                    Ok(()) => format!(
                        "播放器 {} ms 没有接走任何一帧音频但链路正常，已重建（第 {attempt} 次尝试，累计成功 {} 次）",
                        stall.silent_for.as_millis(),
                        watchdog.rebuilds()
                    ),
                    Err(error) => format!(
                        "播放器 {} ms 没有输出且重建失败（第 {attempt} 次尝试，累计成功 {} 次）：{}",
                        stall.silent_for.as_millis(),
                        watchdog.rebuilds(),
                        error.context()
                    ),
                },
            });

            if rebuilt {
                // 【时序状态处置】停摆这几秒的音频**已经过期**：清积压、把时间轴从「下一个到达的帧」重启。
                //
                // 为什么不按旧游标继续播：那些帧的播放时刻已经过去，追播只会把永久延迟钉进链路
                // （与 §7 第 1 条「宁可丢一帧，也不延迟出声」、以及本函数开头「被抢占后不追赶」同一口径）。
                // 也不把这些积压记成 `late_drops` —— 它们是自愈动作主动作废的，不是网络迟到，
                // 严格档的零容忍只该给真迟到。
                //
                // §7 排播不受影响：`expected_seq` 只决定「跳过哪些旧帧」，目标时刻由 epoch 换算
                // （`PlayoutSync::sample_index_of` 走首帧基准），重建不会破坏组内对齐。
                while frames.try_recv().is_ok() {}
                pending = None;
                expected_seq = None;
                playout_gap.on_ready();
                playout_concealer.reset();
                backlog.reset();
                // 新 sink 的队列是空的：按当前抖动目标重新攒出余量，否则刚重建就连着欠载。
                refill_after_underrun = true;
                // 重建本身耗时（打开设备通常几十毫秒）：把节奏拉回「现在 + 一拍」，
                // 免得刚自愈就被算成一串「错过的播放拍」而记一堆欠载。
                next_write = Instant::now() + period;
            }
        }

        // 升档必须真的建立出额外余量。若队列还没攒到新目标，这一拍写掩盖音频但不推进序号；
        // 弱网最多升到配置的 jitter_max_ms（延迟优先 120 ms / 稳定优先 250 ms）；
        // 重缓冲有严格上界，不会恢复成永久增长。
        let requested_target = jitter_depth.load(Ordering::Relaxed).clamp(
            frames_for_ms(MIN_TARGET_MS, frame_ms_u32),
            frames_for_ms(jitter_max_ms, frame_ms_u32),
        );
        let buffered_frames = frames.len() + usize::from(pending.is_some());
        // docs/77 §7.7：水位历史峰值 —— 棘轮是否真的在爬，看这一个数就够。
        // 注意：这里**不能**每拍抢 telemetry 锁 —— 接收侧每包要抢同一把，
        // 播放线程被拖慢会让队列更早撞满，直接把 queue_reject_burst 的硬零断言打红。
        // 最高档位无法再靠“升档”触发补水。欠载后等到至少一个新帧到达，再按当前目标
        // 重新建立余量；完全断流时不进入 Hold，播放游标仍按真实时间推进。
        if refill_after_underrun && buffered_frames > 0 {
            depth_state.refill_after_underrun(buffered_frames);
            refill_after_underrun = false;
        }
        // §7 预约播放：有组基准时，起播时刻由 epoch 决定，而不是「队列攒够就播」。
        // 等待与丢弃都补静音（保持时间轴推进），但等待**不**推进游标 —— 那帧还要在目标时刻播。
        // 队列为空时也仍然受 epoch 约束，不能把暂时取不到帧误判成自由播放并升档。
        let scheduled_mode = sync.lock().is_ok_and(|state| state.schedule.is_some());
        if let Some((action, sample_index)) =
            schedule_action(&sync, peek_frame(&frames, &mut pending))
        {
            match action {
                PlayoutAction::Wait { wait_us } => {
                    playout_concealer.reset();
                    report_playout_scheduled(
                        &events,
                        &sync,
                        sample_index,
                        wait_us,
                        &mut scheduled_reported,
                    );
                    if write_frame(&mut sink, &mixer, mix_source, &silence, &mut mixed)
                        == FrameWrite::Fatal
                    {
                        break 'playout;
                    }
                    note_playout_beat(
                        &telemetry,
                        &events,
                        peer,
                        &silence,
                        frame_ms_u32,
                        true,
                        buffered_frames,
                    );
                    continue;
                }
                PlayoutAction::Drop { late_us } => {
                    playout_concealer.reset();
                    if let Some(frame) = pending.take()
                        && let Some(seq) = expected_seq.as_mut()
                    {
                        *seq = frame.seq.wrapping_add(1);
                    }
                    if let Ok(mut telemetry) = telemetry.lock() {
                        telemetry.record_late_drop();
                    }
                    tracing::debug!(late_us, "§7 预约播放：过期帧已丢弃");
                    if write_frame(&mut sink, &mixer, mix_source, &silence, &mut mixed)
                        == FrameWrite::Fatal
                    {
                        break 'playout;
                    }
                    note_playout_beat(
                        &telemetry,
                        &events,
                        peer,
                        &silence,
                        frame_ms_u32,
                        true,
                        buffered_frames,
                    );
                    continue;
                }
                PlayoutAction::Play => report_playout_scheduled(
                    &events,
                    &sync,
                    sample_index,
                    0,
                    &mut scheduled_reported,
                ),
            }
        }

        // §7：有排播时不参与抖动深度升降，时间轴只能由 epoch 决定。
        //
        // 为什么（2026-09-17 第四次定位）：`Hold` 会「写一拍静音、不推进序号」—— 在本地游标模式下这
        // 是建立余量的正当手段，但在排播模式下它等于把这一端**整条时间轴后移一帧**。两端各自自适应升档，
        // 只要一端触发、另一端没触发，就出现「组内偏差不是 0 就是整整一帧」的失败样本
        // （实测 P50 20.03 ms、P95 20.38 ms，扣帧后 0.00 / 0.03 ms）。排播模式下时间轴由 epoch 说了算，
        // 余量该由协议 §7 的 lead_ms 提供，不该靠插入静音。
        let depth_action = if scheduled_mode {
            PlayoutDepthAction::Play
        } else {
            depth_state.action(requested_target, buffered_frames, Instant::now())
        };
        match depth_action {
            PlayoutDepthAction::Hold => {
                backlog.reset();
                // 主动补水不算新欠载，否则 1 Hz 控制器会被自己的 Hold 反复触发升档。
                conceal_playout_frame(&mut playout_concealer, &mut concealed_pcm);
                apply_playout_gain(&mut concealed_pcm, &gain_state, &local_gain_state);
                if write_frame(&mut sink, &mixer, mix_source, &concealed_pcm, &mut mixed)
                    == FrameWrite::Fatal
                {
                    break 'playout;
                }
                note_playout_beat(
                    &telemetry,
                    &events,
                    peer,
                    &concealed_pcm,
                    frame_ms_u32,
                    true,
                    buffered_frames,
                );
                continue;
            }
            PlayoutDepthAction::DropOldest(count) => {
                backlog.reset();
                if !drop_oldest_due_frames(
                    &frames,
                    &mut pending,
                    &mut expected_seq,
                    &telemetry,
                    count,
                ) {
                    break 'playout;
                }
                playout_concealer.note_discontinuity();
            }
            PlayoutDepthAction::Play => {}
        }

        // 多源共享一个设备，预约播放则共享 epoch；不能用某一路的水位
        // 改写其他路的时间轴。仅单源普通播放使用平台确认的输出快照。
        let single_source = mixer
            .as_ref()
            .is_none_or(|mixer| mixer.lock().is_ok_and(|mixer| mixer.source_count() == 1));
        if !scheduled_mode && single_source && depth_action == PlayoutDepthAction::Play {
            let output = sink.as_mut().and_then(|open| open.buffer_state());
            let action = backlog.observe(
                Instant::now(),
                frames.len() + usize::from(pending.is_some()),
                requested_target,
                (pcm_len / audiolink_audio::CHANNELS as usize) as u32,
                output,
            );
            if action != BacklogAction::Play {
                if !drop_oldest_due_frames(&frames, &mut pending, &mut expected_seq, &telemetry, 1)
                {
                    break 'playout;
                }
                playout_concealer.note_discontinuity();
                tracing::debug!(
                    ?action,
                    ?output,
                    requested_target,
                    "playout backlog recovery"
                );
                if action == BacklogAction::DrainOutput {
                    // 下游已有足够音频：停写一拍让它消耗，不能补静音把同一段水位灌回去。
                    continue;
                }
            }
        } else {
            backlog.reset();
        }

        let due = take_due_frame_after_reject(
            &frames,
            &mut pending,
            &mut expected_seq,
            &telemetry,
            (!scheduled_mode).then_some(rejected_marks.as_ref()),
        );
        if matches!(due, DueFrame::ReadyAfterRejectedGap(_)) {
            playout_concealer.note_discontinuity();
        }
        // 真实恢复节拍结束一次缺口：按实际缺失拍数立即抬升目标（慢降仍交给 1 Hz 滞回）。
        // 排播模式不参与抖动升降；`ReadyAfterRejectedGap` 是队列满拒收恢复，不归因网络抖动。
        let recovered_gap_beats =
            if matches!(due, DueFrame::Ready(_) | DueFrame::ReadyAfterRejectedGap(_)) {
                playout_gap.on_ready()
            } else {
                0
            };
        if matches!(due, DueFrame::Ready(_)) && !scheduled_mode && recovered_gap_beats > 0 {
            let desired = rise_target_for_measured_gap(
                gap_base_target,
                usize::try_from(recovered_gap_beats).unwrap_or(usize::MAX),
                frame_ms_u32,
                jitter_max_ms,
            );
            let _ = jitter_depth.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |depth| {
                Some(depth.max(desired))
            });
        }
        match due {
            DueFrame::Ready(mut frame) | DueFrame::ReadyAfterRejectedGap(mut frame) => {
                catchup_active = false;
                let _ = playout_concealer.process_good(&mut frame.samples);
                apply_playout_gain(&mut frame.samples, &gain_state, &local_gain_state);
                if let Some(watchdog) = watchdog.as_mut() {
                    watchdog.note_ready_frame(Instant::now());
                }
                // 真实帧：这一拍的内容是静音还是有声，正由它决定 ——「有流但内容是静音」
                // 是现有遥测的盲区（累计计数对它无话可说，见 docs/22 §11.5）。
                note_playout_beat(
                    &telemetry,
                    &events,
                    peer,
                    &frame.samples,
                    frame_ms_u32,
                    false,
                    buffered_frames,
                );
                let frames_before = sink_written_frames(&sink);
                let outcome =
                    write_frame(&mut sink, &mixer, mix_source, &frame.samples, &mut mixed);
                if let Some(watchdog) = watchdog.as_mut() {
                    // 「成功输出」= sink 账本这一拍真的长了一帧。写失败与「收下却不记账」
                    // 在这个口径下是同一种事实（见 sink_watchdog 模块文档）。
                    watchdog.note_audible_submit(
                        Instant::now(),
                        sink_written_frames(&sink).saturating_sub(frames_before),
                    );
                }
                if outcome == FrameWrite::Fatal {
                    break 'playout;
                }
                if let Some(tap) = tap.as_ref() {
                    tap.record_played(frame.seq, Instant::now());
                }
            }
            DueFrame::Missing => {
                backlog.reset();
                let gap =
                    playout_gap.on_missing(Instant::now(), frames.is_empty() && pending.is_none());
                if !scheduled_mode && gap.resync_cursor {
                    expected_seq = None;
                }
                // 欠载仍按原口径计数；实际输出在 120 ms 内淡出，不能等后续包才开始掩盖。
                // plc_count 保留接收解码侧的序号缺口口径，避免迟到包到达时重复计数。
                if let Ok(mut telemetry) = telemetry.lock() {
                    telemetry.record_underrun();
                }
                // docs/77 §7.7：追赶（`pending` 还持着超前帧）与空队列是两种欠载，分开记账。
                // 「洞」只在进入追赶的第一拍记一次 —— 否则一个 15 帧的洞会被数成 15 个洞。
                if pending.is_some() {
                    let entering = !catchup_active;
                    catchup_active = true;
                    if let Ok(mut telemetry) = telemetry.lock() {
                        if entering {
                            telemetry.record_catchup_gap();
                        }
                        telemetry.record_catchup_frames(1);
                    }
                } else {
                    catchup_active = false;
                }
                // §7：排播模式下不升档 —— 升档会引入「Hold 一拍」，而那会把整条时间轴后移一帧。
                if !scheduled_mode && gap.raise_depth {
                    let max_target = frames_for_ms(jitter_max_ms, frame_ms_u32);
                    let current = jitter_depth
                        .load(Ordering::Relaxed)
                        .clamp(frames_for_ms(MIN_TARGET_MS, frame_ms_u32), max_target);
                    gap_base_target = current;
                    let _ =
                        jitter_depth.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |depth| {
                            Some(depth.saturating_add(1).min(max_target))
                        });
                    refill_after_underrun = true;
                }
                conceal_playout_frame(&mut playout_concealer, &mut concealed_pcm);
                apply_playout_gain(&mut concealed_pcm, &gain_state, &local_gain_state);
                if write_frame(&mut sink, &mixer, mix_source, &concealed_pcm, &mut mixed)
                    == FrameWrite::Fatal
                {
                    break 'playout;
                }
                note_playout_beat(
                    &telemetry,
                    &events,
                    peer,
                    &concealed_pcm,
                    frame_ms_u32,
                    true,
                    buffered_frames,
                );
            }
            DueFrame::Disconnected => break,
        }
    }

    // 关流 / 会话结束：把进行中的静音段结算掉。不结算就会漏掉「关流那一刻正在静音」这一段 ——
    // 长跑里最典型的漏报形态（段还没结束，账本该写却没有机会写）。
    let closing = match telemetry.lock() {
        Ok(mut telemetry) => telemetry.finish_silence(),
        Err(_) => None,
    };
    if let Some(segment) = closing {
        let _ = events.send(EngineEvent::SilenceDetected { peer, segment });
    }

    if let Some(open) = sink.as_mut() {
        open.stop();
    }
}

fn conceal_playout_frame(concealer: &mut PcmConcealer, samples: &mut [f32]) {
    if concealer.conceal_into(samples).is_err() {
        samples.fill(0.0);
    }
}

/// 真帧与播放端掩盖共用增益路径；两层 ramp 每个输出拍各前进一步，历史不重复乘增益。
fn apply_playout_gain(
    samples: &mut [f32],
    remote: &Arc<Mutex<GainState>>,
    local: &Arc<Mutex<GainState>>,
) {
    let remote_gain = remote
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .next_frame_gain();
    let local_gain = local
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .next_frame_gain();
    let gain = combine_local_and_remote(remote_gain, local_gain);
    if (gain - 1.0).abs() > f32::EPSILON {
        for sample in samples {
            *sample *= gain;
        }
    }
}

/// 控制器主动丢帧：抖动深度**降档**、积压回收与稳态水位结算共用这一入口，丢掉最旧 `count` 拍。
///
/// 记账口径（第 85 轮拆分）：这一路径记 [`TelemetryAggregator::record_depth_drop`]，**不**记
/// `late_drops` —— 降档/回收/结算都是控制器为了约束排队延迟做出的**主动策略选择**，与链路质量无关，
/// 干净回环上每次降档都会发生一次（t≈30 s 首次降档）。`late_drops` 只留给「帧到得太晚」，
/// 即 `take_due_frame` 对落后于播放游标的帧的记账（保持原样，一字未改）。
///
/// 计的是**播放拍**而不是「帧」：控制器请求丢一拍时，那一拍取到的可能是真实帧（真的丢了音频），
/// 也可能是空拍（游标空推进）。两种都是这次降档的代价，一起计入。
///
/// 返回 `false` = 队列已断开，调用方应当结束播放循环。
fn drop_oldest_due_frames(
    frames: &Receiver<PlaybackFrame>,
    pending: &mut Option<PlaybackFrame>,
    expected_seq: &mut Option<u32>,
    telemetry: &Arc<Mutex<TelemetryAggregator>>,
    count: usize,
) -> bool {
    for _ in 0..count {
        match take_due_frame(frames, pending, expected_seq, telemetry) {
            DueFrame::Ready(_) | DueFrame::ReadyAfterRejectedGap(_) | DueFrame::Missing => {
                if let Ok(mut telemetry) = telemetry.lock() {
                    telemetry.record_depth_drop();
                }
            }
            DueFrame::Disconnected => return false,
        }
    }
    true
}

enum DueFrame {
    Ready(PlaybackFrame),
    ReadyAfterRejectedGap(PlaybackFrame),
    Missing,
    Disconnected,
}

#[derive(Default)]
struct PlayoutGapState {
    in_gap: bool,
    empty_since: Option<Instant>,
    /// 本次连续缺口的缺失播放拍数（`DueFrame::Missing` 次数）。
    ///
    /// 既用于恢复时按「实测缺口」快速抬升目标，也保证只在进入缺口的第一拍做
    /// 1 帧即时升档（语义保持 `raise_depth`），不会每拍重复改共享目标。
    missing_beats: u32,
}

struct PlayoutGapAction {
    raise_depth: bool,
    resync_cursor: bool,
}

impl PlayoutGapState {
    /// 恢复（重新取到真实帧）时结束本次缺口，并返回缺口期间累计的缺失拍数。
    fn on_ready(&mut self) -> u32 {
        let missing_beats = self.missing_beats;
        self.in_gap = false;
        self.empty_since = None;
        self.missing_beats = 0;
        missing_beats
    }

    fn on_missing(&mut self, now: Instant, empty: bool) -> PlayoutGapAction {
        let raise_depth = !self.in_gap;
        self.in_gap = true;
        self.missing_beats = self.missing_beats.saturating_add(1);
        let resync_cursor = if empty {
            let since = *self.empty_since.get_or_insert(now);
            now.saturating_duration_since(since) >= Duration::from_millis(CONCEAL_FADE_MS as u64)
        } else {
            self.empty_since = None;
            false
        };
        PlayoutGapAction {
            raise_depth,
            resync_cursor,
        }
    }
}

/// 取当前播放拍对应的帧；迟到帧直接丢弃，未来帧留到它自己的播放拍。
///
/// `expected_seq` 是播放时钟游标，而不是“最后收到的序号”。欠载写入静音后它照样推进，
/// 因此刚错过死线才到达的包不会在下一拍被播放并永久增加延迟。半区间比较保留 u32 回绕语义。
fn take_due_frame(
    frames: &Receiver<PlaybackFrame>,
    pending: &mut Option<PlaybackFrame>,
    expected_seq: &mut Option<u32>,
    telemetry: &Arc<Mutex<TelemetryAggregator>>,
) -> DueFrame {
    take_due_frame_after_reject(frames, pending, expected_seq, telemetry, None)
}

fn take_due_frame_after_reject(
    frames: &Receiver<PlaybackFrame>,
    pending: &mut Option<PlaybackFrame>,
    expected_seq: &mut Option<u32>,
    telemetry: &Arc<Mutex<TelemetryAggregator>>,
    rejected_marks: Option<&RejectedMarks>,
) -> DueFrame {
    loop {
        let frame = if let Some(frame) = pending.take() {
            frame
        } else {
            match frames.try_recv() {
                Ok(frame) => frame,
                Err(crossbeam_channel::TryRecvError::Empty) => {
                    if let Some(seq) = expected_seq.as_mut() {
                        *seq = seq.wrapping_add(1);
                    }
                    return DueFrame::Missing;
                }
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    return DueFrame::Disconnected;
                }
            }
        };

        let Some(expected) = *expected_seq else {
            *expected_seq = Some(frame.seq.wrapping_add(1));
            return DueFrame::Ready(frame);
        };
        let distance = frame.seq.wrapping_sub(expected);
        if distance == 0 {
            *expected_seq = Some(expected.wrapping_add(1));
            return DueFrame::Ready(frame);
        }
        if distance < (1 << 31) {
            // 满队列拒收 / 占位帧让位已经给接收序号留下永久缺口。只有确知这个缺口包含
            // 被标记的序号时，才跳到现有队头；普通网络缺帧仍逐拍掩盖，不能误伤弱网恢复。
            if let Some(rejected_marks) = rejected_marks
                && rejected_marks.covers_gap(expected, distance)
            {
                *expected_seq = Some(frame.seq.wrapping_add(1));
                return DueFrame::ReadyAfterRejectedGap(frame);
            }
            // docs/78 §A：缺口大到继续逐拍追必然把队列顶满时，一次跳队头。
            //
            // 为什么必须在这里断开：追赶的每一拍都把帧留在 `pending`、**不消费队列**，
            // 于是 D 拍的缺口让队列净增 D-1 帧。容量只有 30 帧时几个缺口就撞满，
            // 撞满又制造新的拒收缺口（现场 1209 洞 / 5104 拒收的正反馈，docs/77 §3.3）。
            //
            // 门控：排播模式下调用方传 `None`（`(!scheduled_mode).then_some(...)`），
            // 因此 A 只在非排播生效 —— 排播要求时间轴严格由 epoch 决定。
            if rejected_marks.is_some() && distance >= CATCHUP_JUMP_DISTANCE {
                *expected_seq = Some(frame.seq.wrapping_add(1));
                if let Ok(mut telemetry) = telemetry.lock() {
                    telemetry.record_catchup_jump();
                }
                return DueFrame::ReadyAfterRejectedGap(frame);
            }
            *pending = Some(frame);
            *expected_seq = Some(expected.wrapping_add(1));
            // C 线分量（docs/73 §2 P0）：游标追赶 —— 这一拍随后由调用方按 Missing 记
            // 一次 underrun；这里单独记账，回答「追赶占欠载的多少」。
            if let Ok(mut telemetry) = telemetry.lock() {
                telemetry.record_cursor_catchup();
            }
            return DueFrame::Missing;
        }

        if let Ok(mut telemetry) = telemetry.lock() {
            telemetry.record_late_drop();
        }
    }
}

/// 看一眼下一帧（不消费：必要时把它从队列挪进 `pending`）。
fn peek_frame<'a>(
    frames: &Receiver<PlaybackFrame>,
    pending: &'a mut Option<PlaybackFrame>,
) -> Option<&'a PlaybackFrame> {
    if pending.is_none() {
        match frames.try_recv() {
            Ok(frame) => *pending = Some(frame),
            Err(_) => return None,
        }
    }
    pending.as_ref()
}

/// 起拍锚点：返回（**本流首帧的 target 时刻** µs，排播网格长度 µs）。
/// 没有排播 / 还没收到首包时返回 (0, 0)，调用方据此退回全局帧网格（相位 0）。
///
/// # 为什么锚「首帧」而不是「队列里当前最旧的那一帧」（2026-09-17 第 58 轮）
///
/// 队列里最旧的一帧**不一定是本流的第一帧** —— 数据报到达顺序不保证，首帧可能还在网络上。
/// 一旦两端各自用「自己队列里的最旧帧」锚定，而这两个首帧序号相差 1，两端的拍点序列就整体差一帧：
/// 失败样本正是「**首次写出**就偏离 19.95 ms、两端写入次数只差 1」（见 docs/49 §5.4）—— 偏移发生在起拍那一拍，
/// 不是中途漂移。首帧样本序号由 `PlayoutSync.base` 给出（本流第一个数据报的 `(seq, sample_index)`），
/// 它与到达顺序无关，两端的取值必然一致。
fn playout_start_anchor(sync: &PlayoutSyncHandle) -> (i64, i64) {
    let Ok(state) = sync.lock().map(|guard| *guard) else {
        return (0, 0);
    };
    let Some(schedule) = state.schedule else {
        return (0, 0);
    };
    let Some((_base_seq, base_sample)) = state.base else {
        return (0, 0);
    };
    let frame_us = crate::epoch::frame_us(state.frame_samples);
    if frame_us <= 0 {
        return (0, 0);
    }
    (schedule.target_us(base_sample, state.offset_us), frame_us)
}

/// §7：有排播、且这一帧能换算成样本序号时给出判定；否则 `None`（走正常排播）。
fn schedule_action(
    sync: &PlayoutSyncHandle,
    frame: Option<&PlaybackFrame>,
) -> Option<(PlayoutAction, u32)> {
    let state = *sync.lock().ok()?;
    let schedule = state.schedule?;
    let sample_index = state.sample_index_of(frame?.seq)?;
    let now_us = i64::try_from(now_monotonic_us()).unwrap_or(i64::MAX);
    Some((
        schedule.action(now_us, sample_index, state.offset_us),
        sample_index,
    ))
}

/// 首次进入排播（等待或正好赶上）时报一次时间线，供验收与 UI 使用。
fn report_playout_scheduled(
    events: &broadcast::Sender<EngineEvent>,
    sync: &PlayoutSyncHandle,
    sample_index: u32,
    wait_us: u64,
    reported: &mut bool,
) {
    if *reported {
        return;
    }
    let Ok(state) = sync.lock().map(|guard| *guard) else {
        return;
    };
    let Some(schedule) = state.schedule else {
        return;
    };
    *reported = true;
    let _ = events.send(EngineEvent::PlayoutScheduled {
        epoch_id: schedule.epoch_id,
        target_local_us: schedule.local_target_us(sample_index, state.offset_us),
        wait_us,
    });
}

/// 一条流的基础 `flags`：帧长相关的位由**本端档位**决定（发送方向永远用本地 codec）。
///
/// # 契约（`FRAME_10MS`, bit2）
///
/// 本端 `codec.frame_ms == 10` 时，本会话发出的**每个**音频数据报都要带这一位 ——
/// 主包、冗余副本、NACK 重传三者一视同仁。理由：这一位的语义是「**该流**使用 10 ms 帧长」
/// （见 `Flags::FRAME_10MS` 的文档），它描述的是流而不是单个包；只在主包上置位会让
/// 接收端对重传包做出相反的判定，而重传包恰恰是丢包时唯一还在到的东西。
///
/// 接收端据此交叉校验协商结果（`StreamRxState::observe_frame_flag`）：位与有效帧长不符时
/// 只计数 + `warn`，**不断流**。
fn stream_flags(codec: &CodecConfig) -> Flags {
    if codec.frame_ms == 10 {
        Flags::FRAME_10MS
    } else {
        Flags::NONE
    }
}

/// 在基础位图上叠加本次发送的副本类型标志。
///
/// 用 `from_bits` + `|` 而不是「各自写死一个常量」：`Flags` 的构造器是私有的，
/// 而位图叠加本来就是这个类型要表达的意思（协议 §3 的 flags 是**位**集合）。
fn with_copy(base: Flags, copy: AudioCopy) -> Flags {
    let copy_bits = match copy {
        AudioCopy::Primary => Flags::NONE,
        AudioCopy::Redundant => Flags::FEC_REDUNDANT,
    };
    Flags::from_bits(base.bits() | copy_bits.bits())
}

fn codec_pref(config: &CodecConfig) -> CodecPref {
    CodecPref::Opus {
        frame_ms: u8::try_from(config.frame_ms).unwrap_or(20),
        bitrate_kbps: u16::try_from(config.bitrate_bps / 1_000).unwrap_or(160),
        fec: config.use_inband_fec,
        vbr: !config.use_cbr,
    }
}

fn random_u64() -> u64 {
    use rand::Rng;
    rand::rng().random()
}

/// 每次创建音频线程时发一枚**独立的**停止标志。
///
/// 刻意与会话/引擎的生命周期解耦：关掉一路流不该让整台引擎停下来，
/// 也不该让同进程里的另一路流受影响。谁创建线程，谁负责置位（`stop_capture` / `stop_playback`）。
fn new_stop_flag() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}

mod backlog;
mod jitter;
mod nack;
#[cfg(test)]
mod playout_tests;
#[cfg(test)]
mod sender_tests;
#[cfg(test)]
mod silence_tests;
mod sink_watchdog;

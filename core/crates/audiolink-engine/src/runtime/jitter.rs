//! 接收抖动控制：正常网络 20--60 ms，持续弱网最多到配置上限
//! （延迟优先 120 ms / 稳定优先 250 ms），与有界包重排。
//!
//! 所有保护垫都是**毫秒制**常量，运行时按帧长用 [`frames_for_ms`] 换算成帧数
//! （向上取整、至少一帧）：20 ms 帧下 20/40/120/60/60 ms → 1/2/6/3/3 帧，
//! 10 ms 帧下 → 2/4/12/6/6 帧。墙钟余量不随档位变化。
//!
//! # 两个「目标深度」不再共用一个常量（第 114 轮拆分）
//!
//! 这里有两个语义不同的量，曾经共用一个 `DEFAULT_TARGET`，于是「想调起步延迟」就得
//! 连带改「中等抖动该给多少余量」：
//!
//! * [`INITIAL_TARGET_MS`] = **起步档**：会话刚起播时攒够这么多毫秒才出声（= [`MIN_TARGET_MS`]，
//!   20 ms；20 ms 帧 = 1 帧，10 ms 帧 = 2 帧）。它是**出声延迟**的直接来源。
//! * [`DEFAULT_TARGET_MS`] = **中等抖动档**：`observe()` 在「抖动 ≤ 一帧」时选用的深度
//!   （40 ms）。它是**抗抖动保护**的一部分，由 M2 的口径决定，不该被起步延迟的需求牵动。
//!
//! 实测（本机，20 ms 帧）：起步档 40 ms → 20 ms 后，回环 P50 53 872 → 25 965 / 27 259 µs（两次）、
//! 接收侧水位 40 000 → 20 000 µs。
//!
//! ⚠️ **弱网代价在本机这个口径上判不出来，别把噪声当结论**：`soak-runner --tolerant` +
//! netem 2% / 15±15 ms 下 —— 300 s 档改前 20 拍 / 改后 23 拍；25 s 档两次重复分别是
//! 2 & 7 拍（改前）与 7 & 7 拍（改后）⇒ **区间重叠**，25 s 档自身的噪声就有 2~7 拍。
//! 要判「起步少攒一帧是否更易欠载」，得用更长档 + 多次重复，或者在真机弱网上量
//! （本机回环零丢包零抖动，本来就不覆盖这条路径）。

//! # 稳态水位结算
//!
//! 发送时钟、本机播放节拍与设备音频时钟是三个独立时钟域，全链路没有速率补偿：
//! ppm 级的供给/消费残差只能积在播放队列里。稳态（档位不变）下队列原本**只涨不跌**，
//! 直到撞上队列上限，然后以「投递失败 → 欠载 → 120 ms 淡出掩盖」的失控形式释放
//! （真机 30 min 水位 43 → 276 ms，见 docs/12 §11）。
//!
//! 结算机制：稳态下水位持续超出目标一整帧摆幅达 500 ms 时，播放层丢掉最旧一帧 ——
//! 游标正常推进、记 `depth_drops`、边界走既有 2.5 ms 平滑，把失控释放换成有界的内容跳过。
//! 盈余存在多久结算就发生多久，结算频率自然等于速率差。与被移除的两版护栏
//! （docs/12 §11.12/§11.14，代价 7×/103×）的区别：持续窗口过滤突发、每次只结算一帧、
//! 且目标之上永远保留一整帧抖动摆幅，绝不连续抽干余量制造新的欠载。

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

pub(super) const MIN_TARGET_MS: u64 = 20;
/// **起步档**：会话起播时攒够这么多毫秒才出声（20 ms 帧 = 1 帧，10 ms 帧 = 2 帧）。
///
/// 与 [`DEFAULT_TARGET_MS`] 分开：起步深度是**延迟**，中等抖动档是**抗抖动保护**。
/// 详见模块文档。
pub(super) const INITIAL_TARGET_MS: u64 = 20;
/// **中等抖动档**：`observe()` 在「抖动 ≤ 一帧」时选用的深度（40 ms）。
///
/// 由 M2 的抗抖动口径决定 —— 不要拿起步延迟的需求去改它（那正是第 114 轮拆分的理由）。
pub(super) const DEFAULT_TARGET_MS: u64 = 40;
/// 默认抖动上限（延迟优先）：120 ms。所有函数显式接收 `max_target_ms`，
/// 该常量只用于默认测试与注释口径，不再是运行时硬编码上限。
#[cfg(test)]
pub(super) const DEFAULT_MAX_TARGET_MS: u64 = super::DEFAULT_JITTER_MAX_MS as u64;
/// 稳定优先档的抖动上限：250 ms（覆盖实测 218 ms 到达停顿峰值并留余量）。
#[cfg(test)]
pub(super) const STABLE_MAX_TARGET_MS: u64 = super::STABLE_JITTER_MAX_MS as u64;
const FULL_REORDER_MS: u64 = 60;
const STABLE_WINDOWS_TO_SHRINK: u32 = 5;
/// 单次缺口 / 补水恢复的 Hold 总预算（毫秒）。
///
/// Hold 用掩盖静音冻结播放游标来建立余量；同一缺口若在回包、升档或 1 Hz 目标变化时
/// 反复重置预算，会把一次欠载放大成上百毫秒的静音。预算按墙钟封顶：10 ms 档最多 2 帧，
/// 20/40/60 ms 档最多 1 帧（满足「10–20 ms」上限，同时保留最小补水手段）。
const HOLD_BUDGET_MS: u64 = 20;
const REORDER_CAPACITY_MS: u64 = 60;
/// 待播队列容量的「批量到达」余量（ms）：上限目标与重排容量之外，再留出一个 Wi-Fi 批次的洪峰。
///
/// Wi-Fi 节电/聚合让包**成批**到达（DTIM 节拍 ~100 ms 一批）：批到达瞬间，会话任务会把
/// 批内全部帧一次性投进待播队列。容量的墙钟口径必须装下「深度已被抖动顶到上限」+「一整批」，
/// 否则批式到达每批都撞满队列拒收（B 线）——现场 1767 s 314 次、本装置复现 30 s 297 次
/// （`tests/engine/queue_reject_burst.rs`）。容量只是余量，不是延迟：水位由自适应目标深度决定。
const QUEUE_BATCH_HEADROOM_MS: u64 = 120;
// 发送端先发当前主包、再发上一帧副本。低缓冲档也须留出同批数据报的到达间隙，
// 否则主包刚丢就被确认成洞，紧随其后的冗余副本永远赶不上解码游标。
const REDUNDANT_REORDER_GRACE: Duration = Duration::from_millis(5);
const DISCONTINUITY_FRAMES: u32 = 1_000;
/// 稳态水位结算的盈余门槛：水位高出目标这么多帧才认定为持续盈余
/// （目标之上保留一整帧摆幅，正常抖动永远不触发结算）。
const SETTLE_EXCESS_FRAMES: usize = 1;
/// 盈余必须持续满一个窗口才结算一帧，结算后重新计时 —— 结算频率自然跟随速率差，
/// 与被移除的「每拍丢一帧」护栏（docs/12 §11.12，代价 7×）相区别。
const SETTLE_EXCESS_WINDOW: Duration = Duration::from_millis(500);

/// 待播队列容量（帧数）：**墙钟口径**（上限目标 + 重排容量 + 批量到达余量）按帧长换算，下限 16 帧。
///
/// 延迟优先（120 ms）10 ms 档 = 300 ms → 30 帧（旧固定值 16 只有 160 ms，深度顶到上限后
/// 余量仅 4 帧，一个 ~100 ms 的 Wi-Fi 批次即溢出）；20 ms 档 = 15 → 夹到下限 16。
/// 稳定优先（250 ms）自动放大为 430 ms：10 ms 档 43 帧、20 ms 档 22 帧。
pub(super) fn playback_queue_frames(frame_ms: u32, max_target_ms: u64) -> usize {
    let queue_capacity_ms = max_target_ms + REORDER_CAPACITY_MS + QUEUE_BATCH_HEADROOM_MS;
    frames_for_ms(queue_capacity_ms, frame_ms).max(16)
}

/// 掩盖占位帧的投递上限（帧数）：当前目标深度 + 重排容量。
///
/// 占位帧的唯一职责是防止播放端走到洞时欠载；水位已不低于「目标 + 一个重排窗」时，
/// 继续投占位帧是纯压载 —— 它会把队列顶向容量、把随后的真实帧挤成满队列拒收（B 线）。
/// 让位的缺口经 `note_dropped_seq` 标记给播放端，走 docs/75 的跳队头恢复。
/// 与帧长联动：10 ms 档 = 目标 2~12 + 6 = 8~18 帧；20 ms 档 = 1~6 + 3 = 4~9 帧。
pub(super) fn conceal_ceiling_frames(target_frames: usize, frame_ms: u32) -> usize {
    target_frames.saturating_add(frames_for_ms(REORDER_CAPACITY_MS, frame_ms))
}

/// 毫秒保护垫 → 帧数：向上取整、至少一帧（20 ms → 20 ms 帧 1 帧 / 10 ms 帧 2 帧）。
pub(super) fn frames_for_ms(ms: u64, frame_ms: u32) -> usize {
    usize::try_from(ms.div_ceil(u64::from(frame_ms.max(1))))
        .unwrap_or(usize::MAX)
        .max(1)
}

/// 换档时按墙钟水位重换算帧数深度：旧帧长下的毫秒余量在新帧长下向上取整，并夹到新边界。
pub(super) fn rescale_depth_frames(
    frames: usize,
    from_frame_ms: u32,
    to_frame_ms: u32,
    max_target_ms: u64,
) -> usize {
    let depth_ms = u64::try_from(frames)
        .unwrap_or(u64::MAX)
        .saturating_mul(u64::from(from_frame_ms.max(1)));
    frames_for_ms(depth_ms, to_frame_ms).clamp(
        frames_for_ms(MIN_TARGET_MS, to_frame_ms),
        frames_for_ms(max_target_ms, to_frame_ms),
    )
}

/// 抖动观测 → 目标帧数的统一单调映射。
///
/// - `jitter <= frame/4`：起步档（20 ms）；
/// - `jitter <= frame`：中等抖动档（40 ms）；
/// - `jitter > frame`：至少覆盖「迟到量向上取整到帧 + 一帧余量」，且不低于中等抖动档，
///   封顶 `max_target_ms`（默认 120 ms，稳定优先 250 ms）。
///
/// 旧实现直接用 `ceil(jitter / frame) + 1`：10 ms 帧下 `jitter = 10 ms` 走 `<= frame`
/// 分支得到 4 帧（40 ms），而 `11 ms` 只得到 3 帧（30 ms）—— 抖动更大目标反而更小。
/// 这里把「40 ms 中档下限」纳入 `> frame` 分支，并对两档帧长都保持单调不降。
/// 对 20 ms 帧，`ceil((jitter + frame) / frame)` 与原 `ceil(jitter / frame) + 1`
/// 恒等（`ceil(x + 1) = ceil(x) + 1`），因此标准档既有映射完全不变。
pub(super) fn map_jitter_frames(
    jitter_us: u32,
    frame_us: u32,
    frame_ms: u32,
    max_target_ms: u64,
) -> usize {
    let frame_us = u64::from(frame_us.max(1));
    let min_frames = frames_for_ms(MIN_TARGET_MS, frame_ms);
    let default_frames = frames_for_ms(DEFAULT_TARGET_MS, frame_ms);
    let max_frames = frames_for_ms(max_target_ms, frame_ms);
    let jitter_us = u64::from(jitter_us);
    if jitter_us <= frame_us / 4 {
        min_frames
    } else if jitter_us <= frame_us {
        default_frames
    } else {
        let headroom = jitter_us.saturating_add(frame_us).div_ceil(frame_us);
        usize::try_from(headroom)
            .unwrap_or(usize::MAX)
            .max(default_frames)
            .min(max_frames)
    }
}

/// 播放侧按「实测缺口」快速抬升：缺口持续了 `missing_frames` 拍，说明原有目标
/// （`base_target`）之外还多缺了这么多帧；下一次同规模停顿至少需要 `base_target + 缺拍`。
///
/// 先夹到该帧长的 `[20 ms, max_target_ms]` 界内；调用方用原子 `max` 合并，1 Hz / 到达侧
/// 已经给的更高目标不会被这次计算压低。
pub(super) fn rise_target_for_measured_gap(
    base_target: usize,
    missing_frames: usize,
    frame_ms: u32,
    max_target_ms: u64,
) -> usize {
    base_target.saturating_add(missing_frames).clamp(
        frames_for_ms(MIN_TARGET_MS, frame_ms),
        frames_for_ms(max_target_ms, frame_ms),
    )
}

/// 1 秒窗口内按「唯一新序号」到达时刻统计最大正向到达偏差（µs）。
///
/// 为什么单独统计峰值，而不是只靠 1 Hz 的 P95：
/// - 10 ms 帧约 100 个到达样本/秒，像「每秒一次 100 ms 停顿」这样的稀疏突发只占 1%，
///   P95 永远看不见，目标深度不升，只能等真正欠载后每次 +1 帧慢慢爬；
/// - 只取**正向**偏差（间隔 − 标称帧间隔，负值夹 0）：只有比标称间隔更晚的到达才会让
///   待播队列变浅甚至欠载；提前到达不会消耗余量；
/// - 调用方只在 `accepted_new_seq` 时喂入，冗余副本背靠背到达不会污染到达间隔。
#[derive(Debug, Default)]
pub(super) struct ArrivalPeakWindow {
    last_arrival: Option<Instant>,
    peak_us: Option<u32>,
}

impl ArrivalPeakWindow {
    /// 记录一次唯一新序号到达；返回与上一次唯一到达的间隔（µs，首次到达为 `None`）。
    pub(super) fn record(&mut self, arrived_at: Instant, nominal_us: u32) -> Option<u32> {
        let previous = self.last_arrival.replace(arrived_at)?;
        let interval_us = u32::try_from(arrived_at.saturating_duration_since(previous).as_micros())
            .unwrap_or(u32::MAX);
        let positive_us = interval_us.saturating_sub(nominal_us);
        let peak = self.peak_us.get_or_insert(0);
        *peak = (*peak).max(positive_us);
        Some(interval_us)
    }

    /// 取走本窗口峰值并清空；窗口内没有新到达时为 `None`。
    pub(super) fn take_peak(&mut self) -> Option<u32> {
        self.peak_us.take()
    }

    /// 换流 / 重建接收态时清空历史到达，避免跨流制造虚假间隔。
    pub(super) fn reset(&mut self) {
        self.last_arrival = None;
        self.peak_us = None;
    }
}

/// 1 Hz 更新的目标深度控制器。
///
/// 升档立即生效（P95 正常映射 + 稀疏突发峰值）；降档要连续稳定 5 个窗口且每次只降一档，
/// 避免把短时波动固化为长延迟。
#[derive(Debug)]
pub(super) struct AdaptiveJitterDepth {
    target_frames: usize,
    stable_windows: u32,
    frame_ms: u32,
    max_target_ms: u64,
}

impl AdaptiveJitterDepth {
    pub(super) fn new(frame_ms: u32, max_target_ms: u64) -> Self {
        Self {
            // 起步 = 最小档：出声延迟从这里开始（第 114 轮：与中等抖动档拆开）。
            target_frames: frames_for_ms(INITIAL_TARGET_MS, frame_ms),
            stable_windows: 0,
            frame_ms: frame_ms.max(1),
            max_target_ms,
        }
    }

    /// 纯 P95 观测（保留既有调用面与正常映射）。
    #[cfg(test)]
    pub(super) fn observe(
        &mut self,
        jitter_p95_us: Option<u32>,
        underruns: u32,
        frame_us: u32,
    ) -> usize {
        self.observe_with_peak(jitter_p95_us, None, underruns, frame_us)
    }

    /// 带稀疏突发峰值观测：峰值映射出的余量高于当前目标时立即升档（有上限），
    /// 不改变 P95 的 20/40/60…上限映射与 5 窗口降档滞回。
    pub(super) fn observe_with_peak(
        &mut self,
        jitter_p95_us: Option<u32>,
        burst_peak_us: Option<u32>,
        underruns: u32,
        frame_us: u32,
    ) -> usize {
        let frame_ms = self.frame_ms;
        let map_jitter =
            |jitter: u32| map_jitter_frames(jitter, frame_us, frame_ms, self.max_target_ms);
        let measured = jitter_p95_us.map(map_jitter);
        let max_frames = frames_for_ms(self.max_target_ms, frame_ms);

        let mut wanted = measured.unwrap_or(self.target_frames);
        if let Some(peak) = burst_peak_us {
            wanted = wanted.max(map_jitter(peak));
        }
        if underruns > 0 {
            // 欠载只阻止降档；真正的快速抬升由播放侧（实测缺口）和到达侧
            // （相对迟到量）即时写入共享目标，然后在这里 raise_to 合并。
            wanted = wanted.max(self.target_frames);
        }

        if wanted > self.target_frames {
            self.target_frames = wanted.min(max_frames);
            self.stable_windows = 0;
        } else if wanted < self.target_frames && underruns == 0 && measured.is_some() {
            self.stable_windows = self.stable_windows.saturating_add(1);
            if self.stable_windows >= STABLE_WINDOWS_TO_SHRINK {
                self.target_frames = self.target_frames.saturating_sub(1).max(wanted);
                self.stable_windows = 0;
            }
        } else {
            self.stable_windows = 0;
        }

        self.target_frames
    }

    /// 到达侧即时快升：把单个唯一新序号的**正向**到达间隔偏差（相对迟到量）按同一
    /// 单调映射换算成目标并立即抬升；只升不降，回落仍走 1 Hz 的 5 窗口稳定滞回。
    ///
    /// 用于消除 1 Hz 聚合窗口的滞后：稀疏 80–120 ms 停顿在下一次 1 Hz tick 之前
    /// 就能把目标抬高，后续包不必先欠载。
    pub(super) fn observe_relative_lateness(&mut self, late_us: u32, frame_us: u32) -> usize {
        let wanted = map_jitter_frames(late_us, frame_us, self.frame_ms, self.max_target_ms);
        self.raise_to(wanted);
        self.target_frames
    }

    /// 接收播放线程的即时升档，防止 1 Hz 控制器随后用旧值把它覆盖。
    pub(super) fn raise_to(&mut self, target_frames: usize) {
        let target_frames = target_frames.clamp(
            frames_for_ms(MIN_TARGET_MS, self.frame_ms),
            frames_for_ms(self.max_target_ms, self.frame_ms),
        );
        if target_frames > self.target_frames {
            self.target_frames = target_frames;
            self.stable_windows = 0;
        }
    }

    /// 帧长协商换档：更新换算基准，当前深度按墙钟水位重换算到新帧长。
    pub(super) fn set_frame_ms(&mut self, frame_ms: u32) {
        let frame_ms = frame_ms.max(1);
        if frame_ms == self.frame_ms {
            return;
        }
        self.target_frames = rescale_depth_frames(
            self.target_frames,
            self.frame_ms,
            frame_ms,
            self.max_target_ms,
        );
        self.frame_ms = frame_ms;
        self.stable_windows = 0;
    }

    /// 按通道动态调整抖动上限（ms）：下调时立即把控制器目标夹到新上限，
    /// 上调时保留当前目标（后续观测/快升可按新上限升高）。
    pub(super) fn set_max_target_ms(&mut self, max_target_ms: u64) {
        if max_target_ms == self.max_target_ms {
            return;
        }
        self.max_target_ms = max_target_ms;
        let max_frames = frames_for_ms(max_target_ms, self.frame_ms);
        if self.target_frames > max_frames {
            self.target_frames = max_frames;
            self.stable_windows = 0;
        }
    }
}

/// 仅当共享目标仍是控制器观察到的旧值时发布决策。
///
/// 若播放线程在计算期间因欠载升档，比较交换会失败并保留更高的新值。
pub(super) fn publish_target(
    shared: &AtomicUsize,
    observed: usize,
    desired: usize,
    frame_ms: u32,
    max_target_ms: u64,
) -> usize {
    match shared.compare_exchange(observed, desired, Ordering::Relaxed, Ordering::Relaxed) {
        Ok(_) => desired,
        Err(current) => current.clamp(
            frames_for_ms(MIN_TARGET_MS, frame_ms),
            frames_for_ms(max_target_ms, frame_ms),
        ),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PlayoutDepthAction {
    Play,
    Hold,
    DropOldest(usize),
}

/// 播放线程的升档计划与 Hold 预算。
///
/// # Hold 状态机（`recovering` / `holds_remaining`）
///
/// - **允许 Hold**：一次新的恢复期开始（目标升档 `requested > active`，或欠载后
///   `refill_after_underrun` 发现可播放水位低于当前档位）时，按「目标 − 可播放连续水位」
///   计算缺口，但一次恢复期最多只消耗 [`HOLD_BUDGET_MS`] 等值帧（10 ms 档 2 帧，
///   20/40/60 ms 档 1 帧）。每次 Hold 消耗一帧预算，并写一拍掩盖静音、不推进游标。
/// - **只 Play**：预算耗尽后接受未达目标的事实恢复时钟推进；稳态水位足够时只 Play；
///   降档 `requested < active` 只允许 `DropOldest`（有积压才丢）或 Play。
/// - **不重复累计**：同一恢复期内，`refill_after_underrun`、1 Hz 目标变化（`planned_frames`
///   改变）都不会重新填满 `holds_remaining`，只保留剩余预算（见 `recovering`）。
/// - **何时重置**：可播放水位重新达到当前目标（真正恢复）、降档、或稳态结算时才结束本次
///   恢复期并清空预算；单个恢复节拍不会重置，避免回包后的下一拍又开启第二轮长 Hold。
/// - **Mute / 静音语义**：Hold 只写引擎掩盖/静音拍，不推进真实帧游标、不计欠载反馈，
///   增益仍由调用方既有路径应用。
#[derive(Debug)]
pub(super) struct PlayoutDepthState {
    active_frames: usize,
    planned_frames: usize,
    holds_remaining: usize,
    /// 当前是否处在一次「缺口 / 升档恢复期」内。恢复期内预算只能消耗不能补充，
    /// 直到水位真正回到目标或发生降档。
    recovering: bool,
    frame_ms: u32,
    max_target_ms: u64,
    /// 稳态水位结算：水位首次越过「目标 + 摆幅」的时刻；回落或结算后清零。
    settle_since: Option<Instant>,
}

impl PlayoutDepthState {
    pub(super) fn new(initial_frames: usize, frame_ms: u32, max_target_ms: u64) -> Self {
        let initial_frames = initial_frames.clamp(
            frames_for_ms(MIN_TARGET_MS, frame_ms),
            frames_for_ms(max_target_ms, frame_ms),
        );
        Self {
            active_frames: initial_frames,
            planned_frames: initial_frames,
            holds_remaining: 0,
            recovering: false,
            frame_ms: frame_ms.max(1),
            max_target_ms,
            settle_since: None,
        }
    }

    /// 动态调整该通道的抖动上限（ms）。下调时 `action` 会把
    /// `requested_frames` 夹到新上限并按既有 `DropOldest` 语义收缩积压。
    pub(super) fn set_max_target_ms(&mut self, max_target_ms: u64) {
        self.max_target_ms = max_target_ms;
    }

    #[cfg(test)]
    const fn active_frames(&self) -> usize {
        self.active_frames
    }

    /// 单次恢复期允许的 Hold 帧数上限：按墙钟封顶 10–20 ms。
    fn hold_budget_frames(&self) -> usize {
        frames_for_ms(HOLD_BUDGET_MS, self.frame_ms)
    }

    /// 已在当前档位发生欠载时，按现有目标重新建立真实水位。
    ///
    /// 调用方只在队列重新出现数据后触发；完全断流时继续推进播放游标，不能反复补静音冻结时间轴。
    /// 若本次缺口期间已经开过 Hold 预算（`recovering` 且预算已花掉/正在花），这里**不重置**，
    /// 防止回包时重新累计一轮长 Hold；水位已经达到当前档位时结束恢复期。
    pub(super) fn refill_after_underrun(&mut self, buffered_frames: usize) {
        self.settle_since = None;
        if buffered_frames >= self.active_frames {
            self.planned_frames = self.active_frames;
            self.holds_remaining = 0;
            self.recovering = false;
            return;
        }
        if !self.recovering {
            self.planned_frames = self.active_frames;
            let deficit = self.active_frames.saturating_sub(buffered_frames);
            self.holds_remaining = deficit.min(self.hold_budget_frames());
            self.recovering = true;
        }
    }

    /// 升档用有界静音建立余量；降档只在确有积压时丢最旧帧，让目标深度真实下降。
    /// 稳态下做水位结算：持续盈余丢最旧一帧（见模块文档「稳态水位结算」）。
    pub(super) fn action(
        &mut self,
        requested_frames: usize,
        buffered_frames: usize,
        now: Instant,
    ) -> PlayoutDepthAction {
        let requested_frames = requested_frames.clamp(
            frames_for_ms(MIN_TARGET_MS, self.frame_ms),
            frames_for_ms(self.max_target_ms, self.frame_ms),
        );
        if requested_frames < self.active_frames {
            let drop_frames = self
                .active_frames
                .saturating_sub(requested_frames)
                .min(buffered_frames.saturating_sub(requested_frames));
            self.active_frames = requested_frames;
            self.planned_frames = requested_frames;
            self.holds_remaining = 0;
            self.recovering = false;
            self.settle_since = None;
            return if drop_frames > 0 {
                PlayoutDepthAction::DropOldest(drop_frames)
            } else {
                PlayoutDepthAction::Play
            };
        }
        if requested_frames == self.active_frames {
            // 稳态水位结算：盈余持续满窗口才丢一帧；期间任意一拍回落即重新计时。
            if buffered_frames > requested_frames + SETTLE_EXCESS_FRAMES {
                let since = *self.settle_since.get_or_insert(now);
                if now.saturating_duration_since(since) >= SETTLE_EXCESS_WINDOW {
                    self.settle_since = None;
                    self.holds_remaining = 0;
                    self.recovering = false;
                    return PlayoutDepthAction::DropOldest(1);
                }
            } else {
                self.settle_since = None;
            }
            if buffered_frames >= requested_frames {
                // 可播放连续水位回到目标：恢复期真正结束，下一次独立缺口才有新预算。
                self.planned_frames = requested_frames;
                self.holds_remaining = 0;
                self.recovering = false;
                return PlayoutDepthAction::Play;
            }
            if self.holds_remaining > 0 {
                self.holds_remaining -= 1;
                return PlayoutDepthAction::Hold;
            }
            return PlayoutDepthAction::Play;
        }

        self.settle_since = None;
        if requested_frames != self.planned_frames {
            self.planned_frames = requested_frames;
            let deficit = requested_frames.saturating_sub(buffered_frames);
            if self.recovering {
                // 同一恢复期内目标再变（1 Hz 映射 / 播放侧升档）：只保留剩余预算，不补发。
                self.holds_remaining = self.holds_remaining.min(deficit);
            } else {
                self.recovering = true;
                self.holds_remaining = deficit.min(self.hold_budget_frames());
            }
        }
        if buffered_frames >= requested_frames {
            self.active_frames = requested_frames;
            self.holds_remaining = 0;
            self.recovering = false;
            return PlayoutDepthAction::Play;
        }
        if self.holds_remaining > 0 {
            self.holds_remaining -= 1;
            return PlayoutDepthAction::Hold;
        }

        // 网络未在预算内补齐：接受未达目标的事实并恢复时钟推进，不能把短期升档变成永久延迟。
        // `recovering` 保持为 true 直到水位真正回到目标，避免随后每拍重新开预算。
        self.active_frames = requested_frames;
        PlayoutDepthAction::Play
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct EncodedAudioPacket {
    pub(super) seq: u32,
    pub(super) payload: Vec<u8>,
    arrived_at: Instant,
}

#[derive(Debug, Default)]
pub(super) struct ReorderBatch {
    pub(super) ready: Vec<EncodedAudioPacket>,
    pub(super) late_drops: u32,
    /// 这是该序号第一次进入窗口；重复副本和已经过期的包为 `false`。
    pub(super) accepted_new_seq: bool,
}

/// 小型序号重排窗。
///
/// 40 ms 及以下档位遇到洞时最多等 5 ms，让紧随其后的冗余副本补洞；
/// 60 ms 档位拥有一帧真实余量，允许等待最多一个帧周期。连续包始终立即交付。
/// 无论目标深度如何，未来包占用封顶 60 ms 等值帧数，防止异常序号或恶意流量无界占用内存。
///
/// **还有第二个等待理由（§8.1 的 NACK）**：当窗口里出现洞、且会话已经把重传请求发出去时，
/// 由调用方通过 [`PacketReorderBuffer::set_retransmit_grace`] 给出一个有界等待窗口。
/// 没有这个窗口，重传回来的包会直接撞上「游标已推进」被判迟到 —— 请求发了却救不回音频。
#[derive(Debug)]
pub(super) struct PacketReorderBuffer {
    expected_seq: Option<u32>,
    pending: Vec<EncodedAudioPacket>,
    recent_delivered: Vec<u32>,
    frame_period: Duration,
    frame_ms: u32,
    target_frames: usize,
    /// 给洞一整个帧周期重排余量的档位下限（60 ms 等值帧数）。
    full_reorder_frames: usize,
    /// 待排未来包的容量上限（60 ms 等值帧数）。
    reorder_capacity: usize,
    /// 抖动深度上限（ms），用于 `set_target_frames` 的边界夹取。
    max_target_ms: u64,
    /// 发现洞时给重传留的有界窗口（`Duration::ZERO` = 不等）。
    retransmit_grace: Duration,
    /// 当前这个洞是什么时候发现的；没有洞时为 `None`。
    gap_since: Option<Instant>,
}

impl PacketReorderBuffer {
    pub(super) fn new(frame_period: Duration, max_target_ms: u64) -> Self {
        let frame_ms = u32::try_from(frame_period.as_millis()).unwrap_or(20).max(1);
        let reorder_capacity = frames_for_ms(REORDER_CAPACITY_MS, frame_ms);
        Self {
            expected_seq: None,
            pending: Vec::with_capacity(reorder_capacity + 1),
            recent_delivered: Vec::with_capacity(reorder_capacity * 2),
            frame_period,
            frame_ms,
            // 起步档与共享播放目标一致；低档只为同批冗余副本留短暂重排窗口。
            target_frames: frames_for_ms(INITIAL_TARGET_MS, frame_ms),
            full_reorder_frames: frames_for_ms(FULL_REORDER_MS, frame_ms),
            reorder_capacity,
            max_target_ms,
            retransmit_grace: Duration::ZERO,
            gap_since: None,
        }
    }

    /// 动态调整该通道的抖动上限（ms），供按 peer 热更新时夹取 `target_frames`。
    pub(super) fn set_max_target_ms(&mut self, max_target_ms: u64) {
        self.max_target_ms = max_target_ms;
        let max_frames = frames_for_ms(max_target_ms, self.frame_ms);
        if self.target_frames > max_frames {
            self.target_frames = max_frames;
        }
    }

    /// 设置「等重传」的有界窗口；调用方在没有待补洞时应传 `Duration::ZERO`。
    pub(super) fn set_retransmit_grace(&mut self, grace: Duration) {
        self.retransmit_grace = grace;
    }

    pub(super) fn set_target_frames(&mut self, target_frames: usize) {
        self.target_frames = target_frames.clamp(
            frames_for_ms(MIN_TARGET_MS, self.frame_ms),
            frames_for_ms(self.max_target_ms, self.frame_ms),
        );
    }

    pub(super) fn push(&mut self, seq: u32, payload: Vec<u8>, arrived_at: Instant) -> ReorderBatch {
        let mut batch = ReorderBatch::default();
        let expected = self.expected_seq.get_or_insert(seq);
        let distance = seq.wrapping_sub(*expected);

        // 默认冗余双发会让同一序号出现两次。近期已交付或仍在窗口中的副本是正常去重，
        // 不能污染 late_drops；从未交付却已越过播放游标的包仍按真正迟到记账。
        if self.recent_delivered.contains(&seq)
            || self.pending.iter().any(|packet| packet.seq == seq)
        {
            return batch;
        }
        if distance >= (1 << 31) {
            batch.late_drops = 1;
            return batch;
        }

        if distance >= DISCONTINUITY_FRAMES {
            batch.late_drops = u32::try_from(self.pending.len()).unwrap_or(u32::MAX);
            self.pending.clear();
            self.recent_delivered.clear();
            self.expected_seq = Some(seq);
        }

        batch.accepted_new_seq = true;
        self.pending.push(EncodedAudioPacket {
            seq,
            payload,
            arrived_at,
        });
        self.sort_pending();
        self.drain_contiguous(&mut batch.ready);

        if self.reorder_wait().is_zero() || self.pending.len() > self.reorder_capacity {
            self.force_earliest(&mut batch.ready);
        }
        self.refresh_gap(arrived_at);
        batch
    }

    pub(super) fn next_deadline(&self) -> Option<Instant> {
        let wait = self.reorder_wait();
        if wait.is_zero() {
            return None;
        }
        // 有洞：从**发现洞**那一刻起算有界等待（等的是重传，不是后续包）。
        // 无洞：沿用原先的「最旧待排包到达 + 一帧」口径。
        match self.gap_since {
            Some(since) => Some(since + wait),
            None => self
                .pending
                .iter()
                .map(|packet| packet.arrived_at + wait)
                .min(),
        }
    }

    pub(super) fn flush_expired(&mut self, now: Instant) -> ReorderBatch {
        if (!self.pending.is_empty() && self.reorder_wait().is_zero())
            || self.next_deadline().is_some_and(|deadline| deadline <= now)
        {
            return self.release_gap(now);
        }
        ReorderBatch::default()
    }

    /// 网络重排窗口到期，或播放端的真实余量已耗尽。
    pub(super) fn release_gap(&mut self, now: Instant) -> ReorderBatch {
        let mut batch = ReorderBatch::default();
        self.force_earliest(&mut batch.ready);
        self.refresh_gap(now);
        batch
    }

    /// 发现洞时重排窗的固有等待（不含对方额外给的重传 grace）。
    ///
    /// 低档只等同批冗余副本的短暂间隙；60 ms 及以上档位拥有一帧真实余量。
    /// 调用方用它判断一次重传往返是否来得及。
    pub(super) fn base_gap_wait(&self) -> Duration {
        if self.target_frames >= self.full_reorder_frames {
            self.frame_period
        } else {
            REDUNDANT_REORDER_GRACE.min(self.frame_period)
        }
    }

    fn reorder_wait(&self) -> Duration {
        if !self.has_gap() {
            return Duration::ZERO;
        }
        self.base_gap_wait().max(self.gap_wait())
    }

    /// 当前该给洞的等待时长：没有洞、或调用方没开窗口时为 0。
    fn gap_wait(&self) -> Duration {
        if self.has_gap() {
            self.retransmit_grace
        } else {
            Duration::ZERO
        }
    }

    /// 待排窗里第一个包不是「下一个该交付的序号」→ 存在洞。
    fn has_gap(&self) -> bool {
        let Some(expected) = self.expected_seq else {
            return false;
        };
        self.pending
            .first()
            .is_some_and(|packet| packet.seq != expected)
    }

    /// 洞出现时记下发现时刻；洞补上就清空（下一段等待重新计时）。
    fn refresh_gap(&mut self, now: Instant) {
        if self.has_gap() {
            if self.gap_since.is_none() {
                self.gap_since = Some(now);
            }
        } else {
            self.gap_since = None;
        }
    }

    fn sort_pending(&mut self) {
        let Some(expected) = self.expected_seq else {
            return;
        };
        self.pending
            .sort_by_key(|packet| packet.seq.wrapping_sub(expected));
    }

    fn drain_contiguous(&mut self, ready: &mut Vec<EncodedAudioPacket>) {
        loop {
            self.sort_pending();
            let Some(expected) = self.expected_seq else {
                return;
            };
            if self
                .pending
                .first()
                .is_none_or(|packet| packet.seq != expected)
            {
                return;
            }
            let packet = self.pending.remove(0);
            self.expected_seq = Some(expected.wrapping_add(1));
            self.remember_delivered(packet.seq);
            ready.push(packet);
        }
    }

    fn remember_delivered(&mut self, seq: u32) {
        let recent_capacity = self.reorder_capacity * 2;
        if self.recent_delivered.len() >= recent_capacity {
            self.recent_delivered.remove(0);
        }
        self.recent_delivered.push(seq);
    }

    fn force_earliest(&mut self, ready: &mut Vec<EncodedAudioPacket>) {
        self.sort_pending();
        let Some(packet) = self.pending.first() else {
            return;
        };
        self.expected_seq = Some(packet.seq);
        self.drain_contiguous(ready);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn packet(seq: u32, now: Instant) -> (u32, Vec<u8>, Instant) {
        (seq, vec![seq as u8], now)
    }

    fn push(buffer: &mut PacketReorderBuffer, seq: u32, now: Instant) -> ReorderBatch {
        let (seq, payload, arrived_at) = packet(seq, now);
        buffer.push(seq, payload, arrived_at)
    }

    fn seqs(batch: &ReorderBatch) -> Vec<u32> {
        batch.ready.iter().map(|packet| packet.seq).collect()
    }

    /// 批量到达余量的换算表：容量 = 上限目标 120 ms + 重排容量 60 ms + 批次余量 120 ms = 300 ms，
    /// 下限 16 帧。只有 10 ms 档相对旧固定值（16 帧）变大；其余帧长维持历史行为。
    #[test]
    fn playback_queue_capacity_is_wall_clock_aware_with_a_floor() {
        assert_eq!(
            playback_queue_frames(10, DEFAULT_MAX_TARGET_MS),
            30,
            "10 ms 档：300 ms → 30 帧"
        );
        assert_eq!(
            playback_queue_frames(20, DEFAULT_MAX_TARGET_MS),
            16,
            "20 ms 档：300 ms → 15 帧，夹到下限 16"
        );
        assert_eq!(playback_queue_frames(40, DEFAULT_MAX_TARGET_MS), 16);
        assert_eq!(playback_queue_frames(60, DEFAULT_MAX_TARGET_MS), 16);
    }

    #[test]
    fn conceal_ceiling_is_target_depth_plus_one_reorder_window() {
        // 10 ms 档：目标 2~12 + 重排 6 = 8~18 帧；始终低于容量 30，给批式到达的真实帧留足余量。
        assert_eq!(conceal_ceiling_frames(2, 10), 8);
        assert_eq!(conceal_ceiling_frames(12, 10), 18);
        // 20 ms 档：目标 1~6 + 重排 3 = 4~9 帧。
        assert_eq!(conceal_ceiling_frames(1, 20), 4);
        assert_eq!(conceal_ceiling_frames(6, 20), 9);
    }

    /// 稳定优先档（250 ms 上限）下队列容量随上限公式自动放大：
    /// 250 + 重排 60 + 批次余量 120 = 430 ms → 10 ms 档 43 帧 / 20 ms 档 22 帧。
    /// 218 ms 停顿后成批回包（10 ms 档约 22 帧）落在「最大目标 25 帧被消费后余量 + 22」
    /// 与 43 帧容量之间，掩盖让位线（25 + 6 = 31 帧）也仍低于容量，不会把真实帧顶成满队列拒收。
    #[test]
    fn stable_priority_queue_capacity_scales_with_max_target() {
        assert_eq!(playback_queue_frames(10, STABLE_MAX_TARGET_MS), 43);
        assert_eq!(playback_queue_frames(20, STABLE_MAX_TARGET_MS), 22);
        assert_eq!(conceal_ceiling_frames(25, 10), 31);
        assert_eq!(conceal_ceiling_frames(13, 20), 16);
        assert!(playback_queue_frames(10, STABLE_MAX_TARGET_MS) > 25 + 6);
        assert!(playback_queue_frames(20, STABLE_MAX_TARGET_MS) > 13 + 3);
    }

    #[test]
    fn stable_priority_max_target_covers_measured_218ms_peak() {
        // 10 ms 帧：218 ms 正向迟到映射为 ceil((218 + 10) / 10) = 23 帧（230 ms），
        // 延迟优先（120 ms）会夹到 12 帧；稳定优先允许到 25 帧（250 ms）。
        assert_eq!(
            map_jitter_frames(218_000, 10_000, 10, DEFAULT_MAX_TARGET_MS),
            12
        );
        assert_eq!(
            map_jitter_frames(218_000, 10_000, 10, STABLE_MAX_TARGET_MS),
            23
        );
        let mut depth = AdaptiveJitterDepth::new(10, STABLE_MAX_TARGET_MS);
        assert_eq!(
            depth.observe_with_peak(Some(2_000), Some(218_000), 0, 10_000),
            23
        );
        depth.raise_to(usize::MAX);
        assert_eq!(depth.target_frames, 25, "10 ms 档 250 ms = 25 帧");
        let mut twenty = AdaptiveJitterDepth::new(20, STABLE_MAX_TARGET_MS);
        twenty.raise_to(usize::MAX);
        assert_eq!(twenty.target_frames, 13, "20 ms 档 250 ms 向上取整 = 13 帧");
        assert_eq!(
            rise_target_for_measured_gap(2, 100, 10, STABLE_MAX_TARGET_MS),
            25
        );
        // Hold 预算封顶 20 ms 不随抖动上限放宽：10 ms 档仍最多 2 帧。
        let now = Instant::now();
        let mut state = PlayoutDepthState::new(2, 10, STABLE_MAX_TARGET_MS);
        assert_eq!(state.action(25, 0, now), PlayoutDepthAction::Hold);
        assert_eq!(state.action(25, 0, now), PlayoutDepthAction::Hold);
        assert_eq!(state.action(25, 0, now), PlayoutDepthAction::Play);
        assert_eq!(state.active_frames(), 25);
        // 重排 target 也按同一 250 ms 上限夹取。
        let mut reorder = PacketReorderBuffer::new(Duration::from_millis(10), STABLE_MAX_TARGET_MS);
        reorder.set_target_frames(usize::MAX);
        assert_eq!(reorder.target_frames, 25);
    }

    #[test]
    fn in_order_packets_pass_without_waiting() {
        let now = Instant::now();
        let mut buffer = PacketReorderBuffer::new(Duration::from_millis(20), DEFAULT_MAX_TARGET_MS);
        assert_eq!(seqs(&push(&mut buffer, 7, now)), [7]);
        assert_eq!(seqs(&push(&mut buffer, 8, now)), [8]);
        assert!(buffer.next_deadline().is_none());
    }

    #[test]
    fn sixty_ms_target_repairs_one_packet_reordering() {
        let now = Instant::now();
        let mut buffer = PacketReorderBuffer::new(Duration::from_millis(20), DEFAULT_MAX_TARGET_MS);
        buffer.set_target_frames(3);
        assert_eq!(seqs(&push(&mut buffer, 0, now)), [0]);
        assert!(
            push(&mut buffer, 2, now + Duration::from_millis(20))
                .ready
                .is_empty()
        );
        let repaired = push(&mut buffer, 1, now + Duration::from_millis(25));
        assert_eq!(seqs(&repaired), [1, 2]);
        assert_eq!(repaired.late_drops, 0);
    }

    #[test]
    fn deadline_releases_future_packet_and_late_packet_is_dropped() {
        let now = Instant::now();
        let mut buffer = PacketReorderBuffer::new(Duration::from_millis(20), DEFAULT_MAX_TARGET_MS);
        buffer.set_target_frames(3);
        assert_eq!(seqs(&push(&mut buffer, 0, now)), [0]);
        assert!(
            push(&mut buffer, 2, now + Duration::from_millis(20))
                .ready
                .is_empty()
        );
        let expired = buffer.flush_expired(now + Duration::from_millis(40));
        assert_eq!(seqs(&expired), [2]);
        let late = push(&mut buffer, 1, now + Duration::from_millis(41));
        assert!(late.ready.is_empty());
        assert_eq!(late.late_drops, 1);
    }

    #[test]
    fn sequence_wrap_is_reordered_in_half_range_order() {
        let now = Instant::now();
        let mut buffer = PacketReorderBuffer::new(Duration::from_millis(20), DEFAULT_MAX_TARGET_MS);
        buffer.set_target_frames(3);
        assert_eq!(seqs(&push(&mut buffer, u32::MAX, now)), [u32::MAX]);
        assert!(push(&mut buffer, 1, now).ready.is_empty());
        assert_eq!(seqs(&push(&mut buffer, 0, now)), [0, 1]);
    }

    #[test]
    fn delayed_redundant_copies_are_silently_deduplicated() {
        let now = Instant::now();
        let mut buffer = PacketReorderBuffer::new(Duration::from_millis(20), DEFAULT_MAX_TARGET_MS);
        buffer.set_target_frames(3);

        assert!(push(&mut buffer, 0, now).accepted_new_seq);
        assert!(push(&mut buffer, 1, now + Duration::from_millis(20)).accepted_new_seq);
        let duplicate = push(&mut buffer, 0, now + Duration::from_millis(20));
        assert!(!duplicate.accepted_new_seq);
        assert_eq!(duplicate.late_drops, 0);
        assert!(duplicate.ready.is_empty());
    }

    #[test]
    fn duplicate_pending_copy_does_not_consume_reorder_capacity() {
        let now = Instant::now();
        let mut buffer = PacketReorderBuffer::new(Duration::from_millis(20), DEFAULT_MAX_TARGET_MS);
        buffer.set_target_frames(3);

        assert_eq!(seqs(&push(&mut buffer, 0, now)), [0]);
        assert!(push(&mut buffer, 2, now).accepted_new_seq);
        let duplicate = push(&mut buffer, 2, now + Duration::from_millis(1));
        assert!(!duplicate.accepted_new_seq);
        assert_eq!(duplicate.late_drops, 0);
        assert_eq!(seqs(&push(&mut buffer, 1, now)), [1, 2]);
    }

    #[test]
    fn depth_rises_immediately_and_shrinks_only_after_stable_hysteresis() {
        // 起步档与中等抖动档已拆成两个常量（第 114 轮）：这条测的是**升降档迟滞**，
        // 所以显式把起点抬到中等抖动档，不依赖 new() 的起步值 —— 否则一调起步延迟就会连带改这里。
        let mut depth = AdaptiveJitterDepth::new(20, DEFAULT_MAX_TARGET_MS);
        depth.raise_to(frames_for_ms(DEFAULT_TARGET_MS, 20));
        depth.raise_to(3);
        assert_eq!(depth.observe(Some(2_000), 1, 20_000), 3);
        for _ in 0..STABLE_WINDOWS_TO_SHRINK - 1 {
            assert_eq!(depth.observe(Some(2_000), 0, 20_000), 3);
        }
        assert_eq!(depth.observe(Some(2_000), 0, 20_000), 2);
        for _ in 0..STABLE_WINDOWS_TO_SHRINK {
            depth.observe(Some(2_000), 0, 20_000);
        }
        assert_eq!(depth.target_frames, 1);
    }

    #[test]
    fn one_playout_underrun_raises_only_once_at_ten_ms() {
        let mut depth = AdaptiveJitterDepth::new(10, DEFAULT_MAX_TARGET_MS);
        depth.raise_to(3);
        assert_eq!(depth.observe(Some(2_000), 1, 10_000), 3);
        for _ in 0..STABLE_WINDOWS_TO_SHRINK - 1 {
            assert_eq!(depth.observe(Some(2_000), 0, 10_000), 3);
        }
        assert_eq!(depth.observe(Some(2_000), 0, 10_000), 2);
    }

    #[test]
    fn a_fresh_controller_starts_at_the_minimum_depth() {
        // 起步档 = 最小档 = 20 ms：它是**出声延迟**的直接来源。这条断言防止有人把起步值
        // 悄悄抬回中等抖动档 —— 那会白送一档延迟（第 114 轮实测：回环 P50 +27.9 ms）。
        let mut depth = AdaptiveJitterDepth::new(20, DEFAULT_MAX_TARGET_MS);
        assert_eq!(depth.target_frames, frames_for_ms(INITIAL_TARGET_MS, 20));
        assert_eq!(INITIAL_TARGET_MS, MIN_TARGET_MS);
        assert_eq!(
            frames_for_ms(MIN_TARGET_MS, 20),
            1,
            "起步档就是 20 ms（20 ms 帧 = 1 帧，10 ms 帧 = 2 帧）"
        );
        // 还没有抖动测量时保持起步档，不得自己往上爬。
        assert_eq!(
            depth.observe(None, 0, 20_000),
            frames_for_ms(MIN_TARGET_MS, 20)
        );
    }

    #[test]
    fn jitter_thresholds_map_to_twenty_forty_and_sixty_ms() {
        let mut low = AdaptiveJitterDepth::new(20, DEFAULT_MAX_TARGET_MS);
        for _ in 0..STABLE_WINDOWS_TO_SHRINK {
            low.observe(Some(5_000), 0, 20_000);
        }
        assert_eq!(low.target_frames, 1);

        let mut medium = AdaptiveJitterDepth::new(20, DEFAULT_MAX_TARGET_MS);
        assert_eq!(medium.observe(Some(20_000), 0, 20_000), 2);

        let mut high = AdaptiveJitterDepth::new(20, DEFAULT_MAX_TARGET_MS);
        assert_eq!(high.observe(Some(20_001), 0, 20_000), 3);
    }

    #[test]
    fn renewed_jitter_or_missing_measurements_cancel_fast_recovery() {
        let mut depth = AdaptiveJitterDepth::new(20, DEFAULT_MAX_TARGET_MS);
        depth.raise_to(6);
        for _ in 0..4 {
            assert_eq!(depth.observe(Some(2_000), 0, 20_000), 6);
        }
        assert_eq!(depth.observe(None, 0, 20_000), 6);
        for _ in 0..4 {
            assert_eq!(depth.observe(Some(2_000), 0, 20_000), 6);
        }
        assert_eq!(depth.observe(Some(2_000), 1, 20_000), 6);
        for _ in 0..4 {
            assert_eq!(depth.observe(Some(2_000), 0, 20_000), 6);
        }
        assert_eq!(depth.observe(Some(2_000), 0, 20_000), 5);
    }

    #[test]
    fn sparse_burst_peak_raises_immediately_and_recovers_with_hysteresis() {
        let mut depth = AdaptiveJitterDepth::new(20, DEFAULT_MAX_TARGET_MS);
        // 正常低抖动窗口：峰值 0 不改变最小档。
        assert_eq!(depth.observe_with_peak(Some(2_000), Some(0), 0, 20_000), 1);
        // 单次 100 ms 峰值：ceil(100 / 20) + 1 = 6 帧（120 ms 上限），立即升档。
        assert_eq!(
            depth.observe_with_peak(Some(2_000), Some(100_000), 0, 20_000),
            6
        );
        // 峰值消失后仍按既有滞回：连续 5 个稳定窗口才降一档。
        for _ in 0..STABLE_WINDOWS_TO_SHRINK - 1 {
            assert_eq!(depth.observe_with_peak(Some(2_000), None, 0, 20_000), 6);
        }
        assert_eq!(depth.observe_with_peak(Some(2_000), None, 0, 20_000), 5);
        for _ in 0..STABLE_WINDOWS_TO_SHRINK * 4 {
            depth.observe_with_peak(Some(2_000), None, 0, 20_000);
        }
        assert_eq!(depth.target_frames, 1, "峰值消失后最终回到最小档");
    }

    #[test]
    fn ten_ms_frames_one_hundred_ms_stall_per_second_raises_target_via_peak() {
        // 重现「10 ms 帧、每秒一次 100 ms 停顿」：约 100 个到达样本里只有 1 个 110 ms 间隔。
        // P95 落在正常样本上（映射仍是起步 2 帧），峰值 100 ms 则立刻把目标顶到
        // ceil(100 / 10) + 1 = 11 帧（110 ms），覆盖这次稀疏突发而无需先欠载。
        use audiolink_audio::SampleStats;

        let nominal_us = 10_000u32;
        let mut arrivals = ArrivalPeakWindow::default();
        let mut jitter = SampleStats::new(256);
        let start = Instant::now();
        let mut at = start;
        assert_eq!(arrivals.record(at, nominal_us), None);
        for index in 0..100u64 {
            let step_ms = if index == 50 { 110 } else { 10 };
            at += Duration::from_millis(step_ms);
            let interval_us = arrivals.record(at, nominal_us).expect("后续到达都有间隔");
            jitter.push(interval_us.abs_diff(nominal_us));
        }
        let p95 = jitter.summary().map(|summary| summary.p95);
        let peak = arrivals.take_peak();
        assert_eq!(p95, Some(0), "P95 对单个稀疏突发是盲区");
        assert_eq!(
            peak,
            Some(100_000),
            "峰值记录 110 ms 间隔中的 100 ms 正向偏差"
        );

        let mut depth = AdaptiveJitterDepth::new(10, DEFAULT_MAX_TARGET_MS);
        assert_eq!(
            depth.observe(Some(2_000), 0, nominal_us),
            2,
            "只看 P95 时仍停在起步档"
        );
        assert_eq!(
            depth.observe_with_peak(p95, peak, 0, nominal_us),
            11,
            "峰值信号立即升到可覆盖 100 ms 停顿的目标深度"
        );
        // 恢复后无峰值，按既有滞回逐步降档（11 帧 → 2 帧需 9 档 × 5 窗口）。
        for _ in 0..STABLE_WINDOWS_TO_SHRINK * 9 {
            depth.observe_with_peak(Some(0), None, 0, nominal_us);
        }
        assert_eq!(depth.target_frames, 2);
    }

    #[test]
    fn burst_jitter_gets_bounded_headroom_and_eventually_returns_to_low_latency() {
        let mut depth = AdaptiveJitterDepth::new(20, DEFAULT_MAX_TARGET_MS);
        assert_eq!(depth.observe(Some(70_000), 0, 20_000), 5);
        assert_eq!(depth.observe(Some(u32::MAX), 1, 20_000), 6);
        for _ in 0..25 {
            depth.observe(Some(2_000), 0, 20_000);
        }
        assert_eq!(depth.target_frames, 1);
    }

    #[test]
    fn ten_ms_frames_double_every_protection_pad() {
        // 毫秒保护垫在两种帧长下的换算表：20 ms 档必须与拆分前的帧数常量一致（1/2/6/3/3），
        // 10 ms 档全部翻倍（2/4/12/6/6），墙钟余量不随档位变化。
        assert_eq!(frames_for_ms(MIN_TARGET_MS, 20), 1);
        assert_eq!(frames_for_ms(INITIAL_TARGET_MS, 20), 1);
        assert_eq!(frames_for_ms(DEFAULT_TARGET_MS, 20), 2);
        assert_eq!(frames_for_ms(DEFAULT_MAX_TARGET_MS, 20), 6);
        assert_eq!(frames_for_ms(FULL_REORDER_MS, 20), 3);
        assert_eq!(frames_for_ms(REORDER_CAPACITY_MS, 20), 3);

        assert_eq!(frames_for_ms(MIN_TARGET_MS, 10), 2);
        assert_eq!(frames_for_ms(INITIAL_TARGET_MS, 10), 2);
        assert_eq!(frames_for_ms(DEFAULT_TARGET_MS, 10), 4);
        assert_eq!(frames_for_ms(DEFAULT_MAX_TARGET_MS, 10), 12);
        assert_eq!(frames_for_ms(FULL_REORDER_MS, 10), 6);
        assert_eq!(frames_for_ms(REORDER_CAPACITY_MS, 10), 6);
    }

    #[test]
    fn ten_ms_controller_uses_doubled_depths() {
        let mut depth = AdaptiveJitterDepth::new(10, DEFAULT_MAX_TARGET_MS);
        assert_eq!(depth.target_frames, 2, "起步档 20 ms 在 10 ms 帧下 = 2 帧");
        assert_eq!(
            depth.observe(Some(10_000), 0, 10_000),
            4,
            "中等抖动档 40 ms 在 10 ms 帧下 = 4 帧"
        );

        let mut high = AdaptiveJitterDepth::new(10, DEFAULT_MAX_TARGET_MS);
        high.raise_to(11);
        assert_eq!(
            high.observe(Some(u32::MAX), 1, 10_000),
            12,
            "上限 120 ms 在 10 ms 帧下 = 12 帧"
        );
    }

    #[test]
    fn ten_ms_reorder_buffer_repairs_reordering_at_sixty_ms_target() {
        let now = Instant::now();
        let mut buffer = PacketReorderBuffer::new(Duration::from_millis(10), DEFAULT_MAX_TARGET_MS);
        buffer.set_target_frames(6);
        assert_eq!(seqs(&push(&mut buffer, 0, now)), [0]);
        assert!(
            push(&mut buffer, 2, now + Duration::from_millis(10))
                .ready
                .is_empty()
        );
        let repaired = push(&mut buffer, 1, now + Duration::from_millis(15));
        assert_eq!(seqs(&repaired), [1, 2]);
        assert_eq!(repaired.late_drops, 0);
    }

    #[test]
    fn ten_ms_reorder_capacity_holds_six_future_packets() {
        let now = Instant::now();
        let mut buffer = PacketReorderBuffer::new(Duration::from_millis(10), DEFAULT_MAX_TARGET_MS);
        buffer.set_target_frames(6);
        push(&mut buffer, 0, now);
        // 60 ms 容量 = 6 帧：6 个未来包都留住，第 7 个越界才强迫放行最旧包。
        for seq in 2..=7 {
            assert!(
                push(&mut buffer, seq, now).ready.is_empty(),
                "序号 {seq} 应在 60 ms 容量内等待"
            );
        }
        let overflow = push(&mut buffer, 9, now);
        assert_eq!(seqs(&overflow), [2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn frame_length_switch_rescales_depth_by_wall_clock() {
        // 混档换档（OPEN_STREAM 协商）：当前深度的**毫秒**水位不变，帧数跟着帧长重换算。
        assert_eq!(
            rescale_depth_frames(1, 20, 10, DEFAULT_MAX_TARGET_MS),
            2,
            "20 ms → 2×10 ms"
        );
        assert_eq!(
            rescale_depth_frames(2, 10, 20, DEFAULT_MAX_TARGET_MS),
            1,
            "2×10 ms → 20 ms"
        );
        assert_eq!(
            rescale_depth_frames(6, 20, 10, DEFAULT_MAX_TARGET_MS),
            12,
            "120 ms → 12×10 ms"
        );
        assert_eq!(
            rescale_depth_frames(12, 10, 20, DEFAULT_MAX_TARGET_MS),
            6,
            "12×10 ms → 120 ms"
        );
        // 重换算结果始终夹在新帧长的边界内。
        assert_eq!(
            rescale_depth_frames(usize::MAX, 20, 10, DEFAULT_MAX_TARGET_MS),
            12
        );
        assert_eq!(rescale_depth_frames(0, 20, 10, DEFAULT_MAX_TARGET_MS), 2);
    }

    #[test]
    fn controller_switch_to_ten_ms_rescales_target_and_bounds() {
        // 20 → 10：起步 1 帧（20 ms）重换算为 2 帧，随后 min/中等/上限边界全部按 10 ms 帧计。
        let mut depth = AdaptiveJitterDepth::new(20, DEFAULT_MAX_TARGET_MS);
        depth.set_frame_ms(10);
        assert_eq!(depth.target_frames, 2, "20 ms 水位在 10 ms 帧下 = 2 帧");
        assert_eq!(depth.observe(Some(10_000), 0, 10_000), 4);
        let mut high = AdaptiveJitterDepth::new(20, DEFAULT_MAX_TARGET_MS);
        high.raise_to(6);
        high.set_frame_ms(10);
        assert_eq!(high.target_frames, 12, "120 ms 水位在 10 ms 帧下 = 12 帧");
        assert_eq!(
            high.observe(Some(u32::MAX), 1, 10_000),
            12,
            "上限夹到 12 帧"
        );
    }

    #[test]
    fn controller_switch_to_twenty_ms_rescales_target_and_bounds() {
        // 10 → 20：4 帧（40 ms）重换算为 2 帧，升档上限回到 6 帧。
        let mut depth = AdaptiveJitterDepth::new(10, DEFAULT_MAX_TARGET_MS);
        depth.raise_to(4);
        depth.set_frame_ms(20);
        assert_eq!(depth.target_frames, 2, "40 ms 水位在 20 ms 帧下 = 2 帧");
        assert_eq!(depth.observe(Some(u32::MAX), 1, 20_000), 6, "上限夹到 6 帧");
        // 同帧长重设是幂等空操作。
        depth.set_frame_ms(20);
        assert_eq!(depth.target_frames, 6);
    }

    #[test]
    fn playout_rebuffer_holds_only_the_bounded_depth_deficit() {
        // 20 ms 档总 Hold 预算封顶 1 帧（20 ms）：即使目标一次升 2 档，也只冻结一拍。
        let now = Instant::now();
        let mut from_forty = PlayoutDepthState::new(2, 20, DEFAULT_MAX_TARGET_MS);
        assert_eq!(from_forty.action(3, 0, now), PlayoutDepthAction::Hold);
        assert_eq!(from_forty.action(3, 0, now), PlayoutDepthAction::Play);
        assert_eq!(from_forty.active_frames(), 3);

        let mut from_twenty = PlayoutDepthState::new(1, 20, DEFAULT_MAX_TARGET_MS);
        assert_eq!(from_twenty.action(3, 1, now), PlayoutDepthAction::Hold);
        assert_eq!(from_twenty.action(3, 2, now), PlayoutDepthAction::Play);
        assert_eq!(from_twenty.active_frames(), 3);
    }

    #[test]
    fn playout_rebuffer_finishes_early_when_target_depth_arrives() {
        let now = Instant::now();
        let mut state = PlayoutDepthState::new(2, 20, DEFAULT_MAX_TARGET_MS);
        assert_eq!(state.action(3, 1, now), PlayoutDepthAction::Hold);
        assert_eq!(state.action(3, 3, now), PlayoutDepthAction::Play);
        assert_eq!(state.active_frames(), 3);
    }

    #[test]
    fn max_depth_underrun_can_refill_without_another_depth_raise() {
        let now = Instant::now();
        let mut state = PlayoutDepthState::new(3, 20, DEFAULT_MAX_TARGET_MS);
        state.refill_after_underrun(1);

        // 补水只允许 20 ms 档 1 帧 Hold，随后恢复 Play，不因目标已是上限而再升档。
        assert_eq!(state.action(3, 1, now), PlayoutDepthAction::Hold);
        assert_eq!(state.action(3, 2, now), PlayoutDepthAction::Play);
        assert_eq!(state.action(3, 3, now), PlayoutDepthAction::Play);
        assert_eq!(state.active_frames(), 3);
    }

    #[test]
    fn jitter_mapping_is_monotonic_for_ten_and_twenty_ms_frames() {
        // 10 ms 档边界：frame/4=2.5 ms、frame=10 ms、frame+1=10.001 ms、2×frame=20 ms。
        // 修复前 10 ms → 4 帧（40 ms），11 ms → 3 帧（30 ms），倒挂。
        let ten = [
            (0u32, 2usize),
            (2_500, 2),
            (2_501, 4),
            (10_000, 4),
            (10_001, 4),
            (20_000, 4),
            (30_000, 4),
            (30_001, 5),
            (100_000, 11),
            (110_000, 12),
            (120_000, 12),
            (u32::MAX, 12),
        ];
        let mut previous = 0usize;
        for (jitter, expected) in ten {
            let mapped = map_jitter_frames(jitter, 10_000, 10, DEFAULT_MAX_TARGET_MS);
            assert_eq!(mapped, expected, "10 ms 档 jitter={jitter} µs");
            assert!(mapped >= previous, "10 ms 映射必须单调不降");
            previous = mapped;
        }

        // 20 ms 档既有映射保持不变：1→2→3→4→5→6，单调不降。
        let twenty = [
            (0u32, 1usize),
            (5_000, 1),
            (5_001, 2),
            (20_000, 2),
            (20_001, 3),
            (40_000, 3),
            (40_001, 4),
            (60_000, 4),
            (80_000, 5),
            (100_000, 6),
            (120_000, 6),
            (u32::MAX, 6),
        ];
        let mut previous = 0usize;
        for (jitter, expected) in twenty {
            let mapped = map_jitter_frames(jitter, 20_000, 20, DEFAULT_MAX_TARGET_MS);
            assert_eq!(mapped, expected, "20 ms 档 jitter={jitter} µs");
            assert!(mapped >= previous, "20 ms 映射必须单调不降");
            previous = mapped;
        }
    }

    #[test]
    fn observe_with_peak_is_monotonic_across_jitter_range() {
        for (frame_ms, frame_us) in [(10u32, 10_000u32), (20, 20_000)] {
            for jitter in [
                0u32,
                frame_us / 4,
                frame_us / 4 + 1,
                frame_us,
                frame_us + 1,
                2 * frame_us,
                3 * frame_us + 1,
                5 * frame_us,
                10 * frame_us,
                120_000,
                u32::MAX,
            ] {
                let mut depth = AdaptiveJitterDepth::new(frame_ms, DEFAULT_MAX_TARGET_MS);
                let target = depth.observe_with_peak(Some(jitter), Some(jitter), 0, frame_us);
                let pure = map_jitter_frames(jitter, frame_us, frame_ms, DEFAULT_MAX_TARGET_MS);
                assert_eq!(target, pure, "{frame_ms} ms 档 jitter={jitter}");
            }
            let mut previous = 0usize;
            for jitter in (0..=120_000u32).step_by(1_000) {
                let mut depth = AdaptiveJitterDepth::new(frame_ms, DEFAULT_MAX_TARGET_MS);
                let target = depth.observe_with_peak(Some(jitter), Some(jitter), 0, frame_us);
                assert!(
                    target >= previous,
                    "{frame_ms} ms observe_with_peak 单调不降：jitter={jitter} target={target} prev={previous}"
                );
                previous = target;
            }
        }
    }

    #[test]
    fn relative_lateness_raises_immediately_and_recovers_slowly() {
        let mut depth = AdaptiveJitterDepth::new(10, DEFAULT_MAX_TARGET_MS);
        assert_eq!(depth.observe_relative_lateness(80_000, 10_000), 9);
        assert_eq!(
            depth.target_frames, 9,
            "80 ms 相对迟到立即抬到 9 帧（90 ms）"
        );
        // 稳定后仍按 5 窗口一次一帧慢降，避免来回振荡。
        for _ in 0..STABLE_WINDOWS_TO_SHRINK - 1 {
            assert_eq!(depth.observe(Some(0), 0, 10_000), 9);
        }
        assert_eq!(depth.observe(Some(0), 0, 10_000), 8);
        // 迟到量较小（≤ frame/4）不会把已经抬高的目标压低。
        assert_eq!(depth.observe_relative_lateness(1_000, 10_000), 8);
        // 新的长停顿立刻再抬升并重置稳定窗口。
        assert_eq!(depth.observe_relative_lateness(100_000, 10_000), 11);
    }

    #[test]
    fn measured_gap_rise_covers_deficit_and_caps_at_max() {
        assert_eq!(
            rise_target_for_measured_gap(6, 4, 10, DEFAULT_MAX_TARGET_MS),
            10
        );
        assert_eq!(
            rise_target_for_measured_gap(6, 100, 10, DEFAULT_MAX_TARGET_MS),
            12
        );
        assert_eq!(
            rise_target_for_measured_gap(1, 3, 20, DEFAULT_MAX_TARGET_MS),
            4
        );
        assert_eq!(
            rise_target_for_measured_gap(6, 5, 20, DEFAULT_MAX_TARGET_MS),
            6
        );
        // 门槛不低于最小档。
        assert_eq!(
            rise_target_for_measured_gap(0, 0, 20, DEFAULT_MAX_TARGET_MS),
            1
        );
        assert_eq!(
            rise_target_for_measured_gap(0, 0, 10, DEFAULT_MAX_TARGET_MS),
            2
        );
    }

    /// 直接复现 Codex 指出的 10 ms 场景：空队 → Missing 升档 6→7 → 80 ms 后回包。
    /// 修复前：空队期间 Hold 7 帧、回包后 refill 再 Hold 6 帧，共 13 帧 ≈130 ms 掩盖。
    /// 修复后：同一缺口的总 Hold 预算封顶 2 帧（20 ms），回包后不再开第二轮。
    #[test]
    fn ten_ms_gap_raise_and_refill_never_exceeds_hold_budget() {
        let start = Instant::now();
        let mut state = PlayoutDepthState::new(6, 10, DEFAULT_MAX_TARGET_MS);

        // 空队阶段：共享目标因 Missing 从 6 升到 7，队列里还没有任何帧。
        let mut holds_empty = 0usize;
        for beat in 0..12u64 {
            match state.action(7, 0, start + Duration::from_millis(beat * 10)) {
                PlayoutDepthAction::Hold => holds_empty += 1,
                PlayoutDepthAction::Play => {}
                other => panic!("空队升档不应出现 {other:?}"),
            }
        }
        // 80 ms 后回包：refill_after_underrun 发现水位只有 1 帧，随后连续 10 拍仍只有 1 帧。
        state.refill_after_underrun(1);
        let mut holds_after_return = 0usize;
        for beat in 0..10u64 {
            match state.action(7, 1, start + Duration::from_millis(200 + beat * 10)) {
                PlayoutDepthAction::Hold => holds_after_return += 1,
                PlayoutDepthAction::Play => {}
                other => panic!("回包恢复阶段不应出现 {other:?}"),
            }
        }
        assert!(
            holds_empty + holds_after_return <= 2,
            "10 ms 档单缺口总 Hold 必须 ≤2 帧（20 ms）：空队 {} + 回包 {}",
            holds_empty,
            holds_after_return
        );
        assert_eq!(
            holds_after_return, 0,
            "空队阶段已花完 Hold 预算，回包后不得再触发第二轮 Hold"
        );
        assert_eq!(state.active_frames(), 7);
    }

    #[test]
    fn refill_and_target_changes_cannot_refill_the_same_hold_budget() {
        let start = Instant::now();
        let mut state = PlayoutDepthState::new(6, 10, DEFAULT_MAX_TARGET_MS);

        // 第一拍 Hold 消耗 1/2 预算，此时回包并有 1 帧水位。
        assert_eq!(
            state.action(7, 0, start),
            PlayoutDepthAction::Hold,
            "第一次 Hold 允许"
        );
        state.refill_after_underrun(1);
        // 1 Hz 控制器又抬了一档（7→8），同一恢复期内不得重置预算。
        assert_eq!(
            state.action(8, 1, start + Duration::from_millis(10)),
            PlayoutDepthAction::Hold,
            "剩余 1 帧预算仍可用于同一恢复期"
        );
        // 预算已耗尽：refill 与再次升档都不能再 Hold，也不能再触发长掩盖。
        state.refill_after_underrun(1);
        for (beat, requested) in [(2u64, 8usize), (3, 9), (4, 8)] {
            assert_eq!(
                state.action(requested, 1, start + Duration::from_millis(beat * 10)),
                PlayoutDepthAction::Play,
                "同一恢复期预算耗尽后只能 Play"
            );
        }
    }

    #[test]
    fn full_recovery_or_downshift_resets_the_hold_episode() {
        let start = Instant::now();
        let mut state = PlayoutDepthState::new(2, 20, DEFAULT_MAX_TARGET_MS);

        // 第一次升档：20 ms 档 1 帧预算。
        assert_eq!(state.action(3, 0, start), PlayoutDepthAction::Hold);
        assert_eq!(
            state.action(3, 0, start + Duration::from_millis(20)),
            PlayoutDepthAction::Play
        );
        // 水位回到目标后才结束恢复期。
        assert_eq!(
            state.action(3, 3, start + Duration::from_millis(40)),
            PlayoutDepthAction::Play
        );
        // 新的独立缺口/升档重新获得 1 帧预算。
        assert_eq!(
            state.action(4, 3, start + Duration::from_millis(60)),
            PlayoutDepthAction::Hold
        );
        // 降档只走 DropOldest 并重置预算。
        assert_eq!(
            state.action(2, 5, start + Duration::from_millis(80)),
            PlayoutDepthAction::DropOldest(1)
        );
    }

    #[test]
    fn playout_downshift_drops_only_real_excess_depth() {
        let now = Instant::now();
        let mut state = PlayoutDepthState::new(3, 20, DEFAULT_MAX_TARGET_MS);
        assert_eq!(state.action(2, 3, now), PlayoutDepthAction::DropOldest(1));
        assert_eq!(state.active_frames(), 2);

        let mut already_shallow = PlayoutDepthState::new(3, 20, DEFAULT_MAX_TARGET_MS);
        assert_eq!(already_shallow.action(2, 2, now), PlayoutDepthAction::Play);
        assert_eq!(already_shallow.active_frames(), 2);
    }

    #[test]
    fn steady_state_settles_sustained_excess_one_frame_per_window() {
        let start = Instant::now();
        let mut state = PlayoutDepthState::new(2, 20, DEFAULT_MAX_TARGET_MS);
        // 持续盈余（目标 2 帧、水位 5 帧）：窗口内不结算，到点结算一帧，然后重新计时。
        assert_eq!(state.action(2, 5, start), PlayoutDepthAction::Play);
        assert_eq!(
            state.action(
                2,
                5,
                start + SETTLE_EXCESS_WINDOW - Duration::from_millis(1)
            ),
            PlayoutDepthAction::Play
        );
        assert_eq!(
            state.action(2, 5, start + SETTLE_EXCESS_WINDOW),
            PlayoutDepthAction::DropOldest(1)
        );
        // 结算后窗口重置：水位仍超标也不连丢。
        let after = start + SETTLE_EXCESS_WINDOW + Duration::from_millis(20);
        assert_eq!(state.action(2, 4, after), PlayoutDepthAction::Play);
        assert_eq!(
            state.action(2, 4, after + SETTLE_EXCESS_WINDOW),
            PlayoutDepthAction::DropOldest(1)
        );
    }

    #[test]
    fn transient_excess_restarts_the_settlement_window() {
        let start = Instant::now();
        let mut state = PlayoutDepthState::new(2, 20, DEFAULT_MAX_TARGET_MS);
        assert_eq!(state.action(2, 5, start), PlayoutDepthAction::Play);
        // 突发回落 → 计时清零；再次超标要重新计满一个窗口才结算。
        assert_eq!(
            state.action(2, 2, start + Duration::from_millis(300)),
            PlayoutDepthAction::Play
        );
        let again = start + Duration::from_millis(400);
        assert_eq!(state.action(2, 5, again), PlayoutDepthAction::Play);
        assert_eq!(
            state.action(2, 5, again + SETTLE_EXCESS_WINDOW),
            PlayoutDepthAction::DropOldest(1)
        );
    }

    #[test]
    fn one_frame_swing_above_target_never_settles() {
        // 目标之上的一整帧摆幅是正常抖动：永不结算（与被移除的「每拍丢帧」护栏相区别）。
        let start = Instant::now();
        let mut state = PlayoutDepthState::new(2, 20, DEFAULT_MAX_TARGET_MS);
        for beat in 0..100u64 {
            assert_eq!(
                state.action(2, 3, start + Duration::from_millis(beat * 20)),
                PlayoutDepthAction::Play
            );
        }
    }

    #[test]
    fn gear_change_resets_the_settlement_window() {
        let start = Instant::now();
        let mut state = PlayoutDepthState::new(3, 20, DEFAULT_MAX_TARGET_MS);
        assert_eq!(state.action(3, 6, start), PlayoutDepthAction::Play);
        // 降档按自身口径丢一帧，同时结算计时清零。
        assert_eq!(
            state.action(2, 6, start + Duration::from_millis(300)),
            PlayoutDepthAction::DropOldest(1)
        );
        // 新档位下的超标重新计窗口：不到点不结算。
        let raised = start + Duration::from_millis(600);
        assert_eq!(state.action(2, 5, raised), PlayoutDepthAction::Play);
        assert_eq!(
            state.action(2, 5, raised + SETTLE_EXCESS_WINDOW),
            PlayoutDepthAction::DropOldest(1)
        );
    }

    #[test]
    fn controller_publish_does_not_overwrite_concurrent_underrun_raise() {
        let shared = AtomicUsize::new(3);
        assert_eq!(publish_target(&shared, 2, 1, 20, DEFAULT_MAX_TARGET_MS), 3);
        assert_eq!(shared.load(Ordering::Relaxed), 3);
    }
    #[test]
    fn retransmit_grace_holds_a_gap_until_the_deadline() {
        let mut buffer = PacketReorderBuffer::new(Duration::from_millis(20), DEFAULT_MAX_TARGET_MS);
        // 与运行时同一口径：余量足够时由往返预算推导 grace（这里 = 35 ms）。
        let grace = crate::runtime::nack::retransmit_wait_budget(15_000, 120_000);
        assert_eq!(grace, Duration::from_millis(35));
        buffer.set_retransmit_grace(grace);
        let start = Instant::now();
        let batch = push(&mut buffer, 0, start);
        assert_eq!(seqs(&batch), vec![0]);

        // 序号 1 丢了、2 到了：开了等重传窗口就不能把 2 提前交付（那会让 1 永远补不上）
        let batch = push(&mut buffer, 2, start + Duration::from_millis(20));
        assert!(batch.ready.is_empty(), "有洞时必须等重传窗口，不许提前交付");
        assert!(buffer.next_deadline().is_some(), "有洞就必须有等待死线");

        // 重传在窗口内回来 → 连续交付 1、2
        let batch = push(&mut buffer, 1, start + Duration::from_millis(40));
        assert_eq!(seqs(&batch), vec![1, 2]);
        assert!(buffer.next_deadline().is_none(), "洞补上后不再等待");
    }

    #[test]
    fn retransmit_grace_expires_and_original_behaviour_resumes() {
        let mut buffer = PacketReorderBuffer::new(Duration::from_millis(20), DEFAULT_MAX_TARGET_MS);
        let grace = crate::runtime::nack::retransmit_wait_budget(15_000, 120_000);
        buffer.set_retransmit_grace(grace);
        let start = Instant::now();
        push(&mut buffer, 0, start);
        push(&mut buffer, 2, start + Duration::from_millis(20));

        let deadline = buffer.next_deadline().expect("有洞就有死线");
        let batch = buffer.flush_expired(deadline + Duration::from_millis(1));
        assert_eq!(
            seqs(&batch),
            vec![2],
            "窗口到点后按原策略跳过洞，绝不无限等"
        );
    }

    #[test]
    fn retransmit_grace_does_not_delay_a_contiguous_stream() {
        let mut buffer = PacketReorderBuffer::new(Duration::from_millis(20), DEFAULT_MAX_TARGET_MS);
        let grace = crate::runtime::nack::retransmit_wait_budget(15_000, 120_000);
        buffer.set_retransmit_grace(grace);
        let start = Instant::now();
        let batch = push(&mut buffer, 0, start);
        assert_eq!(seqs(&batch), vec![0]);
        let batch = push(&mut buffer, 1, start + Duration::from_millis(20));
        assert_eq!(seqs(&batch), vec![1]);
        assert!(
            buffer.next_deadline().is_none(),
            "无丢包的正常链路一个字节的额外延迟都不该有"
        );
    }

    #[test]
    fn closing_retransmit_grace_keeps_only_the_short_redundancy_window() {
        let mut buffer = PacketReorderBuffer::new(Duration::from_millis(20), DEFAULT_MAX_TARGET_MS);
        let grace = crate::runtime::nack::retransmit_wait_budget(15_000, 120_000);
        buffer.set_retransmit_grace(grace);
        let start = Instant::now();
        push(&mut buffer, 0, start);
        buffer.set_retransmit_grace(Duration::ZERO);
        let batch = push(&mut buffer, 2, start + Duration::from_millis(20));
        assert!(batch.ready.is_empty());
        assert_eq!(
            buffer.next_deadline(),
            Some(start + Duration::from_millis(25))
        );
        assert!(
            buffer
                .flush_expired(start + Duration::from_millis(24))
                .ready
                .is_empty()
        );
        assert_eq!(
            seqs(&buffer.flush_expired(start + Duration::from_millis(25))),
            [2]
        );
        assert_eq!(
            push(&mut buffer, 1, start + Duration::from_millis(26)).late_drops,
            1
        );
    }

    #[test]
    fn runtime_limit_updates_clamp_or_allow_without_rebuilding() {
        // 上调：控制器/重排窗/播放状态可使用新上限。
        let mut depth = AdaptiveJitterDepth::new(10, DEFAULT_MAX_TARGET_MS);
        depth.set_max_target_ms(STABLE_MAX_TARGET_MS);
        depth.raise_to(25);
        assert_eq!(depth.target_frames, 25);
        // 下调：目标立即夹回新上限；播放状态在下一拍按既有 DropOldest 语义收缩。
        depth.set_max_target_ms(DEFAULT_MAX_TARGET_MS);
        assert_eq!(depth.target_frames, 12);

        let mut reorder =
            PacketReorderBuffer::new(Duration::from_millis(10), DEFAULT_MAX_TARGET_MS);
        reorder.set_max_target_ms(STABLE_MAX_TARGET_MS);
        reorder.set_target_frames(25);
        assert_eq!(reorder.target_frames, 25);
        reorder.set_max_target_ms(DEFAULT_MAX_TARGET_MS);
        assert_eq!(reorder.target_frames, 12);

        let now = Instant::now();
        let mut playout = PlayoutDepthState::new(25, 10, STABLE_MAX_TARGET_MS);
        playout.set_max_target_ms(DEFAULT_MAX_TARGET_MS);
        assert_eq!(
            playout.action(12, 30, now),
            PlayoutDepthAction::DropOldest(13),
            "下调上限后只丢掉超过新上限的积压帧"
        );
        assert_eq!(playout.active_frames(), 12);
    }
}

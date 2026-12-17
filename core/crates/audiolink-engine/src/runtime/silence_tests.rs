//! 采集枢纽静音补帧的单元测试（docs/88）。
//!
//! 这些测试直接驱动 `hub_main`（不经过 QUIC / 引擎状态机），用可控采集源验证：
//! 空闲时按 10/20 ms 节拍补零、序号与样本序号连续、真实↔静音切换不夹带多余零帧、
//! 停止标志能被及时看到、进程内 meter 的补帧/真实帧计数正确。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use audiolink_audio::{CaptureSource, CaptureStats, CapturedPacket, DeviceFormat, SampleFormat};

use super::*;

fn unified_format() -> DeviceFormat {
    DeviceFormat::new(48_000, 2, SampleFormat::F32)
}

struct HubRun {
    frames: Vec<HubFrame>,
    meter: Arc<crate::supply::CaptureMeter>,
    stop_elapsed: Duration,
}

struct SpawnedHub {
    handle: std::thread::JoinHandle<()>,
    rx: broadcast::Receiver<HubFrame>,
    stop: Arc<AtomicBool>,
    meter: Arc<crate::supply::CaptureMeter>,
    ready: std::sync::mpsc::Receiver<Result<(), AudioLinkError>>,
}

fn spawn_hub(
    frame_ms: u32,
    factory: impl Fn() -> Result<Box<dyn CaptureSource>, AudioError> + Send + Sync + 'static,
) -> SpawnedHub {
    let stop = new_stop_flag();
    let thread_stop = Arc::clone(&stop);
    let (frames, rx) = broadcast::channel::<HubFrame>(256);
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let meter = Arc::new(crate::supply::CaptureMeter::default());
    let thread_meter = Arc::clone(&meter);
    let handle = std::thread::Builder::new()
        .name("test-capture-hub".to_string())
        .spawn(move || {
            hub_main(
                &factory,
                None,
                frame_ms,
                thread_stop,
                frames,
                ready_tx,
                Arc::new(AtomicI64::new(i64::MIN)),
                Arc::new(AtomicU64::new(u64::MAX)),
                thread_meter,
            );
        })
        .expect("spawn test hub");
    SpawnedHub {
        handle,
        rx,
        stop,
        meter,
        ready: ready_rx,
    }
}

#[derive(Clone, Copy)]
enum IdleMode {
    /// 遵守超时：阻塞到 timeout 才返回 `Ok(None)`（模拟 WASAPI / 合规采集源）。
    Blocking,
    /// 立即返回 `Ok(None)`（模拟不等待超时、只报空闲的源）。
    Immediate,
}

struct IdleCapture {
    stats: CaptureStats,
    mode: IdleMode,
}

impl CaptureSource for IdleCapture {
    fn device_format(&self) -> DeviceFormat {
        unified_format()
    }

    fn requested_buffer_ms(&self) -> u32 {
        20
    }

    fn effective_buffer_ms(&self) -> u32 {
        20
    }

    fn read(
        &mut self,
        dst: &mut Vec<f32>,
        timeout: Duration,
    ) -> Result<Option<CapturedPacket>, AudioError> {
        dst.clear();
        if matches!(self.mode, IdleMode::Blocking) {
            std::thread::sleep(timeout);
        }
        self.stats.read_timeouts += 1;
        self.stats.empty_wakeups += 1;
        Ok(None)
    }

    fn stats(&self) -> CaptureStats {
        self.stats
    }

    fn stop(&mut self) {}

    fn backend_name(&self) -> &'static str {
        "idle-test"
    }
}

fn run_idle_hub(frame_ms: u32, mode: IdleMode) -> HubRun {
    let mut hub = spawn_hub(frame_ms, move || {
        Ok(Box::new(IdleCapture {
            stats: CaptureStats::default(),
            mode,
        }) as Box<dyn CaptureSource>)
    });
    hub.ready
        .recv_timeout(Duration::from_secs(2))
        .expect("hub ready")
        .expect("hub open");
    let collect = Duration::from_millis(320);
    let started = Instant::now();
    let mut frames = Vec::new();
    while started.elapsed() < collect {
        match hub.rx.try_recv() {
            Ok(frame) => frames.push(frame),
            Err(broadcast::error::TryRecvError::Empty) => {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(error) => panic!("broadcast receive failed: {error}"),
        }
    }
    hub.stop.store(true, Ordering::Relaxed);
    let stop_started = Instant::now();
    hub.handle.join().expect("hub thread exits");
    let stop_elapsed = stop_started.elapsed();
    while let Ok(frame) = hub.rx.try_recv() {
        frames.push(frame);
    }
    HubRun {
        frames,
        meter: hub.meter,
        stop_elapsed,
    }
}

fn assert_idle_hub(frame_ms: u32, mode: IdleMode) {
    let run = run_idle_hub(frame_ms, mode);
    let frame_samples = frame_ms * 48;
    let frame_len = (frame_samples * 2) as usize;
    let period = Duration::from_millis(u64::from(frame_ms));
    let min_frames = 320 / frame_ms - 3;
    assert!(
        run.frames.len() as u32 >= min_frames,
        "{frame_ms} ms 空闲 hub 只产出 {} 帧（应至少 {min_frames}）",
        run.frames.len()
    );
    for (index, frame) in run.frames.iter().enumerate() {
        assert_eq!(frame.seq, index as u32, "seq 必须逐帧连续");
        assert_eq!(
            frame.sample_index,
            index as u32 * frame_samples,
            "sample_index 每帧推进 frame_samples"
        );
        assert_eq!(frame.pcm.len(), frame_len, "每帧必须是完整 PCM 帧");
        assert!(
            frame.pcm.iter().all(|sample| *sample == 0.0),
            "空闲补出的帧必须全零"
        );
        if index > 0 {
            let previous = &run.frames[index - 1];
            let gap = frame
                .sealed_at
                .saturating_duration_since(previous.sealed_at);
            assert!(
                gap >= period / 2 && gap <= period * 2,
                "{frame_ms} ms 静音帧封口间隔 {gap:?} 偏离帧周期"
            );
            assert_eq!(
                frame.sample_index.wrapping_sub(previous.sample_index),
                frame_samples
            );
        }
    }
    let total = run.meter.filled_frames.load(Ordering::Relaxed);
    assert_eq!(total, run.frames.len() as u64);
    assert_eq!(run.meter.real_frames.load(Ordering::Relaxed), 0);
    assert!(run.meter.read_timeouts.load(Ordering::Relaxed) > 0);
    assert!(
        run.stop_elapsed < Duration::from_millis(300),
        "停止标志响应过慢：{:?}",
        run.stop_elapsed
    );
}

#[test]
fn 静音补偿_10ms_阻塞源按帧周期产帧() {
    assert_idle_hub(10, IdleMode::Blocking);
}

#[test]
fn 静音补偿_20ms_阻塞源按帧周期产帧() {
    assert_idle_hub(20, IdleMode::Blocking);
}

#[test]
fn 静音补偿_立即返回空源的_10ms_与_20ms_也不忙等() {
    // 采集源立即返回 Ok(None)：hub 必须自己睡到判定点，既不能忙等，也不能漏帧。
    assert_idle_hub(10, IdleMode::Immediate);
    assert_idle_hub(20, IdleMode::Immediate);
}

#[test]
fn 静音节拍器网格与防突发() {
    let t0 = Instant::now();
    let mut pacer = SilencePacer::new(20, t0);
    // 一帧周期 20 ms + 整帧宽限 20 ms。
    assert_eq!(pacer.fill_due(), t0 + Duration::from_millis(40));
    assert_eq!(pacer.read_timeout(t0), Duration::from_millis(40));

    let t1 = pacer.fill_due();
    pacer.on_silence_frame(t1);
    assert_eq!(pacer.fill_due(), t0 + Duration::from_millis(60));
    assert_eq!(pacer.read_timeout(t1), Duration::from_millis(20));
    assert_eq!(pacer.seal_time(t1), t0 + Duration::from_millis(20));

    // 线程被抢占到落后一帧以上：不批量追赶，重置为「现在 + 一帧」。
    let stalled = t1 + Duration::from_millis(100);
    pacer.on_silence_frame(stalled);
    assert_eq!(pacer.fill_due(), stalled + Duration::from_millis(20));

    // 真实数据只有半帧：离下一帧还缺 10 ms，再加 20 ms 宽限。
    let now = Instant::now();
    pacer.on_real_samples(now, 960, 1920);
    assert_eq!(pacer.fill_due(), now + Duration::from_millis(30));
    // 真实数据填满整帧：下一帧还缺 20 ms，再加 20 ms 宽限。
    pacer.on_real_samples(now, 0, 1920);
    assert_eq!(pacer.fill_due(), now + Duration::from_millis(40));

    let mut pacer10 = SilencePacer::new(10, t0);
    assert_eq!(pacer10.fill_due(), t0 + Duration::from_millis(20));
    let due10 = pacer10.fill_due();
    pacer10.on_silence_frame(due10);
    assert_eq!(pacer10.read_timeout(due10), Duration::from_millis(10));
    assert_eq!(pacer10.seal_time(due10), t0 + Duration::from_millis(10));
}

/// 交替源：先 6 个按帧周期到达的真实帧 → 空闲若干帧周期 → 再 6 个真实帧。
struct ScriptedCapture {
    frame_ms: u32,
    frame_len: usize,
    frame_samples: usize,
    stats: CaptureStats,
    real_run: u32,
    idle_for: Duration,
    remaining_real: u32,
    idle: bool,
    idle_until: Option<Instant>,
    next_due: Option<Instant>,
    finished: bool,
}

impl ScriptedCapture {
    fn new(frame_ms: u32, real_run: u32, idle_periods: u32) -> Self {
        let frame_samples = (frame_ms * 48) as usize;
        Self {
            frame_ms,
            frame_len: frame_samples * 2,
            frame_samples,
            stats: CaptureStats::default(),
            real_run,
            idle_for: Duration::from_millis(u64::from(frame_ms) * u64::from(idle_periods)),
            remaining_real: real_run,
            idle: false,
            idle_until: None,
            next_due: None,
            finished: false,
        }
    }
}

impl CaptureSource for ScriptedCapture {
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
        if self.finished {
            std::thread::sleep(timeout);
            self.stats.read_timeouts += 1;
            return Ok(None);
        }
        let now = Instant::now();
        if self.idle {
            let until = self.idle_until.unwrap_or(now);
            if now < until {
                std::thread::sleep(timeout);
                self.stats.read_timeouts += 1;
                return Ok(None);
            }
            // 恢复真实采集：立即给一帧，后续按帧周期到达。
            self.idle = false;
            self.remaining_real = self.real_run;
            self.next_due = Some(now);
        }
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
        dst.extend(std::iter::repeat_n(0.25f32, self.frame_len));
        self.stats.packets += 1;
        self.stats.frames += self.frame_samples as u64;
        self.remaining_real = self.remaining_real.saturating_sub(1);
        if self.remaining_real == 0 {
            if self.next_due.is_some() && self.stats.packets >= u64::from(self.real_run * 2) {
                self.finished = true;
            } else {
                self.idle = true;
                self.idle_until = Some(sent_at + self.idle_for);
            }
            self.next_due = None;
        } else {
            self.next_due = Some(sent_at + Duration::from_millis(u64::from(self.frame_ms)));
        }
        Ok(Some(CapturedPacket {
            frames: self.frame_samples,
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
        "scripted-test"
    }
}

fn assert_alternating_hub(frame_ms: u32) {
    let real_run = 6u32;
    let mut hub = spawn_hub(frame_ms, move || {
        Ok(Box::new(ScriptedCapture::new(frame_ms, real_run, 3)) as Box<dyn CaptureSource>)
    });
    hub.ready
        .recv_timeout(Duration::from_secs(2))
        .expect("hub ready")
        .expect("hub open");
    let mut frames = Vec::new();
    let started = Instant::now();
    let mut real_seen = 0u32;
    while started.elapsed() < Duration::from_secs(3) {
        match hub.rx.try_recv() {
            Ok(frame) => {
                let is_real = frame
                    .pcm
                    .iter()
                    .all(|sample| (*sample - 0.25).abs() < f32::EPSILON);
                let is_zero = frame.pcm.iter().all(|sample| *sample == 0.0);
                assert!(is_real || is_zero, "帧内容只能是真实数据或静音补零");
                if is_real {
                    real_seen += 1;
                }
                frames.push((frame, is_real));
                if real_seen == real_run * 2 {
                    hub.stop.store(true, Ordering::Relaxed);
                    break;
                }
            }
            Err(broadcast::error::TryRecvError::Empty) => {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(error) => panic!("broadcast receive failed: {error}"),
        }
    }
    hub.handle.join().expect("hub thread exits");
    assert!(
        real_seen == real_run * 2,
        "{frame_ms} ms 交替源未收齐两段真实帧（{real_seen}）"
    );

    let frame_samples = frame_ms * 48;
    for (index, (frame, _)) in frames.iter().enumerate() {
        assert_eq!(frame.seq, index as u32);
        assert_eq!(frame.sample_index, index as u32 * frame_samples);
    }
    let first_real = real_run as usize;
    let zero_count = frames
        .iter()
        .skip(first_real)
        .take_while(|(_, is_real)| !*is_real)
        .count();
    assert!(
        zero_count >= 2,
        "{frame_ms} ms 静音段补出的零帧过少：{zero_count}"
    );
    assert_eq!(
        frames.len(),
        first_real * 2 + zero_count,
        "真实段之间只能出现补零帧，不得多补/漏补"
    );
    assert!(
        frames[..first_real].iter().all(|(_, is_real)| *is_real),
        "第一段真实帧内不得插入零帧"
    );
    assert!(
        frames[first_real + zero_count..]
            .iter()
            .all(|(_, is_real)| *is_real),
        "恢复后的真实帧内不得插入零帧"
    );
    assert_eq!(
        hub.meter.real_frames.load(Ordering::Relaxed),
        u64::from(real_run * 2)
    );
    assert_eq!(
        hub.meter.filled_frames.load(Ordering::Relaxed),
        zero_count as u64
    );
}

#[test]
fn 真实与静音交替时序号连续且不夹带多余零帧_10ms_与_20ms() {
    assert_alternating_hub(10);
    assert_alternating_hub(20);
}

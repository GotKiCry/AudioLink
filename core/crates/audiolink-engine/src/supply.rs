//! Per-stage packet cadence. All times are local; sequence numbers join the two hosts.
use std::fmt;
use std::sync::Weak;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use crate::now_monotonic_us;

/// One writer per stage, one diagnostics reader. Recording never waits for the reader.
#[derive(Debug, Default)]
pub(crate) struct FrameMeter {
    count: AtomicU32,
    last_seq: AtomicU32,
    last_at: AtomicU64,
    peak: AtomicU64,
}

impl FrameMeter {
    pub(crate) fn record(&self, seq: u32, at_us: u64) {
        // Reserve zero for a stage that has never seen a frame.
        let at = at_us.saturating_add(1);
        let previous = self.last_at.swap(at, Relaxed);
        if previous != 0 {
            let gap = u32::try_from(at.saturating_sub(previous)).unwrap_or(u32::MAX);
            self.peak
                .fetch_max((u64::from(gap) << 32) | u64::from(seq), Relaxed);
        }
        self.last_seq.store(seq, Relaxed);
        self.count.fetch_add(1, Relaxed);
    }

    pub(crate) fn sample(&self, at_us: u64) -> Cadence {
        let peak = self.peak.swap(0, Relaxed);
        let last = self.last_at.load(Relaxed);
        Cadence {
            frames: self.count.swap(0, Relaxed),
            last_seq: self.last_seq.load(Relaxed),
            age_us: (last != 0).then(|| at_us.saturating_sub(last - 1)),
            max_gap_us: (peak >> 32) as u32,
            gap_seq: peak as u32,
        }
    }
}

pub(crate) struct Cadence {
    frames: u32,
    last_seq: u32,
    age_us: Option<u64>,
    max_gap_us: u32,
    gap_seq: u32,
}

impl fmt::Display for Cadence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "frames={}", self.frames)?;
        if let Some(age) = self.age_us {
            write!(
                f,
                " last={} age_us={} max_gap_us={} gap_seq={}",
                self.last_seq, age, self.max_gap_us, self.gap_seq
            )?;
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct CaptureMeter {
    pub(crate) sealed: FrameMeter,
    pub(crate) read_timeouts: AtomicU64,
    pub(crate) empty_wakeups: AtomicU64,
    pub(crate) discontinuities: AtomicU64,
    /// 真实采集数据完成的帧数（进程内诊断口径；不是 wire 字段）。
    pub(crate) real_frames: AtomicU64,
    /// 采集空闲时由枢纽补零 PCM 完成的帧数（进程内诊断口径）。
    pub(crate) filled_frames: AtomicU64,
}

/// One sampler per physical capture hub, even when multiple sessions subscribe.
pub(crate) async fn log_capture(meter: Weak<CaptureMeter>, hub_id: u64) {
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let Some(meter) = meter.upgrade() else { return };
        let sealed = meter.sealed.sample(now_monotonic_us());
        log::info!(target: "audiolink_supply",
            "supply hub={hub_id} sealed=[{sealed}] source_timeouts={} source_empty={} source_discontinuities={} real_frames={} filled_frames={}",
            meter.read_timeouts.load(Relaxed), meter.empty_wakeups.load(Relaxed),
            meter.discontinuities.load(Relaxed),
            meter.real_frames.load(Relaxed), meter.filled_frames.load(Relaxed));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_a_stall_across_windows_and_preserves_its_sequence() {
        let meter = FrameMeter::default();
        meter.record(u32::MAX, 0);
        assert_eq!(meter.sample(10).frames, 1);
        let empty = meter.sample(70_000);
        assert_eq!((empty.frames, empty.age_us), (0, Some(70_000)));
        meter.record(0, 80_000);
        meter.record(1, 90_000);
        let resumed = meter.sample(90_000);
        assert_eq!(
            (resumed.frames, resumed.max_gap_us, resumed.gap_seq),
            (2, 80_000, 0)
        );
        assert_eq!(meter.sample(90_001).max_gap_us, 0);
    }
}

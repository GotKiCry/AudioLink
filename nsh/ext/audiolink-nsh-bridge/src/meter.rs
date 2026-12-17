//! Audio meters and thin instrumented wrappers around the core capture/playout traits.
//!
//! The wrappers live on the same threads as the WASAPI objects (the engine's
//! capture/playout threads) and only use atomics on the steady path, so they
//! keep the real-time discipline of `audiolink-audio`. They are bridge-side
//! instrumentation: no core crate is modified.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use audiolink_audio::{
    AudioError, CaptureSource, CaptureStats, CapturedPacket, DeviceFormat, PlayoutBufferState,
    PlayoutSink, PlayoutStats,
};

use crate::model::MeterSnapshot;

/// Atomic counters shared between an audio thread wrapper and the service snapshot.
#[derive(Debug, Default)]
pub struct AudioMeter {
    frames: AtomicU64,
    packets: AtomicU64,
    peak_bits: AtomicU32,
    silent_packets: AtomicU64,
    discontinuities: AtomicU64,
    read_timeouts: AtomicU64,
    overruns: AtomicU64,
    gaps: AtomicU64,
    write_errors: AtomicU64,
    underruns: AtomicU64,
}

impl AudioMeter {
    /// Clears all counters; called when a new capture/playout stream starts.
    pub fn reset(&self) {
        self.frames.store(0, Ordering::Relaxed);
        self.packets.store(0, Ordering::Relaxed);
        self.peak_bits.store(0, Ordering::Relaxed);
        self.silent_packets.store(0, Ordering::Relaxed);
        self.discontinuities.store(0, Ordering::Relaxed);
        self.read_timeouts.store(0, Ordering::Relaxed);
        self.overruns.store(0, Ordering::Relaxed);
        self.gaps.store(0, Ordering::Relaxed);
        self.write_errors.store(0, Ordering::Relaxed);
        self.underruns.store(0, Ordering::Relaxed);
    }

    /// Records the peak absolute sample value of one buffer.
    fn note_peak(&self, samples: &[f32]) {
        let mut peak = 0.0_f32;
        for &sample in samples {
            let magnitude = sample.abs();
            if magnitude > peak {
                peak = magnitude;
            }
        }
        let bits = peak.to_bits();
        if bits != 0 {
            self.peak_bits.fetch_max(bits, Ordering::Relaxed);
        }
    }

    /// Copies the source's own statistics counters into the atomics.
    fn sync_capture_stats(&self, stats: CaptureStats) {
        self.frames.store(stats.frames, Ordering::Relaxed);
        self.packets.store(stats.packets, Ordering::Relaxed);
        self.silent_packets
            .store(stats.silent_packets, Ordering::Relaxed);
        self.discontinuities
            .store(stats.discontinuities, Ordering::Relaxed);
        self.read_timeouts
            .store(stats.read_timeouts, Ordering::Relaxed);
        self.overruns.store(stats.overruns, Ordering::Relaxed);
        self.gaps.store(stats.gaps, Ordering::Relaxed);
    }

    /// Copies the sink's own statistics counters into the atomics.
    fn sync_playout_stats(&self, stats: PlayoutStats) {
        self.packets.store(stats.writes, Ordering::Relaxed);
        self.frames.store(stats.frames_written, Ordering::Relaxed);
        self.silent_packets
            .store(stats.silent_padding_frames, Ordering::Relaxed);
        self.write_errors
            .store(stats.write_errors, Ordering::Relaxed);
        self.underruns.store(stats.underruns, Ordering::Relaxed);
    }

    /// Takes a snapshot and clears the peak window (so the next refresh measures
    /// the level since this one, not a peak held forever).
    pub fn take_snapshot(&self) -> MeterSnapshot {
        let peak = f32::from_bits(self.peak_bits.swap(0, Ordering::Relaxed));
        MeterSnapshot {
            frames: self.frames.load(Ordering::Relaxed),
            packets: self.packets.load(Ordering::Relaxed),
            peak: f64::from(if peak.is_finite() { peak } else { 0.0 }),
            silent_packets: self.silent_packets.load(Ordering::Relaxed),
            discontinuities: self.discontinuities.load(Ordering::Relaxed),
            read_timeouts: self.read_timeouts.load(Ordering::Relaxed),
            overruns: self.overruns.load(Ordering::Relaxed),
            gaps: self.gaps.load(Ordering::Relaxed),
            write_errors: self.write_errors.load(Ordering::Relaxed),
            underruns: self.underruns.load(Ordering::Relaxed),
        }
    }
}

/// Capture source wrapper that feeds an [`AudioMeter`].
pub struct InstrumentedCapture<S: CaptureSource> {
    inner: S,
    meter: Arc<AudioMeter>,
}

impl<S: CaptureSource> InstrumentedCapture<S> {
    /// Wraps `inner`; resets the shared meter for the new stream.
    pub fn new(inner: S, meter: Arc<AudioMeter>) -> Self {
        meter.reset();
        Self { inner, meter }
    }
}

impl<S: CaptureSource> CaptureSource for InstrumentedCapture<S> {
    fn device_format(&self) -> DeviceFormat {
        self.inner.device_format()
    }

    fn requested_buffer_ms(&self) -> u32 {
        self.inner.requested_buffer_ms()
    }

    fn effective_buffer_ms(&self) -> u32 {
        self.inner.effective_buffer_ms()
    }

    fn read(
        &mut self,
        dst: &mut Vec<f32>,
        timeout: Duration,
    ) -> Result<Option<CapturedPacket>, AudioError> {
        let result = self.inner.read(dst, timeout);
        if result.as_ref().is_ok_and(Option::is_some) {
            self.meter.note_peak(dst);
        }
        self.meter.sync_capture_stats(self.inner.stats());
        result
    }

    fn stats(&self) -> CaptureStats {
        self.inner.stats()
    }

    fn stop(&mut self) {
        self.inner.stop();
        self.meter.sync_capture_stats(self.inner.stats());
    }

    fn backend_name(&self) -> &'static str {
        self.inner.backend_name()
    }
}

/// Playout sink wrapper that feeds an [`AudioMeter`].
///
/// An optional linear attenuation is applied before the real sink; the built-in
/// loopback peer uses it to keep the captured system output from feeding back
/// into itself at full scale.
pub struct InstrumentedPlayout<S: PlayoutSink> {
    inner: S,
    meter: Arc<AudioMeter>,
    attenuation: f32,
    scratch: Vec<f32>,
}

impl<S: PlayoutSink> InstrumentedPlayout<S> {
    /// Wraps `inner`, scaling every written sample by `attenuation`.
    pub fn with_attenuation(inner: S, meter: Arc<AudioMeter>, attenuation: f32) -> Self {
        meter.reset();
        Self {
            inner,
            meter,
            attenuation: attenuation.clamp(0.0, 1.0),
            scratch: Vec::new(),
        }
    }
}

impl<S: PlayoutSink> PlayoutSink for InstrumentedPlayout<S> {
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

    fn buffer_state(&mut self) -> Option<PlayoutBufferState> {
        self.inner.buffer_state()
    }

    fn write(&mut self, samples: &[f32]) -> Result<(), AudioError> {
        self.meter.note_peak(samples);
        let result = if self.attenuation < 1.0 {
            self.scratch.clear();
            self.scratch
                .extend(samples.iter().map(|sample| sample * self.attenuation));
            self.inner.write(&self.scratch)
        } else {
            self.inner.write(samples)
        };
        self.meter.sync_playout_stats(self.inner.stats());
        result
    }

    fn stats(&self) -> PlayoutStats {
        self.inner.stats()
    }

    fn stop(&mut self) {
        self.inner.stop();
        self.meter.sync_playout_stats(self.inner.stats());
    }

    fn backend_name(&self) -> &'static str {
        self.inner.backend_name()
    }
}

#[cfg(test)]
mod tests {
    // Tests assert; panic on failure is normal test behaviour.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn peak_window_is_taken_and_cleared() {
        let meter = AudioMeter::default();
        meter.note_peak(&[0.0, -0.25, 0.5]);
        assert_eq!(meter.take_snapshot().peak, 0.5);
        assert_eq!(meter.take_snapshot().peak, 0.0);
    }

    #[test]
    fn reset_clears_peak_and_frames() {
        let meter = AudioMeter::default();
        meter.note_peak(&[0.75]);
        meter.sync_capture_stats(CaptureStats {
            packets: 3,
            frames: 1440,
            silent_packets: 1,
            discontinuities: 2,
            read_timeouts: 4,
            empty_wakeups: 0,
            overruns: 5,
            gaps: 6,
        });
        let snap = meter.take_snapshot();
        assert_eq!(snap.frames, 1440);
        assert_eq!(snap.silent_packets, 1);
        assert_eq!(snap.overruns, 5);
        meter.reset();
        let empty = meter.take_snapshot();
        assert_eq!(empty.frames, 0);
        assert_eq!(empty.peak, 0.0);
    }

    #[test]
    fn playout_stats_map_into_shared_fields() {
        let meter = AudioMeter::default();
        meter.sync_playout_stats(PlayoutStats {
            writes: 7,
            frames_written: 3360,
            underruns: 2,
            silent_padding_frames: 480,
            write_errors: 1,
        });
        let snap = meter.take_snapshot();
        assert_eq!(snap.packets, 7);
        assert_eq!(snap.frames, 3360);
        assert_eq!(snap.underruns, 2);
        assert_eq!(snap.write_errors, 1);
        assert_eq!(snap.silent_packets, 480);
    }
}

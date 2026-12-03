#![allow(clippy::unwrap_used)] // Test setup and assertions.

use super::*;

#[tokio::test]
async fn stalled_sender_evicts_oldest_and_skips_expired_audio() {
    let codec = CodecConfig::default();
    let telemetry = Mutex::new(TelemetryAggregator::new(1, codec.telemetry()));
    let (tx, mut rx) = broadcast::channel(2);
    let now = Instant::now();
    for (seq, age) in [(0, 4), (1, 3), (2, 0)] {
        assert!(
            tx.send(EncodedFrame {
                seq,
                sample_index: seq * 960,
                payload: Arc::from([1]),
                sealed_at: now - Duration::from_secs(age),
            })
            .is_ok()
        );
    }
    drop(tx);
    let budget = Duration::from_secs(2);
    let fresh = next_fresh_encoded(&mut rx, budget, &telemetry)
        .await
        .unwrap();
    assert_eq!(fresh.seq, 2);
    {
        let stats = telemetry.lock().unwrap();
        assert_eq!(stats.snapshot().late_drops, 2);
        assert_eq!(stats.tx_queue_drops, 2);
    }
    assert!(
        next_fresh_encoded(&mut rx, budget, &telemetry)
            .await
            .is_none()
    );
}

#[test]
fn encoder_recovers_after_bad_input_on_same_timeline() {
    let codec = CodecConfig::default();
    let (hub_tx, hub_rx) = broadcast::channel(4);
    let (frames, mut output) = broadcast::channel(4);
    let (events, mut reported) = broadcast::channel(4);
    let (ready, _ready_rx) = std::sync::mpsc::channel();
    for (seq, samples) in [(0, 0), (1, 1), (2, codec.interleaved_frame())] {
        assert!(
            hub_tx
                .send(HubFrame {
                    seq,
                    sample_index: seq * codec.frame_samples() as u32,
                    pcm: Arc::new(vec![0.1; samples]),
                    sealed_at: Instant::now(),
                })
                .is_ok()
        );
    }
    drop(hub_tx);
    session_encoder_main(
        hub_rx,
        codec,
        events,
        new_stop_flag(),
        Arc::new(AtomicI32::new(codec.bitrate_bps)),
        frames,
        ready,
    );
    let good = output.try_recv().unwrap();
    assert_eq!(good.seq, 2);
    assert_eq!(good.sample_index, 2 * codec.frame_samples() as u32);
    assert!(!good.payload.is_empty());
    assert!(matches!(reported.try_recv(), Ok(EngineEvent::Error { .. })));
    assert!(matches!(
        reported.try_recv(),
        Err(broadcast::error::TryRecvError::Closed)
    ));
}

//! 延迟优先 / 稳定优先：`EngineConfig.jitter_max_ms` 的可配置抖动上限。
//!
//! 覆盖三件事：
//! 1. 默认值是延迟优先 120 ms；
//! 2. 合法范围 60..=500 之外的配置在 `Engine::start` 被拒绝（不静默夹取）；
//! 3. 稳定优先 250 ms 下真实 10 ms 链路可以启动并持续交付，不报错。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;
use std::time::Duration;

use audiolink_audio::{CodecConfig, NullPlayout, PlayoutSink, SyntheticCapture};
use audiolink_engine::{
    DEFAULT_JITTER_MAX_MS, Engine, EngineConfig, MAX_JITTER_MAX_MS, MIN_JITTER_MAX_MS,
    STABLE_JITTER_MAX_MS,
};
use audiolink_types::ErrorCode;
use tokio::sync::mpsc;

#[test]
fn default_jitter_cap_is_latency_priority_120ms() {
    let config = EngineConfig::new("test", "unused");
    assert_eq!(config.jitter_max_ms, 120);
    assert_eq!(DEFAULT_JITTER_MAX_MS, 120);
    assert_eq!(STABLE_JITTER_MAX_MS, 250);
    assert_eq!(MIN_JITTER_MAX_MS, 60);
    assert_eq!(MAX_JITTER_MAX_MS, 500);
    assert_eq!(
        config
            .with_jitter_max_ms(STABLE_JITTER_MAX_MS)
            .jitter_max_ms,
        250
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn out_of_range_jitter_cap_is_rejected() {
    let dir = tempfile::TempDir::new().unwrap();
    for invalid in [MIN_JITTER_MAX_MS - 1, MAX_JITTER_MAX_MS + 1] {
        let mut config =
            EngineConfig::new("invalid", dir.path().join(format!("invalid-{invalid}")));
        config.listen = "127.0.0.1:0".parse().unwrap();
        config.jitter_max_ms = invalid;
        let error = Engine::start(config).await.err().expect("越界必须拒绝");
        assert_eq!(
            error.code(),
            ErrorCode::BadRequest,
            "jitter_max_ms={invalid} 应返回 BadRequest"
        );
        assert!(
            error.context().contains("jitter_max_ms"),
            "错误应点名字段：{error}"
        );
    }
}

/// 稳定优先档的真实 10 ms 回环：配置 250 ms 上限后仍能正常连接、开流并收到音频帧。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stable_priority_250ms_keeps_10ms_stream_delivering() {
    let dir = tempfile::TempDir::new().unwrap();
    let codec = CodecConfig::m1_low_delay_tight();
    let mut send_config = EngineConfig::new("sender", dir.path().join("sender"));
    send_config.listen = "127.0.0.1:0".parse().unwrap();
    send_config = send_config.with_codec(codec);
    send_config.capture = Some(Arc::new(move || {
        Ok(Box::new(SyntheticCapture::new(codec.frame_ms, 440.0)?))
    }));
    let sender = Engine::start(send_config).await.expect("发送引擎");

    let (writes_tx, mut writes_rx) = mpsc::unbounded_channel();
    struct CountingSink {
        inner: NullPlayout,
        writes: mpsc::UnboundedSender<usize>,
    }
    impl PlayoutSink for CountingSink {
        fn device_format(&self) -> audiolink_audio::DeviceFormat {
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
        fn write(&mut self, samples: &[f32]) -> Result<(), audiolink_audio::AudioError> {
            self.inner.write(samples)?;
            let _ = self.writes.send(samples.len());
            Ok(())
        }
        fn stats(&self) -> audiolink_audio::PlayoutStats {
            self.inner.stats()
        }
        fn stop(&mut self) {
            self.inner.stop();
        }
        fn backend_name(&self) -> &'static str {
            "counting-null"
        }
    }
    let mut recv_config = EngineConfig::new("receiver", dir.path().join("receiver"));
    recv_config.listen = "127.0.0.1:0".parse().unwrap();
    recv_config = recv_config
        .with_codec(codec)
        .with_jitter_max_ms(STABLE_JITTER_MAX_MS);
    recv_config.playout = Some(Arc::new(move || {
        Ok(Box::new(CountingSink {
            inner: NullPlayout::new(60),
            writes: writes_tx.clone(),
        }) as Box<dyn PlayoutSink>)
    }));
    let receiver = Engine::start(recv_config).await.expect("接收引擎");
    let accept = receiver.spawn_accept_loop();
    let sender_id = sender.info().id;

    let outcome = tokio::time::timeout(Duration::from_secs(10), async {
        sender
            .connect(receiver.local_addr())
            .await
            .expect("连接应当直接成功");
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            let ready = sender
                .peers()
                .iter()
                .any(|peer| peer.id == receiver.info().id && peer.state.is_streaming());
            if ready {
                break;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "会话未进入 streaming"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        sender.start_send(receiver.info().id).await.expect("开流");
        let mut beats = 0;
        while beats < 15 {
            let len = writes_rx.recv().await.expect("播放回调");
            if len == codec.interleaved_frame() {
                beats += 1;
            }
        }
        let view = receiver.telemetry(sender_id).expect("接收端遥测");
        (view.codec.frame_ms, view.plc_count)
    })
    .await
    .expect("10 s 内必须完成连接、开流并收到音频");

    sender.shutdown().await;
    accept.abort();
    receiver.shutdown().await;

    assert_eq!(outcome.0, 10, "稳定优先只调抖动上限，不改 10 ms 帧长");
    assert_eq!(outcome.1, 0, "回环不应产生 PLC");
}

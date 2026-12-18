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

/// 运行中按 peer 热更新抖动上限：只影响该通道、不重启引擎、不断流。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn per_peer_jitter_cap_hot_updates_without_restarting_engine() {
    use audiolink_engine::{DEFAULT_JITTER_MAX_MS, STABLE_JITTER_MAX_MS};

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
    recv_config = recv_config.with_codec(codec);
    recv_config.playout = Some(Arc::new(move || {
        Ok(Box::new(CountingSink {
            inner: NullPlayout::new(60),
            writes: writes_tx.clone(),
        }) as Box<dyn PlayoutSink>)
    }));
    let receiver = Engine::start(recv_config).await.expect("接收引擎");
    let accept = receiver.spawn_accept_loop();
    let sender_id = sender.info().id;
    let receiver_id = receiver.info().id;

    async fn collect_beats(
        writes_rx: &mut mpsc::UnboundedReceiver<usize>,
        frame_len: usize,
        needed: usize,
    ) {
        let mut beats = 0;
        while beats < needed {
            let len = tokio::time::timeout(Duration::from_secs(5), writes_rx.recv())
                .await
                .expect("播放回调超时")
                .expect("播放回调通道关闭");
            if len == frame_len {
                beats += 1;
            }
        }
    }

    tokio::time::timeout(Duration::from_secs(10), async {
        sender.connect(receiver.local_addr()).await.expect("连接");
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while !sender
            .peers()
            .iter()
            .any(|peer| peer.id == receiver_id && peer.state.is_streaming())
        {
            assert!(
                tokio::time::Instant::now() < deadline,
                "会话未进入 streaming"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        sender.start_send(receiver_id).await.expect("开流");
        collect_beats(&mut writes_rx, codec.interleaved_frame(), 5).await;

        let generation_before = receiver.session_generation(sender_id).expect("会话世代");
        let peer_before = receiver
            .peers()
            .into_iter()
            .find(|peer| peer.id == sender_id)
            .expect("接收端对端快照");
        assert_eq!(peer_before.jitter_max_ms, DEFAULT_JITTER_MAX_MS);
        assert_eq!(peer_before.jitter_policy_rev, 0);

        let updated = receiver
            .set_peer_jitter_max_ms(sender_id, STABLE_JITTER_MAX_MS)
            .await
            .expect("运行中按 peer 上调");
        assert_eq!(updated.jitter_max_ms, STABLE_JITTER_MAX_MS);
        assert_eq!(updated.origin, Some(receiver_id));
        collect_beats(&mut writes_rx, codec.interleaved_frame(), 10).await;

        // 对端（发送端）同步收到同一通道策略。
        let sync_deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        loop {
            if sender.peers().iter().any(|peer| {
                peer.id == receiver_id
                    && peer.jitter_max_ms == STABLE_JITTER_MAX_MS
                    && peer.jitter_policy_rev == 1
                    && peer.jitter_policy_origin == Some(receiver_id)
            }) {
                break;
            }
            assert!(
                tokio::time::Instant::now() < sync_deadline,
                "发送端未收到 SET_JITTER_POLICY 同步"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        let generation_after = receiver.session_generation(sender_id).expect("会话世代");
        assert_eq!(
            generation_after, generation_before,
            "热更新只改通道抖动上限，不重连/不重建会话"
        );
        let view = receiver.telemetry(sender_id).expect("接收端遥测");
        assert_eq!(view.codec.frame_ms, 10);
        assert_eq!(view.plc_count, 0, "动态调整期间不应产生 PLC");

        // 下调回延迟优先同样即时生效，并同步回对端。
        receiver
            .set_peer_jitter_max_ms(sender_id, DEFAULT_JITTER_MAX_MS)
            .await
            .expect("运行中下调");
        collect_beats(&mut writes_rx, codec.interleaved_frame(), 5).await;
        let down_deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        loop {
            if sender.peers().iter().any(|peer| {
                peer.id == receiver_id
                    && peer.jitter_max_ms == DEFAULT_JITTER_MAX_MS
                    && peer.jitter_policy_rev == 2
            }) {
                break;
            }
            assert!(
                tokio::time::Instant::now() < down_deadline,
                "发送端未收到下调同步"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("10 s 内必须完成连接、开流与动态调整");

    sender.shutdown().await;
    accept.abort();
    receiver.shutdown().await;
}

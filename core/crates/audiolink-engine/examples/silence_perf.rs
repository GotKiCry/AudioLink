//! 静音补帧性能测量夹具（docs/88 追加评估）。
//!
//! 用法（每个角色一个进程，父脚本采样进程 CPU / 内存 / 句柄与中继字节数）：
//!
//! ```text
//! silence_perf receiver --listen-port 59310 --frame-ms 20 --bitrate 160000
//! silence_perf relay    --listen-port 59311 --upstream-port 59310
//! silence_perf sender   --port 59311 --frame-ms 20 --bitrate 160000 --capture idle|active
//! ```
//!
//! - `capture idle`：模拟 WASAPI loopback 无渲染活动，`read` 阻塞到 timeout 后返回 `Ok(None)`；
//!   当前实现会补静音帧，基线 d19d1f5 不会（旧空闲）。
//! - `capture active`：`SyntheticCapture` 按帧周期产出 440 Hz 正弦（正常有声流）。
//! - `relay`：普通 UDP 中继并每秒打印转发包数/字节数（只计应用层 UDP 负载，不含 IP/UDP 头）。
//! - `receiver` / `sender`：每秒打印一行统计，由外部 PowerShell 脚本解析。
//!
//! 这是测量工具，不进入生产二进制；允许 unwrap 以保持脚本简短（编译目标为 example）。

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::{self, Write};
use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use audiolink_audio::{
    AudioError, CaptureSource, CaptureStats, CapturedPacket, CodecConfig, DeviceFormat,
    NullPlayout, OpusDecoder, OpusEncoder, PlayoutSink, PlayoutStats, SampleFormat,
    SyntheticCapture,
};
use audiolink_engine::{Engine, EngineConfig, SessionState};
use audiolink_proto::{AudioDatagram, AudioDatagramHeader};
use audiolink_types::{Flags, PROTO_MAJOR, Ptype};

type AnyResult<T> = Result<T, Box<dyn std::error::Error>>;

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|arg| arg == key)
        .and_then(|index| args.get(index + 1))
        .cloned()
}

fn required(args: &[String], key: &str) -> AnyResult<String> {
    arg_value(args, key).ok_or_else(|| format!("缺少参数 {key}").into())
}

fn flush_stdout() {
    let _ = io::stdout().flush();
}

fn unified_format() -> DeviceFormat {
    DeviceFormat::new(48_000, 2, SampleFormat::F32)
}

struct IdleCapture {
    frame_ms: u32,
    stats: CaptureStats,
}

impl CaptureSource for IdleCapture {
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
        "perf-idle"
    }
}

struct CountingSink {
    inner: NullPlayout,
    writes: Arc<AtomicU64>,
}

impl PlayoutSink for CountingSink {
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
        self.writes.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn stats(&self) -> PlayoutStats {
        self.inner.stats()
    }

    fn stop(&mut self) {
        self.inner.stop();
    }

    fn backend_name(&self) -> &'static str {
        "perf-counting-null"
    }
}

fn codec_for(frame_ms: u32, bitrate_bps: i32) -> CodecConfig {
    let mut codec = if frame_ms == 10 {
        CodecConfig::m1_low_delay_tight()
    } else {
        CodecConfig::m1_default()
    };
    codec.frame_ms = frame_ms;
    codec.bitrate_bps = bitrate_bps;
    codec
}

fn temp_identity_dir(role: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("audiolink-perf-{role}-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&path);
    path
}

async fn run_sender(args: &[String]) -> AnyResult<()> {
    let port: u16 = required(args, "--port")?.parse()?;
    let frame_ms: u32 = required(args, "--frame-ms")?.parse()?;
    let bitrate: i32 = required(args, "--bitrate")?.parse()?;
    let capture_mode = required(args, "--capture")?;
    let addr = SocketAddr::from(([127, 0, 0, 1], port));

    let mut config = EngineConfig::new("perf-sender", temp_identity_dir("sender"));
    config.listen = "127.0.0.1:0".parse().unwrap();
    config = config.with_codec(codec_for(frame_ms, bitrate));
    config.capture = Some(Arc::new(move || match capture_mode.as_str() {
        "idle" => Ok(Box::new(IdleCapture {
            frame_ms,
            stats: CaptureStats::default(),
        }) as Box<dyn CaptureSource>),
        "active" => Ok(Box::new(SyntheticCapture::new(frame_ms, 440.0)?) as Box<dyn CaptureSource>),
        other => Err(AudioError::invalid_config_owned(format!(
            "未知 capture 模式：{other}"
        ))),
    }));

    let engine = Engine::start(config).await?;
    let started = Instant::now();
    loop {
        match engine.connect(addr).await {
            Ok(_) => break,
            Err(error) => {
                if started.elapsed() > Duration::from_secs(10) {
                    return Err(format!("connect 失败：{error}").into());
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    }
    let peer = loop {
        if let Some(peer) = engine
            .peers()
            .into_iter()
            .find(|peer| peer.state == SessionState::Streaming)
        {
            break peer.id;
        }
        if started.elapsed() > Duration::from_secs(10) {
            return Err("会话未进入 Streaming".into());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    engine.start_send(peer).await?;
    println!("READY role=sender pid={}", std::process::id());
    flush_stdout();

    let run_started = Instant::now();
    for _ in 0..120u64 {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let stats = engine.telemetry(peer);
        let (bitrate_bps, stats_plc, stats_underruns) = stats
            .map(|stats| (stats.bitrate_bps, stats.plc_count, stats.underruns))
            .unwrap_or((0, 0, 0));
        println!(
            "[sender] t_ms={} bitrate_bps={} plc={} underruns={}",
            run_started.elapsed().as_millis(),
            bitrate_bps,
            stats_plc,
            stats_underruns
        );
        flush_stdout();
    }
    engine.shutdown().await;
    Ok(())
}

async fn run_receiver(args: &[String]) -> AnyResult<()> {
    let listen_port: u16 = required(args, "--listen-port")?.parse()?;
    let frame_ms: u32 = required(args, "--frame-ms")?.parse()?;
    let bitrate: i32 = required(args, "--bitrate")?.parse()?;

    let writes = Arc::new(AtomicU64::new(0));
    let writer_writes = Arc::clone(&writes);
    let mut config = EngineConfig::new("perf-receiver", temp_identity_dir("receiver"));
    config.listen = SocketAddr::from(([127, 0, 0, 1], listen_port));
    config = config.with_codec(codec_for(frame_ms, bitrate));
    config.playout = Some(Arc::new(move || {
        Ok(Box::new(CountingSink {
            inner: NullPlayout::new(60),
            writes: Arc::clone(&writer_writes),
        }) as Box<dyn PlayoutSink>)
    }));

    let engine = Engine::start(config).await?;
    let _accept = engine.spawn_accept_loop();
    println!("READY role=receiver pid={}", std::process::id());
    flush_stdout();

    let run_started = Instant::now();
    for _ in 0..120u64 {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let peer_id = engine.peers().into_iter().next().map(|peer| peer.id);
        let stats = peer_id.and_then(|id| engine.telemetry(id));
        let breakdown = peer_id.and_then(|id| engine.underrun_breakdown(id));
        let (plc, underruns, loss, late, bitrate_bps, buffer_us) = stats
            .map(|s| {
                (
                    s.plc_count,
                    s.underruns,
                    s.loss_pct_x100,
                    s.late_drops,
                    s.bitrate_bps,
                    s.buffer_level_us,
                )
            })
            .unwrap_or((0, 0, 0, 0, 0, 0));
        let queue_rejects = breakdown.map_or(0, |b| b.queue_rejects);
        println!(
            "[receiver] t_ms={} writes={} plc={} underruns={} loss_x100={} late={} queue_rejects={} bitrate_bps={} buffer_us={}",
            run_started.elapsed().as_millis(),
            writes.load(Ordering::Relaxed),
            plc,
            underruns,
            loss,
            late,
            queue_rejects,
            bitrate_bps,
            buffer_us,
        );
        flush_stdout();
    }
    engine.shutdown().await;
    Ok(())
}

fn run_relay(args: &[String]) -> AnyResult<()> {
    let listen_port: u16 = required(args, "--listen-port")?.parse()?;
    let upstream_port: u16 = required(args, "--upstream-port")?.parse()?;
    let socket = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], listen_port)))?;
    socket.set_read_timeout(Some(Duration::from_millis(50)))?;
    let upstream = SocketAddr::from(([127, 0, 0, 1], upstream_port));
    println!("READY role=relay pid={}", std::process::id());
    flush_stdout();

    let mut buf = [0u8; 4096];
    let mut client: Option<SocketAddr> = None;
    let mut tx_pkts = 0u64;
    let mut tx_bytes = 0u64;
    let mut rx_pkts = 0u64;
    let mut rx_bytes = 0u64;
    let started = Instant::now();
    let mut last_print = 0u64;
    loop {
        match socket.recv_from(&mut buf) {
            Ok((len, from)) => {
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
                let _ = socket.send_to(&buf[..len], to);
                if client_to_server {
                    tx_pkts += 1;
                    tx_bytes += len as u64;
                } else {
                    rx_pkts += 1;
                    rx_bytes += len as u64;
                }
            }
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock
                    || error.kind() == io::ErrorKind::TimedOut => {}
            Err(error) => return Err(error.into()),
        }
        let elapsed_ms = started.elapsed().as_millis();
        let secs = (elapsed_ms / 1000) as u64;
        if secs > last_print {
            last_print = secs;
            println!(
                "[relay] t_ms={} tx_pkts={} tx_bytes={} rx_pkts={} rx_bytes={}",
                elapsed_ms, tx_pkts, tx_bytes, rx_pkts, rx_bytes
            );
            flush_stdout();
            if secs >= 120 {
                break;
            }
        }
    }
    Ok(())
}

fn measure_us<F: FnMut()>(iterations: u32, mut body: F) -> f64 {
    for _ in 0..200 {
        body();
    }
    let started = Instant::now();
    for _ in 0..iterations {
        body();
    }
    started.elapsed().as_secs_f64() * 1e6 / f64::from(iterations)
}

fn run_micro() -> AnyResult<()> {
    println!("READY role=micro pid={}", std::process::id());
    flush_stdout();
    for (frame_ms, bitrate) in [(10u32, 160_000i32), (20, 160_000), (20, 320_000)] {
        let codec = codec_for(frame_ms, bitrate);
        let mut encoder = OpusEncoder::new(codec)?;
        let mut decoder = OpusDecoder::new(codec)?;
        let frame_len = codec.interleaved_frame();
        let zero_frame = vec![0.0f32; frame_len];
        let mut tone_frame = vec![0.0f32; frame_len];
        let step = 440.0 / 48_000.0;
        let mut phase = 0.0f64;
        for sample in 0..frame_len / 2 {
            let value = (phase * std::f64::consts::TAU).sin() as f32 * 0.25;
            phase = (phase + step) % 1.0;
            tone_frame[sample * 2] = value;
            tone_frame[sample * 2 + 1] = value;
        }
        let mut packet = vec![0u8; 1024];
        let mut decode_buf = vec![0.0f32; frame_len];

        let encode_zero_us = measure_us(2_000, || {
            let written = encoder.encode_into(&zero_frame, &mut packet).unwrap();
            std::hint::black_box(written);
        });
        let zero_payload_len = encoder.encode_into(&zero_frame, &mut packet).unwrap();
        let zero_payload = packet[..zero_payload_len].to_vec();
        let encode_tone_us = measure_us(2_000, || {
            let written = encoder.encode_into(&tone_frame, &mut packet).unwrap();
            std::hint::black_box(written);
        });
        let tone_payload_len = encoder.encode_into(&tone_frame, &mut packet).unwrap();
        let tone_payload = packet[..tone_payload_len].to_vec();

        let decode_zero_us = measure_us(2_000, || {
            let decoded = decoder.decode_into(&zero_payload, &mut decode_buf).unwrap();
            std::hint::black_box(decoded);
        });
        let decode_tone_us = measure_us(2_000, || {
            let decoded = decoder.decode_into(&tone_payload, &mut decode_buf).unwrap();
            std::hint::black_box(decoded);
        });

        let header = AudioDatagramHeader {
            version: PROTO_MAJOR,
            ptype: Ptype::Audio,
            flags: Flags::NONE,
            stream_id: 1,
            seq: 42,
            sample_index: 960,
            epoch_id: 7,
        };
        let packetize_zero_us = measure_us(2_000, || {
            let bytes = AudioDatagram {
                header,
                payload: &zero_payload,
            }
            .encode_to_vec()
            .unwrap();
            std::hint::black_box(bytes.len());
        });
        let packetize_tone_us = measure_us(2_000, || {
            let bytes = AudioDatagram {
                header,
                payload: &tone_payload,
            }
            .encode_to_vec()
            .unwrap();
            std::hint::black_box(bytes.len());
        });

        println!(
            "[micro] frame_ms={frame_ms} bitrate={bitrate} encode_zero_us={encode_zero_us:.2} encode_tone_us={encode_tone_us:.2} decode_zero_us={decode_zero_us:.2} decode_tone_us={decode_tone_us:.2} packetize_zero_us={packetize_zero_us:.2} packetize_tone_us={packetize_tone_us:.2} zero_payload_bytes={zero_payload_len} tone_payload_bytes={tone_payload_len}"
        );
        flush_stdout();
    }
    Ok(())
}

#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let role = args.get(1).map(String::as_str).unwrap_or("");
    let result = match role {
        "sender" => run_sender(&args).await,
        "receiver" => run_receiver(&args).await,
        "relay" => run_relay(&args),
        "micro" => run_micro(),
        other => Err(format!("未知角色：{other}").into()),
    };
    if let Err(error) = result {
        eprintln!("silence_perf 失败：{error}");
        std::process::exit(1);
    }
}

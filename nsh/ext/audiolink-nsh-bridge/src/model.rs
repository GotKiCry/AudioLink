//! Typed snapshots exported from the real AudioLink core to TSX.
//!
//! Every field is filled from the running engine / discovery / audio meters;
//! missing data is represented by an empty string, `0` or `has_stream = false`
//! so the UI can render an honest empty state instead of mock values.

use nsh_core::prelude::*;
use serde::Serialize;

/// Capture or playout meter snapshot for the current stream.
#[derive(Debug, Clone, Default, PartialEq, JsObject, Serialize)]
pub struct MeterSnapshot {
    /// Frames read (capture) or written (playout) in the current stream.
    pub frames: u64,
    /// Packets read (capture) or write calls made (playout).
    pub packets: u64,
    /// Peak absolute sample value in the latest refresh window (0.0–1.0).
    pub peak: f64,
    /// Capture packets the device marked silent.
    pub silent_packets: u64,
    /// Capture packets the device marked discontinuous.
    pub discontinuities: u64,
    /// Capture read timeouts.
    pub read_timeouts: u64,
    /// Capture ring/buffer overruns reported by the source.
    pub overruns: u64,
    /// Capture gaps reported by the source.
    pub gaps: u64,
    /// Playout write errors.
    pub write_errors: u64,
    /// Playout underruns reported by the sink.
    pub underruns: u64,
}

/// Metrics of the currently active stream (primary peer), from engine telemetry.
#[derive(Debug, Clone, Default, PartialEq, JsObject, Serialize)]
pub struct MetricsSnapshot {
    /// Whether a peer with an active stream (streaming/degraded) exists.
    pub has_stream: bool,
    /// Short id of the peer these metrics belong to.
    pub peer_id_short: String,
    /// Display name of the peer these metrics belong to.
    pub peer_name: String,
    /// Smoothed QUIC RTT in microseconds.
    pub rtt_us: u32,
    /// Arrival-interval jitter P50 in microseconds.
    pub jitter_us: u32,
    /// Arrival-interval jitter P95 in microseconds.
    pub jitter_p95_us: u32,
    /// Packet loss percentage × 100.
    pub loss_pct_x100: u32,
    /// Actual encoded bitrate in bps.
    pub bitrate_bps: u32,
    /// Playout buffer level in microseconds.
    pub buffer_level_us: u32,
    /// Cumulative underruns.
    pub underruns: u32,
    /// Packet-loss concealment count.
    pub plc_count: u32,
    /// Late-dropped packets.
    pub late_drops: u32,
    /// Estimated end-to-end latency in microseconds.
    pub e2e_latency_us: u32,
    /// Negotiated/local Opus frame length in ms.
    pub frame_ms: u32,
    /// Channel count.
    pub channels: u32,
    /// Stream id.
    pub stream_id: u32,
}

/// One connected peer session, straight from `Engine::peers()` and its accessors.
#[derive(Debug, Clone, Default, PartialEq, JsObject, Serialize)]
pub struct PeerSnapshot {
    /// Short certificate fingerprint (16 hex chars).
    pub id_short: String,
    /// Full certificate fingerprint (64 hex chars).
    pub id_hex: String,
    /// Peer-reported display name.
    pub name: String,
    /// Peer socket address (`ip:port`).
    pub addr: String,
    /// Session state name (`idle`/`handshaking`/`streaming`/`degraded`/`reconnecting`/`failed`).
    pub state: String,
    /// Whether the peer state means audio is expected to flow.
    pub streaming: bool,
    /// Whether the local engine currently sends this peer's stream.
    pub sending: bool,
    /// Whether this session is the built-in loopback test peer.
    pub is_loopback: bool,
    /// Negotiated frame length for a received stream (0 = none/not negotiated).
    pub negotiated_frame_ms: u32,
    /// Smoothed QUIC RTT in microseconds.
    pub rtt_us: u32,
    /// Arrival jitter P50 in microseconds.
    pub jitter_us: u32,
    /// Arrival jitter P95 in microseconds.
    pub jitter_p95_us: u32,
    /// Packet loss percentage × 100.
    pub loss_pct_x100: u32,
    /// Actual encoded bitrate in bps.
    pub bitrate_bps: u32,
    /// Playout buffer level in microseconds.
    pub buffer_level_us: u32,
    /// Cumulative underruns.
    pub underruns: u32,
    /// Packet-loss concealment count.
    pub plc_count: u32,
    /// Late-dropped packets.
    pub late_drops: u32,
    /// Estimated end-to-end latency in microseconds.
    pub e2e_latency_us: u32,
    /// Adaptive depth drops (process-local counter).
    pub depth_drops: u32,
    /// Playout schedule slips (process-local counter).
    pub schedule_slips: u32,
    /// Queue rejects when the playout queue was full.
    pub queue_rejects: u32,
    /// Stream id (0 = no stream yet).
    pub stream_id: u32,
}

/// A device advertised on the LAN via the UDP discovery beacon.
#[derive(Debug, Clone, Default, PartialEq, JsObject, Serialize)]
pub struct DiscoveredSnapshot {
    /// Short certificate fingerprint from the beacon.
    pub id_short: String,
    /// Advertised node name.
    pub name: String,
    /// Advertised QUIC address (`ip:port`).
    pub addr: String,
    /// Platform name (`win`/`android`).
    pub platform: String,
    /// Whether the advertised protocol version matches this node.
    pub compatible: bool,
    /// Whether a live session to this address already exists.
    pub connected: bool,
}

/// Built-in loopback test peer state (real WASAPI capture → QUIC loopback → WASAPI render).
#[derive(Debug, Clone, Default, PartialEq, JsObject, Serialize)]
pub struct LoopbackSnapshot {
    /// Whether the loopback peer is currently running.
    pub active: bool,
    /// Phase: `off` / `starting` / `running` / `stopping` / `error`.
    pub phase: String,
    /// Seconds since the loopback peer started (0 when inactive).
    pub elapsed_ms: u64,
    /// Loopback peer listen address.
    pub peer_addr: String,
    /// Last loopback error, empty when none.
    pub error: String,
    /// Duration of the last clean stop in milliseconds.
    pub last_stop_ms: u64,
    /// Frames written by the loopback peer's WASAPI render sink.
    pub played_frames: u64,
    /// Peak sampled at the loopback peer's render sink in the latest window.
    pub playout_peak: f64,
    /// Loopback peer render endpoint description, empty until opened.
    pub playout_device: String,
}

/// Complete core snapshot rendered by the Windows NSH shell.
#[derive(Debug, Clone, Default, PartialEq, JsObject, Serialize)]
pub struct CoreSnapshot {
    /// Lifecycle phase: `stopped` / `starting` / `running` / `error`.
    pub phase: String,
    /// Local node display name.
    pub node_name: String,
    /// Short local certificate fingerprint.
    pub node_id_short: String,
    /// Full local certificate fingerprint.
    pub node_id_hex: String,
    /// Platform name (`win`/`android`).
    pub platform: String,
    /// QUIC listen address (`0.0.0.0:58290`).
    pub listen_addr: String,
    /// First LAN-reachable candidate address (`ip:port`), empty if none.
    pub lan_addr: String,
    /// Protocol version text from `audiolink-types` (`0x0201`).
    pub proto_version: String,
    /// Real codec summary from `EngineConfig.codec`.
    pub codec_summary: String,
    /// Capture backend name (`wasapi-loopback` / `none`).
    pub capture_backend: String,
    /// Playout backend name (`wasapi-render` / `none`).
    pub playout_backend: String,
    /// Capture endpoint description from the opened device, empty until opened.
    pub capture_device: String,
    /// Playout endpoint description from the opened device, empty until opened.
    pub playout_device: String,
    /// Whether the user armed broadcast (stays true while waiting for peers).
    pub broadcasting: bool,
    /// Whether the engine capture pipeline is currently active (frames may still be zero).
    pub capture_active: bool,
    /// Number of non-loopback peers receiving our broadcast.
    pub broadcast_targets: u32,
    /// Number of peers whose session is streaming/degraded.
    pub streaming_peers: u32,
    /// Whether an inbound remote stream is currently being played locally.
    pub receiving: bool,
    /// Whether any real audio stream is flowing (send or receive).
    pub audio_flowing: bool,
    /// Connected peer sessions.
    pub peers: Vec<PeerSnapshot>,
    /// Hosts advertised on the LAN.
    pub discovered: Vec<DiscoveredSnapshot>,
    /// Built-in loopback peer state.
    pub loopback: LoopbackSnapshot,
    /// Metrics of the primary active stream.
    pub metrics: MetricsSnapshot,
    /// Current capture meter.
    pub capture: MeterSnapshot,
    /// Current main-engine playout meter.
    pub playout: MeterSnapshot,
    /// Latest operation error, empty when none.
    pub error: String,
    /// Non-fatal notice (for example default port fallback), empty when none.
    pub notice: String,
    /// Wall-clock timestamp of this snapshot in Unix milliseconds.
    pub updated_unix_ms: u64,
}

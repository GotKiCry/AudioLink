//! NSH bridge between the real AudioLink Rust core and the NSH Windows shell.
//!
//! - [`Bridge`] exposes protocol contract constants and state-mapping helpers.
//! - [`Core`] starts the background audio/network service on the real
//!   `audiolink-engine` (WASAPI loopback capture + WASAPI render playout,
//!   QUIC sessions, LAN discovery) and returns typed snapshots and commands
//!   to TSX. Audio/COM threads live inside the engine's own audio threads;
//!   the NSH UI thread only exchanges small snapshots and command messages.

#[cfg_attr(not(windows), allow(dead_code))]
mod meter;
mod model;
mod service;

use nsh_core::prelude::*;

pub use model::{
    CoreSnapshot, DiscoveredSnapshot, LoopbackSnapshot, MeterSnapshot, MetricsSnapshot,
    PeerSnapshot,
};

/// Values exposed to TSX from the existing AudioLink Rust core.
#[module]
pub struct Bridge;

#[module]
impl Bridge {
    /// ALP/2 protocol constants read from `audiolink-types`.
    pub fn protocol_constants() -> String {
        format!(
            "ALP/2 v{}.{} · QUIC {} · UDP {} · mDNS {}",
            audiolink_types::PROTO_MAJOR,
            audiolink_types::PROTO_MINOR,
            audiolink_types::DEFAULT_QUIC_PORT,
            audiolink_types::DEFAULT_DISCOVERY_PORT,
            audiolink_types::MDNS_SERVICE_TYPE,
        )
    }

    /// Protocol version as a single integer (`0x0201`).
    pub fn protocol_version() -> u32 {
        u32::from(audiolink_types::PROTO_VERSION)
    }

    /// Audio datagram header length in bytes.
    pub fn datagram_header_len() -> u32 {
        audiolink_types::DATAGRAM_HEADER_LEN as u32
    }
}

/// Real AudioLink core service for the NSH shell.
#[module]
pub struct Core;

#[module]
impl Core {
    /// Starts the local engine service (idempotent). Call once when the UI mounts.
    pub fn start() {
        service::start();
    }

    /// Current snapshot of engine, peers, discovery, loopback and audio meters.
    pub fn snapshot() -> CoreSnapshot {
        service::snapshot()
    }

    /// Arms (`true`) or disarms (`false`) broadcast for all connected peers.
    pub fn set_broadcast(on: bool) {
        service::set_broadcast(on);
    }

    /// Connects to a peer address (`ip` or `ip:port`, default QUIC port).
    pub fn connect(addr: String) {
        service::connect(addr);
    }

    /// Disconnects a connected peer by fingerprint (hex or short id).
    pub fn disconnect(peer_id: String) {
        service::disconnect(peer_id);
    }

    /// Starts the built-in loopback peer: WASAPI loopback capture → Opus → QUIC → WASAPI render.
    pub fn start_loopback() {
        service::start_loopback();
    }

    /// Stops the built-in loopback peer and waits for its audio threads to exit.
    pub fn stop_loopback() {
        service::stop_loopback();
    }
}

/// What the nshm exports to TSX, imported from `audiolink-nsh-bridge`.
#[native_module("audiolink-nsh-bridge")]
fn native(registry: &mut Registry) {
    registry.module::<Bridge>();
    registry.module::<Core>();
}

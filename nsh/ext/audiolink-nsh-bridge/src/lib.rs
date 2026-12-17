//! M0 bridge between the AudioLink core and the NSH prototype.
//!
//! Only protocol contract constants come from the existing `audiolink-types`
//! crate. Telemetry and device lists stay as mock data in TSX; no audio,
//! network, or engine path is connected yet.

use nsh_core::prelude::*;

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

/// What the nshm exports to TSX, imported from `audiolink-nsh-bridge`.
#[native_module("audiolink-nsh-bridge")]
fn native(registry: &mut Registry) {
    registry.module::<Bridge>();
}

//! NSH bridge between the real AudioLink Rust core and the NSH Windows shell.
//!
//! - [`Bridge`] exposes protocol contract constants and state-mapping helpers.
//! - [`Core`] starts the background audio/network service on the real
//!   `audiolink-engine` (WASAPI loopback capture + WASAPI render playout,
//!   QUIC sessions, LAN discovery) and returns typed snapshots and commands
//!   to TSX. Audio/COM threads live inside the engine's own audio threads;
//!   the NSH UI thread only exchanges small snapshots and command messages.

#[cfg_attr(not(windows), allow(dead_code))]
mod maintenance;
#[cfg_attr(not(windows), allow(dead_code))]
mod meter;
mod model;
mod paths;
mod rollog;
mod service;
mod settings;

use nsh_core::prelude::*;

pub use model::{
    ActionResult, CoreSnapshot, DiscoveredSnapshot, E2eConfig, LogExportResult, LogFileEntry,
    LogInfo, LoopbackSnapshot, MeterSnapshot, MetricsSnapshot, PeerSnapshot, SettingsSnapshot,
    ShutdownResult,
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
        let removed = maintenance::cleanup_updater_backups();
        if !removed.is_empty() {
            let names: Vec<String> = removed
                .iter()
                .filter_map(|path| path.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .collect();
            rollog::info(
                "updater",
                &format!(
                    "removed {} stale updater backup(s): {}",
                    removed.len(),
                    names.join(", ")
                ),
            );
        }
        service::start();
    }

    /// Current snapshot of engine, peers, discovery, loopback and audio meters.
    pub fn snapshot() -> CoreSnapshot {
        service::snapshot()
    }

    /// Selects broadcast (`true`) or receive (`false`) for the local endpoint.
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

    /// Stops loopback, discovery and the engine, waiting up to `grace_ms` for
    /// the audio threads to exit. Idempotent; called on tray/application quit.
    pub fn shutdown(grace_ms: u32) -> ShutdownResult {
        service::shutdown(grace_ms)
    }

    /// Settings, data directory and NSH identity snapshot.
    pub fn settings() -> SettingsSnapshot {
        settings::settings_snapshot()
    }

    /// Sets one connected peer channel's jitter policy (`latency` / `stability`)
    /// live on the engine (no engine restart), syncs it to the remote peer, and
    /// persists the resulting revision/origin per peer fingerprint. Never blocks
    /// the UI thread; errors land in the next snapshot's error/notice.
    pub fn set_peer_jitter_priority(peer_id_hex: String, priority: String) -> SettingsSnapshot {
        let peer_id = peer_id_hex.trim().to_string();
        match (
            peer_id.is_empty(),
            settings::JitterPriority::parse(&priority),
        ) {
            (true, _) => rollog::error(
                "settings",
                "rejected set peer jitter priority with empty peer id",
            ),
            (false, Some(parsed)) => {
                rollog::info(
                    "settings",
                    &format!(
                        "peer {} jitter priority set to {} ({} ms, live per-peer update)",
                        peer_id,
                        parsed.as_str(),
                        parsed.jitter_max_ms()
                    ),
                );
                service::set_peer_jitter_priority(peer_id, parsed);
            }
            (false, None) => rollog::error(
                "settings",
                &format!("rejected unknown jitter priority {priority:?}"),
            ),
        }
        settings::settings_snapshot()
    }

    /// Log directory and file summary.
    pub fn logs() -> LogInfo {
        rollog::log_info()
    }

    /// Opens the configured log directory in the system file manager.
    pub fn open_log_dir() -> ActionResult {
        let result = rollog::open_log_dir();
        if result.ok {
            rollog::info("logs", &format!("opened log dir {}", result.message));
        } else {
            rollog::warn("logs", &result.message);
        }
        result
    }

    /// Exports the combined diagnostic log bundle and returns its path.
    pub fn export_logs() -> LogExportResult {
        rollog::export_logs()
    }

    /// Update manifest URL (env override for local verification, else the
    /// packaged production default pending owner configuration).
    pub fn update_feed_url() -> String {
        settings::update_feed_url().0
    }

    /// Records a shell-side event in the rolling bridge log so user actions
    /// (updates, quit, tray) are auditable in `core.log`.
    pub fn log_client(message: String) {
        let trimmed = message.trim();
        if !trimmed.is_empty() {
            rollog::info("shell", trimmed);
        }
    }

    /// Optional non-interactive evidence hooks from environment variables.
    /// All fields are false/empty in normal use.
    pub fn e2e_config() -> E2eConfig {
        settings::e2e_config()
    }
}

/// What the nshm exports to TSX, imported from `audiolink-nsh-bridge`.
#[native_module("audiolink-nsh-bridge")]
fn native(registry: &mut Registry) {
    registry.module::<Bridge>();
    registry.module::<Core>();
}

#[cfg(test)]
mod updater_signature_tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD as B64;
    use ed25519_dalek::SigningKey;

    fn test_key() -> (String, String) {
        // Ephemeral per-test key material; never a release key.
        let seed = [0x5Au8; 32];
        let signing = SigningKey::from_bytes(&seed);
        (
            B64.encode(seed),
            B64.encode(signing.verifying_key().to_bytes()),
        )
    }

    fn manifest(version: &str) -> Vec<u8> {
        serde_json::json!({
            "id": "com.gotkicry.audiolink.nsh",
            "version": version,
            "notes": "test release",
            "platforms": {
                "windows-x86_64": {
                    "url": "AudioLink-0.1.1-windows-x86_64.zip",
                    "sha256": "00",
                    "size": 1
                }
            }
        })
        .to_string()
        .into_bytes()
    }

    fn feed(public: String) -> nsh_updater::Config {
        let mut config = nsh_updater::Config::default();
        config.id = "com.gotkicry.audiolink.nsh".into();
        config.version = "0.1.0".into();
        config.url = Some("http://127.0.0.1:8765/latest.json".into());
        config.public_key = Some(public);
        config
    }

    #[test]
    fn signed_manifest_is_accepted_and_newer_version_offered() {
        let (secret, public) = test_key();
        let bytes = manifest("0.1.1");
        let signature = nsh_updater::sign(&secret, &bytes).unwrap();
        let available = feed(public)
            .check(&bytes, Some(signature.as_bytes()), "windows-x86_64")
            .unwrap()
            .unwrap();
        assert_eq!(available.version, "0.1.1");
        assert_eq!(available.notes.as_deref(), Some("test release"));
        assert!(
            available
                .url
                .ends_with("AudioLink-0.1.1-windows-x86_64.zip")
        );
    }

    #[test]
    fn same_or_older_version_is_not_offered() {
        let (secret, public) = test_key();
        for version in ["0.1.0", "0.0.9"] {
            let bytes = manifest(version);
            let signature = nsh_updater::sign(&secret, &bytes).unwrap();
            let available = feed(public.clone())
                .check(&bytes, Some(signature.as_bytes()), "windows-x86_64")
                .unwrap();
            assert!(available.is_none(), "{version} must not downgrade/offer");
        }
    }

    #[test]
    fn tampered_manifest_is_rejected() {
        let (secret, public) = test_key();
        let bytes = manifest("0.1.1");
        let signature = nsh_updater::sign(&secret, &bytes).unwrap();
        let tampered = String::from_utf8(bytes)
            .unwrap()
            .replace("test release", "evil release")
            .into_bytes();
        assert!(
            feed(public)
                .check(&tampered, Some(signature.as_bytes()), "windows-x86_64")
                .is_err()
        );
    }

    #[test]
    fn wrong_key_or_missing_signature_is_rejected() {
        let (secret, public) = test_key();
        let bytes = manifest("0.1.1");
        let signature = nsh_updater::sign(&secret, &bytes).unwrap();
        assert!(
            feed(public).check(&bytes, None, "windows-x86_64").is_err(),
            "unsigned manifest must be refused when publicKey is set"
        );
        let (_, other_public) = {
            let seed = [0x11u8; 32];
            let signing = SigningKey::from_bytes(&seed);
            (
                B64.encode(seed),
                B64.encode(signing.verifying_key().to_bytes()),
            )
        };
        assert!(
            feed(other_public)
                .check(&bytes, Some(signature.as_bytes()), "windows-x86_64")
                .is_err(),
            "manifest signed by another key must be refused"
        );
    }
}

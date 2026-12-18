//! NSH bridge settings, data locations and the update feed.
//!
//! The NSH shell uses only its own data directory
//! (`%APPDATA%\com.gotkicry.audiolink.nsh\core` on Windows) for settings and
//! identity material; it never reads or writes the classic Tauri directory.
//! Identity files are created by the engine inside the NSH directory when no
//! identity exists yet.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use audiolink_engine::{
    DEFAULT_JITTER_MAX_MS, MAX_JITTER_MAX_MS, MIN_JITTER_MAX_MS, STABLE_JITTER_MAX_MS,
};
use audiolink_identity::{CERT_FILE_NAME, KEY_FILE_NAME, NodeIdentity};
use audiolink_types::NodeId;
use serde::{Deserialize, Serialize};

use crate::model::{E2eConfig, SettingsSnapshot};
use crate::paths;

/// Default production update feed. `AUDIOLINK_NSH_UPDATE_URL` overrides it
/// (used by local end-to-end verification); the owner must publish the signed
/// manifest there before a public release.
pub const DEFAULT_UPDATE_FEED_URL: &str =
    "https://github.com/GotKiCry/AudioLink/releases/download/nsh-updates/latest.json";

/// 延迟优先 / 稳定优先：只调整接收端抖动上限（ms）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JitterPriority {
    /// 延迟优先（默认）：保持 120 ms 上限。
    Latency,
    /// 稳定优先：提高到 250 ms 上限（覆盖实测 218 ms 到达停顿峰值）。
    Stability,
}

impl JitterPriority {
    pub const DEFAULT: Self = Self::Latency;

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Latency => "latency",
            Self::Stability => "stability",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "latency" => Some(Self::Latency),
            "stability" => Some(Self::Stability),
            _ => None,
        }
    }

    pub const fn jitter_max_ms(self) -> u32 {
        match self {
            Self::Latency => DEFAULT_JITTER_MAX_MS,
            Self::Stability => STABLE_JITTER_MAX_MS,
        }
    }

    /// 把线上/持久化的抖动上限映射回二选一策略（仅 250 ms 为稳定优先）。
    pub const fn from_jitter_max_ms(jitter_max_ms: u32) -> Self {
        if jitter_max_ms == STABLE_JITTER_MAX_MS {
            Self::Stability
        } else {
            Self::Latency
        }
    }
}

/// 单个对端（按完整证书指纹）的抖动策略持久化记录。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerJitterPolicyRecord {
    /// 接收端抖动上限（ms，60..=500）。
    pub jitter_max_ms: u32,
    /// LWW 修订号。
    pub rev: u64,
    /// 最后写入来源节点（完整指纹）；旧默认记录可为 `None`。
    pub origin: Option<NodeId>,
}

impl PeerJitterPolicyRecord {
    pub const fn priority(self) -> JitterPriority {
        JitterPriority::from_jitter_max_ms(self.jitter_max_ms)
    }

    /// 转成内核 `PeerJitterPolicy`。
    pub fn to_engine(self) -> audiolink_engine::PeerJitterPolicy {
        audiolink_engine::PeerJitterPolicy {
            jitter_max_ms: self.jitter_max_ms,
            rev: self.rev,
            origin: self.origin,
        }
    }

    /// 从内核策略快照转换。
    pub fn from_engine(policy: audiolink_engine::PeerJitterPolicy) -> Self {
        Self {
            jitter_max_ms: policy.jitter_max_ms,
            rev: policy.rev,
            origin: policy.origin,
        }
    }
}

/// 旧全局设置文件（`settings.json`）的内存视图。
///
/// 旧全局 `jitterPriority` / `lowLatency` 字段有意不在此结构中：逐项读取
/// `peerJitterPolicies` 时只认新表，旧全局字段直接忽略（不迁移）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NshSettings {
    #[serde(default)]
    pub peer_jitter_policies: BTreeMap<String, serde_json::Value>,
}

pub fn settings_path(core_dir: &Path) -> PathBuf {
    core_dir.join("settings.json")
}

/// 读取按对端持久化的抖动策略表；缺失/损坏的单个条目被忽略，不影响其他对端。
///
/// 键为完整对端指纹（64 hex，归一化为小写）；值包含 `jitterMaxMs`、`rev`、
/// `origin`（完整 hex 或 null/空串）。旧全局 `jitterPriority` / `lowLatency` 不参与读取。
pub fn read_peer_jitter_policies(core_dir: &Path) -> BTreeMap<String, PeerJitterPolicyRecord> {
    let mut out = BTreeMap::new();
    let Some(root) = std::fs::read(settings_path(core_dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
    else {
        return out;
    };
    let Some(entries) = root.get("peerJitterPolicies").and_then(|v| v.as_object()) else {
        return out;
    };
    for (raw_id, entry) in entries {
        let Some(id) = NodeId::from_hex(raw_id.trim()) else {
            continue;
        };
        let Some(object) = entry.as_object() else {
            continue;
        };
        let Some(jitter_max_ms) = object
            .get("jitterMaxMs")
            .and_then(serde_json::Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
            .filter(|ms| (MIN_JITTER_MAX_MS..=MAX_JITTER_MAX_MS).contains(ms))
        else {
            continue;
        };
        let Some(rev) = object.get("rev").and_then(serde_json::Value::as_u64) else {
            continue;
        };
        let origin = match object.get("origin") {
            None | Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::String(text)) if text.trim().is_empty() => None,
            Some(serde_json::Value::String(text)) => match NodeId::from_hex(text.trim()) {
                Some(origin) => Some(origin),
                None => continue,
            },
            Some(_) => continue,
        };
        out.insert(
            id.to_hex(),
            PeerJitterPolicyRecord {
                jitter_max_ms,
                rev,
                origin,
            },
        );
    }
    out
}

/// 写入/更新某个对端的抖动策略记录，保留文件里的其他键与其它对端记录。
pub fn set_peer_jitter_policy(
    core_dir: &Path,
    peer_id_hex: &str,
    record: PeerJitterPolicyRecord,
) -> Result<(), String> {
    let id = NodeId::from_hex(peer_id_hex.trim())
        .ok_or_else(|| format!("无效对端指纹：{peer_id_hex}"))?;
    if !(MIN_JITTER_MAX_MS..=MAX_JITTER_MAX_MS).contains(&record.jitter_max_ms) {
        return Err(format!("抖动上限越界：{}", record.jitter_max_ms));
    }
    std::fs::create_dir_all(core_dir).map_err(|error| format!("创建设置目录失败：{error}"))?;
    let mut value = std::fs::read(settings_path(core_dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    let Some(root) = value.as_object_mut() else {
        return Err("设置文件不是对象".to_string());
    };
    let policies = root
        .entry("peerJitterPolicies".to_string())
        .or_insert_with(|| serde_json::json!({}));
    if !policies.is_object() {
        *policies = serde_json::json!({});
    }
    let entry = serde_json::json!({
        "jitterMaxMs": record.jitter_max_ms,
        "rev": record.rev,
        "origin": record.origin.map(NodeId::to_hex),
    });
    if let Some(map) = policies.as_object_mut() {
        map.insert(id.to_hex(), entry);
    }
    let bytes =
        serde_json::to_vec_pretty(&value).map_err(|error| format!("序列化设置失败：{error}"))?;
    write_atomic(&settings_path(core_dir), &bytes).map_err(|error| format!("保存设置失败：{error}"))
}

/// 读取 Windows NSH 的广播暂停持久化状态（`broadcastPaused`，默认 `false` = 连接后自动广播）。
///
/// 缺失 / 损坏 / 类型不对一律视为未暂停；旧全局字段不影响读取。
pub fn read_broadcast_paused(core_dir: &Path) -> bool {
    std::fs::read(settings_path(core_dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|root| {
            root.get("broadcastPaused")
                .and_then(serde_json::Value::as_bool)
        })
        .unwrap_or(false)
}

/// 持久化广播暂停状态（`broadcastPaused = true` 表示用户手动暂停，重启后仍保持暂停），
/// 保留文件里的其他键与 per-peer 抖动策略表。
pub fn set_broadcast_paused(core_dir: &Path, paused: bool) -> Result<(), String> {
    std::fs::create_dir_all(core_dir).map_err(|error| format!("创建设置目录失败：{error}"))?;
    let mut value = std::fs::read(settings_path(core_dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    let Some(root) = value.as_object_mut() else {
        return Err("设置文件不是对象".to_string());
    };
    root.insert(
        "broadcastPaused".to_string(),
        serde_json::Value::Bool(paused),
    );
    let bytes =
        serde_json::to_vec_pretty(&value).map_err(|error| format!("序列化设置失败：{error}"))?;
    write_atomic(&settings_path(core_dir), &bytes).map_err(|error| format!("保存设置失败：{error}"))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "tmp".to_string());
    let tmp = path.with_file_name(format!("{name}.tmp"));
    std::fs::write(&tmp, bytes)?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(&tmp);
            Err(error)
        }
    }
}

fn identity_fingerprint(dir: &Path) -> Option<String> {
    let cert = std::fs::read_to_string(dir.join(CERT_FILE_NAME)).ok()?;
    let key = std::fs::read_to_string(dir.join(KEY_FILE_NAME)).ok()?;
    let identity = NodeIdentity::from_pem(&cert, &key, "AudioLink").ok()?;
    Some(identity.id().short())
}

fn env_trimmed(name: &str) -> String {
    std::env::var(name)
        .map(|value| value.trim().to_string())
        .unwrap_or_default()
}

fn env_flag(name: &str) -> bool {
    matches!(
        env_trimmed(name).to_ascii_lowercase().as_str(),
        "1" | "true" | "yes"
    )
}

/// Reads the optional non-interactive evidence hooks from the environment.
pub fn e2e_config() -> E2eConfig {
    let auto_quit_ms = env_trimmed("AUDIOLINK_NSH_AUTO_QUIT_MS")
        .parse::<u32>()
        .unwrap_or(0);
    let update_mode = env_trimmed("AUDIOLINK_NSH_UPDATE_AUTOTEST").to_ascii_lowercase();
    let autostart_mode = env_trimmed("AUDIOLINK_NSH_AUTOSTART_AUTOTEST").to_ascii_lowercase();
    let locale = env_trimmed("AUDIOLINK_NSH_LOCALE");
    E2eConfig {
        auto_quit_ms,
        quit_after_selftest: env_flag("AUDIOLINK_NSH_QUIT_AFTER_SELFTEST"),
        update_mode: if update_mode == "check" || update_mode == "install" {
            update_mode
        } else {
            String::new()
        },
        autostart_mode: if autostart_mode == "read"
            || autostart_mode == "on"
            || autostart_mode == "off"
        {
            autostart_mode
        } else {
            String::new()
        },
        locale: if locale == "en" || locale == "zh-CN" || locale == "system" {
            locale
        } else {
            String::new()
        },
        open_settings: env_flag("AUDIOLINK_NSH_OPEN_SETTINGS"),
    }
}

pub fn update_feed_url() -> (String, &'static str) {
    if let Ok(value) = std::env::var("AUDIOLINK_NSH_UPDATE_URL") {
        let value = value.trim();
        if !value.is_empty() {
            return (value.to_string(), "env");
        }
    }
    (DEFAULT_UPDATE_FEED_URL.to_string(), "default")
}

pub fn settings_snapshot() -> SettingsSnapshot {
    let core_dir = paths::core_data_dir();
    let nsh_identity = core_dir.join("identity");
    let identity_present =
        nsh_identity.join(CERT_FILE_NAME).is_file() && nsh_identity.join(KEY_FILE_NAME).is_file();
    let (feed_url, feed_source) = update_feed_url();
    SettingsSnapshot {
        core_data_dir: core_dir.to_string_lossy().into_owned(),
        log_dir: paths::log_dir().to_string_lossy().into_owned(),
        core_log_file: paths::core_log_file().to_string_lossy().into_owned(),
        nsh_log_file: paths::nsh_log_file()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default(),
        identity_present,
        identity_id_short: identity_fingerprint(&nsh_identity).unwrap_or_default(),
        update_feed_url: feed_url,
        update_feed_source: feed_source.to_string(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "audiolink-nsh-settings-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn peer(byte: u8) -> NodeId {
        NodeId::from_bytes([byte; NodeId::LEN])
    }

    #[test]
    fn priority_values_map_to_expected_caps() {
        assert_eq!(JitterPriority::DEFAULT, JitterPriority::Latency);
        assert_eq!(
            JitterPriority::parse("latency"),
            Some(JitterPriority::Latency)
        );
        assert_eq!(
            JitterPriority::parse("stability"),
            Some(JitterPriority::Stability)
        );
        assert_eq!(JitterPriority::parse("stable"), None);
        assert_eq!(JitterPriority::Latency.jitter_max_ms(), 120);
        assert_eq!(JitterPriority::Stability.jitter_max_ms(), 250);
        assert_eq!(
            JitterPriority::from_jitter_max_ms(120),
            JitterPriority::Latency
        );
        assert_eq!(
            JitterPriority::from_jitter_max_ms(250),
            JitterPriority::Stability
        );
    }

    #[test]
    fn per_peer_policies_roundtrip_independently_and_preserve_other_keys() {
        let dir = temp_dir("roundtrip");
        let a = peer(0x11);
        let b = peer(0x22);
        std::fs::write(
            settings_path(&dir),
            br#"{"other":1,"lowLatency":true,"jitterPriority":"stability"}"#,
        )
        .unwrap();
        // 旧全局配置（lowLatency / jitterPriority）必须被忽略，不产生任何 per-peer 记录。
        assert!(read_peer_jitter_policies(&dir).is_empty());

        let a_policy = PeerJitterPolicyRecord {
            jitter_max_ms: 250,
            rev: 3,
            origin: Some(peer(0xAA)),
        };
        let b_policy = PeerJitterPolicyRecord {
            jitter_max_ms: 120,
            rev: 1,
            origin: None,
        };
        set_peer_jitter_policy(&dir, &a.to_hex(), a_policy).unwrap();
        set_peer_jitter_policy(&dir, &b.to_hex().to_uppercase(), b_policy).unwrap();
        // 覆盖同一条记录（Windows rename 覆盖路径）。
        set_peer_jitter_policy(&dir, &a.to_hex(), a_policy).unwrap();

        let raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(settings_path(&dir)).unwrap()).unwrap();
        assert_eq!(raw["other"], 1);
        assert_eq!(raw["jitterPriority"], "stability");
        assert!(raw["peerJitterPolicies"][a.to_hex()].is_object());
        assert!(raw["peerJitterPolicies"][b.to_hex()].is_object());

        let read = read_peer_jitter_policies(&dir);
        assert_eq!(read.get(&a.to_hex()), Some(&a_policy));
        assert_eq!(read.get(&b.to_hex()), Some(&b_policy));
        assert_eq!(a_policy.priority(), JitterPriority::Stability);
        assert_eq!(b_policy.priority(), JitterPriority::Latency);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_or_out_of_range_entries_are_ignored_without_losing_valid_peers() {
        let dir = temp_dir("broken");
        let good = peer(0x33);
        let bad_ms = peer(0x44);
        let bad_origin = peer(0x55);
        let bad_key = "not-a-peer-id";
        let file = serde_json::json!({
            "peerJitterPolicies": {
                good.to_hex(): {"jitterMaxMs": 250, "rev": 2, "origin": peer(0x66).to_hex()},
                bad_ms.to_hex(): {"jitterMaxMs": 501, "rev": 1, "origin": null},
                bad_origin.to_hex(): {"jitterMaxMs": 250, "rev": 1, "origin": "zz"},
                bad_key: {"jitterMaxMs": 250, "rev": 1, "origin": null},
            }
        });
        std::fs::write(settings_path(&dir), serde_json::to_vec(&file).unwrap()).unwrap();
        let read = read_peer_jitter_policies(&dir);
        assert_eq!(read.len(), 1);
        assert_eq!(read.get(&good.to_hex()).unwrap().jitter_max_ms, 250);
        assert_eq!(read.get(&good.to_hex()).unwrap().origin, Some(peer(0x66)));

        std::fs::write(settings_path(&dir), b"not json").unwrap();
        assert!(read_peer_jitter_policies(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn broadcast_paused_roundtrip_defaults_false_and_preserves_peer_policies() {
        let dir = temp_dir("broadcast");
        assert!(!read_broadcast_paused(&dir), "缺失时默认 false（自动广播）");
        let id = peer(0x88);
        let record = PeerJitterPolicyRecord {
            jitter_max_ms: 250,
            rev: 2,
            origin: Some(peer(0x99)),
        };
        set_peer_jitter_policy(&dir, &id.to_hex(), record).unwrap();
        set_broadcast_paused(&dir, true).unwrap();
        assert!(read_broadcast_paused(&dir));
        let parsed: serde_json::Value =
            serde_json::from_slice(&std::fs::read(settings_path(&dir)).unwrap()).unwrap();
        assert_eq!(parsed["broadcastPaused"], true);
        assert_eq!(
            read_peer_jitter_policies(&dir).get(&id.to_hex()),
            Some(&record),
            "写广播暂停状态必须保留 per-peer 抖动策略"
        );

        set_broadcast_paused(&dir, false).unwrap();
        assert!(!read_broadcast_paused(&dir));
        assert_eq!(
            read_peer_jitter_policies(&dir).get(&id.to_hex()),
            Some(&record)
        );

        // 损坏/类型不对的值回落默认 false，不阻断启动。
        std::fs::write(settings_path(&dir), br#"{"broadcastPaused":"yes"}"#).unwrap();
        assert!(!read_broadcast_paused(&dir));
        std::fs::write(settings_path(&dir), b"not json").unwrap();
        assert!(!read_broadcast_paused(&dir));
        set_broadcast_paused(&dir, true).unwrap();
        assert!(read_broadcast_paused(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn writes_use_only_the_nsh_core_directory() {
        let root = temp_dir("own-dir");
        let core = root.join("com.gotkicry.audiolink.nsh").join("core");
        let classic = root.join("com.gotkicry.audiolink");
        std::fs::create_dir_all(&classic).unwrap();
        std::fs::write(
            classic.join("settings.json"),
            br#"{"locale":"zh-CN","lowLatency":true,"jitterPriority":"stability","peerJitterPolicies":{}}"#,
        )
        .unwrap();
        assert!(read_peer_jitter_policies(&core).is_empty());
        assert_eq!(settings_path(&core), core.join("settings.json"));

        let id = peer(0x77);
        let record = PeerJitterPolicyRecord {
            jitter_max_ms: 250,
            rev: 1,
            origin: Some(peer(0x77)),
        };
        set_peer_jitter_policy(&core, &id.to_hex(), record).unwrap();
        assert!(settings_path(&core).is_file());
        assert_eq!(
            read_peer_jitter_policies(&core).get(&id.to_hex()),
            Some(&record)
        );
        assert!(
            std::fs::read_to_string(classic.join("settings.json"))
                .unwrap()
                .contains("\"lowLatency\":true")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn identity_fingerprint_reads_only_the_given_nsh_directory() {
        let root = temp_dir("identity");
        let core_identity = root
            .join("com.gotkicry.audiolink.nsh")
            .join("core")
            .join("identity");
        let classic_identity = root.join("com.gotkicry.audiolink").join("identity");
        let identity = NodeIdentity::load_or_create(&core_identity, "AudioLink").unwrap();
        let classic = NodeIdentity::load_or_create(&classic_identity, "AudioLink").unwrap();
        assert_eq!(
            identity_fingerprint(&core_identity).as_deref(),
            Some(identity.id().short().as_str())
        );
        assert_ne!(
            identity_fingerprint(&core_identity).as_deref(),
            Some(classic.id().short().as_str())
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn update_feed_default_is_https() {
        assert!(DEFAULT_UPDATE_FEED_URL.starts_with("https://"));
    }
}

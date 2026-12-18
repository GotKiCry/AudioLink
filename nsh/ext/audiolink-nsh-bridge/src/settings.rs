//! NSH bridge settings, data locations and the update feed.
//!
//! The NSH shell uses only its own data directory
//! (`%APPDATA%\com.gotkicry.audiolink.nsh\core` on Windows) for settings and
//! identity material; it never reads or writes the classic Tauri directory.
//! Identity files are created by the engine inside the NSH directory when no
//! identity exists yet.

use std::path::{Path, PathBuf};

use audiolink_engine::{DEFAULT_JITTER_MAX_MS, STABLE_JITTER_MAX_MS};
use audiolink_identity::{CERT_FILE_NAME, KEY_FILE_NAME, NodeIdentity};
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
}

/// 持久化设置文件。旧的 `lowLatency` 字段有意不在此结构中：
/// serde 会忽略未知字段，即旧开关配置直接被忽略（不迁移）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NshSettings {
    #[serde(default)]
    pub jitter_priority: Option<String>,
}

/// Effective jitter priority plus where the value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectiveSettings {
    pub jitter_priority: JitterPriority,
    pub source: &'static str,
}

pub fn settings_path(core_dir: &Path) -> PathBuf {
    core_dir.join("settings.json")
}

pub fn read_nsh_settings(core_dir: &Path) -> Option<NshSettings> {
    let bytes = std::fs::read(settings_path(core_dir)).ok()?;
    serde_json::from_slice::<NshSettings>(&bytes).ok()
}

/// Resolves the jitter priority from NSH's own settings file only.
/// Missing / unreadable / unknown values fall back to latency priority.
pub fn effective_settings(core_dir: &Path) -> EffectiveSettings {
    if let Some(parsed) = read_nsh_settings(core_dir)
        .and_then(|settings| settings.jitter_priority)
        .and_then(|raw| JitterPriority::parse(&raw))
    {
        return EffectiveSettings {
            jitter_priority: parsed,
            source: "nsh-settings",
        };
    }
    EffectiveSettings {
        jitter_priority: JitterPriority::DEFAULT,
        source: "default",
    }
}

/// Persists the jitter priority into the NSH settings file, preserving other keys.
pub fn set_jitter_priority(core_dir: &Path, priority: JitterPriority) -> Result<(), String> {
    std::fs::create_dir_all(core_dir).map_err(|error| format!("创建设置目录失败：{error}"))?;
    let mut value = std::fs::read(settings_path(core_dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    if let Some(object) = value.as_object_mut() {
        object.insert(
            "jitterPriority".into(),
            serde_json::Value::String(priority.as_str().into()),
        );
    }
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
    let effective = effective_settings(&core_dir);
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
        jitter_priority: effective.jitter_priority.as_str().to_string(),
        jitter_priority_source: effective.source.to_string(),
        jitter_max_ms: effective.jitter_priority.jitter_max_ms(),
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

    #[test]
    fn priority_values_map_to_expected_caps() {
        assert_eq!(JitterPriority::DEFAULT, JitterPriority::Latency);
        assert_eq!(JitterPriority::parse("latency"), Some(JitterPriority::Latency));
        assert_eq!(
            JitterPriority::parse("stability"),
            Some(JitterPriority::Stability)
        );
        assert_eq!(JitterPriority::parse("stable"), None);
        assert_eq!(JitterPriority::Latency.jitter_max_ms(), 120);
        assert_eq!(JitterPriority::Stability.jitter_max_ms(), 250);
    }

    #[test]
    fn settings_roundtrip_preserves_unknown_keys_and_ignores_legacy_low_latency() {
        let dir = temp_dir("roundtrip");
        // 旧配置只有 lowLatency：读取时必须忽略，回落到延迟优先默认。
        std::fs::write(settings_path(&dir), br#"{"other":1,"lowLatency":true}"#).unwrap();
        let before = effective_settings(&dir);
        assert_eq!(before.jitter_priority, JitterPriority::Latency);
        assert_eq!(before.source, "default");

        set_jitter_priority(&dir, JitterPriority::Stability).unwrap();
        // Writing again over the existing file must work on Windows too.
        set_jitter_priority(&dir, JitterPriority::Latency).unwrap();
        set_jitter_priority(&dir, JitterPriority::Stability).unwrap();
        let parsed: serde_json::Value =
            serde_json::from_slice(&std::fs::read(settings_path(&dir)).unwrap()).unwrap();
        assert_eq!(parsed["jitterPriority"], "stability");
        assert_eq!(parsed["other"], 1);
        let after = effective_settings(&dir);
        assert_eq!(after.jitter_priority, JitterPriority::Stability);
        assert_eq!(after.source, "nsh-settings");
        assert_eq!(after.jitter_priority.jitter_max_ms(), 250);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_use_only_the_nsh_core_directory() {
        let root = temp_dir("own-dir");
        let core = root.join("com.gotkicry.audiolink.nsh").join("core");
        let classic = root.join("com.gotkicry.audiolink");
        std::fs::create_dir_all(&classic).unwrap();
        // A classic Tauri settings file next to the NSH directory must never
        // seed the NSH jitter priority setting.
        std::fs::write(
            classic.join("settings.json"),
            br#"{"locale":"zh-CN","lowLatency":true,"jitterPriority":"stability"}"#,
        )
        .unwrap();
        let defaults = effective_settings(&core);
        assert_eq!(defaults.jitter_priority, JitterPriority::Latency);
        assert_eq!(defaults.source, "default");
        assert_eq!(settings_path(&core), core.join("settings.json"));

        set_jitter_priority(&core, JitterPriority::Stability).unwrap();
        assert_eq!(
            settings_path(&core),
            root.join("com.gotkicry.audiolink.nsh")
                .join("core")
                .join("settings.json")
        );
        assert!(settings_path(&core).is_file());
        let after = effective_settings(&core);
        assert_eq!(after.jitter_priority, JitterPriority::Stability);
        assert_eq!(after.source, "nsh-settings");
        assert!(
            std::fs::read_to_string(classic.join("settings.json"))
                .unwrap()
                .contains("\"lowLatency\":true")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn corrupt_or_unknown_nsh_settings_fall_back_to_latency_priority() {
        let dir = temp_dir("broken");
        std::fs::write(settings_path(&dir), br#"{"jitterPriority":"stable"}"#).unwrap();
        let unknown = effective_settings(&dir);
        assert_eq!(unknown.jitter_priority, JitterPriority::Latency);
        assert_eq!(unknown.source, "default");
        std::fs::write(settings_path(&dir), br#"{"lowLatency":"yes"}"#).unwrap();
        let broken = effective_settings(&dir);
        assert_eq!(broken.jitter_priority, JitterPriority::Latency);
        assert_eq!(broken.source, "default");
        std::fs::write(settings_path(&dir), b"not json").unwrap();
        let unreadable = effective_settings(&dir);
        assert_eq!(unreadable.jitter_priority, JitterPriority::Latency);
        assert_eq!(unreadable.source, "default");
        let _ = std::fs::remove_dir_all(&dir);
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

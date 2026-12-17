//! NSH bridge settings, data locations and the update feed.
//!
//! The NSH shell uses only its own data directory
//! (`%APPDATA%\com.gotkicry.audiolink.nsh\core` on Windows) for settings and
//! identity material; it never reads or writes the classic Tauri directory.
//! Identity files are created by the engine inside the NSH directory when no
//! identity exists yet.

use std::path::{Path, PathBuf};

use audiolink_identity::{CERT_FILE_NAME, KEY_FILE_NAME, NodeIdentity};
use serde::{Deserialize, Serialize};

use crate::model::{E2eConfig, SettingsSnapshot};
use crate::paths;

/// Default production update feed. `AUDIOLINK_NSH_UPDATE_URL` overrides it
/// (used by local end-to-end verification); the owner must publish the signed
/// manifest there before a public release.
pub const DEFAULT_UPDATE_FEED_URL: &str =
    "https://github.com/GotKiCry/AudioLink/releases/download/nsh-updates/latest.json";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NshSettings {
    #[serde(default)]
    pub low_latency: bool,
}

/// Low-latency setting plus where the effective value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectiveSettings {
    pub low_latency: bool,
    pub source: &'static str,
}

pub fn settings_path(core_dir: &Path) -> PathBuf {
    core_dir.join("settings.json")
}

pub fn read_nsh_settings(core_dir: &Path) -> Option<NshSettings> {
    let bytes = std::fs::read(settings_path(core_dir)).ok()?;
    serde_json::from_slice::<NshSettings>(&bytes).ok()
}

/// Resolves the low-latency preference from NSH's own settings file only.
pub fn effective_settings(core_dir: &Path) -> EffectiveSettings {
    if let Some(settings) = read_nsh_settings(core_dir) {
        return EffectiveSettings {
            low_latency: settings.low_latency,
            source: "nsh-settings",
        };
    }
    EffectiveSettings {
        low_latency: false,
        source: "default",
    }
}

/// Persists the low-latency preference into the NSH settings file.
pub fn set_low_latency(core_dir: &Path, enabled: bool) -> Result<(), String> {
    std::fs::create_dir_all(core_dir).map_err(|error| format!("创建设置目录失败：{error}"))?;
    let mut value = std::fs::read(settings_path(core_dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    if let Some(object) = value.as_object_mut() {
        object.insert("lowLatency".into(), serde_json::Value::Bool(enabled));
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
        low_latency: effective.low_latency,
        low_latency_source: effective.source.to_string(),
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
    fn settings_roundtrip_preserves_unknown_keys() {
        let dir = temp_dir("roundtrip");
        std::fs::write(settings_path(&dir), br#"{"other":1,"lowLatency":false}"#).unwrap();
        assert!(!effective_settings(&dir).low_latency);
        assert_eq!(effective_settings(&dir).source, "nsh-settings");
        set_low_latency(&dir, true).unwrap();
        // Writing again over the existing file must work on Windows too.
        set_low_latency(&dir, false).unwrap();
        set_low_latency(&dir, true).unwrap();
        let parsed: serde_json::Value =
            serde_json::from_slice(&std::fs::read(settings_path(&dir)).unwrap()).unwrap();
        assert_eq!(parsed["lowLatency"], true);
        assert_eq!(parsed["other"], 1);
        assert!(effective_settings(&dir).low_latency);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_use_only_the_nsh_core_directory() {
        let root = temp_dir("own-dir");
        let core = root.join("com.gotkicry.audiolink.nsh").join("core");
        let classic = root.join("com.gotkicry.audiolink");
        std::fs::create_dir_all(&classic).unwrap();
        // A classic Tauri settings file next to the NSH directory must never
        // seed the NSH low-latency setting.
        std::fs::write(
            classic.join("settings.json"),
            br#"{"locale":"zh-CN","lowLatency":true,"auto_broadcast":true}"#,
        )
        .unwrap();
        let defaults = effective_settings(&core);
        assert!(!defaults.low_latency);
        assert_eq!(defaults.source, "default");
        assert_eq!(settings_path(&core), core.join("settings.json"));

        set_low_latency(&core, true).unwrap();
        assert_eq!(
            settings_path(&core),
            root.join("com.gotkicry.audiolink.nsh")
                .join("core")
                .join("settings.json")
        );
        assert!(settings_path(&core).is_file());
        let after = effective_settings(&core);
        assert!(after.low_latency);
        assert_eq!(after.source, "nsh-settings");
        assert!(
            std::fs::read_to_string(classic.join("settings.json"))
                .unwrap()
                .contains("\"lowLatency\":true")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn corrupt_nsh_settings_fall_back_to_default() {
        let dir = temp_dir("broken");
        std::fs::write(settings_path(&dir), br#"{"lowLatency":"yes"}"#).unwrap();
        let broken = effective_settings(&dir);
        assert!(!broken.low_latency);
        assert_eq!(broken.source, "default");
        std::fs::write(settings_path(&dir), b"not json").unwrap();
        let unreadable = effective_settings(&dir);
        assert!(!unreadable.low_latency);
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

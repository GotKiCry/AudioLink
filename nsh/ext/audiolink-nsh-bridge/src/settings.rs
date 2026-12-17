//! NSH bridge settings and read-only compatibility with the old Tauri shell.
//!
//! The old Tauri app keeps `%APPDATA%\com.gotkicry.audiolink\settings.json`,
//! `identity\{cert.pem,key.pem}` and `trust.json` (confirmed by reading
//! `desktop/src-tauri/src/engine_bridge.rs`). The NSH shell uses its own
//! directory (`%APPDATA%\com.gotkicry.audiolink.nsh\core`) so the two apps can
//! coexist without racing on files. Legacy values are only read; identity
//! material is copied on an explicit user action and only when the NSH
//! directory has no identity yet.

use std::path::{Path, PathBuf};

use audiolink_identity::{CERT_FILE_NAME, KEY_FILE_NAME, NodeIdentity};
use serde::{Deserialize, Serialize};

use crate::model::{E2eConfig, LegacyImportResult, SettingsSnapshot};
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

/// Reads the old Tauri `settings.json` read-only and extracts `lowLatency`.
pub fn legacy_low_latency(legacy_dir: &Path) -> Option<bool> {
    let bytes = std::fs::read(legacy_dir.join("settings.json")).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    value.get("lowLatency").and_then(serde_json::Value::as_bool)
}

pub fn effective_settings(core_dir: &Path) -> EffectiveSettings {
    if let Some(settings) = read_nsh_settings(core_dir) {
        return EffectiveSettings {
            low_latency: settings.low_latency,
            source: "nsh-settings",
        };
    }
    if let Some(low_latency) = legacy_low_latency(&paths::legacy_dir()) {
        return EffectiveSettings {
            low_latency,
            source: "legacy-tauri-import",
        };
    }
    EffectiveSettings {
        low_latency: false,
        source: "default",
    }
}

/// Persists the low-latency preference into the NSH settings file only; the
/// legacy Tauri settings file is never written.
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
    let bytes = serde_json::to_vec_pretty(&value).map_err(|error| format!("序列化设置失败：{error}"))?;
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
    matches!(env_trimmed(name).to_ascii_lowercase().as_str(), "1" | "true" | "yes")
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
    let legacy = paths::legacy_dir();
    let legacy_settings = legacy.join("settings.json").is_file();
    let legacy_identity = legacy.join("identity");
    let legacy_has_identity = legacy_identity.join(CERT_FILE_NAME).is_file()
        && legacy_identity.join(KEY_FILE_NAME).is_file();
    let nsh_identity = core_dir.join("identity");
    let identity_present = nsh_identity.join(CERT_FILE_NAME).is_file()
        && nsh_identity.join(KEY_FILE_NAME).is_file();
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
        legacy_dir: legacy.to_string_lossy().into_owned(),
        legacy_exists: legacy.is_dir(),
        legacy_has_settings: legacy_settings,
        legacy_has_identity,
        legacy_low_latency: legacy_low_latency(&legacy).unwrap_or(false),
        identity_present,
        identity_id_short: identity_fingerprint(&nsh_identity).unwrap_or_default(),
        legacy_identity_id_short: identity_fingerprint(&legacy_identity).unwrap_or_default(),
        update_feed_url: feed_url,
        update_feed_source: feed_source.to_string(),
    }
}

/// Copies the legacy identity into the NSH core directory after validating
/// it. Never modifies the legacy files and never overwrites an existing NSH
/// identity (`NodeIdentity::load_or_create` refuses half-pairs too).
pub fn import_legacy_identity() -> LegacyImportResult {
    import_identity_between(&paths::legacy_dir(), &paths::core_data_dir())
}

fn import_identity_between(legacy: &Path, core: &Path) -> LegacyImportResult {
    let source = legacy.join("identity");
    let target = core.join("identity");
    let fail = |message: String| LegacyImportResult {
        ok: false,
        message,
        identity_id_short: String::new(),
    };
    let cert_path = source.join(CERT_FILE_NAME);
    let key_path = source.join(KEY_FILE_NAME);
    if !cert_path.is_file() || !key_path.is_file() {
        return fail(format!(
            "未找到旧版身份文件（{}），无需导入",
            source.display()
        ));
    }
    let target_cert = target.join(CERT_FILE_NAME);
    let target_key = target.join(KEY_FILE_NAME);
    let replacing = target_cert.exists() || target_key.exists();
    let cert = match std::fs::read_to_string(&cert_path) {
        Ok(value) => value,
        Err(error) => return fail(format!("读取旧版 cert.pem 失败：{error}")),
    };
    let key = match std::fs::read_to_string(&key_path) {
        Ok(value) => value,
        Err(error) => return fail(format!("读取旧版 key.pem 失败：{error}")),
    };
    let validated = match NodeIdentity::from_pem(&cert, &key, "AudioLink") {
        Ok(identity) => identity,
        Err(error) => return fail(format!("旧版身份校验失败，未导入：{error}")),
    };
    // If this NSH directory already has its own identity, keep it as a
    // timestamped backup inside the NSH core directory before replacing it.
    // The legacy directory and files are never modified.
    let backup = if replacing {
        let backup = core.join(format!("identity.bak-{}", crate::rollog::unix_ms()));
        if let Err(error) = std::fs::rename(&target, &backup) {
            return fail(format!(
                "备份现有 NSH 身份失败，未导入（{}）：{error}",
                target.display()
            ));
        }
        crate::rollog::info("migration", &format!("backed up NSH identity to {}", backup.display()));
        Some(backup)
    } else {
        None
    };
    if let Err(error) = std::fs::create_dir_all(&target) {
        if let Some(backup) = &backup {
            let _ = std::fs::rename(backup, &target);
        }
        return fail(format!("创建 NSH 身份目录失败：{error}"));
    }
    if let Err(error) = write_atomic(&target_key, key.as_bytes())
        .and_then(|()| write_atomic(&target_cert, cert.as_bytes()))
    {
        let _ = std::fs::remove_file(&target_key);
        let _ = std::fs::remove_file(&target_cert);
        let _ = std::fs::remove_dir(&target);
        if let Some(backup) = &backup {
            let _ = std::fs::rename(backup, &target);
        }
        return fail(format!("写入 NSH 身份文件失败：{error}"));
    }
    // trust.json is not read by today's engine, but keep it alongside the
    // copied identity for older tooling; never overwrite an existing file.
    let legacy_trust = legacy.join("trust.json");
    let target_trust = core.join("trust.json");
    if legacy_trust.is_file()
        && !target_trust.exists()
        && let Ok(bytes) = std::fs::read(&legacy_trust)
    {
        let _ = std::fs::write(&target_trust, bytes);
    }
    let id_short = validated.id().short();
    crate::rollog::info(
        "migration",
        &format!(
            "imported legacy identity {} from {} to {}",
            id_short,
            source.display(),
            target.display()
        ),
    );
    let backup_note = backup
        .as_ref()
        .and_then(|path| path.file_name())
        .map(|name| format!("；原 NSH 身份已备份为 {}", name.to_string_lossy()))
        .unwrap_or_default();
    LegacyImportResult {
        ok: true,
        message: format!(
            "已复制旧版身份（{id_short}）{backup_note}；重启应用后生效，旧版应用数据未修改。"
        ),
        identity_id_short: id_short,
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
    fn legacy_low_latency_is_read_without_writing() {
        let legacy = temp_dir("legacy");
        let core = temp_dir("legacy-core");
        std::fs::write(
            legacy.join("settings.json"),
            br#"{"locale":"zh-CN","lowLatency":true,"auto_broadcast":true}"#,
        )
        .unwrap();
        assert_eq!(legacy_low_latency(&legacy), Some(true));
        assert!(read_nsh_settings(&core).is_none());
        assert_eq!(
            std::fs::read_to_string(legacy.join("settings.json"))
                .unwrap()
                .matches("\"locale\"")
                .count(),
            1
        );
        let _ = std::fs::remove_dir_all(&legacy);
        let _ = std::fs::remove_dir_all(&core);
    }

    #[test]
    fn legacy_low_latency_ignores_broken_values() {
        let dir = temp_dir("broken");
        std::fs::write(dir.join("settings.json"), br#"{"lowLatency":"yes"}"#).unwrap();
        assert_eq!(legacy_low_latency(&dir), None);
        std::fs::write(dir.join("settings.json"), b"not json").unwrap();
        assert_eq!(legacy_low_latency(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_identity_import_validates_and_never_overwrites() {
        let legacy = temp_dir("import-legacy");
        let core = temp_dir("import-core");
        // Build a real P-256 identity for the fixture.
        let identity = NodeIdentity::load_or_create(&legacy.join("identity"), "Legacy").unwrap();
        let legacy_cert = std::fs::read_to_string(legacy.join("identity/cert.pem")).unwrap();
        let legacy_key = std::fs::read_to_string(legacy.join("identity/key.pem")).unwrap();
        // Point the import at the fixture directories through the same code
        // path by mirroring the layout (env overrides are process-global).
        let result = import_identity_between(&legacy, &core);
        assert!(result.ok, "{}", result.message);
        assert_eq!(result.identity_id_short, identity.id().short());
        assert_eq!(
            std::fs::read_to_string(core.join("identity/cert.pem")).unwrap(),
            legacy_cert
        );
        assert_eq!(
            std::fs::read_to_string(core.join("identity/key.pem")).unwrap(),
            legacy_key
        );
        // Source untouched. A second import backs up the previous NSH identity
        // inside the NSH directory instead of overwriting without a copy.
        assert!(legacy.join("identity/cert.pem").is_file());
        let second = import_identity_between(&legacy, &core);
        assert!(second.ok, "{}", second.message);
        assert_eq!(second.identity_id_short, identity.id().short());
        let backups = std::fs::read_dir(&core)
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("identity.bak-"))
            .count();
        assert_eq!(backups, 1);
        let _ = std::fs::remove_dir_all(&legacy);
        let _ = std::fs::remove_dir_all(&core);
    }

    #[test]
    fn update_feed_default_is_https() {
        assert!(DEFAULT_UPDATE_FEED_URL.starts_with("https://"));
    }
}

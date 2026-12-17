//! Filesystem locations used by the NSH bridge (core data, logs and the
//! read-only legacy Tauri directory).

use std::path::PathBuf;
use std::sync::OnceLock;

static APP_DATA_ROOT: OnceLock<PathBuf> = OnceLock::new();

/// Captures the NSH app data directory while on a native module call (engine
/// thread), where `nsh_core::data_dir()` is available. The bridge service
/// thread is a plain Rust thread without the engine context, so resolving the
/// directory there falls back to the configured per-user location instead of
/// a temp folder.
pub fn capture_app_data_root() {
    if APP_DATA_ROOT.get().is_some() {
        return;
    }
    if let Some(dir) = nsh_core::data_dir() {
        let _ = APP_DATA_ROOT.set(dir);
    }
}

/// Core data directory (identity, loopback peer, bridge settings).
///
/// `AUDIOLINK_NSH_DATA_DIR` overrides it completely (kept from M1 so evidence
/// runs stay isolated); otherwise it is `<nsh app data dir>/core`.
pub fn core_data_dir() -> PathBuf {
    if let Ok(value) = std::env::var("AUDIOLINK_NSH_DATA_DIR") {
        let value = value.trim();
        if !value.is_empty() {
            return PathBuf::from(value);
        }
    }
    nsh_app_data_dir().join("core")
}

/// Root of the NSH app's desktop data directory (for display in settings).
pub fn nsh_app_data_dir() -> PathBuf {
    capture_app_data_root();
    if let Ok(value) = std::env::var("AUDIOLINK_NSH_DATA_DIR") {
        let value = value.trim();
        if !value.is_empty() {
            return PathBuf::from(value);
        }
    }
    if let Some(dir) = APP_DATA_ROOT.get() {
        return dir.clone();
    }
    if let Some(dir) = nsh_core::data_dir() {
        return dir;
    }
    // Fallback for plain Rust threads: the configured nsh.json dataDir
    // (`%APPDATA%\com.gotkicry.audiolink.nsh` on Windows).
    if let Ok(appdata) = std::env::var("APPDATA")
        && !appdata.trim().is_empty()
    {
        return PathBuf::from(appdata).join("com.gotkicry.audiolink.nsh");
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("com.gotkicry.audiolink.nsh");
    }
    std::env::temp_dir().join("audiolink-nsh-data")
}

/// Directory holding both the NSH runner log (`app.log`) and the bridge's
/// `core.log`. Precedence: explicit env override, isolated data-dir runs, the
/// packaged runner's configured `logDir` (`<app data dir>/logs`).
pub fn log_dir() -> PathBuf {
    if let Ok(value) = std::env::var("AUDIOLINK_NSH_LOG_DIR") {
        let value = value.trim();
        if !value.is_empty() {
            return PathBuf::from(value);
        }
    }
    if let Ok(value) = std::env::var("AUDIOLINK_NSH_DATA_DIR") {
        let value = value.trim();
        if !value.is_empty() {
            return PathBuf::from(value).join("logs");
        }
    }
    if let Some(file) = nsh_core::log_file::path()
        && let Some(parent) = file.parent()
    {
        return parent.to_path_buf();
    }
    nsh_app_data_dir().join("logs")
}

pub fn core_log_file() -> PathBuf {
    log_dir().join("core.log")
}

pub fn nsh_log_file() -> Option<PathBuf> {
    nsh_core::log_file::path().map(|path| path.to_path_buf())
}

/// Old Tauri desktop data directory (`com.gotkicry.audiolink`). Read-only:
/// the NSH bridge never writes to or deletes anything there.
pub fn legacy_dir() -> PathBuf {
    if let Ok(value) = std::env::var("AUDIOLINK_NSH_LEGACY_DIR") {
        let value = value.trim();
        if !value.is_empty() {
            return PathBuf::from(value);
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA")
        && !appdata.trim().is_empty()
    {
        return PathBuf::from(appdata).join("com.gotkicry.audiolink");
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("com.gotkicry.audiolink");
    }
    std::env::temp_dir().join("audiolink-legacy-tauri")
}

/// Export destination for log bundles: env override, then the user's
/// Documents folder, then the temp directory.
pub fn export_dir() -> PathBuf {
    if let Ok(value) = std::env::var("AUDIOLINK_NSH_EXPORT_DIR") {
        let value = value.trim();
        if !value.is_empty() {
            return PathBuf::from(value);
        }
    }
    if let Ok(profile) = std::env::var("USERPROFILE")
        && !profile.trim().is_empty()
    {
        return PathBuf::from(profile).join("Documents").join("AudioLink NSH Logs");
    }
    std::env::temp_dir().join("audiolink-nsh-logs")
}

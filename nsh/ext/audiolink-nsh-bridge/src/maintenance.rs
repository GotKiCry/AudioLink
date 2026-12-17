//! Safe cleanup of NSH updater backups left in the install directory.
//!
//! On Windows the NSH updater cannot delete the running old executable while
//! replacing it; it renames the old copy to
//! `.nsh-updater-old-<pid>-AudioLink NSH.exe` and leaves it for the next run
//! (`Installation::remove_leftovers` in `nsh-updater`). NSH 0.10.0 only runs
//! that cleanup inside `checkForUpdate`, so an installed app that never checks
//! for updates again (or is uninstalled) keeps the ~37 MB backup forever. We
//! remove only files matching our own exact backup name in the running
//! executable's directory; every other file, and anything that is still
//! locked, is left untouched.

use std::fs;
use std::path::{Path, PathBuf};

/// Installed Windows executable name used in updater backup names.
pub const APP_EXE_NAME: &str = "AudioLink NSH.exe";
const OLD_PREFIX: &str = ".nsh-updater-old-";

/// Whether `name` is an NSH updater backup of `exe_name`:
/// `.nsh-updater-old-<decimal pid>-<exe_name>`.
#[must_use]
pub fn is_old_updater_backup(name: &str, exe_name: &str) -> bool {
    let Some(rest) = name.strip_prefix(OLD_PREFIX) else {
        return false;
    };
    let Some((pid, tail)) = rest.split_once('-') else {
        return false;
    };
    !pid.is_empty()
        && pid.bytes().all(|byte| byte.is_ascii_digit())
        && tail.eq_ignore_ascii_case(exe_name)
}

/// Removes matching backup files directly inside `dir`.
///
/// Only regular files are considered (no directories or symlinks), and a file
/// that cannot be removed (still locked by a live process) is silently kept
/// for the next launch.
pub fn cleanup_updater_backups_in(dir: &Path, exe_name: &str) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut removed = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !is_old_updater_backup(name, exe_name) {
            continue;
        }
        let path = entry.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        if fs::remove_file(&path).is_ok() {
            removed.push(path);
        }
    }
    removed.sort();
    removed
}

/// Startup-safe cleanup for the installed NSH app.
///
/// Only acts when the running executable is `AudioLink NSH.exe`, so dev and
/// test runners never scan their own output directory.
pub fn cleanup_updater_backups() -> Vec<PathBuf> {
    let Ok(exe) = std::env::current_exe() else {
        return Vec::new();
    };
    let Some(name) = exe.file_name().and_then(|name| name.to_str()) else {
        return Vec::new();
    };
    if !name.eq_ignore_ascii_case(APP_EXE_NAME) {
        return Vec::new();
    }
    let Some(dir) = exe.parent() else {
        return Vec::new();
    };
    cleanup_updater_backups_in(dir, APP_EXE_NAME)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn matches_only_exact_updater_backup_names() {
        assert!(is_old_updater_backup(
            ".nsh-updater-old-1234-AudioLink NSH.exe",
            APP_EXE_NAME
        ));
        assert!(is_old_updater_backup(
            ".nsh-updater-old-0-audiolink nsh.exe",
            APP_EXE_NAME
        ));
        // Non-numeric or missing pid must not be treated as our backup.
        assert!(!is_old_updater_backup(
            ".nsh-updater-old-abc-AudioLink NSH.exe",
            APP_EXE_NAME
        ));
        assert!(!is_old_updater_backup(
            ".nsh-updater-old--AudioLink NSH.exe",
            APP_EXE_NAME
        ));
        // Another executable or a staged directory is never ours.
        assert!(!is_old_updater_backup(
            ".nsh-updater-old-1234-other.exe",
            APP_EXE_NAME
        ));
        assert!(!is_old_updater_backup(
            ".nsh-updater-staged-1234.1-AudioLink NSH",
            APP_EXE_NAME
        ));
        assert!(!is_old_updater_backup("AudioLink NSH.exe", APP_EXE_NAME));
    }

    #[test]
    fn cleanup_removes_only_our_stale_backup_file() {
        let dir = std::env::temp_dir().join(format!(
            "audiolink-nsh-updater-cleanup-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let stale = dir.join(".nsh-updater-old-4242-AudioLink NSH.exe");
        let other_exe = dir.join(".nsh-updater-old-4242-other.exe");
        let bad_pid = dir.join(".nsh-updater-old-abc-AudioLink NSH.exe");
        let current = dir.join("AudioLink NSH.exe");
        let unrelated = dir.join("settings.json");
        let staged_dir = dir.join(".nsh-updater-old-4242-AudioLink NSH.exe.d");
        for file in [&stale, &other_exe, &bad_pid, &current, &unrelated] {
            fs::write(file, b"test").unwrap();
        }
        fs::create_dir_all(&staged_dir).unwrap();

        let removed = cleanup_updater_backups_in(&dir, APP_EXE_NAME);
        assert_eq!(removed, vec![stale.clone()]);
        assert!(!stale.exists(), "stale updater backup must be removed");
        assert!(other_exe.exists(), "another app's backup must be kept");
        assert!(bad_pid.exists(), "non-pid names must be kept");
        assert!(current.exists(), "running executable must be kept");
        assert!(unrelated.exists(), "unrelated files must be kept");
        assert!(staged_dir.exists(), "directories must be kept");

        let _ = fs::remove_dir_all(&dir);
    }
}

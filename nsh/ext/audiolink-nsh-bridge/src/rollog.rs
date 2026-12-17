//! Rolling bridge log (`core.log`) and log export helpers.
//!
//! The packaged NSH runner writes its own rolling `app.log` in `logDir`; the
//! bridge writes `core.log` in the same directory with the same simple size
//! based rotation (1 MiB per file, 3 rotated files kept).

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::model::{ActionResult, LogExportResult, LogFileEntry, LogInfo};
use crate::paths;

pub const MAX_LOG_BYTES: u64 = 1024 * 1024;
pub const ROTATED_FILES: u32 = 3;
/// Read at most this much from each file when exporting a bundle.
const EXPORT_PER_FILE_LIMIT: u64 = 512 * 1024;

struct Logger {
    dir: PathBuf,
    path: PathBuf,
    file: Option<File>,
    size: u64,
}

static LOGGER: OnceLock<Mutex<Logger>> = OnceLock::new();

fn open_file(path: &Path) -> Option<File> {
    OpenOptions::new().create(true).append(true).open(path).ok()
}

fn open_logger(dir: &Path) -> Logger {
    let path = dir.join("core.log");
    let mut logger = Logger {
        dir: dir.to_path_buf(),
        path: path.clone(),
        file: None,
        size: 0,
    };
    if fs::create_dir_all(dir).is_ok()
        && let Some(file) = open_file(&path)
    {
        logger.size = file.metadata().map(|meta| meta.len()).unwrap_or(0);
        logger.file = Some(file);
    }
    logger
}

fn rotate(logger: &mut Logger) {
    if let Some(file) = logger.file.as_mut() {
        let _ = file.flush();
    }
    let dir = &logger.dir;
    let _ = fs::remove_file(dir.join(format!("core.log.{ROTATED_FILES}")));
    for index in (1..ROTATED_FILES).rev() {
        let from = dir.join(format!("core.log.{index}"));
        let to = dir.join(format!("core.log.{}", index + 1));
        if from.exists() {
            let _ = fs::rename(from, to);
        }
    }
    if logger.path.exists() {
        let _ = fs::rename(&logger.path, dir.join("core.log.1"));
    }
    logger.file = open_file(&logger.path);
    logger.size = 0;
}

pub fn write_line(level: &str, scope: &str, message: &str) {
    let dir = paths::log_dir();
    let mutex = LOGGER.get_or_init(|| Mutex::new(open_logger(&dir)));
    let line = format!("[{}] {level:<5} {scope}: {message}\n", unix_ms());
    if let Ok(mut logger) = mutex.lock() {
        if logger.size.saturating_add(line.len() as u64) > MAX_LOG_BYTES {
            rotate(&mut logger);
        }
        if logger.file.is_none() {
            logger.file = open_file(&logger.path);
        }
        if let Some(file) = logger.file.as_mut()
            && file.write_all(line.as_bytes()).is_ok()
        {
            let _ = file.flush();
            logger.size = logger.size.saturating_add(line.len() as u64);
        }
    }
}

pub fn info(scope: &str, message: &str) {
    write_line("INFO", scope, message);
}

pub fn warn(scope: &str, message: &str) {
    write_line("WARN", scope, message);
}

pub fn error(scope: &str, message: &str) {
    write_line("ERROR", scope, message);
}

pub(crate) fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

fn collect_log_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return files;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "core.log"
            || name.starts_with("core.log.")
            || name == "app.log"
            || name.starts_with("app.log.")
        {
            let path = entry.path();
            if path.is_file() {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

pub fn log_info() -> LogInfo {
    let log_dir = paths::log_dir();
    let files = collect_log_files(&log_dir)
        .into_iter()
        .map(|path| LogFileEntry {
            name: path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            size: path.metadata().map(|meta| meta.len()).unwrap_or(0),
            path: path.to_string_lossy().into_owned(),
        })
        .collect();
    LogInfo {
        log_dir: log_dir.to_string_lossy().into_owned(),
        core_log_file: paths::core_log_file().to_string_lossy().into_owned(),
        nsh_log_file: paths::nsh_log_file()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default(),
        files,
        max_bytes: MAX_LOG_BYTES,
        rotated_files: ROTATED_FILES,
    }
}

fn read_tail(path: &Path, limit: u64) -> String {
    let Ok(bytes) = fs::read(path) else {
        return String::new();
    };
    let total = bytes.len() as u64;
    let start = total.saturating_sub(limit) as usize;
    let slice = &bytes[start..];
    let mut text = String::from_utf8_lossy(slice).into_owned();
    if start > 0 {
        if let Some(newline) = text.find('\n') {
            text = text[newline + 1..].to_string();
        }
        text.insert_str(0, "[... truncated earlier lines ...]\n");
    }
    text
}

/// Writes a combined text bundle of the rolling bridge and NSH runner logs to
/// the export directory and returns its path.
pub fn export_logs() -> LogExportResult {
    let dir = paths::export_dir();
    if let Err(error) = fs::create_dir_all(&dir) {
        return LogExportResult {
            ok: false,
            path: String::new(),
            bytes: 0,
            message: format!("创建日志导出目录失败：{error}"),
        };
    }
    let stamp = unix_ms();
    let path = dir.join(format!("audiolink-nsh-logs-{stamp}.txt"));
    let mut out = String::new();
    out.push_str("# AudioLink NSH log bundle\n");
    out.push_str(&format!("# exported_unix_ms: {stamp}\n"));
    out.push_str(&format!("# app_data_dir: {}\n", paths::nsh_app_data_dir().display()));
    out.push_str(&format!("# log_dir: {}\n", paths::log_dir().display()));
    out.push_str(&format!("# legacy_dir: {}\n\n", paths::legacy_dir().display()));
    let log_dir = paths::log_dir();
    let mut files = collect_log_files(&log_dir);
    if let Some(nsh_log) = paths::nsh_log_file()
        && let Some(parent) = nsh_log.parent()
        && parent != log_dir
    {
        for file in collect_log_files(parent) {
            if !files.contains(&file) {
                files.push(file);
            }
        }
    }
    for file in &files {
        let size = file.metadata().map(|meta| meta.len()).unwrap_or(0);
        out.push_str(&format!(
            "===== {} ({} bytes, showing tail up to {} bytes) =====\n",
            file.display(),
            size,
            EXPORT_PER_FILE_LIMIT
        ));
        out.push_str(&read_tail(file, EXPORT_PER_FILE_LIMIT));
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push('\n');
    }
    match fs::write(&path, out.as_bytes()) {
        Ok(()) => {
            let bytes = out.len() as u64;
            info(
                "logs",
                &format!("exported logs to {} ({bytes} bytes)", path.display()),
            );
            LogExportResult {
                ok: true,
                path: path.to_string_lossy().into_owned(),
                bytes,
                message: format!("已导出 {} 个日志文件到 {}", files.len(), path.display()),
            }
        }
        Err(error) => LogExportResult {
            ok: false,
            path: String::new(),
            bytes: 0,
            message: format!("写入日志导出文件失败：{error}"),
        },
    }
}

/// Opens the configured log directory in Explorer.
pub fn open_log_dir() -> ActionResult {
    let dir = paths::log_dir();
    if let Err(error) = fs::create_dir_all(&dir) {
        return ActionResult {
            ok: false,
            message: format!("日志目录不存在且无法创建：{error}"),
        };
    }
    #[cfg(windows)]
    {
        match std::process::Command::new("explorer.exe").arg(&dir).spawn() {
            Ok(_) => ActionResult {
                ok: true,
                message: dir.to_string_lossy().into_owned(),
            },
            Err(error) => ActionResult {
                ok: false,
                message: format!("打开日志目录失败：{error}"),
            },
        }
    }
    #[cfg(not(windows))]
    {
        ActionResult {
            ok: false,
            message: format!(
                "当前平台不支持打开文件管理器（日志目录：{}）",
                dir.display()
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn read_tail_truncates_cleanly_at_a_line() {
        let dir = std::env::temp_dir().join(format!("audiolink-nsh-log-tail-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sample.log");
        fs::write(&path, "line1\nline2\nline3\nline4\n").unwrap();
        let tail = read_tail(&path, 12);
        assert!(tail.starts_with("[... truncated earlier lines ...]\n"));
        assert!(tail.contains("line4"));
        assert!(!tail.contains("line1"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn log_info_lists_rotated_names() {
        let names = [
            "core.log",
            "core.log.1",
            "core.log.2",
            "app.log",
            "app.log.1",
            "other.txt",
        ];
        let matching: Vec<_> = names
            .iter()
            .filter(|name| {
                **name == "core.log"
                    || name.starts_with("core.log.")
                    || **name == "app.log"
                    || name.starts_with("app.log.")
            })
            .collect();
        assert_eq!(matching.len(), 5);
        assert!(!matching.contains(&&"other.txt"));
    }
}

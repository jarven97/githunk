//! Application-wide structured execution log with duration tracking.
//!
//! Unlike [`crate::oplog`], which records repository-scoped Git commands,
//! `app_log` captures application lifecycle events, async operation timings
//! (snapshot, history, diff, shell environment, refreshes, user commands),
//! and Rust `log` records across the whole application.
//!
//! When disk logging is enabled via [`crate::oplog::enable`], entries are
//! written directly to the daily log file without keeping an in-memory history
//! cache and are streamed back on demand via [`entries`].

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

const FALLBACK_MEMORY_LIMIT: usize = 2000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppLogLevel {
    Info,
    Warn,
    Error,
}

impl AppLogLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }

    pub fn is_alert(self) -> bool {
        matches!(self, Self::Warn | Self::Error)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppLogEntry {
    pub id: u64,
    pub timestamp: String,
    pub level: AppLogLevel,
    pub category: &'static str,
    pub action: String,
    pub detail: String,
    pub duration_ms: Option<u128>,
}

static FALLBACK_MEMORY: OnceLock<Mutex<VecDeque<AppLogEntry>>> = OnceLock::new();
static CLEARED_BEFORE: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static REVISION: AtomicU64 = AtomicU64::new(0);

fn fallback_buffer() -> &'static Mutex<VecDeque<AppLogEntry>> {
    FALLBACK_MEMORY.get_or_init(|| Mutex::new(VecDeque::new()))
}

fn cleared_before() -> &'static Mutex<Option<String>> {
    CLEARED_BEFORE.get_or_init(|| Mutex::new(None))
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

fn now() -> String {
    chrono::Local::now()
        .format("%Y-%m-%d %H:%M:%S%.3f %z")
        .to_string()
}

fn escape_single_line(text: &str) -> String {
    text.replace('\r', "")
        .replace('\n', "\\n")
        .trim()
        .to_owned()
}

pub fn revision() -> u64 {
    REVISION.load(Ordering::Acquire)
}

pub(crate) fn bump_revision() {
    REVISION.fetch_add(1, Ordering::Release);
}

/// Streams application log entries directly from disk when disk logging is
/// enabled, or returns the in-memory fallback buffer in test environments.
pub fn entries() -> Vec<AppLogEntry> {
    if let Some(directory) = crate::oplog::log_directory() {
        return stream_entries_from_disk(&directory);
    }
    lock(fallback_buffer()).iter().cloned().collect()
}

/// Clears the current App Log view. When disk logging is enabled, records a
/// watermark timestamp so older on-disk entries are hidden from the Console
/// while remaining preserved on disk until cleared in Settings.
pub fn clear() {
    {
        let mut guard = lock(fallback_buffer());
        guard.clear();
    }
    if crate::oplog::log_directory().is_some() {
        *lock(cleared_before()) = Some(now());
    }
    REVISION.fetch_add(1, Ordering::Release);
}

/// Releases any fallback in-memory buffer and resets the view watermark when
/// disk logs are deleted.
pub(crate) fn reset_after_disk_clear() {
    lock(fallback_buffer()).clear();
    *lock(cleared_before()) = None;
    REVISION.fetch_add(1, Ordering::Release);
}

pub fn format_entry(entry: &AppLogEntry) -> String {
    let mut line = format!(
        "{} [app][{}][{}] {}",
        entry.timestamp,
        entry.level.as_str(),
        entry.category,
        entry.action
    );
    if let Some(duration_ms) = entry.duration_ms {
        line.push_str(&format!(" ({duration_ms}ms)"));
    }
    if !entry.detail.is_empty() {
        line.push(' ');
        line.push_str(&entry.detail);
    }
    line
}

pub fn record(
    level: AppLogLevel,
    category: &'static str,
    action: impl Into<String>,
    detail: impl Into<String>,
    duration_ms: Option<u128>,
) {
    let action_raw = action.into();
    let detail_raw = detail.into();
    let action_escaped = escape_single_line(&action_raw);
    let detail_escaped = escape_single_line(&detail_raw);
    let disk_line = {
        let mut line = format!("[app][{}][{}] {}", level.as_str(), category, action_escaped);
        if let Some(ms) = duration_ms {
            line.push_str(&format!(" ({ms}ms)"));
        }
        if !detail_escaped.is_empty() {
            line.push(' ');
            line.push_str(&detail_escaped);
        }
        line
    };
    if crate::oplog::append_line(&disk_line) {
        REVISION.fetch_add(1, Ordering::Release);
        return;
    }

    let entry = AppLogEntry {
        id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
        timestamp: now(),
        level,
        category,
        action: action_escaped,
        detail: detail_escaped.replace("\\n", "\n"),
        duration_ms,
    };
    let mut guard = lock(fallback_buffer());
    if guard.len() >= FALLBACK_MEMORY_LIMIT {
        guard.pop_front();
    }
    guard.push_back(entry);
    REVISION.fetch_add(1, Ordering::Release);
}

fn intern_category(cat: &str) -> &'static str {
    match cat {
        "app" => "app",
        "repo" => "repo",
        "git" => "git",
        "history" => "history",
        "diff" => "diff",
        "update" => "update",
        "terminal" => "terminal",
        "settings" => "settings",
        "env" => "env",
        "watcher" => "watcher",
        "command" => "command",
        "activity" => "activity",
        "ui" => "ui",
        _ => "app",
    }
}

fn stream_entries_from_disk(directory: &Path) -> Vec<AppLogEntry> {
    let files = crate::oplog::sorted_log_files(directory);
    if files.is_empty() {
        return Vec::new();
    }
    let watermark = lock(cleared_before()).clone();
    let mut results = Vec::new();
    for (file_idx, path) in files.iter().enumerate() {
        let Ok(file) = File::open(path) else {
            continue;
        };
        let reader = BufReader::new(file);
        for (line_idx, line) in reader.lines().enumerate() {
            let Ok(line) = line else {
                continue;
            };
            let Some((timestamp, rest)) = crate::oplog::split_timestamp_prefix(&line) else {
                continue;
            };
            if let Some(ref wm) = watermark
                && timestamp.as_str() <= wm.as_str()
            {
                continue;
            }
            let id = ((file_idx as u64 + 1) << 32) | (line_idx as u64 + 1);
            if let Some(entry) = parse_disk_line(id, timestamp, rest) {
                results.push(entry);
            }
        }
    }
    results
}

pub(crate) fn parse_disk_line(id: u64, timestamp: String, rest: &str) -> Option<AppLogEntry> {
    let after_app = rest.strip_prefix("[app][")?;
    let (level_str, after_level) = after_app.split_once("][")?;
    let (cat_str, body) = after_level.split_once("] ")?;
    let level = match level_str {
        "WARN" => AppLogLevel::Warn,
        "ERROR" => AppLogLevel::Error,
        _ => AppLogLevel::Info,
    };
    let category = intern_category(cat_str);

    // Format: `<action> (<ms>ms) <detail>` or `<action> <detail>` or `<action>`
    let (action, remainder) = match body.split_once(' ') {
        Some((a, r)) => (a.to_owned(), r),
        None => (body.to_owned(), ""),
    };
    let (duration_ms, detail) = if let Some(after_paren) = remainder.strip_prefix('(') {
        if let Some((ms_str, rest_detail)) = after_paren.split_once("ms)") {
            if let Ok(ms) = ms_str.parse::<u128>() {
                (Some(ms), rest_detail.trim_start().replace("\\n", "\n"))
            } else {
                (None, remainder.replace("\\n", "\n"))
            }
        } else {
            (None, remainder.replace("\\n", "\n"))
        }
    } else {
        (None, remainder.replace("\\n", "\n"))
    };

    Some(AppLogEntry {
        id,
        timestamp,
        level,
        category,
        action,
        detail,
        duration_ms,
    })
}

pub fn info(category: &'static str, action: impl Into<String>, detail: impl Into<String>) {
    record(AppLogLevel::Info, category, action, detail, None);
}

pub fn warn(category: &'static str, action: impl Into<String>, detail: impl Into<String>) {
    record(AppLogLevel::Warn, category, action, detail, None);
}

pub fn error(category: &'static str, action: impl Into<String>, detail: impl Into<String>) {
    record(AppLogLevel::Error, category, action, detail, None);
}

pub fn timed(
    category: &'static str,
    action: impl Into<String>,
    detail: impl Into<String>,
    started: Instant,
) {
    record(
        AppLogLevel::Info,
        category,
        action,
        detail,
        Some(started.elapsed().as_millis()),
    );
}

pub fn timed_level(
    level: AppLogLevel,
    category: &'static str,
    action: impl Into<String>,
    detail: impl Into<String>,
    started: Instant,
) {
    record(
        level,
        category,
        action,
        detail,
        Some(started.elapsed().as_millis()),
    );
}

struct AppLogger;

fn category_for_target(target: &str) -> &'static str {
    if target.contains("updater") || target.contains("update_view") {
        "update"
    } else if target.contains("terminal") {
        "terminal"
    } else if target.contains("settings") {
        "settings"
    } else if target.contains("shell_environment") {
        "env"
    } else if target.contains("watcher") {
        "watcher"
    } else if target.contains("git_core") {
        "git"
    } else {
        "app"
    }
}

impl log::Log for AppLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        let target = metadata.target();
        let own_crate = target.starts_with("githunk");
        if own_crate {
            metadata.level() <= log::Level::Info
        } else {
            metadata.level() <= log::Level::Warn
        }
    }

    fn log(&self, record_msg: &log::Record<'_>) {
        if !self.enabled(record_msg.metadata()) {
            return;
        }
        let level = match record_msg.level() {
            log::Level::Error => AppLogLevel::Error,
            log::Level::Warn => AppLogLevel::Warn,
            _ => AppLogLevel::Info,
        };
        let category = category_for_target(record_msg.target());
        let text = record_msg.args().to_string();
        record(level, category, "log", text, None);
    }

    fn flush(&self) {}
}

static LOGGER: AppLogger = AppLogger;

pub fn install_logger() {
    let _ = log::set_logger(&LOGGER);
    log::set_max_level(log::LevelFilter::Info);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_formats_filters_and_clears_app_log_entries() {
        let marker = "app-log-test-marker-unique";
        let started = Instant::now();
        info("repo", "open-repo", format!("{marker} ok"));
        timed("history", "load-history", format!("{marker} page"), started);
        warn("update", "check-update", format!("{marker} warn"));
        error("diff", "load-diff", format!("{marker} err"));

        let list = entries();
        let ours: Vec<&AppLogEntry> = list
            .iter()
            .filter(|entry| entry.detail.contains(marker))
            .collect();
        assert_eq!(ours.len(), 4);
        assert_eq!(ours[0].level, AppLogLevel::Info);
        assert!(ours[1].duration_ms.is_some());
        assert!(format_entry(ours[1]).contains("ms)"));
        assert!(ours[2].level.is_alert());
        assert!(ours[3].level.is_alert());
    }
}

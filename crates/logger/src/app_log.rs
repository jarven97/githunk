//! Application-wide structured execution log with duration tracking.
//!
//! Unlike [`crate::oplog`], which records repository-scoped Git commands,
//! `app_log` captures application lifecycle events, async operation timings
//! (snapshot, history, diff, shell environment, refreshes, user commands),
//! and Rust `log` records across the whole application.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

const MEMORY_LIMIT: usize = 2000;
const DETAIL_LIMIT: usize = 1200;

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

static MEMORY: OnceLock<Mutex<VecDeque<AppLogEntry>>> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static REVISION: AtomicU64 = AtomicU64::new(0);

fn memory_buffer() -> &'static Mutex<VecDeque<AppLogEntry>> {
    MEMORY.get_or_init(|| Mutex::new(VecDeque::with_capacity(256)))
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

fn now() -> String {
    chrono::Local::now()
        .format("%Y-%m-%d %H:%M:%S%.3f %z")
        .to_string()
}

fn clip(text: &str) -> String {
    let single_line = text.replace('\r', "").replace('\n', "\\n");
    let trimmed = single_line.trim();
    if trimmed.chars().count() <= DETAIL_LIMIT {
        return trimmed.to_owned();
    }
    let clipped = trimmed.chars().take(DETAIL_LIMIT).collect::<String>();
    format!("{clipped}…")
}

pub fn revision() -> u64 {
    REVISION.load(Ordering::Acquire)
}

pub fn entries() -> Vec<AppLogEntry> {
    lock(memory_buffer()).iter().cloned().collect()
}

pub fn clear() {
    let mut guard = lock(memory_buffer());
    if !guard.is_empty() {
        guard.clear();
        REVISION.fetch_add(1, Ordering::Release);
    }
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
    let action = clip(&action.into());
    let detail = clip(&detail.into());
    let timestamp = now();
    let entry = AppLogEntry {
        id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
        timestamp,
        level,
        category,
        action,
        detail,
        duration_ms,
    };
    let disk_line = {
        let mut line = format!("[app][{}][{}] {}", level.as_str(), category, entry.action);
        if let Some(ms) = entry.duration_ms {
            line.push_str(&format!(" ({ms}ms)"));
        }
        if !entry.detail.is_empty() {
            line.push(' ');
            line.push_str(&entry.detail);
        }
        line
    };
    {
        let mut guard = lock(memory_buffer());
        if guard.len() >= MEMORY_LIMIT {
            guard.pop_front();
        }
        guard.push_back(entry);
        REVISION.fetch_add(1, Ordering::Release);
    }
    crate::oplog::append_line(&disk_line);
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
        _ => "app",
    }
}

/// Parses a persisted `[app][LEVEL][category] action (123ms) detail` line from
/// a daily log file and appends it to the in-memory ring buffer so logs from
/// before app startup can be scrolled back in the App Log tab.
pub(crate) fn hydrate_from_disk_line(timestamp: String, rest: &str) -> bool {
    let Some(after_app) = rest.strip_prefix("[app][") else {
        return false;
    };
    let Some((level_str, after_level)) = after_app.split_once("][") else {
        return false;
    };
    let Some((cat_str, body)) = after_level.split_once("] ") else {
        return false;
    };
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

    let entry = AppLogEntry {
        id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
        timestamp,
        level,
        category,
        action,
        detail,
        duration_ms,
    };
    let mut guard = lock(memory_buffer());
    if guard.len() >= MEMORY_LIMIT {
        guard.pop_front();
    }
    guard.push_back(entry);
    REVISION.fetch_add(1, Ordering::Release);
    true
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

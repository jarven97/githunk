//! Append-only record of what GitHunk asked Git to do.
//!
//! Every command that goes through [`GitCli`](crate::GitCli) lands here with its
//! working directory, argument vector, exit status, duration and error output,
//! so a state change in a repository can be traced back to the action that
//! caused it. The log is off until the application enables it, which keeps test
//! runs from writing to the user's home directory.

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

const OUTPUT_LIMIT: usize = 1200;
const KEEP_FILES: usize = 30;
const MEMORY_LIMIT: usize = 2000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpLogKind {
    Action {
        name: String,
        detail: String,
    },
    Command {
        program: String,
        arguments: String,
        duration_ms: u128,
        exit_code: Option<i32>,
        succeeded: bool,
        stdout_len: usize,
        stderr: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpLogEntry {
    pub id: u64,
    pub timestamp: String,
    pub directory: Option<PathBuf>,
    pub kind: OpLogKind,
}

struct Sink {
    directory: PathBuf,
    date: String,
    file: File,
}

static SINK: OnceLock<Mutex<Option<Sink>>> = OnceLock::new();
static MEMORY: OnceLock<Mutex<VecDeque<OpLogEntry>>> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static REVISION: AtomicU64 = AtomicU64::new(0);

fn memory_buffer() -> &'static Mutex<VecDeque<OpLogEntry>> {
    MEMORY.get_or_init(|| Mutex::new(VecDeque::with_capacity(256)))
}

fn normalize_dir(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn push_memory_entry(timestamp: String, directory: Option<&Path>, kind: OpLogKind) {
    let entry = OpLogEntry {
        id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
        timestamp,
        directory: directory.map(normalize_dir),
        kind,
    };
    let mut guard = lock(memory_buffer());
    if guard.len() >= MEMORY_LIMIT {
        guard.pop_front();
    }
    guard.push_back(entry);
    REVISION.fetch_add(1, Ordering::Release);
}

/// Monotonic revision counter bumped whenever entries are added or cleared.
pub fn revision() -> u64 {
    REVISION.load(Ordering::Acquire)
}

/// Directory containing daily log files once [`enable`] has been called.
pub fn log_directory() -> Option<PathBuf> {
    SINK.get()
        .and_then(|slot| slot.lock().ok())
        .and_then(|sink| sink.as_ref().map(|sink| sink.directory.clone()))
}

fn normalized_targets(directories: &[PathBuf]) -> Vec<PathBuf> {
    let mut normalized = Vec::with_capacity(directories.len() * 2);
    for dir in directories {
        if !normalized.contains(dir) {
            normalized.push(dir.clone());
        }
        let canonical = normalize_dir(dir);
        if !normalized.contains(&canonical) {
            normalized.push(canonical);
        }
    }
    normalized
}

/// Returns chronological operation log entries whose working directory matches
/// any directory in `directories`.
pub fn entries_for_directories(directories: &[PathBuf]) -> Vec<OpLogEntry> {
    if directories.is_empty() {
        return Vec::new();
    }
    let targets = normalized_targets(directories);
    let guard = lock(memory_buffer());
    guard
        .iter()
        .filter(|entry| {
            entry
                .directory
                .as_ref()
                .is_some_and(|dir| targets.contains(dir))
        })
        .cloned()
        .collect()
}

/// Removes in-memory log entries associated with any directory in `directories`.
pub fn clear_for_directories(directories: &[PathBuf]) {
    if directories.is_empty() {
        return;
    }
    let targets = normalized_targets(directories);
    let mut guard = lock(memory_buffer());
    let before = guard.len();
    guard.retain(|entry| {
        !entry
            .directory
            .as_ref()
            .is_some_and(|dir| targets.contains(dir))
    });
    if guard.len() != before {
        REVISION.fetch_add(1, Ordering::Release);
    }
}

/// Formats a single [`OpLogEntry`] into a compact single-line summary.
pub fn format_entry(entry: &OpLogEntry) -> String {
    match &entry.kind {
        OpLogKind::Action { name, detail } => {
            format!("{} [action] {name} {detail}", entry.timestamp)
        }
        OpLogKind::Command {
            program,
            arguments,
            duration_ms,
            exit_code,
            succeeded,
            stdout_len,
            stderr,
        } => {
            let outcome = if *succeeded {
                "ok".to_string()
            } else if let Some(code) = exit_code {
                format!("exit {code}")
            } else {
                "spawn-failed".to_string()
            };
            let mut line = format!(
                "{} [git] {outcome} {duration_ms}ms {program} {arguments}",
                entry.timestamp
            );
            if *stdout_len > 0 {
                line.push_str(&format!(" stdout={stdout_len}B"));
            }
            if !stderr.is_empty() {
                line.push_str(&format!(" stderr={stderr}"));
            }
            line
        }
    }
}

/// Starts writing to `<directory>/githunk-YYYY-MM-DD.log`. A new file is opened
/// when the date changes, so a long-running window still gets daily files.
pub fn enable(directory: impl AsRef<Path>) -> io::Result<()> {
    let directory = directory.as_ref().to_path_buf();
    std::fs::create_dir_all(&directory)?;
    let date = today();
    let file = open(&directory, &date)?;
    let slot = SINK.get_or_init(|| Mutex::new(None));
    let mut sink = lock(slot);
    *sink = Some(Sink {
        directory,
        date,
        file,
    });
    drop(sink);
    prune();
    Ok(())
}

/// Records a user-level action before its commands run, which is what makes the
/// command lines below answerable to "why did this happen".
pub fn action(name: &str, detail: &str) {
    let timestamp = now();
    push_memory_entry(
        timestamp.clone(),
        None,
        OpLogKind::Action {
            name: name.to_owned(),
            detail: detail.to_owned(),
        },
    );
    write_with_timestamp(&timestamp, format_args!("[action] {name} {detail}"));
}

/// Records a repository-scoped user action into both the in-memory ring buffer
/// and the daily disk log.
pub fn repo_action(directory: &Path, name: &str, detail: &str) {
    let timestamp = now();
    push_memory_entry(
        timestamp.clone(),
        Some(directory),
        OpLogKind::Action {
            name: name.to_owned(),
            detail: detail.to_owned(),
        },
    );
    write_with_timestamp(&timestamp, format_args!("[action] {name} {detail}"));
}

/// Appends one pre-formatted application log line to the daily log file without
/// adding it to the per-repository operation memory buffer.
pub fn append_line(line: &str) {
    if !is_enabled() {
        return;
    }
    let timestamp = now();
    write_with_timestamp(&timestamp, format_args!("{}", clip(line)));
}

pub(crate) fn command(
    directory: &Path,
    program: &str,
    arguments: &str,
    started: Instant,
    status: Option<ExitStatus>,
    stderr: &[u8],
    stdout_len: usize,
) {
    let timestamp = now();
    let elapsed = started.elapsed().as_millis();
    let succeeded = status.is_some_and(|status| status.success());
    let exit_code = status.and_then(|status| status.code());
    let clipped_stderr = clip(&String::from_utf8_lossy(stderr));
    push_memory_entry(
        timestamp.clone(),
        Some(directory),
        OpLogKind::Command {
            program: program.to_owned(),
            arguments: arguments.to_owned(),
            duration_ms: elapsed,
            exit_code,
            succeeded,
            stdout_len,
            stderr: clipped_stderr.clone(),
        },
    );
    if !is_enabled() {
        return;
    }
    let outcome = match status {
        Some(status) if status.success() => "ok".to_string(),
        Some(status) => format!("exit {}", status.code().unwrap_or(-1)),
        None => "spawn-failed".to_string(),
    };
    let mut line = format!(
        "[git] {outcome} {elapsed}ms {} {program} {arguments}",
        display(directory)
    );
    if stdout_len > 0 {
        line.push_str(&format!(" stdout={stdout_len}B"));
    }
    if !clipped_stderr.is_empty() {
        line.push_str(&format!(" stderr={clipped_stderr}"));
    }
    write_with_timestamp(&timestamp, format_args!("{}", line.trim_end()));
}

fn is_enabled() -> bool {
    SINK.get()
        .and_then(|slot| slot.lock().ok())
        .is_some_and(|sink| sink.is_some())
}

fn write_with_timestamp(timestamp: &str, arguments: std::fmt::Arguments<'_>) {
    let Some(slot) = SINK.get() else {
        return;
    };
    let Ok(mut guard) = slot.lock() else {
        return;
    };
    let Some(sink) = guard.as_mut() else {
        return;
    };
    let date = today();
    if date != sink.date {
        let Ok(file) = open(&sink.directory, &date) else {
            return;
        };
        sink.file = file;
        sink.date = date;
    }
    let _ = writeln!(sink.file, "{timestamp} {arguments}");
    let _ = sink.file.flush();
}

fn open(directory: &Path, date: &str) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(directory.join(format!("githunk-{date}.log")))
}

/// Keeps the directory from growing without bound, dropping the oldest days.
fn prune() {
    let Some(directory) = SINK
        .get()
        .and_then(|slot| slot.lock().ok())
        .and_then(|sink| sink.as_ref().map(|sink| sink.directory.clone()))
    else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(&directory) else {
        return;
    };
    let mut files = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("githunk-") && name.ends_with(".log"))
        })
        .collect::<Vec<_>>();
    if files.len() <= KEEP_FILES {
        return;
    }
    files.sort();
    for path in &files[..files.len() - KEEP_FILES] {
        let _ = std::fs::remove_file(path);
    }
}

fn now() -> String {
    chrono::Local::now()
        .format("%Y-%m-%d %H:%M:%S%.3f %z")
        .to_string()
}

fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn display(path: &Path) -> String {
    format!("dir={}", clip(&path.to_string_lossy()))
}

/// One line per entry: newlines inside Git's stderr would break grep, so they
/// become visible escapes instead.
fn clip(text: &str) -> String {
    let escaped = text.replace('\r', "").replace('\n', "\\n");
    let escaped = escaped.trim();
    if escaped.chars().count() <= OUTPUT_LIMIT {
        return escaped.to_string();
    }
    let clipped = escaped.chars().take(OUTPUT_LIMIT).collect::<String>();
    format!("{clipped}…")
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "githunk-oplog-{label}-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn writes_actions_and_commands_to_the_daily_file() {
        let root = temp_dir("write");
        enable(&root).unwrap();
        action("delete-branch", "feature/x");
        command(
            Path::new("/tmp/repo"),
            "git",
            "branch -D -- feature/x",
            Instant::now(),
            None,
            b"error: branch 'feature/x' not found\n",
            0,
        );
        let contents =
            std::fs::read_to_string(root.join(format!("githunk-{}.log", today()))).unwrap();
        assert!(contents.contains("[action] delete-branch feature/x"));
        assert!(contents.contains("[git] spawn-failed"));
        assert!(contents.contains("dir=/tmp/repo"));
        assert!(contents.contains("stderr=error: branch 'feature/x' not found"));
        assert!(!contents.contains('\n') || contents.lines().count() == 2);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn clamps_long_output_to_one_greppable_line() {
        let long = "x".repeat(OUTPUT_LIMIT * 2);
        let clipped = clip(&long);
        assert_eq!(clipped.chars().count(), OUTPUT_LIMIT + 1);
        assert!(clipped.ends_with('…'));
        assert_eq!(clip("a\nb\r\nc"), "a\\nb\\nc");
    }

    #[test]
    fn prunes_the_oldest_days_beyond_the_keep_limit() {
        let root = temp_dir("prune");
        for day in 1..=(KEEP_FILES + 3) {
            std::fs::write(root.join(format!("githunk-2026-01-{day:02}.log")), "").unwrap();
        }
        enable(&root).unwrap();
        let mut remaining = std::fs::read_dir(&root)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        remaining.sort();
        assert!(remaining.len() <= KEEP_FILES + 1);
        assert!(!remaining.contains(&"githunk-2026-01-01.log".to_string()));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn memory_buffer_filters_and_clears_by_directory() {
        let dir_a = temp_dir("mem-a");
        let dir_b = temp_dir("mem-b");
        let start_rev = revision();
        repo_action(&dir_a, "checkout", "main");
        command(
            &dir_b,
            "git",
            "status --porcelain",
            Instant::now(),
            None,
            b"fatal: test error\n",
            0,
        );
        assert!(revision() > start_rev);

        let entries_a = entries_for_directories(std::slice::from_ref(&dir_a));
        assert!(entries_a.iter().any(|entry| matches!(
            &entry.kind,
            OpLogKind::Action { name, detail } if name == "checkout" && detail == "main"
        )));
        assert!(!entries_a.iter().any(|entry| matches!(
            &entry.kind,
            OpLogKind::Command { arguments, .. } if arguments == "status --porcelain"
        )));

        let entries_b = entries_for_directories(std::slice::from_ref(&dir_b));
        assert!(entries_b.iter().any(|entry| matches!(
            &entry.kind,
            OpLogKind::Command {
                arguments,
                succeeded: false,
                stderr,
                ..
            } if arguments == "status --porcelain" && stderr.contains("fatal: test error")
        )));

        clear_for_directories(std::slice::from_ref(&dir_a));
        assert!(entries_for_directories(std::slice::from_ref(&dir_a)).is_empty());
        assert!(!entries_for_directories(std::slice::from_ref(&dir_b)).is_empty());

        clear_for_directories(std::slice::from_ref(&dir_b));
        std::fs::remove_dir_all(dir_a).unwrap();
        std::fs::remove_dir_all(dir_b).unwrap();
    }
}

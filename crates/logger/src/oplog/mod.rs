//! Append-only record of what GitHunk asked Git to do.
//!
//! Every command that goes through `GitCli` lands here with its
//! working directory, argument vector, exit status, duration and output,
//! so a state change in a repository can be traced back to the action that
//! caused it.
//!
//! When disk logging is enabled via [`enable`] or [`enable_with_retention`],
//! completed entries are appended directly to `<directory>/githunk-YYYY-MM-DD.log`
//! with no output truncation and no in-memory history cache; only currently
//! running commands stay in memory until they finish. Readers stream entries
//! directly from the log files on demand via [`entries_for_directories`].

mod command;
mod disk;

#[cfg(test)]
mod tests;

pub use self::command::cancel_command;
#[cfg(not(target_family = "wasm"))]
pub use self::command::{
    append_command_output, begin_command, clear_command_pid, command, finish_command,
    finish_command_with_stdout_len, set_command_pid, set_command_process,
};
#[cfg(not(target_family = "wasm"))]
pub use self::disk::prune_directory;
pub use self::disk::release_disk_cache;
#[cfg(not(target_family = "wasm"))]
pub(crate) use self::disk::sorted_log_files;
pub(crate) use self::disk::stream_app_entries_from_disk;
#[cfg(not(target_family = "wasm"))]
use self::disk::{
    display, flush_sink, flush_tx, is_enabled, open, spawn_writer_thread, stream_entries_from_disk,
    today, write_with_timestamp,
};
use self::disk::{escape_single_line, lock, now};

#[cfg(not(target_family = "wasm"))]
use std::borrow::Cow;
#[cfg(not(target_family = "wasm"))]
use std::collections::HashMap;
use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(target_family = "wasm"))]
use std::sync::mpsc::{self, Sender, SyncSender};
use std::sync::{Mutex, OnceLock};

#[cfg(not(target_family = "wasm"))]
const LIVE_COMMAND_OUTPUT_LIMIT: usize = 64 * 1024;
const FALLBACK_MEMORY_LIMIT: usize = 8192;
#[cfg(not(target_family = "wasm"))]
const DISK_CACHE_MAX_ENTRIES: usize = 3_000;
#[cfg(not(target_family = "wasm"))]
const DISK_CACHE_MAX_TAIL_BYTES: u64 = 6 * 1024 * 1024;
#[cfg(not(target_family = "wasm"))]
const ACTIVE_ID_FLAG: u64 = 1 << 63;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LogStorageSummary {
    pub files: usize,
    pub total_bytes: u64,
}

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
        running: bool,
        succeeded: bool,
        stdout_len: usize,
        stdout: String,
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

#[cfg(not(target_family = "wasm"))]
enum WriterCommand {
    Line(String),
    SetRetention(Option<u32>),
    Reopen {
        directory: PathBuf,
        date: String,
        retention_days: Option<u32>,
        ack: SyncSender<io::Result<()>>,
    },
    Flush(SyncSender<()>),
}

#[cfg(not(target_family = "wasm"))]
struct Sink {
    directory: PathBuf,
    retention_days: Option<u32>,
    tx: Sender<WriterCommand>,
}

#[cfg(not(target_family = "wasm"))]
#[derive(Clone, Copy, Debug)]
struct RunningProcess {
    pid: u32,
    own_process_group: bool,
}

#[cfg(not(target_family = "wasm"))]
struct DiskLogCache {
    directory: PathBuf,
    files: Vec<PathBuf>,
    file_states: HashMap<PathBuf, (u64, u64)>,
    repo_entries: VecDeque<OpLogEntry>,
    app_entries: VecDeque<crate::app_log::AppLogEntry>,
    canonical_dirs: HashMap<PathBuf, PathBuf>,
}

#[cfg(not(target_family = "wasm"))]
impl DiskLogCache {
    fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            files: Vec::new(),
            file_states: HashMap::new(),
            repo_entries: VecDeque::new(),
            app_entries: VecDeque::new(),
            canonical_dirs: HashMap::new(),
        }
    }
}

#[cfg(not(target_family = "wasm"))]
fn push_bounded<T>(queue: &mut VecDeque<T>, value: T, max_len: usize) {
    while queue.len() >= max_len {
        queue.pop_front();
    }
    queue.push_back(value);
}

#[cfg(not(target_family = "wasm"))]
static SINK: OnceLock<Mutex<Option<Sink>>> = OnceLock::new();
#[cfg(not(target_family = "wasm"))]
static DISK_CACHE: OnceLock<Mutex<Option<DiskLogCache>>> = OnceLock::new();
#[cfg(not(target_family = "wasm"))]
static ACTIVE_COMMANDS: OnceLock<Mutex<HashMap<u64, OpLogEntry>>> = OnceLock::new();
static FALLBACK_MEMORY: OnceLock<Mutex<VecDeque<OpLogEntry>>> = OnceLock::new();
#[cfg(not(target_family = "wasm"))]
static CLEARED_BEFORE: OnceLock<Mutex<HashMap<PathBuf, String>>> = OnceLock::new();
#[cfg(not(target_family = "wasm"))]
static RUNNING_PIDS: OnceLock<Mutex<HashMap<u64, RunningProcess>>> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static REVISION: AtomicU64 = AtomicU64::new(0);

#[cfg(not(target_family = "wasm"))]
fn disk_cache() -> &'static Mutex<Option<DiskLogCache>> {
    DISK_CACHE.get_or_init(|| Mutex::new(None))
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn invalidate_disk_cache() {
    *lock(disk_cache()) = None;
}

#[cfg(not(target_family = "wasm"))]
fn active_commands() -> &'static Mutex<HashMap<u64, OpLogEntry>> {
    ACTIVE_COMMANDS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn fallback_buffer() -> &'static Mutex<VecDeque<OpLogEntry>> {
    FALLBACK_MEMORY.get_or_init(|| Mutex::new(VecDeque::new()))
}

#[cfg(not(target_family = "wasm"))]
fn cleared_before() -> &'static Mutex<HashMap<PathBuf, String>> {
    CLEARED_BEFORE.get_or_init(|| Mutex::new(HashMap::new()))
}

#[cfg(not(target_family = "wasm"))]
fn running_pids() -> &'static Mutex<HashMap<u64, RunningProcess>> {
    RUNNING_PIDS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn normalize_dir(path: &Path) -> PathBuf {
    #[cfg(not(target_family = "wasm"))]
    {
        githunk_util::path::canonicalize_path(path)
            .unwrap_or_else(|_| githunk_util::path::strip_windows_verbatim_prefix(path))
    }
    #[cfg(target_family = "wasm")]
    {
        githunk_util::path::normalize_lexical_path(path)
    }
}

fn push_fallback_entry(timestamp: String, directory: Option<&Path>, kind: OpLogKind) -> u64 {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let entry = OpLogEntry {
        id,
        timestamp,
        directory: directory.map(normalize_dir),
        kind,
    };
    let mut guard = lock(fallback_buffer());
    if guard.len() >= FALLBACK_MEMORY_LIMIT {
        guard.pop_front();
    }
    guard.push_back(entry);
    REVISION.fetch_add(1, Ordering::Release);
    id
}

/// Monotonic revision counter bumped whenever entries are added, updated, or cleared.
pub fn revision() -> u64 {
    REVISION.load(Ordering::Acquire)
}

/// Directory containing daily log files once [`enable`] has been called.
pub fn log_directory() -> Option<PathBuf> {
    #[cfg(not(target_family = "wasm"))]
    {
        SINK.get()
            .and_then(|slot| slot.lock().ok())
            .and_then(|sink| sink.as_ref().map(|sink| sink.directory.clone()))
    }
    #[cfg(target_family = "wasm")]
    {
        None
    }
}

/// Returns the file count and total size in bytes of persisted `githunk-*.log` files.
pub fn storage_summary() -> LogStorageSummary {
    #[cfg(not(target_family = "wasm"))]
    {
        let Some(directory) = log_directory() else {
            return LogStorageSummary::default();
        };
        flush_sink();
        storage_summary_in(&directory)
    }
    #[cfg(target_family = "wasm")]
    {
        LogStorageSummary::default()
    }
}

/// Returns the file count and total size in bytes of `githunk-*.log` files in `directory`.
#[cfg(not(target_family = "wasm"))]
pub fn storage_summary_in(directory: &Path) -> LogStorageSummary {
    let files = sorted_log_files(directory);
    let mut total_bytes = 0_u64;
    for path in &files {
        if let Ok(meta) = std::fs::metadata(path) {
            total_bytes = total_bytes.saturating_add(meta.len());
        }
    }
    LogStorageSummary {
        files: files.len(),
        total_bytes,
    }
}

/// Updates the retention policy (in days; `None` keeps logs indefinitely) and
/// immediately prunes expired daily log files.
pub fn set_retention_days(retention_days: Option<u32>) {
    #[cfg(target_family = "wasm")]
    {
        let _ = retention_days;
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let Some(slot) = SINK.get() else {
            return;
        };
        let directory = {
            let mut guard = lock(slot);
            let Some(sink) = guard.as_mut() else {
                return;
            };
            sink.retention_days = retention_days;
            let _ = sink.tx.send(WriterCommand::SetRetention(retention_days));
            sink.directory.clone()
        };
        if prune_directory(&directory, retention_days) {
            REVISION.fetch_add(1, Ordering::Release);
            crate::app_log::bump_revision();
        }
    }
}

/// Deletes all persisted `githunk-*.log` files in the active log directory,
/// reopens today's empty log file, and resets view watermarks.
pub fn clear_disk_logs() -> io::Result<()> {
    #[cfg(target_family = "wasm")]
    {
        lock(fallback_buffer()).clear();
        crate::app_log::reset_after_disk_clear();
        REVISION.fetch_add(1, Ordering::Release);
        Ok(())
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let Some(slot) = SINK.get() else {
            lock(fallback_buffer()).clear();
            crate::app_log::reset_after_disk_clear();
            REVISION.fetch_add(1, Ordering::Release);
            return Ok(());
        };
        let (directory, retention_days, tx) = {
            let guard = lock(slot);
            let Some(sink) = guard.as_ref() else {
                drop(guard);
                lock(fallback_buffer()).clear();
                crate::app_log::reset_after_disk_clear();
                REVISION.fetch_add(1, Ordering::Release);
                return Ok(());
            };
            (sink.directory.clone(), sink.retention_days, sink.tx.clone())
        };
        // Drain any in-flight writes before removing files so the writer does not
        // append stale lines to the unlinked file handle.
        flush_tx(&tx);
        let files = sorted_log_files(&directory);
        for path in files {
            let _ = std::fs::remove_file(path);
        }
        let date = today();
        let (ack_tx, ack_rx) = mpsc::sync_channel(1);
        let _ = tx.send(WriterCommand::Reopen {
            directory,
            date,
            retention_days,
            ack: ack_tx,
        });
        if let Ok(result) = ack_rx.recv() {
            result?;
        }

        invalidate_disk_cache();
        lock(fallback_buffer()).clear();
        lock(cleared_before()).clear();
        crate::app_log::reset_after_disk_clear();
        REVISION.fetch_add(1, Ordering::Release);
        Ok(())
    }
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

fn path_matches_targets(dir: &Path, targets: &[PathBuf]) -> bool {
    if targets
        .iter()
        .any(|target| githunk_util::path::paths_equivalent_lexical(target, dir))
    {
        return true;
    }
    let canonical = normalize_dir(dir);
    targets
        .iter()
        .any(|target| githunk_util::path::paths_equivalent_lexical(target, &canonical))
}

#[cfg(not(target_family = "wasm"))]
const MAX_CACHED_CANONICAL_DIRS: usize = 256;

#[cfg(not(target_family = "wasm"))]
fn path_matches_targets_cached(
    dir: &Path,
    targets: &[PathBuf],
    canonical_dirs: &mut HashMap<PathBuf, PathBuf>,
) -> bool {
    if targets
        .iter()
        .any(|target| githunk_util::path::paths_equivalent_lexical(target, dir))
    {
        return true;
    }
    if let Some(canonical) = canonical_dirs.get(dir) {
        return targets
            .iter()
            .any(|target| githunk_util::path::paths_equivalent_lexical(target, canonical));
    }
    let canonical = normalize_dir(dir);
    let matched = targets
        .iter()
        .any(|target| githunk_util::path::paths_equivalent_lexical(target, &canonical));
    if canonical_dirs.len() >= MAX_CACHED_CANONICAL_DIRS {
        canonical_dirs.clear();
    }
    canonical_dirs.insert(dir.to_path_buf(), canonical);
    matched
}

/// Streams chronological operation log entries whose working directory matches
/// any directory in `directories` directly from disk, appending any currently
/// running commands.
pub fn entries_for_directories(directories: &[PathBuf]) -> Vec<OpLogEntry> {
    if directories.is_empty() {
        return Vec::new();
    }
    let targets = normalized_targets(directories);
    #[cfg(not(target_family = "wasm"))]
    {
        let mut results = if let Some(directory) = log_directory() {
            stream_entries_from_disk(&directory, &targets)
        } else {
            let guard = lock(fallback_buffer());
            guard
                .iter()
                .filter(|entry| {
                    entry
                        .directory
                        .as_ref()
                        .is_some_and(|dir| path_matches_targets(dir, &targets))
                })
                .cloned()
                .collect()
        };

        let mut running: Vec<OpLogEntry> = lock(active_commands())
            .values()
            .filter(|entry| {
                entry
                    .directory
                    .as_ref()
                    .is_some_and(|dir| path_matches_targets(dir, &targets))
            })
            .cloned()
            .collect();
        running.sort_by_key(|entry| entry.id);
        results.extend(running);
        results
    }
    #[cfg(target_family = "wasm")]
    {
        let guard = lock(fallback_buffer());
        guard
            .iter()
            .filter(|entry| {
                entry
                    .directory
                    .as_ref()
                    .is_some_and(|dir| path_matches_targets(dir, &targets))
            })
            .cloned()
            .collect()
    }
}

/// Clears the visible Repo Log entries associated with any directory in
/// `directories`. When disk logging is enabled, records a per-directory
/// watermark timestamp so older on-disk entries are hidden from the Console
/// while remaining intact on disk until cleared in Settings.
pub fn clear_for_directories(directories: &[PathBuf]) {
    if directories.is_empty() {
        return;
    }
    let targets = normalized_targets(directories);
    #[cfg(not(target_family = "wasm"))]
    if log_directory().is_some() {
        let watermark = now();
        let mut map = lock(cleared_before());
        for target in targets {
            map.insert(target, watermark.clone());
        }
        REVISION.fetch_add(1, Ordering::Release);
        return;
    }
    let mut guard = lock(fallback_buffer());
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
            running,
            succeeded,
            stdout_len,
            stdout,
            stderr,
        } => {
            let outcome = if *running {
                "running".to_string()
            } else if *succeeded {
                "ok".to_string()
            } else if let Some(code) = exit_code {
                format!("exit {code}")
            } else {
                "spawn-failed".to_string()
            };
            let mut line = format!(
                "{} [git] {outcome} {duration_ms}ms {} {}",
                entry.timestamp,
                escape_single_line(program),
                escape_single_line(arguments),
            );
            if *stdout_len > 0 {
                line.push_str(&format!(" stdout={stdout_len}B"));
            }
            if !stdout.is_empty() {
                line.push_str(&format!(" out={}", escape_single_line(stdout)));
            }
            if !stderr.is_empty() {
                line.push_str(&format!(" stderr={}", escape_single_line(stderr)));
            }
            line
        }
    }
}

/// Formats a single [`OpLogEntry`] with multi-line command, stdout, and stderr
/// details for clipboard copy.
pub fn format_entry_detail(entry: &OpLogEntry) -> String {
    match &entry.kind {
        OpLogKind::Action { name, detail } => {
            format!("{} [action] {name} {detail}", entry.timestamp)
        }
        OpLogKind::Command {
            program,
            arguments,
            duration_ms,
            exit_code,
            running,
            succeeded,
            stdout_len,
            stdout,
            stderr,
        } => {
            let outcome = if *running {
                "running".to_string()
            } else if *succeeded {
                "ok".to_string()
            } else if let Some(code) = exit_code {
                format!("exit {code}")
            } else {
                "spawn-failed".to_string()
            };
            let mut text = format!(
                "{} [git] {outcome} ({duration_ms}ms)\n$ {program} {arguments}",
                entry.timestamp
            );
            if let Some(dir) = &entry.directory {
                text.push_str(&format!("\ncwd: {}", dir.display()));
            }
            if !stdout.is_empty() {
                text.push_str(&format!("\n--- stdout ({stdout_len}B) ---\n{stdout}"));
            } else if *stdout_len > 0 {
                text.push_str(&format!("\nstdout: {stdout_len}B"));
            }
            if !stderr.is_empty() {
                text.push_str(&format!("\n--- stderr ---\n{stderr}"));
            }
            text
        }
    }
}

#[cfg(not(target_family = "wasm"))]
/// Starts writing to `<directory>/githunk-YYYY-MM-DD.log` without deleting old
/// log files.
pub fn enable(directory: impl AsRef<Path>) -> io::Result<()> {
    enable_with_retention(directory, None)
}

/// Starts writing to `<directory>/githunk-YYYY-MM-DD.log` with an optional
/// retention window in days (`None` keeps all daily log files indefinitely).
#[cfg(not(target_family = "wasm"))]
pub fn enable_with_retention(
    directory: impl AsRef<Path>,
    retention_days: Option<u32>,
) -> io::Result<()> {
    let directory = directory.as_ref().to_path_buf();
    std::fs::create_dir_all(&directory)?;
    let date = today();
    let file = open(&directory, &date)?;
    let tx = spawn_writer_thread(directory.clone(), date, file, retention_days);
    let slot = SINK.get_or_init(|| Mutex::new(None));
    let mut sink = lock(slot);
    *sink = Some(Sink {
        directory: directory.clone(),
        retention_days,
        tx,
    });
    drop(sink);
    invalidate_disk_cache();
    if retention_days.is_some() {
        let prune_dir = directory;
        let _ = std::thread::Builder::new()
            .name("githunk-oplog-prune".to_owned())
            .spawn(move || {
                if prune_directory(&prune_dir, retention_days) {
                    REVISION.fetch_add(1, Ordering::Release);
                    crate::app_log::bump_revision();
                }
            });
    }
    REVISION.fetch_add(1, Ordering::Release);
    crate::app_log::bump_revision();
    Ok(())
}

/// Records a user-level action before its commands run.
pub fn action(name: &str, detail: &str) {
    let timestamp = now();
    #[cfg(not(target_family = "wasm"))]
    if is_enabled() {
        write_with_timestamp(
            &timestamp,
            format_args!(
                "[action] {} {}",
                escape_single_line(name),
                escape_single_line(detail)
            ),
        );
        REVISION.fetch_add(1, Ordering::Release);
        return;
    }
    push_fallback_entry(
        timestamp,
        None,
        OpLogKind::Action {
            name: name.to_owned(),
            detail: detail.to_owned(),
        },
    );
}

/// Records a repository-scoped user action.
pub fn repo_action(directory: &Path, name: &str, detail: &str) {
    let timestamp = now();
    #[cfg(not(target_family = "wasm"))]
    if is_enabled() {
        write_with_timestamp(
            &timestamp,
            format_args!(
                "[action] {} {} {}",
                display(directory),
                escape_single_line(name),
                escape_single_line(detail)
            ),
        );
        REVISION.fetch_add(1, Ordering::Release);
        return;
    }
    push_fallback_entry(
        timestamp,
        Some(directory),
        OpLogKind::Action {
            name: name.to_owned(),
            detail: detail.to_owned(),
        },
    );
}

/// Records a completed command directly from a remote/RPC caller (works on both
/// native and WASM targets so Web RepoLog displays executed Git operations).
pub fn record_command(
    directory: &Path,
    program: &str,
    arguments: &str,
    duration_ms: u128,
    succeeded: bool,
    stdout: &str,
    stderr: &str,
) {
    let timestamp = now();
    let exit_code = Some(if succeeded { 0 } else { 1 });
    let stdout_len = stdout.len();
    #[cfg(not(target_family = "wasm"))]
    if is_enabled() {
        let arguments = redact_url_credentials(arguments);
        let disk_stdout = escape_single_line(stdout);
        let disk_stderr = escape_single_line(stderr);
        let outcome = if succeeded { "ok" } else { "exit 1" };
        let escaped_program = escape_single_line(program);
        let escaped_arguments = escape_single_line(&arguments);
        let mut line = if escaped_arguments.is_empty() {
            format!(
                "[git] {outcome} {duration_ms}ms {} {escaped_program}",
                display(directory)
            )
        } else {
            format!(
                "[git] {outcome} {duration_ms}ms {} {escaped_program} {escaped_arguments}",
                display(directory)
            )
        };
        if stdout_len > 0 {
            line.push_str(&format!(" stdout={stdout_len}B"));
        }
        if !disk_stdout.is_empty() {
            line.push_str(&format!(" out={disk_stdout}"));
        }
        if !disk_stderr.is_empty() {
            line.push_str(&format!(" stderr={disk_stderr}"));
        }
        write_with_timestamp(&timestamp, format_args!("{}", line.trim_end()));
        REVISION.fetch_add(1, Ordering::Release);
        return;
    }
    push_fallback_entry(
        timestamp,
        Some(directory),
        OpLogKind::Command {
            program: program.to_owned(),
            arguments: arguments.to_owned(),
            duration_ms,
            exit_code,
            running: false,
            succeeded,
            stdout_len,
            stdout: stdout.to_owned(),
            stderr: stderr.to_owned(),
        },
    );
}

/// Appends one pre-formatted application log line to the daily log file.
/// Returns `true` when written to disk, or `false` if disk logging is disabled.
pub(crate) fn append_line(line: &str) -> bool {
    #[cfg(target_family = "wasm")]
    {
        let _ = line;
        false
    }
    #[cfg(not(target_family = "wasm"))]
    {
        if !is_enabled() {
            return false;
        }
        let timestamp = now();
        write_with_timestamp(&timestamp, format_args!("{}", escape_single_line(line)));
        true
    }
}

/// Redacts userinfo credentials (`scheme://user:secret@host`) before logging URLs.
#[cfg(not(target_family = "wasm"))]
pub fn redact_url_credentials(text: &str) -> Cow<'_, str> {
    let mut out: Option<String> = None;
    let mut cursor = 0usize;
    let bytes = text.as_bytes();
    while let Some(rel) = text[cursor..].find("://") {
        let scheme_end = cursor + rel;
        let auth_start = scheme_end + 3;
        let mut auth_end = auth_start;
        let mut at_pos = None;
        while auth_end < bytes.len() {
            let b = bytes[auth_end];
            if matches!(b, b'/' | b'?' | b'#' | b'"' | b'\'') || b.is_ascii_whitespace() {
                break;
            }
            if b == b'@' {
                at_pos = Some(auth_end);
            }
            auth_end += 1;
        }
        if let Some(at) = at_pos {
            let scheme_prefix = text[..scheme_end].to_ascii_lowercase();
            if scheme_prefix.ends_with("http")
                || scheme_prefix.ends_with("https")
                || scheme_prefix.ends_with("ssh")
                || scheme_prefix.ends_with("git")
            {
                let buf = out.get_or_insert_with(|| String::with_capacity(text.len()));
                let written_up_to = if buf.is_empty() { 0 } else { cursor };
                buf.push_str(&text[written_up_to..auth_start]);
                buf.push_str("***@");
                cursor = at + 1;
                continue;
            }
        }
        if let Some(buf) = out.as_mut() {
            buf.push_str(&text[cursor..auth_start]);
        }
        cursor = auth_start;
    }
    match out {
        Some(mut buf) => {
            buf.push_str(&text[cursor..]);
            Cow::Owned(buf)
        }
        None => Cow::Borrowed(text),
    }
}

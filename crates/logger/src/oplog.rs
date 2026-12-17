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

#[cfg(not(target_family = "wasm"))]
use std::borrow::Cow;
#[cfg(not(target_family = "wasm"))]
use std::collections::HashMap;
use std::collections::VecDeque;
#[cfg(not(target_family = "wasm"))]
use std::fs::{File, OpenOptions};
use std::io;
#[cfg(not(target_family = "wasm"))]
use std::io::{BufRead, BufReader, BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
#[cfg(not(target_family = "wasm"))]
use std::process::ExitStatus;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(target_family = "wasm"))]
use std::sync::mpsc::{self, Sender, SyncSender};
use std::sync::{Mutex, OnceLock};
#[cfg(not(target_family = "wasm"))]
use web_time::Instant;

#[cfg(not(target_family = "wasm"))]
use chrono::NaiveDate;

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
        std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    }
    #[cfg(target_family = "wasm")]
    {
        path.to_path_buf()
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
    if targets.iter().any(|target| target == dir) {
        return true;
    }
    let canonical = normalize_dir(dir);
    targets.iter().any(|target| target == &canonical)
}

#[cfg(not(target_family = "wasm"))]
fn path_matches_targets_cached(
    dir: &Path,
    targets: &[PathBuf],
    canonical_dirs: &mut HashMap<PathBuf, PathBuf>,
) -> bool {
    if targets.iter().any(|target| target == dir) {
        return true;
    }
    let canonical = canonical_dirs
        .entry(dir.to_path_buf())
        .or_insert_with(|| normalize_dir(dir));
    targets.iter().any(|target| target == canonical)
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

/// Records a command immediately when spawned so long-running operations
/// (like `git pull`/`push`/`fetch`) show as running in the Console.
#[cfg(not(target_family = "wasm"))]
pub fn begin_command(directory: &Path, program: &str, arguments: &str) -> u64 {
    let arguments = redact_url_credentials(arguments);
    let id = ACTIVE_ID_FLAG | NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let entry = OpLogEntry {
        id,
        timestamp: now(),
        directory: Some(normalize_dir(directory)),
        kind: OpLogKind::Command {
            program: program.to_owned(),
            arguments: arguments.into_owned(),
            duration_ms: 0,
            exit_code: None,
            running: true,
            succeeded: false,
            stdout_len: 0,
            stdout: String::new(),
            stderr: String::new(),
        },
    };
    lock(active_commands()).insert(id, entry);
    REVISION.fetch_add(1, Ordering::Release);
    id
}

/// Registers the OS process ID of a running command so the UI can cancel it.
#[cfg(not(target_family = "wasm"))]
pub fn set_command_pid(id: u64, pid: u32) {
    set_command_process(id, pid, false);
}

/// Registers the OS process ID and whether the child runs in its own Unix process group.
#[cfg(not(target_family = "wasm"))]
pub fn set_command_process(id: u64, pid: u32, own_process_group: bool) {
    lock(running_pids()).insert(
        id,
        RunningProcess {
            pid,
            own_process_group,
        },
    );
}

/// Unregisters the OS process ID once the command has exited.
#[cfg(not(target_family = "wasm"))]
pub fn clear_command_pid(id: u64) {
    lock(running_pids()).remove(&id);
}

#[cfg(all(unix, not(target_family = "wasm")))]
fn collect_descendant_pids(root_pid: u32) -> Vec<u32> {
    let mut result = Vec::new();
    let mut queue = VecDeque::from([root_pid]);
    while let Some(parent) = queue.pop_front() {
        let Ok(output) = std::process::Command::new("pgrep")
            .args(["-P", &parent.to_string()])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
        else {
            continue;
        };
        for token in String::from_utf8_lossy(&output.stdout).split_whitespace() {
            if let Ok(child_pid) = token.parse::<u32>()
                && child_pid != root_pid
                && !result.contains(&child_pid)
            {
                result.push(child_pid);
                queue.push_back(child_pid);
            }
        }
    }
    result
}

/// Terminates a running command (and its descendants) by log entry ID.
pub fn cancel_command(id: u64) -> bool {
    #[cfg(target_family = "wasm")]
    {
        let _ = id;
        false
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let process = lock(running_pids()).get(&id).copied();
        let Some(process) = process else {
            return false;
        };
        let pid = process.pid;
        #[cfg(unix)]
        {
            let run_kill = |args: &[&str]| -> bool {
                std::process::Command::new("kill")
                    .args(args)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success())
            };
            if process.own_process_group {
                let pgid = format!("-{pid}");
                let _ = run_kill(&["-TERM", "--", &pgid]);
                for _ in 0..15 {
                    if !run_kill(&["-0", "--", &pgid]) {
                        return true;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                let _ = run_kill(&["-KILL", "--", &pgid]);
            } else {
                let mut targets = collect_descendant_pids(pid);
                targets.reverse();
                targets.push(pid);
                let pid_args: Vec<String> = targets.iter().map(u32::to_string).collect();
                let mut term_cmd = std::process::Command::new("kill");
                term_cmd
                    .args(["-TERM", "--"])
                    .args(&pid_args)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null());
                let _ = term_cmd.status();
                let mut alive = true;
                for _ in 0..15 {
                    let any_alive = std::process::Command::new("kill")
                        .args(["-0", "--"])
                        .args(&pid_args)
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status()
                        .is_ok_and(|s| s.success());
                    if !any_alive {
                        alive = false;
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                if alive {
                    let mut kill_cmd = std::process::Command::new("kill");
                    kill_cmd
                        .args(["-KILL", "--"])
                        .args(&pid_args)
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null());
                    let _ = kill_cmd.status();
                }
            }
            true
        }
        #[cfg(not(unix))]
        {
            let _ = process.own_process_group;
            let mut cmd = std::process::Command::new("taskkill");
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000);
            }
            let _ = cmd
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            true
        }
    }
}

/// Streams live stdout/stderr chunks into a running command's active entry,
/// collapsing carriage-return progress updates on the current line.
#[cfg(not(target_family = "wasm"))]
pub fn append_command_output(id: u64, is_stderr: bool, chunk: &[u8]) {
    if chunk.is_empty() {
        return;
    }
    let text = String::from_utf8_lossy(chunk);
    let mut guard = lock(active_commands());
    let Some(entry) = guard.get_mut(&id) else {
        return;
    };
    if let OpLogKind::Command {
        stdout_len,
        stdout,
        stderr,
        ..
    } = &mut entry.kind
    {
        if is_stderr {
            append_live_text(stderr, &text);
        } else {
            *stdout_len = stdout_len.saturating_add(chunk.len());
            append_live_text(stdout, &text);
        }
        REVISION.fetch_add(1, Ordering::Release);
    }
}

#[cfg(not(target_family = "wasm"))]
fn append_live_text(target: &mut String, chunk: &str) {
    for ch in chunk.chars() {
        if ch == '\r' {
            if let Some(pos) = target.rfind('\n') {
                target.truncate(pos + 1);
            } else {
                target.clear();
            }
        } else if target.len() < LIVE_COMMAND_OUTPUT_LIMIT {
            target.push(ch);
        }
    }
}

/// Finalizes a command entry created by [`begin_command`], removing it from
/// active memory and appending the complete record to the daily disk log.
#[cfg(not(target_family = "wasm"))]
#[allow(clippy::too_many_arguments)]
pub fn finish_command(
    id: u64,
    directory: &Path,
    program: &str,
    arguments: &str,
    started: Instant,
    status: Option<ExitStatus>,
    stdout: &[u8],
    stderr: &[u8],
    capture_stdout: bool,
) {
    finish_command_with_stdout_len(
        id,
        directory,
        program,
        arguments,
        started,
        status,
        stdout,
        stdout.len(),
        stderr,
        capture_stdout,
    );
}

/// Like [`finish_command`], but allows callers that stream stdout to pass a
/// slice while preserving the true total `stdout_len`.
#[cfg(not(target_family = "wasm"))]
#[allow(clippy::too_many_arguments)]
pub fn finish_command_with_stdout_len(
    id: u64,
    directory: &Path,
    program: &str,
    arguments: &str,
    started: Instant,
    status: Option<ExitStatus>,
    stdout: &[u8],
    stdout_len: usize,
    stderr: &[u8],
    capture_stdout: bool,
) {
    lock(active_commands()).remove(&id);
    let timestamp = now();
    let elapsed = started.elapsed().as_millis();
    let succeeded = status.is_some_and(|status| status.success());
    let exit_code = status.and_then(|status| status.code());
    let arguments = redact_url_credentials(arguments);
    let stored_stdout = if (capture_stdout || !succeeded) && !stdout.is_empty() {
        redact_url_credentials(&format_captured_output_with_total(stdout, stdout_len)).into_owned()
    } else {
        String::new()
    };
    let mut stored_stderr = redact_url_credentials(&format_captured_output(stderr)).into_owned();
    if !succeeded
        && stored_stderr.is_empty()
        && let Some(reason) = status.and_then(exit_status_reason)
    {
        stored_stderr = reason;
    }

    if is_enabled() {
        let disk_stdout = escape_single_line(&stored_stdout);
        let disk_stderr = escape_single_line(&stored_stderr);
        write_command_to_disk(
            &timestamp,
            directory,
            program,
            &arguments,
            elapsed,
            status,
            stdout_len,
            &disk_stdout,
            &disk_stderr,
        );
        REVISION.fetch_add(1, Ordering::Release);
    } else {
        push_fallback_entry(
            timestamp,
            Some(directory),
            OpLogKind::Command {
                program: program.to_owned(),
                arguments: arguments.into_owned(),
                duration_ms: elapsed,
                exit_code,
                running: false,
                succeeded,
                stdout_len,
                stdout: stored_stdout,
                stderr: stored_stderr,
            },
        );
    }
}

#[cfg(not(target_family = "wasm"))]
pub fn command(
    directory: &Path,
    program: &str,
    arguments: &str,
    started: Instant,
    status: Option<ExitStatus>,
    stderr: &[u8],
    stdout_len: usize,
) {
    let arguments = redact_url_credentials(arguments);
    let timestamp = now();
    let elapsed = started.elapsed().as_millis();
    let succeeded = status.is_some_and(|status| status.success());
    let exit_code = status.and_then(|status| status.code());
    let mut stored_stderr = redact_url_credentials(&format_captured_output(stderr)).into_owned();
    if !succeeded
        && stored_stderr.is_empty()
        && let Some(reason) = status.and_then(exit_status_reason)
    {
        stored_stderr = reason;
    }

    if is_enabled() {
        let disk_stderr = escape_single_line(&stored_stderr);
        write_command_to_disk(
            &timestamp,
            directory,
            program,
            &arguments,
            elapsed,
            status,
            stdout_len,
            "",
            &disk_stderr,
        );
        REVISION.fetch_add(1, Ordering::Release);
    } else {
        push_fallback_entry(
            timestamp,
            Some(directory),
            OpLogKind::Command {
                program: program.to_owned(),
                arguments: arguments.into_owned(),
                duration_ms: elapsed,
                exit_code,
                running: false,
                succeeded,
                stdout_len,
                stdout: String::new(),
                stderr: stored_stderr,
            },
        );
    }
}

#[cfg(not(target_family = "wasm"))]
#[allow(clippy::too_many_arguments)]
fn format_command_disk_line(
    directory: &Path,
    program: &str,
    arguments: &str,
    elapsed: u128,
    status: Option<ExitStatus>,
    stdout_len: usize,
    disk_stdout: &str,
    disk_stderr: &str,
) -> String {
    let outcome = match status {
        Some(status) if status.success() => "ok".to_string(),
        Some(status) => format!("exit {}", status.code().unwrap_or(-1)),
        None => "spawn-failed".to_string(),
    };
    let escaped_program = escape_single_line(program);
    let escaped_arguments = escape_single_line(arguments);
    let mut line = if escaped_arguments.is_empty() {
        format!(
            "[git] {outcome} {elapsed}ms {} {escaped_program}",
            display(directory)
        )
    } else {
        format!(
            "[git] {outcome} {elapsed}ms {} {escaped_program} {escaped_arguments}",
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
    line.trim_end().to_owned()
}

#[cfg(not(target_family = "wasm"))]
#[allow(clippy::too_many_arguments)]
fn write_command_to_disk(
    timestamp: &str,
    directory: &Path,
    program: &str,
    arguments: &str,
    elapsed: u128,
    status: Option<ExitStatus>,
    stdout_len: usize,
    disk_stdout: &str,
    disk_stderr: &str,
) {
    if !is_enabled() {
        return;
    }
    let line = format_command_disk_line(
        directory,
        program,
        arguments,
        elapsed,
        status,
        stdout_len,
        disk_stdout,
        disk_stderr,
    );
    write_with_timestamp(timestamp, format_args!("{line}"));
}

#[cfg(not(target_family = "wasm"))]
fn is_enabled() -> bool {
    #[cfg(not(target_family = "wasm"))]
    {
        SINK.get()
            .and_then(|slot| slot.lock().ok())
            .is_some_and(|sink| sink.is_some())
    }
    #[cfg(target_family = "wasm")]
    {
        false
    }
}

#[cfg(not(target_family = "wasm"))]
fn spawn_writer_thread(
    mut directory: PathBuf,
    mut date: String,
    file: File,
    mut retention_days: Option<u32>,
) -> Sender<WriterCommand> {
    let (tx, rx) = mpsc::channel::<WriterCommand>();
    let _ = std::thread::Builder::new()
        .name("githunk-oplog-writer".to_owned())
        .spawn(move || {
            let mut writer = BufWriter::new(file);
            while let Ok(first) = rx.recv() {
                let mut dirty = false;
                let mut pending = Some(first);
                while let Some(cmd) = pending.take().or_else(|| rx.try_recv().ok()) {
                    match cmd {
                        WriterCommand::Line(line) => {
                            let current_date = today();
                            if current_date != date {
                                let _ = writer.flush();
                                if let Ok(new_file) = open(&directory, &current_date) {
                                    writer = BufWriter::new(new_file);
                                    date = current_date;
                                    if retention_days.is_some() {
                                        let prune_dir = directory.clone();
                                        let days = retention_days;
                                        let _ = std::thread::Builder::new()
                                            .name("githunk-oplog-prune".to_owned())
                                            .spawn(move || {
                                                if prune_directory(&prune_dir, days) {
                                                    REVISION.fetch_add(1, Ordering::Release);
                                                    crate::app_log::bump_revision();
                                                }
                                            });
                                    }
                                }
                            }
                            let _ = writer.write_all(line.as_bytes());
                            dirty = true;
                        }
                        WriterCommand::SetRetention(days) => {
                            retention_days = days;
                        }
                        WriterCommand::Reopen {
                            directory: new_dir,
                            date: new_date,
                            retention_days: new_retention,
                            ack,
                        } => {
                            let _ = writer.flush();
                            dirty = false;
                            let res = open(&new_dir, &new_date).map(|new_file| {
                                directory = new_dir;
                                date = new_date;
                                retention_days = new_retention;
                                writer = BufWriter::new(new_file);
                            });
                            let _ = ack.send(res);
                        }
                        WriterCommand::Flush(ack) => {
                            if dirty {
                                let _ = writer.flush();
                                dirty = false;
                            }
                            let _ = ack.send(());
                        }
                    }
                }
                if dirty {
                    let _ = writer.flush();
                }
            }
            let _ = writer.flush();
        });
    tx
}

#[cfg(not(target_family = "wasm"))]
fn flush_tx(tx: &Sender<WriterCommand>) {
    let (ack_tx, ack_rx) = mpsc::sync_channel(1);
    if tx.send(WriterCommand::Flush(ack_tx)).is_ok() {
        let _ = ack_rx.recv();
    }
}

#[cfg(not(target_family = "wasm"))]
fn flush_sink() {
    let tx = SINK
        .get()
        .and_then(|slot| slot.lock().ok())
        .and_then(|guard| guard.as_ref().map(|sink| sink.tx.clone()));
    if let Some(tx) = tx {
        flush_tx(&tx);
    }
}

#[cfg(not(target_family = "wasm"))]
fn write_with_timestamp(timestamp: &str, arguments: std::fmt::Arguments<'_>) {
    let tx = SINK
        .get()
        .and_then(|slot| slot.lock().ok())
        .and_then(|guard| guard.as_ref().map(|sink| sink.tx.clone()));
    let Some(tx) = tx else {
        return;
    };
    let line = format!("{timestamp} {arguments}\n");
    let _ = tx.send(WriterCommand::Line(line));
}

#[cfg(not(target_family = "wasm"))]
fn open(directory: &Path, date: &str) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(directory.join(format!("githunk-{date}.log")))
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn sorted_log_files(directory: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("githunk-") && name.ends_with(".log"))
        })
        .collect();
    files.sort();
    files
}

/// Releases any cached parsed disk log entries from memory.
pub fn release_disk_cache() {
    #[cfg(not(target_family = "wasm"))]
    {
        *lock(disk_cache()) = None;
    }
}

#[cfg(not(target_family = "wasm"))]
fn select_tail_log_files(directory: &Path) -> Vec<PathBuf> {
    let all = sorted_log_files(directory);
    let mut selected = Vec::new();
    let mut acc_bytes = 0u64;
    for path in all.into_iter().rev() {
        let len = std::fs::metadata(&path).map_or(0, |m| m.len());
        if selected.is_empty() || acc_bytes.saturating_add(len) <= DISK_CACHE_MAX_TAIL_BYTES {
            acc_bytes = acc_bytes.saturating_add(len);
            selected.push(path);
        } else {
            break;
        }
    }
    selected.reverse();
    selected
}

#[cfg(not(target_family = "wasm"))]
fn sync_disk_cache<'a>(
    slot: &'a mut Option<DiskLogCache>,
    directory: &Path,
) -> &'a mut DiskLogCache {
    let files = select_tail_log_files(directory);
    let needs_reset = match slot.as_ref() {
        None => true,
        Some(cache) => {
            cache.directory != directory
                || cache.files.len() > files.len()
                || cache.files.iter().enumerate().any(|(idx, old_path)| {
                    files.get(idx) != Some(old_path) || {
                        let prev_bytes = cache
                            .file_states
                            .get(old_path)
                            .map_or(0, |(bytes, _)| *bytes);
                        let cur_bytes = std::fs::metadata(old_path).map_or(0, |m| m.len());
                        cur_bytes < prev_bytes
                    }
                })
        }
    };
    if needs_reset {
        *slot = Some(DiskLogCache::new(directory.to_path_buf()));
    }
    let cache = slot.as_mut().expect("disk cache initialized");
    let mut raw_buf = Vec::new();
    for (file_idx, path) in files.iter().enumerate() {
        let Ok(meta) = std::fs::metadata(path) else {
            continue;
        };
        let (mut bytes_read, mut lines_read) =
            cache.file_states.get(path).copied().unwrap_or((0, 0));
        if meta.len() <= bytes_read {
            continue;
        }
        let Ok(mut file) = File::open(path) else {
            continue;
        };
        let mut seek_offset = bytes_read;
        let mut discard_first_partial = false;
        if seek_offset == 0 && meta.len() > DISK_CACHE_MAX_TAIL_BYTES {
            seek_offset = meta.len() - DISK_CACHE_MAX_TAIL_BYTES;
            discard_first_partial = true;
        }
        if seek_offset > 0 && file.seek(SeekFrom::Start(seek_offset)).is_err() {
            continue;
        }
        bytes_read = seek_offset;
        let mut reader = BufReader::new(file);
        if discard_first_partial {
            raw_buf.clear();
            if let Ok(skipped) = reader.read_until(b'\n', &mut raw_buf) {
                bytes_read = bytes_read.saturating_add(skipped as u64);
            }
        }
        let mut pending_record: Option<(u64, String)> = None;
        let flush_pending =
            |pending: &mut Option<(u64, String)>, file_idx: usize, cache: &mut DiskLogCache| {
                let Some((start_line, raw)) = pending.take() else {
                    return;
                };
                let Some((timestamp, rest)) = split_timestamp_prefix(&raw) else {
                    return;
                };
                let id = ((file_idx as u64 + 1) << 32) | start_line;
                if rest.starts_with("[app][") {
                    if let Some(entry) = crate::app_log::parse_disk_line(id, timestamp, rest) {
                        push_bounded(&mut cache.app_entries, entry, DISK_CACHE_MAX_ENTRIES);
                    }
                } else if let Some(entry) = parse_repo_disk_line(id, timestamp, rest) {
                    push_bounded(&mut cache.repo_entries, entry, DISK_CACHE_MAX_ENTRIES);
                }
            };
        loop {
            raw_buf.clear();
            let Ok(read) = reader.read_until(b'\n', &mut raw_buf) else {
                break;
            };
            if read == 0 {
                break;
            }
            bytes_read = bytes_read.saturating_add(read as u64);
            lines_read = lines_read.saturating_add(1);
            let lossy = String::from_utf8_lossy(&raw_buf);
            let line = lossy.trim_end_matches(['\r', '\n']);
            if split_timestamp_prefix(line).is_some() {
                flush_pending(&mut pending_record, file_idx, cache);
                pending_record = Some((lines_read, line.to_owned()));
            } else if let Some((_, ref mut raw)) = pending_record {
                raw.push('\n');
                raw.push_str(line);
            }
        }
        flush_pending(&mut pending_record, file_idx, cache);
        cache
            .file_states
            .insert(path.clone(), (bytes_read, lines_read));
    }
    cache.files = files;
    cache
}

pub(crate) fn stream_app_entries_from_disk(
    directory: &Path,
    watermark: Option<&str>,
) -> Vec<crate::app_log::AppLogEntry> {
    #[cfg(target_family = "wasm")]
    {
        let _ = (directory, watermark);
        Vec::new()
    }
    #[cfg(not(target_family = "wasm"))]
    {
        flush_sink();
        let mut guard = lock(disk_cache());
        let cache = sync_disk_cache(&mut guard, directory);
        match watermark {
            None => cache.app_entries.iter().cloned().collect(),
            Some(wm) => cache
                .app_entries
                .iter()
                .filter(|entry| entry.timestamp.as_str() > wm)
                .cloned()
                .collect(),
        }
    }
}

#[cfg(not(target_family = "wasm"))]
fn stream_entries_from_disk(directory: &Path, targets: &[PathBuf]) -> Vec<OpLogEntry> {
    flush_sink();
    let watermark = {
        let map = lock(cleared_before());
        targets
            .iter()
            .filter_map(|target| map.get(target))
            .max()
            .cloned()
    };
    let mut guard = lock(disk_cache());
    let cache = sync_disk_cache(&mut guard, directory);
    let canonical_dirs = &mut cache.canonical_dirs;
    let mut results = Vec::new();
    for entry in &cache.repo_entries {
        if let Some(ref wm) = watermark
            && entry.timestamp.as_str() <= wm.as_str()
        {
            continue;
        }
        if entry
            .directory
            .as_deref()
            .is_some_and(|dir| path_matches_targets_cached(dir, targets, canonical_dirs))
        {
            results.push(entry.clone());
        }
    }
    results
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn split_timestamp_prefix(line: &str) -> Option<(String, &str)> {
    // Timestamp format: "YYYY-MM-DD HH:MM:SS.mmm +ZZZZ " (29 chars + space)
    if line.len() < 31 {
        return None;
    }
    let bytes = line.as_bytes();
    if bytes[4] == b'-' && bytes[7] == b'-' && bytes[10] == b' ' && bytes[29] == b' ' {
        return Some((line[..29].to_owned(), &line[30..]));
    }
    None
}

#[cfg(not(target_family = "wasm"))]
fn parse_dir_field(after_dir: &str) -> Option<(PathBuf, &str)> {
    if let Some(rest) = after_dir.strip_prefix('"') {
        let mut dir = String::new();
        let mut chars = rest.char_indices();
        while let Some((idx, ch)) = chars.next() {
            match ch {
                '\\' => {
                    let (_, escaped) = chars.next()?;
                    match escaped {
                        '\\' => dir.push('\\'),
                        '"' => dir.push('"'),
                        'n' => dir.push('\n'),
                        other => {
                            dir.push('\\');
                            dir.push(other);
                        }
                    }
                }
                '"' => {
                    let after_quote = rest[idx + 1..].strip_prefix(' ')?;
                    return Some((PathBuf::from(dir), after_quote));
                }
                other => dir.push(other),
            }
        }
        None
    } else {
        let (dir_str, rest) = after_dir.split_once(' ')?;
        Some((PathBuf::from(dir_str), rest))
    }
}

#[cfg(not(target_family = "wasm"))]
fn parse_repo_disk_line(id: u64, timestamp: String, rest: &str) -> Option<OpLogEntry> {
    if let Some(after_action) = rest.strip_prefix("[action] ") {
        let (directory, body) = if let Some(after_dir) = after_action.strip_prefix("dir=") {
            match parse_dir_field(after_dir) {
                Some((dir, b)) => (Some(dir), b),
                None => (None, after_action),
            }
        } else {
            (None, after_action)
        };
        let (name, detail) = match body.split_once(' ') {
            Some((n, d)) => (n.to_owned(), d.replace("\\n", "\n")),
            None => (body.to_owned(), String::new()),
        };
        return Some(OpLogEntry {
            id,
            timestamp,
            directory,
            kind: OpLogKind::Action { name, detail },
        });
    }
    if let Some(after_git) = rest.strip_prefix("[git] ")
        && let Some((directory, kind)) = parse_git_disk_line(after_git)
    {
        return Some(OpLogEntry {
            id,
            timestamp,
            directory: Some(directory),
            kind,
        });
    }
    None
}

#[cfg(not(target_family = "wasm"))]
fn parse_git_disk_line(rest: &str) -> Option<(PathBuf, OpLogKind)> {
    // Format: `<outcome> <elapsed>ms dir=<dir> <program> <arguments>[ stdout=<N>B][ out=...][ stderr=...]`
    let (succeeded, exit_code, after_outcome) = if let Some(r) = rest.strip_prefix("ok ") {
        (true, Some(0), r)
    } else if let Some(r) = rest.strip_prefix("spawn-failed ") {
        (false, None, r)
    } else {
        let r = rest.strip_prefix("exit ")?;
        let (code_str, r) = r.split_once(' ')?;
        (false, code_str.parse::<i32>().ok(), r)
    };

    let (elapsed_str, after_elapsed) = after_outcome.split_once("ms ")?;
    let duration_ms = elapsed_str.parse::<u128>().ok()?;

    let after_dir = after_elapsed.strip_prefix("dir=")?;
    let (directory, mut cmd_and_tail) = parse_dir_field(after_dir)?;

    // Strip optional trailing ` stderr=...`, ` out=...`, ` stdout=<N>B`
    let mut stderr = String::new();
    if let Some((before, err_part)) = cmd_and_tail.rsplit_once(" stderr=") {
        stderr = err_part.replace("\\n", "\n");
        cmd_and_tail = before;
    }
    let mut stdout = String::new();
    if let Some((before, out_part)) = cmd_and_tail.rsplit_once(" out=") {
        stdout = out_part.replace("\\n", "\n");
        cmd_and_tail = before;
    }
    let mut stdout_len = stdout.len();
    if let Some((before, len_part)) = cmd_and_tail.rsplit_once(" stdout=")
        && let Some(num_str) = len_part.strip_suffix('B')
        && let Ok(parsed_len) = num_str.parse::<usize>()
    {
        stdout_len = parsed_len;
        cmd_and_tail = before;
    }

    let (program, arguments) = match cmd_and_tail.split_once(' ') {
        Some((p, a)) => (p.replace("\\n", "\n"), a.replace("\\n", "\n")),
        None => (cmd_and_tail.replace("\\n", "\n"), String::new()),
    };

    Some((
        directory,
        OpLogKind::Command {
            program,
            arguments,
            duration_ms,
            exit_code,
            running: false,
            succeeded,
            stdout_len,
            stdout,
            stderr,
        },
    ))
}

/// Removes daily log files older than `retention_days` (measured by the date
/// embedded in `githunk-YYYY-MM-DD.log`). Returns `true` if any file was removed.
#[cfg(not(target_family = "wasm"))]
pub fn prune_directory(directory: &Path, retention_days: Option<u32>) -> bool {
    let Some(days) = retention_days else {
        return false;
    };
    let days = i64::from(days.max(1));
    let today_date = chrono::Local::now().date_naive();
    let mut removed = false;
    for path in sorted_log_files(directory) {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(date_str) = name
            .strip_prefix("githunk-")
            .and_then(|rest| rest.strip_suffix(".log"))
        else {
            continue;
        };
        let Ok(file_date) = NaiveDate::parse_from_str(date_str, "%Y-%m-%d") else {
            continue;
        };
        if (today_date - file_date).num_days() >= days && std::fs::remove_file(&path).is_ok() {
            removed = true;
        }
    }
    if removed {
        invalidate_disk_cache();
    }
    removed
}

fn now() -> String {
    chrono::Local::now()
        .format("%Y-%m-%d %H:%M:%S%.3f %z")
        .to_string()
}

#[cfg(not(target_family = "wasm"))]
fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

#[cfg(not(target_family = "wasm"))]
fn display(path: &Path) -> String {
    let escaped = escape_single_line(&path.to_string_lossy());
    if escaped.contains(|c: char| c.is_whitespace() || c == '"' || c == '\\') {
        let quoted = escaped.replace('\\', "\\\\").replace('"', "\\\"");
        format!("dir=\"{quoted}\"")
    } else {
        format!("dir={escaped}")
    }
}

/// Escapes newlines so every log record stays on a single streamable line
/// without truncating any content.
fn escape_single_line(text: &str) -> String {
    text.replace('\r', "")
        .replace('\n', "\\n")
        .trim()
        .to_owned()
}

/// Preserves full multi-line output (collapsing `\r` progress overwrites)
/// without truncating characters.
#[cfg(not(target_family = "wasm"))]
fn normalize_multiline(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n");
    let mut out = String::with_capacity(normalized.len());
    for ch in normalized.chars() {
        if ch == '\r' {
            if let Some(pos) = out.rfind('\n') {
                out.truncate(pos + 1);
            } else {
                out.clear();
            }
        } else {
            out.push(ch);
        }
    }
    out.trim().to_string()
}

/// Formats captured command output for disk persistence and Console display.
///
/// Detects raw binary blobs (e.g. image/archive data from `git show` or
/// `git cat-file`) so the log file and UI never store raw binary bytes,
/// while rendering Git's machine-readable text delimiters (`\x1e`, `\x1f`,
/// `\0`) as readable line/column separators instead of control-char boxes.
#[cfg(not(target_family = "wasm"))]
fn format_captured_output(bytes: &[u8]) -> String {
    format_captured_output_with_total(bytes, bytes.len())
}

#[cfg(not(target_family = "wasm"))]
fn format_captured_output_with_total(bytes: &[u8], total_len: usize) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    let total = total_len.max(bytes.len());
    if looks_like_binary(bytes) {
        return format!("<binary output: {total} bytes>");
    }
    let text = String::from_utf8_lossy(bytes);
    let mut readable = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\x1e' | '\0' => readable.push('\n'),
            '\x1f' => readable.push_str(" | "),
            _ => readable.push(ch),
        }
    }
    normalize_multiline(&readable)
}

#[cfg(not(target_family = "wasm"))]
fn looks_like_binary(bytes: &[u8]) -> bool {
    let sample = &bytes[..bytes.len().min(8192)];
    if sample.starts_with(b"\x89PNG\r\n\x1a\n")
        || sample.starts_with(b"\xff\xd8\xff")
        || sample.starts_with(b"GIF8")
        || sample.starts_with(b"%PDF-")
        || sample.starts_with(b"PK\x03\x04")
        || sample.starts_with(b"\x1f\x8b")
    {
        return true;
    }
    let bad_ctrl = sample
        .iter()
        .filter(|&&b| b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0 | 0x1e | 0x1f))
        .count();
    if bad_ctrl * 20 > sample.len() {
        return true;
    }
    let decoded = String::from_utf8_lossy(sample);
    let replacements = decoded.chars().filter(|&c| c == '\u{FFFD}').count();
    replacements * 10 > sample.len().max(1)
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

#[cfg(not(target_family = "wasm"))]
fn exit_status_reason(status: ExitStatus) -> Option<String> {
    if status.success() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            let name = match signal {
                1 => Some("SIGHUP"),
                2 => Some("SIGINT"),
                3 => Some("SIGQUIT"),
                4 => Some("SIGILL"),
                6 => Some("SIGABRT"),
                8 => Some("SIGFPE"),
                9 => Some("SIGKILL"),
                11 => Some("SIGSEGV"),
                13 => Some("SIGPIPE"),
                14 => Some("SIGALRM"),
                15 => Some("SIGTERM"),
                #[cfg(target_os = "macos")]
                10 => Some("SIGBUS"),
                #[cfg(target_os = "linux")]
                7 => Some("SIGBUS"),
                _ => None,
            };
            return Some(match name {
                Some(name) => format!("Process terminated by signal {signal} ({name})"),
                None => format!("Process terminated by signal {signal}"),
            });
        }
    }
    None
}

#[cfg(all(test, not(target_family = "wasm")))]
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
    fn writes_untruncated_output_and_streams_back_from_disk() {
        let root = temp_dir("stream");
        let repo_dir = temp_dir("stream-repo");
        let long_err = "e".repeat(5000);
        let log_file = root.join(format!("githunk-{}.log", today()));
        let sample = format!(
            "2026-12-12 10:00:00.000 +0800 [app][INFO][repo] open-repo (12ms) {repo}\n\
             2026-12-12 10:00:01.000 +0800 [action] dir={repo} git-op refresh-fetch-all\n\
             2026-12-12 10:00:02.000 +0800 [git] exit 1 350ms dir={repo} git fetch --all --prune stdout=42B stderr={long_err}\n",
            repo = repo_dir.display()
        );
        std::fs::write(&log_file, sample).unwrap();

        let targets = normalized_targets(std::slice::from_ref(&repo_dir));
        let repo_entries = stream_entries_from_disk(&root, &targets);
        assert_eq!(repo_entries.len(), 2);
        assert!(matches!(
            &repo_entries[1].kind,
            OpLogKind::Command { stderr, .. } if stderr.len() == 5000
        ));

        let summary = storage_summary_in(&root);
        assert_eq!(summary.files, 1);
        assert!(summary.total_bytes > 5000);

        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(repo_dir).unwrap();
    }

    #[test]
    fn escapes_newlines_without_truncating_long_lines() {
        let long = "x".repeat(4000);
        let escaped = escape_single_line(&long);
        assert_eq!(escaped.len(), 4000);
        assert_eq!(escape_single_line("a\nb\r\nc"), "a\\nb\\nc");
    }

    #[test]
    fn prunes_only_files_older_than_configured_retention_days() {
        let root = temp_dir("retention");
        let today_date = chrono::Local::now().date_naive();
        let old_date = today_date - chrono::Duration::days(15);
        let recent_date = today_date - chrono::Duration::days(2);
        let old_file = root.join(format!("githunk-{}.log", old_date.format("%Y-%m-%d")));
        let recent_file = root.join(format!("githunk-{}.log", recent_date.format("%Y-%m-%d")));
        std::fs::write(&old_file, "old\n").unwrap();
        std::fs::write(&recent_file, "recent\n").unwrap();

        // None keeps all files indefinitely.
        assert!(!prune_directory(&root, None));
        assert!(old_file.exists());
        assert!(recent_file.exists());

        // 7-day retention removes the 15-day-old file and preserves the 2-day-old file.
        assert!(prune_directory(&root, Some(7)));
        assert!(!old_file.exists());
        assert!(recent_file.exists());

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn formats_machine_delimited_git_output_readably_and_summarizes_binary() {
        let log_out = b"abc123\x1fparent1\x1fJarven\x1fjarven@example.com\x1ffeat: test\x1e";
        assert_eq!(
            format_captured_output(log_out),
            "abc123 | parent1 | Jarven | jarven@example.com | feat: test"
        );

        let nul_out = b"src/main.rs\0src/lib.rs\0";
        assert_eq!(format_captured_output(nul_out), "src/main.rs\nsrc/lib.rs");

        let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
        assert_eq!(format_captured_output(png), "<binary output: 16 bytes>");
    }

    #[test]
    fn disk_cache_caps_entries_and_releases_memory() {
        let root = temp_dir("cap");
        let repo_dir = temp_dir("cap-repo");
        let log_file = root.join(format!("githunk-{}.log", today()));
        let total = DISK_CACHE_MAX_ENTRIES + 50;
        let mut content = String::new();
        for i in 0..total {
            let sec = (i / 1000) % 60;
            let ms = i % 1000;
            content.push_str(&format!(
                "2026-12-12 09:00:{sec:02}.{ms:03} +0800 [action] dir={} step {i}\n",
                repo_dir.display()
            ));
        }
        std::fs::write(&log_file, content).unwrap();

        let targets = normalized_targets(std::slice::from_ref(&repo_dir));
        let entries = stream_entries_from_disk(&root, &targets);
        assert_eq!(entries.len(), DISK_CACHE_MAX_ENTRIES);

        release_disk_cache();
        assert!(
            lock(disk_cache())
                .as_ref()
                .is_none_or(|cache| cache.directory != root)
        );

        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(repo_dir).unwrap();
    }

    #[test]
    fn multiline_arguments_escape_on_disk_and_preserve_stdout_stderr() {
        let root = temp_dir("multiline-args");
        let repo_dir = temp_dir("multiline-args-repo");
        let log_file = root.join(format!("githunk-{}.log", today()));
        let args = "commit -m Merge branch 'feat' into main\n\nConflicts:\nsrc/app.vue";
        let out = "[main 09b3eaeb12] Merge branch 'feat' into main";
        let err = "14:09:34.472 read-cache.c:2363 performance: 0.003s: read cache\n14:09:45.130 trace.c:416 performance: 10.663s: git command";
        let disk_line = format_command_disk_line(
            &repo_dir,
            "git",
            args,
            10_714,
            None,
            out.len(),
            &escape_single_line(out),
            &escape_single_line(err),
        );
        assert!(
            !disk_line.contains('\n'),
            "disk record must stay single-line"
        );
        let record = format!("2026-12-12 14:09:45.153 +0800 {disk_line}\n");
        std::fs::write(&log_file, record).unwrap();

        let targets = normalized_targets(std::slice::from_ref(&repo_dir));
        let entries = stream_entries_from_disk(&root, &targets);
        assert_eq!(entries.len(), 1);
        match &entries[0].kind {
            OpLogKind::Command {
                program,
                arguments,
                duration_ms,
                stdout_len,
                stdout,
                stderr,
                ..
            } => {
                assert_eq!(program, "git");
                assert_eq!(arguments, args);
                assert_eq!(*duration_ms, 10_714);
                assert_eq!(*stdout_len, out.len());
                assert_eq!(stdout, out);
                assert_eq!(stderr, err);
            }
            other => panic!("expected Command, got {other:?}"),
        }

        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(repo_dir).unwrap();
    }

    #[test]
    fn legacy_multiline_disk_record_recovers_stdout_and_stderr() {
        let root = temp_dir("legacy-multiline");
        let repo_dir = temp_dir("legacy-multiline-repo");
        let log_file = root.join(format!("githunk-{}.log", today()));
        let sample = format!(
            "2026-12-12 14:09:45.153 +0800 [git] ok 10714ms dir={repo} git commit -m Merge branch 'feat' into main\n\nConflicts:\nsrc/app.vue stdout=47B out=[main 09b3eaeb12] Merge branch 'feat' into main stderr=14:09:34.472 read-cache.c:2363 performance: 0.003s\\n14:09:45.130 trace.c:416 performance: 10.663s\n2026-12-12 14:09:46.000 +0800 [app][INFO][git] commit (10866ms) {repo}\n",
            repo = repo_dir.display()
        );
        std::fs::write(&log_file, sample).unwrap();

        let targets = normalized_targets(std::slice::from_ref(&repo_dir));
        let entries = stream_entries_from_disk(&root, &targets);
        assert_eq!(entries.len(), 1);
        match &entries[0].kind {
            OpLogKind::Command {
                arguments,
                stdout_len,
                stdout,
                stderr,
                ..
            } => {
                assert_eq!(
                    arguments,
                    "commit -m Merge branch 'feat' into main\n\nConflicts:\nsrc/app.vue"
                );
                assert_eq!(*stdout_len, 47);
                assert_eq!(stdout, "[main 09b3eaeb12] Merge branch 'feat' into main");
                assert!(
                    stderr.contains("performance: 10.663s"),
                    "expected trace stderr to be recovered, got: {stderr}"
                );
            }
            other => panic!("expected Command, got {other:?}"),
        }

        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(repo_dir).unwrap();
    }

    #[test]
    fn disk_records_round_trip_repository_paths_with_spaces() {
        let root = temp_dir("space-path-root");
        let repo_dir = root.join("my repo with spaces");
        std::fs::create_dir_all(&repo_dir).unwrap();
        let log_file = root.join(format!("githunk-{}.log", today()));

        let action_line = format!(
            "2026-12-12 14:09:45.153 +0800 [action] {} stage-file src/main.rs\n",
            display(&repo_dir)
        );
        let git_line = format!(
            "2026-12-12 14:09:46.000 +0800 [git] ok 12ms {} git status\n",
            display(&repo_dir)
        );
        std::fs::write(&log_file, format!("{action_line}{git_line}")).unwrap();

        let targets = normalized_targets(std::slice::from_ref(&repo_dir));
        let entries = stream_entries_from_disk(&root, &targets);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].directory.as_deref(), Some(repo_dir.as_path()));
        assert_eq!(entries[1].directory.as_deref(), Some(repo_dir.as_path()));
        assert!(matches!(
            &entries[0].kind,
            OpLogKind::Action { name, detail } if name == "stage-file" && detail == "src/main.rs"
        ));
        assert!(matches!(
            &entries[1].kind,
            OpLogKind::Command { program, arguments, .. } if program == "git" && arguments == "status"
        ));

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn redacts_url_credentials_and_survives_invalid_utf8_log_lines() {
        assert_eq!(
            redact_url_credentials("fetch https://user:s3cr3t@github.com/org/repo.git"),
            "fetch https://***@github.com/org/repo.git"
        );
        assert_eq!(
            redact_url_credentials("clone ssh://token@example.com/a/b"),
            "clone ssh://***@example.com/a/b"
        );

        let root = temp_dir("non-utf8-oplog");
        let repo_dir = root.join("repo");
        std::fs::create_dir_all(&repo_dir).unwrap();
        let log_file = root.join(format!("githunk-{}.log", today()));
        let mut raw = Vec::new();
        raw.extend_from_slice(
            format!(
                "2026-12-12 14:09:45.153 +0800 [git] ok 1ms {} git log ",
                display(&repo_dir)
            )
            .as_bytes(),
        );
        raw.extend_from_slice(b"\xff\xfe\n");
        raw.extend_from_slice(
            format!(
                "2026-12-12 14:09:46.000 +0800 [git] ok 2ms {} git status\n",
                display(&repo_dir)
            )
            .as_bytes(),
        );
        std::fs::write(&log_file, raw).unwrap();

        let targets = normalized_targets(std::slice::from_ref(&repo_dir));
        let entries = stream_entries_from_disk(&root, &targets);
        assert_eq!(entries.len(), 2);
        std::fs::remove_dir_all(root).unwrap();
    }
}

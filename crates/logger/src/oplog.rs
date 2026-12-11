//! Append-only record of what GitHunk asked Git to do.
//!
//! Every command that goes through `GitCli` lands here with its
//! working directory, argument vector, exit status, duration and error output,
//! so a state change in a repository can be traced back to the action that
//! caused it. The log is off until the application enables it, which keeps test
//! runs from writing to the user's home directory.

use std::collections::{HashMap, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

const OUTPUT_LIMIT: usize = 1200;
const MEMORY_OUTPUT_LIMIT: usize = 64 * 1024;
const KEEP_FILES: usize = 30;
const MEMORY_LIMIT: usize = 500;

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

struct Sink {
    directory: PathBuf,
    date: String,
    file: File,
}

#[derive(Clone, Copy, Debug)] 
struct RunningProcess {
    pid: u32,
    own_process_group: bool,
}

static SINK: OnceLock<Mutex<Option<Sink>>> = OnceLock::new();
static MEMORY: OnceLock<Mutex<VecDeque<OpLogEntry>>> = OnceLock::new();
static RUNNING_PIDS: OnceLock<Mutex<HashMap<u64, RunningProcess>>> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static REVISION: AtomicU64 = AtomicU64::new(0);

fn memory_buffer() -> &'static Mutex<VecDeque<OpLogEntry>> {
    MEMORY.get_or_init(|| Mutex::new(VecDeque::with_capacity(256)))
}

fn running_pids() -> &'static Mutex<HashMap<u64, RunningProcess>> {
    RUNNING_PIDS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn normalize_dir(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn push_memory_entry(timestamp: String, directory: Option<&Path>, kind: OpLogKind) -> u64 {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let entry = OpLogEntry {
        id,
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
    id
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
                "{} [git] {outcome} {duration_ms}ms {program} {arguments}",
                entry.timestamp
            );
            if *stdout_len > 0 {
                line.push_str(&format!(" stdout={stdout_len}B"));
            }
            if !stdout.is_empty() {
                line.push_str(&format!(" out={}", clip(stdout)));
            }
            if !stderr.is_empty() {
                line.push_str(&format!(" stderr={}", clip(stderr)));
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

/// Starts writing to `<directory>/githunk-YYYY-MM-DD.log`. A new file is opened
/// when the date changes, so a long-running window still gets daily files.
pub fn enable(directory: impl AsRef<Path>) -> io::Result<()> {
    let directory = directory.as_ref().to_path_buf();
    std::fs::create_dir_all(&directory)?;
    hydrate_from_disk(&directory);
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
    write_with_timestamp(
        &timestamp,
        format_args!("[action] {} {name} {detail}", display(directory)),
    );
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

/// Records a command immediately when spawned so long-running operations
/// (like `git pull`/`push`/`fetch`) show as running in the Repo Log.
pub fn begin_command(directory: &Path, program: &str, arguments: &str) -> u64 {
    let timestamp = now();
    push_memory_entry(
        timestamp,
        Some(directory),
        OpLogKind::Command {
            program: program.to_owned(),
            arguments: arguments.to_owned(),
            duration_ms: 0,
            exit_code: None,
            running: true,
            succeeded: false,
            stdout_len: 0,
            stdout: String::new(),
            stderr: String::new(),
        },
    )
}

/// Registers the OS process ID of a running command so the UI can cancel it.
pub fn set_command_pid(id: u64, pid: u32) {
    set_command_process(id, pid, false);
}

/// Registers the OS process ID and whether the child runs in its own Unix process group.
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
pub fn clear_command_pid(id: u64) {
    lock(running_pids()).remove(&id);
}

#[cfg(unix)]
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
    let process = lock(running_pids()).get(&id).copied();
    let Some(process) = process else {
        return false;
    };
    let pid = process.pid;
    #[cfg(unix)]
    {
        if process.own_process_group {
            let pgid = format!("-{pid}");
            let _ = std::process::Command::new("kill")
                .args(["-TERM", "--", &pgid])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            let _ = std::process::Command::new("kill")
                .args(["-KILL", "--", &pgid])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        } else {
            let mut targets = collect_descendant_pids(pid);
            targets.reverse();
            targets.push(pid);
            let pid_args: Vec<String> = targets.iter().map(u32::to_string).collect();
            for signal in ["-TERM", "-KILL"] {
                let _ = std::process::Command::new("kill")
                    .arg(signal)
                    .arg("--")
                    .args(&pid_args)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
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

/// Streams live stdout/stderr chunks into a running command's in-memory entry,
/// collapsing carriage-return progress updates on the current line.
pub fn append_command_output(id: u64, is_stderr: bool, chunk: &[u8]) {
    if chunk.is_empty() {
        return;
    }
    let text = String::from_utf8_lossy(chunk);
    let mut guard = lock(memory_buffer());
    let Some(entry) = guard.iter_mut().find(|entry| entry.id == id) else {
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

fn append_live_text(target: &mut String, chunk: &str) {
    for ch in chunk.chars() {
        if ch == '\r' {
            if let Some(pos) = target.rfind('\n') {
                target.truncate(pos + 1);
            } else {
                target.clear();
            }
        } else if target.len() < MEMORY_OUTPUT_LIMIT {
            target.push(ch);
        }
    }
}

/// Finalizes a command entry created by [`begin_command`], updating it in place
/// in memory with its exit status, duration, full stderr, and (when requested or on
/// failure) full stdout, and appending the completed record to the daily disk log.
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
/// bounded preview slice while preserving the true total `stdout_len`.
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
    let timestamp = now();
    let elapsed = started.elapsed().as_millis();
    let succeeded = status.is_some_and(|status| status.success());
    let exit_code = status.and_then(|status| status.code());
    let stored_stdout = if (capture_stdout || !succeeded) && !stdout.is_empty() {
        format_captured_output_with_total(stdout, stdout_len)
    } else {
        String::new()
    };
    let stored_stderr = format_captured_output(stderr);
    let disk_stderr = clip(&String::from_utf8_lossy(stderr));
    let disk_stdout = if !succeeded && !stdout.is_empty() {
        clip(&String::from_utf8_lossy(stdout))
    } else {
        String::new()
    };
    let next_kind = OpLogKind::Command {
        program: program.to_owned(),
        arguments: arguments.to_owned(),
        duration_ms: elapsed,
        exit_code,
        running: false,
        succeeded,
        stdout_len,
        stdout: stored_stdout,
        stderr: stored_stderr,
    };
    {
        let mut guard = lock(memory_buffer());
        if let Some(existing) = guard.iter_mut().find(|entry| entry.id == id) {
            existing.kind = next_kind;
            REVISION.fetch_add(1, Ordering::Release);
        } else {
            if guard.len() >= MEMORY_LIMIT {
                guard.pop_front();
            }
            guard.push_back(OpLogEntry {
                id,
                timestamp: timestamp.clone(),
                directory: Some(normalize_dir(directory)),
                kind: next_kind,
            });
            REVISION.fetch_add(1, Ordering::Release);
        }
    }
    write_command_to_disk(
        &timestamp,
        directory,
        program,
        arguments,
        elapsed,
        status,
        stdout_len,
        &disk_stdout,
        &disk_stderr,
    );
}

pub fn command(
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
    let stored_stderr = normalize_multiline(&String::from_utf8_lossy(stderr));
    let disk_stderr = clip(&String::from_utf8_lossy(stderr));
    push_memory_entry(
        timestamp.clone(),
        Some(directory),
        OpLogKind::Command {
            program: program.to_owned(),
            arguments: arguments.to_owned(),
            duration_ms: elapsed,
            exit_code,
            running: false,
            succeeded,
            stdout_len,
            stdout: String::new(),
            stderr: stored_stderr,
        },
    );
    write_command_to_disk(
        &timestamp,
        directory,
        program,
        arguments,
        elapsed,
        status,
        stdout_len,
        "",
        &disk_stderr,
    );
}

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
    if !disk_stdout.is_empty() {
        line.push_str(&format!(" out={disk_stdout}"));
    }
    if !disk_stderr.is_empty() {
        line.push_str(&format!(" stderr={disk_stderr}"));
    }
    write_with_timestamp(timestamp, format_args!("{}", line.trim_end()));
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


/// Loads recent historical entries from existing `githunk-YYYY-MM-DD.log` files
/// into both `oplog` and `app_log` memory buffers so users can scroll back
/// past the current app launch while still defaulting to the newest entries.
fn hydrate_from_disk(directory: &Path) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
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
    if files.is_empty() {
        return;
    }
    files.sort();
    // Read at most the most recent 7 daily log files so startup stays instant.
    let start = files.len().saturating_sub(7);
    let mut all_lines = Vec::new();
    for path in &files[start..] {
        if let Ok(content) = std::fs::read_to_string(path) {
            for line in content.lines() {
                if !line.trim().is_empty() {
                    all_lines.push(line.to_owned());
                }
            }
        }
    }
    // Keep only the trailing window that can fit in memory buffers.
    let max_lines = MEMORY_LIMIT * 2;
    let slice_start = all_lines.len().saturating_sub(max_lines);
    for line in &all_lines[slice_start..] {
        hydrate_disk_line(line);
    }
}

fn split_timestamp_prefix(line: &str) -> Option<(String, &str)> {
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

fn hydrate_disk_line(line: &str) {
    let Some((timestamp, rest)) = split_timestamp_prefix(line) else {
        return;
    };
    if rest.starts_with("[app][") {
        crate::app_log::hydrate_from_disk_line(timestamp, rest);
        return;
    }
    if let Some(after_action) = rest.strip_prefix("[action] ") {
        let (directory, body) = if let Some(after_dir) = after_action.strip_prefix("dir=") {
            match after_dir.split_once(' ') {
                Some((dir_str, b)) => (Some(PathBuf::from(dir_str)), b),
                None => (None, after_action),
            }
        } else {
            (None, after_action)
        };
        let (name, detail) = match body.split_once(' ') {
            Some((n, d)) => (n.to_owned(), d.to_owned()),
            None => (body.to_owned(), String::new()),
        };
        push_memory_entry(
            timestamp,
            directory.as_deref(),
            OpLogKind::Action { name, detail },
        );
        return;
    }
    if let Some(after_git) = rest.strip_prefix("[git] ")
        && let Some((directory, kind)) = parse_git_disk_line(after_git)
    {
        push_memory_entry(timestamp, Some(&directory), kind);
    }
}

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
    let (dir_str, mut cmd_and_tail) = after_dir.split_once(' ')?;
    let directory = PathBuf::from(dir_str);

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
        Some((p, a)) => (p.to_owned(), a.to_owned()),
        None => (cmd_and_tail.to_owned(), String::new()),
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

/// Preserves full multi-line output (collapsing `\r` progress overwrites) for
/// the expandable detail drawer in Repo Log without truncating characters.
fn normalize_multiline(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let normalized = text.replace("\r\n", "\n");
    append_live_text(&mut out, &normalized);
    out.trim().to_string()
}

/// Formats captured command output for Repo Log display & clipboard copy.
///
/// Detects raw binary blobs (e.g. image/archive data from `git show` or
/// `git cat-file`) so the UI never tries to shape megabytes of binary bytes,
/// while rendering Git's machine-readable text delimiters (`\x1e`, `\x1f`,
/// `\0`) as readable line/column separators instead of control-char boxes.
fn format_captured_output(bytes: &[u8]) -> String {
    format_captured_output_with_total(bytes, bytes.len())
}

fn format_captured_output_with_total(bytes: &[u8], total_len: usize) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    let total = total_len.max(bytes.len());
    if looks_like_binary(bytes) {
        return format!("<binary output: {total} bytes>");
    }
    let slice = if bytes.len() > MEMORY_OUTPUT_LIMIT {
        &bytes[..MEMORY_OUTPUT_LIMIT]
    } else {
        bytes
    };
    let text = String::from_utf8_lossy(slice);
    let mut readable = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\x1e' | '\0' => readable.push('\n'),
            '\x1f' => readable.push_str(" | "),
            _ => readable.push(ch),
        }
    }
    let mut formatted = normalize_multiline(&readable);
    if total > slice.len() {
        let omitted = total - slice.len();
        if !formatted.is_empty() {
            formatted.push('\n');
        }
        formatted.push_str(&format!("… <truncated {omitted} bytes>"));
    }
    formatted
}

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
    fn hydrates_previous_session_logs_from_daily_log_files() {
        let root = temp_dir("hydrate");
        let repo_dir = temp_dir("hydrate-repo");
        let log_file = root.join(format!("githunk-{}.log", today()));
        let sample = format!(
            "2026-12-04 10:00:00.000 +0800 [app][INFO][repo] open-repo (12ms) {repo}\n2026-12-04 10:00:01.000 +0800 [action] dir={repo} git-op refresh-fetch-all\n2026-12-04 10:00:02.000 +0800 [git] ok 350ms dir={repo} git fetch --all --prune stdout=42B stderr=From origin\\nmain -> origin/main\n",
            repo = repo_dir.display()
        );
        std::fs::write(&log_file, sample).unwrap();

        hydrate_from_disk(&root);

        let repo_entries = entries_for_directories(std::slice::from_ref(&repo_dir));
        assert!(repo_entries.iter().any(|e| matches!(
            &e.kind,
            OpLogKind::Action { name, detail } if name == "git-op" && detail == "refresh-fetch-all"
        )));
        assert!(repo_entries.iter().any(|e| matches!(
            &e.kind,
            OpLogKind::Command { program, arguments, duration_ms: 350, succeeded: true, stdout_len: 42, stderr, .. }
                if program == "git" && arguments == "fetch --all --prune" && stderr.contains("From origin\nmain -> origin/main")
        )));
        let app_entries = crate::app_log::entries();
        assert!(app_entries.iter().any(|e| e.action == "open-repo" && e.duration_ms == Some(12)));

        clear_for_directories(std::slice::from_ref(&repo_dir));
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(repo_dir).unwrap();
    }
}

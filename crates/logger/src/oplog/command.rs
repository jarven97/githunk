#[cfg(all(unix, not(target_family = "wasm")))]
use std::collections::VecDeque;
#[cfg(not(target_family = "wasm"))]
use std::path::Path;
#[cfg(not(target_family = "wasm"))]
use std::process::ExitStatus;
#[cfg(not(target_family = "wasm"))]
use std::sync::atomic::Ordering;
#[cfg(not(target_family = "wasm"))]
use web_time::Instant;

#[cfg(not(target_family = "wasm"))]
use super::disk::{
    display, escape_single_line, exit_status_reason, format_captured_output,
    format_captured_output_with_total, is_enabled, lock, now, write_with_timestamp,
};
#[cfg(not(target_family = "wasm"))]
use super::*;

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
            DiskCommandEntry {
                directory,
                program,
                arguments: &arguments,
                elapsed,
                status,
                stdout_len,
                disk_stdout: &disk_stdout,
                disk_stderr: &disk_stderr,
            },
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
            DiskCommandEntry {
                directory,
                program,
                arguments: &arguments,
                elapsed,
                status,
                stdout_len,
                disk_stdout: "",
                disk_stderr: &disk_stderr,
            },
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
pub(super) struct DiskCommandEntry<'a> {
    pub(super) directory: &'a Path,
    pub(super) program: &'a str,
    pub(super) arguments: &'a str,
    pub(super) elapsed: u128,
    pub(super) status: Option<ExitStatus>,
    pub(super) stdout_len: usize,
    pub(super) disk_stdout: &'a str,
    pub(super) disk_stderr: &'a str,
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn format_command_disk_line(entry: DiskCommandEntry<'_>) -> String {
    let DiskCommandEntry {
        directory,
        program,
        arguments,
        elapsed,
        status,
        stdout_len,
        disk_stdout,
        disk_stderr,
    } = entry;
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
fn write_command_to_disk(timestamp: &str, entry: DiskCommandEntry<'_>) {
    if !is_enabled() {
        return;
    }
    let line = format_command_disk_line(entry);
    write_with_timestamp(timestamp, format_args!("{line}"));
}

use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use githunk_plugin_remote_proto::{
    RpcError, RpcErrorCode, WireTerminalOutput, canonicalize_within_root,
};

const MAX_COMMAND_BYTES: usize = 16 * 1024;
const MAX_OUTPUT_BYTES: usize = 256 * 1024;
const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_CONCURRENT_TERMINAL_COMMANDS: usize = 4;

static ACTIVE_TERMINAL_COMMANDS: AtomicUsize = AtomicUsize::new(0);

struct TerminalConcurrencyGuard;

impl TerminalConcurrencyGuard {
    fn try_acquire() -> Result<Self, RpcError> {
        let mut current = ACTIVE_TERMINAL_COMMANDS.load(Ordering::Acquire);
        loop {
            if current >= MAX_CONCURRENT_TERMINAL_COMMANDS {
                return Err(RpcError::new(
                    RpcErrorCode::InvalidRequest,
                    "too many concurrent terminal commands running; please wait",
                ));
            }
            match ACTIVE_TERMINAL_COMMANDS.compare_exchange_weak(
                current,
                current + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Ok(Self),
                Err(actual) => current = actual,
            }
        }
    }
}

impl Drop for TerminalConcurrencyGuard {
    fn drop(&mut self) {
        ACTIVE_TERMINAL_COMMANDS.fetch_sub(1, Ordering::Release);
    }
}

pub(super) fn run_terminal_command(
    allowed_root: Option<&Path>,
    canonical_cwd: &Path,
    command: &str,
) -> Result<WireTerminalOutput, RpcError> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return Ok(WireTerminalOutput {
            stdout: String::new(),
            stderr: String::new(),
            exit_code: 0,
            cwd: canonical_cwd.to_string_lossy().into_owned(),
            truncated: false,
        });
    }
    if command.len() > MAX_COMMAND_BYTES {
        return Err(RpcError::new(
            RpcErrorCode::InvalidRequest,
            "terminal command exceeds 16 KiB limit",
        ));
    }

    if let Some(cd_arg) = parse_simple_cd(trimmed) {
        let next_path = if cd_arg.is_empty() {
            match allowed_root {
                Some(root) => root.to_path_buf(),
                None => std::env::var_os("HOME")
                    .or_else(|| std::env::var_os("USERPROFILE"))
                    .map(std::path::PathBuf::from)
                    .unwrap_or_else(|| canonical_cwd.to_path_buf()),
            }
        } else {
            let candidate = Path::new(cd_arg);
            if candidate.is_absolute() {
                candidate.to_path_buf()
            } else {
                canonical_cwd.join(candidate)
            }
        };
        let resolved = match allowed_root {
            Some(root) => canonicalize_within_root(root, &next_path).map_err(|e| e.to_string()),
            None => std::fs::canonicalize(&next_path).map_err(|e| e.to_string()),
        };
        match resolved {
            Ok(dir) if dir.is_dir() => {
                return Ok(WireTerminalOutput {
                    stdout: String::new(),
                    stderr: String::new(),
                    exit_code: 0,
                    cwd: dir.to_string_lossy().into_owned(),
                    truncated: false,
                });
            }
            Ok(_) => {
                return Ok(WireTerminalOutput {
                    stdout: String::new(),
                    stderr: format!("cd: not a directory: {cd_arg}\n"),
                    exit_code: 1,
                    cwd: canonical_cwd.to_string_lossy().into_owned(),
                    truncated: false,
                });
            }
            Err(err) => {
                return Ok(WireTerminalOutput {
                    stdout: String::new(),
                    stderr: format!("cd: {err}\n"),
                    exit_code: 1,
                    cwd: canonical_cwd.to_string_lossy().into_owned(),
                    truncated: false,
                });
            }
        }
    }

    let _guard = TerminalConcurrencyGuard::try_acquire()?;

    #[cfg(unix)]
    let mut cmd = {
        use std::os::unix::process::CommandExt as _;
        let mut c = std::process::Command::new("/bin/sh");
        c.arg("-c").arg(command);
        c.process_group(0);
        c
    };
    #[cfg(windows)]
    let mut cmd = {
        let mut c = std::process::Command::new("cmd");
        c.arg("/C").arg(command);
        c
    };

    cmd.current_dir(canonical_cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn().map_err(|e| {
        RpcError::new(
            RpcErrorCode::Internal,
            format!("failed to spawn shell command: {e}"),
        )
    })?;

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let (stdout_tx, stdout_rx) = std::sync::mpsc::sync_channel(1);
    let (stderr_tx, stderr_rx) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let _ = stdout_tx.send(read_capped(stdout_pipe, MAX_OUTPUT_BYTES));
    });
    std::thread::spawn(move || {
        let _ = stderr_tx.send(read_capped(stderr_pipe, MAX_OUTPUT_BYTES));
    });

    let deadline = Instant::now() + COMMAND_TIMEOUT;
    let mut timed_out = false;
    let exit_code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code().unwrap_or(-1),
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    terminate_terminal_child(&mut child);
                    let _ = child.wait();
                    break 124;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(err) => {
                terminate_terminal_child(&mut child);
                let _ = child.wait();
                return Err(RpcError::new(
                    RpcErrorCode::Internal,
                    format!("failed waiting for shell command: {err}"),
                ));
            }
        }
    };

    let drain_wait = Duration::from_millis(250);
    let (stdout_bytes, stdout_trunc) = stdout_rx.recv_timeout(drain_wait).unwrap_or_default();
    let (stderr_bytes, stderr_trunc) = stderr_rx.recv_timeout(drain_wait).unwrap_or_default();
    let stdout = String::from_utf8_lossy(&stdout_bytes).into_owned();
    let mut stderr = String::from_utf8_lossy(&stderr_bytes).into_owned();
    if timed_out {
        if !stderr.is_empty() && !stderr.ends_with('\n') {
            stderr.push('\n');
        }
        stderr.push_str("command timed out after 30s\n");
    }
    Ok(WireTerminalOutput {
        stdout,
        stderr,
        exit_code,
        cwd: canonical_cwd.to_string_lossy().into_owned(),
        truncated: stdout_trunc || stderr_trunc,
    })
}

fn terminate_terminal_child(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        let pgid = format!("-{}", child.id());
        let _ = std::process::Command::new("/bin/kill")
            .args(["-TERM", "--", &pgid])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        std::thread::sleep(Duration::from_millis(100));
        let _ = std::process::Command::new("/bin/kill")
            .args(["-KILL", "--", &pgid])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    let _ = child.kill();
}

fn parse_simple_cd(trimmed: &str) -> Option<&str> {
    if trimmed == "cd" {
        return Some("");
    }
    let rest = trimmed.strip_prefix("cd ")?;
    if rest.contains([';', '&', '|', '<', '>', '`', '$', '\n', '\r']) {
        return None;
    }
    Some(rest.trim().trim_matches('"').trim_matches('\''))
}

fn read_capped<R: Read>(reader: Option<R>, limit: usize) -> (Vec<u8>, bool) {
    let Some(mut reader) = reader else {
        return (Vec::new(), false);
    };
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let mut truncated = false;
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if buf.len() < limit {
                    let take = n.min(limit - buf.len());
                    buf.extend_from_slice(&chunk[..take]);
                    if take < n {
                        truncated = true;
                    }
                } else {
                    truncated = true;
                }
            }
            Err(_) => break,
        }
    }
    (buf, truncated)
}

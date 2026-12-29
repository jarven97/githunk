pub use crate::error::CliError;
use std::collections::HashMap;
#[cfg(unix)]
use std::ffi::OsStr;
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use super::*;

pub(super) const LOGIN_SHELL_CAPTURE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_LOGIN_SHELL_STDOUT_BYTES: usize = 1024 * 1024;

#[cfg(unix)]
pub(super) const LAUNCHD_SYSTEM_PATH_DIRS: [&str; 4] = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"];

#[cfg(unix)]
pub(super) const PACKAGE_MANAGER_PATH_DIRS: [&str; 6] = [
    "/opt/homebrew/bin",
    "/opt/homebrew/sbin",
    "/usr/local/bin",
    "/usr/local/sbin",
    "/opt/local/bin",
    "/opt/local/sbin",
];

/// Builds a lightweight, in-memory fallback [`ShellEnvironment`] for the brief
/// window before the asynchronous login-shell capture completes.
///
/// When a macOS/Unix GUI app is launched by `launchd` (Finder, Dock, `open`),
/// `PATH` only contains bare system directories (`/usr/bin:/bin:/usr/sbin:/sbin`).
/// Prepending existing package-manager directories and `/etc/paths*` entries
/// ensures `git`, `git-lfs`, and `gpg` work on millisecond 0 without touching
/// disk caches or blocking startup on user shell scripts. When the process
/// already has a richer `PATH` (for example when launched from a terminal),
/// returns an empty environment so the inherited `PATH` is preserved as-is.
pub fn fallback_shell_environment() -> ShellEnvironment {
    #[cfg(unix)]
    {
        let current = std::env::var_os("PATH");
        let Some(path) = build_fallback_path(
            current.as_deref(),
            || path_helper_dirs(Path::new("/etc")),
            Path::is_dir,
        ) else {
            return ShellEnvironment::default();
        };
        let mut vars = HashMap::with_capacity(1);
        vars.insert("PATH".to_owned(), path);
        ShellEnvironment(Arc::new(vars))
    }
    #[cfg(not(unix))]
    {
        ShellEnvironment::default()
    }
}

#[cfg(unix)]
pub(super) fn build_fallback_path(
    current: Option<&OsStr>,
    extra_dirs: impl FnOnce() -> Vec<PathBuf>,
    is_dir: impl Fn(&Path) -> bool,
) -> Option<String> {
    let current_dirs = bare_system_path_dirs(current)?;
    let added = PACKAGE_MANAGER_PATH_DIRS
        .iter()
        .map(PathBuf::from)
        .chain(extra_dirs())
        .filter(|dir| is_usable_path_entry(dir) && is_dir(dir));
    let mut dirs: Vec<PathBuf> = Vec::new();
    for dir in added.chain(current_dirs) {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    if dirs.iter().all(|dir| is_launchd_system_dir(dir)) {
        return None;
    }
    std::env::join_paths(dirs)
        .ok()
        .and_then(|joined| joined.into_string().ok())
}

#[cfg(unix)]
pub(super) fn bare_system_path_dirs(current: Option<&OsStr>) -> Option<Vec<PathBuf>> {
    let Some(current) = current.filter(|path| !path.is_empty()) else {
        return Some(LAUNCHD_SYSTEM_PATH_DIRS.iter().map(PathBuf::from).collect());
    };
    let dirs: Vec<PathBuf> = std::env::split_paths(current).collect();
    dirs.iter()
        .all(|dir| is_launchd_system_dir(dir))
        .then_some(dirs)
}

#[cfg(unix)]
pub(super) fn is_launchd_system_dir(dir: &Path) -> bool {
    LAUNCHD_SYSTEM_PATH_DIRS
        .iter()
        .any(|system| dir == Path::new(system))
}

#[cfg(unix)]
pub(super) fn is_usable_path_entry(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt as _;
    dir.is_absolute() && !dir.as_os_str().as_bytes().contains(&b':')
}

#[cfg(unix)]
pub(super) fn path_helper_dirs(etc: &Path) -> Vec<PathBuf> {
    let mut files = vec![etc.join("paths")];
    if let Ok(entries) = std::fs::read_dir(etc.join("paths.d")) {
        let mut drop_ins: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .collect();
        drop_ins.sort();
        files.extend(drop_ins);
    }
    files
        .iter()
        .filter_map(|file| std::fs::read_to_string(file).ok())
        .flat_map(|text| {
            text.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(PathBuf::from)
                .collect::<Vec<_>>()
        })
        .collect()
}

pub fn capture_login_shell_environment(shell: &Path) -> Result<ShellEnvironment, CliError> {
    capture_login_shell_environment_with_timeout(shell, LOGIN_SHELL_CAPTURE_TIMEOUT)
}

pub(super) fn capture_login_shell_environment_with_timeout(
    shell: &Path,
    timeout: Duration,
) -> Result<ShellEnvironment, CliError> {
    let mut cmd = Command::new(shell);
    configure_background_command(&mut cmd);
    cmd.args(["-l", "-c", "env -0"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    let own_process_group = {
        use std::os::unix::process::CommandExt as _;
        cmd.process_group(0);
        true
    };
    #[cfg(not(unix))]
    let own_process_group = false;
    let output = thread::scope(|scope| {
        let mut child = spawn_command(cmd).map_err(|source| CliError::Spawn {
            program: shell.display().to_string(),
            source,
        })?;
        let stdout_pipe = child.stdout.take().expect("stdout is piped");
        let stderr_pipe = child.stderr.take().expect("stderr is piped");
        let stdout_reader = scope.spawn(move || {
            super::exec::read_to_end_capped(stdout_pipe, MAX_LOGIN_SHELL_STDOUT_BYTES)
        });
        let stderr_reader = scope.spawn(move || {
            super::exec::read_to_end_capped(stderr_pipe, super::exec::MAX_CAPTURED_PIPE_BYTES)
        });
        let deadline = Instant::now() + timeout;
        let started = Instant::now();
        let timed_out;
        let status = loop {
            if let Some(status) = child.try_wait().map_err(|source| CliError::Output {
                program: shell.display().to_string(),
                source,
            })? {
                timed_out = false;
                break status;
            }
            if Instant::now() >= deadline {
                terminate_child_tree(&mut child, own_process_group);
                let status = child.wait().map_err(|source| CliError::Output {
                    program: shell.display().to_string(),
                    source,
                })?;
                timed_out = true;
                break status;
            }
            let elapsed = started.elapsed();
            let poll = if elapsed < Duration::from_millis(20) {
                Duration::from_millis(2)
            } else {
                Duration::from_millis(20)
            };
            thread::sleep(poll);
        };
        let stdout = stdout_reader.join().unwrap_or_default();
        let stderr = stderr_reader.join().unwrap_or_default();
        if timed_out {
            return Err(CliError::Failed {
                program: shell.display().to_string(),
                status,
                stderr: format!(
                    "login shell environment capture timed out after {}s",
                    timeout.as_secs()
                ),
            });
        }
        Ok(Output {
            status,
            stdout,
            stderr,
        })
    })?;
    if !output.status.success() {
        return Err(CliError::Failed {
            program: shell.display().to_string(),
            status: output.status,
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        });
    }
    let filtered = parse_environment(&output.stdout)
        .into_iter()
        .filter(|(key, _)| {
            LOGIN_SHELL_ALLOWED_VARIABLES
                .iter()
                .any(|allowed| key.eq_ignore_ascii_case(allowed))
        })
        .collect();
    Ok(ShellEnvironment(Arc::new(filtered)))
}

pub(super) fn parse_environment(output: &[u8]) -> HashMap<String, String> {
    output
        .split(|byte| *byte == 0)
        .filter_map(|entry| {
            let entry = std::str::from_utf8(entry).ok()?;
            let (key, value) = entry.split_once('=')?;
            (!key.is_empty()).then(|| (key.to_owned(), value.to_owned()))
        })
        .collect()
}

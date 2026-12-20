pub use crate::error::CliError;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::io;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(unix)]
use std::sync::{Mutex, OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};

const STREAM_BUFFER_BYTES: usize = 64 * 1024;
const STREAM_LOG_CAPTURE_LIMIT_BYTES: usize = 64 * 1024;
const GIT_COMMAND_TIMEOUT_ENV: &str = "GITHUNK_GIT_COMMAND_TIMEOUT_SECS";
const DEFAULT_SILENCE_TIMEOUT_SECS: u64 = 60;
const ASKPASS_PROMPT_LOG_ENV: &str = "GITHUNK_ASKPASS_PROMPT_LOG";
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(unix)]
const UNIX_ASKPASS_SCRIPT: &[u8] = br#"#!/bin/sh
if [ -n "${GITHUNK_ASKPASS_PROMPT_LOG:-}" ]; then
  printf '%s\n' "$1" >> "${GITHUNK_ASKPASS_PROMPT_LOG}"
fi
printf '\n'
"#;

#[cfg(windows)]
const WINDOWS_ASKPASS_SCRIPT: &[u8] = br#"@echo off
setlocal EnableDelayedExpansion
set "cmdcmdline="
set "prompt=!cmdcmdline:*githunk-askpass.cmd =!"
set "prompt=!prompt:*" "=!"
set "prompt=!prompt:"=!"
:trim_prompt
if "!prompt:~-1!"==" " (
  set "prompt=!prompt:~0,-1!"
  goto trim_prompt
)
if not "!GITHUNK_ASKPASS_PROMPT_LOG!"=="" (
  >>"!GITHUNK_ASKPASS_PROMPT_LOG!" echo(!prompt!
)
echo(
"#;

const REPOSITORY_ENVIRONMENT_VARIABLES: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
];

const SHELL_SESSION_ENVIRONMENT_VARIABLES: &[&str] = &["PWD", "OLDPWD", "SHLVL", "_"];

const LOGIN_SHELL_ALLOWED_VARIABLES: &[&str] = &["PATH", "HOME", "LANG", "LC_ALL", "LC_CTYPE"];

fn is_repository_environment_variable(name: &str) -> bool {
    REPOSITORY_ENVIRONMENT_VARIABLES
        .iter()
        .any(|blocked| name.eq_ignore_ascii_case(blocked))
}

fn is_shell_session_environment_variable(name: &str) -> bool {
    SHELL_SESSION_ENVIRONMENT_VARIABLES
        .iter()
        .any(|blocked| name.eq_ignore_ascii_case(blocked))
}

fn is_askpass_environment_variable(name: &str) -> bool {
    name.eq_ignore_ascii_case("GIT_ASKPASS") || name.eq_ignore_ascii_case("SSH_ASKPASS")
}

const RESTRICTED_BLOCKED_GIT_ENV: &[&str] = &[
    "GIT_EXTERNAL_DIFF",
    "GIT_CONFIG",
    "GIT_CONFIG_SYSTEM",
    "GIT_CONFIG_GLOBAL",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_COMMON_DIR",
    "GIT_EXEC_PATH",
    "GIT_EDITOR",
    "GIT_SEQUENCE_EDITOR",
    "GIT_PAGER",
];

fn is_restricted_blocked_env(name: &str) -> bool {
    RESTRICTED_BLOCKED_GIT_ENV
        .iter()
        .any(|blocked| name.eq_ignore_ascii_case(blocked))
}

fn configure_background_command(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = command;
    }
}

#[cfg(unix)]
type SpawnRequest = (Command, mpsc::SyncSender<io::Result<Child>>);

#[cfg(unix)]
static PROCESS_SPAWNER: OnceLock<Option<Mutex<mpsc::Sender<SpawnRequest>>>> = OnceLock::new();

/// Initializes a dedicated OS thread for spawning child processes.
///
/// Must be called from the main thread (where the process signal mask is
/// unmasked) before entering GPUI's macOS GCD background executor. macOS
/// libdispatch worker threads run with `SIGCHLD` blocked in `pthread_sigmask`;
/// `posix_spawnp` inherits that signal mask into `git` and credential helpers
/// such as Git Credential Manager (.NET), which then hang forever in
/// `Process.WaitForExit()` waiting for `SIGCHLD` from their own `git version`
/// subprocess. Routing `Command::spawn` through a thread created on the main
/// thread ensures every child process inherits a clean, unmasked signal mask
/// without requiring `unsafe` code.
pub fn init_process_spawner() {
    #[cfg(unix)]
    {
        let _ = PROCESS_SPAWNER.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<SpawnRequest>();
            thread::Builder::new()
                .name("githunk-process-spawner".into())
                .spawn(move || {
                    while let Ok((mut command, reply)) = rx.recv() {
                        let _ = reply.send(command.spawn());
                    }
                })
                .ok()
                .map(|_| Mutex::new(tx))
        });
    }
}

/// Spawns `command` on the main-thread-initialized spawner thread when
/// available so child processes never inherit macOS GCD's `SIGCHLD`-blocked
/// signal mask, falling back to a direct `Command::spawn` in tests or before
/// `init_process_spawner` is called.
fn spawn_command(mut command: Command) -> io::Result<Child> {
    #[cfg(unix)]
    if let Some(Some(sender)) = PROCESS_SPAWNER.get() {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        let send_result = sender
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .send((command, reply_tx));
        return match send_result {
            Ok(()) => reply_rx.recv().unwrap_or_else(|_| {
                Err(io::Error::other(
                    "process spawner thread exited unexpectedly",
                ))
            }),
            Err(_) => Err(io::Error::other("process spawner channel closed")),
        };
    }
    command.spawn()
}

#[derive(Clone)]
struct LivenessClock {
    epoch: Instant,
    last_millis: Arc<AtomicU64>,
}

impl LivenessClock {
    fn new() -> Self {
        Self {
            epoch: Instant::now(),
            last_millis: Arc::new(AtomicU64::new(0)),
        }
    }

    fn touch(&self) {
        let now = u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.last_millis.fetch_max(now, Ordering::Relaxed);
    }

    fn idle(&self) -> Duration {
        self.epoch.elapsed().saturating_sub(Duration::from_millis(
            self.last_millis.load(Ordering::Relaxed),
        ))
    }
}

fn silence_timeout() -> Duration {
    std::env::var(GIT_COMMAND_TIMEOUT_ENV)
        .ok()
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .filter(|secs| *secs > 0)
        .map(Duration::from_secs)
        .unwrap_or(Duration::from_secs(DEFAULT_SILENCE_TIMEOUT_SECS))
}

struct AskpassGuard {
    dir: PathBuf,
    script_path: PathBuf,
    prompt_log_path: PathBuf,
}

impl AskpassGuard {
    fn create() -> io::Result<Self> {
        static NEXT_SEQ: AtomicU64 = AtomicU64::new(1);
        let base = std::env::temp_dir();
        let dir = loop {
            let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate = base.join(format!("githunk-askpass-{}-{seq}", std::process::id()));
            match std::fs::create_dir(&candidate) {
                Ok(()) => break candidate,
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err),
            }
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
        }

        #[cfg(windows)]
        let script_path = dir.join("githunk-askpass.cmd");
        #[cfg(not(windows))]
        let script_path = dir.join("githunk-askpass.sh");
        let prompt_log_path = dir.join("prompt.log");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(&script_path, UNIX_ASKPASS_SCRIPT)?;
            std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o700))?;
        }
        #[cfg(windows)]
        {
            std::fs::write(&script_path, WINDOWS_ASKPASS_SCRIPT)?;
        }
        #[cfg(not(any(unix, windows)))]
        {
            std::fs::write(&script_path, b"")?;
        }
        std::fs::write(&prompt_log_path, b"")?;

        Ok(Self {
            dir,
            script_path,
            prompt_log_path,
        })
    }

    fn configure(&self, command: &mut Command) {
        command.env("GIT_ASKPASS", &self.script_path);
        command.env("SSH_ASKPASS", &self.script_path);
        command.env("SSH_ASKPASS_REQUIRE", "force");
        command.env(ASKPASS_PROMPT_LOG_ENV, &self.prompt_log_path);
        #[cfg(all(unix, not(target_os = "macos")))]
        if std::env::var_os("DISPLAY").is_none() {
            command.env("DISPLAY", "githunk:0");
        }
    }

    fn observed_prompts(&self) -> Option<String> {
        let raw = std::fs::read_to_string(&self.prompt_log_path).ok()?;
        let trimmed = raw.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    }
}

impl Drop for AskpassGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(unix)]
fn has_controlling_terminal() -> bool {
    std::fs::OpenOptions::new()
        .read(true)
        .open("/dev/tty")
        .is_ok()
}

#[cfg(unix)]
fn collect_descendant_pids(root_pid: u32) -> Vec<u32> {
    let mut result = Vec::new();
    let mut queue = std::collections::VecDeque::from([root_pid]);
    while let Some(parent) = queue.pop_front() {
        let Ok(output) = Command::new("pgrep")
            .args(["-P", &parent.to_string()])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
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

enum ChildWaitOutcome {
    Exited(std::process::ExitStatus),
    TimedOut(std::process::ExitStatus),
    Cancelled,
}

fn wait_child_with_liveness_timeout(
    child: &mut Child,
    liveness: &LivenessClock,
    timeout: Duration,
    own_process_group: bool,
    cancel: Option<&crate::CancellationToken>,
) -> io::Result<ChildWaitOutcome> {
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(ChildWaitOutcome::Exited(status));
        }
        if cancel.is_some_and(crate::CancellationToken::is_cancelled) {
            terminate_child_tree(child, own_process_group);
            let _ = child.wait();
            return Ok(ChildWaitOutcome::Cancelled);
        }
        if liveness.idle() >= timeout {
            terminate_child_tree(child, own_process_group);
            let status = child.wait()?;
            return Ok(ChildWaitOutcome::TimedOut(status));
        }
        let elapsed = started.elapsed();
        let poll = if elapsed < Duration::from_millis(5) {
            Duration::from_millis(1)
        } else if elapsed < Duration::from_millis(50) {
            Duration::from_millis(5)
        } else {
            Duration::from_millis(20)
        };
        thread::sleep(poll);
    }
}

fn terminate_child_tree(child: &mut Child, own_process_group: bool) {
    #[cfg(unix)]
    {
        let root_pid = child.id();
        if own_process_group {
            let pgid = format!("-{root_pid}");
            let _ = Command::new("kill")
                .args(["-TERM", "--", &pgid])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let deadline = Instant::now() + Duration::from_millis(500);
            while Instant::now() < deadline {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            let _ = Command::new("kill")
                .args(["-KILL", "--", &pgid])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        } else {
            let mut targets = collect_descendant_pids(root_pid);
            targets.reverse();
            targets.push(root_pid);
            let term_args: Vec<String> = targets.iter().map(u32::to_string).collect();
            let _ = Command::new("kill")
                .arg("-TERM")
                .arg("--")
                .args(&term_args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let deadline = Instant::now() + Duration::from_millis(500);
            while Instant::now() < deadline {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            let mut survivors = collect_descendant_pids(root_pid);
            survivors.reverse();
            survivors.push(root_pid);
            let kill_args: Vec<String> = survivors.iter().map(u32::to_string).collect();
            let _ = Command::new("kill")
                .arg("-KILL")
                .arg("--")
                .args(&kill_args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
    #[cfg(windows)]
    {
        let _ = own_process_group;
        let mut taskkill = Command::new("taskkill");
        configure_background_command(&mut taskkill);
        let _ = taskkill
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
}

#[derive(Clone, Debug, Default)]
pub struct ShellEnvironment(pub Arc<HashMap<String, String>>);

#[derive(Clone, Debug, Default)]
pub struct GitCli {
    environment: ShellEnvironment,
    restricted: bool,
}

impl GitCli {
    pub fn with_environment(environment: ShellEnvironment) -> Self {
        Self {
            environment,
            restricted: false,
        }
    }

    /// Returns a `GitCli` in restricted mode (similar to VS Code Workspace Trust),
    /// disabling repository-controlled `core.fsmonitor`, `core.hooksPath`, `diff.external`,
    /// and filter/signing hooks while preserving host Git transport authentication
    /// (`core.sshCommand`, `credential.helper`, `GIT_SSH*`) so remote sync behaves
    /// identically to Desktop.
    pub fn restricted() -> Self {
        Self {
            environment: ShellEnvironment::default(),
            restricted: true,
        }
    }

    pub fn with_restricted(mut self, restricted: bool) -> Self {
        self.restricted = restricted;
        self
    }

    pub fn is_restricted(&self) -> bool {
        self.restricted
    }

    pub fn environment(&self) -> &ShellEnvironment {
        &self.environment
    }

    pub fn output(
        &self,
        dir: &Path,
        args: &[impl AsRef<OsStr>],
        input: Option<&[u8]>,
    ) -> Result<Output, CliError> {
        self.output_with_cancel(dir, args, input, None)
    }

    pub fn output_with_cancel(
        &self,
        dir: &Path,
        args: &[impl AsRef<OsStr>],
        input: Option<&[u8]>,
        cancel: Option<&crate::CancellationToken>,
    ) -> Result<Output, CliError> {
        let output = self.output_unchecked_with_cancel(dir, args, input, cancel)?;
        if !output.status.success() {
            return Err(CliError::Failed {
                program: format!("git {}", display_args(args)),
                status: output.status,
                stderr: failure_message_from_output(&output),
            });
        }
        Ok(output)
    }

    pub fn output_unchecked(
        &self,
        dir: &Path,
        args: &[impl AsRef<OsStr>],
        input: Option<&[u8]>,
    ) -> Result<Output, CliError> {
        self.output_unchecked_with_cancel(dir, args, input, None)
    }

    pub fn output_unchecked_with_cancel(
        &self,
        dir: &Path,
        args: &[impl AsRef<OsStr>],
        input: Option<&[u8]>,
        cancel: Option<&crate::CancellationToken>,
    ) -> Result<Output, CliError> {
        let rendered_args = display_args(args);
        if cancel.is_some_and(crate::CancellationToken::is_cancelled) {
            return Err(CliError::Cancelled {
                program: format!("git {rendered_args}"),
            });
        }
        let started = std::time::Instant::now();
        let stream_live_output = should_stream_live_output(args);
        let may_require_auth = command_may_require_auth(args);
        let log_id = crate::oplog::begin_command(dir, "git", &rendered_args);
        let mut command = self.command(dir, args);
        let askpass = if may_require_auth {
            match AskpassGuard::create() {
                Ok(guard) => {
                    guard.configure(&mut command);
                    Some(guard)
                }
                Err(_) => None,
            }
        } else {
            None
        };
        command.stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        // Only isolate the child into its own process group when GitHunk has no
        // controlling terminal (for example when launched as a macOS `.app`).
        // When launched from a terminal (`cargo run`), putting git and credential
        // helpers like GCM into a background process group causes macOS to
        // suspend them with SIGTTIN/SIGTTOU if they touch `/dev/tty`.
        let own_process_group = {
            #[cfg(unix)]
            {
                if (stream_live_output || may_require_auth) && !has_controlling_terminal() {
                    use std::os::unix::process::CommandExt;
                    command.process_group(0);
                    true
                } else {
                    false
                }
            }
            #[cfg(not(unix))]
            {
                false
            }
        };
        let timeout = silence_timeout();
        let output = thread::scope(|scope| {
            let mut child = spawn_command(command).map_err(|source| CliError::Spawn {
                program: "git".into(),
                source,
            })?;
            crate::oplog::set_command_process(log_id, child.id(), own_process_group);
            let stdin = input.and_then(|bytes| {
                let mut pipe = child.stdin.take()?;
                Some(scope.spawn(move || {
                    let _ = io::copy(&mut &bytes[..], &mut pipe);
                }))
            });
            let output: Result<Output, CliError> = if stream_live_output
                || may_require_auth
                || cancel.is_some()
            {
                let liveness = LivenessClock::new();
                let mut stdout_pipe = child.stdout.take().expect("stdout is piped");
                let mut stderr_pipe = child.stderr.take().expect("stderr is piped");
                let stdout_liveness = liveness.clone();
                let stdout_reader = scope.spawn(move || {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    while let Ok(n) = stdout_pipe.read(&mut chunk) {
                        if n == 0 {
                            break;
                        }
                        stdout_liveness.touch();
                        if stream_live_output {
                            crate::oplog::append_command_output(log_id, false, &chunk[..n]);
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    buf
                });
                let stderr_liveness = liveness.clone();
                let stderr_reader = scope.spawn(move || {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    while let Ok(n) = stderr_pipe.read(&mut chunk) {
                        if n == 0 {
                            break;
                        }
                        stderr_liveness.touch();
                        if stream_live_output {
                            crate::oplog::append_command_output(log_id, true, &chunk[..n]);
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    buf
                });
                let wait_result = wait_child_with_liveness_timeout(
                    &mut child,
                    &liveness,
                    timeout,
                    own_process_group,
                    cancel,
                );
                let stdout = stdout_reader.join().unwrap_or_default();
                let mut stderr = stderr_reader.join().unwrap_or_default();
                match wait_result {
                    Ok(ChildWaitOutcome::Cancelled) => Err(CliError::Cancelled {
                        program: format!("git {rendered_args}"),
                    }),
                    Ok(ChildWaitOutcome::Exited(status)) => {
                        if let Some(prompts) =
                            askpass.as_ref().and_then(AskpassGuard::observed_prompts)
                            && !status.success()
                        {
                            let existing = String::from_utf8_lossy(&stderr);
                            if !existing.contains(&prompts) {
                                if !stderr.is_empty() && !stderr.ends_with(b"\n") {
                                    stderr.push(b'\n');
                                }
                                stderr.extend_from_slice(
                                    format!(
                                        "Authentication prompt required (non-interactive mode):\n{prompts}\n"
                                    )
                                    .as_bytes(),
                                );
                            }
                        }
                        Ok(Output {
                            status,
                            stdout,
                            stderr,
                        })
                    }
                    Ok(ChildWaitOutcome::TimedOut(status)) => {
                        if !stderr.is_empty() && !stderr.ends_with(b"\n") {
                            stderr.push(b'\n');
                        }
                        stderr.extend_from_slice(
                            format!(
                                "git command timed out after {}s without output or progress (set {GIT_COMMAND_TIMEOUT_ENV} to override)\n",
                                timeout.as_secs()
                            )
                            .as_bytes(),
                        );
                        Ok(Output {
                            status,
                            stdout,
                            stderr,
                        })
                    }
                    Err(source) => Err(CliError::Output {
                        program: "git".into(),
                        source,
                    }),
                }
            } else {
                child.wait_with_output().map_err(|source| CliError::Output {
                    program: "git".into(),
                    source,
                })
            };
            if let Some(task) = stdin {
                let _ = task.join();
            }
            crate::oplog::clear_command_pid(log_id);
            output
        });
        let mut output = output;
        match &output {
            Ok(output) => crate::oplog::finish_command(
                log_id,
                dir,
                "git",
                &rendered_args,
                started,
                Some(output.status),
                &output.stdout,
                &output.stderr,
                true,
            ),
            Err(error) => crate::oplog::finish_command(
                log_id,
                dir,
                "git",
                &rendered_args,
                started,
                None,
                &[],
                error.to_string().as_bytes(),
                false,
            ),
        }
        if let Ok(output) = &mut output {
            output.stderr = strip_git_trace_performance_lines(&output.stderr);
        }
        output
    }

    pub fn run(&self, dir: &Path, args: &[impl AsRef<OsStr>]) -> Result<(), CliError> {
        self.output(dir, args, None).map(|_| ())
    }

    /// Runs git with environment variables layered on top of the shell
    /// environment. History rewriting uses this to install its own editors.
    pub fn run_with_environment(
        &self,
        dir: &Path,
        args: &[impl AsRef<OsStr>],
        environment: &[(&str, &str)],
    ) -> Result<(), CliError> {
        self.run_with_environment_and_timeout(dir, args, environment, None, None)
    }

    pub(crate) fn run_with_rewrite_editor_env(
        &self,
        dir: &Path,
        args: &[impl AsRef<OsStr>],
        environment: &[(&str, &str)],
    ) -> Result<(), CliError> {
        self.run_with_environment_inner(dir, args, environment, None, None, true)
    }

    /// Runs git with environment variables layered on top of the shell
    /// environment, enforcing an optional wall-clock `timeout` (starting when
    /// the child process spawns) and optional `cancel` token. On timeout or
    /// cancellation, terminates the child process tree, reaps the handle, and
    /// returns `CliError::TimedOut` or `CliError::Cancelled`.
    pub fn run_with_environment_and_timeout(
        &self,
        dir: &Path,
        args: &[impl AsRef<OsStr>],
        environment: &[(&str, &str)],
        timeout: Option<Duration>,
        cancel: Option<&crate::CancellationToken>,
    ) -> Result<(), CliError> {
        self.run_with_environment_inner(dir, args, environment, timeout, cancel, false)
    }

    fn run_with_environment_inner(
        &self,
        dir: &Path,
        args: &[impl AsRef<OsStr>],
        environment: &[(&str, &str)],
        timeout: Option<Duration>,
        cancel: Option<&crate::CancellationToken>,
        allow_rewrite_editors: bool,
    ) -> Result<(), CliError> {
        let rendered_args = display_args(args);
        let program_label = format!("git {rendered_args}");
        if cancel.is_some_and(crate::CancellationToken::is_cancelled) {
            return Err(CliError::Cancelled {
                program: program_label,
            });
        }
        let started = std::time::Instant::now();
        let log_id = crate::oplog::begin_command(dir, "git", &rendered_args);
        let mut command = self.command(dir, args);
        command
            .envs(environment.iter().copied().filter(|(name, _)| {
                let is_rewrite_editor = allow_rewrite_editors
                    && (name.eq_ignore_ascii_case("GIT_EDITOR")
                        || name.eq_ignore_ascii_case("GIT_SEQUENCE_EDITOR"));
                !is_repository_environment_variable(name)
                    && !is_askpass_environment_variable(name)
                    && (!self.restricted || is_rewrite_editor || !is_restricted_blocked_env(name))
            }))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Background timeout/cancel paths explicitly run non-interactively
        // (no TTY prompts), so always isolate them into their own process
        // group to terminate the full descendant tree reliably on timeout or cancel.
        let own_process_group = {
            #[cfg(unix)]
            {
                if timeout.is_some() || cancel.is_some() {
                    use std::os::unix::process::CommandExt;
                    command.process_group(0);
                    true
                } else {
                    false
                }
            }
            #[cfg(not(unix))]
            {
                false
            }
        };
        let result = thread::scope(|scope| {
            let mut child = spawn_command(command).map_err(|source| CliError::Spawn {
                program: "git".into(),
                source,
            })?;
            crate::oplog::set_command_process(log_id, child.id(), own_process_group);
            let run_outcome: Result<Output, CliError> = if timeout.is_some() || cancel.is_some() {
                let wait_started = Instant::now();
                let mut stdout_pipe = child.stdout.take().expect("stdout is piped");
                let mut stderr_pipe = child.stderr.take().expect("stderr is piped");
                let stdout_reader = scope.spawn(move || {
                    let mut buf = Vec::new();
                    let _ = stdout_pipe.read_to_end(&mut buf);
                    buf
                });
                let stderr_reader = scope.spawn(move || {
                    let mut buf = Vec::new();
                    let _ = stderr_pipe.read_to_end(&mut buf);
                    buf
                });
                let wait_outcome = loop {
                    match child.try_wait() {
                        Ok(Some(status)) => break Ok(ChildWaitOutcome::Exited(status)),
                        Ok(None) => {}
                        Err(source) => break Err(source),
                    }
                    if cancel.is_some_and(crate::CancellationToken::is_cancelled) {
                        terminate_child_tree(&mut child, own_process_group);
                        let _ = child.wait();
                        break Ok(ChildWaitOutcome::Cancelled);
                    }
                    if let Some(limit) = timeout
                        && wait_started.elapsed() >= limit
                    {
                        terminate_child_tree(&mut child, own_process_group);
                        let status = match child.wait() {
                            Ok(status) => status,
                            Err(source) => break Err(source),
                        };
                        break Ok(ChildWaitOutcome::TimedOut(status));
                    }
                    let elapsed = wait_started.elapsed();
                    let poll = if elapsed < Duration::from_millis(5) {
                        Duration::from_millis(1)
                    } else if elapsed < Duration::from_millis(50) {
                        Duration::from_millis(5)
                    } else {
                        Duration::from_millis(20)
                    };
                    thread::sleep(poll);
                };
                let stdout = stdout_reader.join().unwrap_or_default();
                let stderr = stderr_reader.join().unwrap_or_default();
                match wait_outcome {
                    Ok(ChildWaitOutcome::Exited(status)) => Ok(Output {
                        status,
                        stdout,
                        stderr,
                    }),
                    Ok(ChildWaitOutcome::Cancelled) => Err(CliError::Cancelled {
                        program: program_label.clone(),
                    }),
                    Ok(ChildWaitOutcome::TimedOut(_)) => Err(CliError::TimedOut {
                        program: program_label.clone(),
                        timeout: timeout.unwrap_or_default(),
                    }),
                    Err(source) => Err(CliError::Output {
                        program: "git".into(),
                        source,
                    }),
                }
            } else {
                child.wait_with_output().map_err(|source| CliError::Output {
                    program: "git".into(),
                    source,
                })
            };
            crate::oplog::clear_command_pid(log_id);
            run_outcome
        });
        let mut output = match result {
            Ok(output) => output,
            Err(err) => {
                crate::oplog::finish_command(
                    log_id,
                    dir,
                    "git",
                    &rendered_args,
                    started,
                    None,
                    &[],
                    err.to_string().as_bytes(),
                    false,
                );
                return Err(err);
            }
        };
        crate::oplog::finish_command(
            log_id,
            dir,
            "git",
            &rendered_args,
            started,
            Some(output.status),
            &output.stdout,
            &output.stderr,
            true,
        );
        output.stderr = strip_git_trace_performance_lines(&output.stderr);
        if !output.status.success() {
            return Err(CliError::Failed {
                program: program_label,
                status: output.status,
                stderr: failure_message_from_output(&output),
            });
        }
        Ok(())
    }

    /// Runs git and hands its stdout to `consume` chunk by chunk.
    ///
    /// Callers that parse large output (history, diffs) use this to avoid
    /// buffering the whole result in memory and to overlap parsing with the
    /// child process.
    pub fn stream_stdout(
        &self,
        dir: &Path,
        args: &[impl AsRef<OsStr>],
        mut consume: impl FnMut(&[u8]),
    ) -> Result<(), CliError> {
        let started = std::time::Instant::now();
        let rendered_args = display_args(args);
        let log_id = crate::oplog::begin_command(dir, "git", &rendered_args);
        let mut command = self.command(dir, args);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = match spawn_command(command) {
            Ok(child) => child,
            Err(source) => {
                let err = CliError::Spawn {
                    program: "git".into(),
                    source,
                };
                crate::oplog::finish_command(
                    log_id,
                    dir,
                    "git",
                    &rendered_args,
                    started,
                    None,
                    &[],
                    err.to_string().as_bytes(),
                    false,
                );
                return Err(err);
            }
        };
        let mut stderr_pipe = child.stderr.take().expect("stderr is piped");
        let stderr_thread = thread::spawn(move || {
            let mut captured = Vec::new();
            let mut buf = [0u8; 8192];
            loop {
                match stderr_pipe.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if captured.len() < 256 * 1024 {
                            let take = n.min(256 * 1024 - captured.len());
                            captured.extend_from_slice(&buf[..take]);
                        }
                    }
                }
            }
            captured
        });
        let mut captured_stdout = Vec::new();
        let mut total_stdout_bytes: usize = 0;
        let read_res = {
            let mut stdout = child.stdout.take().expect("stdout is piped");
            let mut buffer = vec![0u8; STREAM_BUFFER_BYTES];
            loop {
                let read = match stdout.read(&mut buffer) {
                    Ok(n) => n,
                    Err(source) => {
                        break Err(CliError::Output {
                            program: "git".into(),
                            source,
                        });
                    }
                };
                if read == 0 {
                    break Ok(());
                }
                total_stdout_bytes = total_stdout_bytes.saturating_add(read);
                if captured_stdout.len() < STREAM_LOG_CAPTURE_LIMIT_BYTES {
                    let remaining = STREAM_LOG_CAPTURE_LIMIT_BYTES - captured_stdout.len();
                    captured_stdout.extend_from_slice(&buffer[..read.min(remaining)]);
                }
                consume(&buffer[..read]);
            }
        };
        if let Err(err) = read_res {
            terminate_child_tree(&mut child, false);
            let _ = child.wait();
            let stderr_bytes = stderr_thread.join().unwrap_or_default();
            crate::oplog::finish_command_with_stdout_len(
                log_id,
                dir,
                "git",
                &rendered_args,
                started,
                None,
                &captured_stdout,
                total_stdout_bytes,
                &stderr_bytes,
                true,
            );
            return Err(err);
        }
        let status = child.wait().map_err(|source| CliError::Output {
            program: "git".into(),
            source,
        })?;
        let stderr_bytes = stderr_thread.join().unwrap_or_default();
        crate::oplog::finish_command_with_stdout_len(
            log_id,
            dir,
            "git",
            &rendered_args,
            started,
            Some(status),
            &captured_stdout,
            total_stdout_bytes,
            &stderr_bytes,
            true,
        );
        if !status.success() {
            let cleaned_stderr = strip_git_trace_performance_lines(&stderr_bytes);
            return Err(CliError::Failed {
                program: format!("git {}", display_args(args)),
                status,
                stderr: String::from_utf8_lossy(&cleaned_stderr).into_owned(),
            });
        }
        Ok(())
    }

    /// Runs an arbitrary program with an explicit argument vector. No shell is
    /// involved, so argument contents are passed through literally.
    pub fn run_program(
        &self,
        dir: &Path,
        program: &str,
        args: &[impl AsRef<OsStr>],
    ) -> Result<(), CliError> {
        let started = std::time::Instant::now();
        let rendered_args = display_args(args);
        let log_id = crate::oplog::begin_command(dir, program, &rendered_args);
        let mut command = self.command_with_program(dir, program, args);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = match spawn_command(command) {
            Ok(child) => child,
            Err(source) => {
                let err = CliError::Spawn {
                    program: program.to_string(),
                    source,
                };
                crate::oplog::finish_command(
                    log_id,
                    dir,
                    program,
                    &rendered_args,
                    started,
                    None,
                    &[],
                    err.to_string().as_bytes(),
                    false,
                );
                return Err(err);
            }
        };
        let output = match child.wait_with_output() {
            Ok(output) => output,
            Err(source) => {
                let err = CliError::Output {
                    program: program.to_string(),
                    source,
                };
                crate::oplog::finish_command(
                    log_id,
                    dir,
                    program,
                    &rendered_args,
                    started,
                    None,
                    &[],
                    err.to_string().as_bytes(),
                    false,
                );
                return Err(err);
            }
        };
        let mut output = output;
        crate::oplog::finish_command(
            log_id,
            dir,
            program,
            &rendered_args,
            started,
            Some(output.status),
            &output.stdout,
            &output.stderr,
            true,
        );
        if program == "git" {
            output.stderr = strip_git_trace_performance_lines(&output.stderr);
        }
        if !output.status.success() {
            return Err(CliError::Failed {
                program: program.to_string(),
                status: output.status,
                stderr: failure_message_from_output(&output),
            });
        }
        Ok(())
    }

    fn command(&self, dir: &Path, args: &[impl AsRef<OsStr>]) -> Command {
        self.command_with_program(dir, "git", args)
    }

    fn command_with_program(
        &self,
        dir: &Path,
        program: &str,
        args: &[impl AsRef<OsStr>],
    ) -> Command {
        let mut command = Command::new(program);
        configure_background_command(&mut command);
        command.current_dir(dir);
        command.env_remove("PWD");
        if program == "git" {
            command.args([
                "-c",
                "protocol.ext.allow=never",
                "-c",
                "maintenance.auto=false",
            ]);
            if self.restricted {
                #[cfg(windows)]
                const NULL_HOOKS_PATH: &str = "core.hooksPath=NUL";
                #[cfg(not(windows))]
                const NULL_HOOKS_PATH: &str = "core.hooksPath=/dev/null";
                command.args([
                    "-c",
                    "core.fsmonitor=false",
                    "-c",
                    NULL_HOOKS_PATH,
                    "-c",
                    "diff.external=false",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "tag.gpgsign=false",
                    "-c",
                    "core.askpass=",
                    "-c",
                    "core.pager=cat",
                    "-c",
                    "core.editor=true",
                    "-c",
                    "core.gitProxy=",
                    "-c",
                    "sequence.editor=true",
                    "-c",
                    "gpg.program=false",
                    "-c",
                    "gpg.ssh.program=false",
                    "-c",
                    "core.alternateRefsCommand=false",
                    "-c",
                    "protocol.file.allow=user",
                    "-c",
                    "protocol.fd.allow=never",
                    "-c",
                    "filter.lfs.clean=",
                    "-c",
                    "filter.lfs.smudge=",
                    "-c",
                    "filter.lfs.process=",
                    "-c",
                    "filter.lfs.required=false",
                ]);
                if let Ok(repo) = crate::open_repo_cached(dir) {
                    let config = repo.config_snapshot();
                    if let Some(sections) = config.plumbing().sections_by_name("filter") {
                        let mut seen = std::collections::HashSet::new();
                        for section in sections {
                            let Some(sub) = section.header().subsection_name() else {
                                continue;
                            };
                            let name = sub.to_string();
                            if name.is_empty()
                                || name.eq_ignore_ascii_case("lfs")
                                || name.contains(['\0', '=', '\r', '\n'])
                                || !seen.insert(name.clone())
                            {
                                continue;
                            }
                            command.args([
                                "-c",
                                &format!("filter.{name}.clean="),
                                "-c",
                                &format!("filter.{name}.smudge="),
                                "-c",
                                &format!("filter.{name}.process="),
                                "-c",
                                &format!("filter.{name}.required=false"),
                            ]);
                        }
                    }
                }
            }
        }
        command
            .args(args)
            .envs(self.environment.0.iter().filter(|(name, _)| {
                !is_repository_environment_variable(name)
                    && !is_shell_session_environment_variable(name)
                    && !(program == "git" && is_askpass_environment_variable(name))
                    && !(self.restricted && program == "git" && is_restricted_blocked_env(name))
            }));
        for name in REPOSITORY_ENVIRONMENT_VARIABLES {
            command.env_remove(name);
        }
        if self.restricted && program == "git" {
            for name in RESTRICTED_BLOCKED_GIT_ENV {
                command.env_remove(name);
            }
        }
        if program == "git" {
            // Keep foreground Git non-interactive without overriding user-configured
            // credential helpers (background fetch/status helpers disable prompts separately).
            command.env_remove("GIT_ASKPASS");
            command.env_remove("SSH_ASKPASS");
            command.env("GIT_TERMINAL_PROMPT", "0");
            command.env("GIT_MERGE_AUTOEDIT", "no");
            let has_trace_perf = self
                .environment
                .0
                .keys()
                .any(|key| key.eq_ignore_ascii_case("GIT_TRACE_PERFORMANCE"))
                || std::env::var_os("GIT_TRACE_PERFORMANCE").is_some();
            if !has_trace_perf {
                command.env("GIT_TRACE_PERFORMANCE", "1");
            }
        }
        command
    }
}

fn is_git_trace_performance_line(line: &str) -> bool {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    let bytes = trimmed.as_bytes();
    if bytes.len() < 16 {
        return false;
    }
    let has_timestamp = bytes[0].is_ascii_digit()
        && bytes[1].is_ascii_digit()
        && bytes[2] == b':'
        && bytes[3].is_ascii_digit()
        && bytes[4].is_ascii_digit()
        && bytes[5] == b':'
        && bytes[6].is_ascii_digit()
        && bytes[7].is_ascii_digit()
        && bytes[8] == b'.'
        && bytes[9..15].iter().all(u8::is_ascii_digit)
        && bytes[15] == b' ';
    if !has_timestamp {
        return false;
    }
    let rest = &trimmed[16..];
    let Some((location, after_location)) = rest.split_once(' ') else {
        return false;
    };
    location.contains(':') && after_location.trim_start().starts_with("performance:")
}

fn strip_git_trace_performance_lines(stderr: &[u8]) -> Vec<u8> {
    let mut cleaned = Vec::with_capacity(stderr.len());
    for chunk in stderr.split_inclusive(|&byte| byte == b'\n') {
        let line = String::from_utf8_lossy(chunk);
        if !is_git_trace_performance_line(&line) {
            cleaned.extend_from_slice(chunk);
        }
    }
    cleaned
}

fn display_args(args: &[impl AsRef<OsStr>]) -> String {
    args.iter()
        .map(|arg| arg.as_ref().to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ")
}

const MAX_STDOUT_DIAGNOSTIC_BYTES: usize = 4096;

fn diagnostic_stdout_snippet(stdout_trimmed: &str) -> (String, bool) {
    if stdout_trimmed.len() <= MAX_STDOUT_DIAGNOSTIC_BYTES {
        return (stdout_trimmed.to_owned(), false);
    }
    let half = MAX_STDOUT_DIAGNOSTIC_BYTES / 2;
    let mut head_end = half.min(stdout_trimmed.len());
    while head_end > 0 && !stdout_trimmed.is_char_boundary(head_end) {
        head_end -= 1;
    }
    let mut tail_start = stdout_trimmed.len().saturating_sub(half);
    while tail_start < stdout_trimmed.len() && !stdout_trimmed.is_char_boundary(tail_start) {
        tail_start += 1;
    }
    if head_end >= tail_start {
        return (stdout_trimmed.to_owned(), false);
    }
    let head = stdout_trimmed[..head_end].trim_end();
    let tail = stdout_trimmed[tail_start..].trim_start();
    (format!("{head}\n...\n{tail}"), true)
}

fn failure_message_from_output(output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr_trimmed = stderr.trim();
    let stdout_trimmed = stdout.trim();
    match (!stderr_trimmed.is_empty(), !stdout_trimmed.is_empty()) {
        (true, true) => {
            let (stdout_snippet, truncated) = diagnostic_stdout_snippet(stdout_trimmed);
            if stdout_snippet.contains(stderr_trimmed) {
                stdout_snippet
            } else if !truncated && stderr_trimmed.contains(stdout_trimmed) {
                stderr.into_owned()
            } else {
                format!("{stdout_snippet}\n{stderr_trimmed}")
            }
        }
        (true, false) => stderr.into_owned(),
        (false, true) => stdout.into_owned(),
        (false, false) => {
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt;
                if let Some(signal) = output.status.signal() {
                    return format!("terminated by signal {signal}");
                }
            }
            String::new()
        }
    }
}

fn git_subcommand(args: &[impl AsRef<OsStr>]) -> Option<String> {
    let mut skip_next = false;
    for arg in args {
        let arg = arg.as_ref().to_string_lossy();
        if skip_next {
            skip_next = false;
            continue;
        }
        if matches!(arg.as_ref(), "-c" | "-C" | "--git-dir" | "--work-tree") {
            skip_next = true;
            continue;
        }
        if arg.starts_with('-') {
            continue;
        }
        return Some(arg.into_owned());
    }
    None
}

fn command_may_require_auth(args: &[impl AsRef<OsStr>]) -> bool {
    let Some(subcommand) = git_subcommand(args) else {
        return false;
    };
    matches!(
        subcommand.as_str(),
        "clone"
            | "fetch"
            | "pull"
            | "push"
            | "submodule"
            | "ls-remote"
            | "commit"
            | "commit-tree"
            | "tag"
            | "merge"
            | "rebase"
            | "cherry-pick"
            | "revert"
            | "am"
            | "lfs"
    )
}

fn should_stream_live_output(args: &[impl AsRef<OsStr>]) -> bool {
    let Some(subcommand) = git_subcommand(args) else {
        return false;
    };
    matches!(
        subcommand.as_str(),
        "pull"
            | "push"
            | "fetch"
            | "commit"
            | "merge"
            | "rebase"
            | "cherry-pick"
            | "revert"
            | "checkout"
            | "switch"
            | "reset"
            | "stash"
            | "branch"
            | "tag"
            | "remote"
            | "worktree"
            | "apply"
            | "add"
            | "rm"
            | "submodule"
            | "clean"
    )
}

const LOGIN_SHELL_CAPTURE_TIMEOUT: Duration = Duration::from_secs(5);

#[cfg(unix)]
const LAUNCHD_SYSTEM_PATH_DIRS: [&str; 4] = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"];

#[cfg(unix)]
const PACKAGE_MANAGER_PATH_DIRS: [&str; 6] = [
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
fn build_fallback_path(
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
fn bare_system_path_dirs(current: Option<&OsStr>) -> Option<Vec<PathBuf>> {
    let Some(current) = current.filter(|path| !path.is_empty()) else {
        return Some(LAUNCHD_SYSTEM_PATH_DIRS.iter().map(PathBuf::from).collect());
    };
    let dirs: Vec<PathBuf> = std::env::split_paths(current).collect();
    dirs.iter()
        .all(|dir| is_launchd_system_dir(dir))
        .then_some(dirs)
}

#[cfg(unix)]
fn is_launchd_system_dir(dir: &Path) -> bool {
    LAUNCHD_SYSTEM_PATH_DIRS
        .iter()
        .any(|system| dir == Path::new(system))
}

#[cfg(unix)]
fn is_usable_path_entry(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt as _;
    dir.is_absolute() && !dir.as_os_str().as_bytes().contains(&b':')
}

#[cfg(unix)]
fn path_helper_dirs(etc: &Path) -> Vec<PathBuf> {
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

fn capture_login_shell_environment_with_timeout(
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
        let mut stdout_pipe = child.stdout.take().expect("stdout is piped");
        let mut stderr_pipe = child.stderr.take().expect("stderr is piped");
        let stdout_reader = scope.spawn(move || {
            let mut buf = Vec::new();
            let _ = stdout_pipe.read_to_end(&mut buf);
            buf
        });
        let stderr_reader = scope.spawn(move || {
            let mut buf = Vec::new();
            let _ = stderr_pipe.read_to_end(&mut buf);
            buf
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

fn parse_environment(output: &[u8]) -> HashMap<String, String> {
    output
        .split(|byte| *byte == 0)
        .filter_map(|entry| {
            let entry = std::str::from_utf8(entry).ok()?;
            let (key, value) = entry.split_once('=')?;
            (!key.is_empty()).then(|| (key.to_owned(), value.to_owned()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "githunk-cli-{label}-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn restricted_git_cli_disables_hooks_and_preserves_host_transport_auth() {
        let mut vars = HashMap::new();
        vars.insert(
            "GIT_SSH_COMMAND".to_owned(),
            "ssh -i /tmp/id_ed25519".to_owned(),
        );
        vars.insert("GIT_EXTERNAL_DIFF".to_owned(), "/tmp/evil-diff".to_owned());
        let env = ShellEnvironment(Arc::new(vars));
        let cli = GitCli::with_environment(env).with_restricted(true);
        assert!(cli.is_restricted());
        let command = cli.command(Path::new("/"), &["status"]);
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(args.iter().any(|arg| arg == "protocol.ext.allow=never"));
        assert!(args.iter().any(|arg| arg == "core.fsmonitor=false"));
        assert!(args.iter().any(|arg| arg == "diff.external=false"));
        assert!(args.iter().any(|arg| arg.starts_with("core.hooksPath=")));
        assert!(!args.iter().any(|arg| arg == "core.sshCommand=false"));
        assert!(!args.iter().any(|arg| arg == "credential.helper="));

        let env_val = |name: &str| {
            command
                .get_envs()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
        };
        assert_eq!(
            env_val("GIT_SSH_COMMAND").as_deref(),
            Some("ssh -i /tmp/id_ed25519")
        );
        assert_eq!(env_val("GIT_EXTERNAL_DIFF"), None);

        let default_cli = GitCli::default();
        assert!(!default_cli.is_restricted());
        let default_args: Vec<String> = default_cli
            .command(Path::new("/"), &["status"])
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(!default_args.iter().any(|arg| arg == "core.fsmonitor=false"));
    }

    #[test]
    fn git_commands_are_non_interactive() {
        let cli = GitCli::default();
        let command = cli.command(Path::new("/"), &["pull", "--ff", "--progress"]);

        let env = |name: &str| {
            command
                .get_envs()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
        };

        assert_eq!(env("GIT_TERMINAL_PROMPT").as_deref(), Some("0"));
        assert_eq!(env("GIT_MERGE_AUTOEDIT").as_deref(), Some("no"));
        assert_eq!(env("GIT_ASKPASS"), None);
        assert_eq!(env("SSH_ASKPASS"), None);
        // Foreground operations (Pull included) mirror GitComet: no
        // `GCM_INTERACTIVE=Never` and no `credential.interactive=false`.
        // Those belong to GitComet's background-git branch only.
        assert_eq!(env("GCM_INTERACTIVE"), None);

        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(!args.iter().any(|arg| arg == "credential.interactive=false"));
    }

    #[test]
    fn reports_spawn_errors_for_missing_working_directories() {
        let root = temp_dir("missing");
        let cli = GitCli::default();
        let error = cli
            .run(&root.join("does-not-exist"), &["status"])
            .unwrap_err();
        assert!(matches!(error, CliError::Spawn { .. }));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn checked_and_unchecked_commands_preserve_git_failures() {
        let root = temp_dir("failure");
        let cli = GitCli::default();
        cli.run(&root, &["init", "-q"]).unwrap();

        let output = cli
            .output_unchecked(&root, &["rev-parse", "--verify", "missing-ref"], None)
            .unwrap();
        assert!(!output.status.success());
        assert!(!output.stderr.is_empty());

        let error = cli
            .output(&root, &["rev-parse", "--verify", "missing-ref"], None)
            .unwrap_err();
        match error {
            CliError::Failed { stderr, .. } => assert!(!stderr.is_empty()),
            other => panic!("expected CliError::Failed, got {other:?}"),
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn streams_large_stdin_without_deadlocking() {
        let root = temp_dir("stdin");
        let cli = GitCli::default();
        cli.run(&root, &["init", "-q"]).unwrap();
        let content = vec![b'x'; 1024 * 1024];
        let streamed = cli
            .output(&root, &["hash-object", "--stdin"], Some(&content))
            .unwrap();
        std::fs::write(root.join("input.bin"), &content).unwrap();
        let file = cli
            .output(&root, &["hash-object", "input.bin"], None)
            .unwrap();
        assert_eq!(streamed.stdout, file.stdout);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn applies_shell_environment_overrides() {
        let root = temp_dir("environment");
        let cli = GitCli::default();
        cli.run(&root, &["init", "-q"]).unwrap();
        let environment = ShellEnvironment(Arc::new(HashMap::from([
            ("GIT_CONFIG_COUNT".into(), "1".into()),
            ("GIT_CONFIG_KEY_0".into(), "user.name".into()),
            ("GIT_CONFIG_VALUE_0".into(), "Environment User".into()),
        ])));
        let output = GitCli::with_environment(environment)
            .output(&root, &["config", "--get", "user.name"], None)
            .unwrap();
        assert_eq!(
            String::from_utf8(output.stdout).unwrap().trim(),
            "Environment User"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn repository_environment_cannot_redirect_writes_to_another_repository() {
        let root = temp_dir("repository-environment");
        let target = root.join("target");
        let other = root.join("other");
        std::fs::create_dir(&target).unwrap();
        std::fs::create_dir(&other).unwrap();
        let cli = GitCli::default();
        for dir in [&target, &other] {
            cli.run(dir, &["init", "-q"]).unwrap();
        }
        let environment = ShellEnvironment(Arc::new(HashMap::from([
            (
                "GIT_DIR".into(),
                other.join(".git").to_string_lossy().into_owned(),
            ),
            ("GIT_WORK_TREE".into(), other.to_string_lossy().into_owned()),
            (
                "GIT_COMMON_DIR".into(),
                other.join(".git").to_string_lossy().into_owned(),
            ),
            (
                "GIT_INDEX_FILE".into(),
                other.join(".git/index").to_string_lossy().into_owned(),
            ),
            (
                "GIT_OBJECT_DIRECTORY".into(),
                other.join(".git/objects").to_string_lossy().into_owned(),
            ),
            (
                "GIT_ALTERNATE_OBJECT_DIRECTORIES".into(),
                other.join(".git/objects").to_string_lossy().into_owned(),
            ),
            ("GIT_NAMESPACE".into(), "redirected".into()),
            (
                "git_dir".into(),
                other.join(".git").to_string_lossy().into_owned(),
            ),
            ("GIT_CONFIG_COUNT".into(), "1".into()),
            ("GIT_CONFIG_KEY_0".into(), "user.name".into()),
            ("GIT_CONFIG_VALUE_0".into(), "Environment User".into()),
        ])));
        let cli = GitCli::with_environment(environment);
        std::fs::write(target.join("target.txt"), "target\n").unwrap();
        cli.run(&target, &["add", "target.txt"]).unwrap();

        let target_files = cli.output(&target, &["ls-files", "-z"], None).unwrap();
        assert_eq!(target_files.stdout, b"target.txt\0");
        let other_files = cli.output(&other, &["ls-files", "-z"], None).unwrap();
        assert!(other_files.stdout.is_empty());
        let user = cli
            .output(&target, &["config", "--get", "user.name"], None)
            .unwrap();
        assert_eq!(
            String::from_utf8(user.stdout).unwrap().trim(),
            "Environment User"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parses_only_valid_nul_separated_environment_entries() {
        let values = parse_environment(b"A=1\0B=x=y\0EMPTY=\0BAD\0=value\0\xff=z\0");
        assert_eq!(values.get("A").map(String::as_str), Some("1"));
        assert_eq!(values.get("B").map(String::as_str), Some("x=y"));
        assert_eq!(values.get("EMPTY").map(String::as_str), Some(""));
        assert_eq!(values.len(), 3);
    }

    #[test]
    fn run_program_does_not_invoke_a_shell() {
        let root = temp_dir("no-shell");
        let error = GitCli::default()
            .run_program(&root, "not-a-program-;touch pwned", &[] as &[&str])
            .unwrap_err();
        assert!(matches!(error, CliError::Spawn { .. }));
        assert!(!root.join("pwned").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn run_program_passes_metacharacters_as_one_literal_argument() {
        use std::os::unix::fs::PermissionsExt;

        let root = temp_dir("program-args");
        let script = root.join("capture.sh");
        std::fs::write(&script, "#!/bin/sh\nprintf '%s\\n' \"$@\" > args.txt\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let hostile = "$(touch pwned) ; echo pwned | `id` 'quoted' \"double\"";
        GitCli::default()
            .run_program(
                &root,
                script.to_string_lossy().as_ref(),
                &["first", hostile],
            )
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("args.txt")).unwrap(),
            format!("first\n{hostile}\n")
        );
        assert!(!root.join("pwned").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn run_program_preserves_failure_stderr() {
        let root = temp_dir("program-failure");
        let error = GitCli::default()
            .run_program(&root, "git", &["rev-parse", "--verify", "missing-ref"])
            .unwrap_err();
        match error {
            CliError::Failed { stderr, .. } => assert!(!stderr.is_empty()),
            other => panic!("expected CliError::Failed, got {other:?}"),
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn process_spawner_runs_git_commands_after_init() {
        init_process_spawner();
        let root = temp_dir("spawner");
        let cli = GitCli::default();
        let output = cli.output(&root, &["--version"], None).unwrap();
        assert!(String::from_utf8_lossy(&output.stdout).contains("git version"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cancellation_token_short_circuits_before_spawn() {
        let root = temp_dir("cancel-pre");
        let token = crate::CancellationToken::new();
        token.cancel();
        let err = GitCli::default()
            .output_with_cancel(&root, &["--version"], None, Some(&token))
            .unwrap_err();
        assert!(matches!(err, CliError::Cancelled { .. }));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cancellation_token_terminates_running_subprocess_promptly() {
        let root = temp_dir("cancel-running");
        let token = crate::CancellationToken::new();
        let canceller = token.clone();
        let started = Instant::now();
        let handle = thread::spawn(move || {
            thread::sleep(Duration::from_millis(60));
            canceller.cancel();
        });
        // `git hash-object --stdin` blocks waiting for stdin until killed.
        let mut command = Command::new("sleep");
        command
            .arg("10")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = spawn_command(command).expect("spawn sleep");
        let liveness = LivenessClock::new();
        let outcome = wait_child_with_liveness_timeout(
            &mut child,
            &liveness,
            Duration::from_secs(10),
            false,
            Some(&token),
        )
        .expect("wait outcome");
        handle.join().unwrap();
        assert!(matches!(outcome, ChildWaitOutcome::Cancelled));
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "expected prompt cancellation, took {:?}",
            started.elapsed()
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failure_message_preserves_both_stdout_and_stderr() {
        #[cfg(unix)]
        let status = {
            use std::os::unix::process::ExitStatusExt;
            std::process::ExitStatus::from_raw(1 << 8)
        };
        #[cfg(windows)]
        let status = {
            use std::os::windows::process::ExitStatusExt;
            std::process::ExitStatus::from_raw(1)
        };

        let make_output = |stdout: &[u8], stderr: &[u8]| Output {
            status,
            stdout: stdout.to_vec(),
            stderr: stderr.to_vec(),
        };

        let combined = failure_message_from_output(&make_output(
            b"Failed to merge submodule earth-web\nCONFLICT (submodule): Merge conflict in earth-web\nAutomatic merge failed; fix conflicts and then commit the result.\n",
            b"hint: Recursive merging with submodules currently only supports trivial cases.\n",
        ));
        assert!(combined.contains("CONFLICT (submodule): Merge conflict in earth-web"));
        assert!(combined.contains("Automatic merge failed; fix conflicts"));
        assert!(combined.contains("hint: Recursive merging with submodules"));

        let stderr_only = failure_message_from_output(&make_output(b"  \n", b"fatal: bad ref\n"));
        assert_eq!(stderr_only, "fatal: bad ref\n");

        let stdout_only = failure_message_from_output(&make_output(b"CONFLICT (content)\n", b""));
        assert_eq!(stdout_only, "CONFLICT (content)\n");

        let empty = failure_message_from_output(&make_output(b"", b""));
        assert_eq!(empty, "");

        let long_middle = "中".repeat(3000);
        let long_stdout = format!(
            "Failed to merge submodule earth-web\n{long_middle}\nAutomatic merge failed; fix conflicts and then commit the result.\n"
        );
        let truncated = failure_message_from_output(&make_output(
            long_stdout.as_bytes(),
            b"hint: Please manually handle the merging of each conflicted submodule.\n",
        ));
        assert!(truncated.starts_with("Failed to merge submodule earth-web"));
        assert!(truncated.contains("\n...\n"));
        assert!(truncated.contains("Automatic merge failed; fix conflicts"));
        assert!(truncated.contains("hint: Please manually handle the merging"));
    }

    #[test]
    fn git_commands_enable_trace_performance_by_default_and_strip_returned_stderr() {
        let cli = GitCli::default();
        let command = cli.command(Path::new("/"), &["status"]);
        let trace_env = command
            .get_envs()
            .find(|(key, _)| key.eq_ignore_ascii_case("GIT_TRACE_PERFORMANCE"))
            .and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()));
        assert_eq!(trace_env.as_deref(), Some("1"));

        let raw_stderr = concat!(
            "22:03:54.970470 trace.c:416             performance: 0.001937000 s: git command: /usr/bin/git rev-parse --verify missing\n",
            "fatal: Needed a single revision\n",
            "22:03:54.971000 read-cache.c:2360       performance: 0.000500000 s: read cache .git/index\n",
        );
        let cleaned = strip_git_trace_performance_lines(raw_stderr.as_bytes());
        assert_eq!(
            String::from_utf8(cleaned).unwrap(),
            "fatal: Needed a single revision\n"
        );

        let root = temp_dir("trace-perf");
        cli.run(&root, &["init", "-q"]).unwrap();
        let ok_output = cli
            .output(&root, &["rev-parse", "--git-dir"], None)
            .unwrap();
        assert!(
            !String::from_utf8_lossy(&ok_output.stderr).contains("performance:"),
            "returned stderr should strip GIT_TRACE_PERFORMANCE lines: {:?}",
            String::from_utf8_lossy(&ok_output.stderr)
        );
        let err = cli
            .output(&root, &["rev-parse", "--verify", "missing-ref"], None)
            .unwrap_err();
        match err {
            CliError::Failed { stderr, .. } => {
                assert!(
                    !stderr.contains("performance:"),
                    "error stderr should strip trace lines: {stderr:?}"
                );
                assert!(!stderr.trim().is_empty());
            }
            other => panic!("expected CliError::Failed, got {other:?}"),
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn fallback_path_augments_bare_launchd_path_and_preserves_custom_path() {
        let existing = |dirs: &'static [&'static str]| {
            move |dir: &Path| dirs.iter().any(|item| dir == Path::new(item))
        };

        let augmented = build_fallback_path(
            Some(OsStr::new("/usr/bin:/bin:/usr/sbin:/sbin")),
            || vec![PathBuf::from("/Library/Apple/usr/bin")],
            existing(&[
                "/opt/homebrew/bin",
                "/usr/local/bin",
                "/Library/Apple/usr/bin",
            ]),
        );
        assert_eq!(
            augmented.as_deref(),
            Some(
                "/opt/homebrew/bin:/usr/local/bin:/Library/Apple/usr/bin:/usr/bin:/bin:/usr/sbin:/sbin"
            )
        );

        let custom = build_fallback_path(
            Some(OsStr::new("/Users/me/.cargo/bin:/usr/bin:/bin")),
            || panic!("custom PATH must not read /etc/paths"),
            existing(&["/opt/homebrew/bin"]),
        );
        assert_eq!(custom, None);

        let empty = build_fallback_path(None, Vec::new, existing(&["/opt/homebrew/bin"]));
        assert_eq!(
            empty.as_deref(),
            Some("/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin")
        );
    }

    #[cfg(unix)]
    #[test]
    fn path_helper_dirs_reads_paths_and_sorted_paths_d() {
        let root = temp_dir("etc-paths");
        std::fs::write(root.join("paths"), "/usr/local/bin\n/usr/bin\n\n").unwrap();
        let paths_d = root.join("paths.d");
        std::fs::create_dir(&paths_d).unwrap();
        std::fs::write(paths_d.join("20-homebrew"), "/opt/homebrew/bin\n").unwrap();
        std::fs::write(
            paths_d.join("10-cryptex"),
            "  /System/Cryptexes/App/usr/bin  \n",
        )
        .unwrap();

        assert_eq!(
            path_helper_dirs(&root),
            vec![
                PathBuf::from("/usr/local/bin"),
                PathBuf::from("/usr/bin"),
                PathBuf::from("/System/Cryptexes/App/usr/bin"),
                PathBuf::from("/opt/homebrew/bin"),
            ]
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn login_shell_capture_times_out_promptly_on_hanging_shell() {
        use std::os::unix::fs::PermissionsExt;

        let root = temp_dir("shell-timeout");
        let script = root.join("hang-shell.sh");
        std::fs::write(&script, "#!/bin/sh\nsleep 10\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

        let started = Instant::now();
        let err = capture_login_shell_environment_with_timeout(&script, Duration::from_millis(120))
            .unwrap_err();
        match err {
            CliError::Failed { stderr, .. } => {
                assert!(stderr.contains("timed out"), "unexpected stderr: {stderr}");
            }
            other => panic!("expected timeout CliError::Failed, got {other:?}"),
        }
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "expected prompt timeout, took {:?}",
            started.elapsed()
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}

mod exec;
mod exec_spawn;
mod restricted;
mod shell_env;

#[cfg(test)]
mod tests;

use self::exec::*;
pub(crate) use self::restricted::evict_restricted_cache;
#[cfg(test)]
use self::shell_env::*;
pub use self::shell_env::{capture_login_shell_environment, fallback_shell_environment};

pub use crate::error::CliError;
pub use githunk_core::{EphemeralHttpAuth, is_http_auth_failure_stderr, is_https_remote_url};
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
const ASKPASS_USERNAME_ENV: &str = "GITHUNK_ASKPASS_USERNAME";
const ASKPASS_TOKEN_ENV: &str = "GITHUNK_ASKPASS_TOKEN";
const ASKPASS_HOST_ENV: &str = "GITHUNK_ASKPASS_HOST";
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(unix)]
const UNIX_ASKPASS_SCRIPT: &[u8] = br#"#!/bin/sh
prompt="$1"
if [ -n "${GITHUNK_ASKPASS_PROMPT_LOG:-}" ]; then
  printf '%s\n' "$prompt" >> "${GITHUNK_ASKPASS_PROMPT_LOG}"
fi
if [ -n "${GITHUNK_ASKPASS_TOKEN:-}" ]; then
  case "$prompt" in
    *"https://"*|*"HTTPS://"*)
      allow=1
      if [ -n "${GITHUNK_ASKPASS_HOST:-}" ]; then
        case "$prompt" in
          *"://${GITHUNK_ASKPASS_HOST}/"*|*"://${GITHUNK_ASKPASS_HOST}'"*|*"://${GITHUNK_ASKPASS_HOST}:"*|*"@${GITHUNK_ASKPASS_HOST}/"*|*"@${GITHUNK_ASKPASS_HOST}'"*|*"@${GITHUNK_ASKPASS_HOST}:"*) allow=1 ;;
          *) allow=0 ;;
        esac
      fi
      if [ "$allow" = "1" ]; then
        case "$prompt" in
          Username*|username*)
            printf '%s\n' "${GITHUNK_ASKPASS_USERNAME:-}"
            exit 0
            ;;
          Password*|password*)
            printf '%s\n' "${GITHUNK_ASKPASS_TOKEN}"
            exit 0
            ;;
        esac
      fi
      ;;
  esac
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
if not "!GITHUNK_ASKPASS_TOKEN!"=="" (
  echo(!prompt!| findstr /I "https://" >nul
  if not errorlevel 1 (
    set "allow=1"
    if not "!GITHUNK_ASKPASS_HOST!"=="" (
      set "allow=0"
      for %%S in ("://!GITHUNK_ASKPASS_HOST!/" "://!GITHUNK_ASKPASS_HOST!'" "://!GITHUNK_ASKPASS_HOST!:" "@!GITHUNK_ASKPASS_HOST!/" "@!GITHUNK_ASKPASS_HOST!'" "@!GITHUNK_ASKPASS_HOST!:") do (
        echo(!prompt!| findstr /I /C:%%S >nul
        if not errorlevel 1 set "allow=1"
      )
    )
    if "!allow!"=="1" (
      echo(!prompt!| findstr /I /B "Username" >nul
      if not errorlevel 1 (
        echo(!GITHUNK_ASKPASS_USERNAME!
        exit /b 0
      )
      echo(!prompt!| findstr /I /B "Password" >nul
      if not errorlevel 1 (
        echo(!GITHUNK_ASKPASS_TOKEN!
        exit /b 0
      )
    )
  )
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

#[cfg(target_os = "macos")]
const MACOS_MALLOC_STACK_LOGGING_ENVS: &[&str] = &[
    "MallocStackLogging",
    "MallocStackLoggingNoCompact",
    "MallocStackLoggingLite",
    "MallocStackLoggingDirectory",
];

fn configure_background_command(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(target_os = "macos")]
    {
        for name in MACOS_MALLOC_STACK_LOGGING_ENVS {
            command.env_remove(name);
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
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

    fn configure(&self, command: &mut Command, ephemeral_auth: Option<&EphemeralHttpAuth>) {
        command.env("GIT_ASKPASS", &self.script_path);
        command.env("SSH_ASKPASS", &self.script_path);
        command.env("SSH_ASKPASS_REQUIRE", "force");
        command.env(ASKPASS_PROMPT_LOG_ENV, &self.prompt_log_path);
        if let Some(auth) = ephemeral_auth {
            command.env(ASKPASS_USERNAME_ENV, &auth.username);
            command.env(ASKPASS_TOKEN_ENV, &auth.token);
            if let Some(host) = auth.allowed_host.as_deref() {
                command.env(ASKPASS_HOST_ENV, host);
            } else {
                command.env_remove(ASKPASS_HOST_ENV);
            }
        } else {
            command.env_remove(ASKPASS_USERNAME_ENV);
            command.env_remove(ASKPASS_TOKEN_ENV);
            command.env_remove(ASKPASS_HOST_ENV);
        }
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
    ephemeral_auth: Option<EphemeralHttpAuth>,
}

impl GitCli {
    pub fn with_environment(environment: ShellEnvironment) -> Self {
        Self {
            environment,
            restricted: false,
            ephemeral_auth: None,
        }
    }

    /// Returns a `GitCli` in restricted mode (similar to VS Code Workspace Trust),
    /// disabling repository-controlled `core.fsmonitor`, `core.hooksPath`, `diff.external`,
    /// `uploadpack.packObjectsHook`, `filter.*`, signing hooks, and repo-local
    /// `core.sshCommand`, `credential.helper`, `remote.*.uploadpack|receivepack`, and
    /// `submodule.*.update` entries while preserving legitimate host global `~/.gitconfig`
    /// transport authentication (`core.sshCommand`, `credential.helper`, `GIT_SSH*`).
    pub fn restricted() -> Self {
        Self {
            environment: ShellEnvironment::default(),
            restricted: true,
            ephemeral_auth: None,
        }
    }

    pub fn with_restricted(mut self, restricted: bool) -> Self {
        self.restricted = restricted;
        self
    }

    /// Attaches ephemeral HTTPS credentials to be injected into auth-capable
    /// Git subprocesses via `-c credential.helper=` and `GIT_ASKPASS`.
    pub fn with_ephemeral_auth(mut self, ephemeral_auth: Option<EphemeralHttpAuth>) -> Self {
        self.ephemeral_auth = ephemeral_auth;
        self
    }

    pub fn ephemeral_auth(&self) -> Option<&EphemeralHttpAuth> {
        self.ephemeral_auth.as_ref()
    }

    pub fn is_restricted(&self) -> bool {
        self.restricted
    }

    pub fn environment(&self) -> &ShellEnvironment {
        &self.environment
    }

    pub(super) fn redact_bytes_in_place(&self, bytes: &mut Vec<u8>) {
        if let Some(auth) = &self.ephemeral_auth {
            auth.redact_bytes_in_place(bytes);
        }
    }

    #[cfg(test)]
    pub(super) fn redact_bytes(&self, bytes: &[u8]) -> Vec<u8> {
        match &self.ephemeral_auth {
            Some(auth) => auth.redact_bytes(bytes),
            None => bytes.to_vec(),
        }
    }

    pub(super) fn redact_str(&self, text: &str) -> String {
        match &self.ephemeral_auth {
            Some(auth) => auth.redact_secret(text),
            None => text.to_owned(),
        }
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
        let mut command = self.try_command(dir, args)?;
        let askpass = if may_require_auth {
            match AskpassGuard::create() {
                Ok(guard) => {
                    guard.configure(&mut command, self.ephemeral_auth.as_ref());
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
                let auth_ref = self.ephemeral_auth.as_ref();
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
                            if let Some(auth) = auth_ref
                                && auth.contains_secret_bytes(&chunk[..n])
                            {
                                let redacted = auth.redact_bytes(&chunk[..n]);
                                crate::oplog::append_command_output(log_id, false, &redacted);
                            } else {
                                crate::oplog::append_command_output(log_id, false, &chunk[..n]);
                            }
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
                            if let Some(auth) = auth_ref
                                && auth.contains_secret_bytes(&chunk[..n])
                            {
                                let redacted = auth.redact_bytes(&chunk[..n]);
                                crate::oplog::append_command_output(log_id, true, &redacted);
                            } else {
                                crate::oplog::append_command_output(log_id, true, &chunk[..n]);
                            }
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
        if let Ok(out) = &mut output
            && self.ephemeral_auth.is_some()
        {
            self.redact_bytes_in_place(&mut out.stdout);
            self.redact_bytes_in_place(&mut out.stderr);
        }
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
            Err(error) => {
                let redacted_err = self.redact_str(&error.to_string());
                crate::oplog::finish_command(
                    log_id,
                    dir,
                    "git",
                    &rendered_args,
                    started,
                    None,
                    &[],
                    redacted_err.as_bytes(),
                    false,
                );
            }
        }
        if let Ok(output) = &mut output {
            output.stderr = strip_git_trace_performance_lines(&output.stderr);
        }
        output
    }
}

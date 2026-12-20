pub use crate::error::CliError;
use std::ffi::OsStr;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use super::*;

impl GitCli {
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

    pub(super) fn command(&self, dir: &Path, args: &[impl AsRef<OsStr>]) -> Command {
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

pub(super) fn is_git_trace_performance_line(line: &str) -> bool {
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

pub(super) fn strip_git_trace_performance_lines(stderr: &[u8]) -> Vec<u8> {
    let mut cleaned = Vec::with_capacity(stderr.len());
    for chunk in stderr.split_inclusive(|&byte| byte == b'\n') {
        let line = String::from_utf8_lossy(chunk);
        if !is_git_trace_performance_line(&line) {
            cleaned.extend_from_slice(chunk);
        }
    }
    cleaned
}

pub(super) fn display_args(args: &[impl AsRef<OsStr>]) -> String {
    args.iter()
        .map(|arg| arg.as_ref().to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) const MAX_STDOUT_DIAGNOSTIC_BYTES: usize = 4096;

pub(super) fn diagnostic_stdout_snippet(stdout_trimmed: &str) -> (String, bool) {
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

pub(super) fn failure_message_from_output(output: &Output) -> String {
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

pub(super) fn git_subcommand(args: &[impl AsRef<OsStr>]) -> Option<String> {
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

pub(super) fn command_may_require_auth(args: &[impl AsRef<OsStr>]) -> bool {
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

pub(super) fn should_stream_live_output(args: &[impl AsRef<OsStr>]) -> bool {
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

pub use crate::error::CliError;
use std::ffi::OsStr;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub(super) use super::exec_spawn::*;
use super::*;

pub(super) const MAX_CAPTURED_PIPE_BYTES: usize = 256 * 1024;

/// Reads a child process pipe to EOF while retaining at most `max_bytes`,
/// continuing to drain excess bytes so the child never deadlocks on a full pipe.
pub(super) fn read_to_end_capped(mut pipe: impl Read, max_bytes: usize) -> Vec<u8> {
    let mut captured = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match pipe.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if captured.len() < max_bytes {
                    let take = n.min(max_bytes - captured.len());
                    captured.extend_from_slice(&buf[..take]);
                }
            }
        }
    }
    captured
}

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
        let override_path = environment
            .iter()
            .rev()
            .find(|(name, _)| *name == "PATH")
            .map(|(_, value)| OsStr::new(*value));
        let may_require_auth = command_may_require_auth(args);
        let mut command =
            self.try_command_with_program_and_path(dir, "git", args, override_path)?;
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
        let _askpass = if may_require_auth && self.ephemeral_auth.is_some() {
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
                let (Some(stdout_pipe), Some(stderr_pipe)) =
                    (child.stdout.take(), child.stderr.take())
                else {
                    terminate_child_tree(&mut child, own_process_group);
                    let _ = child.wait();
                    crate::oplog::clear_command_pid(log_id);
                    return Err(CliError::Output {
                        program: "git".into(),
                        source: std::io::Error::other("child stdio pipe unavailable"),
                    });
                };
                let wait_started = Instant::now();
                let stdout_reader =
                    scope.spawn(move || read_to_end_capped(stdout_pipe, MAX_CAPTURED_PIPE_BYTES));
                let stderr_reader =
                    scope.spawn(move || read_to_end_capped(stderr_pipe, MAX_CAPTURED_PIPE_BYTES));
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
                let redacted_err = self.redact_str(&err.to_string());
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
                return Err(err);
            }
        };
        if self.ephemeral_auth.is_some() {
            self.redact_bytes_in_place(&mut output.stdout);
            self.redact_bytes_in_place(&mut output.stderr);
        }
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
                stderr: self.redact_str(&failure_message_from_output(&output)),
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
        let mut command = self.try_command(dir, args)?;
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
        let (Some(mut stdout), Some(mut stderr_pipe)) = (child.stdout.take(), child.stderr.take())
        else {
            terminate_child_tree(&mut child, false);
            let _ = child.wait();
            let err = CliError::Output {
                program: "git".into(),
                source: std::io::Error::other("child stdio pipe unavailable"),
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
        };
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
        let mut command = self.try_command_with_program(dir, program, args)?;
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = match spawn_command(command) {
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
        let output = match thread::scope(|scope| {
            let (Some(stdout_pipe), Some(stderr_pipe)) = (child.stdout.take(), child.stderr.take())
            else {
                terminate_child_tree(&mut child, false);
                let _ = child.wait();
                return Err(std::io::Error::other("child stdio pipe unavailable"));
            };
            let stdout_reader =
                scope.spawn(move || read_to_end_capped(stdout_pipe, MAX_CAPTURED_PIPE_BYTES));
            let stderr_reader =
                scope.spawn(move || read_to_end_capped(stderr_pipe, MAX_CAPTURED_PIPE_BYTES));
            let status = child.wait();
            let stdout = stdout_reader.join().unwrap_or_default();
            let stderr = stderr_reader.join().unwrap_or_default();
            status.map(|status| Output {
                status,
                stdout,
                stderr,
            })
        }) {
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

    /// Runs git and caps captured stdout bytes, terminating the child process
    /// cleanly if output exceeds `max_stdout_bytes`.
    pub fn output_capped(
        &self,
        dir: &Path,
        args: &[impl AsRef<OsStr>],
        input: Option<&[u8]>,
        max_stdout_bytes: usize,
    ) -> Result<Output, CliError> {
        let rendered_args = display_args(args);
        let program_label = format!("git {rendered_args}");
        let started = std::time::Instant::now();
        let log_id = crate::oplog::begin_command(dir, "git", &rendered_args);
        let mut command = self.try_command(dir, args)?;
        command
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let result = thread::scope(|scope| {
            let mut child = spawn_command(command).map_err(|source| CliError::Spawn {
                program: "git".into(),
                source,
            })?;
            let stdin_task = input.and_then(|bytes| {
                let mut pipe = child.stdin.take()?;
                Some(scope.spawn(move || {
                    let _ = std::io::copy(&mut &bytes[..], &mut pipe);
                }))
            });
            let (Some(mut stdout_pipe), Some(mut stderr_pipe)) =
                (child.stdout.take(), child.stderr.take())
            else {
                terminate_child_tree(&mut child, false);
                let _ = child.wait();
                if let Some(t) = stdin_task {
                    let _ = t.join();
                }
                return Err(CliError::Output {
                    program: program_label.clone(),
                    source: std::io::Error::other("child stdio pipe unavailable"),
                });
            };
            let stderr_task = scope.spawn(move || {
                let mut captured = Vec::new();
                let mut chunk = [0u8; 4096];
                while let Ok(n) = stderr_pipe.read(&mut chunk) {
                    if n == 0 {
                        break;
                    }
                    if captured.len() < 256 * 1024 {
                        let take = n.min(256 * 1024 - captured.len());
                        captured.extend_from_slice(&chunk[..take]);
                    }
                }
                captured
            });
            let mut stdout = Vec::new();
            let mut chunk = [0u8; 8192];
            let mut exceeded = false;
            loop {
                match stdout_pipe.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        if stdout.len().saturating_add(n) > max_stdout_bytes {
                            exceeded = true;
                            terminate_child_tree(&mut child, false);
                            break;
                        }
                        stdout.extend_from_slice(&chunk[..n]);
                    }
                    Err(source) => {
                        terminate_child_tree(&mut child, false);
                        let _ = child.wait();
                        let _ = stderr_task.join();
                        if let Some(t) = stdin_task {
                            let _ = t.join();
                        }
                        return Err(CliError::Output {
                            program: program_label.clone(),
                            source,
                        });
                    }
                }
            }
            let status = child.wait().map_err(|source| CliError::Output {
                program: program_label.clone(),
                source,
            })?;
            let stderr = stderr_task.join().unwrap_or_default();
            if let Some(t) = stdin_task {
                let _ = t.join();
            }
            if exceeded {
                return Err(CliError::Output {
                    program: program_label.clone(),
                    source: std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("git output exceeded limit ({max_stdout_bytes} bytes)"),
                    ),
                });
            }
            Ok(Output {
                status,
                stdout,
                stderr,
            })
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
        Ok(output)
    }

    #[cfg(test)]
    pub(super) fn command(&self, dir: &Path, args: &[impl AsRef<OsStr>]) -> Command {
        self.try_command(dir, args)
            .expect("test git command should not be blocked by restricted config")
    }

    pub(super) fn try_command(
        &self,
        dir: &Path,
        args: &[impl AsRef<OsStr>],
    ) -> Result<Command, CliError> {
        self.try_command_with_program(dir, "git", args)
    }
}

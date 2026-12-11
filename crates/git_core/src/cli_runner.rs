pub use crate::error::CliError;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::io;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::thread;

const STREAM_BUFFER_BYTES: usize = 64 * 1024;

const REPOSITORY_ENVIRONMENT_VARIABLES: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
];

fn is_repository_environment_variable(name: &str) -> bool {
    REPOSITORY_ENVIRONMENT_VARIABLES
        .iter()
        .any(|blocked| name.eq_ignore_ascii_case(blocked))
}

#[derive(Clone, Debug, Default)]
pub struct ShellEnvironment(pub Arc<HashMap<String, String>>);

#[derive(Clone, Debug, Default)]
pub struct GitCli {
    environment: ShellEnvironment,
}

impl GitCli {
    pub fn with_environment(environment: ShellEnvironment) -> Self {
        Self { environment }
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
        let output = self.output_unchecked(dir, args, input)?;
        if !output.status.success() {
            return Err(CliError::Failed {
                program: format!("git {}", display_args(args)),
                status: output.status,
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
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
        let started = std::time::Instant::now();
        let rendered_args = display_args(args);
        let capture_stdout = should_capture_stdout(args);
        let log_id = crate::oplog::begin_command(dir, "git", &rendered_args);
        let mut command = self.command(dir, args);
        command.stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let output = thread::scope(|scope| {
            let mut child = command.spawn().map_err(|source| CliError::Spawn {
                program: "git".into(),
                source,
            })?;
            crate::oplog::set_command_pid(log_id, child.id());
            let stdin = input.map(|bytes| {
                let mut pipe = child.stdin.take().unwrap();
                scope.spawn(move || {
                    let _ = io::copy(&mut &bytes[..], &mut pipe);
                })
            });
            let output = if capture_stdout {
                let mut stdout_pipe = child.stdout.take().expect("stdout is piped");
                let mut stderr_pipe = child.stderr.take().expect("stderr is piped");
                let stdout_reader = scope.spawn(move || {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    while let Ok(n) = stdout_pipe.read(&mut chunk) {
                        if n == 0 {
                            break;
                        }
                        crate::oplog::append_command_output(log_id, false, &chunk[..n]);
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    buf
                });
                let stderr_reader = scope.spawn(move || {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    while let Ok(n) = stderr_pipe.read(&mut chunk) {
                        if n == 0 {
                            break;
                        }
                        crate::oplog::append_command_output(log_id, true, &chunk[..n]);
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    buf
                });
                let status = child.wait();
                let stdout = stdout_reader.join().unwrap_or_default();
                let stderr = stderr_reader.join().unwrap_or_default();
                status.map(|status| Output {
                    status,
                    stdout,
                    stderr,
                })
            } else {
                child.wait_with_output()
            };
            if let Some(task) = stdin {
                let _ = task.join();
            }
            crate::oplog::clear_command_pid(log_id);
            output.map_err(|source| CliError::Output {
                program: "git".into(),
                source,
            })
        });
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
                capture_stdout,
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
        let started = std::time::Instant::now();
        let rendered_args = display_args(args);
        let capture_stdout = should_capture_stdout(args);
        let log_id = crate::oplog::begin_command(dir, "git", &rendered_args);
        let mut command = self.command(dir, args);
        command
            .envs(environment.iter().copied())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let output = match command.output() {
            Ok(output) => output,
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
        crate::oplog::finish_command(
            log_id,
            dir,
            "git",
            &rendered_args,
            started,
            Some(output.status),
            &output.stdout,
            &output.stderr,
            capture_stdout,
        );
        if !output.status.success() {
            return Err(CliError::Failed {
                program: format!("git {}", display_args(args)),
                status: output.status,
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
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
        let mut child = self
            .command(dir, args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|source| CliError::Spawn {
                program: "git".into(),
                source,
            })?;
        {
            let mut stdout = child.stdout.take().expect("stdout is piped");
            let mut buffer = vec![0u8; STREAM_BUFFER_BYTES];
            loop {
                let read = stdout
                    .read(&mut buffer)
                    .map_err(|source| CliError::Output {
                        program: "git".into(),
                        source,
                    })?;
                if read == 0 {
                    break;
                }
                consume(&buffer[..read]);
            }
        }
        let output = child
            .wait_with_output()
            .map_err(|source| CliError::Output {
                program: "git".into(),
                source,
            })?;
        crate::oplog::command(
            dir,
            "git",
            display_args(args).as_str(),
            started,
            Some(output.status),
            &output.stderr,
            0,
        );
        if !output.status.success() {
            return Err(CliError::Failed {
                program: format!("git {}", display_args(args)),
                status: output.status,
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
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
        let output = match self
            .command_with_program(dir, program, args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
        {
            Ok(output) => output,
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
        if !output.status.success() {
            return Err(CliError::Failed {
                program: program.to_string(),
                status: output.status,
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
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
        command.current_dir(dir).args(args).envs(
            self.environment
                .0
                .iter()
                .filter(|(name, _)| !is_repository_environment_variable(name)),
        );
        for name in REPOSITORY_ENVIRONMENT_VARIABLES {
            command.env_remove(name);
        }
        if program == "git" {
            // Never block background GUI commands waiting for interactive
            // `/dev/tty` credential or SSH prompts; fail fast with a clear
            // error in stderr instead.
            command.env("GIT_TERMINAL_PROMPT", "0");
            command.env("GCM_INTERACTIVE", "never");
            command.env("SSH_ASKPASS_REQUIRE", "never");
            let has_custom_ssh = self.environment.0.keys().any(|key| {
                key.eq_ignore_ascii_case("GIT_SSH_COMMAND") || key.eq_ignore_ascii_case("GIT_SSH")
            }) || std::env::var_os("GIT_SSH_COMMAND").is_some()
                || std::env::var_os("GIT_SSH").is_some();
            if !has_custom_ssh {
                command.env(
                    "GIT_SSH_COMMAND",
                    "ssh -o BatchMode=yes -o ConnectTimeout=15 -o ServerAliveInterval=10 -o ServerAliveCountMax=3",
                );
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        command
    }
}

fn display_args(args: &[impl AsRef<OsStr>]) -> String {
    args.iter()
        .map(|arg| arg.as_ref().to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ")
}

fn should_capture_stdout(args: &[impl AsRef<OsStr>]) -> bool {
    let Some(subcommand) = args
        .iter()
        .map(|arg| arg.as_ref().to_string_lossy())
        .find(|arg| !arg.starts_with('-'))
    else {
        return false;
    };
    matches!(
        subcommand.as_ref(),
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

pub fn capture_login_shell_environment(shell: &Path) -> Result<ShellEnvironment, CliError> {
    let output = Command::new(shell)
        .args(["-l", "-c", "env -0"])
        .output()
        .map_err(|source| CliError::Spawn {
            program: shell.display().to_string(),
            source,
        })?;
    if !output.status.success() {
        return Err(CliError::Failed {
            program: shell.display().to_string(),
            status: output.status,
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        });
    }
    Ok(ShellEnvironment(Arc::new(parse_environment(
        &output.stdout,
    ))))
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
}

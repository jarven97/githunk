use std::ffi::OsStr;
#[cfg(unix)]
use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, Output};

use super::*;

impl GitCli {
    pub(super) fn try_command_with_program(
        &self,
        dir: &Path,
        program: &str,
        args: &[impl AsRef<OsStr>],
    ) -> Result<Command, CliError> {
        self.try_command_with_program_and_path(dir, program, args, None)
    }

    pub(super) fn try_command_with_program_and_path(
        &self,
        dir: &Path,
        program: &str,
        args: &[impl AsRef<OsStr>],
        override_path: Option<&OsStr>,
    ) -> Result<Command, CliError> {
        #[cfg(unix)]
        let mut command = {
            let resolved = resolve_unix_program_path(program, override_path, &self.environment);
            Command::new(resolved)
        };
        #[cfg(not(unix))]
        let mut command = {
            let _ = override_path;
            Command::new(program)
        };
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
            if self.ephemeral_auth.is_some() && command_may_require_auth(args) {
                // Clear inherited credential helpers (e.g. GCM) so only the single-shot
                // GIT_ASKPASS token is offered for this subprocess.
                command.args(["-c", "credential.helper="]);
            }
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
                    "gpg.openpgp.program=false",
                    "-c",
                    "gpg.x509.program=false",
                    "-c",
                    "log.showSignature=false",
                    "-c",
                    "core.alternateRefsCommand=false",
                    "-c",
                    "protocol.file.allow=user",
                    "-c",
                    "protocol.fd.allow=never",
                    "-c",
                    "uploadpack.packObjectsHook=",
                    "-c",
                    "filter.lfs.clean=",
                    "-c",
                    "filter.lfs.smudge=",
                    "-c",
                    "filter.lfs.process=",
                    "-c",
                    "filter.lfs.required=false",
                ]);
                let repo_overrides =
                    restricted::restricted_repo_overrides(dir).map_err(|reason| {
                        CliError::Output {
                            program: program.to_owned(),
                            source: std::io::Error::new(
                                std::io::ErrorKind::PermissionDenied,
                                reason,
                            ),
                        }
                    })?;
                command.args(repo_overrides);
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
            command.env_remove(ASKPASS_USERNAME_ENV);
            command.env_remove(ASKPASS_TOKEN_ENV);
            command.env_remove(ASKPASS_HOST_ENV);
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
        Ok(command)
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

#[cfg(unix)]
fn resolve_unix_program_path(
    program: &str,
    override_path: Option<&OsStr>,
    env: &ShellEnvironment,
) -> OsString {
    use std::os::unix::fs::PermissionsExt;

    if program.contains('/') {
        return OsString::from(program);
    }
    let effective_path = override_path
        .map(OsStr::to_os_string)
        .or_else(|| env.0.get("PATH").map(OsString::from))
        .or_else(|| std::env::var_os("PATH"));
    if let Some(path_val) = effective_path {
        for dir in std::env::split_paths(&path_val) {
            if !dir.is_absolute() {
                continue;
            }
            let candidate = dir.join(program);
            if let Ok(meta) = std::fs::metadata(&candidate)
                && meta.is_file()
                && (meta.permissions().mode() & 0o111) != 0
            {
                return candidate.into_os_string();
            }
        }
    }
    OsString::from(program)
}

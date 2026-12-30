//! CLI argument parsing, single-instance IPC, immediate detach, and VS Code-style
//! `githunk` shell command installation / uninstallation.

mod install;
pub(crate) use install::*;
mod ipc;
pub(crate) use ipc::*;
#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use githunk_workbench::{CliCommandSpec, CliInvocation, CliOutcome};
use serde::{Deserialize, Serialize};

use crate::settings;

pub(crate) const CLI_ENV_FLAG: &str = "GITHUNK_CLI";

#[cfg(unix)]
const DEFAULT_UNIX_CLI_TARGET: &str = "/usr/local/bin/githunk";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CliAction {
    PrintVersion,
    PrintHelp,
    PrintCommandHelp(CliCommandSpec),
    Launch {
        paths: Vec<PathBuf>,
        detach: bool,
        foreground: bool,
        silent: bool,
    },
    RunCommand {
        invocation: CliInvocation,
        detach: bool,
        foreground: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct IpcRequest {
    pub(crate) token: String,
    #[serde(default)]
    pub(crate) paths: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) invocation: Option<CliInvocation>,
    pub(crate) activate: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct IpcResponse {
    pub(crate) ok: bool,
    pub(crate) exit_code: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) stdout: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) stderr: Option<String>,
}

impl IpcResponse {
    pub(crate) fn ok() -> Self {
        Self {
            ok: true,
            exit_code: 0,
            stdout: None,
            stderr: None,
        }
    }

    pub(crate) fn error(exit_code: i32, message: impl Into<String>) -> Self {
        Self {
            ok: false,
            exit_code,
            stdout: None,
            stderr: Some(message.into()),
        }
    }

    pub(crate) fn from_outcome(outcome: &CliOutcome) -> Self {
        match outcome {
            CliOutcome::Handled {
                exit_code,
                stdout,
                stderr,
            } => Self {
                ok: *exit_code == 0,
                exit_code: *exit_code,
                stdout: stdout.clone(),
                stderr: stderr.clone(),
            },
            CliOutcome::Failed { exit_code, message } => Self {
                ok: false,
                exit_code: *exit_code,
                stdout: None,
                stderr: Some(message.clone()),
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CliInstallStatus {
    Installed {
        target: PathBuf,
    },
    NotInstalled {
        target: PathBuf,
    },
    #[cfg(unix)]
    Conflict {
        target: PathBuf,
        existing: PathBuf,
    },
}

pub(crate) fn version_text() -> String {
    format!("githunk {}", env!("CARGO_PKG_VERSION"))
}

pub(crate) fn help_text(known_commands: &[CliCommandSpec]) -> String {
    let mut out = format!(
        "GitHunk {}\n\n\
         USAGE:\n\
         \x20   githunk [OPTIONS] [PATH...]\n\
         \x20   githunk <COMMAND> [ARGS...]\n\n",
        env!("CARGO_PKG_VERSION")
    );
    if !known_commands.is_empty() {
        out.push_str("COMMANDS:\n");
        for spec in known_commands {
            out.push_str(&format!("    {:<19} {}\n", spec.name, spec.summary));
        }
        out.push_str("\nRun 'githunk <COMMAND> --help' for command-specific usage.\n\n");
    }
    out.push_str(
        "ARGS:\n\
         \x20   [PATH...]           One or more Git repository or folder paths to open\n\n\
         OPTIONS:\n\
         \x20   -h, --help          Print help information and exit\n\
         \x20   -V, --version       Print version information and exit\n\
         \x20   -w, --wait          Keep the CLI attached in the foreground (do not detach)\n\
         \x20   --foreground        Run directly in the foreground (do not detach)\n\
         \x20   --detach            Detach immediately after launching the GUI\n\
         \x20   --silent            Start silently in the system tray without opening a window\n",
    );
    out
}

pub(crate) fn command_help_text(spec: &CliCommandSpec) -> String {
    let mut out = format!("{}\n\nUSAGE:\n    {}\n", spec.summary, spec.usage);
    if !spec.aliases.is_empty() {
        out.push_str(&format!("\nALIASES:\n    {}\n", spec.aliases.join(", ")));
    }
    if !spec.examples.is_empty() {
        out.push_str("\nEXAMPLES:\n");
        for example in spec.examples {
            out.push_str(&format!("    {example}\n"));
        }
    }
    out
}

/// Parses CLI arguments before GPUI/Cocoa initialization so `--version`,
/// `--help`, and `<command> --help` return instantaneously and relative paths
/// are resolved against the caller's working directory.
///
/// Subcommand vs. path disambiguation:
/// - After `--`, all remaining arguments are treated as paths.
/// - Otherwise, if the first positional argument matches a known plugin
///   subcommand (or alias) AND does not exist as a path in `cwd`, it is parsed
///   as a [`CliAction::RunCommand`].
pub(crate) fn parse_cli_args<I, S>(
    args: I,
    cwd: &Path,
    cli_env_set: bool,
    known_commands: &[CliCommandSpec],
) -> CliAction
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    let mut paths = Vec::new();
    let mut detach = cli_env_set;
    let mut foreground = false;
    let mut silent = false;
    let mut treat_rest_as_paths = false;

    let mut iter = args.into_iter();
    while let Some(raw) = iter.next() {
        let arg: OsString = raw.into();
        if !treat_rest_as_paths && let Some(text) = arg.to_str() {
            if text.starts_with("-psn_") {
                continue;
            }
            match text {
                "--" => {
                    treat_rest_as_paths = true;
                    continue;
                }
                "-V" | "--version" => return CliAction::PrintVersion,
                "-h" | "--help" => return CliAction::PrintHelp,
                "--detach" => {
                    detach = true;
                    continue;
                }
                "--foreground" | "--no-detach" | "-w" | "--wait" => {
                    foreground = true;
                    continue;
                }
                "--silent" | "--minimized" => {
                    silent = true;
                    continue;
                }
                _ if text.starts_with('-') => {
                    // Ignore unknown flags gracefully so macOS/OS-injected flags
                    // never prevent launching the GUI.
                    continue;
                }
                _ => {
                    if paths.is_empty()
                        && let Some(spec) = known_commands.iter().find(|spec| spec.matches(text))
                        && !cwd.join(text).exists()
                    {
                        let cmd_args: Vec<String> = iter
                            .map(|rest| rest.into().to_string_lossy().into_owned())
                            .collect();
                        let mut wants_help = false;
                        for token in &cmd_args {
                            if token == "--" {
                                break;
                            }
                            if token == "-h" || token == "--help" {
                                wants_help = true;
                                break;
                            }
                        }
                        if wants_help {
                            return CliAction::PrintCommandHelp(*spec);
                        }
                        return CliAction::RunCommand {
                            invocation: CliInvocation {
                                command: spec.name.to_owned(),
                                args: cmd_args,
                                cwd: cwd.to_path_buf(),
                            },
                            detach: detach && !foreground,
                            foreground,
                        };
                    }
                }
            }
        }
        let path = resolve_cli_path(Path::new(&arg), cwd);
        if !paths
            .iter()
            .any(|existing: &PathBuf| githunk_util::path::paths_equivalent_lexical(existing, &path))
        {
            paths.push(path);
        }
    }

    CliAction::Launch {
        paths,
        detach: detach && !foreground,
        foreground,
        silent,
    }
}

fn resolve_cli_path(path: &Path, cwd: &Path) -> PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    githunk_util::path::canonicalize_path(&joined)
        .unwrap_or_else(|_| githunk_util::path::strip_windows_verbatim_prefix(&joined))
}

#[cfg(target_os = "macos")]
fn strip_inactive_malloc_stack_logging(cmd: &mut Command) {
    for name in [
        "MallocStackLogging",
        "MallocStackLoggingNoCompact",
        "MallocStackLoggingLite",
        "MallocStackLoggingDirectory",
    ] {
        if let Ok(val) = std::env::var(name) {
            let trimmed = val.trim();
            if trimmed.is_empty()
                || trimmed == "0"
                || trimmed.eq_ignore_ascii_case("false")
                || trimmed.eq_ignore_ascii_case("no")
            {
                cmd.env_remove(name);
            }
        }
    }
}

/// Spawns the current executable in detached foreground mode so the invoking
/// terminal returns immediately.
pub(crate) fn spawn_detached_gui(paths: &[PathBuf], silent: bool) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let mut cmd = Command::new(exe);
    #[cfg(target_os = "macos")]
    strip_inactive_malloc_stack_logging(&mut cmd);
    cmd.arg("--foreground")
        .env_remove(CLI_ENV_FLAG)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if silent {
        cmd.arg("--silent");
    }
    if !paths.is_empty() {
        cmd.arg("--");
        for path in paths {
            cmd.arg(path);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    }
    cmd.spawn().map(|_| ())
}

/// Spawns the current executable in detached foreground mode to execute a CLI
/// subcommand on cold start, preserving the caller's working directory.
pub(crate) fn spawn_detached_gui_for_command(invocation: &CliInvocation) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let mut cmd = Command::new(exe);
    #[cfg(target_os = "macos")]
    strip_inactive_malloc_stack_logging(&mut cmd);
    cmd.arg("--foreground")
        .arg(&invocation.command)
        .args(&invocation.args)
        .current_dir(&invocation.cwd)
        .env_remove(CLI_ENV_FLAG)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    }
    cmd.spawn().map(|_| ())
}

// ---------------------------------------------------------------------------
// Single-instance IPC
// ---------------------------------------------------------------------------

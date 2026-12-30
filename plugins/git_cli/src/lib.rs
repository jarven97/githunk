//! Built-in CLI subcommand plugin (`show`, `blame`, `log`, `ws`).
//!
//! Uses only [`githunk_plugin_api`] types and [`ShellNavigator`] so CLI command
//! logic stays decoupled from `AppShell` internals and desktop IPC transport.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::App;

use githunk_plugin_api::{
    ActivationPolicy, CliCommandSpec, CliOutcome, PluginError, PluginManifest, PluginRegistrar,
    ShellNavigator, WorkbenchPlugin, WorkspaceSummary,
};

/// Static CLI subcommand catalog contributed by [`GitCliPlugin`].
pub const GIT_CLI_COMMANDS: &[CliCommandSpec] = &[
    CliCommandSpec {
        name: "show",
        aliases: &[],
        summary: "Inspect a commit in the repository graph",
        usage: "githunk show <rev> [repo]",
        examples: &["githunk show HEAD", "githunk show a1b2c3d /path/to/repo"],
    },
    CliCommandSpec {
        name: "blame",
        aliases: &["annotate"],
        summary: "Open Git blame for a file (and optional line)",
        usage: "githunk blame <file[:line]>",
        examples: &["githunk blame src/main.rs", "githunk blame src/main.rs:42"],
    },
    CliCommandSpec {
        name: "log",
        aliases: &["history"],
        summary: "Open file history for a file",
        usage: "githunk log <file>",
        examples: &["githunk log src/main.rs"],
    },
    CliCommandSpec {
        name: "ws",
        aliases: &["workspace"],
        summary: "List workspaces or open all repositories in a workspace",
        usage: "githunk ws [name|id]",
        examples: &["githunk ws", "githunk ws work"],
    },
];

/// Built-in workbench plugin contributing core Git CLI subcommands.
#[derive(Clone, Copy, Debug, Default)]
pub struct GitCliPlugin;

impl GitCliPlugin {
    pub const ID: &'static str = "cli.git";
}

impl WorkbenchPlugin for GitCliPlugin {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn display_name(&self) -> String {
        "Git CLI Commands".to_owned()
    }

    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: Self::ID,
            display_name: "Git CLI Commands",
            version: env!("CARGO_PKG_VERSION"),
            activation: ActivationPolicy::Startup,
            dependencies: &[],
            toggleable: false,
        }
    }

    fn static_cli_commands(&self) -> &'static [CliCommandSpec] {
        GIT_CLI_COMMANDS
    }

    fn on_mount(
        &self,
        registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        registrar.register_cli_command(
            GIT_CLI_COMMANDS[0],
            Rc::new(|inv, ctx, _window, cx| {
                execute_show(&inv.args, &inv.cwd, ctx.nav.as_ref(), cx)
            }),
        );
        registrar.register_cli_command(
            GIT_CLI_COMMANDS[1],
            Rc::new(|inv, ctx, _window, cx| {
                execute_blame(&inv.args, &inv.cwd, ctx.nav.as_ref(), cx)
            }),
        );
        registrar.register_cli_command(
            GIT_CLI_COMMANDS[2],
            Rc::new(|inv, ctx, _window, cx| execute_log(&inv.args, &inv.cwd, ctx.nav.as_ref(), cx)),
        );
        registrar.register_cli_command(
            GIT_CLI_COMMANDS[3],
            Rc::new(|inv, ctx, _window, cx| execute_ws(&inv.args, ctx.nav.as_ref(), cx)),
        );
        Ok(())
    }
}

fn execute_show(args: &[String], cwd: &Path, nav: &dyn ShellNavigator, cx: &mut App) -> CliOutcome {
    let Some(rev) = args.first() else {
        return CliOutcome::error("missing revision argument. Usage: githunk show <rev> [repo]");
    };
    if args.len() > 2 {
        return CliOutcome::error("too many arguments. Usage: githunk show <rev> [repo]");
    }
    let search_start = match args.get(1) {
        Some(repo_arg) => resolve_path_against_cwd(Path::new(repo_arg), cwd),
        None => cwd.to_path_buf(),
    };
    let canonical = githunk_util::path::canonicalize_path(&search_start)
        .unwrap_or_else(|_| githunk_util::path::strip_windows_verbatim_prefix(&search_start));
    let Some(repo_root) = find_git_repo_root(&canonical) else {
        return CliOutcome::error(format!(
            "not inside a git repository: {}",
            canonical.display()
        ));
    };
    match nav.open_and_reveal_commit(repo_root, rev.clone(), cx) {
        Ok(()) => CliOutcome::ok(),
        Err(err) => CliOutcome::error(err),
    }
}

fn execute_blame(
    args: &[String],
    cwd: &Path,
    nav: &dyn ShellNavigator,
    cx: &mut App,
) -> CliOutcome {
    let Some(raw_target) = args.first() else {
        return CliOutcome::error("missing file argument. Usage: githunk blame <file[:line]>");
    };
    if args.len() > 1 {
        return CliOutcome::error("too many arguments. Usage: githunk blame <file[:line]>");
    }
    let (file_part, line) = match parse_file_and_line(raw_target) {
        Ok(parsed) => parsed,
        Err(err) => return CliOutcome::error(err),
    };
    let (repo_root, rel_path) = match resolve_file_in_repo(file_part, cwd) {
        Ok(resolved) => resolved,
        Err(err) => return CliOutcome::error(err),
    };
    match nav.open_file_blame(repo_root, rel_path, line, cx) {
        Ok(()) => CliOutcome::ok(),
        Err(err) => CliOutcome::error(err),
    }
}

fn execute_log(args: &[String], cwd: &Path, nav: &dyn ShellNavigator, cx: &mut App) -> CliOutcome {
    let Some(raw_target) = args.first() else {
        return CliOutcome::error("missing file argument. Usage: githunk log <file>");
    };
    if args.len() > 1 {
        return CliOutcome::error("too many arguments. Usage: githunk log <file>");
    }
    let (repo_root, rel_path) = match resolve_file_in_repo(raw_target, cwd) {
        Ok(resolved) => resolved,
        Err(err) => return CliOutcome::error(err),
    };
    match nav.open_file_history(repo_root, rel_path, cx) {
        Ok(()) => CliOutcome::ok(),
        Err(err) => CliOutcome::error(err),
    }
}

fn execute_ws(args: &[String], nav: &dyn ShellNavigator, cx: &mut App) -> CliOutcome {
    if args.is_empty() {
        let workspaces = nav.list_workspaces(cx);
        return CliOutcome::ok_with_stdout(format_workspace_list(&workspaces));
    }
    if args.len() > 1 {
        return CliOutcome::error("too many arguments. Usage: githunk ws [name|id]");
    }
    match nav.open_workspace(&args[0], cx) {
        Ok(()) => CliOutcome::ok(),
        Err(err) => CliOutcome::error(err),
    }
}

/// Parses `<file>` or `<file>:<1-based-line>`, keeping Windows drive letters
/// (e.g. `C:\path\file.rs:42`) intact.
pub(crate) fn parse_file_and_line(raw: &str) -> Result<(&str, Option<usize>), String> {
    if let Some((path_part, line_part)) = raw.rsplit_once(':')
        && !path_part.is_empty()
        && !line_part.is_empty()
        && line_part.bytes().all(|b| b.is_ascii_digit())
    {
        let line = line_part
            .parse::<usize>()
            .map_err(|_| format!("invalid line number: {line_part}"))?;
        if line == 0 {
            return Err("line number must be >= 1".into());
        }
        return Ok((path_part, Some(line)));
    }
    Ok((raw, None))
}

fn resolve_path_against_cwd(path: &Path, cwd: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    }
}

/// Walks upwards from `start` (or its parent if `start` is a file) to find the
/// nearest enclosing directory containing a `.git` entry.
pub(crate) fn find_git_repo_root(start: &Path) -> Option<PathBuf> {
    let dir = if start.is_file() {
        start.parent()?
    } else {
        start
    };
    dir.ancestors()
        .find(|ancestor| ancestor.join(".git").exists())
        .map(Path::to_path_buf)
}

/// Resolves a user-supplied file path relative to `cwd` and returns
/// `(repo_root, repo_relative_posix_path)`.
pub(crate) fn resolve_file_in_repo(
    raw_file: &str,
    cwd: &Path,
) -> Result<(PathBuf, String), String> {
    let candidate = resolve_path_against_cwd(Path::new(raw_file), cwd);
    if !candidate.exists() {
        return Err(format!("file not found: {}", candidate.display()));
    }
    if candidate.is_dir() {
        return Err(format!(
            "expected a file, got directory: {}",
            candidate.display()
        ));
    }
    let canonical = githunk_util::path::canonicalize_path(&candidate)
        .unwrap_or_else(|_| githunk_util::path::strip_windows_verbatim_prefix(&candidate));
    let repo_root = find_git_repo_root(&canonical)
        .ok_or_else(|| format!("not inside a git repository: {}", canonical.display()))?;
    let rel_posix = githunk_util::path::strip_path_prefix_posix_lexical(&canonical, &repo_root)
        .ok_or_else(|| {
            format!(
                "file {} is outside repository {}",
                canonical.display(),
                repo_root.display()
            )
        })?;
    Ok((repo_root, rel_posix))
}

/// Formats workspace summaries for `githunk ws` stdout output.
pub(crate) fn format_workspace_list(workspaces: &[WorkspaceSummary]) -> String {
    if workspaces.is_empty() {
        return "No workspaces configured.\n".to_owned();
    }
    let mut out = String::new();
    for ws in workspaces {
        let noun = if ws.repo_count == 1 { "repo" } else { "repos" };
        out.push_str(&format!("{}\t({} {})\n", ws.name, ws.repo_count, noun));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_file_and_line_handles_plain_line_and_windows_drive_paths() {
        assert_eq!(
            parse_file_and_line("src/main.rs"),
            Ok(("src/main.rs", None))
        );
        assert_eq!(
            parse_file_and_line("src/main.rs:42"),
            Ok(("src/main.rs", Some(42)))
        );
        assert_eq!(
            parse_file_and_line(r"C:\repo\src\main.rs:12"),
            Ok((r"C:\repo\src\main.rs", Some(12)))
        );
        assert_eq!(
            parse_file_and_line(r"C:\repo\src\main.rs"),
            Ok((r"C:\repo\src\main.rs", None))
        );
        assert!(parse_file_and_line("src/main.rs:0").is_err());
    }

    #[test]
    fn resolve_file_in_repo_finds_root_and_relative_posix_path() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "githunk-cli-plugin-test-{}-{unique}",
            std::process::id()
        ));
        let repo = root.join("demo-repo");
        let nested = repo.join("src").join("nested");
        std::fs::create_dir_all(repo.join(".git")).expect("create .git");
        std::fs::create_dir_all(&nested).expect("create nested dir");
        let file = nested.join("lib.rs");
        std::fs::write(&file, "fn main() {}\n").expect("write file");

        let (found_root, rel) = resolve_file_in_repo("nested/lib.rs", &repo.join("src"))
            .expect("resolve relative file");
        let canonical_repo = githunk_util::path::canonicalize_path(&repo).expect("canonical repo");
        assert_eq!(found_root, canonical_repo);
        assert_eq!(rel, "src/nested/lib.rs");

        // Directory should be rejected.
        assert!(resolve_file_in_repo("nested", &repo.join("src")).is_err());
        // Missing file should be rejected.
        assert!(resolve_file_in_repo("missing.rs", &repo).is_err());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn format_workspace_list_handles_empty_and_populated_lists() {
        assert_eq!(format_workspace_list(&[]), "No workspaces configured.\n");
        let text = format_workspace_list(&[
            WorkspaceSummary {
                id: "ws-1".into(),
                name: "Work".into(),
                repo_count: 1,
            },
            WorkspaceSummary {
                id: "ws-2".into(),
                name: "OSS".into(),
                repo_count: 3,
            },
        ]);
        assert_eq!(text, "Work\t(1 repo)\nOSS\t(3 repos)\n");
    }

    #[test]
    fn git_cli_commands_catalog_includes_expected_commands_and_aliases() {
        let names: Vec<&str> = GIT_CLI_COMMANDS.iter().map(|c| c.name).collect();
        assert_eq!(names, vec!["show", "blame", "log", "ws"]);
        assert!(GIT_CLI_COMMANDS.iter().any(|c| c.matches("annotate")));
        assert!(GIT_CLI_COMMANDS.iter().any(|c| c.matches("history")));
        assert!(GIT_CLI_COMMANDS.iter().any(|c| c.matches("workspace")));
    }
}

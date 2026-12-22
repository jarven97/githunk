mod branches_tags;
mod fetch_pull_push;
mod merge_worktree_stash;
mod submodules;

pub use self::branches_tags::*;
pub use self::fetch_pull_push::*;
pub use self::merge_worktree_stash::*;
pub use self::submodules::*;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::cli_runner::{CliError, GitCli};
use crate::context::RepoContext;

pub fn stage_file(cli: &GitCli, context: &RepoContext, path: &Path) -> Result<(), CliError> {
    cli.run(
        &context.work_dir,
        &[
            OsStr::new("--literal-pathspecs"),
            OsStr::new("add"),
            OsStr::new("--"),
            path.as_os_str(),
        ],
    )
}

fn has_head_commit(cli: &GitCli, context: &RepoContext) -> Result<bool, CliError> {
    if let Ok(repo) = crate::open_repo_cached(&context.work_dir) {
        return Ok(repo.head_id().is_ok());
    }
    Ok(cli
        .output_unchecked(&context.work_dir, &["rev-parse", "--verify", "HEAD"], None)?
        .status
        .success())
}

pub fn unstage_file(cli: &GitCli, context: &RepoContext, path: &Path) -> Result<(), CliError> {
    if has_head_commit(cli, context)? {
        cli.run(
            &context.work_dir,
            &[
                OsStr::new("--literal-pathspecs"),
                OsStr::new("reset"),
                OsStr::new("--quiet"),
                OsStr::new("HEAD"),
                OsStr::new("--"),
                path.as_os_str(),
            ],
        )
    } else {
        cli.run(
            &context.work_dir,
            &[
                OsStr::new("--literal-pathspecs"),
                OsStr::new("rm"),
                OsStr::new("--cached"),
                OsStr::new("--quiet"),
                OsStr::new("--"),
                path.as_os_str(),
            ],
        )
    }
}

pub fn stage_directory(cli: &GitCli, context: &RepoContext, dir: &Path) -> Result<(), CliError> {
    cli.run(
        &context.work_dir,
        &[
            OsStr::new("--literal-pathspecs"),
            OsStr::new("add"),
            OsStr::new("--"),
            dir.as_os_str(),
        ],
    )
}

pub fn unstage_directory(cli: &GitCli, context: &RepoContext, dir: &Path) -> Result<(), CliError> {
    if has_head_commit(cli, context)? {
        cli.run(
            &context.work_dir,
            &[
                OsStr::new("--literal-pathspecs"),
                OsStr::new("restore"),
                OsStr::new("--staged"),
                OsStr::new("--"),
                dir.as_os_str(),
            ],
        )
    } else {
        cli.run(
            &context.work_dir,
            &[
                OsStr::new("--literal-pathspecs"),
                OsStr::new("rm"),
                OsStr::new("--cached"),
                OsStr::new("-r"),
                OsStr::new("--quiet"),
                OsStr::new("--"),
                dir.as_os_str(),
            ],
        )
    }
}

pub fn stage_all_changes(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    cli.run(
        &context.work_dir,
        &["--literal-pathspecs", "add", "--all", "--"],
    )
}

pub fn unstage_all_changes(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    if has_head_commit(cli, context)? {
        cli.run(
            &context.work_dir,
            &["--literal-pathspecs", "reset", "--quiet", "HEAD", "--"],
        )
    } else {
        cli.run(
            &context.work_dir,
            &[
                "--literal-pathspecs",
                "rm",
                "-r",
                "--cached",
                "--quiet",
                "--",
                ".",
            ],
        )
    }
}

pub fn head_commit_message(
    cli: &GitCli,
    context: &RepoContext,
) -> Result<Option<String>, CliError> {
    if let Ok(repo) = crate::open_repo_cached(&context.work_dir) {
        return match repo.head_commit() {
            Ok(commit) => Ok(Some(
                String::from_utf8_lossy(commit.message_raw_sloppy().as_ref())
                    .trim_end()
                    .to_owned(),
            )),
            Err(_) => Ok(None),
        };
    }
    let head = cli.output_unchecked(
        &context.work_dir,
        &["rev-parse", "--verify", "--quiet", "HEAD"],
        None,
    )?;
    if !head.status.success() {
        return Ok(None);
    }
    let output = cli.output(
        &context.work_dir,
        &["log", "-1", "--format=%B", "HEAD"],
        None,
    )?;
    Ok(Some(
        String::from_utf8_lossy(&output.stdout)
            .trim_end()
            .to_owned(),
    ))
}

/// Loads the repository's configured `commit.template` file (via
/// `git config --path --get commit.template`), stripping `#` comment lines.
/// Returns `Ok(None)` when no template is configured or the template is empty.
pub fn load_commit_template(
    cli: &GitCli,
    context: &RepoContext,
) -> Result<Option<String>, CliError> {
    let mut from_repo_local_config = false;
    let path = if let Ok(repo) = crate::open_repo_cached(&context.work_dir) {
        let config = repo.config_snapshot();
        if let Some(sections) = config.plumbing().sections_by_name("commit") {
            from_repo_local_config = sections.into_iter().any(|sec| {
                sec.value("template").is_some()
                    && matches!(
                        sec.meta().source,
                        gix::config::Source::Local | gix::config::Source::Worktree
                    )
            });
        }
        match config.trusted_path("commit.template") {
            Ok(Some(path)) if !path.as_os_str().is_empty() => path,
            Ok(_) => return Ok(None),
            Err(_) => return Ok(None),
        }
    } else {
        from_repo_local_config = true;
        let output = cli.output_unchecked(
            &context.work_dir,
            &["config", "--path", "--get", "commit.template"],
            None,
        )?;
        if !output.status.success() {
            return Ok(None);
        }
        let raw_path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if raw_path.is_empty() {
            return Ok(None);
        }
        PathBuf::from(raw_path)
    };
    let resolved = if path.is_absolute() {
        path
    } else {
        context.work_dir.join(path)
    };
    if cli.is_restricted() || from_repo_local_config {
        let Ok(canon_work_dir) = std::fs::canonicalize(&context.work_dir) else {
            return Ok(None);
        };
        let Ok(canon_resolved) = std::fs::canonicalize(&resolved) else {
            return Ok(None);
        };
        if !canon_resolved.starts_with(&canon_work_dir) {
            return Ok(None);
        }
    }
    let content = match std::fs::read_to_string(&resolved) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(CliError::Output {
                program: format!("read commit.template {}", resolved.display()),
                source: err,
            });
        }
    };
    let filtered: Vec<&str> = content
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect();
    let trimmed = filtered.join("\n").trim().to_owned();
    if trimmed.is_empty() {
        Ok(None)
    } else {
        Ok(Some(trimmed))
    }
}

fn commit_args(message: &str, no_verify: bool, amend: bool) -> Vec<&str> {
    let mut args = vec!["commit"];
    if amend {
        args.push("--amend");
    }
    if no_verify {
        args.push("--no-verify");
    }
    args.extend(["-m", message]);
    args
}

pub fn commit(
    cli: &GitCli,
    context: &RepoContext,
    message: &str,
    no_verify: bool,
    amend: bool,
) -> Result<(), CliError> {
    let finishing_merge_like = !amend
        && (context.git_dir.join("MERGE_HEAD").exists()
            || context.git_dir.join("CHERRY_PICK_HEAD").exists()
            || context.git_dir.join("REVERT_HEAD").exists());
    let (old_head, prev_branches) = if finishing_merge_like && repo_has_submodules(context) {
        (head_oid_hex(context), snapshot_submodule_branches(context))
    } else {
        (None, std::collections::HashMap::new())
    };
    cli.run(&context.work_dir, &commit_args(message, no_verify, amend))?;
    if finishing_merge_like {
        update_submodules_after_head_change(cli, context, old_head.as_deref(), &prev_branches);
    }
    Ok(())
}

pub use githunk_core::ops::ResetMode;

fn is_submodule_path(cli: &GitCli, context: &RepoContext, path: &Path) -> Result<bool, CliError> {
    if let Ok(repo) = crate::open_repo_cached(&context.work_dir)
        && let Ok(index) = repo.index_or_empty()
    {
        let normalized = path.to_string_lossy().replace('\\', "/");
        if let Some(entry) = index.entry_by_path(gix::bstr::BStr::new(normalized.as_bytes())) {
            return Ok(entry.mode == gix::index::entry::Mode::COMMIT);
        }
        return Ok(false);
    }
    let output = cli.output_unchecked(
        &context.work_dir,
        &[
            OsStr::new("--literal-pathspecs"),
            OsStr::new("ls-files"),
            OsStr::new("--stage"),
            OsStr::new("--"),
            path.as_os_str(),
        ],
        None,
    )?;
    if !output.status.success() {
        return Ok(false);
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(text.lines().any(|line| line.starts_with("160000 ")))
}

fn list_submodule_paths(cli: &GitCli, context: &RepoContext) -> Result<Vec<PathBuf>, CliError> {
    if let Ok(repo) = crate::open_repo_cached(&context.work_dir)
        && let Ok(index) = repo.index_or_empty()
    {
        let mut paths = Vec::new();
        for entry in index.entries() {
            if entry.mode == gix::index::entry::Mode::COMMIT {
                let bytes = entry.path(&index);
                if let Ok(p) = gix::path::from_byte_slice(bytes.as_ref()) {
                    paths.push(p.to_path_buf());
                }
            }
        }
        return Ok(paths);
    }
    let output = cli.output_unchecked(&context.work_dir, &["ls-files", "--stage"], None)?;
    if !output.status.success() {
        return Ok(Vec::new());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut paths = Vec::new();
    for line in text.lines() {
        if line.starts_with("160000 ")
            && let Some((_, path_str)) = line.split_once('\t')
        {
            let trimmed = path_str.trim();
            if !trimmed.is_empty() {
                paths.push(PathBuf::from(trimmed));
            }
        }
    }
    Ok(paths)
}

fn discard_submodule(cli: &GitCli, context: &RepoContext, path: &Path) -> Result<(), CliError> {
    let sub_dir =
        crate::resolve_worktree_path(&context.work_dir, path).map_err(|err| CliError::Output {
            program: format!("discard submodule {}", path.display()),
            source: err,
        })?;
    if sub_dir.join(".git").exists() {
        let _ = cli.output_unchecked(&sub_dir, &["reset", "--hard", "HEAD"], None)?;
        let _ = cli.output_unchecked(&sub_dir, &["clean", "-fd"], None)?;
    }
    let has_head = has_head_commit(cli, context)?;
    if has_head {
        let _ = cli.output_unchecked(
            &context.work_dir,
            &[
                OsStr::new("--literal-pathspecs"),
                OsStr::new("reset"),
                OsStr::new("--quiet"),
                OsStr::new("HEAD"),
                OsStr::new("--"),
                path.as_os_str(),
            ],
            None,
        )?;
        let update = cli.output_unchecked(
            &context.work_dir,
            &[
                OsStr::new("submodule"),
                OsStr::new("update"),
                OsStr::new("--init"),
                OsStr::new("--force"),
                OsStr::new("--"),
                path.as_os_str(),
            ],
            None,
        )?;
        if !update.status.success() {
            // Fallback when `.gitmodules` is absent or the submodule commit is
            // already local inside the submodule repo: reset directly to the
            // gitlink OID recorded in HEAD.
            let tree_entry = cli.output_unchecked(
                &context.work_dir,
                &[
                    OsStr::new("--literal-pathspecs"),
                    OsStr::new("ls-tree"),
                    OsStr::new("HEAD"),
                    OsStr::new("--"),
                    path.as_os_str(),
                ],
                None,
            )?;
            let expected_oid = String::from_utf8_lossy(&tree_entry.stdout)
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(2))
                .map(str::to_owned);
            if let Some(oid) = expected_oid
                && oid.len() == 40
                && oid.bytes().all(|b| b.is_ascii_hexdigit())
                && sub_dir.join(".git").exists()
            {
                cli.run(&sub_dir, &["checkout", "--force", "--detach", "--", &oid])?;
                cli.run(&sub_dir, &["clean", "-fd"])?;
            } else {
                return Err(CliError::Failed {
                    program: format!("git submodule update --init --force -- {}", path.display()),
                    status: update.status,
                    stderr: String::from_utf8_lossy(&update.stderr).into_owned(),
                });
            }
        }
    }
    if sub_dir.join(".git").exists() {
        let _ = cli.output_unchecked(&sub_dir, &["clean", "-fd"], None)?;
    }
    Ok(())
}

pub fn discard_file_changes(
    cli: &GitCli,
    context: &RepoContext,
    path: &Path,
    is_untracked: bool,
) -> Result<(), CliError> {
    crate::resolve_worktree_path(&context.work_dir, path).map_err(|err| CliError::Output {
        program: format!("discard {}", path.display()),
        source: err,
    })?;
    if is_untracked {
        return delete_worktree_file(context, path);
    }
    if is_submodule_path(cli, context, path)? {
        return discard_submodule(cli, context, path);
    }
    let has_head = has_head_commit(cli, context)?;
    if has_head {
        let tracked_in_head = cli
            .output_unchecked(
                &context.work_dir,
                &[
                    OsStr::new("cat-file"),
                    OsStr::new("-e"),
                    OsStr::new(&format!(
                        "HEAD:{}",
                        path.to_string_lossy().replace('\\', "/")
                    )),
                ],
                None,
            )?
            .status
            .success();
        if tracked_in_head {
            return cli.run(
                &context.work_dir,
                &[
                    OsStr::new("--literal-pathspecs"),
                    OsStr::new("checkout"),
                    OsStr::new("HEAD"),
                    OsStr::new("--"),
                    path.as_os_str(),
                ],
            );
        }
    }
    unstage_file(cli, context, path)?;
    delete_worktree_file(context, path)
}

pub fn discard_all_changes(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    let has_head = has_head_commit(cli, context)?;
    if has_head {
        cli.run(&context.work_dir, &["reset", "--hard", "HEAD"])?;
    } else {
        let _ = cli.output_unchecked(&context.work_dir, &["rm", "-rf", "--cached", "."], None)?;
    }
    cli.run(&context.work_dir, &["clean", "-fd"])?;
    for submodule_path in list_submodule_paths(cli, context)? {
        discard_submodule(cli, context, &submodule_path)?;
    }
    Ok(())
}

pub fn stash_file(cli: &GitCli, context: &RepoContext, path: &Path) -> Result<(), CliError> {
    cli.run(
        &context.work_dir,
        &[
            OsStr::new("--literal-pathspecs"),
            OsStr::new("stash"),
            OsStr::new("push"),
            OsStr::new("--include-untracked"),
            OsStr::new("--"),
            path.as_os_str(),
        ],
    )
}

pub fn stash_directory(
    cli: &GitCli,
    context: &RepoContext,
    dir: &Path,
    message: Option<&str>,
    include_untracked: bool,
) -> Result<(), CliError> {
    let mut args: Vec<&OsStr> = vec![
        OsStr::new("--literal-pathspecs"),
        OsStr::new("stash"),
        OsStr::new("push"),
    ];
    if include_untracked {
        args.push(OsStr::new("-u"));
    }
    let trimmed_message = message.map(str::trim).filter(|msg| !msg.is_empty());
    if let Some(msg) = trimmed_message {
        args.push(OsStr::new("-m"));
        args.push(OsStr::new(msg));
    }
    args.push(OsStr::new("--"));
    args.push(dir.as_os_str());
    cli.run(&context.work_dir, &args)
}

pub use githunk_core::ignore_patterns_for_path;

pub fn ignore_pattern(context: &RepoContext, pattern: &str) -> Result<(), CliError> {
    if pattern.chars().any(|c| c == '\n' || c == '\r' || c == '\0') {
        return Err(CliError::Output {
            program: "write .gitignore".to_string(),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "ignore pattern cannot contain newline or NUL characters",
            ),
        });
    }
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return Ok(());
    }
    let gitignore_path = context.work_dir.join(".gitignore");
    if let Ok(meta) = std::fs::symlink_metadata(&gitignore_path)
        && meta.file_type().is_symlink()
    {
        return Err(CliError::Output {
            program: "write .gitignore".to_string(),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "refusing to write through .gitignore symlink",
            ),
        });
    }
    let existing = match std::fs::read_to_string(&gitignore_path) {
        Ok(content) => content,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => {
            return Err(CliError::Output {
                program: "read .gitignore".to_string(),
                source: err,
            });
        }
    };
    if existing.lines().any(|line| line.trim() == pattern) {
        return Ok(());
    }
    let mut updated = existing;
    if !updated.is_empty() && !updated.ends_with('\n') {
        updated.push('\n');
    }
    updated.push_str(pattern);
    updated.push('\n');
    std::fs::write(&gitignore_path, updated).map_err(|err| CliError::Output {
        program: "write .gitignore".to_string(),
        source: err,
    })
}

/// Iteratively scans `dir` (without following symlinks) for any nested `.git`
/// directory or gitdir file so discarding an untracked folder never silently
/// destroys an embedded Git repository (matching `git clean -fd` safety).
fn find_nested_git_metadata(dir: &Path) -> std::io::Result<Option<PathBuf>> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        for entry in std::fs::read_dir(&current)? {
            let entry = entry?;
            let name = entry.file_name();
            if name.to_string_lossy().eq_ignore_ascii_case(".git") {
                return Ok(Some(entry.path()));
            }
            let file_type = entry.file_type()?;
            if file_type.is_dir() && !file_type.is_symlink() {
                stack.push(entry.path());
            }
        }
    }
    Ok(None)
}

pub fn delete_worktree_file(context: &RepoContext, path: &Path) -> Result<(), CliError> {
    let target =
        crate::resolve_worktree_path(&context.work_dir, path).map_err(|err| CliError::Output {
            program: format!("remove {}", path.display()),
            source: err,
        })?;
    match std::fs::symlink_metadata(&target) {
        Ok(metadata) => {
            let res = if metadata.is_dir() {
                if let Some(nested_git) =
                    find_nested_git_metadata(&target).map_err(|err| CliError::Output {
                        program: format!("scan {}", path.display()),
                        source: err,
                    })?
                {
                    return Err(CliError::Output {
                        program: format!("remove {}", path.display()),
                        source: std::io::Error::new(
                            std::io::ErrorKind::PermissionDenied,
                            format!(
                                "refusing to delete directory containing a nested Git repository: {}",
                                nested_git.display()
                            ),
                        ),
                    });
                }
                std::fs::remove_dir_all(&target)
            } else {
                std::fs::remove_file(&target)
            };
            res.map_err(|err| CliError::Output {
                program: format!("remove {}", path.display()),
                source: err,
            })
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(CliError::Output {
            program: format!("remove {}", path.display()),
            source: err,
        }),
    }
}

pub fn list_repository_files(
    cli: &GitCli,
    context: &RepoContext,
) -> Result<Vec<PathBuf>, CliError> {
    let mut files = Vec::new();
    let mut pending = Vec::new();
    let push_entry = |entry: &[u8], out: &mut Vec<PathBuf>| {
        if entry.is_empty() {
            return;
        }
        #[cfg(unix)]
        let path = {
            use std::os::unix::ffi::OsStrExt;
            PathBuf::from(std::ffi::OsStr::from_bytes(entry))
        };
        #[cfg(not(unix))]
        let path = PathBuf::from(String::from_utf8_lossy(entry).as_ref());
        out.push(path);
    };
    cli.stream_stdout(
        &context.work_dir,
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
        |chunk| {
            let mut start = 0;
            while let Some(pos) = chunk[start..].iter().position(|&b| b == 0) {
                let end = start + pos;
                if pending.is_empty() {
                    push_entry(&chunk[start..end], &mut files);
                } else {
                    pending.extend_from_slice(&chunk[start..end]);
                    push_entry(&pending, &mut files);
                    pending.clear();
                }
                start = end + 1;
            }
            if start < chunk.len() {
                pending.extend_from_slice(&chunk[start..]);
            }
        },
    )?;
    if !pending.is_empty() {
        push_entry(&pending, &mut files);
    }
    Ok(files)
}

pub use githunk_core::infer_repo_name_from_url;

/// Initializes a new Git repository at `path`, creating the directory if needed.
pub fn init_repository(
    cli: &GitCli,
    path: &Path,
    initial_branch: Option<&str>,
) -> Result<(), CliError> {
    if path.as_os_str().is_empty() {
        return Err(CliError::Output {
            program: "git init".to_owned(),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "repository path cannot be empty",
            ),
        });
    }
    let branch = initial_branch
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(branch) = branch
        && (branch.starts_with('-') || branch.chars().any(|c| c.is_whitespace() || c.is_control()))
    {
        return Err(CliError::Output {
            program: "git init".to_owned(),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "invalid initial branch name",
            ),
        });
    }
    std::fs::create_dir_all(path).map_err(|err| CliError::Output {
        program: format!("create {}", path.display()),
        source: err,
    })?;
    match branch {
        Some(branch) => cli.run(path, &["init", "-b", branch]),
        None => cli.run(path, &["init"]),
    }
}

/// Builds the validated `git clone` argument list for [`clone_repository_with_options`].
pub fn build_clone_args(
    url: &str,
    destination: &Path,
    options: &githunk_core::CloneOptions,
) -> Result<Vec<std::ffi::OsString>, CliError> {
    validate_remote_url(url)?;
    let url = url.trim();
    if destination.as_os_str().is_empty() {
        return Err(CliError::Output {
            program: "git clone".to_owned(),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "destination path cannot be empty",
            ),
        });
    }
    let branch = options
        .branch
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(branch) = branch
        && (branch.starts_with('-') || branch.chars().any(|c| c.is_whitespace() || c.is_control()))
    {
        return Err(CliError::Output {
            program: "git clone".to_owned(),
            source: std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid branch name"),
        });
    }

    let mut args: Vec<std::ffi::OsString> = vec!["clone".into(), "--progress".into()];
    if options.recursive {
        args.push("--recurse-submodules".into());
    }
    if let Some(branch) = branch {
        args.push("--branch".into());
        args.push(branch.into());
    }
    if options.shallow {
        match &options.history_limit {
            Some(githunk_core::ShallowHistoryLimit::Depth(depth)) => {
                if *depth == 0 {
                    return Err(CliError::Output {
                        program: "git clone".to_owned(),
                        source: std::io::Error::new(
                            std::io::ErrorKind::InvalidInput,
                            "shallow clone depth must be at least 1",
                        ),
                    });
                }
                args.push("--depth".into());
                args.push(depth.to_string().into());
            }
            Some(githunk_core::ShallowHistoryLimit::SinceDate(since)) => {
                let since = since.trim();
                if since.is_empty() || since.chars().any(|c| c.is_control()) {
                    return Err(CliError::Output {
                        program: "git clone".to_owned(),
                        source: std::io::Error::new(
                            std::io::ErrorKind::InvalidInput,
                            "invalid shallow-since date",
                        ),
                    });
                }
                args.push(format!("--shallow-since={since}").into());
            }
            None => {
                args.push("--depth".into());
                args.push("50".into());
            }
        }
    }
    if options.sparse_checkout {
        args.push("--sparse".into());
        if options.blobless {
            args.push("--filter=blob:none".into());
        }
    }
    for flag in &options.custom_flags {
        let trimmed = flag.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.chars().any(|c| matches!(c, '\0' | '\r' | '\n')) {
            return Err(CliError::Output {
                program: "git clone".to_owned(),
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "custom flag contains invalid control characters",
                ),
            });
        }
        args.push(trimmed.into());
    }
    args.push("--".into());
    args.push(url.into());
    args.push(destination.as_os_str().to_os_string());
    Ok(args)
}

fn reject_unsafe_clone_flags(options: &githunk_core::CloneOptions) -> Result<(), CliError> {
    for flag in &options.custom_flags {
        let trimmed = flag.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        let is_dangerous = lower == "-c"
            || lower.starts_with("-c") && trimmed.len() > 2 && !trimmed.starts_with("--")
            || lower == "--config"
            || lower.starts_with("--config=")
            || lower == "-u"
            || lower.starts_with("-u") && trimmed.len() > 2 && !trimmed.starts_with("--")
            || lower == "--upload-pack"
            || lower.starts_with("--upload-pack=")
            || lower == "--template"
            || lower.starts_with("--template=")
            || lower == "--exec"
            || lower.starts_with("--exec=");
        if is_dangerous {
            return Err(CliError::Output {
                program: "git clone".to_owned(),
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("unsafe clone flag rejected in restricted mode: {trimmed}"),
                ),
            });
        }
    }
    Ok(())
}

/// Clones a Git repository from `url` into `destination` with full [`CloneOptions`].
pub fn clone_repository_with_options(
    cli: &GitCli,
    url: &str,
    destination: &Path,
    options: &githunk_core::CloneOptions,
) -> Result<(), CliError> {
    if cli.is_restricted() {
        reject_unsafe_clone_flags(options)?;
    }
    let args = build_clone_args(url, destination, options)?;
    let cwd = destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(std::env::temp_dir);
    std::fs::create_dir_all(&cwd).map_err(|err| CliError::Output {
        program: format!("create {}", cwd.display()),
        source: err,
    })?;

    let arg_refs: Vec<&OsStr> = args.iter().map(std::ffi::OsString::as_os_str).collect();
    cli.run(&cwd, &arg_refs)?;

    if options.sparse_checkout {
        let paths: Vec<&str> = options
            .sparse_paths
            .iter()
            .map(String::as_str)
            .map(str::trim)
            .filter(|p| !p.is_empty() && !p.contains('\0'))
            .collect();
        if !paths.is_empty() {
            let mut sparse_args: Vec<&OsStr> = vec![
                OsStr::new("sparse-checkout"),
                OsStr::new("set"),
                OsStr::new("--"),
            ];
            for path in paths {
                sparse_args.push(OsStr::new(path));
            }
            cli.run(destination, &sparse_args)?;
        }
    }
    Ok(())
}

/// Clones a Git repository from `url` into `destination`.
pub fn clone_repository(
    cli: &GitCli,
    url: &str,
    destination: &Path,
    branch: Option<&str>,
    recursive: bool,
) -> Result<(), CliError> {
    clone_repository_with_options(
        cli,
        url,
        destination,
        &githunk_core::CloneOptions {
            branch: branch.map(ToOwned::to_owned),
            recursive,
            ..githunk_core::CloneOptions::default()
        },
    )
}

#[cfg(test)]
mod tests;

use crate::cli_runner::{CliError, GitCli};
use crate::context::RepoContext;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::Path;

use super::*;

/// Merges `branch` (local or remote ref) into the currently checked out branch.
pub fn merge_branch(cli: &GitCli, context: &RepoContext, branch: &str) -> Result<(), CliError> {
    if branch.trim().is_empty() || branch.starts_with('-') {
        return Err(invalid_remote_input("invalid branch reference"));
    }
    let has_submodules = repo_has_submodules(context);
    let old_head = if has_submodules {
        head_oid_hex(context)
    } else {
        None
    };
    let prev_branches = if has_submodules {
        snapshot_submodule_branches(context)
    } else {
        HashMap::new()
    };
    let merge_result = run_merge_ort_command(
        cli,
        context,
        &["merge", "--no-ff", "--no-edit", "--no-stat", "--", branch],
    );
    if let Err(err) = merge_result {
        if has_submodules {
            sync_auto_merged_submodules_during_merge(cli, context);
        }
        return Err(err);
    }
    if has_submodules {
        update_submodules_after_head_change(cli, context, old_head.as_deref(), &prev_branches);
        let current_branch = current_local_branch(&context.work_dir);
        attach_submodules_to_branches_with_previous(
            cli,
            context,
            current_branch.as_deref(),
            &prev_branches,
        );
    }
    Ok(())
}

/// Aborts an in-progress merge and restores the pre-merge state.
pub fn abort_merge(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    let gitmodules_entries = read_gitmodules_entries(context);
    let (prev_submodule_branches, merge_head_gitlinks) = if !gitmodules_entries.is_empty() {
        let paths: Vec<String> = gitmodules_entries.iter().map(|(p, _)| p.clone()).collect();
        (
            snapshot_submodule_branches(context),
            submodule_gitlink_oids(context, "MERGE_HEAD", &paths),
        )
    } else {
        (HashMap::new(), HashMap::new())
    };
    cli.run(&context.work_dir, &["merge", "--abort"])?;
    if !gitmodules_entries.is_empty() {
        let superproject_branch = current_local_branch(&context.work_dir);
        let paths: Vec<String> = gitmodules_entries.iter().map(|(p, _)| p.clone()).collect();
        let head_gitlinks = submodule_gitlink_oids(context, "HEAD", &paths);
        for (sub_path, configured_branch) in &gitmodules_entries {
            let Some(sub_dir) = resolve_safe_submodule_dir(&context.work_dir, sub_path) else {
                continue;
            };
            let prev_branch = prev_submodule_branches.get(sub_path).map(String::as_str);
            let (cur_branch, cur_oid) = submodule_head_state(&sub_dir);
            if cur_branch.is_none()
                && let Some(cur_oid) = cur_oid
                && let Some(&head_oid) = head_gitlinks.get(sub_path)
                && cur_oid != head_oid
                && merge_head_gitlinks.get(sub_path) == Some(&cur_oid)
                && is_submodule_worktree_clean(cli, &sub_dir)
            {
                if let Some(branch) = find_matching_submodule_branch(
                    &sub_dir,
                    head_oid,
                    prev_branch,
                    superproject_branch.as_deref(),
                    configured_branch.as_deref(),
                ) {
                    let _ =
                        cli.output_unchecked(&sub_dir, &["switch", "--quiet", "--", &branch], None);
                } else {
                    let _ = cli.output_unchecked(
                        &sub_dir,
                        &["checkout", "--detach", "--", &head_oid.to_string()],
                        None,
                    );
                }
            }
            attach_submodule_to_branch(
                cli,
                &sub_dir,
                prev_branch,
                superproject_branch.as_deref(),
                configured_branch.as_deref(),
            );
        }
    }
    Ok(())
}

/// Completes an in-progress merge after all conflicts have been resolved and staged.
pub fn continue_merge(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    let has_submodules = repo_has_submodules(context);
    let old_head = if has_submodules {
        head_oid_hex(context)
    } else {
        None
    };
    let prev_branches = if has_submodules {
        snapshot_submodule_branches(context)
    } else {
        HashMap::new()
    };
    cli.run(&context.work_dir, &["commit", "--no-edit"])?;
    if has_submodules {
        update_submodules_after_head_change(cli, context, old_head.as_deref(), &prev_branches);
    }
    Ok(())
}

/// Continues an in-progress cherry-pick after all conflicts have been resolved and staged.
pub fn continue_cherry_pick(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    let has_submodules = repo_has_submodules(context);
    let old_head = if has_submodules {
        head_oid_hex(context)
    } else {
        None
    };
    let prev_branches = if has_submodules {
        snapshot_submodule_branches(context)
    } else {
        HashMap::new()
    };
    cli.run(
        &context.work_dir,
        &["-c", "core.editor=true", "cherry-pick", "--continue"],
    )?;
    if has_submodules {
        update_submodules_after_head_change(cli, context, old_head.as_deref(), &prev_branches);
    }
    Ok(())
}

/// Aborts an in-progress cherry-pick and restores the pre-cherry-pick state.
pub fn abort_cherry_pick(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["cherry-pick", "--abort"])
}

/// Continues an in-progress revert after all conflicts have been resolved and staged.
pub fn continue_revert(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    let has_submodules = repo_has_submodules(context);
    let old_head = if has_submodules {
        head_oid_hex(context)
    } else {
        None
    };
    let prev_branches = if has_submodules {
        snapshot_submodule_branches(context)
    } else {
        HashMap::new()
    };
    cli.run(
        &context.work_dir,
        &["-c", "core.editor=true", "revert", "--continue"],
    )?;
    if has_submodules {
        update_submodules_after_head_change(cli, context, old_head.as_deref(), &prev_branches);
    }
    Ok(())
}

/// Aborts an in-progress revert and restores the pre-revert state.
pub fn abort_revert(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["revert", "--abort"])
}

/// Safely writes raw bytes back to a worktree file (refusing path traversal,
/// symlink escapes, or directories) without staging it in Git.
pub fn write_worktree_file_bytes(
    context: &RepoContext,
    path: &Path,
    bytes: &[u8],
) -> Result<(), CliError> {
    let target =
        crate::resolve_worktree_path(&context.work_dir, path).map_err(|err| CliError::Output {
            program: format!("write {}", path.display()),
            source: err,
        })?;
    if let Ok(meta) = std::fs::symlink_metadata(&target) {
        if meta.file_type().is_symlink() {
            return Err(CliError::Output {
                program: format!("write {}", path.display()),
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "refusing to write worktree file through symlink",
                ),
            });
        }
        if meta.is_dir() {
            return Err(CliError::Output {
                program: format!("write {}", path.display()),
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "refusing to overwrite directory",
                ),
            });
        }
    }
    std::fs::write(&target, bytes).map_err(|err| CliError::Output {
        program: format!("write {}", path.display()),
        source: err,
    })
}

/// Safely writes UTF-8 text content back to a worktree file (refusing path
/// traversal, symlink escapes, or directories) without staging it in Git.
pub fn write_worktree_file(
    context: &RepoContext,
    path: &Path,
    content: &str,
) -> Result<(), CliError> {
    write_worktree_file_bytes(context, path, content.as_bytes())
}

/// Safely writes resolved conflict content back to a worktree file (refusing
/// path traversal or symlink escapes) and stages it in the Git index.
pub fn write_resolved_file(
    cli: &GitCli,
    context: &RepoContext,
    path: &Path,
    content: &str,
) -> Result<(), CliError> {
    write_worktree_file(context, path, content)?;
    stage_file(cli, context, path)
}

/// Adds a linked worktree at `path`. Without a branch name the new worktree is
/// detached at `start`, which is what "from this commit" means.
pub fn add_worktree(
    cli: &GitCli,
    context: &RepoContext,
    path: &Path,
    branch: Option<&str>,
    start: &str,
) -> Result<(), CliError> {
    if start.trim().is_empty() || start.starts_with('-') {
        return Err(invalid_remote_input("invalid start commit reference"));
    }
    let clean_path = githunk_util::path::strip_windows_verbatim_prefix(path);
    let path = clean_path.as_os_str();
    match branch {
        Some(branch) => {
            validate_branch_name(branch)?;
            cli.run(
                &context.work_dir,
                &[
                    OsStr::new("worktree"),
                    OsStr::new("add"),
                    OsStr::new("-b"),
                    OsStr::new(branch),
                    OsStr::new("--"),
                    path,
                    OsStr::new(start),
                ],
            )
        }
        None => cli.run(
            &context.work_dir,
            &[
                OsStr::new("worktree"),
                OsStr::new("add"),
                OsStr::new("--detach"),
                OsStr::new("--"),
                path,
                OsStr::new(start),
            ],
        ),
    }
}

pub use githunk_core::ops::WorktreeRemovalBlocker;

pub fn classify_worktree_removal_blocker(error: &CliError) -> Option<WorktreeRemovalBlocker> {
    let CliError::Failed { stderr, .. } = error else {
        return None;
    };
    githunk_core::classify_worktree_removal_blocker_stderr(stderr)
}

pub fn remove_worktree(cli: &GitCli, context: &RepoContext, path: &Path) -> Result<(), CliError> {
    let clean_path = githunk_util::path::strip_windows_verbatim_prefix(path);
    cli.run_with_environment(
        &context.work_dir,
        &[
            OsStr::new("worktree"),
            OsStr::new("remove"),
            OsStr::new("--"),
            clean_path.as_os_str(),
        ],
        &[("LC_ALL", "C")],
    )
}

pub fn remove_worktree_force(
    cli: &GitCli,
    context: &RepoContext,
    path: &Path,
) -> Result<(), CliError> {
    let clean_path = githunk_util::path::strip_windows_verbatim_prefix(path);
    cli.run_with_environment(
        &context.work_dir,
        &[
            OsStr::new("worktree"),
            OsStr::new("remove"),
            OsStr::new("--force"),
            OsStr::new("--"),
            clean_path.as_os_str(),
        ],
        &[("LC_ALL", "C")],
    )
}

pub fn stash_push(
    cli: &GitCli,
    context: &RepoContext,
    message: Option<&str>,
) -> Result<(), CliError> {
    match message.map(str::trim).filter(|m| !m.is_empty()) {
        Some(message) => cli.run(&context.work_dir, &["stash", "push", "-m", message]),
        None => cli.run(&context.work_dir, &["stash", "push"]),
    }
}

pub fn stash_pop(
    cli: &GitCli,
    context: &RepoContext,
    reference: Option<&str>,
) -> Result<(), CliError> {
    match reference.map(str::trim).filter(|r| !r.is_empty()) {
        Some(reference) => cli.run(&context.work_dir, &["stash", "pop", "--", reference]),
        None => cli.run(&context.work_dir, &["stash", "pop"]),
    }
}

pub fn stash_apply(cli: &GitCli, context: &RepoContext, reference: &str) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["stash", "apply", "--", reference])
}

pub fn stash_drop(cli: &GitCli, context: &RepoContext, reference: &str) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["stash", "drop", "--", reference])
}

/// Applies a patch to the working tree without touching the index or HEAD.
pub fn apply_patch(cli: &GitCli, context: &RepoContext, patch: &[u8]) -> Result<(), CliError> {
    cli.output(&context.work_dir, &["apply", "-"], Some(patch))
        .map(|_| ())
}

/// Stages a partial (hunk or line selection) unified patch into the Git index.
pub fn stage_patch(cli: &GitCli, context: &RepoContext, patch: &[u8]) -> Result<(), CliError> {
    cli.output(
        &context.work_dir,
        &[
            "apply",
            "--cached",
            "--unidiff-zero",
            "--whitespace=nowarn",
            "-",
        ],
        Some(patch),
    )
    .map(|_| ())
}

/// Unstages a partial (hunk or line selection) unified patch from the Git index.
pub fn unstage_patch(cli: &GitCli, context: &RepoContext, patch: &[u8]) -> Result<(), CliError> {
    cli.output(
        &context.work_dir,
        &[
            "apply",
            "--cached",
            "--reverse",
            "--unidiff-zero",
            "--whitespace=nowarn",
            "-",
        ],
        Some(patch),
    )
    .map(|_| ())
}

/// Discards a partial (hunk or line selection) unified patch from the working tree.
pub fn discard_patch(cli: &GitCli, context: &RepoContext, patch: &[u8]) -> Result<(), CliError> {
    cli.output(
        &context.work_dir,
        &[
            "apply",
            "--reverse",
            "--unidiff-zero",
            "--whitespace=nowarn",
            "-",
        ],
        Some(patch),
    )
    .map(|_| ())
}

pub(super) fn invalid_remote_input(message: &str) -> CliError {
    CliError::Output {
        program: "git remote".to_owned(),
        source: std::io::Error::new(std::io::ErrorKind::InvalidInput, message),
    }
}

pub(super) fn validate_remote_name(name: &str) -> Result<(), CliError> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed != name {
        return Err(invalid_remote_input(
            "remote name cannot be empty or have leading/trailing whitespace",
        ));
    }
    if name.starts_with('-') || name.chars().any(char::is_whitespace) {
        return Err(invalid_remote_input(
            "remote name cannot start with '-' or contain whitespace",
        ));
    }
    let synthetic_ref = format!("refs/remotes/{name}/HEAD");
    validate_full_ref_name(&synthetic_ref)
}

pub(super) fn validate_remote_url(url: &str) -> Result<(), CliError> {
    if url.chars().any(|c| c == '\0' || c == '\n' || c == '\r') {
        return Err(invalid_remote_input(
            "remote URL cannot contain control characters",
        ));
    }
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err(invalid_remote_input("remote URL cannot be empty"));
    }
    if trimmed.starts_with('-') {
        return Err(invalid_remote_input("remote URL cannot start with '-'"));
    }
    if trimmed.chars().any(|c| c == '\0' || c == '\n' || c == '\r') {
        return Err(invalid_remote_input(
            "remote URL cannot contain control characters",
        ));
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("ext::")
        || lower.starts_with("fd::")
        || (!lower.starts_with("http://")
            && !lower.starts_with("https://")
            && !lower.starts_with("ssh://")
            && !lower.starts_with("git://")
            && !lower.starts_with("file://")
            && trimmed.contains("::"))
    {
        return Err(invalid_remote_input(
            "unsupported remote transport helper in URL",
        ));
    }
    Ok(())
}

pub fn fetch_remote(cli: &GitCli, context: &RepoContext, name: &str) -> Result<(), CliError> {
    validate_remote_name(name)?;
    cli.run(&context.work_dir, &["fetch", "--prune", "--", name])
}

pub fn add_remote(
    cli: &GitCli,
    context: &RepoContext,
    name: &str,
    fetch_url: &str,
    push_url: Option<&str>,
) -> Result<(), CliError> {
    validate_remote_name(name)?;
    validate_remote_url(fetch_url)?;
    let fetch_url = fetch_url.trim();
    let push_url = push_url.map(str::trim).filter(|value| !value.is_empty());
    if let Some(push_url) = push_url {
        validate_remote_url(push_url)?;
    }
    cli.run(&context.work_dir, &["remote", "add", "--", name, fetch_url])?;
    if let Some(push_url) = push_url
        && push_url != fetch_url
    {
        cli.run(
            &context.work_dir,
            &["remote", "set-url", "--push", "--", name, push_url],
        )?;
    }
    Ok(())
}

pub fn edit_remote(
    cli: &GitCli,
    context: &RepoContext,
    current_name: &str,
    new_name: &str,
    fetch_url: &str,
    push_url: Option<&str>,
) -> Result<(), CliError> {
    validate_remote_name(current_name)?;
    validate_remote_name(new_name)?;
    validate_remote_url(fetch_url)?;
    let fetch_url = fetch_url.trim();
    let push_url = push_url.map(str::trim).filter(|value| !value.is_empty());
    if let Some(push_url) = push_url {
        validate_remote_url(push_url)?;
    }
    if current_name != new_name {
        cli.run(
            &context.work_dir,
            &["remote", "rename", "--", current_name, new_name],
        )?;
    }
    cli.run(
        &context.work_dir,
        &["remote", "set-url", "--", new_name, fetch_url],
    )?;
    if let Some(push_url) = push_url
        && push_url != fetch_url
    {
        cli.run(
            &context.work_dir,
            &["remote", "set-url", "--push", "--", new_name, push_url],
        )?;
    } else {
        let key = format!("remote.{new_name}.pushurl");
        let unset = cli.output_unchecked(
            &context.work_dir,
            &["config", "--unset-all", "--", key.as_str()],
            None,
        )?;
        // `git config --unset-all` exits with 5 when the key does not exist.
        if !unset.status.success() && unset.status.code() != Some(5) {
            return Err(CliError::Failed {
                program: format!("git config --unset-all {key}"),
                status: unset.status,
                stderr: String::from_utf8_lossy(&unset.stderr).into_owned(),
            });
        }
    }
    Ok(())
}

pub fn remove_remote(cli: &GitCli, context: &RepoContext, name: &str) -> Result<(), CliError> {
    validate_remote_name(name)?;
    // `git remote remove` rejects `--` (expects exact `argc == 2`);
    // `validate_remote_name` above already forbids names starting with `-`.
    cli.run(&context.work_dir, &["remote", "remove", name])
}

#[cfg(test)]
mod write_worktree_file_tests {
    use super::{write_worktree_file, write_worktree_file_bytes};
    use crate::context::RepoContext;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "githunk-write-wt-{label}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp test dir");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp_repo_context(label: &str) -> (TestDir, RepoContext) {
        let dir = TestDir::new(label);
        let git_dir = dir.path().join(".git");
        std::fs::create_dir_all(&git_dir).expect("git dir");
        let ctx = RepoContext {
            work_dir: dir.path().to_path_buf(),
            git_dir: git_dir.clone(),
            common_dir: git_dir,
            parent_stack: Vec::new(),
        };
        (dir, ctx)
    }

    #[test]
    fn write_worktree_file_preserves_exact_content_without_adding_newline() {
        let (dir, ctx) = temp_repo_context("exact");
        let rel = Path::new("notes.txt");
        std::fs::write(dir.path().join(rel), "before").expect("seed");
        write_worktree_file(&ctx, rel, "after without newline").expect("write");
        assert_eq!(
            std::fs::read_to_string(dir.path().join(rel)).expect("read"),
            "after without newline"
        );
    }

    #[test]
    fn write_worktree_file_rejects_traversal_and_directory() {
        let (dir, ctx) = temp_repo_context("reject");
        std::fs::create_dir_all(dir.path().join("subdir")).expect("subdir");
        assert!(write_worktree_file(&ctx, Path::new("../escape.txt"), "x").is_err());
        assert!(write_worktree_file(&ctx, Path::new("subdir"), "x").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn write_worktree_file_rejects_symlink() {
        let (dir, ctx) = temp_repo_context("symlink");
        let outside = TestDir::new("outside");
        let target = outside.path().join("secret.txt");
        std::fs::write(&target, "keep").expect("seed outside");
        std::os::unix::fs::symlink(&target, dir.path().join("link.txt")).expect("symlink");
        assert!(write_worktree_file(&ctx, Path::new("link.txt"), "pwn").is_err());
        assert_eq!(std::fs::read_to_string(&target).expect("read"), "keep");
    }

    #[test]
    fn write_worktree_file_bytes_roundtrips_non_utf8_encoding() {
        let (dir, ctx) = temp_repo_context("gbk");
        let rel = Path::new("legacy.txt");
        let text = "你好，世界\n第二行";
        let gbk_bytes = githunk_core::encode_text(text, githunk_core::TextEncoding::Gb18030);
        assert!(std::str::from_utf8(&gbk_bytes).is_err());

        write_worktree_file_bytes(&ctx, rel, &gbk_bytes).expect("write gbk bytes");
        let disk_bytes = std::fs::read(dir.path().join(rel)).expect("read disk bytes");
        assert_eq!(disk_bytes, gbk_bytes);

        let decoded = githunk_core::decode_bytes(&disk_bytes, githunk_core::TextEncoding::Gb18030)
            .expect("decode gbk");
        assert_eq!(decoded.text, text);
    }
}

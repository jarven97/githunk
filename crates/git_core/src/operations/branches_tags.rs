use crate::cli_runner::{CliError, GitCli};
use crate::context::RepoContext;

use super::*;

/// Validates a local branch name in-process using `gix`'s ref-format validator
/// instead of spawning a `git check-ref-format --branch` subprocess.
pub(super) fn validate_branch_name(branch: &str) -> Result<(), CliError> {
    if branch.is_empty() || branch.starts_with('-') || branch == "HEAD" {
        return Err(invalid_remote_input("invalid branch name"));
    }
    gix::refs::FullName::try_from(format!("refs/heads/{branch}"))
        .map(|_| ())
        .map_err(|_| invalid_remote_input("invalid branch name"))
}

pub(super) fn validate_full_ref_name(full_ref: &str) -> Result<(), CliError> {
    gix::refs::FullName::try_from(full_ref)
        .map(|_| ())
        .map_err(|_| invalid_remote_input("invalid reference name"))
}

pub(super) fn is_signal_termination(error: &CliError) -> bool {
    matches!(error, CliError::Failed { status, .. } if status.code().is_none())
}

pub(super) fn can_retry_without_parallel_checkout(context: &RepoContext) -> bool {
    !context.git_dir.join("index.lock").exists() && !context.git_dir.join("MERGE_HEAD").exists()
}

pub(super) fn run_git_switch(
    cli: &GitCli,
    context: &RepoContext,
    target_spec: Option<&str>,
    preferred_branch: Option<&str>,
    switch_args: &[&str],
) -> Result<(), CliError> {
    let recurse_submodules = switch_changes_submodules(context, target_spec);
    let mut parallel_args = Vec::with_capacity(switch_args.len() + 7);
    parallel_args.extend_from_slice(&[
        "-c",
        "checkout.workers=0",
        "-c",
        "checkout.thresholdForParallelism=50",
        "switch",
        "--quiet",
    ]);
    if recurse_submodules {
        parallel_args.push("--recurse-submodules");
    }
    parallel_args.extend_from_slice(switch_args);
    if let Err(err) = cli.run(&context.work_dir, &parallel_args) {
        if is_signal_termination(&err) && can_retry_without_parallel_checkout(context) {
            githunk_logger::app_log::warn(
                "git",
                "switch-parallel-fallback",
                format!(
                    "git switch terminated by signal with parallel checkout; retrying sequentially: {err}"
                ),
            );
            let mut sequential_args = Vec::with_capacity(switch_args.len() + 3);
            sequential_args.extend_from_slice(&["switch", "--quiet"]);
            if recurse_submodules {
                sequential_args.push("--recurse-submodules");
            }
            sequential_args.extend_from_slice(switch_args);
            cli.run(&context.work_dir, &sequential_args)?;
        } else {
            return Err(err);
        }
    }
    if preferred_branch.is_some() {
        attach_submodules_to_branches(cli, context, preferred_branch);
    }
    Ok(())
}

pub fn checkout_commit(cli: &GitCli, context: &RepoContext, oid: &str) -> Result<(), CliError> {
    run_git_switch(cli, context, Some(oid), None, &["--detach", "--", oid])
}

pub fn create_branch(
    cli: &GitCli,
    context: &RepoContext,
    name: &str,
    oid: &str,
) -> Result<(), CliError> {
    validate_branch_name(name)?;
    cli.run(&context.work_dir, &["branch", "--", name, oid])
}

/// Deletes a local branch.
///
/// `-D` rather than `-d`: the user picks the branch from the commit it points
/// at, and GitHunk has already excluded the checked out branch, so a branch
/// that is merely unmerged is still what was asked for.
pub fn delete_branch(cli: &GitCli, context: &RepoContext, name: &str) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["branch", "-D", "--", name])
}

pub fn create_tag(
    cli: &GitCli,
    context: &RepoContext,
    name: &str,
    oid: &str,
    message: Option<&str>,
) -> Result<(), CliError> {
    let reference = format!("refs/tags/{name}");
    validate_full_ref_name(&reference)?;
    if let Some(message) = message {
        cli.run(
            &context.work_dir,
            &["tag", "-a", "-m", message, "--", name, oid],
        )
    } else {
        cli.run(&context.work_dir, &["tag", "--", name, oid])
    }
}

pub fn checkout_tag(cli: &GitCli, context: &RepoContext, tag: &str) -> Result<(), CliError> {
    run_git_switch(cli, context, Some(tag), None, &["--detach", "--", tag])
}

pub fn delete_tag(cli: &GitCli, context: &RepoContext, tag: &str) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["tag", "-d", "--", tag])
}

/// Deletes a tag on the specified remote (`git push --delete -- <remote> refs/tags/<tag>`).
pub fn delete_remote_tag(
    cli: &GitCli,
    context: &RepoContext,
    remote: &str,
    tag: &str,
) -> Result<(), CliError> {
    validate_remote_name(remote)?;
    let reference = format!("refs/tags/{tag}");
    validate_full_ref_name(&reference)?;
    cli.run(
        &context.work_dir,
        &["push", "--delete", "--", remote, reference.as_str()],
    )
}

/// Pushes a tag to the specified remote (`git push --progress -- <remote> refs/tags/<tag>`).
pub fn push_tag(
    cli: &GitCli,
    context: &RepoContext,
    remote: &str,
    tag: &str,
) -> Result<(), CliError> {
    validate_remote_name(remote)?;
    let reference = format!("refs/tags/{tag}");
    validate_full_ref_name(&reference)?;
    cli.run(
        &context.work_dir,
        &["push", "--progress", "--", remote, reference.as_str()],
    )
}

/// Force-pushes a tag to the specified remote (`git push --force --progress -- <remote> refs/tags/<tag>`).
pub fn push_tag_force(
    cli: &GitCli,
    context: &RepoContext,
    remote: &str,
    tag: &str,
) -> Result<(), CliError> {
    validate_remote_name(remote)?;
    let reference = format!("refs/tags/{tag}");
    validate_full_ref_name(&reference)?;
    cli.run(
        &context.work_dir,
        &[
            "push",
            "--force",
            "--progress",
            "--",
            remote,
            reference.as_str(),
        ],
    )
}

/// Converts a lightweight tag to an annotated tag or updates an existing
/// annotated tag's message in place, preserving the commit it points to.
pub fn annotate_tag(
    cli: &GitCli,
    context: &RepoContext,
    tag: &str,
    message: &str,
) -> Result<(), CliError> {
    let reference = format!("refs/tags/{tag}");
    validate_full_ref_name(&reference)?;
    let oid = if let Ok(repo) = crate::open_repo_cached(&context.work_dir) {
        repo.try_find_reference(&reference)
            .ok()
            .flatten()
            .and_then(|mut r| r.peel_to_commit().ok())
            .map(|c| c.id.to_string())
            .ok_or_else(|| invalid_remote_input("tag does not resolve to a commit"))?
    } else {
        let peel = format!("refs/tags/{tag}^{{commit}}");
        let resolved = cli.output(&context.work_dir, &["rev-parse", "--verify", &peel], None)?;
        let oid = String::from_utf8_lossy(&resolved.stdout).trim().to_owned();
        if oid.is_empty() {
            return Err(invalid_remote_input("tag does not resolve to a commit"));
        }
        oid
    };
    cli.run(
        &context.work_dir,
        &["tag", "-f", "-a", "-m", message, "--", tag, &oid],
    )
}

/// Reads the annotation message of an annotated tag, returning `None` for
/// lightweight or missing tags.
pub fn tag_annotation(
    cli: &GitCli,
    context: &RepoContext,
    tag: &str,
) -> Result<Option<String>, CliError> {
    let reference = format!("refs/tags/{tag}");
    validate_full_ref_name(&reference)?;
    if let Ok(repo) = crate::open_repo_cached(&context.work_dir) {
        let Some(ref_obj) = repo.try_find_reference(&reference).ok().flatten() else {
            return Ok(None);
        };
        let Ok(object) = ref_obj.id().object() else {
            return Ok(None);
        };
        let Ok(tag_obj) = object.try_into_tag() else {
            return Ok(None);
        };
        let Ok(decoded) = tag_obj.decode() else {
            return Ok(None);
        };
        let contents = String::from_utf8_lossy(decoded.message.as_ref());
        let trimmed = contents.trim();
        return Ok((!trimmed.is_empty()).then(|| trimmed.to_owned()));
    }
    let output = cli.output(
        &context.work_dir,
        &[
            "for-each-ref",
            "--format=%(objecttype)%00%(contents)",
            reference.as_str(),
        ],
        None,
    )?;
    let text = String::from_utf8_lossy(&output.stdout);
    let Some((obj_type, contents)) = text.split_once('\0') else {
        return Ok(None);
    };
    if obj_type.trim() != "tag" {
        return Ok(None);
    }
    let trimmed = contents.trim();
    if trimmed.is_empty() {
        Ok(None)
    } else {
        Ok(Some(trimmed.to_owned()))
    }
}

/// Resolves `HEAD` to its 40-char hex commit OID via `gix` without spawning a subprocess.
pub fn resolve_head_hex(context: &RepoContext) -> Option<String> {
    let repo = crate::open_repo_cached(&context.work_dir).ok()?;
    let id = repo.head_id().ok()?;
    Some(id.to_string())
}

/// Resolves a full reference name (e.g. `refs/heads/main`) to its peeled hex OID via `gix`.
pub fn resolve_ref_hex(context: &RepoContext, reference: &str) -> Option<String> {
    let repo = crate::open_repo_cached(&context.work_dir).ok()?;
    let mut found = repo.try_find_reference(reference).ok()??;
    let id = found.peel_to_id().ok()?;
    Some(id.to_string())
}

/// Rebases the current branch onto `target` (branch, tag, or commit OID).
pub fn rebase_onto(cli: &GitCli, context: &RepoContext, target: &str) -> Result<(), CliError> {
    let target = target.trim();
    if target.is_empty() || target.starts_with('-') || target.chars().any(char::is_whitespace) {
        return Err(invalid_remote_input("invalid rebase target reference"));
    }
    run_merge_ort_command(cli, context, &["rebase", "--", target])
}

pub fn cherry_pick_commit(cli: &GitCli, context: &RepoContext, oid: &str) -> Result<(), CliError> {
    run_merge_ort_command(cli, context, &["cherry-pick", "--", oid])
}

pub fn reset_commit(
    cli: &GitCli,
    context: &RepoContext,
    oid: &str,
    mode: ResetMode,
) -> Result<(), CliError> {
    let oid = oid.trim();
    if oid.is_empty()
        || oid.starts_with('-')
        || oid.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(invalid_remote_input("invalid commit reference"));
    }
    let mode = match mode {
        ResetMode::Soft => "--soft",
        ResetMode::Mixed => "--mixed",
        ResetMode::Hard => "--hard",
    };
    cli.run(&context.work_dir, &["reset", mode, oid])
}

pub fn revert_commit(cli: &GitCli, context: &RepoContext, oid: &str) -> Result<(), CliError> {
    run_merge_ort_command(cli, context, &["revert", "--no-edit", "--", oid])
}

/// Checks out an existing branch by name, updating initialized submodules when
/// the repository contains submodules.
pub fn checkout_branch(cli: &GitCli, context: &RepoContext, branch: &str) -> Result<(), CliError> {
    run_git_switch(cli, context, Some(branch), Some(branch), &["--", branch])
}

/// Checks out a local branch corresponding to `remote_branch`, creating and
/// tracking it first when `create_tracking` is set, and updating submodules
/// when present.
pub fn checkout_remote_branch(
    cli: &GitCli,
    context: &RepoContext,
    remote_branch: &str,
    local_branch: &str,
    create_tracking: bool,
) -> Result<(), CliError> {
    if !create_tracking {
        return checkout_branch(cli, context, local_branch);
    }
    if remote_branch.trim().is_empty()
        || remote_branch.starts_with('-')
        || remote_branch.chars().any(char::is_whitespace)
    {
        return Err(invalid_remote_input("invalid remote branch reference"));
    }
    validate_branch_name(local_branch)?;
    let remote_ref = format!("refs/remotes/{remote_branch}");
    run_git_switch(
        cli,
        context,
        Some(&remote_ref),
        Some(local_branch),
        &["-c", local_branch, "--track", "--", &remote_ref],
    )
}

/// Resets `local_branch` to `refs/remotes/{remote_branch}`, sets its upstream
/// tracking branch, checks it out, and updates initialized submodules when
/// present.
pub fn reset_branch_to_remote(
    cli: &GitCli,
    context: &RepoContext,
    remote_branch: &str,
    local_branch: &str,
) -> Result<(), CliError> {
    if remote_branch.trim().is_empty()
        || remote_branch.starts_with('-')
        || remote_branch.chars().any(char::is_whitespace)
    {
        return Err(invalid_remote_input("invalid remote branch reference"));
    }
    validate_branch_name(local_branch)?;
    let remote_ref = format!("refs/remotes/{remote_branch}");
    run_git_switch(
        cli,
        context,
        Some(&remote_ref),
        Some(local_branch),
        &["-C", local_branch, "--track", "--", &remote_ref],
    )
}

pub use githunk_core::ops::PullMode;

pub fn set_upstream(
    cli: &GitCli,
    context: &RepoContext,
    tracking: &str,
    branch: &str,
) -> Result<(), CliError> {
    if tracking.trim().is_empty() || tracking.starts_with('-') || branch.starts_with('-') {
        return Err(invalid_remote_input("invalid branch or upstream reference"));
    }
    cli.run(
        &context.work_dir,
        &[
            "branch",
            format!("--set-upstream-to={tracking}").as_str(),
            "--",
            branch,
        ],
    )
}

pub fn rename_branch(
    cli: &GitCli,
    context: &RepoContext,
    from: &str,
    to: &str,
) -> Result<(), CliError> {
    if from.starts_with('-') {
        return Err(invalid_remote_input("invalid source branch name"));
    }
    validate_branch_name(to)?;
    cli.run(&context.work_dir, &["branch", "-m", "--", from, to])
}

/// Deletes the branch on the remote. Separators are refused by
/// `validate_branch_name`, so a branch name cannot smuggle in another argument.
pub fn delete_remote_branch(
    cli: &GitCli,
    context: &RepoContext,
    remote: &str,
    branch: &str,
) -> Result<(), CliError> {
    validate_remote_name(remote)?;
    validate_branch_name(branch)?;
    cli.run(
        &context.work_dir,
        &["push", "--delete", "--", remote, branch],
    )
}

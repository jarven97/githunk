use crate::cli_runner::{CliError, GitCli};
use crate::context::RepoContext;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::Path;

use super::*;

pub(super) fn repo_has_submodules(context: &RepoContext) -> bool {
    context.work_dir.join(".gitmodules").exists()
        || context.git_dir.join("modules").exists()
        || context.common_dir.join("modules").exists()
}

pub(super) fn merge_ort_args<'a>(has_submodules: bool, args: &'a [&'a str]) -> Vec<&'a str> {
    let mut full_args = Vec::with_capacity(args.len() + if has_submodules { 2 } else { 0 });
    if has_submodules {
        // Apple Git 2.54.0's merge-ort recursive criss-cross path can dereference
        // a NULL tree pointer from commit-graph when submodules are present,
        // aborting with SIGSEGV after locking `.git/index.lock`.
        full_args.extend_from_slice(&["-c", "core.commitGraph=false"]);
    }
    full_args.extend_from_slice(args);
    full_args
}

pub(super) fn run_merge_ort_command(
    cli: &GitCli,
    context: &RepoContext,
    args: &[&str],
) -> Result<(), CliError> {
    let full_args = merge_ort_args(repo_has_submodules(context), args);
    cli.run(&context.work_dir, &full_args)
}

pub(super) fn parse_gitmodules_entries(content: &str) -> Vec<(String, Option<String>)> {
    let mut entries = Vec::new();
    let mut in_submodule = false;
    let mut current_path: Option<String> = None;
    let mut current_branch: Option<String> = None;
    let flush = |entries: &mut Vec<(String, Option<String>)>,
                 path: &mut Option<String>,
                 branch: &mut Option<String>| {
        if let Some(p) = path.take() {
            entries.push((p, branch.take()));
        } else {
            *branch = None;
        }
    };
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            flush(&mut entries, &mut current_path, &mut current_branch);
            in_submodule = line
                .get(1..line.len() - 1)
                .is_some_and(|section| section.trim().starts_with("submodule "));
            continue;
        }
        if in_submodule && let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            let val = value.trim().trim_matches('"').trim();
            if key.eq_ignore_ascii_case("path") && !val.is_empty() {
                current_path = Some(val.to_owned());
            } else if key.eq_ignore_ascii_case("branch") && !val.is_empty() {
                current_branch = Some(val.to_owned());
            }
        }
    }
    flush(&mut entries, &mut current_path, &mut current_branch);
    entries
}

pub(super) fn parse_gitmodules_paths(content: &str) -> Vec<String> {
    parse_gitmodules_entries(content)
        .into_iter()
        .map(|(path, _)| path)
        .collect()
}

pub(super) fn head_oid_hex(context: &RepoContext) -> Option<String> {
    let repo = crate::open_repo_cached(&context.work_dir).ok()?;
    let id = repo.head_id().ok()?;
    Some(id.detach().to_string())
}

pub(super) fn trees_differ_on_submodules(
    context: &RepoContext,
    spec_a: &str,
    spec_b: &str,
) -> bool {
    let Ok(gitmodules) = std::fs::read_to_string(context.work_dir.join(".gitmodules")) else {
        return true;
    };
    let sub_paths = parse_gitmodules_paths(&gitmodules);
    if sub_paths.is_empty() {
        return true;
    }
    let Ok(repo) = crate::open_repo_cached(&context.work_dir) else {
        return true;
    };
    let tree_for = |spec: &str| -> Option<gix::Tree<'_>> {
        repo.rev_parse_single(spec)
            .ok()?
            .object()
            .ok()?
            .peel_to_tree()
            .ok()
    };
    let (Some(tree_a), Some(tree_b)) = (tree_for(spec_a), tree_for(spec_b)) else {
        return true;
    };
    let entry_id = |tree: &gix::Tree<'_>, path: &str| -> Option<gix::ObjectId> {
        tree.lookup_entry_by_path(path)
            .ok()
            .flatten()
            .map(|entry| entry.object_id())
    };
    if entry_id(&tree_a, ".gitmodules") != entry_id(&tree_b, ".gitmodules") {
        return true;
    }
    sub_paths
        .iter()
        .any(|path| entry_id(&tree_a, path) != entry_id(&tree_b, path))
}

/// Checks in-process via `gix` whether switching from `HEAD` to `target_spec`
/// changes `.gitmodules` or any submodule gitlink OID. Skipping
/// `--recurse-submodules` when all submodule pointers are identical saves
/// seconds on repositories with large submodules.
pub(super) fn switch_changes_submodules(context: &RepoContext, target_spec: Option<&str>) -> bool {
    if !repo_has_submodules(context) {
        return false;
    }
    let Some(target_spec) = target_spec else {
        return true;
    };
    trees_differ_on_submodules(context, "HEAD", target_spec)
}

pub(super) fn update_submodules_after_head_change(
    cli: &GitCli,
    context: &RepoContext,
    old_head: Option<&str>,
    prev_branches: &HashMap<String, String>,
) {
    if !repo_has_submodules(context) {
        return;
    }
    let Some(old_head) = old_head else {
        return;
    };
    if head_oid_hex(context).as_deref() == Some(old_head) {
        return;
    }
    if trees_differ_on_submodules(context, old_head, "HEAD") {
        let _ = cli.run(&context.work_dir, &["submodule", "update", "--recursive"]);
        let current_branch = current_local_branch(&context.work_dir);
        attach_submodules_to_branches_with_previous(
            cli,
            context,
            current_branch.as_deref(),
            prev_branches,
        );
    }
}

pub(super) fn update_submodules_after_pull(
    cli: &GitCli,
    context: &RepoContext,
    old_head: Option<&str>,
) {
    update_submodules_after_head_change(cli, context, old_head, &HashMap::new());
}

/// Syncs clean, non-conflicted submodules whose index gitlink was auto-merged
/// by an in-progress merge (`MERGE_HEAD` present).
///
/// When `git merge` pauses due to conflicts in other files, Git updates the
/// index (stage 0) for non-conflicted submodules without checking out the new
/// commit in the submodule worktree, leaving `git status` as `MM` (staged new
/// pointer + unstaged old worktree). Checking out the merged index OID while
/// keeping it detached turns those submodules into pure staged (`M `) changes
/// (matching GitKraken's automatic submodule sync) while preserving
/// `abort_merge`'s ability to roll them back to `HEAD`.
pub(super) fn sync_auto_merged_submodules_during_merge(cli: &GitCli, context: &RepoContext) {
    if !context.git_dir.join("MERGE_HEAD").exists() {
        return;
    }
    let gitmodules_entries = read_gitmodules_entries(context);
    if gitmodules_entries.is_empty() {
        return;
    }
    let Ok(repo) = gix::open(&context.work_dir) else {
        return;
    };
    let Ok(index) = repo.index_or_empty() else {
        return;
    };
    let paths: Vec<String> = gitmodules_entries.iter().map(|(p, _)| p.clone()).collect();
    let head_gitlinks = submodule_gitlink_oids(context, "HEAD", &paths);

    for (sub_path, _) in &gitmodules_entries {
        let sub_dir = context.work_dir.join(sub_path);
        if !sub_dir.join(".git").exists() {
            continue;
        }
        let normalized = sub_path.replace('\\', "/");
        let mut stage0_oid: Option<gix::ObjectId> = None;
        let mut is_conflicted = false;
        for entry in index.entries() {
            if entry.path(&index) == normalized.as_bytes() {
                if entry.stage() != gix::index::entry::Stage::Unconflicted {
                    is_conflicted = true;
                    break;
                }
                if entry.mode == gix::index::entry::Mode::COMMIT {
                    stage0_oid = Some(entry.id);
                }
            }
        }
        if is_conflicted {
            continue;
        }
        let Some(index_oid) = stage0_oid else {
            continue;
        };
        let Some(&head_oid) = head_gitlinks.get(sub_path) else {
            continue;
        };
        if index_oid == head_oid {
            continue;
        }
        let (_, cur_oid) = submodule_head_state(&sub_dir);
        if cur_oid != Some(head_oid) || !is_submodule_worktree_clean(cli, &sub_dir) {
            continue;
        }
        let oid_hex = index_oid.to_string();
        let checked_out = cli
            .output_unchecked(
                &sub_dir,
                &["checkout", "--quiet", "--detach", "--", &oid_hex],
                None,
            )
            .is_ok_and(|out| out.status.success());
        if !checked_out {
            let _ = cli.output_unchecked(
                &context.work_dir,
                &["submodule", "update", "--", sub_path],
                None,
            );
        }
    }
}

pub(crate) fn current_local_branch(dir: &Path) -> Option<String> {
    let repo = gix::open(dir).ok()?;
    let name = repo.head_name().ok().flatten()?;
    name.as_bstr()
        .strip_prefix(b"refs/heads/")
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .map(str::to_owned)
}

pub(super) fn submodule_head_state(sub_dir: &Path) -> (Option<String>, Option<gix::ObjectId>) {
    let Ok(sub_repo) = gix::open(sub_dir) else {
        return (None, None);
    };
    let Ok(head) = sub_repo.head() else {
        return (None, None);
    };
    let branch = head
        .referent_name()
        .and_then(|name| name.as_bstr().strip_prefix(b"refs/heads/"))
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .map(str::to_owned);
    let oid = head.id().map(|id| id.detach());
    (branch, oid)
}

pub(super) fn read_gitmodules_entries(context: &RepoContext) -> Vec<(String, Option<String>)> {
    if !repo_has_submodules(context) {
        return Vec::new();
    }
    let Ok(gitmodules) = std::fs::read_to_string(context.work_dir.join(".gitmodules")) else {
        return Vec::new();
    };
    parse_gitmodules_entries(&gitmodules)
}

pub(crate) fn snapshot_submodule_branches(context: &RepoContext) -> HashMap<String, String> {
    let mut branches = HashMap::new();
    for (sub_path, _) in read_gitmodules_entries(context) {
        let sub_dir = context.work_dir.join(&sub_path);
        if !sub_dir.join(".git").exists() {
            continue;
        }
        if let (Some(branch), _) = submodule_head_state(&sub_dir) {
            branches.insert(sub_path, branch);
        }
    }
    branches
}

fn configured_submodule_branch(context: &RepoContext, normalized_path: &str) -> Option<String> {
    read_gitmodules_entries(context)
        .into_iter()
        .find(|(path, _)| path == normalized_path)
        .and_then(|(_, branch)| branch)
}

pub(super) fn submodule_gitlink_oids(
    context: &RepoContext,
    spec: &str,
    paths: &[String],
) -> HashMap<String, gix::ObjectId> {
    let mut oids = HashMap::new();
    let Ok(repo) = gix::open(&context.work_dir) else {
        return oids;
    };
    let Some(tree) = repo
        .rev_parse_single(spec)
        .ok()
        .and_then(|id| id.object().ok())
        .and_then(|obj| obj.peel_to_tree().ok())
    else {
        return oids;
    };
    for path in paths {
        if let Some(entry) = tree.lookup_entry_by_path(path).ok().flatten() {
            oids.insert(path.clone(), entry.object_id());
        }
    }
    oids
}

fn select_preferred_branch(
    candidates: &[String],
    previous_branch: Option<&str>,
    preferred_branch: Option<&str>,
    configured_branch: Option<&str>,
) -> Option<String> {
    if candidates.is_empty() {
        return None;
    }
    previous_branch
        .filter(|prev| candidates.iter().any(|b| b == prev))
        .map(str::to_owned)
        .or_else(|| {
            preferred_branch
                .filter(|pb| candidates.iter().any(|b| b == pb))
                .map(str::to_owned)
        })
        .or_else(|| {
            configured_branch
                .filter(|cb| candidates.iter().any(|b| b == cb))
                .map(str::to_owned)
        })
        .or_else(|| {
            ["main", "master"]
                .into_iter()
                .find(|default| candidates.iter().any(|b| b == default))
                .map(str::to_owned)
        })
        .or_else(|| {
            let mut sorted = candidates.to_vec();
            sorted.sort();
            sorted.into_iter().next()
        })
}

pub(super) fn find_matching_submodule_branch(
    sub_dir: &Path,
    target_oid: gix::ObjectId,
    previous_branch: Option<&str>,
    preferred_branch: Option<&str>,
    configured_branch: Option<&str>,
) -> Option<String> {
    let sub_repo = gix::open(sub_dir).ok()?;
    let refs = sub_repo.references().ok()?;
    let all_refs = refs.all().ok()?;
    let mut matching = Vec::new();
    for mut reference in all_refs.flatten() {
        let Some(branch_name) = reference
            .name()
            .as_bstr()
            .strip_prefix(b"refs/heads/")
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .map(str::to_owned)
        else {
            continue;
        };
        if let Ok(commit) = reference.peel_to_commit()
            && commit.id == target_oid
        {
            matching.push(branch_name);
        }
    }
    select_preferred_branch(
        &matching,
        previous_branch,
        preferred_branch,
        configured_branch,
    )
}

fn find_matching_submodule_remote_branch(
    sub_dir: &Path,
    target_oid: gix::ObjectId,
    previous_branch: Option<&str>,
    preferred_branch: Option<&str>,
    configured_branch: Option<&str>,
) -> Option<(String, String)> {
    let sub_repo = gix::open(sub_dir).ok()?;
    let refs = sub_repo.references().ok()?;
    let all_refs = refs.all().ok()?;
    let mut matches: Vec<(String, String)> = Vec::new();
    for mut reference in all_refs.flatten() {
        let Some((remote, branch)) = reference
            .name()
            .as_bstr()
            .strip_prefix(b"refs/remotes/")
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .and_then(|rest| rest.split_once('/'))
            .filter(|(_, branch)| *branch != "HEAD" && !branch.is_empty())
            .map(|(remote, branch)| (remote.to_owned(), branch.to_owned()))
        else {
            continue;
        };
        if let Ok(commit) = reference.peel_to_commit()
            && commit.id == target_oid
        {
            matches.push((remote, branch));
        }
    }
    if matches.is_empty() {
        return None;
    }
    let mut branch_names: Vec<String> = matches.iter().map(|(_, b)| b.clone()).collect();
    branch_names.sort();
    branch_names.dedup();
    let chosen_branch = select_preferred_branch(
        &branch_names,
        previous_branch,
        preferred_branch,
        configured_branch,
    )?;
    let chosen_remote = matches
        .iter()
        .find(|(r, b)| b == &chosen_branch && r == "origin")
        .or_else(|| matches.iter().find(|(_, b)| b == &chosen_branch))
        .map(|(r, _)| r.clone())?;
    Some((format!("{chosen_remote}/{chosen_branch}"), chosen_branch))
}

fn local_branch_exists(sub_dir: &Path, branch: &str) -> bool {
    gix::open(sub_dir)
        .is_ok_and(|repo| repo.find_reference(&format!("refs/heads/{branch}")).is_ok())
}

fn is_git_ancestor(cli: &GitCli, dir: &Path, ancestor: &str, descendant: &str) -> bool {
    cli.output_unchecked(
        dir,
        &["merge-base", "--is-ancestor", ancestor, descendant],
        None,
    )
    .is_ok_and(|out| out.status.success())
}

#[allow(clippy::too_many_arguments)]
fn attach_submodule_to_target_branch(
    cli: &GitCli,
    sub_dir: &Path,
    target_oid: gix::ObjectId,
    oid_hex: &str,
    previous_branch: Option<&str>,
    preferred_branch: Option<&str>,
    configured_branch: Option<&str>,
    force_checkout: bool,
) -> bool {
    if let Some(target_branch) = find_matching_submodule_branch(
        sub_dir,
        target_oid,
        previous_branch,
        preferred_branch,
        configured_branch,
    ) {
        let args: &[&str] = if force_checkout {
            &["switch", "--force", "--quiet", "--", &target_branch]
        } else {
            &["switch", "--quiet", "--", &target_branch]
        };
        if cli
            .output_unchecked(sub_dir, args, None)
            .is_ok_and(|out| out.status.success())
        {
            return true;
        }
    }

    if let Some((remote_ref, local_branch)) = find_matching_submodule_remote_branch(
        sub_dir,
        target_oid,
        previous_branch,
        preferred_branch,
        configured_branch,
    ) && validate_branch_name(&local_branch).is_ok()
    {
        if !local_branch_exists(sub_dir, &local_branch) {
            let args: &[&str] = if force_checkout {
                &[
                    "switch",
                    "--force",
                    "--quiet",
                    "-c",
                    &local_branch,
                    "--track",
                    "--",
                    &remote_ref,
                ]
            } else {
                &[
                    "switch",
                    "--quiet",
                    "-c",
                    &local_branch,
                    "--track",
                    "--",
                    &remote_ref,
                ]
            };
            if cli
                .output_unchecked(sub_dir, args, None)
                .is_ok_and(|out| out.status.success())
            {
                return true;
            }
        } else if is_git_ancestor(cli, sub_dir, &format!("refs/heads/{local_branch}"), oid_hex) {
            let args: &[&str] = if force_checkout {
                &[
                    "checkout",
                    "--force",
                    "--quiet",
                    "-B",
                    &local_branch,
                    oid_hex,
                    "--",
                ]
            } else {
                &["checkout", "--quiet", "-B", &local_branch, oid_hex, "--"]
            };
            if cli
                .output_unchecked(sub_dir, args, None)
                .is_ok_and(|out| out.status.success())
            {
                return true;
            }
        }
    }

    if let Some(prev) = previous_branch
        && validate_branch_name(prev).is_ok()
        && local_branch_exists(sub_dir, prev)
        && is_git_ancestor(cli, sub_dir, &format!("refs/heads/{prev}"), oid_hex)
    {
        let args: &[&str] = if force_checkout {
            &["checkout", "--force", "--quiet", "-B", prev, oid_hex, "--"]
        } else {
            &["checkout", "--quiet", "-B", prev, oid_hex, "--"]
        };
        if cli
            .output_unchecked(sub_dir, args, None)
            .is_ok_and(|out| out.status.success())
        {
            return true;
        }
    }

    false
}

pub(super) fn attach_submodule_to_branch(
    cli: &GitCli,
    sub_dir: &Path,
    previous_branch: Option<&str>,
    preferred_branch: Option<&str>,
    configured_branch: Option<&str>,
) {
    let (cur_branch, cur_oid) = submodule_head_state(sub_dir);
    if cur_branch.is_some() {
        return;
    }
    let Some(head_oid) = cur_oid else {
        return;
    };
    let oid_hex = head_oid.to_string();
    if !attach_submodule_to_target_branch(
        cli,
        sub_dir,
        head_oid,
        &oid_hex,
        previous_branch,
        preferred_branch,
        configured_branch,
        false,
    ) {
        githunk_logger::app_log::info(
            "git",
            "submodule-attach-skipped",
            format!(
                "{} stays detached at {} (preferred={:?}, configured={:?})",
                sub_dir.display(),
                &oid_hex[..oid_hex.len().min(10)],
                preferred_branch,
                configured_branch,
            ),
        );
    }
}

pub(crate) fn attach_submodules_to_branches_with_previous(
    cli: &GitCli,
    context: &RepoContext,
    preferred_branch: Option<&str>,
    previous_branches: &HashMap<String, String>,
) {
    for (sub_path, configured_branch) in read_gitmodules_entries(context) {
        let sub_dir = context.work_dir.join(&sub_path);
        if !sub_dir.join(".git").exists() {
            continue;
        }
        attach_submodule_to_branch(
            cli,
            &sub_dir,
            previous_branches.get(&sub_path).map(String::as_str),
            preferred_branch,
            configured_branch.as_deref(),
        );
    }
}

pub(super) fn attach_submodules_to_branches(
    cli: &GitCli,
    context: &RepoContext,
    preferred_branch: Option<&str>,
) {
    attach_submodules_to_branches_with_previous(cli, context, preferred_branch, &HashMap::new());
}

pub(super) fn is_submodule_worktree_clean(cli: &GitCli, sub_dir: &Path) -> bool {
    cli.output_unchecked(sub_dir, &["status", "--porcelain"], None)
        .is_ok_and(|out| {
            out.status.success() && String::from_utf8_lossy(&out.stdout).trim().is_empty()
        })
}

pub(super) fn validate_relative_submodule_path(path: &Path) -> Result<(), CliError> {
    if path.as_os_str().is_empty()
        || path.is_absolute()
        || path.components().any(|c| {
            matches!(
                c,
                std::path::Component::Prefix(_)
                    | std::path::Component::RootDir
                    | std::path::Component::ParentDir
            )
        })
    {
        return Err(invalid_remote_input(&format!(
            "invalid submodule path: {}",
            path.display()
        )));
    }
    Ok(())
}

pub fn init_submodule(cli: &GitCli, context: &RepoContext, path: &Path) -> Result<(), CliError> {
    validate_relative_submodule_path(path)?;
    cli.run(
        &context.work_dir,
        &[
            OsStr::new("submodule"),
            OsStr::new("update"),
            OsStr::new("--init"),
            OsStr::new("--"),
            path.as_os_str(),
        ],
    )
}

pub fn update_submodule(cli: &GitCli, context: &RepoContext, path: &Path) -> Result<(), CliError> {
    validate_relative_submodule_path(path)?;
    let normalized = path.to_string_lossy().replace('\\', "/");
    let sub_dir = context.work_dir.join(path);
    let prev_branch = if sub_dir.join(".git").exists() {
        current_local_branch(&sub_dir)
    } else {
        None
    };
    cli.run(
        &context.work_dir,
        &[
            OsStr::new("submodule"),
            OsStr::new("update"),
            OsStr::new("--"),
            path.as_os_str(),
        ],
    )?;
    if sub_dir.join(".git").exists() {
        let superproject_branch = current_local_branch(&context.work_dir);
        let configured_branch = configured_submodule_branch(context, &normalized);
        attach_submodule_to_branch(
            cli,
            &sub_dir,
            prev_branch.as_deref(),
            superproject_branch.as_deref(),
            configured_branch.as_deref(),
        );
    }
    Ok(())
}

pub fn remove_submodule(cli: &GitCli, context: &RepoContext, path: &Path) -> Result<(), CliError> {
    validate_relative_submodule_path(path)?;
    let _ = cli.run(
        &context.work_dir,
        &[
            OsStr::new("submodule"),
            OsStr::new("deinit"),
            OsStr::new("-f"),
            OsStr::new("--"),
            path.as_os_str(),
        ],
    );
    cli.run(
        &context.work_dir,
        &[
            OsStr::new("rm"),
            OsStr::new("-f"),
            OsStr::new("--"),
            path.as_os_str(),
        ],
    )?;
    let module_dir = context.common_dir.join("modules").join(path);
    if module_dir.exists() {
        let _ = std::fs::remove_dir_all(module_dir);
    }
    Ok(())
}

pub fn commit_submodule(
    cli: &GitCli,
    context: &RepoContext,
    path: &Path,
    message: &str,
) -> Result<(), CliError> {
    validate_relative_submodule_path(path)?;
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return Err(invalid_remote_input("commit message cannot be empty"));
    }
    cli.run(
        &context.work_dir,
        &[OsStr::new("add"), OsStr::new("--"), path.as_os_str()],
    )?;
    cli.run(
        &context.work_dir,
        &[
            OsStr::new("commit"),
            OsStr::new("-m"),
            OsStr::new(trimmed),
            OsStr::new("--"),
            path.as_os_str(),
        ],
    )
}

pub fn discard_submodule_changes(
    cli: &GitCli,
    context: &RepoContext,
    path: &Path,
) -> Result<(), CliError> {
    validate_relative_submodule_path(path)?;
    let _ = cli.run(
        &context.work_dir,
        &[OsStr::new("reset"), OsStr::new("--"), path.as_os_str()],
    );
    let normalized = path.to_string_lossy().replace('\\', "/");
    let sub_dir = context.work_dir.join(path);
    if sub_dir.join(".git").exists() {
        let prev_branch = current_local_branch(&sub_dir);
        cli.run(&sub_dir, &["reset", "--hard", "HEAD"])?;
        cli.run(&sub_dir, &["clean", "-fd"])?;
        cli.run(
            &context.work_dir,
            &[
                OsStr::new("submodule"),
                OsStr::new("update"),
                OsStr::new("--force"),
                OsStr::new("--"),
                path.as_os_str(),
            ],
        )?;
        let superproject_branch = current_local_branch(&context.work_dir);
        let configured_branch = configured_submodule_branch(context, &normalized);
        attach_submodule_to_branch(
            cli,
            &sub_dir,
            prev_branch.as_deref(),
            superproject_branch.as_deref(),
            configured_branch.as_deref(),
        );
    }
    Ok(())
}

pub fn add_submodule(
    cli: &GitCli,
    context: &RepoContext,
    url: &str,
    path: Option<&str>,
) -> Result<(), CliError> {
    validate_remote_url(url)?;
    let url = url.trim();
    let mut args = vec![
        OsStr::new("submodule"),
        OsStr::new("add"),
        OsStr::new("--"),
        OsStr::new(url),
    ];
    if let Some(path) = path.map(str::trim).filter(|path| !path.is_empty()) {
        validate_relative_submodule_path(Path::new(path))?;
        args.push(OsStr::new(path));
    }
    cli.run(&context.work_dir, &args)
}

pub use githunk_core::SubmoduleConflictResolution;

pub fn resolve_submodule_conflict(
    cli: &GitCli,
    context: &RepoContext,
    path: &Path,
    resolution: SubmoduleConflictResolution,
) -> Result<(), CliError> {
    validate_relative_submodule_path(path)?;
    let sub_dir =
        crate::resolve_worktree_path(&context.work_dir, path).map_err(|err| CliError::Output {
            program: format!("resolve submodule {}", path.display()),
            source: err,
        })?;
    let target_stage = match resolution {
        SubmoduleConflictResolution::Current => gix::index::entry::Stage::Ours,
        SubmoduleConflictResolution::Incoming => gix::index::entry::Stage::Theirs,
        SubmoduleConflictResolution::WorkingTree => {
            if !sub_dir.join(".git").exists() {
                return Err(CliError::Output {
                    program: format!("resolve submodule {}", path.display()),
                    source: std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "submodule working tree is not initialized",
                    ),
                });
            }
            return stage_file(cli, context, path);
        }
    };

    let normalized = path.to_string_lossy().replace('\\', "/");
    let repo = crate::open_repo_cached(&context.work_dir).map_err(|err| CliError::Output {
        program: format!("open repo {}", context.work_dir.display()),
        source: std::io::Error::other(err),
    })?;
    let index = repo.index_or_empty().map_err(|err| CliError::Output {
        program: format!("read index {}", context.work_dir.display()),
        source: std::io::Error::other(err),
    })?;
    let entry_oid = index
        .entries()
        .iter()
        .find(|entry| entry.path(&index) == normalized.as_bytes() && entry.stage() == target_stage)
        .map(|entry| entry.id.to_string());

    if let Some(oid) = entry_oid {
        let cacheinfo = format!("160000,{oid},{normalized}");
        cli.run(
            &context.work_dir,
            &[
                OsStr::new("update-index"),
                OsStr::new("--add"),
                OsStr::new("--cacheinfo"),
                OsStr::new(&cacheinfo),
            ],
        )?;
        if sub_dir.join(".git").exists() {
            let (cur_branch, cur_oid) = submodule_head_state(&sub_dir);
            let superproject_branch = current_local_branch(&context.work_dir);
            let configured_branch = configured_submodule_branch(context, &normalized);
            let target_oid = gix::ObjectId::from_hex(oid.as_bytes()).ok();
            if target_oid.is_some() && cur_oid == target_oid {
                if cur_branch.is_none() {
                    attach_submodule_to_branch(
                        cli,
                        &sub_dir,
                        None,
                        superproject_branch.as_deref(),
                        configured_branch.as_deref(),
                    );
                }
            } else {
                let switched_to_branch = target_oid.is_some_and(|target| {
                    attach_submodule_to_target_branch(
                        cli,
                        &sub_dir,
                        target,
                        &oid,
                        cur_branch.as_deref(),
                        superproject_branch.as_deref(),
                        configured_branch.as_deref(),
                        true,
                    )
                });
                if !switched_to_branch {
                    let checked_out = cli
                        .output_unchecked(
                            &sub_dir,
                            &["checkout", "--force", "--detach", &oid],
                            None,
                        )
                        .is_ok_and(|out| out.status.success());
                    if !checked_out {
                        let _ = cli.output_unchecked(
                            &context.work_dir,
                            &[
                                OsStr::new("submodule"),
                                OsStr::new("update"),
                                OsStr::new("--force"),
                                OsStr::new("--"),
                                path.as_os_str(),
                            ],
                            None,
                        );
                    }
                    attach_submodule_to_branch(
                        cli,
                        &sub_dir,
                        cur_branch.as_deref(),
                        superproject_branch.as_deref(),
                        configured_branch.as_deref(),
                    );
                }
            }
        }
    } else {
        cli.run(
            &context.work_dir,
            &[
                OsStr::new("--literal-pathspecs"),
                OsStr::new("update-index"),
                OsStr::new("--force-remove"),
                OsStr::new("--"),
                path.as_os_str(),
            ],
        )?;
        if sub_dir.exists() {
            let _ = std::fs::remove_dir_all(&sub_dir);
        }
    }
    Ok(())
}

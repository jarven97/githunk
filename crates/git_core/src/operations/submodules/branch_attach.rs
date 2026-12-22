use crate::cli_runner::GitCli;
use crate::context::RepoContext;
use std::collections::HashMap;
use std::path::Path;

use super::super::*;
use super::*;

pub(crate) fn current_local_branch(dir: &Path) -> Option<String> {
    let repo = gix::open(dir).ok()?;
    let name = repo.head_name().ok().flatten()?;
    name.as_bstr()
        .strip_prefix(b"refs/heads/")
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .map(str::to_owned)
}

pub(crate) fn submodule_head_state(sub_dir: &Path) -> (Option<String>, Option<gix::ObjectId>) {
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

pub(crate) fn read_gitmodules_entries(context: &RepoContext) -> Vec<(String, Option<String>)> {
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

pub(crate) fn configured_submodule_branch(
    context: &RepoContext,
    normalized_path: &str,
) -> Option<String> {
    read_gitmodules_entries(context)
        .into_iter()
        .find(|(path, _)| path == normalized_path)
        .and_then(|(_, branch)| branch)
}

pub(crate) fn submodule_gitlink_oids(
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

pub(crate) fn find_matching_submodule_branch(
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
pub(crate) fn attach_submodule_to_target_branch(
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

pub(crate) fn attach_submodule_to_branch(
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

pub(crate) fn attach_submodules_to_branches(
    cli: &GitCli,
    context: &RepoContext,
    preferred_branch: Option<&str>,
) {
    attach_submodules_to_branches_with_previous(cli, context, preferred_branch, &HashMap::new());
}

pub(crate) fn is_submodule_worktree_clean(cli: &GitCli, sub_dir: &Path) -> bool {
    cli.output_unchecked(sub_dir, &["status", "--porcelain"], None)
        .is_ok_and(|out| {
            out.status.success() && String::from_utf8_lossy(&out.stdout).trim().is_empty()
        })
}

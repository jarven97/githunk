use crate::cli_runner::{CliError, GitCli};
use crate::context::RepoContext;
use std::collections::HashMap;

use super::*;

pub(crate) fn repo_has_submodules(context: &RepoContext) -> bool {
    context.work_dir.join(".gitmodules").exists()
        || context.git_dir.join("modules").exists()
        || context.common_dir.join("modules").exists()
}

pub(crate) fn merge_ort_args<'a>(has_submodules: bool, args: &'a [&'a str]) -> Vec<&'a str> {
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

pub(crate) fn run_merge_ort_command(
    cli: &GitCli,
    context: &RepoContext,
    args: &[&str],
) -> Result<(), CliError> {
    let full_args = merge_ort_args(repo_has_submodules(context), args);
    cli.run(&context.work_dir, &full_args)
}

pub(crate) fn parse_gitmodules_entries(content: &str) -> Vec<(String, Option<String>)> {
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

pub(crate) fn parse_gitmodules_paths(content: &str) -> Vec<String> {
    parse_gitmodules_entries(content)
        .into_iter()
        .map(|(path, _)| path)
        .collect()
}

pub(crate) fn head_oid_hex(context: &RepoContext) -> Option<String> {
    let repo = crate::open_repo_cached(&context.work_dir).ok()?;
    let id = repo.head_id().ok()?;
    Some(id.detach().to_string())
}

pub(crate) fn trees_differ_on_submodules(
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
pub(crate) fn switch_changes_submodules(context: &RepoContext, target_spec: Option<&str>) -> bool {
    if !repo_has_submodules(context) {
        return false;
    }
    let Some(target_spec) = target_spec else {
        return true;
    };
    trees_differ_on_submodules(context, "HEAD", target_spec)
}

pub(crate) fn update_submodules_after_head_change(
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

pub(crate) fn update_submodules_after_pull(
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
pub(crate) fn sync_auto_merged_submodules_during_merge(cli: &GitCli, context: &RepoContext) {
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


use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::cli_runner::{CliError, GitCli};
use crate::context::{RepoContext, RepoContextExt};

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
    cli.run(&context.work_dir, &commit_args(message, no_verify, amend))
}

pub use githunk_git_types::ops::ResetMode;

fn repo_has_submodules(context: &RepoContext) -> bool {
    context.work_dir.join(".gitmodules").exists()
        || context.git_dir.join("modules").exists()
        || context.common_dir.join("modules").exists()
}

fn merge_ort_args<'a>(has_submodules: bool, args: &'a [&'a str]) -> Vec<&'a str> {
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

fn run_merge_ort_command(
    cli: &GitCli,
    context: &RepoContext,
    args: &[&str],
) -> Result<(), CliError> {
    let full_args = merge_ort_args(repo_has_submodules(context), args);
    cli.run(&context.work_dir, &full_args)
}

fn parse_gitmodules_entries(content: &str) -> Vec<(String, Option<String>)> {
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

fn parse_gitmodules_paths(content: &str) -> Vec<String> {
    parse_gitmodules_entries(content)
        .into_iter()
        .map(|(path, _)| path)
        .collect()
}

fn head_oid_hex(context: &RepoContext) -> Option<String> {
    let repo = crate::open_repo_cached(&context.work_dir).ok()?;
    let id = repo.head_id().ok()?;
    Some(id.detach().to_string())
}

fn trees_differ_on_submodules(context: &RepoContext, spec_a: &str, spec_b: &str) -> bool {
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
fn switch_changes_submodules(context: &RepoContext, target_spec: Option<&str>) -> bool {
    if !repo_has_submodules(context) {
        return false;
    }
    let Some(target_spec) = target_spec else {
        return true;
    };
    trees_differ_on_submodules(context, "HEAD", target_spec)
}

fn update_submodules_after_pull(cli: &GitCli, context: &RepoContext, old_head: Option<&str>) {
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
        attach_submodules_to_branches(cli, context, current_branch.as_deref());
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

fn submodule_head_state(sub_dir: &Path) -> (Option<String>, Option<gix::ObjectId>) {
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

fn read_gitmodules_entries(context: &RepoContext) -> Vec<(String, Option<String>)> {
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

fn submodule_gitlink_oids(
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

fn find_matching_submodule_branch(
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

fn attach_submodule_to_branch(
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

fn attach_submodules_to_branches(
    cli: &GitCli,
    context: &RepoContext,
    preferred_branch: Option<&str>,
) {
    attach_submodules_to_branches_with_previous(cli, context, preferred_branch, &HashMap::new());
}

fn is_submodule_worktree_clean(cli: &GitCli, sub_dir: &Path) -> bool {
    cli.output_unchecked(sub_dir, &["status", "--porcelain"], None)
        .is_ok_and(|out| {
            out.status.success() && String::from_utf8_lossy(&out.stdout).trim().is_empty()
        })
}

/// Validates a local branch name in-process using `gix`'s ref-format validator
/// instead of spawning a `git check-ref-format --branch` subprocess.
fn validate_branch_name(branch: &str) -> Result<(), CliError> {
    if branch.is_empty() || branch.starts_with('-') || branch == "HEAD" {
        return Err(invalid_remote_input("invalid branch name"));
    }
    gix::refs::FullName::try_from(format!("refs/heads/{branch}"))
        .map(|_| ())
        .map_err(|_| invalid_remote_input("invalid branch name"))
}

fn validate_full_ref_name(full_ref: &str) -> Result<(), CliError> {
    gix::refs::FullName::try_from(full_ref)
        .map(|_| ())
        .map_err(|_| invalid_remote_input("invalid reference name"))
}

fn is_signal_termination(error: &CliError) -> bool {
    matches!(error, CliError::Failed { status, .. } if status.code().is_none())
}

fn can_retry_without_parallel_checkout(context: &RepoContext) -> bool {
    !context.git_dir.join("index.lock").exists() && !context.git_dir.join("MERGE_HEAD").exists()
}

fn run_git_switch(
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

pub use githunk_git_types::ops::PullMode;

fn collect_initialized_submodule_contexts(context: &RepoContext) -> Vec<RepoContext> {
    if !repo_has_submodules(context) {
        return Vec::new();
    }
    let mut visited = std::collections::HashSet::new();
    let root_canonical =
        std::fs::canonicalize(&context.work_dir).unwrap_or_else(|_| context.work_dir.clone());
    visited.insert(root_canonical);

    let mut queue = std::collections::VecDeque::new();
    queue.push_back(context.clone());
    let mut submodules = Vec::new();

    while let Some(current) = queue.pop_front() {
        for (sub_path, _) in read_gitmodules_entries(&current) {
            if validate_relative_submodule_path(Path::new(&sub_path)).is_err() {
                continue;
            }
            let sub_dir = current.work_dir.join(&sub_path);
            if !sub_dir.join(".git").exists() {
                continue;
            }
            let canonical = std::fs::canonicalize(&sub_dir).unwrap_or_else(|_| sub_dir.clone());
            if !visited.insert(canonical) {
                continue;
            }
            if let Ok(sub_ctx) = RepoContext::open(&sub_dir) {
                queue.push_back(sub_ctx.clone());
                submodules.push(sub_ctx);
            }
        }
    }
    submodules
}

/// Returns `true` when the repository has at least one initialized submodule
/// with a configured remote.
pub fn repo_has_fetchable_submodules(context: &RepoContext) -> bool {
    collect_initialized_submodule_contexts(context)
        .iter()
        .any(repo_has_remotes)
}

/// Maximum number of submodules fetched concurrently within a single repository.
const MAX_PARALLEL_SUBMODULE_FETCHES: usize = 3;

/// Maximum number of submodules fetched concurrently across all repositories
/// in the process, capping fan-out when multiple repositories sync in parallel.
const MAX_GLOBAL_PARALLEL_SUBMODULE_FETCHES: usize = 4;

struct SubmoduleFetchSemaphore {
    in_flight: std::sync::Mutex<usize>,
    available: std::sync::Condvar,
    limit: usize,
}

struct SubmoduleFetchPermit<'a>(&'a SubmoduleFetchSemaphore);

impl Drop for SubmoduleFetchPermit<'_> {
    fn drop(&mut self) {
        let mut in_flight = self
            .0
            .in_flight
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *in_flight = in_flight.saturating_sub(1);
        self.0.available.notify_one();
    }
}

impl SubmoduleFetchSemaphore {
    fn global() -> &'static Self {
        static SEMAPHORE: std::sync::OnceLock<SubmoduleFetchSemaphore> = std::sync::OnceLock::new();
        SEMAPHORE.get_or_init(|| Self {
            in_flight: std::sync::Mutex::new(0),
            available: std::sync::Condvar::new(),
            limit: MAX_GLOBAL_PARALLEL_SUBMODULE_FETCHES,
        })
    }

    fn acquire(
        &self,
        deadline: Option<std::time::Instant>,
        cancel: Option<&crate::CancellationToken>,
    ) -> Result<Option<SubmoduleFetchPermit<'_>>, CliError> {
        let mut in_flight = self
            .in_flight
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        loop {
            if cancel.is_some_and(|c| c.is_cancelled()) {
                return Err(CliError::Cancelled {
                    program: "git fetch".to_owned(),
                });
            }
            if let Some(deadline) = deadline
                && deadline
                    .checked_duration_since(std::time::Instant::now())
                    .filter(|d| !d.is_zero())
                    .is_none()
            {
                return Ok(None);
            }
            if *in_flight < self.limit {
                *in_flight += 1;
                return Ok(Some(SubmoduleFetchPermit(self)));
            }
            if deadline.is_some() || cancel.is_some() {
                let wait_slice = deadline
                    .and_then(|d| d.checked_duration_since(std::time::Instant::now()))
                    .map(|rem| rem.min(std::time::Duration::from_millis(100)))
                    .unwrap_or_else(|| std::time::Duration::from_millis(100));
                let (next_guard, _) = self
                    .available
                    .wait_timeout(in_flight, wait_slice)
                    .unwrap_or_else(|poison| poison.into_inner());
                in_flight = next_guard;
            } else {
                in_flight = self
                    .available
                    .wait(in_flight)
                    .unwrap_or_else(|poison| poison.into_inner());
            }
        }
    }
}

fn log_submodule_bg_fetch_skipped(sub_ctx: &RepoContext) {
    githunk_logger::app_log::warn(
        "git",
        "submodule-bg-fetch-skipped",
        format!(
            "{}: background fetch timeout budget exhausted",
            sub_ctx.work_dir.display()
        ),
    );
}

fn fetch_single_submodule_foreground(cli: &GitCli, sub_ctx: &RepoContext) -> Result<(), CliError> {
    let _permit = SubmoduleFetchSemaphore::global().acquire(None, None)?;
    if let Err(err) = cli.run(
        &sub_ctx.work_dir,
        &["fetch", "--all", "--prune", "--no-prune-tags", "--progress"],
    ) {
        githunk_logger::app_log::warn(
            "git",
            "submodule-fetch-failed",
            format!("{}: {err}", sub_ctx.work_dir.display()),
        );
        return Err(err);
    }
    Ok(())
}

/// Fetches all configured remotes and prunes deleted remote-tracking branches
/// without pruning local tags, and also fetches all initialized submodules in
/// the current worktree (up to [`MAX_PARALLEL_SUBMODULE_FETCHES`] in parallel).
pub fn fetch_all(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    cli.run(
        &context.work_dir,
        &["fetch", "--all", "--prune", "--no-prune-tags", "--progress"],
    )?;
    let submodules: Vec<RepoContext> = collect_initialized_submodule_contexts(context)
        .into_iter()
        .filter(repo_has_remotes)
        .collect();
    if submodules.len() <= 1 {
        if let Some(sub_ctx) = submodules.first() {
            fetch_single_submodule_foreground(cli, sub_ctx)?;
        }
        return Ok(());
    }
    let next_idx = std::sync::atomic::AtomicUsize::new(0);
    let first_err: std::sync::Mutex<Option<CliError>> = std::sync::Mutex::new(None);
    let worker_count = submodules.len().min(MAX_PARALLEL_SUBMODULE_FETCHES);
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..worker_count)
            .map(|_| {
                scope.spawn(|| {
                    loop {
                        let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(sub_ctx) = submodules.get(idx) else {
                            break;
                        };
                        if let Err(err) = fetch_single_submodule_foreground(cli, sub_ctx) {
                            let mut slot = first_err
                                .lock()
                                .unwrap_or_else(|poison| poison.into_inner());
                            if slot.is_none() {
                                *slot = Some(err);
                            }
                        }
                    }
                })
            })
            .collect();
        for handle in handles {
            if handle.join().is_err() {
                githunk_logger::app_log::warn(
                    "git",
                    "submodule-fetch-worker-panicked",
                    format!(
                        "{}: submodule fetch worker thread panicked",
                        context.work_dir.display()
                    ),
                );
            }
        }
    });
    match first_err
        .into_inner()
        .unwrap_or_else(|poison| poison.into_inner())
    {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

/// Default per-repository wall-clock timeout for non-interactive background
/// fetches (periodic auto-refresh and Hub batch refresh).
pub const DEFAULT_BACKGROUND_FETCH_TIMEOUT: std::time::Duration =
    std::time::Duration::from_secs(45);

/// Maximum allowed per-repository timeout for background fetches.
pub const MAX_BACKGROUND_FETCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// Non-interactive background fetch for periodic auto-refresh and batch Hub
/// refreshes. Disables interactive credential managers and askpass prompts so
/// background jobs never pop up auth dialogs or block worker threads, and
/// enforces [`DEFAULT_BACKGROUND_FETCH_TIMEOUT`] (45s) once the subprocess
/// starts. Also fetches initialized submodules in `context.work_dir`.
pub fn fetch_all_background(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    fetch_all_background_with_timeout(cli, context, DEFAULT_BACKGROUND_FETCH_TIMEOUT, None)
}

enum SubmoduleBgFetchOutcome {
    Done,
    TimedOut,
}

fn fetch_single_submodule_background(
    cli: &GitCli,
    sub_ctx: &RepoContext,
    deadline: std::time::Instant,
    cancel: Option<&crate::CancellationToken>,
) -> Result<SubmoduleBgFetchOutcome, CliError> {
    let Some(_permit) = SubmoduleFetchSemaphore::global().acquire(Some(deadline), cancel)? else {
        log_submodule_bg_fetch_skipped(sub_ctx);
        return Ok(SubmoduleBgFetchOutcome::TimedOut);
    };
    let Some(remaining) = deadline
        .checked_duration_since(std::time::Instant::now())
        .filter(|d| !d.is_zero())
    else {
        log_submodule_bg_fetch_skipped(sub_ctx);
        return Ok(SubmoduleBgFetchOutcome::TimedOut);
    };
    if let Err(err) = cli.run_with_environment_and_timeout(
        &sub_ctx.work_dir,
        &[
            "-c",
            "credential.interactive=false",
            "fetch",
            "--all",
            "--prune",
            "--no-prune-tags",
        ],
        &[
            ("GCM_INTERACTIVE", "Never"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("SSH_ASKPASS_REQUIRE", "never"),
        ],
        Some(remaining),
        cancel,
    ) {
        if cancel.is_some_and(|c| c.is_cancelled()) {
            return Err(err);
        }
        githunk_logger::app_log::warn(
            "git",
            "submodule-bg-fetch-failed",
            format!("{}: {err}", sub_ctx.work_dir.display()),
        );
    }
    Ok(SubmoduleBgFetchOutcome::Done)
}

/// Non-interactive background fetch with an explicit wall-clock `timeout`
/// (clamped to [`MAX_BACKGROUND_FETCH_TIMEOUT`]) and optional cancellation token.
pub fn fetch_all_background_with_timeout(
    cli: &GitCli,
    context: &RepoContext,
    timeout: std::time::Duration,
    cancel: Option<&crate::CancellationToken>,
) -> Result<(), CliError> {
    let clamped = timeout
        .max(std::time::Duration::from_millis(1))
        .min(MAX_BACKGROUND_FETCH_TIMEOUT);
    let deadline = std::time::Instant::now() + clamped;
    if repo_has_remotes(context) {
        cli.run_with_environment_and_timeout(
            &context.work_dir,
            &[
                "-c",
                "credential.interactive=false",
                "fetch",
                "--all",
                "--prune",
                "--no-prune-tags",
            ],
            &[
                ("GCM_INTERACTIVE", "Never"),
                ("GIT_TERMINAL_PROMPT", "0"),
                ("SSH_ASKPASS_REQUIRE", "never"),
            ],
            Some(clamped),
            cancel,
        )?;
    }
    let submodules: Vec<RepoContext> = collect_initialized_submodule_contexts(context)
        .into_iter()
        .filter(repo_has_remotes)
        .collect();
    if submodules.len() <= 1 {
        if let Some(sub_ctx) = submodules.first() {
            fetch_single_submodule_background(cli, sub_ctx, deadline, cancel)?;
        }
        return Ok(());
    }

    let next_idx = std::sync::atomic::AtomicUsize::new(0);
    let timed_out = std::sync::atomic::AtomicBool::new(false);
    let first_err: std::sync::Mutex<Option<CliError>> = std::sync::Mutex::new(None);
    let worker_count = submodules.len().min(MAX_PARALLEL_SUBMODULE_FETCHES);
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..worker_count)
            .map(|_| {
                scope.spawn(|| {
                    loop {
                        if cancel.is_some_and(|c| c.is_cancelled()) {
                            let mut slot = first_err
                                .lock()
                                .unwrap_or_else(|poison| poison.into_inner());
                            if slot.is_none() {
                                *slot = Some(CliError::Cancelled {
                                    program: "git fetch".to_owned(),
                                });
                            }
                            break;
                        }
                        if timed_out.load(std::sync::atomic::Ordering::Acquire) {
                            break;
                        }
                        let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                        let Some(sub_ctx) = submodules.get(idx) else {
                            break;
                        };
                        match fetch_single_submodule_background(cli, sub_ctx, deadline, cancel) {
                            Ok(SubmoduleBgFetchOutcome::Done) => {}
                            Ok(SubmoduleBgFetchOutcome::TimedOut) => {
                                timed_out.store(true, std::sync::atomic::Ordering::Release);
                                break;
                            }
                            Err(err) => {
                                let mut slot = first_err
                                    .lock()
                                    .unwrap_or_else(|poison| poison.into_inner());
                                if slot.is_none() {
                                    *slot = Some(err);
                                }
                                break;
                            }
                        }
                    }
                })
            })
            .collect();
        for handle in handles {
            if handle.join().is_err() {
                githunk_logger::app_log::warn(
                    "git",
                    "submodule-bg-fetch-worker-panicked",
                    format!(
                        "{}: submodule background fetch worker thread panicked",
                        context.work_dir.display()
                    ),
                );
            }
        }
    });
    if let Some(err) = first_err
        .into_inner()
        .unwrap_or_else(|poison| poison.into_inner())
    {
        return Err(err);
    }
    if timed_out.load(std::sync::atomic::Ordering::Acquire) {
        let claimed = next_idx
            .load(std::sync::atomic::Ordering::Acquire)
            .min(submodules.len());
        for sub_ctx in &submodules[claimed..] {
            log_submodule_bg_fetch_skipped(sub_ctx);
        }
    }
    Ok(())
}

/// Returns `true` when the repository has at least one configured remote.
/// Uses an uncached `gix` handle so background Hub/auto-refresh sweeps never
/// evict active repositories from the shared handle cache.
pub fn repo_has_remotes(context: &RepoContext) -> bool {
    crate::open_repo_uncached(&context.work_dir)
        .map(|repo| !repo.remote_names().is_empty())
        .unwrap_or(false)
}

/// Resolves the current checked-out branch's configured upstream `(remote, remote_branch)`
/// in-process via `gix` config. Returns `None` for detached HEAD, branches without
/// tracking config, or local-only tracking (`remote = .`).
fn current_branch_upstream_remote_and_branch(context: &RepoContext) -> Option<(String, String)> {
    let repo = crate::open_repo_cached(&context.work_dir).ok()?;
    let head_name = repo.head_name().ok().flatten()?;
    let local_branch = head_name
        .as_bstr()
        .strip_prefix(b"refs/heads/")
        .and_then(|bytes| std::str::from_utf8(bytes).ok())?;
    let config = repo.config_snapshot();
    let remote = config
        .string_by("branch", Some(local_branch.into()), "remote")
        .and_then(|value| std::str::from_utf8(value.as_ref()).ok().map(str::to_owned))?;
    let remote = remote.trim();
    if remote.is_empty() || remote == "." || validate_remote_name(remote).is_err() {
        return None;
    }
    let merge = config
        .string_by("branch", Some(local_branch.into()), "merge")
        .and_then(|value| std::str::from_utf8(value.as_ref()).ok().map(str::to_owned))?;
    let remote_branch = merge.trim().strip_prefix("refs/heads/")?;
    if validate_branch_name(remote_branch).is_err() {
        return None;
    }
    Some((remote.to_owned(), remote_branch.to_owned()))
}

/// Runs a remote fetch or pull according to `mode`, matching GitKraken's
/// Pull dropdown options.
///
/// For the three `pull` modes (`FastForwardIfPossible`, `FastForwardOnly`,
/// `Rebase`), when the current branch has an upstream remote branch configured,
/// passes `-- <remote> <remote_branch>` so Git fetches only the tracked branch
/// instead of every ref under `remote.<name>.fetch` (while still updating the
/// matching `refs/remotes/<remote>/<remote_branch>` tracking ref).
pub fn pull_with_mode(cli: &GitCli, context: &RepoContext, mode: PullMode) -> Result<(), CliError> {
    if mode == PullMode::FetchAll {
        return cli.run(
            &context.work_dir,
            &["fetch", "--all", "--prune", "--no-prune-tags", "--progress"],
        );
    }
    let old_head = if repo_has_submodules(context) {
        head_oid_hex(context)
    } else {
        None
    };
    let mode_flag = match mode {
        PullMode::FetchAll => unreachable!(),
        PullMode::FastForwardIfPossible => "--ff",
        PullMode::FastForwardOnly => "--ff-only",
        PullMode::Rebase => "--rebase",
    };
    if let Some((remote, remote_branch)) = current_branch_upstream_remote_and_branch(context) {
        run_merge_ort_command(
            cli,
            context,
            &[
                "pull",
                mode_flag,
                "--progress",
                "--",
                &remote,
                &remote_branch,
            ],
        )?;
    } else {
        run_merge_ort_command(cli, context, &["pull", mode_flag, "--progress"])?;
    }
    update_submodules_after_pull(cli, context, old_head.as_deref());
    Ok(())
}

pub use githunk_git_types::ops::{BatchPullOutcome, BatchPullStrategy};

/// Safely pulls a single repository as part of a Workspace batch-pull sweep.
///
/// Inspects repository state first so missing paths, active merge/rebase/bisect
/// operations, detached/unborn HEADs, missing upstreams, and (in `--ff-only`
/// mode) dirty tracked changes are skipped without mutating the working tree.
/// Always returns a fresh [`crate::RepoBadgeStatus`] captured after the attempt.
pub fn batch_pull_repository(
    cli: &GitCli,
    path: &Path,
    strategy: BatchPullStrategy,
) -> (BatchPullOutcome, crate::RepoBadgeStatus) {
    let before = crate::inspect_repo_badge_status_with_cli(path, cli);
    if before.missing {
        return (
            BatchPullOutcome::Failed("Repository path not found".to_owned()),
            before,
        );
    }
    if before.operation.is_some() {
        return (BatchPullOutcome::SkippedOperationInProgress, before);
    }
    if before.branch.is_none() || before.is_unborn {
        return (BatchPullOutcome::SkippedDetachedOrUnborn, before);
    }
    if !before.has_upstream {
        return (BatchPullOutcome::SkippedNoUpstream, before);
    }
    if before.conflicted > 0 {
        return (BatchPullOutcome::SkippedDirty, before);
    }
    if strategy == BatchPullStrategy::FastForwardOnly && (before.staged > 0 || before.unstaged > 0)
    {
        return (BatchPullOutcome::SkippedDirty, before);
    }

    let context = match RepoContext::open(path) {
        Ok(ctx) => ctx,
        Err(err) => return (BatchPullOutcome::Failed(err.to_string()), before),
    };
    let before_head = head_oid_hex(&context);

    let pull_result = match strategy {
        BatchPullStrategy::FastForwardOnly => {
            pull_with_mode(cli, &context, PullMode::FastForwardOnly)
        }
        BatchPullStrategy::RebaseAutostash => {
            let old_head = if repo_has_submodules(&context) {
                before_head.clone()
            } else {
                None
            };
            let res = if let Some((remote, remote_branch)) =
                current_branch_upstream_remote_and_branch(&context)
            {
                run_merge_ort_command(
                    cli,
                    &context,
                    &[
                        "pull",
                        "--rebase",
                        "--autostash",
                        "--progress",
                        "--",
                        &remote,
                        &remote_branch,
                    ],
                )
            } else {
                run_merge_ort_command(
                    cli,
                    &context,
                    &["pull", "--rebase", "--autostash", "--progress"],
                )
            };
            if res.is_ok() {
                update_submodules_after_pull(cli, &context, old_head.as_deref());
            }
            res
        }
    };

    let after = crate::inspect_repo_badge_status_with_cli(path, cli);
    match pull_result {
        Ok(()) => {
            let after_head = head_oid_hex(&context);
            if before_head != after_head {
                (BatchPullOutcome::Updated, after)
            } else {
                (BatchPullOutcome::UpToDate, after)
            }
        }
        Err(err) => {
            let msg = err.to_string();
            let lower = msg.to_ascii_lowercase();
            let outcome = if lower.contains("not possible to fast-forward")
                || lower.contains("diverging branches")
                || lower.contains("need to specify how to reconcile")
                || lower.contains("cannot fast-forward")
            {
                BatchPullOutcome::Diverged(msg)
            } else if lower.contains("uncommitted changes")
                || lower.contains("unstaged changes")
                || lower.contains("overwritten by merge")
                || lower.contains("overwritten by checkout")
            {
                BatchPullOutcome::SkippedDirty
            } else {
                BatchPullOutcome::Failed(msg)
            };
            (outcome, after)
        }
    }
}

/// Fast-forward if possible, matching GitKraken's default Pull behavior
/// (`git pull --ff`): fast-forwards when linear and creates a merge commit only
/// when the branch has diverged.
pub fn pull(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    pull_with_mode(cli, context, PullMode::FastForwardIfPossible)
}

pub fn push(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["push", "--progress"])
}

pub fn push_force(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["push", "--force", "--progress"])
}

/// Fast-forwards a non-HEAD local branch directly from its remote tracking
/// branch without checking it out (`git fetch <remote> <remote_branch>:<local_branch>`).
pub fn pull_branch(
    cli: &GitCli,
    context: &RepoContext,
    remote: &str,
    remote_branch: &str,
    local_branch: &str,
) -> Result<(), CliError> {
    validate_remote_name(remote)?;
    validate_branch_name(remote_branch)?;
    validate_branch_name(local_branch)?;
    let refspec = format!("{remote_branch}:{local_branch}");
    cli.run(
        &context.work_dir,
        &["fetch", "--progress", "--", remote, &refspec],
    )
}

/// Pushes a specific local branch (including non-HEAD branches) to a remote
/// (`git push <remote> <local_branch>:<remote_branch>`).
pub fn push_branch(
    cli: &GitCli,
    context: &RepoContext,
    remote: &str,
    local_branch: &str,
    remote_branch: &str,
) -> Result<(), CliError> {
    validate_remote_name(remote)?;
    validate_branch_name(local_branch)?;
    validate_branch_name(remote_branch)?;
    let refspec = format!("{local_branch}:{remote_branch}");
    cli.run(
        &context.work_dir,
        &["push", "--progress", "--", remote, &refspec],
    )
}

/// Force-pushes a specific local branch to a remote
/// (`git push --force <remote> <local_branch>:<remote_branch>`).
pub fn push_branch_force(
    cli: &GitCli,
    context: &RepoContext,
    remote: &str,
    local_branch: &str,
    remote_branch: &str,
) -> Result<(), CliError> {
    validate_remote_name(remote)?;
    validate_branch_name(local_branch)?;
    validate_branch_name(remote_branch)?;
    let refspec = format!("{local_branch}:{remote_branch}");
    cli.run(
        &context.work_dir,
        &["push", "--force", "--progress", "--", remote, &refspec],
    )
}

/// Returns `true` when `error` is a `git push` rejection caused by the remote
/// having commits not present locally (non-fast-forward / fetch first).
pub fn is_push_rejected_non_fast_forward(error: &CliError) -> bool {
    let CliError::Failed { stderr, .. } = error else {
        return false;
    };
    githunk_git_types::is_push_rejected_non_fast_forward_stderr(stderr)
}

/// Returns `true` when `error` is a `git pull` failure caused by the current
/// branch having no upstream tracking branch configured.
pub fn is_pull_no_tracking_information(error: &CliError) -> bool {
    let CliError::Failed { stderr, .. } = error else {
        return false;
    };
    githunk_git_types::is_pull_no_tracking_information_stderr(stderr)
}

/// Returns `true` when a failed Git CLI command mentions `git-lfs` / `git lfs`
/// in its `stderr` (for example `git-lfs filter-process: git-lfs: command not found`).
pub fn error_mentions_git_lfs(error: &CliError) -> bool {
    let CliError::Failed { stderr, .. } = error else {
        return false;
    };
    githunk_git_types::error_mentions_git_lfs_stderr(stderr)
}

/// Checks whether `git lfs` is callable in the current `GitCli` environment by
/// invoking `git lfs version`. Using `git` itself respects both `PATH` and
/// Git's own `exec-path` across macOS, Windows, and Linux.
pub fn is_git_lfs_available(cli: &GitCli, work_dir: &Path) -> bool {
    cli.output(work_dir, &["lfs", "version"], None).is_ok()
}

/// Returns `true` when `error` mentions Git LFS and `git lfs version` fails in
/// the current `GitCli` environment.
pub fn is_missing_git_lfs_error(cli: &GitCli, work_dir: &Path, error: &CliError) -> bool {
    error_mentions_git_lfs(error) && !is_git_lfs_available(cli, work_dir)
}

fn attributes_file_uses_lfs(path: &Path) -> bool {
    let Ok(contents) = std::fs::read_to_string(path) else {
        return false;
    };
    contents.lines().any(|line| {
        let trimmed = line.trim();
        !trimmed.is_empty()
            && !trimmed.starts_with('#')
            && trimmed
                .split_whitespace()
                .any(|token| token.eq_ignore_ascii_case("filter=lfs"))
    })
}

/// Fast, zero-subprocess check for whether the repository at `work_dir` uses
/// Git LFS (via `.gitattributes`, `.git/info/attributes`, or `.git/lfs/`).
pub fn repo_uses_git_lfs(work_dir: &Path) -> bool {
    if attributes_file_uses_lfs(&work_dir.join(".gitattributes")) {
        return true;
    }
    let Ok(repo) = crate::open_repo_cached(work_dir) else {
        return false;
    };
    let common_dir = repo.common_dir();
    if attributes_file_uses_lfs(&common_dir.join("info").join("attributes")) {
        return true;
    }
    common_dir.join("lfs").is_dir()
}

/// Returns `true` when the repository uses Git LFS and `git lfs version` is
/// unavailable in the current `GitCli` environment. Non-LFS repositories return
/// `false` without spawning any subprocess.
pub fn repo_is_missing_git_lfs(cli: &GitCli, work_dir: &Path) -> bool {
    repo_uses_git_lfs(work_dir) && !is_git_lfs_available(cli, work_dir)
}

/// Pulls `remote_branch` from `remote` using `mode` and, when `local_branch`
/// is provided, sets `<remote>/<remote_branch>` as its upstream tracking branch.
pub fn pull_from_remote_branch_and_track(
    cli: &GitCli,
    context: &RepoContext,
    mode: PullMode,
    remote: &str,
    remote_branch: &str,
    local_branch: Option<&str>,
) -> Result<(), CliError> {
    validate_remote_name(remote)?;
    validate_branch_name(remote_branch)?;
    if let Some(local) = local_branch {
        validate_branch_name(local)?;
    }
    let mode_flag = match mode {
        PullMode::FetchAll | PullMode::FastForwardIfPossible => "--ff",
        PullMode::FastForwardOnly => "--ff-only",
        PullMode::Rebase => "--rebase",
    };
    let old_head = if repo_has_submodules(context) {
        head_oid_hex(context)
    } else {
        None
    };
    run_merge_ort_command(
        cli,
        context,
        &["pull", mode_flag, "--progress", "--", remote, remote_branch],
    )?;
    update_submodules_after_pull(cli, context, old_head.as_deref());
    if let Some(local) = local_branch {
        let tracking = format!("{remote}/{remote_branch}");
        if set_upstream(cli, context, &tracking, local).is_err() {
            let refspec =
                format!("refs/heads/{remote_branch}:refs/remotes/{remote}/{remote_branch}");
            let _ = cli.run(&context.work_dir, &["fetch", "--", remote, &refspec]);
            set_upstream(cli, context, &tracking, local)?;
        }
    }
    Ok(())
}

/// Returns `true` when `error` is a `git push` failure caused by the current
/// branch having no upstream branch configured.
pub fn is_push_no_upstream_branch(error: &CliError) -> bool {
    let CliError::Failed { stderr, .. } = error else {
        return false;
    };
    githunk_git_types::is_push_no_upstream_branch_stderr(stderr)
}

/// Returns `true` when `error` is a `git push` failure caused by `push.default = simple`
/// rejecting a push because the configured upstream branch name does not match the
/// local branch name.
pub fn is_push_upstream_branch_mismatch(error: &CliError) -> bool {
    let CliError::Failed { stderr, .. } = error else {
        return false;
    };
    githunk_git_types::is_push_upstream_branch_mismatch_stderr(stderr)
}

/// Pushes `local_branch` to `remote_branch` on `remote` and sets it as the
/// upstream tracking branch (`git push --set-upstream --progress -- <remote> <local>:<remote>`).
pub fn push_to_remote_branch_and_track(
    cli: &GitCli,
    context: &RepoContext,
    remote: &str,
    local_branch: &str,
    remote_branch: &str,
) -> Result<(), CliError> {
    validate_remote_name(remote)?;
    validate_branch_name(local_branch)?;
    validate_branch_name(remote_branch)?;
    let refspec = format!("{local_branch}:{remote_branch}");
    cli.run(
        &context.work_dir,
        &[
            "push",
            "--set-upstream",
            "--progress",
            "--",
            remote,
            &refspec,
        ],
    )
}

/// Merges `branch` (local or remote ref) into the currently checked out branch.
pub fn merge_branch(cli: &GitCli, context: &RepoContext, branch: &str) -> Result<(), CliError> {
    if branch.trim().is_empty() || branch.starts_with('-') {
        return Err(invalid_remote_input("invalid branch reference"));
    }
    let prev_branches = snapshot_submodule_branches(context);
    run_merge_ort_command(
        cli,
        context,
        &["merge", "--no-ff", "--no-edit", "--no-stat", "--", branch],
    )?;
    if repo_has_submodules(context) {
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
            let sub_dir = context.work_dir.join(sub_path);
            if !sub_dir.join(".git").exists() {
                continue;
            }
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
    cli.run(&context.work_dir, &["commit", "--no-edit"])
}

/// Continues an in-progress cherry-pick after all conflicts have been resolved and staged.
pub fn continue_cherry_pick(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    cli.run(
        &context.work_dir,
        &["-c", "core.editor=true", "cherry-pick", "--continue"],
    )
}

/// Aborts an in-progress cherry-pick and restores the pre-cherry-pick state.
pub fn abort_cherry_pick(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["cherry-pick", "--abort"])
}

/// Continues an in-progress revert after all conflicts have been resolved and staged.
pub fn continue_revert(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    cli.run(
        &context.work_dir,
        &["-c", "core.editor=true", "revert", "--continue"],
    )
}

/// Aborts an in-progress revert and restores the pre-revert state.
pub fn abort_revert(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["revert", "--abort"])
}

/// Safely writes resolved conflict content back to a worktree file (refusing
/// path traversal or symlink escapes) and stages it in the Git index.
pub fn write_resolved_file(
    cli: &GitCli,
    context: &RepoContext,
    path: &Path,
    content: &str,
) -> Result<(), CliError> {
    let target =
        crate::resolve_worktree_path(&context.work_dir, path).map_err(|err| CliError::Output {
            program: format!("resolve {}", path.display()),
            source: err,
        })?;
    if let Ok(meta) = std::fs::symlink_metadata(&target)
        && meta.file_type().is_symlink()
    {
        return Err(CliError::Output {
            program: format!("resolve {}", path.display()),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "refusing to write resolved conflict through symlink",
            ),
        });
    }
    std::fs::write(&target, content).map_err(|err| CliError::Output {
        program: format!("resolve {}", path.display()),
        source: err,
    })?;
    stage_file(cli, context, path)
}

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
    let path = path.as_os_str();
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

pub use githunk_git_types::ops::WorktreeRemovalBlocker;

pub fn classify_worktree_removal_blocker(error: &CliError) -> Option<WorktreeRemovalBlocker> {
    let CliError::Failed { stderr, .. } = error else {
        return None;
    };
    githunk_git_types::classify_worktree_removal_blocker_stderr(stderr)
}

pub fn remove_worktree(cli: &GitCli, context: &RepoContext, path: &Path) -> Result<(), CliError> {
    cli.run_with_environment(
        &context.work_dir,
        &[
            OsStr::new("worktree"),
            OsStr::new("remove"),
            OsStr::new("--"),
            path.as_os_str(),
        ],
        &[("LC_ALL", "C")],
    )
}

pub fn remove_worktree_force(
    cli: &GitCli,
    context: &RepoContext,
    path: &Path,
) -> Result<(), CliError> {
    cli.run_with_environment(
        &context.work_dir,
        &[
            OsStr::new("worktree"),
            OsStr::new("remove"),
            OsStr::new("--force"),
            OsStr::new("--"),
            path.as_os_str(),
        ],
        &[("LC_ALL", "C")],
    )
}

fn validate_relative_submodule_path(path: &Path) -> Result<(), CliError> {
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

pub use githunk_git_types::SubmoduleConflictResolution;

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

fn invalid_remote_input(message: &str) -> CliError {
    CliError::Output {
        program: "git remote".to_owned(),
        source: std::io::Error::new(std::io::ErrorKind::InvalidInput, message),
    }
}

fn validate_remote_name(name: &str) -> Result<(), CliError> {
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

fn validate_remote_url(url: &str) -> Result<(), CliError> {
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
    cli.run(&context.work_dir, &["remote", "remove", "--", name])
}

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

pub use githunk_git_types::ignore_patterns_for_path;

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

pub use githunk_git_types::infer_repo_name_from_url;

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
    options: &githunk_git_types::CloneOptions,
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
            Some(githunk_git_types::ShallowHistoryLimit::Depth(depth)) => {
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
            Some(githunk_git_types::ShallowHistoryLimit::SinceDate(since)) => {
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

/// Clones a Git repository from `url` into `destination` with full [`CloneOptions`].
pub fn clone_repository_with_options(
    cli: &GitCli,
    url: &str,
    destination: &Path,
    options: &githunk_git_types::CloneOptions,
) -> Result<(), CliError> {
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
        &githunk_git_types::CloneOptions {
            branch: branch.map(ToOwned::to_owned),
            recursive,
            ..githunk_git_types::CloneOptions::default()
        },
    )
}

#[cfg(test)]
mod tests;

use gix::bstr::ByteSlice;
use gix::config::AsBStr;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use super::{RepoSnapshot, StashInfo};
use crate::cli_runner::GitCli;
use crate::context::RepoContext;
use crate::error::SnapshotError;
use crate::remote::RemoteInfo;

pub use githunk_core::repo::{LocalRefsSnapshot, RemoteAndTagRefsSnapshot};

/// Cap eager in-process commit timestamp lookups so 100k-ref monorepos never
/// stall snapshot startup.
const MAX_EAGER_BRANCH_TIP_TIME_LOOKUPS: usize = 2_000;

#[derive(Default)]
pub(super) struct SidebarRefs {
    pub(super) branches: Vec<Arc<str>>,
    pub(super) remote_branches: Vec<Arc<str>>,
    pub(super) tags: Vec<Arc<str>>,
    pub(super) branch_tips: Vec<(Arc<str>, [u8; 20])>,
    pub(super) branch_tip_times: Vec<(Arc<str>, i64)>,
    pub(super) tag_tips: Vec<(Arc<str>, [u8; 20])>,
    pub(super) branch_upstreams: Vec<(Arc<str>, Arc<str>)>,
}

pub(super) fn commit_time_seconds(repo: &gix::Repository, oid: [u8; 20]) -> Option<i64> {
    let commit = repo.find_commit(gix::ObjectId::from(oid)).ok()?;
    commit.time().ok().map(|t| t.seconds)
}

/// Loads local branch refs (`refs/heads/*`) in-process via `gix`, falling back
/// to `git for-each-ref` only if `gix` cannot open or iterate the repository.
pub fn load_local_refs(
    context: &crate::context::RepoContext,
    cli: &GitCli,
) -> Result<LocalRefsSnapshot, SnapshotError> {
    if let Ok(repo) = crate::open_repo_cached(&context.work_dir)
        && let Ok(snapshot) = load_local_refs_gix(&repo)
    {
        return Ok(snapshot);
    }
    load_local_refs_cli(context, cli)
}

fn drain_complete_lines(pending: &mut Vec<u8>, chunk: &[u8], mut on_line: impl FnMut(&str)) {
    pending.extend_from_slice(chunk);
    let mut start = 0usize;
    for (idx, &byte) in pending.iter().enumerate() {
        if byte == b'\n' {
            let line_bytes = pending[start..idx]
                .strip_suffix(b"\r")
                .unwrap_or(&pending[start..idx]);
            let line = String::from_utf8_lossy(line_bytes);
            on_line(&line);
            start = idx + 1;
        }
    }
    if start > 0 {
        pending.drain(..start);
    }
}

fn flush_remaining_line(pending: &[u8], on_line: impl FnMut(&str)) {
    if pending.is_empty() {
        return;
    }
    let line_bytes = pending.strip_suffix(b"\r").unwrap_or(pending);
    let line = String::from_utf8_lossy(line_bytes);
    if !line.trim().is_empty() {
        let mut f = on_line;
        f(&line);
    }
}

pub(super) fn load_local_refs_cli(
    context: &crate::context::RepoContext,
    cli: &GitCli,
) -> Result<LocalRefsSnapshot, SnapshotError> {
    let mut snapshot = LocalRefsSnapshot::default();
    let mut pending = Vec::new();
    let args = [
        "for-each-ref",
        "--format=%(refname)%09%(objectname)%09%(upstream:short)%09%(committerdate:unix)",
        "refs/heads",
    ];
    cli.stream_stdout(&context.work_dir, &args, |chunk| {
        drain_complete_lines(&mut pending, chunk, |line| {
            parse_local_ref_line(line, &mut snapshot);
        });
    })?;
    flush_remaining_line(&pending, |line| {
        parse_local_ref_line(line, &mut snapshot);
    });
    snapshot.branches.sort_unstable();
    snapshot.branches.dedup();
    snapshot.branch_tips.sort_unstable();
    snapshot.branch_tips.dedup();
    snapshot.branch_tip_times.sort_unstable();
    snapshot.branch_tip_times.dedup_by(|a, b| a.0 == b.0);
    snapshot.branch_upstreams.sort_unstable();
    snapshot.branch_upstreams.dedup();
    Ok(snapshot)
}

fn parse_local_ref_line(line: &str, out: &mut LocalRefsSnapshot) {
    let mut parts = line.splitn(4, '\t');
    let Some(refname) = parts.next() else {
        return;
    };
    let Some(name) = refname.strip_prefix("refs/heads/") else {
        return;
    };
    if name.is_empty() {
        return;
    }
    let name_arc: Arc<str> = Arc::from(name);
    if let Some(oid_hex) = parts.next()
        && let Some(oid) = githunk_core::parse_oid(oid_hex)
    {
        out.branch_tips.push((Arc::clone(&name_arc), oid));
    }
    if let Some(upstream) = parts.next() {
        let trimmed = upstream.trim();
        if !trimmed.is_empty() {
            out.branch_upstreams
                .push((Arc::clone(&name_arc), Arc::from(trimmed)));
        }
    }
    if let Some(time_str) = parts.next()
        && let Ok(seconds) = time_str.trim().parse::<i64>()
    {
        out.branch_tip_times.push((Arc::clone(&name_arc), seconds));
    }
    out.branches.push(name_arc);
}

/// Loads remote branches (`refs/remotes/*`) and tags (`refs/tags/*`) in-process
/// via `gix` (using pre-peeled OIDs from `packed-refs`), falling back to
/// `git for-each-ref` only if `gix` cannot open or iterate the repository.
pub fn load_remote_and_tag_refs(
    context: &crate::context::RepoContext,
    cli: &GitCli,
) -> Result<RemoteAndTagRefsSnapshot, SnapshotError> {
    if let Ok(repo) = crate::open_repo_cached(&context.work_dir)
        && let Ok(snapshot) = load_remote_and_tag_refs_gix(&repo)
    {
        return Ok(snapshot);
    }
    load_remote_and_tag_refs_cli(context, cli)
}

pub(super) fn load_remote_and_tag_refs_cli(
    context: &crate::context::RepoContext,
    cli: &GitCli,
) -> Result<RemoteAndTagRefsSnapshot, SnapshotError> {
    let mut snapshot = RemoteAndTagRefsSnapshot::default();
    let mut pending = Vec::new();
    let args = [
        "for-each-ref",
        "--format=%(refname)%09%(objectname)%09%(*objectname)%09%(committerdate:unix)",
        "refs/remotes",
        "refs/tags",
    ];
    cli.stream_stdout(&context.work_dir, &args, |chunk| {
        drain_complete_lines(&mut pending, chunk, |line| {
            parse_remote_or_tag_ref_line(line, &mut snapshot);
        });
    })?;
    flush_remaining_line(&pending, |line| {
        parse_remote_or_tag_ref_line(line, &mut snapshot);
    });
    snapshot.remote_branches.sort_unstable();
    snapshot.remote_branches.dedup();
    snapshot.remote_branch_tips.sort_unstable();
    snapshot.remote_branch_tips.dedup();
    snapshot.remote_branch_tip_times.sort_unstable();
    snapshot.remote_branch_tip_times.dedup_by(|a, b| a.0 == b.0);
    snapshot.tags.sort_unstable();
    snapshot.tags.dedup();
    snapshot.tag_tips.sort_unstable();
    snapshot.tag_tips.dedup();
    Ok(snapshot)
}

fn parse_remote_or_tag_ref_line(line: &str, out: &mut RemoteAndTagRefsSnapshot) {
    let mut parts = line.splitn(4, '\t');
    let Some(refname) = parts.next() else {
        return;
    };
    let object_hex = parts.next().unwrap_or_default();
    let peeled_hex = parts.next().unwrap_or_default();
    let time_str = parts.next().unwrap_or_default();

    if let Some(name) = refname.strip_prefix("refs/remotes/") {
        if !name.is_empty() && !name.ends_with("/HEAD") {
            let name_arc: Arc<str> = Arc::from(name);
            if let Some(oid) = githunk_core::parse_oid(object_hex) {
                out.remote_branch_tips.push((Arc::clone(&name_arc), oid));
            }
            if let Ok(seconds) = time_str.trim().parse::<i64>() {
                out.remote_branch_tip_times
                    .push((Arc::clone(&name_arc), seconds));
            }
            out.remote_branches.push(name_arc);
        }
    } else if let Some(name) = refname.strip_prefix("refs/tags/")
        && !name.is_empty()
    {
        let name_arc: Arc<str> = Arc::from(name);
        let resolved_hex = if !peeled_hex.trim().is_empty() {
            peeled_hex.trim()
        } else {
            object_hex.trim()
        };
        if let Some(oid) = githunk_core::parse_oid(resolved_hex) {
            out.tag_tips.push((Arc::clone(&name_arc), oid));
        }
        out.tags.push(name_arc);
    }
}

pub(super) fn compute_snapshot_refs_fingerprint(snapshot: &RepoSnapshot) -> u64 {
    let stash_log = std::fs::read(snapshot.context.common_dir.join("logs/refs/stash")).ok();
    githunk_core::compute_snapshot_refs_fingerprint_with_stash_log(snapshot, stash_log.as_deref())
}

pub(super) use githunk_core::sidebar_fingerprint;

pub(super) fn branch_name(repo: &gix::Repository) -> Result<String, SnapshotError> {
    Ok(repo
        .head_name()?
        .and_then(|name| {
            name.as_bstr()
                .strip_prefix(b"refs/heads/")
                .map(|branch| branch.to_str_lossy().into_owned())
        })
        .unwrap_or_else(|| "HEAD".to_owned()))
}

pub(super) fn sidebar_refs(repo: &gix::Repository) -> Result<SidebarRefs, SnapshotError> {
    let mut refs = SidebarRefs::default();
    let mut time_lookups = 0usize;
    for reference in repo.references()?.all()? {
        let reference = reference?;
        let Some(name) = reference.name().as_bstr().to_str().ok() else {
            continue;
        };
        if let Some(name) = name.strip_prefix("refs/heads/") {
            let name: Arc<str> = Arc::from(name);
            if let Some(Ok(tracking)) =
                reference.remote_tracking_ref_name(gix::remote::Direction::Fetch)
                && let Some(short_tracking) = tracking
                    .as_bstr()
                    .strip_prefix(b"refs/remotes/")
                    .and_then(|bytes| bytes.to_str().ok())
            {
                refs.branch_upstreams
                    .push((Arc::clone(&name), Arc::from(short_tracking)));
            }
            if let Some(oid) = reference_tip(&reference) {
                if time_lookups < MAX_EAGER_BRANCH_TIP_TIME_LOOKUPS {
                    time_lookups += 1;
                    if let Some(seconds) = commit_time_seconds(repo, oid) {
                        refs.branch_tip_times.push((Arc::clone(&name), seconds));
                    }
                }
                refs.branch_tips.push((Arc::clone(&name), oid));
            }
            refs.branches.push(name);
        } else if let Some(name) = name.strip_prefix("refs/remotes/") {
            if !name.ends_with("/HEAD") {
                let name: Arc<str> = Arc::from(name);
                if let Some(oid) = reference_tip(&reference) {
                    if time_lookups < MAX_EAGER_BRANCH_TIP_TIME_LOOKUPS {
                        time_lookups += 1;
                        if let Some(seconds) = commit_time_seconds(repo, oid) {
                            refs.branch_tip_times.push((Arc::clone(&name), seconds));
                        }
                    }
                    refs.branch_tips.push((Arc::clone(&name), oid));
                }
                refs.remote_branches.push(name);
            }
        } else if let Some(name) = name.strip_prefix("refs/tags/") {
            let name: Arc<str> = Arc::from(name);
            // Prefer the pre-peeled commit OID stored in packed-refs before
            // opening the tag object on disk.
            let peeled_oid = reference
                .inner()
                .peeled
                .as_ref()
                .and_then(|id| oid_bytes(id.as_ref()))
                .or_else(|| {
                    let mut peeled = reference.clone();
                    peeled.peel_to_id().ok().and_then(|id| oid_bytes(&id))
                });
            if let Some(oid) = peeled_oid {
                refs.tag_tips.push((Arc::clone(&name), oid));
            }
            refs.tags.push(name);
        }
    }
    for names in [
        &mut refs.branches,
        &mut refs.remote_branches,
        &mut refs.tags,
    ] {
        names.sort_unstable();
        names.dedup();
    }
    refs.branch_tips.sort_unstable();
    refs.branch_tips.dedup();
    refs.branch_tip_times.sort_unstable();
    refs.branch_tip_times.dedup_by(|a, b| a.0 == b.0);
    refs.tag_tips.sort_unstable();
    refs.tag_tips.dedup();
    refs.branch_upstreams.sort_unstable();
    refs.branch_upstreams.dedup();
    Ok(refs)
}

pub(crate) fn remotes(repo: &gix::Repository) -> Vec<RemoteInfo> {
    let config = repo.config_snapshot();
    let mut list = repo
        .remote_names()
        .into_iter()
        .filter_map(|name| {
            let name_str = name.to_str().ok()?.to_owned();
            if name_str.is_empty() {
                return None;
            }
            let fetch_url = config
                .string_by("remote", Some(name.as_bstr()), "url")
                .map(|value| value.to_str_lossy().into_owned())
                .unwrap_or_default();
            let push_url = config
                .string_by("remote", Some(name.as_bstr()), "pushurl")
                .map(|value| value.to_str_lossy().into_owned())
                .filter(|value| !value.is_empty());
            Some(RemoteInfo {
                name: name_str,
                fetch_url,
                push_url,
            })
        })
        .collect::<Vec<_>>();
    list.sort_by(|left, right| left.name.cmp(&right.name));
    list.dedup_by(|left, right| left.name == right.name);
    list
}

fn reference_tip(reference: &gix::Reference<'_>) -> Option<[u8; 20]> {
    let target = reference.target();
    oid_bytes(target.try_id()?)
}

fn oid_bytes(id: &gix::oid) -> Option<[u8; 20]> {
    id.as_bytes().try_into().ok()
}

pub(super) fn stashes(
    repo: &gix::Repository,
    cli: &GitCli,
    dir: &std::path::Path,
) -> Result<Vec<StashInfo>, SnapshotError> {
    if repo.try_find_reference("refs/stash")?.is_none() {
        return Ok(Vec::new());
    }
    let reflog_path = repo.common_dir().join("logs").join("refs").join("stash");
    if let Ok(text) = std::fs::read_to_string(&reflog_path) {
        let mut parsed = Vec::new();
        for line in text.lines() {
            let Some((meta, subject)) = line.split_once('\t') else {
                continue;
            };
            let mut parts = meta.split_ascii_whitespace();
            let _old = parts.next();
            let Some(new_hex) = parts.next() else {
                continue;
            };
            if let Some(oid) = githunk_core::parse_oid(new_hex) {
                parsed.push((oid, subject.to_owned()));
            }
        }
        if !parsed.is_empty() {
            return Ok(parsed
                .into_iter()
                .rev()
                .enumerate()
                .map(|(idx, (oid, subject))| StashInfo {
                    oid,
                    reference: format!("stash@{{{idx}}}"),
                    subject,
                })
                .collect());
        }
    }
    let output = cli.output(dir, &["stash", "list", "--format=%H%x00%gd%x00%gs"], None)?;
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(text
        .lines()
        .filter_map(|line| {
            let (oid_hex, rest) = line.split_once('\0')?;
            let (reference, subject) = rest.split_once('\0')?;
            let oid = githunk_core::parse_oid(oid_hex.trim())?;
            Some(StashInfo {
                oid,
                reference: reference.to_owned(),
                subject: subject.to_owned(),
            })
        })
        .collect())
}

pub(super) fn branch_ahead_behind(
    repo: &gix::Repository,
    branch: &str,
    branch_tips: &[(Arc<str>, [u8; 20])],
    branch_upstreams: &[(Arc<str>, Arc<str>)],
) -> (usize, usize) {
    let Some((_, tracking)) = branch_upstreams
        .iter()
        .find(|(local, _)| local.as_ref() == branch)
    else {
        return (0, 0);
    };
    let Some(local_oid) = branch_tips
        .iter()
        .find(|(name, _)| name.as_ref() == branch)
        .map(|(_, oid)| *oid)
    else {
        return (0, 0);
    };
    let Some(upstream_oid) = branch_tips
        .iter()
        .find(|(name, _)| name.as_ref() == tracking.as_ref())
        .map(|(_, oid)| *oid)
    else {
        return (0, 0);
    };
    if local_oid == upstream_oid {
        return (0, 0);
    }
    let local_id = gix::ObjectId::from(local_oid);
    let upstream_id = gix::ObjectId::from(upstream_oid);
    let ahead = repo
        .rev_walk([local_id])
        .with_hidden([upstream_id])
        .all()
        .map(|walk| walk.filter(Result::is_ok).count())
        .unwrap_or(0);
    let behind = repo
        .rev_walk([upstream_id])
        .with_hidden([local_id])
        .all()
        .map(|walk| walk.filter(Result::is_ok).count())
        .unwrap_or(0);
    (ahead, behind)
}

const MAX_LOOSE_REF_STAT_ENTRIES: usize = 1_024;

pub(super) fn git_metadata_stamp(context: &RepoContext) -> Option<u64> {
    let mut hasher = DefaultHasher::new();
    hash_head_file(&context.git_dir.join("HEAD"), &mut hasher);
    if context.git_dir != context.common_dir {
        b"common_head".hash(&mut hasher);
        hash_head_file(&context.common_dir.join("HEAD"), &mut hasher);
    }
    for (tag, path) in [
        ("merge_head", context.git_dir.join("MERGE_HEAD")),
        ("cherry_pick_head", context.git_dir.join("CHERRY_PICK_HEAD")),
        ("revert_head", context.git_dir.join("REVERT_HEAD")),
        ("bisect_start", context.git_dir.join("BISECT_START")),
        ("rebase_merge", context.git_dir.join("rebase-merge")),
        ("rebase_apply", context.git_dir.join("rebase-apply")),
        ("config_wt", context.git_dir.join("config.worktree")),
        ("packed_refs", context.common_dir.join("packed-refs")),
        ("config", context.common_dir.join("config")),
        ("stash_ref", context.common_dir.join("refs/stash")),
        ("stash_log", context.common_dir.join("logs/refs/stash")),
        ("gitmodules", context.work_dir.join(".gitmodules")),
    ] {
        tag.hash(&mut hasher);
        hash_path_metadata(&path, &mut hasher);
    }
    hash_worktrees_metadata(&context.common_dir.join("worktrees"), &mut hasher);
    let mut remaining = MAX_LOOSE_REF_STAT_ENTRIES;
    for dir_name in ["heads", "remotes", "tags"] {
        dir_name.hash(&mut hasher);
        let root = context.common_dir.join("refs").join(dir_name);
        if !hash_loose_refs_dir(&root, &mut remaining, &mut hasher) {
            return None;
        }
    }
    Some(hasher.finish())
}

pub(super) fn load_local_refs_gix(
    repo: &gix::Repository,
) -> Result<LocalRefsSnapshot, SnapshotError> {
    let mut snapshot = LocalRefsSnapshot::default();
    let mut time_lookups = 0usize;
    for reference in repo.references()?.prefixed("refs/heads/")? {
        let reference = reference?;
        let Some(name) = reference.name().as_bstr().to_str().ok() else {
            continue;
        };
        let Some(name) = name.strip_prefix("refs/heads/") else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        let name: Arc<str> = Arc::from(name);
        if let Some(Ok(tracking)) =
            reference.remote_tracking_ref_name(gix::remote::Direction::Fetch)
            && let Some(short_tracking) = tracking
                .as_bstr()
                .strip_prefix(b"refs/remotes/")
                .and_then(|bytes| bytes.to_str().ok())
        {
            snapshot
                .branch_upstreams
                .push((Arc::clone(&name), Arc::from(short_tracking)));
        }
        if let Some(oid) = reference_tip(&reference) {
            if time_lookups < MAX_EAGER_BRANCH_TIP_TIME_LOOKUPS {
                time_lookups += 1;
                if let Some(seconds) = commit_time_seconds(repo, oid) {
                    snapshot.branch_tip_times.push((Arc::clone(&name), seconds));
                }
            }
            snapshot.branch_tips.push((Arc::clone(&name), oid));
        }
        snapshot.branches.push(name);
    }
    snapshot.branches.sort_unstable();
    snapshot.branches.dedup();
    snapshot.branch_tips.sort_unstable();
    snapshot.branch_tips.dedup();
    snapshot.branch_tip_times.sort_unstable();
    snapshot.branch_tip_times.dedup_by(|a, b| a.0 == b.0);
    snapshot.branch_upstreams.sort_unstable();
    snapshot.branch_upstreams.dedup();
    Ok(snapshot)
}

pub(super) fn load_remote_and_tag_refs_gix(
    repo: &gix::Repository,
) -> Result<RemoteAndTagRefsSnapshot, SnapshotError> {
    let mut snapshot = RemoteAndTagRefsSnapshot::default();
    let mut time_lookups = 0usize;
    let refs = repo.references()?;
    for reference in refs.prefixed("refs/remotes/")? {
        let reference = reference?;
        let Some(name) = reference.name().as_bstr().to_str().ok() else {
            continue;
        };
        let Some(name) = name.strip_prefix("refs/remotes/") else {
            continue;
        };
        if name.is_empty() || name.ends_with("/HEAD") {
            continue;
        }
        let name: Arc<str> = Arc::from(name);
        if let Some(oid) = reference_tip(&reference) {
            if time_lookups < MAX_EAGER_BRANCH_TIP_TIME_LOOKUPS {
                time_lookups += 1;
                if let Some(seconds) = commit_time_seconds(repo, oid) {
                    snapshot
                        .remote_branch_tip_times
                        .push((Arc::clone(&name), seconds));
                }
            }
            snapshot.remote_branch_tips.push((Arc::clone(&name), oid));
        }
        snapshot.remote_branches.push(name);
    }
    for reference in refs.prefixed("refs/tags/")? {
        let reference = reference?;
        let Some(name) = reference.name().as_bstr().to_str().ok() else {
            continue;
        };
        let Some(name) = name.strip_prefix("refs/tags/") else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        let name: Arc<str> = Arc::from(name);
        let peeled_oid = reference
            .inner()
            .peeled
            .as_ref()
            .and_then(|id| oid_bytes(id.as_ref()))
            .or_else(|| {
                let mut peeled = reference.clone();
                peeled.peel_to_id().ok().and_then(|id| oid_bytes(&id))
            });
        if let Some(oid) = peeled_oid {
            snapshot.tag_tips.push((Arc::clone(&name), oid));
        }
        snapshot.tags.push(name);
    }
    snapshot.remote_branches.sort_unstable();
    snapshot.remote_branches.dedup();
    snapshot.remote_branch_tips.sort_unstable();
    snapshot.remote_branch_tips.dedup();
    snapshot.remote_branch_tip_times.sort_unstable();
    snapshot.remote_branch_tip_times.dedup_by(|a, b| a.0 == b.0);
    snapshot.tags.sort_unstable();
    snapshot.tags.dedup();
    snapshot.tag_tips.sort_unstable();
    snapshot.tag_tips.dedup();
    Ok(snapshot)
}

pub(super) fn git_remote_and_tag_refs_stamp(context: &RepoContext) -> Option<u64> {
    let mut hasher = DefaultHasher::new();
    b"packed_refs".hash(&mut hasher);
    hash_path_metadata(&context.common_dir.join("packed-refs"), &mut hasher);
    let mut remaining = MAX_LOOSE_REF_STAT_ENTRIES;
    for dir_name in ["remotes", "tags"] {
        dir_name.hash(&mut hasher);
        let root = context.common_dir.join("refs").join(dir_name);
        if !hash_loose_refs_dir(&root, &mut remaining, &mut hasher) {
            return None;
        }
    }
    Some(hasher.finish())
}

pub(super) fn git_stamps(context: &RepoContext) -> (Option<u64>, Option<u64>) {
    let Some(meta_stamp) = git_metadata_stamp(context) else {
        return (None, None);
    };
    let mut hasher = DefaultHasher::new();
    meta_stamp.hash(&mut hasher);
    b"index".hash(&mut hasher);
    hash_path_metadata(&context.git_dir.join("index"), &mut hasher);
    (Some(hasher.finish()), Some(meta_stamp))
}

pub(super) fn git_index_and_metadata_stamp(context: &RepoContext) -> Option<u64> {
    git_stamps(context).0
}

fn hash_head_file(path: &std::path::Path, hasher: &mut DefaultHasher) {
    hash_path_metadata(path, hasher);
    if let Ok(meta) = std::fs::metadata(path)
        && meta.len() <= 256
        && let Ok(bytes) = std::fs::read(path)
    {
        bytes.hash(hasher);
    }
}

fn hash_path_metadata(path: &std::path::Path, hasher: &mut DefaultHasher) {
    match std::fs::metadata(path) {
        Ok(meta) => {
            true.hash(hasher);
            meta.len().hash(hasher);
            if let Ok(modified) = meta.modified()
                && let Ok(dur) = modified.duration_since(std::time::UNIX_EPOCH)
            {
                dur.as_secs().hash(hasher);
                dur.subsec_nanos().hash(hasher);
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                meta.ino().hash(hasher);
                meta.ctime().hash(hasher);
                meta.ctime_nsec().hash(hasher);
            }
        }
        Err(_) => {
            false.hash(hasher);
        }
    }
}

fn hash_worktrees_metadata(root: &std::path::Path, hasher: &mut DefaultHasher) {
    let Ok(entries) = std::fs::read_dir(root) else {
        false.hash(hasher);
        return;
    };
    true.hash(hasher);
    let mut names: Vec<std::ffi::OsString> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.file_name()))
        .collect();
    names.sort_unstable();
    for name in names {
        name.hash(hasher);
        let wt_dir = root.join(name);
        hash_head_file(&wt_dir.join("HEAD"), hasher);
        hash_path_metadata(&wt_dir.join("gitdir"), hasher);
    }
}

fn hash_loose_refs_dir(
    root: &std::path::Path,
    remaining: &mut usize,
    hasher: &mut DefaultHasher,
) -> bool {
    if !root.is_dir() {
        return true;
    }
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                stack.push(path);
            } else {
                if *remaining == 0 {
                    return false;
                }
                *remaining -= 1;
                let rel = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
                files.push((rel, path));
            }
        }
    }
    files.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    for (rel, path) in files {
        rel.hash(hasher);
        hash_path_metadata(&path, hasher);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunked_utf8_ref_names_do_not_corrupt_across_chunk_boundaries() {
        let payload =
            "refs/heads/功能-αβγ\t0123456789abcdef0123456789abcdef01234567\t\n".as_bytes();
        // Split right in the middle of multi-byte UTF-8 sequence for `功`
        let split = "refs/heads/".len() + 1;
        let mut pending = Vec::new();
        let mut snapshot = LocalRefsSnapshot::default();
        drain_complete_lines(&mut pending, &payload[..split], |line| {
            parse_local_ref_line(line, &mut snapshot);
        });
        assert!(snapshot.branches.is_empty());
        drain_complete_lines(&mut pending, &payload[split..], |line| {
            parse_local_ref_line(line, &mut snapshot);
        });
        assert_eq!(snapshot.branches.len(), 1);
        assert_eq!(snapshot.branches[0].as_ref(), "功能-αβγ");
        assert!(!snapshot.branches[0].contains('\u{FFFD}'));
    }

    #[test]
    fn parses_cli_branch_tip_timestamps_for_local_and_remote_refs() {
        let mut local = LocalRefsSnapshot::default();
        parse_local_ref_line(
            "refs/heads/feature/x\t0123456789abcdef0123456789abcdef01234567\torigin/feature/x\t1700000123",
            &mut local,
        );
        assert_eq!(local.branch_tip_times.len(), 1);
        assert_eq!(local.branch_tip_times[0].0.as_ref(), "feature/x");
        assert_eq!(local.branch_tip_times[0].1, 1700000123);

        let mut remote = RemoteAndTagRefsSnapshot::default();
        parse_remote_or_tag_ref_line(
            "refs/remotes/origin/main\t0123456789abcdef0123456789abcdef01234567\t\t1700000456",
            &mut remote,
        );
        assert_eq!(remote.remote_branch_tip_times.len(), 1);
        assert_eq!(remote.remote_branch_tip_times[0].0.as_ref(), "origin/main");
        assert_eq!(remote.remote_branch_tip_times[0].1, 1700000456);
    }

    #[test]
    fn collects_branch_tip_times_in_process_via_gix() {
        let dir = std::env::temp_dir().join(format!(
            "githunk-tip-times-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cli = GitCli::default();
        let run = |args: &[&str], env: &[(&str, &str)]| {
            let mut cmd = std::process::Command::new("git");
            cmd.current_dir(&dir).args(args);
            for (k, v) in env {
                cmd.env(k, v);
            }
            let out = cmd.output().expect("git command");
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
        };
        run(&["init", "-b", "main"], &[]);
        run(&["config", "user.name", "Tester"], &[]);
        run(&["config", "user.email", "tester@example.com"], &[]);
        std::fs::write(dir.join("a.txt"), "one").unwrap();
        run(&["add", "."], &[]);
        run(
            &["commit", "-m", "initial"],
            &[
                ("GIT_AUTHOR_DATE", "1700000100 +0000"),
                ("GIT_COMMITTER_DATE", "1700000100 +0000"),
            ],
        );
        run(&["checkout", "-b", "newer"], &[]);
        std::fs::write(dir.join("a.txt"), "two").unwrap();
        run(&["add", "."], &[]);
        run(
            &["commit", "-m", "newer"],
            &[
                ("GIT_AUTHOR_DATE", "1700000900 +0000"),
                ("GIT_COMMITTER_DATE", "1700000900 +0000"),
            ],
        );

        use crate::context::RepoContextExt;
        let context = RepoContext::open(&dir).unwrap();
        let local = load_local_refs(&context, &cli).unwrap();
        let map: std::collections::HashMap<&str, i64> = local
            .branch_tip_times
            .iter()
            .map(|(k, v)| (k.as_ref(), *v))
            .collect();
        assert_eq!(map.get("main").copied(), Some(1700000100));
        assert_eq!(map.get("newer").copied(), Some(1700000900));

        let repo = crate::open_repo_cached(&context.work_dir).unwrap();
        let all = sidebar_refs(&repo).unwrap();
        let all_map: std::collections::HashMap<&str, i64> = all
            .branch_tip_times
            .iter()
            .map(|(k, v)| (k.as_ref(), *v))
            .collect();
        assert_eq!(all_map.get("main").copied(), Some(1700000100));
        assert_eq!(all_map.get("newer").copied(), Some(1700000900));

        let _ = std::fs::remove_dir_all(&dir);
    }
}

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use githunk_core::diff_blobs_with_presence;
use githunk_core::diff_engine::skipped_file_diff;
use githunk_core::{
    CommitHistory, CommitInfo, CommitRefs, CommitSummary, CompactAuthor, CompactBody,
    CompactSubject, CompactTimestamp, FileChange, FileDiff, FileDiffData, RefInfo, RefKind,
    RemoteInfo, RepoBadgeStatus, RepoContext, RepoSnapshot, RepoWorktreeInfo, StashEntry,
    StashInfo, SubmoduleInfo, WorkbenchWorktreeEntry, compute_snapshot_refs_fingerprint, parse_oid,
    sidebar_fingerprint,
};

pub fn parse_oid_hex_str(hex: &str) -> Option<[u8; 20]> {
    parse_oid(hex.trim())
}

pub struct SplitRefs {
    pub head_branch: String,
    pub branches: Vec<Arc<str>>,
    pub remote_branches: Vec<Arc<str>>,
    pub tags: Vec<Arc<str>>,
    pub branch_tips: Vec<(Arc<str>, [u8; 20])>,
    pub remote_branch_tips: Vec<(Arc<str>, [u8; 20])>,
    pub tag_tips: Vec<(Arc<str>, [u8; 20])>,
    pub branch_upstreams: Vec<(Arc<str>, Arc<str>)>,
}

pub fn split_refs(refs: Vec<RefInfo>) -> SplitRefs {
    let mut head_branch = String::new();
    let mut branches = Vec::new();
    let mut remote_branches = Vec::new();
    let mut tags = Vec::new();
    let mut branch_tips = Vec::new();
    let mut remote_branch_tips = Vec::new();
    let mut tag_tips = Vec::new();
    let mut branch_upstreams = Vec::new();

    for r in refs {
        match r.kind {
            RefKind::LocalBranch => {
                let name: Arc<str> = Arc::from(r.name.as_str());
                if r.is_head {
                    head_branch = r.name.clone();
                }
                if let Some(oid) = parse_oid_hex_str(&r.target_oid) {
                    branch_tips.push((Arc::clone(&name), oid));
                }
                if let Some(upstream) = r.upstream {
                    branch_upstreams.push((Arc::clone(&name), Arc::from(upstream.as_str())));
                }
                branches.push(name);
            }
            RefKind::RemoteBranch => {
                let name: Arc<str> = Arc::from(r.name.as_str());
                if let Some(oid) = parse_oid_hex_str(&r.target_oid) {
                    remote_branch_tips.push((Arc::clone(&name), oid));
                }
                remote_branches.push(name);
            }
            RefKind::Tag => {
                let name: Arc<str> = Arc::from(r.name.as_str());
                if let Some(oid) = parse_oid_hex_str(&r.target_oid) {
                    tag_tips.push((Arc::clone(&name), oid));
                }
                tags.push(name);
            }
        }
    }

    if head_branch.is_empty() {
        head_branch = "HEAD".to_owned();
    }

    SplitRefs {
        head_branch,
        branches,
        remote_branches,
        tags,
        branch_tips,
        remote_branch_tips,
        tag_tips,
        branch_upstreams,
    }
}

pub fn build_remote_snapshot(
    context: RepoContext,
    head_hex: Option<String>,
    refs: Vec<RefInfo>,
    stashes: Vec<StashEntry>,
    worktrees: Vec<WorkbenchWorktreeEntry>,
    submodules: Vec<SubmoduleInfo>,
    changes: Vec<FileChange>,
) -> RepoSnapshot {
    let head = head_hex.as_deref().and_then(parse_oid_hex_str);
    let SplitRefs {
        head_branch: branch,
        branches,
        remote_branches,
        tags,
        mut branch_tips,
        remote_branch_tips,
        tag_tips,
        branch_upstreams,
    } = split_refs(refs);
    branch_tips.extend(remote_branch_tips);

    let stashes = stashes
        .into_iter()
        .map(|s| StashInfo {
            oid: parse_oid_hex_str(&s.oid).unwrap_or([0; 20]),
            reference: format!("stash@{{{}}}", s.index),
            subject: s.message,
        })
        .collect();

    let worktrees = worktrees
        .into_iter()
        .map(|wt| {
            let path = PathBuf::from(&wt.path);
            let is_current = githunk_util::path::paths_equivalent_lexical(&path, &context.work_dir);
            RepoWorktreeInfo {
                is_current,
                path,
                branch: wt.branch,
                is_main: wt.is_main,
                uncommitted_changes: 0,
                ahead: 0,
                behind: 0,
            }
        })
        .collect();

    let initialized_submodules = submodules
        .iter()
        .filter(|sub| sub.status != "uninitialized")
        .map(|sub| sub.path.clone())
        .collect();
    let submodules = submodules.into_iter().map(|sub| sub.path).collect();

    let mut seen_remotes = HashSet::new();
    let mut remotes = Vec::new();
    for remote_branch in &remote_branches {
        if let Some((remote_name, _)) = remote_branch.split_once('/')
            && !remote_name.is_empty()
            && seen_remotes.insert(remote_name.to_owned())
        {
            remotes.push(RemoteInfo {
                name: remote_name.to_owned(),
                fetch_url: String::new(),
                push_url: None,
            });
        }
    }

    let mut snapshot = RepoSnapshot {
        context,
        branch,
        head,
        merge_head: None,
        cherry_pick_head: None,
        revert_head: None,
        rebase_in_progress: false,
        bisect_in_progress: false,
        branches,
        remote_branches,
        tags,
        branch_tips,
        branch_tip_times: Vec::new(),
        tag_tips,
        branch_upstreams,
        remotes,
        remote_url: None,
        refs_fingerprint: 0,
        sidebar_fingerprint: 0,
        remote_and_tag_refs_stamp: None,
        stashes,
        worktrees,
        submodules,
        initialized_submodules,
        changes,
    };
    snapshot.refs_fingerprint = compute_snapshot_refs_fingerprint(&snapshot);
    snapshot.sidebar_fingerprint = sidebar_fingerprint(&snapshot);
    snapshot
}

pub fn build_commit_history(
    head: Option<[u8; 20]>,
    summaries: Vec<CommitSummary>,
    refs: &[RefInfo],
    limit: usize,
) -> CommitHistory {
    let mut refs_by_oid: HashMap<[u8; 20], Vec<String>> = HashMap::new();
    let mut has_symbolic_head = false;
    for r in refs {
        let Some(oid) = parse_oid_hex_str(&r.target_oid) else {
            continue;
        };
        let label = match r.kind {
            RefKind::LocalBranch => {
                if r.is_head {
                    has_symbolic_head = true;
                    format!("HEAD -> {}", r.name)
                } else {
                    format!("refs/heads/{}", r.name)
                }
            }
            RefKind::RemoteBranch => format!("refs/remotes/{}", r.name),
            RefKind::Tag => format!("tag: {}", r.name),
        };
        refs_by_oid.entry(oid).or_default().push(label);
    }
    if !has_symbolic_head && let Some(head_oid) = head {
        refs_by_oid
            .entry(head_oid)
            .or_default()
            .insert(0, "HEAD".to_owned());
    }

    let commits: Vec<CommitInfo> = summaries
        .into_iter()
        .map(|s| {
            let oid = parse_oid_hex_str(&s.oid).unwrap_or([0; 20]);
            let parents = s
                .parents
                .iter()
                .filter_map(|p| parse_oid_hex_str(p))
                .collect();
            let authored_at = chrono::DateTime::from_timestamp(s.timestamp, 0)
                .map(|dt| dt.to_rfc3339())
                .unwrap_or_default();
            let commit_refs = refs_by_oid
                .remove(&oid)
                .map(CommitRefs::from)
                .unwrap_or_default();
            CommitInfo {
                oid,
                parents,
                author: CompactAuthor::new(s.author_name, s.author_email),
                authored_at: CompactTimestamp::from(authored_at),
                subject: CompactSubject::from(s.subject),
                body: CompactBody::from(s.body),
                refs: commit_refs,
            }
        })
        .collect();
    let truncated = limit > 0 && commits.len() >= limit;
    CommitHistory {
        head,
        commits,
        truncated,
        timings: Default::default(),
    }
}

fn hash_file_diff(path: &Path, old: Option<&str>, new: Option<&str>, is_binary: bool) -> u64 {
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    old.hash(&mut hasher);
    new.hash(&mut hasher);
    is_binary.hash(&mut hasher);
    hasher.finish()
}

pub fn build_file_diff(data: FileDiffData) -> FileDiff {
    let path = PathBuf::from(&data.path);
    let fingerprint = hash_file_diff(
        &path,
        data.old_content.as_deref(),
        data.new_content.as_deref(),
        data.is_binary,
    );
    if data.is_binary {
        let skipped = skipped_file_diff(
            &path,
            0,
            true,
            data.old_content.is_none(),
            data.new_content.is_none(),
        );
        return FileDiff {
            path,
            old_path: None,
            rows: skipped.rows,
            patch: Arc::new(skipped.patch),
            full_patch: Arc::new(skipped.full_patch),
            added: 0,
            removed: 0,
            fingerprint,
            submodule: None,
            image: None,
            binary: None,
            markdown_preview: None,
            markdown_before: None,
            conflict_stages: None,
            encoding: githunk_core::TextEncoding::Utf8,
            raw_before: None,
            raw_after: None,
        };
    }

    match diff_blobs_with_presence(
        &path,
        data.old_content.as_deref().map(str::as_bytes),
        data.new_content.as_deref().map(str::as_bytes),
    ) {
        Ok(blob) => FileDiff {
            path,
            old_path: None,
            rows: blob.rows,
            patch: Arc::new(blob.patch),
            full_patch: Arc::new(blob.full_patch),
            added: blob.added,
            removed: blob.removed,
            fingerprint,
            submodule: None,
            image: None,
            binary: None,
            markdown_preview: None,
            markdown_before: None,
            conflict_stages: None,
            encoding: blob.encoding,
            raw_before: data
                .old_content
                .as_deref()
                .map(|s| Arc::new(s.as_bytes().to_vec())),
            raw_after: data
                .new_content
                .as_deref()
                .map(|s| Arc::new(s.as_bytes().to_vec())),
        },
        Err(_) => {
            let fallback = skipped_file_diff(&path, 0, false, false, false);
            FileDiff {
                path,
                old_path: None,
                rows: fallback.rows,
                patch: Arc::new(fallback.patch),
                full_patch: Arc::new(fallback.full_patch),
                added: 0,
                removed: 0,
                fingerprint,
                submodule: None,
                image: None,
                binary: None,
                markdown_preview: None,
                markdown_before: None,
                conflict_stages: None,
                encoding: githunk_core::TextEncoding::Utf8,
                raw_before: None,
                raw_after: None,
            }
        }
    }
}

pub fn build_repo_badge_status(
    context: &RepoContext,
    head_hex: Option<&str>,
    refs: &[RefInfo],
    changes: &[FileChange],
) -> RepoBadgeStatus {
    let head_ref = refs.iter().find(|r| r.is_head);
    let branch = head_ref.map(|r| r.name.clone());
    let detached_short_oid = if branch.is_none() {
        head_hex
            .map(str::trim)
            .filter(|hex| !hex.is_empty())
            .map(|hex| hex.chars().take(7).collect())
    } else {
        None
    };

    let mut staged = 0usize;
    let mut unstaged = 0usize;
    let mut untracked = 0usize;
    let mut conflicted = 0usize;
    for change in changes {
        if change.is_conflict() {
            conflicted += 1;
            continue;
        }
        if change.is_untracked() {
            untracked += 1;
            continue;
        }
        if change.staged.is_some() {
            staged += 1;
        }
        if change.unstaged.is_some() {
            unstaged += 1;
        }
    }

    RepoBadgeStatus {
        missing: false,
        branch,
        detached_short_oid,
        is_unborn: head_hex.is_none(),
        is_linked_worktree: context.git_dir != context.common_dir,
        operation: None,
        has_upstream: head_ref.is_some_and(|r| r.upstream.is_some()),
        ahead: head_ref.map_or(0, |r| r.ahead as usize),
        behind: head_ref.map_or(0, |r| r.behind as usize),
        staged,
        unstaged,
        untracked,
        conflicted,
    }
}

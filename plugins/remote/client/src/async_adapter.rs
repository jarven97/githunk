use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use githunk_backend::{
    AsyncRepoAdvancedService, AsyncRepoReadService, AsyncRepoWatchService, AsyncRepoWriteService,
    BackendError, BoxFuture, DemoRepoBackend, GitBackendCapabilities, GitUserIdentity,
    NoopRepoWatchService, RepoBackend, RepoServiceBundle, WatchSubscription,
};
use githunk_executor::CancellationToken;
use githunk_git_types::{
    BatchPullOutcome, BatchPullStrategy, BisectMark, BisectStatus, CommitHistory, CommitInfo,
    CommitLineStats, CommitPair, CommitPatchKind, CommitRefs, CompactAuthor, CompactBody,
    CompactSubject, CompactTimestamp, ConflictStages, FileBlame, FileChange, FileDiff,
    FileDiffData, FileHistoryEntry, HistoryVisibility, LocalRefsSnapshot, PullMode,
    RangeAuthorSummary, RebasePlanItem, RefInfo, RefKind, ReflogEntry, RemoteAndTagRefsSnapshot,
    RemoteInfo, RepoBadgeStatus, RepoContext, RepoFilePreview, RepoOrigin, RepoSnapshot,
    RepoSummary, RepoTargetKind, RepoWorktreeInfo, ResetMode, ResolvedRepoTarget, Rewrite,
    SnapshotRefreshTimings, StashEntry, StashInfo, SubmoduleConflictResolution, SubmoduleInfo,
    WatchScope, WorkbenchWorktreeEntry, compute_snapshot_refs_fingerprint, oid_hex, parse_oid,
    sidebar_fingerprint,
};
use githunk_plugin_remote_proto::convert::{
    commit_history_from_wire, conflict_stages_from_wire, file_change_from_wire,
    history_visibility_to_wire, line_stats_from_wire, pull_mode_to_wire, reflog_entry_from_wire,
    repo_context_from_wire, repo_context_to_wire, repo_summary_from_wire, reset_mode_to_wire,
};
use githunk_plugin_remote_proto::{RpcRequest, RpcResponse, decode_payload, encode_payload};
use githunk_plugin_review_ledger::{
    AsyncReviewStore, BranchReviewBookmark, ReviewQuery, ReviewRecord, ReviewStoreStats,
    ReviewTarget,
};
use githunk_review_model::diff_blobs_with_presence;
use githunk_review_model::diff_engine::skipped_file_diff;

#[cfg(not(target_family = "wasm"))]
use {
    crate::RemoteClient,
    githunk_backend::{AsyncActivityBackend, AsyncDeliveryRunner},
    githunk_executor::{GitExecutor, GitExecutorPool},
    githunk_git_types::{
        ActivityBranchScope, ActivityCommitDetail, ActivityRepoEntry, IncrementalHeaderScanOutcome,
    },
};

pub fn parse_oid_hex_str(hex: &str) -> Option<[u8; 20]> {
    parse_oid(hex.trim())
}

struct SplitRefs {
    head_branch: String,
    branches: Vec<Arc<str>>,
    remote_branches: Vec<Arc<str>>,
    tags: Vec<Arc<str>>,
    branch_tips: Vec<(Arc<str>, [u8; 20])>,
    tag_tips: Vec<(Arc<str>, [u8; 20])>,
    branch_upstreams: Vec<(Arc<str>, Arc<str>)>,
}

fn split_refs(refs: Vec<RefInfo>) -> SplitRefs {
    let mut head_branch = String::new();
    let mut branches = Vec::new();
    let mut remote_branches = Vec::new();
    let mut tags = Vec::new();
    let mut branch_tips = Vec::new();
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
                    branch_tips.push((Arc::clone(&name), oid));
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
        branch_tips,
        tag_tips,
        branch_upstreams,
    } = split_refs(refs);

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
            RepoWorktreeInfo {
                is_current: path == context.work_dir,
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
    summaries: Vec<githunk_git_types::CommitSummary>,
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
            markdown_preview: None,
            markdown_before: None,
            conflict_stages: None,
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
            markdown_preview: None,
            markdown_before: None,
            conflict_stages: None,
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
                markdown_preview: None,
                markdown_before: None,
                conflict_stages: None,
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

/// Transport-agnostic asynchronous RPC invoker shared by Native (SSH/UDS) and
/// Web (WebSocket) `AsyncRepo*Service` implementations.
pub trait AsyncRpcCaller: Clone + 'static {
    fn call(&self, request: RpcRequest) -> BoxFuture<'static, Result<RpcResponse, BackendError>>;

    fn subscribe_watch(
        &self,
        _paths: Vec<PathBuf>,
    ) -> BoxFuture<'static, Result<WatchSubscription, BackendError>> {
        Box::pin(async { Ok(WatchSubscription::empty()) })
    }
}

fn encode_rpc_payload<T: serde::Serialize>(val: &T) -> Result<Vec<u8>, BackendError> {
    encode_payload(val)
        .map_err(|e| BackendError::Transport(format!("encode rpc payload failed: {e}")))
}

fn decode_rpc_payload<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    label: &str,
) -> Result<T, BackendError> {
    decode_payload(bytes)
        .map_err(|e| BackendError::Transport(format!("decode {label} failed: {e}")))
}

fn encode_rpc_json<T: serde::Serialize>(val: &T) -> Result<String, BackendError> {
    serde_json::to_string(val)
        .map_err(|e| BackendError::Transport(format!("encode rpc json failed: {e}")))
}

fn decode_rpc_json<T: serde::de::DeserializeOwned>(
    raw: &str,
    label: &str,
) -> Result<T, BackendError> {
    serde_json::from_str(raw)
        .map_err(|e| BackendError::Transport(format!("decode {label} json failed: {e}")))
}

fn rpc_command_log_info(request: &RpcRequest) -> Option<(PathBuf, String)> {
    match request {
        RpcRequest::ListChanges { repo_path } => Some((PathBuf::from(repo_path), "status".into())),
        RpcRequest::HeadHex { repo_path } => {
            Some((PathBuf::from(repo_path), "rev-parse HEAD".into()))
        }
        RpcRequest::ListRefs { repo_path } => {
            Some((PathBuf::from(repo_path), "for-each-ref".into()))
        }
        RpcRequest::ListStashes { repo_path } => {
            Some((PathBuf::from(repo_path), "stash list".into()))
        }
        RpcRequest::ListWorktrees { repo_path } => {
            Some((PathBuf::from(repo_path), "worktree list".into()))
        }
        RpcRequest::ListSubmodules { repo_path } => {
            Some((PathBuf::from(repo_path), "submodule status".into()))
        }
        RpcRequest::ListCommits { repo_path, limit } => {
            Some((PathBuf::from(repo_path), format!("log --all -n{limit}")))
        }
        RpcRequest::LoadHistory {
            repo_path, limit, ..
        } => {
            let args = match limit {
                Some(n) => format!("log --all -n{n}"),
                None => "log --all".into(),
            };
            Some((PathBuf::from(repo_path), args))
        }
        RpcRequest::ListReflog { repo_path, limit } => {
            Some((PathBuf::from(repo_path), format!("reflog -n {limit}")))
        }
        RpcRequest::CommitChanges { repo_path, oid } => {
            Some((PathBuf::from(repo_path), format!("diff-tree --root {oid}")))
        }
        RpcRequest::CommitPairChanges {
            repo_path,
            base_oid,
            target_oid,
        } => Some((
            PathBuf::from(repo_path),
            format!("diff --name-status {base_oid} {target_oid}"),
        )),
        RpcRequest::BatchFileDiffs { repo_path, targets } => Some((
            PathBuf::from(repo_path),
            format!("diff ({} file(s))", targets.len()),
        )),
        RpcRequest::ConflictStages {
            repo_path,
            relative_path,
        } => Some((
            PathBuf::from(repo_path),
            format!("show conflict stages -- {relative_path}"),
        )),
        RpcRequest::StageFile {
            repo_path,
            relative_path,
        } => Some((PathBuf::from(repo_path), format!("add -- {relative_path}"))),
        RpcRequest::UnstageFile {
            repo_path,
            relative_path,
        } => Some((
            PathBuf::from(repo_path),
            format!("reset HEAD -- {relative_path}"),
        )),
        RpcRequest::DiscardFile {
            repo_path,
            relative_path,
        } => Some((
            PathBuf::from(repo_path),
            format!("checkout -- {relative_path}"),
        )),
        RpcRequest::StageAll { repo_path } => Some((PathBuf::from(repo_path), "add -A".into())),
        RpcRequest::UnstageAll { repo_path } => {
            Some((PathBuf::from(repo_path), "reset HEAD".into()))
        }
        RpcRequest::DiscardAll { repo_path } => {
            Some((PathBuf::from(repo_path), "checkout -- .".into()))
        }
        RpcRequest::StagePatch { repo_path, .. } => {
            Some((PathBuf::from(repo_path), "apply --cached".into()))
        }
        RpcRequest::UnstagePatch { repo_path, .. } => {
            Some((PathBuf::from(repo_path), "apply --cached -R".into()))
        }
        RpcRequest::DiscardPatch { repo_path, .. } => {
            Some((PathBuf::from(repo_path), "apply -R".into()))
        }
        RpcRequest::CheckoutRef {
            repo_path,
            ref_name,
        } => Some((PathBuf::from(repo_path), format!("checkout {ref_name}"))),
        RpcRequest::Commit { repo_path, .. } => Some((PathBuf::from(repo_path), "commit".into())),
        RpcRequest::CommitWithOptions {
            repo_path,
            no_verify,
            amend,
            ..
        } => {
            let mut args = String::from("commit");
            if *amend {
                args.push_str(" --amend");
            }
            if *no_verify {
                args.push_str(" --no-verify");
            }
            Some((PathBuf::from(repo_path), args))
        }
        RpcRequest::Fetch { repo_path } => Some((PathBuf::from(repo_path), "fetch --all".into())),
        RpcRequest::FetchBackground { repo_path, .. } => {
            Some((PathBuf::from(repo_path), "fetch --all (background)".into()))
        }
        RpcRequest::Pull { repo_path } => Some((PathBuf::from(repo_path), "pull".into())),
        RpcRequest::PullWithMode { repo_path, mode } => {
            Some((PathBuf::from(repo_path), format!("pull ({mode:?})")))
        }
        RpcRequest::Push { repo_path } => Some((PathBuf::from(repo_path), "push".into())),
        RpcRequest::PushForce { repo_path } => {
            Some((PathBuf::from(repo_path), "push --force-with-lease".into()))
        }
        RpcRequest::CreateBranch {
            repo_path,
            name,
            checkout,
            ..
        } => {
            let cmd = if *checkout {
                format!("checkout -b {name}")
            } else {
                format!("branch {name}")
            };
            Some((PathBuf::from(repo_path), cmd))
        }
        RpcRequest::DeleteBranch { repo_path, name } => {
            Some((PathBuf::from(repo_path), format!("branch -d {name}")))
        }
        RpcRequest::RenameBranch {
            repo_path,
            from,
            to,
        } => Some((PathBuf::from(repo_path), format!("branch -m {from} {to}"))),
        RpcRequest::CreateTag {
            repo_path, name, ..
        } => Some((PathBuf::from(repo_path), format!("tag {name}"))),
        RpcRequest::DeleteTag { repo_path, name } => {
            Some((PathBuf::from(repo_path), format!("tag -d {name}")))
        }
        RpcRequest::StashPush { repo_path, .. } => {
            Some((PathBuf::from(repo_path), "stash push".into()))
        }
        RpcRequest::StashPop {
            repo_path,
            reference,
        } => Some((
            PathBuf::from(repo_path),
            match reference {
                Some(r) => format!("stash pop {r}"),
                None => "stash pop".into(),
            },
        )),
        RpcRequest::StashApply {
            repo_path,
            reference,
        } => Some((PathBuf::from(repo_path), format!("stash apply {reference}"))),
        RpcRequest::StashDrop {
            repo_path,
            reference,
        } => Some((PathBuf::from(repo_path), format!("stash drop {reference}"))),
        RpcRequest::MergeBranch { repo_path, branch } => {
            Some((PathBuf::from(repo_path), format!("merge {branch}")))
        }
        RpcRequest::RebaseOnto { repo_path, target } => {
            Some((PathBuf::from(repo_path), format!("rebase {target}")))
        }
        RpcRequest::CherryPick { repo_path, oid } => {
            Some((PathBuf::from(repo_path), format!("cherry-pick {oid}")))
        }
        RpcRequest::RevertCommit { repo_path, oid } => {
            Some((PathBuf::from(repo_path), format!("revert {oid}")))
        }
        RpcRequest::ResetCommit {
            repo_path,
            oid,
            mode,
        } => Some((PathBuf::from(repo_path), format!("reset --{mode:?} {oid}"))),
        RpcRequest::WriteResolvedFile {
            repo_path,
            relative_path,
            ..
        } => Some((
            PathBuf::from(repo_path),
            format!("add (resolved) -- {relative_path}"),
        )),
        _ => None,
    }
}

async fn call_logged<C: AsyncRpcCaller>(
    caller: &C,
    request: RpcRequest,
) -> Result<RpcResponse, BackendError> {
    let log_info = rpc_command_log_info(&request);
    let started = web_time::Instant::now();
    let result = caller.call(request).await;
    if let Some((dir, args)) = log_info {
        let elapsed = started.elapsed().as_millis();
        match &result {
            Ok(_) => {
                githunk_logger::oplog::record_command(&dir, "git", &args, elapsed, true, "", "")
            }
            Err(err) => {
                let msg = err.to_string();
                githunk_logger::oplog::record_command(&dir, "git", &args, elapsed, false, "", &msg);
            }
        }
    }
    result
}

fn unexpected_rpc_response(expected: &str, got: RpcResponse) -> BackendError {
    BackendError::Transport(format!("expected {expected} response, got {got:?}"))
}

async fn rpc_open_repo<C: AsyncRpcCaller>(
    caller: &C,
    path: String,
) -> Result<RepoContext, BackendError> {
    match call_logged(caller, RpcRequest::OpenRepo { path }).await? {
        RpcResponse::RepoOpened(ctx) => Ok(repo_context_from_wire(&ctx)),
        other => Err(unexpected_rpc_response("RepoOpened", other)),
    }
}

async fn rpc_head_hex<C: AsyncRpcCaller>(
    caller: &C,
    repo_path: String,
) -> Result<Option<String>, BackendError> {
    match call_logged(caller, RpcRequest::HeadHex { repo_path }).await? {
        RpcResponse::HeadHex(hex) => Ok(hex),
        other => Err(unexpected_rpc_response("HeadHex", other)),
    }
}

async fn rpc_load_history<C: AsyncRpcCaller>(
    caller: &C,
    repo_path: String,
    known_head: Option<[u8; 20]>,
    limit: Option<usize>,
    visibility: HistoryVisibility,
    first_page_fast: bool,
) -> Result<CommitHistory, BackendError> {
    let limit_u32 = limit.map(|n| u32::try_from(n).unwrap_or(u32::MAX));
    match call_logged(
        caller,
        RpcRequest::LoadHistory {
            repo_path,
            known_head,
            limit: limit_u32,
            visibility: history_visibility_to_wire(&visibility),
            first_page_fast,
        },
    )
    .await?
    {
        RpcResponse::CommitHistory(history) => Ok(commit_history_from_wire(history)),
        other => Err(unexpected_rpc_response("CommitHistory", other)),
    }
}

/// Unified asynchronous RPC Git service shared between Native (SSH/UDS) and
/// Web (WebSocket) transports.
#[derive(Clone)]
pub struct RpcAsyncGitService<C: AsyncRpcCaller> {
    origin: RepoOrigin,
    caller: C,
    capabilities: GitBackendCapabilities,
}

impl<C: AsyncRpcCaller> RpcAsyncGitService<C> {
    pub fn into_bundle(self: Rc<Self>) -> Rc<RepoServiceBundle> {
        Rc::new(RepoServiceBundle {
            origin: self.origin.clone(),
            capabilities: self.capabilities,
            read: Rc::clone(&self) as Rc<dyn AsyncRepoReadService>,
            write: Rc::clone(&self) as Rc<dyn AsyncRepoWriteService>,
            advanced: Rc::clone(&self) as Rc<dyn AsyncRepoAdvancedService>,
            watch: self as Rc<dyn AsyncRepoWatchService>,
        })
    }

    fn ensure_writable<T: 'static>(&self) -> Option<BoxFuture<'static, Result<T, BackendError>>> {
        if self.capabilities.is_readonly {
            Some(Box::pin(async {
                Err(BackendError::Unsupported(
                    "remote repository is read-only".to_owned(),
                ))
            }))
        } else {
            None
        }
    }

    fn call_unit(&self, request: RpcRequest) -> BoxFuture<'static, Result<(), BackendError>> {
        if let Some(err) = self.ensure_writable() {
            return err;
        }
        let caller = self.caller.clone();
        Box::pin(async move {
            match call_logged(&caller, request).await? {
                RpcResponse::Unit => Ok(()),
                other => Err(unexpected_rpc_response("Unit", other)),
            }
        })
    }

    fn call_bytes<T: serde::de::DeserializeOwned + 'static>(
        &self,
        request: RpcRequest,
        label: &'static str,
    ) -> BoxFuture<'static, Result<T, BackendError>> {
        let caller = self.caller.clone();
        Box::pin(async move {
            match call_logged(&caller, request).await? {
                RpcResponse::Bytes(bytes) => decode_rpc_payload(&bytes, label),
                other => Err(unexpected_rpc_response("Bytes", other)),
            }
        })
    }

    fn call_write_bytes<T: serde::de::DeserializeOwned + 'static>(
        &self,
        request: RpcRequest,
        label: &'static str,
    ) -> BoxFuture<'static, Result<T, BackendError>> {
        if let Some(err) = self.ensure_writable() {
            return err;
        }
        self.call_bytes(request, label)
    }

    fn call_bool(&self, request: RpcRequest) -> BoxFuture<'static, Result<bool, BackendError>> {
        let caller = self.caller.clone();
        Box::pin(async move {
            match call_logged(&caller, request).await? {
                RpcResponse::Bool(v) => Ok(v),
                other => Err(unexpected_rpc_response("Bool", other)),
            }
        })
    }

    fn call_optional_text(
        &self,
        request: RpcRequest,
    ) -> BoxFuture<'static, Result<Option<String>, BackendError>> {
        let caller = self.caller.clone();
        Box::pin(async move {
            match call_logged(&caller, request).await? {
                RpcResponse::OptionalText(v) => Ok(v),
                other => Err(unexpected_rpc_response("OptionalText", other)),
            }
        })
    }

    fn call_optional_u64(
        &self,
        request: RpcRequest,
    ) -> BoxFuture<'static, Result<Option<u64>, BackendError>> {
        let caller = self.caller.clone();
        Box::pin(async move {
            match call_logged(&caller, request).await? {
                RpcResponse::OptionalU64(v) => Ok(v),
                other => Err(unexpected_rpc_response("OptionalU64", other)),
            }
        })
    }

    fn call_optional_oid(
        &self,
        request: RpcRequest,
    ) -> BoxFuture<'static, Result<Option<[u8; 20]>, BackendError>> {
        let caller = self.caller.clone();
        Box::pin(async move {
            match call_logged(&caller, request).await? {
                RpcResponse::OptionalOid(v) => Ok(v),
                other => Err(unexpected_rpc_response("OptionalOid", other)),
            }
        })
    }

    fn call_text(&self, request: RpcRequest) -> BoxFuture<'static, Result<String, BackendError>> {
        let caller = self.caller.clone();
        Box::pin(async move {
            match call_logged(&caller, request).await? {
                RpcResponse::Text(v) => Ok(v),
                other => Err(unexpected_rpc_response("Text", other)),
            }
        })
    }

    fn call_write_text(
        &self,
        request: RpcRequest,
    ) -> BoxFuture<'static, Result<String, BackendError>> {
        if let Some(err) = self.ensure_writable() {
            return err;
        }
        self.call_text(request)
    }

    fn call_paths(
        &self,
        request: RpcRequest,
    ) -> BoxFuture<'static, Result<Vec<PathBuf>, BackendError>> {
        let caller = self.caller.clone();
        Box::pin(async move {
            match call_logged(&caller, request).await? {
                RpcResponse::Paths(paths) => Ok(paths.into_iter().map(PathBuf::from).collect()),
                other => Err(unexpected_rpc_response("Paths", other)),
            }
        })
    }
}

impl<C: AsyncRpcCaller> AsyncRepoWatchService for RpcAsyncGitService<C> {
    fn subscribe(
        &self,
        paths: Vec<PathBuf>,
    ) -> BoxFuture<'_, Result<WatchSubscription, BackendError>> {
        self.caller.subscribe_watch(paths)
    }
}

impl<C: AsyncRpcCaller> AsyncRepoReadService for RpcAsyncGitService<C> {
    fn discover_repos(&self) -> BoxFuture<'_, Result<Vec<RepoSummary>, BackendError>> {
        let caller = self.caller.clone();
        Box::pin(async move {
            match caller.call(RpcRequest::DiscoverRepos).await? {
                RpcResponse::DiscoveredRepos(repos) => {
                    Ok(repos.into_iter().map(repo_summary_from_wire).collect())
                }
                other => Err(unexpected_rpc_response("DiscoveredRepos", other)),
            }
        })
    }

    fn discover_workspace_repositories(
        &self,
        root: PathBuf,
    ) -> BoxFuture<'_, Result<Vec<PathBuf>, BackendError>> {
        self.call_paths(RpcRequest::DiscoverWorkspaceRepos {
            root: root.to_string_lossy().into_owned(),
        })
    }

    fn resolve_repository_target(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<ResolvedRepoTarget, BackendError>> {
        self.call_bytes(
            RpcRequest::ResolveRepoTarget {
                path: path.to_string_lossy().into_owned(),
            },
            "ResolvedRepoTarget",
        )
    }

    fn open_repo_context(&self, path: PathBuf) -> BoxFuture<'_, Result<RepoContext, BackendError>> {
        let caller = self.caller.clone();
        let path_str = path.to_string_lossy().into_owned();
        Box::pin(async move { rpc_open_repo(&caller, path_str).await })
    }

    fn load_snapshot_head_only(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoSnapshot, BackendError>> {
        self.call_bytes(
            RpcRequest::LoadSnapshotHeadOnly {
                path: path.to_string_lossy().into_owned(),
            },
            "RepoSnapshot",
        )
    }

    fn load_local_refs(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<LocalRefsSnapshot, BackendError>> {
        self.call_bytes(
            RpcRequest::LoadLocalRefs {
                context: repo_context_to_wire(&context),
            },
            "LocalRefsSnapshot",
        )
    }

    fn load_remote_and_tag_refs(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<RemoteAndTagRefsSnapshot, BackendError>> {
        self.call_bytes(
            RpcRequest::LoadRemoteAndTagRefs {
                context: repo_context_to_wire(&context),
            },
            "RemoteAndTagRefsSnapshot",
        )
    }

    fn load_working_tree_snapshot(
        &self,
        snapshot: RepoSnapshot,
        scan_other_worktrees: bool,
    ) -> BoxFuture<'_, Result<RepoSnapshot, BackendError>> {
        match encode_rpc_payload(&snapshot) {
            Ok(snapshot_bytes) => self.call_bytes(
                RpcRequest::LoadWorkingTreeSnapshot {
                    snapshot_bytes,
                    scan_other_worktrees,
                },
                "RepoSnapshot",
            ),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn load_snapshot_with_parents(
        &self,
        path: PathBuf,
        parent_stack: Vec<PathBuf>,
    ) -> BoxFuture<'_, Result<(RepoSnapshot, SnapshotRefreshTimings), BackendError>> {
        self.call_bytes(
            RpcRequest::LoadSnapshotWithParents {
                path: path.to_string_lossy().into_owned(),
                parent_stack: parent_stack
                    .into_iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect(),
            },
            "RepoSnapshotWithTimings",
        )
    }

    fn refresh_snapshot_scoped(
        &self,
        previous: RepoSnapshot,
        scope: WatchScope,
        scan_other_worktrees: bool,
    ) -> BoxFuture<'_, Result<(RepoSnapshot, SnapshotRefreshTimings), BackendError>> {
        match encode_rpc_payload(&previous) {
            Ok(previous_bytes) => self.call_bytes(
                RpcRequest::RefreshSnapshotScoped {
                    previous_bytes,
                    scope_bits: scope.bits(),
                    scan_other_worktrees,
                },
                "RepoSnapshotWithTimings",
            ),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn git_metadata_stamp(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<u64>, BackendError>> {
        self.call_optional_u64(RpcRequest::GitMetadataStamp {
            context: repo_context_to_wire(&context),
        })
    }

    fn git_index_and_metadata_stamp(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<u64>, BackendError>> {
        self.call_optional_u64(RpcRequest::GitIndexAndMetadataStamp {
            context: repo_context_to_wire(&context),
        })
    }

    fn inspect_repo_badge_status(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoBadgeStatus, BackendError>> {
        self.call_bytes(
            RpcRequest::InspectRepoBadgeStatus {
                path: path.to_string_lossy().into_owned(),
            },
            "RepoBadgeStatus",
        )
    }

    fn load_history_first_page_fast(
        &self,
        context: RepoContext,
        head: [u8; 20],
        limit: usize,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        Box::pin(async move {
            rpc_load_history(
                &caller,
                repo_path,
                Some(head),
                Some(limit),
                visibility,
                true,
            )
            .await
        })
    }

    fn load_history_page_with_visibility(
        &self,
        context: RepoContext,
        limit: usize,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        Box::pin(async move {
            rpc_load_history(&caller, repo_path, None, Some(limit), visibility, false).await
        })
    }

    fn load_history_with_visibility(
        &self,
        context: RepoContext,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        Box::pin(async move {
            rpc_load_history(&caller, repo_path, None, None, visibility, false).await
        })
    }

    fn load_history_at_head_with_visibility(
        &self,
        context: RepoContext,
        head: [u8; 20],
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        Box::pin(async move {
            rpc_load_history(&caller, repo_path, Some(head), None, visibility, false).await
        })
    }

    fn load_history_page_at_head(
        &self,
        context: RepoContext,
        head: [u8; 20],
        limit: usize,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        Box::pin(async move {
            rpc_load_history(
                &caller,
                repo_path,
                Some(head),
                Some(limit),
                visibility,
                false,
            )
            .await
        })
    }

    fn load_commit_files(
        &self,
        context: RepoContext,
        oid: [u8; 20],
    ) -> BoxFuture<'_, Result<Vec<FileChange>, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        let oid_str = oid_hex(&oid);
        Box::pin(async move {
            match call_logged(
                &caller,
                RpcRequest::CommitChanges {
                    repo_path,
                    oid: oid_str,
                },
            )
            .await?
            {
                RpcResponse::Changes(list) => {
                    Ok(list.into_iter().map(file_change_from_wire).collect())
                }
                other => Err(unexpected_rpc_response("Changes", other)),
            }
        })
    }

    fn load_commit_pair_files(
        &self,
        context: RepoContext,
        pair: CommitPair,
    ) -> BoxFuture<'_, Result<Vec<FileChange>, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        let base_oid = oid_hex(&pair.base);
        let target_oid = oid_hex(&pair.target);
        Box::pin(async move {
            match call_logged(
                &caller,
                RpcRequest::CommitPairChanges {
                    repo_path,
                    base_oid,
                    target_oid,
                },
            )
            .await?
            {
                RpcResponse::Changes(list) => {
                    Ok(list.into_iter().map(file_change_from_wire).collect())
                }
                other => Err(unexpected_rpc_response("Changes", other)),
            }
        })
    }

    fn commit_worktree_files(
        &self,
        context: RepoContext,
        oid: [u8; 20],
    ) -> BoxFuture<'_, Result<Vec<FileChange>, BackendError>> {
        self.call_bytes(
            RpcRequest::CommitWorktreeFiles {
                context: repo_context_to_wire(&context),
                oid,
            },
            "Vec<FileChange>",
        )
    }

    fn load_commit_patch(
        &self,
        context: RepoContext,
        oid: [u8; 20],
        kind: CommitPatchKind,
    ) -> BoxFuture<'_, Result<String, BackendError>> {
        match encode_rpc_payload(&kind) {
            Ok(kind_bytes) => self.call_text(RpcRequest::LoadCommitPatch {
                context: repo_context_to_wire(&context),
                oid,
                kind_bytes,
            }),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn load_commit_body(
        &self,
        context: RepoContext,
        oid: [u8; 20],
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        self.call_optional_text(RpcRequest::LoadCommitBody {
            context: repo_context_to_wire(&context),
            oid,
        })
    }

    fn load_worktree_file_diffs(
        &self,
        context: RepoContext,
        changes: Vec<FileChange>,
        staged: bool,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        if changes.is_empty() {
            return Box::pin(async { Ok(Vec::new()) });
        }
        match encode_rpc_payload(&changes) {
            Ok(changes_bytes) => self.call_bytes(
                RpcRequest::LoadWorktreeFileDiffs {
                    context: repo_context_to_wire(&context),
                    changes_bytes,
                    staged,
                },
                "Vec<FileDiff>",
            ),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn load_commit_file_diffs(
        &self,
        context: RepoContext,
        oid: [u8; 20],
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        if changes.is_empty() {
            return Box::pin(async { Ok(Vec::new()) });
        }
        match encode_rpc_payload(&changes) {
            Ok(changes_bytes) => self.call_bytes(
                RpcRequest::LoadCommitFileDiffs {
                    context: repo_context_to_wire(&context),
                    oid,
                    changes_bytes,
                },
                "Vec<FileDiff>",
            ),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn load_commit_pair_file_diffs(
        &self,
        context: RepoContext,
        pair: CommitPair,
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        if changes.is_empty() {
            return Box::pin(async { Ok(Vec::new()) });
        }
        match encode_rpc_payload(&changes) {
            Ok(changes_bytes) => self.call_bytes(
                RpcRequest::LoadCommitPairFileDiffs {
                    context: repo_context_to_wire(&context),
                    base_oid: pair.base,
                    target_oid: pair.target,
                    changes_bytes,
                },
                "Vec<FileDiff>",
            ),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn load_commit_worktree_file_diffs(
        &self,
        context: RepoContext,
        oid: [u8; 20],
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        if changes.is_empty() {
            return Box::pin(async { Ok(Vec::new()) });
        }
        match encode_rpc_payload(&changes) {
            Ok(changes_bytes) => self.call_bytes(
                RpcRequest::LoadCommitWorktreeFileDiffs {
                    context: repo_context_to_wire(&context),
                    oid,
                    changes_bytes,
                },
                "Vec<FileDiff>",
            ),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn load_submodule_conflict_diff(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<Option<FileDiff>, BackendError>> {
        self.call_bytes(
            RpcRequest::LoadSubmoduleConflictDiff {
                context: repo_context_to_wire(&context),
                relative_path: path.to_string_lossy().into_owned(),
            },
            "Option<FileDiff>",
        )
    }

    fn load_conflict_stages(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<ConflictStages, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        let relative_path = path.to_string_lossy().into_owned();
        Box::pin(async move {
            match call_logged(
                &caller,
                RpcRequest::ConflictStages {
                    repo_path,
                    relative_path,
                },
            )
            .await?
            {
                RpcResponse::ConflictStages(stages) => Ok(conflict_stages_from_wire(stages)),
                other => Err(unexpected_rpc_response("ConflictStages", other)),
            }
        })
    }

    fn load_repo_file_content(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoFilePreview, BackendError>> {
        self.call_bytes(
            RpcRequest::LoadRepoFileContent {
                context: repo_context_to_wire(&context),
                relative_path: path.to_string_lossy().into_owned(),
            },
            "RepoFilePreview",
        )
    }

    fn list_repository_files(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Vec<PathBuf>, BackendError>> {
        self.call_paths(RpcRequest::ListRepositoryFiles {
            context: repo_context_to_wire(&context),
        })
    }

    fn head_commit_message(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        self.call_optional_text(RpcRequest::HeadCommitMessage {
            context: repo_context_to_wire(&context),
        })
    }

    fn load_commit_template(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        self.call_optional_text(RpcRequest::LoadCommitTemplate {
            context: repo_context_to_wire(&context),
        })
    }

    fn load_merge_message(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        self.call_optional_text(RpcRequest::LoadMergeMessage {
            context: repo_context_to_wire(&context),
        })
    }

    fn read_git_user_identity(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<GitUserIdentity, BackendError>> {
        self.call_bytes(
            RpcRequest::ReadGitUserIdentity {
                context: repo_context_to_wire(&context),
            },
            "GitUserIdentity",
        )
    }

    fn resolve_head_hex(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        Box::pin(async move { rpc_head_hex(&caller, repo_path).await })
    }

    fn resolve_ref_hex(
        &self,
        context: RepoContext,
        reference: String,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        self.call_optional_text(RpcRequest::ResolveRefHex {
            context: repo_context_to_wire(&context),
            reference,
        })
    }

    fn tag_annotation(
        &self,
        context: RepoContext,
        tag: String,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        self.call_optional_text(RpcRequest::TagAnnotation {
            context: repo_context_to_wire(&context),
            tag,
        })
    }

    fn merge_base_oid(
        &self,
        context: RepoContext,
        left: String,
        right: String,
    ) -> BoxFuture<'_, Result<Option<[u8; 20]>, BackendError>> {
        self.call_optional_oid(RpcRequest::MergeBaseOid {
            context: repo_context_to_wire(&context),
            left,
            right,
        })
    }

    fn is_ancestor_oid(
        &self,
        context: RepoContext,
        ancestor: [u8; 20],
        descendant: [u8; 20],
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        self.call_bool(RpcRequest::IsAncestorOid {
            context: repo_context_to_wire(&context),
            ancestor,
            descendant,
        })
    }

    fn load_range_author_summary(
        &self,
        context: RepoContext,
        base_oid: [u8; 20],
        target_oid: [u8; 20],
        use_mailmap: bool,
    ) -> BoxFuture<'_, Result<RangeAuthorSummary, BackendError>> {
        self.call_bytes(
            RpcRequest::LoadRangeAuthorSummary {
                context: repo_context_to_wire(&context),
                base_oid,
                target_oid,
                use_mailmap,
            },
            "RangeAuthorSummary",
        )
    }

    fn scan_repo_line_stats_for_oids(
        &self,
        context: RepoContext,
        oids: Vec<[u8; 20]>,
    ) -> BoxFuture<'_, Result<HashMap<[u8; 20], CommitLineStats>, BackendError>> {
        let caller = self.caller.clone();
        let wire_ctx = repo_context_to_wire(&context);
        Box::pin(async move {
            match call_logged(
                &caller,
                RpcRequest::ActivityScanLineStatsForOids {
                    context: wire_ctx,
                    oids,
                },
            )
            .await?
            {
                RpcResponse::LineStats(pairs) => Ok(pairs
                    .into_iter()
                    .map(|(oid, stats)| (oid, line_stats_from_wire(stats)))
                    .collect()),
                other => Err(unexpected_rpc_response("LineStats", other)),
            }
        })
    }

    fn repo_has_remotes(&self, context: RepoContext) -> BoxFuture<'_, Result<bool, BackendError>> {
        self.call_bool(RpcRequest::RepoHasRemotes {
            context: repo_context_to_wire(&context),
        })
    }

    fn repo_has_fetchable_submodules(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        self.call_bool(RpcRequest::RepoHasFetchableSubmodules {
            context: repo_context_to_wire(&context),
        })
    }

    fn repo_uses_git_lfs(&self, context: RepoContext) -> BoxFuture<'_, Result<bool, BackendError>> {
        self.call_bool(RpcRequest::RepoUsesGitLfs {
            context: repo_context_to_wire(&context),
        })
    }

    fn is_git_lfs_available(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        self.call_bool(RpcRequest::IsGitLfsAvailable {
            context: repo_context_to_wire(&context),
        })
    }
}

impl<C: AsyncRpcCaller> AsyncRepoWriteService for RpcAsyncGitService<C> {
    fn stage_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::StageFile {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: path.to_string_lossy().into_owned(),
        })
    }

    fn stage_directory(
        &self,
        context: RepoContext,
        dir: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::StageDirectory {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_dir: dir.to_string_lossy().into_owned(),
        })
    }

    fn stage_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::StageAll {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn stage_patch(
        &self,
        context: RepoContext,
        patch: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::StagePatch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            patch,
        })
    }

    fn unstage_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::UnstageFile {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: path.to_string_lossy().into_owned(),
        })
    }

    fn unstage_directory(
        &self,
        context: RepoContext,
        dir: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::UnstageDirectory {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_dir: dir.to_string_lossy().into_owned(),
        })
    }

    fn unstage_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::UnstageAll {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn unstage_patch(
        &self,
        context: RepoContext,
        patch: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::UnstagePatch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            patch,
        })
    }

    fn discard_file_changes(
        &self,
        context: RepoContext,
        path: PathBuf,
        _is_untracked: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::DiscardFile {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: path.to_string_lossy().into_owned(),
        })
    }

    fn discard_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::DiscardAll {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn discard_patch(
        &self,
        context: RepoContext,
        patch: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::DiscardPatch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            patch,
        })
    }

    fn discard_submodule_changes(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::DiscardSubmoduleChanges {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: path.to_string_lossy().into_owned(),
        })
    }

    fn delete_worktree_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::DeleteWorktreeFile {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: path.to_string_lossy().into_owned(),
        })
    }

    fn write_resolved_file(
        &self,
        context: RepoContext,
        path: PathBuf,
        content: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::WriteResolvedFile {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: path.to_string_lossy().into_owned(),
            content,
        })
    }

    fn resolve_submodule_conflict(
        &self,
        context: RepoContext,
        path: PathBuf,
        resolution: SubmoduleConflictResolution,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        match encode_rpc_payload(&resolution) {
            Ok(resolution_bytes) => self.call_unit(RpcRequest::ResolveSubmoduleConflict {
                repo_path: context.work_dir.to_string_lossy().into_owned(),
                relative_path: path.to_string_lossy().into_owned(),
                resolution_bytes,
            }),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn ignore_pattern(
        &self,
        context: RepoContext,
        pattern: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::IgnorePattern {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            pattern,
        })
    }

    fn commit(
        &self,
        context: RepoContext,
        message: String,
        no_verify: bool,
        amend: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        if no_verify || amend {
            self.call_unit(RpcRequest::CommitWithOptions {
                repo_path,
                message,
                no_verify,
                amend,
            })
        } else {
            self.call_unit(RpcRequest::Commit { repo_path, message })
        }
    }

    fn commit_submodule(
        &self,
        context: RepoContext,
        path: PathBuf,
        message: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::CommitSubmodule {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: path.to_string_lossy().into_owned(),
            message,
        })
    }

    fn checkout_branch(
        &self,
        context: RepoContext,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::CheckoutRef {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            ref_name: branch,
        })
    }

    fn checkout_remote_branch(
        &self,
        context: RepoContext,
        remote_branch: String,
        local_branch: String,
        create_tracking: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::CheckoutRemoteBranch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            remote_branch,
            local_branch,
            create_tracking,
        })
    }

    fn checkout_commit(
        &self,
        context: RepoContext,
        oid: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::CheckoutRef {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            ref_name: oid,
        })
    }

    fn restore_file_from_revision(
        &self,
        context: RepoContext,
        revision: String,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::RestoreFileFromRevision {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            revision,
            relative_path: path.to_string_lossy().into_owned(),
        })
    }

    fn checkout_tag(
        &self,
        context: RepoContext,
        tag: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::CheckoutTag {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            tag,
        })
    }

    fn create_branch(
        &self,
        context: RepoContext,
        name: String,
        oid: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::CreateBranch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            name,
            start_point: (!oid.trim().is_empty()).then_some(oid),
            checkout: false,
        })
    }

    fn delete_branch(
        &self,
        context: RepoContext,
        name: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::DeleteBranch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            name,
        })
    }

    fn delete_remote_branch(
        &self,
        context: RepoContext,
        remote: String,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::DeleteRemoteBranch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            remote,
            branch,
        })
    }

    fn rename_branch(
        &self,
        context: RepoContext,
        from: String,
        to: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::RenameBranch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            from,
            to,
        })
    }

    fn set_upstream(
        &self,
        context: RepoContext,
        tracking: String,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::SetUpstream {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            tracking,
            branch,
        })
    }

    fn reset_branch_to_remote(
        &self,
        context: RepoContext,
        remote_branch: String,
        local_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::ResetBranchToRemote {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            remote_branch,
            local_branch,
        })
    }

    fn create_tag(
        &self,
        context: RepoContext,
        name: String,
        oid: String,
        message: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::CreateTag {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            name,
            target: (!oid.trim().is_empty()).then_some(oid),
            message,
        })
    }

    fn annotate_tag(
        &self,
        context: RepoContext,
        tag: String,
        message: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::AnnotateTag {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            tag,
            message,
        })
    }

    fn delete_tag(
        &self,
        context: RepoContext,
        tag: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::DeleteTag {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            name: tag,
        })
    }

    fn delete_remote_tag(
        &self,
        context: RepoContext,
        remote: String,
        tag: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::DeleteRemoteTag {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            remote,
            tag,
        })
    }

    fn push_tag(
        &self,
        context: RepoContext,
        remote: String,
        tag: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::PushTag {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            remote,
            tag,
        })
    }

    fn stash_push(
        &self,
        context: RepoContext,
        message: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::StashPush {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            message,
        })
    }

    fn stash_file(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::StashFile {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: path.to_string_lossy().into_owned(),
        })
    }

    fn stash_directory(
        &self,
        context: RepoContext,
        dir: PathBuf,
        message: Option<String>,
        include_untracked: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::StashDirectory {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_dir: dir.to_string_lossy().into_owned(),
            message,
            include_untracked,
        })
    }

    fn stash_pop(
        &self,
        context: RepoContext,
        reference: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::StashPop {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            reference,
        })
    }

    fn stash_apply(
        &self,
        context: RepoContext,
        reference: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::StashApply {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            reference,
        })
    }

    fn stash_drop(
        &self,
        context: RepoContext,
        reference: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::StashDrop {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            reference,
        })
    }

    fn fetch_all(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::Fetch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn fetch_all_background(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::FetchBackground {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            timeout_secs: None,
        })
    }

    fn fetch_all_background_with_timeout(
        &self,
        context: RepoContext,
        timeout: Duration,
        _cancel: Option<CancellationToken>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::FetchBackground {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            timeout_secs: Some(timeout.as_secs().max(1)),
        })
    }

    fn fetch_remote(
        &self,
        context: RepoContext,
        name: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::FetchRemote {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            name,
        })
    }

    fn pull(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::Pull {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn pull_with_mode(
        &self,
        context: RepoContext,
        mode: PullMode,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::PullWithMode {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            mode: pull_mode_to_wire(mode),
        })
    }

    fn pull_branch(
        &self,
        context: RepoContext,
        remote: String,
        remote_branch: String,
        local_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::PullBranch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            remote,
            remote_branch,
            local_branch,
        })
    }

    fn pull_from_remote_branch_and_track(
        &self,
        context: RepoContext,
        mode: PullMode,
        remote: String,
        remote_branch: String,
        local_branch: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::PullFromRemoteBranchAndTrack {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            mode: pull_mode_to_wire(mode),
            remote,
            remote_branch,
            local_branch,
        })
    }

    fn batch_pull_repository(
        &self,
        path: PathBuf,
        strategy: BatchPullStrategy,
    ) -> BoxFuture<'_, Result<(BatchPullOutcome, RepoBadgeStatus), BackendError>> {
        match encode_rpc_payload(&strategy) {
            Ok(strategy_bytes) => self.call_write_bytes(
                RpcRequest::BatchPullRepository {
                    path: path.to_string_lossy().into_owned(),
                    strategy_bytes,
                },
                "BatchPullOutcome",
            ),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn push(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::Push {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn push_force(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::PushForce {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn push_branch(
        &self,
        context: RepoContext,
        remote: String,
        local_branch: String,
        remote_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::PushBranch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            remote,
            local_branch,
            remote_branch,
            force: false,
        })
    }

    fn push_branch_force(
        &self,
        context: RepoContext,
        remote: String,
        local_branch: String,
        remote_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::PushBranch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            remote,
            local_branch,
            remote_branch,
            force: true,
        })
    }

    fn push_to_remote_branch_and_track(
        &self,
        context: RepoContext,
        remote: String,
        local_branch: String,
        remote_branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::PushToRemoteBranchAndTrack {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            remote,
            local_branch,
            remote_branch,
        })
    }

    fn add_remote(
        &self,
        context: RepoContext,
        name: String,
        fetch_url: String,
        push_url: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::AddRemote {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            name,
            fetch_url,
            push_url,
        })
    }

    fn edit_remote(
        &self,
        context: RepoContext,
        current_name: String,
        new_name: String,
        fetch_url: String,
        push_url: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::EditRemote {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            current_name,
            new_name,
            fetch_url,
            push_url,
        })
    }

    fn remove_remote(
        &self,
        context: RepoContext,
        name: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::RemoveRemote {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            name,
        })
    }

    fn add_worktree(
        &self,
        context: RepoContext,
        path: PathBuf,
        branch: Option<String>,
        start: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::AddWorktree {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            worktree_path: path.to_string_lossy().into_owned(),
            branch,
            start,
        })
    }

    fn remove_worktree(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::RemoveWorktree {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            worktree_path: path.to_string_lossy().into_owned(),
            force: false,
        })
    }

    fn remove_worktree_force(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::RemoveWorktree {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            worktree_path: path.to_string_lossy().into_owned(),
            force: true,
        })
    }

    fn add_submodule(
        &self,
        context: RepoContext,
        url: String,
        path: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::AddSubmodule {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            url,
            path,
        })
    }

    fn init_submodule(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::InitSubmodule {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: path.to_string_lossy().into_owned(),
        })
    }

    fn update_submodule(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::UpdateSubmodule {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: path.to_string_lossy().into_owned(),
        })
    }

    fn remove_submodule(
        &self,
        context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::RemoveSubmodule {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            relative_path: path.to_string_lossy().into_owned(),
        })
    }
}

impl<C: AsyncRpcCaller> AsyncRepoAdvancedService for RpcAsyncGitService<C> {
    fn load_file_blame(
        &self,
        context: RepoContext,
        rev: Option<String>,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<FileBlame, BackendError>> {
        self.call_bytes(
            RpcRequest::LoadFileBlame {
                repo_path: context.work_dir.to_string_lossy().into_owned(),
                rev,
                relative_path: path.to_string_lossy().into_owned(),
            },
            "FileBlame",
        )
    }

    fn load_file_history(
        &self,
        context: RepoContext,
        path: PathBuf,
        limit: usize,
    ) -> BoxFuture<'_, Result<Vec<FileHistoryEntry>, BackendError>> {
        self.call_bytes(
            RpcRequest::LoadFileHistory {
                repo_path: context.work_dir.to_string_lossy().into_owned(),
                relative_path: path.to_string_lossy().into_owned(),
                limit: u32::try_from(limit).unwrap_or(u32::MAX),
            },
            "Vec<FileHistoryEntry>",
        )
    }

    fn load_line_history(
        &self,
        context: RepoContext,
        path: PathBuf,
        start_line: usize,
        end_line: usize,
        limit: usize,
    ) -> BoxFuture<'_, Result<Vec<FileHistoryEntry>, BackendError>> {
        self.call_bytes(
            RpcRequest::LoadLineHistory {
                repo_path: context.work_dir.to_string_lossy().into_owned(),
                relative_path: path.to_string_lossy().into_owned(),
                start_line: u32::try_from(start_line).unwrap_or(u32::MAX),
                end_line: u32::try_from(end_line).unwrap_or(u32::MAX),
                limit: u32::try_from(limit).unwrap_or(u32::MAX),
            },
            "Vec<FileHistoryEntry>",
        )
    }

    fn load_reflog(
        &self,
        context: RepoContext,
        limit: usize,
    ) -> BoxFuture<'_, Result<Vec<ReflogEntry>, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        let limit_u32 = u32::try_from(limit).unwrap_or(u32::MAX);
        Box::pin(async move {
            match call_logged(
                &caller,
                RpcRequest::ListReflog {
                    repo_path,
                    limit: limit_u32,
                },
            )
            .await?
            {
                RpcResponse::Reflog(entries) => {
                    Ok(entries.into_iter().map(reflog_entry_from_wire).collect())
                }
                other => Err(unexpected_rpc_response("Reflog", other)),
            }
        })
    }

    fn merge_branch(
        &self,
        context: RepoContext,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::MergeBranch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            branch,
        })
    }

    fn abort_merge(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::AbortMerge {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn continue_merge(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::ContinueMerge {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn cherry_pick_commit(
        &self,
        context: RepoContext,
        oid: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::CherryPick {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            oid,
        })
    }

    fn abort_cherry_pick(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::AbortCherryPick {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn continue_cherry_pick(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::ContinueCherryPick {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn revert_commit(
        &self,
        context: RepoContext,
        oid: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::RevertCommit {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            oid,
        })
    }

    fn abort_revert(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::AbortRevert {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn continue_revert(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::ContinueRevert {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn reset_commit(
        &self,
        context: RepoContext,
        oid: String,
        mode: ResetMode,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::ResetCommit {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            oid,
            mode: reset_mode_to_wire(mode),
        })
    }

    fn apply_patch(
        &self,
        context: RepoContext,
        patch: Vec<u8>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::ApplyPatch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            patch,
        })
    }

    fn rewrite(
        &self,
        context: RepoContext,
        oid: String,
        operation: Rewrite,
        message: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        match encode_rpc_payload(&operation) {
            Ok(operation_bytes) => self.call_unit(RpcRequest::RewriteCommit {
                repo_path: context.work_dir.to_string_lossy().into_owned(),
                oid,
                operation_bytes,
                message,
            }),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn rebase_onto(
        &self,
        context: RepoContext,
        target: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::RebaseOnto {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            target,
        })
    }

    fn load_rebase_plan(
        &self,
        context: RepoContext,
        base_oid: String,
    ) -> BoxFuture<'_, Result<Vec<RebasePlanItem>, BackendError>> {
        self.call_bytes(
            RpcRequest::LoadRebasePlan {
                repo_path: context.work_dir.to_string_lossy().into_owned(),
                base_oid,
            },
            "Vec<RebasePlanItem>",
        )
    }

    fn execute_interactive_rebase(
        &self,
        context: RepoContext,
        base_oid: Option<String>,
        plan: Vec<RebasePlanItem>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        match encode_rpc_payload(&plan) {
            Ok(plan_bytes) => self.call_unit(RpcRequest::ExecuteInteractiveRebase {
                repo_path: context.work_dir.to_string_lossy().into_owned(),
                base_oid,
                plan_bytes,
            }),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn abort_rebase(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::AbortRebase {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn continue_rebase(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::ContinueRebase {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn skip_rebase(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::SkipRebase {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn bisect_status(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<BisectStatus, BackendError>> {
        self.call_bytes(
            RpcRequest::BisectStatus {
                repo_path: context.work_dir.to_string_lossy().into_owned(),
            },
            "BisectStatus",
        )
    }

    fn bisect_start(
        &self,
        context: RepoContext,
        bad_rev: String,
        good_rev: String,
    ) -> BoxFuture<'_, Result<String, BackendError>> {
        self.call_write_text(RpcRequest::BisectStart {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
            bad_rev,
            good_rev,
        })
    }

    fn bisect_mark(
        &self,
        context: RepoContext,
        mark: BisectMark,
    ) -> BoxFuture<'_, Result<String, BackendError>> {
        match encode_rpc_payload(&mark) {
            Ok(mark_bytes) => self.call_write_text(RpcRequest::BisectMark {
                repo_path: context.work_dir.to_string_lossy().into_owned(),
                mark_bytes,
            }),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn bisect_reset(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::BisectReset {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn clone_repository(
        &self,
        url: String,
        destination: PathBuf,
        options: githunk_git_types::CloneOptions,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::CloneRepository {
            url,
            destination: destination.to_string_lossy().into_owned(),
            branch: options.branch.clone(),
            recursive: options.recursive,
            options: Some(options),
        })
    }

    fn init_repository(
        &self,
        path: PathBuf,
        initial_branch: Option<String>,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::InitRepository {
            path: path.to_string_lossy().into_owned(),
            initial_branch,
        })
    }
}

/// Unified asynchronous RPC review ledger store shared between Native (SSH/UDS)
/// and Web (WebSocket) transports.
#[derive(Clone)]
pub struct RpcAsyncReviewStore<C: AsyncRpcCaller> {
    caller: C,
    read_only: bool,
}

impl<C: AsyncRpcCaller> RpcAsyncReviewStore<C> {
    fn ensure_writable<T: 'static>(&self) -> Option<BoxFuture<'static, Result<T, BackendError>>> {
        if self.read_only {
            Some(Box::pin(async {
                Err(BackendError::Unsupported(
                    "remote server is in read-only mode".to_owned(),
                ))
            }))
        } else {
            None
        }
    }

    fn call_json<T: serde::de::DeserializeOwned + 'static>(
        &self,
        request: RpcRequest,
        label: &'static str,
    ) -> BoxFuture<'static, Result<T, BackendError>> {
        let caller = self.caller.clone();
        Box::pin(async move {
            match caller.call(request).await? {
                RpcResponse::Text(json) => decode_rpc_json(&json, label),
                other => Err(unexpected_rpc_response("Text", other)),
            }
        })
    }
}

impl<C: AsyncRpcCaller> AsyncReviewStore for RpcAsyncReviewStore<C> {
    fn query_records(
        &self,
        query: ReviewQuery,
    ) -> BoxFuture<'_, Result<Vec<ReviewRecord>, BackendError>> {
        match encode_rpc_json(&query) {
            Ok(query_json) => self.call_json(
                RpcRequest::ReviewQueryRecords { query_json },
                "Vec<ReviewRecord>",
            ),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn save_record(&self, record: ReviewRecord) -> BoxFuture<'_, Result<(), BackendError>> {
        if let Some(err) = self.ensure_writable() {
            return err;
        }
        let caller = self.caller.clone();
        match encode_rpc_json(&record) {
            Ok(record_json) => Box::pin(async move {
                match caller
                    .call(RpcRequest::ReviewSaveRecord { record_json })
                    .await?
                {
                    RpcResponse::Unit => Ok(()),
                    other => Err(unexpected_rpc_response("Unit", other)),
                }
            }),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn delete_record(
        &self,
        id: String,
        created_at: i64,
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        if let Some(err) = self.ensure_writable() {
            return err;
        }
        let caller = self.caller.clone();
        Box::pin(async move {
            match caller
                .call(RpcRequest::ReviewDeleteRecord { id, created_at })
                .await?
            {
                RpcResponse::Bool(deleted) => Ok(deleted),
                other => Err(unexpected_rpc_response("Bool", other)),
            }
        })
    }

    fn load_all_records(&self) -> BoxFuture<'_, Result<Vec<ReviewRecord>, BackendError>> {
        self.call_json(RpcRequest::ReviewLoadAllRecords, "Vec<ReviewRecord>")
    }

    fn find_latest_record_for_target(
        &self,
        repo_id: String,
        submodule_path: Option<String>,
        target: ReviewTarget,
    ) -> BoxFuture<'_, Result<Option<ReviewRecord>, BackendError>> {
        match encode_rpc_json(&target) {
            Ok(target_json) => self.call_json(
                RpcRequest::ReviewFindLatestForTarget {
                    repo_id,
                    submodule_path,
                    target_json,
                },
                "Option<ReviewRecord>",
            ),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn load_bookmarks(&self) -> BoxFuture<'_, Result<Vec<BranchReviewBookmark>, BackendError>> {
        self.call_json(RpcRequest::ReviewLoadBookmarks, "Vec<BranchReviewBookmark>")
    }

    fn bookmark_for(
        &self,
        common_dir: PathBuf,
        branch_ref: String,
    ) -> BoxFuture<'_, Result<Option<BranchReviewBookmark>, BackendError>> {
        self.call_json(
            RpcRequest::ReviewBookmarkFor {
                common_dir: common_dir.to_string_lossy().into_owned(),
                branch_ref,
            },
            "Option<BranchReviewBookmark>",
        )
    }

    fn upsert_bookmark(
        &self,
        bookmark: BranchReviewBookmark,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        if let Some(err) = self.ensure_writable() {
            return err;
        }
        let caller = self.caller.clone();
        match encode_rpc_json(&bookmark) {
            Ok(bookmark_json) => Box::pin(async move {
                match caller
                    .call(RpcRequest::ReviewUpsertBookmark { bookmark_json })
                    .await?
                {
                    RpcResponse::Unit => Ok(()),
                    other => Err(unexpected_rpc_response("Unit", other)),
                }
            }),
            Err(err) => Box::pin(async move { Err(err) }),
        }
    }

    fn remove_bookmark(
        &self,
        common_dir: PathBuf,
        branch_ref: String,
    ) -> BoxFuture<'_, Result<bool, BackendError>> {
        if let Some(err) = self.ensure_writable() {
            return err;
        }
        let caller = self.caller.clone();
        Box::pin(async move {
            match caller
                .call(RpcRequest::ReviewRemoveBookmark {
                    common_dir: common_dir.to_string_lossy().into_owned(),
                    branch_ref,
                })
                .await?
            {
                RpcResponse::Bool(removed) => Ok(removed),
                other => Err(unexpected_rpc_response("Bool", other)),
            }
        })
    }

    fn stats(&self) -> BoxFuture<'_, Result<ReviewStoreStats, BackendError>> {
        self.call_json(RpcRequest::ReviewStats, "ReviewStoreStats")
    }
}

#[cfg(not(target_family = "wasm"))]
mod native_async {
    use super::*;

    #[derive(Clone)]
    pub struct NativeRpcCaller {
        client: RemoteClient,
        runner: Option<AsyncDeliveryRunner>,
    }

    impl AsyncRpcCaller for NativeRpcCaller {
        fn call(
            &self,
            request: RpcRequest,
        ) -> BoxFuture<'static, Result<RpcResponse, BackendError>> {
            let client = self.client.clone();
            let inner_rx = GitExecutor::global()
                .spawn_oneshot(GitExecutorPool::Interactive, move || client.call(request));
            if let Some(deliver) = &self.runner {
                let (tx, rx) = futures::channel::oneshot::channel();
                deliver(Box::new(move || {
                    let result = futures::executor::block_on(inner_rx)
                        .map_err(|_| {
                            BackendError::Transport("remote RPC worker task dropped".to_owned())
                        })
                        .and_then(|res| res);
                    let _ = tx.send(result);
                }));
                Box::pin(async move {
                    rx.await.map_err(|_| {
                        BackendError::Transport("remote RPC worker task dropped".to_owned())
                    })?
                })
            } else {
                Box::pin(async move {
                    inner_rx.await.map_err(|_| {
                        BackendError::Transport("remote RPC worker task dropped".to_owned())
                    })?
                })
            }
        }
    }

    /// Asynchronous adapter over [`RemoteClient`] exposing [`AsyncRepoReadService`],
    /// [`AsyncRepoWriteService`], and [`AsyncRepoAdvancedService`] for native SSH/UDS origins.
    pub type RemoteAsyncGitService = RpcAsyncGitService<NativeRpcCaller>;

    impl RemoteAsyncGitService {
        pub fn new(
            origin: RepoOrigin,
            client: RemoteClient,
            capabilities: GitBackendCapabilities,
        ) -> Self {
            Self {
                origin,
                caller: NativeRpcCaller {
                    client,
                    runner: None,
                },
                capabilities,
            }
        }

        pub fn with_runner(
            origin: RepoOrigin,
            client: RemoteClient,
            capabilities: GitBackendCapabilities,
            runner: AsyncDeliveryRunner,
        ) -> Self {
            Self {
                origin,
                caller: NativeRpcCaller {
                    client,
                    runner: Some(runner),
                },
                capabilities,
            }
        }
    }

    /// Asynchronous review ledger store over [`RemoteClient`] for native SSH/UDS origins.
    pub type RemoteAsyncReviewStore = RpcAsyncReviewStore<NativeRpcCaller>;

    impl RemoteAsyncReviewStore {
        pub fn new(client: RemoteClient, read_only: bool) -> Self {
            Self {
                caller: NativeRpcCaller {
                    client,
                    runner: None,
                },
                read_only,
            }
        }

        pub fn with_runner(
            client: RemoteClient,
            read_only: bool,
            runner: AsyncDeliveryRunner,
        ) -> Self {
            Self {
                caller: NativeRpcCaller {
                    client,
                    runner: Some(runner),
                },
                read_only,
            }
        }
    }

    /// Asynchronous adapter exposing [`AsyncActivityBackend`] over [`RemoteClient`].
    #[derive(Clone)]
    pub struct RemoteAsyncActivityBackend {
        client: RemoteClient,
        runner: Option<AsyncDeliveryRunner>,
    }

    impl RemoteAsyncActivityBackend {
        pub fn new(client: RemoteClient) -> Self {
            Self {
                client,
                runner: None,
            }
        }

        pub fn with_runner(client: RemoteClient, runner: AsyncDeliveryRunner) -> Self {
            Self {
                client,
                runner: Some(runner),
            }
        }

        fn spawn_activity<T: Send + 'static>(
            &self,
            task: impl FnOnce(RemoteClient) -> Result<T, BackendError> + Send + 'static,
        ) -> BoxFuture<'static, Result<T, BackendError>> {
            let client = self.client.clone();
            let inner_rx = GitExecutor::global()
                .spawn_oneshot(GitExecutorPool::DiffAndMetadata, move || task(client));
            if let Some(deliver) = &self.runner {
                let (tx, rx) = futures::channel::oneshot::channel();
                deliver(Box::new(move || {
                    let result = futures::executor::block_on(inner_rx)
                        .map_err(|_| {
                            BackendError::Transport("remote activity task dropped".to_owned())
                        })
                        .and_then(|res| res);
                    let _ = tx.send(result);
                }));
                Box::pin(async move {
                    rx.await.map_err(|_| {
                        BackendError::Transport("remote activity task dropped".to_owned())
                    })?
                })
            } else {
                Box::pin(async move {
                    inner_rx.await.map_err(|_| {
                        BackendError::Transport("remote activity task dropped".to_owned())
                    })?
                })
            }
        }
    }

    impl AsyncActivityBackend for RemoteAsyncActivityBackend {
        fn resolve_repositories(
            &self,
            roots: Vec<PathBuf>,
        ) -> BoxFuture<'_, Vec<ActivityRepoEntry>> {
            use githunk_backend::ActivityBackend as _;
            let fut = self.spawn_activity(move |client| {
                Ok(client.activity_backend().resolve_repositories(&roots))
            });
            Box::pin(async move { fut.await.unwrap_or_default() })
        }

        fn read_configured_user_emails(
            &self,
            repo_roots: Vec<PathBuf>,
        ) -> BoxFuture<'_, HashSet<String>> {
            use githunk_backend::ActivityBackend as _;
            let fut = self.spawn_activity(move |client| {
                Ok(client
                    .activity_backend()
                    .read_configured_user_emails(&repo_roots))
            });
            Box::pin(async move { fut.await.unwrap_or_default() })
        }

        fn scan_headers_incremental(
            &self,
            context: RepoContext,
            scope: ActivityBranchScope,
            use_mailmap: bool,
            cached_fingerprint: Option<u64>,
        ) -> BoxFuture<'_, Result<IncrementalHeaderScanOutcome, BackendError>> {
            use githunk_plugin_remote_proto::convert::{
                branch_scope_to_wire, header_scan_outcome_from_wire, repo_context_to_wire,
            };
            self.spawn_activity(move |client| {
                let req = RpcRequest::ActivityScanHeadersIncremental {
                    context: repo_context_to_wire(&context),
                    scope: branch_scope_to_wire(&scope),
                    use_mailmap,
                    cached_fingerprint,
                };
                match client.call(req)? {
                    RpcResponse::HeaderScan(outcome) => Ok(header_scan_outcome_from_wire(outcome)),
                    other => Err(BackendError::Transport(format!(
                        "expected HeaderScan response, got {other:?}"
                    ))),
                }
            })
        }

        fn scan_line_stats_for_oids(
            &self,
            context: RepoContext,
            oids: Vec<[u8; 20]>,
        ) -> BoxFuture<'_, Result<HashMap<[u8; 20], CommitLineStats>, BackendError>> {
            use githunk_backend::ActivityBackend as _;
            self.spawn_activity(move |client| {
                client
                    .activity_backend()
                    .scan_line_stats_for_oids(&context, &oids)
            })
        }

        fn scan_line_stats_since(
            &self,
            context: RepoContext,
            scope: ActivityBranchScope,
            since_ts: Option<i64>,
        ) -> BoxFuture<'_, Result<HashMap<[u8; 20], CommitLineStats>, BackendError>> {
            use githunk_backend::ActivityBackend as _;
            self.spawn_activity(move |client| {
                client
                    .activity_backend()
                    .scan_line_stats_since(&context, &scope, since_ts)
            })
        }

        fn load_commits_summary(
            &self,
            context: RepoContext,
            oids: Vec<[u8; 20]>,
            use_mailmap: bool,
        ) -> BoxFuture<'_, Result<Vec<ActivityCommitDetail>, BackendError>> {
            use githunk_backend::ActivityBackend as _;
            self.spawn_activity(move |client| {
                client
                    .activity_backend()
                    .load_commits_summary(&context, &oids, use_mailmap)
            })
        }
    }
}

#[cfg(not(target_family = "wasm"))]
pub use native_async::{RemoteAsyncActivityBackend, RemoteAsyncGitService, RemoteAsyncReviewStore};

/// In-memory asynchronous Git service backed by [`DemoRepoBackend`].
///
/// Works identically on both native targets (tests/desktop) and `wasm32-unknown-unknown`
/// so `AppShell` can run the interactive playground without any server connection.
#[derive(Clone)]
pub struct DemoAsyncGitService {
    backend: Arc<DemoRepoBackend>,
    capabilities: GitBackendCapabilities,
}

impl Default for DemoAsyncGitService {
    fn default() -> Self {
        Self::new()
    }
}

impl DemoAsyncGitService {
    pub fn new() -> Self {
        Self::from_backend(Arc::new(DemoRepoBackend::new()))
    }

    pub fn from_backend(backend: Arc<DemoRepoBackend>) -> Self {
        Self {
            backend,
            capabilities: GitBackendCapabilities::demo(),
        }
    }

    pub fn context(&self) -> RepoContext {
        self.backend.context().clone()
    }

    pub fn into_bundle(self: Rc<Self>) -> Rc<RepoServiceBundle> {
        Rc::new(RepoServiceBundle {
            origin: RepoOrigin::Demo,
            capabilities: self.capabilities,
            read: Rc::clone(&self) as Rc<dyn AsyncRepoReadService>,
            write: Rc::clone(&self) as Rc<dyn AsyncRepoWriteService>,
            advanced: self as Rc<dyn AsyncRepoAdvancedService>,
            watch: Rc::new(NoopRepoWatchService),
        })
    }

    fn build_full_snapshot(&self) -> Result<RepoSnapshot, BackendError> {
        let context = self.backend.context().clone();
        let head_hex = self.backend.head_hex()?;
        let refs = self.backend.list_refs()?;
        let stashes = self.backend.list_stashes()?;
        let worktrees = self.backend.list_worktrees()?;
        let submodules = self.backend.list_submodules()?;
        let changes = self.backend.list_changes()?;
        Ok(build_remote_snapshot(
            context, head_hex, refs, stashes, worktrees, submodules, changes,
        ))
    }
}

impl AsyncRepoReadService for DemoAsyncGitService {
    fn try_resolve_repository_target_sync(
        &self,
        _path: &Path,
    ) -> Option<Result<ResolvedRepoTarget, BackendError>> {
        let ctx = self.backend.context().clone();
        Some(Ok(ResolvedRepoTarget {
            kind: RepoTargetKind::MainWorktree,
            root_work_dir: ctx.work_dir.clone(),
            active_worktree: ctx.work_dir,
            common_dir: ctx.common_dir,
            parent_stack: ctx.parent_stack,
        }))
    }

    fn discover_repos(&self) -> BoxFuture<'_, Result<Vec<RepoSummary>, BackendError>> {
        let ctx = self.backend.context().clone();
        let name = ctx
            .work_dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "githunk-playground".to_owned());
        let branch = self
            .backend
            .list_refs()
            .ok()
            .and_then(|refs| refs.into_iter().find(|r| r.is_head).map(|r| r.name));
        Box::pin(async move {
            Ok(vec![RepoSummary {
                path: ctx.work_dir.to_string_lossy().into_owned(),
                name,
                head_branch: branch,
            }])
        })
    }

    fn resolve_repository_target(
        &self,
        _path: PathBuf,
    ) -> BoxFuture<'_, Result<ResolvedRepoTarget, BackendError>> {
        let ctx = self.backend.context().clone();
        Box::pin(async move {
            Ok(ResolvedRepoTarget {
                kind: RepoTargetKind::MainWorktree,
                root_work_dir: ctx.work_dir.clone(),
                active_worktree: ctx.work_dir,
                common_dir: ctx.common_dir,
                parent_stack: ctx.parent_stack,
            })
        })
    }

    fn open_repo_context(
        &self,
        _path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoContext, BackendError>> {
        let ctx = self.backend.context().clone();
        Box::pin(async move { Ok(ctx) })
    }

    fn load_snapshot_head_only(
        &self,
        _path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoSnapshot, BackendError>> {
        let res = self.build_full_snapshot();
        Box::pin(async move { res })
    }

    fn load_local_refs(
        &self,
        _context: RepoContext,
    ) -> BoxFuture<'_, Result<LocalRefsSnapshot, BackendError>> {
        let res = self.backend.list_refs().map(|refs| {
            let mut local = LocalRefsSnapshot::default();
            for r in refs {
                if r.kind == RefKind::LocalBranch {
                    let name: Arc<str> = Arc::from(r.name.as_str());
                    if let Some(oid) = parse_oid_hex_str(&r.target_oid) {
                        local.branch_tips.push((Arc::clone(&name), oid));
                    }
                    if let Some(upstream) = r.upstream {
                        local
                            .branch_upstreams
                            .push((Arc::clone(&name), Arc::from(upstream.as_str())));
                    }
                    local.branches.push(name);
                }
            }
            local
        });
        Box::pin(async move { res })
    }

    fn load_remote_and_tag_refs(
        &self,
        _context: RepoContext,
    ) -> BoxFuture<'_, Result<RemoteAndTagRefsSnapshot, BackendError>> {
        let res = self.backend.list_refs().map(|refs| {
            let mut out = RemoteAndTagRefsSnapshot::default();
            for r in refs {
                match r.kind {
                    RefKind::LocalBranch => {}
                    RefKind::RemoteBranch => {
                        let name: Arc<str> = Arc::from(r.name.as_str());
                        if let Some(oid) = parse_oid_hex_str(&r.target_oid) {
                            out.remote_branch_tips.push((Arc::clone(&name), oid));
                        }
                        out.remote_branches.push(name);
                    }
                    RefKind::Tag => {
                        let name: Arc<str> = Arc::from(r.name.as_str());
                        if let Some(oid) = parse_oid_hex_str(&r.target_oid) {
                            out.tag_tips.push((Arc::clone(&name), oid));
                        }
                        out.tags.push(name);
                    }
                }
            }
            out
        });
        Box::pin(async move { res })
    }

    fn load_working_tree_snapshot(
        &self,
        _snapshot: RepoSnapshot,
        _scan_other_worktrees: bool,
    ) -> BoxFuture<'_, Result<RepoSnapshot, BackendError>> {
        let res = self.build_full_snapshot();
        Box::pin(async move { res })
    }

    fn load_snapshot_with_parents(
        &self,
        _path: PathBuf,
        _parent_stack: Vec<PathBuf>,
    ) -> BoxFuture<'_, Result<(RepoSnapshot, SnapshotRefreshTimings), BackendError>> {
        let res = self.build_full_snapshot().map(|snapshot| {
            (
                snapshot,
                SnapshotRefreshTimings {
                    full_reload: true,
                    ..SnapshotRefreshTimings::default()
                },
            )
        });
        Box::pin(async move { res })
    }

    fn refresh_snapshot_scoped(
        &self,
        _previous: RepoSnapshot,
        _scope: githunk_git_types::WatchScope,
        _scan_other_worktrees: bool,
    ) -> BoxFuture<'_, Result<(RepoSnapshot, SnapshotRefreshTimings), BackendError>> {
        let res = self.build_full_snapshot().map(|snapshot| {
            (
                snapshot,
                SnapshotRefreshTimings {
                    full_reload: true,
                    ..SnapshotRefreshTimings::default()
                },
            )
        });
        Box::pin(async move { res })
    }

    fn inspect_repo_badge_status(
        &self,
        _path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoBadgeStatus, BackendError>> {
        let res = (|| -> Result<RepoBadgeStatus, BackendError> {
            let ctx = self.backend.context();
            let head_hex = self.backend.head_hex()?;
            let refs = self.backend.list_refs()?;
            let changes = self.backend.list_changes()?;
            Ok(build_repo_badge_status(
                ctx,
                head_hex.as_deref(),
                &refs,
                &changes,
            ))
        })();
        Box::pin(async move { res })
    }

    fn load_history_first_page_fast(
        &self,
        _context: RepoContext,
        head: [u8; 20],
        limit: usize,
        _visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let res = (|| -> Result<CommitHistory, BackendError> {
            let summaries = self.backend.list_commits(limit)?;
            let refs = self.backend.list_refs()?;
            Ok(build_commit_history(Some(head), summaries, &refs, limit))
        })();
        Box::pin(async move { res })
    }

    fn load_history_page_with_visibility(
        &self,
        _context: RepoContext,
        limit: usize,
        _visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let res = (|| -> Result<CommitHistory, BackendError> {
            let head = self
                .backend
                .head_hex()?
                .as_deref()
                .and_then(parse_oid_hex_str);
            let summaries = self.backend.list_commits(limit)?;
            let refs = self.backend.list_refs()?;
            Ok(build_commit_history(head, summaries, &refs, limit))
        })();
        Box::pin(async move { res })
    }

    fn load_history_with_visibility(
        &self,
        context: RepoContext,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        self.load_history_page_with_visibility(
            context,
            githunk_git_types::HISTORY_INITIAL_WINDOW,
            visibility,
        )
    }

    fn load_history_at_head_with_visibility(
        &self,
        context: RepoContext,
        head: [u8; 20],
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        self.load_history_first_page_fast(
            context,
            head,
            githunk_git_types::HISTORY_INITIAL_WINDOW,
            visibility,
        )
    }

    fn load_history_page_at_head(
        &self,
        context: RepoContext,
        head: [u8; 20],
        limit: usize,
        visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        self.load_history_first_page_fast(context, head, limit, visibility)
    }

    fn load_commit_files(
        &self,
        _context: RepoContext,
        oid: [u8; 20],
    ) -> BoxFuture<'_, Result<Vec<FileChange>, BackendError>> {
        let res = self.backend.commit_changes(&oid_hex(&oid));
        Box::pin(async move { res })
    }

    fn load_worktree_file_diffs(
        &self,
        _context: RepoContext,
        changes: Vec<FileChange>,
        staged: bool,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        let res = (|| -> Result<Vec<FileDiff>, BackendError> {
            let mut diffs = Vec::with_capacity(changes.len());
            for change in changes {
                let data = self.backend.file_diff(&change.path, staged)?;
                diffs.push(build_file_diff(data));
            }
            Ok(diffs)
        })();
        Box::pin(async move { res })
    }

    fn load_commit_file_diffs(
        &self,
        _context: RepoContext,
        oid: [u8; 20],
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        let res = (|| -> Result<Vec<FileDiff>, BackendError> {
            let oid_str = oid_hex(&oid);
            let mut diffs = Vec::with_capacity(changes.len());
            for change in changes {
                let data = self.backend.commit_file_diff(&oid_str, &change.path)?;
                diffs.push(build_file_diff(data));
            }
            Ok(diffs)
        })();
        Box::pin(async move { res })
    }

    fn resolve_head_hex(
        &self,
        _context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let res = self.backend.head_hex();
        Box::pin(async move { res })
    }
}

impl AsyncRepoWriteService for DemoAsyncGitService {
    fn stage_file(
        &self,
        _context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = self.backend.stage_file(&path);
        Box::pin(async move { res })
    }

    fn stage_all_changes(&self, _context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = (|| -> Result<(), BackendError> {
            for change in self.backend.list_changes()? {
                if change.unstaged.is_some() {
                    self.backend.stage_file(&change.path)?;
                }
            }
            Ok(())
        })();
        Box::pin(async move { res })
    }

    fn unstage_file(
        &self,
        _context: RepoContext,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = self.backend.unstage_file(&path);
        Box::pin(async move { res })
    }

    fn unstage_all_changes(
        &self,
        _context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = (|| -> Result<(), BackendError> {
            for change in self.backend.list_changes()? {
                if change.staged.is_some() {
                    self.backend.unstage_file(&change.path)?;
                }
            }
            Ok(())
        })();
        Box::pin(async move { res })
    }

    fn discard_file_changes(
        &self,
        _context: RepoContext,
        path: PathBuf,
        _is_untracked: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = self.backend.discard_file(&path);
        Box::pin(async move { res })
    }

    fn discard_all_changes(
        &self,
        _context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = (|| -> Result<(), BackendError> {
            for change in self.backend.list_changes()? {
                if change.unstaged.is_some() {
                    self.backend.discard_file(&change.path)?;
                }
            }
            Ok(())
        })();
        Box::pin(async move { res })
    }

    fn commit(
        &self,
        _context: RepoContext,
        message: String,
        _no_verify: bool,
        _amend: bool,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = self.backend.commit(&message);
        Box::pin(async move { res })
    }

    fn checkout_branch(
        &self,
        _context: RepoContext,
        branch: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = self.backend.checkout_ref(&branch);
        Box::pin(async move { res })
    }

    fn checkout_commit(
        &self,
        _context: RepoContext,
        oid: String,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = self.backend.checkout_ref(&oid);
        Box::pin(async move { res })
    }
}

impl AsyncRepoAdvancedService for DemoAsyncGitService {
    fn reset_commit(
        &self,
        _context: RepoContext,
        oid: String,
        mode: ResetMode,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        let res = self.backend.reset_commit(&oid, mode);
        Box::pin(async move { res })
    }
}

#[cfg(target_family = "wasm")]
mod wasm_async {
    use std::collections::{HashMap, HashSet};

    use githunk_backend::{AsyncActivityBackend, AsyncPersistenceStore};
    use githunk_git_types::{
        ActivityBranchScope, ActivityCommitDetail, ActivityRepoEntry, CommitLineStats,
        IncrementalHeaderScanOutcome,
    };

    use crate::wasm::WebSocketRpcClient;

    use super::*;

    #[derive(Clone)]
    pub struct WebSocketRpcCaller {
        client: Rc<WebSocketRpcClient>,
    }

    impl AsyncRpcCaller for WebSocketRpcCaller {
        fn call(
            &self,
            request: RpcRequest,
        ) -> BoxFuture<'static, Result<RpcResponse, BackendError>> {
            let client = Rc::clone(&self.client);
            Box::pin(async move { client.call(request).await })
        }

        fn subscribe_watch(
            &self,
            paths: Vec<PathBuf>,
        ) -> BoxFuture<'static, Result<WatchSubscription, BackendError>> {
            let client = Rc::clone(&self.client);
            Box::pin(async move { client.subscribe_watch(paths).await })
        }
    }

    /// Browser WebSocket implementation of [`AsyncRepoReadService`],
    /// [`AsyncRepoWriteService`], [`AsyncRepoAdvancedService`], and
    /// [`AsyncRepoWatchService`] for `apps/web`.
    pub type WebSocketAsyncGitService = RpcAsyncGitService<WebSocketRpcCaller>;

    impl WebSocketAsyncGitService {
        pub fn new(
            origin: RepoOrigin,
            client: Rc<WebSocketRpcClient>,
            capabilities: GitBackendCapabilities,
        ) -> Self {
            Self {
                origin,
                caller: WebSocketRpcCaller { client },
                capabilities,
            }
        }
    }

    /// Browser WebSocket implementation of [`AsyncReviewStore`] for `apps/web`.
    pub type WebSocketAsyncReviewStore = RpcAsyncReviewStore<WebSocketRpcCaller>;

    impl WebSocketAsyncReviewStore {
        pub fn new(client: Rc<WebSocketRpcClient>, read_only: bool) -> Self {
            Self {
                caller: WebSocketRpcCaller { client },
                read_only,
            }
        }
    }

    /// Browser WebSocket implementation of [`AsyncActivityBackend`].
    #[derive(Clone)]
    pub struct WebSocketAsyncActivityBackend {
        client: Rc<WebSocketRpcClient>,
    }

    impl WebSocketAsyncActivityBackend {
        pub fn new(client: Rc<WebSocketRpcClient>) -> Self {
            Self { client }
        }
    }

    impl AsyncActivityBackend for WebSocketAsyncActivityBackend {
        fn resolve_repositories(
            &self,
            roots: Vec<PathBuf>,
        ) -> BoxFuture<'_, Vec<ActivityRepoEntry>> {
            let client = Rc::clone(&self.client);
            let root_strings: Vec<String> = roots
                .into_iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            Box::pin(async move {
                client
                    .activity_resolve_repos(root_strings)
                    .await
                    .unwrap_or_default()
            })
        }

        fn read_configured_user_emails(
            &self,
            repo_roots: Vec<PathBuf>,
        ) -> BoxFuture<'_, HashSet<String>> {
            let client = Rc::clone(&self.client);
            let root_strings: Vec<String> = repo_roots
                .into_iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            Box::pin(async move {
                client
                    .activity_read_user_emails(root_strings)
                    .await
                    .unwrap_or_default()
            })
        }

        fn scan_headers_incremental(
            &self,
            context: RepoContext,
            scope: ActivityBranchScope,
            use_mailmap: bool,
            cached_fingerprint: Option<u64>,
        ) -> BoxFuture<'_, Result<IncrementalHeaderScanOutcome, BackendError>> {
            let client = Rc::clone(&self.client);
            Box::pin(async move {
                client
                    .activity_scan_headers_incremental(
                        &context,
                        &scope,
                        use_mailmap,
                        cached_fingerprint,
                    )
                    .await
            })
        }

        fn scan_line_stats_for_oids(
            &self,
            context: RepoContext,
            oids: Vec<[u8; 20]>,
        ) -> BoxFuture<'_, Result<HashMap<[u8; 20], CommitLineStats>, BackendError>> {
            let client = Rc::clone(&self.client);
            Box::pin(async move {
                client
                    .activity_scan_line_stats_for_oids(&context, oids)
                    .await
            })
        }

        fn scan_line_stats_since(
            &self,
            context: RepoContext,
            scope: ActivityBranchScope,
            since_ts: Option<i64>,
        ) -> BoxFuture<'_, Result<HashMap<[u8; 20], CommitLineStats>, BackendError>> {
            let client = Rc::clone(&self.client);
            Box::pin(async move {
                client
                    .activity_scan_line_stats_since(&context, &scope, since_ts)
                    .await
            })
        }

        fn load_commits_summary(
            &self,
            context: RepoContext,
            oids: Vec<[u8; 20]>,
            use_mailmap: bool,
        ) -> BoxFuture<'_, Result<Vec<ActivityCommitDetail>, BackendError>> {
            let client = Rc::clone(&self.client);
            Box::pin(async move {
                client
                    .activity_load_commits_summary(&context, oids, use_mailmap)
                    .await
            })
        }
    }

    /// Browser WebSocket implementation of [`AsyncPersistenceStore`].
    #[derive(Clone)]
    pub struct WebSocketAsyncPersistenceStore {
        client: Rc<WebSocketRpcClient>,
        read_only: bool,
    }

    impl WebSocketAsyncPersistenceStore {
        pub fn new(client: Rc<WebSocketRpcClient>, read_only: bool) -> Self {
            Self { client, read_only }
        }
    }

    impl AsyncPersistenceStore for WebSocketAsyncPersistenceStore {
        fn load_settings_json(&self) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
            let client = Rc::clone(&self.client);
            Box::pin(async move { client.load_settings_json().await })
        }

        fn save_settings_json(&self, json: String) -> BoxFuture<'_, Result<(), BackendError>> {
            if self.read_only {
                return Box::pin(async { Ok(()) });
            }
            let client = Rc::clone(&self.client);
            Box::pin(async move { client.save_settings_json(json).await })
        }

        fn load_keymap_json(&self) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
            let client = Rc::clone(&self.client);
            Box::pin(async move { client.load_keymap_json().await })
        }

        fn save_keymap_json(&self, json: String) -> BoxFuture<'_, Result<(), BackendError>> {
            if self.read_only {
                return Box::pin(async { Ok(()) });
            }
            let client = Rc::clone(&self.client);
            Box::pin(async move { client.save_keymap_json(json).await })
        }

        fn load_workspaces_json(&self) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
            let client = Rc::clone(&self.client);
            Box::pin(async move { client.load_workspaces_json().await })
        }

        fn save_workspaces_json(&self, json: String) -> BoxFuture<'_, Result<(), BackendError>> {
            if self.read_only {
                return Box::pin(async { Ok(()) });
            }
            let client = Rc::clone(&self.client);
            Box::pin(async move { client.save_workspaces_json(json).await })
        }
    }

    /// Browser WebSocket implementation of [`githunk_backend::AsyncTerminalExecutor`].
    #[derive(Clone)]
    pub struct WebSocketAsyncTerminalExecutor {
        client: Rc<WebSocketRpcClient>,
        read_only: bool,
    }

    impl WebSocketAsyncTerminalExecutor {
        pub fn new(client: Rc<WebSocketRpcClient>, read_only: bool) -> Self {
            Self { client, read_only }
        }
    }

    impl githunk_backend::AsyncTerminalExecutor for WebSocketAsyncTerminalExecutor {
        fn run_command(
            &self,
            cwd: PathBuf,
            command: String,
        ) -> BoxFuture<'_, Result<githunk_backend::TerminalCommandOutput, BackendError>> {
            if self.read_only {
                return Box::pin(async {
                    Err(BackendError::Unsupported(
                        "remote server is in read-only mode".to_owned(),
                    ))
                });
            }
            let client = Rc::clone(&self.client);
            let cwd_str = cwd.to_string_lossy().into_owned();
            Box::pin(async move { client.run_terminal_command(&cwd_str, &command).await })
        }
    }
}

#[cfg(target_family = "wasm")]
pub use wasm_async::{
    WebSocketAsyncActivityBackend, WebSocketAsyncGitService, WebSocketAsyncPersistenceStore,
    WebSocketAsyncReviewStore, WebSocketAsyncTerminalExecutor,
};

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use githunk_backend::{
    AsyncRepoAdvancedService, AsyncRepoReadService, AsyncRepoWriteService, BackendError, BoxFuture,
    DemoRepoBackend, GitBackendCapabilities, NoopRepoWatchService, RepoBackend, RepoServiceBundle,
    UnsupportedAdvancedService,
};
use githunk_git_types::{
    CommitHistory, CommitInfo, CommitPair, CommitRefs, CompactAuthor, CompactBody, CompactSubject,
    CompactTimestamp, ConflictStages, FileChange, FileDiff, FileDiffData, HistoryVisibility,
    LocalRefsSnapshot, PullMode, RefInfo, RefKind, RemoteAndTagRefsSnapshot, RemoteInfo,
    RepoBadgeStatus, RepoContext, RepoOrigin, RepoSnapshot, RepoSummary, RepoTargetKind,
    RepoWorktreeInfo, ResetMode, ResolvedRepoTarget, SnapshotRefreshTimings, StashEntry, StashInfo,
    SubmoduleInfo, WorktreeInfo, compute_snapshot_refs_fingerprint, oid_hex, parse_oid,
    sidebar_fingerprint,
};
use githunk_remote_proto::convert::{
    commit_summary_from_wire, conflict_stages_from_wire, file_change_from_wire,
    file_diff_data_from_wire, pull_mode_to_wire, ref_info_from_wire, repo_context_from_wire,
    repo_summary_from_wire, reset_mode_to_wire, stash_entry_from_wire, submodule_info_from_wire,
    worktree_info_from_wire,
};
use githunk_remote_proto::{RpcRequest, RpcResponse, WireBatchFileDiffTarget};
use githunk_review_model::diff_blobs_with_presence;
use githunk_review_model::diff_engine::skipped_file_diff;

#[cfg(not(target_family = "wasm"))]
use {
    crate::RemoteClient,
    githunk_backend::{AsyncActivityBackend, AsyncDeliveryRunner},
    githunk_executor::{GitExecutor, GitExecutorPool},
    githunk_git_types::{
        ActivityBranchScope, ActivityCommitDetail, ActivityRepoEntry, CommitLineStats,
        IncrementalHeaderScanOutcome,
    },
};

const BATCH_FILE_DIFF_CHUNK_SIZE: usize = 128;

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
    worktrees: Vec<WorktreeInfo>,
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
}

fn unexpected_rpc_response(expected: &str, got: RpcResponse) -> BackendError {
    BackendError::Transport(format!("expected {expected} response, got {got:?}"))
}

async fn rpc_open_repo<C: AsyncRpcCaller>(
    caller: &C,
    path: String,
) -> Result<RepoContext, BackendError> {
    match caller.call(RpcRequest::OpenRepo { path }).await? {
        RpcResponse::RepoOpened(ctx) => Ok(repo_context_from_wire(&ctx)),
        other => Err(unexpected_rpc_response("RepoOpened", other)),
    }
}

async fn rpc_head_hex<C: AsyncRpcCaller>(
    caller: &C,
    repo_path: String,
) -> Result<Option<String>, BackendError> {
    match caller.call(RpcRequest::HeadHex { repo_path }).await? {
        RpcResponse::HeadHex(hex) => Ok(hex),
        other => Err(unexpected_rpc_response("HeadHex", other)),
    }
}

async fn rpc_list_refs<C: AsyncRpcCaller>(
    caller: &C,
    repo_path: String,
) -> Result<Vec<RefInfo>, BackendError> {
    match caller.call(RpcRequest::ListRefs { repo_path }).await? {
        RpcResponse::Refs(list) => Ok(list.into_iter().map(ref_info_from_wire).collect()),
        other => Err(unexpected_rpc_response("Refs", other)),
    }
}

async fn rpc_list_stashes<C: AsyncRpcCaller>(
    caller: &C,
    repo_path: String,
) -> Result<Vec<StashEntry>, BackendError> {
    match caller.call(RpcRequest::ListStashes { repo_path }).await? {
        RpcResponse::Stashes(list) => Ok(list.into_iter().map(stash_entry_from_wire).collect()),
        other => Err(unexpected_rpc_response("Stashes", other)),
    }
}

async fn rpc_list_worktrees<C: AsyncRpcCaller>(
    caller: &C,
    repo_path: String,
) -> Result<Vec<WorktreeInfo>, BackendError> {
    match caller.call(RpcRequest::ListWorktrees { repo_path }).await? {
        RpcResponse::Worktrees(list) => Ok(list.into_iter().map(worktree_info_from_wire).collect()),
        other => Err(unexpected_rpc_response("Worktrees", other)),
    }
}

async fn rpc_list_submodules<C: AsyncRpcCaller>(
    caller: &C,
    repo_path: String,
) -> Result<Vec<SubmoduleInfo>, BackendError> {
    match caller
        .call(RpcRequest::ListSubmodules { repo_path })
        .await?
    {
        RpcResponse::Submodules(list) => {
            Ok(list.into_iter().map(submodule_info_from_wire).collect())
        }
        other => Err(unexpected_rpc_response("Submodules", other)),
    }
}

async fn rpc_list_changes<C: AsyncRpcCaller>(
    caller: &C,
    repo_path: String,
) -> Result<Vec<FileChange>, BackendError> {
    match caller.call(RpcRequest::ListChanges { repo_path }).await? {
        RpcResponse::Changes(list) => Ok(list.into_iter().map(file_change_from_wire).collect()),
        other => Err(unexpected_rpc_response("Changes", other)),
    }
}

async fn rpc_list_commits<C: AsyncRpcCaller>(
    caller: &C,
    repo_path: String,
    limit: usize,
) -> Result<Vec<githunk_git_types::CommitSummary>, BackendError> {
    let limit_u32 = u32::try_from(limit).unwrap_or(u32::MAX);
    match caller
        .call(RpcRequest::ListCommits {
            repo_path,
            limit: limit_u32,
        })
        .await?
    {
        RpcResponse::Commits(list) => Ok(list.into_iter().map(commit_summary_from_wire).collect()),
        other => Err(unexpected_rpc_response("Commits", other)),
    }
}

async fn rpc_load_full_snapshot<C: AsyncRpcCaller>(
    caller: &C,
    context: RepoContext,
) -> Result<RepoSnapshot, BackendError> {
    let repo_path = context.work_dir.to_string_lossy().into_owned();
    let (head_hex, refs, stashes, worktrees, submodules, changes) = futures::try_join!(
        rpc_head_hex(caller, repo_path.clone()),
        rpc_list_refs(caller, repo_path.clone()),
        rpc_list_stashes(caller, repo_path.clone()),
        rpc_list_worktrees(caller, repo_path.clone()),
        rpc_list_submodules(caller, repo_path.clone()),
        rpc_list_changes(caller, repo_path),
    )?;
    Ok(build_remote_snapshot(
        context, head_hex, refs, stashes, worktrees, submodules, changes,
    ))
}

async fn rpc_batch_file_diffs<C: AsyncRpcCaller>(
    caller: &C,
    repo_path: String,
    targets: Vec<WireBatchFileDiffTarget>,
) -> Result<Vec<FileDiff>, BackendError> {
    if targets.is_empty() {
        return Ok(Vec::new());
    }
    let mut diffs = Vec::with_capacity(targets.len());
    for chunk in targets.chunks(BATCH_FILE_DIFF_CHUNK_SIZE) {
        match caller
            .call(RpcRequest::BatchFileDiffs {
                repo_path: repo_path.clone(),
                targets: chunk.to_vec(),
            })
            .await?
        {
            RpcResponse::BatchFileDiffs(wire_list) => {
                diffs.extend(
                    wire_list
                        .into_iter()
                        .map(|w| build_file_diff(file_diff_data_from_wire(w))),
                );
            }
            other => return Err(unexpected_rpc_response("BatchFileDiffs", other)),
        }
    }
    Ok(diffs)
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
            advanced: self as Rc<dyn AsyncRepoAdvancedService>,
            watch: Rc::new(NoopRepoWatchService),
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
            match caller.call(request).await? {
                RpcResponse::Unit => Ok(()),
                other => Err(unexpected_rpc_response("Unit", other)),
            }
        })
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

    fn resolve_repository_target(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<ResolvedRepoTarget, BackendError>> {
        let caller = self.caller.clone();
        let path_str = path.to_string_lossy().into_owned();
        Box::pin(async move {
            let ctx = rpc_open_repo(&caller, path_str).await?;
            Ok(ResolvedRepoTarget {
                kind: RepoTargetKind::MainWorktree,
                root_work_dir: ctx.work_dir.clone(),
                active_worktree: ctx.work_dir,
                common_dir: ctx.common_dir,
                parent_stack: ctx.parent_stack,
            })
        })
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
        let caller = self.caller.clone();
        let path_str = path.to_string_lossy().into_owned();
        Box::pin(async move {
            let ctx = rpc_open_repo(&caller, path_str).await?;
            let repo_path = ctx.work_dir.to_string_lossy().into_owned();
            let (head_hex, refs) = futures::try_join!(
                rpc_head_hex(&caller, repo_path.clone()),
                rpc_list_refs(&caller, repo_path),
            )?;
            Ok(build_remote_snapshot(
                ctx,
                head_hex,
                refs,
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
            ))
        })
    }

    fn load_local_refs(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<LocalRefsSnapshot, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        Box::pin(async move {
            let refs = rpc_list_refs(&caller, repo_path).await?;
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
            Ok(local)
        })
    }

    fn load_remote_and_tag_refs(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<RemoteAndTagRefsSnapshot, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        Box::pin(async move {
            let refs = rpc_list_refs(&caller, repo_path).await?;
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
            Ok(out)
        })
    }

    fn load_working_tree_snapshot(
        &self,
        snapshot: RepoSnapshot,
        _scan_other_worktrees: bool,
    ) -> BoxFuture<'_, Result<RepoSnapshot, BackendError>> {
        let caller = self.caller.clone();
        let context = snapshot.context;
        Box::pin(async move { rpc_load_full_snapshot(&caller, context).await })
    }

    fn load_snapshot_with_parents(
        &self,
        path: PathBuf,
        parent_stack: Vec<PathBuf>,
    ) -> BoxFuture<'_, Result<(RepoSnapshot, SnapshotRefreshTimings), BackendError>> {
        let caller = self.caller.clone();
        let path_str = path.to_string_lossy().into_owned();
        Box::pin(async move {
            let mut ctx = rpc_open_repo(&caller, path_str).await?;
            if !parent_stack.is_empty() {
                ctx.parent_stack = parent_stack;
            }
            let snapshot = rpc_load_full_snapshot(&caller, ctx).await?;
            Ok((
                snapshot,
                SnapshotRefreshTimings {
                    full_reload: true,
                    ..SnapshotRefreshTimings::default()
                },
            ))
        })
    }

    fn refresh_snapshot_scoped(
        &self,
        previous: RepoSnapshot,
        _scope: githunk_git_types::WatchScope,
        _scan_other_worktrees: bool,
    ) -> BoxFuture<'_, Result<(RepoSnapshot, SnapshotRefreshTimings), BackendError>> {
        let caller = self.caller.clone();
        let context = previous.context;
        Box::pin(async move {
            let snapshot = rpc_load_full_snapshot(&caller, context).await?;
            Ok((
                snapshot,
                SnapshotRefreshTimings {
                    full_reload: true,
                    ..SnapshotRefreshTimings::default()
                },
            ))
        })
    }

    fn inspect_repo_badge_status(
        &self,
        path: PathBuf,
    ) -> BoxFuture<'_, Result<RepoBadgeStatus, BackendError>> {
        let caller = self.caller.clone();
        let path_str = path.to_string_lossy().into_owned();
        Box::pin(async move {
            let ctx = rpc_open_repo(&caller, path_str).await?;
            let repo_path = ctx.work_dir.to_string_lossy().into_owned();
            let (head_hex, refs, changes) = futures::try_join!(
                rpc_head_hex(&caller, repo_path.clone()),
                rpc_list_refs(&caller, repo_path.clone()),
                rpc_list_changes(&caller, repo_path),
            )?;
            Ok(build_repo_badge_status(
                &ctx,
                head_hex.as_deref(),
                &refs,
                &changes,
            ))
        })
    }

    fn load_history_first_page_fast(
        &self,
        context: RepoContext,
        head: [u8; 20],
        limit: usize,
        _visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        Box::pin(async move {
            let (summaries, refs) = futures::try_join!(
                rpc_list_commits(&caller, repo_path.clone(), limit),
                rpc_list_refs(&caller, repo_path),
            )?;
            Ok(build_commit_history(Some(head), summaries, &refs, limit))
        })
    }

    fn load_history_page_with_visibility(
        &self,
        context: RepoContext,
        limit: usize,
        _visibility: HistoryVisibility,
    ) -> BoxFuture<'_, Result<CommitHistory, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        Box::pin(async move {
            let (head_hex, summaries, refs) = futures::try_join!(
                rpc_head_hex(&caller, repo_path.clone()),
                rpc_list_commits(&caller, repo_path.clone(), limit),
                rpc_list_refs(&caller, repo_path),
            )?;
            let head = head_hex.as_deref().and_then(parse_oid_hex_str);
            Ok(build_commit_history(head, summaries, &refs, limit))
        })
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
        context: RepoContext,
        oid: [u8; 20],
    ) -> BoxFuture<'_, Result<Vec<FileChange>, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        let oid_str = oid_hex(&oid);
        Box::pin(async move {
            match caller
                .call(RpcRequest::CommitChanges {
                    repo_path,
                    oid: oid_str,
                })
                .await?
            {
                RpcResponse::Changes(list) => {
                    Ok(list.into_iter().map(file_change_from_wire).collect())
                }
                other => Err(unexpected_rpc_response("Changes", other)),
            }
        })
    }

    fn load_worktree_file_diffs(
        &self,
        context: RepoContext,
        changes: Vec<FileChange>,
        staged: bool,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        let targets: Vec<WireBatchFileDiffTarget> = changes
            .into_iter()
            .map(|c| WireBatchFileDiffTarget::Worktree {
                relative_path: c.path.to_string_lossy().into_owned(),
                staged,
            })
            .collect();
        Box::pin(async move { rpc_batch_file_diffs(&caller, repo_path, targets).await })
    }

    fn load_commit_file_diffs(
        &self,
        context: RepoContext,
        oid: [u8; 20],
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        let oid_str = oid_hex(&oid);
        let targets: Vec<WireBatchFileDiffTarget> = changes
            .into_iter()
            .map(|c| WireBatchFileDiffTarget::Commit {
                oid: oid_str.clone(),
                relative_path: c.path.to_string_lossy().into_owned(),
            })
            .collect();
        Box::pin(async move { rpc_batch_file_diffs(&caller, repo_path, targets).await })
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
            match caller
                .call(RpcRequest::ConflictStages {
                    repo_path,
                    relative_path,
                })
                .await?
            {
                RpcResponse::ConflictStages(stages) => Ok(conflict_stages_from_wire(stages)),
                other => Err(unexpected_rpc_response("ConflictStages", other)),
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
            match caller
                .call(RpcRequest::CommitPairChanges {
                    repo_path,
                    base_oid,
                    target_oid,
                })
                .await?
            {
                RpcResponse::Changes(list) => {
                    Ok(list.into_iter().map(file_change_from_wire).collect())
                }
                other => Err(unexpected_rpc_response("Changes", other)),
            }
        })
    }

    fn load_commit_pair_file_diffs(
        &self,
        context: RepoContext,
        pair: CommitPair,
        changes: Vec<FileChange>,
    ) -> BoxFuture<'_, Result<Vec<FileDiff>, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        let base_oid = oid_hex(&pair.base);
        let target_oid = oid_hex(&pair.target);
        let targets: Vec<WireBatchFileDiffTarget> = changes
            .into_iter()
            .map(|c| WireBatchFileDiffTarget::CommitPair {
                base_oid: base_oid.clone(),
                target_oid: target_oid.clone(),
                relative_path: c.path.to_string_lossy().into_owned(),
            })
            .collect();
        Box::pin(async move { rpc_batch_file_diffs(&caller, repo_path, targets).await })
    }

    fn resolve_head_hex(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<Option<String>, BackendError>> {
        let caller = self.caller.clone();
        let repo_path = context.work_dir.to_string_lossy().into_owned();
        Box::pin(async move { rpc_head_hex(&caller, repo_path).await })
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

    fn fetch_all(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::Fetch {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn fetch_all_background(
        &self,
        context: RepoContext,
    ) -> BoxFuture<'_, Result<(), BackendError>> {
        self.fetch_all(context)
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

    fn stage_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::StageAll {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn unstage_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::UnstageAll {
            repo_path: context.work_dir.to_string_lossy().into_owned(),
        })
    }

    fn discard_all_changes(&self, context: RepoContext) -> BoxFuture<'_, Result<(), BackendError>> {
        self.call_unit(RpcRequest::DiscardAll {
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
}

impl<C: AsyncRpcCaller> AsyncRepoAdvancedService for RpcAsyncGitService<C> {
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
            use githunk_remote_proto::convert::{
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
pub use native_async::{RemoteAsyncActivityBackend, RemoteAsyncGitService};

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
            write: self as Rc<dyn AsyncRepoWriteService>,
            advanced: Rc::new(UnsupportedAdvancedService),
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
    }

    /// Browser WebSocket implementation of [`AsyncRepoReadService`],
    /// [`AsyncRepoWriteService`], and [`AsyncRepoAdvancedService`] for `apps/web`.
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
    WebSocketAsyncTerminalExecutor,
};

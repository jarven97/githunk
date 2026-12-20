mod advanced_review;
mod read_service;
mod write_service;
pub use advanced_review::RpcAsyncReviewStore;
#[cfg(not(target_family = "wasm"))]
mod native_async;
#[cfg(not(target_family = "wasm"))]
pub use native_async::*;
mod demo_service;
pub use demo_service::DemoAsyncGitService;
#[cfg(target_family = "wasm")]
mod wasm_async;
#[cfg(target_family = "wasm")]
pub use wasm_async::*;

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use githunk_backend::{
    AsyncRepoAdvancedService, AsyncRepoReadService, AsyncRepoWatchService, AsyncRepoWriteService,
    BackendError, BoxFuture, GitBackendCapabilities, RepoServiceBundle, WatchSubscription,
};
use githunk_core::diff_blobs_with_presence;
use githunk_core::diff_engine::skipped_file_diff;
use githunk_core::{
    CommitHistory, CommitInfo, CommitRefs, CompactAuthor, CompactBody, CompactSubject,
    CompactTimestamp, FileChange, FileDiff, FileDiffData, HistoryVisibility, RefInfo, RefKind,
    RemoteInfo, RepoBadgeStatus, RepoContext, RepoOrigin, RepoSnapshot, RepoWorktreeInfo,
    StashEntry, StashInfo, SubmoduleInfo, WorkbenchWorktreeEntry,
    compute_snapshot_refs_fingerprint, parse_oid, sidebar_fingerprint,
};
use githunk_plugin_remote_proto::convert::{
    commit_history_from_wire, history_visibility_to_wire, repo_context_from_wire,
};
use githunk_plugin_remote_proto::{RpcRequest, RpcResponse, decode_payload, encode_payload};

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
    summaries: Vec<githunk_core::CommitSummary>,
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

mod activity;
mod advanced_review;
mod read_service;
mod write_service;
pub use activity::RpcAsyncActivityBackend;
#[cfg(not(target_family = "wasm"))]
mod native_async;
pub use githunk_backend::{
    build_commit_history, build_file_diff, build_remote_snapshot, build_repo_badge_status,
    parse_oid_hex_str,
};
#[cfg(not(target_family = "wasm"))]
pub use native_async::*;
#[cfg(target_family = "wasm")]
mod wasm_async;
#[cfg(target_family = "wasm")]
pub use wasm_async::*;

use std::path::PathBuf;
use std::rc::Rc;

use githunk_backend::{
    AsyncRepoAdvancedService, AsyncRepoReadService, AsyncRepoWatchService, AsyncRepoWriteService,
    BackendError, BoxFuture, GitBackendCapabilities, RepoServiceBundle, WatchSubscription,
};
use githunk_core::{CommitHistory, HistoryVisibility, RepoContext, RepoOrigin};
use githunk_remote_proto::convert::{
    commit_history_from_wire, history_visibility_to_wire, repo_context_from_wire,
};
use githunk_remote_proto::{RpcRequest, RpcResponse, decode_payload, encode_payload};

/// Transport-agnostic asynchronous RPC invoker shared by Native (SSH/UDS) and
/// Web (WebSocket) `AsyncRepo*Service` implementations.
pub trait AsyncRpcCaller: Clone + 'static {
    fn call(&self, request: RpcRequest) -> BoxFuture<'static, Result<RpcResponse, BackendError>>;

    fn call_background(
        &self,
        request: RpcRequest,
    ) -> BoxFuture<'static, Result<RpcResponse, BackendError>> {
        self.call(request)
    }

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

pub fn encode_rpc_json<T: serde::Serialize>(val: &T) -> Result<String, BackendError> {
    serde_json::to_string(val)
        .map_err(|e| BackendError::Transport(format!("encode rpc json failed: {e}")))
}

pub fn decode_rpc_json<T: serde::de::DeserializeOwned>(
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
        RpcRequest::WriteWorktreeFile {
            repo_path,
            relative_path,
            ..
        } => Some((
            PathBuf::from(repo_path),
            format!("write -- {relative_path}"),
        )),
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

pub fn unexpected_rpc_response(expected: &str, got: RpcResponse) -> BackendError {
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

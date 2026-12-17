use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use std::collections::HashSet;

use futures::channel::oneshot;
use githunk_backend::BackendError;
use githunk_git_types::{
    ActivityBranchScope, ActivityCommitDetail, ActivityRepoEntry, CommitLineStats, CommitSummary,
    FileChange, FileDiffData, IncrementalHeaderScanOutcome, RefInfo, RepoContext, RepoSummary,
    StashEntry, SubmoduleInfo, WorktreeInfo,
};
use githunk_remote_proto::{
    CompressionMode, PROTOCOL_VERSION, RequestEnvelope, ResponseEnvelope, RpcRequest, RpcResponse,
    ServerCapabilities, decode_frame, encode_frame_with,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{BinaryType, CloseEvent, ErrorEvent, MessageEvent, WebSocket};

use crate::client::map_rpc_error;
use githunk_remote_proto::convert::{
    activity_repo_entry_from_wire, branch_scope_to_wire, commit_detail_from_wire,
    commit_summary_from_wire, file_change_from_wire, file_diff_data_from_wire,
    header_scan_outcome_from_wire, line_stats_from_wire, ref_info_from_wire,
    repo_context_from_wire, repo_context_to_wire, repo_summary_from_wire, stash_entry_from_wire,
    submodule_info_from_wire, worktree_info_from_wire,
};

/// Frame encoding/decoding helper for browser WebSocket binary messages in `apps/web`.
pub struct WebSocketCodec;

impl WebSocketCodec {
    pub fn encode_request(request: &RequestEnvelope) -> Result<Vec<u8>, BackendError> {
        encode_frame_with(request, CompressionMode::Deflate)
            .map_err(|e| BackendError::Transport(format!("ws encode failed: {e}")))
    }

    pub fn decode_response(bytes: &[u8]) -> Result<ResponseEnvelope, BackendError> {
        decode_frame(bytes).map_err(|e| BackendError::Transport(format!("ws decode failed: {e}")))
    }
}

type PendingMap = HashMap<u64, oneshot::Sender<Result<ResponseEnvelope, BackendError>>>;

/// Asynchronous browser WebSocket RPC client for `githunk-server web` (`/ws`).
pub struct WebSocketRpcClient {
    ws: WebSocket,
    next_id: Rc<Cell<u64>>,
    pending: Rc<RefCell<PendingMap>>,
    closed: Rc<Cell<bool>>,
    close_waiters: Rc<RefCell<Vec<oneshot::Sender<String>>>>,
    _on_message: Closure<dyn FnMut(MessageEvent)>,
    _on_error: Closure<dyn FnMut(ErrorEvent)>,
    _on_close: Closure<dyn FnMut(CloseEvent)>,
}

fn detach_ws_handlers(ws: &WebSocket) {
    ws.set_onopen(None);
    ws.set_onmessage(None);
    ws.set_onerror(None);
    ws.set_onclose(None);
}

impl Drop for WebSocketRpcClient {
    fn drop(&mut self) {
        detach_ws_handlers(&self.ws);
        let _ = self.ws.close();
    }
}

impl WebSocketRpcClient {
    /// Returns `true` if the underlying WebSocket has closed.
    pub fn is_closed(&self) -> bool {
        self.closed.get()
    }

    /// Resolves with a close reason when the WebSocket disconnects (or immediately if already closed).
    pub fn wait_closed(&self) -> oneshot::Receiver<String> {
        let (tx, rx) = oneshot::channel();
        if self.closed.get() {
            let _ = tx.send("ws already closed".to_owned());
        } else {
            self.close_waiters.borrow_mut().push(tx);
        }
        rx
    }

    /// Opens a binary WebSocket connection to `url` and resolves once the
    /// handshake completes.
    pub async fn connect(url: &str) -> Result<Self, BackendError> {
        let ws = WebSocket::new(url)
            .map_err(|e| BackendError::Transport(format!("ws open failed: {e:?}")))?;
        ws.set_binary_type(BinaryType::Arraybuffer);

        let pending: Rc<RefCell<PendingMap>> = Rc::new(RefCell::new(HashMap::new()));
        let closed = Rc::new(Cell::new(false));
        let close_waiters: Rc<RefCell<Vec<oneshot::Sender<String>>>> =
            Rc::new(RefCell::new(Vec::new()));
        let (open_tx, open_rx) = oneshot::channel::<Result<(), BackendError>>();
        let open_tx = Rc::new(RefCell::new(Some(open_tx)));

        let on_open_tx = Rc::clone(&open_tx);
        let on_open = Closure::wrap(Box::new(move || {
            if let Some(tx) = on_open_tx.borrow_mut().take() {
                let _ = tx.send(Ok(()));
            }
        }) as Box<dyn FnMut()>);
        ws.set_onopen(Some(on_open.as_ref().unchecked_ref()));

        let msg_pending = Rc::clone(&pending);
        let on_message = Closure::wrap(Box::new(move |event: MessageEvent| {
            let Ok(buffer) = event.data().dyn_into::<js_sys::ArrayBuffer>() else {
                return;
            };
            let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
            let decoded = WebSocketCodec::decode_response(&bytes);
            match decoded {
                Ok(envelope) => {
                    if let Some(tx) = msg_pending.borrow_mut().remove(&envelope.id) {
                        let _ = tx.send(Ok(envelope));
                    }
                }
                Err(err) => {
                    let mut map = msg_pending.borrow_mut();
                    for (_, tx) in map.drain() {
                        let _ = tx.send(Err(err.clone()));
                    }
                }
            }
        }) as Box<dyn FnMut(MessageEvent)>);
        ws.set_onmessage(Some(on_message.as_ref().unchecked_ref()));

        let err_open_tx = Rc::clone(&open_tx);
        let err_pending = Rc::clone(&pending);
        let on_error = Closure::wrap(Box::new(move |event: ErrorEvent| {
            let msg = format!("ws error: {}", event.message());
            if let Some(tx) = err_open_tx.borrow_mut().take() {
                let _ = tx.send(Err(BackendError::Transport(msg.clone())));
            }
            let mut map = err_pending.borrow_mut();
            for (_, tx) in map.drain() {
                let _ = tx.send(Err(BackendError::Transport(msg.clone())));
            }
        }) as Box<dyn FnMut(ErrorEvent)>);
        ws.set_onerror(Some(on_error.as_ref().unchecked_ref()));

        let close_open_tx = Rc::clone(&open_tx);
        let close_pending = Rc::clone(&pending);
        let close_flag = Rc::clone(&closed);
        let close_notify = Rc::clone(&close_waiters);
        let on_close = Closure::wrap(Box::new(move |event: CloseEvent| {
            let msg = format!("ws closed (code {})", event.code());
            close_flag.set(true);
            if let Some(tx) = close_open_tx.borrow_mut().take() {
                let _ = tx.send(Err(BackendError::Transport(msg.clone())));
            }
            let mut map = close_pending.borrow_mut();
            for (_, tx) in map.drain() {
                let _ = tx.send(Err(BackendError::Transport(msg.clone())));
            }
            let waiters: Vec<_> = close_notify.borrow_mut().drain(..).collect();
            for tx in waiters {
                let _ = tx.send(msg.clone());
            }
        }) as Box<dyn FnMut(CloseEvent)>);
        ws.set_onclose(Some(on_close.as_ref().unchecked_ref()));

        match open_rx.await {
            Ok(Ok(())) => {
                ws.set_onopen(None);
                drop(on_open);
                Ok(Self {
                    ws,
                    next_id: Rc::new(Cell::new(1)),
                    pending,
                    closed,
                    close_waiters,
                    _on_message: on_message,
                    _on_error: on_error,
                    _on_close: on_close,
                })
            }
            Ok(Err(err)) => {
                detach_ws_handlers(&ws);
                let _ = ws.close();
                Err(err)
            }
            Err(_) => {
                detach_ws_handlers(&ws);
                let _ = ws.close();
                Err(BackendError::Transport(
                    "ws open channel dropped".to_owned(),
                ))
            }
        }
    }

    pub async fn call(&self, request: RpcRequest) -> Result<RpcResponse, BackendError> {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        let envelope = RequestEnvelope { id, request };
        let encoded = WebSocketCodec::encode_request(&envelope)?;

        let (tx, rx) = oneshot::channel();
        self.pending.borrow_mut().insert(id, tx);

        if let Err(err) = self.ws.send_with_u8_array(&encoded) {
            self.pending.borrow_mut().remove(&id);
            return Err(BackendError::Transport(format!("ws send failed: {err:?}")));
        }

        let response = rx
            .await
            .map_err(|_| BackendError::Transport("ws response channel closed".to_owned()))??;
        if response.id != id {
            return Err(BackendError::Transport(format!(
                "ws response id mismatch: expected {id}, got {}",
                response.id
            )));
        }
        response.result.map_err(map_rpc_error)
    }

    pub async fn handshake(
        &self,
        client_name: &str,
        auth_token: Option<String>,
    ) -> Result<ServerCapabilities, BackendError> {
        match self
            .call(RpcRequest::Handshake {
                protocol_version: PROTOCOL_VERSION,
                client_name: client_name.to_owned(),
                auth_token,
            })
            .await?
        {
            RpcResponse::Handshake(caps) => Ok(caps),
            other => Err(BackendError::Transport(format!(
                "expected Handshake response, got {other:?}"
            ))),
        }
    }

    pub async fn ping(&self) -> Result<(), BackendError> {
        match self.call(RpcRequest::Ping).await? {
            RpcResponse::Pong => Ok(()),
            other => Err(BackendError::Transport(format!(
                "expected Pong response, got {other:?}"
            ))),
        }
    }

    pub async fn discover_repos(&self) -> Result<Vec<RepoSummary>, BackendError> {
        match self.call(RpcRequest::DiscoverRepos).await? {
            RpcResponse::DiscoveredRepos(repos) => {
                Ok(repos.into_iter().map(repo_summary_from_wire).collect())
            }
            other => Err(BackendError::Transport(format!(
                "expected DiscoveredRepos response, got {other:?}"
            ))),
        }
    }

    pub async fn open_repo(&self, path: &str) -> Result<RepoContext, BackendError> {
        match self
            .call(RpcRequest::OpenRepo {
                path: path.to_owned(),
            })
            .await?
        {
            RpcResponse::RepoOpened(ctx) => Ok(repo_context_from_wire(&ctx)),
            other => Err(BackendError::Transport(format!(
                "expected RepoOpened response, got {other:?}"
            ))),
        }
    }

    pub async fn list_changes(&self, repo_path: &str) -> Result<Vec<FileChange>, BackendError> {
        match self
            .call(RpcRequest::ListChanges {
                repo_path: repo_path.to_owned(),
            })
            .await?
        {
            RpcResponse::Changes(list) => Ok(list.into_iter().map(file_change_from_wire).collect()),
            other => Err(BackendError::Transport(format!(
                "expected Changes response, got {other:?}"
            ))),
        }
    }

    pub async fn head_hex(&self, repo_path: &str) -> Result<Option<String>, BackendError> {
        match self
            .call(RpcRequest::HeadHex {
                repo_path: repo_path.to_owned(),
            })
            .await?
        {
            RpcResponse::HeadHex(hex) => Ok(hex),
            other => Err(BackendError::Transport(format!(
                "expected HeadHex response, got {other:?}"
            ))),
        }
    }

    pub async fn list_refs(&self, repo_path: &str) -> Result<Vec<RefInfo>, BackendError> {
        match self
            .call(RpcRequest::ListRefs {
                repo_path: repo_path.to_owned(),
            })
            .await?
        {
            RpcResponse::Refs(list) => Ok(list.into_iter().map(ref_info_from_wire).collect()),
            other => Err(BackendError::Transport(format!(
                "expected Refs response, got {other:?}"
            ))),
        }
    }

    pub async fn list_stashes(&self, repo_path: &str) -> Result<Vec<StashEntry>, BackendError> {
        match self
            .call(RpcRequest::ListStashes {
                repo_path: repo_path.to_owned(),
            })
            .await?
        {
            RpcResponse::Stashes(list) => Ok(list.into_iter().map(stash_entry_from_wire).collect()),
            other => Err(BackendError::Transport(format!(
                "expected Stashes response, got {other:?}"
            ))),
        }
    }

    pub async fn list_worktrees(&self, repo_path: &str) -> Result<Vec<WorktreeInfo>, BackendError> {
        match self
            .call(RpcRequest::ListWorktrees {
                repo_path: repo_path.to_owned(),
            })
            .await?
        {
            RpcResponse::Worktrees(list) => {
                Ok(list.into_iter().map(worktree_info_from_wire).collect())
            }
            other => Err(BackendError::Transport(format!(
                "expected Worktrees response, got {other:?}"
            ))),
        }
    }

    pub async fn list_submodules(
        &self,
        repo_path: &str,
    ) -> Result<Vec<SubmoduleInfo>, BackendError> {
        match self
            .call(RpcRequest::ListSubmodules {
                repo_path: repo_path.to_owned(),
            })
            .await?
        {
            RpcResponse::Submodules(list) => {
                Ok(list.into_iter().map(submodule_info_from_wire).collect())
            }
            other => Err(BackendError::Transport(format!(
                "expected Submodules response, got {other:?}"
            ))),
        }
    }

    pub async fn list_commits(
        &self,
        repo_path: &str,
        limit: u32,
    ) -> Result<Vec<CommitSummary>, BackendError> {
        match self
            .call(RpcRequest::ListCommits {
                repo_path: repo_path.to_owned(),
                limit,
            })
            .await?
        {
            RpcResponse::Commits(list) => {
                Ok(list.into_iter().map(commit_summary_from_wire).collect())
            }
            other => Err(BackendError::Transport(format!(
                "expected Commits response, got {other:?}"
            ))),
        }
    }

    pub async fn file_diff(
        &self,
        repo_path: &str,
        relative_path: &str,
        staged: bool,
    ) -> Result<FileDiffData, BackendError> {
        match self
            .call(RpcRequest::FileDiff {
                repo_path: repo_path.to_owned(),
                relative_path: relative_path.to_owned(),
                staged,
            })
            .await?
        {
            RpcResponse::FileDiff(diff) => Ok(file_diff_data_from_wire(diff)),
            other => Err(BackendError::Transport(format!(
                "expected FileDiff response, got {other:?}"
            ))),
        }
    }

    pub async fn commit_changes(
        &self,
        repo_path: &str,
        oid: &str,
    ) -> Result<Vec<FileChange>, BackendError> {
        match self
            .call(RpcRequest::CommitChanges {
                repo_path: repo_path.to_owned(),
                oid: oid.to_owned(),
            })
            .await?
        {
            RpcResponse::Changes(list) => Ok(list.into_iter().map(file_change_from_wire).collect()),
            other => Err(unexpected_ws_response("Changes", other)),
        }
    }

    pub async fn commit_file_diff(
        &self,
        repo_path: &str,
        oid: &str,
        relative_path: &str,
    ) -> Result<FileDiffData, BackendError> {
        match self
            .call(RpcRequest::CommitFileDiff {
                repo_path: repo_path.to_owned(),
                oid: oid.to_owned(),
                relative_path: relative_path.to_owned(),
            })
            .await?
        {
            RpcResponse::FileDiff(diff) => Ok(file_diff_data_from_wire(diff)),
            other => Err(unexpected_ws_response("FileDiff", other)),
        }
    }

    pub async fn stage_file(
        &self,
        repo_path: &str,
        relative_path: &str,
    ) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::StageFile {
                repo_path: repo_path.to_owned(),
                relative_path: relative_path.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn unstage_file(
        &self,
        repo_path: &str,
        relative_path: &str,
    ) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::UnstageFile {
                repo_path: repo_path.to_owned(),
                relative_path: relative_path.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn discard_file(
        &self,
        repo_path: &str,
        relative_path: &str,
    ) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::DiscardFile {
                repo_path: repo_path.to_owned(),
                relative_path: relative_path.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn checkout_ref(&self, repo_path: &str, ref_name: &str) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::CheckoutRef {
                repo_path: repo_path.to_owned(),
                ref_name: ref_name.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn commit(&self, repo_path: &str, message: &str) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::Commit {
                repo_path: repo_path.to_owned(),
                message: message.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn load_settings_json(&self) -> Result<Option<String>, BackendError> {
        match self.call(RpcRequest::LoadSettings).await? {
            RpcResponse::JsonDocument(doc) => Ok(doc),
            other => Err(unexpected_ws_response("JsonDocument", other)),
        }
    }

    pub async fn save_settings_json(&self, json: String) -> Result<(), BackendError> {
        match self.call(RpcRequest::SaveSettings { json }).await? {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn load_keymap_json(&self) -> Result<Option<String>, BackendError> {
        match self.call(RpcRequest::LoadKeymap).await? {
            RpcResponse::JsonDocument(doc) => Ok(doc),
            other => Err(unexpected_ws_response("JsonDocument", other)),
        }
    }

    pub async fn save_keymap_json(&self, json: String) -> Result<(), BackendError> {
        match self.call(RpcRequest::SaveKeymap { json }).await? {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn load_workspaces_json(&self) -> Result<Option<String>, BackendError> {
        match self.call(RpcRequest::LoadWorkspaces).await? {
            RpcResponse::JsonDocument(doc) => Ok(doc),
            other => Err(unexpected_ws_response("JsonDocument", other)),
        }
    }

    pub async fn save_workspaces_json(&self, json: String) -> Result<(), BackendError> {
        match self.call(RpcRequest::SaveWorkspaces { json }).await? {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn activity_resolve_repos(
        &self,
        roots: Vec<String>,
    ) -> Result<Vec<ActivityRepoEntry>, BackendError> {
        match self
            .call(RpcRequest::ActivityResolveRepos { roots })
            .await?
        {
            RpcResponse::ActivityRepos(entries) => Ok(entries
                .into_iter()
                .map(activity_repo_entry_from_wire)
                .collect()),
            other => Err(unexpected_ws_response("ActivityRepos", other)),
        }
    }

    pub async fn activity_read_user_emails(
        &self,
        repo_roots: Vec<String>,
    ) -> Result<HashSet<String>, BackendError> {
        match self
            .call(RpcRequest::ActivityReadUserEmails { repo_roots })
            .await?
        {
            RpcResponse::UserEmails(emails) => Ok(emails.into_iter().collect()),
            other => Err(unexpected_ws_response("UserEmails", other)),
        }
    }

    pub async fn activity_scan_headers_incremental(
        &self,
        context: &RepoContext,
        scope: &ActivityBranchScope,
        use_mailmap: bool,
        cached_fingerprint: Option<u64>,
    ) -> Result<IncrementalHeaderScanOutcome, BackendError> {
        match self
            .call(RpcRequest::ActivityScanHeadersIncremental {
                context: repo_context_to_wire(context),
                scope: branch_scope_to_wire(scope),
                use_mailmap,
                cached_fingerprint,
            })
            .await?
        {
            RpcResponse::HeaderScan(outcome) => Ok(header_scan_outcome_from_wire(outcome)),
            other => Err(unexpected_ws_response("HeaderScan", other)),
        }
    }

    pub async fn activity_scan_line_stats_for_oids(
        &self,
        context: &RepoContext,
        oids: Vec<[u8; 20]>,
    ) -> Result<HashMap<[u8; 20], CommitLineStats>, BackendError> {
        match self
            .call(RpcRequest::ActivityScanLineStatsForOids {
                context: repo_context_to_wire(context),
                oids,
            })
            .await?
        {
            RpcResponse::LineStats(pairs) => Ok(pairs
                .into_iter()
                .map(|(oid, stats)| (oid, line_stats_from_wire(stats)))
                .collect()),
            other => Err(unexpected_ws_response("LineStats", other)),
        }
    }

    pub async fn activity_scan_line_stats_since(
        &self,
        context: &RepoContext,
        scope: &ActivityBranchScope,
        since_ts: Option<i64>,
    ) -> Result<HashMap<[u8; 20], CommitLineStats>, BackendError> {
        match self
            .call(RpcRequest::ActivityScanLineStatsSince {
                context: repo_context_to_wire(context),
                scope: branch_scope_to_wire(scope),
                since_ts,
            })
            .await?
        {
            RpcResponse::LineStats(pairs) => Ok(pairs
                .into_iter()
                .map(|(oid, stats)| (oid, line_stats_from_wire(stats)))
                .collect()),
            other => Err(unexpected_ws_response("LineStats", other)),
        }
    }

    pub async fn activity_load_commits_summary(
        &self,
        context: &RepoContext,
        oids: Vec<[u8; 20]>,
        use_mailmap: bool,
    ) -> Result<Vec<ActivityCommitDetail>, BackendError> {
        match self
            .call(RpcRequest::ActivityLoadCommitsSummary {
                context: repo_context_to_wire(context),
                oids,
                use_mailmap,
            })
            .await?
        {
            RpcResponse::CommitsSummary(details) => {
                Ok(details.into_iter().map(commit_detail_from_wire).collect())
            }
            other => Err(unexpected_ws_response("CommitsSummary", other)),
        }
    }

    pub async fn fetch(&self, repo_path: &str) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::Fetch {
                repo_path: repo_path.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn pull(&self, repo_path: &str) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::Pull {
                repo_path: repo_path.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn push(&self, repo_path: &str) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::Push {
                repo_path: repo_path.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn stash_push(
        &self,
        repo_path: &str,
        message: Option<String>,
    ) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::StashPush {
                repo_path: repo_path.to_owned(),
                message,
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn stash_pop(
        &self,
        repo_path: &str,
        reference: Option<String>,
    ) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::StashPop {
                repo_path: repo_path.to_owned(),
                reference,
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn reveal_in_file_manager(
        &self,
        repo_path: &str,
        rel_path: Option<String>,
    ) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::RevealInFileManager {
                repo_path: repo_path.to_owned(),
                rel_path,
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn open_in_editor(
        &self,
        repo_path: &str,
        rel_path: Option<String>,
        editor: Option<String>,
    ) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::OpenInEditor {
                repo_path: repo_path.to_owned(),
                rel_path,
                editor,
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn create_branch(
        &self,
        repo_path: &str,
        name: &str,
        start_point: Option<String>,
        checkout: bool,
    ) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::CreateBranch {
                repo_path: repo_path.to_owned(),
                name: name.to_owned(),
                start_point,
                checkout,
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn create_tag(
        &self,
        repo_path: &str,
        name: &str,
        target: Option<String>,
        message: Option<String>,
    ) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::CreateTag {
                repo_path: repo_path.to_owned(),
                name: name.to_owned(),
                target,
                message,
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn stage_all(&self, repo_path: &str) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::StageAll {
                repo_path: repo_path.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn unstage_all(&self, repo_path: &str) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::UnstageAll {
                repo_path: repo_path.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn discard_all(&self, repo_path: &str) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::DiscardAll {
                repo_path: repo_path.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn stage_patch(&self, repo_path: &str, patch: Vec<u8>) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::StagePatch {
                repo_path: repo_path.to_owned(),
                patch,
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn unstage_patch(&self, repo_path: &str, patch: Vec<u8>) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::UnstagePatch {
                repo_path: repo_path.to_owned(),
                patch,
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn discard_patch(&self, repo_path: &str, patch: Vec<u8>) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::DiscardPatch {
                repo_path: repo_path.to_owned(),
                patch,
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn commit_with_options(
        &self,
        repo_path: &str,
        message: &str,
        no_verify: bool,
        amend: bool,
    ) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::CommitWithOptions {
                repo_path: repo_path.to_owned(),
                message: message.to_owned(),
                no_verify,
                amend,
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn delete_branch(&self, repo_path: &str, name: &str) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::DeleteBranch {
                repo_path: repo_path.to_owned(),
                name: name.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn rename_branch(
        &self,
        repo_path: &str,
        from: &str,
        to: &str,
    ) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::RenameBranch {
                repo_path: repo_path.to_owned(),
                from: from.to_owned(),
                to: to.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn delete_tag(&self, repo_path: &str, name: &str) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::DeleteTag {
                repo_path: repo_path.to_owned(),
                name: name.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn stash_apply(&self, repo_path: &str, reference: &str) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::StashApply {
                repo_path: repo_path.to_owned(),
                reference: reference.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn stash_drop(&self, repo_path: &str, reference: &str) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::StashDrop {
                repo_path: repo_path.to_owned(),
                reference: reference.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn merge_branch(&self, repo_path: &str, branch: &str) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::MergeBranch {
                repo_path: repo_path.to_owned(),
                branch: branch.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn rebase_onto(&self, repo_path: &str, target: &str) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::RebaseOnto {
                repo_path: repo_path.to_owned(),
                target: target.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn cherry_pick(&self, repo_path: &str, oid: &str) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::CherryPick {
                repo_path: repo_path.to_owned(),
                oid: oid.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn revert_commit(&self, repo_path: &str, oid: &str) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::RevertCommit {
                repo_path: repo_path.to_owned(),
                oid: oid.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn reset_commit(
        &self,
        repo_path: &str,
        oid: &str,
        mode: githunk_git_types::ResetMode,
    ) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::ResetCommit {
                repo_path: repo_path.to_owned(),
                oid: oid.to_owned(),
                mode: githunk_remote_proto::convert::reset_mode_to_wire(mode),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn pull_with_mode(
        &self,
        repo_path: &str,
        mode: githunk_git_types::PullMode,
    ) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::PullWithMode {
                repo_path: repo_path.to_owned(),
                mode: githunk_remote_proto::convert::pull_mode_to_wire(mode),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn push_force(&self, repo_path: &str) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::PushForce {
                repo_path: repo_path.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn conflict_stages(
        &self,
        repo_path: &str,
        relative_path: &str,
    ) -> Result<githunk_git_types::ConflictStages, BackendError> {
        match self
            .call(RpcRequest::ConflictStages {
                repo_path: repo_path.to_owned(),
                relative_path: relative_path.to_owned(),
            })
            .await?
        {
            RpcResponse::ConflictStages(stages) => Ok(
                githunk_remote_proto::convert::conflict_stages_from_wire(stages),
            ),
            other => Err(unexpected_ws_response("ConflictStages", other)),
        }
    }

    pub async fn write_resolved_file(
        &self,
        repo_path: &str,
        relative_path: &str,
        content: &str,
    ) -> Result<(), BackendError> {
        match self
            .call(RpcRequest::WriteResolvedFile {
                repo_path: repo_path.to_owned(),
                relative_path: relative_path.to_owned(),
                content: content.to_owned(),
            })
            .await?
        {
            RpcResponse::Unit => Ok(()),
            other => Err(unexpected_ws_response("Unit", other)),
        }
    }

    pub async fn commit_pair_changes(
        &self,
        repo_path: &str,
        base_oid: &str,
        target_oid: &str,
    ) -> Result<Vec<FileChange>, BackendError> {
        match self
            .call(RpcRequest::CommitPairChanges {
                repo_path: repo_path.to_owned(),
                base_oid: base_oid.to_owned(),
                target_oid: target_oid.to_owned(),
            })
            .await?
        {
            RpcResponse::Changes(list) => Ok(list.into_iter().map(file_change_from_wire).collect()),
            other => Err(unexpected_ws_response("Changes", other)),
        }
    }

    pub async fn commit_pair_file_diff(
        &self,
        repo_path: &str,
        base_oid: &str,
        target_oid: &str,
        relative_path: &str,
    ) -> Result<FileDiffData, BackendError> {
        match self
            .call(RpcRequest::CommitPairFileDiff {
                repo_path: repo_path.to_owned(),
                base_oid: base_oid.to_owned(),
                target_oid: target_oid.to_owned(),
                relative_path: relative_path.to_owned(),
            })
            .await?
        {
            RpcResponse::FileDiff(diff) => Ok(file_diff_data_from_wire(diff)),
            other => Err(unexpected_ws_response("FileDiff", other)),
        }
    }

    pub async fn run_terminal_command(
        &self,
        cwd: &str,
        command: &str,
    ) -> Result<githunk_backend::TerminalCommandOutput, BackendError> {
        match self
            .call(RpcRequest::RunTerminalCommand {
                cwd: cwd.to_owned(),
                command: command.to_owned(),
            })
            .await?
        {
            RpcResponse::TerminalOutput(out) => Ok(githunk_backend::TerminalCommandOutput {
                stdout: out.stdout,
                stderr: out.stderr,
                exit_code: out.exit_code,
                cwd: out.cwd,
                truncated: out.truncated,
            }),
            other => Err(unexpected_ws_response("TerminalOutput", other)),
        }
    }
}

fn unexpected_ws_response(expected: &str, got: RpcResponse) -> BackendError {
    BackendError::Transport(format!("expected {expected} response, got {got:?}"))
}

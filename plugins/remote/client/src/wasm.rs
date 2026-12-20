use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use futures::channel::{mpsc, oneshot};
use githunk_backend::{BackendError, WatchSubscription};
use githunk_git_types::{
    ActivityBranchScope, ActivityCommitDetail, ActivityRepoEntry, CommitLineStats,
    IncrementalHeaderScanOutcome, RepoContext, RepoSummary, WatchEvent,
};
use githunk_plugin_remote_proto::{
    CompressionMode, PROTOCOL_VERSION, RequestEnvelope, ResponseEnvelope, RpcRequest, RpcResponse,
    ServerCapabilities, decode_frame, encode_frame_with,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{BinaryType, CloseEvent, ErrorEvent, MessageEvent, WebSocket};

use crate::client::map_rpc_error;
use githunk_plugin_remote_proto::convert::{
    activity_repo_entry_from_wire, branch_scope_to_wire, commit_detail_from_wire,
    header_scan_outcome_from_wire, line_stats_from_wire, repo_context_to_wire,
    repo_summary_from_wire,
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
type WatchListenerMap = HashMap<u64, mpsc::UnboundedSender<WatchEvent>>;

/// Asynchronous browser WebSocket RPC client for `githunk-server web` (`/ws`).
pub struct WebSocketRpcClient {
    ws: WebSocket,
    next_id: Rc<Cell<u64>>,
    next_watch_id: Rc<Cell<u64>>,
    pending: Rc<RefCell<PendingMap>>,
    watch_listeners: Rc<RefCell<WatchListenerMap>>,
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
    /// WebSocket opens.
    pub async fn connect(url: &str) -> Result<Self, BackendError> {
        let ws = WebSocket::new(url)
            .map_err(|e| BackendError::Transport(format!("ws open failed: {e:?}")))?;
        ws.set_binary_type(BinaryType::Arraybuffer);

        let pending: Rc<RefCell<PendingMap>> = Rc::new(RefCell::new(HashMap::new()));
        let watch_listeners: Rc<RefCell<WatchListenerMap>> = Rc::new(RefCell::new(HashMap::new()));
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
        let msg_watch_listeners = Rc::clone(&watch_listeners);
        let on_message = Closure::wrap(Box::new(move |event: MessageEvent| {
            let Ok(buffer) = event.data().dyn_into::<js_sys::ArrayBuffer>() else {
                return;
            };
            let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
            let decoded = WebSocketCodec::decode_response(&bytes);
            match decoded {
                Ok(envelope) => {
                    if envelope.id == 0 {
                        if let Ok(RpcResponse::WatchEvent {
                            subscription_id,
                            event_bytes,
                        }) = envelope.result
                            && let Ok(watch_event) = githunk_plugin_remote_proto::decode_payload::<
                                WatchEvent,
                            >(&event_bytes)
                        {
                            let mut listeners = msg_watch_listeners.borrow_mut();
                            if let Some(tx) = listeners.get(&subscription_id)
                                && tx.unbounded_send(watch_event).is_err()
                            {
                                listeners.remove(&subscription_id);
                            }
                        }
                    } else if let Some(tx) = msg_pending.borrow_mut().remove(&envelope.id) {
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
        let close_watch_listeners = Rc::clone(&watch_listeners);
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
            close_watch_listeners.borrow_mut().clear();
            let waiters: Vec<_> = close_notify.borrow_mut().drain(..).collect();
            for tx in waiters {
                let _ = tx.send(msg.clone());
            }
        }) as Box<dyn FnMut(CloseEvent)>);
        ws.set_onclose(Some(on_close.as_ref().unchecked_ref()));

        struct ConnectGuard {
            ws: WebSocket,
            armed: bool,
        }
        impl Drop for ConnectGuard {
            fn drop(&mut self) {
                if self.armed {
                    detach_ws_handlers(&self.ws);
                    let _ = self.ws.close();
                }
            }
        }
        let mut connect_guard = ConnectGuard {
            ws: ws.clone(),
            armed: true,
        };

        match open_rx.await {
            Ok(Ok(())) => {
                connect_guard.armed = false;
                ws.set_onopen(None);
                drop(on_open);
                Ok(Self {
                    ws,
                    next_id: Rc::new(Cell::new(1)),
                    next_watch_id: Rc::new(Cell::new(1)),
                    pending,
                    watch_listeners,
                    closed,
                    close_waiters,
                    _on_message: on_message,
                    _on_error: on_error,
                    _on_close: on_close,
                })
            }
            Ok(Err(err)) => {
                connect_guard.armed = false;
                detach_ws_handlers(&ws);
                let _ = ws.close();
                Err(err)
            }
            Err(_) => {
                connect_guard.armed = false;
                detach_ws_handlers(&ws);
                let _ = ws.close();
                Err(BackendError::Transport(
                    "ws open channel dropped".to_owned(),
                ))
            }
        }
    }

    pub async fn call(&self, request: RpcRequest) -> Result<RpcResponse, BackendError> {
        if self.closed.get() || self.ws.ready_state() != WebSocket::OPEN {
            return Err(BackendError::Transport("ws transport is closed".to_owned()));
        }
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        let envelope = RequestEnvelope { id, request };
        let encoded = WebSocketCodec::encode_request(&envelope)?;

        struct PendingGuard {
            id: u64,
            pending: Rc<RefCell<PendingMap>>,
            armed: bool,
        }
        impl Drop for PendingGuard {
            fn drop(&mut self) {
                if self.armed {
                    self.pending.borrow_mut().remove(&self.id);
                }
            }
        }

        let (tx, rx) = oneshot::channel();
        self.pending.borrow_mut().insert(id, tx);
        let mut pending_guard = PendingGuard {
            id,
            pending: Rc::clone(&self.pending),
            armed: true,
        };

        if let Err(err) = self.ws.send_with_u8_array(&encoded) {
            return Err(BackendError::Transport(format!("ws send failed: {err:?}")));
        }

        let response = rx
            .await
            .map_err(|_| BackendError::Transport("ws response channel closed".to_owned()))??;
        pending_guard.armed = false;
        if response.id != id {
            return Err(BackendError::Transport(format!(
                "ws response id mismatch: expected {id}, got {}",
                response.id
            )));
        }
        response.result.map_err(map_rpc_error)
    }

    /// Subscribes to real-time file-watcher events from `githunk-server` over
    /// the existing WebSocket connection. Dropping the returned
    /// [`WatchSubscription`] automatically sends `WatchUnsubscribe`.
    pub async fn subscribe_watch(
        self: &Rc<Self>,
        paths: Vec<PathBuf>,
    ) -> Result<WatchSubscription, BackendError> {
        if self.closed.get() || self.ws.ready_state() != WebSocket::OPEN {
            return Err(BackendError::Transport("ws transport is closed".to_owned()));
        }
        let subscription_id = self.next_watch_id.get();
        self.next_watch_id.set(subscription_id + 1);

        let (tx, rx) = mpsc::unbounded();
        self.watch_listeners
            .borrow_mut()
            .insert(subscription_id, tx);

        let path_strings: Vec<String> = paths
            .into_iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        if let Err(err) = self
            .call(RpcRequest::WatchSubscribe {
                subscription_id,
                paths: path_strings,
            })
            .await
        {
            self.watch_listeners.borrow_mut().remove(&subscription_id);
            return Err(err);
        }

        struct WsWatchGuard {
            subscription_id: u64,
            ws: WebSocket,
            closed: Rc<Cell<bool>>,
            next_id: Rc<Cell<u64>>,
            watch_listeners: Rc<RefCell<WatchListenerMap>>,
        }
        impl Drop for WsWatchGuard {
            fn drop(&mut self) {
                self.watch_listeners
                    .borrow_mut()
                    .remove(&self.subscription_id);
                if !self.closed.get() && self.ws.ready_state() == WebSocket::OPEN {
                    let id = self.next_id.get();
                    self.next_id.set(id + 1);
                    let envelope = RequestEnvelope {
                        id,
                        request: RpcRequest::WatchUnsubscribe {
                            subscription_id: self.subscription_id,
                        },
                    };
                    if let Ok(encoded) = WebSocketCodec::encode_request(&envelope) {
                        let _ = self.ws.send_with_u8_array(&encoded);
                    }
                }
            }
        }

        let guard = WsWatchGuard {
            subscription_id,
            ws: self.ws.clone(),
            closed: Rc::clone(&self.closed),
            next_id: Rc::clone(&self.next_id),
            watch_listeners: Rc::clone(&self.watch_listeners),
        };
        Ok(WatchSubscription::new(rx, guard))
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

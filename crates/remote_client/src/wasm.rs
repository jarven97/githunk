use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use futures::channel::oneshot;
use githunk_backend::BackendError;
use githunk_git_types::{FileChange, RepoContext};
use githunk_remote_proto::{
    PROTOCOL_VERSION, RequestEnvelope, ResponseEnvelope, RpcError, RpcErrorCode, RpcRequest,
    RpcResponse, ServerCapabilities, decode_frame, encode_frame,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{BinaryType, CloseEvent, ErrorEvent, MessageEvent, WebSocket};

use crate::convert::{file_change_from_wire, repo_context_from_wire};

/// Frame encoding/decoding helper for browser WebSocket binary messages in `apps/web`.
pub struct WebSocketCodec;

impl WebSocketCodec {
    pub fn encode_request(request: &RequestEnvelope) -> Result<Vec<u8>, BackendError> {
        encode_frame(request, false)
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
    _on_message: Closure<dyn FnMut(MessageEvent)>,
    _on_error: Closure<dyn FnMut(ErrorEvent)>,
    _on_close: Closure<dyn FnMut(CloseEvent)>,
}

impl Drop for WebSocketRpcClient {
    fn drop(&mut self) {
        let _ = self.ws.close();
    }
}

impl WebSocketRpcClient {
    /// Opens a binary WebSocket connection to `url` and resolves once the
    /// handshake completes.
    pub async fn connect(url: &str) -> Result<Self, BackendError> {
        let ws = WebSocket::new(url)
            .map_err(|e| BackendError::Transport(format!("ws open failed: {e:?}")))?;
        ws.set_binary_type(BinaryType::Arraybuffer);

        let pending: Rc<RefCell<PendingMap>> = Rc::new(RefCell::new(HashMap::new()));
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
        let on_close = Closure::wrap(Box::new(move |event: CloseEvent| {
            let msg = format!("ws closed (code {})", event.code());
            if let Some(tx) = close_open_tx.borrow_mut().take() {
                let _ = tx.send(Err(BackendError::Transport(msg.clone())));
            }
            let mut map = close_pending.borrow_mut();
            for (_, tx) in map.drain() {
                let _ = tx.send(Err(BackendError::Transport(msg.clone())));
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
                    _on_message: on_message,
                    _on_error: on_error,
                    _on_close: on_close,
                })
            }
            Ok(Err(err)) => Err(err),
            Err(_) => Err(BackendError::Transport(
                "ws open channel dropped".to_owned(),
            )),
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

    pub async fn open_repo(&self, path: &str) -> Result<RepoContext, BackendError> {
        match self
            .call(RpcRequest::OpenRepo {
                path: path.to_owned(),
            })
            .await?
        {
            RpcResponse::RepoOpened(ctx) => Ok(repo_context_from_wire(ctx)),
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
            other => Err(BackendError::Transport(format!(
                "expected Unit response, got {other:?}"
            ))),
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
            other => Err(BackendError::Transport(format!(
                "expected Unit response, got {other:?}"
            ))),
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
            other => Err(BackendError::Transport(format!(
                "expected Unit response, got {other:?}"
            ))),
        }
    }
}

fn map_rpc_error(error: RpcError) -> BackendError {
    match error.code {
        RpcErrorCode::InvalidRequest | RpcErrorCode::InvalidPath => {
            BackendError::InvalidInput(error.message)
        }
        RpcErrorCode::ReadOnly | RpcErrorCode::Unauthorized => {
            BackendError::Unsupported(error.message)
        }
        RpcErrorCode::ProtocolMismatch | RpcErrorCode::Internal => {
            BackendError::Transport(error.message)
        }
        RpcErrorCode::NotFound | RpcErrorCode::GitError => BackendError::Git(error.message),
    }
}

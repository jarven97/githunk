use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::header::{
    CONNECTION, CONTENT_TYPE, HOST, ORIGIN, SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_KEY,
    SEC_WEBSOCKET_VERSION, UPGRADE,
};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use futures_util::{SinkExt, StreamExt};
use githunk_plugin_remote_proto::{
    CompressionMode, FLAG_DEFLATE, FLAG_ZSTD, FRAME_HEADER_LEN, MAX_FRAME_SIZE, MAX_IN_FLIGHT,
    RequestEnvelope, ResponseEnvelope, RpcError, RpcErrorCode, RpcRequest, RpcResponse,
    decode_frame_with_limit_measured, encode_frame_with, encode_payload,
};
use hyper_util::rt::TokioIo;
use tokio::sync::{Semaphore, mpsc};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};

use super::{
    FRAME_MEM_BUDGET_UNITS, FRAME_MEM_UNIT_BYTES, WebAppState, bearer_token, client_rate_limit_key,
    cookie_token,
};
use crate::auth::AuthRateLimiter;
use crate::daemon::dispatch_blocking;
use crate::dispatch::{MAX_UNAUTH_FRAME_SIZE, ServerState};

const MAX_WATCHERS_PER_CONN: usize = 32;
const MAX_PATHS_PER_WATCHER: usize = 16;
const UNAUTH_WS_HANDSHAKE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
const WS_WRITE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Validates that a WebSocket upgrade request originates from the same host
/// (protecting against cross-site WebSocket hijacking when running in browsers).
/// Requests without an `Origin` header (e.g. CLI tools) are allowed.
pub fn is_origin_allowed(origin: Option<&str>, host: Option<&str>) -> bool {
    let Some(origin) = origin.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    let Some(host) = host.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let Some(rest) = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
    else {
        return false;
    };
    let origin_host = rest.split('/').next().unwrap_or_default();
    origin_host.eq_ignore_ascii_case(host)
}

/// Validates that the `Host` header refers to a loopback host (stopping DNS-rebinding
/// attacks when the server is launched with `--without-connection-token`).
pub fn is_loopback_host(host: Option<&str>) -> bool {
    let Some(host) = host.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let host_only = if let Some(rest) = host.strip_prefix('[') {
        let Some((bracketed, after)) = rest.split_once(']') else {
            return false;
        };
        if !after.is_empty()
            && !after
                .strip_prefix(':')
                .is_some_and(|port| port.parse::<u16>().is_ok())
        {
            return false;
        }
        bracketed
    } else if let Some((name, port)) = host.split_once(':') {
        if name.contains(':') || port.contains(':') || port.parse::<u16>().is_err() {
            return false;
        }
        name
    } else {
        host
    };
    host_only.eq_ignore_ascii_case("localhost")
        || host_only
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

pub(super) async fn ws_upgrade_handler(State(app): State<WebAppState>, req: Request) -> Response {
    let headers = req.headers();
    let origin = headers.get(ORIGIN).and_then(|v| v.to_str().ok());
    let host = headers.get(HOST).and_then(|v| v.to_str().ok());
    if !is_origin_allowed(origin, host) {
        return (
            StatusCode::FORBIDDEN,
            [(
                CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            )],
            "cross-origin websocket rejected",
        )
            .into_response();
    }
    let auth_required = !app.server.is_authorized(None);
    if !auth_required && !is_loopback_host(host) {
        return (
            StatusCode::FORBIDDEN,
            [(
                CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            )],
            "non-loopback Host rejected without connection token",
        )
            .into_response();
    }

    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0);
    let client_key = client_rate_limit_key(headers, peer, app.trust_proxy);
    let presented_cookie = cookie_token(headers);
    let presented_bearer = bearer_token(headers);
    let has_presented_token = presented_cookie.is_some() || presented_bearer.is_some();
    if auth_required && !app.rate_limiter.check_allowed(&client_key) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [(
                CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            )],
            "too many failed authentication attempts; try again later",
        )
            .into_response();
    }
    let cookie_authenticated = presented_cookie.is_some_and(|tok| app.sessions.validate(tok))
        || app.server.is_authorized(presented_bearer);
    if auth_required && !cookie_authenticated {
        if has_presented_token {
            app.rate_limiter.record_failure(&client_key);
        }
        return (
            StatusCode::UNAUTHORIZED,
            [(
                CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            )],
            "authentication required before WebSocket upgrade",
        )
            .into_response();
    }
    if auth_required && cookie_authenticated {
        app.rate_limiter.clear(&client_key);
    }

    let upgrade_ok = headers
        .get(UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    let connection_ok = headers
        .get(CONNECTION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',')
                .any(|part| part.trim().eq_ignore_ascii_case("upgrade"))
        });
    let version_ok = headers
        .get(SEC_WEBSOCKET_VERSION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim() == "13");
    let Some(ws_key) = headers
        .get(SEC_WEBSOCKET_KEY)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return (
            StatusCode::BAD_REQUEST,
            [(
                CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            )],
            "missing Sec-WebSocket-Key",
        )
            .into_response();
    };

    if !upgrade_ok || !connection_ok || !version_ok {
        return (
            StatusCode::BAD_REQUEST,
            [(
                CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            )],
            "invalid websocket upgrade headers",
        )
            .into_response();
    }

    let accept_key = derive_accept_key(ws_key.as_bytes());
    let Ok(accept_header) = HeaderValue::from_str(&accept_key) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };

    let on_upgrade = hyper::upgrade::on(req);
    let state = app.server.clone();
    let in_flight = app.in_flight.clone();
    let frame_mem_budget = app.frame_mem_budget.clone();
    let rate_limiter = app.rate_limiter.clone();
    tokio::spawn(async move {
        match on_upgrade.await {
            Ok(upgraded) => {
                // NOTE: `WebSocketConfig` cannot be resized after `from_raw_socket`,
                // so post-handshake frames may legitimately exceed `MAX_UNAUTH_FRAME_SIZE`
                // on token-authenticated connections. HTTP upgrades already require
                // authentication; `serve_ws_stream` still enforces `UNAUTH_WS_HANDSHAKE_TIMEOUT`
                // and `MAX_UNAUTH_FRAME_SIZE` when called directly in pre-auth mode.
                let ws_config = WebSocketConfig::default()
                    .max_message_size(Some(MAX_FRAME_SIZE))
                    .max_frame_size(Some(MAX_FRAME_SIZE));
                let ws_stream = WebSocketStream::from_raw_socket(
                    TokioIo::new(upgraded),
                    Role::Server,
                    Some(ws_config),
                )
                .await;
                serve_ws_stream(
                    ws_stream,
                    state,
                    in_flight,
                    frame_mem_budget,
                    rate_limiter,
                    client_key,
                    cookie_authenticated,
                    None,
                )
                .await;
            }
            Err(err) => {
                log::warn!("WebSocket HTTP upgrade failed: {err}");
            }
        }
    });

    Response::builder()
        .status(StatusCode::SWITCHING_PROTOCOLS)
        .header(UPGRADE, "websocket")
        .header(CONNECTION, "upgrade")
        .header(SEC_WEBSOCKET_ACCEPT, accept_header)
        .body(Body::empty())
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn serve_ws_stream<S>(
    ws_stream: WebSocketStream<S>,
    state: ServerState,
    global_in_flight: Arc<Semaphore>,
    frame_mem_budget: Arc<Semaphore>,
    rate_limiter: AuthRateLimiter,
    client_key: String,
    pre_authenticated: bool,
    mut unauth_permit: Option<tokio::sync::OwnedSemaphorePermit>,
) where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let (mut sender, mut receiver) = ws_stream.split();
    let session = state.new_session();
    if pre_authenticated {
        session.mark_authenticated();
        unauth_permit.take();
    }
    let conn_in_flight = Arc::new(Semaphore::new(MAX_IN_FLIGHT));
    let (tx, mut rx) = mpsc::channel::<Message>(MAX_IN_FLIGHT);
    let watchers = Arc::new(tokio::sync::Mutex::new(HashMap::new()));
    let closing = Arc::new(std::sync::atomic::AtomicBool::new(false));

    let writer_task = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            match tokio::time::timeout(WS_WRITE_TIMEOUT, sender.send(msg)).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) | Err(_) => break,
            }
        }
    });

    let auth_deadline = tokio::time::Instant::now() + UNAUTH_WS_HANDSHAKE_TIMEOUT;
    loop {
        let next_msg = if session.is_authenticated() {
            receiver.next().await
        } else {
            match tokio::time::timeout_at(auth_deadline, receiver.next()).await {
                Ok(msg) => msg,
                Err(_) => {
                    log::warn!("closing unauthenticated WebSocket after handshake timeout");
                    break;
                }
            }
        };
        let Some(msg_result) = next_msg else {
            break;
        };
        let msg = match msg_result {
            Ok(m) => m,
            Err(err) => {
                log::warn!("WebSocket receive error: {err}");
                break;
            }
        };

        match msg {
            Message::Binary(bytes) => {
                let limit = if session.is_authenticated() {
                    MAX_FRAME_SIZE
                } else {
                    MAX_UNAUTH_FRAME_SIZE
                };
                if bytes.len() > limit {
                    log::warn!(
                        "closing WebSocket: binary frame {} bytes exceeds limit {limit}",
                        bytes.len()
                    );
                    break;
                }
                let frame_len = bytes.len();
                let Ok(conn_permit) = conn_in_flight.clone().acquire_owned().await else {
                    break;
                };
                let Ok(global_permit) = global_in_flight.clone().acquire_owned().await else {
                    break;
                };
                let is_compressed =
                    bytes.len() >= FRAME_HEADER_LEN && (bytes[4] & (FLAG_ZSTD | FLAG_DEFLATE)) != 0;
                let initial_reserve_bytes = if is_compressed {
                    frame_len
                        .saturating_mul(8)
                        .clamp(FRAME_MEM_UNIT_BYTES, limit)
                } else {
                    frame_len
                };
                let reserve_units = initial_reserve_bytes
                    .div_ceil(FRAME_MEM_UNIT_BYTES)
                    .clamp(1, FRAME_MEM_BUDGET_UNITS) as u32;
                let Ok(mut mem_permit) = frame_mem_budget
                    .clone()
                    .acquire_many_owned(reserve_units)
                    .await
                else {
                    break;
                };
                let raw_bytes = bytes;
                let (request, decoded_len): (RequestEnvelope, usize) =
                    match tokio::task::spawn_blocking(move || {
                        decode_frame_with_limit_measured(&raw_bytes, limit)
                    })
                    .await
                    {
                        Ok(Ok(res)) => res,
                        Ok(Err(err)) => {
                            log::warn!("invalid binary RPC frame over WebSocket: {err}");
                            break;
                        }
                        Err(err) => {
                            log::warn!("frame decode task failed: {err}");
                            break;
                        }
                    };
                let decoded_units = decoded_len
                    .div_ceil(FRAME_MEM_UNIT_BYTES)
                    .clamp(1, FRAME_MEM_BUDGET_UNITS) as u32;
                if decoded_units < reserve_units {
                    if let Some(kept) = mem_permit.split(decoded_units as usize) {
                        drop(mem_permit);
                        mem_permit = kept;
                    }
                } else if decoded_units > reserve_units {
                    let extra = decoded_units - reserve_units;
                    let Ok(extra_permit) = frame_mem_budget.clone().acquire_many_owned(extra).await
                    else {
                        break;
                    };
                    mem_permit.merge(extra_permit);
                }
                if !session.is_authenticated() {
                    if !matches!(request.request, RpcRequest::Handshake { .. }) {
                        log::warn!("closing WebSocket: non-Handshake frame received before auth");
                        break;
                    }
                    if !rate_limiter.check_allowed(&client_key) {
                        log::warn!("closing WebSocket: client rate-limited during Handshake");
                        break;
                    }
                    let response = dispatch_blocking(state.clone(), session.clone(), request).await;
                    let auth_failed = !session.is_authenticated()
                        && matches!(
                            &response.result,
                            Err(e) if e.code == githunk_plugin_remote_proto::RpcErrorCode::Unauthorized
                        );
                    if let Ok(encoded) = encode_frame_with(&response, CompressionMode::Deflate) {
                        let _ = tokio::time::timeout(
                            WS_WRITE_TIMEOUT,
                            tx.send(Message::Binary(encoded.into())),
                        )
                        .await;
                    }
                    if session.is_authenticated() {
                        rate_limiter.clear(&client_key);
                        unauth_permit.take();
                    } else if auth_failed {
                        rate_limiter.record_failure(&client_key);
                        break;
                    }
                    continue;
                }

                match request.request {
                    RpcRequest::WatchSubscribe {
                        subscription_id,
                        paths,
                    } => {
                        let state_clone = state.clone();
                        let push_tx = tx.clone();
                        let resp_tx = tx.clone();
                        let watchers_clone = Arc::clone(&watchers);
                        let closing_clone = Arc::clone(&closing);
                        let req_id = request.id;
                        tokio::spawn(async move {
                            let _conn_permit = conn_permit;
                            let _mem_permit = mem_permit;
                            let (replace_existing, watcher_count) = {
                                let guard = watchers_clone.lock().await;
                                (guard.contains_key(&subscription_id), guard.len())
                            };
                            let outcome = tokio::task::spawn_blocking(move || {
                                let (result, created) =
                                    if paths.is_empty() || paths.len() > MAX_PATHS_PER_WATCHER {
                                        (
                                            Err(RpcError::new(
                                                RpcErrorCode::InvalidRequest,
                                                format!(
                                                    "watch subscription path count must be between 1 and {MAX_PATHS_PER_WATCHER}"
                                                ),
                                            )),
                                            None,
                                        )
                                    } else if !replace_existing
                                        && watcher_count >= MAX_WATCHERS_PER_CONN
                                    {
                                        (
                                            Err(RpcError::new(
                                                RpcErrorCode::InvalidRequest,
                                                "too many active file watchers on connection",
                                            )),
                                            None,
                                        )
                                    } else {
                                        let mut validated = Vec::with_capacity(paths.len());
                                        let mut validation_err = None;
                                        for raw in &paths {
                                            match state_clone.validate_and_canonicalize_dir(raw) {
                                                Ok(p) => validated.push(p),
                                                Err(err) => {
                                                    validation_err = Some(err);
                                                    break;
                                                }
                                            }
                                        }
                                        if let Some(err) = validation_err {
                                            (Err(err), None)
                                        } else {
                                            match githunk_git_core::spawn_watcher_with_callback(
                                                validated,
                                                move |event| {
                                                    let Ok(event_bytes) = encode_payload(&event)
                                                    else {
                                                        return true;
                                                    };
                                                    let push = ResponseEnvelope {
                                                        id: 0,
                                                        result: Ok(RpcResponse::WatchEvent {
                                                            subscription_id,
                                                            event_bytes,
                                                        }),
                                                    };
                                                    let Ok(encoded) = encode_frame_with(
                                                        &push,
                                                        CompressionMode::Deflate,
                                                    ) else {
                                                        return true;
                                                    };
                                                    match push_tx
                                                        .try_send(Message::Binary(encoded.into()))
                                                    {
                                                        Ok(()) => true,
                                                        Err(
                                                            tokio::sync::mpsc::error::TrySendError::Full(
                                                                _,
                                                            ),
                                                        ) => true,
                                                        Err(
                                                            tokio::sync::mpsc::error::TrySendError::Closed(
                                                                _,
                                                            ),
                                                        ) => false,
                                                    }
                                                },
                                            ) {
                                                Ok(watcher) => {
                                                    (Ok(RpcResponse::Unit), Some(watcher))
                                                }
                                                Err(err) => (
                                                    Err(RpcError::new(
                                                        RpcErrorCode::Internal,
                                                        format!(
                                                            "failed to start repository watcher: {err}"
                                                        ),
                                                    )),
                                                    None,
                                                ),
                                            }
                                        }
                                    };
                                (result, created)
                            })
                            .await;
                            drop(global_permit);
                            if let Ok((mut result, created)) = outcome {
                                if let Some(watcher) = created {
                                    let mut guard = watchers_clone.lock().await;
                                    if closing_clone.load(std::sync::atomic::Ordering::Acquire) {
                                        drop(guard);
                                        drop(tokio::task::spawn_blocking(move || drop(watcher)));
                                        return;
                                    }
                                    if !guard.contains_key(&subscription_id)
                                        && guard.len() >= MAX_WATCHERS_PER_CONN
                                    {
                                        drop(guard);
                                        drop(tokio::task::spawn_blocking(move || drop(watcher)));
                                        result = Err(RpcError::new(
                                            RpcErrorCode::InvalidRequest,
                                            "too many active file watchers on connection",
                                        ));
                                    } else if let Some(prev) =
                                        guard.insert(subscription_id, watcher)
                                    {
                                        drop(guard);
                                        drop(tokio::task::spawn_blocking(move || drop(prev)));
                                    }
                                }
                                let response = ResponseEnvelope { id: req_id, result };
                                if let Ok(encoded) =
                                    encode_frame_with(&response, CompressionMode::Deflate)
                                {
                                    let _ = tokio::time::timeout(
                                        WS_WRITE_TIMEOUT,
                                        resp_tx.send(Message::Binary(encoded.into())),
                                    )
                                    .await;
                                }
                            }
                        });
                        continue;
                    }
                    RpcRequest::WatchUnsubscribe { subscription_id } => {
                        let watchers_clone = Arc::clone(&watchers);
                        let resp_tx = tx.clone();
                        let req_id = request.id;
                        tokio::spawn(async move {
                            let _conn_permit = conn_permit;
                            let _mem_permit = mem_permit;
                            let removed = watchers_clone.lock().await.remove(&subscription_id);
                            let encoded = tokio::task::spawn_blocking(move || {
                                drop(removed);
                                let response = ResponseEnvelope {
                                    id: req_id,
                                    result: Ok(RpcResponse::Unit),
                                };
                                encode_frame_with(&response, CompressionMode::Deflate).ok()
                            })
                            .await
                            .ok()
                            .flatten();
                            drop(global_permit);
                            if let Some(encoded) = encoded {
                                let _ = tokio::time::timeout(
                                    WS_WRITE_TIMEOUT,
                                    resp_tx.send(Message::Binary(encoded.into())),
                                )
                                .await;
                            }
                        });
                        continue;
                    }
                    _ => {}
                }

                let state = state.clone();
                let session = session.clone();
                let tx = tx.clone();
                tokio::spawn(async move {
                    let _conn_permit = conn_permit;
                    let _mem_permit = mem_permit;
                    let encoded = tokio::task::spawn_blocking(move || {
                        let response = state.handle_request(&session, request);
                        encode_frame_with(&response, CompressionMode::Deflate)
                    })
                    .await;
                    drop(global_permit);
                    if let Ok(Ok(encoded)) = encoded {
                        let _ = tokio::time::timeout(
                            WS_WRITE_TIMEOUT,
                            tx.send(Message::Binary(encoded.into())),
                        )
                        .await;
                    }
                });
            }
            Message::Ping(payload) => {
                if !session.is_authenticated() {
                    log::warn!("closing WebSocket: Ping before authentication");
                    break;
                }
                if tokio::time::timeout(WS_WRITE_TIMEOUT, tx.send(Message::Pong(payload)))
                    .await
                    .is_err()
                {
                    break;
                }
            }
            Message::Close(_) => break,
            Message::Text(_) | Message::Pong(_) | Message::Frame(_) => {
                if !session.is_authenticated() {
                    log::warn!("closing WebSocket: unexpected frame type before authentication");
                    break;
                }
            }
        }
    }

    drop(tx);
    let _ = writer_task.await;
    let remaining = {
        let mut guard = watchers.lock().await;
        closing.store(true, std::sync::atomic::Ordering::Release);
        std::mem::take(&mut *guard)
    };
    if !remaining.is_empty() {
        let _ = tokio::task::spawn_blocking(move || drop(remaining)).await;
    }
}

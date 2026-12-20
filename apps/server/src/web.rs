use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, Json, Request, State};
use axum::http::header::{
    AUTHORIZATION, CACHE_CONTROL, CONNECTION, CONTENT_TYPE, COOKIE, HOST, ORIGIN,
    SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_VERSION, SET_COOKIE, UPGRADE,
};
use axum::http::{Extensions, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures_util::{SinkExt, StreamExt};
use githunk_plugin_remote_proto::{
    CompressionMode, MAX_FRAME_SIZE, MAX_IN_FLIGHT, PROTOCOL_VERSION, RequestEnvelope,
    ResponseEnvelope, RpcError, RpcErrorCode, RpcRequest, RpcResponse, decode_frame_with_limit,
    encode_frame_with, encode_payload, validate_repo_relative_path,
};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, mpsc};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};

use crate::auth::{
    AuthRateLimiter, SESSION_COOKIE_NAME, build_clear_session_cookie, build_session_cookie,
    extract_cookie_value,
};
use crate::daemon::dispatch_blocking;
use crate::dispatch::{MAX_UNAUTH_FRAME_SIZE, ServerState};

pub const COOP_HEADER: (&str, &str) = ("cross-origin-opener-policy", "same-origin");
pub const COEP_HEADER: (&str, &str) = ("cross-origin-embedder-policy", "require-corp");

#[derive(Serialize)]
pub struct HealthPayload {
    pub status: &'static str,
    pub server_version: String,
    pub protocol_version: u32,
    pub read_only: bool,
    pub auth_required: bool,
    pub authenticated: bool,
}

#[derive(Deserialize)]
struct AuthRequest {
    token: String,
}

#[derive(Serialize)]
struct AuthResponse {
    authenticated: bool,
}

#[derive(Clone)]
struct WebAppState {
    server: ServerState,
    in_flight: Arc<Semaphore>,
    unauth_ws_slots: Arc<Semaphore>,
    rate_limiter: AuthRateLimiter,
    trust_proxy: bool,
}

const MAX_UNAUTH_WS_CONNECTIONS: usize = 16;
const MAX_WATCHERS_PER_CONN: usize = 32;
const UNAUTH_WS_HANDSHAKE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
const WS_WRITE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
const CSP_POLICY: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval' blob:; style-src 'self' 'unsafe-inline'; connect-src 'self' ws: wss:; img-src 'self' data: blob:; worker-src 'self' blob:; frame-ancestors 'none'; base-uri 'self'; form-action 'self'";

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

pub fn build_router(state: ServerState, trust_proxy: bool) -> Router {
    let app_state = WebAppState {
        server: state,
        in_flight: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
        unauth_ws_slots: Arc::new(Semaphore::new(MAX_UNAUTH_WS_CONNECTIONS)),
        rate_limiter: AuthRateLimiter::default(),
        trust_proxy,
    };

    Router::new()
        .route("/api/health", get(health_handler))
        .route("/api/auth", post(auth_handler))
        .route("/api/logout", post(logout_handler))
        .route("/ws", get(ws_upgrade_handler))
        .fallback(static_handler)
        .layer(middleware::from_fn(inject_security_headers))
        .with_state(app_state)
}

async fn inject_security_headers(req: Request, next: Next) -> Response {
    let mut resp = next.run(req).await;
    let headers = resp.headers_mut();
    headers.insert(
        HeaderName::from_static(COOP_HEADER.0),
        HeaderValue::from_static(COOP_HEADER.1),
    );
    headers.insert(
        HeaderName::from_static(COEP_HEADER.0),
        HeaderValue::from_static(COEP_HEADER.1),
    );
    headers.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        HeaderName::from_static("x-frame-options"),
        HeaderValue::from_static("DENY"),
    );
    headers.insert(
        HeaderName::from_static("referrer-policy"),
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        HeaderName::from_static("content-security-policy"),
        HeaderValue::from_static(CSP_POLICY),
    );
    if !headers.contains_key(CACHE_CONTROL) {
        headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    resp
}

fn cookie_token(headers: &HeaderMap) -> Option<&str> {
    let raw = headers.get(COOKIE)?.to_str().ok()?;
    extract_cookie_value(raw, SESSION_COOKIE_NAME)
}

fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let raw = headers.get(AUTHORIZATION)?.to_str().ok()?.trim();
    let (scheme, token) = raw.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = token.trim();
    (!token.is_empty()).then_some(token)
}

fn is_secure_request(headers: &HeaderMap, trust_proxy: bool) -> bool {
    (trust_proxy
        && headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.eq_ignore_ascii_case("https")))
        || headers
            .get(ORIGIN)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("https://"))
}

pub(crate) fn client_rate_limit_key(
    headers: &HeaderMap,
    connect_info: Option<SocketAddr>,
    trust_proxy: bool,
) -> String {
    if trust_proxy
        && let Some(forwarded) = headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.rsplit(',').next())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        return forwarded.to_owned();
    }
    if let Some(addr) = connect_info {
        return addr.ip().to_string();
    }
    "local".to_owned()
}

async fn health_handler(State(app): State<WebAppState>, headers: HeaderMap) -> Response {
    let caps = app.server.capabilities();
    let auth_required = !app.server.is_authorized(None);
    let authenticated = if !auth_required {
        true
    } else {
        app.server.is_authorized(cookie_token(&headers))
    };
    let payload = HealthPayload {
        status: "ok",
        server_version: caps.server_version,
        protocol_version: PROTOCOL_VERSION,
        read_only: caps.read_only,
        auth_required,
        authenticated,
    };
    let body = serde_json::to_vec(&payload).unwrap_or_default();
    (
        StatusCode::OK,
        [
            (CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        body,
    )
        .into_response()
}

async fn auth_handler(
    State(app): State<WebAppState>,
    headers: HeaderMap,
    extensions: Extensions,
    Json(payload): Json<AuthRequest>,
) -> Response {
    let origin = headers.get(ORIGIN).and_then(|v| v.to_str().ok());
    let host = headers.get(HOST).and_then(|v| v.to_str().ok());
    if !is_origin_allowed(origin, host) {
        return (
            StatusCode::FORBIDDEN,
            [(
                CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            )],
            "cross-origin auth rejected",
        )
            .into_response();
    }
    let peer = extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0);
    let key = client_rate_limit_key(&headers, peer, app.trust_proxy);
    if !app.rate_limiter.check_allowed(&key) {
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

    let token = payload.token.trim();
    if !app.server.is_authorized(Some(token)) {
        app.rate_limiter.record_failure(&key);
        return (
            StatusCode::UNAUTHORIZED,
            [(
                CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            )],
            "invalid connection token",
        )
            .into_response();
    }

    app.rate_limiter.clear(&key);
    let cookie = build_session_cookie(token, is_secure_request(&headers, app.trust_proxy));
    let Ok(cookie_header) = HeaderValue::from_str(&cookie) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let body = serde_json::to_vec(&AuthResponse {
        authenticated: true,
    })
    .unwrap_or_default();
    (
        StatusCode::OK,
        [
            (CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (SET_COOKIE, cookie_header),
        ],
        body,
    )
        .into_response()
}

async fn logout_handler(State(app): State<WebAppState>, headers: HeaderMap) -> Response {
    let origin = headers.get(ORIGIN).and_then(|v| v.to_str().ok());
    let host = headers.get(HOST).and_then(|v| v.to_str().ok());
    if !is_origin_allowed(origin, host) {
        return (
            StatusCode::FORBIDDEN,
            [(
                CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            )],
            "cross-origin logout rejected",
        )
            .into_response();
    }
    let cookie = build_clear_session_cookie(is_secure_request(&headers, app.trust_proxy));
    let Ok(cookie_header) = HeaderValue::from_str(&cookie) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let body = serde_json::to_vec(&AuthResponse {
        authenticated: false,
    })
    .unwrap_or_default();
    (
        StatusCode::OK,
        [
            (CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (SET_COOKIE, cookie_header),
        ],
        body,
    )
        .into_response()
}

async fn static_handler(req: Request) -> Response {
    let method = req.method().clone();
    if method != Method::GET && method != Method::HEAD {
        return (
            StatusCode::METHOD_NOT_ALLOWED,
            [(
                CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            )],
            "method not allowed",
        )
            .into_response();
    }

    let trimmed = req.uri().path().trim_start_matches('/');
    let relative = if trimmed.is_empty() {
        "index.html"
    } else {
        trimmed
    };
    if validate_repo_relative_path(relative).is_err() {
        return (
            StatusCode::BAD_REQUEST,
            [(
                CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            )],
            "invalid path",
        )
            .into_response();
    }

    let is_head = method == Method::HEAD;
    if let Some(bytes) = crate::embedded_web::get(relative) {
        let body = if is_head { Vec::new() } else { bytes.to_vec() };
        return static_file_response(Path::new(relative), body, is_head);
    }

    (
        StatusCode::NOT_FOUND,
        [(
            CONTENT_TYPE,
            HeaderValue::from_static("text/plain; charset=utf-8"),
        )],
        "not found",
    )
        .into_response()
}

fn static_file_response(path: &Path, bytes: Vec<u8>, is_head: bool) -> Response {
    let content_type = content_type_for_path(path);
    let cache_control = if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("html"))
    {
        "no-cache"
    } else {
        "public, max-age=300"
    };
    let body = if is_head { Vec::new() } else { bytes };
    (
        StatusCode::OK,
        [
            (CONTENT_TYPE, HeaderValue::from_static(content_type)),
            (CACHE_CONTROL, HeaderValue::from_static(cache_control)),
        ],
        body,
    )
        .into_response()
}

async fn ws_upgrade_handler(State(app): State<WebAppState>, req: Request) -> Response {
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
    let cookie_authenticated = app.server.is_authorized(cookie_token(headers))
        || app.server.is_authorized(bearer_token(headers));
    if auth_required && !cookie_authenticated {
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
    if !cookie_authenticated && !app.rate_limiter.check_allowed(&client_key) {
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
    let unauth_permit = if cookie_authenticated {
        None
    } else {
        match app.unauth_ws_slots.clone().try_acquire_owned() {
            Ok(permit) => Some(permit),
            Err(_) => {
                return (
                    StatusCode::TOO_MANY_REQUESTS,
                    [(
                        CONTENT_TYPE,
                        HeaderValue::from_static("text/plain; charset=utf-8"),
                    )],
                    "too many unauthenticated websocket connections",
                )
                    .into_response();
            }
        }
    };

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
    let rate_limiter = app.rate_limiter.clone();
    tokio::spawn(async move {
        match on_upgrade.await {
            Ok(upgraded) => {
                // NOTE: `WebSocketConfig` cannot be resized after `from_raw_socket`,
                // so post-handshake frames may legitimately exceed `MAX_UNAUTH_FRAME_SIZE`
                // on token-authenticated connections; pre-auth connections are bounded
                // by `unauth_ws_slots`, `UNAUTH_WS_HANDSHAKE_TIMEOUT`, and
                // `MAX_UNAUTH_FRAME_SIZE` in `serve_ws_stream`.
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
                    rate_limiter,
                    client_key,
                    cookie_authenticated,
                    unauth_permit,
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

async fn serve_ws_stream<S>(
    ws_stream: WebSocketStream<S>,
    state: ServerState,
    global_in_flight: Arc<Semaphore>,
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
    let mut watchers = HashMap::new();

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
                let request: RequestEnvelope = match decode_frame_with_limit(&bytes, limit) {
                    Ok(req) => req,
                    Err(err) => {
                        log::warn!("invalid binary RPC frame over WebSocket: {err}");
                        break;
                    }
                };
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
                        let result = if !watchers.contains_key(&subscription_id)
                            && watchers.len() >= MAX_WATCHERS_PER_CONN
                        {
                            Err(RpcError::new(
                                RpcErrorCode::InvalidRequest,
                                "too many active file watchers on connection",
                            ))
                        } else {
                            let mut validated = Vec::with_capacity(paths.len());
                            let mut validation_err = None;
                            for raw in &paths {
                                match state.validate_and_canonicalize_dir(raw) {
                                    Ok(p) => validated.push(p),
                                    Err(err) => {
                                        validation_err = Some(err);
                                        break;
                                    }
                                }
                            }
                            if let Some(err) = validation_err {
                                Err(err)
                            } else {
                                let push_tx = tx.clone();
                                match githunk_git_core::spawn_watcher_with_callback(
                                    validated,
                                    move |event| {
                                        let Ok(event_bytes) = encode_payload(&event) else {
                                            return true;
                                        };
                                        let push = ResponseEnvelope {
                                            id: 0,
                                            result: Ok(RpcResponse::WatchEvent {
                                                subscription_id,
                                                event_bytes,
                                            }),
                                        };
                                        let Ok(encoded) =
                                            encode_frame_with(&push, CompressionMode::Deflate)
                                        else {
                                            return true;
                                        };
                                        match push_tx.try_send(Message::Binary(encoded.into())) {
                                            Ok(()) => true,
                                            Err(tokio::sync::mpsc::error::TrySendError::Full(
                                                _,
                                            )) => true,
                                            Err(
                                                tokio::sync::mpsc::error::TrySendError::Closed(_),
                                            ) => false,
                                        }
                                    },
                                ) {
                                    Ok(watcher) => {
                                        watchers.insert(subscription_id, watcher);
                                        Ok(RpcResponse::Unit)
                                    }
                                    Err(err) => Err(RpcError::new(
                                        RpcErrorCode::Internal,
                                        format!("failed to start repository watcher: {err}"),
                                    )),
                                }
                            }
                        };
                        let response = ResponseEnvelope {
                            id: request.id,
                            result,
                        };
                        if let Ok(encoded) = encode_frame_with(&response, CompressionMode::Deflate)
                        {
                            let _ = tokio::time::timeout(
                                WS_WRITE_TIMEOUT,
                                tx.send(Message::Binary(encoded.into())),
                            )
                            .await;
                        }
                        continue;
                    }
                    RpcRequest::WatchUnsubscribe { subscription_id } => {
                        watchers.remove(&subscription_id);
                        let response = ResponseEnvelope {
                            id: request.id,
                            result: Ok(RpcResponse::Unit),
                        };
                        if let Ok(encoded) = encode_frame_with(&response, CompressionMode::Deflate)
                        {
                            let _ = tokio::time::timeout(
                                WS_WRITE_TIMEOUT,
                                tx.send(Message::Binary(encoded.into())),
                            )
                            .await;
                        }
                        continue;
                    }
                    _ => {}
                }

                let Ok(conn_permit) = conn_in_flight.clone().acquire_owned().await else {
                    break;
                };
                let Ok(global_permit) = global_in_flight.clone().acquire_owned().await else {
                    break;
                };
                let state = state.clone();
                let session = session.clone();
                let tx = tx.clone();
                tokio::spawn(async move {
                    let _conn_permit = conn_permit;
                    let response: ResponseEnvelope =
                        dispatch_blocking(state, session, request).await;
                    drop(global_permit);
                    if let Ok(encoded) = encode_frame_with(&response, CompressionMode::Deflate) {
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
}

fn content_type_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "wasm" => "application/wasm",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "ico" => "image/x-icon",
        "txt" | "md" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

pub async fn run_web(listen: SocketAddr, state: ServerState, trust_proxy: bool) -> Result<()> {
    let listener = TcpListener::bind(listen)
        .await
        .with_context(|| format!("failed to bind web server on {listen}"))?;
    log::info!("githunk-server web listening on {listen}");
    let app = build_router(state, trust_proxy);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
        log::info!("githunk-server web shutting down");
    })
    .await
    .context("web server failed")
}

#[cfg(test)]
mod bearer_auth_tests {
    use super::*;

    #[test]
    fn bearer_token_parses_case_insensitive_scheme_and_rejects_malformed() {
        let mut headers = HeaderMap::new();
        assert_eq!(bearer_token(&headers), None);

        headers.insert(AUTHORIZATION, HeaderValue::from_static("Bearer secret-123"));
        assert_eq!(bearer_token(&headers), Some("secret-123"));

        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_static("bearer   tok_abc  "),
        );
        assert_eq!(bearer_token(&headers), Some("tok_abc"));

        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_static("Basic dXNlcjpwYXNz"),
        );
        assert_eq!(bearer_token(&headers), None);

        headers.insert(AUTHORIZATION, HeaderValue::from_static("Bearer   "));
        assert_eq!(bearer_token(&headers), None);
    }
}

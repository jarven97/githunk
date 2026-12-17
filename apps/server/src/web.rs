use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, Json, Request, State};
use axum::http::header::{
    CACHE_CONTROL, CONNECTION, CONTENT_TYPE, COOKIE, HOST, ORIGIN, SEC_WEBSOCKET_ACCEPT,
    SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_VERSION, SET_COOKIE, UPGRADE,
};
use axum::http::{Extensions, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures_util::{SinkExt, StreamExt};
use githunk_remote_proto::{
    CompressionMode, MAX_FRAME_SIZE, MAX_IN_FLIGHT, PROTOCOL_VERSION, RequestEnvelope,
    ResponseEnvelope, canonicalize_within_root, decode_frame_with_limit, encode_frame_with,
    validate_repo_relative_path,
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
    static_dir: Option<PathBuf>,
    in_flight: Arc<Semaphore>,
    rate_limiter: AuthRateLimiter,
    trust_proxy: bool,
}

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

pub fn build_router(state: ServerState, static_dir: Option<PathBuf>, trust_proxy: bool) -> Router {
    let app_state = WebAppState {
        server: state,
        static_dir,
        in_flight: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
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
    if !headers.contains_key(CACHE_CONTROL) {
        headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    resp
}

fn cookie_token(headers: &HeaderMap) -> Option<&str> {
    let raw = headers.get(COOKIE)?.to_str().ok()?;
    extract_cookie_value(raw, SESSION_COOKIE_NAME)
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

fn client_rate_limit_key(
    headers: &HeaderMap,
    connect_info: Option<SocketAddr>,
    trust_proxy: bool,
) -> String {
    if trust_proxy
        && let Some(forwarded) = headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(',').next())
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

async fn static_handler(State(app): State<WebAppState>, req: Request) -> Response {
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

    let Some(root) = app.static_dir.as_deref() else {
        return (
            StatusCode::NOT_FOUND,
            [(
                CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            )],
            "not found",
        )
            .into_response();
    };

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
    let candidate = root.join(relative);
    let resolved = match canonicalize_within_root(root, &candidate) {
        Ok(p) => p,
        Err(_) => {
            return (
                StatusCode::NOT_FOUND,
                [(
                    CONTENT_TYPE,
                    HeaderValue::from_static("text/plain; charset=utf-8"),
                )],
                "not found",
            )
                .into_response();
        }
    };
    match tokio::fs::read(&resolved).await {
        Ok(bytes) => {
            let content_type = content_type_for_path(&resolved);
            let cache_control = if resolved
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("html"))
            {
                "no-cache"
            } else {
                "public, max-age=300"
            };
            let body = if method == Method::HEAD {
                Vec::new()
            } else {
                bytes
            };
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
        Err(_) => (
            StatusCode::NOT_FOUND,
            [(
                CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            )],
            "not found",
        )
            .into_response(),
    }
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

    let cookie_authenticated = app.server.is_authorized(cookie_token(headers));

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
    tokio::spawn(async move {
        match on_upgrade.await {
            Ok(upgraded) => {
                let ws_config = WebSocketConfig::default()
                    .max_message_size(Some(MAX_FRAME_SIZE))
                    .max_frame_size(Some(MAX_FRAME_SIZE));
                let ws_stream = WebSocketStream::from_raw_socket(
                    TokioIo::new(upgraded),
                    Role::Server,
                    Some(ws_config),
                )
                .await;
                serve_ws_stream(ws_stream, state, in_flight, cookie_authenticated).await;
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
    in_flight: Arc<Semaphore>,
    pre_authenticated: bool,
) where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let (mut sender, mut receiver) = ws_stream.split();
    let session = state.new_session();
    if pre_authenticated {
        session.mark_authenticated();
    }
    let (tx, mut rx) = mpsc::channel::<Message>(MAX_IN_FLIGHT);

    let writer_task = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if sender.send(msg).await.is_err() {
                break;
            }
        }
    });

    while let Some(msg_result) = receiver.next().await {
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
                let permit = match in_flight.clone().acquire_owned().await {
                    Ok(p) => p,
                    Err(_) => break,
                };
                let state = state.clone();
                let session = session.clone();
                let tx = tx.clone();
                tokio::spawn(async move {
                    let _permit = permit;
                    let response: ResponseEnvelope =
                        dispatch_blocking(state, session, request).await;
                    if let Ok(encoded) = encode_frame_with(&response, CompressionMode::Deflate) {
                        let _ = tx.send(Message::Binary(encoded.into())).await;
                    }
                });
            }
            Message::Ping(payload) => {
                if tx.send(Message::Pong(payload)).await.is_err() {
                    break;
                }
            }
            Message::Close(_) => break,
            Message::Text(_) | Message::Pong(_) | Message::Frame(_) => {}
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

pub async fn run_web(
    listen: SocketAddr,
    state: ServerState,
    static_dir: Option<PathBuf>,
    trust_proxy: bool,
) -> Result<()> {
    let listener = TcpListener::bind(listen)
        .await
        .with_context(|| format!("failed to bind web server on {listen}"))?;
    log::info!("githunk-server web listening on {listen}");
    let app = build_router(state, static_dir, trust_proxy);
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

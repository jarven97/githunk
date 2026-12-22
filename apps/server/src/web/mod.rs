mod ws;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use axum::Router;
use axum::extract::{ConnectInfo, Json, Request, State};
use axum::http::header::{
    AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, COOKIE, HOST, ORIGIN, SET_COOKIE,
};
use axum::http::{Extensions, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use githunk_plugin_remote_proto::{MAX_IN_FLIGHT, PROTOCOL_VERSION, validate_repo_relative_path};
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;

use crate::auth::{
    AuthRateLimiter, SESSION_COOKIE_NAME, WebSessionStore, build_clear_session_cookie,
    build_session_cookie, extract_cookie_value,
};
use crate::dispatch::ServerState;

pub(crate) use self::ws::is_origin_allowed;
use self::ws::ws_upgrade_handler;
#[cfg(test)]
pub(crate) use self::ws::{is_loopback_host, serve_ws_stream};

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
pub(super) struct WebAppState {
    pub(super) server: ServerState,
    pub(super) in_flight: Arc<Semaphore>,
    pub(super) frame_mem_budget: Arc<Semaphore>,
    pub(super) rate_limiter: AuthRateLimiter,
    pub(super) sessions: WebSessionStore,
    pub(super) trust_proxy: bool,
}

/// Global in-flight frame memory budget in 64 KiB units (4096 * 64 KiB = 256 MiB).
pub(super) const FRAME_MEM_BUDGET_UNITS: usize = 4096;
pub(super) const FRAME_MEM_UNIT_BYTES: usize = 64 * 1024;
const CSP_POLICY: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval' blob:; style-src 'self' 'unsafe-inline'; connect-src 'self' ws: wss:; img-src 'self' data: blob:; worker-src 'self' blob:; frame-ancestors 'none'; base-uri 'self'; form-action 'self'";

pub fn build_router(state: ServerState, trust_proxy: bool) -> Router {
    let app_state = WebAppState {
        server: state,
        in_flight: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
        frame_mem_budget: Arc::new(Semaphore::new(FRAME_MEM_BUDGET_UNITS)),
        rate_limiter: AuthRateLimiter::default(),
        sessions: WebSessionStore::default(),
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

pub(super) fn cookie_token(headers: &HeaderMap) -> Option<&str> {
    let raw = headers.get(COOKIE)?.to_str().ok()?;
    extract_cookie_value(raw, SESSION_COOKIE_NAME)
}

pub(super) fn bearer_token(headers: &HeaderMap) -> Option<&str> {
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
            .get_all("x-forwarded-for")
            .iter()
            .rev()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.rsplit(','))
            .map(str::trim)
            .find(|s| !s.is_empty())
    {
        return forwarded.to_owned();
    }
    if let Some(addr) = connect_info {
        return addr.ip().to_string();
    }
    "local".to_owned()
}

async fn health_handler(
    State(app): State<WebAppState>,
    headers: HeaderMap,
    extensions: Extensions,
) -> Response {
    let caps = app.server.capabilities();
    let auth_required = !app.server.is_authorized(None);
    let authenticated = if !auth_required {
        true
    } else if let Some(tok) = cookie_token(&headers) {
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
        if app.sessions.validate(tok) {
            app.rate_limiter.clear(&key);
            true
        } else {
            app.rate_limiter.record_failure(&key);
            false
        }
    } else {
        false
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
    let Ok(session_id) = app.sessions.issue() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let cookie = build_session_cookie(&session_id, is_secure_request(&headers, app.trust_proxy));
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
    if let Some(tok) = cookie_token(&headers) {
        app.sessions.revoke(tok);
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

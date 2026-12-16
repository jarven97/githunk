use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use futures_util::{SinkExt, StreamExt};
use githunk_remote_proto::{
    CompressionMode, MAX_FRAME_SIZE, MAX_IN_FLIGHT, PROTOCOL_VERSION, RequestEnvelope,
    ResponseEnvelope, canonicalize_within_root, decode_frame_with_limit, encode_frame_with,
    validate_repo_relative_path,
};
use serde::Serialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, mpsc};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use crate::daemon::dispatch_blocking;
use crate::dispatch::{MAX_UNAUTH_FRAME_SIZE, ServerState};

pub const COOP_HEADER: (&str, &str) = ("Cross-Origin-Opener-Policy", "same-origin");
pub const COEP_HEADER: (&str, &str) = ("Cross-Origin-Embedder-Policy", "require-corp");

#[derive(Serialize)]
pub struct HealthPayload {
    pub status: &'static str,
    pub protocol_version: u32,
    pub read_only: bool,
    pub auth_required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub reason: &'static str,
    pub content_type: &'static str,
    pub cache_control: &'static str,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn to_wire_bytes(&self) -> Vec<u8> {
        let mut out = format!(
            "HTTP/1.1 {} {}\r\n\
             Content-Type: {}\r\n\
             Content-Length: {}\r\n\
             Cache-Control: {}\r\n\
             {}: {}\r\n\
             {}: {}\r\n\
             Connection: close\r\n\r\n",
            self.status,
            self.reason,
            self.content_type,
            self.body.len(),
            self.cache_control,
            COOP_HEADER.0,
            COOP_HEADER.1,
            COEP_HEADER.0,
            COEP_HEADER.1,
        )
        .into_bytes();
        out.extend_from_slice(&self.body);
        out
    }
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

pub async fn handle_http_request(
    method: &str,
    raw_target: &str,
    state: &ServerState,
    static_dir: Option<&Path>,
) -> HttpResponse {
    if method != "GET" && method != "HEAD" {
        return HttpResponse {
            status: 405,
            reason: "Method Not Allowed",
            content_type: "text/plain; charset=utf-8",
            cache_control: "no-store",
            body: b"method not allowed".to_vec(),
        };
    }

    let path = raw_target.split('?').next().unwrap_or("/");
    if path == "/api/health" {
        let caps = state.capabilities();
        let payload = HealthPayload {
            status: "ok",
            protocol_version: PROTOCOL_VERSION,
            read_only: caps.read_only,
            auth_required: !state.is_authorized(None),
        };
        let body = serde_json::to_vec(&payload).unwrap_or_default();
        return HttpResponse {
            status: 200,
            reason: "OK",
            content_type: "application/json",
            cache_control: "no-store",
            body: if method == "HEAD" { Vec::new() } else { body },
        };
    }

    let Some(root) = static_dir else {
        return HttpResponse {
            status: 404,
            reason: "Not Found",
            content_type: "text/plain; charset=utf-8",
            cache_control: "no-store",
            body: b"not found".to_vec(),
        };
    };

    let trimmed = path.trim_start_matches('/');
    let relative = if trimmed.is_empty() {
        "index.html"
    } else {
        trimmed
    };
    if validate_repo_relative_path(relative).is_err() {
        return HttpResponse {
            status: 400,
            reason: "Bad Request",
            content_type: "text/plain; charset=utf-8",
            cache_control: "no-store",
            body: b"invalid path".to_vec(),
        };
    }
    let candidate = root.join(relative);
    let resolved = match canonicalize_within_root(root, &candidate) {
        Ok(p) => p,
        Err(_) => {
            return HttpResponse {
                status: 404,
                reason: "Not Found",
                content_type: "text/plain; charset=utf-8",
                cache_control: "no-store",
                body: b"not found".to_vec(),
            };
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
            HttpResponse {
                status: 200,
                reason: "OK",
                content_type,
                cache_control,
                body: if method == "HEAD" { Vec::new() } else { bytes },
            }
        }
        Err(_) => HttpResponse {
            status: 404,
            reason: "Not Found",
            content_type: "text/plain; charset=utf-8",
            cache_control: "no-store",
            body: b"not found".to_vec(),
        },
    }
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

struct ParsedRequestHead<'a> {
    method: &'a str,
    target: &'a str,
    is_ws: bool,
    host: Option<&'a str>,
    origin: Option<&'a str>,
}

fn parse_request_head(head: &str) -> Option<ParsedRequestHead<'_>> {
    let mut lines = head.split("\r\n");
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?;
    let target = parts.next()?;
    let mut is_ws = false;
    let mut host = None;
    let mut origin = None;
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim();
            let val = v.trim();
            if key.eq_ignore_ascii_case("upgrade") && val.eq_ignore_ascii_case("websocket") {
                is_ws = true;
            } else if key.eq_ignore_ascii_case("host") {
                host = Some(val);
            } else if key.eq_ignore_ascii_case("origin") {
                origin = Some(val);
            }
        }
    }
    Some(ParsedRequestHead {
        method,
        target,
        is_ws,
        host,
        origin,
    })
}

async fn handle_connection(
    mut stream: TcpStream,
    state: ServerState,
    static_dir: Option<PathBuf>,
    in_flight: Arc<Semaphore>,
) -> Result<()> {
    let mut peek_buf = [0u8; 8192];
    let n = stream.peek(&mut peek_buf).await?;
    if n == 0 {
        return Ok(());
    }
    let head = String::from_utf8_lossy(&peek_buf[..n]);
    let Some(parsed) = parse_request_head(&head) else {
        let resp = HttpResponse {
            status: 400,
            reason: "Bad Request",
            content_type: "text/plain; charset=utf-8",
            cache_control: "no-store",
            body: b"malformed request".to_vec(),
        };
        stream.write_all(&resp.to_wire_bytes()).await?;
        return Ok(());
    };

    let path = parsed.target.split('?').next().unwrap_or("/");
    if parsed.is_ws && path == "/ws" {
        if !is_origin_allowed(parsed.origin, parsed.host) {
            let resp = HttpResponse {
                status: 403,
                reason: "Forbidden",
                content_type: "text/plain; charset=utf-8",
                cache_control: "no-store",
                body: b"cross-origin websocket rejected".to_vec(),
            };
            stream.write_all(&resp.to_wire_bytes()).await?;
            stream.flush().await?;
            return Ok(());
        }
        handle_ws_stream(stream, state, in_flight).await
    } else {
        let mut req_buf = vec![0u8; n];
        let _ = stream.read(&mut req_buf).await?;
        let resp =
            handle_http_request(parsed.method, parsed.target, &state, static_dir.as_deref()).await;
        stream.write_all(&resp.to_wire_bytes()).await?;
        stream.flush().await?;
        Ok(())
    }
}

async fn handle_ws_stream(
    stream: TcpStream,
    state: ServerState,
    in_flight: Arc<Semaphore>,
) -> Result<()> {
    let ws_config = WebSocketConfig::default()
        .max_message_size(Some(MAX_FRAME_SIZE))
        .max_frame_size(Some(MAX_FRAME_SIZE));
    let ws_stream = tokio_tungstenite::accept_async_with_config(stream, Some(ws_config))
        .await
        .context("WebSocket handshake failed")?;
    let (mut sender, mut receiver) = ws_stream.split();
    let session = state.new_session();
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
    Ok(())
}

pub async fn run_web(
    listen: SocketAddr,
    state: ServerState,
    static_dir: Option<PathBuf>,
) -> Result<()> {
    let listener = TcpListener::bind(listen)
        .await
        .with_context(|| format!("failed to bind web server on {listen}"))?;
    log::info!("githunk-server web listening on http://{listen}");
    let in_flight = Arc::new(Semaphore::new(MAX_IN_FLIGHT));

    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (stream, _addr) = accepted.context("accept failed")?;
                let state = state.clone();
                let static_dir = static_dir.clone();
                let sem = in_flight.clone();
                tokio::spawn(async move {
                    if let Err(err) = handle_connection(stream, state, static_dir, sem).await {
                        log::warn!("web connection closed with error: {err}");
                    }
                });
            }
            _ = tokio::signal::ctrl_c() => {
                log::info!("githunk-server web shutting down");
                break;
            }
        }
    }
    Ok(())
}

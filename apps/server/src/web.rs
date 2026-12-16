use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use futures_util::{SinkExt, StreamExt};
use githunk_remote_proto::{
    PROTOCOL_VERSION, RequestEnvelope, ResponseEnvelope, canonicalize_within_root, decode_frame,
    encode_frame, validate_repo_relative_path,
};
use serde::Serialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;

use crate::dispatch::ServerState;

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
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn to_wire_bytes(&self) -> Vec<u8> {
        let mut out = format!(
            "HTTP/1.1 {} {}\r\n\
             Content-Type: {}\r\n\
             Content-Length: {}\r\n\
             {}: {}\r\n\
             {}: {}\r\n\
             Connection: close\r\n\r\n",
            self.status,
            self.reason,
            self.content_type,
            self.body.len(),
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

pub fn handle_http_request(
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
            body: if method == "HEAD" { Vec::new() } else { body },
        };
    }

    let Some(root) = static_dir else {
        return HttpResponse {
            status: 404,
            reason: "Not Found",
            content_type: "text/plain; charset=utf-8",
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
                body: b"not found".to_vec(),
            };
        }
    };
    match std::fs::read(&resolved) {
        Ok(bytes) => HttpResponse {
            status: 200,
            reason: "OK",
            content_type: content_type_for_path(&resolved),
            body: if method == "HEAD" { Vec::new() } else { bytes },
        },
        Err(_) => HttpResponse {
            status: 404,
            reason: "Not Found",
            content_type: "text/plain; charset=utf-8",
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

fn parse_request_head(head: &str) -> Option<(&str, &str, bool)> {
    let mut lines = head.split("\r\n");
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?;
    let target = parts.next()?;
    let is_ws = lines.any(|line| {
        if let Some((k, v)) = line.split_once(':') {
            k.trim().eq_ignore_ascii_case("upgrade") && v.trim().eq_ignore_ascii_case("websocket")
        } else {
            false
        }
    });
    Some((method, target, is_ws))
}

async fn handle_connection(
    mut stream: TcpStream,
    state: ServerState,
    static_dir: Option<PathBuf>,
) -> Result<()> {
    let mut peek_buf = [0u8; 4096];
    let n = stream.peek(&mut peek_buf).await?;
    if n == 0 {
        return Ok(());
    }
    let head = String::from_utf8_lossy(&peek_buf[..n]);
    let Some((method, target, is_ws)) = parse_request_head(&head) else {
        let resp = HttpResponse {
            status: 400,
            reason: "Bad Request",
            content_type: "text/plain; charset=utf-8",
            body: b"malformed request".to_vec(),
        };
        stream.write_all(&resp.to_wire_bytes()).await?;
        return Ok(());
    };

    let path = target.split('?').next().unwrap_or("/");
    if is_ws && path == "/ws" {
        handle_ws_stream(stream, state).await
    } else {
        // Consume the HTTP request headers before responding.
        let mut req_buf = vec![0u8; n];
        let _ = stream.read(&mut req_buf).await?;
        let resp = handle_http_request(method, target, &state, static_dir.as_deref());
        stream.write_all(&resp.to_wire_bytes()).await?;
        stream.flush().await?;
        Ok(())
    }
}

async fn handle_ws_stream(stream: TcpStream, state: ServerState) -> Result<()> {
    let ws_stream = tokio_tungstenite::accept_async(stream)
        .await
        .context("WebSocket handshake failed")?;
    let (mut sender, mut receiver) = ws_stream.split();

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
                let request: RequestEnvelope = match decode_frame(&bytes) {
                    Ok(req) => req,
                    Err(err) => {
                        log::warn!("invalid binary RPC frame over WebSocket: {err}");
                        break;
                    }
                };
                let state = state.clone();
                let response: ResponseEnvelope = match tokio::task::spawn_blocking(move || {
                    state.handle_request(request)
                })
                .await
                {
                    Ok(resp) => resp,
                    Err(err) => {
                        log::warn!("WebSocket RPC task join error: {err}");
                        break;
                    }
                };
                match encode_frame(&response, false) {
                    Ok(encoded) => {
                        if sender.send(Message::Binary(encoded.into())).await.is_err() {
                            break;
                        }
                    }
                    Err(err) => {
                        log::warn!("failed encoding WebSocket RPC response: {err}");
                        break;
                    }
                }
            }
            Message::Ping(payload) => {
                if sender.send(Message::Pong(payload)).await.is_err() {
                    break;
                }
            }
            Message::Close(_) => break,
            Message::Text(_) | Message::Pong(_) | Message::Frame(_) => {}
        }
    }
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

    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (stream, _addr) = accepted.context("accept failed")?;
                let state = state.clone();
                let static_dir = static_dir.clone();
                tokio::spawn(async move {
                    if let Err(err) = handle_connection(stream, state, static_dir).await {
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

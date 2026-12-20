use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use githunk_backend::BackendError;
use githunk_plugin_remote_proto::{
    CompressionMode, RequestEnvelope, ResponseEnvelope, decode_frame, encode_frame_with,
};
use tungstenite::client::IntoClientRequest;
use tungstenite::http::header::{AUTHORIZATION, HeaderValue};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

use crate::client::RpcTransport;

/// Connection configuration for a native Desktop WebSocket connection to
/// `githunk-server web` over HTTPS/WSS or HTTP/WS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebSocketConnectConfig {
    /// Normalized WebSocket endpoint ending in `/ws`.
    pub endpoint: String,
    /// Optional Bearer connection token passed via `Authorization: Bearer <token>`
    /// during the HTTP upgrade handshake and in `RpcRequest::Handshake`.
    pub auth_token: Option<String>,
}

impl WebSocketConnectConfig {
    pub fn new(raw_endpoint: &str, auth_token: Option<String>) -> Result<Self, BackendError> {
        let endpoint = normalize_ws_endpoint(raw_endpoint)?;
        let auth_token = auth_token
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty());
        if let Some(ref token) = auth_token
            && token.chars().any(|c| c.is_control())
        {
            return Err(BackendError::InvalidInput(
                "connection token contains invalid control characters".to_owned(),
            ));
        }
        Ok(Self {
            endpoint,
            auth_token,
        })
    }
}

/// Normalizes a user-supplied server address into a canonical WebSocket endpoint
/// targeting `githunk-server`'s `/ws` upgrade route.
pub fn normalize_ws_endpoint(raw: &str) -> Result<String, BackendError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(BackendError::InvalidInput(format!(
            "invalid server URL: {raw:?}"
        )));
    }

    let (scheme, rest) = if let Some((raw_scheme, rest)) = trimmed.split_once("://") {
        let mapped = match raw_scheme.to_ascii_lowercase().as_str() {
            "https" | "wss" => "wss",
            "http" | "ws" => "ws",
            _ => {
                return Err(BackendError::InvalidInput(format!(
                    "unsupported URL scheme (expected https, http, wss, or ws): {raw:?}"
                )));
            }
        };
        (mapped, rest)
    } else {
        let authority = trimmed.split('/').next().unwrap_or("");
        let default_scheme = if is_loopback_authority(authority) {
            "ws"
        } else {
            "wss"
        };
        (default_scheme, trimmed)
    };

    if rest.is_empty() || rest.starts_with('/') {
        return Err(BackendError::InvalidInput(format!(
            "missing host in server URL: {raw:?}"
        )));
    }

    let (without_fragment, _) = rest.split_once('#').unwrap_or((rest, ""));
    let (authority_and_path, query) = without_fragment
        .split_once('?')
        .map(|(a, q)| (a, Some(q)))
        .unwrap_or((without_fragment, None));

    let (authority, path) = match authority_and_path.split_once('/') {
        Some((a, p)) => (a, p),
        None => (authority_and_path, ""),
    };
    if authority.is_empty() {
        return Err(BackendError::InvalidInput(format!(
            "missing host in server URL: {raw:?}"
        )));
    }

    let trimmed_path = path.trim_end_matches('/');
    let normalized_path = if trimmed_path.is_empty() {
        "/ws".to_owned()
    } else if trimmed_path == "ws" || trimmed_path.ends_with("/ws") {
        format!("/{trimmed_path}")
    } else {
        format!("/{trimmed_path}/ws")
    };

    let mut out = format!("{scheme}://{authority}{normalized_path}");
    if let Some(q) = query
        && !q.is_empty()
    {
        out.push('?');
        out.push_str(q);
    }
    Ok(out)
}

fn is_loopback_authority(authority: &str) -> bool {
    let host = if let Some(rest) = authority.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

/// Native synchronous WebSocket [`RpcTransport`] for Desktop connections to
/// `githunk-server web` (`/ws`), reusing the same binary Deflate framing as
/// the browser WASM client.
pub struct WebSocketTransport {
    socket: Mutex<WebSocket<MaybeTlsStream<TcpStream>>>,
    closed: Arc<AtomicBool>,
    on_close: Option<Arc<dyn Fn(String) + Send + Sync>>,
}

impl WebSocketTransport {
    pub fn connect(config: &WebSocketConnectConfig) -> Result<Self, BackendError> {
        Self::connect_with_on_close(config, None)
    }

    pub fn connect_with_on_close(
        config: &WebSocketConnectConfig,
        on_close: Option<Arc<dyn Fn(String) + Send + Sync>>,
    ) -> Result<Self, BackendError> {
        let mut request = config
            .endpoint
            .as_str()
            .into_client_request()
            .map_err(|e| {
                BackendError::InvalidInput(format!(
                    "invalid WebSocket URL {}: {e}",
                    config.endpoint
                ))
            })?;
        if let Some(ref token) = config.auth_token {
            let value = HeaderValue::from_str(&format!("Bearer {token}")).map_err(|e| {
                BackendError::InvalidInput(format!("invalid authorization token header: {e}"))
            })?;
            request.headers_mut().insert(AUTHORIZATION, value);
        }

        let (socket, _response) = tungstenite::connect(request).map_err(|e| {
            BackendError::Transport(format!(
                "WebSocket connect to {} failed: {e}",
                config.endpoint
            ))
        })?;

        Ok(Self {
            socket: Mutex::new(socket),
            closed: Arc::new(AtomicBool::new(false)),
            on_close,
        })
    }

    fn notify_closed(&self, reason: String) {
        if !self.closed.swap(true, Ordering::AcqRel)
            && let Some(ref cb) = self.on_close
        {
            cb(reason);
        }
    }
}

impl Drop for WebSocketTransport {
    fn drop(&mut self) {
        if let Ok(mut ws) = self.socket.lock() {
            let _ = ws.close(None);
        }
    }
}

impl RpcTransport for WebSocketTransport {
    fn call(&self, envelope: RequestEnvelope) -> Result<ResponseEnvelope, BackendError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(BackendError::Transport(
                "WebSocket connection closed".to_owned(),
            ));
        }
        let expected_id = envelope.id;
        let payload = encode_frame_with(&envelope, CompressionMode::Deflate)
            .map_err(|e| BackendError::Transport(format!("ws encode failed: {e}")))?;

        let mut ws = self
            .socket
            .lock()
            .map_err(|_| BackendError::Transport("WebSocket transport lock poisoned".to_owned()))?;

        if let Err(err) = ws.send(Message::Binary(payload.into())) {
            let msg = format!("WebSocket write failed: {err}");
            self.notify_closed(msg.clone());
            return Err(BackendError::Transport(msg));
        }

        loop {
            let msg = match ws.read() {
                Ok(msg) => msg,
                Err(err) => {
                    let text = format!("WebSocket read failed: {err}");
                    self.notify_closed(text.clone());
                    return Err(BackendError::Transport(text));
                }
            };
            match msg {
                Message::Binary(bytes) => {
                    let response: ResponseEnvelope = decode_frame(&bytes).map_err(|e| {
                        let text = format!("WebSocket frame decode failed: {e}");
                        self.notify_closed(text.clone());
                        BackendError::Transport(text)
                    })?;
                    if response.id == 0 {
                        // Server push notification (e.g. WatchEvent); continue waiting for our RPC reply.
                        continue;
                    }
                    if response.id == expected_id {
                        return Ok(response);
                    }
                }
                Message::Ping(data) => {
                    let _ = ws.send(Message::Pong(data));
                }
                Message::Pong(_) => {}
                Message::Close(frame) => {
                    let reason = frame
                        .map(|f| format!("WebSocket closed ({}: {})", f.code, f.reason))
                        .unwrap_or_else(|| "WebSocket closed by server".to_owned());
                    self.notify_closed(reason.clone());
                    return Err(BackendError::Transport(reason));
                }
                Message::Text(_) | Message::Frame(_) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn join_url(scheme: &str, rest: &str) -> String {
        format!("{scheme}://{rest}")
    }

    #[test]
    fn normalize_ws_endpoint_handles_http_https_ws_wss_and_bare_hosts() {
        assert_eq!(
            normalize_ws_endpoint(&join_url("https", "dev-server.local")).unwrap(),
            join_url("wss", "dev-server.local/ws")
        );
        assert_eq!(
            normalize_ws_endpoint(&join_url("https", "dev-server.local/")).unwrap(),
            join_url("wss", "dev-server.local/ws")
        );
        assert_eq!(
            normalize_ws_endpoint(&join_url("https", "dev-server.local/ws")).unwrap(),
            join_url("wss", "dev-server.local/ws")
        );
        assert_eq!(
            normalize_ws_endpoint(&join_url("https", "dev-server.local/githunk")).unwrap(),
            join_url("wss", "dev-server.local/githunk/ws")
        );
        assert_eq!(
            normalize_ws_endpoint(&join_url("https", "dev-server.local/githunk/ws")).unwrap(),
            join_url("wss", "dev-server.local/githunk/ws")
        );
        assert_eq!(
            normalize_ws_endpoint(&join_url("http", "127.0.0.1:7878")).unwrap(),
            join_url("ws", "127.0.0.1:7878/ws")
        );
        assert_eq!(
            normalize_ws_endpoint(&join_url("wss", "dev-server.local:8443/ws")).unwrap(),
            join_url("wss", "dev-server.local:8443/ws")
        );
        assert_eq!(
            normalize_ws_endpoint("localhost:7878").unwrap(),
            join_url("ws", "localhost:7878/ws")
        );
        assert_eq!(
            normalize_ws_endpoint("127.0.0.1:7878").unwrap(),
            join_url("ws", "127.0.0.1:7878/ws")
        );
        assert_eq!(
            normalize_ws_endpoint("dev-server.local:8443").unwrap(),
            join_url("wss", "dev-server.local:8443/ws")
        );
    }

    #[test]
    fn normalize_ws_endpoint_rejects_invalid_inputs() {
        assert!(normalize_ws_endpoint("").is_err());
        assert!(normalize_ws_endpoint("   ").is_err());
        assert!(normalize_ws_endpoint(&join_url("ftp", "dev-server.local")).is_err());
        assert!(normalize_ws_endpoint(&join_url("https", "")).is_err());
        assert!(normalize_ws_endpoint(&join_url("https", "bad host/ws")).is_err());
    }

    #[test]
    fn connect_config_trims_and_validates_token() {
        let cfg = WebSocketConnectConfig::new(
            &join_url("https", "dev-server.local"),
            Some("  secret  ".into()),
        )
        .unwrap();
        assert_eq!(cfg.endpoint, join_url("wss", "dev-server.local/ws"));
        assert_eq!(cfg.auth_token.as_deref(), Some("secret"));

        let empty =
            WebSocketConnectConfig::new(&join_url("https", "dev-server.local"), Some("   ".into()))
                .unwrap();
        assert_eq!(empty.auth_token, None);

        assert!(
            WebSocketConnectConfig::new(
                &join_url("https", "dev-server.local"),
                Some("bad\ntoken".into())
            )
            .is_err()
        );
    }
}

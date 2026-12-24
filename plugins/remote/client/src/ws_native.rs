use std::collections::{HashMap, VecDeque};
use std::io;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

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

const WS_IDLE_BACKOFF_STEPS: [Duration; 5] = [
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
];
const WS_WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const WS_ACTIVE_BACKOFF_STEPS: [Duration; 5] = [
    Duration::from_millis(1),
    Duration::from_millis(2),
    Duration::from_millis(5),
    Duration::from_millis(15),
    Duration::from_millis(30),
];
const WS_CALL_TIMEOUT: Duration = Duration::from_secs(60);

enum WsCommand {
    Call {
        id: u64,
        payload: Vec<u8>,
        reply: mpsc::SyncSender<Result<ResponseEnvelope, BackendError>>,
    },
    Cancel {
        id: u64,
    },
    Shutdown,
}

fn set_stream_nonblocking(stream: &mut MaybeTlsStream<TcpStream>, nonblocking: bool) {
    match stream {
        MaybeTlsStream::Plain(tcp) => {
            let _ = tcp.set_nonblocking(nonblocking);
        }
        MaybeTlsStream::Rustls(tls) => {
            let _ = tls.get_mut().set_nonblocking(nonblocking);
        }
        _ => {}
    }
}

fn is_would_block_err(err: &tungstenite::Error) -> bool {
    matches!(
        err,
        tungstenite::Error::Io(io_err)
            if matches!(io_err.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)
    )
}

fn flush_outbox(
    ws: &mut WebSocket<MaybeTlsStream<TcpStream>>,
    outbox: &mut VecDeque<Message>,
    write_blocked_since: &mut Option<Instant>,
) -> Result<bool, tungstenite::Error> {
    let mut did_work = false;
    loop {
        match ws.flush() {
            Ok(()) => {
                *write_blocked_since = None;
            }
            Err(err) if is_would_block_err(&err) => {
                let since = write_blocked_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= WS_WRITE_TIMEOUT {
                    return Err(err);
                }
                return Ok(did_work);
            }
            Err(err) => return Err(err),
        }
        let Some(msg) = outbox.pop_front() else {
            return Ok(did_work);
        };
        did_work = true;
        match ws.write(msg) {
            Ok(()) => {}
            Err(tungstenite::Error::WriteBufferFull(unsent)) => {
                outbox.push_front(*unsent);
                return Ok(did_work);
            }
            Err(err) => return Err(err),
        }
    }
}

fn fail_pending_calls(
    pending: &mut HashMap<u64, mpsc::SyncSender<Result<ResponseEnvelope, BackendError>>>,
    reason: &str,
) {
    for (_, tx) in pending.drain() {
        let _ = tx.send(Err(BackendError::Transport(reason.to_owned())));
    }
}

fn handle_ws_command(
    cmd: WsCommand,
    ws: &mut WebSocket<MaybeTlsStream<TcpStream>>,
    outbox: &mut VecDeque<Message>,
    write_blocked_since: &mut Option<Instant>,
    pending: &mut HashMap<u64, mpsc::SyncSender<Result<ResponseEnvelope, BackendError>>>,
    notify_close: &impl Fn(String),
) -> bool {
    match cmd {
        WsCommand::Call { id, payload, reply } => {
            outbox.push_back(Message::Binary(payload.into()));
            pending.insert(id, reply);
            if let Err(err) = flush_outbox(ws, outbox, write_blocked_since) {
                let msg = format!("WebSocket write failed: {err}");
                fail_pending_calls(pending, &msg);
                notify_close(msg);
                return false;
            }
            true
        }
        WsCommand::Cancel { id } => {
            pending.remove(&id);
            true
        }
        WsCommand::Shutdown => {
            let _ = ws.close(None);
            let _ = ws.flush();
            fail_pending_calls(pending, "WebSocket connection closed");
            notify_close("WebSocket connection closed".to_owned());
            false
        }
    }
}

fn drain_ws_reads(
    ws: &mut WebSocket<MaybeTlsStream<TcpStream>>,
    outbox: &mut VecDeque<Message>,
    pending: &mut HashMap<u64, mpsc::SyncSender<Result<ResponseEnvelope, BackendError>>>,
    notify_close: &impl Fn(String),
) -> (bool, bool) {
    let mut did_work = false;
    loop {
        match ws.read() {
            Ok(Message::Binary(bytes)) => {
                did_work = true;
                let response: ResponseEnvelope = match decode_frame(&bytes) {
                    Ok(resp) => resp,
                    Err(e) => {
                        let text = format!("WebSocket frame decode failed: {e}");
                        fail_pending_calls(pending, &text);
                        notify_close(text);
                        return (false, did_work);
                    }
                };
                if response.id == 0 {
                    continue;
                }
                if let Some(reply) = pending.remove(&response.id) {
                    let _ = reply.send(Ok(response));
                }
            }
            Ok(Message::Ping(data)) => {
                did_work = true;
                outbox.push_back(Message::Pong(data));
            }
            Ok(Message::Pong(_)) | Ok(Message::Text(_)) | Ok(Message::Frame(_)) => {
                did_work = true;
            }
            Ok(Message::Close(frame)) => {
                let reason = frame
                    .map(|f| format!("WebSocket closed ({}: {})", f.code, f.reason))
                    .unwrap_or_else(|| "WebSocket closed by server".to_owned());
                fail_pending_calls(pending, &reason);
                notify_close(reason);
                return (false, true);
            }
            Err(err) if is_would_block_err(&err) => return (true, did_work),
            Err(err) => {
                let text = format!("WebSocket read failed: {err}");
                fail_pending_calls(pending, &text);
                notify_close(text);
                return (false, did_work);
            }
        }
    }
}

fn run_ws_io_loop(
    mut ws: WebSocket<MaybeTlsStream<TcpStream>>,
    rx: mpsc::Receiver<WsCommand>,
    closed: Arc<AtomicBool>,
    on_close: Option<Arc<dyn Fn(String) + Send + Sync>>,
) {
    set_stream_nonblocking(ws.get_mut(), true);
    let mut pending: HashMap<u64, mpsc::SyncSender<Result<ResponseEnvelope, BackendError>>> =
        HashMap::new();
    let mut outbox: VecDeque<Message> = VecDeque::new();
    let mut write_blocked_since: Option<Instant> = None;
    let notify_close = |reason: String| {
        if !closed.swap(true, Ordering::AcqRel)
            && let Some(ref cb) = on_close
        {
            cb(reason);
        }
    };
    let mut backoff_idx = 0usize;
    let mut idle_backoff_idx = 0usize;

    loop {
        let mut did_work = false;
        loop {
            match rx.try_recv() {
                Ok(cmd) => {
                    did_work = true;
                    if !handle_ws_command(
                        cmd,
                        &mut ws,
                        &mut outbox,
                        &mut write_blocked_since,
                        &mut pending,
                        &notify_close,
                    ) {
                        return;
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    let _ = ws.close(None);
                    let _ = ws.flush();
                    fail_pending_calls(&mut pending, "WebSocket connection closed");
                    notify_close("WebSocket connection closed".to_owned());
                    return;
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }

        let (alive, read_work) = drain_ws_reads(&mut ws, &mut outbox, &mut pending, &notify_close);
        if !alive {
            return;
        }
        did_work |= read_work;

        match flush_outbox(&mut ws, &mut outbox, &mut write_blocked_since) {
            Ok(write_work) => did_work |= write_work,
            Err(err) => {
                let msg = format!("WebSocket write failed: {err}");
                fail_pending_calls(&mut pending, &msg);
                notify_close(msg);
                return;
            }
        }

        let is_idle = pending.is_empty() && outbox.is_empty() && write_blocked_since.is_none();
        if is_idle {
            backoff_idx = 0;
            if did_work {
                idle_backoff_idx = 0;
            }
            let idle_wait = WS_IDLE_BACKOFF_STEPS[idle_backoff_idx];
            idle_backoff_idx = (idle_backoff_idx + 1).min(WS_IDLE_BACKOFF_STEPS.len() - 1);
            match rx.recv_timeout(idle_wait) {
                Ok(cmd) => {
                    idle_backoff_idx = 0;
                    if !handle_ws_command(
                        cmd,
                        &mut ws,
                        &mut outbox,
                        &mut write_blocked_since,
                        &mut pending,
                        &notify_close,
                    ) {
                        return;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let _ = ws.close(None);
                    let _ = ws.flush();
                    notify_close("WebSocket connection closed".to_owned());
                    return;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        } else if did_work {
            backoff_idx = 0;
            idle_backoff_idx = 0;
        } else {
            idle_backoff_idx = 0;
            let wait = WS_ACTIVE_BACKOFF_STEPS[backoff_idx];
            backoff_idx = (backoff_idx + 1).min(WS_ACTIVE_BACKOFF_STEPS.len() - 1);
            match rx.recv_timeout(wait) {
                Ok(cmd) => {
                    backoff_idx = 0;
                    if !handle_ws_command(
                        cmd,
                        &mut ws,
                        &mut outbox,
                        &mut write_blocked_since,
                        &mut pending,
                        &notify_close,
                    ) {
                        return;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let _ = ws.close(None);
                    let _ = ws.flush();
                    fail_pending_calls(&mut pending, "WebSocket connection closed");
                    notify_close("WebSocket connection closed".to_owned());
                    return;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

/// Native multiplexed WebSocket [`RpcTransport`] for Desktop connections to
/// `githunk-server web` (`/ws`), reusing the same binary Deflate framing as
/// the browser WASM client.
pub struct WebSocketTransport {
    tx: mpsc::Sender<WsCommand>,
    closed: Arc<AtomicBool>,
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

        let closed = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let bg_closed = Arc::clone(&closed);
        std::thread::Builder::new()
            .name("githunk-ws-io".to_owned())
            .spawn(move || run_ws_io_loop(socket, rx, bg_closed, on_close))
            .map_err(|e| BackendError::Transport(format!("failed to spawn WS I/O thread: {e}")))?;

        Ok(Self { tx, closed })
    }
}

impl Drop for WebSocketTransport {
    fn drop(&mut self) {
        let _ = self.tx.send(WsCommand::Shutdown);
    }
}

struct CancelOnDrop<'a> {
    tx: &'a mpsc::Sender<WsCommand>,
    id: u64,
    armed: bool,
}

impl Drop for CancelOnDrop<'_> {
    fn drop(&mut self) {
        if self.armed {
            let _ = self.tx.send(WsCommand::Cancel { id: self.id });
        }
    }
}

impl WebSocketTransport {
    fn call_with_timeout(
        &self,
        envelope: RequestEnvelope,
        timeout: Duration,
    ) -> Result<ResponseEnvelope, BackendError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(BackendError::Transport(
                "WebSocket connection closed".to_owned(),
            ));
        }
        let id = envelope.id;
        let payload = encode_frame_with(&envelope, CompressionMode::Deflate)
            .map_err(|e| BackendError::Transport(format!("ws encode failed: {e}")))?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.tx
            .send(WsCommand::Call {
                id,
                payload,
                reply: reply_tx,
            })
            .map_err(|_| BackendError::Transport("WebSocket connection closed".to_owned()))?;
        let mut cancel_guard = CancelOnDrop {
            tx: &self.tx,
            id,
            armed: true,
        };

        let deadline = Instant::now() + timeout;
        match reply_rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(result) => {
                cancel_guard.armed = false;
                result
            }
            Err(mpsc::RecvTimeoutError::Timeout) => Err(BackendError::Transport(
                "WebSocket RPC request timed out".to_owned(),
            )),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                cancel_guard.armed = false;
                Err(BackendError::Transport(
                    "WebSocket connection closed".to_owned(),
                ))
            }
        }
    }
}

impl RpcTransport for WebSocketTransport {
    fn call(&self, envelope: RequestEnvelope) -> Result<ResponseEnvelope, BackendError> {
        self.call_with_timeout(envelope, WS_CALL_TIMEOUT)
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

    fn make_req(id: u64) -> RequestEnvelope {
        RequestEnvelope {
            id,
            request: githunk_plugin_remote_proto::RpcRequest::Ping,
        }
    }

    fn make_resp(id: u64) -> ResponseEnvelope {
        ResponseEnvelope {
            id,
            result: Ok(githunk_plugin_remote_proto::RpcResponse::Pong),
        }
    }

    #[test]
    fn ws_transport_multiplexes_out_of_order_cancels_timeouts_and_shuts_down() {
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind ws test server");
        let addr = listener.local_addr().unwrap();
        let (server_done_tx, server_done_rx) = mpsc::channel::<()>();

        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept ws client");
            let mut ws = tungstenite::accept(stream).expect("ws handshake");
            let mut held: Option<u64> = None;
            let mut count = 0usize;
            while let Ok(msg) = ws.read() {
                match msg {
                    Message::Binary(bytes) => {
                        let req: RequestEnvelope = decode_frame(&bytes).expect("decode req");
                        count += 1;
                        // Hold id=1 until id=2 arrives to prove out-of-order multiplexing.
                        if req.id == 1 {
                            held = Some(1);
                        } else if req.id == 2 {
                            let r2 =
                                encode_frame_with(&make_resp(2), CompressionMode::Deflate).unwrap();
                            ws.send(Message::Binary(r2.into())).unwrap();
                            if let Some(h) = held.take() {
                                let r1 = encode_frame_with(&make_resp(h), CompressionMode::Deflate)
                                    .unwrap();
                                ws.send(Message::Binary(r1.into())).unwrap();
                            }
                        } else if req.id == 3 {
                            // Delay response past client timeout, then still send it later.
                            std::thread::sleep(Duration::from_millis(120));
                            let r3 =
                                encode_frame_with(&make_resp(3), CompressionMode::Deflate).unwrap();
                            let _ = ws.send(Message::Binary(r3.into()));
                        } else if req.id == 4 {
                            let r4 =
                                encode_frame_with(&make_resp(4), CompressionMode::Deflate).unwrap();
                            ws.send(Message::Binary(r4.into())).unwrap();
                        }
                    }
                    Message::Close(_) => break,
                    _ => {}
                }
            }
            assert_eq!(count, 4);
            let _ = server_done_tx.send(());
        });

        let endpoint = format!("ws://{addr}/ws");
        let cfg = WebSocketConnectConfig::new(&endpoint, None).unwrap();
        let close_flag = Arc::new(AtomicBool::new(false));
        let close_flag_cb = Arc::clone(&close_flag);
        let transport = Arc::new(
            WebSocketTransport::connect_with_on_close(
                &cfg,
                Some(Arc::new(move |_| {
                    close_flag_cb.store(true, Ordering::Release);
                })),
            )
            .expect("connect ws"),
        );

        let t1 = Arc::clone(&transport);
        let h1 = std::thread::spawn(move || t1.call(make_req(1)).unwrap().id);
        std::thread::sleep(Duration::from_millis(20));
        let t2 = Arc::clone(&transport);
        let h2 = std::thread::spawn(move || t2.call(make_req(2)).unwrap().id);
        assert_eq!(h2.join().unwrap(), 2);
        assert_eq!(h1.join().unwrap(), 1);

        // Timed-out call sends Cancel; stale response for id=3 is ignored and id=4 succeeds.
        let timeout_err = transport
            .call_with_timeout(make_req(3), Duration::from_millis(40))
            .expect_err("expected timeout");
        assert!(timeout_err.to_string().contains("timed out"));
        std::thread::sleep(Duration::from_millis(120));
        assert_eq!(transport.call(make_req(4)).unwrap().id, 4);

        drop(transport);
        server_done_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("server thread exited after transport drop");
        server.join().unwrap();
        assert!(close_flag.load(Ordering::Acquire));
    }
}

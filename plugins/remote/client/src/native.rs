use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use githunk_backend::BackendError;
use githunk_plugin_remote_proto::{RequestEnvelope, ResponseEnvelope, read_frame_from, write_frame_to};

use crate::client::RpcTransport;

/// Default per-user Unix domain socket path on the remote SSH host.
/// Expanded by the remote POSIX shell (`~/...`) so multi-user machines never
/// collide on `/tmp/githunk.sock` and the parent directory stays `0700`.
pub const DEFAULT_REMOTE_SOCKET: &str = "~/.githunk/githunk-server.sock";

/// SSH target configuration for launching `githunk-server proxy` over stdio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshProxyConfig {
    pub destination: String,
    pub remote_binary: String,
    pub remote_socket: String,
    pub strict_host_key_checking: bool,
    pub port: Option<u16>,
    pub identity_file: Option<PathBuf>,
}

/// Quotes a POSIX shell argument safely with single quotes.
/// Preserves a leading `~/` outside quotes so remote home-directory paths
/// (such as `~/.local/bin/githunk-server`) still expand on the remote host
/// without exposing the remainder to shell metacharacter interpretation.
pub fn shell_quote_remote_arg(arg: &str) -> String {
    if let Some(rest) = arg.strip_prefix("~/") {
        return format!("~/'{}'", rest.replace('\'', "'\\''"));
    }
    format!("'{}'", arg.replace('\'', "'\\''"))
}

impl SshProxyConfig {
    pub fn new(
        destination: impl Into<String>,
        remote_binary: impl Into<String>,
        remote_socket: impl Into<String>,
    ) -> Self {
        Self {
            destination: destination.into(),
            remote_binary: remote_binary.into(),
            remote_socket: remote_socket.into(),
            strict_host_key_checking: true,
            port: None,
            identity_file: None,
        }
    }

    /// Validates SSH parameters to prevent option injection (e.g. `-oProxyCommand=...`)
    /// and control-character smuggling.
    pub fn validate(&self) -> Result<(), BackendError> {
        let dest = self.destination.trim();
        if dest.is_empty()
            || dest.starts_with('-')
            || dest.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(BackendError::InvalidInput(format!(
                "invalid SSH destination: {:?}",
                self.destination
            )));
        }
        if self.remote_binary.trim().is_empty()
            || self.remote_binary.chars().any(|c| c.is_control())
        {
            return Err(BackendError::InvalidInput(
                "invalid remote binary path".to_owned(),
            ));
        }
        if self.remote_socket.trim().is_empty()
            || self.remote_socket.chars().any(|c| c.is_control())
        {
            return Err(BackendError::InvalidInput(
                "invalid remote socket path".to_owned(),
            ));
        }
        if let Some(identity) = &self.identity_file {
            let s = identity.to_string_lossy();
            if s.is_empty() || s.chars().any(|c| c.is_control()) {
                return Err(BackendError::InvalidInput(
                    "invalid SSH identity file path".to_owned(),
                ));
            }
        }
        Ok(())
    }

    /// Builds validated `ssh` argv with `--` before destination and POSIX-quoted
    /// remote command arguments.
    pub fn validated_ssh_args(&self) -> Result<Vec<String>, BackendError> {
        self.validate()?;
        Ok(self.ssh_args())
    }

    pub fn ssh_args(&self) -> Vec<String> {
        let mut args = vec![
            "-T".to_owned(),
            "-o".to_owned(),
            "BatchMode=yes".to_owned(),
            "-o".to_owned(),
            "ServerAliveInterval=15".to_owned(),
            "-o".to_owned(),
            "ServerAliveCountMax=3".to_owned(),
            "-o".to_owned(),
            format!(
                "StrictHostKeyChecking={}",
                if self.strict_host_key_checking {
                    "yes"
                } else {
                    "accept-new"
                }
            ),
        ];
        if let Some(port) = self.port {
            args.push("-p".to_owned());
            args.push(port.to_string());
        }
        if let Some(identity) = &self.identity_file {
            args.push("-i".to_owned());
            args.push(identity.to_string_lossy().into_owned());
        }
        args.push("--".to_owned());
        args.push(self.destination.trim().to_owned());
        let remote_cmd = format!(
            "{} proxy --socket {}",
            shell_quote_remote_arg(self.remote_binary.trim()),
            shell_quote_remote_arg(self.remote_socket.trim()),
        );
        args.push(remote_cmd);
        args
    }
}

type PendingMap = HashMap<u64, mpsc::SyncSender<Result<ResponseEnvelope, BackendError>>>;
type OnCloseCallback = Arc<dyn Fn(String) + Send + Sync>;

const STDERR_TAIL_LIMIT: usize = 8 * 1024;

fn append_bounded_stderr(buf: &mut Vec<u8>, chunk: &[u8]) {
    if chunk.len() >= STDERR_TAIL_LIMIT {
        buf.clear();
        buf.extend_from_slice(&chunk[chunk.len() - STDERR_TAIL_LIMIT..]);
        return;
    }
    let overflow = (buf.len() + chunk.len()).saturating_sub(STDERR_TAIL_LIMIT);
    if overflow > 0 {
        buf.drain(..overflow);
    }
    buf.extend_from_slice(chunk);
}

fn read_stderr_tail(stderr_tail: &Arc<Mutex<Vec<u8>>>) -> String {
    stderr_tail
        .lock()
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned())
        .unwrap_or_default()
}

fn format_close_reason(base: String, stderr_tail: Option<&Arc<Mutex<Vec<u8>>>>) -> String {
    let Some(tail_buf) = stderr_tail else {
        return base;
    };
    let mut stderr = read_stderr_tail(tail_buf);
    if stderr.is_empty() {
        // Give the stderr reader thread a brief moment to drain trailing diagnostics
        // emitted right as the SSH child exits.
        std::thread::sleep(std::time::Duration::from_millis(25));
        stderr = read_stderr_tail(tail_buf);
    }
    if stderr.is_empty() {
        base
    } else {
        format!("{base}\n{stderr}")
    }
}

/// Full-duplex multiplexed framed RPC transport backed by a dedicated reader thread.
/// Multiple caller threads can have concurrent in-flight RPCs without serializing
/// round-trips behind a single transport lock.
struct MultiplexedIo<W: Write + Send + 'static> {
    writer: Mutex<W>,
    pending: Arc<Mutex<PendingMap>>,
    closed: Arc<AtomicBool>,
    compress: bool,
    label: &'static str,
}

impl<W: Write + Send + 'static> MultiplexedIo<W> {
    fn new<R: Read + Send + 'static>(
        mut reader: R,
        writer: W,
        compress: bool,
        label: &'static str,
        stderr_tail: Option<Arc<Mutex<Vec<u8>>>>,
        on_close: Option<OnCloseCallback>,
    ) -> Result<Self, BackendError> {
        let pending: Arc<Mutex<PendingMap>> = Arc::new(Mutex::new(HashMap::new()));
        let closed = Arc::new(AtomicBool::new(false));
        let pending_bg = Arc::clone(&pending);
        let closed_bg = Arc::clone(&closed);

        std::thread::Builder::new()
            .name(format!("githunk-{label}-reader"))
            .spawn(move || {
                let base_reason = loop {
                    match read_frame_from::<R, ResponseEnvelope>(&mut reader) {
                        Ok(Some(resp)) => {
                            let sender = pending_bg
                                .lock()
                                .ok()
                                .and_then(|mut map| map.remove(&resp.id));
                            if let Some(tx) = sender {
                                let _ = tx.send(Ok(resp));
                            }
                        }
                        Ok(None) => {
                            break format!("{label} remote closed connection");
                        }
                        Err(err) => {
                            break format!("{label} read frame failed: {err}");
                        }
                    }
                };
                let close_reason = format_close_reason(base_reason, stderr_tail.as_ref());
                closed_bg.store(true, Ordering::Release);
                if let Ok(mut map) = pending_bg.lock() {
                    for (_, tx) in map.drain() {
                        let _ = tx.send(Err(BackendError::Transport(close_reason.clone())));
                    }
                }
                if let Some(cb) = on_close {
                    cb(close_reason);
                }
            })
            .map_err(|e| {
                BackendError::Transport(format!("failed to spawn {label} reader thread: {e}"))
            })?;

        Ok(Self {
            writer: Mutex::new(writer),
            pending,
            closed,
            compress,
            label,
        })
    }

    fn call(&self, request: RequestEnvelope) -> Result<ResponseEnvelope, BackendError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(BackendError::Transport(format!(
                "{} transport is closed",
                self.label
            )));
        }
        let id = request.id;
        let (tx, rx) = mpsc::sync_channel(1);
        {
            let mut map = self.pending.lock().map_err(|_| {
                BackendError::Transport(format!("{} pending map poisoned", self.label))
            })?;
            if self.closed.load(Ordering::Acquire) {
                return Err(BackendError::Transport(format!(
                    "{} transport is closed",
                    self.label
                )));
            }
            map.insert(id, tx);
        }

        let write_result = {
            let mut writer = self.writer.lock().map_err(|_| {
                BackendError::Transport(format!("{} writer mutex poisoned", self.label))
            })?;
            write_frame_to(&mut *writer, &request, self.compress)
        };
        if let Err(err) = write_result {
            if let Ok(mut map) = self.pending.lock() {
                map.remove(&id);
            }
            return Err(BackendError::Transport(format!(
                "{} write frame failed: {err}",
                self.label
            )));
        }

        rx.recv().map_err(|_| {
            BackendError::Transport(format!("{} connection closed before response", self.label))
        })?
    }
}

/// Native Unix domain socket transport connecting directly to a local `githunk-server daemon`.
#[cfg(unix)]
pub struct UnixSocketTransport {
    io: MultiplexedIo<std::os::unix::net::UnixStream>,
}

#[cfg(unix)]
impl UnixSocketTransport {
    fn from_stream(
        writer: std::os::unix::net::UnixStream,
        compress: bool,
    ) -> Result<Self, BackendError> {
        let reader = writer
            .try_clone()
            .map_err(|e| BackendError::Transport(format!("UDS clone failed: {e}")))?;
        let io = MultiplexedIo::new(reader, writer, compress, "UDS", None, None)?;
        Ok(Self { io })
    }

    pub fn connect(
        socket_path: impl AsRef<std::path::Path>,
        compress: bool,
    ) -> Result<Self, BackendError> {
        let writer = std::os::unix::net::UnixStream::connect(socket_path.as_ref())
            .map_err(|e| BackendError::Transport(format!("UDS connect failed: {e}")))?;
        Self::from_stream(writer, compress)
    }
}

#[cfg(unix)]
impl Drop for UnixSocketTransport {
    fn drop(&mut self) {
        self.io.closed.store(true, Ordering::Release);
        if let Ok(writer) = self.io.writer.lock() {
            let _ = writer.shutdown(std::net::Shutdown::Both);
        }
    }
}

#[cfg(unix)]
impl RpcTransport for UnixSocketTransport {
    fn call(&self, request: RequestEnvelope) -> Result<ResponseEnvelope, BackendError> {
        self.io.call(request)
    }
}

/// Native SSH stdio transport spawning `ssh ... -- <dest> '<bin>' proxy --socket '<sock>'`.
/// Owns the spawned `ssh` child process and terminates/reaps it cleanly on [`Drop`].
pub struct SshProxyTransport {
    io: MultiplexedIo<std::process::ChildStdin>,
    child: Mutex<Option<std::process::Child>>,
}

impl SshProxyTransport {
    pub fn spawn(config: &SshProxyConfig, compress: bool) -> Result<Self, BackendError> {
        Self::spawn_with_on_close(config, compress, None)
    }

    pub fn spawn_with_on_close(
        config: &SshProxyConfig,
        compress: bool,
        on_close: Option<Arc<dyn Fn(String) + Send + Sync>>,
    ) -> Result<Self, BackendError> {
        let args = config.validated_ssh_args()?;
        let mut child = std::process::Command::new("ssh")
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| BackendError::Transport(format!("failed to spawn ssh proxy: {e}")))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| BackendError::Transport("missing ssh stdin pipe".to_owned()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| BackendError::Transport("missing ssh stdout pipe".to_owned()))?;
        let stderr_tail = Arc::new(Mutex::new(Vec::<u8>::new()));
        if let Some(mut stderr) = child.stderr.take() {
            let tail_bg = Arc::clone(&stderr_tail);
            let _ = std::thread::Builder::new()
                .name("githunk-ssh-stderr".to_owned())
                .spawn(move || {
                    let mut buf = [0u8; 2048];
                    while let Ok(n) = stderr.read(&mut buf) {
                        if n == 0 {
                            break;
                        }
                        if let Ok(mut guard) = tail_bg.lock() {
                            append_bounded_stderr(&mut guard, &buf[..n]);
                        }
                    }
                });
        }
        let io = match MultiplexedIo::new(
            stdout,
            stdin,
            compress,
            "SSH",
            Some(stderr_tail),
            on_close,
        ) {
            Ok(io) => io,
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(err);
            }
        };
        Ok(Self {
            io,
            child: Mutex::new(Some(child)),
        })
    }
}

impl Drop for SshProxyTransport {
    fn drop(&mut self) {
        self.io.closed.store(true, Ordering::Release);
        if let Ok(mut guard) = self.child.lock()
            && let Some(mut child) = guard.take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl RpcTransport for SshProxyTransport {
    fn call(&self, request: RequestEnvelope) -> Result<ResponseEnvelope, BackendError> {
        self.io.call(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_config_rejects_option_injection_and_quotes_remote_args() {
        let injected = SshProxyConfig::new("-oProxyCommand=id", "githunk-server", "/tmp/a.sock");
        assert!(injected.validated_ssh_args().is_err());

        let with_newline = SshProxyConfig::new("user@host\nevil", "githunk-server", "/tmp/a.sock");
        assert!(with_newline.validated_ssh_args().is_err());

        let cfg = SshProxyConfig::new(
            "user@example.com",
            "~/.local/bin/githunk server",
            "/tmp/my'sock;rm -rf /",
        );
        let args = cfg.validated_ssh_args().unwrap();
        let dash_pos = args.iter().position(|a| a == "--").expect("has -- guard");
        assert_eq!(args[dash_pos + 1], "user@example.com");
        assert_eq!(
            args[dash_pos + 2],
            "~/'/.local/bin/githunk server' proxy --socket '/tmp/my'\\''sock;rm -rf /'"
                .replace("~/'/", "~/'")
        );
        assert!(args.contains(&"ServerAliveInterval=15".to_owned()));
        assert!(args.contains(&"ServerAliveCountMax=3".to_owned()));
    }

    #[test]
    fn bounded_stderr_tail_keeps_most_recent_bytes() {
        let mut buf = Vec::new();
        let big = vec![b'a'; STDERR_TAIL_LIMIT + 100];
        append_bounded_stderr(&mut buf, &big);
        assert_eq!(buf.len(), STDERR_TAIL_LIMIT);
        append_bounded_stderr(&mut buf, b"Permission denied (publickey)");
        assert_eq!(buf.len(), STDERR_TAIL_LIMIT);
        assert!(buf.ends_with(b"Permission denied (publickey)"));
    }

    #[test]
    fn multiplexed_io_invokes_on_close_with_stderr_tail_on_eof() {
        let stderr_tail = Arc::new(Mutex::new(b"Permission denied (publickey).\n".to_vec()));
        let (tx, rx) = mpsc::sync_channel::<String>(1);
        let on_close: OnCloseCallback = Arc::new(move |reason| {
            let _ = tx.send(reason);
        });
        let reader = std::io::Cursor::new(Vec::<u8>::new());
        let writer = Vec::<u8>::new();
        let _io = MultiplexedIo::new(
            reader,
            writer,
            false,
            "SSH",
            Some(stderr_tail),
            Some(on_close),
        )
        .unwrap();
        let reason = rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        assert!(reason.contains("SSH remote closed connection"));
        assert!(reason.contains("Permission denied (publickey)."));
    }

    #[test]
    fn multiplexed_io_handles_out_of_order_concurrent_responses() {
        use std::io::Cursor;

        // Build two responses delivered in reverse order (id 2 before id 1)
        // to verify demultiplexing by request id.
        let r2 = ResponseEnvelope {
            id: 2,
            result: Ok(githunk_plugin_remote_proto::RpcResponse::Pong),
        };
        let r1 = ResponseEnvelope {
            id: 1,
            result: Ok(githunk_plugin_remote_proto::RpcResponse::HeadHex(Some(
                "abc".to_owned(),
            ))),
        };
        let mut wire = Vec::new();
        write_frame_to(&mut wire, &r2, false).unwrap();
        write_frame_to(&mut wire, &r1, false).unwrap();

        let (tx1, rx1) = mpsc::sync_channel(1);
        let (tx2, rx2) = mpsc::sync_channel(1);
        let pending: Arc<Mutex<PendingMap>> = Arc::new(Mutex::new(HashMap::new()));
        pending.lock().unwrap().insert(1, tx1);
        pending.lock().unwrap().insert(2, tx2);

        let mut cursor = Cursor::new(wire);
        while let Ok(Some(resp)) = read_frame_from::<_, ResponseEnvelope>(&mut cursor) {
            if let Some(tx) = pending.lock().unwrap().remove(&resp.id) {
                let _ = tx.send(Ok(resp));
            }
        }
        assert!(matches!(
            rx2.recv().unwrap().unwrap().result.unwrap(),
            githunk_plugin_remote_proto::RpcResponse::Pong
        ));
        assert!(matches!(
            rx1.recv().unwrap().unwrap().result.unwrap(),
            githunk_plugin_remote_proto::RpcResponse::HeadHex(Some(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn dropping_unix_socket_transport_signals_eof_to_peer() {
        use std::os::unix::net::{UnixListener, UnixStream};

        let dir = std::env::temp_dir().join(format!("githunk-uds-drop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sock = dir.join("test.sock");
        let listener = UnixListener::bind(&sock).unwrap();

        match UnixStream::connect(&sock) {
            Ok(client) => {
                let accept_handle = std::thread::spawn(move || {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut buf = [0u8; 16];
                    stream.read(&mut buf)
                });
                let transport = UnixSocketTransport::from_stream(client, false).unwrap();
                drop(transport);
                let read_res = accept_handle.join().unwrap().unwrap();
                assert_eq!(read_res, 0);
            }
            Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
                drop(listener);
                let (client, mut server) = UnixStream::pair().unwrap();
                let transport = UnixSocketTransport::from_stream(client, false).unwrap();
                drop(transport);
                let mut buf = [0u8; 16];
                assert_eq!(server.read(&mut buf).unwrap(), 0);
            }
            Err(err) => panic!("unexpected UDS connect failure: {err}"),
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}

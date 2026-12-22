use super::*;

pub(super) const MAX_IPC_MESSAGE_BYTES: u64 = 64 * 1024;

pub(crate) struct IpcServerGuard {
    cleanup_path: PathBuf,
}

impl Drop for IpcServerGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.cleanup_path);
    }
}

pub(super) fn read_bounded_ipc_line<R: Read>(stream: R) -> Option<String> {
    let mut line = String::new();
    let mut reader = BufReader::new(stream.take(MAX_IPC_MESSAGE_BYTES + 1));
    if reader.read_line(&mut line).is_err() {
        return None;
    }
    if line.is_empty() || line.len() as u64 > MAX_IPC_MESSAGE_BYTES || !line.ends_with('\n') {
        return None;
    }
    Some(line)
}

pub(super) fn parse_ipc_response(line: &str) -> Option<IpcResponse> {
    let trimmed = line.trim();
    if trimmed == "OK" {
        return Some(IpcResponse::ok());
    }
    serde_json::from_str::<IpcResponse>(trimmed).ok()
}

pub(super) fn send_ipc_request_on<S: Read + Write>(
    stream: &mut S,
    request: &IpcRequest,
) -> Option<IpcResponse> {
    let Ok(mut payload) = serde_json::to_string(request) else {
        return None;
    };
    payload.push('\n');
    if payload.len() as u64 > MAX_IPC_MESSAGE_BYTES {
        return None;
    }
    if stream.write_all(payload.as_bytes()).is_err() || stream.flush().is_err() {
        return None;
    }
    let line = read_bounded_ipc_line(&mut *stream)?;
    parse_ipc_response(&line)
}

pub(super) fn ct_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&a, &b) in left.iter().zip(right.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

pub(super) fn handle_ipc_connection<S: Read + Write>(
    stream: &mut S,
    expected_token: Option<&str>,
    on_request: &impl Fn(IpcRequest) -> IpcResponse,
) {
    let Some(line) = read_bounded_ipc_line(&mut *stream) else {
        return;
    };
    if let Ok(req) = serde_json::from_str::<IpcRequest>(line.trim())
        && expected_token.is_none_or(|token| ct_eq(req.token.as_bytes(), token.as_bytes()))
    {
        let response = on_request(req);
        let mut encoded = serde_json::to_string(&response).unwrap_or_else(|_| "OK".to_owned());
        encoded.push('\n');
        let _ = stream.write_all(encoded.as_bytes());
        let _ = stream.flush();
    }
}

#[cfg(unix)]
pub(crate) fn default_ipc_endpoint() -> PathBuf {
    let uid = rustix::process::getuid().as_raw();
    let base = if Path::new("/tmp").is_dir() {
        PathBuf::from("/tmp")
    } else {
        std::env::temp_dir()
    };
    base.join(format!("githunk-ipc-{uid}")).join("ipc.sock")
}

#[cfg(unix)]
pub(super) fn verify_ipc_dir_owner(dir: &Path) -> std::io::Result<std::fs::Metadata> {
    use std::os::unix::fs::MetadataExt as _;
    let meta = std::fs::symlink_metadata(dir)?;
    if !meta.file_type().is_dir() || meta.file_type().is_symlink() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "IPC directory path is not a regular directory",
        ));
    }
    if meta.uid() != rustix::process::getuid().as_raw() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "IPC directory is not owned by the current user",
        ));
    }
    Ok(meta)
}

#[cfg(unix)]
pub(super) fn ensure_secure_ipc_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};

    match verify_ipc_dir_owner(dir) {
        Ok(_) => {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
            return Ok(());
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }

    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let _ = verify_ipc_dir_owner(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

#[cfg(windows)]
pub(crate) fn default_ipc_endpoint() -> Option<PathBuf> {
    settings::default_path()
        .parent()
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("GitHunk")))
        .map(|dir| dir.join("githunk-ipc.json"))
}

#[cfg(unix)]
pub(crate) fn try_forward_to_running_instance(paths: &[PathBuf]) -> Option<IpcResponse> {
    try_forward_to_unix_socket(&default_ipc_endpoint(), paths)
}

#[cfg(unix)]
pub(crate) fn try_forward_command_to_running_instance(
    invocation: &CliInvocation,
) -> Option<IpcResponse> {
    let request = IpcRequest {
        token: String::new(),
        paths: Vec::new(),
        invocation: Some(invocation.clone()),
        activate: true,
    };
    try_forward_request_to_unix_socket(&default_ipc_endpoint(), &request)
}

#[cfg(unix)]
pub(crate) fn try_forward_to_unix_socket(
    socket_path: &Path,
    paths: &[PathBuf],
) -> Option<IpcResponse> {
    let request = IpcRequest {
        token: String::new(),
        paths: paths.to_vec(),
        invocation: None,
        activate: true,
    };
    try_forward_request_to_unix_socket(socket_path, &request)
}

#[cfg(unix)]
pub(crate) fn try_forward_request_to_unix_socket(
    socket_path: &Path,
    request: &IpcRequest,
) -> Option<IpcResponse> {
    use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};
    use std::os::unix::net::UnixStream;

    if let Some(parent) = socket_path.parent() {
        let dir_meta = verify_ipc_dir_owner(parent).ok()?;
        if (dir_meta.mode() & 0o077) != 0 {
            return None;
        }
    }

    let sock_meta = std::fs::symlink_metadata(socket_path).ok()?;
    if !sock_meta.file_type().is_socket()
        || sock_meta.file_type().is_symlink()
        || sock_meta.uid() != rustix::process::getuid().as_raw()
        || (sock_meta.mode() & 0o077) != 0
    {
        return None;
    }

    let mut stream = UnixStream::connect(socket_path).ok()?;
    let _ = stream.set_write_timeout(Some(Duration::from_millis(1500)));
    let _ = stream.set_read_timeout(None);

    send_ipc_request_on(&mut stream, request)
}

#[cfg(unix)]
pub(crate) fn start_ipc_server(
    on_request: impl Fn(IpcRequest) -> IpcResponse + Send + 'static,
) -> Option<IpcServerGuard> {
    start_unix_ipc_server(default_ipc_endpoint(), on_request)
}

#[cfg(unix)]
pub(crate) fn start_unix_ipc_server(
    socket_path: PathBuf,
    on_request: impl Fn(IpcRequest) -> IpcResponse + Send + 'static,
) -> Option<IpcServerGuard> {
    use std::os::unix::fs::{FileTypeExt as _, PermissionsExt as _};
    use std::os::unix::net::{UnixListener, UnixStream};

    if let Some(parent) = socket_path.parent()
        && let Err(error) = ensure_secure_ipc_dir(parent)
    {
        log::warn!(
            "refusing to bind single-instance IPC socket in {}: {error}",
            parent.display()
        );
        return None;
    }

    if let Ok(meta) = std::fs::symlink_metadata(&socket_path) {
        if !meta.file_type().is_socket() {
            log::warn!(
                "refusing to remove non-socket path at {}",
                socket_path.display()
            );
            return None;
        }
        if UnixStream::connect(&socket_path).is_ok() {
            // Another instance is already serving this socket.
            return None;
        }
        let _ = std::fs::remove_file(&socket_path);
    }

    let listener = match UnixListener::bind(&socket_path) {
        Ok(listener) => listener,
        Err(error) => {
            log::warn!(
                "failed to bind single-instance IPC socket {}: {error}",
                socket_path.display()
            );
            return None;
        }
    };
    if let Err(error) =
        std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o600))
    {
        log::warn!(
            "failed to restrict permissions on single-instance IPC socket {}: {error}",
            socket_path.display()
        );
        let _ = std::fs::remove_file(&socket_path);
        return None;
    }

    let spawn_result = std::thread::Builder::new()
        .name("githunk-ipc".to_owned())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    continue;
                };
                let timeout = Some(Duration::from_millis(1500));
                let _ = stream.set_read_timeout(timeout);
                let _ = stream.set_write_timeout(timeout);
                handle_ipc_connection(&mut stream, None, &on_request);
            }
        });
    if let Err(error) = spawn_result {
        log::warn!("failed to spawn single-instance IPC thread: {error}");
        let _ = std::fs::remove_file(&socket_path);
        return None;
    }

    Some(IpcServerGuard {
        cleanup_path: socket_path,
    })
}

#[cfg(windows)]
#[derive(Serialize, Deserialize)]
pub(super) struct WindowsIpcEndpoint {
    port: u16,
    token: String,
}

#[cfg(windows)]
pub(super) fn generate_ipc_token() -> Option<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).ok()?;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    Some(out)
}

#[cfg(windows)]
pub(super) fn try_forward_request_to_windows_instance(
    mut request: IpcRequest,
) -> Option<IpcResponse> {
    use std::net::{SocketAddr, TcpStream};

    let endpoint_path = default_ipc_endpoint()?;
    let contents = std::fs::read_to_string(&endpoint_path).ok()?;
    let endpoint = serde_json::from_str::<WindowsIpcEndpoint>(&contents).ok()?;
    let addr = SocketAddr::from(([127, 0, 0, 1], endpoint.port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(800)).ok()?;
    let _ = stream.set_write_timeout(Some(Duration::from_millis(1500)));
    let _ = stream.set_read_timeout(None);

    request.token = endpoint.token;
    send_ipc_request_on(&mut stream, &request)
}

#[cfg(windows)]
pub(crate) fn try_forward_to_running_instance(paths: &[PathBuf]) -> Option<IpcResponse> {
    try_forward_request_to_windows_instance(IpcRequest {
        token: String::new(),
        paths: paths.to_vec(),
        invocation: None,
        activate: true,
    })
}

#[cfg(windows)]
pub(crate) fn try_forward_command_to_running_instance(
    invocation: &CliInvocation,
) -> Option<IpcResponse> {
    try_forward_request_to_windows_instance(IpcRequest {
        token: String::new(),
        paths: Vec::new(),
        invocation: Some(invocation.clone()),
        activate: true,
    })
}

#[cfg(windows)]
pub(crate) fn start_ipc_server(
    on_request: impl Fn(IpcRequest) -> IpcResponse + Send + 'static,
) -> Option<IpcServerGuard> {
    use std::net::TcpListener;

    let endpoint_path = default_ipc_endpoint()?;
    let listener = TcpListener::bind(("127.0.0.1", 0)).ok()?;
    let port = listener.local_addr().ok()?.port();
    let token = generate_ipc_token()?;
    if let Some(parent) = endpoint_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let payload = serde_json::to_string(&WindowsIpcEndpoint {
        port,
        token: token.clone(),
    })
    .ok()?;
    if let Err(error) = std::fs::write(&endpoint_path, payload) {
        log::warn!(
            "failed to write Windows IPC endpoint {}: {error}",
            endpoint_path.display()
        );
        return None;
    }

    let spawn_result = std::thread::Builder::new()
        .name("githunk-ipc".to_owned())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    continue;
                };
                let timeout = Some(Duration::from_millis(1500));
                let _ = stream.set_read_timeout(timeout);
                let _ = stream.set_write_timeout(timeout);
                handle_ipc_connection(&mut stream, Some(&token), &on_request);
            }
        });
    if let Err(error) = spawn_result {
        log::warn!("failed to spawn single-instance IPC thread: {error}");
        let _ = std::fs::remove_file(&endpoint_path);
        return None;
    }

    Some(IpcServerGuard {
        cleanup_path: endpoint_path,
    })
}

// ---------------------------------------------------------------------------
// VS Code-style `githunk` CLI installation / uninstallation
// ---------------------------------------------------------------------------

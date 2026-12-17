//! CLI argument parsing, single-instance IPC, immediate detach, and VS Code-style
//! `githunk` shell command installation / uninstallation.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::settings;

pub(crate) const CLI_ENV_FLAG: &str = "GITHUNK_CLI";

#[cfg(unix)]
const DEFAULT_UNIX_CLI_TARGET: &str = "/usr/local/bin/githunk";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CliAction {
    PrintVersion,
    PrintHelp,
    Launch {
        paths: Vec<PathBuf>,
        detach: bool,
        foreground: bool,
        silent: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct IpcRequest {
    pub(crate) token: String,
    pub(crate) paths: Vec<PathBuf>,
    pub(crate) activate: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CliInstallStatus {
    Installed { target: PathBuf },
    NotInstalled { target: PathBuf },
    Conflict { target: PathBuf, existing: PathBuf },
}

pub(crate) fn version_text() -> String {
    format!("githunk {}", env!("CARGO_PKG_VERSION"))
}

pub(crate) fn help_text() -> String {
    format!(
        "GitHunk {}\n\n\
         USAGE:\n\
         \x20   githunk [OPTIONS] [PATH...]\n\n\
         ARGS:\n\
         \x20   [PATH...]           One or more Git repository or folder paths to open\n\n\
         OPTIONS:\n\
         \x20   -h, --help          Print help information and exit\n\
         \x20   -V, --version       Print version information and exit\n\
         \x20   -w, --wait          Keep the CLI attached in the foreground (do not detach)\n\
         \x20   --foreground        Run directly in the foreground (do not detach)\n\
         \x20   --detach            Detach immediately after launching the GUI\n\
         \x20   --silent            Start silently in the system tray without opening a window\n",
        env!("CARGO_PKG_VERSION")
    )
}

/// Parses CLI arguments before GPUI/Cocoa initialization so `--version` and
/// `--help` return instantaneously and relative paths are resolved against the
/// caller's working directory.
pub(crate) fn parse_cli_args<I, S>(args: I, cwd: &Path, cli_env_set: bool) -> CliAction
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    let mut paths = Vec::new();
    let mut detach = cli_env_set;
    let mut foreground = false;
    let mut silent = false;
    let mut treat_rest_as_paths = false;

    for raw in args {
        let arg: OsString = raw.into();
        if !treat_rest_as_paths && let Some(text) = arg.to_str() {
            if text.starts_with("-psn_") {
                continue;
            }
            match text {
                "--" => {
                    treat_rest_as_paths = true;
                    continue;
                }
                "-V" | "--version" => return CliAction::PrintVersion,
                "-h" | "--help" => return CliAction::PrintHelp,
                "--detach" => {
                    detach = true;
                    continue;
                }
                "--foreground" | "--no-detach" | "-w" | "--wait" => {
                    foreground = true;
                    continue;
                }
                "--silent" | "--minimized" => {
                    silent = true;
                    continue;
                }
                _ if text.starts_with('-') => {
                    // Ignore unknown flags gracefully so macOS/OS-injected flags
                    // never prevent launching the GUI.
                    continue;
                }
                _ => {}
            }
        }
        let path = resolve_cli_path(Path::new(&arg), cwd);
        if !paths.contains(&path) {
            paths.push(path);
        }
    }

    CliAction::Launch {
        paths,
        detach: detach && !foreground,
        foreground,
        silent,
    }
}

fn resolve_cli_path(path: &Path, cwd: &Path) -> PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    std::fs::canonicalize(&joined).unwrap_or(joined)
}

/// Spawns the current executable in detached foreground mode so the invoking
/// terminal returns immediately.
pub(crate) fn spawn_detached_gui(paths: &[PathBuf], silent: bool) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let mut cmd = Command::new(exe);
    cmd.arg("--foreground")
        .env_remove(CLI_ENV_FLAG)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if silent {
        cmd.arg("--silent");
    }
    if !paths.is_empty() {
        cmd.arg("--");
        for path in paths {
            cmd.arg(path);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    }
    cmd.spawn().map(|_| ())
}

// ---------------------------------------------------------------------------
// Single-instance IPC
// ---------------------------------------------------------------------------

const MAX_IPC_MESSAGE_BYTES: u64 = 64 * 1024;

pub(crate) struct IpcServerGuard {
    cleanup_path: PathBuf,
}

impl Drop for IpcServerGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.cleanup_path);
    }
}

fn read_bounded_ipc_line<R: Read>(stream: R) -> Option<String> {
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

fn send_ipc_request_on<S: Read + Write>(stream: &mut S, request: &IpcRequest) -> bool {
    let Ok(mut payload) = serde_json::to_string(request) else {
        return false;
    };
    payload.push('\n');
    if payload.len() as u64 > MAX_IPC_MESSAGE_BYTES {
        return false;
    }
    if stream.write_all(payload.as_bytes()).is_err() || stream.flush().is_err() {
        return false;
    }
    read_bounded_ipc_line(&mut *stream).is_some_and(|response| response.trim() == "OK")
}

fn ct_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&a, &b) in left.iter().zip(right.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

fn handle_ipc_connection<S: Read + Write>(
    stream: &mut S,
    expected_token: Option<&str>,
    on_request: &impl Fn(IpcRequest),
) {
    let Some(line) = read_bounded_ipc_line(&mut *stream) else {
        return;
    };
    if let Ok(req) = serde_json::from_str::<IpcRequest>(line.trim())
        && expected_token.is_none_or(|token| ct_eq(req.token.as_bytes(), token.as_bytes()))
    {
        on_request(req);
        let _ = stream.write_all(b"OK\n");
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
fn verify_ipc_dir_owner(dir: &Path) -> std::io::Result<std::fs::Metadata> {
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
fn ensure_secure_ipc_dir(dir: &Path) -> std::io::Result<()> {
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
pub(crate) fn try_forward_to_running_instance(paths: &[PathBuf]) -> bool {
    try_forward_to_unix_socket(&default_ipc_endpoint(), paths)
}

#[cfg(unix)]
pub(crate) fn try_forward_to_unix_socket(socket_path: &Path, paths: &[PathBuf]) -> bool {
    use std::os::unix::net::UnixStream;

    if let Some(parent) = socket_path.parent()
        && verify_ipc_dir_owner(parent).is_err()
    {
        return false;
    }

    let Ok(mut stream) = UnixStream::connect(socket_path) else {
        return false;
    };
    let timeout = Some(Duration::from_millis(1500));
    let _ = stream.set_read_timeout(timeout);
    let _ = stream.set_write_timeout(timeout);

    let request = IpcRequest {
        token: String::new(),
        paths: paths.to_vec(),
        activate: true,
    };
    send_ipc_request_on(&mut stream, &request)
}

#[cfg(unix)]
pub(crate) fn start_ipc_server(
    on_request: impl Fn(IpcRequest) + Send + 'static,
) -> Option<IpcServerGuard> {
    start_unix_ipc_server(default_ipc_endpoint(), on_request)
}

#[cfg(unix)]
pub(crate) fn start_unix_ipc_server(
    socket_path: PathBuf,
    on_request: impl Fn(IpcRequest) + Send + 'static,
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
    let _ = std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o600));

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
struct WindowsIpcEndpoint {
    port: u16,
    token: String,
}

#[cfg(windows)]
fn generate_ipc_token() -> Option<String> {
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
pub(crate) fn try_forward_to_running_instance(paths: &[PathBuf]) -> bool {
    use std::net::{SocketAddr, TcpStream};

    let Some(endpoint_path) = default_ipc_endpoint() else {
        return false;
    };
    let Ok(contents) = std::fs::read_to_string(&endpoint_path) else {
        return false;
    };
    let Ok(endpoint) = serde_json::from_str::<WindowsIpcEndpoint>(&contents) else {
        return false;
    };
    let addr = SocketAddr::from(([127, 0, 0, 1], endpoint.port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(800)) else {
        return false;
    };
    let timeout = Some(Duration::from_millis(1500));
    let _ = stream.set_read_timeout(timeout);
    let _ = stream.set_write_timeout(timeout);

    let request = IpcRequest {
        token: endpoint.token,
        paths: paths.to_vec(),
        activate: true,
    };
    send_ipc_request_on(&mut stream, &request)
}

#[cfg(windows)]
pub(crate) fn start_ipc_server(
    on_request: impl Fn(IpcRequest) + Send + 'static,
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
    std::fs::write(&endpoint_path, payload).ok()?;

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

#[cfg(unix)]
pub(crate) fn build_unix_wrapper_script(exe_path: &Path) -> String {
    let quoted = shell_single_quote(&exe_path.to_string_lossy());
    format!(
        "#!/bin/sh\n\
         # GitHunk CLI launcher\n\
         export {CLI_ENV_FLAG}=1\n\
         exec {quoted} \"$@\"\n"
    )
}

#[cfg(unix)]
fn shell_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

#[cfg(target_os = "macos")]
fn app_bundle_cli_wrapper_path(exe_path: &Path) -> Option<PathBuf> {
    let app_dir = exe_path.ancestors().find(|ancestor| {
        ancestor
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
    })?;
    Some(app_dir.join("Contents/Resources/bin/githunk"))
}

#[cfg(unix)]
fn fallback_cli_wrapper_path() -> PathBuf {
    settings::default_path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(std::env::temp_dir)
        .join("bin/githunk")
}

#[cfg(unix)]
fn ensure_unix_wrapper_script_with_fallback(
    exe_path: &Path,
    fallback_path: &Path,
) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;

    #[cfg(target_os = "macos")]
    if let Some(bundle_script) = app_bundle_cli_wrapper_path(exe_path)
        && bundle_script.is_file()
    {
        return Ok(bundle_script);
    }

    let script = build_unix_wrapper_script(exe_path);
    if let Some(parent) = fallback_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(fallback_path, script)?;
    std::fs::set_permissions(fallback_path, std::fs::Permissions::from_mode(0o755))?;
    Ok(fallback_path.to_path_buf())
}

#[cfg(unix)]
fn is_githunk_cli_target(link_target: &Path) -> bool {
    let text = link_target.to_string_lossy().to_ascii_lowercase();
    text.contains("githunk")
}

#[cfg(unix)]
pub(crate) fn cli_install_status_at(target: &Path) -> CliInstallStatus {
    match std::fs::symlink_metadata(target) {
        Ok(meta) => {
            if meta.file_type().is_symlink()
                && let Ok(dest) = std::fs::read_link(target)
            {
                if is_githunk_cli_target(&dest) && target.exists() {
                    return CliInstallStatus::Installed {
                        target: target.to_path_buf(),
                    };
                }
                return CliInstallStatus::Conflict {
                    target: target.to_path_buf(),
                    existing: dest,
                };
            }
            CliInstallStatus::Conflict {
                target: target.to_path_buf(),
                existing: target.to_path_buf(),
            }
        }
        Err(_) => CliInstallStatus::NotInstalled {
            target: target.to_path_buf(),
        },
    }
}

#[cfg(unix)]
pub(crate) fn cli_install_status() -> CliInstallStatus {
    cli_install_status_at(Path::new(DEFAULT_UNIX_CLI_TARGET))
}

#[cfg(target_os = "macos")]
fn run_macos_admin_shell(shell_command: &str) -> Result<(), String> {
    let escaped = shell_command.replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!("do shell script \"{escaped}\" with administrator privileges");
    let output = Command::new("osascript")
        .arg("-e")
        .arg(script)
        .output()
        .map_err(|error| format!("failed to launch osascript: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        if stderr.is_empty() {
            Err("administrator authorization was cancelled or failed".to_owned())
        } else {
            Err(stderr)
        }
    }
}

#[cfg(unix)]
pub(crate) fn install_cli_at(exe_path: &Path, target: &Path) -> Result<PathBuf, String> {
    install_cli_at_with_fallback(exe_path, target, &fallback_cli_wrapper_path())
}

#[cfg(unix)]
fn install_cli_at_with_fallback(
    exe_path: &Path,
    target: &Path,
    fallback_path: &Path,
) -> Result<PathBuf, String> {
    let wrapper = ensure_unix_wrapper_script_with_fallback(exe_path, fallback_path)
        .map_err(|error| format!("failed to prepare githunk CLI wrapper: {error}"))?;

    if let CliInstallStatus::Conflict { existing, .. } = cli_install_status_at(target) {
        return Err(format!(
            "{} already exists and points to {}",
            target.display(),
            existing.display()
        ));
    }

    let direct_result = (|| -> std::io::Result<()> {
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if std::fs::symlink_metadata(target).is_ok() {
            std::fs::remove_file(target)?;
        }
        std::os::unix::fs::symlink(&wrapper, target)
    })();

    match direct_result {
        Ok(()) => Ok(target.to_path_buf()),
        #[cfg(target_os = "macos")]
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            let parent = target
                .parent()
                .map(|p| shell_single_quote(&p.to_string_lossy()))
                .unwrap_or_else(|| "'/usr/local/bin'".to_owned());
            let src = shell_single_quote(&wrapper.to_string_lossy());
            let dst = shell_single_quote(&target.to_string_lossy());
            run_macos_admin_shell(&format!("mkdir -p {parent} && ln -sf {src} {dst}"))?;
            Ok(target.to_path_buf())
        }
        Err(error) => Err(format!(
            "failed to install symlink at {}: {error}",
            target.display()
        )),
    }
}

#[cfg(unix)]
pub(crate) fn uninstall_cli_at(target: &Path) -> Result<PathBuf, String> {
    match cli_install_status_at(target) {
        CliInstallStatus::NotInstalled { .. } => Ok(target.to_path_buf()),
        CliInstallStatus::Conflict { existing, .. } => Err(format!(
            "refusing to remove {}: managed by {}",
            target.display(),
            existing.display()
        )),
        CliInstallStatus::Installed { .. } => match std::fs::remove_file(target) {
            Ok(()) => Ok(target.to_path_buf()),
            #[cfg(target_os = "macos")]
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                let dst = shell_single_quote(&target.to_string_lossy());
                run_macos_admin_shell(&format!("rm -f {dst}"))?;
                Ok(target.to_path_buf())
            }
            Err(error) => Err(format!("failed to remove {}: {error}", target.display())),
        },
    }
}

#[cfg(unix)]
pub(crate) fn install_cli() -> Result<PathBuf, String> {
    let exe = std::env::current_exe()
        .map_err(|error| format!("failed to locate GitHunk executable: {error}"))?;
    install_cli_at(&exe, Path::new(DEFAULT_UNIX_CLI_TARGET))
}

#[cfg(unix)]
pub(crate) fn uninstall_cli() -> Result<PathBuf, String> {
    uninstall_cli_at(Path::new(DEFAULT_UNIX_CLI_TARGET))
}

#[cfg(windows)]
fn windows_exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
}

#[cfg(windows)]
fn windows_powershell_exe() -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .unwrap_or_else(|| std::ffi::OsString::from(r"C:\Windows"));
    PathBuf::from(root)
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe")
}

#[cfg(windows)]
fn read_windows_user_path() -> Result<String, String> {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let output = Command::new(windows_powershell_exe())
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "[Environment]::GetEnvironmentVariable('Path', 'User')",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("failed to query user PATH: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[cfg(windows)]
fn write_windows_user_path(new_path: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let output = Command::new(windows_powershell_exe())
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "[Environment]::SetEnvironmentVariable('Path', $env:GITHUNK_NEW_USER_PATH, 'User')",
        ])
        .env("GITHUNK_NEW_USER_PATH", new_path)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("failed to update user PATH: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

#[cfg(windows)]
fn normalize_windows_path_entry(entry: &str) -> String {
    entry.trim().trim_end_matches('\\').to_ascii_lowercase()
}

#[cfg(windows)]
pub(crate) fn cli_install_status() -> CliInstallStatus {
    let Some(dir) = windows_exe_dir() else {
        return CliInstallStatus::NotInstalled {
            target: PathBuf::from("HKCU\\Environment\\Path"),
        };
    };
    let needle = normalize_windows_path_entry(&dir.to_string_lossy());
    let installed = read_windows_user_path().is_ok_and(|path_var| {
        path_var
            .split(';')
            .any(|entry| normalize_windows_path_entry(entry) == needle)
    });
    if installed {
        CliInstallStatus::Installed { target: dir }
    } else {
        CliInstallStatus::NotInstalled { target: dir }
    }
}

#[cfg(windows)]
pub(crate) fn install_cli() -> Result<PathBuf, String> {
    let dir = windows_exe_dir()
        .ok_or_else(|| "failed to locate GitHunk executable directory".to_owned())?;
    let dir_str = dir.to_string_lossy().to_string();
    let needle = normalize_windows_path_entry(&dir_str);
    let current = read_windows_user_path()?;
    let mut entries: Vec<&str> = current
        .split(';')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .collect();
    if !entries
        .iter()
        .any(|entry| normalize_windows_path_entry(entry) == needle)
    {
        entries.push(&dir_str);
        write_windows_user_path(&entries.join(";"))?;
    }
    Ok(dir)
}

#[cfg(windows)]
pub(crate) fn uninstall_cli() -> Result<PathBuf, String> {
    let dir = windows_exe_dir()
        .ok_or_else(|| "failed to locate GitHunk executable directory".to_owned())?;
    let needle = normalize_windows_path_entry(&dir.to_string_lossy());
    let current = read_windows_user_path()?;
    let filtered: Vec<&str> = current
        .split(';')
        .map(str::trim)
        .filter(|entry| !entry.is_empty() && normalize_windows_path_entry(entry) != needle)
        .collect();
    write_windows_user_path(&filtered.join(";"))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_cli_args_handles_version_help_flags_and_relative_paths() {
        let cwd = std::env::temp_dir();
        assert_eq!(
            parse_cli_args(["--version"], &cwd, true),
            CliAction::PrintVersion
        );
        assert_eq!(parse_cli_args(["-V"], &cwd, false), CliAction::PrintVersion);
        assert_eq!(parse_cli_args(["--help"], &cwd, true), CliAction::PrintHelp);
        assert_eq!(parse_cli_args(["-h"], &cwd, false), CliAction::PrintHelp);

        assert_eq!(
            parse_cli_args(["-psn_0_12345", "."], &cwd, true),
            CliAction::Launch {
                paths: vec![std::fs::canonicalize(&cwd).unwrap_or_else(|_| cwd.clone())],
                detach: true,
                foreground: false,
                silent: false,
            }
        );

        assert_eq!(
            parse_cli_args(["--wait", "."], &cwd, true),
            CliAction::Launch {
                paths: vec![std::fs::canonicalize(&cwd).unwrap_or_else(|_| cwd.clone())],
                detach: false,
                foreground: true,
                silent: false,
            }
        );

        assert_eq!(
            parse_cli_args(["--detach", "--", "-weird-repo"], &cwd, false),
            CliAction::Launch {
                paths: vec![cwd.join("-weird-repo")],
                detach: true,
                foreground: false,
                silent: false,
            }
        );
    }

    #[cfg(unix)]
    #[test]
    fn unix_ipc_server_receives_forwarded_paths_and_cleans_up_socket() {
        use std::os::unix::net::UnixStream;
        use std::sync::mpsc;

        // Always verify request/response framing and token checks over a socketpair
        // (works even inside restricted macOS sandboxes that disallow AF_UNIX bind).
        let (mut client, mut server) = UnixStream::pair().expect("create unix socketpair");
        let (tx, rx) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            handle_ipc_connection(&mut server, Some("secret"), &|req| {
                let _ = tx.send(req);
            });
        });
        let request = IpcRequest {
            token: "secret".to_owned(),
            paths: vec![PathBuf::from("/tmp/example-repo")],
            activate: true,
        };
        assert!(send_ipc_request_on(&mut client, &request));
        handle.join().expect("join ipc server thread");
        let received = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("receive IPC request");
        assert_eq!(received, request);

        // When the host environment permits AF_UNIX bind, also exercise the full
        // UnixListener + connect + guard cleanup lifecycle inside a per-test dir.
        let socket_dir = PathBuf::from(format!(
            "/tmp/gh-ipc-t-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        let socket_path = socket_dir.join("ipc.sock");
        let (tx2, rx2) = mpsc::channel();
        if let Some(guard) = start_unix_ipc_server(socket_path.clone(), move |req| {
            let _ = tx2.send(req);
        }) {
            let can_connect = match UnixStream::connect(&socket_path) {
                Ok(_) => true,
                Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => false,
                Err(_) => true,
            };
            if can_connect {
                assert!(try_forward_to_unix_socket(
                    &socket_path,
                    &[PathBuf::from("/tmp/example-repo")]
                ));
                let received = rx2
                    .recv_timeout(Duration::from_secs(2))
                    .expect("receive IPC request from unix socket");
                assert!(received.activate);
                assert_eq!(received.paths, vec![PathBuf::from("/tmp/example-repo")]);
            }
            drop(guard);
            assert!(!socket_path.exists());
        }
        let _ = std::fs::remove_dir_all(&socket_dir);

        // Oversized IPC frames exceeding MAX_IPC_MESSAGE_BYTES must be rejected.
        let (mut big_client, mut big_server) = UnixStream::pair().expect("create unix socketpair");
        let (tx3, rx3) = mpsc::channel();
        let big_handle = std::thread::spawn(move || {
            handle_ipc_connection(&mut big_server, None, &|req| {
                let _ = tx3.send(req);
            });
        });
        let huge = format!("{}\n", "a".repeat((MAX_IPC_MESSAGE_BYTES as usize) + 64));
        let _ = big_client.write_all(huge.as_bytes());
        let _ = big_client.flush();
        drop(big_client);
        big_handle.join().expect("join oversized ipc thread");
        assert!(rx3.try_recv().is_err());
    }

    #[cfg(unix)]
    #[test]
    fn unix_cli_install_and_uninstall_round_trip() {
        let base =
            std::env::temp_dir().join(format!("githunk-cli-install-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let target = base.join("githunk");
        let fallback = base.join("fallback-bin/githunk");
        let fake_exe = base.join("GitHunk.app/Contents/MacOS/githunk");
        std::fs::create_dir_all(fake_exe.parent().unwrap()).unwrap();
        std::fs::write(&fake_exe, b"").unwrap();

        assert_eq!(
            cli_install_status_at(&target),
            CliInstallStatus::NotInstalled {
                target: target.clone()
            }
        );

        let installed =
            install_cli_at_with_fallback(&fake_exe, &target, &fallback).expect("install symlink");
        assert_eq!(installed, target);
        assert!(fallback.is_file());
        assert!(
            !base
                .join("GitHunk.app/Contents/Resources/bin/githunk")
                .exists()
        );
        assert_eq!(
            cli_install_status_at(&target),
            CliInstallStatus::Installed {
                target: target.clone()
            }
        );

        let script = build_unix_wrapper_script(&fake_exe);
        assert!(script.contains("export GITHUNK_CLI=1"));
        assert!(script.contains("exec '"));

        uninstall_cli_at(&target).expect("uninstall symlink");
        assert_eq!(
            cli_install_status_at(&target),
            CliInstallStatus::NotInstalled {
                target: target.clone()
            }
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn parse_silent_flag() {
        let cwd = Path::new("/tmp");
        assert_eq!(
            parse_cli_args(["--silent"], cwd, false),
            CliAction::Launch {
                paths: Vec::new(),
                detach: false,
                foreground: false,
                silent: true,
            }
        );
        assert_eq!(
            parse_cli_args(["--minimized"], cwd, false),
            CliAction::Launch {
                paths: Vec::new(),
                detach: false,
                foreground: false,
                silent: true,
            }
        );
    }
}

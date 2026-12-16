use std::path::PathBuf;
use std::sync::Mutex;

use githunk_backend::BackendError;
use githunk_remote_proto::{RequestEnvelope, ResponseEnvelope, read_frame_from, write_frame_to};

use crate::client::RpcTransport;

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

    pub fn ssh_args(&self) -> Vec<String> {
        let mut args = vec![
            "-T".to_owned(),
            "-o".to_owned(),
            "BatchMode=yes".to_owned(),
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
        args.push(self.destination.clone());
        args.push(self.remote_binary.clone());
        args.push("proxy".to_owned());
        args.push("--socket".to_owned());
        args.push(self.remote_socket.clone());
        args
    }
}

/// Native Unix domain socket transport connecting directly to a local `githunk-server daemon`.
#[cfg(unix)]
pub struct UnixSocketTransport {
    stream: Mutex<std::os::unix::net::UnixStream>,
    compress: bool,
}

#[cfg(unix)]
impl UnixSocketTransport {
    pub fn connect(
        socket_path: impl AsRef<std::path::Path>,
        compress: bool,
    ) -> Result<Self, BackendError> {
        let stream = std::os::unix::net::UnixStream::connect(socket_path.as_ref())
            .map_err(|e| BackendError::Transport(format!("UDS connect failed: {e}")))?;
        Ok(Self {
            stream: Mutex::new(stream),
            compress,
        })
    }
}

#[cfg(unix)]
impl RpcTransport for UnixSocketTransport {
    fn call(&self, request: RequestEnvelope) -> Result<ResponseEnvelope, BackendError> {
        let mut stream = self
            .stream
            .lock()
            .map_err(|_| BackendError::Transport("UDS transport mutex poisoned".to_owned()))?;
        write_frame_to(&mut *stream, &request, self.compress)
            .map_err(|e| BackendError::Transport(format!("UDS write frame failed: {e}")))?;
        read_frame_from(&mut *stream)
            .map_err(|e| BackendError::Transport(format!("UDS read frame failed: {e}")))?
            .ok_or_else(|| BackendError::Transport("UDS daemon closed connection".to_owned()))
    }
}

/// Native SSH stdio transport spawning `ssh ... githunk-server proxy --socket ...`.
pub struct SshProxyTransport {
    child_io: Mutex<(std::process::ChildStdin, std::process::ChildStdout)>,
    compress: bool,
}

impl SshProxyTransport {
    pub fn spawn(config: &SshProxyConfig, compress: bool) -> Result<Self, BackendError> {
        let mut child = std::process::Command::new("ssh")
            .args(config.ssh_args())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::inherit())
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
        Ok(Self {
            child_io: Mutex::new((stdin, stdout)),
            compress,
        })
    }
}

impl RpcTransport for SshProxyTransport {
    fn call(&self, request: RequestEnvelope) -> Result<ResponseEnvelope, BackendError> {
        let mut guard = self
            .child_io
            .lock()
            .map_err(|_| BackendError::Transport("SSH transport mutex poisoned".to_owned()))?;
        let (stdin, stdout) = &mut *guard;
        write_frame_to(stdin, &request, self.compress)
            .map_err(|e| BackendError::Transport(format!("SSH write frame failed: {e}")))?;
        read_frame_from(stdout)
            .map_err(|e| BackendError::Transport(format!("SSH read frame failed: {e}")))?
            .ok_or_else(|| BackendError::Transport("SSH proxy closed stdout".to_owned()))
    }
}

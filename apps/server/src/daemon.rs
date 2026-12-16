use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use githunk_remote_proto::{
    DEFAULT_COMPRESS_THRESHOLD, FLAG_ZSTD, FRAME_HEADER_LEN, MAX_FRAME_SIZE, MAX_IN_FLIGHT,
    RequestEnvelope, ResponseEnvelope, decode_frame, encode_frame,
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Mutex, Semaphore};

use crate::dispatch::ServerState;

pub async fn read_frame_async<R: AsyncRead + Unpin, T: serde::de::DeserializeOwned>(
    reader: &mut R,
) -> Result<Option<T>> {
    let mut header = [0u8; FRAME_HEADER_LEN];
    let mut read = 0;
    while read < FRAME_HEADER_LEN {
        let n = reader.read(&mut header[read..]).await?;
        if n == 0 {
            if read == 0 {
                return Ok(None);
            }
            anyhow::bail!("truncated frame header ({read}/{FRAME_HEADER_LEN} bytes)");
        }
        read += n;
    }

    let len = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
    if len > MAX_FRAME_SIZE {
        anyhow::bail!("frame payload {len} exceeds MAX_FRAME_SIZE ({MAX_FRAME_SIZE})");
    }
    let _flags = header[4];
    let mut full = Vec::with_capacity(FRAME_HEADER_LEN + len);
    full.extend_from_slice(&header);
    full.resize(FRAME_HEADER_LEN + len, 0);
    reader.read_exact(&mut full[FRAME_HEADER_LEN..]).await?;

    let value = decode_frame(&full).context("failed to decode RPC frame")?;
    Ok(Some(value))
}

pub async fn write_frame_async<W: AsyncWrite + Unpin, T: serde::Serialize>(
    writer: &mut W,
    value: &T,
    compress: bool,
) -> Result<()> {
    let bytes = encode_frame(value, compress).context("failed to encode RPC frame")?;
    writer.write_all(&bytes).await?;
    writer.flush().await?;
    Ok(())
}

#[allow(dead_code)]
pub fn should_compress(raw_len: usize) -> bool {
    raw_len >= DEFAULT_COMPRESS_THRESHOLD && FLAG_ZSTD != 0
}

#[cfg(unix)]
pub async fn run_daemon(socket_path: &Path, state: ServerState) -> Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use tokio::net::UnixListener;

    if let Some(parent) = socket_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create socket parent dir {}", parent.display()))?;
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))
            .with_context(|| format!("failed to chmod 0700 {}", parent.display()))?;
    }

    if socket_path.exists() {
        let _ = std::fs::remove_file(socket_path);
    }

    let listener = UnixListener::bind(socket_path)
        .with_context(|| format!("failed to bind UDS {}", socket_path.display()))?;
    std::fs::set_permissions(socket_path, std::fs::Permissions::from_mode(0o600))
        .with_context(|| format!("failed to chmod 0600 {}", socket_path.display()))?;
    let expected_uid = std::fs::metadata(socket_path)?.uid();

    log::info!(
        "githunk-server daemon listening on {} (uid={expected_uid})",
        socket_path.display()
    );

    let in_flight = Arc::new(Semaphore::new(MAX_IN_FLIGHT));

    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (stream, _addr) = accepted.context("accept failed")?;
                match stream.peer_cred() {
                    Ok(cred) => {
                        if cred.uid() != expected_uid {
                            log::warn!(
                                "rejecting UDS peer with uid {} (expected {expected_uid})",
                                cred.uid()
                            );
                            continue;
                        }
                    }
                    Err(err) => {
                        log::warn!("rejecting UDS peer without credentials: {err}");
                        continue;
                    }
                }
                let state = state.clone();
                let sem = in_flight.clone();
                tokio::spawn(async move {
                    if let Err(err) = handle_connection(stream, state, sem).await {
                        log::warn!("UDS client session ended with error: {err}");
                    }
                });
            }
            _ = tokio::signal::ctrl_c() => {
                log::info!("githunk-server daemon shutting down");
                break;
            }
        }
    }

    let _ = std::fs::remove_file(socket_path);
    Ok(())
}

#[cfg(unix)]
async fn handle_connection(
    stream: tokio::net::UnixStream,
    state: ServerState,
    in_flight: Arc<Semaphore>,
) -> Result<()> {
    let (mut reader, writer) = stream.into_split();
    let writer = Arc::new(Mutex::new(writer));

    while let Some(request) = read_frame_async::<_, RequestEnvelope>(&mut reader).await? {
        let permit = in_flight
            .clone()
            .acquire_owned()
            .await
            .context("in-flight semaphore closed")?;
        let state = state.clone();
        let writer = writer.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let response: ResponseEnvelope =
                tokio::task::spawn_blocking(move || state.handle_request(request))
                    .await
                    .unwrap_or_else(|e| ResponseEnvelope {
                        id: 0,
                        result: Err(githunk_remote_proto::RpcError::new(
                            githunk_remote_proto::RpcErrorCode::Internal,
                            format!("worker join error: {e}"),
                        )),
                    });
            let mut guard = writer.lock().await;
            if let Err(err) = write_frame_async(&mut *guard, &response, true).await {
                log::warn!("failed writing UDS response frame: {err}");
            }
        });
    }

    Ok(())
}

#[cfg(not(unix))]
pub async fn run_daemon(_socket_path: &Path, _state: ServerState) -> Result<()> {
    anyhow::bail!("UDS daemon mode is only supported on Unix platforms");
}

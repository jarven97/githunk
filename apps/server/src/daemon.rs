use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use githunk_remote_proto::{
    FRAME_HEADER_LEN, MAX_FRAME_SIZE, MAX_IN_FLIGHT, RequestEnvelope, ResponseEnvelope,
    decode_frame, encode_frame,
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Semaphore, mpsc};

use crate::dispatch::{MAX_UNAUTH_FRAME_SIZE, ServerState, SessionAuth};

pub async fn read_frame_async<R: AsyncRead + Unpin, T: serde::de::DeserializeOwned>(
    reader: &mut R,
    max_frame_size: usize,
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
    let effective_limit = max_frame_size.min(MAX_FRAME_SIZE);
    if len > effective_limit {
        anyhow::bail!("frame payload {len} exceeds limit ({effective_limit})");
    }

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
    Ok(())
}

/// Shared helper executing a single RPC request on Tokio's blocking pool under
/// the connection's `SessionAuth`.
pub async fn dispatch_blocking(
    state: ServerState,
    session: SessionAuth,
    request: RequestEnvelope,
) -> ResponseEnvelope {
    let req_id = request.id;
    tokio::task::spawn_blocking(move || state.handle_request(&session, request))
        .await
        .unwrap_or_else(|e| ResponseEnvelope {
            id: req_id,
            result: Err(githunk_remote_proto::RpcError::new(
                githunk_remote_proto::RpcErrorCode::Internal,
                format!("worker join error: {e}"),
            )),
        })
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
    let (mut reader, mut writer) = stream.into_split();
    let session = state.new_session();
    let (tx, mut rx) = mpsc::channel::<ResponseEnvelope>(MAX_IN_FLIGHT);

    // Single writer task avoids mutex contention and batches flushes.
    let writer_task = tokio::spawn(async move {
        while let Some(first) = rx.recv().await {
            if let Err(err) = write_frame_async(&mut writer, &first, true).await {
                log::warn!("failed writing UDS response frame: {err}");
                break;
            }
            while let Ok(next) = rx.try_recv() {
                if let Err(err) = write_frame_async(&mut writer, &next, true).await {
                    log::warn!("failed writing batched UDS response frame: {err}");
                    return;
                }
            }
            if let Err(err) = writer.flush().await {
                log::warn!("failed flushing UDS writer: {err}");
                break;
            }
        }
    });

    loop {
        let max_len = if session.is_authenticated() {
            MAX_FRAME_SIZE
        } else {
            MAX_UNAUTH_FRAME_SIZE
        };
        let Some(request) = read_frame_async::<_, RequestEnvelope>(&mut reader, max_len).await?
        else {
            break;
        };
        let permit = in_flight
            .clone()
            .acquire_owned()
            .await
            .context("in-flight semaphore closed")?;
        let state = state.clone();
        let session = session.clone();
        let tx = tx.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let response = dispatch_blocking(state, session, request).await;
            let _ = tx.send(response).await;
        });
    }

    drop(tx);
    let _ = writer_task.await;
    Ok(())
}

#[cfg(not(unix))]
pub async fn run_daemon(_socket_path: &Path, _state: ServerState) -> Result<()> {
    anyhow::bail!("UDS daemon mode is only supported on Unix platforms");
}

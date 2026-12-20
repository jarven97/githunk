use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use githunk_plugin_remote_proto::{
    FrameDecoder, MAX_FRAME_SIZE, MAX_IN_FLIGHT, RequestEnvelope, ResponseEnvelope, encode_frame,
};
use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Semaphore, mpsc};

use crate::dispatch::{MAX_UNAUTH_FRAME_SIZE, ServerState, SessionAuth};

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
            result: Err(githunk_plugin_remote_proto::RpcError::new(
                githunk_plugin_remote_proto::RpcErrorCode::Internal,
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
        let created = !parent.exists();
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create socket parent dir {}", parent.display()))?;
        if created {
            std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))
                .with_context(|| format!("failed to chmod 0700 {}", parent.display()))?;
        } else if let Ok(meta) = std::fs::metadata(parent)
            && meta.permissions().mode() & 0o022 != 0
        {
            log::warn!(
                "UDS parent directory {} is group/world writable ({:04o}); prefer a 0700 directory",
                parent.display(),
                meta.permissions().mode() & 0o777
            );
        }
    }

    if std::fs::symlink_metadata(socket_path).is_ok() {
        if std::os::unix::net::UnixStream::connect(socket_path).is_ok() {
            log::info!(
                "githunk-server daemon is already listening on {}; exiting duplicate startup",
                socket_path.display()
            );
            return Ok(());
        }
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

    let conn_in_flight = Arc::new(Semaphore::new(MAX_IN_FLIGHT));
    let mut decoder = FrameDecoder::with_capacity(8192);
    let mut read_buf = [0u8; 8192];

    'read: loop {
        let n = reader.read(&mut read_buf).await?;
        if n == 0 {
            if decoder.has_pending_bytes() {
                anyhow::bail!(
                    "connection closed with {} trailing undecoded bytes",
                    decoder.buffered_len()
                );
            }
            break;
        }
        decoder.push(&read_buf[..n]);

        loop {
            let max_len = if session.is_authenticated() {
                MAX_FRAME_SIZE
            } else {
                MAX_UNAUTH_FRAME_SIZE
            };
            let Some(request) = decoder
                .try_decode_next::<RequestEnvelope>(max_len)
                .context("failed to decode RPC frame")?
            else {
                break;
            };
            let Ok(conn_permit) = conn_in_flight.clone().acquire_owned().await else {
                break 'read;
            };
            let Ok(global_permit) = in_flight.clone().acquire_owned().await else {
                break 'read;
            };
            let state = state.clone();
            let session = session.clone();
            let tx = tx.clone();
            tokio::spawn(async move {
                let _conn_permit = conn_permit;
                let response = dispatch_blocking(state, session, request).await;
                drop(global_permit);
                let _ = tx.send(response).await;
            });
        }
    }

    drop(tx);
    let _ = writer_task.await;
    Ok(())
}

#[cfg(not(unix))]
pub async fn run_daemon(_socket_path: &Path, _state: ServerState) -> Result<()> {
    anyhow::bail!("UDS daemon mode is only supported on Unix platforms");
}

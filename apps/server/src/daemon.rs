use std::path::Path;
#[cfg(unix)]
use std::sync::Arc;

#[cfg(unix)]
use anyhow::Context;
use anyhow::Result;
#[cfg(unix)]
use githunk_remote_proto::{FrameDecoder, MAX_FRAME_SIZE, MAX_IN_FLIGHT, encode_frame};
use githunk_remote_proto::{RequestEnvelope, ResponseEnvelope};
#[cfg(unix)]
use tokio::io::{AsyncReadExt, AsyncWriteExt};
#[cfg(unix)]
use tokio::sync::{Semaphore, mpsc};

#[cfg(unix)]
use crate::auth::AuthRateLimiter;
#[cfg(unix)]
use crate::dispatch::MAX_UNAUTH_FRAME_SIZE;
use crate::dispatch::{ServerState, SessionAuth};

#[cfg(unix)]
const UNAUTH_HANDSHAKE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Shared helper executing a single RPC request and encoding its response frame
/// on Tokio's blocking pool so Zstd compression never stalls async workers.
#[cfg(unix)]
pub async fn dispatch_blocking_encoded(
    state: ServerState,
    session: SessionAuth,
    request: RequestEnvelope,
    compress: bool,
) -> Result<Vec<u8>> {
    let req_id = request.id;
    tokio::task::spawn_blocking(move || {
        let response = state.handle_request(&session, request);
        encode_frame(&response, compress).context("failed to encode RPC frame")
    })
    .await
    .unwrap_or_else(|e| {
        let response = ResponseEnvelope {
            id: req_id,
            result: Err(githunk_remote_proto::RpcError::new(
                githunk_remote_proto::RpcErrorCode::Internal,
                format!("worker join error: {e}"),
            )),
        };
        encode_frame(&response, compress).context("failed to encode error RPC frame")
    })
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
    use std::os::unix::fs::PermissionsExt;
    use tokio::net::UnixListener;

    if let Some(parent) = socket_path.parent()
        && !parent.as_os_str().is_empty()
    {
        match std::fs::symlink_metadata(parent) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                    anyhow::bail!(
                        "UDS parent path {} must be a real directory (not a symlink)",
                        parent.display()
                    );
                }
                let mode = meta.permissions().mode() & 0o777;
                if mode & 0o077 != 0 {
                    anyhow::bail!(
                        "UDS parent directory {} must not be accessible by group/others ({mode:04o}); chmod 0700 required",
                        parent.display()
                    );
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir_all(parent).with_context(|| {
                    format!("failed to create socket parent dir {}", parent.display())
                })?;
                std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))
                    .with_context(|| format!("failed to chmod 0700 {}", parent.display()))?;
            }
            Err(err) => {
                return Err(err).with_context(|| {
                    format!("failed to inspect socket parent dir {}", parent.display())
                });
            }
        }
    }

    let lock_path = {
        let mut os = socket_path.as_os_str().to_os_string();
        os.push(".lock");
        std::path::PathBuf::from(os)
    };
    let lock_file = {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .mode(0o600)
            .open(&lock_path)
            .with_context(|| format!("failed to open daemon lock {}", lock_path.display()))?
    };
    std::fs::set_permissions(&lock_path, std::fs::Permissions::from_mode(0o600))
        .with_context(|| format!("failed to chmod 0600 {}", lock_path.display()))?;
    lock_file
        .lock()
        .with_context(|| format!("failed to lock {}", lock_path.display()))?;

    let listener = {
        if let Ok(meta) = std::fs::symlink_metadata(socket_path) {
            if meta.file_type().is_symlink() {
                anyhow::bail!("refusing to replace symlink at {}", socket_path.display());
            }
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
        listener
    };
    drop(lock_file);
    let expected_uid = rustix_or_socket_uid(socket_path)?;

    log::info!(
        "githunk-server daemon listening on {} (uid={expected_uid})",
        socket_path.display()
    );

    let in_flight = Arc::new(Semaphore::new(MAX_IN_FLIGHT));
    let frame_mem_budget = Arc::new(Semaphore::new(crate::web::FRAME_MEM_BUDGET_UNITS));
    let rate_limiter = AuthRateLimiter::default();

    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (stream, _addr) = accepted.context("accept failed")?;
                let peer_uid = match stream.peer_cred() {
                    Ok(cred) => {
                        if cred.uid() != expected_uid {
                            log::warn!(
                                "rejecting UDS peer with uid {} (expected {expected_uid})",
                                cred.uid()
                            );
                            continue;
                        }
                        cred.uid()
                    }
                    Err(err) => {
                        log::warn!("rejecting UDS peer without credentials: {err}");
                        continue;
                    }
                };
                let state = state.clone();
                let sem = in_flight.clone();
                let mem_budget = frame_mem_budget.clone();
                let limiter = rate_limiter.clone();
                tokio::spawn(async move {
                    if let Err(err) =
                        handle_connection(stream, state, sem, mem_budget, limiter, peer_uid).await
                    {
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
fn rustix_or_socket_uid(socket_path: &Path) -> Result<u32> {
    use std::os::unix::fs::MetadataExt;
    Ok(std::fs::symlink_metadata(socket_path)?.uid())
}

#[cfg(unix)]
async fn handle_connection(
    stream: tokio::net::UnixStream,
    state: ServerState,
    in_flight: Arc<Semaphore>,
    frame_mem_budget: Arc<Semaphore>,
    rate_limiter: AuthRateLimiter,
    peer_uid: u32,
) -> Result<()> {
    let (mut reader, mut writer) = stream.into_split();
    let session = state.new_session();
    let peer_key = format!("uds:{peer_uid}");
    let (tx, mut rx) = mpsc::channel::<Vec<u8>>(MAX_IN_FLIGHT);

    // Single writer task avoids mutex contention and batches flushes of
    // pre-encoded response frames (compression already ran on blocking pool).
    let writer_task = tokio::spawn(async move {
        while let Some(first) = rx.recv().await {
            if let Err(err) = writer.write_all(&first).await {
                log::warn!("failed writing UDS response frame: {err}");
                break;
            }
            while let Ok(next) = rx.try_recv() {
                if let Err(err) = writer.write_all(&next).await {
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
    let auth_deadline = tokio::time::Instant::now() + UNAUTH_HANDSHAKE_TIMEOUT;

    'read: loop {
        let n = if session.is_authenticated() {
            reader.read(&mut read_buf).await?
        } else {
            match tokio::time::timeout_at(auth_deadline, reader.read(&mut read_buf)).await {
                Ok(res) => res?,
                Err(_) => {
                    log::warn!("closing unauthenticated UDS connection after handshake timeout");
                    break;
                }
            }
        };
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
            let Some((flags, payload)) = decoder
                .try_take_next_raw(max_len)
                .context("failed to read RPC frame")?
            else {
                break;
            };
            let Ok(conn_permit) = conn_in_flight.clone().acquire_owned().await else {
                break 'read;
            };
            let Ok(global_permit) = in_flight.clone().acquire_owned().await else {
                break 'read;
            };
            let is_compressed = (flags
                & (githunk_remote_proto::FLAG_ZSTD | githunk_remote_proto::FLAG_DEFLATE))
                != 0;
            let reserve_units = if is_compressed {
                max_len
            } else {
                payload.len()
            }
            .div_ceil(crate::web::FRAME_MEM_UNIT_BYTES)
            .clamp(1, crate::web::FRAME_MEM_BUDGET_UNITS) as u32;
            let Ok(mem_permit) = frame_mem_budget
                .clone()
                .acquire_many_owned(reserve_units)
                .await
            else {
                break 'read;
            };
            if !session.is_authenticated() {
                if !rate_limiter.check_allowed(&peer_key) {
                    log::warn!("closing UDS connection: peer rate-limited during auth");
                    break 'read;
                }
                let request: RequestEnvelope = match tokio::task::spawn_blocking(move || {
                    githunk_remote_proto::decode_payload_with_limit(flags, &payload, max_len)
                })
                .await
                {
                    Ok(Ok(req)) => req,
                    Ok(Err(err)) => {
                        return Err(anyhow::anyhow!("failed to decode RPC frame: {err}"));
                    }
                    Err(err) => {
                        return Err(anyhow::anyhow!("frame decode worker error: {err}"));
                    }
                };
                let encoded =
                    dispatch_blocking_encoded(state.clone(), session.clone(), request, true).await;
                drop(mem_permit);
                drop(global_permit);
                drop(conn_permit);
                if let Ok(bytes) = encoded {
                    let _ = tx.send(bytes).await;
                }
                if session.is_authenticated() {
                    rate_limiter.clear(&peer_key);
                } else {
                    rate_limiter.record_failure(&peer_key);
                }
                continue;
            }
            let state = state.clone();
            let session = session.clone();
            let tx = tx.clone();
            tokio::spawn(async move {
                let _conn_permit = conn_permit;
                let _mem_permit = mem_permit;
                let encoded = tokio::task::spawn_blocking(move || {
                    let request: RequestEnvelope =
                        githunk_remote_proto::decode_payload_with_limit(flags, &payload, max_len)
                            .map_err(|e| anyhow::anyhow!("failed to decode RPC frame: {e}"))?;
                    let response = state.handle_request(&session, request);
                    encode_frame(&response, true).context("failed to encode RPC frame")
                })
                .await;
                drop(global_permit);
                match encoded {
                    Ok(Ok(bytes)) => {
                        let _ = tx.send(bytes).await;
                    }
                    Ok(Err(err)) => {
                        log::warn!("UDS frame decode/encode error: {err}");
                    }
                    Err(err) => {
                        log::warn!("UDS worker join error: {err}");
                    }
                }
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

use super::*;

#[test]
fn disable_terminal_overrides_loopback_and_allow_terminal() {
    let loopback: SocketAddr = "127.0.0.1:4173".parse().unwrap();
    let all_ifaces: SocketAddr = "0.0.0.0:4173".parse().unwrap();

    assert!(resolve_effective_allow_terminal(
        false,
        false,
        false,
        Some(loopback),
        false
    ));
    assert!(!resolve_effective_allow_terminal(
        false,
        false,
        false,
        Some(loopback),
        true
    ));
    assert!(resolve_effective_allow_terminal(
        false,
        true,
        false,
        Some(loopback),
        true
    ));
    assert!(!resolve_effective_allow_terminal(
        false,
        false,
        true,
        Some(loopback),
        false
    ));
    assert!(!resolve_effective_allow_terminal(
        false,
        true,
        true,
        Some(loopback),
        false
    ));
    assert!(!resolve_effective_allow_terminal(
        true,
        true,
        false,
        Some(loopback),
        false
    ));

    assert!(!resolve_effective_allow_terminal(
        false,
        false,
        false,
        Some(all_ifaces),
        false
    ));
    assert!(resolve_effective_allow_terminal(
        false,
        true,
        false,
        Some(all_ifaces),
        false
    ));
    assert!(!resolve_effective_allow_terminal(
        false,
        true,
        true,
        Some(all_ifaces),
        false
    ));

    assert!(!resolve_effective_allow_terminal(
        false, false, false, None, false
    ));
    assert!(resolve_effective_allow_terminal(
        false, true, false, None, false
    ));
    assert!(!resolve_effective_allow_terminal(
        false, true, true, None, false
    ));
}

#[cfg(unix)]
async fn wait_for_socket(sock_path: &std::path::Path, timeout: std::time::Duration) {
    let deadline = std::time::Instant::now() + timeout;
    while !sock_path.exists() && std::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    }
}

#[cfg(unix)]
async fn read_rpc_frame(
    stream: &mut tokio::net::UnixStream,
) -> githunk_remote_proto::ResponseEnvelope {
    use tokio::io::AsyncReadExt;
    let mut header = [0u8; githunk_remote_proto::FRAME_HEADER_LEN];
    stream.read_exact(&mut header).await.unwrap();
    let payload_len = u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
    let mut body = vec![0u8; payload_len];
    stream.read_exact(&mut body).await.unwrap();
    let mut full = Vec::with_capacity(header.len() + payload_len);
    full.extend_from_slice(&header);
    full.extend_from_slice(&body);
    githunk_remote_proto::decode_frame(&full).unwrap()
}

#[cfg(unix)]
#[tokio::test]
async fn daemon_enforces_socket_permissions_auth_and_chunked_rpc() {
    use std::os::unix::fs::PermissionsExt;
    use tokio::io::AsyncWriteExt;
    use tokio::net::UnixStream;

    let base = PathBuf::from(format!("/tmp/ghd-a-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let sock_dir = base.join("run");
    let sock_path = sock_dir.join("githunk.sock");

    let state = ServerState::new(ServerConfig {
        allowed_root: Some(base.clone()),
        read_only: true,
        auth_token: Some("daemon-secret".to_owned()),
        trust_repo_hooks: false,
        allow_terminal: false,
    });
    let daemon_sock = sock_path.clone();
    let handle = tokio::spawn(async move {
        let _ = crate::daemon::run_daemon(&daemon_sock, state).await;
    });

    wait_for_socket(&sock_path, std::time::Duration::from_secs(3)).await;
    assert!(sock_path.exists(), "daemon socket should exist");

    let dir_mode = std::fs::symlink_metadata(&sock_dir)
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    let sock_mode = std::fs::symlink_metadata(&sock_path)
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(dir_mode, 0o700);
    assert_eq!(sock_mode, 0o600);

    let mut stream = UnixStream::connect(&sock_path).await.unwrap();
    let hs = githunk_remote_proto::encode_frame(
        &RequestEnvelope {
            id: 1,
            request: RpcRequest::Handshake {
                protocol_version: PROTOCOL_VERSION,
                client_name: "test".to_owned(),
                auth_token: Some("daemon-secret".to_owned()),
            },
        },
        false,
    )
    .unwrap();
    // Send in tiny chunks to exercise incremental framing.
    for chunk in hs.chunks(3) {
        stream.write_all(chunk).await.unwrap();
    }
    let resp = read_rpc_frame(&mut stream).await;
    assert!(matches!(resp.result, Ok(RpcResponse::Handshake(_))));

    let ping = githunk_remote_proto::encode_frame(
        &RequestEnvelope {
            id: 2,
            request: RpcRequest::Ping,
        },
        false,
    )
    .unwrap();
    stream.write_all(&ping).await.unwrap();
    let pong = read_rpc_frame(&mut stream).await;
    assert!(matches!(pong.result, Ok(RpcResponse::Pong)));

    handle.abort();
    let _ = handle.await;
    let _ = std::fs::remove_dir_all(&base);
}

#[cfg(unix)]
#[tokio::test]
async fn daemon_rejects_world_writable_parent_dir_and_unauth_oversized_frame() {
    use std::os::unix::fs::PermissionsExt;
    use tokio::io::AsyncWriteExt;
    use tokio::net::UnixStream;

    let base = PathBuf::from(format!("/tmp/ghd-s-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let bad_dir = base.join("world");
    std::fs::create_dir_all(&bad_dir).unwrap();
    std::fs::set_permissions(&bad_dir, std::fs::Permissions::from_mode(0o777)).unwrap();
    let state = ServerState::new(ServerConfig {
        allowed_root: Some(base.clone()),
        read_only: true,
        auth_token: None,
        trust_repo_hooks: false,
        allow_terminal: false,
    });
    assert!(
        crate::daemon::run_daemon(&bad_dir.join("s.sock"), state.clone())
            .await
            .is_err()
    );
    let rx_dir = base.join("world_read");
    std::fs::create_dir_all(&rx_dir).unwrap();
    std::fs::set_permissions(&rx_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        crate::daemon::run_daemon(&rx_dir.join("s.sock"), state.clone())
            .await
            .is_err(),
        "daemon must reject 0o755 parent directories accessible by group/others"
    );

    let sock_dir = base.join("private");
    let sock_path = sock_dir.join("s.sock");
    let state_auth = ServerState::new(ServerConfig {
        allowed_root: Some(base.clone()),
        read_only: true,
        auth_token: Some("tok".to_owned()),
        trust_repo_hooks: false,
        allow_terminal: false,
    });
    let ds = sock_path.clone();
    let handle = tokio::spawn(async move {
        let _ = crate::daemon::run_daemon(&ds, state_auth).await;
    });
    wait_for_socket(&sock_path, std::time::Duration::from_secs(3)).await;
    let mut stream = UnixStream::connect(&sock_path).await.unwrap();
    let oversized_len = (crate::dispatch::MAX_UNAUTH_FRAME_SIZE + 1) as u32;
    let mut header = [0u8; githunk_remote_proto::FRAME_HEADER_LEN];
    header[..4].copy_from_slice(&oversized_len.to_le_bytes());
    let _ = stream.write_all(&header).await;
    let _ = stream.flush().await;
    let mut probe = [0u8; 16];
    let n = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        tokio::io::AsyncReadExt::read(&mut stream, &mut probe),
    )
    .await
    .unwrap()
    .unwrap_or(0);
    assert_eq!(
        n, 0,
        "daemon must close connection on oversized unauth frame"
    );

    handle.abort();
    let _ = handle.await;
    let _ = std::fs::remove_dir_all(&base);
}

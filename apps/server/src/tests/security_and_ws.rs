use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use futures_util::{SinkExt, StreamExt};
use githunk_plugin_remote_proto::{
    CompressionMode, RequestEnvelope, ResponseEnvelope, RpcErrorCode, RpcRequest, RpcResponse,
    decode_frame, encode_frame_with,
};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::Role;
use tower::ServiceExt;

use super::*;
use crate::auth::AuthRateLimiter;
use crate::dispatch::MAX_UNAUTH_FRAME_SIZE;

#[test]
fn clone_repository_rejects_custom_flags_on_server() {
    let root = temp_dir("githunk-srv-clone-flags");
    let state = ServerState::new(ServerConfig {
        allowed_root: Some(root.clone()),
        read_only: false,
        auth_token: None,
        trust_repo_hooks: false,
        allow_terminal: false,
    });
    let session = state.new_session();
    for bad_flag in [
        "--upload-pack=/bin/sh",
        "-c",
        "core.fsmonitor=/bin/sh",
        "--template=/tmp/evil",
    ] {
        let mut opts = githunk_core::CloneOptions::default();
        opts.custom_flags.push(bad_flag.to_owned());
        let resp = state.handle_request(
            &session,
            RequestEnvelope {
                id: 1,
                request: RpcRequest::CloneRepository {
                    url: "https://example.invalid/repo.git".to_owned(),
                    destination: root.join("dest").to_string_lossy().into_owned(),
                    branch: None,
                    recursive: false,
                    options: Some(opts),
                },
            },
        );
        match resp.result {
            Err(err) => assert_eq!(err.code, RpcErrorCode::InvalidRequest),
            Ok(other) => panic!("expected InvalidRequest for {bad_flag}, got {other:?}"),
        }
    }
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(unix)]
#[test]
fn load_merge_message_rejects_symlink_escape() {
    let root = temp_dir("githunk-srv-merge-msg");
    let outside = temp_dir("githunk-srv-merge-outside");
    let secret = outside.join("secret.txt");
    std::fs::write(&secret, "TOP SECRET").unwrap();
    let repo = root.join("repo");
    init_git_repo(&repo);
    std::os::unix::fs::symlink(&secret, repo.join(".git/MERGE_MSG")).unwrap();

    let state = ServerState::new(ServerConfig {
        allowed_root: Some(root.clone()),
        read_only: true,
        auth_token: None,
        trust_repo_hooks: false,
        allow_terminal: false,
    });
    let session = state.new_session();
    let resp = state.handle_request(
        &session,
        RequestEnvelope {
            id: 1,
            request: RpcRequest::LoadMergeMessage {
                context: githunk_plugin_remote_proto::WireRepoContext {
                    work_dir: repo.to_string_lossy().into_owned(),
                    git_dir: repo.join(".git").to_string_lossy().into_owned(),
                    common_dir: repo.join(".git").to_string_lossy().into_owned(),
                    parent_stack: Vec::new(),
                },
            },
        },
    );
    assert!(matches!(resp.result, Ok(RpcResponse::OptionalText(None))));
    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(outside);
}

#[tokio::test]
async fn ws_and_health_enforce_rate_limiter_and_logout_checks_origin() {
    let state = ServerState::new(ServerConfig {
        allowed_root: None,
        read_only: true,
        auth_token: Some("real-secret".to_owned()),
        trust_repo_hooks: false,
        allow_terminal: false,
    });
    let app = crate::web::build_router(state, false);

    // Cross-origin logout rejected.
    let cross_logout = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logout")
                .header(header::HOST, "localhost:4173")
                .header(header::ORIGIN, "https://evil.example")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cross_logout.status(), StatusCode::FORBIDDEN);

    // Same-origin logout clears session cookie.
    let ok_logout = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logout")
                .header(header::HOST, "localhost:4173")
                .header(header::ORIGIN, "http://localhost:4173")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_logout.status(), StatusCode::OK);
    let set_cookie = ok_logout
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(set_cookie.contains("Max-Age=0"));

    // 10 invalid bearer attempts on /ws trigger 429 Too Many Requests.
    for _ in 0..10 {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/ws")
                    .header(header::HOST, "localhost:4173")
                    .header(header::AUTHORIZATION, "Bearer wrong-guess")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }
    let locked = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/ws")
                .header(header::HOST, "localhost:4173")
                .header(header::AUTHORIZATION, "Bearer real-secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(locked.status(), StatusCode::TOO_MANY_REQUESTS);

    // /api/health also enforces lockout on the same client key.
    let health_locked = app
        .oneshot(
            Request::builder()
                .uri("/api/health")
                .header(header::HOST, "localhost:4173")
                .header(header::COOKIE, "githunk_session=wrong")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(health_locked.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[test]
fn client_rate_limit_key_ignores_spoofed_xff_when_untrusted() {
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(
        "x-forwarded-for",
        axum::http::HeaderValue::from_static("1.2.3.4"),
    );
    let peer: std::net::SocketAddr = "10.0.0.9:54321".parse().unwrap();
    assert_eq!(
        crate::web::client_rate_limit_key(&headers, Some(peer), false),
        "10.0.0.9"
    );
}

#[tokio::test]
async fn health_with_stale_cookie_does_not_trigger_rate_limit_lockout() {
    let state = ServerState::new(ServerConfig {
        allowed_root: None,
        read_only: true,
        auth_token: Some("real-secret".to_owned()),
        trust_repo_hooks: false,
        allow_terminal: false,
    });
    let app = crate::web::build_router(state, false);
    for _ in 0..15 {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/health")
                    .header(header::HOST, "localhost:4173")
                    .header(header::COOKIE, "githunk_session=expired-cookie")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), 4096).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["authenticated"], false);
    }
    let auth_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth")
                .header(header::HOST, "localhost:4173")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"token":"real-secret"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(auth_resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn live_ws_stream_enforces_preauth_limits_and_serves_authenticated_ping() {
    let state = ServerState::new(ServerConfig {
        allowed_root: None,
        read_only: true,
        auth_token: Some("tok-123".to_owned()),
        trust_repo_hooks: false,
        allow_terminal: false,
    });

    // 1. Oversized unauth frame (> 64 KiB) closes connection immediately.
    let (server_io, client_io) = tokio::io::duplex(256 * 1024);
    let server_ws = WebSocketStream::from_raw_socket(server_io, Role::Server, None).await;
    let mut client_ws = WebSocketStream::from_raw_socket(client_io, Role::Client, None).await;
    let srv_task = tokio::spawn(crate::web::serve_ws_stream(
        server_ws,
        state.clone(),
        std::sync::Arc::new(tokio::sync::Semaphore::new(8)),
        std::sync::Arc::new(tokio::sync::Semaphore::new(64)),
        AuthRateLimiter::default(),
        "test-client".to_owned(),
        false,
        None,
    ));
    client_ws
        .send(Message::Binary(vec![0u8; MAX_UNAUTH_FRAME_SIZE + 1].into()))
        .await
        .unwrap();
    let _ = srv_task.await;

    // 2. Authenticated handshake + Ping + WatchSubscribe limit enforcement.
    let (server_io, client_io) = tokio::io::duplex(256 * 1024);
    let server_ws = WebSocketStream::from_raw_socket(server_io, Role::Server, None).await;
    let mut client_ws = WebSocketStream::from_raw_socket(client_io, Role::Client, None).await;
    let srv_task = tokio::spawn(crate::web::serve_ws_stream(
        server_ws,
        state,
        std::sync::Arc::new(tokio::sync::Semaphore::new(8)),
        std::sync::Arc::new(tokio::sync::Semaphore::new(64)),
        AuthRateLimiter::default(),
        "test-client-ok".to_owned(),
        false,
        None,
    ));

    let hs = encode_frame_with(
        &RequestEnvelope {
            id: 1,
            request: RpcRequest::Handshake {
                protocol_version: PROTOCOL_VERSION,
                client_name: "test".to_owned(),
                auth_token: Some("tok-123".to_owned()),
            },
        },
        CompressionMode::Deflate,
    )
    .unwrap();
    client_ws.send(Message::Binary(hs.into())).await.unwrap();
    let Message::Binary(hs_reply) = client_ws.next().await.unwrap().unwrap() else {
        panic!("expected binary handshake response");
    };
    let hs_env: ResponseEnvelope = decode_frame(&hs_reply).unwrap();
    assert!(matches!(hs_env.result, Ok(RpcResponse::Handshake(_))));

    let ping = encode_frame_with(
        &RequestEnvelope {
            id: 2,
            request: RpcRequest::Ping,
        },
        CompressionMode::Deflate,
    )
    .unwrap();
    client_ws.send(Message::Binary(ping.into())).await.unwrap();
    let Message::Binary(ping_reply) = client_ws.next().await.unwrap().unwrap() else {
        panic!("expected binary ping response");
    };
    let ping_env: ResponseEnvelope = decode_frame(&ping_reply).unwrap();
    assert!(matches!(ping_env.result, Ok(RpcResponse::Pong)));

    // WatchSubscribe with > 16 paths rejected.
    let watch = encode_frame_with(
        &RequestEnvelope {
            id: 3,
            request: RpcRequest::WatchSubscribe {
                subscription_id: 9,
                paths: (0..17).map(|i| format!("/tmp/r{i}")).collect(),
            },
        },
        CompressionMode::Deflate,
    )
    .unwrap();
    client_ws.send(Message::Binary(watch.into())).await.unwrap();
    let Message::Binary(watch_reply) = client_ws.next().await.unwrap().unwrap() else {
        panic!("expected binary watch response");
    };
    let watch_env: ResponseEnvelope = decode_frame(&watch_reply).unwrap();
    match watch_env.result {
        Err(err) => assert_eq!(err.code, RpcErrorCode::InvalidRequest),
        other => panic!("expected InvalidRequest for >16 watch paths, got {other:?}"),
    }

    let _ = client_ws.close(None).await;
    let _ = srv_task.await;
}

#[tokio::test]
async fn logout_revokes_session_cookie_and_multi_xff_uses_rightmost_untrusted_ip() {
    let state = ServerState::new(ServerConfig {
        allowed_root: None,
        read_only: true,
        auth_token: Some("tok-logout".to_owned()),
        trust_repo_hooks: false,
        allow_terminal: false,
    });
    let app = crate::web::build_router(state, false);

    // Issue session cookie via /api/auth.
    let login = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth")
                .header(header::HOST, "localhost:4173")
                .header(header::ORIGIN, "http://localhost:4173")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"token":"tok-logout"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login.status(), StatusCode::OK);
    let set_cookie = login
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();

    // Valid before logout.
    let health_before = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/health")
                .header(header::COOKIE, &set_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(health_before.status(), StatusCode::OK);
    let body_before = axum::body::to_bytes(health_before.into_body(), 4096)
        .await
        .unwrap();
    assert!(
        std::str::from_utf8(&body_before)
            .unwrap()
            .contains("\"authenticated\":true")
    );

    // Logout revokes session.
    let logout = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/logout")
                .header(header::HOST, "localhost:4173")
                .header(header::ORIGIN, "http://localhost:4173")
                .header(header::COOKIE, &set_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(logout.status(), StatusCode::OK);

    let health_after = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/health")
                .header(header::COOKIE, &set_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body_after = axum::body::to_bytes(health_after.into_body(), 4096)
        .await
        .unwrap();
    assert!(
        std::str::from_utf8(&body_after)
            .unwrap()
            .contains("\"authenticated\":false")
    );

    // Spoofing the first X-Forwarded-For header does not bypass rate limiting
    // (when trust_proxy is enabled, rightmost untrusted IP is extracted;
    // when disabled, all requests share the same peer key).
    let mut xff_headers = axum::http::HeaderMap::new();
    xff_headers.append("x-forwarded-for", "1.2.3.4".parse().unwrap());
    xff_headers.append("x-forwarded-for", "198.51.100.77".parse().unwrap());
    assert_eq!(
        crate::web::client_rate_limit_key(&xff_headers, None, true),
        "198.51.100.77"
    );
    assert_eq!(
        crate::web::client_rate_limit_key(&xff_headers, None, false),
        "local"
    );
    // Passive /api/health with a stale cookie no longer counts as an auth failure,
    // so all 10 active /api/auth failures trigger the 10-failure limit.
    for i in 0..10 {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth")
                    .header(header::HOST, "localhost:4173")
                    .header(header::ORIGIN, "http://localhost:4173")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header("x-forwarded-for", format!("1.2.3.{i}"))
                    .header("x-forwarded-for", "198.51.100.77")
                    .body(Body::from(r#"{"token":"wrong"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }
    let blocked = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth")
                .header(header::HOST, "localhost:4173")
                .header(header::ORIGIN, "http://localhost:4173")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-forwarded-for", "9.9.9.9")
                .header("x-forwarded-for", "198.51.100.77")
                .body(Body::from(r#"{"token":"wrong"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(blocked.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[test]
fn server_gates_editor_reveal_and_caps_batch_diff_targets() {
    let root = temp_dir("githunk-srv-gates");
    let repo = root.join("repo");
    init_git_repo(&repo);
    let state = ServerState::new(ServerConfig {
        allowed_root: Some(root.clone()),
        read_only: false,
        auth_token: None,
        trust_repo_hooks: false,
        allow_terminal: false,
    });
    let session = state.new_session();

    let reveal = state.handle_request(
        &session,
        RequestEnvelope {
            id: 1,
            request: RpcRequest::RevealInFileManager {
                repo_path: repo.to_string_lossy().into_owned(),
                rel_path: None,
            },
        },
    );
    assert!(matches!(reveal.result, Err(e) if e.code == RpcErrorCode::Unauthorized));

    let editor = state.handle_request(
        &session,
        RequestEnvelope {
            id: 2,
            request: RpcRequest::OpenInEditor {
                repo_path: repo.to_string_lossy().into_owned(),
                rel_path: None,
                editor: None,
            },
        },
    );
    assert!(matches!(editor.result, Err(e) if e.code == RpcErrorCode::Unauthorized));

    let too_many: Vec<githunk_core::FileChange> = (0..257)
        .map(|i| githunk_core::FileChange {
            path: std::path::PathBuf::from(format!("f{i}.txt")),
            old_path: None,
            staged: None,
            unstaged: Some(githunk_core::ChangeKind::Modified),
        })
        .collect();
    let changes_bytes = githunk_plugin_remote_proto::encode_payload(&too_many).unwrap();
    let batch = state.handle_request(
        &session,
        RequestEnvelope {
            id: 3,
            request: RpcRequest::LoadWorktreeFileDiffs {
                context: githunk_plugin_remote_proto::WireRepoContext {
                    work_dir: repo.to_string_lossy().into_owned(),
                    git_dir: repo.join(".git").to_string_lossy().into_owned(),
                    common_dir: repo.join(".git").to_string_lossy().into_owned(),
                    parent_stack: Vec::new(),
                },
                changes_bytes,
                staged: false,
            },
        },
    );
    assert!(matches!(batch.result, Err(e) if e.code == RpcErrorCode::InvalidRequest));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn ws_compressed_frames_reserve_worst_case_and_release_excess_budget() {
    let state = ServerState::new(ServerConfig {
        allowed_root: None,
        read_only: true,
        auth_token: None,
        trust_repo_hooks: false,
        allow_terminal: false,
    });
    let budget = std::sync::Arc::new(tokio::sync::Semaphore::new(2048));
    let mut handles = Vec::new();
    for conn_idx in 0..4 {
        let state = state.clone();
        let budget = budget.clone();
        handles.push(tokio::spawn(async move {
            let (server_io, client_io) = tokio::io::duplex(256 * 1024);
            let server_ws = WebSocketStream::from_raw_socket(server_io, Role::Server, None).await;
            let mut client_ws =
                WebSocketStream::from_raw_socket(client_io, Role::Client, None).await;
            let srv_task = tokio::spawn(crate::web::serve_ws_stream(
                server_ws,
                state,
                std::sync::Arc::new(tokio::sync::Semaphore::new(16)),
                budget,
                AuthRateLimiter::default(),
                format!("ws-budget-{conn_idx}"),
                true,
                None,
            ));

            // Highly compressible payload (>1 KiB) forces Deflate compression flag.
            let payload_req = RpcRequest::WatchSubscribe {
                subscription_id: conn_idx as u64,
                paths: (0..64).map(|i| format!("/tmp/repeated-dir-{i}")).collect(),
            };
            let frame = encode_frame_with(
                &RequestEnvelope {
                    id: conn_idx as u64 + 1,
                    request: payload_req,
                },
                CompressionMode::Deflate,
            )
            .unwrap();
            assert!(
                frame.len() >= githunk_plugin_remote_proto::FRAME_HEADER_LEN
                    && (frame[4] & githunk_plugin_remote_proto::FLAG_DEFLATE) != 0,
                "expected compressed deflate frame"
            );

            client_ws.send(Message::Binary(frame.into())).await.unwrap();
            let Message::Binary(reply) = client_ws.next().await.unwrap().unwrap() else {
                panic!("expected binary response");
            };
            let env: ResponseEnvelope = decode_frame(&reply).unwrap();
            assert_eq!(env.id, conn_idx as u64 + 1);
            let _ = client_ws.close(None).await;
            let _ = srv_task.await;
        }));
    }

    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        for h in handles {
            h.await.unwrap();
        }
    })
    .await
    .expect("concurrent compressed WS frames must not deadlock frame_mem_budget");

    assert_eq!(budget.available_permits(), 2048);
}

#[test]
fn validate_new_target_path_rejects_relative_and_dot_git_segments() {
    let root = temp_dir("githunk-srv-target-path");
    let state = ServerState::new(ServerConfig {
        allowed_root: Some(root.clone()),
        read_only: false,
        auth_token: None,
        trust_repo_hooks: false,
        allow_terminal: false,
    });
    let session = state.new_session();
    for bad in [
        "relative-repo".to_owned(),
        root.join("new-repo/.git/hooks")
            .to_string_lossy()
            .into_owned(),
        root.join("new-repo/.GIT.").to_string_lossy().into_owned(),
    ] {
        let resp = state.handle_request(
            &session,
            RequestEnvelope {
                id: 1,
                request: RpcRequest::InitRepository {
                    path: bad.clone(),
                    initial_branch: None,
                },
            },
        );
        match resp.result {
            Err(err) => assert_eq!(err.code, RpcErrorCode::InvalidPath, "path={bad}"),
            Ok(other) => panic!("expected InvalidPath for {bad}, got {other:?}"),
        }
    }
    let _ = std::fs::remove_dir_all(root);
}

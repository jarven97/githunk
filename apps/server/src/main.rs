mod daemon;
mod dispatch;
mod proxy;
mod web;

use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};

use crate::dispatch::{ServerConfig, ServerState};

#[derive(Parser)]
#[command(
    name = "githunk-server",
    version,
    about = "GitHunk remote & web RPC server"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Bridge stdio directly to a local Unix domain socket daemon (zero TCP ports).
    Proxy {
        #[arg(long)]
        socket: PathBuf,
    },
    /// Run the persistent headless RPC daemon on a Unix domain socket.
    Daemon {
        #[arg(long)]
        socket: PathBuf,
        #[arg(long)]
        root: PathBuf,
        #[arg(long)]
        read_only: bool,
        #[arg(long)]
        auth_token: Option<String>,
    },
    /// Serve the Web frontend and binary WebSocket RPC endpoint.
    Web {
        #[arg(long, default_value = "127.0.0.1:4173")]
        listen: SocketAddr,
        #[arg(long)]
        root: PathBuf,
        #[arg(long)]
        static_dir: Option<PathBuf>,
        #[arg(long)]
        read_only: bool,
        #[arg(long)]
        auth_token: Option<String>,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Proxy { socket } => proxy::run_proxy(&socket).await,
        Command::Daemon {
            socket,
            root,
            read_only,
            auth_token,
        } => {
            let state = ServerState::new(ServerConfig {
                allowed_root: root,
                read_only,
                auth_token,
            });
            daemon::run_daemon(&socket, state).await
        }
        Command::Web {
            listen,
            root,
            static_dir,
            read_only,
            auth_token,
        } => {
            let state = ServerState::new(ServerConfig {
                allowed_root: root,
                read_only,
                auth_token,
            });
            web::run_web(listen, state, static_dir).await
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command as StdCommand;

    use githunk_remote_proto::{
        PROTOCOL_VERSION, RequestEnvelope, RpcErrorCode, RpcRequest, RpcResponse,
    };

    use super::*;

    fn temp_dir(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "{prefix}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn init_git_repo(path: &PathBuf) {
        std::fs::create_dir_all(path).unwrap();
        assert!(
            StdCommand::new("git")
                .args(["init"])
                .current_dir(path)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            StdCommand::new("git")
                .args(["config", "user.email", "test@example.com"])
                .current_dir(path)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            StdCommand::new("git")
                .args(["config", "user.name", "Test User"])
                .current_dir(path)
                .status()
                .unwrap()
                .success()
        );
        std::fs::write(path.join("hello.txt"), "hello\n").unwrap();
        assert!(
            StdCommand::new("git")
                .args(["add", "hello.txt"])
                .current_dir(path)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            StdCommand::new("git")
                .args(["commit", "-m", "initial"])
                .current_dir(path)
                .status()
                .unwrap()
                .success()
        );
    }

    #[test]
    fn dispatch_enforces_session_auth_read_only_and_path_safety() {
        let root = temp_dir("githunk-server-root");
        let repo = root.join("repo");
        init_git_repo(&repo);
        std::fs::write(repo.join("hello.txt"), "modified\n").unwrap();

        let state = ServerState::new(ServerConfig {
            allowed_root: root.clone(),
            read_only: true,
            auth_token: Some("secret-token".to_owned()),
        });
        let session = state.new_session();

        // Skipping Handshake must be rejected when auth_token is configured.
        let unauth_open = state.handle_request(
            &session,
            RequestEnvelope {
                id: 0,
                request: RpcRequest::OpenRepo {
                    path: repo.to_string_lossy().into_owned(),
                },
            },
        );
        assert_eq!(
            unauth_open.result.unwrap_err().code,
            RpcErrorCode::Unauthorized
        );

        let bad_auth = state.handle_request(
            &session,
            RequestEnvelope {
                id: 1,
                request: RpcRequest::Handshake {
                    protocol_version: PROTOCOL_VERSION,
                    client_name: "test".to_owned(),
                    auth_token: Some("wrong".to_owned()),
                },
            },
        );
        assert_eq!(
            bad_auth.result.unwrap_err().code,
            RpcErrorCode::Unauthorized
        );
        assert!(!session.is_authenticated());

        let good_auth = state.handle_request(
            &session,
            RequestEnvelope {
                id: 2,
                request: RpcRequest::Handshake {
                    protocol_version: PROTOCOL_VERSION,
                    client_name: "test".to_owned(),
                    auth_token: Some("secret-token".to_owned()),
                },
            },
        );
        match good_auth.result.unwrap() {
            RpcResponse::Handshake(caps) => {
                assert!(caps.read_only);
                assert_eq!(caps.protocol_version, PROTOCOL_VERSION);
            }
            other => panic!("unexpected response: {other:?}"),
        }
        assert!(session.is_authenticated());

        let open = state.handle_request(
            &session,
            RequestEnvelope {
                id: 3,
                request: RpcRequest::OpenRepo {
                    path: repo.to_string_lossy().into_owned(),
                },
            },
        );
        assert!(matches!(open.result.unwrap(), RpcResponse::RepoOpened(_)));

        let changes = state.handle_request(
            &session,
            RequestEnvelope {
                id: 4,
                request: RpcRequest::ListChanges {
                    repo_path: repo.to_string_lossy().into_owned(),
                },
            },
        );
        match changes.result.unwrap() {
            RpcResponse::Changes(list) => assert_eq!(list.len(), 1),
            other => panic!("unexpected response: {other:?}"),
        }

        let head = state.handle_request(
            &session,
            RequestEnvelope {
                id: 5,
                request: RpcRequest::HeadHex {
                    repo_path: repo.to_string_lossy().into_owned(),
                },
            },
        );
        assert!(matches!(
            head.result.unwrap(),
            RpcResponse::HeadHex(Some(_))
        ));

        let stage_ro = state.handle_request(
            &session,
            RequestEnvelope {
                id: 6,
                request: RpcRequest::StageFile {
                    repo_path: repo.to_string_lossy().into_owned(),
                    relative_path: "hello.txt".to_owned(),
                },
            },
        );
        assert_eq!(stage_ro.result.unwrap_err().code, RpcErrorCode::ReadOnly);

        let traversal = state.handle_request(
            &session,
            RequestEnvelope {
                id: 7,
                request: RpcRequest::OpenRepo {
                    path: format!("{}/../etc", root.display()),
                },
            },
        );
        assert_eq!(
            traversal.result.unwrap_err().code,
            RpcErrorCode::InvalidPath
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dispatch_allows_stage_and_commit_when_writable() {
        let root = temp_dir("githunk-server-rw");
        let repo = root.join("repo");
        init_git_repo(&repo);
        std::fs::write(repo.join("hello.txt"), "updated\n").unwrap();

        let state = ServerState::new(ServerConfig {
            allowed_root: root.clone(),
            read_only: false,
            auth_token: None,
        });
        let session = state.new_session();

        let stage = state.handle_request(
            &session,
            RequestEnvelope {
                id: 1,
                request: RpcRequest::StageFile {
                    repo_path: repo.to_string_lossy().into_owned(),
                    relative_path: "hello.txt".to_owned(),
                },
            },
        );
        assert!(matches!(stage.result.unwrap(), RpcResponse::Unit));

        let commit = state.handle_request(
            &session,
            RequestEnvelope {
                id: 2,
                request: RpcRequest::Commit {
                    repo_path: repo.to_string_lossy().into_owned(),
                    message: "update hello".to_owned(),
                },
            },
        );
        assert!(matches!(commit.result.unwrap(), RpcResponse::Unit));

        let changes = state.handle_request(
            &session,
            RequestEnvelope {
                id: 3,
                request: RpcRequest::ListChanges {
                    repo_path: repo.to_string_lossy().into_owned(),
                },
            },
        );
        match changes.result.unwrap() {
            RpcResponse::Changes(list) => assert!(list.is_empty()),
            other => panic!("unexpected response: {other:?}"),
        }

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn web_http_handler_sets_security_headers_and_serves_static() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use http_body_util::BodyExt;
        use tower::ServiceExt;

        let root = temp_dir("githunk-server-web");
        std::fs::write(root.join("index.html"), "<html>ok</html>").unwrap();

        let state = ServerState::new(ServerConfig {
            allowed_root: root.clone(),
            read_only: true,
            auth_token: Some("tok".to_owned()),
        });
        let app = web::build_router(state, Some(root.clone()));

        let health_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(health_resp.status(), StatusCode::OK);
        assert_eq!(
            health_resp
                .headers()
                .get("cross-origin-opener-policy")
                .unwrap(),
            "same-origin"
        );
        assert_eq!(
            health_resp
                .headers()
                .get("cross-origin-embedder-policy")
                .unwrap(),
            "require-corp"
        );
        assert_eq!(
            health_resp.headers().get("cache-control").unwrap(),
            "no-store"
        );
        let health_bytes = health_resp.into_body().collect().await.unwrap().to_bytes();
        let health_json = String::from_utf8(health_bytes.to_vec()).unwrap();
        assert!(health_json.contains("\"status\":\"ok\""));
        assert!(health_json.contains("\"read_only\":true"));
        assert!(health_json.contains("\"auth_required\":true"));

        let index_resp = app
            .clone()
            .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(index_resp.status(), StatusCode::OK);
        assert_eq!(
            index_resp.headers().get("content-type").unwrap(),
            "text/html; charset=utf-8"
        );
        assert_eq!(
            index_resp.headers().get("cache-control").unwrap(),
            "no-cache"
        );
        let index_bytes = index_resp.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(&index_bytes[..], b"<html>ok</html>");

        let traversal_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/../secret")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(traversal_resp.status(), StatusCode::BAD_REQUEST);

        let evil_origin = format!("{}://evil.example.com", "https");
        let cross_origin_ws = app
            .oneshot(
                Request::builder()
                    .uri("/ws")
                    .header("host", "git.example.com")
                    .header("origin", &evil_origin)
                    .header("upgrade", "websocket")
                    .header("connection", "upgrade")
                    .header("sec-websocket-version", "13")
                    .header("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(cross_origin_ws.status(), StatusCode::FORBIDDEN);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn websocket_origin_validation_blocks_cross_origin() {
        assert!(web::is_origin_allowed(None, Some("127.0.0.1:4173")));
        let same_host = "git.example.com";
        let same_origin = format!("{}://{same_host}", "https");
        let evil_origin = format!("{}://evil.example.com", "https");
        assert!(web::is_origin_allowed(Some(&same_origin), Some(same_host)));
        assert!(!web::is_origin_allowed(Some(&evil_origin), Some(same_host)));
        assert!(!web::is_origin_allowed(Some(&same_origin), None));
    }
}

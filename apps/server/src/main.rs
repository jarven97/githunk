mod auth;
mod daemon;
mod dispatch;
mod embedded_web;
mod proxy;
mod storage;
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
        /// Restrict repository access to this root directory (omit to allow any local path).
        #[arg(long)]
        root: Option<PathBuf>,
        #[arg(long)]
        read_only: bool,
        #[arg(long)]
        auth_token: Option<String>,
        /// Read the auth token from a file (keeps secrets out of process arguments).
        #[arg(long)]
        auth_token_file: Option<PathBuf>,
        /// Allow repository-configured git hooks, fsmonitor, and sshCommand.
        #[arg(long)]
        trust_repo_hooks: bool,
        /// Allow remote terminal command execution (requires writable mode).
        #[arg(long)]
        allow_terminal: bool,
    },
    /// Serve the Web frontend and binary WebSocket RPC endpoint.
    Web {
        #[arg(long, default_value = "127.0.0.1:4173")]
        listen: SocketAddr,
        /// Restrict repository access to this root directory (optional on loopback; required on non-loopback).
        #[arg(long)]
        root: Option<PathBuf>,
        #[arg(long)]
        read_only: bool,
        #[arg(long)]
        auth_token: Option<String>,
        /// Read the connection token from a file (mirroring VS Code's --connection-token-file).
        #[arg(long)]
        auth_token_file: Option<PathBuf>,
        /// Disable connection token authentication (loopback listen addresses only).
        #[arg(long)]
        without_connection_token: bool,
        /// Allow repository-configured git hooks, fsmonitor, and sshCommand.
        #[arg(long)]
        trust_repo_hooks: bool,
        /// Allow remote terminal command execution (requires writable mode; disabled by default on non-loopback).
        #[arg(long)]
        allow_terminal: bool,
        /// Trust reverse-proxy headers (X-Forwarded-For / X-Forwarded-Proto) for rate limiting and Secure cookies.
        #[arg(long)]
        trust_proxy: bool,
    },
}

fn resolve_web_root(listen: SocketAddr, root: Option<PathBuf>) -> Result<Option<PathBuf>> {
    if root.is_none() && !listen.ip().is_loopback() {
        anyhow::bail!(
            "--root is required when listening on non-loopback address {listen}; omit --root only on loopback addresses"
        );
    }
    Ok(root)
}

fn raise_file_descriptor_headroom() {
    match githunk_git_core::ensure_file_descriptor_headroom() {
        Ok(report) => {
            if report.previous_soft != report.current_soft {
                log::info!(
                    "raised RLIMIT_NOFILE soft={:?} -> {:?} (hard={:?})",
                    report.previous_soft,
                    report.current_soft,
                    report.hard
                );
            }
        }
        Err(error) => {
            log::warn!("failed to raise RLIMIT_NOFILE: {error}");
        }
    }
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
            auth_token_file,
            trust_repo_hooks,
            allow_terminal,
        } => {
            raise_file_descriptor_headroom();
            let resolved_token =
                auth::resolve_daemon_auth_token(auth_token, auth_token_file.as_deref())?;
            let state = ServerState::new(ServerConfig {
                allowed_root: root,
                read_only,
                auth_token: resolved_token,
                trust_repo_hooks,
                allow_terminal,
            });
            daemon::run_daemon(&socket, state).await
        }
        Command::Web {
            listen,
            root,
            read_only,
            auth_token,
            auth_token_file,
            without_connection_token,
            trust_repo_hooks,
            allow_terminal,
            trust_proxy,
        } => {
            let allowed_root = resolve_web_root(listen, root)?;
            raise_file_descriptor_headroom();
            let resolved = auth::resolve_web_auth_token(
                listen,
                auth_token,
                auth_token_file.as_deref(),
                without_connection_token,
            )?;
            if resolved.generated
                && let Some(token) = resolved.token.as_deref()
            {
                eprintln!("GitHunk Web listening on {listen}");
                eprintln!("Connection token (enter in browser sign-in prompt): {token}");
            }
            let effective_allow_terminal =
                !read_only && (allow_terminal || listen.ip().is_loopback());
            let state = ServerState::new(ServerConfig {
                allowed_root,
                read_only,
                auth_token: resolved.token,
                trust_repo_hooks,
                allow_terminal: effective_allow_terminal,
            });
            web::run_web(listen, state, trust_proxy).await
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command as StdCommand;

    use githunk_plugin_remote_proto::{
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
            allowed_root: Some(root.clone()),
            read_only: true,
            auth_token: Some("secret-token".to_owned()),
            trust_repo_hooks: false,
            allow_terminal: false,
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
            allowed_root: Some(root.clone()),
            read_only: false,
            auth_token: None,
            trust_repo_hooks: false,
            allow_terminal: false,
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

    #[test]
    fn web_auth_token_resolution_enforces_vscode_defaults() {
        let loopback: SocketAddr = "127.0.0.1:4173".parse().unwrap();
        let all_ifaces: SocketAddr = "0.0.0.0:4173".parse().unwrap();

        // Default generates a 256-bit (64-hex-char) random token.
        let generated = auth::resolve_web_auth_token(loopback, None, None, false).unwrap();
        assert!(generated.generated);
        let tok = generated.token.unwrap();
        assert_eq!(tok.len(), 64);
        assert!(tok.chars().all(|c| c.is_ascii_hexdigit()));

        // Loopback allows --without-connection-token; non-loopback rejects it.
        let no_tok = auth::resolve_web_auth_token(loopback, None, None, true).unwrap();
        assert_eq!(no_tok.token, None);
        assert!(!no_tok.generated);
        assert!(auth::resolve_web_auth_token(all_ifaces, None, None, true).is_err());

        // Token file loading works and trims trailing newline.
        let dir = temp_dir("githunk-token-file");
        let file = dir.join("token.txt");
        std::fs::write(&file, "file-secret-token\n").unwrap();
        let from_file = auth::resolve_web_auth_token(all_ifaces, None, Some(&file), false).unwrap();
        assert_eq!(from_file.token.as_deref(), Some("file-secret-token"));
        assert!(!from_file.generated);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn web_http_handler_sets_security_headers_cookie_auth_and_rate_limit() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use http_body_util::BodyExt;
        use tower::ServiceExt;

        let root = temp_dir("githunk-server-web");

        let state = ServerState::new(ServerConfig {
            allowed_root: Some(root.clone()),
            read_only: true,
            auth_token: Some("tok".to_owned()),
            trust_repo_hooks: false,
            allow_terminal: false,
        });
        let app = web::build_router(state, true);

        // Unauthenticated /api/health reports auth_required=true, authenticated=false.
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
        assert!(health_json.contains(&format!(
            "\"server_version\":\"{}\"",
            env!("CARGO_PKG_VERSION")
        )));
        assert!(health_json.contains("\"read_only\":true"));
        assert!(health_json.contains("\"auth_required\":true"));
        assert!(health_json.contains("\"authenticated\":false"));

        // POST /api/auth with valid token issues HttpOnly; SameSite=Strict cookie.
        let auth_ok = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"token":"tok"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(auth_ok.status(), StatusCode::OK);
        let set_cookie = auth_ok
            .headers()
            .get("set-cookie")
            .unwrap()
            .to_str()
            .unwrap();
        assert!(set_cookie.contains("githunk_session=tok"));
        assert!(set_cookie.contains("HttpOnly"));
        assert!(set_cookie.contains("SameSite=Strict"));

        // Subsequent /api/health with cookie reports authenticated=true.
        let health_authed = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/health")
                    .header("cookie", "githunk_session=tok")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let authed_bytes = health_authed
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes();
        let authed_json = String::from_utf8(authed_bytes.to_vec()).unwrap();
        assert!(authed_json.contains("\"authenticated\":true"));

        // Brute-force wrong tokens trigger 429 Too Many Requests after 10 failures.
        for _ in 0..10 {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/auth")
                        .header("content-type", "application/json")
                        .header("x-forwarded-for", "203.0.113.9")
                        .body(Body::from(r#"{"token":"wrong"}"#))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        }
        let limited = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth")
                    .header("content-type", "application/json")
                    .header("x-forwarded-for", "203.0.113.9")
                    .body(Body::from(r#"{"token":"tok"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);

        // Path traversal check on static handler.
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
        let cross_origin_auth = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth")
                    .header("host", "git.example.com")
                    .header("origin", &evil_origin)
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"token":"tok"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(cross_origin_auth.status(), StatusCode::FORBIDDEN);

        let unauth_ws = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/ws")
                    .header("host", "git.example.com")
                    .header("origin", "https://git.example.com")
                    .header("upgrade", "websocket")
                    .header("connection", "upgrade")
                    .header("sec-websocket-version", "13")
                    .header("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauth_ws.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            unauth_ws.headers().get("x-content-type-options").unwrap(),
            "nosniff"
        );
        assert_eq!(unauth_ws.headers().get("x-frame-options").unwrap(), "DENY");
        assert!(unauth_ws.headers().contains_key("content-security-policy"));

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
    fn scoped_server_rejects_local_or_helper_clone_urls() {
        let root =
            std::env::temp_dir().join(format!("githunk_srv_clone_sec_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let state = ServerState::new(ServerConfig {
            allowed_root: Some(root.clone()),
            read_only: false,
            auth_token: None,
            trust_repo_hooks: false,
            allow_terminal: false,
        });
        let session = state.new_session();
        let dest = root.join("cloned").to_string_lossy().into_owned();
        for bad_url in [
            "file:///etc/passwd",
            "/tmp/local-repo",
            "ext::sh -c id",
            "--upload-pack=evil",
        ] {
            let resp = state.handle_request(
                &session,
                RequestEnvelope {
                    id: 1,
                    request: RpcRequest::CloneRepository {
                        url: bad_url.to_owned(),
                        destination: dest.clone(),
                        branch: None,
                        recursive: false,
                        options: None,
                    },
                },
            );
            assert_eq!(
                resp.result.unwrap_err().code,
                RpcErrorCode::InvalidRequest,
                "expected InvalidRequest for {bad_url}"
            );
        }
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

    #[test]
    fn readonly_mode_blocks_host_open_and_terminal_rpcs() {
        let root = std::env::temp_dir().join(format!("githunk_srv_ro_sec_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let state = ServerState::new(ServerConfig {
            allowed_root: Some(root.clone()),
            read_only: true,
            auth_token: None,
            trust_repo_hooks: false,
            allow_terminal: true,
        });
        let session = state.new_session();
        let root_str = root.to_string_lossy().into_owned();

        let reveal = state.handle_request(
            &session,
            RequestEnvelope {
                id: 1,
                request: RpcRequest::RevealInFileManager {
                    repo_path: root_str.clone(),
                    rel_path: None,
                },
            },
        );
        assert_eq!(reveal.result.unwrap_err().code, RpcErrorCode::ReadOnly);

        let editor = state.handle_request(
            &session,
            RequestEnvelope {
                id: 2,
                request: RpcRequest::OpenInEditor {
                    repo_path: root_str.clone(),
                    rel_path: None,
                    editor: Some("vscode".to_owned()),
                },
            },
        );
        assert_eq!(editor.result.unwrap_err().code, RpcErrorCode::ReadOnly);

        let term = state.handle_request(
            &session,
            RequestEnvelope {
                id: 3,
                request: RpcRequest::RunTerminalCommand {
                    cwd: root_str,
                    command: "echo hi".to_owned(),
                },
            },
        );
        assert_eq!(term.result.unwrap_err().code, RpcErrorCode::ReadOnly);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn terminal_rpc_runs_commands_and_sandboxes_cd() {
        let root = std::env::temp_dir().join(format!("githunk_srv_term_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let sub = root.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let state = ServerState::new(ServerConfig {
            allowed_root: Some(root.clone()),
            read_only: false,
            auth_token: None,
            trust_repo_hooks: false,
            allow_terminal: true,
        });
        let session = state.new_session();
        let root_str = root.to_string_lossy().into_owned();

        let echo = state.handle_request(
            &session,
            RequestEnvelope {
                id: 1,
                request: RpcRequest::RunTerminalCommand {
                    cwd: root_str.clone(),
                    command: "echo hello-githunk".to_owned(),
                },
            },
        );
        match echo.result.unwrap() {
            RpcResponse::TerminalOutput(out) => {
                assert_eq!(out.exit_code, 0);
                assert!(out.stdout.contains("hello-githunk"));
                assert!(!out.truncated);
            }
            other => panic!("unexpected response: {other:?}"),
        }

        let cd_inside = state.handle_request(
            &session,
            RequestEnvelope {
                id: 2,
                request: RpcRequest::RunTerminalCommand {
                    cwd: root_str.clone(),
                    command: "cd sub".to_owned(),
                },
            },
        );
        match cd_inside.result.unwrap() {
            RpcResponse::TerminalOutput(out) => {
                assert_eq!(out.exit_code, 0);
                assert!(out.cwd.ends_with("sub"));
            }
            other => panic!("unexpected response: {other:?}"),
        }

        let cd_escape = state.handle_request(
            &session,
            RequestEnvelope {
                id: 3,
                request: RpcRequest::RunTerminalCommand {
                    cwd: root_str.clone(),
                    command: "cd ..".to_owned(),
                },
            },
        );
        match cd_escape.result.unwrap() {
            RpcResponse::TerminalOutput(out) => {
                assert_eq!(out.exit_code, 1);
                assert!(!out.stderr.is_empty());
            }
            other => panic!("unexpected response: {other:?}"),
        }

        let disabled = ServerState::new(ServerConfig {
            allowed_root: Some(root.clone()),
            read_only: false,
            auth_token: None,
            trust_repo_hooks: false,
            allow_terminal: false,
        });
        let disabled_session = disabled.new_session();
        let blocked = disabled.handle_request(
            &disabled_session,
            RequestEnvelope {
                id: 4,
                request: RpcRequest::RunTerminalCommand {
                    cwd: root_str,
                    command: "echo blocked".to_owned(),
                },
            },
        );
        assert_eq!(blocked.result.unwrap_err().code, RpcErrorCode::Unauthorized);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn auth_rate_limiter_bounds_tracked_keys() {
        let limiter =
            auth::AuthRateLimiter::with_capacity(std::time::Duration::from_secs(60), 5, 8);
        for i in 0..32 {
            limiter.record_failure(&format!("198.51.100.{i}"));
        }
        assert!(limiter.tracked_key_count() <= 8);
    }

    #[test]
    fn batch_file_diffs_returns_multiple_diffs_in_one_rpc() {
        let root = temp_dir("githunk-server-batch-diff");
        let repo = root.join("repo");
        init_git_repo(&repo);
        std::fs::write(repo.join("hello.txt"), "changed\n").unwrap();
        std::fs::write(repo.join("second.txt"), "new file\n").unwrap();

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
                request: RpcRequest::BatchFileDiffs {
                    repo_path: repo.to_string_lossy().into_owned(),
                    targets: vec![
                        githunk_plugin_remote_proto::WireBatchFileDiffTarget::Worktree {
                            relative_path: "hello.txt".to_owned(),
                            staged: false,
                        },
                        githunk_plugin_remote_proto::WireBatchFileDiffTarget::Worktree {
                            relative_path: "second.txt".to_owned(),
                            staged: false,
                        },
                    ],
                },
            },
        );
        match resp.result.unwrap() {
            RpcResponse::BatchFileDiffs(diffs) => {
                assert_eq!(diffs.len(), 2);
                assert_eq!(diffs[0].path, "hello.txt");
                assert_eq!(diffs[1].path, "second.txt");
            }
            other => panic!("unexpected response: {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn xff_rate_limit_key_uses_rightmost_proxy_ip() {
        let mut headers_with_xff = axum::http::HeaderMap::new();
        headers_with_xff.insert(
            "x-forwarded-for",
            axum::http::HeaderValue::from_static("1.2.3.4, 198.51.100.7"),
        );
        assert_eq!(
            web::client_rate_limit_key(&headers_with_xff, None, true),
            "198.51.100.7"
        );
    }

    #[test]
    fn loopback_host_validation_blocks_dns_rebinding() {
        for allowed in [
            Some("localhost"),
            Some("localhost:4173"),
            Some("127.0.0.1:4173"),
            Some("127.0.0.2"),
            Some("[::1]:4173"),
            Some("[::1]"),
        ] {
            assert!(
                web::is_loopback_host(allowed),
                "expected allowed: {allowed:?}"
            );
        }
        for rejected in [
            Some("evil.test:4173"),
            Some("127.0.0.1.evil.test:4173"),
            Some("192.168.1.1:4173"),
            None,
            Some(""),
            Some("::1"),
        ] {
            assert!(
                !web::is_loopback_host(rejected),
                "expected rejected: {rejected:?}"
            );
        }
    }

    #[test]
    fn web_root_resolution_requires_root_on_non_loopback() {
        let loopback: SocketAddr = "127.0.0.1:4173".parse().unwrap();
        let all_ifaces: SocketAddr = "0.0.0.0:4173".parse().unwrap();

        assert_eq!(resolve_web_root(loopback, None).unwrap(), None);
        assert!(resolve_web_root(all_ifaces, None).is_err());
        assert_eq!(
            resolve_web_root(all_ifaces, Some(PathBuf::from("/srv/repos"))).unwrap(),
            Some(PathBuf::from("/srv/repos"))
        );
    }

    #[test]
    fn unrestricted_server_shares_full_workspaces_json_without_filtering() {
        let data_dir = temp_dir("githunk-server-unrestricted-data");
        let repo_a = temp_dir("githunk-server-unrestricted-a");
        let repo_b = temp_dir("githunk-server-unrestricted-b");
        init_git_repo(&repo_a);
        init_git_repo(&repo_b);

        let raw_ws = serde_json::json!({
            "version": 1,
            "repositories": [
                { "id": "r_a", "path": repo_a.display().to_string() },
                { "id": "r_b", "path": repo_b.display().to_string() }
            ],
            "workspaces": [],
            "tabs": ["hub", "r_a", "r_b"]
        })
        .to_string();
        std::fs::write(data_dir.join("workspaces.json"), &raw_ws).unwrap();

        let state = ServerState::new(ServerConfig {
            allowed_root: None,
            read_only: false,
            auth_token: None,
            trust_repo_hooks: false,
            allow_terminal: false,
        })
        .with_data_dir(data_dir.clone());
        let session = state.new_session();

        let loaded = state.handle_request(
            &session,
            RequestEnvelope {
                id: 1,
                request: RpcRequest::LoadWorkspaces,
            },
        );
        assert_eq!(
            loaded.result.unwrap(),
            RpcResponse::JsonDocument(Some(raw_ws))
        );

        for (id, repo) in [(2, &repo_a), (3, &repo_b)] {
            let open = state.handle_request(
                &session,
                RequestEnvelope {
                    id,
                    request: RpcRequest::OpenRepo {
                        path: repo.to_string_lossy().into_owned(),
                    },
                },
            );
            assert!(matches!(open.result.unwrap(), RpcResponse::RepoOpened(_)));
        }

        let _ = std::fs::remove_dir_all(&data_dir);
        let _ = std::fs::remove_dir_all(&repo_a);
        let _ = std::fs::remove_dir_all(&repo_b);
    }

    #[tokio::test]
    async fn web_static_handler_serves_embedded_assets() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        #[cfg(feature = "embedded-web")]
        use http_body_util::BodyExt;
        use tower::ServiceExt;

        let state = ServerState::new(ServerConfig {
            allowed_root: None,
            read_only: true,
            auth_token: None,
            trust_repo_hooks: false,
            allow_terminal: false,
        });
        let app = web::build_router(state, false);

        let root_resp = app
            .clone()
            .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
            .await
            .unwrap();

        #[cfg(feature = "embedded-web")]
        {
            assert_eq!(root_resp.status(), StatusCode::OK);
            assert_eq!(
                root_resp.headers().get("content-type").unwrap(),
                "text/html; charset=utf-8"
            );
            assert_eq!(
                root_resp.headers().get("cache-control").unwrap(),
                "no-cache"
            );
            let body = root_resp.into_body().collect().await.unwrap().to_bytes();
            assert!(!body.is_empty());

            let js_resp = app
                .oneshot(
                    Request::builder()
                        .uri("/pkg/githunk_web.js")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(js_resp.status(), StatusCode::OK);
            assert_eq!(
                js_resp.headers().get("content-type").unwrap(),
                "text/javascript; charset=utf-8"
            );
        }

        #[cfg(not(feature = "embedded-web"))]
        {
            assert_eq!(root_resp.status(), StatusCode::NOT_FOUND);
        }
    }
}

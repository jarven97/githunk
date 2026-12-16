pub mod client;
pub mod convert;

#[cfg(not(target_family = "wasm"))]
pub mod native;

#[cfg(target_family = "wasm")]
pub mod wasm;

pub use client::{RemoteActivityBackend, RemoteClient, RemoteRepoBackend, RpcTransport};

#[cfg(not(target_family = "wasm"))]
pub use native::{SshProxyConfig, SshProxyTransport};

#[cfg(all(unix, not(target_family = "wasm")))]
pub use native::UnixSocketTransport;

#[cfg(target_family = "wasm")]
pub use wasm::{WebSocketCodec, WebSocketRpcClient};

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    use githunk_backend::{ActivityBackend, RepoBackend};
    use githunk_git_types::{ActivityBranchScope, RepoContext};
    use githunk_remote_proto::{
        MAX_FRAME_SIZE, MAX_IN_FLIGHT, PROTOCOL_VERSION, RequestEnvelope, ResponseEnvelope,
        RpcRequest, RpcResponse, ServerCapabilities, WireChangeKind, WireFileChange,
        WireHeaderScanOutcome, WireRepoContext,
    };

    use super::*;

    struct LoopbackTransport {
        staged: Mutex<Vec<String>>,
        commits: Mutex<Vec<String>>,
    }

    impl RpcTransport for LoopbackTransport {
        fn call(
            &self,
            envelope: RequestEnvelope,
        ) -> Result<ResponseEnvelope, githunk_backend::BackendError> {
            let result = match envelope.request {
                RpcRequest::Handshake { .. } => Ok(RpcResponse::Handshake(ServerCapabilities {
                    protocol_version: PROTOCOL_VERSION,
                    server_version: "test".to_owned(),
                    read_only: false,
                    compression_zstd: false,
                    max_frame_size: MAX_FRAME_SIZE as u32,
                    max_in_flight: MAX_IN_FLIGHT as u32,
                })),
                RpcRequest::Ping => Ok(RpcResponse::Pong),
                RpcRequest::OpenRepo { path } => Ok(RpcResponse::RepoOpened(WireRepoContext {
                    work_dir: path.clone(),
                    git_dir: format!("{path}/.git"),
                    common_dir: format!("{path}/.git"),
                    parent_stack: Vec::new(),
                })),
                RpcRequest::ListChanges { .. } => Ok(RpcResponse::Changes(vec![WireFileChange {
                    path: "src/lib.rs".to_owned(),
                    old_path: None,
                    staged: None,
                    unstaged: Some(WireChangeKind::Modified),
                }])),
                RpcRequest::HeadHex { .. } => Ok(RpcResponse::HeadHex(Some("deadbeef".to_owned()))),
                RpcRequest::StageFile { relative_path, .. } => {
                    self.staged.lock().unwrap().push(relative_path);
                    Ok(RpcResponse::Unit)
                }
                RpcRequest::UnstageFile { relative_path, .. } => {
                    self.staged.lock().unwrap().retain(|p| p != &relative_path);
                    Ok(RpcResponse::Unit)
                }
                RpcRequest::Commit { message, .. } => {
                    self.commits.lock().unwrap().push(message);
                    Ok(RpcResponse::Unit)
                }
                RpcRequest::ActivityReadUserEmails { .. } => {
                    Ok(RpcResponse::UserEmails(vec!["dev@example.com".to_owned()]))
                }
                RpcRequest::ActivityScanHeadersIncremental { .. } => {
                    Ok(RpcResponse::HeaderScan(WireHeaderScanOutcome::Unchanged))
                }
                other => panic!("unexpected loopback request: {other:?}"),
            };
            Ok(ResponseEnvelope {
                id: envelope.id,
                result,
            })
        }
    }

    #[test]
    fn remote_client_repo_and_activity_backends_round_trip() {
        let transport = Arc::new(LoopbackTransport {
            staged: Mutex::new(Vec::new()),
            commits: Mutex::new(Vec::new()),
        });
        let client = RemoteClient::new(transport.clone());

        let caps = client.handshake("unit-test", None).unwrap();
        assert_eq!(caps.protocol_version, PROTOCOL_VERSION);
        client.ping().unwrap();

        let ctx: RepoContext = client.open_repo("/repo").unwrap();
        assert_eq!(ctx.work_dir, PathBuf::from("/repo"));

        let repo = client.repo_backend(ctx.clone());
        let changes = repo.list_changes().unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, PathBuf::from("src/lib.rs"));
        assert_eq!(repo.head_hex().unwrap().as_deref(), Some("deadbeef"));

        repo.stage_file(Path::new("src/lib.rs")).unwrap();
        assert_eq!(*transport.staged.lock().unwrap(), vec!["src/lib.rs"]);
        repo.unstage_file(Path::new("src/lib.rs")).unwrap();
        assert!(transport.staged.lock().unwrap().is_empty());
        repo.commit("feat: ok").unwrap();
        assert_eq!(*transport.commits.lock().unwrap(), vec!["feat: ok"]);

        let activity = client.activity_backend();
        let emails = activity.read_configured_user_emails(&[PathBuf::from("/repo")]);
        assert!(emails.contains("dev@example.com"));
        let scan = activity
            .scan_headers_incremental(&ctx, &ActivityBranchScope::HeadOnly, false, None)
            .unwrap();
        assert!(matches!(
            scan,
            githunk_git_types::IncrementalHeaderScanOutcome::Unchanged
        ));
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn ssh_proxy_config_enforces_strict_host_key_checking_by_default() {
        let cfg = SshProxyConfig::new(
            "user@example.com",
            "~/.local/bin/githunk-server",
            "/tmp/githunk.sock",
        );
        let args = cfg.ssh_args();
        assert!(args.contains(&"StrictHostKeyChecking=yes".to_owned()));
        assert!(args.contains(&"BatchMode=yes".to_owned()));
        assert!(args.contains(&"proxy".to_owned()));
    }
}

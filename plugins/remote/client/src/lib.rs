pub mod async_adapter;
pub mod client;

#[cfg(not(target_family = "wasm"))]
pub mod native;
#[cfg(not(target_family = "wasm"))]
pub mod ssh_config;
#[cfg(not(target_family = "wasm"))]
pub mod ws_native;

#[cfg(target_family = "wasm")]
pub mod wasm;

pub use async_adapter::{
    AsyncRpcCaller, RpcAsyncActivityBackend, build_commit_history, build_file_diff,
    build_remote_snapshot, build_repo_badge_status, decode_rpc_json, encode_rpc_json,
    parse_oid_hex_str, unexpected_rpc_response,
};
#[cfg(not(target_family = "wasm"))]
pub use async_adapter::{NativeRpcCaller, RemoteAsyncActivityBackend, RemoteAsyncGitService};
#[cfg(target_family = "wasm")]
pub use async_adapter::{
    WebSocketAsyncActivityBackend, WebSocketAsyncGitService, WebSocketAsyncPersistenceStore,
    WebSocketAsyncTerminalExecutor, WebSocketRpcCaller,
};
pub use client::{RemoteActivityBackend, RemoteClient, RemoteRepoBackend, RpcTransport};
pub use githunk_plugin_remote_proto as proto;
pub use githunk_plugin_remote_proto::ServerCapabilities;

#[cfg(not(target_family = "wasm"))]
pub use native::{DEFAULT_REMOTE_SOCKET, SshProxyConfig, SshProxyTransport};
#[cfg(not(target_family = "wasm"))]
pub use ssh_config::{
    SshConfigHost, append_ssh_config_host, load_ssh_config_hosts, parse_ssh_config,
};
#[cfg(not(target_family = "wasm"))]
pub use ws_native::{WebSocketConnectConfig, WebSocketTransport, normalize_ws_endpoint};

#[cfg(all(unix, not(target_family = "wasm")))]
pub use native::UnixSocketTransport;

#[cfg(target_family = "wasm")]
pub use wasm::{WebSocketCodec, WebSocketRpcClient};

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    use githunk_backend::{ActivityBackend, ActivityBranchScope, RepoBackend};
    use githunk_core::RepoContext;
    use githunk_plugin_remote_proto::{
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
            githunk_backend::IncrementalHeaderScanOutcome::Unchanged
        ));
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn remote_async_git_service_round_trips_and_enforces_readonly() {
        use std::rc::Rc;

        use githunk_backend::{BackendError, GitBackendCapabilities};
        use githunk_core::{
            ChangeKind, FileChange, FileDiffData, HistoryVisibility, RefInfo, RefKind, RepoOrigin,
            RepoTargetKind, ResolvedRepoTarget, SnapshotRefreshTimings,
        };
        use githunk_plugin_remote_proto::encode_payload;
        use githunk_plugin_remote_proto::messages::{WireCommitHistory, WireCommitInfo};

        struct AsyncLoopback {
            staged: Mutex<Vec<String>>,
            commits: Mutex<Vec<String>>,
        }

        impl RpcTransport for AsyncLoopback {
            fn call(&self, envelope: RequestEnvelope) -> Result<ResponseEnvelope, BackendError> {
                let result = match envelope.request {
                    RpcRequest::ResolveRepoTarget { path } => {
                        let target = ResolvedRepoTarget {
                            kind: RepoTargetKind::MainWorktree,
                            root_work_dir: PathBuf::from(&path),
                            active_worktree: PathBuf::from(&path),
                            common_dir: PathBuf::from(format!("{path}/.git")),
                            parent_stack: Vec::new(),
                        };
                        Ok(RpcResponse::Bytes(encode_payload(&target).unwrap()))
                    }
                    RpcRequest::OpenRepo { path } => Ok(RpcResponse::RepoOpened(WireRepoContext {
                        work_dir: path.clone(),
                        git_dir: format!("{path}/.git"),
                        common_dir: format!("{path}/.git"),
                        parent_stack: Vec::new(),
                    })),
                    RpcRequest::LoadSnapshotWithParents { path, parent_stack } => {
                        let context = RepoContext {
                            work_dir: PathBuf::from(&path),
                            git_dir: PathBuf::from(format!("{path}/.git")),
                            common_dir: PathBuf::from(format!("{path}/.git")),
                            parent_stack: parent_stack.into_iter().map(PathBuf::from).collect(),
                        };
                        let refs = vec![
                            RefInfo {
                                name: "main".to_owned(),
                                full_name: "refs/heads/main".to_owned(),
                                kind: RefKind::LocalBranch,
                                target_oid: "0123456789abcdef0123456789abcdef01234567".to_owned(),
                                is_head: true,
                                upstream: Some("origin/main".to_owned()),
                                ahead: 1,
                                behind: 0,
                            },
                            RefInfo {
                                name: "origin/main".to_owned(),
                                full_name: "refs/remotes/origin/main".to_owned(),
                                kind: RefKind::RemoteBranch,
                                target_oid: "0123456789abcdef0123456789abcdef01234567".to_owned(),
                                is_head: false,
                                upstream: None,
                                ahead: 0,
                                behind: 0,
                            },
                            RefInfo {
                                name: "v1.0.0".to_owned(),
                                full_name: "refs/tags/v1.0.0".to_owned(),
                                kind: RefKind::Tag,
                                target_oid: "0123456789abcdef0123456789abcdef01234567".to_owned(),
                                is_head: false,
                                upstream: None,
                                ahead: 0,
                                behind: 0,
                            },
                        ];
                        let changes = vec![FileChange {
                            path: PathBuf::from("src/lib.rs"),
                            old_path: None,
                            staged: None,
                            unstaged: Some(ChangeKind::Modified),
                        }];
                        let snapshot = build_remote_snapshot(
                            context,
                            Some("0123456789abcdef0123456789abcdef01234567".to_owned()),
                            refs,
                            Vec::new(),
                            Vec::new(),
                            Vec::new(),
                            changes,
                        );
                        let pair = (snapshot, SnapshotRefreshTimings::default());
                        Ok(RpcResponse::Bytes(encode_payload(&pair).unwrap()))
                    }
                    RpcRequest::LoadHistory {
                        known_head,
                        limit,
                        first_page_fast,
                        ..
                    } => {
                        let head_oid = known_head.expect("known_head passed to LoadHistory");
                        assert_eq!(limit, Some(50));
                        assert!(first_page_fast);
                        Ok(RpcResponse::CommitHistory(WireCommitHistory {
                            head: Some(head_oid),
                            commits: vec![WireCommitInfo {
                                oid: head_oid,
                                parents: Vec::new(),
                                author_name: "Alice".to_owned(),
                                author_email: "alice@example.com".to_owned(),
                                authored_at: "2023-11-14 22:13:20 +0000".to_owned(),
                                subject: "feat: async adapter".to_owned(),
                                refs: vec![
                                    "HEAD -> main".to_owned(),
                                    "origin/main".to_owned(),
                                    "tag: v1.0.0".to_owned(),
                                ],
                            }],
                            truncated: false,
                        }))
                    }
                    RpcRequest::LoadWorktreeFileDiffs { changes_bytes, .. } => {
                        let changes: Vec<FileChange> =
                            githunk_plugin_remote_proto::decode_payload(&changes_bytes).unwrap();
                        let diffs: Vec<githunk_core::FileDiff> = changes
                            .into_iter()
                            .map(|c| {
                                build_file_diff(FileDiffData {
                                    path: c.path.to_string_lossy().into_owned(),
                                    old_content: Some("old\n".to_owned()),
                                    new_content: Some("new\n".to_owned()),
                                    is_binary: false,
                                })
                            })
                            .collect();
                        Ok(RpcResponse::Bytes(encode_payload(&diffs).unwrap()))
                    }
                    RpcRequest::StageFile { relative_path, .. } => {
                        self.staged.lock().unwrap().push(relative_path);
                        Ok(RpcResponse::Unit)
                    }
                    RpcRequest::Commit { message, .. } => {
                        self.commits.lock().unwrap().push(message);
                        Ok(RpcResponse::Unit)
                    }
                    other => panic!("unexpected RPC request: {other:?}"),
                };
                Ok(ResponseEnvelope {
                    id: envelope.id,
                    result,
                })
            }
        }

        let transport = Arc::new(AsyncLoopback {
            staged: Mutex::new(Vec::new()),
            commits: Mutex::new(Vec::new()),
        });
        let client = RemoteClient::new(transport.clone());
        let origin = RepoOrigin::Plugin {
            kind: "remote_ssh".to_owned(),
            connection_key: "ssh://dev@example.com".to_owned(),
            display_name: Some("SSH · dev@example.com".to_owned()),
            payload: r#"{"destination":"dev@example.com"}"#.to_owned(),
        };
        let bundle = Rc::new(RemoteAsyncGitService::new(
            origin.clone(),
            client.clone(),
            GitBackendCapabilities::remote_basic(false),
        ))
        .into_bundle();
        assert_eq!(bundle.origin, origin);

        futures::executor::block_on(async {
            let resolved = bundle
                .read
                .resolve_repository_target(PathBuf::from("/srv/repo"))
                .await
                .unwrap();
            assert_eq!(resolved.root_work_dir, PathBuf::from("/srv/repo"));

            let ctx = bundle
                .read
                .open_repo_context(PathBuf::from("/srv/repo"))
                .await
                .unwrap();
            let (snapshot, _) = bundle
                .read
                .load_snapshot_with_parents(ctx.work_dir.clone(), Vec::new())
                .await
                .unwrap();
            assert_eq!(snapshot.branch, "main");
            assert_eq!(snapshot.changes.len(), 1);
            assert_eq!(snapshot.remotes.len(), 1);
            assert_eq!(snapshot.remotes[0].name, "origin");
            let head = snapshot.head.expect("parsed head oid");

            let history = bundle
                .read
                .load_history_first_page_fast(ctx.clone(), head, 50, HistoryVisibility::default())
                .await
                .unwrap();
            assert_eq!(history.commits.len(), 1);
            assert_eq!(history.commits[0].subject.as_str(), "feat: async adapter");
            assert_eq!(
                history.commits[0].refs.as_slice(),
                &[
                    "HEAD -> main".to_owned(),
                    "origin/main".to_owned(),
                    "tag: v1.0.0".to_owned(),
                ]
            );

            let diffs = bundle
                .read
                .load_worktree_file_diffs(ctx.clone(), snapshot.changes.clone(), false)
                .await
                .unwrap();
            assert_eq!(diffs.len(), 1);
            assert_eq!(diffs[0].added, 1);
            assert_eq!(diffs[0].removed, 1);

            bundle
                .write
                .stage_file(ctx.clone(), PathBuf::from("src/lib.rs"))
                .await
                .unwrap();
            assert_eq!(*transport.staged.lock().unwrap(), vec!["src/lib.rs"]);

            bundle
                .write
                .commit(ctx.clone(), "feat: ok".to_owned(), false, false)
                .await
                .unwrap();
            assert_eq!(*transport.commits.lock().unwrap(), vec!["feat: ok"]);

            let readonly_bundle = Rc::new(RemoteAsyncGitService::new(
                RepoOrigin::RemoteWeb {
                    endpoint: "https://example.com".to_owned(),
                },
                client,
                GitBackendCapabilities::remote_basic(true),
            ))
            .into_bundle();
            let err = readonly_bundle
                .write
                .stage_file(ctx, PathBuf::from("src/lib.rs"))
                .await
                .unwrap_err();
            assert!(matches!(err, BackendError::Unsupported(_)));
        });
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
        assert!(args.contains(&"--".to_owned()));
        assert!(args.iter().any(|a| a.contains("proxy --socket")));
    }

    #[test]
    fn parse_oid_hex_str_validates_40_hex_chars() {
        let valid = "0123456789abcdef0123456789abcdef01234567";
        let parsed = parse_oid_hex_str(valid).expect("valid 40-char sha1");
        assert_eq!(parsed[0], 0x01);
        assert_eq!(parsed[19], 0x67);
        assert!(parse_oid_hex_str("short").is_none());
        assert!(parse_oid_hex_str("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz").is_none());
    }

    #[test]
    fn build_repo_badge_status_summarizes_dirty_counts_and_ahead_behind() {
        use githunk_core::{ChangeKind, FileChange, RefInfo, RefKind};

        let refs = vec![RefInfo {
            name: "main".to_owned(),
            full_name: "refs/heads/main".to_owned(),
            kind: RefKind::LocalBranch,
            target_oid: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            is_head: true,
            upstream: Some("origin/main".to_owned()),
            ahead: 2,
            behind: 1,
        }];
        let changes = vec![
            FileChange {
                path: PathBuf::from("a.rs"),
                old_path: None,
                staged: Some(ChangeKind::Modified),
                unstaged: None,
            },
            FileChange {
                path: PathBuf::from("b.rs"),
                old_path: None,
                staged: None,
                unstaged: Some(ChangeKind::Untracked),
            },
        ];
        let ctx = RepoContext {
            work_dir: PathBuf::from("/tmp/repo"),
            git_dir: PathBuf::from("/tmp/repo/.git"),
            common_dir: PathBuf::from("/tmp/repo/.git"),
            parent_stack: Vec::new(),
        };
        let badge = build_repo_badge_status(
            &ctx,
            Some("0123456789abcdef0123456789abcdef01234567"),
            &refs,
            &changes,
        );
        assert_eq!(badge.branch.as_deref(), Some("main"));
        assert_eq!(badge.ahead, 2);
        assert_eq!(badge.behind, 1);
        assert_eq!(badge.staged, 1);
        assert_eq!(badge.untracked, 1);
    }
}

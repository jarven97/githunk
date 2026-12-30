#![cfg(not(target_family = "wasm"))]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use githunk_backend::{AsyncDeliveryRunner, BackendRouter, GitBackendCapabilities};
use githunk_core::{
    ChangeKind, FileChange, LocalRefsSnapshot, RemoteAndTagRefsSnapshot, RepoBadgeStatus,
    RepoContext, RepoOrigin, RepoSnapshot, RepoTargetKind, ResolvedRepoTarget,
    SnapshotRefreshTimings, compute_snapshot_refs_fingerprint, sidebar_fingerprint,
};
use githunk_git_core::GitCli;
use githunk_local_backend::LocalAsyncGitService;
use githunk_platform::{AppHost, HostCapabilities, PlatformError};
use githunk_remote_client::proto::messages::{
    WireCommitHistory, WireCommitInfo, WireCommitSummary, WireFileDiffData, WireRefInfo,
    WireRefKind, WireWorktreeInfo,
};
use githunk_remote_client::proto::{
    MAX_FRAME_SIZE, MAX_IN_FLIGHT, PROTOCOL_VERSION, RequestEnvelope, ResponseEnvelope, RpcRequest,
    RpcResponse, WireChangeKind, WireFileChange, WireRepoContext, decode_payload, encode_payload,
};
use githunk_remote_client::{
    RemoteAsyncGitService, RemoteClient, RpcTransport, ServerCapabilities,
};
use githunk_ui::AppTabId;
use githunk_ui::ui::status_bar::{RemoteConnectionBadge, RemoteStatusKind};
use githunk_workbench::AppShell;
use githunk_workbench::shell::{AppBootstrapPaths, StartupConfig};

static NEXT_REPO: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Default)]
struct TestDesktopAppHost;

impl AppHost for TestDesktopAppHost {
    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities::desktop()
    }

    fn normalize_path(&self, path: &Path) -> PathBuf {
        githunk_platform::canonicalize_path(path).unwrap_or_else(|_| path.to_path_buf())
    }

    fn path_exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn read_workspace_file(&self, root: &Path, rel_path: &Path) -> Result<Vec<u8>, PlatformError> {
        githunk_platform::read_workspace_file_native(root, rel_path)
    }

    fn write_workspace_file(
        &self,
        root: &Path,
        rel_path: &Path,
        contents: &[u8],
    ) -> Result<(), PlatformError> {
        githunk_platform::write_workspace_file_native(root, rel_path, contents)
    }
}

struct TestRepo {
    path: PathBuf,
}

impl Drop for TestRepo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn run_git(path: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(path)
        .args(args)
        .output()
        .expect("spawn git");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn test_repo() -> TestRepo {
    let id = NEXT_REPO.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "githunk-remote-ssh-test-{}-{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("create test repo dir");
    run_git(&path, &["init", "-b", "main"]);
    run_git(&path, &["config", "user.name", "Test User"]);
    run_git(&path, &["config", "user.email", "test@example.com"]);
    fs::write(path.join("README.md"), "# Test\n").expect("write README");
    run_git(&path, &["add", "README.md"]);
    run_git(&path, &["commit", "-m", "initial commit"]);
    TestRepo { path }
}

fn with_app<R>(cx: &mut gpui_kit::VisualTestContext, read: impl FnOnce(&gpui_kit::App) -> R) -> R {
    cx.update(|_, cx| read(cx))
}

#[gpui_kit::test]
fn mixed_local_and_remote_ssh_tabs_coexist_with_same_path_and_independent_routing(
    cx: &mut gpui_kit::TestAppContext,
) {
    struct MockSshRpcTransport {
        stage_calls: Arc<AtomicUsize>,
        commit_calls: Arc<AtomicUsize>,
        staged: Arc<AtomicBool>,
    }

    impl MockSshRpcTransport {
        fn mock_changes(&self) -> Vec<FileChange> {
            let is_staged = self.staged.load(Ordering::SeqCst);
            vec![FileChange {
                path: PathBuf::from("remote.txt"),
                old_path: None,
                staged: is_staged.then_some(ChangeKind::Modified),
                unstaged: (!is_staged).then_some(ChangeKind::Modified),
            }]
        }

        fn make_snapshot(&self, path: &str) -> RepoSnapshot {
            let head_oid = [0x11u8; 20];
            let mut snapshot = RepoSnapshot {
                context: RepoContext {
                    work_dir: PathBuf::from(path),
                    git_dir: PathBuf::from(format!("{path}/.git")),
                    common_dir: PathBuf::from(format!("{path}/.git")),
                    parent_stack: Vec::new(),
                },
                branch: "ssh-main".to_owned(),
                head: Some(head_oid),
                merge_head: None,
                cherry_pick_head: None,
                revert_head: None,
                rebase_in_progress: false,
                bisect_in_progress: false,
                branches: vec![Arc::from("ssh-main")],
                remote_branches: Vec::new(),
                tags: Vec::new(),
                branch_tips: vec![(Arc::from("ssh-main"), head_oid)],
                branch_tip_times: Vec::new(),
                tag_tips: Vec::new(),
                branch_upstreams: Vec::new(),
                remotes: Vec::new(),
                remote_url: None,
                refs_fingerprint: 0,
                sidebar_fingerprint: 0,
                remote_and_tag_refs_stamp: None,
                stashes: Vec::new(),
                worktrees: Vec::new(),
                submodules: Vec::new(),
                initialized_submodules: Vec::new(),
                changes: self.mock_changes(),
            };
            snapshot.refs_fingerprint = compute_snapshot_refs_fingerprint(&snapshot);
            snapshot.sidebar_fingerprint = sidebar_fingerprint(&snapshot);
            snapshot
        }
    }

    impl RpcTransport for MockSshRpcTransport {
        fn call(
            &self,
            envelope: RequestEnvelope,
        ) -> Result<ResponseEnvelope, githunk_backend::BackendError> {
            let head_oid = "1111111111111111111111111111111111111111".to_owned();
            let head_bytes = [0x11u8; 20];
            let result = match envelope.request {
                RpcRequest::OpenRepo { path } => RpcResponse::RepoOpened(WireRepoContext {
                    git_dir: format!("{path}/.git"),
                    common_dir: format!("{path}/.git"),
                    work_dir: path,
                    parent_stack: Vec::new(),
                }),
                RpcRequest::ResolveRepoTarget { path } => {
                    let resolved = ResolvedRepoTarget {
                        root_work_dir: PathBuf::from(&path),
                        active_worktree: PathBuf::from(&path),
                        parent_stack: Vec::new(),
                        common_dir: PathBuf::from(format!("{path}/.git")),
                        kind: RepoTargetKind::MainWorktree,
                    };
                    RpcResponse::Bytes(encode_payload(&resolved).expect("encode resolved"))
                }
                RpcRequest::LoadSnapshotHeadOnly { path } => {
                    let snapshot = self.make_snapshot(&path);
                    RpcResponse::Bytes(encode_payload(&snapshot).expect("encode snapshot"))
                }
                RpcRequest::LoadLocalRefs { .. } => {
                    let refs = LocalRefsSnapshot {
                        branches: vec![Arc::from("ssh-main")],
                        branch_tips: vec![(Arc::from("ssh-main"), head_bytes)],
                        branch_tip_times: Vec::new(),
                        branch_upstreams: Vec::new(),
                    };
                    RpcResponse::Bytes(encode_payload(&refs).expect("encode local refs"))
                }
                RpcRequest::LoadRemoteAndTagRefs { .. } => {
                    let refs = RemoteAndTagRefsSnapshot::default();
                    RpcResponse::Bytes(encode_payload(&refs).expect("encode remote refs"))
                }
                RpcRequest::LoadWorkingTreeSnapshot { snapshot_bytes, .. } => {
                    let mut snapshot: RepoSnapshot =
                        decode_payload(&snapshot_bytes).expect("decode snapshot");
                    snapshot.changes = self.mock_changes();
                    RpcResponse::Bytes(encode_payload(&snapshot).expect("encode snapshot"))
                }
                RpcRequest::RefreshSnapshotScoped { previous_bytes, .. } => {
                    let mut snapshot: RepoSnapshot =
                        decode_payload(&previous_bytes).expect("decode snapshot");
                    snapshot.changes = self.mock_changes();
                    RpcResponse::Bytes(
                        encode_payload(&(snapshot, SnapshotRefreshTimings::default()))
                            .expect("encode refresh"),
                    )
                }
                RpcRequest::LoadSnapshotWithParents { path, .. } => {
                    let snapshot = self.make_snapshot(&path);
                    RpcResponse::Bytes(
                        encode_payload(&(snapshot, SnapshotRefreshTimings::default()))
                            .expect("encode snapshot with parents"),
                    )
                }
                RpcRequest::LoadHistory { .. } => RpcResponse::CommitHistory(WireCommitHistory {
                    head: Some(head_bytes),
                    commits: vec![WireCommitInfo {
                        oid: head_bytes,
                        parents: Vec::new(),
                        author_name: "Remote Dev".to_owned(),
                        author_email: "remote@example.com".to_owned(),
                        authored_at: "2023-11-14T22:13:20+00:00".to_owned(),
                        subject: "ssh initial commit".to_owned(),
                        refs: vec!["HEAD -> ssh-main".to_owned()],
                    }],
                    truncated: false,
                }),
                RpcRequest::GitMetadataStamp { .. }
                | RpcRequest::GitIndexAndMetadataStamp { .. } => RpcResponse::OptionalU64(Some(1)),
                RpcRequest::LoadCommitTemplate { .. }
                | RpcRequest::LoadMergeMessage { .. }
                | RpcRequest::HeadCommitMessage { .. } => RpcResponse::OptionalText(None),
                RpcRequest::InspectRepoBadgeStatus { .. } => RpcResponse::Bytes(
                    encode_payload(&RepoBadgeStatus::default()).expect("encode badge status"),
                ),
                RpcRequest::HeadHex { .. } => RpcResponse::HeadHex(Some(head_oid)),
                RpcRequest::ListRefs { .. } => RpcResponse::Refs(vec![WireRefInfo {
                    name: "ssh-main".to_owned(),
                    full_name: "refs/heads/ssh-main".to_owned(),
                    kind: WireRefKind::LocalBranch,
                    target_oid: head_oid,
                    is_head: true,
                    upstream: None,
                    ahead: 0,
                    behind: 0,
                }]),
                RpcRequest::ListStashes { .. } => RpcResponse::Stashes(Vec::new()),
                RpcRequest::ListWorktrees { repo_path } => {
                    RpcResponse::Worktrees(vec![WireWorktreeInfo {
                        path: repo_path,
                        branch: Some("ssh-main".to_owned()),
                        head_oid: Some(head_oid),
                        is_main: true,
                    }])
                }
                RpcRequest::ListSubmodules { .. } => RpcResponse::Submodules(Vec::new()),
                RpcRequest::ListChanges { .. } => {
                    let is_staged = self.staged.load(Ordering::SeqCst);
                    RpcResponse::Changes(vec![WireFileChange {
                        path: "remote.txt".to_owned(),
                        old_path: None,
                        staged: is_staged.then_some(WireChangeKind::Modified),
                        unstaged: (!is_staged).then_some(WireChangeKind::Modified),
                    }])
                }
                RpcRequest::ListCommits { .. } => RpcResponse::Commits(vec![WireCommitSummary {
                    oid: head_oid,
                    parents: Vec::new(),
                    author_name: "Remote Dev".to_owned(),
                    author_email: "remote@example.com".to_owned(),
                    timestamp: 1_700_000_000,
                    subject: "ssh initial commit".to_owned(),
                    body: String::new(),
                }]),
                RpcRequest::FileDiff { relative_path, .. } => {
                    RpcResponse::FileDiff(WireFileDiffData {
                        path: relative_path,
                        old_content: Some("old\n".to_owned()),
                        new_content: Some("new\n".to_owned()),
                        is_binary: false,
                    })
                }
                RpcRequest::StageFile { .. } => {
                    self.stage_calls.fetch_add(1, Ordering::SeqCst);
                    self.staged.store(true, Ordering::SeqCst);
                    RpcResponse::Unit
                }
                RpcRequest::Commit { .. } | RpcRequest::CommitWithOptions { .. } => {
                    self.commit_calls.fetch_add(1, Ordering::SeqCst);
                    RpcResponse::Unit
                }
                _ => RpcResponse::Unit,
            };
            Ok(ResponseEnvelope {
                id: envelope.id,
                result: Ok(result),
            })
        }
    }

    let local_repo = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let local_canonical = githunk_platform::canonicalize_path(&local_repo.path)
        .unwrap_or_else(|_| local_repo.path.clone());
    let rev_count = |dir: &Path| {
        let out = Command::new("git")
            .args(["-C", &dir.to_string_lossy(), "rev-list", "--count", "HEAD"])
            .output()
            .expect("git rev-list");
        assert!(out.status.success());
        String::from_utf8(out.stdout)
            .expect("rev-list utf8")
            .trim()
            .parse::<usize>()
            .expect("rev-list count")
    };
    let local_initial_rev_count = rev_count(&local_repo.path);

    let stage_calls = Arc::new(AtomicUsize::new(0));
    let commit_calls = Arc::new(AtomicUsize::new(0));
    let staged = Arc::new(AtomicBool::new(false));

    let ssh_origin = githunk_plugin_remote_api::SshOriginSpec {
        destination: "dev@buildbox".to_owned(),
        port: None,
        remote_binary: None,
        remote_socket: None,
        identity_file: None,
    }
    .to_origin();

    let build_services = |bg: gpui_kit::BackgroundExecutor,
                          stage_calls: Arc<AtomicUsize>,
                          commit_calls: Arc<AtomicUsize>,
                          staged: Arc<AtomicBool>| {
        let runner: AsyncDeliveryRunner = Arc::new(move |deliver| {
            bg.spawn(async move {
                deliver();
            })
            .detach();
        });
        let local_service = Rc::new(LocalAsyncGitService::with_runner(
            GitCli::default(),
            Arc::clone(&runner),
        ));
        let connector: githunk_plugin_remote_ui::SshConnectorFn = Rc::new({
            let runner = Arc::clone(&runner);
            let stage_calls = Arc::clone(&stage_calls);
            let commit_calls = Arc::clone(&commit_calls);
            let staged = Arc::clone(&staged);
            move |origin, _on_close| {
                let origin = origin.clone();
                let runner = Arc::clone(&runner);
                let stage_calls = Arc::clone(&stage_calls);
                let commit_calls = Arc::clone(&commit_calls);
                let staged = Arc::clone(&staged);
                Box::pin(async move {
                    let transport = MockSshRpcTransport {
                        stage_calls,
                        commit_calls,
                        staged,
                    };
                    let client = RemoteClient::new(Arc::new(transport));
                    let bundle = Rc::new(RemoteAsyncGitService::with_runner(
                        origin,
                        client,
                        GitBackendCapabilities::remote_basic(false),
                        runner,
                    ))
                    .into_bundle();
                    let caps = ServerCapabilities {
                        protocol_version: PROTOCOL_VERSION,
                        server_version: "0.0.1-ssh-test".to_owned(),
                        read_only: false,
                        compression_zstd: false,
                        max_frame_size: MAX_FRAME_SIZE as u32,
                        max_in_flight: MAX_IN_FLIGHT as u32,
                    };
                    Ok((bundle, caps))
                })
            }
        });
        let router: Rc<dyn BackendRouter> = Rc::new(
            githunk_backend::CompositeBackendRouter::new(RepoOrigin::Local)
                .with_provider(Rc::new(githunk_backend::StaticOriginBackendProvider::new(
                    "local",
                    local_service.into_bundle(),
                    githunk_backend::OriginConnectionState::Local,
                )))
                .with_provider(Rc::new(
                    githunk_plugin_remote_ui::SshOriginBackendProvider::with_connector(connector),
                )),
        );
        let temp_base =
            std::env::temp_dir().join(format!("githunk-mixed-origin-test-{}", std::process::id()));
        let paths = AppBootstrapPaths {
            settings_path: None,
            keymap_path: None,
            workspaces_path: None,
        };
        let persistence = Rc::new(
            githunk_local_backend::local_stores::LocalFileAsyncPersistenceStore::with_runner(
                temp_base.join("settings.json"),
                temp_base.join("keymap.json"),
                temp_base.join("workspaces.json"),
                runner,
            ),
        );
        let services = githunk_backend::AppServices {
            router,
            persistence,
            activity: None,
            terminal: None,
        };
        (paths, services)
    };

    let (app, cx) = cx.add_window_view(|window, cx| {
        let (paths, services) = build_services(
            cx.background_executor().clone(),
            Arc::clone(&stage_calls),
            Arc::clone(&commit_calls),
            Arc::clone(&staged),
        );
        let host: Arc<dyn AppHost> = Arc::new(TestDesktopAppHost);
        AppShell::new_with_services(
            StartupConfig {
                settings: githunk_ui::settings::AppSettings::default(),
                workspaces: githunk_core::WorkspaceStore::default(),
                keymap: githunk_ui::keymap::KeymapStore::default(),
            },
            paths,
            services,
            host,
            githunk_ui::ShellPlatformCallbacks::default(),
            window,
            cx,
        )
    });

    // Open both Local and Remote SSH tabs pointing at the exact same filesystem PathBuf.
    app.update(cx, |app, cx| {
        app.tab_state.warm_inactive_repo_budget = 4;
        app.open_repository_for_origin(RepoOrigin::Local, local_canonical.clone(), true, cx);
        app.open_repository_for_origin(ssh_origin.clone(), local_canonical.clone(), true, cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    let (local_idx, ssh_idx, saved_workspaces) = with_app(cx, |cx| {
        let app_ref = app.read(cx);
        let repo_tabs: Vec<_> = app_ref.repository_tabs().collect();
        assert_eq!(
            repo_tabs.len(),
            2,
            "local and SSH tabs sharing the same path must not deduplicate each other"
        );
        let local_tab = repo_tabs
            .iter()
            .find(|t| t.read(cx).origin == RepoOrigin::Local)
            .expect("local tab");
        let ssh_tab = repo_tabs
            .iter()
            .find(|t| t.read(cx).origin == ssh_origin)
            .expect("ssh tab");
        assert_eq!(local_tab.read(cx).root_repo_path, local_canonical);
        assert_eq!(ssh_tab.read(cx).root_repo_path, local_canonical);
        let ssh_snap = ssh_tab
            .read(cx)
            .snapshot
            .as_ref()
            .expect("ssh snapshot loaded");
        assert_eq!(ssh_snap.branch, "ssh-main");
        assert_eq!(
            app_ref.remote_connection_badge,
            Some(RemoteConnectionBadge {
                kind: RemoteStatusKind::Connected,
                label: "SSH · dev@buildbox".into(),
                detail: Some("0.0.1-ssh-test".into()),
            })
        );
        assert_eq!(app_ref.tab_state.workspaces.repositories().len(), 2);

        let local_idx = app_ref
            .app_tab_index(AppTabId::Repository(local_tab.read(cx).id))
            .expect("local tab index");
        let ssh_idx = app_ref
            .app_tab_index(AppTabId::Repository(ssh_tab.read(cx).id))
            .expect("ssh tab index");
        (local_idx, ssh_idx, app_ref.tab_state.workspaces.clone())
    });

    // Switching between Local and SSH tabs updates StatusBar connection badge.
    app.update(cx, |app, cx| app.activate_app_tab(local_idx, cx));
    with_app(cx, |cx| {
        assert_eq!(app.read(cx).remote_connection_badge, None);
    });
    app.update(cx, |app, cx| app.activate_app_tab(ssh_idx, cx));
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx).remote_connection_badge,
            Some(RemoteConnectionBadge {
                kind: RemoteStatusKind::Connected,
                label: "SSH · dev@buildbox".into(),
                detail: Some("0.0.1-ssh-test".into()),
            })
        );
    });

    // Stage and commit on the SSH tab routes strictly to SSH RPC transport.
    app.update(cx, |app, cx| {
        app.stage_path(PathBuf::from("remote.txt"), false, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.apply_commit_inputs(
                "remote ssh commit".to_owned(),
                String::new(),
                false,
                window,
                cx,
            );
        });
    });
    app.update(cx, |app, cx| app.commit_active(cx));
    cx.run_until_parked();

    assert!(
        stage_calls.load(Ordering::SeqCst) >= 1,
        "staging on SSH tab should route through MockSshRpcTransport"
    );
    assert_eq!(
        commit_calls.load(Ordering::SeqCst),
        1,
        "committing on SSH tab should route through MockSshRpcTransport"
    );
    let local_after_rev_count = rev_count(&local_repo.path);
    assert_eq!(
        local_after_rev_count, local_initial_rev_count,
        "SSH commit must not touch the local repository at the same path"
    );

    // Session restore preserves remote SSH entries even when their path does not exist locally.
    let mut restore_store = saved_workspaces;
    let nonexistent_remote = PathBuf::from("/srv/nonexistent-remote-repo");
    let remote_only_id = restore_store.record_repository_with_origin(
        ssh_origin.clone(),
        &nonexistent_remote,
        None,
        |p| p.to_path_buf(),
    );
    let mut restored_tab_ids = restore_store.tabs().to_vec();
    restored_tab_ids.push(remote_only_id);
    restore_store.set_session_tabs(restored_tab_ids.clone(), Some(restored_tab_ids[0].clone()));

    let (restored_app, restore_cx) = cx.add_window_view(|window, cx| {
        let (paths, services) = build_services(
            cx.background_executor().clone(),
            Arc::clone(&stage_calls),
            Arc::clone(&commit_calls),
            Arc::clone(&staged),
        );
        let host: Arc<dyn AppHost> = Arc::new(TestDesktopAppHost);
        AppShell::new_with_services(
            StartupConfig {
                settings: githunk_ui::settings::AppSettings::default(),
                workspaces: restore_store,
                keymap: githunk_ui::keymap::KeymapStore::default(),
            },
            paths,
            services,
            host,
            githunk_ui::ShellPlatformCallbacks::default(),
            window,
            cx,
        )
    });
    restored_app.update(restore_cx, |app, cx| {
        app.restore_repositories(cx);
    });
    restore_cx.run_until_parked();
    restore_cx.run_until_parked();
    with_app(restore_cx, |cx| {
        let restored_remote_only = restored_app.read(cx).repository_tabs().any(|tab| {
            let t = tab.read(cx);
            t.origin == ssh_origin && t.root_repo_path == nonexistent_remote
        });
        assert!(
            restored_remote_only,
            "restore_repositories must preserve non-local remote SSH paths without local exists() pruning"
        );
    });
    let _ = fs::remove_dir_all(
        std::env::temp_dir().join(format!("githunk-mixed-origin-test-{}", std::process::id())),
    );
}

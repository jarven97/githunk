use super::*;

#[test]
fn command_palette_displays_https_url_and_origin_for_remote_recent_repositories() {
    let _locale_guard = crate::lock_locale_for_test();
    rust_i18n::set_locale("en");
    let virtual_origin = githunk_core::RepoOrigin::Virtual {
        provider_id: "forge-vfs".into(),
        locator: "github/github.com/jarven97/githunk".into(),
        display_name: Some("GitHub".into()),
    };
    let ssh_origin = githunk_core::RepoOrigin::RemoteSsh {
        destination: "dev@box".into(),
        port: None,
        remote_binary: None,
        remote_socket: None,
        identity_file: None,
    };
    let virtual_path = PathBuf::from("/github.com/jarven97/githunk");
    let shared_path = PathBuf::from("/srv/app");
    let gh_url = "https://github.com/jarven97/githunk";

    let mut snapshot = sample_snapshot();
    snapshot.recent_repositories = vec![
        CommandPaletteRecentRepository {
            origin: virtual_origin.clone(),
            path: virtual_path.clone(),
            display_name: None,
            display_path: Some(gh_url.into()),
            icon_path: Some("icons/github.svg".into()),
        },
        CommandPaletteRecentRepository {
            origin: ssh_origin.clone(),
            path: shared_path.clone(),
            display_name: None,
            display_path: None,
            icon_path: None,
        },
        CommandPaletteRecentRepository {
            origin: githunk_core::RepoOrigin::Local,
            path: shared_path.clone(),
            display_name: None,
            display_path: None,
            icon_path: None,
        },
    ];
    let catalog = CommandPaletteCatalog::build(&snapshot);

    let gh_results = catalog.filter(&format!("> {gh_url}"));
    let gh_row = gh_results.first_enabled_row().expect("forge recent row");
    assert_eq!(gh_results.detail_at_row(gh_row), Some(gh_url));
    assert_eq!(
        gh_results.icon_path_at_row(gh_row),
        Some("icons/github.svg")
    );
    assert_eq!(
        gh_results.action_at_row(gh_row),
        Some(CommandPaletteAction::OpenRecentRepository {
            origin: virtual_origin.clone(),
            path: virtual_path,
        })
    );

    let ssh_results = catalog.filter("> dev@box");
    let ssh_row = ssh_results.first_enabled_row().expect("ssh recent row");
    assert_eq!(
        ssh_results.detail_at_row(ssh_row),
        Some("SSH · dev@box · /srv/app")
    );
    assert_eq!(
        ssh_results.action_at_row(ssh_row),
        Some(CommandPaletteAction::OpenRecentRepository {
            origin: ssh_origin.clone(),
            path: shared_path.clone(),
        })
    );

    let local_key = CommandPaletteAction::OpenRecentRepository {
        origin: githunk_core::RepoOrigin::Local,
        path: shared_path.clone(),
    }
    .mru_key();
    let ssh_key = CommandPaletteAction::OpenRecentRepository {
        origin: ssh_origin,
        path: shared_path,
    }
    .mru_key();
    assert_eq!(local_key, "recent_repo:/srv/app");
    assert_eq!(ssh_key, "recent_repo:ssh://dev@box:/srv/app");
    assert_ne!(local_key, ssh_key);
}

#[gpui_kit::test]
fn command_palette_opens_already_added_remote_repository_with_origin(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::plugin::{OriginExtension, PluginError, PluginRegistrar, WorkbenchPlugin};
    use githunk_backend::{
        AsyncRepoReadService, BackendError, BoxFuture, GitBackendCapabilities,
        NoopRepoWatchService, OriginBackendProvider, OriginConnectionState, RepoServiceBundle,
        UnsupportedAdvancedService,
    };
    use githunk_core::{RepoContext, RepoOrigin, RepoSnapshot, RepoTargetKind, ResolvedRepoTarget};
    use githunk_demo_backend::DemoAsyncGitService;
    use std::cell::RefCell;
    use std::rc::Rc;

    struct VirtualPathReadService {
        inner: Rc<DemoAsyncGitService>,
        path: PathBuf,
    }

    impl AsyncRepoReadService for VirtualPathReadService {
        fn resolve_repository_target(
            &self,
            _path: PathBuf,
        ) -> BoxFuture<'_, Result<ResolvedRepoTarget, BackendError>> {
            let root = self.path.clone();
            Box::pin(async move {
                Ok(ResolvedRepoTarget {
                    kind: RepoTargetKind::MainWorktree,
                    root_work_dir: root.clone(),
                    active_worktree: root.clone(),
                    common_dir: root.join(".git"),
                    parent_stack: Vec::new(),
                })
            })
        }

        fn open_repo_context(
            &self,
            _path: PathBuf,
        ) -> BoxFuture<'_, Result<RepoContext, BackendError>> {
            let root = self.path.clone();
            Box::pin(async move {
                Ok(RepoContext {
                    work_dir: root.clone(),
                    git_dir: root.join(".git"),
                    common_dir: root.join(".git"),
                    parent_stack: Vec::new(),
                })
            })
        }

        fn load_snapshot_head_only(
            &self,
            _path: PathBuf,
        ) -> BoxFuture<'_, Result<RepoSnapshot, BackendError>> {
            let inner = Rc::clone(&self.inner);
            let root = self.path.clone();
            Box::pin(async move {
                let mut snap = inner.load_snapshot_head_only(root.clone()).await?;
                snap.context = RepoContext {
                    work_dir: root.clone(),
                    git_dir: root.join(".git"),
                    common_dir: root.join(".git"),
                    parent_stack: Vec::new(),
                };
                Ok(snap)
            })
        }
    }

    struct StubVirtualBackend {
        target_origin: RepoOrigin,
        connected: RefCell<Option<Rc<RepoServiceBundle>>>,
    }

    impl OriginBackendProvider for StubVirtualBackend {
        fn id(&self) -> &'static str {
            "forge-vfs-test"
        }

        fn supports(&self, origin: &RepoOrigin) -> bool {
            origin == &self.target_origin
        }

        fn resolve(&self, origin: &RepoOrigin) -> Option<Rc<RepoServiceBundle>> {
            (origin == &self.target_origin)
                .then(|| self.connected.borrow().clone())
                .flatten()
        }

        fn connect(
            &self,
            origin: RepoOrigin,
        ) -> BoxFuture<'_, Result<Rc<RepoServiceBundle>, BackendError>> {
            let demo = Rc::new(DemoAsyncGitService::new());
            let demo_bundle = Rc::clone(&demo).into_bundle();
            let bundle = Rc::new(RepoServiceBundle {
                origin,
                capabilities: GitBackendCapabilities::remote_basic(false),
                read: Rc::new(VirtualPathReadService {
                    inner: demo,
                    path: PathBuf::from("/github.com/acme/demo"),
                }),
                write: Rc::clone(&demo_bundle.write),
                advanced: Rc::new(UnsupportedAdvancedService),
                watch: Rc::new(NoopRepoWatchService),
            });
            *self.connected.borrow_mut() = Some(Rc::clone(&bundle));
            Box::pin(async move { Ok(bundle) })
        }

        fn connection_state(&self, origin: &RepoOrigin) -> OriginConnectionState {
            if self.resolve(origin).is_some() {
                OriginConnectionState::Connected {
                    server_version: "test".into(),
                    read_only: false,
                }
            } else {
                OriginConnectionState::Disconnected
            }
        }
    }

    struct StubVirtualOriginExt {
        origin: RepoOrigin,
        url: String,
    }

    impl OriginExtension for StubVirtualOriginExt {
        fn origin_backend(&self) -> Option<Rc<dyn OriginBackendProvider>> {
            Some(Rc::new(StubVirtualBackend {
                target_origin: self.origin.clone(),
                connected: RefCell::new(None),
            }))
        }

        fn origin_display_path(&self, origin: &RepoOrigin) -> Option<String> {
            (origin == &self.origin).then(|| self.url.clone())
        }

        fn origin_tab_icon(&self, origin: &RepoOrigin) -> Option<(String, Option<String>)> {
            (origin == &self.origin).then(|| {
                (
                    "icons/github.svg".to_owned(),
                    Some("GitHub (github.com)".to_owned()),
                )
            })
        }
    }

    struct StubVirtualPlugin {
        origin: RepoOrigin,
        url: String,
    }

    impl WorkbenchPlugin for StubVirtualPlugin {
        fn id(&self) -> &'static str {
            "test.virtual.origin"
        }

        fn display_name(&self) -> String {
            "Test Virtual Origin".into()
        }

        fn on_mount(
            &self,
            registrar: &mut PluginRegistrar<'_>,
            _cx: &mut gpui_kit::App,
        ) -> Result<(), PluginError> {
            registrar.register_origin_extension(Rc::new(StubVirtualOriginExt {
                origin: self.origin.clone(),
                url: self.url.clone(),
            }));
            Ok(())
        }
    }

    let virtual_origin = RepoOrigin::Virtual {
        provider_id: "forge-vfs".into(),
        locator: "github/github.com/acme/demo".into(),
        display_name: Some("GitHub".into()),
    };
    let virtual_path = PathBuf::from("/github.com/acme/demo");
    let expected_url = "https://github.com/acme/demo".to_owned();

    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let (app, cx) = cx.add_window_view(|window, cx| {
        let router = Rc::new(githunk_backend::CompositeBackendRouter::new(
            RepoOrigin::Local,
        ));
        let services = githunk_backend::AppServices {
            router,
            persistence: Rc::new(githunk_backend::MemoryAsyncPersistenceStore::default()),
            activity: None,
            terminal: None,
        };
        let test_dir = std::env::temp_dir().join(format!(
            "githunk-cmd-palette-remote-test-{}",
            std::process::id()
        ));
        let paths = crate::shell::AppBootstrapPaths {
            activity_cache_dir: test_dir.join("activity"),
            reviews_dir: test_dir.join("reviews"),
            settings_path: None,
            keymap_path: None,
            workspaces_path: None,
        };
        let host: std::sync::Arc<dyn githunk_platform::AppHost> =
            std::sync::Arc::new(crate::platform_host::DesktopAppHost);
        crate::AppShell::new_with_services(
            crate::platform_host::load_startup_config(),
            paths,
            services,
            host,
            githunk_ui::ShellPlatformCallbacks::default(),
            window,
            cx,
        )
    });
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.plugins.register(Rc::new(StubVirtualPlugin {
                origin: virtual_origin.clone(),
                url: expected_url.clone(),
            }));
            app.mount_plugins(cx);

            // Seed two workspaces so `recent_workspace_groups` is also exercised.
            app.tab_state.workspaces.record_repository_with_origin(
                RepoOrigin::Local,
                Path::new("/tmp/local-ws-repo"),
                None,
                githunk_platform::normalize_lexical_path,
            );
            app.tab_state.workspaces.create_workspace_with_origin(
                RepoOrigin::Local,
                "Local".into(),
                crate::workspaces::WorkspaceColor::Blue,
                None,
                vec![PathBuf::from("/tmp/local-ws-repo")],
                githunk_platform::normalize_lexical_path,
            );
            let remote_id = app.tab_state.workspaces.record_repository_with_origin(
                virtual_origin.clone(),
                &virtual_path,
                None,
                githunk_platform::normalize_lexical_path,
            );
            let ws_id = app.tab_state.workspaces.create_workspace_with_origin(
                virtual_origin.clone(),
                "GitHub".into(),
                crate::workspaces::WorkspaceColor::Purple,
                None,
                vec![],
                githunk_platform::normalize_lexical_path,
            );
            app.tab_state.workspaces.assign_repo_id_to_named_workspace(
                &remote_id,
                "GitHub",
                crate::workspaces::WorkspaceColor::Purple,
            );
            assert!(!ws_id.is_empty());
        });
    });

    app.read_with(cx, |app, cx| {
        let snap = app.command_palette_snapshot(cx);
        let entry = snap
            .recent_repositories
            .iter()
            .find(|r| r.origin == virtual_origin && r.path == virtual_path)
            .expect("virtual repo in command palette snapshot");
        assert_eq!(entry.display_path.as_deref(), Some(expected_url.as_str()));
        assert_eq!(entry.icon_path.as_deref(), Some("icons/github.svg"));

        let gh_group = snap
            .recent_workspace_groups
            .iter()
            .find(|(name, _)| name == "GitHub")
            .expect("GitHub workspace group present");
        assert!(gh_group.1.iter().any(|r| {
            r.origin == virtual_origin
                && r.path == virtual_path
                && r.display_path.as_deref() == Some(expected_url.as_str())
        }));
    });

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.execute_command_palette_action(
                CommandPaletteAction::OpenRecentRepository {
                    origin: virtual_origin.clone(),
                    path: virtual_path.clone(),
                },
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();

    app.read_with(cx, |app, cx| {
        assert_eq!(app.tab_state.open_error, None);
        let tab = app.active_tab().expect("active virtual repo tab");
        let tab = tab.read(cx);
        assert_eq!(tab.origin, virtual_origin);
        assert_eq!(tab.active_worktree, virtual_path);
    });
}

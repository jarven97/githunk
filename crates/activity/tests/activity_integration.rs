#![cfg(not(target_family = "wasm"))]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use githunk_platform::{AppHost, HostCapabilities, PlatformError};
use githunk_ui::AppTabId;
use githunk_workbench::AppShell;
use githunk_workbench::shell::{ACTIVITY_VIEW_IDLE_TTL, AppBootstrapPaths, HubSection, StartupConfig};
use gpui_kit::component::Theme;
use gpui_kit::{AppContext as _, Entity, VisualTestContext};

static NEXT_REPO: AtomicU64 = AtomicU64::new(0);
static NEXT_APP_DIR: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Default)]
struct TestDesktopAppHost;

impl AppHost for TestDesktopAppHost {
    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities::desktop()
    }

    fn normalize_path(&self, path: &Path) -> PathBuf {
        fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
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
        "githunk-activity-test-{}-{id}",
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

fn new_test_activity_app(
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::Context<AppShell>,
) -> AppShell {
    let id = NEXT_APP_DIR.fetch_add(1, Ordering::Relaxed);
    let base = std::env::temp_dir().join(format!(
        "githunk-activity-app-test-{}-{id}",
        std::process::id()
    ));
    let paths = AppBootstrapPaths {
        settings_path: None,
        keymap_path: None,
        workspaces_path: None,
    };

    let bg = cx.background_executor().clone();
    let runner: githunk_backend::AsyncDeliveryRunner = Arc::new(move |deliver| {
        bg.spawn(async move {
            deliver();
        })
        .detach();
    });
    let local_git_service = Rc::new(githunk_local_backend::LocalAsyncGitService::with_runner(
        githunk_git_core::GitCli::default(),
        Arc::clone(&runner),
    ));
    let persistence_store: Rc<dyn githunk_backend::AsyncPersistenceStore> = Rc::new(
        githunk_local_backend::local_stores::LocalFileAsyncPersistenceStore::with_runner(
            base.join("settings.json"),
            base.join("keymap.json"),
            base.join("workspaces.json"),
            runner,
        ),
    );
    let activity: Option<Rc<dyn githunk_backend::AsyncActivityBackend>> =
        Some(local_git_service.activity_backend());
    let router: Rc<dyn githunk_backend::BackendRouter> = Rc::new(
        githunk_backend::CompositeBackendRouter::new(githunk_core::RepoOrigin::Local)
            .with_provider(Rc::new(githunk_backend::StaticOriginBackendProvider::new(
                "local",
                Rc::clone(&local_git_service).into_bundle(),
                githunk_backend::OriginConnectionState::Local,
            ))),
    );
    let services = githunk_backend::AppServices {
        router,
        persistence: persistence_store,
        activity,
        terminal: None,
    };
    let host: Arc<dyn AppHost> = Arc::new(TestDesktopAppHost);
    let mut app = AppShell::new_with_services(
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
    .with_plugin(Rc::new(
        githunk_activity::ActivityPlugin::new().with_cache_dir(base.join("activity-cache")),
    ));
    app.mount_plugins(cx);
    app
}

fn draw_frames(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

fn mount_empty(
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<AppShell>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (view, cx) = cx.add_window_view(new_test_activity_app);
    draw_frames(cx);
    (view, cx)
}

fn mount_repo_with_root<'a>(
    cx: &'a mut gpui_kit::TestAppContext,
    repo: &TestRepo,
) -> (Entity<AppShell>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let mut app_slot = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let app = cx.new(|cx| new_test_activity_app(window, cx));
        app_slot = Some(app.clone());
        gpui_kit::base::Root::new(app, window, cx)
    });
    let app = app_slot.expect("AppShell mounted inside Root");
    app.update(cx, |app, cx| {
        app.open_repository(repo.path.clone(), cx);
    });
    draw_frames(cx);
    (app, cx)
}

#[gpui_kit::test]
fn pet_activity_summary_refreshes_without_opening_activity_view(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let self_email = "githunk-pet-test@example.invalid";
    run_git(&repo.path, &["config", "user.email", self_email]);
    run_git(&repo.path, &["config", "user.name", "Pet Test"]);
    fs::write(repo.path.join("pet_commit.txt"), "today\n").unwrap();
    run_git(&repo.path, &["add", "pet_commit.txt"]);
    run_git(&repo.path, &["commit", "-m", "Commit today for pet"]);

    let (app, cx) = mount_repo_with_root(cx, &repo);
    cx.run_until_parked();

    app.update(cx, |app, cx| {
        let svc = app
            .plugins
            .services()
            .get::<githunk_shell_services::ActivityRuntimeServiceKey>()
            .expect("activity runtime service mounted");
        assert!(
            !svc.has_mounted_view(),
            "ActivityView must remain uncreated"
        );
        app.request_activity_summary(
            githunk_plugin_api::ActivitySummaryScope::AllRepositories,
            cx,
        );
    });
    cx.run_until_parked();

    app.read_with(cx, |app, _| {
        let svc = app
            .plugins
            .services()
            .get::<githunk_shell_services::ActivityRuntimeServiceKey>()
            .expect("activity runtime service mounted");
        assert!(!svc.has_mounted_view());
        assert!(
            svc.has_summary_cache(),
            "background activity scan should populate header cache without opening ActivityView"
        );
    });
}

#[test]
fn pet_activity_header_cache_skips_unchanged_repos_and_rescans_only_modified_repo() {
    let repo_a = test_repo();
    let repo_b = test_repo();
    let cli = githunk_git_core::GitCli::default();
    let backend = githunk_local_backend::LocalAsyncActivityBackend::new(cli);
    let prefs = githunk_activity::ActivityPreferences::default();

    let cache_dir = std::env::temp_dir().join(format!(
        "githunk-pet-hdr-cache-{}-{}",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    let open_paths = vec![repo_a.path.clone(), repo_b.path.clone()];
    let empty_cache = githunk_activity::summary_cache::ActivityHeaderCache::default();

    let (summary_1, cache_1, rescanned_1) = futures::executor::block_on(
        githunk_activity::summary_cache::scan_activity_summary_with_cache_async(
            &backend,
            Some(cache_dir.as_path()),
            &open_paths,
            &[],
            None,
            &prefs,
            &empty_cache,
        ),
    );
    assert_eq!(rescanned_1, 2, "initial scan must scan both repositories");
    assert_eq!(
        githunk_activity::cache::line_stats_cache_summary(&cache_dir).files,
        2,
        "initial scan should persist header cache files for both repositories"
    );

    let (summary_2, cache_2, rescanned_2) = futures::executor::block_on(
        githunk_activity::summary_cache::scan_activity_summary_with_cache_async(
            &backend,
            Some(cache_dir.as_path()),
            &open_paths,
            &[],
            None,
            &prefs,
            &cache_1,
        ),
    );
    assert_eq!(
        rescanned_2, 0,
        "unchanged repositories must reuse cached header scans without running git log"
    );
    assert_eq!(summary_2, summary_1);

    fs::write(repo_a.path.join("extra.txt"), "hello\n").unwrap();
    run_git(&repo_a.path, &["add", "extra.txt"]);
    run_git(&repo_a.path, &["commit", "-m", "New commit in A"]);

    let (summary_3, _cache_3, rescanned_3) = futures::executor::block_on(
        githunk_activity::summary_cache::scan_activity_summary_with_cache_async(
            &backend,
            Some(cache_dir.as_path()),
            &open_paths,
            &[],
            None,
            &prefs,
            &cache_2,
        ),
    );
    assert_eq!(
        rescanned_3, 1,
        "only the repository whose refs changed should be rescanned"
    );
    let total = |s: &githunk_plugin_api::ActivitySummarySnapshot| -> u32 {
        s.days.iter().map(|day| day.commits).sum()
    };
    assert_eq!(
        total(&summary_3),
        total(&summary_1) + 1,
        "updated summary must include the new commit from repo_a"
    );

    let (summary_cold, _cache_cold, _) = futures::executor::block_on(
        githunk_activity::summary_cache::scan_activity_summary_with_cache_async(
            &backend,
            Some(cache_dir.as_path()),
            &open_paths,
            &[],
            None,
            &prefs,
            &empty_cache,
        ),
    );
    assert_eq!(summary_cold, summary_3);

    let _ = fs::remove_dir_all(&cache_dir);
}

#[gpui_kit::test]
fn activity_host_callbacks_do_not_reentrantly_update_githunk(cx: &mut gpui_kit::TestAppContext) {
    let (app, cx) = mount_empty(cx);

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.tab_state.hub_section =
                HubSection::Plugin(githunk_shell_services::ACTIVITY_PLUGIN_ID);
            let svc = app
                .ensure_activity_configured(cx)
                .expect("activity runtime service");
            svc.select_dimension(
                githunk_shell_services::ActivityDimension::Author,
                window,
                cx,
            );
            cx.notify();
        });
    });

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let svc = app
                .ensure_activity_configured(cx)
                .expect("activity runtime service");
            svc.set_sidebar_collapsed(true, window, cx);
        });
    });

    app.read_with(cx, |app, _| {
        assert_eq!(
            app.plugins
                .settings_store()
                .get(
                    githunk_shell_services::ACTIVITY_PLUGIN_ID,
                    "sidebar_collapsed",
                )
                .and_then(|v| v.as_bool()),
            Some(true)
        );
    });

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_activity(
                Some(githunk_shell_services::ActivityLaunchTarget::AllRepositories),
                window,
                cx,
            );
        });
    });

    app.update(cx, |app, cx| {
        app.plugins.settings_store().set(
            githunk_shell_services::ACTIVITY_PLUGIN_ID,
            "sidebar_collapsed",
            serde_json::Value::Bool(false),
        );
        app.sync_activity_view_preferences(cx);
    });
    cx.run_until_parked();

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let svc = app
                .ensure_activity_configured(cx)
                .expect("activity runtime service");
            let _ = app.activity_host_state.read(cx).repo_sources();
            svc.select_dimension(
                githunk_shell_services::ActivityDimension::MonthlyReport,
                window,
                cx,
            );
            app.open_activity(
                Some(
                    githunk_shell_services::ActivityLaunchTarget::MonthlyReport {
                        year: 2026,
                        month: 12,
                    },
                ),
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();

    app.read_with(cx, |app, cx| {
        let svc = app
            .plugins
            .services()
            .get::<githunk_shell_services::ActivityRuntimeServiceKey>()
            .expect("activity runtime service mounted");
        assert!(svc.has_mounted_view(), "activity view mounted");
        assert_eq!(svc.is_sidebar_collapsed(cx), Some(false));
    });
}

#[gpui_kit::test]
fn activity_view_idle_ttl_evicts_hidden_activity_view(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo_with_root(cx, &repo);

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_activity(None, window, cx);
        });
    });
    cx.run_until_parked();

    let repo_tab_idx = app.read_with(cx, |app, _| {
        app.tab_state
            .tabs
            .iter()
            .position(|tab| matches!(tab.id, AppTabId::Repository(_)))
            .expect("repository tab present")
    });
    app.update(cx, |app, cx| {
        app.activate_app_tab(repo_tab_idx, cx);
        let svc = app
            .plugins
            .services()
            .get::<githunk_shell_services::ActivityRuntimeServiceKey>()
            .expect("activity runtime service mounted");
        assert!(svc.has_mounted_view());
        let future = Instant::now() + ACTIVITY_VIEW_IDLE_TTL + Duration::from_secs(1);
        app.park_idle_inactive_repositories(future, cx);
        assert!(
            !svc.has_mounted_view(),
            "hidden ActivityView must be evicted once ACTIVITY_VIEW_IDLE_TTL elapses"
        );
    });
}

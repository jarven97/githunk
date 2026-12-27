#![cfg(not(target_family = "wasm"))]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use githunk_platform::{AppHost, HostCapabilities, PlatformError};
use githunk_ui::BottomPanelTab;
use githunk_workbench::AppShell;
use githunk_workbench::shell::{AppBootstrapPaths, StartupConfig};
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
        "githunk-log-panel-test-{}-{id}",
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

fn new_test_log_panel_app(
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::Context<AppShell>,
) -> AppShell {
    let id = NEXT_APP_DIR.fetch_add(1, Ordering::Relaxed);
    let base = std::env::temp_dir().join(format!(
        "githunk-log-panel-app-test-{}-{id}",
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
        activity: None,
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
    .with_plugin(Rc::new(githunk_plugin_log_panel::LogPanelPlugin::new()));
    app.mount_plugins(cx);
    app
}

fn with_app<R>(cx: &mut VisualTestContext, read: impl FnOnce(&gpui_kit::App) -> R) -> R {
    cx.update(|_, cx| read(cx))
}

fn draw_frames(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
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
        let app = cx.new(|cx| new_test_log_panel_app(window, cx));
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
fn command_palette_executes_builtin_log_plugin_reflog_command(cx: &mut gpui_kit::TestAppContext) {
    githunk_ui::i18n::apply_locale("en");
    let repo = test_repo();
    let (app, cx) = mount_repo_with_root(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));

    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.open_command_palette(window, cx));
    });
    draw_frames(cx);

    cx.simulate_input("open git reflog");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    cx.simulate_keystrokes("enter");
    draw_frames(cx);

    let (open, tab) = with_app(cx, |cx| {
        let app_ref = app.read(cx);
        (
            app_ref.bottom_panel.log_panel_open,
            app_ref.bottom_panel.bottom_panel_tab.clone(),
        )
    });
    assert!(
        open,
        "Open Git Reflog plugin command must open bottom panel"
    );
    assert_eq!(tab, BottomPanelTab::new("reflog"));
}

#[gpui_kit::test]
fn status_bar_log_toggle_opens_filters_copies_and_clears_log_panel(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    let cli = githunk_git_core::GitCli::default();
    githunk_git_core::oplog::repo_action(&repo.path, "ui-test", "repo opened");
    let _ = cli.output(
        &repo.path,
        &["rev-parse", "--verify", "refs/heads/no-such-branch-for-log"],
        None,
    );

    let (app, cx) = mount_repo_with_root(cx, &repo);
    assert_eq!(cx.debug_bounds("log-panel"), None);

    let toggle_bounds = cx
        .debug_bounds("status-bar-log-toggle")
        .expect("status bar log toggle button");
    cx.simulate_click(toggle_bounds.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);

    assert!(cx.debug_bounds("log-panel").is_some());
    with_app(cx, |cx| assert!(app.read(cx).bottom_panel.log_panel_open));

    let errors_btn = cx
        .debug_bounds("log-panel-filter-errors")
        .expect("errors filter button");
    cx.simulate_click(errors_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    draw_frames(cx);
    with_app(cx, |cx| {
        assert!(app.read(cx).bottom_panel.log_panel_errors_only)
    });

    let copy_btn = cx
        .debug_bounds("log-panel-copy-all")
        .expect("copy all button");
    cx.simulate_click(copy_btn.center(), gpui_kit::Modifiers::default());
    cx.run_until_parked();
    with_app(cx, |cx| {
        let copied = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default();
        assert!(
            copied.contains("no-such-branch-for-log"),
            "expected copied failed command in {copied:?}"
        );
        assert!(!copied.contains("[action] ui-test"));
    });

    let clear_btn = cx.debug_bounds("log-panel-clear").expect("clear button");
    cx.simulate_click(clear_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    assert!(
        githunk_git_core::oplog::entries_for_directories(std::slice::from_ref(&repo.path))
            .is_empty()
    );

    let close_btn = cx.debug_bounds("log-panel-close").expect("close button");
    cx.simulate_click(close_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    assert_eq!(cx.debug_bounds("log-panel"), None);
}

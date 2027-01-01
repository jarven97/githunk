#![cfg(not(target_family = "wasm"))]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use githunk_platform::{AppHost, HostCapabilities, PlatformError};
use githunk_ui::BottomPanelTab;
use githunk_workbench::AppShell;
use githunk_workbench::shell::{AppBootstrapPaths, StartupConfig};
use gpui_kit::component::{Theme, WindowExt as _};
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
        "githunk-plugin-terminal-test-{}-{id}",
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

fn new_test_terminal_app(
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::Context<AppShell>,
) -> AppShell {
    let id = NEXT_APP_DIR.fetch_add(1, Ordering::Relaxed);
    let base = std::env::temp_dir().join(format!(
        "githunk-plugin-terminal-app-test-{}-{id}",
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
    .with_plugin(Rc::new(githunk_plugin_terminal::TerminalPlugin::new()))
    .with_plugin(Rc::new(FakeBottomPanelTabsPlugin));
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

fn mount_empty(cx: &mut gpui_kit::TestAppContext) -> (Entity<AppShell>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (view, cx) = cx.add_window_view(new_test_terminal_app);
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
        let app = cx.new(|cx| new_test_terminal_app(window, cx));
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
fn command_palette_open_terminal_executes_once_and_opens_single_tab(
    cx: &mut gpui_kit::TestAppContext,
) {
    githunk_ui::i18n::apply_locale("en");
    let repo = test_repo();
    let (app, cx) = mount_repo_with_root(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));

    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.open_command_palette(window, cx));
    });
    draw_frames(cx);
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));

    cx.simulate_input("open terminal");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    cx.simulate_keystrokes("enter");
    draw_frames(cx);

    let (open, tab, session_count) = with_app(cx, |cx| {
        let app_ref = app.read(cx);
        let total_sessions = app_ref
            .plugins
            .services()
            .get::<githunk_plugin_terminal::TerminalTestServiceKey>()
            .map_or(0, |svc| svc.total_sessions());
        (
            app_ref.bottom_panel.log_panel_open,
            app_ref.bottom_panel.bottom_panel_tab.clone(),
            total_sessions,
        )
    });
    assert!(open, "Open Terminal must open the bottom panel");
    assert_eq!(tab, BottomPanelTab::plugin("terminal"));
    assert_eq!(
        session_count, 1,
        "Open Terminal from command palette must open strictly 1 terminal tab (not 2)"
    );
}

#[gpui_kit::test]
fn bottom_panel_switches_between_terminal_repo_log_and_app_log_with_isolated_sessions(
    cx: &mut gpui_kit::TestAppContext,
) {
    githunk_ui::i18n::apply_locale("en");

    let (app, cx) = mount_empty(cx);
    assert!(
        cx.debug_bounds("status-bar-log-toggle").is_some(),
        "status bar log toggle should be visible on Welcome tab"
    );
    assert_eq!(cx.debug_bounds("log-panel"), None);
    assert_eq!(cx.debug_bounds("non-repo-bottom-log-panel"), None);

    let repo_a = test_repo();
    let repo_b = test_repo();
    let repo_a_dir =
        githunk_platform::canonicalize_path(&repo_a.path).unwrap_or_else(|_| repo_a.path.clone());
    let repo_b_dir =
        githunk_platform::canonicalize_path(&repo_b.path).unwrap_or_else(|_| repo_b.path.clone());
    let marker = "bottom-panel-app-log-marker";
    let started = Instant::now();
    githunk_logger::app_log::timed("repo", "load-snapshot", format!("{marker} ok"), started);
    githunk_logger::app_log::warn("git", "fetch", format!("{marker} warn"));
    githunk_logger::app_log::error("git", "fetch", format!("{marker} failed"));

    app.update(cx, |app, cx| app.open_repository(repo_a.path.clone(), cx));
    draw_frames(cx);
    app.update(cx, |app, cx| app.open_repository(repo_b.path.clone(), cx));
    draw_frames(cx);

    let toggle = cx
        .debug_bounds("status-bar-log-toggle")
        .expect("status bar log toggle should be visible on repository tab");
    cx.simulate_click(toggle.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    assert!(cx.debug_bounds("log-panel").is_some());

    app.update(cx, |app, cx| app.open_settings(cx));
    draw_frames(cx);
    assert!(cx.debug_bounds("status-bar-log-toggle").is_some());
    assert!(cx.debug_bounds("non-repo-bottom-log-panel").is_some());
    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert!(app_ref.bottom_panel.log_panel_open);
        assert!(app_ref.is_active_log_panel_open());
    });
    assert!(cx.debug_bounds("bottom-panel-tab-terminal").is_some());
    assert!(cx.debug_bounds("bottom-panel-tab-app").is_some());
    assert_eq!(cx.debug_bounds("bottom-panel-tab-repo"), None);
    assert_eq!(cx.debug_bounds("bottom-panel-tab-reflog"), None);

    app.update(cx, |app, cx| app.open_hub(cx));
    draw_frames(cx);
    assert!(cx.debug_bounds("non-repo-bottom-log-panel").is_some());

    let hub_toggle = cx
        .debug_bounds("status-bar-log-toggle")
        .expect("status bar log toggle on hub");
    cx.simulate_click(hub_toggle.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    assert_eq!(cx.debug_bounds("non-repo-bottom-log-panel"), None);

    let tab_b_index_initial = with_app(cx, |cx| {
        app.read(cx)
            .tab_state
            .tabs
            .iter()
            .position(|tab| {
                tab.repository
                    .as_ref()
                    .is_some_and(|repo| repo.read(cx).active_worktree == repo_b_dir)
            })
            .expect("repo_b tab")
    });
    app.update(cx, |app, cx| app.activate_app_tab(tab_b_index_initial, cx));
    draw_frames(cx);
    assert_eq!(cx.debug_bounds("log-panel"), None);

    let reopen_toggle = cx
        .debug_bounds("status-bar-log-toggle")
        .expect("status bar log toggle on repo_b");
    cx.simulate_click(reopen_toggle.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    assert!(cx.debug_bounds("log-panel").is_some());
    assert!(cx.debug_bounds("bottom-panel-tab-repo").is_some());
    assert!(cx.debug_bounds("bottom-panel-tab-reflog").is_some());

    let tab_b_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
    let tab_a_index = with_app(cx, |cx| {
        app.read(cx)
            .tab_state
            .tabs
            .iter()
            .position(|tab| {
                tab.repository
                    .as_ref()
                    .is_some_and(|repo| repo.read(cx).active_worktree == repo_a_dir)
            })
            .expect("repo_a tab")
    });
    let tab_a_id = with_app(cx, |cx| {
        app.read(cx).tab_state.tabs[tab_a_index]
            .repository
            .as_ref()
            .unwrap()
            .read(cx)
            .id
    });

    let repo_tab_btn = cx
        .debug_bounds("bottom-panel-tab-repo")
        .expect("repo log tab");
    cx.simulate_click(repo_tab_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx).bottom_panel.bottom_panel_tab,
            BottomPanelTab::new("repo_log")
        );
    });

    let app_tab_btn = cx
        .debug_bounds("bottom-panel-tab-app")
        .expect("app log tab");
    cx.simulate_click(app_tab_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx).bottom_panel.bottom_panel_tab,
            BottomPanelTab::new("app_log")
        );
    });

    let term_tab_btn = cx
        .debug_bounds("bottom-panel-tab-terminal")
        .expect("terminal tab");
    cx.simulate_click(term_tab_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    assert!(cx.debug_bounds("terminal-view").is_some());
    let term_b = with_app(cx, |cx| {
        app.read(cx)
            .plugins
            .services()
            .get::<githunk_plugin_terminal::TerminalTestServiceKey>()
            .expect("terminal test service")
            .view_for_scope(Some(&(tab_b_id, repo_b_dir.clone())))
            .expect("terminal session for repo_b")
    });

    let new_term_btn = cx
        .debug_bounds("terminal-panel-new")
        .expect("new terminal button");
    cx.simulate_click(new_term_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    let term_b_second = with_app(cx, |cx| {
        let services = app.read(cx).plugins.services();
        let test_svc = services
            .get::<githunk_plugin_terminal::TerminalTestServiceKey>()
            .expect("terminal test service");
        let scope = (tab_b_id, repo_b_dir.clone());
        assert_eq!(test_svc.session_count(Some(&scope)), 2);
        assert_eq!(test_svc.active_index(Some(&scope)), 1);
        test_svc
            .view_for_scope(Some(&scope))
            .expect("second terminal view")
    });
    assert_ne!(term_b.entity_id(), term_b_second.entity_id());

    app.update(cx, |app, cx| app.activate_app_tab(tab_a_index, cx));
    draw_frames(cx);
    let term_a = with_app(cx, |cx| {
        app.read(cx)
            .plugins
            .services()
            .get::<githunk_plugin_terminal::TerminalTestServiceKey>()
            .expect("terminal test service")
            .view_for_scope(Some(&(tab_a_id, repo_a_dir.clone())))
            .expect("terminal session for repo_a")
    });
    assert_ne!(term_a.entity_id(), term_b.entity_id());
    with_app(cx, |cx| {
        assert_eq!(term_a.read(cx).working_dir(), repo_a_dir.as_path());
        assert_eq!(term_b.read(cx).working_dir(), repo_b_dir.as_path());
    });

    let tab_b_index = with_app(cx, |cx| {
        app.read(cx)
            .tab_state
            .tabs
            .iter()
            .position(|tab| {
                tab.repository
                    .as_ref()
                    .is_some_and(|repo| repo.read(cx).id == tab_b_id)
            })
            .expect("repo_b tab")
    });
    app.update(cx, |app, cx| app.close_tab(tab_b_index, cx));
    draw_frames(cx);
    with_app(cx, |cx| {
        let test_svc = app
            .read(cx)
            .plugins
            .services()
            .get::<githunk_plugin_terminal::TerminalTestServiceKey>()
            .expect("terminal test service");
        assert!(test_svc.session_count(Some(&(tab_a_id, repo_a_dir.clone()))) > 0);
        assert_eq!(
            test_svc.session_count(Some(&(tab_b_id, repo_b_dir.clone()))),
            0
        );
    });
}

#[gpui_kit::test]
fn log_panel_minimize_preserves_terminals_and_close_confirms_running_tasks(
    cx: &mut gpui_kit::TestAppContext,
) {
    githunk_ui::i18n::apply_locale("en");
    let repo = test_repo();
    let (app, cx) = mount_repo_with_root(cx, &repo);
    draw_frames(cx);

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_log_panel_open(true, window, cx);
            app.set_bottom_panel_tab(BottomPanelTab::plugin("terminal"), window, cx);
        });
    });
    draw_frames(cx);

    assert!(cx.debug_bounds("log-panel-header").is_some());
    assert!(cx.debug_bounds("log-panel-body").is_some());
    let term_before = with_app(cx, |cx| {
        let app = app.read(cx);
        let tab = app.active_tab().unwrap().read(cx);
        app.plugins
            .services()
            .get::<githunk_plugin_terminal::TerminalTestServiceKey>()
            .expect("terminal test service")
            .view_for_scope(Some(&(tab.id, tab.active_worktree.clone())))
            .expect("terminal session created")
    });

    let min_btn = cx
        .debug_bounds("log-panel-minimize")
        .expect("minimize button");
    cx.simulate_click(min_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert!(app.bottom_panel.log_panel_open);
        assert!(app.bottom_panel.log_panel_minimized);
        let total = app
            .plugins
            .services()
            .get::<githunk_plugin_terminal::TerminalTestServiceKey>()
            .map_or(0, |s| s.total_sessions());
        assert!(
            total > 0,
            "minimizing must preserve running terminal sessions"
        );
    });
    assert!(cx.debug_bounds("log-panel-header").is_some());
    assert_eq!(cx.debug_bounds("log-panel-body"), None);

    let restore_btn = cx
        .debug_bounds("log-panel-minimize")
        .expect("restore button");
    cx.simulate_click(restore_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    assert!(cx.debug_bounds("log-panel-body").is_some());
    let term_after = with_app(cx, |cx| {
        let app = app.read(cx);
        assert!(!app.bottom_panel.log_panel_minimized);
        let tab = app.active_tab().unwrap().read(cx);
        app.plugins
            .services()
            .get::<githunk_plugin_terminal::TerminalTestServiceKey>()
            .expect("terminal test service")
            .view_for_scope(Some(&(tab.id, tab.active_worktree.clone())))
            .expect("terminal session preserved")
    });
    assert_eq!(term_before.entity_id(), term_after.entity_id());

    cx.update(|_, cx| {
        term_after.update(cx, |view, _| {
            view.set_test_running_commands(Some(vec!["cargo".to_owned()]));
        });
    });
    let close_btn = cx.debug_bounds("log-panel-close").expect("close button");
    cx.simulate_click(close_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert!(
            app.bottom_panel.log_panel_open,
            "panel must stay open awaiting user confirmation while terminal task is running"
        );
        let total = app
            .plugins
            .services()
            .get::<githunk_plugin_terminal::TerminalTestServiceKey>()
            .map_or(0, |s| s.total_sessions());
        assert!(total > 0);
    });
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));

    cx.update(|window, cx| {
        window.close_dialog(cx);
        app.update(cx, |app, cx| app.force_close_log_panel(window, cx));
    });
    draw_frames(cx);
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert!(!app.bottom_panel.log_panel_open);
        assert!(!app.bottom_panel.log_panel_minimized);
        let total = app
            .plugins
            .services()
            .get::<githunk_plugin_terminal::TerminalTestServiceKey>()
            .map_or(0, |s| s.total_sessions());
        assert_eq!(
            total, 0,
            "closing log panel must close all terminal sessions"
        );
    });
    assert_eq!(cx.debug_bounds("log-panel"), None);
}

#[gpui_kit::test]
fn single_tab_close_guards_running_task_and_toggle_minimizes_panel(
    cx: &mut gpui_kit::TestAppContext,
) {
    githunk_ui::i18n::apply_locale("en");
    let repo = test_repo();
    let (app, cx) = mount_repo_with_root(cx, &repo);
    draw_frames(cx);

    cx.update(|window, cx| {
        if let Some(nav) = app
            .read(cx)
            .plugins
            .services()
            .get::<githunk_shell_services::BuiltinPanelNavigatorKey>()
        {
            nav.0.toggle_bottom_panel_tab("terminal", cx);
        } else {
            app.update(cx, |app, cx| {
                app.set_log_panel_open(true, window, cx);
                app.set_bottom_panel_tab(BottomPanelTab::plugin("terminal"), window, cx);
            });
        }
    });
    draw_frames(cx);

    let new_term_btn = cx
        .debug_bounds("terminal-panel-new")
        .expect("new terminal button");
    cx.simulate_click(new_term_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);

    let (scope, active_term) = with_app(cx, |cx| {
        let app_ref = app.read(cx);
        let tab = app_ref.active_tab().unwrap().read(cx);
        let scope = (tab.id, tab.active_worktree.clone());
        let svc = app_ref
            .plugins
            .services()
            .get::<githunk_plugin_terminal::TerminalTestServiceKey>()
            .expect("terminal test service");
        assert_eq!(svc.session_count(Some(&scope)), 2);
        let term = svc.view_for_scope(Some(&scope)).expect("active terminal");
        (scope, term)
    });

    cx.update(|_, cx| {
        active_term.update(cx, |view, _| {
            view.set_test_running_commands(Some(vec!["cargo test".to_owned()]));
        });
    });

    let close_tab_btn = cx
        .debug_bounds("terminal-tab-close-1")
        .expect("close button on second terminal tab");
    cx.simulate_click(close_tab_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);

    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "closing a single terminal tab with a running task must open confirmation dialog"
    );
    with_app(cx, |cx| {
        let svc = app
            .read(cx)
            .plugins
            .services()
            .get::<githunk_plugin_terminal::TerminalTestServiceKey>()
            .expect("terminal test service");
        assert_eq!(
            svc.session_count(Some(&scope)),
            2,
            "session must remain alive while confirmation dialog is open"
        );
    });

    cx.update(|window, cx| {
        window.close_dialog(cx);
        if let Some(nav) = app
            .read(cx)
            .plugins
            .services()
            .get::<githunk_shell_services::BuiltinPanelNavigatorKey>()
        {
            nav.0.toggle_bottom_panel_tab("terminal", cx);
        }
    });
    draw_frames(cx);

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert!(app_ref.bottom_panel.log_panel_open);
        assert!(
            app_ref.bottom_panel.log_panel_minimized,
            "toggling active terminal tab must minimize instead of closing"
        );
        let svc = app_ref
            .plugins
            .services()
            .get::<githunk_plugin_terminal::TerminalTestServiceKey>()
            .expect("terminal test service");
        assert_eq!(svc.session_count(Some(&scope)), 2);
    });
}

#[gpui_kit::test]
fn terminal_view_fills_panel_and_accepts_click_focus_and_text_input(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{Focusable as _, px};

    githunk_ui::i18n::apply_locale("en");
    let repo = test_repo();
    let (app, cx) = mount_repo_with_root(cx, &repo);
    draw_frames(cx);

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_log_panel_open(true, window, cx);
            app.set_bottom_panel_tab(BottomPanelTab::plugin("terminal"), window, cx);
        });
    });
    draw_frames(cx);

    let term_bounds = cx
        .debug_bounds("terminal-view")
        .expect("terminal-view should be rendered");
    assert!(
        term_bounds.size.width > px(100.0) && term_bounds.size.height > px(40.0),
        "terminal-view must fill the bottom panel body instead of collapsing to 0 height, got {:?}",
        term_bounds.size
    );

    // Blur focus away from terminal, then click inside terminal-view to focus it.
    cx.update(|window, cx| window.blur(cx));
    cx.simulate_click(term_bounds.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);

    let term_view = with_app(cx, |cx| {
        let app_ref = app.read(cx);
        let tab = app_ref.active_tab().unwrap().read(cx);
        app_ref
            .plugins
            .services()
            .get::<githunk_plugin_terminal::TerminalTestServiceKey>()
            .expect("terminal test service")
            .view_for_scope(Some(&(tab.id, tab.active_worktree.clone())))
            .expect("terminal view")
    });
    let focused = cx.update(|window, cx| term_view.read(cx).focus_handle(cx).is_focused(window));
    assert!(focused, "clicking inside terminal-view must focus it");
}

struct FakeBottomPanelTabsPlugin;

impl githunk_plugin_api::WorkbenchPlugin for FakeBottomPanelTabsPlugin {
    fn id(&self) -> &'static str {
        "fake.bottom_tabs"
    }

    fn display_name(&self) -> String {
        "Fake Bottom Tabs".to_owned()
    }

    fn manifest(&self) -> githunk_plugin_api::PluginManifest {
        githunk_plugin_api::PluginManifest {
            id: "fake.bottom_tabs",
            display_name: "Fake Bottom Tabs",
            version: "0.0.1",
            dependencies: &[],
            activation: githunk_plugin_api::ActivationPolicy::Startup,
            toggleable: false,
        }
    }

    fn on_activate(
        &self,
        registrar: &mut githunk_plugin_api::ActivePluginRegistrar<'_>,
        _cx: &mut gpui_kit::App,
    ) -> Result<(), githunk_plugin_api::PluginError> {
        use gpui_kit::IntoElement as _;
        for (id, title, selector, repo_only, order) in [
            ("repo_log", "Repo Log", "bottom-panel-tab-repo", true, 20),
            ("reflog", "Reflog", "bottom-panel-tab-reflog", true, 30),
            ("app_log", "App Log", "bottom-panel-tab-app", false, 40),
        ] {
            let mut view = githunk_plugin_api::ViewContribution::new(
                id,
                githunk_plugin_api::ViewSlot::BottomPanelTab,
                title.to_owned(),
                gpui_kit::assets::IconName::Clock,
                Rc::new(|_, _, _| gpui_kit::div().into_any_element()),
            )
            .with_debug_selector(selector)
            .with_order(order);
            if repo_only {
                view = view.with_visibility(|ctx| ctx.active_repo.is_some());
            }
            registrar.register_view(view);
        }
        Ok(())
    }
}

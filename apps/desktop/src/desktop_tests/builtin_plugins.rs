use std::fs;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use gpui_kit::component::{Theme, WindowExt as _};
use gpui_kit::{AppContext as _, Entity, VisualTestContext};

use super::{NEXT_REPO, TestRepo, new_test_desktop_app, run_git, test_repo};
use crate::app::{ACTIVITY_VIEW_IDLE_TTL, AppTabId, BottomPanelTab, HubSection};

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

fn mount_empty(
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<crate::GitHunk>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (view, cx) = cx.add_window_view(new_test_desktop_app);
    draw_frames(cx);
    (view, cx)
}

fn mount_repo_with_root<'a>(
    cx: &'a mut gpui_kit::TestAppContext,
    repo: &TestRepo,
) -> (Entity<crate::GitHunk>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let mut app_slot = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let app = cx.new(|cx| new_test_desktop_app(window, cx));
        app_slot = Some(app.clone());
        gpui_kit::base::Root::new(app, window, cx)
    });
    let app = app_slot.expect("GitHunk mounted inside Root");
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
    let backend = githunk_local_backend::LocalAsyncActivityBackend::new(cli.clone());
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
            app.tab_state.hub_section = HubSection::Activity;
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
            .get::<githunk_terminal::TerminalTestServiceKey>()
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
    assert_eq!(tab, BottomPanelTab::Reflog);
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
    let repo_a_dir = fs::canonicalize(&repo_a.path).unwrap_or_else(|_| repo_a.path.clone());
    let repo_b_dir = fs::canonicalize(&repo_b.path).unwrap_or_else(|_| repo_b.path.clone());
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
    assert_eq!(cx.debug_bounds("non-repo-bottom-log-panel"), None);
    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert!(app_ref.bottom_panel.log_panel_open);
        assert!(!app_ref.bottom_panel.non_repo_log_panel_open);
        assert!(!app_ref.is_active_log_panel_open());
    });

    let settings_toggle = cx
        .debug_bounds("status-bar-log-toggle")
        .expect("status bar log toggle on settings");
    cx.simulate_click(settings_toggle.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);
    assert!(cx.debug_bounds("non-repo-bottom-log-panel").is_some());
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
            BottomPanelTab::RepoLog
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
            BottomPanelTab::AppLog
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
            .get::<githunk_terminal::TerminalTestServiceKey>()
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
        let rt = services
            .get::<githunk_shell_services::TerminalRuntimeServiceKey>()
            .expect("terminal runtime");
        let scope = (tab_b_id, repo_b_dir.clone());
        assert_eq!(rt.session_count(Some(&scope)), 2);
        assert_eq!(rt.active_index(Some(&scope)), 1);
        services
            .get::<githunk_terminal::TerminalTestServiceKey>()
            .expect("terminal test service")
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
            .get::<githunk_terminal::TerminalTestServiceKey>()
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
        let rt = app
            .read(cx)
            .plugins
            .services()
            .get::<githunk_shell_services::TerminalRuntimeServiceKey>()
            .expect("terminal runtime");
        assert!(rt.session_count(Some(&(tab_a_id, repo_a_dir.clone()))) > 0);
        assert_eq!(rt.session_count(Some(&(tab_b_id, repo_b_dir.clone()))), 0);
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
            .get::<githunk_terminal::TerminalTestServiceKey>()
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
            .get::<githunk_terminal::TerminalTestServiceKey>()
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
            .get::<githunk_terminal::TerminalTestServiceKey>()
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
            .get::<githunk_terminal::TerminalTestServiceKey>()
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
            .get::<githunk_terminal::TerminalTestServiceKey>()
            .map_or(0, |s| s.total_sessions());
        assert_eq!(
            total, 0,
            "closing log panel must close all terminal sessions"
        );
    });
    assert_eq!(cx.debug_bounds("log-panel"), None);
}

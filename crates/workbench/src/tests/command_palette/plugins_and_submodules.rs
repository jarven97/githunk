use super::super::*;
use super::*;

#[test]
fn command_palette_exposes_submodules_and_return_to_parent() {
    rust_i18n::set_locale("en");
    let mut snapshot = sample_snapshot();
    let catalog = CommandPaletteCatalog::build(&snapshot);

    let sub_results = catalog.filter("> libs/core");
    let sub_actions = sub_results.all_actions();
    assert!(sub_actions.iter().any(|(a, disabled)| {
        *a == CommandPaletteAction::EnterSubmodule {
            tab_id: 1,
            path: PathBuf::from("/tmp/repo/libs/core"),
        } && !disabled
    }));

    // When inside a submodule, ReturnToParentRepo is shown and searchable.
    let repo = snapshot.repo.as_mut().unwrap();
    repo.parent_repo_name = Some("repo".into());
    repo.parent_repo_path = Some(PathBuf::from("/tmp/repo"));
    let inside_catalog = CommandPaletteCatalog::build(&snapshot);
    let parent_results = inside_catalog.filter("> parent");
    assert!(parent_results.all_actions().iter().any(|(a, disabled)| {
        *a == CommandPaletteAction::ReturnToParentRepo {
            tab_id: 1,
            path: PathBuf::from("/tmp/repo"),
        } && !disabled
    }));
}

#[test]
fn command_palette_plugin_commands_filter_and_mru_key() {
    rust_i18n::set_locale("en");
    let mut snapshot = sample_snapshot();
    snapshot
        .plugin_commands
        .push(githunk_ui::ui::PluginCommandItem {
            id: "demo.action".into(),
            category: "Demo".into(),
            label: "Run Demo Plugin".into(),
            detail: Some("extra".into()),
            icon: gpui_kit::assets::IconName::Globe,
            icon_path: None,
            keywords: vec!["demo".into(), "custom".into()],
            disabled: false,
        });
    let catalog = CommandPaletteCatalog::build(&snapshot);
    let results = catalog.filter("> demo");
    let expected = CommandPaletteAction::PluginCommand("demo.action".into());
    assert_eq!(expected.mru_key(), "plugin:demo.action");
    assert!(
        results
            .all_actions()
            .iter()
            .any(|(a, disabled)| *a == expected && !disabled)
    );
}

#[test]
fn command_palette_open_terminal_executes_once_and_opens_single_tab() {
    with_test_context("command_palette_open_terminal_single_tab", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|_, cx| cx.set_reduce_motion(true));

        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.open_command_palette(window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));

        cx.simulate_input("open terminal");
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let (open, tab, session_count) = with_app(cx, |cx| {
            let app_ref = app.read(cx);
            let total_sessions: usize = app_ref
                .bottom_panel
                .terminal_sessions
                .values()
                .map(|g| g.instances.len())
                .sum::<usize>()
                + app_ref
                    .bottom_panel
                    .fallback_terminal_sessions
                    .instances
                    .len();
            (
                app_ref.bottom_panel.log_panel_open,
                app_ref.bottom_panel.bottom_panel_tab,
                total_sessions,
            )
        });
        assert!(open, "Open Terminal must open the bottom panel");
        assert_eq!(tab, BottomPanelTab::Terminal);
        assert_eq!(
            session_count, 1,
            "Open Terminal from command palette must open strictly 1 terminal tab (not 2)"
        );
    });
}

#[test]
fn command_palette_executes_builtin_log_plugin_reflog_command() {
    with_test_context("command_palette_builtin_log_reflog", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|_, cx| {
            cx.set_reduce_motion(true);
            app.update(cx, |app, cx| {
                app.plugins
                    .register(std::rc::Rc::new(crate::builtin_plugins::LogPanelPlugin));
                app.mount_plugins(cx);
            });
        });

        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.open_command_palette(window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        cx.simulate_input("open git reflog");
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let (open, tab) = with_app(cx, |cx| {
            let app_ref = app.read(cx);
            (
                app_ref.bottom_panel.log_panel_open,
                app_ref.bottom_panel.bottom_panel_tab,
            )
        });
        assert!(
            open,
            "Open Git Reflog plugin command must open bottom panel"
        );
        assert_eq!(tab, BottomPanelTab::Reflog);
    });
}

#[test]
fn sidebar_plugin_views_toolbar_and_activity_bar_drag_reorder_persist() {
    use crate::plugin::{
        PluginContext, PluginError, PluginReadContext, PluginRegistrar, UiItemContribution, UiSlot,
        ViewContribution, ViewSlot, WorkbenchPlugin,
    };
    use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _, div};
    use std::rc::Rc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TestSidebarPlugin {
        toolbar_clicks: Arc<AtomicUsize>,
    }

    impl WorkbenchPlugin for TestSidebarPlugin {
        fn id(&self) -> &'static str {
            "test.sidebar.plugin"
        }

        fn display_name(&self) -> String {
            "Test Sidebar Plugin".into()
        }

        fn on_mount(
            &self,
            registrar: &mut PluginRegistrar<'_>,
            _cx: &mut gpui_kit::App,
        ) -> Result<(), PluginError> {
            registrar.register_view(ViewContribution {
                id: "test.sidebar.prs",
                plugin_id: self.id(),
                slot: ViewSlot::SidebarSection,
                title: "Pull Requests".into(),
                icon: gpui_kit::assets::IconName::GitMerge,
                order: 100,
                render: Rc::new(|_ctx, _window, _cx| {
                    gpui_kit::IntoElement::into_any_element(
                        div()
                            .id("test-plugin-sidebar-prs")
                            .debug_selector(|| "test-plugin-sidebar-prs".into())
                            .size_full()
                            .child("Test PRs"),
                    )
                }),
            });
            registrar.register_view(ViewContribution {
                id: "test.sidebar.issues",
                plugin_id: self.id(),
                slot: ViewSlot::SidebarSection,
                title: "Issues".into(),
                icon: gpui_kit::assets::IconName::MessageSquare,
                order: 110,
                render: Rc::new(|_ctx, _window, _cx| {
                    gpui_kit::IntoElement::into_any_element(
                        div()
                            .id("test-plugin-sidebar-issues")
                            .debug_selector(|| "test-plugin-sidebar-issues".into())
                            .size_full()
                            .child("Test Issues"),
                    )
                }),
            });
            Ok(())
        }

        fn ui_items(&self, slot: UiSlot, _ctx: &PluginReadContext<'_>) -> Vec<UiItemContribution> {
            if slot == UiSlot::RepoToolbar {
                vec![UiItemContribution::new(
                    "test.toolbar.auth",
                    "Connect Forge",
                    gpui_kit::assets::IconName::Globe,
                )]
            } else {
                Vec::new()
            }
        }

        fn execute_command(
            &self,
            command_id: &str,
            _ctx: PluginContext,
            _window: &mut gpui_kit::Window,
            _cx: &mut gpui_kit::App,
        ) -> bool {
            if command_id == "test.toolbar.auth" {
                self.toolbar_clicks.fetch_add(1, Ordering::SeqCst);
                true
            } else {
                false
            }
        }
    }

    with_test_context("sidebar_plugin_views_and_activity_bar_drag", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        let toolbar_clicks = Arc::new(AtomicUsize::new(0));
        let plugin = Rc::new(TestSidebarPlugin {
            toolbar_clicks: Arc::clone(&toolbar_clicks),
        });
        cx.update(|_, cx| {
            cx.set_reduce_motion(true);
            app.update(cx, |app, cx| {
                app.plugins.register(plugin);
                app.mount_plugins(cx);
                cx.notify();
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        // 1. RepoToolbar plugin button renders and dispatches execute_command.
        let toolbar_btn_id =
            gpui_kit::ElementId::Name("toolbar-plugin-action:test.toolbar.auth".into());
        assert!(
            element_exists(cx, toolbar_btn_id.clone()),
            "RepoToolbar plugin button must render"
        );
        cx.update(|window, cx| window.click(toolbar_btn_id, cx));
        cx.run_until_parked();
        assert_eq!(toolbar_clicks.load(Ordering::SeqCst), 1);

        // 2. Clicking plugin activity bar item opens inline plugin sidebar view.
        let prs_btn_id = gpui_kit::ElementId::Name("plugin-sidebar:test.sidebar.prs".into());
        let issues_btn_id = gpui_kit::ElementId::Name("plugin-sidebar:test.sidebar.issues".into());
        let local_btn_id = gpui_kit::ElementId::Name(
            crate::settings::SidebarPanel::Local
                .activity_bar_id()
                .into(),
        );
        assert!(element_exists(cx, prs_btn_id.clone()));
        assert!(element_exists(cx, issues_btn_id.clone()));

        cx.update(|window, cx| window.click(prs_btn_id.clone(), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert_eq!(
            with_app(cx, |cx| app.read(cx).active_plugin_sidebar_view.clone()),
            Some("test.sidebar.prs".to_owned())
        );
        assert!(cx.debug_bounds("test-plugin-sidebar-prs").is_some());

        // Clicking the same active plugin item collapses the sidebar.
        cx.update(|window, cx| window.click(prs_btn_id.clone(), cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(with_app(cx, |cx| app
            .read(cx)
            .active_tab()
            .unwrap()
            .read(cx)
            .is_sidebar_collapsed()));

        // Clicking the second plugin item expands and switches to Issues view.
        cx.update(|window, cx| window.click(issues_btn_id, cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert_eq!(
            with_app(cx, |cx| app.read(cx).active_plugin_sidebar_view.clone()),
            Some("test.sidebar.issues".to_owned())
        );
        assert!(cx.debug_bounds("test-plugin-sidebar-issues").is_some());

        // Clicking a built-in panel clears active_plugin_sidebar_view and keeps sidebar open.
        cx.update(|window, cx| window.click(local_btn_id.clone(), cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(
            with_app(cx, |cx| app.read(cx).active_plugin_sidebar_view.clone()),
            None
        );
        assert!(!with_app(cx, |cx| app
            .read(cx)
            .active_tab()
            .unwrap()
            .read(cx)
            .is_sidebar_collapsed()));

        // 3. Drag `plugin-sidebar:test.sidebar.prs` vertically above `activity-bar-local`
        //    and verify the reordered list persists to `settings.dock.activity_bar_order`.
        let prs_bounds = cx.update(|window, _| window.find(prs_btn_id).bounds());
        let local_bounds = cx.update(|window, _| window.find(local_btn_id).bounds());
        let drag_start = prs_bounds.center();
        let drag_target = gpui_kit::point(
            local_bounds.center().x,
            local_bounds.top() + gpui_kit::px(4.0),
        );
        let modifiers = gpui_kit::Modifiers::default();

        cx.simulate_mouse_down(drag_start, gpui_kit::MouseButton::Left, modifiers);
        cx.simulate_mouse_move(
            gpui_kit::point(drag_start.x, drag_start.y - gpui_kit::px(12.0)),
            Some(gpui_kit::MouseButton::Left),
            modifiers,
        );
        cx.simulate_mouse_move(drag_target, Some(gpui_kit::MouseButton::Left), modifiers);
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_mouse_up(drag_target, gpui_kit::MouseButton::Left, modifiers);
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let (item_ids, persisted_order) = with_app(cx, |cx| {
            let app_ref = app.read(cx);
            let ids: Vec<String> = app_ref
                .build_activity_bar_items()
                .into_iter()
                .map(|i| i.id)
                .collect();
            (
                ids,
                app_ref
                    .settings_form
                    .settings
                    .dock
                    .activity_bar_order
                    .clone(),
            )
        });
        assert_eq!(
            item_ids.first().map(String::as_str),
            Some("plugin-sidebar:test.sidebar.prs"),
            "dragging PRs icon to top of activity bar must reorder it first"
        );
        assert_eq!(
            persisted_order, item_ids,
            "reordered activity bar order must be saved to settings.dock.activity_bar_order"
        );
    });
}

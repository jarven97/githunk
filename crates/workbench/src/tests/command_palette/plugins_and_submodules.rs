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

    // Shorthand keywords `sub` and `wt` as well as relative worktree paths match directly.
    assert!(
        catalog
            .filter("> sub")
            .all_actions()
            .iter()
            .any(|(a, disabled)| {
                *a == CommandPaletteAction::EnterSubmodule {
                    tab_id: 1,
                    path: PathBuf::from("/tmp/repo/libs/core"),
                } && !disabled
            })
    );
    assert!(
        catalog
            .filter("> .worktrees/palette")
            .all_actions()
            .iter()
            .any(|(a, disabled)| {
                *a == CommandPaletteAction::SwitchWorktree {
                    tab_id: 1,
                    path: PathBuf::from("/tmp/repo/.worktrees/palette"),
                } && !disabled
            })
    );
    assert!(
        catalog
            .filter("> wt")
            .all_actions()
            .iter()
            .any(|(a, disabled)| {
                *a == CommandPaletteAction::SwitchWorktree {
                    tab_id: 1,
                    path: PathBuf::from("/tmp/repo/.worktrees/palette"),
                } && !disabled
            })
    );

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
            shortcut: None,
            mru_key: None,
            async_keep_open: false,
        });
    let catalog = CommandPaletteCatalog::build(&snapshot);
    let results = catalog.filter("> demo");
    let expected = CommandPaletteAction::plugin_command("demo.action");
    assert_eq!(expected.mru_key(), "plugin:demo.action");
    assert!(
        results
            .all_actions()
            .iter()
            .any(|(a, disabled)| *a == expected && !disabled)
    );
}

#[test]
fn sidebar_plugin_views_toolbar_and_activity_bar_drag_reorder_persist() {
    use crate::plugin::{
        CommandProvider, PluginContext, PluginError, PluginReadContext, PluginRegistrar,
        UiItemContribution, UiSlot, ViewContribution, ViewSlot, WorkbenchPlugin,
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
                localized_title: None,
                icon: gpui_kit::assets::IconName::GitMerge,
                order: 100,
                is_visible: None,
                debug_selector: None,
                pane_render: None,
                header_render: None,
                on_activate: None,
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
                localized_title: None,
                icon: gpui_kit::assets::IconName::MessageSquare,
                order: 110,
                is_visible: None,
                debug_selector: None,
                pane_render: None,
                header_render: None,
                on_activate: None,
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
            struct ToolbarAuthProvider(Arc<AtomicUsize>);
            impl CommandProvider for ToolbarAuthProvider {
                fn execute(
                    &self,
                    command_id: &str,
                    _ctx: PluginContext,
                    _window: &mut gpui_kit::Window,
                    _cx: &mut gpui_kit::App,
                ) -> bool {
                    if command_id == "test.toolbar.auth" {
                        self.0.fetch_add(1, Ordering::SeqCst);
                        return true;
                    }
                    false
                }
            }
            registrar.register_command_provider(Rc::new(ToolbarAuthProvider(Arc::clone(
                &self.toolbar_clicks,
            ))));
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

        // Clicking a built-in panel clears active_plugin_sidebar_view and keeps the popover open.
        cx.update(|window, cx| window.click(local_btn_id.clone(), cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(
            with_app(cx, |cx| app.read(cx).active_plugin_sidebar_view.clone()),
            None
        );
        assert!(with_app(cx, |cx| {
            let app = app.read(cx);
            app.nav_popover.open && app.active_tab().unwrap().read(cx).is_sidebar_collapsed()
        }));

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
                .build_activity_bar_items(cx)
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

#[test]
fn command_palette_dynamic_remote_url_ranks_first_in_command_and_file_modes() {
    rust_i18n::set_locale("en");
    let snapshot = sample_snapshot();
    let catalog = CommandPaletteCatalog::build(&snapshot);
    let url = "https://github.com/jarven97/githunk";
    let dynamic = vec![githunk_ui::ui::PluginCommandItem {
        id: format!("forge.open_remote_url:{url}"),
        category: "Forge".into(),
        label: "Open Remote GitHub Repository: jarven97/githunk".into(),
        detail: Some("github.com".into()),
        icon: gpui_kit::assets::IconName::GitBranch,
        icon_path: Some("icons/github.svg".into()),
        keywords: vec![url.into(), "jarven97/githunk".into()],
        disabled: false,
        shortcut: None,
        mru_key: None,
        async_keep_open: false,
    }];
    let expected = CommandPaletteAction::plugin_command(format!("forge.open_remote_url:{url}"));

    for query in [format!("> {url}"), url.to_owned()] {
        let filtered = catalog.filter_with_dynamic(&query, &dynamic);
        let first_row = filtered
            .first_enabled_row()
            .unwrap_or_else(|| panic!("expected enabled row for query `{query}`"));
        assert_eq!(
            filtered.action_at_row(first_row),
            Some(expected.clone()),
            "dynamic remote repo URL action must rank first for query `{query}`"
        );
    }
}

#[test]
fn focus_branch_search_leaves_plugin_sidebar_view_and_focuses_branch_search() {
    use crate::plugin::{
        PluginError, PluginRegistrar, ViewContribution, ViewSlot, WorkbenchPlugin,
    };
    use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _, div};
    use std::rc::Rc;

    struct DummyIssuesSidebarPlugin;

    impl WorkbenchPlugin for DummyIssuesSidebarPlugin {
        fn id(&self) -> &'static str {
            "test.issues.sidebar"
        }

        fn display_name(&self) -> String {
            "Dummy Issues".into()
        }

        fn on_mount(
            &self,
            registrar: &mut PluginRegistrar<'_>,
            _cx: &mut gpui_kit::App,
        ) -> Result<(), PluginError> {
            registrar.register_view(ViewContribution {
                id: "test.issues.view",
                plugin_id: self.id(),
                slot: ViewSlot::SidebarSection,
                title: "Issues".into(),
                localized_title: None,
                icon: gpui_kit::assets::IconName::MessageSquare,
                order: 110,
                is_visible: None,
                debug_selector: None,
                pane_render: None,
                header_render: None,
                on_activate: None,
                render: Rc::new(|_ctx, _window, _cx| {
                    gpui_kit::IntoElement::into_any_element(
                        div().id("dummy-issues-view").size_full().child("Issues"),
                    )
                }),
            });
            Ok(())
        }
    }

    with_test_context("focus_branch_search_leaves_plugin_sidebar_view", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|window, cx| {
            cx.set_reduce_motion(true);
            app.update(cx, |app, cx| {
                app.plugins.register(Rc::new(DummyIssuesSidebarPlugin));
                app.mount_plugins(cx);
                app.active_sidebar_panel = crate::settings::SidebarPanel::Tags;
                app.open_plugin_sidebar_view("test.issues.view", window, cx);
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        assert_eq!(
            with_app(cx, |cx| app.read(cx).active_plugin_sidebar_view.clone()),
            Some("test.issues.view".to_owned())
        );

        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.focus_branch_search(window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let (active_plugin_view, active_panel, collapsed, search_focused) =
            cx.update(|window, cx| {
                let app_ref = app.read(cx);
                (
                    app_ref.active_plugin_sidebar_view.clone(),
                    app_ref.active_sidebar_panel,
                    app_ref
                        .active_tab()
                        .unwrap()
                        .read(cx)
                        .is_sidebar_collapsed(),
                    app_ref
                        .search_inputs
                        .sidebar_search_input
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window),
                )
            });
        assert_eq!(active_plugin_view, None);
        assert_eq!(active_panel, crate::settings::SidebarPanel::Local);
        assert!(!collapsed);
        assert!(
            search_focused,
            "focus_branch_search must focus the branch search input after leaving plugin sidebar view"
        );
    });
}

#[test]
fn switching_between_forge_and_non_forge_repos_updates_plugin_sidebar_visibility() {
    use crate::plugin::{
        PluginError, PluginRegistrar, ViewContribution, ViewSlot, WorkbenchPlugin,
    };
    use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _, div};
    use std::rc::Rc;

    struct ConditionalForgeSidebarPlugin;

    impl WorkbenchPlugin for ConditionalForgeSidebarPlugin {
        fn id(&self) -> &'static str {
            "test.conditional.forge"
        }

        fn display_name(&self) -> String {
            "Conditional Forge".into()
        }

        fn on_mount(
            &self,
            registrar: &mut PluginRegistrar<'_>,
            _cx: &mut gpui_kit::App,
        ) -> Result<(), PluginError> {
            registrar.register_view(
                ViewContribution {
                    id: "test.forge.issues",
                    plugin_id: self.id(),
                    slot: ViewSlot::SidebarSection,
                    title: "Issues".into(),
                    localized_title: None,
                    icon: gpui_kit::assets::IconName::MessageSquare,
                    order: 110,
                    is_visible: None,
                    debug_selector: None,
                    pane_render: None,
                    header_render: None,
                    on_activate: None,
                    render: Rc::new(|_ctx, _window, _cx| {
                        gpui_kit::IntoElement::into_any_element(
                            div()
                                .id("conditional-forge-issues")
                                .size_full()
                                .child("Issues"),
                        )
                    }),
                }
                .with_visibility(|ctx| {
                    ctx.active_repo.as_ref().is_some_and(|repo| {
                        repo.remotes.iter().any(|(_, url)| {
                            url.contains("github.com") || url.contains("gitlab.com")
                        })
                    })
                }),
            );
            Ok(())
        }
    }

    with_test_context("switching_forge_and_non_forge_sidebar_visibility", |cx| {
        rust_i18n::set_locale("en");
        let non_forge_repo = test_repo();
        let forge_repo = test_repo();
        let gh_host = ["github", "com"].join(".");
        let status = std::process::Command::new("git")
            .current_dir(&forge_repo.path)
            .args([
                "remote",
                "add",
                "origin",
                &format!("https://{gh_host}/acme/demo.git"),
            ])
            .status()
            .expect("add git remote");
        assert!(status.success());

        let (app, cx) = mount_repo_with_root(cx, &non_forge_repo);
        cx.update(|_, cx| {
            cx.set_reduce_motion(true);
            app.update(cx, |app, cx| {
                app.plugins.register(Rc::new(ConditionalForgeSidebarPlugin));
                app.mount_plugins(cx);
                cx.notify();
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let non_forge_tab_idx = with_app(cx, |cx| app.read(cx).tab_state.active_tab.unwrap());
        let has_issues_on_non_forge_initial = with_app(cx, |cx| {
            app.read(cx)
                .build_activity_bar_items(cx)
                .iter()
                .any(|item| item.id == "plugin-sidebar:test.forge.issues")
        });
        assert!(
            !has_issues_on_non_forge_initial,
            "non-Forge repo must not show Issues in activity bar initially"
        );

        // Open Forge repo in a second tab with its loaded snapshot -> Issues appears and can be activated.
        let forge_snapshot =
            load_snapshot(&forge_repo.path, &GitCli::default()).expect("load forge repo snapshot");
        let forge_tab_idx = cx.update(|_, cx| {
            let tab = cx.new(|_| RepoTab::new(2, forge_repo.path.clone()));
            tab.update(cx, |tab, cx| {
                tab.apply_snapshot(forge_snapshot);
                cx.notify();
            });
            app.update(cx, |app, cx| {
                app.push_test_repository_tab(2, tab, cx);
                let idx = app.tab_state.tabs.len() - 1;
                app.activate_app_tab(idx, cx);
                idx
            })
        });
        assert_ne!(forge_tab_idx, non_forge_tab_idx);
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let has_issues_on_forge = with_app(cx, |cx| {
            app.read(cx)
                .build_activity_bar_items(cx)
                .iter()
                .any(|item| item.id == "plugin-sidebar:test.forge.issues")
        });
        assert!(
            has_issues_on_forge,
            "Forge repo with GitHub remote must show Issues in activity bar"
        );

        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.open_plugin_sidebar_view("test.forge.issues", window, cx);
            });
        });
        cx.run_until_parked();
        assert_eq!(
            with_app(cx, |cx| app.read(cx).active_plugin_sidebar_view.clone()),
            Some("test.forge.issues".to_owned())
        );

        // Switch back to the non-Forge repo -> Issues must disappear AND active_plugin_sidebar_view must clear.
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.activate_app_tab(non_forge_tab_idx, cx);
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let (has_issues_after_switch_back, active_plugin_view_after_switch_back) =
            with_app(cx, |cx| {
                let app_ref = app.read(cx);
                (
                    app_ref
                        .build_activity_bar_items(cx)
                        .iter()
                        .any(|item| item.id == "plugin-sidebar:test.forge.issues"),
                    app_ref.active_plugin_sidebar_view.clone(),
                )
            });
        assert!(
            !has_issues_after_switch_back,
            "switching back to non-Forge repo must hide Issues from activity bar"
        );
        assert_eq!(
            active_plugin_view_after_switch_back, None,
            "switching back to non-Forge repo must clear stale active_plugin_sidebar_view"
        );
    });
}

#[test]
fn focus_branch_and_commit_search_select_all_existing_text_for_immediate_replace() {
    with_test_context("focus_search_selects_all_existing_text", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|_, cx| cx.set_reduce_motion(true));

        // Pre-populate both sidebar branch search and commit history search.
        cx.update(|window, cx| {
            let (sidebar_input, commit_input) = {
                let app_ref = app.read(cx);
                (
                    app_ref.search_inputs.sidebar_search_input.clone(),
                    app_ref.search_inputs.commit_search_input.clone(),
                )
            };
            sidebar_input.update(cx, |input, cx| {
                input.set_value("old-branch", window, cx);
            });
            commit_input.update(cx, |input, cx| {
                input.set_value("old-commit", window, cx);
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        // 1. Trigger focus_branch_search and immediately type/paste replacement text.
        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.focus_branch_search(window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        cx.simulate_input("new-branch");
        cx.run_until_parked();

        let branch_value = with_app(cx, |cx| {
            app.read(cx)
                .search_inputs
                .sidebar_search_input
                .read(cx)
                .value()
                .to_string()
        });
        assert_eq!(
            branch_value, "new-branch",
            "focus_branch_search must select all existing text so typing/pasting replaces it"
        );

        // 2. Trigger focus_commit_search (Ctrl+Shift+F) and immediately type/paste replacement text.
        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.focus_commit_search(window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        cx.simulate_input("new-commit");
        cx.run_until_parked();

        let commit_value = with_app(cx, |cx| {
            app.read(cx)
                .search_inputs
                .commit_search_input
                .read(cx)
                .value()
                .to_string()
        });
        assert_eq!(
            commit_value, "new-commit",
            "focus_commit_search (Ctrl+Shift+F) must select all existing text so typing/pasting replaces it"
        );
    });
}

#[test]
fn command_palette_async_keep_open_flag_propagates_to_filtered_rows() {
    rust_i18n::set_locale("en");
    let snapshot = sample_snapshot();
    let catalog = CommandPaletteCatalog::build(&snapshot);
    let dynamic = [
        githunk_ui::ui::PluginCommandItem {
            id: "forge.open_remote_url:demo".into(),
            category: "Forge".into(),
            label: "Open Remote Demo".into(),
            detail: None,
            icon: gpui_kit::assets::IconName::Globe,
            icon_path: None,
            keywords: vec!["remote".into()],
            disabled: false,
            shortcut: None,
            mru_key: None,
            async_keep_open: true,
        },
        githunk_ui::ui::PluginCommandItem {
            id: "forge.instant".into(),
            category: "Forge".into(),
            label: "Instant Action".into(),
            detail: None,
            icon: gpui_kit::assets::IconName::Globe,
            icon_path: None,
            keywords: vec!["instant".into()],
            disabled: false,
            shortcut: None,
            mru_key: None,
            async_keep_open: false,
        },
    ];

    let keep_open_filtered = catalog.filter_with_dynamic("> Open Remote Demo", &dynamic[..1]);
    let first_row = keep_open_filtered
        .first_enabled_row()
        .expect("expected async_keep_open row");
    assert!(keep_open_filtered.row_keeps_palette_open(first_row));

    let instant_filtered = catalog.filter_with_dynamic("> Instant Action", &dynamic[1..]);
    let instant_row = instant_filtered
        .first_enabled_row()
        .expect("expected instant row");
    assert!(!instant_filtered.row_keeps_palette_open(instant_row));
}

#[test]
fn command_palette_close_restores_app_focus_for_subsequent_shortcuts() {
    with_test_context("command_palette_close_restores_app_focus", |cx| {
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

        // Close palette via Escape; window focus must return to AppShell's focus_handle
        // instead of becoming None so global shortcuts like Ctrl+Shift+F work immediately.
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let (has_dialog, app_focused) = cx.update(|window, cx| {
            (
                window.has_active_dialog(cx),
                app.read(cx).focus_handle.is_focused(window),
            )
        });
        assert!(!has_dialog);
        assert!(
            app_focused,
            "closing desktop command palette must restore focus to AppShell"
        );
    });
}

#[test]
fn plugin_command_context_callbacks_do_not_reentrantly_panic_app_shell() {
    use crate::plugin::{
        CommandProvider, PluginContext, PluginError, PluginRegistrar, ViewContribution, ViewSlot,
        WorkbenchPlugin,
    };
    use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _, div};
    use std::rc::Rc;

    struct ReentrantCallbackPlugin;

    impl WorkbenchPlugin for ReentrantCallbackPlugin {
        fn id(&self) -> &'static str {
            "test.reentrant.plugin"
        }

        fn display_name(&self) -> String {
            "Reentrant Test Plugin".into()
        }

        fn on_mount(
            &self,
            registrar: &mut PluginRegistrar<'_>,
            _cx: &mut gpui_kit::App,
        ) -> Result<(), PluginError> {
            registrar.register_view(ViewContribution {
                id: "test.reentrant.view",
                plugin_id: self.id(),
                slot: ViewSlot::SidebarSection,
                title: "Reentrant View".into(),
                localized_title: None,
                icon: gpui_kit::assets::IconName::Globe,
                order: 120,
                is_visible: None,
                debug_selector: None,
                pane_render: None,
                header_render: None,
                on_activate: None,
                render: Rc::new(|_ctx, _window, _cx| {
                    gpui_kit::IntoElement::into_any_element(
                        div().id("reentrant-view").size_full().child("OK"),
                    )
                }),
            });
            struct ReentrantProvider;
            impl CommandProvider for ReentrantProvider {
                fn execute(
                    &self,
                    command_id: &str,
                    ctx: PluginContext,
                    window: &mut gpui_kit::Window,
                    cx: &mut gpui_kit::App,
                ) -> bool {
                    if command_id == "test.reentrant.trigger" {
                        (ctx.open_sidebar_view)("test.reentrant.view", window, cx);
                        (ctx.notify)(cx);
                        return true;
                    }
                    false
                }
            }
            registrar.register_command_provider(Rc::new(ReentrantProvider));
            Ok(())
        }
    }

    with_test_context("plugin_command_context_no_reentrant_panic", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|_, cx| {
            cx.set_reduce_motion(true);
            app.update(cx, |app, cx| {
                app.plugins.register(Rc::new(ReentrantCallbackPlugin));
                app.mount_plugins(cx);
                cx.notify();
            });
        });
        cx.run_until_parked();

        // Execute plugin command from inside `app.update(...)` — previously panicked with
        // `cannot update githunk_workbench::shell::AppShell while it is already being updated`.
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.execute_plugin_command("test.reentrant.trigger", window, cx);
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        assert_eq!(
            with_app(cx, |cx| app.read(cx).active_plugin_sidebar_view.clone()),
            Some("test.reentrant.view".to_owned())
        );
    });
}

#[test]
fn open_center_view_with_inspector_mounts_and_restores_default() {
    use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _, div};
    use std::rc::Rc;

    use gpui_kit::IntoElement as _;

    with_test_context(
        "open_center_view_with_inspector_mounts_and_restores_default",
        |cx| {
            rust_i18n::set_locale("en");
            let repo = test_repo();
            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.run_until_parked();

            let nav = app
                .read_with(cx, |app, _| {
                    app.plugins
                        .services()
                        .get::<githunk_plugin_api::ShellNavigatorKey>()
                        .map(|s| Rc::clone(&s.0))
                })
                .expect("shell navigator service");

            cx.update(|_, cx| {
                nav.open_center_view_with_inspector(
                    "test.center.with_inspector".to_owned(),
                    Rc::new(|_, _| {
                        div()
                            .debug_selector(|| "test-plugin-center".into())
                            .size_full()
                            .child("center")
                            .into_any_element()
                    }),
                    Some(Rc::new(|_, _| {
                        div()
                            .debug_selector(|| "test-plugin-inspector".into())
                            .size_full()
                            .child("inspector")
                            .into_any_element()
                    })),
                    cx,
                );
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));

            assert!(cx.debug_bounds("test-plugin-center").is_some());
            assert!(cx.debug_bounds("test-plugin-inspector").is_some());

            cx.update(|_, cx| {
                nav.close_center_view(Some("test.center.with_inspector"), cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));

            assert!(cx.debug_bounds("test-plugin-center").is_none());
            assert!(cx.debug_bounds("test-plugin-inspector").is_none());
        },
    );
}

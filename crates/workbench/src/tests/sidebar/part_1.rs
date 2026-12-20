use super::super::*;
use super::*;

#[test]
fn sidebar_collapses_to_a_rail_and_expands_without_losing_state() {
    with_test_context(
        "sidebar_collapses_to_a_rail_and_expands_without_losing_state",
        run_sidebar_collapse_and_expand,
    );
}

#[test]
fn activity_bar_switches_between_git_refs_and_file_tree_and_collapses_on_reclick() {
    with_test_context(
        "activity_bar_switches_between_git_refs_and_file_tree_and_collapses_on_reclick",
        run_activity_bar_switches_panels_and_collapses_on_reclick,
    );
}

#[test]
fn sidebar_drag_collapses_to_the_rail() {
    with_test_context(
        "sidebar_drag_collapses_to_the_rail",
        run_sidebar_drag_collapses_to_the_rail,
    );
}

#[test]
fn sidebar_drag_expands_from_the_rail() {
    with_test_context(
        "sidebar_drag_expands_from_the_rail",
        run_sidebar_drag_expands_from_the_rail,
    );
}

#[test]
fn sidebar_rail_appears_while_dragging() {
    with_test_context(
        "sidebar_rail_appears_while_dragging",
        run_sidebar_rail_appears_while_dragging,
    );
}

#[test]
fn sidebar_intermediate_drag_stays_expanded() {
    with_test_context(
        "sidebar_intermediate_drag_stays_expanded",
        run_sidebar_intermediate_drag_stays_expanded,
    );
}

#[test]
fn sidebar_shows_tags_stashes_remote_and_local_groups() {
    with_test_context(
        "sidebar_shows_tags_stashes_remote_and_local_groups",
        run_sidebar_groups_through_the_ui,
    );
}

#[test]
fn sidebar_right_click_opens_the_menu_on_the_first_press() {
    with_test_context(
        "sidebar_right_click_opens_the_menu_on_the_first_press",
        run_sidebar_right_click_opens_the_menu_on_the_first_press,
    );
}

#[test]
fn sidebar_context_menu_closes_and_reopens() {
    with_test_context(
        "sidebar_context_menu_closes_and_reopens",
        run_sidebar_context_menu_closes_and_reopens,
    );
}

#[test]
fn sidebar_context_menu_action_reuses_the_active_app_borrow() {
    with_test_context(
        "sidebar_context_menu_action_reuses_the_active_app_borrow",
        run_sidebar_context_menu_action_reuses_the_active_app_borrow,
    );
}

#[test]
fn sidebar_menu_button_keeps_the_menu_focused() {
    with_test_context(
        "sidebar_menu_button_keeps_the_menu_focused",
        run_sidebar_menu_button_keeps_the_menu_focused,
    );
}

#[test]
fn sidebar_right_click_on_the_row_menu_button_opens_the_menu() {
    with_test_context(
        "sidebar_right_click_on_the_row_menu_button_opens_the_menu",
        run_sidebar_right_click_on_the_row_menu_button_opens_the_menu,
    );
}

#[test]
fn sidebar_right_click_switches_rows_while_a_menu_is_open() {
    with_test_context(
        "sidebar_right_click_switches_rows_while_a_menu_is_open",
        run_sidebar_right_click_switches_rows_while_a_menu_is_open,
    );
}

#[test]
fn sidebar_branch_row_opens_the_commit_menu() {
    with_test_context(
        "sidebar_branch_row_opens_the_commit_menu",
        run_sidebar_branch_row_opens_the_commit_menu,
    );
}

#[test]
fn sidebar_right_click_keeps_the_open_menu() {
    with_test_context(
        "sidebar_right_click_keeps_the_open_menu",
        run_sidebar_right_click_keeps_the_open_menu,
    );
}

#[test]
fn sidebar_menu_button_opens_the_context_menu() {
    with_test_context(
        "sidebar_menu_button_opens_the_context_menu",
        run_sidebar_menu_button_opens_the_context_menu,
    );
}

#[test]
fn sidebar_context_menu_survives_a_scroll_without_travel() {
    with_test_context(
        "sidebar_context_menu_survives_a_scroll_without_travel",
        run_sidebar_context_menu_survives_a_scroll_without_travel,
    );
}

#[test]
fn repo_file_tree_lists_searches_toggles_and_opens_file_preview() {
    with_test_context(
        "repo_file_tree_lists_searches_toggles_and_opens_file_preview",
        run_repo_file_tree_lists_searches_and_opens_preview,
    );
}

#[test]
fn graph_scroll_reuses_sidebar_until_its_state_changes() {
    with_test_context(
        "graph_scroll_reuses_sidebar_until_its_state_changes",
        run_sidebar_cache_through_the_ui,
    );
}

#[test]
fn sidebar_rows_jump_to_their_commit_in_the_graph() {
    with_test_context(
        "sidebar_rows_jump_to_their_commit_in_the_graph",
        run_sidebar_commit_jump_through_the_ui,
    );
}

#[test]
fn sidebar_jump_keeps_the_graph_still_when_the_commit_is_visible() {
    with_test_context(
        "sidebar_jump_keeps_the_graph_still_when_the_commit_is_visible",
        run_sidebar_visible_jump_through_the_ui,
    );
}

#[test]
fn sidebar_custom_dash_grouping_renders_and_collapses_nested_folders() {
    with_test_context(
        "sidebar_custom_dash_grouping_renders_and_collapses_nested_folders",
        |cx| {
            let mut repo = test_repo();
            let cli = GitCli::default();
            let branch_name = "sprint1-dev-featWorkspaceSettings";
            cli.run(&repo.path, &["branch", branch_name])
                .expect("create nested branch fixture");
            repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload snapshot");

            let (app, cx) = mount_repo(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
            app.update(cx, |app, cx| {
                let id = app.settings_form.settings.branch_grouping_separator.rules()[0]
                    .id
                    .clone();
                app.set_branch_grouping_rule_pattern(id, "-".into(), cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            let tab_id = with_app(cx, |cx| {
                app.read(cx).active_tab().expect("active tab").read(cx).id
            });
            let root_folder = crate::state::repo_tab::SidebarFolderId::new(
                SidebarGroup::Local,
                vec!["sprint1".into()],
            );
            let dev_folder = crate::state::repo_tab::SidebarFolderId::new(
                SidebarGroup::Local,
                vec!["sprint1".into(), "dev".into()],
            );
            let root_id = sidebar_entry(tab_id, "Local", &root_folder.identity());
            let dev_id = sidebar_entry(tab_id, "Local", &dev_folder.identity());
            let leaf_id = sidebar_entry(tab_id, "Local", branch_name);

            assert!(element_exists(cx, root_id.clone()));
            assert!(element_exists(cx, dev_id.clone()));
            assert!(element_exists(cx, leaf_id.clone()));
            cx.update(|window, _| {
                let root_bounds = window.find(root_id.clone()).bounds();
                let dev_bounds = window.find(dev_id.clone()).bounds();
                let leaf_bounds = window.find(leaf_id.clone()).bounds();
                assert!(root_bounds.origin.y < dev_bounds.origin.y);
                assert!(dev_bounds.origin.y < leaf_bounds.origin.y);
            });

            cx.update(|window, cx| window.click(dev_id.clone(), cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            assert!(element_exists(cx, root_id));
            assert!(element_exists(cx, dev_id));
            assert!(!element_exists(cx, leaf_id));
        },
    );
}

#[test]
fn sidebar_fuzzy_search_filters_counts_expands_and_restores_groups() {
    with_test_context(
        "sidebar_fuzzy_search_filters_counts_expands_and_restores_groups",
        |cx| {
            let repo = sidebar_repo();
            let (app, cx) = mount_repo(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("active tab"));
            let tab_id = with_app(cx, |cx| tab.read(cx).id);
            let tag_entry = sidebar_entry(tab_id, "Tags", "v1.0.0");
            let feature_entry = sidebar_entry(tab_id, "Local", "feature/review");
            let main_entry = sidebar_entry(tab_id, "Local", "main");

            // Tags starts collapsed by default.
            assert!(!element_exists(cx, tag_entry.clone()));
            assert!(element_exists(cx, feature_entry.clone()));
            assert!(cx.debug_bounds("sidebar-search-control").is_some());
            assert!(cx.debug_bounds("sidebar-search-count").is_none());

            // Switch to Tags panel and search "v100" -> "v1.0.0".
            cx.update(|window, cx| window.click("activity-bar-tags", cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            let search_focus = with_app(cx, |cx| {
                app.read(cx)
                    .search_inputs
                    .sidebar_search_input
                    .read(cx)
                    .focus_handle(cx)
            });
            cx.update(|window, cx| search_focus.focus(window, cx));
            cx.simulate_input("v100");
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            assert!(cx.debug_bounds("sidebar-search-count").is_some());
            assert!(element_exists(cx, tag_entry.clone()));
            assert!(!element_exists(cx, main_entry.clone()));
            assert!(!element_exists(cx, feature_entry.clone()));
            with_app(cx, |cx| {
                let tab = tab.read(cx);
                assert_eq!(tab.sidebar_search_query(SidebarGroup::Tags), "v100");
                assert_eq!(tab.sidebar_search_query(SidebarGroup::Local), "");
            });

            // Switching from Tags to Local isolates the search input and list.
            cx.update(|window, cx| window.click("activity-bar-local", cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            with_app(cx, |cx| {
                assert_eq!(
                    app.read(cx)
                        .search_inputs
                        .sidebar_search_input
                        .read(cx)
                        .value()
                        .as_ref(),
                    ""
                );
            });
            assert!(element_exists(cx, main_entry.clone()));
            assert!(element_exists(cx, feature_entry.clone()));

            // Switching to Submodules and typing does not leak into Local.
            cx.update(|window, cx| window.click("activity-bar-submodules", cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            cx.update(|window, cx| search_focus.focus(window, cx));
            cx.simulate_input("sub-only");
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            with_app(cx, |cx| {
                let tab = tab.read(cx);
                assert_eq!(
                    tab.sidebar_search_query(SidebarGroup::Submodules),
                    "sub-only"
                );
                assert_eq!(tab.sidebar_search_query(SidebarGroup::Local), "");
                assert_eq!(tab.sidebar_search_query(SidebarGroup::Tags), "v100");
            });
            cx.update(|window, cx| window.click("activity-bar-local", cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            with_app(cx, |cx| {
                assert_eq!(
                    app.read(cx)
                        .search_inputs
                        .sidebar_search_input
                        .read(cx)
                        .value()
                        .as_ref(),
                    ""
                );
            });
            assert!(element_exists(cx, main_entry.clone()));

            // Switching back to Tags restores its previous search query.
            cx.update(|window, cx| window.click("activity-bar-tags", cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            with_app(cx, |cx| {
                assert_eq!(
                    app.read(cx)
                        .search_inputs
                        .sidebar_search_input
                        .read(cx)
                        .value()
                        .as_ref(),
                    "v100"
                );
            });

            // Unmatched query renders empty state.
            replace_search_input(cx, "zzz-no-match");
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            assert!(cx.debug_bounds("sidebar-search-empty").is_some());

            // Pressing Escape clears the sidebar search and restores original collapse state.
            cx.update(|window, cx| search_focus.focus(window, cx));
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            assert!(cx.debug_bounds("sidebar-search-count").is_none());
            assert!(cx.debug_bounds("sidebar-search-empty").is_none());
            assert!(element_exists(cx, tag_entry));
            cx.update(|window, cx| window.click("activity-bar-local", cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            assert!(element_exists(cx, feature_entry));
            with_app(cx, |cx| {
                assert_eq!(tab.read(cx).sidebar_search_query(SidebarGroup::Tags), "");
                assert_eq!(
                    tab.read(cx).sidebar_search_query(SidebarGroup::Submodules),
                    "sub-only"
                );
                assert!(tab.read(cx).is_sidebar_group_collapsed(SidebarGroup::Tags));
            });

            // Search query is isolated per tab.
            cx.update(|window, cx| search_focus.focus(window, cx));
            cx.simulate_input("review");
            cx.run_until_parked();
            let second = cx.new(|_| RepoTab::new(2, repo.path.clone()));
            second.update(cx, |second_tab, cx| {
                second_tab.apply_snapshot(repo.snapshot.clone());
                cx.notify();
            });
            app.update(cx, |app, cx| {
                app.push_test_repository_tab(2, second.clone(), cx);
                app.tab_state.active_tab = Some(1);
                cx.notify();
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            with_app(cx, |cx| {
                assert_eq!(
                    app.read(cx)
                        .search_inputs
                        .sidebar_search_input
                        .read(cx)
                        .value()
                        .as_ref(),
                    ""
                );
            });
            cx.update(|window, cx| window.click(("repo-tab", 1_u64), cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            with_app(cx, |cx| {
                assert_eq!(
                    app.read(cx)
                        .search_inputs
                        .sidebar_search_input
                        .read(cx)
                        .value()
                        .as_ref(),
                    "review"
                );
            });
        },
    );
}

#[test]
fn sidebar_remote_header_add_remote_dialog_and_validation() {
    with_test_context("sidebar_remote_header_add_remote", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo_with_parent();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(760.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
        let tab_id = with_app(cx, |cx| tab.read(cx).id);

        // Local and Remote are both visible in the unified Branches panel.
        // Right-clicking the Remote header opens the popup menu with "Add remote…".
        let remote_header_bounds = cx
            .debug_bounds("sidebar-header-remote")
            .expect("remote header laid out");
        cx.simulate_mouse_down(
            remote_header_bounds.center(),
            gpui_kit::MouseButton::Right,
            gpui_kit::Modifiers::default(),
        );
        cx.simulate_mouse_up(
            remote_header_bounds.center(),
            gpui_kit::MouseButton::Right,
            gpui_kit::Modifiers::default(),
        );
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(cx.update(|window, _| window.try_find("popup-menu").is_some()));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(cx.update(|window, _| window.try_find("popup-menu").is_none()));

        // Hovering the Remote header exposes the `+` button without toggling collapse.
        let header_bounds = cx
            .debug_bounds("sidebar-header-remote")
            .expect("remote header laid out");
        cx.simulate_mouse_move(header_bounds.center(), None, gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let add_bounds = cx
            .debug_bounds("sidebar-remote-add")
            .expect("remote header + button laid out");
        cx.simulate_click(add_bounds.center(), gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        // Submitting without a Fetch URL keeps the dialog open and shows validation inline.
        click_label(cx, crate::t!("remote_dialog.add_submit").as_ref());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("remote-dialog-error").is_some());

        clear_and_type_into(
            cx,
            "remote-fetch-url-input",
            "https://example.invalid/org/repo.git",
        );
        clear_and_type_into(
            cx,
            "remote-push-url-input",
            "git@example.invalid:org/repo.git",
        );
        click_label(cx, crate::t!("remote_dialog.add_submit").as_ref());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert!(!tab.is_sidebar_group_collapsed(SidebarGroup::Remote));
            let snapshot = tab.snapshot.as_ref().expect("snapshot reloaded");
            assert_eq!(snapshot.remotes.len(), 1);
            assert_eq!(snapshot.remotes[0].name, "origin");
            assert_eq!(
                snapshot.remotes[0].fetch_url,
                "https://example.invalid/org/repo.git"
            );
            assert_eq!(
                snapshot.remotes[0].push_url.as_deref(),
                Some("git@example.invalid:org/repo.git")
            );
        });
        assert!(element_exists(
            cx,
            sidebar_entry(tab_id, "Remote", "remote-host:origin")
        ));
    });
}

#[test]
fn sidebar_remote_host_menu_edit_copy_visibility_and_remove() {
    with_test_context("sidebar_remote_host_menu", |cx| {
        rust_i18n::set_locale("en");
        let mut repo = test_repo_with_remote();
        let cli = GitCli::default();
        cli.run(
            &repo.path,
            &[
                "remote",
                "set-url",
                "origin",
                "git@github.com:example/origin-repo.git",
            ],
        )
        .expect("set https-convertible origin url");
        reload_test_repo(&mut repo);

        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(760.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
        let tab_id = with_app(cx, |cx| tab.read(cx).id);

        // Local and Remote are both visible in the unified Branches panel.

        let origin_entry = sidebar_entry(tab_id, "Remote", "folder:Remote:6:origin");
        assert!(element_exists(cx, origin_entry.clone()));
        right_click_element(cx, origin_entry.clone());

        for expected in [
            crate::t!("sidebar_menu.fetch_remote", name = "origin").to_string(),
            crate::t!("sidebar_menu.edit_remote", name = "origin").to_string(),
            crate::t!("sidebar_menu.remove_remote", name = "origin").to_string(),
            crate::t!("sidebar_menu.hide").to_string(),
            crate::t!("sidebar_menu.solo").to_string(),
            crate::t!("sidebar_menu.copy_remote_link", name = "origin").to_string(),
        ] {
            assert!(menu_has_label(cx, &expected), "missing item {expected}");
        }

        // Copy link copies normalized web URL.
        click_label(
            cx,
            crate::t!("sidebar_menu.copy_remote_link", name = "origin").as_ref(),
        );
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert_eq!(
            cx.read_from_clipboard().and_then(|item| item.text()),
            Some("https://github.com/example/origin-repo".to_owned())
        );

        // Solo origin displays banner, then exiting clears it.
        right_click_element(cx, origin_entry.clone());
        click_label(cx, crate::t!("sidebar_menu.solo").as_ref());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("graph-solo-banner").is_some());
        with_app(cx, |cx| {
            assert_eq!(
                tab.read(cx).history_visibility().solo,
                vec![githunk_git_core::VisibilityTarget::Remote("origin".into())]
            );
        });
        cx.update(|window, cx| window.click("graph-solo-exit", cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| {
            assert!(tab.read(cx).history_visibility().is_empty());
        });

        // Hide origin hides remote commits cleanly.
        right_click_element(cx, origin_entry.clone());
        click_label(cx, crate::t!("sidebar_menu.hide").as_ref());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| {
            assert_eq!(
                tab.read(cx).history_visibility().hidden,
                vec![githunk_git_core::VisibilityTarget::Remote("origin".into())]
            );
        });
        cx.update(|window, cx| window.click("graph-solo-exit", cx));
        cx.run_until_parked();

        // Edit renames origin -> upstream and updates its fetch URL.
        right_click_element(cx, origin_entry);
        click_label(
            cx,
            crate::t!("sidebar_menu.edit_remote", name = "origin").as_ref(),
        );
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        clear_and_type_into(cx, "remote-name-input", "upstream");
        clear_and_type_into(
            cx,
            "remote-fetch-url-input",
            "https://gitlab.com/example/upstream-repo.git",
        );
        click_label(cx, crate::t!("remote_dialog.save_submit").as_ref());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| {
            let snapshot = tab.read(cx).snapshot.as_ref().unwrap();
            assert_eq!(snapshot.remotes.len(), 1);
            assert_eq!(snapshot.remotes[0].name, "upstream");
            assert_eq!(
                snapshot.remotes[0].fetch_url,
                "https://gitlab.com/example/upstream-repo.git"
            );
        });

        // Remove asks for confirmation before deleting the remote.
        let upstream_entry = sidebar_entry(tab_id, "Remote", "folder:Remote:8:upstream");
        right_click_element(cx, upstream_entry);
        click_label(
            cx,
            crate::t!("sidebar_menu.remove_remote", name = "upstream").as_ref(),
        );
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| {
            assert_eq!(tab.read(cx).snapshot.as_ref().unwrap().remotes.len(), 1);
        });
        click_label(cx, crate::t!("sidebar_menu.remove_remote_confirm").as_ref());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| {
            assert!(tab.read(cx).snapshot.as_ref().unwrap().remotes.is_empty());
        });
    });
}

#[test]
fn sidebar_branch_rows_suppress_focus_ring_after_click_or_menu_dismiss() {
    with_test_context(
        "sidebar_branch_rows_suppress_focus_ring_after_click_or_menu_dismiss",
        run_sidebar_branch_rows_suppress_focus_ring_after_click_or_menu_dismiss,
    );
}

#[test]
fn graph_stash_context_menu_matches_sidebar_and_menus_omit_top_title() {
    with_test_context(
        "graph_stash_context_menu_matches_sidebar_and_menus_omit_top_title",
        run_graph_stash_context_menu_matches_sidebar_and_menus_omit_top_title,
    );
}

#[test]
fn remote_and_graph_double_click_checkout_and_status_dismiss() {
    with_test_context(
        "remote_and_graph_double_click_checkout_and_status_dismiss",
        run_remote_and_graph_double_click_checkout_and_status_dismiss,
    );
}

#[test]
fn double_clicking_diverged_remote_branch_prompts_and_resets_local_like_gitkraken() {
    with_test_context(
        "double_clicking_diverged_remote_branch_prompts_and_resets_local_like_gitkraken",
        run_double_clicking_diverged_remote_branch_prompts_and_resets_local,
    );
}

#[test]
fn double_clicking_behind_remote_branch_with_clean_worktree_fast_forwards_without_prompt() {
    with_test_context(
        "double_clicking_behind_remote_branch_with_clean_worktree_fast_forwards_without_prompt",
        run_double_clicking_behind_remote_branch_with_clean_worktree_fast_forwards_without_prompt,
    );
}

#[test]
fn sync_search_inputs_do_not_drop_pending_debounced_typing() {
    with_test_context(
        "sync_search_inputs_do_not_drop_pending_debounced_typing",
        |cx| {
            let repo = sidebar_repo();
            let (app, cx) = mount_repo(cx, &repo);
            cx.run_until_parked();

            // Simulate a render cycle where the user has typed into the search boxes while
            // the debounced query has not yet been committed to RepoTab.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.sync_commit_search_input(window, cx);
                    app.sync_sidebar_search_input(window, cx);
                    app.search_inputs
                        .commit_search_input
                        .update(cx, |input, cx| {
                            input.set_value("pending-commit".to_owned(), window, cx);
                        });
                    app.search_inputs
                        .sidebar_search_input
                        .update(cx, |input, cx| {
                            input.set_value("pending-branch".to_owned(), window, cx);
                        });
                    // Reset RepoTab queries to simulate debounce still in flight before applying.
                    if let Some(tab) = app.active_tab() {
                        tab.update(cx, |tab, _| {
                            tab.set_commit_search_query(String::new());
                            tab.set_sidebar_search_query(SidebarGroup::Local, String::new());
                        });
                    }
                    app.search_inputs.commit_search_last_synced_query.clear();
                    app.search_inputs.sidebar_search_last_synced_query.clear();

                    // Re-running sync on subsequent renders must preserve the user's in-flight input.
                    app.sync_commit_search_input(window, cx);
                    app.sync_sidebar_search_input(window, cx);
                    assert_eq!(
                        app.search_inputs
                            .commit_search_input
                            .read(cx)
                            .value()
                            .as_ref(),
                        "pending-commit"
                    );
                    assert_eq!(
                        app.search_inputs
                            .sidebar_search_input
                            .read(cx)
                            .value()
                            .as_ref(),
                        "pending-branch"
                    );
                });
            });
        },
    );
}

#[test]
fn search_queries_apply_before_scope_sync_and_enter_flushes_pending_commit_search() {
    with_test_context(
        "search_queries_apply_before_scope_sync_and_enter_flushes_pending_commit_search",
        |cx| {
            let repo = sidebar_repo();
            let (app, cx) = mount_repo(cx, &repo);
            cx.run_until_parked();

            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.search_inputs.commit_search_input_scope = None;
                    app.search_inputs.sidebar_search_input_scope = None;

                    app.set_commit_search_query("initial".to_owned(), cx);
                    app.set_sidebar_search_query("main".to_owned(), cx);

                    let tab = app.active_tab().expect("active tab");
                    assert_eq!(tab.read(cx).commit_search_query(), "initial");
                    assert_eq!(
                        tab.read(cx).sidebar_search_query(SidebarGroup::Local),
                        "main"
                    );

                    app.search_inputs
                        .commit_search_input
                        .update(cx, |input, cx| {
                            input.set_value("second".to_owned(), window, cx);
                        });
                    tab.update(cx, |tab, _| {
                        tab.set_commit_search_query("initial".to_owned());
                    });

                    app.step_commit_search(true, cx);
                    assert_eq!(tab.read(cx).commit_search_query(), "second");
                });
            });
        },
    );
}

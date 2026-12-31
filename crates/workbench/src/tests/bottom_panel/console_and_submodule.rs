use super::super::*;
use super::*;

#[test]
fn dock_layout_icon_only_log_toggle_and_titlebar_settings_spacing() {
    with_test_context(
        "dock_layout_icon_only_log_toggle_and_titlebar_settings_spacing",
        run_dock_layout_icon_only_log_toggle_and_titlebar_settings_spacing,
    );
}

#[test]
fn status_bar_panel_toggles_collapse_and_expand_both_panels() {
    with_test_context(
        "status_bar_panel_toggles_collapse_and_expand_both_panels",
        run_status_bar_panel_toggles,
    );
}

#[test]
fn log_panel_height_is_unrestricted_and_persists_dock_settings() {
    with_test_context(
        "log_panel_height_is_unrestricted_and_persists_dock_settings",
        run_log_panel_height_is_unrestricted_and_persists_dock_settings,
    );
}

#[test]
fn status_bar_zoom_controls_and_actions_scale_ui_and_reset() {
    with_test_context(
        "status_bar_zoom_controls_and_actions_scale_ui_and_reset",
        run_status_bar_zoom_controls_and_actions_scale_ui_and_reset,
    );
}

#[test]
fn conflict_error_messages_are_recognized_without_false_positives() {
    use crate::app::is_conflict_error_message;

    for conflict_msg in [
        "merge conflicts require a dedicated conflict view",
        "CONFLICT (content): Merge conflict in src/lib.rs",
        "CONFLICT (submodule): Merge conflict in vendor/lib",
        "Automatic merge failed; fix conflicts and then commit the result.",
        "error: Committing is not possible because you have unmerged files.",
        "U\tvendor/lib\nvendor/lib: needs merge",
        "Failed to merge submodule vendor/lib",
        "hint: Please manually handle the merging of each conflicted submodule.\nhint: Disable this message with \"git config set advice.submoduleMergeConflict false\"",
        "error: could not apply 1234567... feature commit",
        "Resolve all conflicts manually, mark them as resolved",
        "无法加载差异：合并冲突",
    ] {
        assert!(
            is_conflict_error_message(conflict_msg),
            "expected conflict error to be detected: {conflict_msg:?}"
        );
    }

    for non_conflict_msg in [
        "fatal: not a git repository (or any of the parent directories): .git",
        "! [rejected] main -> main (fetch first)",
        "error: Your local changes to the following files would be overwritten by merge",
        "error: patch failed: src/lib.rs:10",
        "Permission denied (publickey).",
    ] {
        assert!(
            !is_conflict_error_message(non_conflict_msg),
            "expected non-conflict error not to match: {non_conflict_msg:?}"
        );
    }
}

#[test]
fn sync_repo_error_to_console_ignores_conflict_errors_and_opens_on_non_conflict_errors() {
    with_test_context(
        "sync_repo_error_to_console_ignores_conflict_errors_and_opens_on_non_conflict_errors",
        run_sync_repo_error_to_console_ignores_conflict_errors_and_opens_on_non_conflict_errors,
    );
}

#[test]
fn sync_repo_error_to_console_ignores_error_when_git_dir_has_merge_head() {
    with_test_context(
        "sync_repo_error_to_console_ignores_error_when_git_dir_has_merge_head",
        run_sync_repo_error_to_console_ignores_error_when_git_dir_has_merge_head,
    );
}

#[test]
fn conflicted_submodule_loads_submodule_diff_without_error_or_opening_log_panel() {
    with_test_context(
        "conflicted_submodule_loads_submodule_diff_without_error_or_opening_log_panel",
        run_conflicted_submodule_loads_submodule_diff_without_error_or_opening_log_panel,
    );
}

#[test]
fn conflicted_submodule_sidebar_menu_resolves_conflict() {
    with_test_context(
        "conflicted_submodule_sidebar_menu_resolves_conflict",
        run_conflicted_submodule_sidebar_menu_resolves_conflict,
    );
}

#[test]
fn non_conflict_submodule_diff_hides_conflict_resolution_bar() {
    with_test_context(
        "non_conflict_submodule_diff_hides_conflict_resolution_bar",
        run_non_conflict_submodule_diff_hides_conflict_resolution_bar,
    );
}

#[test]
fn push_rejected_dialog_suppresses_log_panel_and_pull_button_triggers_pull() {
    with_test_context(
        "push_rejected_dialog_suppresses_log_panel_and_pull_button_triggers_pull",
        run_push_rejected_dialog_suppresses_log_panel_and_pull_button_triggers_pull,
    );
}

#[test]
fn sync_repo_error_to_console_ignores_error_when_dialog_is_active() {
    with_test_context(
        "sync_repo_error_to_console_ignores_error_when_dialog_is_active",
        run_sync_repo_error_to_console_ignores_error_when_dialog_is_active,
    );
}

#[test]
fn submodule_diff_and_preview_hashes_support_selection_and_copy() {
    with_test_context(
        "submodule_diff_and_preview_hashes_support_selection_and_copy",
        |cx| {
            let (repo, before_oid, after_oid) = prepare_updated_submodule_repo();
            let (app, cx) = mount_repo_with_root(cx, &repo);
            let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
                cx.run_until_parked();
                cx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                    window.draw(cx).clear(cx);
                });
            };

            app.update(cx, |app, cx| {
                app.select_path(PathBuf::from("vendor/lib"), false, cx);
            });
            draw_frames(cx);

            let before_copy_btn = cx
                .debug_bounds("diff-submodule-before-copy")
                .expect("diff-submodule-before-copy button should exist");
            assert!(cx.debug_bounds("diff-submodule-after-copy").is_some());
            cx.simulate_click(before_copy_btn.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            assert_eq!(
                cx.read_from_clipboard().and_then(|item| item.text()),
                Some(before_oid.clone())
            );

            // Drag-select the `after_oid` text in `diff-submodule-after-oid` and copy with Cmd/Ctrl+C.
            let after_oid_bounds = cx
                .debug_bounds("diff-submodule-after-oid")
                .expect("diff-submodule-after-oid text should exist");
            cx.update(|_, cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("stale".to_owned()));
            });
            let start = gpui_kit::point(
                after_oid_bounds.left() + gpui_kit::px(1.0),
                after_oid_bounds.center().y,
            );
            let end = gpui_kit::point(
                after_oid_bounds.right() - gpui_kit::px(1.0),
                after_oid_bounds.center().y,
            );
            cx.simulate_mouse_down(
                start,
                gpui_kit::MouseButton::Left,
                gpui_kit::Modifiers::default(),
            );
            cx.simulate_mouse_move(
                end,
                Some(gpui_kit::MouseButton::Left),
                gpui_kit::Modifiers::default(),
            );
            cx.simulate_mouse_up(
                end,
                gpui_kit::MouseButton::Left,
                gpui_kit::Modifiers::default(),
            );
            draw_frames(cx);
            #[cfg(target_os = "macos")]
            cx.simulate_keystrokes("cmd-c");
            #[cfg(not(target_os = "macos"))]
            cx.simulate_keystrokes("ctrl-c");
            cx.run_until_parked();
            let copied_from_diff = cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .expect("drag-selected diff submodule hash should copy");
            assert!(
                !copied_from_diff.is_empty() && after_oid.contains(&copied_from_diff),
                "expected selected diff submodule hash substring of `{after_oid}`, got `{copied_from_diff}`"
            );

            // Switch to submodule FilePreview and verify both Clipboard copy and drag-selection copy.
            app.update(cx, |app, cx| {
                app.open_repo_file(PathBuf::from("vendor/lib"), cx);
            });
            draw_frames(cx);
            assert!(cx.debug_bounds("file-preview-submodule").is_some());

            let preview_copy_btn = cx
                .debug_bounds("file-preview-submodule-copy")
                .expect("file-preview-submodule-copy button should exist");
            cx.simulate_click(preview_copy_btn.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            assert_eq!(
                cx.read_from_clipboard().and_then(|item| item.text()),
                Some(after_oid.clone())
            );

            let preview_oid_bounds = cx
                .debug_bounds("file-preview-submodule-oid")
                .expect("file-preview-submodule-oid text should exist");
            cx.update(|_, cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("stale".to_owned()));
            });
            let start = gpui_kit::point(
                preview_oid_bounds.left() + gpui_kit::px(1.0),
                preview_oid_bounds.center().y,
            );
            let end = gpui_kit::point(
                preview_oid_bounds.right() - gpui_kit::px(1.0),
                preview_oid_bounds.center().y,
            );
            cx.simulate_mouse_down(
                start,
                gpui_kit::MouseButton::Left,
                gpui_kit::Modifiers::default(),
            );
            cx.simulate_mouse_move(
                end,
                Some(gpui_kit::MouseButton::Left),
                gpui_kit::Modifiers::default(),
            );
            cx.simulate_mouse_up(
                end,
                gpui_kit::MouseButton::Left,
                gpui_kit::Modifiers::default(),
            );
            draw_frames(cx);
            #[cfg(target_os = "macos")]
            cx.simulate_keystrokes("cmd-c");
            #[cfg(not(target_os = "macos"))]
            cx.simulate_keystrokes("ctrl-c");
            cx.run_until_parked();
            let copied_from_preview = cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .expect("drag-selected preview submodule hash should copy");
            assert!(
                !copied_from_preview.is_empty() && after_oid.contains(&copied_from_preview),
                "expected selected preview submodule hash substring of `{after_oid}`, got `{copied_from_preview}`"
            );
        },
    );
}

#[test]
fn diff_open_submodule_button_enters_canonical_submodule_without_error() {
    with_test_context(
        "diff_open_submodule_button_enters_canonical_submodule_without_error",
        |cx| {
            let (repo, _, _) = prepare_updated_submodule_repo();
            let (app, cx) = mount_repo_with_root(cx, &repo);
            let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
                cx.run_until_parked();
                cx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                    window.draw(cx).clear(cx);
                });
            };

            app.update(cx, |app, cx| {
                app.select_path(PathBuf::from("vendor/lib"), false, cx);
            });
            draw_frames(cx);

            let open_btn = cx
                .debug_bounds("diff-open-submodule")
                .expect("diff-open-submodule button should be rendered");
            cx.simulate_click(open_btn.center(), gpui_kit::Modifiers::default());
            draw_frames(cx);

            let expected_sub_work =
                githunk_platform::canonicalize_path(&repo.path.join("vendor/lib"))
                    .expect("canonical submodule path");
            let expected_root = githunk_platform::canonicalize_path(&repo.path)
                .unwrap_or_else(|_| repo.path.clone());
            let repo_str = repo.path.display().to_string();
            let root_str = expected_root.display().to_string();
            let sub_str = expected_sub_work.display().to_string();
            with_app(cx, |cx| {
                let app_ref = app.read(cx);
                assert!(!app_ref.bottom_panel.log_panel_open);
                let tab = app_ref.active_tab().expect("active tab").read(cx);
                assert_eq!(tab.active_worktree, expected_sub_work);
                assert_eq!(tab.parent_stack, vec![expected_root]);
                assert_eq!(tab.error, None);
            });

            let repo_errors: Vec<_> = githunk_logger::app_log::entries()
                .into_iter()
                .filter(|entry| {
                    entry.level == githunk_logger::app_log::AppLogLevel::Error
                        && (entry.detail.contains(&repo_str)
                            || entry.detail.contains(&root_str)
                            || entry.detail.contains(&sub_str))
                })
                .collect();
            assert!(
                repo_errors.is_empty(),
                "entering submodule from diff view must not log app errors for this repo: {repo_errors:?}"
            );
        },
    );
}

#[test]
fn status_bar_log_toggle_works_in_hub_and_settings() {
    use crate::plugin::{
        PluginError, PluginRegistrar, ViewContribution, ViewSlot, WorkbenchPlugin,
    };
    use gpui_kit::{IntoElement as _, div};
    use std::rc::Rc;

    struct StubBottomTabsPlugin;
    impl WorkbenchPlugin for StubBottomTabsPlugin {
        fn id(&self) -> &'static str {
            "test.bottom_tabs"
        }
        fn display_name(&self) -> String {
            "Stub Bottom Tabs".into()
        }
        fn on_mount(
            &self,
            registrar: &mut PluginRegistrar<'_>,
            _cx: &mut gpui_kit::App,
        ) -> Result<(), PluginError> {
            registrar.register_view(
                ViewContribution::new(
                    "repo_log",
                    ViewSlot::BottomPanelTab,
                    "Repo Log",
                    gpui_kit::assets::IconName::Terminal,
                    Rc::new(|_, _, _| div().into_any_element()),
                )
                .with_order(20)
                .with_visibility(|ctx| ctx.active_repo.is_some()),
            );
            registrar.register_view(
                ViewContribution::new(
                    "app_log",
                    ViewSlot::BottomPanelTab,
                    "App Log",
                    gpui_kit::assets::IconName::FileText,
                    Rc::new(|_, _, _| div().into_any_element()),
                )
                .with_order(40),
            );
            Ok(())
        }
    }

    with_test_context("status_bar_log_toggle_works_in_hub_and_settings", |cx| {
        let (app, cx) = mount_empty(cx);
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.plugins.register(Rc::new(StubBottomTabsPlugin));
                app.mount_plugins(cx);
            });
        });
        let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
        };
        draw_frames(cx);

        // Hub page (no repository tab): status bar log toggle must be present.
        let toggle_bounds = cx
            .debug_bounds("status-bar-log-toggle")
            .expect("status-bar-log-toggle should be visible on hub page");
        assert!(cx.debug_bounds("non-repo-bottom-log-panel").is_none());

        // Clicking opens the bottom console panel and falls back from repo-only tab to app_log.
        app.update(cx, |app, _| {
            app.bottom_panel.bottom_panel_tab = githunk_ui::BottomPanelTab::new("repo_log");
        });
        cx.simulate_click(toggle_bounds.center(), gpui_kit::Modifiers::default());
        draw_frames(cx);
        with_app(cx, |cx| {
            let app_ref = app.read(cx);
            assert!(app_ref.bottom_panel.log_panel_open);
            assert!(!app_ref.bottom_panel.log_panel_minimized);
            assert!(app_ref.is_active_log_panel_open());
            assert_eq!(
                app_ref.bottom_panel.bottom_panel_tab,
                githunk_ui::BottomPanelTab::new("app_log")
            );
        });
        assert!(
            cx.debug_bounds("non-repo-bottom-log-panel").is_some(),
            "bottom log panel should mount on hub page"
        );

        // Minimizing and then clicking status-bar toggle expands the panel instead of closing it.
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.set_log_panel_minimized(true, window, cx);
            });
        });
        draw_frames(cx);
        with_app(cx, |cx| {
            let app_ref = app.read(cx);
            assert!(app_ref.is_active_log_panel_open());
            assert!(app_ref.is_active_log_panel_minimized());
        });
        cx.simulate_click(toggle_bounds.center(), gpui_kit::Modifiers::default());
        draw_frames(cx);
        with_app(cx, |cx| {
            let app_ref = app.read(cx);
            assert!(app_ref.is_active_log_panel_open());
            assert!(!app_ref.is_active_log_panel_minimized());
        });

        // Switching to Settings keeps both the status-bar toggle and bottom panel mounted.
        app.update(cx, |app, cx| {
            app.open_settings(cx);
        });
        draw_frames(cx);
        assert!(cx.debug_bounds("status-bar-log-toggle").is_some());
        assert!(
            cx.debug_bounds("non-repo-bottom-log-panel").is_some(),
            "bottom log panel should remain mounted on settings page"
        );

        // Clicking toggle again closes the bottom panel.
        let toggle_bounds = cx
            .debug_bounds("status-bar-log-toggle")
            .expect("status-bar-log-toggle should be visible on settings page");
        cx.simulate_click(toggle_bounds.center(), gpui_kit::Modifiers::default());
        draw_frames(cx);
        with_app(cx, |cx| {
            let app_ref = app.read(cx);
            assert!(!app_ref.bottom_panel.log_panel_open);
            assert!(!app_ref.is_active_log_panel_open());
        });
        assert!(cx.debug_bounds("non-repo-bottom-log-panel").is_none());
    });
}

#[test]
fn repo_toolbar_center_pills_are_horizontally_centered() {
    with_test_context(
        "repo_toolbar_center_pills_are_horizontally_centered",
        |cx| {
            let repo = test_repo();
            let (_app, cx) = mount_repo(cx, &repo);
            let toolbar_bounds = cx
                .debug_bounds("app-command-toolbar")
                .expect("app-command-toolbar should be rendered");
            let center_bounds = cx
                .debug_bounds("toolbar-center-pills")
                .expect("toolbar-center-pills should be rendered");
            let toolbar_center_x = f32::from(toolbar_bounds.center().x);
            let pills_center_x = f32::from(center_bounds.center().x);
            assert!(
                (toolbar_center_x - pills_center_x).abs() <= 2.0,
                "expected toolbar center pills ({pills_center_x}) to align with toolbar center ({toolbar_center_x})"
            );
        },
    );
}

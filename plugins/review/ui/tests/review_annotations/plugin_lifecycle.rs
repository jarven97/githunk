use githunk_plugin_activity::{
    ACTIVITY_PLUGIN_ID, ActivityControllerServiceKey, ActivityDimension, ActivityLaunchTarget,
};
use githunk_plugin_review_api::{
    REVIEW_INSPECTOR_VIEW_ID, REVIEW_PLUGIN_ID, REVIEW_REPORT_VIEW_ID,
};
use githunk_plugin_review_ui::{
    ReviewAddCommentCommand, ReviewClearBookmarkCommand, ReviewStartBranchBaseCommand,
    ReviewStartBranchIncrementalCommand, ReviewToggleAnnotationsCommand,
};
use githunk_shell_services::BuiltinPanelNavigatorKey;
use githunk_workbench::plugin::{CommandMarker as _, MenuTarget, ViewSlot};

use super::*;

#[test]
fn disabling_review_plugin_removes_all_review_ui_menus_and_commands_and_reenabling_restores_them() {
    with_test_context(
        "disabling_review_plugin_removes_all_review_ui_menus_and_commands_and_reenabling_restores_them",
        |cx| {
            rust_i18n::set_locale("en");
            let repo = review_commit_repo();
            let oid = repo.history.head.expect("head oid");
            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            app.update(cx, |app, cx| {
                app.select_commit(oid, cx);
                app.select_commit_path(PathBuf::from("src/app.rs"), cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            // 1. Active state: inspector pane, diff/branch/blame menus, gutter layer, and commands.
            assert!(
                cx.debug_bounds("review-bar-header").is_some(),
                "right-side review pane should render when ReviewPlugin is active"
            );
            with_app(cx, |cx| {
                let shell = app.read(cx);
                assert!(shell.plugins.services().has::<ReviewRuntimeServiceKey>());
                assert!(
                    shell
                        .plugin_views_for_slot(ViewSlot::InspectorSection)
                        .iter()
                        .any(|v| v.id == REVIEW_INSPECTOR_VIEW_ID)
                );
                assert!(
                    shell
                        .plugin_views_for_slot(ViewSlot::NavigationPage)
                        .iter()
                        .any(|v| v.id == REVIEW_REPORT_VIEW_ID)
                );
                assert!(
                    shell
                        .plugins
                        .services()
                        .get::<ActivityControllerServiceKey>()
                        .expect("activity controller mounted")
                        .enabled_dimensions()
                        .contains(&ActivityDimension::MonthlyReport)
                );
                let branch_items = shell.plugin_context_menu_items(MenuTarget::BranchItem, cx);
                let branch_ids: Vec<&str> = branch_items.iter().map(|i| i.id.as_str()).collect();
                assert!(branch_ids.contains(&ReviewStartBranchIncrementalCommand::ID));
                assert!(branch_ids.contains(&ReviewStartBranchBaseCommand::ID));
                assert!(branch_ids.contains(&ReviewClearBookmarkCommand::ID));
            });
            assert!(
                cx.update(|window, cx| app.update(cx, |app, cx| app
                    .diff_annotation_layer(window, cx)
                    .is_some())),
                "review diff gutter layer should be present while active"
            );

            // Open composer via Diff context menu so we also verify deactivation closes it.
            let l2_pt = cx
                .update(|window, _| window.within(("new", 1usize)).find("source").bounds())
                .center();
            right_click_point(cx, l2_pt);
            let add_label = "Add comment (L2)";
            assert!(
                cx.update(|window, _| window.try_find_by_label(add_label).is_some()),
                "diff context menu should show review item when active"
            );
            click_label(cx, add_label);
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            assert!(
                cx.debug_bounds("review-popover-content").is_some(),
                "clicking plugin diff menu item should open review composer"
            );

            // Toggle annotations command works while active.
            let before_visible =
                with_app(cx, |cx| review_runtime(&app, cx).annotations_visible(cx));
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.execute_plugin_command(ReviewToggleAnnotationsCommand::ID, window, cx);
                });
            });
            cx.run_until_parked();
            let after_toggle = with_app(cx, |cx| review_runtime(&app, cx).annotations_visible(cx));
            assert_eq!(after_toggle, !before_visible);

            // 2. Disable the review plugin.
            app.update(cx, |app, cx| {
                app.set_plugin_enabled(REVIEW_PLUGIN_ID, false, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            // Open composer/popover closed, right-side review pane removed, gutter layer absent.
            assert!(
                cx.debug_bounds("review-popover-content").is_none(),
                "disabling review plugin should close any open review composer popover"
            );
            assert!(
                cx.debug_bounds("review-bar-header").is_none(),
                "disabling review plugin should remove the right-side review pane"
            );
            with_app(cx, |cx| {
                let shell = app.read(cx);
                assert!(!shell.plugins.services().has::<ReviewRuntimeServiceKey>());
                assert!(
                    !shell
                        .plugins
                        .services()
                        .has::<githunk_plugin_review_api::ReviewStoreServiceKey>()
                );
                assert!(
                    !shell
                        .plugin_views_for_slot(ViewSlot::InspectorSection)
                        .iter()
                        .any(|v| v.id == REVIEW_INSPECTOR_VIEW_ID)
                );
                assert!(
                    !shell
                        .plugin_views_for_slot(ViewSlot::NavigationPage)
                        .iter()
                        .any(|v| v.id == REVIEW_REPORT_VIEW_ID)
                );
                assert!(
                    !shell
                        .plugins
                        .services()
                        .get::<ActivityControllerServiceKey>()
                        .expect("activity controller mounted")
                        .enabled_dimensions()
                        .contains(&ActivityDimension::MonthlyReport)
                );
                assert!(
                    shell
                        .plugin_context_menu_items(MenuTarget::BranchItem, cx)
                        .iter()
                        .all(|i| !i.id.starts_with("review.")),
                    "branch context menu should have no review items when disabled"
                );
            });
            assert!(
                cx.update(|window, cx| app.update(cx, |app, cx| app
                    .diff_annotation_layer(window, cx)
                    .is_none())),
                "review diff gutter layer should be None when disabled"
            );

            // Diff context menu has no review items when disabled.
            let diff_snap = cx
                .update(|window, cx| {
                    app.update(cx, |app, cx| app.prepare_diff_context_menu(window, cx))
                })
                .expect("diff context menu snapshot");
            assert!(!diff_snap.has_primary_plugin_item);
            assert!(
                diff_snap
                    .plugin_items
                    .iter()
                    .all(|i| !i.id.starts_with("review."))
            );
            right_click_point(cx, l2_pt);
            assert!(
                cx.update(|window, _| window.try_find_by_label(add_label).is_none()),
                "diff right-click menu should not render Add comment when disabled"
            );

            // Blame context menu has no review items when disabled.
            app.update(cx, |app, cx| app.toggle_diff_blame(cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            let blame_snap = cx
                .update(|window, cx| {
                    app.update(cx, |app, cx| app.prepare_blame_context_menu(2, window, cx))
                })
                .expect("blame context menu snapshot");
            assert!(!blame_snap.has_primary_plugin_item);
            assert!(
                blame_snap
                    .plugin_items
                    .iter()
                    .all(|i| !i.id.starts_with("review."))
            );
            app.update(cx, |app, cx| app.toggle_diff_blame(cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            // review.* command is a no-op while disabled.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.execute_plugin_command(ReviewToggleAnnotationsCommand::ID, window, cx);
                });
            });
            cx.run_until_parked();
            with_app(cx, |cx| {
                assert!(
                    !app.read(cx)
                        .plugins
                        .services()
                        .has::<ReviewRuntimeServiceKey>(),
                    "review.* commands must be no-op while ReviewPlugin is disabled"
                );
            });

            // 3. Re-enable the review plugin and verify all surfaces restore cleanly.
            app.update(cx, |app, cx| {
                app.set_plugin_enabled(REVIEW_PLUGIN_ID, true, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            assert!(
                cx.debug_bounds("review-bar-header").is_some(),
                "re-enabling review plugin should restore the right-side review pane"
            );
            assert!(cx.update(|window, cx| app.update(cx, |app, cx| {
                app.diff_annotation_layer(window, cx).is_some()
            })));
            let restored_diff_snap = cx
                .update(|window, cx| {
                    app.update(cx, |app, cx| app.prepare_diff_context_menu(window, cx))
                })
                .expect("restored diff context menu snapshot");
            assert!(restored_diff_snap.has_primary_plugin_item);
            assert!(
                restored_diff_snap
                    .plugin_items
                    .iter()
                    .any(|i| i.id == ReviewAddCommentCommand::ID)
            );
            with_app(cx, |cx| {
                let shell = app.read(cx);
                assert!(
                    shell
                        .plugin_views_for_slot(ViewSlot::NavigationPage)
                        .iter()
                        .any(|v| v.id == REVIEW_REPORT_VIEW_ID)
                );
                assert!(
                    shell
                        .plugins
                        .services()
                        .get::<ActivityControllerServiceKey>()
                        .expect("activity controller mounted")
                        .enabled_dimensions()
                        .contains(&ActivityDimension::MonthlyReport)
                );
                let branch_items = shell.plugin_context_menu_items(MenuTarget::BranchItem, cx);
                assert!(
                    branch_items
                        .iter()
                        .any(|i| i.id == ReviewStartBranchIncrementalCommand::ID)
                );
            });
            let restored_visible =
                with_app(cx, |cx| review_runtime(&app, cx).annotations_visible(cx));
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.execute_plugin_command(ReviewToggleAnnotationsCommand::ID, window, cx);
                });
            });
            cx.run_until_parked();
            assert_eq!(
                with_app(cx, |cx| review_runtime(&app, cx).annotations_visible(cx)),
                !restored_visible,
                "review.* commands should work again after re-enabling"
            );
        },
    );
}

#[test]
fn disabling_review_plugin_exits_and_hides_hub_monthly_report_and_reenabling_restores_it() {
    with_test_context(
        "disabling_review_plugin_exits_and_hides_hub_monthly_report_and_reenabling_restores_it",
        |cx| {
            rust_i18n::set_locale("en");
            let repo = review_commit_repo();
            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            // Open Hub -> Activity -> MonthlyReport.
            cx.update(|window, cx| {
                let (panel_nav, activity_ctrl) = app.update(cx, |app, cx| {
                    app.open_hub(cx);
                    (
                        app.plugins
                            .services()
                            .get::<BuiltinPanelNavigatorKey>()
                            .expect("panel navigator mounted"),
                        app.plugins
                            .services()
                            .get::<ActivityControllerServiceKey>()
                            .expect("activity controller mounted"),
                    )
                });
                panel_nav.0.open_hub_plugin_section(ACTIVITY_PLUGIN_ID, cx);
                activity_ctrl.open_target(
                    Some(ActivityLaunchTarget::MonthlyReport {
                        year: 2026,
                        month: 12,
                    }),
                    window,
                    cx,
                );
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            let dim_before = with_app(cx, |cx| {
                app.read(cx)
                    .plugins
                    .services()
                    .get::<ActivityControllerServiceKey>()
                    .expect("activity controller mounted")
                    .current_dimension(cx)
                    .expect("activity view mounted")
            });
            assert_eq!(dim_before, ActivityDimension::MonthlyReport);

            // Disable ReviewPlugin: exits MonthlyReport and removes its NavigationPage entry.
            app.update(cx, |app, cx| {
                app.set_plugin_enabled(REVIEW_PLUGIN_ID, false, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            let dim_after_disable = with_app(cx, |cx| {
                app.read(cx)
                    .plugins
                    .services()
                    .get::<ActivityControllerServiceKey>()
                    .expect("activity controller mounted")
                    .current_dimension(cx)
                    .expect("activity view mounted")
            });
            assert_ne!(
                dim_after_disable,
                ActivityDimension::MonthlyReport,
                "disabling review plugin should exit MonthlyReport dimension"
            );
            with_app(cx, |cx| {
                let shell = app.read(cx);
                assert!(
                    !shell
                        .plugins
                        .services()
                        .get::<ActivityControllerServiceKey>()
                        .expect("activity controller mounted")
                        .enabled_dimensions()
                        .contains(&ActivityDimension::MonthlyReport)
                );
            });

            // Re-enable ReviewPlugin: NavigationPage entry is restored.
            app.update(cx, |app, cx| {
                app.set_plugin_enabled(REVIEW_PLUGIN_ID, true, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            with_app(cx, |cx| {
                let shell = app.read(cx);
                assert!(
                    shell
                        .plugins
                        .services()
                        .get::<ActivityControllerServiceKey>()
                        .expect("activity controller mounted")
                        .enabled_dimensions()
                        .contains(&ActivityDimension::MonthlyReport)
                );
            });
        },
    );
}

#[test]
fn settings_hides_plugins_page_and_manages_feature_toggles_per_page() {
    with_test_context(
        "settings_hides_plugins_page_and_manages_feature_toggles_per_page",
        |cx| {
            let repo = review_commit_repo();
            let (app, cx) = mount_repo_with_root(cx, &repo);
            app.update(cx, |app, cx| {
                let page_count = app.plugin_settings_page_count();
                assert!(page_count > 0, "expected injected feature settings pages");
                assert_eq!(
                    app.settings_section_page_index(githunk_ui::SettingsSection::Shortcuts),
                    2 + page_count,
                    "shortcuts page should immediately follow General(0), Repository(1), and feature pages"
                );
                let review_ix = app
                    .plugin_settings_page_index("review")
                    .expect("review settings page should be registered");
                assert!(
                    review_ix >= 2 && review_ix < 2 + page_count,
                    "review settings page index {review_ix} should be in feature page range 2..{}",
                    2 + page_count
                );
                app.open_plugin_settings_page("review", cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            assert!(
                cx.update(|window, _| window.try_find("settings-feature-toggle-review").is_some()),
                "toggleable feature page should render its own enable/disable switch"
            );
            assert!(
                cx.update(|window, _| window.try_find("settings-plugin-toggle-review").is_none()),
                "legacy plugins manager toggle should no longer exist"
            );
        },
    );
}

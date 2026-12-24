use std::time::Duration;

use super::super::*;

#[gpui_kit::test]
fn branches_view_toggle_switches_tree_and_list_and_persists_settings(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut repo = test_repo_with_parent();
    let cli = GitCli::default();
    let head_hex = githunk_git_core::oid_hex(&repo.history.commits[0].oid);
    cli.run(&repo.path, &["branch", "feature/auth/login", &head_hex])
        .expect("create feature/auth/login branch");
    cli.run(
        &repo.path,
        &[
            "update-ref",
            "refs/remotes/origin/feature/remote-flat",
            &head_hex,
        ],
    )
    .expect("create remote branch");
    reload_test_repo(&mut repo);

    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(760.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx).settings_form.settings.branch_view_mode,
            githunk_ui::BranchViewMode::Tree
        );
    });
    // Tree mode renders the top-level "feature" folder for Local branches.
    assert!(element_exists(
        cx,
        sidebar_entry(tab_id, "Local", "folder:Local:7:feature")
    ));

    // Toggle to List mode via the header button.
    let toggle_bounds = cx.debug_bounds("sidebar-branches-view-toggle").unwrap();
    cx.simulate_click(toggle_bounds.center(), gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx).settings_form.settings.branch_view_mode,
            githunk_ui::BranchViewMode::List
        );
    });
    assert!(!element_exists(
        cx,
        sidebar_entry(tab_id, "Local", "folder:Local:7:feature")
    ));
    assert!(element_exists(
        cx,
        sidebar_entry(tab_id, "Local", "feature/auth/login")
    ));
    // Remote List mode retains the `origin` remote host while flattening the branch.
    assert!(element_exists(
        cx,
        sidebar_entry(tab_id, "Remote", "folder:Remote:6:origin")
    ));
    assert!(element_exists(
        cx,
        sidebar_entry(tab_id, "Remote", "origin/feature/remote-flat")
    ));
    assert!(!element_exists(
        cx,
        sidebar_entry(tab_id, "Remote", "folder:Remote:6:origin7:feature")
    ));
}

#[gpui_kit::test]
fn branches_sort_order_reorders_by_name_and_commit_time(cx: &mut gpui_kit::TestAppContext) {
    let mut repo = test_repo_with_parent();
    let cli = GitCli::default();
    let older_hex = githunk_git_core::oid_hex(&repo.history.commits[1].oid);
    let newer_hex = githunk_git_core::oid_hex(&repo.history.commits[0].oid);
    cli.run(&repo.path, &["branch", "alpha-old", &older_hex])
        .expect("create alpha-old branch");
    cli.run(&repo.path, &["branch", "zeta-new", &newer_hex])
        .expect("create zeta-new branch");
    reload_test_repo(&mut repo);

    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(760.)));
    cx.run_until_parked();
    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);

    // Explicitly switch to List mode and verify default NameAsc ordering.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.settings_form.settings.branch_view_mode = githunk_ui::BranchViewMode::List;
            app.settings_form.settings.branch_sort_order = githunk_ui::BranchSortOrder::NameAsc;
            cx.notify();
        });
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    let y_of = |cx: &mut gpui_kit::VisualTestContext, name: &str| {
        let bounds =
            cx.update(|window, _| window.find(sidebar_entry(tab_id, "Local", name)).bounds());
        f32::from(bounds.top())
    };
    assert!(y_of(cx, "alpha-old") < y_of(cx, "zeta-new"));

    // NameDesc reverses alphabetical order.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.settings_form.settings.branch_sort_order = githunk_ui::BranchSortOrder::NameDesc;
            cx.notify();
        });
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(y_of(cx, "zeta-new") < y_of(cx, "alpha-old"));

    // Ensure distinct tip timestamps and verify RecentFirst / OldestFirst.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let tab = app.active_tab().unwrap();
            tab.update(cx, |tab, cx| {
                if let Some(snapshot) = tab.snapshot.as_mut() {
                    snapshot.branch_tip_times = vec![
                        ("alpha-old".into(), 100),
                        ("main".into(), 200),
                        ("zeta-new".into(), 500),
                    ];
                    snapshot.sidebar_fingerprint = githunk_core::sidebar_fingerprint(snapshot);
                }
                cx.notify();
            });
            app.settings_form.settings.branch_sort_order = githunk_ui::BranchSortOrder::RecentFirst;
            cx.notify();
        });
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(y_of(cx, "zeta-new") < y_of(cx, "main"));
    assert!(y_of(cx, "main") < y_of(cx, "alpha-old"));

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.settings_form.settings.branch_sort_order = githunk_ui::BranchSortOrder::OldestFirst;
            cx.notify();
        });
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(y_of(cx, "alpha-old") < y_of(cx, "main"));
    assert!(y_of(cx, "main") < y_of(cx, "zeta-new"));
}

#[gpui_kit::test]
fn accordion_pane_collapses_smoothly_and_popover_materializes_branches(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo_with_parent();
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(760.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    // Regression: collapsed sidebar opened as popover must still materialize branch entries.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_sidebar_collapsed(true, window, cx);
        });
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.select_activity_bar_item(
                githunk_ui::ui::ActivityBarTarget::Builtin(
                    githunk_ui::settings::SidebarPanel::Local,
                ),
                window,
                cx,
            );
        });
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
    assert!(
        element_exists(cx, sidebar_entry(tab_id, "Local", "main")),
        "expected popover sidebar to materialize local branches while sidebar is collapsed"
    );

    // Re-dock sidebar and verify Local pane accordion collapse animates then settles.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_sidebar_collapsed(false, window, cx);
        });
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let initial_h = cx.debug_bounds("sidebar-header-remote").unwrap().top()
        - cx.debug_bounds("sidebar-header-local").unwrap().top();
    assert!(
        f32::from(initial_h) > 100.0,
        "expected expanded local pane height > 100px, got {initial_h:?}"
    );

    let local_header = cx.debug_bounds("sidebar-header-local").unwrap();
    cx.simulate_click(local_header.center(), gpui_kit::Modifiers::default());
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.executor().advance_clock(Duration::from_millis(48));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let mid_h = f32::from(
        cx.debug_bounds("sidebar-header-remote").unwrap().top()
            - cx.debug_bounds("sidebar-header-local").unwrap().top(),
    );
    assert!(
        mid_h > 40.0 && mid_h < f32::from(initial_h),
        "expected animated mid-collapse height between 40 and {initial_h:?}, got {mid_h}"
    );

    cx.executor().advance_clock(Duration::from_millis(500));
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let collapsed_h = f32::from(
        cx.debug_bounds("sidebar-header-remote").unwrap().top()
            - cx.debug_bounds("sidebar-header-local").unwrap().top(),
    );
    assert!(
        collapsed_h < 42.0,
        "expected settled collapsed pane height near header (~36px), got {collapsed_h}"
    );
}

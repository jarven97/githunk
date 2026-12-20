use super::super::*;

pub(super) fn run_sidebar_branch_row_opens_the_commit_menu(cx: &mut gpui_kit::TestAppContext) {
    rust_i18n::set_locale("en");
    let repo = sidebar_repo();
    let tip = repo.history.head.expect("test repository has HEAD");
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);

    right_click_element(cx, sidebar_entry(tab_id, "Remote", "origin/main"));
    assert!(
        menu_has_label(cx, &crate::t!("commit_menu.create_branch")),
        "a remote branch row shows the commit menu"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    let _ = tip;
    right_click_element(cx, sidebar_entry(tab_id, "Local", "main"));

    for label in [
        crate::t!("commit_menu.pull").to_string(),
        crate::t!("commit_menu.create_branch").to_string(),
        crate::t!("commit_menu.submenu_rewrite").to_string(),
        crate::t!("commit_menu.submenu_compare_review").to_string(),
        crate::t!("commit_menu.submenu_copy_patch").to_string(),
        crate::t!("commit_menu.submenu_tag").to_string(),
        crate::t!("commit_menu.rename_named", name = "main").to_string(),
    ] {
        assert!(
            menu_has_label(cx, &label),
            "a local branch row shows the unified branch + commit menu: {label}"
        );
    }
    hover_label(cx, crate::t!("commit_menu.submenu_rewrite").as_ref());
    assert!(menu_has_label(
        cx,
        crate::t!("commit_menu.cherry_pick").as_ref()
    ));
    hover_label(cx, crate::t!("commit_menu.submenu_copy_patch").as_ref());
    assert!(menu_has_label(
        cx,
        crate::t!("commit_menu.copy_branch").as_ref()
    ));
    hover_label(cx, crate::t!("commit_menu.submenu_tag").as_ref());
    assert!(menu_has_label(
        cx,
        crate::t!("commit_menu.create_tag").as_ref()
    ));
    hover_label(cx, crate::t!("commit_menu.submenu_compare_review").as_ref());
    assert!(menu_has_label(
        cx,
        crate::t!("review.menu.incremental").as_ref()
    ));
}

pub(super) fn run_sidebar_right_click_keeps_the_open_menu(cx: &mut gpui_kit::TestAppContext) {
    rust_i18n::set_locale("en");
    let repo = sidebar_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
    cx.update(|window, cx| window.click("activity-bar-tags", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let checkout_label = crate::t!("commit_menu.checkout_detached").to_string();

    right_click_element(cx, sidebar_entry(tab_id, "Tags", "v1.0.0"));
    assert!(menu_has_label(cx, &checkout_label), "the tag menu opens");

    right_click_element(cx, sidebar_entry(tab_id, "Tags", "v1.0.0"));
    assert!(
        menu_has_label(cx, &checkout_label),
        "right clicking an open row keeps its menu visible"
    );
}

/// A trackpad reports scroll events that carry no travel around a
/// two-finger click. Treating those as "the list moved" closed the menu the
/// same press had just opened, which read as the menu flashing and closing.
pub(super) fn run_sidebar_context_menu_survives_a_scroll_without_travel(
    cx: &mut gpui_kit::TestAppContext,
) {
    rust_i18n::set_locale("en");
    let repo = sidebar_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
    cx.update(|window, cx| window.click("activity-bar-tags", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let entry = sidebar_entry(tab_id, "Tags", "v1.0.0");
    let row = cx.update(|window, _| window.find(entry.clone()).bounds());
    let checkout_label = crate::t!("commit_menu.checkout_detached").to_string();

    right_click_element(cx, entry.clone());
    assert!(menu_has_label(cx, &checkout_label), "the tag menu opens");

    cx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::ScrollEvent {
                position: row.center(),
                delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
                    gpui_kit::px(0.0),
                    gpui_kit::px(0.0),
                )),
                modifiers: window.modifiers(),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(
        menu_has_label(cx, &checkout_label),
        "a scroll with no travel keeps the open menu"
    );

    cx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::ScrollEvent {
                position: row.center(),
                delta: gpui_kit::ScrollDelta::Lines(gpui_kit::point(0.0, -3.0)),
                modifiers: window.modifiers(),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(
        !menu_has_label(cx, &checkout_label),
        "a scroll that moves the list closes it"
    );
}

pub(super) fn run_repo_file_tree_lists_searches_and_opens_preview(
    cx: &mut gpui_kit::TestAppContext,
) {
    rust_i18n::set_locale("en");
    let mut repo = test_repo_with_directory_history();
    // Modify notes.txt so it has an unstaged change in the worktree.
    fs::write(repo.path.join("notes.txt"), "one\ntwo\nthree\nmodified\n").unwrap();
    reload_test_repo(&mut repo);

    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    cx.update(|window, cx| window.click("activity-bar-file-tree", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("repo-file-tree-panel").is_some());

    let files = with_app(cx, |cx| {
        app.read(cx)
            .active_tab()
            .expect("tab")
            .read(cx)
            .repo_files()
            .to_vec()
    });
    assert!(
        files
            .iter()
            .any(|p| p == std::path::Path::new("src/one.rs"))
    );
    assert!(files.iter().any(|p| p == std::path::Path::new("README.md")));

    // Toggle to List view.
    cx.update(|window, cx| window.click("repo-files-view-toggle", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    // Modified file shows its VS Code-style trailing Git status badge; clean file does not.
    assert!(cx.debug_bounds("repo-file-status:notes.txt").is_some());
    assert!(cx.debug_bounds("repo-file-status:README.md").is_none());

    // Clicking a clean file opens pure read-only FilePreview (not Diff).
    let readme_id = gpui_kit::SharedString::from("file:README.md");
    assert!(element_exists(
        cx,
        gpui_kit::ElementId::Name(readme_id.clone())
    ));
    cx.update(|window, cx| window.click(gpui_kit::ElementId::Name(readme_id), cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("file-preview-view").is_some());
    assert!(cx.debug_bounds("diff-view").is_none());
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().expect("tab").read(cx);
        assert_eq!(tab.center_view(), CenterView::FilePreview);
        assert_eq!(
            tab.file_preview_path(),
            Some(std::path::Path::new("README.md"))
        );
        assert!(tab.file_preview().is_some());
    });

    // Clicking a modified file in the left file tree STILL opens pure FilePreview (not Diff).
    let notes_id = gpui_kit::SharedString::from("file:notes.txt");
    cx.update(|window, cx| window.click(gpui_kit::ElementId::Name(notes_id), cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("file-preview-view").is_some());
    assert!(cx.debug_bounds("diff-view").is_none());
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().expect("tab").read(cx);
        assert_eq!(tab.center_view(), CenterView::FilePreview);
        assert_eq!(
            tab.file_preview_path(),
            Some(std::path::Path::new("notes.txt"))
        );
    });

    // Clicking Close returns to the Graph view.
    cx.update(|window, cx| window.click("file-preview-close", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("file-preview-view").is_none());
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().expect("tab").read(cx);
        assert_eq!(tab.center_view(), CenterView::Graph);
    });
}

pub(super) fn run_sidebar_cache_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
    let repo = search_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let sidebar_view = with_app(cx, |cx| app.read(cx).sidebar_view.clone());
    let invalidations = std::rc::Rc::new(std::cell::Cell::new(0));
    let observer_invalidations = invalidations.clone();
    let _sidebar_observer = cx.update(|_, cx| {
        cx.observe(&sidebar_view, move |_, _| {
            observer_invalidations.set(observer_invalidations.get() + 1);
        })
    });
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(320.)));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let graph_bounds = cx
        .debug_bounds("commit-history-scroll")
        .expect("graph viewport is laid out");
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::MouseMoveEvent {
                position: graph_bounds.center(),
                pressed_button: None,
                modifiers: window.modifiers(),
            }
            .to_platform_input(),
            cx,
        );
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let render_count = invalidations.get();
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::ScrollEvent {
                position: graph_bounds.center(),
                delta: gpui_kit::ScrollDelta::Lines(gpui_kit::point(0.0, -3.0)),
                modifiers: window.modifiers(),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert_eq!(
        invalidations.get(),
        render_count,
        "graph scrolling should reuse the cached sidebar",
    );
    assert!(
        with_app(cx, |cx| app.read(cx).graph_ui.commit_graph_offset_y) > 0.0,
        "the native wheel event should move the graph down",
    );
    assert!(
        with_app(cx, |cx| app
            .read(cx)
            .graph_ui
            .commit_graph_scroll
            .offset()
            .y)
            < gpui_kit::px(0.0),
        "the graph should use the scroll owner's negative downward offset",
    );
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::ScrollEvent {
                position: graph_bounds.center(),
                delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
                    gpui_kit::px(0.0),
                    gpui_kit::px(-10_000.0),
                )),
                modifiers: window.modifiers(),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let (row_height, commit_count) = with_app(cx, |cx| {
        let app = app.read(cx);
        let tab = app.active_tab().expect("graph tab");
        (
            gpui_kit::px(app.graph_ui.commit_graph_row_height),
            tab.read(cx).history().expect("graph history").commits.len(),
        )
    });
    let max_offset = row_height * commit_count as f32 - graph_bounds.size.height;
    assert_eq!(
        with_app(cx, |cx| app
            .read(cx)
            .graph_ui
            .commit_graph_scroll
            .offset()
            .y),
        gpui_kit::px(-f32::from(max_offset.max(gpui_kit::px(0.0)))),
        "scrolling past the end should stop with the last row at the viewport bottom",
    );

    let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
    cx.update(|window, cx| window.click("activity-bar-tags", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let expanded_count = invalidations.get();
    assert!(expanded_count > render_count);

    let mut snapshot = repo.snapshot.clone();
    snapshot.tags.push("refreshed-tag".into());
    snapshot.refs_fingerprint += 1;
    snapshot.sidebar_fingerprint += 1;
    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("sidebar tab");
        tab.update(cx, |tab, cx| {
            tab.apply_snapshot(snapshot);
            cx.notify();
        });
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let tab_id = with_app(cx, |cx| tab.read(cx).id);
    let refreshed_tag =
        gpui_kit::ElementId::Name(format!("sidebar-entry-{tab_id}-Tags-refreshed-tag").into());
    assert!(
        cx.update(|window, _| window.find(refreshed_tag).bounds())
            .size
            .height
            > gpui_kit::px(0.0),
        "a changed repository snapshot should refresh sidebar entries",
    );
}

pub(super) fn run_sidebar_commit_jump_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
    rust_i18n::set_locale("en");
    let repo = sidebar_jump_repo();
    let stash_oid = repo.snapshot.stashes.first().expect("fixture stash").oid;
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(560.)));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("repository tab"));
    let tab_id = with_app(cx, |cx| tab.read(cx).id);
    let branch_oid = with_app(cx, |cx| {
        commit_oid_by_subject(tab.read(cx), "Jump commit 2")
    });
    let tag_oid = with_app(cx, |cx| {
        commit_oid_by_subject(tab.read(cx), "Jump commit 3")
    });

    assert_sidebar_commit_jump(cx, &app, tab_id, "Local", "old-line", branch_oid);

    cx.update(|window, cx| window.click("activity-bar-tags", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert_sidebar_commit_jump(cx, &app, tab_id, "Tags", "v-early", tag_oid);

    cx.update(|window, cx| window.click("activity-bar-stashes", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert_sidebar_commit_jump(cx, &app, tab_id, "Stashes", "stash@{0}", stash_oid);
}

/// A sidebar row whose commit is already on screen must not move the graph:
/// only the selection changes.
pub(super) fn run_sidebar_visible_jump_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
    rust_i18n::set_locale("en");
    let repo = sidebar_jump_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(560.)));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("repository tab"));
    let tab_id = with_app(cx, |cx| tab.read(cx).id);
    let branch_oid = with_app(cx, |cx| {
        commit_oid_by_subject(tab.read(cx), "Jump commit 2")
    });
    let tag_oid = with_app(cx, |cx| {
        commit_oid_by_subject(tab.read(cx), "Jump commit 3")
    });

    // Scrolling to the branch first leaves its neighbouring tag row inside
    // the viewport, which is exactly the case that used to recenter.
    assert_sidebar_commit_jump(cx, &app, tab_id, "Local", "old-line", branch_oid);
    let offset_before = with_app(cx, |cx| app.read(cx).graph_ui.commit_graph_offset_y);
    assert!(offset_before > 0.0, "the first jump scrolls the graph");

    cx.update(|window, cx| window.click("activity-bar-tags", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let entry = sidebar_entry(tab_id, "Tags", "v-early");
    cx.update(|window, cx| window.click(entry, cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    with_app(cx, |cx| {
        let app = app.read(cx);
        let tab = app.active_tab().expect("repository tab");
        assert_eq!(
            tab.read(cx).selected_commit(),
            Some(tag_oid),
            "clicking a visible tag still selects its commit"
        );
        assert_eq!(
            app.graph_ui.commit_graph_offset_y, offset_before,
            "a commit that is already on screen should not move the graph"
        );
    });
}

pub(super) fn run_sidebar_branch_rows_suppress_focus_ring_after_click_or_menu_dismiss(
    cx: &mut gpui_kit::TestAppContext,
) {
    rust_i18n::set_locale("en");
    let repo = sidebar_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);

    let main_entry = sidebar_entry(tab_id, "Local", "main");
    let bounds = cx.update(|window, _| window.find(main_entry.clone()).bounds());
    cx.simulate_click(bounds.center(), gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(
        cx.debug_bounds("focus-ring").is_none(),
        "left-clicking a sidebar branch row must not paint a focus ring"
    );

    let feature_entry = sidebar_entry(tab_id, "Local", "feature/review");
    right_click_element(cx, feature_entry);
    assert!(cx.update(|window, _| window.try_find("popup-menu").is_some()));

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(cx.update(|window, _| window.try_find("popup-menu").is_none()));
    assert!(
        cx.debug_bounds("focus-ring").is_none(),
        "dismissing a sidebar context menu must not leave a focus ring on the row"
    );
}

pub(super) fn run_graph_stash_context_menu_matches_sidebar_and_menus_omit_top_title(
    cx: &mut gpui_kit::TestAppContext,
) {
    rust_i18n::set_locale("en");
    let mut repo = sidebar_repo();
    reload_test_repo(&mut repo);
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
    let tab_id = with_app(cx, |cx| tab.read(cx).id);

    cx.update(|window, cx| window.click("activity-bar-stashes", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    let stash_entry = sidebar_entry(tab_id, "Stashes", "stash@{0}");
    let stash_row_bounds = cx.update(|window, _| window.find(stash_entry.clone()).bounds());
    assert!(stash_row_bounds.size.width > gpui_kit::px(0.));

    right_click_element(cx, stash_entry);
    let apply_label = crate::t!("sidebar_menu.apply_stash", reference = "stash@{0}").to_string();
    let pop_label = crate::t!("sidebar_menu.pop_stash", reference = "stash@{0}").to_string();
    let drop_label = crate::t!("sidebar_menu.drop_stash").to_string();
    for expected in [&apply_label, &pop_label, &drop_label] {
        assert!(
            menu_has_label(cx, expected),
            "sidebar menu missing {expected}"
        );
    }
    assert!(
        !menu_has_label(cx, "stash@{0}"),
        "sidebar stash menu must not render a top title header"
    );

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    let stash_row = with_app(cx, |cx| {
        tab.read(cx)
            .history()
            .expect("history loaded")
            .commits
            .iter()
            .position(|commit| {
                commit
                    .refs
                    .iter()
                    .any(|reference| reference == "refs/stash")
            })
            .expect("stash commit in graph")
    });
    right_click_graph_row(cx, stash_row);
    for expected in [&apply_label, &pop_label, &drop_label] {
        assert!(
            menu_has_label(cx, expected),
            "graph stash menu missing {expected}"
        );
    }
}

pub(super) fn run_remote_and_graph_double_click_checkout_and_status_dismiss(
    cx: &mut gpui_kit::TestAppContext,
) {
    rust_i18n::set_locale("en");
    let mut repo = test_repo_with_remote();
    let cli = GitCli::default();
    cli.run(&repo.path, &["switch", "main"]).unwrap();
    let base_oid = repo.history.commits[1].oid;
    let base_hex = githunk_git_core::oid_hex(&base_oid);
    cli.run(
        &repo.path,
        &[
            "update-ref",
            "refs/remotes/origin/sprint2-dev-fixDialogTooltip",
            &base_hex,
        ],
    )
    .unwrap();
    reload_test_repo(&mut repo);

    let (app, cx) = mount_repo_with_root(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
    let tab_id = with_app(cx, |cx| tab.read(cx).id);

    // Local and Remote are both visible in the unified Branches panel.

    let remote_entry = sidebar_entry(tab_id, "Remote", "origin/sprint2-dev-fixDialogTooltip");
    double_click_element(cx, remote_entry);
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert!(
            tab.error.is_none(),
            "sidebar remote checkout should succeed without error: {:?}",
            tab.error
        );
        assert_eq!(
            tab.snapshot.as_ref().map(|s| s.branch.as_str()),
            Some("sprint2-dev-fixDialogTooltip")
        );
    });

    let main_row = with_app(cx, |cx| {
        tab.read(cx)
            .history()
            .unwrap()
            .commits
            .iter()
            .position(|commit| {
                commit
                    .refs
                    .iter()
                    .any(|r| r == "main" || r == "HEAD -> main" || r == "refs/heads/main")
            })
            .expect("main commit in graph")
    });
    let visual_row = main_row + active_graph_wip_offset(cx);
    let bounds = cx
        .debug_bounds("commit-history-scroll")
        .expect("graph viewport laid out");
    let row_height = f32::from(rems(2.25).to_pixels(cx.update(|window, _| window.rem_size())));
    let ref_pill_pos = bounds.origin
        + gpui_kit::point(
            gpui_kit::px(36.0),
            gpui_kit::px(row_height * (visual_row as f32 + 0.5)),
        );
    double_click_at(cx, ref_pill_pos);
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert!(
            tab.error.is_none(),
            "graph double-click checkout should succeed without error: {:?}",
            tab.error
        );
        assert_eq!(
            tab.snapshot.as_ref().map(|s| s.branch.as_str()),
            Some("main")
        );
    });

    tab.update(cx, |tab, cx| {
        tab.notice = Some("Saved".into());
        tab.busy = Some("Working".into());
        tab.error = Some("fatal: simulated git error".into());
        cx.notify();
    });
    app.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("status-bar-status-message").is_none());
    assert!(cx.debug_bounds("status-bar-dismiss-status").is_none());
}

pub(super) fn run_double_clicking_diverged_remote_branch_prompts_and_resets_local(
    cx: &mut gpui_kit::TestAppContext,
) {
    rust_i18n::set_locale("en");
    let mut repo = test_repo_with_remote();
    let cli = GitCli::default();
    let remote_oid = repo.history.head.expect("HEAD exists");
    // Advance local `main` ahead of `origin/main` so local and remote diverge.
    fs::write(repo.path.join("notes.txt"), "one\ntwo\nthree\nlocal-only\n").unwrap();
    cli.run(&repo.path, &["add", "notes.txt"]).unwrap();
    cli.output(
        &repo.path,
        &[
            "-c",
            "user.name=GitHunk Tests",
            "-c",
            "user.email=githunk@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Local ahead commit",
        ],
        None,
    )
    .unwrap();
    reload_test_repo(&mut repo);
    assert_ne!(repo.history.head, Some(remote_oid));

    let (app, cx) = mount_repo_with_root(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
    let tab_id = with_app(cx, |cx| tab.read(cx).id);

    // Local and Remote are both visible in the unified Branches panel.

    // Double-clicking origin/main while local main is at a different commit opens GitKraken's
    // "Local branch already exists" dialog with "Reset Local to Here".
    let remote_entry = sidebar_entry(tab_id, "Remote", "origin/main");
    double_click_element(cx, remote_entry);
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(
        cx.debug_bounds("remote-checkout-diverged-dialog").is_some(),
        "diverged remote branch double-click should prompt like GitKraken"
    );
    assert!(
        cx.debug_bounds("remote-checkout-switch-local").is_none(),
        "already on local main, so Switch to Local button is omitted"
    );

    // Clicking "Reset Local to Here" resets local `main` to `origin/main`.
    click_label(cx, crate::t!("remote_checkout.reset_local").as_ref());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert!(tab.error.is_none(), "reset failed: {:?}", tab.error);
        let snapshot = tab.snapshot.as_ref().expect("snapshot reloaded");
        assert_eq!(snapshot.branch, "main");
        assert_eq!(snapshot.head, Some(remote_oid));
    });
}

pub(super) fn run_double_clicking_behind_remote_branch_with_clean_worktree_fast_forwards_without_prompt(
    cx: &mut gpui_kit::TestAppContext,
) {
    rust_i18n::set_locale("en");
    let mut repo = test_repo_with_remote();
    let cli = GitCli::default();
    let parent_oid = repo.history.commits[1].oid;
    let parent_hex = githunk_git_core::oid_hex(&parent_oid);
    let remote_oid = repo.history.head.expect("HEAD exists");
    cli.run(&repo.path, &["reset", "--hard", &parent_hex])
        .unwrap();
    reload_test_repo(&mut repo);
    assert_eq!(repo.history.head, Some(parent_oid));
    assert!(repo.snapshot.changes.is_empty());

    let (app, cx) = mount_repo_with_root(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
    let tab_id = with_app(cx, |cx| tab.read(cx).id);

    let remote_entry = sidebar_entry(tab_id, "Remote", "origin/main");
    double_click_element(cx, remote_entry);
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    assert!(
        cx.debug_bounds("remote-checkout-diverged-dialog").is_none(),
        "clean fast-forwardable local branch should not show the diverged prompt"
    );
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert!(tab.error.is_none(), "fast-forward failed: {:?}", tab.error);
        let snapshot = tab.snapshot.as_ref().expect("snapshot reloaded");
        assert_eq!(snapshot.branch, "main");
        assert_eq!(snapshot.head, Some(remote_oid));
    });
}

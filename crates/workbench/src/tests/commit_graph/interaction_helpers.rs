use super::super::*;

pub(super) fn run_commit_graph_header_and_rows_are_contiguous(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (_, cx) = mount_repo(cx, &repo);
    let header = cx
        .debug_bounds("commit-graph-column-header")
        .expect("graph header is laid out");
    let body = cx
        .debug_bounds("commit-graph-body")
        .expect("graph body is laid out");
    let viewport = cx
        .debug_bounds("commit-history-scroll")
        .expect("graph viewport is laid out");
    let indicator = cx
        .debug_bounds("commit-graph-horizontal-scroll")
        .expect("horizontal scroll indicator is laid out");

    assert_eq!(body.top(), header.bottom());
    assert_eq!(viewport.top(), body.top());
    assert_eq!(indicator.bottom(), body.bottom());
}

pub(super) fn run_graph_column_resize_and_reset_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let viewport = cx
        .debug_bounds("commit-history-scroll")
        .expect("graph viewport is laid out");
    let handle = gpui_kit::point(
        viewport.origin.x + gpui_kit::px(160.0),
        viewport.origin.y + gpui_kit::px(18.0),
    );

    drag(cx, handle, gpui_kit::px(40.0));
    with_app(cx, |cx| {
        let widths = app.read(cx).graph_ui.commit_graph_column_widths;
        assert_eq!(widths[0], 200.0);
        assert_eq!(widths[1], 200.0);
        assert_eq!(widths[2], 0.0);
        assert_eq!(widths[3], 164.0);
        assert_eq!(widths[4], 120.0);
        assert_eq!(widths[5], 76.0);
    });

    cx.update(|window, cx| window.double_click("commit-ref-resize-body", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let widths = app.read(cx).graph_ui.commit_graph_column_widths;
        assert_eq!(widths[0], 160.0);
        assert_eq!(widths[2], 0.0);
    });
}

pub(super) fn run_commit_comparison_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
    let repo = author_filter_repo();
    let (app, cx) = mount_repo(cx, &repo);
    #[cfg(target_os = "macos")]
    let modifiers = gpui_kit::Modifiers::command();
    #[cfg(not(target_os = "macos"))]
    let modifiers = gpui_kit::Modifiers::control();
    let commits = repo.history.commits.clone();
    let newer = commits[0].oid;
    let older = commits[1].oid;
    let rem = f32::from(cx.update(|window, _| window.rem_size()));

    click_graph_row(cx, 0, gpui_kit::Modifiers::default());
    cx.update(|window, cx| window.render_frame(cx));
    let single_card = cx
        .debug_bounds("commit-card")
        .expect("single commit renders the shared card");
    assert!(f32::from(single_card.size.height) <= 10.5 * rem);
    assert!(cx.debug_bounds("commit-card-a").is_none());
    assert!(cx.debug_bounds("commit-card-b").is_none());

    click_graph_row(cx, 0, modifiers);
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert_eq!(tab.comparison_pair(), None);
        assert_eq!(tab.selected_commits(), &[newer]);
    });
    assert!(cx.debug_bounds("commit-detail-title").is_some());
    assert!(cx.debug_bounds("comparison-diff").is_none());

    click_graph_row(cx, 1, modifiers);
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert_eq!(
            tab.comparison_pair(),
            Some(githunk_git_core::CommitPair::new(older, newer))
        );
        assert!(
            !tab.comparison_files(tab.comparison_pair().unwrap())
                .unwrap()
                .is_empty()
        );
        assert!(
            tab.comparison_diff()
                .is_some_and(|diff| !diff.patch.is_empty())
        );
        assert_eq!(tab.center_view(), CenterView::Graph);
    });
    assert!(cx.debug_bounds("commit-history-view").is_some());
    assert!(cx.debug_bounds("comparison-diff").is_none());
    assert!(cx.debug_bounds("diff-view").is_none());
    cx.update(|window, cx| window.render_frame(cx));
    for selector in ["commit-card-a", "commit-card-b"] {
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is laid out"));
        assert!(f32::from(bounds.size.height) <= 10.5 * rem);
    }

    fn settle(cx: &mut gpui_kit::VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    }

    settle(cx);
    assert!(
        cx.update(|window, _| window.try_find("file:src/lib.rs").is_none()),
        "nested files stay hidden while their directory is collapsed"
    );

    cx.update(|window, cx| window.click("dir:src", cx));
    settle(cx);
    assert!(cx.update(|window, _| window.try_find("file:src/lib.rs").is_some()));
    cx.update(|window, cx| window.click("dir:src", cx));
    settle(cx);
    assert!(cx.update(|window, _| window.try_find("file:src/lib.rs").is_none()));

    cx.update(|window, cx| window.click("toggle-all-commit-file-items", cx));
    settle(cx);
    assert!(cx.update(|window, _| window.try_find("file:src/lib.rs").is_some()));
    with_app(cx, |cx| {
        assert!(
            app.read(cx)
                .file_tree_diff
                .expanded_tree_items
                .contains(&gpui_kit::SharedString::from("dir:src"))
        );
    });
    cx.update(|window, cx| window.click("toggle-all-commit-file-items", cx));
    settle(cx);
    assert!(cx.update(|window, _| window.try_find("file:src/lib.rs").is_none()));

    cx.update(|window, cx| window.click("toggle-commit-files-view", cx));
    settle(cx);
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx).file_tree_diff.commit_file_tree_view,
            crate::ui::FileTreeView::List
        );
    });
    assert!(cx.update(|window, _| window.try_find("file:src/lib.rs").is_some()));
    assert!(cx.update(|window, _| window.try_find("dir:src").is_none()));
    cx.update(|window, cx| window.click("toggle-commit-files-view", cx));
    settle(cx);
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx).file_tree_diff.commit_file_tree_view,
            crate::ui::FileTreeView::Tree
        );
    });
    assert!(cx.update(|window, _| window.try_find("file:src/lib.rs").is_none()));

    cx.update(|window, cx| window.click("file:notes.txt", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert_eq!(
            tab.comparison_pair(),
            Some(githunk_git_core::CommitPair::new(older, newer))
        );
        assert_eq!(tab.center_view(), CenterView::Diff);
    });
    assert!(cx.debug_bounds("comparison-diff").is_none());
    assert!(cx.debug_bounds("diff-view").is_some());

    let original_patch = with_app(cx, |cx| {
        app.read(cx)
            .active_tab()
            .unwrap()
            .read(cx)
            .comparison_diff()
            .unwrap()
            .patch
            .clone()
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    cx.update(|window, cx| window.click("swap-comparison", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert_eq!(
            tab.comparison_pair(),
            Some(githunk_git_core::CommitPair::new(newer, older))
        );
        assert!(
            tab.comparison_diff()
                .is_some_and(|diff| diff.patch.contains("-Bob review"))
        );
        assert_eq!(tab.center_view(), CenterView::Graph);
    });
    assert!(cx.debug_bounds("comparison-diff").is_none());
    assert!(cx.debug_bounds("diff-view").is_none());

    cx.update(|window, cx| window.click("swap-comparison", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert_eq!(
            tab.comparison_pair(),
            Some(githunk_git_core::CommitPair::new(older, newer))
        );
        assert_eq!(tab.comparison_diff().unwrap().patch, original_patch);
    });
    assert!(cx.debug_bounds("comparison-diff").is_none());

    click_graph_row(cx, 2, gpui_kit::Modifiers::default());
    click_graph_row(cx, 1, modifiers);
    click_graph_row(cx, 0, modifiers);
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert_eq!(
            tab.comparison_pair(),
            Some(githunk_git_core::CommitPair::new(older, newer))
        );
        assert_eq!(tab.comparison_diff().unwrap().patch, original_patch);
        assert_eq!(tab.center_view(), CenterView::Graph);
    });
    assert!(cx.debug_bounds("comparison-diff").is_none());

    click_graph_row(cx, 2, gpui_kit::Modifiers::default());
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert_eq!(tab.comparison_pair(), None);
        assert!(tab.selected_commits().is_empty());
        assert_eq!(tab.selected_commit(), Some(commits[2].oid));
    });
    assert!(cx.debug_bounds("comparison-diff").is_none());
    assert!(cx.debug_bounds("commit-history-view").is_some());
}

pub(super) fn run_ctrl_click_adds_to_single_selection(cx: &mut gpui_kit::TestAppContext) {
    let repo = author_filter_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let commits = repo.history.commits.clone();
    let first = commits[0].oid;
    let second = commits[1].oid;

    click_graph_row(cx, 0, gpui_kit::Modifiers::default());
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert_eq!(tab.selected_commit(), Some(first));
        assert!(tab.selected_commits().is_empty());
    });

    click_graph_row(cx, 1, gpui_kit::Modifiers::control());
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert_eq!(tab.selected_commits(), &[first, second]);
        assert_eq!(
            tab.comparison_pair(),
            Some(githunk_git_core::CommitPair::new(second, first))
        );
        assert_eq!(tab.selected_commit(), Some(second));
    });
}

pub(super) fn run_commit_search_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
    let repo = search_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("commit-search-overlay").is_none());

    focus_commit_search_shortcut(cx);
    assert!(cx.debug_bounds("commit-search-overlay").is_some());
    assert!(cx.debug_bounds("commit-search-control").is_some());
    assert!(cx.debug_bounds("commit-search-previous").is_some());
    assert!(cx.debug_bounds("commit-search-next").is_some());
    cx.update(|window, cx| {
        assert!(
            app.read(cx)
                .search_inputs
                .commit_search_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        );
        window.draw(cx).clear(cx);
    });
    cx.simulate_input("graph");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
    let layout = with_app(cx, |cx| tab.read(cx).graph_layout().unwrap().clone());
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(tab.commit_search_query(), "graph");
        assert_eq!(tab.commit_search_match_count(), 3);
        assert_eq!(tab.commit_search_match_position(), Some(1));
        let first_match_oid = tab.commit_search_match_oid().unwrap();
        assert_eq!(tab.selected_commit(), Some(first_match_oid));
    });

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let matching_oid = with_app(cx, |cx| {
        let tab = tab.read(cx);
        let history = tab.history().unwrap();
        let graph_rows = githunk_git_core::matching_commit_indexes(history, "graph");
        let expected_oid = history.commits[graph_rows[1]].oid;
        assert_eq!(tab.commit_search_match_position(), Some(2));
        assert_eq!(tab.selected_commit(), Some(expected_oid));
        expected_oid
    });
    cx.simulate_keystrokes("shift-enter");
    cx.run_until_parked();
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(tab.commit_search_match_position(), Some(1));
        assert_eq!(tab.selected_commit(), tab.commit_search_match_oid());
    });
    cx.update(|window, cx| window.click("commit-search-next", cx));
    cx.run_until_parked();
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(tab.commit_search_match_position(), Some(2));
        assert_eq!(tab.selected_commit(), Some(matching_oid));
    });

    let short_oid = githunk_git_core::oid_hex(&matching_oid)[..7].to_owned();
    replace_search_input(cx, &short_oid);
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(tab.commit_search_match_count(), 1);
        assert_eq!(tab.commit_search_match_oid(), Some(matching_oid));
        assert_eq!(tab.selected_commit(), Some(matching_oid));
        assert!(std::sync::Arc::ptr_eq(tab.graph_layout().unwrap(), &layout));
        assert_eq!(tab.history().unwrap().commits.len(), 16);
    });

    replace_search_input(cx, "commit");
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(tab.commit_search_match_count(), 13);
        assert_eq!(tab.commit_search_match_position(), Some(1));
        assert_eq!(app.read(cx).graph_ui.commit_graph_offset_y, 0.0);
    });
    // Match 2 is already inside the viewport so stepping forward does not scroll.
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    with_app(cx, |cx| {
        assert_eq!(tab.read(cx).commit_search_match_position(), Some(2));
        assert_eq!(app.read(cx).graph_ui.commit_graph_offset_y, 0.0);
    });
    // Step down to match 13 (below the 640px viewport) to trigger scrolling.
    for _ in 0..11 {
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
    }
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let scrolled_offset = with_app(cx, |cx| {
        let app = app.read(cx);
        let tab = tab.read(cx);
        assert_eq!(tab.commit_search_match_position(), Some(13));
        assert!(app.graph_ui.commit_graph_offset_y > 0.0);
        app.graph_ui.commit_graph_offset_y
    });
    // Stepping back to an already-visible match leaves the scroll offset unchanged.
    cx.simulate_keystrokes("shift-enter");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    with_app(cx, |cx| {
        assert_eq!(tab.read(cx).commit_search_match_position(), Some(12));
        assert_eq!(app.read(cx).graph_ui.commit_graph_offset_y, scrolled_offset);
    });

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    with_app(cx, |cx| {
        assert_eq!(tab.read(cx).commit_search_query(), "");
        assert_eq!(tab.read(cx).commit_search_match_count(), 0);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("commit-search-overlay").is_none());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(
            !app.read(cx)
                .search_inputs
                .commit_search_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        );
    });

    focus_commit_search_shortcut(cx);
    cx.simulate_input("graph");
    cx.run_until_parked();
    let second = cx.new(|_| RepoTab::new(2, repo.path.clone()));
    second.update(cx, |tab, cx| {
        tab.apply_snapshot(repo.snapshot.clone());
        tab.apply_history(repo.history.clone(), repo.graph.clone());
        cx.notify();
    });
    app.update(cx, |app, cx| {
        app.push_test_repository_tab(2, second.clone(), cx);
        app.tab_state.active_tab = Some(1);
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    with_app(cx, |cx| {
        let active = app.read(cx).active_tab().unwrap();
        assert_eq!(active.read(cx).commit_search_query(), "");
        assert_eq!(
            app.read(cx)
                .search_inputs
                .commit_search_input
                .read(cx)
                .value()
                .as_ref(),
            ""
        );
    });
    cx.update(|window, cx| window.click(("repo-tab", 1_u64), cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    with_app(cx, |cx| {
        let active = app.read(cx).active_tab().unwrap();
        assert_eq!(active.read(cx).commit_search_query(), "graph");
        assert_eq!(
            app.read(cx)
                .search_inputs
                .commit_search_input
                .read(cx)
                .value()
                .as_ref(),
            "graph"
        );
    });
}

pub(super) fn run_commit_search_overlay_toggles_with_the_keyboard(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = search_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("commit-search-overlay").is_none());

    focus_commit_search_shortcut(cx);
    assert!(cx.debug_bounds("commit-search-overlay").is_some());
    cx.update(|window, cx| {
        assert!(app.read(cx).search_inputs.commit_search_open);
        assert!(
            app.read(cx)
                .search_inputs
                .commit_search_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        );
    });

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("commit-search-overlay").is_none());
    let root_focus = with_app(cx, |cx| app.read(cx).focus_handle.clone());
    with_app(cx, |cx| {
        assert!(!app.read(cx).search_inputs.commit_search_open);
        assert_eq!(
            app.read(cx)
                .active_tab()
                .unwrap()
                .read(cx)
                .commit_search_query(),
            ""
        );
    });
    cx.update(|window, cx| {
        assert!(
            !app.read(cx)
                .search_inputs
                .commit_search_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        );
        assert!(root_focus.is_focused(window));
    });
}

pub(super) fn run_commit_author_filter_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
    let repo = author_filter_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
    tab.update(cx, |tab, cx| {
        tab.show_graph();
        cx.notify();
    });
    app.update(cx, |_, cx| cx.notify());
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1600.), gpui_kit::px(900.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    with_app(cx, |cx| {
        assert_eq!(tab.read(cx).center_view(), CenterView::Graph)
    });
    assert!(cx.debug_bounds("commit-history-view").is_some());

    let layout = with_app(cx, |cx| tab.read(cx).graph_layout().unwrap().clone());
    let selected = with_app(cx, |cx| tab.read(cx).selected_commit());
    let commit_count = with_app(cx, |cx| tab.read(cx).history().unwrap().commits.len());
    let combo_state = with_app(cx, |cx| {
        app.read(cx)
            .search_inputs
            .commit_author_filter_comboboxes
            .values()
            .next()
            .expect("author combobox created")
            .clone()
    });
    cx.focus(&combo_state);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| {
        for _ in 0..6 {
            window.draw(cx).clear(cx);
        }
        assert!(window.try_find_by_label("Clear author filter").is_some());
    });
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert!(tab.commit_author_filter_active());
        assert_eq!(tab.commit_author_match_oids().len(), 1);
    });

    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(tab.commit_author_match_oids().len(), 2);
    });

    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        let clear = window
            .find_by_label("Clear author filter")
            .bounds()
            .center();
        window.pointer_down(clear, gpui_kit::MouseButton::Left, cx);
        window.pointer_up(clear, gpui_kit::MouseButton::Left, cx);
    });
    cx.run_until_parked();
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert!(!tab.commit_author_filter_active());
        assert!(tab.commit_author_match_oids().is_empty());
        assert_eq!(tab.selected_commit(), selected);
        assert_eq!(tab.history().unwrap().commits.len(), commit_count);
        assert!(std::sync::Arc::ptr_eq(tab.graph_layout().unwrap(), &layout));
    });
}

pub(super) fn run_wip_row_appears_only_with_changes_and_selects_working_tree(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    assert!(
        !repo.snapshot.changes.is_empty(),
        "fixture test_repo starts with uncommitted changes"
    );

    let (app, cx) = mount_repo(cx, &repo);
    assert!(
        cx.debug_bounds("commit-history-wip-row").is_some(),
        "dirty repo should render a WIP row at row 0"
    );

    click_graph_row(cx, 0, gpui_kit::Modifiers::default());
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap();
        assert!(tab.read(cx).selected_commit().is_some());
    });

    click_graph_visual_row(cx, 0, gpui_kit::Modifiers::default());
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap();
        assert_eq!(tab.read(cx).selected_commit(), None);
    });

    let cli = GitCli::default();
    cli.run(&repo.path, &["reset", "--hard", "HEAD"])
        .expect("reset fixture working tree");
    cli.run(&repo.path, &["clean", "-fd"])
        .expect("clean fixture untracked files");
    let snapshot = load_snapshot(&repo.path, &cli).expect("reload clean snapshot");
    assert!(snapshot.changes.is_empty());
    let clean_app = app.clone();
    clean_app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.apply_snapshot(snapshot);
            cx.notify();
        });
        app.sync_file_tree(cx);
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert_eq!(
        cx.debug_bounds("commit-history-wip-row"),
        None,
        "clean repo should not render a WIP row"
    );
}

pub(super) fn run_stash_changes_uses_commit_draft_message_and_clears_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut repo = test_repo();
    let cli = GitCli::default();
    fs::write(repo.path.join("notes.txt"), "one\nstash-me\n").expect("dirty working tree");
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload dirty snapshot");
    let (app, cx) = mount_repo(cx, &repo);

    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.set_commit_message("wip feature draft".into());
            cx.notify();
        });
    });
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx)
                .search_inputs
                .commit_summary_input
                .read(cx)
                .value()
                .as_ref(),
            "wip feature draft"
        );
    });

    app.update(cx, |app, cx| {
        app.stash_changes(false, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().expect("active tab");
        let tab = tab.read(cx);
        assert!(tab.commit_message().is_empty());
        assert!(
            app.read(cx)
                .search_inputs
                .commit_input
                .read(cx)
                .value()
                .is_empty()
        );
        assert!(tab.changes().is_empty());
        let stashes = &tab.snapshot.as_ref().expect("snapshot").stashes;
        assert!(
            stashes
                .iter()
                .any(|stash| stash.subject.contains("wip feature draft")),
            "expected stash message containing draft, got {stashes:?}"
        );
    });
}

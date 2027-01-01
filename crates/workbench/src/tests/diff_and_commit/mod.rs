mod commit_and_refresh;
mod conflicts_and_commit_box;
mod inline_diff_mode;
mod staging_and_diff_navigation;

use super::*;

fn run_unborn_repository_load(cx: &mut gpui_kit::TestAppContext) {
    let path = unborn_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (app, cx) = cx.add_window_view(crate::platform_host::new_test_desktop_app);
    app.update(cx, |app, cx| app.open_repository(path.clone(), cx));
    // Refs first, working tree second: two rounds of the executor.
    cx.run_until_parked();
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    with_app(cx, |cx| {
        let app = app.read(cx);
        let tab = app.active_tab().expect("unborn repository tab").read(cx);
        assert_eq!(tab.center_view(), CenterView::Graph);
        assert_eq!(
            tab.snapshot.as_ref().and_then(|snapshot| snapshot.head),
            None
        );
        assert_eq!(tab.changes().len(), 1);
        assert!(
            tab.history()
                .is_some_and(|history| history.commits.is_empty())
        );
        assert!(tab.diff().is_none());
    });
    assert!(cx.debug_bounds("commit-history-view").is_some());
    assert!(cx.debug_bounds("diff-view").is_none());
    assert!(cx.debug_bounds("commit-box").is_some());
    assert!(cx.debug_bounds("show-history-action").is_none());
    assert!(cx.update(|window, _| window.try_find("app-toolbar").is_some()));
    cx.update(|window, cx| window.click("file:staged:first.txt", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let tab = app
            .read(cx)
            .active_tab()
            .expect("unborn repository tab")
            .read(cx);
        assert_eq!(tab.center_view(), CenterView::Diff);
        assert!(tab.diff().is_some_and(|diff| diff.patch.contains("+first")));
    });
    assert!(cx.debug_bounds("diff-view").is_some());
    fs::remove_dir_all(path).expect("remove unborn test repository");
}

fn run_file_selection_loads_each_section_and_reopens_from_graph(cx: &mut gpui_kit::TestAppContext) {
    let mut repo = test_repo();
    let cli = GitCli::default();
    cli.run(&repo.path, &["add", "notes.txt"])
        .expect("stage partial change");
    fs::write(repo.path.join("notes.txt"), "one\ntwo\nthree\n")
        .expect("modify staged file in worktree");
    fs::create_dir(repo.path.join("src")).expect("create source directory");
    fs::write(repo.path.join("src/nested.rs"), "nested\nstaged\n")
        .expect("write staged nested change");
    cli.run(&repo.path, &["add", "src/nested.rs"])
        .expect("stage nested change");
    fs::write(
        repo.path.join("src/nested.rs"),
        "nested\nstaged\nworktree\n",
    )
    .expect("modify staged nested file in worktree");
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload partial snapshot");
    let (app, cx) = mount_repo(cx, &repo);
    let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());

    cx.update(|window, cx| window.click("file:staged:notes.txt", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(tab.center_view(), CenterView::Diff);
        assert!(tab.selected_change_is_staged());
        let patch = &tab.diff().expect("staged diff loaded").patch;
        assert!(patch.contains("+two\n"));
        assert!(!patch.contains("+three\n"));
    });

    cx.update(|window, cx| window.click("file:unstaged:notes.txt", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert!(!tab.selected_change_is_staged());
        let patch = &tab.diff().expect("unstaged diff loaded").patch;
        assert!(patch.contains("+three\n"));
        assert!(!patch.contains("+two\n"));
    });

    focus_commit_search_shortcut(cx);
    cx.update(|window, cx| window.click("file:unstaged:notes.txt", cx));
    cx.run_until_parked();
    with_app(cx, |cx| {
        assert_eq!(tab.read(cx).center_view(), CenterView::Diff);
        assert!(tab.read(cx).diff().is_some());
    });

    focus_commit_search_shortcut(cx);
    cx.update(|window, cx| window.click("dir:staged:src", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert!(!tab.selected_change_is_staged());
        assert_eq!(tab.selected_path(), Some(Path::new("notes.txt")));
    });
    assert!(
        cx.update(|window, _| window.try_find("file:staged:src/nested.rs").is_some()),
        "clicking a directory only expands it"
    );

    cx.update(|window, cx| window.click("dir:unstaged:src", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert!(!tab.selected_change_is_staged());
        assert_eq!(tab.selected_path(), Some(Path::new("notes.txt")));
    });
    assert!(
        cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_some()),
        "clicking a directory only expands it"
    );
    cx.update(|window, cx| window.click("file:unstaged:src/nested.rs", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.debug_bounds("diff-view").is_some());
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(tab.selected_path(), Some(Path::new("src/nested.rs")));
        let diff = tab.diff().expect("latest nested diff loaded");
        assert_eq!(diff.path, Path::new("src/nested.rs"));
        assert!(diff.patch.contains("+worktree\n"));
    });

    cx.update(|_, cx| {
        tab.update(cx, |tab, cx| {
            tab.clear_diff();
            tab.error = Some("test diff failure".into());
            cx.notify();
        });
    });
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.debug_bounds("diff-error").is_some());
    cx.update(|window, cx| window.click("file:unstaged:src/nested.rs", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.debug_bounds("diff-error").is_none());
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert!(tab.error.is_none());
        assert!(tab.diff().is_some());
    });
}

fn run_diff_toolbar_switches_mode_and_returns_to_the_graph(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);

    let focus_handle = with_app(cx, |cx| app.read(cx).focus_handle.clone());
    cx.update(|window, cx| focus_handle.focus(window, cx));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx)
                .active_tab()
                .expect("active repository tab")
                .read(cx)
                .center_view(),
            CenterView::Graph
        );
    });

    cx.update(|window, cx| window.click("file:unstaged:notes.txt", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.debug_bounds("diff-view").is_some());
    assert_eq!(diff_mode(cx, &app), DiffMode::Unified);

    cx.update(|window, cx| window.click("diff-mode-split", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(diff_mode(cx, &app), DiffMode::Split);

    cx.update(|window, cx| window.click("diff-mode-unified", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(diff_mode(cx, &app), DiffMode::Unified);

    cx.update(|window, cx| window.click("diff-next-change", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    cx.update(|window, cx| window.click("diff-previous-change", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx)
                .active_tab()
                .expect("active repository tab")
                .read(cx)
                .center_view(),
            CenterView::Diff
        );
    });
    assert!(cx.debug_bounds("diff-view").is_some());

    let focus_handle = with_app(cx, |cx| app.read(cx).focus_handle.clone());
    cx.update(|window, cx| focus_handle.focus(window, cx));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx)
                .active_tab()
                .expect("active repository tab")
                .read(cx)
                .center_view(),
            CenterView::Graph
        );
    });
    assert!(cx.debug_bounds("diff-view").is_none());
    assert!(cx.debug_bounds("commit-history-view").is_some());

    cx.update(|window, cx| window.click("file:unstaged:notes.txt", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.debug_bounds("diff-view").is_some());

    cx.update(|window, cx| window.click("diff-close", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx)
                .active_tab()
                .expect("active repository tab")
                .read(cx)
                .center_view(),
            CenterView::Graph
        );
    });
    assert!(cx.debug_bounds("diff-view").is_none());
    assert!(cx.debug_bounds("commit-history-view").is_some());
}

fn run_diff_mode_persists_across_files(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);

    cx.update(|window, cx| window.click("file:unstaged:notes.txt", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(diff_mode(cx, &app), DiffMode::Unified);

    cx.update(|window, cx| window.click("diff-mode-split", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(diff_mode(cx, &app), DiffMode::Split);
    assert_eq!(
        with_app(cx, |cx| app.read(cx).settings_form.settings.diff_mode),
        DiffMode::Split,
        "the chosen layout is written to the saved settings"
    );

    cx.update(|window, cx| window.click("file:unstaged:README.md", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(diff_mode(cx, &app), DiffMode::Split);

    cx.update(|window, cx| window.click("diff-mode-unified", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(diff_mode(cx, &app), DiffMode::Unified);

    cx.update(|window, cx| window.click("file:unstaged:notes.txt", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(diff_mode(cx, &app), DiffMode::Unified);
}

fn run_commit_file_selection_opens_the_central_diff(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo_with_parent();
    let (app, cx) = mount_repo(cx, &repo);
    let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
    click_graph_row(cx, 0, gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    cx.update(|window, cx| window.click("file:notes.txt", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(tab.center_view(), CenterView::Diff);
        let diff = tab.diff().expect("commit diff loaded");
        assert_eq!(diff.path, Path::new("notes.txt"));
        assert!(diff.patch.contains("+three\n"));
    });
    assert!(cx.debug_bounds("diff-view").is_some());

    focus_commit_search_shortcut(cx);
    cx.update(|window, cx| window.click("file:notes.txt", cx));
    cx.run_until_parked();
    with_app(cx, |cx| {
        assert_eq!(tab.read(cx).center_view(), CenterView::Diff);
        assert!(tab.read(cx).diff().is_some());
    });
}

fn run_commit_directory_toggles_without_opening_a_diff(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo_with_directory_history();
    let (app, cx) = mount_repo(cx, &repo);
    let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
    click_graph_row(cx, 0, gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(tab.center_view(), CenterView::Graph);
        assert_eq!(tab.selected_commit_path(), None);
        assert!(tab.diff().is_none());
    });
    assert!(cx.update(|window, _| window.try_find("file:src/one.rs").is_none()));
    assert!(cx.debug_bounds("diff-view").is_none());

    cx.update(|window, cx| window.click("dir:src", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.update(|window, _| window.try_find("file:src/one.rs").is_some()));
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(tab.center_view(), CenterView::Graph);
        assert_eq!(tab.selected_commit_path(), None);
        assert!(tab.diff().is_none());
    });
    assert!(cx.debug_bounds("diff-view").is_none());

    cx.update(|window, cx| window.click("dir:src", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.update(|window, _| window.try_find("file:src/one.rs").is_none()));
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(tab.center_view(), CenterView::Graph);
        assert_eq!(tab.selected_commit_path(), None);
        assert!(tab.diff().is_none());
    });
    assert!(cx.debug_bounds("diff-view").is_none());

    cx.update(|window, cx| window.click("dir:src", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    cx.update(|window, cx| window.click("file:src/one.rs", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(tab.selected_commit_path(), Some(Path::new("src/one.rs")));
        assert_eq!(tab.center_view(), CenterView::Diff);
        let diff = tab.diff().expect("commit file diff loaded");
        assert_eq!(diff.path, Path::new("src/one.rs"));
    });
    assert!(cx.debug_bounds("diff-view").is_some());
}

fn run_comparison_directory_toggles_without_opening_a_diff(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo_with_directory_history();
    let (app, cx) = mount_repo(cx, &repo);
    let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
    #[cfg(target_os = "macos")]
    let modifiers = gpui_kit::Modifiers::command();
    #[cfg(not(target_os = "macos"))]
    let modifiers = gpui_kit::Modifiers::control();
    click_graph_row(cx, 2, modifiers);
    click_graph_row(cx, 0, modifiers);
    cx.update(|_, cx| app.update(cx, |app, cx| app.swap_comparison(cx)));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let history = repo.history.commits.as_slice();
        assert_eq!(
            tab.read(cx).comparison_pair(),
            Some(githunk_git_core::CommitPair::new(
                history[0].oid,
                history[2].oid
            ))
        );
    });
    let preview_path = with_app(cx, |cx| {
        tab.read(cx)
            .comparison_selected_path()
            .map(Path::to_path_buf)
    })
    .expect("the comparison previews its first changed file");

    cx.update(|window, cx| window.click("dir:src", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.update(|window, _| window.try_find("file:src/one.rs").is_some()));
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(
            tab.comparison_selected_path(),
            Some(preview_path.as_path()),
            "clicking a directory keeps the previous file selection"
        );
        assert_eq!(tab.center_view(), CenterView::Graph);
        assert!(
            tab.comparison_diff()
                .is_none_or(|diff| diff.path != Path::new("src")),
            "clicking a directory does not load its merged diff"
        );
    });
    assert!(cx.debug_bounds("diff-view").is_none());

    cx.update(|window, cx| window.click("dir:src", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.update(|window, _| window.try_find("file:src/one.rs").is_none()));
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(
            tab.comparison_selected_path(),
            Some(preview_path.as_path()),
            "collapsing a directory keeps the previous file selection"
        );
        assert_eq!(tab.center_view(), CenterView::Graph);
        assert!(
            tab.comparison_diff()
                .is_none_or(|diff| diff.path != Path::new("src"))
        );
    });
    assert!(cx.debug_bounds("diff-view").is_none());

    cx.update(|window, cx| window.click("dir:src", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    cx.update(|window, cx| window.click("file:src/one.rs", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(
            tab.comparison_selected_path(),
            Some(Path::new("src/one.rs"))
        );
        assert_eq!(tab.center_view(), CenterView::Diff);
        let diff = tab.comparison_diff().expect("comparison file diff loaded");
        assert_eq!(diff.path, Path::new("src/one.rs"));
    });
    assert!(cx.debug_bounds("diff-view").is_some());
    assert!(cx.debug_bounds("comparison-diff").is_none());
}

fn run_file_clicks_replace_history_and_close_tabs_through_the_ui(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx).active_tab().unwrap().read(cx).center_view(),
            CenterView::Graph
        );
    });
    assert!(cx.debug_bounds("commit-history-view").is_some());
    assert!(cx.debug_bounds("diff-view").is_none());
    assert!(cx.debug_bounds("show-history-action").is_none());
    assert!(cx.debug_bounds("show-changes").is_none());

    let date_handle = cx
        .debug_bounds("commit-date-resize-header")
        .expect("date resize handle is laid out");
    drag(cx, date_handle.center(), gpui_kit::px(24.0));
    let widths = with_app(cx, |cx| app.read(cx).graph_ui.commit_graph_column_widths);
    assert_eq!(widths[CommitGraphColumn::Date.index()], 188.0);
    assert_eq!(widths[CommitGraphColumn::Author.index()], 96.0);

    cx.update(|window, cx| window.click("file:unstaged:notes.txt", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
    with_app(cx, |cx| {
        assert_eq!(tab.read(cx).center_view(), CenterView::Diff);
        let diff = tab.read(cx).diff().expect("commit diff is loaded");
        assert!(diff.rows.iter().any(|row| {
            matches!(row, DiffRow::CodeLine { content, .. } if content.as_ref() == "one")
        }));
    });
    assert!(cx.debug_bounds("commit-history-view").is_none());
    assert!(cx.debug_bounds("diff-view").is_some());
    assert!(cx.debug_bounds("show-history-action").is_none());
    assert!(cx.debug_bounds("show-changes").is_none());

    focus_commit_search_shortcut(cx);
    with_app(cx, |cx| {
        assert_eq!(tab.read(cx).center_view(), CenterView::Diff);
        assert!(app.read(cx).search_inputs.diff_search.is_any_open());
    });
    assert!(cx.debug_bounds("diff-search-bar").is_some());

    // First Escape closes diff search; second Escape returns to Graph.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    with_app(cx, |cx| {
        assert_eq!(tab.read(cx).center_view(), CenterView::Diff);
        assert!(!app.read(cx).search_inputs.diff_search.is_any_open());
    });
    assert!(cx.debug_bounds("diff-search-bar").is_none());

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    with_app(cx, |cx| {
        assert_eq!(tab.read(cx).center_view(), CenterView::Graph);
    });
    assert!(cx.debug_bounds("commit-history-view").is_some());
    assert!(cx.debug_bounds("show-history-action").is_none());
    assert!(cx.debug_bounds("show-changes").is_none());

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
    cx.update(|window, cx| window.render_frame(cx));
    let tab_bounds = cx.update(|window, _| window.find(("repo-tab", 1_u64)).bounds());
    cx.simulate_mouse_move(tab_bounds.center(), None, gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    cx.update(|window, cx| window.click(("close-app-tab", 1_u64), cx));
    with_app(cx, |cx| {
        let app = app.read(cx);
        assert_eq!(app.tab_state.tabs.len(), 1);
        assert_eq!(app.tab_state.active_tab, Some(0));
        assert_eq!(
            app.tab_state.tabs[0]
                .repository
                .as_ref()
                .unwrap()
                .read(cx)
                .id,
            2
        );
    });
}

fn run_file_staging_actions_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    assert!(cx.update(|window, _| window.try_find("unstage-all-changes").is_none()));
    let group = cx
        .debug_bounds("section-pane-header-unstaged")
        .expect("unstaged header bounds");
    let batch = cx.update(|window, _| window.find("stage-all-changes").bounds());
    assert!((group.center().y - batch.center().y).abs() <= gpui_kit::px(1.));

    cx.update(|window, cx| window.click("file:unstaged:notes.txt", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let row = cx.update(|window, _| window.find("file:unstaged:README.md").bounds());
    cx.simulate_mouse_move(row.center(), None, gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.update(|window, cx| window.click("file:unstaged:README.md:stage", cx));
    cx.run_until_parked();
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert_eq!(
            tab.selected_path(),
            Some(PathBuf::from("notes.txt").as_path())
        );
        let change = tab
            .changes()
            .iter()
            .find(|change| change.path == *"README.md")
            .unwrap();
        assert!(change.staged.is_some());
    });

    cx.update(|window, cx| window.draw(cx).clear(cx));
    let row = cx.update(|window, _| window.find("file:staged:README.md").bounds());
    cx.simulate_mouse_move(row.center(), None, gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.update(|window, cx| window.click("file:staged:README.md:stage", cx));
    cx.run_until_parked();
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert!(
            tab.changes()
                .iter()
                .find(|change| change.path == *"README.md")
                .unwrap()
                .staged
                .is_none()
        );
    });

    cx.update(|window, cx| window.click("stage-all-changes", cx));
    cx.run_until_parked();
    with_app(cx, |cx| {
        assert!(
            app.read(cx)
                .active_tab()
                .unwrap()
                .read(cx)
                .changes()
                .iter()
                .all(|change| change.staged.is_some())
        );
    });

    cx.update(|window, cx| window.click("unstage-all-changes", cx));
    cx.run_until_parked();
    with_app(cx, |cx| {
        assert!(
            app.read(cx)
                .active_tab()
                .unwrap()
                .read(cx)
                .changes()
                .iter()
                .all(|change| change.staged.is_none())
        );
    });
}

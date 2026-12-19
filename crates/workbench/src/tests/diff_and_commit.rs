use super::*;

#[test]
fn directory_diffs_combine_patches_files_and_statistics() {
    let first = FileDiff {
        path: "src/one.rs".into(),
        old_path: None,
        rows: Arc::new(Vec::new()),
        patch: Arc::new(
            concat!(
                "diff --git a/src/one.rs b/src/one.rs\n",
                "--- a/src/one.rs\n",
                "+++ b/src/one.rs\n",
                "@@ -1 +1 @@\n",
                "-one\n",
                "+first\n"
            )
            .to_owned(),
        ),
        full_patch: Arc::new(
            concat!(
                "diff --git a/src/one.rs b/src/one.rs\n",
                "--- a/src/one.rs\n",
                "+++ b/src/one.rs\n",
                "@@ -1 +1 @@\n",
                "-one\n",
                "+first\n"
            )
            .to_owned(),
        ),
        added: 1,
        removed: 1,
        fingerprint: 11,
        submodule: None,
        image: None,
        markdown_preview: None,
        markdown_before: None,
        conflict_stages: None,
    };
    let second = FileDiff {
        path: "src/nested/two.rs".into(),
        old_path: None,
        rows: Arc::new(Vec::new()),
        patch: Arc::new(
            concat!(
                "diff --git a/src/nested/two.rs b/src/nested/two.rs\n",
                "--- a/src/nested/two.rs\n",
                "+++ b/src/nested/two.rs\n",
                "@@ -0,0 +1,2 @@\n",
                "+two\n",
                "+three\n"
            )
            .to_owned(),
        ),
        full_patch: Arc::new(
            concat!(
                "diff --git a/src/nested/two.rs b/src/nested/two.rs\n",
                "--- a/src/nested/two.rs\n",
                "+++ b/src/nested/two.rs\n",
                "@@ -0,0 +1,2 @@\n",
                "+two\n",
                "+three\n"
            )
            .to_owned(),
        ),
        added: 2,
        removed: 0,
        fingerprint: 22,
        submodule: None,
        image: None,
        markdown_preview: None,
        markdown_before: None,
        conflict_stages: None,
    };
    let target = ActiveDiff::Worktree { path: "src".into() };
    let diffs = vec![first, second];
    let (combined, files) =
        combine_change_diffs(&target, diffs.clone()).expect("combine valid file patches");
    assert_eq!(combined.path, Path::new("src"));
    assert_eq!(combined.added, 3);
    assert_eq!(combined.removed, 1);
    assert_eq!(files.len(), 2);
    assert_eq!(
        combined.patch.matches("diff --git").count(),
        2,
        "file patches remain separate"
    );

    let (repeated, _) =
        combine_change_diffs(&target, diffs.clone()).expect("repeat the same combination");
    assert_eq!(combined.fingerprint, repeated.fingerprint);

    let other_target = ActiveDiff::Worktree {
        path: "other".into(),
    };
    let (other, _) =
        combine_change_diffs(&other_target, diffs).expect("combine patch for another target");
    assert_ne!(combined.fingerprint, other.fingerprint);
}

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

#[test]
fn unborn_repository_load_shows_staged_changes_and_commit_input() {
    with_test_context(
        "unborn_repository_load_shows_staged_changes_and_commit_input",
        run_unborn_repository_load,
    );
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

#[test]
fn file_staging_actions_do_not_select_files_and_update_the_repository() {
    with_test_context(
        "file_staging_actions_do_not_select_files_and_update_the_repository",
        run_file_staging_actions_through_the_ui,
    );
}

#[test]
fn stale_worktree_diff_completion_allows_the_same_file_to_reload() {
    with_test_context(
        "stale_worktree_diff_completion_allows_the_same_file_to_reload",
        |cx| {
            let repo = test_repo();
            let (app, cx) = mount_repo(cx, &repo);
            let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
            let (target, generation, worktree, diff_generation) = tab.update(cx, |tab, _| {
                tab.select("notes.txt".into());
                let target = ActiveDiff::Worktree {
                    path: "notes.txt".into(),
                };
                let diff_generation = tab.begin_diff_load(target.clone()).unwrap();
                (
                    target,
                    tab.generation,
                    tab.active_worktree.clone(),
                    diff_generation,
                )
            });
            fs::write(repo.path.join("notes.txt"), "one\nfresh\n").expect("update diff fixture");
            tab.update(cx, |tab, _| tab.generation += 1);
            let stale = githunk_git_core::FileDiff {
                path: "notes.txt".into(),
                old_path: None,
                rows: std::sync::Arc::new(Vec::new()),
                patch: std::sync::Arc::new("stale".to_owned()),
                full_patch: std::sync::Arc::new("stale".to_owned()),
                added: 0,
                removed: 0,
                fingerprint: 0,
                submodule: None,
                image: None,
                markdown_preview: None,
                markdown_before: None,
                conflict_stages: None,
            };
            app.update(cx, |app, cx| {
                app.finish_diff_load_timed(
                    tab.clone(),
                    target.clone(),
                    generation,
                    worktree,
                    diff_generation,
                    Ok((stale, Vec::new())),
                    None,
                    cx,
                );
            });
            assert!(with_app(cx, |cx| tab.read(cx).diff().is_none()));

            app.update(cx, |app, cx| app.load_diff(tab.clone(), cx));
            cx.run_until_parked();
            with_app(cx, |cx| {
                assert!(
                    tab.read(cx)
                        .diff()
                        .is_some_and(|diff| diff.patch.contains("+fresh"))
                );
            });
        },
    );
}

#[test]
fn stale_comparison_request_retries_after_returning_to_the_original_worktree() {
    with_test_context(
        "stale_comparison_request_retries_after_returning_to_the_original_worktree",
        |cx| {
            let repo = author_filter_repo();
            let (app, cx) = mount_repo(cx, &repo);
            let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
            let worktree_a = repo.path.clone();
            let worktree_b = repo.path.join("linked-worktree");
            let (pair, generation) = tab.update(cx, |tab, _| {
                let earlier = repo.history.commits[0].oid;
                let later = repo.history.commits[1].oid;
                tab.toggle_commit_selection(earlier);
                let pair = tab.toggle_commit_selection(later).unwrap();
                assert!(tab.begin_comparison_files_load(pair));
                (pair, tab.generation)
            });
            let request_key = with_app(cx, |cx| {
                (
                    tab.read(cx).id,
                    worktree_a.clone(),
                    Comparison::Commits(pair),
                )
            });
            app.update(cx, |app, _| {
                app.file_tree_diff
                    .comparison_file_requests
                    .insert(request_key.clone());
            });
            assert!(tab.update(cx, |tab, _| tab.begin_worktree_switch(worktree_b.clone())));
            let mut snapshot_b = repo.snapshot.clone();
            snapshot_b.context.work_dir = worktree_b.clone();
            snapshot_b.context.git_dir = worktree_b.join(".git");
            tab.update(cx, |tab, _| tab.apply_snapshot(snapshot_b));
            assert!(tab.update(cx, |tab, _| tab.begin_worktree_switch(worktree_a.clone())));
            tab.update(cx, |tab, _| tab.apply_snapshot(repo.snapshot.clone()));

            app.update(cx, |app, cx| {
                app.load_comparison_files(tab.clone(), Comparison::Commits(pair), cx)
            });
            with_app(cx, |cx| {
                assert!(
                    app.read(cx)
                        .file_tree_diff
                        .comparison_file_requests
                        .contains(&request_key)
                );
                assert!(tab.read(cx).comparison_files(pair).is_none());
            });
            app.update(cx, |app, cx| {
                app.file_tree_diff
                    .comparison_file_requests
                    .remove(&request_key);
                app.finish_comparison_files_load(
                    tab.clone(),
                    worktree_a,
                    Comparison::Commits(pair),
                    generation,
                    Ok(Vec::new()),
                    cx,
                );
            });
            cx.run_until_parked();

            with_app(cx, |cx| {
                let tab = tab.read(cx);
                assert!(!tab.comparison_files_loading(pair));
                assert!(
                    tab.comparison_files(pair)
                        .is_some_and(|files| !files.is_empty())
                );
                assert!(
                    app.read(cx)
                        .file_tree_diff
                        .comparison_file_requests
                        .is_empty()
                );
            });
        },
    );
}

#[test]
fn file_clicks_replace_history_and_close_tabs_through_the_ui() {
    with_test_context(
        "file_clicks_replace_history_and_close_tabs_through_the_ui",
        run_file_clicks_replace_history_and_close_tabs_through_the_ui,
    );
}

#[test]
fn file_selection_loads_each_section_and_reopens_from_graph() {
    with_test_context(
        "file_selection_loads_each_section_and_reopens_from_graph",
        run_file_selection_loads_each_section_and_reopens_from_graph,
    );
}

#[test]
fn diff_toolbar_switches_mode_and_returns_to_the_graph() {
    with_test_context(
        "diff_toolbar_switches_mode_and_returns_to_the_graph",
        run_diff_toolbar_switches_mode_and_returns_to_the_graph,
    );
}

#[test]
fn diff_mode_persists_across_files() {
    with_test_context(
        "diff_mode_persists_across_files",
        run_diff_mode_persists_across_files,
    );
}

#[test]
fn commit_file_selection_opens_the_central_diff() {
    with_test_context(
        "commit_file_selection_opens_the_central_diff",
        run_commit_file_selection_opens_the_central_diff,
    );
}

#[test]
fn commit_directory_toggles_without_opening_a_diff() {
    with_test_context(
        "commit_directory_toggles_without_opening_a_diff",
        run_commit_directory_toggles_without_opening_a_diff,
    );
}

#[test]
fn comparison_directory_toggles_without_opening_a_diff() {
    with_test_context(
        "comparison_directory_toggles_without_opening_a_diff",
        run_comparison_directory_toggles_without_opening_a_diff,
    );
}

#[test]
fn stage_all_stages_tracked_and_untracked_changes() {
    let repo = test_repo();
    let cli = GitCli::default();
    fs::create_dir(repo.path.join("src")).expect("create source directory");
    fs::write(repo.path.join("src/new.rs"), "new\n").expect("write untracked file");

    stage_all_changes(&cli, &repo.snapshot.context).expect("stage all changes");
    let snapshot = load_snapshot(&repo.path, &cli).expect("reload staged repository");

    assert!(!snapshot.changes.is_empty());
    assert!(snapshot.changes.iter().all(|change| change.is_staged()));
    assert!(
        snapshot
            .changes
            .iter()
            .any(|change| change.path.as_os_str() == "src/new.rs")
    );
}

#[test]
fn unstage_all_restores_the_worktree_changes_with_head() {
    let repo = test_repo();
    let cli = GitCli::default();
    stage_all_changes(&cli, &repo.snapshot.context).expect("stage all changes");

    unstage_all_changes(&cli, &repo.snapshot.context).expect("unstage all changes");
    let snapshot = load_snapshot(&repo.path, &cli).expect("reload unstaged repository");

    assert!(!snapshot.changes.is_empty());
    assert!(snapshot.changes.iter().all(|change| !change.is_staged()));
    assert!(
        snapshot
            .changes
            .iter()
            .all(|change| change.unstaged.is_some())
    );
}

#[test]
fn unstage_all_without_head_removes_only_the_index_entries() {
    let path = unborn_repo();
    let cli = GitCli::default();
    let snapshot = load_snapshot(&path, &cli).expect("load unborn repository");

    unstage_all_changes(&cli, &snapshot.context).expect("unstage unborn repository");
    let tracked = cli
        .output(&path, &["ls-files"], None)
        .expect("list unborn repository index");
    let reloaded = load_snapshot(&path, &cli).expect("reload unborn repository");

    assert!(
        String::from_utf8(tracked.stdout)
            .expect("UTF-8 index paths")
            .trim()
            .is_empty()
    );
    assert!(path.join("first.txt").is_file());
    assert!(reloaded.changes.iter().any(|change| {
        change.path.as_os_str() == "first.txt"
            && change.staged.is_none()
            && change.unstaged == Some(githunk_git_core::ChangeKind::Untracked)
    }));
    fs::remove_dir_all(path).expect("remove unborn test repository");
}

#[test]
fn changed_files_controls_expand_switch_view_and_run_bulk_operations() {
    with_test_context(
        "changed_files_controls_expand_switch_view_and_run_bulk_operations",
        |cx| {
            let mut repo = test_repo();
            fs::create_dir(repo.path.join("src")).expect("create source directory");
            fs::write(repo.path.join("src/nested.rs"), "nested\n").expect("write nested change");
            repo.snapshot = load_snapshot(&repo.path, &GitCli::default())
                .expect("reload nested test repository");
            let (app, cx) = mount_repo(cx, &repo);
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            assert!(
                cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_none())
            );
            cx.update(|window, cx| window.click("toggle-all-file-items", cx));
            cx.update(|window, cx| window.render_frame(cx));
            assert!(
                cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_some())
            );

            cx.update(|window, cx| window.click("toggle-all-file-items", cx));
            cx.update(|window, cx| window.render_frame(cx));
            assert!(
                cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_none())
            );
            cx.update(|window, cx| window.click("toggle-all-file-items", cx));
            cx.update(|window, cx| window.render_frame(cx));
            assert!(
                cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_some())
            );

            cx.update(|window, cx| window.click("toggle-changed-files-view", cx));
            cx.update(|window, cx| window.render_frame(cx));
            with_app(cx, |cx| {
                assert_eq!(
                    app.read(cx).file_tree_diff.file_tree_view,
                    crate::ui::FileTreeView::List
                );
            });
            assert!(
                cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_some())
            );
            assert!(cx.update(|window, _| window.try_find("expand-unstaged").is_none()));
            assert!(cx.update(|window, _| window.try_find("toggle-all-file-items").is_some()));

            cx.update(|window, cx| window.click("stage-all-changes", cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().unwrap().read(cx);
                assert!(tab.busy.is_none());
                assert!(!tab.changes().is_empty());
                assert!(tab.changes().iter().all(|change| change.is_staged()));
            });
            assert!(cx.update(|window, _| window.try_find("file:staged:src/nested.rs").is_some()));

            cx.update(|window, cx| window.click("unstage-all-changes", cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().unwrap().read(cx);
                assert!(tab.busy.is_none());
                assert!(tab.changes().iter().all(|change| !change.is_staged()));
                assert!(tab.changes().iter().all(|change| change.unstaged.is_some()));
            });
        },
    );
}

#[test]
fn directory_rows_expand_without_changing_the_selected_file_diff() {
    with_test_context(
        "directory_rows_expand_without_changing_the_selected_file_diff",
        |cx| {
            let mut repo = test_repo();
            fs::create_dir(repo.path.join("src")).expect("create source directory");
            fs::write(repo.path.join("src/nested.rs"), "nested\n").expect("write nested change");
            repo.snapshot = load_snapshot(&repo.path, &GitCli::default())
                .expect("reload nested test repository");
            let (app, cx) = mount_repo(cx, &repo);
            let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
            cx.update(|window, cx| window.render_frame(cx));

            with_app(cx, |cx| assert_eq!(tab.read(cx).selected_path(), None));
            assert!(
                cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_none())
            );

            cx.update(|window, cx| window.click("toggle-all-file-items", cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            assert!(
                cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_some())
            );

            cx.update(|window, cx| window.click("dir:unstaged:src", cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            with_app(cx, |cx| {
                let tab = tab.read(cx);
                assert_eq!(tab.selected_path(), None);
                assert!(tab.diff().is_none());
            });
            assert!(
                cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_none()),
                "clicking an expanded directory collapses it"
            );

            cx.update(|window, cx| window.click("dir:unstaged:src", cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            with_app(cx, |cx| assert_eq!(tab.read(cx).selected_path(), None));
            assert!(
                cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_some()),
                "clicking a collapsed directory expands it"
            );

            cx.update(|window, cx| window.click("file:unstaged:src/nested.rs", cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            with_app(cx, |cx| {
                let tab = tab.read(cx);
                assert_eq!(tab.selected_path(), Some(Path::new("src/nested.rs")));
                assert_eq!(tab.center_view(), CenterView::Diff);
                assert!(tab.diff().is_some());
            });

            cx.update(|window, cx| window.click("dir:unstaged:src", cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            with_app(cx, |cx| {
                assert_eq!(
                    tab.read(cx).selected_path(),
                    Some(Path::new("src/nested.rs"))
                );
            });

            cx.update(|window, cx| window.click("toggle-changed-files-view", cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            with_app(cx, |cx| {
                let app = app.read(cx);
                assert_eq!(
                    app.file_tree_diff.file_tree_view,
                    crate::ui::FileTreeView::List
                );
                assert_eq!(
                    app.active_tab().unwrap().read(cx).selected_path(),
                    Some(Path::new("src/nested.rs"))
                );
            });
            assert!(
                cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_some()),
                "list view shows flat file rows"
            );
            assert!(
                cx.update(|window, _| window.try_find("dir:unstaged:src").is_none()),
                "list view has no directory rows"
            );
        },
    );
}

#[test]
fn bulk_operation_completion_is_rejected_after_a_worktree_switch() {
    with_test_context(
        "bulk_operation_completion_is_rejected_after_a_worktree_switch",
        |cx| {
            let repo = test_repo();
            let (app, cx) = mount_repo(cx, &repo);
            let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
            app.update(cx, |app, cx| app.stage_all(cx));
            assert!(with_app(cx, |cx| tab.read(cx).busy.is_some()));

            let target = repo.path.join("other-worktree");
            assert!(tab.update(cx, |tab, _| tab.begin_worktree_switch(target.clone())));
            let mut target_snapshot = repo.snapshot.clone();
            target_snapshot.context.work_dir = target.clone();
            target_snapshot.context.git_dir = target.join(".git");
            target_snapshot.changes.clear();
            tab.update(cx, |tab, _| tab.apply_snapshot(target_snapshot));
            let generation = with_app(cx, |cx| tab.read(cx).generation);
            cx.run_until_parked();

            with_app(cx, |cx| {
                let tab = tab.read(cx);
                assert_eq!(tab.active_worktree, target);
                assert!(tab.busy.is_none());
                assert!(tab.changes().is_empty());
                assert_eq!(tab.generation, generation);
            });
        },
    );
}

#[test]
fn commit_message_textarea_grows_when_inspector_splitter_resizes() {
    with_test_context(
        "commit_message_textarea_grows_when_inspector_splitter_resizes",
        |cx| {
            let repo = test_repo();
            let (app, cx) = mount_repo(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(820.)));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            let header_before = cx
                .debug_bounds("commit-box-header")
                .expect("commit box header is laid out");
            let wrapper_before = cx
                .debug_bounds("commit-message")
                .expect("commit message wrapper is laid out");
            let input_before = with_app(cx, |cx| {
                app.read(cx)
                    .search_inputs
                    .commit_input
                    .read(cx)
                    .input_bounds()
                    .size
                    .height
            });

            let from = gpui_kit::point(header_before.center().x, header_before.top());
            let to = gpui_kit::point(from.x, from.y - gpui_kit::px(140.));
            cx.update(|window, cx| window.drag(from, to, cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            let wrapper_after = cx
                .debug_bounds("commit-message")
                .expect("commit message wrapper stays laid out");
            let input_after = with_app(cx, |cx| {
                app.read(cx)
                    .search_inputs
                    .commit_input
                    .read(cx)
                    .input_bounds()
                    .size
                    .height
            });

            assert!(
                wrapper_after.size.height > wrapper_before.size.height + gpui_kit::px(60.),
                "expected commit message wrapper height {:?} to grow well beyond {:?}",
                wrapper_after.size.height,
                wrapper_before.size.height,
            );
            assert!(
                input_after > input_before + gpui_kit::px(60.),
                "expected inner Textarea height {:?} to grow well beyond {:?}",
                input_after,
                input_before,
            );

            let focus = with_app(cx, |cx| {
                app.read(cx)
                    .search_inputs
                    .commit_input
                    .read(cx)
                    .focus_handle(cx)
            });
            cx.update(|window, cx| focus.focus(window, cx));
            cx.simulate_input("Subject line\nBody details");
            cx.run_until_parked();
            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().expect("active tab").read(cx);
                assert_eq!(tab.commit_message(), "Subject line\nBody details");
            });
        },
    );
}

#[test]
fn commit_summary_and_description_join_and_esc_closes_commit_detail() {
    with_test_context(
        "commit_summary_and_description_join_and_esc_closes_commit_detail",
        |cx| {
            let repo = test_repo();
            let (app, cx) = mount_repo(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(760.)));
            cx.run_until_parked();

            let summary_focus = with_app(cx, |cx| {
                app.read(cx)
                    .search_inputs
                    .commit_summary_input
                    .read(cx)
                    .focus_handle(cx)
            });
            cx.update(|window, cx| summary_focus.focus(window, cx));
            cx.simulate_input("feat: add summary");
            cx.run_until_parked();

            let body_focus = with_app(cx, |cx| {
                app.read(cx)
                    .search_inputs
                    .commit_input
                    .read(cx)
                    .focus_handle(cx)
            });
            cx.update(|window, cx| body_focus.focus(window, cx));
            cx.simulate_input("Detailed explanation");
            cx.run_until_parked();

            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().expect("active tab").read(cx);
                assert_eq!(
                    tab.commit_message(),
                    "feat: add summary\n\nDetailed explanation"
                );
            });

            let head_oid = with_app(cx, |cx| {
                app.read(cx)
                    .active_tab()
                    .expect("active tab")
                    .read(cx)
                    .history()
                    .and_then(|h| h.commits.first())
                    .expect("head commit")
                    .oid
            });
            cx.update(|_, cx| {
                app.update(cx, |app, cx| app.select_commit(head_oid, cx));
            });
            cx.run_until_parked();
            with_app(cx, |cx| {
                assert_eq!(
                    app.read(cx)
                        .active_tab()
                        .expect("active tab")
                        .read(cx)
                        .selected_commit(),
                    Some(head_oid)
                );
            });

            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.dispatch_action(Box::new(crate::actions::CloseDiff), cx);
            });
            cx.run_until_parked();
            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().expect("active tab").read(cx);
                assert_eq!(tab.selected_commit(), None);
                assert_eq!(tab.comparison_target(), None);
            });
        },
    );
}

#[test]
fn abort_merge_clears_commit_summary_and_description() {
    with_test_context("abort_merge_clears_commit_summary_and_description", |cx| {
        let mut repo = test_repo_with_parent();
        let cli = GitCli::default();
        let parent_hex = githunk_git_core::oid_hex(&repo.history.commits[1].oid);

        cli.run(
            &repo.path,
            &["switch", "-c", "feature/conflict", &parent_hex],
        )
        .expect("create feature branch from parent");
        fs::write(repo.path.join("notes.txt"), "feature conflict line\n")
            .expect("write feature conflict");
        cli.run(&repo.path, &["add", "notes.txt"])
            .expect("stage feature conflict");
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
                "feature conflict",
            ],
            None,
        )
        .expect("commit feature conflict");
        cli.run(&repo.path, &["switch", "main"])
            .expect("switch back to main");
        let merge_output = cli
            .output_unchecked(&repo.path, &["merge", "feature/conflict"], None)
            .expect("run conflicting merge");
        assert!(
            !merge_output.status.success(),
            "expected merge conflict before abort"
        );
        reload_test_repo(&mut repo);

        let (app, cx) = mount_repo(cx, &repo);
        let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("active tab"));
        app.update(cx, |app, cx| {
            app.prefill_merge_commit_message_if_needed(&tab, false, cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        with_app(cx, |cx| {
            let app_ref = app.read(cx);
            let tab_ref = tab.read(cx);
            assert!(tab_ref.merge_head().is_some());
            assert!(
                !app_ref
                    .search_inputs
                    .commit_summary_input
                    .read(cx)
                    .value()
                    .trim()
                    .is_empty(),
                "merge should prefill commit summary"
            );
            assert!(
                app_ref
                    .search_inputs
                    .commit_input
                    .read(cx)
                    .value()
                    .contains("notes.txt"),
                "merge should prefill commit description with conflict list"
            );
        });

        app.update(cx, |app, cx| app.abort_merge(cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        with_app(cx, |cx| {
            let app_ref = app.read(cx);
            let tab_ref = tab.read(cx);
            assert!(tab_ref.busy.is_none());
            assert!(tab_ref.merge_head().is_none());
            assert!(
                tab_ref.commit_message().is_empty(),
                "commit draft should be empty after abort_merge, got: {:?}",
                tab_ref.commit_message()
            );
            assert!(
                app_ref
                    .search_inputs
                    .commit_summary_input
                    .read(cx)
                    .value()
                    .is_empty(),
                "commit summary input should be cleared after abort_merge"
            );
            assert!(
                app_ref
                    .search_inputs
                    .commit_input
                    .read(cx)
                    .value()
                    .is_empty(),
                "commit description input should be cleared after abort_merge"
            );
        });
    });
}

#[test]
fn apply_theme_sets_default_font_size_to_14() {
    use gpui_kit::component::ActiveTheme as _;
    with_test_context("apply_theme_sets_default_font_size_to_14", |cx| {
        cx.update(|cx| {
            gpui_kit::init(cx);
            for preference in [
                crate::settings::ThemePreference::System,
                crate::settings::ThemePreference::Light,
                crate::settings::ThemePreference::Dark,
                crate::settings::ThemePreference::Dracula,
            ] {
                crate::apply_theme(preference, None, cx);
                let theme = cx.theme();
                assert_eq!(
                    theme.font_size,
                    gpui_kit::px(14.0),
                    "font_size for {preference:?}"
                );
                assert_eq!(
                    theme.mono_font_size,
                    gpui_kit::px(14.0),
                    "mono_font_size for {preference:?}"
                );
            }
        });
    });
}

#[test]
fn changed_files_omits_section_dots_and_directory_counts() {
    with_test_context(
        "changed_files_omits_section_dots_and_directory_counts",
        |cx| {
            let mut repo = test_repo();
            let cli = GitCli::default();
            fs::create_dir(repo.path.join("src")).expect("create src directory");
            fs::write(repo.path.join("src/one.rs"), "one\n").expect("write one.rs");
            fs::write(repo.path.join("src/two.rs"), "two\n").expect("write two.rs");
            repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload snapshot");

            let (_app, cx) = mount_repo(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            assert!(cx.debug_bounds("section-pane-header-unstaged").is_some());
            assert!(cx.debug_bounds("section-pane-header-staged").is_some());
            assert!(cx.update(|window, _| window.try_find("dir:unstaged:src").is_some()));

            let dir_bounds = cx.update(|window, _| window.find("dir:unstaged:src").bounds());
            let has_count_text = cx.update(|window, _| {
                window.try_find_by_label("2").is_some_and(|el| {
                    let b = el.bounds();
                    b.top() >= dir_bounds.top() && b.bottom() <= dir_bounds.bottom()
                })
            });
            assert!(
                !has_count_text,
                "directory row should not display file count inside changed files tree"
            );
        },
    );
}

#[test]
fn conflict_merge_view_fills_center_pane_width() {
    with_test_context("conflict_merge_view_fills_center_pane_width", |cx| {
        let mut repo = test_repo_with_parent();
        let cli = GitCli::default();
        let parent_hex = githunk_git_core::oid_hex(&repo.history.commits[1].oid);

        cli.run(
            &repo.path,
            &["switch", "-c", "feature/conflict-width", &parent_hex],
        )
        .expect("create feature branch");
        fs::write(repo.path.join("notes.txt"), "feature line\n").expect("write feature line");
        cli.run(&repo.path, &["add", "notes.txt"])
            .expect("stage feature line");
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
                "feature conflict",
            ],
            None,
        )
        .expect("commit feature conflict");
        cli.run(&repo.path, &["switch", "main"])
            .expect("switch back to main");
        let merge_output = cli
            .output_unchecked(&repo.path, &["merge", "feature/conflict-width"], None)
            .expect("run conflicting merge");
        assert!(!merge_output.status.success());
        reload_test_repo(&mut repo);

        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|window, cx| window.render_frame(cx));
        app.update(cx, |app, cx| {
            app.set_conflict_view_mode(crate::settings::ConflictViewMode::TwoPlusOne, cx);
            app.select_path(PathBuf::from("notes.txt"), false, cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));

        let diff_bounds = cx
            .debug_bounds("diff-view")
            .expect("diff-view should be rendered");
        let conflict_bounds = cx
            .debug_bounds("conflict-workspace-2plus1")
            .or_else(|| cx.debug_bounds("conflict-workspace-3col"))
            .expect("conflict workspace should be rendered");
        assert!(
            diff_bounds.size.width > gpui_kit::px(400.0),
            "diff-view should stretch to fill center pane, got {:?}",
            diff_bounds.size.width
        );
        assert!(
            conflict_bounds.size.width >= diff_bounds.size.width - gpui_kit::px(2.0),
            "conflict workspace width ({:?}) should fill diff-view width ({:?})",
            conflict_bounds.size.width,
            diff_bounds.size.width
        );
    });
}

#[test]
fn selecting_change_and_resolving_submodule_conflict_clears_commit_selection() {
    with_test_context(
        "selecting_change_and_resolving_submodule_conflict_clears_commit_selection",
        |cx| {
            let repo = test_repo_with_parent();
            let commit_oid = repo.history.commits[0].oid;
            let (app, cx) = mount_repo(cx, &repo);

            app.update(cx, |app, cx| {
                let tab = app.active_tab().expect("active tab");
                tab.update(cx, |tab, _| tab.select_commit(commit_oid));
                assert_eq!(tab.read(cx).selected_commit(), Some(commit_oid));

                app.select_path(PathBuf::from("notes.txt"), false, cx);
                assert_eq!(
                    tab.read(cx).selected_commit(),
                    None,
                    "selecting a working tree change should clear commit selection"
                );

                tab.update(cx, |tab, _| tab.select_commit(commit_oid));
                assert_eq!(tab.read(cx).selected_commit(), Some(commit_oid));

                app.resolve_submodule_conflict(
                    PathBuf::from("vendor/sub"),
                    githunk_git_core::SubmoduleConflictResolution::Current,
                    cx,
                );
                assert_eq!(
                    tab.read(cx).selected_commit(),
                    None,
                    "resolving a submodule conflict should clear commit selection"
                );
                assert!(
                    app.file_tree_diff.conflict_advance_after_resolve,
                    "resolving a submodule conflict should arm conflict auto-advance"
                );
            });
            cx.run_until_parked();
        },
    );
}

#[test]
fn discard_and_delete_actions_require_confirmation_dialog() {
    use gpui_kit::component::WindowExt as _;

    with_test_context(
        "discard_and_delete_actions_require_confirmation_dialog",
        |cx| {
            let mut repo = test_repo();
            let cli = GitCli::default();
            fs::write(repo.path.join("notes.txt"), "dirty content\n").expect("modify tracked file");
            fs::write(repo.path.join("extra.txt"), "untracked\n").expect("create untracked file");
            repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload snapshot");

            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            // 1. Discard all opens confirmation dialog without discarding yet.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| app.confirm_discard_all(window, cx));
            });
            assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
            assert_eq!(
                fs::read_to_string(repo.path.join("notes.txt")).unwrap(),
                "dirty content\n"
            );
            cx.update(|window, cx| window.close_dialog(cx));

            // 2. Discard single file opens confirmation dialog without discarding yet.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.confirm_discard_path(PathBuf::from("notes.txt"), window, cx);
                });
            });
            assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
            assert_eq!(
                fs::read_to_string(repo.path.join("notes.txt")).unwrap(),
                "dirty content\n"
            );
            cx.update(|window, cx| window.close_dialog(cx));

            // 3. Delete file opens confirmation dialog without deleting yet.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.confirm_delete_path(PathBuf::from("extra.txt"), window, cx);
                });
            });
            assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
            assert!(repo.path.join("extra.txt").exists());
            cx.update(|window, cx| window.close_dialog(cx));

            // 4. Discard hunk/patch opens confirmation dialog without applying patch yet.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.confirm_discard_patch("dummy patch".to_owned(), window, cx);
                });
            });
            assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
            cx.update(|window, cx| window.close_dialog(cx));
        },
    );
}

#[test]
fn commit_summary_enter_moves_focus_and_multiline_paste_splits_and_amend_and_hook_failure_preserve_draft()
 {
    with_test_context(
        "commit_summary_enter_moves_focus_and_multiline_paste_splits_and_amend_and_hook_failure_preserve_draft",
        |cx| {
            let repo = test_repo();
            let cli = GitCli::default();
            // Create a commit with subject + body so we can verify Amend reverse-split.
            fs::write(repo.path.join("amend-target.txt"), "initial\n").expect("write amend target");
            cli.run(&repo.path, &["add", "amend-target.txt"])
                .expect("stage amend target");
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
                    "feat: previous subject\n\nPrevious body line 1\nPrevious body line 2",
                ],
                None,
            )
            .expect("commit amend target");
            let mut repo = repo;
            reload_test_repo(&mut repo);

            let (app, cx) = mount_repo(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(760.)));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            // 1. Pressing Enter in Summary moves focus to Description.
            let summary_focus = with_app(cx, |cx| {
                app.read(cx)
                    .search_inputs
                    .commit_summary_input
                    .read(cx)
                    .focus_handle(cx)
            });
            cx.update(|window, cx| summary_focus.focus(window, cx));
            cx.simulate_input("feat: enter focus");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            let body_focused = cx.update(|window, cx| {
                app.read(cx)
                    .search_inputs
                    .commit_input
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
            });
            assert!(
                body_focused,
                "pressing Enter in commit summary should move focus to description"
            );
            cx.simulate_input("typed after enter");
            cx.run_until_parked();
            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().expect("active tab").read(cx);
                assert_eq!(
                    tab.commit_message(),
                    "feat: enter focus\n\ntyped after enter"
                );
            });

            // 2. Multi-line paste into Summary auto-splits into Summary + Description.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.apply_commit_inputs(String::new(), String::new(), false, window, cx);
                });
                let summary_focus = app
                    .read(cx)
                    .search_inputs
                    .commit_summary_input
                    .read(cx)
                    .focus_handle(cx);
                summary_focus.focus(window, cx);
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                    "fix: pasted title\n\npasted body 1\npasted body 2".to_owned(),
                ));
                window.dispatch_action(Box::new(gpui_kit::component::input::Paste), cx);
            });
            cx.run_until_parked();
            with_app(cx, |cx| {
                let app_ref = app.read(cx);
                assert_eq!(
                    app_ref
                        .search_inputs
                        .commit_summary_input
                        .read(cx)
                        .value()
                        .as_str(),
                    "fix: pasted title"
                );
                assert_eq!(
                    app_ref.search_inputs.commit_input.read(cx).value().as_str(),
                    "pasted body 1\npasted body 2"
                );
                let tab = app_ref.active_tab().expect("active tab").read(cx);
                assert_eq!(
                    tab.commit_message(),
                    "fix: pasted title\n\npasted body 1\npasted body 2"
                );
            });

            // 3. Amend reverse-splits HEAD commit subject and body into Summary + Description.
            let tab_id = with_app(cx, |cx| {
                app.read(cx).active_tab().expect("active tab").read(cx).id
            });
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.apply_commit_inputs(String::new(), String::new(), false, window, cx);
                });
            });
            cx.run_until_parked();
            app.update(cx, |app, cx| app.set_amend(tab_id, true, cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            with_app(cx, |cx| {
                let app_ref = app.read(cx);
                assert_eq!(
                    app_ref
                        .search_inputs
                        .commit_summary_input
                        .read(cx)
                        .value()
                        .as_str(),
                    "feat: previous subject"
                );
                assert_eq!(
                    app_ref.search_inputs.commit_input.read(cx).value().as_str(),
                    "Previous body line 1\nPrevious body line 2"
                );
            });

            // 4. Hook failure preserves both Summary and Description drafts.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let hooks_dir = repo.path.join(".git").join("hooks");
                fs::create_dir_all(&hooks_dir).expect("create hooks dir");
                let hook_path = hooks_dir.join("pre-commit");
                fs::write(&hook_path, "#!/bin/sh\necho 'hook blocked' >&2\nexit 1\n")
                    .expect("write failing pre-commit hook");
                fs::set_permissions(&hook_path, fs::Permissions::from_mode(0o755))
                    .expect("chmod +x pre-commit hook");

                app.update(cx, |app, cx| app.set_amend(tab_id, false, cx));
                cx.update(|window, cx| {
                    app.update(cx, |app, cx| {
                        app.apply_commit_inputs(
                            "chore: keep draft on failure".to_owned(),
                            "Important body preserved".to_owned(),
                            false,
                            window,
                            cx,
                        );
                    });
                });
                cx.run_until_parked();
                app.update(cx, |app, cx| app.stage_all(cx));
                cx.run_until_parked();
                app.update(cx, |app, cx| app.commit_active(cx));
                cx.run_until_parked();
                cx.update(|window, cx| window.render_frame(cx));

                with_app(cx, |cx| {
                    let app_ref = app.read(cx);
                    let tab = app_ref.active_tab().expect("active tab").read(cx);
                    assert!(tab.error.is_some(), "expected pre-commit hook failure");
                    assert_eq!(
                        tab.commit_message(),
                        "chore: keep draft on failure\n\nImportant body preserved"
                    );
                    assert_eq!(
                        app_ref
                            .search_inputs
                            .commit_summary_input
                            .read(cx)
                            .value()
                            .as_str(),
                        "chore: keep draft on failure"
                    );
                    assert_eq!(
                        app_ref.search_inputs.commit_input.read(cx).value().as_str(),
                        "Important body preserved"
                    );
                });
            }
        },
    );
}

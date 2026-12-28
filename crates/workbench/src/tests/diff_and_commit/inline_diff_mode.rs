use super::*;
use githunk_diff::{DiffInlineUnit, LineKind};
use githunk_ui::settings::DiffInlineMode;

fn inline_quad_widths(cx: &mut gpui_kit::VisualTestContext, kind: LineKind) -> Vec<f32> {
    cx.update(|window, cx| {
        let colors = Theme::global(cx).colors;
        let bg = match kind {
            LineKind::Added => colors.success.opacity(0.32),
            LineKind::Removed => colors.danger.opacity(0.32),
            LineKind::Context => return Vec::new(),
        };
        let expected = gpui_kit::Background::from(bg);
        window
            .painted_quads()
            .into_iter()
            .filter(|q| q.background == expected)
            .map(|q| q.bounds.size.width.0)
            .collect()
    })
}

fn draw_frames(cx: &mut gpui_kit::VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

#[test]
fn diff_toolbar_inline_mode_buttons_toggle_highlights_and_painted_quads() {
    with_test_context(
        "diff_toolbar_inline_mode_buttons_toggle_highlights_and_painted_quads",
        |cx| {
            let mut repo = test_repo();
            let cli = GitCli::default();
            fs::write(
                repo.path.join("a.rs"),
                "fn demo() {\n    let label = foo_bar;\n}\n",
            )
            .expect("write a.rs");
            fs::write(
                repo.path.join("b.rs"),
                "fn other() {\n    let value = alpha_one;\n}\n",
            )
            .expect("write b.rs");
            cli.run(&repo.path, &["add", "a.rs", "b.rs"])
                .expect("stage rs files");
            cli.run(&repo.path, &["commit", "-m", "add rs fixtures"])
                .expect("commit rs fixtures");
            fs::write(
                repo.path.join("a.rs"),
                "fn demo() {\n    let label = foo_baz;\n}\n",
            )
            .expect("modify a.rs");
            fs::write(
                repo.path.join("b.rs"),
                "fn other() {\n    let value = alpha_two;\n}\n",
            )
            .expect("modify b.rs");
            repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload snapshot");
            repo.history = load_history(&repo.snapshot.context, &cli).expect("reload history");
            repo.graph = layout_history_graph(&repo.history, true, false);

            let (app, cx) = mount_repo(cx, &repo);
            cx.update(|window, cx| window.click("file:unstaged:a.rs", cx));
            draw_frames(cx);

            assert!(cx.debug_bounds("diff-inline-words").is_some());
            assert!(cx.debug_bounds("diff-inline-chars").is_some());
            assert!(cx.debug_bounds("diff-inline-lines").is_some());

            let active_inline_unit = |cx: &mut gpui_kit::VisualTestContext| {
                with_app(cx, |cx| {
                    let app_ref = app.read(cx);
                    let tab = app_ref.active_tab().expect("active tab");
                    let target = tab.read(cx).active_diff_target().expect("target");
                    let key = (
                        tab.read(cx).id,
                        tab.read(cx).active_worktree.clone(),
                        target,
                    );
                    let unit = app_ref
                        .file_tree_diff
                        .diff_states
                        .peek(&key)
                        .expect("diff state")
                        .read(cx)
                        .inline_unit();
                    (app_ref.file_tree_diff.diff_inline_mode, unit)
                })
            };

            assert_eq!(
                active_inline_unit(cx),
                (DiffInlineMode::Words, Some(DiffInlineUnit::Word))
            );
            let word_rem = inline_quad_widths(cx, LineKind::Removed);
            let word_add = inline_quad_widths(cx, LineKind::Added);
            assert!(
                !word_rem.is_empty() && !word_add.is_empty(),
                "single-file Word mode must paint inline quads (rem={word_rem:?}, add={word_add:?})"
            );
            let word_rem_w = word_rem[0];
            let word_add_w = word_add[0];

            // Switch to Character mode via toolbar button.
            cx.update(|window, cx| window.click("diff-inline-chars", cx));
            draw_frames(cx);
            assert_eq!(
                active_inline_unit(cx),
                (DiffInlineMode::Characters, Some(DiffInlineUnit::Character))
            );
            let char_rem = inline_quad_widths(cx, LineKind::Removed);
            let char_add = inline_quad_widths(cx, LineKind::Added);
            assert!(
                !char_rem.is_empty() && !char_add.is_empty(),
                "single-file Character mode must paint inline quads (rem={char_rem:?}, add={char_add:?})"
            );
            assert!(
                char_rem[0] > 0.0 && char_rem[0] < word_rem_w * 0.5,
                "single-file Character removed quad ({}) should be < half of Word ({word_rem_w})",
                char_rem[0]
            );
            assert!(
                char_add[0] > 0.0 && char_add[0] < word_add_w * 0.5,
                "single-file Character added quad ({}) should be < half of Word ({word_add_w})",
                char_add[0]
            );

            // Switch to WholeLines mode via toolbar button.
            cx.update(|window, cx| window.click("diff-inline-lines", cx));
            draw_frames(cx);
            assert_eq!(active_inline_unit(cx), (DiffInlineMode::WholeLines, None));
            assert!(inline_quad_widths(cx, LineKind::Removed).is_empty());
            assert!(inline_quad_widths(cx, LineKind::Added).is_empty());

            // Switch back to Word mode via toolbar button.
            cx.update(|window, cx| window.click("diff-inline-words", cx));
            draw_frames(cx);
            assert_eq!(
                active_inline_unit(cx),
                (DiffInlineMode::Words, Some(DiffInlineUnit::Word))
            );
            let back_rem = inline_quad_widths(cx, LineKind::Removed);
            assert!(!back_rem.is_empty() && (back_rem[0] - word_rem_w).abs() < 1.0);

            // Toggle multi-file mode and verify toolbar buttons update multi-file state and quads.
            cx.update(|window, cx| window.click("diff-toggle-multi-file", cx));
            draw_frames(cx);
            draw_frames(cx);
            let multi_word_rem = inline_quad_widths(cx, LineKind::Removed);
            assert!(
                !multi_word_rem.is_empty(),
                "multi-file Word mode must paint inline quads"
            );

            let multi_unit = |cx: &mut gpui_kit::VisualTestContext| {
                with_app(cx, |cx| {
                    let app_ref = app.read(cx);
                    let (multi_state, _) = app_ref
                        .peek_active_multi_file_diff(cx)
                        .expect("multi-file diff state");
                    (
                        app_ref.file_tree_diff.diff_inline_mode,
                        multi_state.read(cx).inline_unit(),
                    )
                })
            };

            cx.update(|window, cx| window.click("diff-inline-chars", cx));
            draw_frames(cx);
            assert_eq!(
                multi_unit(cx),
                (DiffInlineMode::Characters, Some(DiffInlineUnit::Character))
            );
            let multi_char_rem = inline_quad_widths(cx, LineKind::Removed);
            assert!(
                !multi_char_rem.is_empty() && multi_char_rem[0] < multi_word_rem[0] * 0.5,
                "multi-file Character quad ({multi_char_rem:?}) should be < half of Word ({multi_word_rem:?})"
            );

            cx.update(|window, cx| window.click("diff-inline-lines", cx));
            draw_frames(cx);
            assert_eq!(multi_unit(cx), (DiffInlineMode::WholeLines, None));
            assert!(inline_quad_widths(cx, LineKind::Removed).is_empty());
            assert!(inline_quad_widths(cx, LineKind::Added).is_empty());

            cx.update(|window, cx| window.click("diff-inline-words", cx));
            draw_frames(cx);
            assert_eq!(
                multi_unit(cx),
                (DiffInlineMode::Words, Some(DiffInlineUnit::Word))
            );
            assert!(!inline_quad_widths(cx, LineKind::Removed).is_empty());
        },
    );
}

#[test]
fn open_file_history_revision_loads_diff_without_cached_commit_files() {
    with_test_context(
        "open_file_history_revision_loads_diff_without_cached_commit_files",
        |cx| {
            let mut repo = test_repo();
            let cli = GitCli::default();
            fs::write(repo.path.join("notes.txt"), "first\nsecond\n").expect("update notes");
            cli.run(&repo.path, &["add", "notes.txt"]).expect("stage");
            cli.run(
                &repo.path,
                &[
                    "-c",
                    "user.name=T",
                    "-c",
                    "user.email=t@e.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-m",
                    "second",
                ],
            )
            .expect("commit second");
            reload_test_repo(&mut repo);
            let (app, cx) = mount_repo(cx, &repo);
            cx.run_until_parked();
            let tab = app.read_with(cx, |app, _| app.active_tab().expect("active tab"));
            let target_oid = tab.read_with(cx, |tab, _| {
                tab.history()
                    .as_ref()
                    .expect("history")
                    .commits
                    .iter()
                    .find(|c| tab.commit_files(c.oid).is_none())
                    .map(|c| c.oid)
                    .expect("uncached commit")
            });
            assert!(tab.read_with(cx, |tab, _| tab.commit_files(target_oid).is_none()));

            app.update(cx, |app, cx| {
                app.file_tree_diff.file_history_open = true;
                app.open_file_history_revision(target_oid, PathBuf::from("notes.txt"), cx);
            });
            cx.run_until_parked();

            app.read_with(cx, |app, cx| {
                assert!(app.file_tree_diff.file_history_open);
                let tab_ref = tab.read(cx);
                let diff = tab_ref.diff().expect("commit diff loaded directly");
                assert_eq!(diff.path, PathBuf::from("notes.txt"));
            });
        },
    );
}

#[test]
fn multi_file_selection_stays_rendered_and_diff_prefs_roundtrip() {
    with_test_context(
        "multi_file_selection_stays_rendered_and_diff_prefs_roundtrip",
        |cx| {
            let mut settings = githunk_ui::settings::AppSettings::default();
            assert!(!settings.diff_multi_file);
            assert!(settings.graph_show_author_avatars);
            settings.diff_multi_file = true;
            settings.graph_show_author_avatars = false;
            let json = serde_json::to_string(&settings).expect("serialize settings");
            let parsed: githunk_ui::settings::AppSettings =
                serde_json::from_str(&json).expect("deserialize settings");
            assert!(parsed.diff_multi_file);
            assert!(!parsed.graph_show_author_avatars);

            let mut repo = test_repo();
            let cli = GitCli::default();
            fs::write(repo.path.join("a.rs"), "fn a() { let x = 1; }\n").expect("write a");
            fs::write(repo.path.join("b.rs"), "fn b() { let y = 2; }\n").expect("write b");
            cli.run(&repo.path, &["add", "a.rs", "b.rs"])
                .expect("stage");
            cli.run(
                &repo.path,
                &[
                    "-c",
                    "user.name=T",
                    "-c",
                    "user.email=t@e.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-m",
                    "two files",
                ],
            )
            .expect("commit two");
            fs::write(repo.path.join("a.rs"), "fn a() { let x = 10; }\n").expect("mod a");
            fs::write(repo.path.join("b.rs"), "fn b() { let y = 20; }\n").expect("mod b");
            reload_test_repo(&mut repo);

            let (app, cx) = mount_repo(cx, &repo);
            cx.run_until_parked();
            app.update(cx, |app, cx| {
                app.select_path(PathBuf::from("a.rs"), false, cx);
                app.toggle_diff_multi_file(cx);
            });
            cx.run_until_parked();

            // Syncing inspector selection to the last file keeps multi-file diff rendered.
            app.update(cx, |app, cx| {
                app.sync_inspector_selection_from_multi_file("b.rs", cx);
            });
            cx.run_until_parked();
            app.read_with(cx, |app, cx| {
                let (state, _) = app
                    .peek_active_multi_file_diff(cx)
                    .expect("multi-file diff still active");
                assert!(state.read(cx).files().iter().any(|f| f.path == "a.rs"));
                assert!(state.read(cx).files().iter().any(|f| f.path == "b.rs"));
                assert!(app.active_multi_file_loading_progress(cx).is_none());
                let tab = app.active_tab().expect("active tab");
                assert_eq!(tab.read(cx).selected_path(), Some(Path::new("b.rs")));
            });

            // WorkbenchDiffHost round-trips shared diff preferences.
            app.update(cx, |app, cx| {
                let host = app.lease_diff_host(cx);
                let _ = host;
                let prefs = githunk_plugin_api::DiffViewPreferences {
                    mode: githunk_diff::DiffMode::Split,
                    full_context: true,
                    inline_unit: Some(DiffInlineUnit::Character),
                    multi_file: true,
                };
                if let Some(dh) = app
                    .plugins
                    .services()
                    .get::<githunk_plugin_api::WorkbenchDiffHostKey>()
                {
                    dh.set_diff_view_preferences(prefs, cx);
                }
            });
            cx.run_until_parked();
            app.read_with(cx, |app, cx| {
                assert!(app.file_tree_diff.diff_multi_file);
                assert!(app.file_tree_diff.diff_full_context);
                assert_eq!(app.file_tree_diff.diff_mode, githunk_diff::DiffMode::Split);
                assert_eq!(
                    app.file_tree_diff.diff_inline_mode,
                    DiffInlineMode::Characters
                );
                if let Some(dh) = app
                    .plugins
                    .services()
                    .get::<githunk_plugin_api::WorkbenchDiffHostKey>()
                {
                    let got = dh.diff_view_preferences(cx);
                    assert!(got.multi_file);
                    assert!(got.full_context);
                    assert_eq!(got.mode, githunk_diff::DiffMode::Split);
                    assert_eq!(got.inline_unit, Some(DiffInlineUnit::Character));
                }
            });

            // With diff_multi_file still enabled, selecting a 1-file commit falls back to single-file diff.
            fs::write(repo.path.join("only.rs"), "pub fn only() {}\n").expect("write only");
            cli.run(&repo.path, &["add", "only.rs"])
                .expect("stage only");
            cli.run(
                &repo.path,
                &[
                    "-c",
                    "user.name=T",
                    "-c",
                    "user.email=t@e.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-m",
                    "single file commit",
                ],
            )
            .expect("commit single");
            reload_test_repo(&mut repo);
            let tab = app.read_with(cx, |app, _| app.active_tab().expect("active tab"));
            app.update(cx, |app, cx| {
                app.refresh_tab(tab.clone(), cx);
            });
            cx.run_until_parked();
            let single_oid = tab.read_with(cx, |tab, _| {
                tab.history()
                    .as_ref()
                    .expect("history")
                    .commits
                    .iter()
                    .find(|c| c.subject.as_ref() == "single file commit")
                    .map(|c| c.oid)
                    .expect("single file commit oid")
            });
            app.update(cx, |app, cx| {
                app.select_commit(single_oid, cx);
            });
            cx.run_until_parked();
            app.update(cx, |app, cx| {
                app.select_commit_path(PathBuf::from("only.rs"), cx);
            });
            cx.run_until_parked();
            app.read_with(cx, |_, cx| {
                let diff = tab.read(cx).diff().expect("single-file commit diff loaded");
                assert_eq!(diff.path, PathBuf::from("only.rs"));
            });
        },
    );
}

#[test]
fn toggle_diff_multi_file_activates_on_first_click_when_flag_stale_and_matches_tree_order() {
    with_test_context(
        "toggle_diff_multi_file_activates_on_first_click_when_flag_stale_and_matches_tree_order",
        |cx| {
            let mut repo = test_repo();
            let cli = GitCli::default();
            fs::create_dir_all(repo.path.join("src")).expect("mkdir src");
            fs::write(repo.path.join("README.md"), "# init\n").expect("write readme");
            fs::write(repo.path.join("Cargo.toml"), "[package]\n").expect("write cargo");
            fs::write(repo.path.join("src/main.rs"), "fn main() {}\n").expect("write main");
            cli.run(
                &repo.path,
                &["add", "README.md", "Cargo.toml", "src/main.rs"],
            )
            .expect("stage files");
            cli.run(
                &repo.path,
                &[
                    "-c",
                    "user.name=T",
                    "-c",
                    "user.email=t@e.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-m",
                    "seed tree",
                ],
            )
            .expect("commit seed");
            fs::write(repo.path.join("README.md"), "# updated\n").expect("mod readme");
            fs::write(repo.path.join("Cargo.toml"), "[package]\nname = \"x\"\n")
                .expect("mod cargo");
            fs::write(
                repo.path.join("src/main.rs"),
                "fn main() { println!(\"hi\"); }\n",
            )
            .expect("mod main");
            reload_test_repo(&mut repo);

            let (app, cx) = mount_repo(cx, &repo);
            cx.run_until_parked();

            // Simulate stale diff_multi_file=true with no cached multi-file state.
            app.update(cx, |app, cx| {
                app.select_path(PathBuf::from("README.md"), false, cx);
                app.file_tree_diff.diff_multi_file = true;
                app.file_tree_diff.multi_file_diff_states.clear();
                app.file_tree_diff.file_tree_view = githunk_file_tree::FileTreeView::Tree;
            });
            cx.run_until_parked();

            // First click must activate multi-file view rather than silently flipping true->false.
            app.update(cx, |app, cx| {
                app.toggle_diff_multi_file(cx);
            });
            cx.run_until_parked();

            let tree_paths = app.read_with(cx, |app, cx| {
                assert!(app.file_tree_diff.diff_multi_file);
                let (state, _) = app
                    .peek_active_multi_file_diff(cx)
                    .expect("multi-file diff activated on first click");
                assert!(state.read(cx).show_file_headers());
                state
                    .read(cx)
                    .files()
                    .iter()
                    .map(|f| f.path.clone())
                    .collect::<Vec<_>>()
            });
            assert_eq!(
                tree_paths,
                vec!["src/main.rs", "Cargo.toml", "notes.txt", "README.md"]
            );

            // Switching sidebar to List view reorders the multi-file diff to match flat path order.
            app.update(cx, |app, cx| {
                app.set_file_tree_view(githunk_file_tree::FileTreeView::List, cx);
            });
            cx.run_until_parked();

            let list_paths = app.read_with(cx, |app, cx| {
                let (state, _) = app
                    .peek_active_multi_file_diff(cx)
                    .expect("multi-file diff still active");
                state
                    .read(cx)
                    .files()
                    .iter()
                    .map(|f| f.path.clone())
                    .collect::<Vec<_>>()
            });
            assert_eq!(
                list_paths,
                vec!["Cargo.toml", "notes.txt", "README.md", "src/main.rs"]
            );
        },
    );
}

#[test]
fn ctrl_cmd_f_in_diff_and_multi_file_diff_never_closes_diff_to_graph_search() {
    with_test_context(
        "ctrl_cmd_f_in_diff_and_multi_file_diff_never_closes_diff_to_graph_search",
        |cx| {
            let mut repo = test_repo();
            let cli = GitCli::default();
            fs::write(repo.path.join("a.rs"), "fn a() { let alpha = 1; }\n").expect("write a");
            fs::write(repo.path.join("b.rs"), "fn b() { let beta = 2; }\n").expect("write b");
            fs::write(repo.path.join("README.md"), "# Title\n").expect("write md");
            cli.run(&repo.path, &["add", "a.rs", "b.rs", "README.md"])
                .expect("stage");
            cli.run(
                &repo.path,
                &[
                    "-c",
                    "user.name=T",
                    "-c",
                    "user.email=t@e.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-m",
                    "seed search fixtures",
                ],
            )
            .expect("commit");
            fs::write(
                repo.path.join("a.rs"),
                "fn a() { let alpha_updated = 10; }\n",
            )
            .expect("mod a");
            fs::write(
                repo.path.join("b.rs"),
                "fn b() { let unique_needle = 20; }\n",
            )
            .expect("mod b");
            fs::write(repo.path.join("README.md"), "# Updated Title\n").expect("mod md");
            reload_test_repo(&mut repo);

            let (app, cx) = mount_repo(cx, &repo);
            let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("active tab"));
            cx.update(|window, cx| window.click("file:unstaged:a.rs", cx));
            draw_frames(cx);

            // Enable multi-file diff and select b.rs (clearing single-file `tab.diff()`).
            cx.update(|window, cx| window.click("diff-toggle-multi-file", cx));
            draw_frames(cx);
            cx.update(|window, cx| window.click("file:unstaged:b.rs", cx));
            draw_frames(cx);
            with_app(cx, |cx| {
                assert!(app.read(cx).peek_active_multi_file_diff(cx).is_some());
                assert!(tab.read(cx).diff().is_none());
            });

            // Cmd/Ctrl+F opens multi-file diff search without closing Diff or opening Graph search.
            focus_commit_search_shortcut(cx);
            with_app(cx, |cx| {
                let app_ref = app.read(cx);
                assert_eq!(tab.read(cx).center_view(), CenterView::Diff);
                assert!(!app_ref.search_inputs.commit_search_open);
                assert!(app_ref.search_inputs.diff_search.is_any_open());
            });
            assert!(cx.debug_bounds("diff-search-bar").is_some());

            // Searching inside multi-file diff finds matches in b.rs.
            replace_search_input(cx, "unique_needle");
            with_app(cx, |cx| {
                let ds = &app.read(cx).search_inputs.diff_search;
                let matches = ds.side_state(ds.active_side).matches.as_slice();
                assert!(!matches.is_empty(), "expected multi-file diff match");
                assert!(matches.iter().any(|m| m.position.path() == "b.rs"));
            });

            // First Escape closes diff search while keeping Diff view open.
            cx.simulate_keystrokes("escape");
            draw_frames(cx);
            with_app(cx, |cx| {
                assert_eq!(tab.read(cx).center_view(), CenterView::Diff);
                assert!(!app.read(cx).search_inputs.diff_search.is_any_open());
            });

            // Switch to single-file markdown preview (non-searchable) and also test loading state.
            app.update(cx, |app, cx| {
                app.toggle_diff_multi_file(cx);
                app.file_tree_diff.diff_markdown_preview = true;
                app.select_path(PathBuf::from("README.md"), false, cx);
            });
            draw_frames(cx);
            focus_commit_search_shortcut(cx);
            with_app(cx, |cx| {
                assert_eq!(tab.read(cx).center_view(), CenterView::Diff);
                assert!(!app.read(cx).search_inputs.commit_search_open);
            });

            // Loading state (`tab.diff().is_none()`) must also stay in Diff.
            cx.update(|_, cx| {
                tab.update(cx, |tab, cx| {
                    tab.clear_diff();
                    cx.notify();
                });
            });
            draw_frames(cx);
            focus_commit_search_shortcut(cx);
            with_app(cx, |cx| {
                assert_eq!(tab.read(cx).center_view(), CenterView::Diff);
                assert!(!app.read(cx).search_inputs.commit_search_open);
            });

            // In Graph view, Cmd/Ctrl+F still opens Commit Graph search.
            app.update(cx, |app, cx| app.show_graph(cx));
            draw_frames(cx);
            focus_commit_search_shortcut(cx);
            with_app(cx, |cx| {
                assert_eq!(tab.read(cx).center_view(), CenterView::Graph);
                assert!(app.read(cx).search_inputs.commit_search_open);
            });
        },
    );
}

#[test]
fn multi_file_clicking_right_changed_files_scrolls_left_diff_including_last_and_beyond_cap() {
    with_test_context(
        "multi_file_clicking_right_changed_files_scrolls_left_diff_including_last_and_beyond_cap",
        |cx| {
            let mut repo = test_repo();
            let cli = GitCli::default();
            let make_body = |name: &str, ver: usize| {
                (0..45)
                    .map(|i| format!("fn {name}_{i}() {{ let x = {ver}; }}\n"))
                    .collect::<String>()
            };
            for name in ["a.rs", "b.rs", "c.rs", "d.rs"] {
                fs::write(repo.path.join(name), make_body(name, 1)).expect("write fixture");
            }
            cli.run(&repo.path, &["add", "a.rs", "b.rs", "c.rs", "d.rs"])
                .expect("stage");
            cli.run(
                &repo.path,
                &[
                    "-c",
                    "user.name=T",
                    "-c",
                    "user.email=t@e.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-m",
                    "four file commit",
                ],
            )
            .expect("commit");
            for name in ["a.rs", "b.rs", "c.rs", "d.rs"] {
                fs::write(repo.path.join(name), make_body(name, 2)).expect("modify fixture");
            }
            reload_test_repo(&mut repo);

            let (app, cx) = mount_repo(cx, &repo);
            let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("active tab"));
            let multi_header_row = |cx: &mut gpui_kit::VisualTestContext, path: &str| {
                with_app(cx, |cx| {
                    let (state, _) = app
                        .read(cx)
                        .peek_active_multi_file_diff(cx)
                        .expect("multi-file diff active");
                    state
                        .read(cx)
                        .projected()
                        .file_header_rows
                        .iter()
                        .find(|(_, p)| p == path)
                        .map(|(ix, _)| *ix)
                        .unwrap_or_else(|| panic!("missing header row for {path}"))
                })
            };
            let multi_scroll_top = |cx: &mut gpui_kit::VisualTestContext| {
                with_app(cx, |cx| {
                    let (state, _) = app
                        .read(cx)
                        .peek_active_multi_file_diff(cx)
                        .expect("multi-file diff active");
                    state.read(cx).list_state().logical_scroll_top().item_ix
                })
            };

            // Part A: Working Tree unstaged multi-file diff jumps to last, middle, and first files.
            cx.update(|window, cx| window.click("file:unstaged:a.rs", cx));
            draw_frames(cx);
            cx.update(|window, cx| window.click("diff-toggle-multi-file", cx));
            draw_frames(cx);
            draw_frames(cx);

            for (target, id) in [
                ("d.rs", "file:unstaged:d.rs"),
                ("b.rs", "file:unstaged:b.rs"),
                ("a.rs", "file:unstaged:a.rs"),
            ] {
                cx.update(|window, cx| window.click(id, cx));
                draw_frames(cx);
                let expected = multi_header_row(cx, target);
                assert_eq!(
                    multi_scroll_top(cx),
                    expected,
                    "clicking {target} in right panel must scroll left multi-file diff to its header"
                );
                with_app(cx, |cx| {
                    assert_eq!(tab.read(cx).selected_path(), Some(Path::new(target)));
                });
            }

            // Part B: Commit detail multi-file diff jumps when clicking last file.
            let commit_oid = with_app(cx, |cx| {
                tab.read(cx)
                    .history()
                    .as_ref()
                    .expect("history")
                    .commits
                    .iter()
                    .find(|c| c.subject.as_ref() == "four file commit")
                    .map(|c| c.oid)
                    .expect("four file commit oid")
            });
            app.update(cx, |app, cx| app.select_commit(commit_oid, cx));
            draw_frames(cx);
            cx.update(|window, cx| window.click("file:a.rs", cx));
            draw_frames(cx);
            draw_frames(cx);
            cx.update(|window, cx| window.click("file:d.rs", cx));
            draw_frames(cx);
            let commit_d_row = multi_header_row(cx, "d.rs");
            assert_eq!(
                multi_scroll_top(cx),
                commit_d_row,
                "clicking last commit file must scroll commit multi-file diff to its header"
            );

            // Part C: Beyond MAX_MULTI_FILE_DIFF_FILES (64) loads clicked file on demand and scrolls.
            for i in 0..68 {
                let name = format!("f{i:02}.txt");
                let body = if i == 67 {
                    (0..45)
                        .map(|n| format!("line {i}_{n} v1\n"))
                        .collect::<String>()
                } else {
                    format!("line {i} v1\n")
                };
                fs::write(repo.path.join(&name), body).expect("write cap file");
            }
            cli.run(&repo.path, &["add", "-A"])
                .expect("stage cap files");
            cli.run(
                &repo.path,
                &[
                    "-c",
                    "user.name=T",
                    "-c",
                    "user.email=t@e.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-m",
                    "68 files",
                ],
            )
            .expect("commit 68 files");
            for i in 0..68 {
                let name = format!("f{i:02}.txt");
                let body = if i == 67 {
                    (0..45)
                        .map(|n| format!("line {i}_{n} v2\n"))
                        .collect::<String>()
                } else {
                    format!("line {i} v2\n")
                };
                fs::write(repo.path.join(&name), body).expect("mod cap file");
            }
            reload_test_repo(&mut repo);
            app.update(cx, |app, cx| app.refresh_tab(tab.clone(), cx));
            draw_frames(cx);
            app.update(cx, |app, cx| {
                app.select_path(PathBuf::from("f00.txt"), false, cx);
            });
            draw_frames(cx);
            draw_frames(cx);
            let preloaded_count = with_app(cx, |cx| {
                let (state, _) = app
                    .read(cx)
                    .peek_active_multi_file_diff(cx)
                    .expect("multi-file diff active for 68 files");
                state.read(cx).files().len()
            });
            assert_eq!(preloaded_count, 64);

            app.update(cx, |app, cx| {
                app.select_path(PathBuf::from("f67.txt"), false, cx);
            });
            draw_frames(cx);
            draw_frames(cx);
            let f67_row = multi_header_row(cx, "f67.txt");
            assert_eq!(
                multi_scroll_top(cx),
                f67_row,
                "selecting file beyond 64-file preload cap must load it on demand and scroll to it"
            );
        },
    );
}

#[test]
fn diff_search_next_prev_only_scrolls_when_match_leaves_viewport() {
    with_test_context(
        "diff_search_next_prev_only_scrolls_when_match_leaves_viewport",
        |cx| {
            let mut repo = test_repo();
            let cli = GitCli::default();
            let mut before = String::new();
            let mut after = String::new();
            for i in 1..=120 {
                before.push_str(&format!("let line_{i} = {i};\n"));
                if matches!(i, 4 | 8 | 90 | 94) {
                    after.push_str(&format!("let needle_{i} = {i};\n"));
                } else {
                    after.push_str(&format!("let line_{i} = {i};\n"));
                }
            }
            fs::write(repo.path.join("long.rs"), &before).expect("write long.rs");
            cli.run(&repo.path, &["add", "long.rs"]).expect("stage");
            cli.run(
                &repo.path,
                &[
                    "-c",
                    "user.name=T",
                    "-c",
                    "user.email=t@e.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-m",
                    "seed long.rs",
                ],
            )
            .expect("commit");
            fs::write(repo.path.join("long.rs"), &after).expect("modify long.rs");
            reload_test_repo(&mut repo);

            let (app, cx) = mount_repo(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(420.)));
            cx.update(|window, cx| window.click("file:unstaged:long.rs", cx));
            draw_frames(cx);
            app.update(cx, |app, cx| {
                let state = app.active_diff_state(cx).expect("diff state");
                app.toggle_diff_full_context(&state, cx);
            });
            draw_frames(cx);

            focus_commit_search_shortcut(cx);
            replace_search_input(cx, "needle");
            draw_frames(cx);

            let scroll_top = |cx: &mut gpui_kit::VisualTestContext| {
                with_app(cx, |cx| {
                    app.read(cx)
                        .peek_active_diff_state(cx)
                        .expect("diff state")
                        .read(cx)
                        .list_state()
                        .logical_scroll_top()
                })
            };
            let is_line_visible = |cx: &mut gpui_kit::VisualTestContext, line: usize| {
                with_app(cx, |cx| {
                    app.read(cx)
                        .peek_active_diff_state(cx)
                        .expect("diff state")
                        .read(cx)
                        .is_line_visible(&githunk_diff::DiffLinePosition::new(
                            "long.rs",
                            githunk_diff::DiffSide::Modified,
                            line,
                        ))
                })
            };
            let step = |cx: &mut gpui_kit::VisualTestContext, forward: bool| {
                app.update(cx, |app, cx| {
                    let side = app.search_inputs.diff_search.active_side;
                    app.step_diff_search_side(side, forward, cx);
                });
                draw_frames(cx);
            };

            assert_eq!(scroll_top(cx).item_ix, 0);
            assert!(is_line_visible(cx, 4));
            assert!(is_line_visible(cx, 8));

            // 4 -> 8 (visible): no scroll.
            step(cx, true);
            assert_eq!(scroll_top(cx).item_ix, 0);

            // 8 -> 90 (offscreen below): scrolls into view.
            step(cx, true);
            let top_at_90 = scroll_top(cx);
            assert!(top_at_90.item_ix > 0);
            assert!(is_line_visible(cx, 90));

            // 90 -> 94 (visible): no scroll.
            step(cx, true);
            assert_eq!(scroll_top(cx), top_at_90);

            // 94 -> 90 (visible): no scroll.
            step(cx, false);
            assert_eq!(scroll_top(cx), top_at_90);

            // 90 -> 8 (offscreen above): scrolls back up into view.
            step(cx, false);
            assert!(scroll_top(cx).item_ix < top_at_90.item_ix);
            assert!(is_line_visible(cx, 8));
        },
    );
}

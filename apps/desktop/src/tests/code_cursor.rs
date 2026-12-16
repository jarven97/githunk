use gpui_kit::component::diff::{DiffFile, DiffLinePosition, DiffSide, DiffState};

use super::*;
use crate::app::{next_diff_cursor_position, step_sorted_line_numbers};
use crate::ui::{
    ConflictHunkChoice, ConflictSide, ThreeWayConflictModel, conflict_side_line_numbers,
};

#[gpui_kit::test]
fn diff_cursor_steps_across_unified_hunks_and_maps_original_to_modified(
    cx: &mut gpui_kit::TestAppContext,
) {
    let patch = concat!(
        "diff --git a/demo.txt b/demo.txt\n",
        "--- a/demo.txt\n",
        "+++ b/demo.txt\n",
        "@@ -1,3 +1,3 @@\n",
        " one\n",
        "-two\n",
        "+TWO\n",
        " three\n",
    );
    let files = DiffFile::parse(patch).expect("parse sample patch");
    let state = cx.new(|cx| DiffState::new(files, cx).with_mode(DiffMode::Unified));

    state.read_with(cx, |state, _| {
        let p0 = next_diff_cursor_position(state, None, Some(patch), 1)
            .expect("first line when no cursor");
        assert_eq!(p0, DiffLinePosition::new("demo.txt", DiffSide::Modified, 1));

        let p1 = next_diff_cursor_position(state, Some(&p0), Some(patch), 1)
            .expect("step to deleted line");
        assert_eq!(p1, DiffLinePosition::new("demo.txt", DiffSide::Original, 2));

        let p2 = next_diff_cursor_position(state, Some(&p1), Some(patch), 1)
            .expect("step to added line");
        assert_eq!(p2, DiffLinePosition::new("demo.txt", DiffSide::Modified, 2));

        let p3 = next_diff_cursor_position(state, Some(&p2), Some(patch), 1)
            .expect("step to trailing context");
        assert_eq!(p3, DiffLinePosition::new("demo.txt", DiffSide::Modified, 3));

        // Clamped at bottom.
        let p3_clamped = next_diff_cursor_position(state, Some(&p3), Some(patch), 1)
            .expect("clamped at last line");
        assert_eq!(p3_clamped, p3);

        // Clicking an unchanged line from old-gutter maps cleanly in unified order.
        let old_unchanged = DiffLinePosition::new("demo.txt", DiffSide::Original, 1);
        let from_old = next_diff_cursor_position(state, Some(&old_unchanged), Some(patch), 1)
            .expect("step after unchanged original click");
        assert_eq!(
            from_old,
            DiffLinePosition::new("demo.txt", DiffSide::Original, 2)
        );
    });
}

#[gpui_kit::test]
fn diff_cursor_steps_independently_on_split_sides(cx: &mut gpui_kit::TestAppContext) {
    let patch = concat!(
        "diff --git a/demo.txt b/demo.txt\n",
        "--- a/demo.txt\n",
        "+++ b/demo.txt\n",
        "@@ -1,3 +1,4 @@\n",
        " one\n",
        "-old_two\n",
        "+new_two\n",
        "+new_three\n",
        " four\n",
    );
    let files = DiffFile::parse(patch).expect("parse split patch");
    let state = cx.new(|cx| DiffState::new(files, cx).with_mode(DiffMode::Split));

    state.read_with(cx, |state, _| {
        let orig_start = DiffLinePosition::new("demo.txt", DiffSide::Original, 1);
        let orig_next = next_diff_cursor_position(state, Some(&orig_start), Some(patch), 1)
            .expect("step on original split side");
        assert_eq!(
            orig_next,
            DiffLinePosition::new("demo.txt", DiffSide::Original, 2)
        );
        let orig_end = next_diff_cursor_position(state, Some(&orig_next), Some(patch), 1)
            .expect("step to original context line 3");
        assert_eq!(
            orig_end,
            DiffLinePosition::new("demo.txt", DiffSide::Original, 3)
        );

        let mod_start = DiffLinePosition::new("demo.txt", DiffSide::Modified, 1);
        let mod_next = next_diff_cursor_position(state, Some(&mod_start), Some(patch), 1)
            .expect("step on modified split side");
        assert_eq!(
            mod_next,
            DiffLinePosition::new("demo.txt", DiffSide::Modified, 2)
        );
    });
}

#[test]
fn conflict_cursor_helpers_step_both_sides() {
    let working = concat!(
        "fn main() {\n",
        "<<<<<<< HEAD\n",
        "    let x = 1;\n",
        "=======\n",
        "    let x = 2;\n",
        "    let y = 3;\n",
        ">>>>>>> feature\n",
        "    println!(\"{x}\");\n",
        "}\n",
    );
    let model = ThreeWayConflictModel::parse(working, None);
    let current_lines = conflict_side_line_numbers(&model, ConflictSide::Current, false);
    assert_eq!(current_lines, vec![1, 2, 3, 4]);
    let incoming_lines = conflict_side_line_numbers(&model, ConflictSide::Incoming, false);
    assert_eq!(incoming_lines, vec![1, 2, 3, 4, 5]);

    assert_eq!(
        step_sorted_line_numbers(&current_lines, Some(1), 1),
        Some(2)
    );
    assert_eq!(
        step_sorted_line_numbers(&current_lines, Some(1), -1),
        Some(1)
    );
    assert_eq!(
        step_sorted_line_numbers(&incoming_lines, Some(3), 1),
        Some(4)
    );
    assert_eq!(
        step_sorted_line_numbers(&incoming_lines, Some(5), 1),
        Some(5)
    );
}

#[test]
fn diff_cursor_moves_on_line_click_and_arrow_keys() {
    with_test_context("diff_cursor_moves_on_line_click_and_arrow_keys", |cx| {
        let repo = test_repo();
        let (app, cx) = mount_repo(cx, &repo);
        cx.update(|window, cx| window.render_frame(cx));

        app.update(cx, |app, cx| {
            app.select_path(PathBuf::from("notes.txt"), false, cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));

        // Click the first rendered Diff source line (`source` element).
        cx.update(|window, cx| {
            window.within(("new", 0usize)).click("source", cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));

        let initial = with_app(cx, |cx| app.read(cx).active_code_cursor(cx))
            .expect("clicking diff line sets active code cursor");
        assert_eq!(initial.path().as_str(), "notes.txt");
        assert_eq!(initial.line(), 1);

        // Arrow down should advance cursor via CodeCursorDown (overriding Diff ScrollDown).
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));

        let after_down = with_app(cx, |cx| app.read(cx).active_code_cursor(cx))
            .expect("cursor updated on down arrow");
        assert_eq!(after_down.line(), 2);

        // Arrow up returns to line 1.
        cx.simulate_keystrokes("up");
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));

        let after_up = with_app(cx, |cx| app.read(cx).active_code_cursor(cx))
            .expect("cursor updated on up arrow");
        assert_eq!(after_up.line(), 1);

        // Switch to Split mode and verify stepping still updates cursor cleanly.
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let state = app.active_diff_state(cx).expect("active diff state");
                app.set_diff_mode(&state, DiffMode::Split, cx);
                state.read(cx).focus_handle(cx).focus(window, cx);
            });
            window.render_frame(cx);
        });
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));

        let split_down = with_app(cx, |cx| app.read(cx).active_code_cursor(cx))
            .expect("cursor updated on down arrow in split mode");
        assert_eq!(split_down.line(), 2);
    });
}

#[test]
fn file_preview_cursor_moves_on_click_and_arrow_keys() {
    with_test_context("file_preview_cursor_moves_on_click_and_arrow_keys", |cx| {
        let mut repo = test_repo();
        fs::write(
            repo.path.join("clean.txt"),
            "alpha_long_token\nbeta_long_token\ngamma_long_token\n",
        )
        .expect("write clean file");
        let cli = GitCli::default();
        cli.run(&repo.path, &["add", "clean.txt"])
            .expect("stage clean.txt");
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
                "Add clean file",
            ],
            None,
        )
        .expect("commit clean.txt");
        reload_test_repo(&mut repo);

        let (app, cx) = mount_repo(cx, &repo);
        cx.update(|window, cx| window.render_frame(cx));
        app.update(cx, |app, cx| {
            app.open_repo_file(PathBuf::from("clean.txt"), cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));

        let preview_bounds = cx
            .debug_bounds("file-preview-text")
            .expect("file-preview-text mounted");
        let line1_pt = gpui_kit::point(
            preview_bounds.left() + gpui_kit::px(80.0),
            preview_bounds.top() + gpui_kit::px(10.0),
        );
        cx.simulate_click(line1_pt, gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));

        let first = with_app(cx, |cx| app.read(cx).active_code_cursor(cx))
            .expect("clicking file preview sets cursor");
        assert_eq!(first.path().as_str(), "clean.txt");
        assert_eq!(first.line(), 1);

        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));

        let second = with_app(cx, |cx| app.read(cx).active_code_cursor(cx))
            .expect("down arrow moves preview cursor");
        assert_eq!(second.line(), 2);

        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));

        let third = with_app(cx, |cx| app.read(cx).active_code_cursor(cx))
            .expect("down arrow advances preview cursor");
        assert_eq!(third.line(), 3);
    });
}

#[test]
fn blame_view_cursor_moves_on_click_and_arrow_keys() {
    with_test_context("blame_view_cursor_moves_on_click_and_arrow_keys", |cx| {
        let mut repo = test_repo_with_parent();
        fs::write(repo.path.join("notes.txt"), "one\ntwo\nthree\nfour\n")
            .expect("modify notes for blame diff");
        reload_test_repo(&mut repo);

        let (app, cx) = mount_repo(cx, &repo);
        cx.update(|window, cx| window.render_frame(cx));

        app.update(cx, |app, cx| {
            app.select_path(PathBuf::from("notes.txt"), false, cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));

        app.update(cx, |app, cx| app.toggle_diff_blame(cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));

        assert!(cx.debug_bounds("idea-blame-view").is_some());
        let first_blame_bounds = cx
            .debug_bounds("idea-blame-code-0")
            .expect("first blame code row mounted");
        cx.simulate_click(first_blame_bounds.center(), gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));

        assert!(cx.debug_bounds("blame-cursor-row").is_some());
        let first = with_app(cx, |cx| app.read(cx).active_code_cursor(cx))
            .expect("clicking blame code line sets cursor");
        assert_eq!(first.line(), 1);

        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));

        let second = with_app(cx, |cx| app.read(cx).active_code_cursor(cx))
            .expect("down arrow moves blame cursor");
        assert_eq!(second.line(), 2);
    });
}

#[test]
fn conflict_editor_cursor_moves_on_click_and_arrow_keys() {
    with_test_context(
        "conflict_editor_cursor_moves_on_click_and_arrow_keys",
        |cx| {
            let mut repo = test_repo();
            let cli = GitCli::default();
            fs::write(repo.path.join("notes.txt"), "one\nbase\nthree\n").expect("write base");
            cli.run(&repo.path, &["add", "."])
                .expect("stage clean base");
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
                    "Base notes",
                ],
                None,
            )
            .expect("commit base");
            cli.run(&repo.path, &["checkout", "-b", "other"])
                .expect("branch other");
            fs::write(repo.path.join("notes.txt"), "one\nincoming\nthree\n")
                .expect("write incoming");
            cli.run(&repo.path, &["commit", "-am", "Incoming change"])
                .expect("commit incoming");
            cli.run(&repo.path, &["checkout", "main"])
                .expect("checkout main");
            fs::write(repo.path.join("notes.txt"), "one\ncurrent\nthree\n").expect("write current");
            cli.run(&repo.path, &["commit", "-am", "Current change"])
                .expect("commit current");
            let _ = cli.run(&repo.path, &["merge", "other"]);
            reload_test_repo(&mut repo);

            let (app, cx) = mount_repo(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));
            app.update(cx, |app, cx| {
                app.set_conflict_view_mode(crate::settings::ConflictViewMode::TwoPlusOne, cx);
                app.select_path(PathBuf::from("notes.txt"), false, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            assert!(cx.debug_bounds("conflict-workspace-2plus1").is_some());

            // Focus conflict editor side pane by clicking line 1 in Current pane.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.conflict_click_line(ConflictSide::Current, 1, window, cx);
                });
                window.render_frame(cx);
            });
            assert!(cx.debug_bounds("conflict-cursor-row").is_some());
            let first = with_app(cx, |cx| app.read(cx).active_code_cursor(cx))
                .expect("clicking conflict side pane sets cursor");
            assert_eq!(
                first,
                DiffLinePosition::new("notes.txt", DiffSide::Original, 1)
            );

            cx.simulate_keystrokes("down");
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            let second = with_app(cx, |cx| app.read(cx).active_code_cursor(cx))
                .expect("down arrow steps current conflict cursor");
            assert_eq!(
                second,
                DiffLinePosition::new("notes.txt", DiffSide::Original, 2)
            );

            // Switching to Incoming pane updates side to Modified and arrow down steps on Incoming.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.conflict_click_line(ConflictSide::Incoming, 1, window, cx);
                });
                window.render_frame(cx);
            });
            cx.simulate_keystrokes("down");
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            let incoming_second = with_app(cx, |cx| app.read(cx).active_code_cursor(cx))
                .expect("down arrow steps incoming conflict cursor");
            assert_eq!(
                incoming_second,
                DiffLinePosition::new("notes.txt", DiffSide::Modified, 2)
            );

            // Focusing Result EditorState must NOT hijack arrow keys to move conflict side cursor.
            let result_focus = with_app(cx, |cx| {
                app.read(cx)
                    .file_tree_diff
                    .conflict_result_textarea
                    .as_ref()
                    .expect("result editor")
                    .read(cx)
                    .focus_handle(cx)
            });
            cx.update(|window, cx| {
                result_focus.focus(window, cx);
                window.render_frame(cx);
            });
            cx.simulate_keystrokes("down");
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            let unchanged_cursor = with_app(cx, |cx| app.read(cx).active_code_cursor(cx))
                .expect("cursor unchanged when result editor focused");
            assert_eq!(unchanged_cursor, incoming_second);

            let _ = ConflictHunkChoice::Unresolved;
        },
    );
}

#[test]
fn code_cursor_isolated_per_tab_and_file() {
    with_test_context("code_cursor_isolated_per_tab_and_file", |cx| {
        let repo_a = test_repo();
        let repo_b = test_repo();
        let (app, cx) = mount_repo(cx, &repo_a);
        cx.update(|window, cx| window.render_frame(cx));

        app.update(cx, |app, cx| {
            app.select_path(PathBuf::from("notes.txt"), false, cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));

        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.record_diff_line_click(
                    &DiffLinePosition::new("notes.txt", DiffSide::Modified, 2),
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
        });

        // Switching to README.md isolates per-file cursor.
        app.update(cx, |app, cx| {
            app.select_path(PathBuf::from("README.md"), false, cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert_eq!(with_app(cx, |cx| app.read(cx).active_code_cursor(cx)), None);

        // Switching back to notes.txt restores line 2 cursor.
        app.update(cx, |app, cx| {
            app.select_path(PathBuf::from("notes.txt"), false, cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert_eq!(
            with_app(cx, |cx| app.read(cx).active_code_cursor(cx)),
            Some(DiffLinePosition::new("notes.txt", DiffSide::Modified, 2))
        );

        // Opening second tab isolates per-tab cursor.
        app.update(cx, |app, cx| app.open_repository(repo_b.path.clone(), cx));
        cx.run_until_parked();
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        app.update(cx, |app, cx| {
            app.select_path(PathBuf::from("notes.txt"), false, cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert_eq!(with_app(cx, |cx| app.read(cx).active_code_cursor(cx)), None);
    });
}

#[test]
fn diff_cursor_moves_when_clicking_line_row_blank_space() {
    with_test_context(
        "diff_cursor_moves_when_clicking_line_row_blank_space",
        |cx| {
            let repo = test_repo();
            let (app, cx) = mount_repo(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            app.update(cx, |app, cx| {
                app.select_path(PathBuf::from("notes.txt"), false, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            // Click to the right of `source` text on the first row (blank space on `line-row`).
            let source_bounds =
                cx.update(|window, _| window.within(("new", 0usize)).find("source").bounds());
            let blank_point = gpui_kit::point(
                source_bounds.right() + gpui_kit::px(40.0),
                source_bounds.center().y,
            );
            cx.simulate_mouse_move(blank_point, None, gpui_kit::Modifiers::default());
            cx.simulate_click(blank_point, gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            let initial = with_app(cx, |cx| app.read(cx).active_code_cursor(cx))
                .expect("clicking blank space on diff line-row sets active code cursor");
            assert_eq!(initial.path().as_str(), "notes.txt");
            assert_eq!(initial.line(), 1);

            cx.simulate_keystrokes("down");
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            let after_down = with_app(cx, |cx| app.read(cx).active_code_cursor(cx))
                .expect("down arrow moves cursor after clicking blank space");
            assert_eq!(after_down.line(), 2);
        },
    );
}

#[test]
fn file_preview_cursor_moves_when_clicking_line_row_blank_space() {
    with_test_context(
        "file_preview_cursor_moves_when_clicking_line_row_blank_space",
        |cx| {
            let mut repo = test_repo();
            fs::write(repo.path.join("short.txt"), "a\n\nb\n").expect("write short file");
            let cli = GitCli::default();
            cli.run(&repo.path, &["add", "short.txt"])
                .expect("stage short.txt");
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
                    "Add short file",
                ],
                None,
            )
            .expect("commit short.txt");
            reload_test_repo(&mut repo);

            let (app, cx) = mount_repo(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));
            app.update(cx, |app, cx| {
                app.open_repo_file(PathBuf::from("short.txt"), cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            // Click on the empty second line row inside the read-only Editor.
            let preview_bounds = cx
                .debug_bounds("file-preview-text")
                .expect("file-preview-text mounted");
            let line1_pt = gpui_kit::point(
                preview_bounds.left() + gpui_kit::px(120.0),
                preview_bounds.top() + gpui_kit::px(10.0),
            );
            cx.simulate_click(line1_pt, gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            cx.simulate_keystrokes("down");
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            let second = with_app(cx, |cx| app.read(cx).active_code_cursor(cx))
                .expect("moving to empty line in file preview sets active code cursor");
            assert_eq!(second.path().as_str(), "short.txt");
            assert_eq!(second.line(), 2);

            cx.simulate_keystrokes("down");
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            let third = with_app(cx, |cx| app.read(cx).active_code_cursor(cx))
                .expect("down arrow moves preview cursor from empty line");
            assert_eq!(third.line(), 3);
        },
    );
}

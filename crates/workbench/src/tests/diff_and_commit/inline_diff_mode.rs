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

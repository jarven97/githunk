use std::fs;
use std::path::PathBuf;

use githunk_diff::{DiffLinePosition, DiffSide};

use super::*;

fn right_click_point(cx: &mut gpui_kit::VisualTestContext, pt: gpui_kit::Point<gpui_kit::Pixels>) {
    cx.simulate_mouse_move(pt, None, gpui_kit::Modifiers::default());
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.pointer_down(pt, gpui_kit::MouseButton::Right, cx);
        window.pointer_up(pt, gpui_kit::MouseButton::Right, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

fn multiline_repo() -> TestRepo {
    let mut repo = test_repo();
    let cli = GitCli::default();
    fs::create_dir_all(repo.path.join("src")).expect("create src dir");
    fs::write(
        repo.path.join("src/app.rs"),
        "fn l1() {}\nfn l2() {}\nfn l3() {}\nfn l4() {}\nfn l5() {}\nfn l6() {}\n",
    )
    .expect("write src/app.rs");
    cli.run(&repo.path, &["add", "src/app.rs"])
        .expect("stage src/app.rs");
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
            "Add multi-line src/app.rs",
        ],
        None,
    )
    .expect("commit src/app.rs");
    reload_test_repo(&mut repo);
    repo
}

fn conflict_repo() -> TestRepo {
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
    fs::write(repo.path.join("notes.txt"), "one\nincoming\nthree\n").expect("write incoming");
    cli.run(&repo.path, &["commit", "-am", "Incoming change"])
        .expect("commit incoming");
    cli.run(&repo.path, &["checkout", "main"])
        .expect("checkout main");
    fs::write(repo.path.join("notes.txt"), "one\ncurrent\nthree\n").expect("write current");
    cli.run(&repo.path, &["commit", "-am", "Current change"])
        .expect("commit current");
    let _ = cli.run(&repo.path, &["merge", "other"]);
    reload_test_repo(&mut repo);
    repo
}

#[test]
fn diff_context_menu_outside_selection_moves_cursor_and_copies_line_reference() {
    with_test_context(
        "diff_context_menu_outside_selection_moves_cursor_and_copies_line_reference",
        |cx| {
            let _locale_guard = crate::lock_locale_for_test();
            rust_i18n::set_locale("en");
            let repo = multiline_repo();
            let oid = repo.history.head.expect("head oid");
            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            app.update(cx, |app, cx| {
                app.select_commit(oid, cx);
                app.select_commit_path(PathBuf::from("src/app.rs"), cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            // Select lines 1..=2 first.
            cx.update(|window, cx| window.drag_to(("line", 0usize), ("line", 1usize), cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            // Right-click on line 5 (outside L1..=L2) moves cursor to L5 and copies src/app.rs:L5.
            let l5_pt = cx
                .update(|window, _| window.within(("new", 4usize)).find("source").bounds())
                .center();
            right_click_point(cx, l5_pt);

            assert_eq!(
                with_app(cx, |cx| app.read(cx).active_code_cursor(cx)),
                Some(DiffLinePosition::new("src/app.rs", DiffSide::Modified, 5))
            );
            let copy_ref_label =
                crate::t!("code_menu.copy_line_ref", line_ref = "src/app.rs:L5").to_string();
            assert!(cx.update(|window, _| window.try_find_by_label(&copy_ref_label).is_some()));
            click_label(cx, &copy_ref_label);
            cx.run_until_parked();

            let clipboard = cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .expect("clipboard text");
            assert_eq!(clipboard, "src/app.rs:L5");
        },
    );
}

#[test]
fn working_tree_diff_context_menu_stages_hunk_and_toggles_blame() {
    with_test_context(
        "working_tree_diff_context_menu_stages_hunk_and_toggles_blame",
        |cx| {
            let _locale_guard = crate::lock_locale_for_test();
            rust_i18n::set_locale("en");
            let repo = test_repo();
            let (_app, cx) = mount_repo_with_root(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            cx.update(|window, cx| window.click("file:unstaged:notes.txt", cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            let l2_pt = cx
                .update(|window, _| window.within(("new", 1usize)).find("source").bounds())
                .center();
            right_click_point(cx, l2_pt);

            let stage_hunk_label = crate::t!("diff.stage_hunk").to_string();
            let blame_label = crate::t!("blame.toggle").to_string();
            let stage_item_bounds = cx.update(|window, _| {
                assert!(
                    window
                        .within("popup-menu")
                        .try_find_by_label(&blame_label)
                        .is_some()
                );
                window
                    .within("popup-menu")
                    .find_by_label(&stage_hunk_label)
                    .bounds()
            });

            // Click Stage Hunk from the Diff context menu.
            cx.simulate_mouse_move(
                stage_item_bounds.center(),
                None,
                gpui_kit::Modifiers::default(),
            );
            cx.simulate_click(stage_item_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            let status = GitCli::default()
                .output(&repo.path, &["status", "--porcelain"], None)
                .expect("git status");
            let stdout = String::from_utf8_lossy(&status.stdout);
            assert!(
                stdout.contains("M  notes.txt"),
                "Stage Hunk from context menu should stage notes.txt; status={stdout}"
            );
        },
    );
}

#[test]
fn file_preview_context_menu_moves_cursor_copies_line_ref_and_toggles_blame() {
    with_test_context(
        "file_preview_context_menu_moves_cursor_copies_line_ref_and_toggles_blame",
        |cx| {
            let _locale_guard = crate::lock_locale_for_test();
            rust_i18n::set_locale("en");
            let repo = multiline_repo();
            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            app.update(cx, |app, cx| {
                app.open_repo_file(PathBuf::from("src/app.rs"), cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            let preview_bounds = cx
                .debug_bounds("file-preview-text")
                .expect("file-preview-text mounted");
            let click_pt = gpui_kit::point(
                preview_bounds.left() + gpui_kit::px(80.0),
                preview_bounds.top() + gpui_kit::px(10.0),
            );
            cx.simulate_click(click_pt, gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            cx.simulate_keystrokes("down");
            cx.simulate_keystrokes("down");
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            let l3_pt = preview_bounds.center();
            right_click_point(cx, l3_pt);

            assert_eq!(
                with_app(cx, |cx| app.read(cx).active_code_cursor(cx)),
                Some(DiffLinePosition::new("src/app.rs", DiffSide::Modified, 3))
            );
            let copy_ref_label =
                crate::t!("code_menu.copy_line_ref", line_ref = "src/app.rs:L3").to_string();
            click_label(cx, &copy_ref_label);
            cx.run_until_parked();
            assert_eq!(
                cx.read_from_clipboard().and_then(|i| i.text()).as_deref(),
                Some("src/app.rs:L3")
            );

            // Reopen context menu -> toggle Blame.
            right_click_point(cx, l3_pt);
            let blame_label = crate::t!("blame.toggle").to_string();
            click_label(cx, &blame_label);
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            assert!(with_app(cx, |cx| app
                .read(cx)
                .file_tree_diff
                .diff_blame_enabled));
        },
    );
}

#[test]
fn conflict_editor_context_menu_handles_hunk_accept_and_common_lines() {
    with_test_context(
        "conflict_editor_context_menu_handles_hunk_accept_and_common_lines",
        |cx| {
            let _locale_guard = crate::lock_locale_for_test();
            rust_i18n::set_locale("en");
            let repo = conflict_repo();
            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            app.update(cx, |app, cx| {
                app.set_conflict_view_mode(crate::settings::ConflictViewMode::TwoPlusOne, cx);
                app.select_path(PathBuf::from("notes.txt"), false, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            assert!(cx.debug_bounds("conflict-workspace-2plus1").is_some());

            // Display row 0 on Current pane is CommonLine line 1 ("one").
            let common_pt = cx
                .update(|window, _| window.find(("conflict-pane-current", 0usize)).bounds())
                .center();
            right_click_point(cx, common_pt);

            assert_eq!(
                with_app(cx, |cx| app.read(cx).active_code_cursor(cx)),
                Some(DiffLinePosition::new("notes.txt", DiffSide::Original, 1))
            );
            let accept_current_label = crate::t!("conflict.accept_current").to_string();
            let copy_common_ref =
                crate::t!("code_menu.copy_line_ref", line_ref = "notes.txt:L1").to_string();
            assert!(
                cx.update(|window, _| window
                    .within("popup-menu")
                    .try_find_by_label(&accept_current_label)
                    .is_none()),
                "common context lines outside a conflict hunk should not offer Accept Current"
            );
            assert!(cx.update(|window, _| {
                window
                    .within("popup-menu")
                    .try_find_by_label(&copy_common_ref)
                    .is_some()
            }));
            click_label(cx, &copy_common_ref);
            cx.run_until_parked();
            assert_eq!(
                cx.read_from_clipboard().and_then(|i| i.text()).as_deref(),
                Some("notes.txt:L1")
            );

            // Row 1 is HunkHeader, Row 2 is HunkLine ("current") on Current pane.
            let hunk_line_pt = cx
                .update(|window, _| window.find(("conflict-pane-current", 2usize)).bounds())
                .center();
            right_click_point(cx, hunk_line_pt);

            assert_eq!(
                with_app(cx, |cx| app.read(cx).active_code_cursor(cx)),
                Some(DiffLinePosition::new("notes.txt", DiffSide::Original, 2))
            );
            let accept_bounds = cx.update(|window, _| {
                window
                    .within("popup-menu")
                    .find_by_label(&accept_current_label)
                    .bounds()
            });
            cx.simulate_mouse_move(accept_bounds.center(), None, gpui_kit::Modifiers::default());
            cx.simulate_click(accept_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            with_app(cx, |cx| {
                let model = app
                    .read(cx)
                    .file_tree_diff
                    .conflict_model
                    .as_ref()
                    .expect("conflict model");
                let choice = model.segments.iter().find_map(|seg| match seg {
                    crate::ui::ConflictSegment::Conflict(hunk) => Some(hunk.choice),
                    crate::ui::ConflictSegment::Common { .. } => None,
                });
                assert_eq!(choice, Some(crate::ui::ConflictHunkChoice::Current));
            });

            // Drag-select row 0 ("one") and row 2 ("current") on Current pane -> right-click inside selection offers Copy.
            let r0 = cx.update(|window, _| window.find(("conflict-pane-current", 0usize)).bounds());
            let r2 = cx.update(|window, _| window.find(("conflict-pane-current", 2usize)).bounds());
            let pane_scroll = cx
                .debug_bounds("conflict-pane-current-scroll")
                .expect("current pane scroll");
            let start_pt = gpui_kit::point(r0.left() + gpui_kit::px(60.0), r0.center().y);
            let end_pt = gpui_kit::point(
                (r2.left() + gpui_kit::px(160.0)).min(pane_scroll.right() - gpui_kit::px(24.0)),
                r2.center().y,
            );
            cx.simulate_mouse_down(
                start_pt,
                gpui_kit::MouseButton::Left,
                gpui_kit::Modifiers::default(),
            );
            cx.simulate_mouse_move(
                end_pt,
                Some(gpui_kit::MouseButton::Left),
                gpui_kit::Modifiers::default(),
            );
            cx.simulate_mouse_up(
                end_pt,
                gpui_kit::MouseButton::Left,
                gpui_kit::Modifiers::default(),
            );
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            let selected = with_app(cx, |cx| {
                app.read(cx)
                    .file_tree_diff
                    .conflict_current_scroll
                    .selected_text()
            });
            assert!(
                selected.contains("current"),
                "expected active selection containing 'current', got {selected:?}"
            );

            right_click_point(cx, r2.center());
            let copy_label = crate::t!("code_menu.copy").to_string();
            assert!(cx.update(|window, _| {
                window
                    .within("popup-menu")
                    .try_find_by_label(&copy_label)
                    .is_some()
            }));
            click_label(cx, &copy_label);
            cx.run_until_parked();
            assert_eq!(
                cx.read_from_clipboard().and_then(|i| i.text()).as_deref(),
                Some(selected.as_str())
            );
        },
    );
}

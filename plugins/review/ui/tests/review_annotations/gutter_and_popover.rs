use super::*;

#[test]
fn review_multiline_comment_marks_every_line_and_popover_causes_zero_shift() {
    with_test_context(
        "review_multiline_comment_marks_every_line_and_popover_causes_zero_shift",
        |cx| {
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

            // Add a multi-line comment on L2..=L4 through the UI composer flow.
            cx.update(|window, cx| {
                let svc = review_runtime(&app, cx);
                svc.begin_comment(
                    "src/app.rs".to_string(),
                    Some("modified".to_string()),
                    Some(2),
                    Some(4),
                    window,
                    cx,
                );
                window.render_frame(cx);
            });

            assert!(cx.debug_bounds("review-popover-content").is_some());
            with_app(cx, |cx| {
                let anchor = review_runtime(&app, cx)
                    .active_popover(cx)
                    .expect("compose popover open")
                    .anchor;
                assert_eq!(
                    anchor.line(),
                    4,
                    "add-comment popover for L2..=L4 must anchor at bottom line 4 (GitHub-style)"
                );
            });
            cx.update(|window, cx| window.input("Multi-line issue", cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            let save_bounds = cx
                .debug_bounds("review-popover-save")
                .expect("popover save button visible");
            cx.simulate_click(save_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            // Popover closes after save and every covered line L2, L3, L4 has a gutter marker.
            assert!(cx.debug_bounds("review-popover-content").is_none());
            with_app(cx, |cx| {
                let comments = review_runtime(&app, cx).active_draft_comments(cx);
                assert_eq!(comments.len(), 1, "comment should be saved: {comments:?}");
                assert_eq!(comments[0].start_line, Some(2));
                assert_eq!(comments[0].end_line, Some(4));
            });
            assert!(cx.debug_bounds("review-gutter-marker-mod-1").is_none());
            assert!(
                cx.debug_bounds("review-gutter-marker-mod-2").is_some(),
                "expected mod-2; mod-3={:?}, mod-4={:?}",
                cx.debug_bounds("review-gutter-marker-mod-3"),
                cx.debug_bounds("review-gutter-marker-mod-4")
            );
            assert!(cx.debug_bounds("review-gutter-marker-mod-3").is_some());
            assert!(cx.debug_bounds("review-gutter-marker-mod-4").is_some());
            assert!(cx.debug_bounds("review-gutter-marker-mod-5").is_none());

            // Hover `+` add-annotation button must no longer exist.
            assert!(
                cx.update(|window, _| window.try_find(("add-annotation", 0usize)).is_none()),
                "hover add-annotation button should be removed"
            );

            // Record Y-positions of line 4 (anchor) and line 5 before opening inline review card.
            let line4_y_before = cx
                .update(|window, _| window.within(("new", 3usize)).find("source").bounds())
                .origin
                .y;
            let line5_y_before = cx
                .update(|window, _| window.within(("new", 4usize)).find("source").bounds())
                .origin
                .y;

            // Click centered midpoint anchor bubble on line 3 (for L2..=L4) to open the inline review card in View mode.
            let marker3 = cx
                .debug_bounds("review-gutter-marker-mod-3")
                .expect("centered anchor marker on line 3");
            cx.simulate_click(marker3.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            let card_bounds = cx
                .debug_bounds("review-popover-content")
                .expect("inline review card open");
            assert!(
                cx.debug_bounds("review-popover-input").is_none(),
                "opening an existing comment must start in rendered Markdown View mode"
            );
            let line4_y_after = cx
                .update(|window, _| window.within(("new", 3usize)).find("source").bounds())
                .origin
                .y;
            let line5_y_after = cx
                .update(|window, _| window.within(("new", 4usize)).find("source").bounds())
                .origin
                .y;
            assert_eq!(
                line4_y_before, line4_y_after,
                "opening inline review card must not shift lines at or above the anchor"
            );
            assert!(
                line5_y_after > line5_y_before
                    && line5_y_after >= card_bounds.bottom() - gpui_kit::px(2.0),
                "inline review card ({card_bounds:?}) must flow between line 4 and line 5 (before={line5_y_before:?}, after={line5_y_after:?})"
            );

            let comment_id = with_app(cx, |cx| {
                review_runtime(&app, cx).active_draft_comments(cx)[0]
                    .id
                    .clone()
            });

            // Toggle resolved directly from inside the View card.
            let resolve_bounds = cx.update(|window, _| {
                window
                    .find(gpui_kit::ElementId::Name(
                        format!("review-popover-resolve:{comment_id}").into(),
                    ))
                    .bounds()
            });
            cx.simulate_click(resolve_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            assert!(with_app(cx, |cx| {
                review_runtime(&app, cx).active_draft_comments(cx)[0].resolved
            }));

            // Click Edit to switch into Compose mode, type, and save.
            let edit_bounds = cx.update(|window, _| {
                window
                    .find(gpui_kit::ElementId::Name(
                        format!("review-popover-edit:{comment_id}").into(),
                    ))
                    .bounds()
            });
            cx.simulate_click(edit_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            let input_bounds = cx
                .debug_bounds("review-popover-input")
                .expect("compose popover input");
            cx.simulate_click(input_bounds.center(), gpui_kit::Modifiers::default());
            cx.update(|window, cx| window.input(" (edited)", cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            assert!(with_app(cx, |cx| {
                review_runtime(&app, cx).active_draft_comments(cx)[0]
                    .body
                    .contains("(edited)")
            }));
            let update_bounds = cx
                .debug_bounds("review-popover-save")
                .expect("update save button");
            cx.simulate_click(update_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            // Reopen centered midpoint anchor marker and delete comment from View mode.
            let marker3 = cx
                .debug_bounds("review-gutter-marker-mod-3")
                .expect("centered anchor marker on line 3");
            cx.simulate_click(marker3.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            let delete_bounds = cx.update(|window, _| {
                window
                    .find(gpui_kit::ElementId::Name(
                        format!("review-popover-delete:{comment_id}").into(),
                    ))
                    .bounds()
            });
            cx.simulate_click(delete_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            assert!(cx.debug_bounds("review-popover-content").is_none());
            assert!(cx.debug_bounds("review-gutter-marker-mod-2").is_none());
            assert!(cx.debug_bounds("review-gutter-marker-mod-3").is_none());
            assert!(cx.debug_bounds("review-gutter-marker-mod-4").is_none());
        },
    );
}

#[test]
fn review_gutter_drag_preserves_selection_without_auto_popup_and_opens_via_context_menu() {
    with_test_context(
        "review_gutter_drag_preserves_selection_without_auto_popup_and_opens_via_context_menu",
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

            // Focus diff and press Cmd+A (select_all) -> must NOT open compose popover.
            cx.update(|window, cx| {
                window.within(("new", 0usize)).click("source", cx);
                window.press(
                    if cfg!(target_os = "macos") {
                        "cmd-a"
                    } else {
                        "ctrl-a"
                    },
                    cx,
                );
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            assert!(
                cx.debug_bounds("review-popover-content").is_none(),
                "select_all must not trigger comment composer"
            );

            // Single-line gutter click only moves cursor without opening composer.
            cx.update(|window, cx| window.click(("line", 0usize), cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            assert!(cx.debug_bounds("review-popover-content").is_none());
            assert_eq!(
                with_app(cx, |cx| app.read(cx).active_code_cursor(cx)),
                Some(DiffLinePosition::new("src/app.rs", DiffSide::Modified, 1))
            );

            // Dragging across gutter lines 1..=3 selects the range without auto-opening composer.
            cx.update(|window, cx| window.drag_to(("line", 0usize), ("line", 2usize), cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            assert!(
                cx.debug_bounds("review-popover-content").is_none(),
                "gutter drag should preserve selection and let right-click context menu open composer"
            );

            // Right-click inside the selected range (line 2) -> click "Add comment (L1–L3)".
            let line2_pt = cx
                .update(|window, _| window.within(("new", 1usize)).find("source").bounds())
                .center();
            right_click_point(cx, line2_pt);

            let add_menu_label = "Add comment (L1–L3)";
            let item_bounds = cx.update(|window, _| window.find_by_label(add_menu_label).bounds());
            cx.simulate_mouse_move(item_bounds.center(), None, gpui_kit::Modifiers::default());
            cx.simulate_click(item_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            assert!(cx.debug_bounds("review-popover-content").is_some());
            assert!(cx.debug_bounds("review-popover-input").is_some());

            cx.update(|window, cx| window.input("Dragged range comment", cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            let save_bounds = cx.debug_bounds("review-popover-save").expect("save button");
            cx.simulate_click(save_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            assert!(cx.debug_bounds("review-gutter-marker-mod-1").is_some());
            assert!(cx.debug_bounds("review-gutter-marker-mod-2").is_some());
            assert!(cx.debug_bounds("review-gutter-marker-mod-3").is_some());
            with_app(cx, |cx| {
                let comments = review_runtime(&app, cx).active_draft_comments(cx);
                let saved = &comments[0];
                assert_eq!(saved.start_line, Some(1));
                assert_eq!(saved.end_line, Some(3));
            });
        },
    );
}

#[test]
fn review_bar_omits_add_button_and_displays_comments_created_from_code_menu() {
    with_test_context(
        "review_bar_omits_add_button_and_displays_comments_created_from_code_menu",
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

            // Right-side ReviewBar must NOT render the old Add Comment button or inline form.
            assert!(
                cx.debug_bounds("review-bar-add-comment").is_none(),
                "ReviewBar should no longer render an Add Comment button"
            );
            assert!(
                cx.update(|window, _| window.try_find("review-comment-input").is_none()),
                "ReviewBar should not render an inline comment input"
            );

            // Right-click code line 3 -> open context menu -> Add comment (L3).
            let line3_pt = cx
                .update(|window, _| window.within(("new", 2usize)).find("source").bounds())
                .center();
            right_click_point(cx, line3_pt);
            let add_label = "Add comment (L3)";
            let add_bounds = cx.update(|window, _| window.find_by_label(add_label).bounds());
            cx.simulate_mouse_move(add_bounds.center(), None, gpui_kit::Modifiers::default());
            cx.simulate_click(add_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            assert!(cx.debug_bounds("review-popover-content").is_some());
            assert!(
                cx.update(|window, _| window.try_find("review-comment-input").is_none()),
                "line comment composer should open beside code, not inline in ReviewBar"
            );

            cx.update(|window, cx| window.input("Cursor anchored comment", cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            let save_bounds = cx.debug_bounds("review-popover-save").expect("save button");
            cx.simulate_click(save_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            let saved_id = with_app(cx, |cx| {
                let comments = review_runtime(&app, cx).active_draft_comments(cx);
                let saved = &comments[0];
                assert_eq!(saved.start_line, Some(3));
                assert_eq!(saved.end_line, Some(3));
                saved.id.clone()
            });

            // Clicking comment card in ReviewBar jumps to line 3 and opens floating View Popover.
            cx.update(|window, cx| {
                window.click(
                    gpui_kit::ElementId::Name(format!("review-nav-comment:{saved_id}").into()),
                    cx,
                );
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            assert!(cx.debug_bounds("review-popover-content").is_some());

            // Deleting comment removes it from ReviewBar list.
            cx.update(|window, cx| {
                window.click(
                    gpui_kit::ElementId::Name(format!("review-nav-del:{saved_id}").into()),
                    cx,
                );
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            with_app(cx, |cx| {
                assert!(
                    review_runtime(&app, cx)
                        .active_draft_comments(cx)
                        .is_empty()
                );
            });
        },
    );
}

#[test]
fn review_blame_view_shows_gutter_markers_left_of_line_numbers() {
    with_test_context(
        "review_blame_view_shows_gutter_markers_left_of_line_numbers",
        |cx| {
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

            // Save a comment spanning L2..=L3 before enabling Blame view.
            cx.update(|window, cx| {
                let svc = review_runtime(&app, cx);
                svc.begin_comment(
                    "src/app.rs".to_string(),
                    Some("modified".to_string()),
                    Some(2),
                    Some(3),
                    window,
                    cx,
                );
                window.render_frame(cx);
            });
            cx.update(|window, cx| window.input("Blame view comment", cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            let save_bounds = cx.debug_bounds("review-popover-save").expect("save button");
            cx.simulate_click(save_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            // Enable Blame view.
            app.update(cx, |app, cx| app.toggle_diff_blame(cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            assert!(cx.debug_bounds("idea-blame-view").is_some());

            let marker2 = cx
                .debug_bounds("review-gutter-marker-mod-2")
                .expect("blame marker on line 2");
            let marker3 = cx
                .debug_bounds("review-gutter-marker-mod-3")
                .expect("blame marker on line 3");
            let code2 = cx
                .debug_bounds("idea-blame-code-1")
                .expect("blame code on row 1 (line 2)");
            assert!(
                marker2.right() <= code2.left(),
                "blame marker ({marker2:?}) should sit to the left of code/line numbers ({code2:?})"
            );
            assert!(marker3.top() > marker2.top());

            // For L2..=L3, the centered midpoint anchor bubble sits on line 2.
            cx.simulate_click(marker2.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            assert!(cx.debug_bounds("review-popover-content").is_some());
        },
    );
}

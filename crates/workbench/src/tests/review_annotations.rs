use githunk_plugin_review_api::{ReviewCategory, ReviewSeverity};
use gpui_kit::component::ThemeColor;
use gpui_kit::component::diff::{DiffLinePosition, DiffSide};

use super::*;
use crate::app::review::{ActiveReviewPopover, CommentSelection, ReviewPopoverMode};
use crate::ui::{
    ReviewAnnotationData, ReviewGutterMarkerKind, build_review_decorations,
    build_review_gutter_markers, classify_review_gutter_marker,
};

fn make_annotation(
    id: &str,
    line: usize,
    end_line: usize,
    severity: ReviewSeverity,
    resolved: bool,
) -> ReviewAnnotationData {
    ReviewAnnotationData {
        id: id.to_string(),
        path: "src/app.rs".to_string(),
        side: DiffSide::Modified,
        line,
        end_line,
        severity,
        category: ReviewCategory::General,
        resolved,
        body: format!("Comment {id}"),
    }
}

fn review_commit_repo() -> TestRepo {
    let mut repo = test_repo();
    let cli = GitCli::default();
    fs::create_dir_all(repo.path.join("src")).expect("create src dir");
    fs::write(
        repo.path.join("src/app.rs"),
        "fn l1() {}\nfn l2() {}\nfn l3() {}\nfn l4() {}\nfn l5() {}\nfn l6() {}\n",
    )
    .expect("write src/app.rs");
    cli.run(&repo.path, &["add", "."]).expect("stage clean");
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
            "Reviewable multi-line commit",
        ],
        None,
    )
    .expect("commit reviewable file");
    reload_test_repo(&mut repo);
    repo
}

#[test]
fn review_gutter_markers_cover_every_line_aggregate_overlaps_and_rank_severity() {
    let data = vec![
        make_annotation("a", 2, 4, ReviewSeverity::Note, false),
        make_annotation("b", 3, 5, ReviewSeverity::Blocker, false),
        make_annotation("c", 3, 3, ReviewSeverity::Major, true),
    ];

    let (markers, groups) = build_review_gutter_markers(&data, true, None);
    let lines: Vec<usize> = markers.iter().map(|m| m.position().line()).collect();
    assert_eq!(lines, vec![2, 3, 4, 5]);

    let l3 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 3);
    assert_eq!(groups[&l3].len(), 3);
    let l2 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 2);
    assert_eq!(groups[&l2].len(), 1);
    let l4 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 4);
    assert_eq!(groups[&l4].len(), 2);

    // When hidden and no popover is open, no markers are produced.
    let (hidden_markers, hidden_groups) = build_review_gutter_markers(&data, false, None);
    assert!(hidden_markers.is_empty());
    assert!(hidden_groups.is_empty());

    // An open compose popover on an uncommented line adds a marker anchor there.
    let compose_anchor = ActiveReviewPopover {
        anchor: DiffLinePosition::new("src/app.rs", DiffSide::Modified, 6),
        mode: ReviewPopoverMode::Compose,
    };
    let (compose_markers, compose_groups) =
        build_review_gutter_markers(&data, false, Some(&compose_anchor));
    assert_eq!(compose_markers.len(), 1);
    assert_eq!(compose_markers[0].position(), &compose_anchor.anchor);
    assert!(compose_groups[&compose_anchor.anchor].is_empty());
}

#[test]
fn review_gutter_marker_classification_anchors_start_lines_and_connects_continuations() {
    let pos = |line: usize| DiffLinePosition::new("src/app.rs", DiffSide::Modified, line);

    // 1. Single-line comment renders a standalone anchor without vertical stems.
    let single = vec![make_annotation("s", 5, 5, ReviewSeverity::Note, false)];
    let (_, single_groups) = build_review_gutter_markers(&single, true, None);
    assert_eq!(
        classify_review_gutter_marker(&pos(5), &single_groups[&pos(5)], None),
        ReviewGutterMarkerKind::Anchor {
            count: 1,
            continues_above: false,
            continues_below: false,
        }
    );

    // 2. Multi-line comment (L10..=L13): icon on L10, vertical bar on L11-L12, rounded end on L13.
    let multi = vec![make_annotation("m", 10, 13, ReviewSeverity::Major, false)];
    let (_, multi_groups) = build_review_gutter_markers(&multi, true, None);
    assert_eq!(
        classify_review_gutter_marker(&pos(10), &multi_groups[&pos(10)], None),
        ReviewGutterMarkerKind::Anchor {
            count: 1,
            continues_above: false,
            continues_below: true,
        }
    );
    assert_eq!(
        classify_review_gutter_marker(&pos(11), &multi_groups[&pos(11)], None),
        ReviewGutterMarkerKind::RangeMiddle
    );
    assert_eq!(
        classify_review_gutter_marker(&pos(12), &multi_groups[&pos(12)], None),
        ReviewGutterMarkerKind::RangeMiddle
    );
    assert_eq!(
        classify_review_gutter_marker(&pos(13), &multi_groups[&pos(13)], None),
        ReviewGutterMarkerKind::RangeEnd
    );

    // 3. Overlapping multi-line comments (L10..=L15 and L12..=L14):
    // L10 & L12 are anchors (L12 connects both above and below with count=2),
    // L11/L13/L14 are middle continuations, and L15 terminates the combined span.
    let overlap = vec![
        make_annotation("a", 10, 15, ReviewSeverity::Note, false),
        make_annotation("b", 12, 14, ReviewSeverity::Blocker, false),
    ];
    let (_, overlap_groups) = build_review_gutter_markers(&overlap, true, None);
    assert_eq!(
        classify_review_gutter_marker(&pos(10), &overlap_groups[&pos(10)], None),
        ReviewGutterMarkerKind::Anchor {
            count: 1,
            continues_above: false,
            continues_below: true,
        }
    );
    assert_eq!(
        classify_review_gutter_marker(&pos(11), &overlap_groups[&pos(11)], None),
        ReviewGutterMarkerKind::RangeMiddle
    );
    assert_eq!(
        classify_review_gutter_marker(&pos(12), &overlap_groups[&pos(12)], None),
        ReviewGutterMarkerKind::Anchor {
            count: 2,
            continues_above: true,
            continues_below: true,
        }
    );
    assert_eq!(
        classify_review_gutter_marker(&pos(13), &overlap_groups[&pos(13)], None),
        ReviewGutterMarkerKind::RangeMiddle
    );
    assert_eq!(
        classify_review_gutter_marker(&pos(14), &overlap_groups[&pos(14)], None),
        ReviewGutterMarkerKind::RangeMiddle
    );
    assert_eq!(
        classify_review_gutter_marker(&pos(15), &overlap_groups[&pos(15)], None),
        ReviewGutterMarkerKind::RangeEnd
    );

    // 4. Opening a View popover on a continuation line keeps it as RangeMiddle,
    // while opening a Compose popover promotes that line to an Anchor.
    let view_on_l11 = ActiveReviewPopover {
        anchor: pos(11),
        mode: ReviewPopoverMode::View,
    };
    assert_eq!(
        classify_review_gutter_marker(&pos(11), &multi_groups[&pos(11)], Some(&view_on_l11)),
        ReviewGutterMarkerKind::RangeMiddle
    );

    let compose_on_l11 = ActiveReviewPopover {
        anchor: pos(11),
        mode: ReviewPopoverMode::Compose,
    };
    assert_eq!(
        classify_review_gutter_marker(&pos(11), &multi_groups[&pos(11)], Some(&compose_on_l11)),
        ReviewGutterMarkerKind::Anchor {
            count: 1,
            continues_above: true,
            continues_below: true,
        }
    );

    let compose_on_empty = ActiveReviewPopover {
        anchor: pos(20),
        mode: ReviewPopoverMode::Compose,
    };
    assert_eq!(
        classify_review_gutter_marker(&pos(20), &[], Some(&compose_on_empty)),
        ReviewGutterMarkerKind::Anchor {
            count: 0,
            continues_above: false,
            continues_below: false,
        }
    );
}

#[test]
fn review_decorations_are_empty_at_rest_and_highlight_only_open_popover() {
    let colors = ThemeColor::default();
    let data = vec![
        make_annotation("a", 2, 4, ReviewSeverity::Major, false),
        make_annotation("b", 6, 6, ReviewSeverity::Blocker, false),
    ];

    // Resting state must not tint any code lines.
    assert!(build_review_decorations(&data, None, None, colors).is_empty());

    // View popover on L3 highlights only the comment(s) covering L3 (L2..=L4).
    let active_view = ActiveReviewPopover {
        anchor: DiffLinePosition::new("src/app.rs", DiffSide::Modified, 3),
        mode: ReviewPopoverMode::View,
    };
    let decos = build_review_decorations(&data, Some(&active_view), None, colors);
    assert_eq!(decos.len(), 1);
    assert_eq!(decos[0].range().start(), 2);
    assert_eq!(decos[0].range().end(), 4);
}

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
                app.update(cx, |app, cx| {
                    app.begin_review_comment(
                        CommentSelection {
                            path: "src/app.rs".to_string(),
                            side: Some("modified".to_string()),
                            start_line: Some(2),
                            end_line: Some(4),
                        },
                        window,
                        cx,
                    );
                });
                window.render_frame(cx);
            });

            assert!(cx.debug_bounds("review-popover-content").is_some());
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
                let app = app.read(cx);
                let key = app.review_context(cx).expect("review context").key;
                let comments = &app.review.drafts[&key].comments;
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

            // Record Y-position of line 5 before opening popover.
            let line5_y_before = cx
                .update(|window, _| window.within(("new", 4usize)).find("source").bounds())
                .origin
                .y;

            // Click marker on line 3 to open floating View Popover.
            let marker3 = cx
                .debug_bounds("review-gutter-marker-mod-3")
                .expect("marker on line 3");
            cx.simulate_click(marker3.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            assert!(cx.debug_bounds("review-popover-content").is_some());
            let line5_y_after = cx
                .update(|window, _| window.within(("new", 4usize)).find("source").bounds())
                .origin
                .y;
            assert_eq!(
                line5_y_before, line5_y_after,
                "opening floating review popover must not shift code lines vertically"
            );

            let comment_id = with_app(cx, |cx| {
                let app = app.read(cx);
                let key = app.review_context(cx).expect("review context").key;
                app.review.drafts[&key].comments[0].id.clone()
            });

            // Toggle resolved from inside the floating Popover.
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
                let app = app.read(cx);
                let key = app.review_context(cx).expect("review context").key;
                app.review.drafts[&key].comments[0].resolved
            }));

            // Edit from inside the floating Popover.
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
            cx.update(|window, cx| window.input(" (edited)", cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            let update_bounds = cx
                .debug_bounds("review-popover-save")
                .expect("update save button");
            cx.simulate_click(update_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            assert!(with_app(cx, |cx| {
                let app = app.read(cx);
                let key = app.review_context(cx).expect("review context").key;
                app.review.drafts[&key].comments[0]
                    .body
                    .contains("(edited)")
            }));

            // Reopen marker and delete comment from inside Popover.
            let marker2 = cx
                .debug_bounds("review-gutter-marker-mod-2")
                .expect("marker on line 2");
            cx.simulate_click(marker2.center(), gpui_kit::Modifiers::default());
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
            cx.simulate_mouse_move(line2_pt, None, gpui_kit::Modifiers::default());
            cx.update(|window, cx| {
                window.render_frame(cx);
                window.pointer_down(line2_pt, gpui_kit::MouseButton::Right, cx);
                window.pointer_up(line2_pt, gpui_kit::MouseButton::Right, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            let add_menu_label =
                crate::t!("code_menu.add_comment_range", range = "L1–L3").to_string();
            let item_bounds = cx.update(|window, _| window.find_by_label(&add_menu_label).bounds());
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
                let app = app.read(cx);
                let key = app.review_context(cx).expect("review context").key;
                let saved = &app.review.drafts[&key].comments[0];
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
            cx.simulate_mouse_move(line3_pt, None, gpui_kit::Modifiers::default());
            cx.update(|window, cx| {
                window.render_frame(cx);
                window.pointer_down(line3_pt, gpui_kit::MouseButton::Right, cx);
                window.pointer_up(line3_pt, gpui_kit::MouseButton::Right, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            let add_label = crate::t!("code_menu.add_comment_range", range = "L3").to_string();
            let add_bounds = cx.update(|window, _| window.find_by_label(&add_label).bounds());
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
                let app = app.read(cx);
                let key = app.review_context(cx).expect("review context").key;
                let saved = &app.review.drafts[&key].comments[0];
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
                let app = app.read(cx);
                let key = app.review_context(cx).expect("review context").key;
                assert!(app.review.drafts[&key].comments.is_empty());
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
                app.update(cx, |app, cx| {
                    app.begin_review_comment(
                        CommentSelection {
                            path: "src/app.rs".to_string(),
                            side: Some("modified".to_string()),
                            start_line: Some(2),
                            end_line: Some(3),
                        },
                        window,
                        cx,
                    );
                });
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

            cx.simulate_click(marker2.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            assert!(cx.debug_bounds("review-popover-content").is_some());
        },
    );
}

#[test]
fn resolve_code_selection_range_and_view_popover_header_edge_cases() {
    use gpui_kit::component::diff::DiffLineRange;

    use crate::app::resolve_code_selection_range;
    use crate::ui::review_view_popover_header_label;

    let mod_lines = vec![
        (
            DiffLinePosition::new("src/app.rs", DiffSide::Modified, 1),
            "fn dup() {".to_string(),
        ),
        (
            DiffLinePosition::new("src/app.rs", DiffSide::Modified, 2),
            "    let a = 1;".to_string(),
        ),
        (
            DiffLinePosition::new("src/app.rs", DiffSide::Modified, 3),
            "}".to_string(),
        ),
        (
            DiffLinePosition::new("src/app.rs", DiffSide::Modified, 10),
            "fn dup() {".to_string(),
        ),
        (
            DiffLinePosition::new("src/app.rs", DiffSide::Modified, 11),
            "    let a = 1;".to_string(),
        ),
        (
            DiffLinePosition::new("src/app.rs", DiffSide::Modified, 12),
            "    let b = 2;".to_string(),
        ),
        (
            DiffLinePosition::new("src/app.rs", DiffSide::Modified, 13),
            "}".to_string(),
        ),
    ];
    let orig_lines = vec![(
        DiffLinePosition::new("src/app.rs", DiffSide::Original, 8),
        "fn removed_fn() {}".to_string(),
    )];

    // 1. Gutter selected_lines wins over text selection.
    let gutter = Some(DiffLineRange::new("src/app.rs", DiffSide::Modified, 4, 2));
    assert_eq!(
        resolve_code_selection_range(
            "src/app.rs",
            gutter,
            "ignored",
            None,
            &orig_lines,
            &mod_lines,
            DiffSide::Modified,
            None,
            &[],
        ),
        Some(DiffLineRange::new("src/app.rs", DiffSide::Modified, 2, 4))
    );

    // 2. Empty selected_text returns None even when stale drag endpoints remain.
    let p10 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 10);
    let p12 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 12);
    assert_eq!(
        resolve_code_selection_range(
            "src/app.rs",
            None,
            "",
            Some((&p10, &p12)),
            &orig_lines,
            &mod_lines,
            DiffSide::Modified,
            None,
            &[],
        ),
        None
    );

    // 3. Downward multi-line text drag resolves exact span.
    assert_eq!(
        resolve_code_selection_range(
            "src/app.rs",
            None,
            "dup() {\n    let a = 1;\n    let b",
            Some((&p10, &p12)),
            &orig_lines,
            &mod_lines,
            DiffSide::Modified,
            None,
            &[],
        ),
        Some(DiffLineRange::new("src/app.rs", DiffSide::Modified, 10, 12))
    );

    // 4. Trailing newline at start of next line does not inflate end line.
    let p13 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 13);
    assert_eq!(
        resolve_code_selection_range(
            "src/app.rs",
            None,
            "fn dup() {\n    let a = 1;\n    let b = 2;\n",
            Some((&p10, &p13)),
            &orig_lines,
            &mod_lines,
            DiffSide::Modified,
            None,
            &[],
        ),
        Some(DiffLineRange::new("src/app.rs", DiffSide::Modified, 10, 12))
    );

    // 5. Upward drag (anchor > focus) normalizes start..=end.
    assert_eq!(
        resolve_code_selection_range(
            "src/app.rs",
            None,
            "dup() {\n    let a = 1;\n}",
            Some((
                &DiffLinePosition::new("src/app.rs", DiffSide::Modified, 3),
                &DiffLinePosition::new("src/app.rs", DiffSide::Modified, 1),
            )),
            &orig_lines,
            &mod_lines,
            DiffSide::Modified,
            None,
            &[],
        ),
        Some(DiffLineRange::new("src/app.rs", DiffSide::Modified, 1, 3))
    );

    // 6. Duplicate snippet disambiguated by cursor hint when drag endpoints absent (e.g. Cmd+A/double-click).
    assert_eq!(
        resolve_code_selection_range(
            "src/app.rs",
            None,
            "fn dup() {\n    let a = 1;",
            None,
            &orig_lines,
            &mod_lines,
            DiffSide::Modified,
            Some(&DiffLinePosition::new("src/app.rs", DiffSide::Modified, 11)),
            &[],
        ),
        Some(DiffLineRange::new("src/app.rs", DiffSide::Modified, 10, 11))
    );

    // 7. Original-side text selection resolves Original side even if preferred_side is Modified.
    assert_eq!(
        resolve_code_selection_range(
            "src/app.rs",
            None,
            "removed_fn()",
            Some((
                &DiffLinePosition::new("src/app.rs", DiffSide::Original, 8),
                &DiffLinePosition::new("src/app.rs", DiffSide::Original, 8),
            )),
            &orig_lines,
            &mod_lines,
            DiffSide::Modified,
            None,
            &[],
        ),
        Some(DiffLineRange::new("src/app.rs", DiffSide::Original, 8, 8))
    );

    // 8. Full-file Cmd+A selection without drag endpoints spans L1..=L13.
    let full_text = mod_lines
        .iter()
        .map(|(_, t)| t.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(
        resolve_code_selection_range(
            "src/app.rs",
            None,
            &full_text,
            None,
            &orig_lines,
            &mod_lines,
            DiffSide::Modified,
            None,
            &[],
        ),
        Some(DiffLineRange::new("src/app.rs", DiffSide::Modified, 1, 13))
    );

    // 9. View popover header shows full shared range or clicked line when mixed.
    let pos_l3 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 3);
    assert_eq!(
        review_view_popover_header_label(
            &pos_l3,
            &[make_annotation("a", 2, 5, ReviewSeverity::Major, false)]
        ),
        "L2–L5"
    );
    assert_eq!(
        review_view_popover_header_label(
            &pos_l3,
            &[
                make_annotation("a", 2, 5, ReviewSeverity::Major, false),
                make_annotation("b", 2, 5, ReviewSeverity::Note, true),
            ]
        ),
        "L2–L5"
    );
    assert_eq!(
        review_view_popover_header_label(
            &pos_l3,
            &[
                make_annotation("a", 2, 5, ReviewSeverity::Major, false),
                make_annotation("b", 3, 4, ReviewSeverity::Note, false),
            ]
        ),
        "L3"
    );
}

#[test]
fn review_code_text_multiline_drag_resolves_full_range_and_displays_in_popovers() {
    with_test_context(
        "review_code_text_multiline_drag_resolves_full_range_and_displays_in_popovers",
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

            let line2_bounds =
                cx.update(|window, _| window.within(("new", 1usize)).find("source").bounds());
            let line4_bounds =
                cx.update(|window, _| window.within(("new", 3usize)).find("source").bounds());
            let start_pt = gpui_kit::point(
                line2_bounds.left() + gpui_kit::px(6.0),
                line2_bounds.center().y,
            );
            let end_pt = gpui_kit::point(
                line4_bounds.left() + gpui_kit::px(36.0),
                line4_bounds.center().y,
            );
            cx.update(|window, cx| window.drag(start_pt, end_pt, cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            let expected_range = gpui_kit::component::diff::DiffLineRange::new(
                "src/app.rs",
                DiffSide::Modified,
                2,
                4,
            );
            with_app(cx, |cx| {
                let app = app.read(cx);
                let state_text = app
                    .peek_active_diff_state(cx)
                    .map(|s| s.read(cx).selected_text(cx));
                assert_eq!(
                    app.active_code_selection_range(cx),
                    Some(expected_range.clone()),
                    "code text drag across L2..=L4 must resolve full multi-line range (selected_text={state_text:?}, anchor={:?}, focus={:?})",
                    app.file_tree_diff.code_text_drag_anchor,
                    app.file_tree_diff.code_text_drag_focus,
                );
            });

            // Open compose popover via right-click context menu while code-text selection is active.
            rust_i18n::set_locale("en");
            cx.simulate_mouse_move(end_pt, None, gpui_kit::Modifiers::default());
            cx.update(|window, cx| {
                window.render_frame(cx);
                window.pointer_down(end_pt, gpui_kit::MouseButton::Right, cx);
                window.pointer_up(end_pt, gpui_kit::MouseButton::Right, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            let add_label = crate::t!("code_menu.add_comment_range", range = "L2–L4").to_string();
            let add_bounds = cx.update(|window, _| window.find_by_label(&add_label).bounds());
            cx.simulate_mouse_move(add_bounds.center(), None, gpui_kit::Modifiers::default());
            cx.simulate_click(add_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            assert!(cx.debug_bounds("review-popover-content").is_some());
            assert!(cx.debug_bounds("review-popover-compose-target").is_some());
            with_app(cx, |cx| {
                let app = app.read(cx);
                let pending = app.review.pending.as_ref().expect("pending comment");
                assert_eq!(pending.start_line, Some(2));
                assert_eq!(pending.end_line, Some(4));
            });

            cx.update(|window, cx| window.input("Multi-line text selection comment", cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            let save_bounds = cx.debug_bounds("review-popover-save").expect("save button");
            cx.simulate_click(save_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            with_app(cx, |cx| {
                let app = app.read(cx);
                let key = app.review_context(cx).expect("review context").key;
                let saved = &app.review.drafts[&key].comments[0];
                assert_eq!(saved.start_line, Some(2));
                assert_eq!(saved.end_line, Some(4));
            });

            // Open View popover from L3 marker -> View popover header displays full L2–L4 range.
            let marker3 = cx
                .debug_bounds("review-gutter-marker-mod-3")
                .expect("marker on L3");
            cx.simulate_click(marker3.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            assert!(cx.debug_bounds("review-popover-content").is_some());
            assert!(cx.debug_bounds("review-popover-header-range").is_some());
            with_app(cx, |cx| {
                let app = app.read(cx);
                let key = app.review_context(cx).expect("review context").key;
                let pos = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 3);
                let comments = &app.review.drafts[&key].comments;
                let ann: Vec<_> = comments
                    .iter()
                    .map(|c| {
                        make_annotation(
                            &c.id,
                            c.start_line.unwrap() as usize,
                            c.end_line.unwrap() as usize,
                            c.severity,
                            c.resolved,
                        )
                    })
                    .collect();
                assert_eq!(
                    crate::ui::review_view_popover_header_label(&pos, &ann),
                    "L2–L4"
                );
            });
        },
    );
}

#[test]
fn review_panel_and_commit_box_collapse_independently() {
    with_test_context("review_panel_and_commit_box_collapse_independently", |cx| {
        let repo = review_commit_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|window, cx| window.render_frame(cx));

        with_app(cx, |cx| {
            let app = app.read(cx);
            assert!(!app.review_panel_collapsed);
            assert!(!app.commit_box_collapsed);
        });

        // Collapsing review panel must not collapse commit box.
        app.update(cx, |app, cx| app.toggle_review_panel_collapsed(cx));
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert!(app.review_panel_collapsed);
            assert!(!app.commit_box_collapsed);
        });

        // Collapsing commit box must not affect review panel.
        app.update(cx, |app, cx| app.toggle_commit_box_collapsed(cx));
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert!(app.review_panel_collapsed);
            assert!(app.commit_box_collapsed);
        });

        // Expanding review panel leaves commit box collapsed.
        app.update(cx, |app, cx| app.toggle_review_panel_collapsed(cx));
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert!(!app.review_panel_collapsed);
            assert!(app.commit_box_collapsed);
        });

        // Expanding commit box leaves review panel expanded.
        app.update(cx, |app, cx| app.toggle_commit_box_collapsed(cx));
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert!(!app.review_panel_collapsed);
            assert!(!app.commit_box_collapsed);
        });
    });
}

#[test]
fn review_disabled_in_working_tree_and_enabled_on_commit() {
    with_test_context(
        "review_disabled_in_working_tree_and_enabled_on_commit",
        |cx| {
            let mut repo = review_commit_repo();
            let oid = repo.history.head.expect("head oid");
            // Create a working-tree modification so Working Tree diff is active.
            fs::write(
                repo.path.join("src/app.rs"),
                "fn l1() {}\nfn l2_modified() {}\nfn l3() {}\n",
            )
            .expect("modify src/app.rs in working tree");
            reload_test_repo(&mut repo);

            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            app.update(cx, |app, cx| {
                app.select_path(PathBuf::from("src/app.rs"), false, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            // In Working Tree view, review context & panel state must be disabled.
            with_app(cx, |cx| {
                let app = app.read(cx);
                assert!(
                    app.review_context(cx).is_none(),
                    "Working Tree must not provide a ReviewContext"
                );
                assert!(
                    app.review_panel_state(cx).is_none(),
                    "Working Tree must not render ReviewBar state"
                );
            });
            assert!(cx.debug_bounds("review-gutter-marker-mod-2").is_none());

            // Switching to the commit enables review context.
            app.update(cx, |app, cx| {
                app.select_commit(oid, cx);
                app.select_commit_path(PathBuf::from("src/app.rs"), cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            with_app(cx, |cx| {
                let app = app.read(cx);
                assert!(
                    app.review_context(cx).is_some(),
                    "Commit view must provide a ReviewContext"
                );
                assert!(
                    app.review_panel_state(cx).is_some(),
                    "Commit view must provide ReviewBar state"
                );
            });
        },
    );
}

#[test]
fn review_save_auto_upserts_and_exports_on_demand_git_excerpt() {
    with_test_context(
        "review_save_auto_upserts_and_exports_on_demand_git_excerpt",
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

            // Add a multi-line comment on L2..=L4.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.begin_review_comment(
                        CommentSelection {
                            path: "src/app.rs".to_string(),
                            side: Some("modified".to_string()),
                            start_line: Some(2),
                            end_line: Some(4),
                        },
                        window,
                        cx,
                    );
                });
                window.render_frame(cx);
            });
            cx.update(|window, cx| window.input("Check lines 2-4", cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            let save_bounds = cx
                .debug_bounds("review-popover-save")
                .expect("popover save button");
            cx.simulate_click(save_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            // First save: verdict = Approved.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.set_review_verdict(githunk_plugin_review_api::ReviewVerdict::Approved, cx);
                    app.save_review(window, cx);
                });
            });
            cx.run_until_parked();

            let (first_id, first_created_at, record, bundle) = with_app(cx, |cx| {
                let app = app.read(cx);
                let store =
                    githunk_plugin_review_ledger::LocalReviewStore::new(app.reviews_dir.clone());
                let records = store.load_all_records().expect("load all records");
                assert_eq!(records.len(), 1, "first save should persist 1 record");
                let record = records[0].clone();
                assert_eq!(
                    record.verdict,
                    githunk_plugin_review_api::ReviewVerdict::Approved
                );
                assert_eq!(record.comments.len(), 1);

                // Verify compact JSON on disk has no code_excerpt / viewed_files and no drafts.json.
                let reviews_root = store.root();
                assert!(
                    !reviews_root.join("drafts.json").exists(),
                    "drafts must remain in-memory only"
                );
                let mut json_files = Vec::new();
                for entry in fs::read_dir(reviews_root)
                    .expect("read reviews dir")
                    .flatten()
                {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if name.starts_with("records-") && name.ends_with(".json") {
                        json_files.push(fs::read_to_string(entry.path()).expect("read shard"));
                    }
                }
                assert_eq!(json_files.len(), 1);
                assert!(
                    json_files[0].contains("code_excerpt"),
                    "persisted comments should retain selected code excerpts for offline export"
                );
                assert!(!json_files[0].contains("viewed_files"));
                assert!(
                    !json_files[0].contains('\n'),
                    "persisted shard JSON should be compact"
                );

                let bundle = app
                    .bundle_for_origin(&githunk_git_types::RepoOrigin::Local)
                    .expect("local bundle");
                (record.id.clone(), record.created_at, record, bundle)
            });

            // Verify on-demand Git diff excerpt extraction during Markdown export.
            let md_slot = std::rc::Rc::new(std::cell::RefCell::new(None));
            let md_slot_bg = md_slot.clone();
            let repo_work_dir = repo.path.clone();
            cx.spawn(move |_| async move {
                let excerpts = crate::app::review::extract_excerpts_async(
                    &bundle,
                    Some(&repo_work_dir),
                    &record.target,
                    &record.comments,
                )
                .await;
                let md =
                    githunk_plugin_review_api::format_review_markdown(&record, "repo", &excerpts);
                *md_slot_bg.borrow_mut() = Some(md);
            })
            .detach();
            cx.run_until_parked();
            let markdown = md_slot
                .borrow()
                .clone()
                .expect("async markdown export finished");

            assert!(
                markdown.contains("fn l2() {}")
                    && markdown.contains("fn l3() {}")
                    && markdown.contains("fn l4() {}"),
                "on-demand Markdown export should include extracted Git diff excerpt:\n{markdown}"
            );

            // Second save for the same commit: verdict = ChangesRequested -> must auto-upsert in place.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.set_review_verdict(
                        githunk_plugin_review_api::ReviewVerdict::ChangesRequested,
                        cx,
                    );
                    app.save_review(window, cx);
                });
            });
            cx.run_until_parked();

            with_app(cx, |cx| {
                let app = app.read(cx);
                let store =
                    githunk_plugin_review_ledger::LocalReviewStore::new(app.reviews_dir.clone());
                let records = store.load_all_records().expect("load all records");
                assert_eq!(
                    records.len(),
                    1,
                    "second save on same target must auto-upsert without duplicating records"
                );
                let updated = &records[0];
                assert_eq!(updated.id, first_id, "auto-upsert must preserve record id");
                assert_eq!(
                    updated.created_at, first_created_at,
                    "auto-upsert must preserve created_at"
                );
                assert_eq!(
                    updated.verdict,
                    githunk_plugin_review_api::ReviewVerdict::ChangesRequested
                );
            });
        },
    );
}

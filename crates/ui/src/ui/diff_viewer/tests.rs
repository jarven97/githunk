use gpui_kit::AppContext;
use gpui_kit::component::diff::{DiffFile, DiffMode, DiffState};
use std::path::Path;

#[test]
fn first_diff_change_position_locates_first_hunk_in_full_context_patch() {
    let mut before = String::new();
    let mut after = String::new();
    for i in 1..=30 {
        before.push_str(&format!("line {i}\n"));
        if i == 20 {
            after.push_str("line 20 changed\n");
        } else {
            after.push_str(&format!("line {i}\n"));
        }
    }
    let diff = githunk_git_core::diff_contents(
        Path::new("src/demo.rs"),
        before.as_bytes(),
        after.as_bytes(),
    )
    .unwrap();
    let source = if !diff.full_patch.is_empty() {
        diff.full_patch.as_str()
    } else {
        diff.patch.as_str()
    };
    let files = DiffFile::parse(source).unwrap();
    let pos =
        super::first_diff_change_position(source, &files).expect("should locate first change");
    assert_eq!(pos.path(), "src/demo.rs");
    assert_eq!(pos.line(), 20);
}

#[test]
fn vertical_auto_scroll_delta_has_dead_zone_and_ramps_at_edges() {
    let top = super::px(50.0);
    let bottom = super::px(450.0);

    // Inside dead zone: no scrolling.
    assert_eq!(
        super::compute_vertical_auto_scroll_delta(super::px(250.0), top, bottom),
        None
    );

    // Near / past bottom edge: positive delta (scroll down) that increases with distance.
    let near_bottom = super::compute_vertical_auto_scroll_delta(super::px(440.0), top, bottom)
        .expect("near bottom edge triggers scroll down");
    let far_bottom = super::compute_vertical_auto_scroll_delta(super::px(520.0), top, bottom)
        .expect("past bottom edge triggers faster scroll down");
    assert!(near_bottom > super::px(0.0));
    assert!(far_bottom > near_bottom);

    // Near / past top edge: negative delta (scroll up) that increases in magnitude with distance.
    let near_top = super::compute_vertical_auto_scroll_delta(super::px(60.0), top, bottom)
        .expect("near top edge triggers scroll up");
    let far_top = super::compute_vertical_auto_scroll_delta(super::px(-20.0), top, bottom)
        .expect("past top edge triggers faster scroll up");
    assert!(near_top < super::px(0.0));
    assert!(far_top < near_top);

    // Too short viewport: disabled safely.
    assert_eq!(
        super::compute_vertical_auto_scroll_delta(
            super::px(60.0),
            super::px(50.0),
            super::px(90.0),
        ),
        None
    );
}

#[test]
fn horizontal_auto_scroll_delta_has_dead_zone_and_ramps_at_edges() {
    let left = super::px(100.0);
    let right = super::px(500.0);

    // Inside dead zone: no scrolling.
    assert_eq!(
        super::compute_horizontal_auto_scroll_delta(super::px(250.0), left, right),
        None
    );

    // Near / past right edge: positive delta that increases with distance.
    let near_right = super::compute_horizontal_auto_scroll_delta(super::px(490.0), left, right)
        .expect("near right edge triggers scroll right");
    let far_right = super::compute_horizontal_auto_scroll_delta(super::px(560.0), left, right)
        .expect("past right edge triggers faster scroll right");
    assert!(near_right > super::px(0.0));
    assert!(far_right > near_right);

    // Near / past left edge: negative delta that increases in magnitude with distance.
    let near_left = super::compute_horizontal_auto_scroll_delta(super::px(120.0), left, right)
        .expect("near left edge triggers scroll left");
    let far_left = super::compute_horizontal_auto_scroll_delta(super::px(40.0), left, right)
        .expect("past left edge triggers faster scroll left");
    assert!(near_left < super::px(0.0));
    assert!(far_left < near_left);

    // Too narrow pane: disabled safely.
    assert_eq!(
        super::compute_horizontal_auto_scroll_delta(
            super::px(110.0),
            super::px(100.0),
            super::px(140.0),
        ),
        None
    );
}

#[test]
fn empty_file_additions_and_deletions_are_accepted_by_native_diff() {
    for (before, after) in [(None, Some(b"".as_slice())), (Some(b"".as_slice()), None)] {
        let diff = githunk_core::diff_engine::diff_blobs_with_presence(
            Path::new("empty.txt"),
            before,
            after,
        )
        .unwrap();
        let files = DiffFile::parse(&diff.patch).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path(), "empty.txt");
    }
}

#[test]
fn generated_patch_is_accepted_by_native_diff() {
    let diff =
        githunk_git_core::diff_contents(Path::new("src/a b.rs"), b"one\ntwo\n", b"one\nthree\n")
            .unwrap();
    let files = DiffFile::parse(&diff.patch).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path(), "src/a b.rs");
}

#[test]
fn generated_binary_patch_is_accepted_by_native_diff() {
    let diff = githunk_git_core::diff_contents(Path::new("image.png"), b"abc", b"a\0c").unwrap();
    let files = DiffFile::parse(&diff.patch).unwrap();
    assert_eq!(files.len(), 1);
    assert!(files[0].is_binary());
}

#[gpui_kit::test]
fn native_diff_state_switches_modes_without_replacing_files(cx: &mut gpui_kit::TestAppContext) {
    let diff = githunk_git_core::diff_contents(Path::new("a.rs"), b"before\n", b"after\n").unwrap();
    let files = DiffFile::parse(&diff.patch).unwrap();
    let state = cx.new(|cx| DiffState::new(files, cx));
    assert_eq!(cx.update(|cx| state.read(cx).mode()), DiffMode::Unified);

    state.update(cx, |state, cx| state.set_mode(DiffMode::Split, cx));
    assert_eq!(cx.update(|cx| state.read(cx).mode()), DiffMode::Split);
    assert_eq!(cx.update(|cx| state.read(cx).files().len()), 1);

    state.update(cx, |state, cx| state.set_mode(DiffMode::Unified, cx));
    assert_eq!(cx.update(|cx| state.read(cx).mode()), DiffMode::Unified);
    assert_eq!(cx.update(|cx| state.read(cx).files().len()), 1);
}

#[gpui_kit::test]
fn resource_diffs_render_side_by_side_before_and_after_panes(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::prelude::*;
    use gpui_kit::{Context, Render, Window, div};

    enum ResourceFixture {
        Submodule,
        Image,
        Markdown,
    }

    struct Harness(ResourceFixture);

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            use super::ActiveTheme as _;
            let colors = cx.theme().colors;
            let body = match self.0 {
                ResourceFixture::Submodule => super::render_submodule_diff(
                    Some(Path::new("vendor/lib")),
                    &super::SubmoduleDiff {
                        before_oid: Some("1111111".into()),
                        after_oid: Some("2222222".into()),
                        dirty: true,
                    },
                    true,
                    false,
                    super::Rc::new(|_, _, _| {}),
                    colors,
                ),
                ResourceFixture::Image => super::render_image_diff_view(
                    &super::ImageDiff {
                        before: None,
                        after: None,
                    },
                    &super::ImageViewState::default(),
                    super::ImageViewCallbacks {
                        on_zoom_in: super::Rc::new(|_, _| {}),
                        on_zoom_out: super::Rc::new(|_, _| {}),
                        on_reset: super::Rc::new(|_, _| {}),
                        on_wheel_zoom: super::Rc::new(|_, _, _| {}),
                        on_pinch_zoom: super::Rc::new(|_, _, _| {}),
                        on_drag_start: super::Rc::new(|_, _, _, _| {}),
                        on_drag_move: super::Rc::new(|_, _, _, _| {}),
                        on_drag_end: super::Rc::new(|_, _| {}),
                    },
                    colors,
                ),
                ResourceFixture::Markdown => {
                    let before = super::Arc::new("# Old Title\n\nOld body".to_owned());
                    let after = super::Arc::new("# New Title\n\nNew body".to_owned());
                    super::render_markdown_preview(Some(&before), Some(&after), None, colors)
                }
            };
            div()
                .w(super::px(900.0))
                .h(super::px(500.0))
                .flex()
                .child(body)
        }
    }

    cx.update(gpui_kit::init);
    for (fixture, before_sel, after_sel) in [
        (
            ResourceFixture::Submodule,
            "diff-submodule-before",
            "diff-submodule-after",
        ),
        (
            ResourceFixture::Image,
            "diff-image-before",
            "diff-image-after",
        ),
        (
            ResourceFixture::Markdown,
            "diff-markdown-before",
            "diff-markdown-after",
        ),
    ] {
        let (_, vcx) = cx.add_window_view(move |_, _| Harness(fixture));
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        let before = vcx
            .debug_bounds(before_sel)
            .unwrap_or_else(|| panic!("missing {before_sel}"));
        let after = vcx
            .debug_bounds(after_sel)
            .unwrap_or_else(|| panic!("missing {after_sel}"));
        assert!(
            before.right() <= after.left() + super::px(1.0),
            "{before_sel} ({before:?}) must be to the left of {after_sel} ({after:?})"
        );
        assert!(
            (before.origin.y - after.origin.y).abs() <= super::px(1.0),
            "{before_sel} and {after_sel} must align horizontally"
        );
    }
}

#[gpui_kit::test]
fn split_divider_drag_resizes_and_double_click_resets(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::prelude::*;
    use gpui_kit::{Context, Entity, Modifiers, MouseButton, Render, Window, div, point, px};

    struct Harness {
        diff_state: Entity<DiffState>,
        split_ratio: f32,
        persisted: Option<f32>,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let entity = cx.weak_entity();
            div()
                .w(px(800.0))
                .h(px(400.0))
                .flex()
                .child(super::render_diff(
                    super::DiffViewerProps {
                        selected_path: Some(std::path::PathBuf::from("a.rs")),
                        old_path: None,
                        has_diff: true,
                        error: None,
                        is_worktree: false,
                        has_change: false,
                        change_is_staged: false,
                        change_is_conflict: false,
                        added: 1,
                        removed: 1,
                        diff_state: self.diff_state.clone(),
                        busy: false,
                        staging_selected: false,
                        saving_resolved: false,
                        submodule: None,
                        submodule_exists: false,
                        image: None,
                        markdown_preview: None,
                        markdown_before: None,
                        patch: None,
                        overview_patch: None,
                        active_hunk_index: 0,
                        split_ratio: self.split_ratio,
                        markdown_preview_active: false,
                        full_context: false,
                        inline_mode: crate::settings::DiffInlineMode::Words,
                        search_open: false,
                        span_highlights: Vec::new(),
                        decorations: Vec::new(),
                        selected_range: None,
                        search_overlays: Vec::new(),
                        image_view: super::ImageViewState::default(),
                        review: None,
                        blame: None,
                        file_history: None,
                        conflict: None,
                    },
                    super::DiffViewerCallbacks {
                        on_set_mode: super::Rc::new(|_, _, _, _| {}),
                        on_set_split_ratio: super::Rc::new(move |ratio, persist, _, cx| {
                            entity
                                .update(cx, |this, cx| {
                                    this.split_ratio = ratio;
                                    if persist {
                                        this.persisted = Some(ratio);
                                    }
                                    cx.notify();
                                })
                                .ok();
                        }),
                        on_toggle_markdown_preview: super::Rc::new(|_, _, _| {}),
                        on_toggle_full_context: super::Rc::new(|_, _, _| {}),
                        on_set_inline_mode: super::Rc::new(|_, _, _, _| {}),
                        on_toggle_search: super::Rc::new(|_, _, _| {}),
                        on_text_hover: super::Rc::new(|_, _, _| {}),
                        on_line_click: super::Rc::new(|_, _, _| {}),
                        pointer: super::CodePointerCallbacks::default(),
                        on_copy_patch: super::Rc::new(|_, _, _| {}),
                        on_enter_submodule: super::Rc::new(|_, _, _| {}),
                        on_resolve_submodule_conflict: super::Rc::new(|_, _, _, _| {}),
                        on_stage_selected: super::Rc::new(|_, _, _| {}),
                        on_select_hunk: super::Rc::new(|_, _, _| {}),
                        on_stage_patch: super::Rc::new(|_, _, _| {}),
                        on_unstage_patch: super::Rc::new(|_, _, _| {}),
                        on_discard_patch: super::Rc::new(|_, _, _| {}),
                        on_save_resolved: super::Rc::new(|_, _, _, _| {}),
                        on_close: super::Rc::new(|_, _, _| {}),
                        image_view: super::ImageViewCallbacks {
                            on_zoom_in: super::Rc::new(|_, _| {}),
                            on_zoom_out: super::Rc::new(|_, _| {}),
                            on_reset: super::Rc::new(|_, _| {}),
                            on_wheel_zoom: super::Rc::new(|_, _, _| {}),
                            on_pinch_zoom: super::Rc::new(|_, _, _| {}),
                            on_drag_start: super::Rc::new(|_, _, _, _| {}),
                            on_drag_move: super::Rc::new(|_, _, _, _| {}),
                            on_drag_end: super::Rc::new(|_, _| {}),
                        },
                        on_request_redraw: None,
                    },
                    cx,
                ))
        }
    }

    cx.update(gpui_kit::init);
    let diff = githunk_git_core::diff_contents(Path::new("a.rs"), b"before\n", b"after\n").unwrap();
    let files = DiffFile::parse(&diff.patch).unwrap();
    let diff_state = cx.new(|cx| DiffState::new(files, cx).with_mode(DiffMode::Split));
    let (view, vcx) = cx.add_window_view(|_, _| Harness {
        diff_state,
        split_ratio: 0.5,
        persisted: None,
    });
    vcx.update(|window, cx| window.draw(cx).clear(cx));

    let divider = vcx
        .debug_bounds("diff-split-divider")
        .expect("split divider must be visible in Split mode");
    let start = divider.center();
    let drag_target = point(start.x + px(160.0), start.y);

    vcx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(drag_target, Some(MouseButton::Left), Modifiers::default());
    vcx.simulate_mouse_up(drag_target, MouseButton::Left, Modifiers::default());
    vcx.update(|window, cx| window.draw(cx).clear(cx));

    let (ratio_after_drag, persisted) = vcx.read_entity(&view, |h, _| (h.split_ratio, h.persisted));
    assert!(
        ratio_after_drag > 0.65 && ratio_after_drag < 0.75,
        "expected ratio around 0.7 after dragging +160px on 800px view, got {ratio_after_drag}"
    );
    assert_eq!(persisted, Some(ratio_after_drag));

    let moved_divider = vcx
        .debug_bounds("diff-split-divider")
        .expect("split divider must remain visible after drag");
    assert!(
        moved_divider.center().x > start.x + px(140.0),
        "divider should move right after drag: before={start:?} after={moved_divider:?}"
    );

    // Double-clicking the divider resets the ratio back to 0.5.
    let reset_point = moved_divider.center();
    vcx.simulate_event(gpui_kit::MouseDownEvent {
        button: MouseButton::Left,
        position: reset_point,
        modifiers: Modifiers::default(),
        click_count: 2,
        first_mouse: false,
    });
    vcx.simulate_mouse_up(reset_point, MouseButton::Left, Modifiers::default());
    vcx.update(|window, cx| window.draw(cx).clear(cx));

    let ratio_after_reset = vcx.read_entity(&view, |h, _| h.split_ratio);
    assert!(
        (ratio_after_reset - 0.5).abs() < 0.001,
        "expected double-click to reset ratio to 0.5, got {ratio_after_reset}"
    );
}

#[gpui_kit::test]
fn blame_switches_diff_directly_to_scrollable_idea_view_with_search(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::prelude::*;
    use gpui_kit::{Context, Entity, Render, ScrollDelta, ScrollStrategy, Window, div, point, px};

    struct Harness {
        diff_state: Entity<DiffState>,
        blame_enabled: bool,
        expanded_line: Option<super::DiffLinePosition>,
        opened_commit: Option<[u8; 20]>,
        file_blame: super::Arc<githunk_core::FileBlame>,
        scroll_handle: gpui_kit::UniformListScrollHandle,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let entity = cx.weak_entity();
            let blame = super::BlameViewLayer {
                enabled: self.blame_enabled,
                loading: false,
                error: None,
                file_blame: Some(super::Arc::clone(&self.file_blame)),
                expanded_line: self.expanded_line.clone(),
                cursor_line: self.expanded_line.as_ref().map(|pos| pos.line()),
                focus_handle: None,
                rev_override: None,
                can_go_back: false,
                scroll_handle: self.scroll_handle.clone(),
                on_toggle: super::Rc::new({
                    let entity = entity.clone();
                    move |_, _, cx| {
                        entity
                            .update(cx, |this, cx| {
                                this.blame_enabled = !this.blame_enabled;
                                if !this.blame_enabled {
                                    this.expanded_line = None;
                                }
                                cx.notify();
                            })
                            .ok();
                    }
                }),
                on_toggle_line: super::Rc::new({
                    let entity = entity.clone();
                    move |pos, _, cx| {
                        entity
                            .update(cx, |this, cx| {
                                if this.expanded_line.as_ref() == Some(&pos) {
                                    this.expanded_line = None;
                                } else {
                                    this.expanded_line = Some(pos);
                                }
                                cx.notify();
                            })
                            .ok();
                    }
                }),
                on_click_code_line: None,
                on_close_detail: super::Rc::new({
                    let entity = entity.clone();
                    move |_, cx| {
                        entity
                            .update(cx, |this, cx| {
                                this.expanded_line = None;
                                cx.notify();
                            })
                            .ok();
                    }
                }),
                on_open_commit: super::Rc::new(move |oid, _, cx| {
                    entity
                        .update(cx, |this, cx| {
                            this.opened_commit = Some(oid);
                            cx.notify();
                        })
                        .ok();
                }),
                on_annotate_previous: super::Rc::new(|_, _, _, _| {}),
                on_blame_back: super::Rc::new(|_, _| {}),
                on_blame_reset: super::Rc::new(|_, _| {}),
                on_row_context_menu: None,
            };
            let mock_search_overlay = div()
                .debug_selector(|| "mock-blame-search-bar".into())
                .absolute()
                .top_2()
                .right_4()
                .w(px(220.0))
                .h(px(32.0))
                .into_any_element();
            div()
                .w(px(800.0))
                .h(px(300.0))
                .flex()
                .child(super::render_diff(
                    super::DiffViewerProps {
                        selected_path: Some(std::path::PathBuf::from("a.rs")),
                        old_path: None,
                        has_diff: true,
                        error: None,
                        is_worktree: false,
                        has_change: false,
                        change_is_staged: false,
                        change_is_conflict: false,
                        added: 1,
                        removed: 1,
                        diff_state: self.diff_state.clone(),
                        busy: false,
                        staging_selected: false,
                        saving_resolved: false,
                        submodule: None,
                        submodule_exists: false,
                        image: None,
                        markdown_preview: None,
                        markdown_before: None,
                        patch: None,
                        overview_patch: None,
                        active_hunk_index: 0,
                        split_ratio: 0.5,
                        markdown_preview_active: false,
                        full_context: false,
                        inline_mode: crate::settings::DiffInlineMode::Words,
                        search_open: true,
                        span_highlights: Vec::new(),
                        decorations: Vec::new(),
                        selected_range: None,
                        search_overlays: vec![mock_search_overlay],
                        image_view: super::ImageViewState::default(),
                        review: None,
                        blame: Some(blame),
                        file_history: None,
                        conflict: None,
                    },
                    super::DiffViewerCallbacks {
                        on_set_mode: super::Rc::new(|_, _, _, _| {}),
                        on_set_split_ratio: super::Rc::new(|_, _, _, _| {}),
                        on_toggle_markdown_preview: super::Rc::new(|_, _, _| {}),
                        on_toggle_full_context: super::Rc::new(|_, _, _| {}),
                        on_set_inline_mode: super::Rc::new(|_, _, _, _| {}),
                        on_toggle_search: super::Rc::new(|_, _, _| {}),
                        on_text_hover: super::Rc::new(|_, _, _| {}),
                        on_line_click: super::Rc::new(|_, _, _| {}),
                        pointer: super::CodePointerCallbacks::default(),
                        on_copy_patch: super::Rc::new(|_, _, _| {}),
                        on_enter_submodule: super::Rc::new(|_, _, _| {}),
                        on_resolve_submodule_conflict: super::Rc::new(|_, _, _, _| {}),
                        on_stage_selected: super::Rc::new(|_, _, _| {}),
                        on_select_hunk: super::Rc::new(|_, _, _| {}),
                        on_stage_patch: super::Rc::new(|_, _, _| {}),
                        on_unstage_patch: super::Rc::new(|_, _, _| {}),
                        on_discard_patch: super::Rc::new(|_, _, _| {}),
                        on_save_resolved: super::Rc::new(|_, _, _, _| {}),
                        on_close: super::Rc::new(|_, _, _| {}),
                        image_view: super::ImageViewCallbacks {
                            on_zoom_in: super::Rc::new(|_, _| {}),
                            on_zoom_out: super::Rc::new(|_, _| {}),
                            on_reset: super::Rc::new(|_, _| {}),
                            on_wheel_zoom: super::Rc::new(|_, _, _| {}),
                            on_pinch_zoom: super::Rc::new(|_, _, _| {}),
                            on_drag_start: super::Rc::new(|_, _, _, _| {}),
                            on_drag_move: super::Rc::new(|_, _, _, _| {}),
                            on_drag_end: super::Rc::new(|_, _| {}),
                        },
                        on_request_redraw: None,
                    },
                    cx,
                ))
        }
    }

    cx.update(gpui_kit::init);
    let diff = githunk_git_core::diff_contents(Path::new("a.rs"), b"before\n", b"after\n").unwrap();
    let files = DiffFile::parse(&diff.patch).unwrap();
    let diff_state = cx.new(|cx| DiffState::new(files, cx));
    let oid = [0xAB; 20];
    let lines = (1..=120)
        .map(|line| githunk_core::BlameLine {
            line,
            oid: Some(oid),
            short_oid: "abababa".into(),
            author: "Alice".into(),
            author_mail: "alice@example.com".into(),
            author_time: 1_700_000_000,
            summary: "Update a.rs".into(),
            previous_oid: None,
            previous_filename: None,
            content: format!("let line_{line} = {line};"),
        })
        .collect();
    let file_blame = super::Arc::new(githunk_core::FileBlame {
        lines,
        min_time: 1_700_000_000,
        max_time: 1_700_000_000,
    });
    let scroll_handle = gpui_kit::UniformListScrollHandle::new();
    let expanded = super::DiffLinePosition::new("a.rs", super::DiffSide::Modified, 1);
    let (view, vcx) = cx.add_window_view({
        let scroll_handle = scroll_handle.clone();
        move |_, _| Harness {
            diff_state,
            blame_enabled: true,
            expanded_line: Some(expanded),
            opened_commit: None,
            file_blame,
            scroll_handle,
        }
    });
    vcx.update(|window, cx| window.draw(cx).clear(cx));

    assert!(
        vcx.debug_bounds("diff-toggle-blame").is_some(),
        "blame toggle button should be rendered"
    );
    let blame_bounds = vcx
        .debug_bounds("idea-blame-view")
        .expect("clicking Blame in Diff should switch directly to full IDEA Blame view");
    assert!(
        vcx.debug_bounds("mock-blame-search-bar").is_some(),
        "search overlay must remain rendered inside Blame view"
    );
    assert!(
        vcx.debug_bounds("blame-detail-card").is_some(),
        "blame detail bar should render when a line is selected"
    );

    // Verify wheel scrolling actually moves the vertical offset on a 120-line file.
    vcx.simulate_event(gpui_kit::ScrollEvent {
        position: blame_bounds.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-240.0))),
        ..Default::default()
    });
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    let offset_after_wheel = scroll_handle.0.borrow().base_handle.offset().y;
    assert!(
        offset_after_wheel < px(0.0),
        "blame view must scroll vertically on wheel event, got offset_y={offset_after_wheel:?}"
    );

    // Verify programmatic scroll_to_item (used by search) also scrolls.
    scroll_handle.scroll_to_item(80, ScrollStrategy::Center);
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    let offset_after_jump = scroll_handle.0.borrow().base_handle.offset().y;
    assert!(
        offset_after_jump < offset_after_wheel,
        "scroll_to_item(80) must scroll further down: wheel={offset_after_wheel:?} jump={offset_after_jump:?}"
    );

    let open_commit = vcx
        .debug_bounds("blame-open-commit")
        .expect("blame-open-commit button must be visible");
    vcx.simulate_click(open_commit.center(), gpui_kit::Modifiers::default());
    vcx.update(|window, cx| window.draw(cx).clear(cx));

    let opened = vcx.read_entity(&view, |h, _| h.opened_commit);
    assert_eq!(opened, Some(oid));
}

#[test]
fn bottom_spacer_matches_vscode_viewport_minus_one_row() {
    use gpui_kit::px;
    assert_eq!(
        super::compute_bottom_spacer_height(px(600.0), px(20.0)),
        px(580.0)
    );
    assert_eq!(
        super::compute_bottom_spacer_height(px(16.0), px(20.0)),
        px(0.0)
    );
    assert_eq!(super::compute_bottom_spacer_rows(px(600.0), px(20.0)), 29);
    assert_eq!(super::compute_bottom_spacer_rows(px(615.0), px(20.0)), 29);
    assert_eq!(super::compute_bottom_spacer_rows(px(20.0), px(20.0)), 0);
    assert_eq!(super::compute_bottom_spacer_rows(px(10.0), px(20.0)), 0);
}

#[test]
fn bottom_spacer_border_mask_x_range_excludes_vertical_scrollbar_track() {
    use gpui_kit::px;
    let sb = gpui_kit::component::scroll::Scrollbar::width();

    // Full-width (Unified / File Preview) and Split right-pane spacers stop
    // before the vertical scrollbar track so the thumb is never bisected.
    assert_eq!(
        super::bottom_spacer_border_mask_x_range(px(0.0), px(900.0), px(0.0), px(900.0), sb),
        Some((px(0.0), px(900.0) - sb))
    );
    assert_eq!(
        super::bottom_spacer_border_mask_x_range(px(450.0), px(900.0), px(0.0), px(900.0), sb),
        Some((px(450.0), px(900.0) - sb))
    );

    // Split left-pane spacer is already left of the scrollbar and stays intact.
    assert_eq!(
        super::bottom_spacer_border_mask_x_range(px(0.0), px(449.0), px(0.0), px(900.0), sb),
        Some((px(0.0), px(449.0)))
    );

    // Very narrow viewport produces no mask quad.
    assert_eq!(
        super::bottom_spacer_border_mask_x_range(px(0.0), sb, px(0.0), sb, sb),
        None
    );
}

#[test]
fn split_empty_side_matches_added_and_deleted_single_file_split_diffs() {
    let added_diff = githunk_core::diff_engine::diff_blobs_with_presence(
        Path::new("src/new_file.rs"),
        None,
        Some(b"fn hello() {}\n".as_slice()),
    )
    .unwrap();
    let added_files = DiffFile::parse(&added_diff.patch).unwrap();
    assert_eq!(
        super::split_empty_side(DiffMode::Split, &added_files),
        Some(super::SplitEmptySide::Left)
    );
    assert_eq!(
        super::split_empty_side(DiffMode::Unified, &added_files),
        None
    );

    let deleted_diff = githunk_core::diff_engine::diff_blobs_with_presence(
        Path::new("src/old_file.rs"),
        Some(b"fn goodbye() {}\n".as_slice()),
        None,
    )
    .unwrap();
    let deleted_files = DiffFile::parse(&deleted_diff.patch).unwrap();
    assert_eq!(
        super::split_empty_side(DiffMode::Split, &deleted_files),
        Some(super::SplitEmptySide::Right)
    );
    assert_eq!(
        super::split_empty_side(DiffMode::Unified, &deleted_files),
        None
    );

    let modified_diff =
        githunk_git_core::diff_contents(Path::new("src/existing.rs"), b"old\n", b"new\n").unwrap();
    let modified_files = DiffFile::parse(&modified_diff.patch).unwrap();
    assert_eq!(
        super::split_empty_side(DiffMode::Split, &modified_files),
        None
    );
}

#[test]
fn overview_marker_fractions_account_for_bottom_spacer_rows() {
    let (top_without_spacer, height_without_spacer) =
        super::compute_overview_marker_fractions(29, 30, 30, 0.0);
    let (top_with_spacer, height_with_spacer) =
        super::compute_overview_marker_fractions(29, 30, 30, 29.0);

    assert!((top_without_spacer - (29.0 / 30.0)).abs() < 1e-5);
    assert!((height_without_spacer - (1.0 / 30.0)).abs() < 1e-5);

    assert!((top_with_spacer - (29.0 / 59.0)).abs() < 1e-5);
    assert!((height_with_spacer - (1.0 / 59.0)).abs() < 1e-5);
    assert!(top_with_spacer < top_without_spacer);

    // Negative or zero denominators are handled safely.
    assert_eq!(
        super::compute_overview_marker_fractions(0, 1, 0, 0.0),
        (0.0, 0.0)
    );
    let (top_neg, height_neg) = super::compute_overview_marker_fractions(5, 10, 20, -10.0);
    assert!((top_neg - 0.25).abs() < 1e-5);
    assert!((height_neg - 0.25).abs() < 1e-5);
}

#[test]
fn overview_marker_opacity_is_translucent() {
    let opacity = std::hint::black_box(super::DIFF_OVERVIEW_MARKER_OPACITY);
    assert!(
        opacity > 0.2 && opacity <= 0.5,
        "overview marker opacity should be subtly translucent, got {opacity}",
    );
}

#[test]
fn split_divider_seam_x_aligns_with_left_pane_right_border() {
    use gpui_kit::px;
    assert_eq!(
        super::split_divider_seam_x(px(10.0), px(800.0), 0.5),
        Some(px(409.0))
    );
    assert_eq!(super::split_divider_seam_x(px(0.0), px(1.0), 0.5), None);
}

#[test]
fn bottom_spacer_opposite_pane_x_range_excludes_seam_and_scrollbar() {
    use gpui_kit::px;
    let sb = px(12.0);
    assert_eq!(
        super::bottom_spacer_opposite_pane_x_range(
            super::SplitEmptySide::Left,
            px(409.0),
            px(10.0),
            px(810.0),
            sb,
        ),
        Some((px(10.0), px(409.0)))
    );
    assert_eq!(
        super::bottom_spacer_opposite_pane_x_range(
            super::SplitEmptySide::Right,
            px(409.0),
            px(10.0),
            px(810.0),
            sb,
        ),
        Some((px(410.0), px(798.0)))
    );
    assert_eq!(
        super::bottom_spacer_opposite_pane_x_range(
            super::SplitEmptySide::Left,
            px(10.0),
            px(10.0),
            px(810.0),
            sb,
        ),
        None
    );
    assert_eq!(
        super::bottom_spacer_opposite_pane_x_range(
            super::SplitEmptySide::Right,
            px(798.0),
            px(10.0),
            px(810.0),
            sb,
        ),
        None
    );
}

#[test]
fn split_bottom_spacer_empty_opposite_side_detects_unpaired_trailing_lines() {
    // Trailing pure additions (D=0, A=3): left cell stretches gray.
    let trailing_add_patch = concat!(
        "diff --git a/.cargo/config.toml b/.cargo/config.toml\n",
        "--- a/.cargo/config.toml\n",
        "+++ b/.cargo/config.toml\n",
        "@@ -7,3 +7,6 @@\n",
        " \n",
        " [target.wasm32-unknown-unknown]\n",
        " rustflags = []\n",
        "+\n",
        "+[env]\n",
        "+MACOSX_DEPLOYMENT_TARGET = \"13.0\"\n",
    );
    let files = DiffFile::parse(trailing_add_patch).unwrap();
    assert_eq!(
        super::split_bottom_spacer_empty_opposite_side(
            DiffMode::Split,
            &files,
            Some(trailing_add_patch),
        ),
        Some(super::SplitEmptySide::Left)
    );
    assert_eq!(
        super::split_bottom_spacer_empty_opposite_side(
            DiffMode::Unified,
            &files,
            Some(trailing_add_patch),
        ),
        None
    );

    // Trailing mixed change run with A > D (D=1, A=3): last addition is unpaired on left.
    let more_adds_patch = concat!(
        "diff --git a/a.rs b/a.rs\n",
        "--- a/a.rs\n",
        "+++ b/a.rs\n",
        "@@ -1,2 +1,4 @@\n",
        " ctx\n",
        "-old\n",
        "+new1\n",
        "+new2\n",
        "+new3\n",
    );
    let files = DiffFile::parse(more_adds_patch).unwrap();
    assert_eq!(
        super::split_bottom_spacer_empty_opposite_side(
            DiffMode::Split,
            &files,
            Some(more_adds_patch),
        ),
        Some(super::SplitEmptySide::Left)
    );

    // Trailing pure deletions (D=2, A=0): right cell stretches gray.
    let trailing_del_patch = concat!(
        "diff --git a/a.rs b/a.rs\n",
        "--- a/a.rs\n",
        "+++ b/a.rs\n",
        "@@ -1,3 +1,1 @@\n",
        " ctx\n",
        "-old1\n",
        "-old2\n",
    );
    let files = DiffFile::parse(trailing_del_patch).unwrap();
    assert_eq!(
        super::split_bottom_spacer_empty_opposite_side(
            DiffMode::Split,
            &files,
            Some(trailing_del_patch),
        ),
        Some(super::SplitEmptySide::Right)
    );

    // Trailing mixed change run with D >= A > 0: last source line is paired with a deletion.
    for patch in [
        concat!(
            "diff --git a/a.rs b/a.rs\n",
            "--- a/a.rs\n",
            "+++ b/a.rs\n",
            "@@ -1,3 +1,2 @@\n",
            " ctx\n",
            "-old1\n",
            "-old2\n",
            "+new1\n",
        ),
        concat!(
            "diff --git a/a.rs b/a.rs\n",
            "--- a/a.rs\n",
            "+++ b/a.rs\n",
            "@@ -1,3 +1,3 @@\n",
            " ctx\n",
            "-old1\n",
            "-old2\n",
            "+new1\n",
            "+new2\n",
        ),
    ] {
        let files = DiffFile::parse(patch).unwrap();
        assert_eq!(
            super::split_bottom_spacer_empty_opposite_side(
                DiffMode::Split,
                &files,
                Some(patch),
            ),
            None
        );
    }

    // Trailing context line is paired on both sides.
    let trailing_ctx_patch = concat!(
        "diff --git a/a.rs b/a.rs\n",
        "--- a/a.rs\n",
        "+++ b/a.rs\n",
        "@@ -1,2 +1,3 @@\n",
        "+added\n",
        " ctx1\n",
        " ctx2\n",
    );
    let files = DiffFile::parse(trailing_ctx_patch).unwrap();
    assert_eq!(
        super::split_bottom_spacer_empty_opposite_side(
            DiffMode::Split,
            &files,
            Some(trailing_ctx_patch),
        ),
        None
    );

    // Trailing no-newline marker does not hide the unpaired change run.
    let no_newline_patch = concat!(
        "diff --git a/a.rs b/a.rs\n",
        "--- a/a.rs\n",
        "+++ b/a.rs\n",
        "@@ -1,1 +1,2 @@\n",
        " ctx\n",
        "+added\n",
        "\\ No newline at end of file\n",
    );
    let files = DiffFile::parse(no_newline_patch).unwrap();
    assert_eq!(
        super::split_bottom_spacer_empty_opposite_side(
            DiffMode::Split,
            &files,
            Some(no_newline_patch),
        ),
        Some(super::SplitEmptySide::Left)
    );

    // Multi-file patch inspects only the last file's trailing hunk.
    let multi_file_patch = format!("{trailing_add_patch}{trailing_del_patch}");
    let files = DiffFile::parse(&multi_file_patch).unwrap();
    assert_eq!(
        super::split_bottom_spacer_empty_opposite_side(
            DiffMode::Split,
            &files,
            Some(&multi_file_patch),
        ),
        Some(super::SplitEmptySide::Right)
    );
}

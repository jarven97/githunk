use githunk_diff::{DiffDocumentFile as DiffFile, DiffMode, NativeDiffState as DiffState};
use gpui_kit::AppContext;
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
    let diff = githunk_core::diff_contents(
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
    let pos = githunk_diff::first_change_position(&files).expect("should locate first change");
    assert_eq!(pos.path(), "src/demo.rs");
    assert_eq!(pos.line(), 20);
}

#[test]
fn vertical_auto_scroll_delta_has_dead_zone_and_ramps_at_edges() {
    let top = super::super::px(50.0);
    let bottom = super::super::px(450.0);

    // Inside dead zone: no scrolling.
    assert_eq!(
        super::super::compute_vertical_auto_scroll_delta(super::super::px(250.0), top, bottom),
        None
    );

    // Near / past bottom edge: positive delta (scroll down) that increases with distance.
    let near_bottom =
        super::super::compute_vertical_auto_scroll_delta(super::super::px(440.0), top, bottom)
            .expect("near bottom edge triggers scroll down");
    let far_bottom =
        super::super::compute_vertical_auto_scroll_delta(super::super::px(520.0), top, bottom)
            .expect("past bottom edge triggers faster scroll down");
    assert!(near_bottom > super::super::px(0.0));
    assert!(far_bottom > near_bottom);

    // Near / past top edge: negative delta (scroll up) that increases in magnitude with distance.
    let near_top =
        super::super::compute_vertical_auto_scroll_delta(super::super::px(60.0), top, bottom)
            .expect("near top edge triggers scroll up");
    let far_top =
        super::super::compute_vertical_auto_scroll_delta(super::super::px(-20.0), top, bottom)
            .expect("past top edge triggers faster scroll up");
    assert!(near_top < super::super::px(0.0));
    assert!(far_top < near_top);

    // Too short viewport: disabled safely.
    assert_eq!(
        super::super::compute_vertical_auto_scroll_delta(
            super::super::px(60.0),
            super::super::px(50.0),
            super::super::px(90.0),
        ),
        None
    );
}

#[test]
fn horizontal_auto_scroll_delta_has_dead_zone_and_ramps_at_edges() {
    let left = super::super::px(100.0);
    let right = super::super::px(500.0);

    // Inside dead zone: no scrolling.
    assert_eq!(
        super::super::compute_horizontal_auto_scroll_delta(super::super::px(250.0), left, right),
        None
    );

    // Near / past right edge: positive delta that increases with distance.
    let near_right =
        super::super::compute_horizontal_auto_scroll_delta(super::super::px(490.0), left, right)
            .expect("near right edge triggers scroll right");
    let far_right =
        super::super::compute_horizontal_auto_scroll_delta(super::super::px(560.0), left, right)
            .expect("past right edge triggers faster scroll right");
    assert!(near_right > super::super::px(0.0));
    assert!(far_right > near_right);

    // Near / past left edge: negative delta that increases in magnitude with distance.
    let near_left =
        super::super::compute_horizontal_auto_scroll_delta(super::super::px(120.0), left, right)
            .expect("near left edge triggers scroll left");
    let far_left =
        super::super::compute_horizontal_auto_scroll_delta(super::super::px(40.0), left, right)
            .expect("past left edge triggers faster scroll left");
    assert!(near_left < super::super::px(0.0));
    assert!(far_left < near_left);

    // Too narrow pane: disabled safely.
    assert_eq!(
        super::super::compute_horizontal_auto_scroll_delta(
            super::super::px(110.0),
            super::super::px(100.0),
            super::super::px(140.0),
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
    let diff = githunk_core::diff_contents(Path::new("src/a b.rs"), b"one\ntwo\n", b"one\nthree\n")
        .unwrap();
    let files = DiffFile::parse(&diff.patch).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path(), "src/a b.rs");
}

#[test]
fn generated_binary_patch_is_accepted_by_native_diff() {
    let diff = githunk_core::diff_contents(Path::new("image.png"), b"abc", b"a\0c").unwrap();
    let files = DiffFile::parse(&diff.patch).unwrap();
    assert_eq!(files.len(), 1);
    assert!(files[0].is_binary());
}

#[gpui_kit::test]
fn native_diff_state_switches_modes_without_replacing_files(cx: &mut gpui_kit::TestAppContext) {
    let diff = githunk_core::diff_contents(Path::new("a.rs"), b"before\n", b"after\n").unwrap();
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

    struct Harness {
        fixture: ResourceFixture,
        rendered_view: Option<gpui_kit::AnyView>,
    }

    impl Render for Harness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            use super::super::ActiveTheme as _;
            use githunk_diff::DiffRenderer as _;
            let colors = cx.theme().colors;
            let body = match self.fixture {
                ResourceFixture::Submodule => super::super::render_submodule_diff(
                    Some(Path::new("vendor/lib")),
                    &super::super::SubmoduleDiff {
                        before_oid: Some("1111111".into()),
                        after_oid: Some("2222222".into()),
                        dirty: true,
                    },
                    true,
                    false,
                    super::super::Rc::new(|_, _, _| {}),
                    colors,
                    cx.theme().mono_font_family.clone(),
                ),
                ResourceFixture::Image => self
                    .rendered_view
                    .get_or_insert_with(|| {
                        let input = githunk_diff::DiffRenderInput {
                            path: std::path::PathBuf::from("photo.png"),
                            old_path: None,
                            before: Some(githunk_diff::DiffSideResource::from_bytes(
                                "photo.png",
                                std::sync::Arc::new(Vec::new()),
                            )),
                            after: Some(githunk_diff::DiffSideResource::from_bytes(
                                "photo.png",
                                std::sync::Arc::new(Vec::new()),
                            )),
                            text_patch: None,
                            is_binary: true,
                            fingerprint: 1,
                        };
                        githunk_diff::ImageDiffRenderer.create_diff_view(input, window, cx)
                    })
                    .clone()
                    .into_any_element(),
                ResourceFixture::Markdown => self
                    .rendered_view
                    .get_or_insert_with(|| {
                        let before = std::sync::Arc::new(b"# Old Title\n\nOld body".to_vec());
                        let after = std::sync::Arc::new(b"# New Title\n\nNew body".to_vec());
                        let input = githunk_diff::DiffRenderInput {
                            path: std::path::PathBuf::from("README.md"),
                            old_path: None,
                            before: Some(githunk_diff::DiffSideResource::from_bytes(
                                "README.md",
                                before,
                            )),
                            after: Some(githunk_diff::DiffSideResource::from_bytes(
                                "README.md",
                                after,
                            )),
                            text_patch: None,
                            is_binary: false,
                            fingerprint: 2,
                        };
                        githunk_diff::MarkdownDiffRenderer.create_diff_view(input, window, cx)
                    })
                    .clone()
                    .into_any_element(),
            };
            div()
                .w(super::super::px(900.0))
                .h(super::super::px(500.0))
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
        let (_, vcx) = cx.add_window_view(move |_, _| Harness {
            fixture,
            rendered_view: None,
        });
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        let before = vcx
            .debug_bounds(before_sel)
            .unwrap_or_else(|| panic!("missing {before_sel}"));
        let after = vcx
            .debug_bounds(after_sel)
            .unwrap_or_else(|| panic!("missing {after_sel}"));
        assert!(
            before.right() <= after.left() + super::super::px(1.0),
            "{before_sel} ({before:?}) must be to the left of {after_sel} ({after:?})"
        );
        assert!(
            (before.origin.y - after.origin.y).abs() <= super::super::px(1.0),
            "{before_sel} and {after_sel} must align horizontally"
        );
    }
}

#[gpui_kit::test]
fn submodule_diff_wraps_and_stays_within_narrow_windows(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::prelude::*;
    use gpui_kit::{Context, Render, Window, div, px};

    struct Harness {
        width: f32,
        height: f32,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            use super::super::ActiveTheme as _;
            let colors = cx.theme().colors;
            let body = super::super::render_submodule_diff(
                Some(Path::new("vendor/submodule-repo")),
                &super::super::SubmoduleDiff {
                    before_oid: Some("1111111111111111111111111111111111111111".into()),
                    after_oid: Some("2222222222222222222222222222222222222222".into()),
                    dirty: true,
                },
                true,
                false,
                super::super::Rc::new(|_, _, _| {}),
                colors,
                cx.theme().mono_font_family.clone(),
            );
            div()
                .w(px(self.width))
                .h(px(self.height))
                .flex()
                .child(body)
        }
    }

    cx.update(gpui_kit::init);
    for (width, height) in [(500.0_f32, 300.0_f32), (300.0_f32, 240.0_f32)] {
        let (_, vcx) = cx.add_window_view(move |_, _| Harness { width, height });
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        let before = vcx
            .debug_bounds("diff-submodule-before")
            .expect("missing diff-submodule-before");
        let after = vcx
            .debug_bounds("diff-submodule-after")
            .expect("missing diff-submodule-after");
        let before_copy = vcx
            .debug_bounds("diff-submodule-before-copy")
            .expect("missing diff-submodule-before-copy");
        let after_copy = vcx
            .debug_bounds("diff-submodule-after-copy")
            .expect("missing diff-submodule-after-copy");

        assert!(
            before.bottom() <= after.top() + px(1.0),
            "width={width}: before ({before:?}) must stack above after ({after:?})"
        );
        assert!(
            before.right() <= px(width) + px(1.0) && after.right() <= px(width) + px(1.0),
            "width={width}: cards must stay within viewport: before={before:?} after={after:?}"
        );
        assert!(
            before_copy.right() <= before.right() + px(1.0)
                && after_copy.right() <= after.right() + px(1.0),
            "width={width}: copy buttons must stay inside cards: before_copy={before_copy:?} after_copy={after_copy:?}"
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
                .child(super::super::render_diff(
                    super::super::DiffViewerProps {
                        selected_path: Some(std::path::PathBuf::from("a.rs")),
                        old_path: None,
                        has_diff: true,
                        error: None,
                        is_working_tree: false,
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
                        custom_renderer_view: None,
                        custom_renderer_label: None,
                        custom_renderer_supports_source_toggle: false,
                        custom_renderer_active: false,
                        custom_renderer_toolbar_extras: Vec::new(),
                        patch: None,
                        overview_patch: None,
                        active_hunk_index: 0,
                        split_ratio: self.split_ratio,
                        full_context: false,
                        multi_file: false,
                        can_toggle_multi_file: false,
                        multi_file_count: 0,
                        multi_file_loading: None,
                        inline_mode: crate::settings::DiffInlineMode::Words,
                        search_open: false,
                        span_highlights: Vec::new(),
                        decorations: Vec::new(),
                        selected_range: None,
                        search_overlays: Vec::new(),
                        encoding: None,
                        can_switch_encoding: false,
                        annotations: None,
                        blame: None,
                        file_history: None,
                        conflict: None,
                    },
                    super::super::DiffViewerCallbacks {
                        on_set_mode: super::super::Rc::new(|_, _, _, _| {}),
                        on_set_split_ratio: super::super::Rc::new(move |ratio, persist, _, cx| {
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
                        on_toggle_markdown_preview: super::super::Rc::new(|_, _, _| {}),
                        on_toggle_full_context: super::super::Rc::new(|_, _, _| {}),
                        on_set_encoding: None,
                        on_set_inline_mode: super::super::Rc::new(|_, _, _, _| {}),
                        on_toggle_search: super::super::Rc::new(|_, _, _| {}),
                        on_toggle_multi_file: super::super::Rc::new(|_, _, _| {}),
                        on_text_hover: super::super::Rc::new(|_, _, _| {}),
                        on_line_click: super::super::Rc::new(|_, _, _| {}),
                        pointer: super::super::CodePointerCallbacks::default(),
                        on_copy_patch: super::super::Rc::new(|_, _, _| {}),
                        on_enter_submodule: super::super::Rc::new(|_, _, _| {}),
                        on_resolve_submodule_conflict: super::super::Rc::new(|_, _, _, _| {}),
                        on_stage_selected: super::super::Rc::new(|_, _, _| {}),
                        on_select_hunk: super::super::Rc::new(|_, _, _| {}),
                        on_stage_patch: super::super::Rc::new(|_, _, _| {}),
                        on_unstage_patch: super::super::Rc::new(|_, _, _| {}),
                        on_discard_patch: super::super::Rc::new(|_, _, _| {}),
                        on_save_resolved: super::super::Rc::new(|_, _, _, _| {}),
                        on_pop_out: None,
                        on_close: super::super::Rc::new(|_, _, _| {}),
                        on_request_redraw: None,
                    },
                    cx,
                ))
        }
    }

    cx.update(gpui_kit::init);
    let diff = githunk_core::diff_contents(Path::new("a.rs"), b"before\n", b"after\n").unwrap();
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
        expanded_line: Option<super::super::DiffLinePosition>,
        opened_commit: Option<[u8; 20]>,
        file_blame: super::super::Arc<githunk_core::FileBlame>,
        scroll_handle: gpui_kit::UniformListScrollHandle,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let entity = cx.weak_entity();
            let blame = super::super::BlameViewLayer {
                enabled: self.blame_enabled,
                loading: false,
                error: None,
                file_blame: Some(super::super::Arc::clone(&self.file_blame)),
                expanded_line: self.expanded_line.clone(),
                cursor_line: self.expanded_line.as_ref().map(|pos| pos.line()),
                focus_handle: None,
                rev_override: None,
                can_go_back: false,
                scroll_handle: self.scroll_handle.clone(),
                on_toggle: super::super::Rc::new({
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
                on_toggle_line: super::super::Rc::new({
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
                on_close_detail: super::super::Rc::new({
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
                on_open_commit: super::super::Rc::new(move |oid, _, cx| {
                    entity
                        .update(cx, |this, cx| {
                            this.opened_commit = Some(oid);
                            cx.notify();
                        })
                        .ok();
                }),
                on_annotate_previous: super::super::Rc::new(|_, _, _, _| {}),
                on_blame_back: super::super::Rc::new(|_, _| {}),
                on_blame_reset: super::super::Rc::new(|_, _| {}),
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
                .child(super::super::render_diff(
                    super::super::DiffViewerProps {
                        selected_path: Some(std::path::PathBuf::from("a.rs")),
                        old_path: None,
                        has_diff: true,
                        error: None,
                        is_working_tree: false,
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
                        custom_renderer_view: None,
                        custom_renderer_label: None,
                        custom_renderer_supports_source_toggle: false,
                        custom_renderer_active: false,
                        custom_renderer_toolbar_extras: Vec::new(),
                        patch: None,
                        overview_patch: None,
                        active_hunk_index: 0,
                        split_ratio: 0.5,
                        full_context: false,
                        multi_file: false,
                        can_toggle_multi_file: false,
                        multi_file_count: 0,
                        multi_file_loading: None,
                        inline_mode: crate::settings::DiffInlineMode::Words,
                        search_open: true,
                        span_highlights: Vec::new(),
                        decorations: Vec::new(),
                        selected_range: None,
                        search_overlays: vec![mock_search_overlay],
                        encoding: None,
                        can_switch_encoding: false,
                        annotations: None,
                        blame: Some(blame),
                        file_history: None,
                        conflict: None,
                    },
                    super::super::DiffViewerCallbacks {
                        on_set_mode: super::super::Rc::new(|_, _, _, _| {}),
                        on_set_split_ratio: super::super::Rc::new(|_, _, _, _| {}),
                        on_toggle_markdown_preview: super::super::Rc::new(|_, _, _| {}),
                        on_toggle_full_context: super::super::Rc::new(|_, _, _| {}),
                        on_set_encoding: None,
                        on_set_inline_mode: super::super::Rc::new(|_, _, _, _| {}),
                        on_toggle_search: super::super::Rc::new(|_, _, _| {}),
                        on_toggle_multi_file: super::super::Rc::new(|_, _, _| {}),
                        on_text_hover: super::super::Rc::new(|_, _, _| {}),
                        on_line_click: super::super::Rc::new(|_, _, _| {}),
                        pointer: super::super::CodePointerCallbacks::default(),
                        on_copy_patch: super::super::Rc::new(|_, _, _| {}),
                        on_enter_submodule: super::super::Rc::new(|_, _, _| {}),
                        on_resolve_submodule_conflict: super::super::Rc::new(|_, _, _, _| {}),
                        on_stage_selected: super::super::Rc::new(|_, _, _| {}),
                        on_select_hunk: super::super::Rc::new(|_, _, _| {}),
                        on_stage_patch: super::super::Rc::new(|_, _, _| {}),
                        on_unstage_patch: super::super::Rc::new(|_, _, _| {}),
                        on_discard_patch: super::super::Rc::new(|_, _, _| {}),
                        on_save_resolved: super::super::Rc::new(|_, _, _, _| {}),
                        on_pop_out: None,
                        on_close: super::super::Rc::new(|_, _, _| {}),
                        on_request_redraw: None,
                    },
                    cx,
                ))
        }
    }

    cx.update(gpui_kit::init);
    let diff = githunk_core::diff_contents(Path::new("a.rs"), b"before\n", b"after\n").unwrap();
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
    let file_blame = super::super::Arc::new(githunk_core::FileBlame {
        lines,
        min_time: 1_700_000_000,
        max_time: 1_700_000_000,
    });
    let scroll_handle = gpui_kit::UniformListScrollHandle::new();
    let expanded = super::super::DiffLinePosition::new("a.rs", super::super::DiffSide::Modified, 1);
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

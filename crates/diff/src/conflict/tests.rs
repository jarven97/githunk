use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::*;
use gpui_kit::{div, px};
use std::collections::HashMap;

use super::*;
use std::sync::Arc;

const SAMPLE_CONFLICT: &str = concat!(
    "fn main() {\n",
    "<<<<<<< HEAD\n",
    "    let x = 1;\n",
    "=======\n",
    "    let x = 2;\n",
    ">>>>>>> feature\n",
    "    println!(\"{x}\");\n",
    "}\n",
);

#[test]
fn parses_conflicts_aligns_base_and_preserves_selection_order() {
    let stages = ConflictStages {
        base: Some(Arc::new(
            "fn main() {\n    let x = 0;\n    println!(\"{x}\");\n}\n".to_owned(),
        )),
        current: None,
        incoming: None,
        working: Arc::new(SAMPLE_CONFLICT.to_owned()),
    };
    let mut model = ThreeWayConflictModel::parse(SAMPLE_CONFLICT, Some(&stages));
    assert_eq!(model.total_conflicts(), 1);
    assert_eq!(model.resolved_conflicts(), 0);
    assert!(!model.is_ready_to_save());

    // Base alignment extracts `    let x = 0;`.
    let hunk = match &model.segments[1] {
        ConflictSegment::Conflict(h) => h,
        _ => panic!("expected conflict hunk"),
    };
    assert_eq!(
        hunk.base_lines.as_deref(),
        Some(&["    let x = 0;".to_owned()][..])
    );

    // Toggle Current then Incoming -> BothCurrentFirst.
    model.toggle_side(0, ConflictSide::Current);
    model.toggle_side(0, ConflictSide::Incoming);
    assert_eq!(
        model.assemble_result(),
        "fn main() {\n    let x = 1;\n    let x = 2;\n    println!(\"{x}\");\n}\n"
    );
    assert!(model.is_ready_to_save());

    // Reset and toggle Incoming then Current -> BothIncomingFirst.
    model.apply_all(ConflictHunkChoice::Unresolved);
    model.toggle_side(0, ConflictSide::Incoming);
    model.toggle_side(0, ConflictSide::Current);
    assert_eq!(
        model.assemble_result(),
        "fn main() {\n    let x = 2;\n    let x = 1;\n    println!(\"{x}\");\n}\n"
    );
}

#[test]
fn manual_override_unlocks_save_when_markers_removed() {
    let mut model = ThreeWayConflictModel::parse(SAMPLE_CONFLICT, None);
    assert!(!model.is_ready_to_save());
    model.manual_override = Some("fn main() {\n    let x = 3;\n}\n".to_owned());
    assert!(model.is_ready_to_save());
}

#[test]
fn next_unresolved_cycles_only_unresolved_hunks() {
    let two_hunks = concat!(
        "a\n",
        "<<<<<<< HEAD\n1\n=======\n2\n>>>>>>> b\n",
        "mid\n",
        "<<<<<<< HEAD\n3\n=======\n4\n>>>>>>> b\n",
        "z\n",
    );
    let mut model = ThreeWayConflictModel::parse(two_hunks, None);
    assert_eq!(model.active_hunk, Some(0));
    assert_eq!(model.next_unresolved(true), Some(1));
    assert_eq!(model.next_unresolved(true), Some(0));
    model.set_choice(0, ConflictHunkChoice::Current);
    assert_eq!(model.next_unresolved(true), Some(1));
    model.set_choice(1, ConflictHunkChoice::Incoming);
    assert_eq!(model.next_unresolved(true), None);
}

#[test]
fn base_alignment_clamps_cursor_when_common_segment_exceeds_base_length() {
    let working = concat!(
        "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\n",
        "<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> feat\n",
        "tail\n",
    );
    let base = "prefix\na\nb\nc\nd\ne\nf\n";
    let stages = ConflictStages {
        base: Some(Arc::new(base.to_owned())),
        current: None,
        incoming: None,
        working: Arc::new(working.to_owned()),
    };
    let model = ThreeWayConflictModel::parse(working, Some(&stages));
    assert_eq!(model.total_conflicts(), 1);
}

#[gpui_kit::test]
fn side_panes_scroll_vertically_and_keep_hunk_buttons_sticky_horizontally(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{Context, Render, ScrollDelta, point};

    struct Harness {
        model: ThreeWayConflictModel,
        result_editor: Entity<EditorState>,
        current_scroll: ConflictPaneScroll,
        incoming_scroll: ConflictPaneScroll,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let colors = cx.theme().colors;
            div()
                .w(px(800.0))
                .h(px(420.0))
                .flex()
                .child(render_conflict_workspace(
                    ConflictWorkspaceProps {
                        path: Some(Path::new("src/demo.rs")),
                        mode: ConflictViewMode::TwoPlusOne,
                        show_base: false,
                        inline_editing: false,
                        busy: false,
                        model: &self.model,
                        result_textarea: &self.result_editor,
                        cursor: None,
                        focus_handle: None,
                        current_scroll: &self.current_scroll,
                        incoming_scroll: &self.incoming_scroll,
                        span_highlights: &[],
                        search_overlays: Vec::new(),
                        result_search_overlay: None,
                        font_size: px(12.0),
                        ui_zoom: 1.0,
                        labels: &ConflictEditorLabels::default(),
                        render_line_trailing: None,
                    },
                    ConflictWorkspaceCallbacks {
                        on_toggle_side: Rc::new(|_, _, _, _| {}),
                        on_set_choice: Rc::new(|_, _, _, _| {}),
                        on_sync_result_from_choices: Rc::new(|_, _, _| {}),
                        on_toggle_inline_editing: Rc::new(|_, _, _| {}),
                        on_click_line: Rc::new(|_, _, _, _| {}),
                        on_select_word: Rc::new(|_, _, _, _, _, _| {}),
                        on_line_context_menu: None,
                        on_request_redraw: None,
                    },
                    colors,
                    cx,
                ))
        }
    }

    cx.update(gpui_kit::init);
    let long_line = format!("    let very_long_value = \"{}\";", "x".repeat(220));
    let mut working = String::from("<<<<<<< HEAD\n");
    working.push_str(&long_line);
    working.push_str("\n=======\n");
    working.push_str(&long_line);
    working.push_str("\n>>>>>>> feature\n");
    for i in 1..=80 {
        working.push_str(&format!("let line_{i} = {i};\n"));
    }
    let model = ThreeWayConflictModel::parse(&working, None);
    let current_scroll = ConflictPaneScroll::new();
    let incoming_scroll = ConflictPaneScroll::new();

    let (_, vcx) = cx.add_window_view({
        let current_scroll = current_scroll.clone();
        let incoming_scroll = incoming_scroll.clone();
        let initial_result = model.live_result();
        move |window, cx| {
            let result_editor = cx.new(|cx| {
                let mut state = EditorState::new(window, cx)
                    .line_number(true)
                    .soft_wrap(false)
                    .searchable(true);
                state.set_value(initial_result, window, cx);
                state
            });
            Harness {
                model,
                result_editor,
                current_scroll,
                incoming_scroll,
            }
        }
    });
    vcx.update(|window, cx| window.draw(cx).clear(cx));

    let current_bounds = vcx
        .debug_bounds("conflict-pane-current-scroll")
        .expect("current pane scroll bounds");
    let incoming_bounds = vcx
        .debug_bounds("conflict-pane-incoming-scroll")
        .expect("incoming pane scroll bounds");

    // Button must be immediately visible at scroll_x == 0 despite the 220-char line.
    let toggle_before = vcx
        .debug_bounds("conflict-pane-current-toggle-0")
        .expect("accept current button bounds");
    assert!(
        toggle_before.left() >= current_bounds.left()
            && toggle_before.right() <= current_bounds.right(),
        "accept button must be visible inside current pane without horizontal scroll: button={toggle_before:?} pane={current_bounds:?}"
    );

    // Vertical scroll works independently on both Current and Incoming panes.
    vcx.simulate_event(gpui_kit::ScrollEvent {
        position: current_bounds.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-180.0))),
        ..Default::default()
    });
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    let current_y = current_scroll.vertical.0.borrow().base_handle.offset().y;
    let incoming_y = incoming_scroll.vertical.0.borrow().base_handle.offset().y;
    assert!(
        current_y < px(0.0),
        "current pane must scroll vertically, got {current_y:?}"
    );
    assert_eq!(
        incoming_y,
        px(0.0),
        "scrolling current pane must not move incoming pane"
    );

    vcx.simulate_event(gpui_kit::ScrollEvent {
        position: incoming_bounds.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-180.0))),
        ..Default::default()
    });
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    let incoming_y_after = incoming_scroll.vertical.0.borrow().base_handle.offset().y;
    assert!(
        incoming_y_after < px(0.0),
        "incoming pane must scroll vertically, got {incoming_y_after:?}"
    );

    // Scroll back to top and scroll horizontally right: button stays sticky in viewport.
    vcx.simulate_event(gpui_kit::ScrollEvent {
        position: current_bounds.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(180.0))),
        ..Default::default()
    });
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.simulate_event(gpui_kit::ScrollEvent {
        position: current_bounds.center(),
        delta: ScrollDelta::Pixels(point(px(-300.0), px(0.0))),
        ..Default::default()
    });
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        current_scroll.horizontal.offset().x < px(0.0),
        "current pane must scroll horizontally for long lines, got {:?}",
        current_scroll.horizontal.offset()
    );
    // Horizontal scrollbar must become visible during horizontal scrolling so a direct
    // click on its track jumps without requiring a hover first.
    let h_before_click = current_scroll.horizontal.offset().x;
    vcx.simulate_click(
        point(
            current_bounds.left() + current_bounds.size.width * 0.75,
            current_bounds.bottom() - px(6.0),
        ),
        gpui_kit::Modifiers::default(),
    );
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        current_scroll.horizontal.offset().x < h_before_click,
        "conflict pane horizontal scrollbar must reveal while scrolling horizontally (before={h_before_click:?}, after={:?})",
        current_scroll.horizontal.offset().x
    );
    let current_y_back = current_scroll.vertical.0.borrow().base_handle.offset().y;
    assert_eq!(
        current_y_back,
        px(0.0),
        "vertical scroll should return to top, got {current_y_back:?}"
    );
    let toggle_after = vcx
        .debug_bounds("conflict-pane-current-toggle-0")
        .expect("accept current button bounds after horizontal scroll");
    assert!(
        toggle_after.left() >= current_bounds.left()
            && toggle_after.right() <= current_bounds.right(),
        "accept button must stay sticky inside current pane after horizontal scroll: button={toggle_after:?} pane={current_bounds:?}"
    );
}

#[test]
fn extract_word_at_offset_handles_identifiers_and_boundaries() {
    let line = "const totalCount = compute_value(fooBar);";
    assert_eq!(extract_word_at_offset(line, 0), Some((0, "const".into())));
    assert_eq!(
        extract_word_at_offset(line, 10),
        Some((6, "totalCount".into()))
    );
    assert_eq!(
        extract_word_at_offset(line, 25),
        Some((19, "compute_value".into()))
    );
    assert_eq!(extract_word_at_offset(line, 17), None);
}

#[test]
fn line_syntax_highlights_uses_line_relative_offsets_on_subsequent_lines() {
    let working = "fn alpha() {\n    let count = 42;\n<<<<<<< HEAD\n    let ours = true;\n=======\n    let theirs = false;\n>>>>>>> feat\n}\n";
    let model = ThreeWayConflictModel::parse(working, None);
    let (hl, ranges, _) = side_highlighter_for(
        Some(Path::new("src/sample.rs")),
        ConflictSide::Current,
        &model,
    );
    let hl = hl.expect("rust syntax highlighter should initialize");
    let theme = gpui_kit::component::highlighter::HighlightTheme::default_light();
    let line_2 = "    let count = 42;";
    let range_2 = ranges.get(&2).expect("line 2 range");
    assert!(
        range_2.start > 0,
        "line 2 must have non-zero document offset"
    );
    let styles = line_syntax_highlights(line_2, Some(range_2), Some(hl.as_ref()), &theme);
    assert!(
        !styles.is_empty(),
        "line 2 must produce line-relative syntax highlights"
    );
    for (r, _) in &styles {
        assert!(r.start < r.end && r.end <= line_2.len());
    }
}

#[test]
fn pathless_row_lookup_before_render_never_poisons_conflict_syntax_highlighting() {
    let working = "fn alpha() {\n<<<<<<< HEAD\n    let ours: usize = 1;\n||||||| base\n    let base_val: usize = 0;\n=======\n    let theirs: usize = 2;\n>>>>>>> feat\n}\n";
    let model = ThreeWayConflictModel::parse(working, None);
    let path = Path::new("src/highlight_test.rs");
    let theme = gpui_kit::component::highlighter::HighlightTheme::default_light();

    // Simulate `sync_conflict_editor_state` calling pathless lookup helpers first.
    assert!(conflict_row_index_for_hunk(&model, ConflictSide::Current, true, 0).is_some());
    assert!(conflict_row_index_for_hunk(&model, ConflictSide::Incoming, true, 0).is_some());
    assert!(conflict_row_index_for_line(&model, ConflictSide::Current, true, 2).is_some());
    assert!(conflict_inline_row_index_for_hunk(&model, true, 0).is_some());
    assert!(!conflict_side_line_numbers(&model, ConflictSide::Current, true).is_empty());

    let (curr_hl, curr_ranges, _) = side_highlighter_for(Some(path), ConflictSide::Current, &model);
    let (inc_hl, inc_ranges, _) = side_highlighter_for(Some(path), ConflictSide::Incoming, &model);
    let (base_hl, base_ranges) = base_highlighter_for(Some(path), &model);

    let curr_hl = curr_hl.expect("current highlighter must not be poisoned");
    let inc_hl = inc_hl.expect("incoming highlighter must not be poisoned");
    let base_hl = base_hl.expect("base highlighter must initialize");

    let empty_hidden = HashSet::new();
    let (curr_rows, _, _, _) = side_display_rows_for(
        ConflictSide::Current,
        true,
        &model,
        &curr_ranges,
        &base_ranges,
        &empty_hidden,
    );
    let (inc_rows, _, _, _) = side_display_rows_for(
        ConflictSide::Incoming,
        true,
        &model,
        &inc_ranges,
        &base_ranges,
        &empty_hidden,
    );
    let (inline_rows, _, _, _) = inline_display_rows_for(
        true,
        &model,
        &curr_ranges,
        &inc_ranges,
        &base_ranges,
        &empty_hidden,
        &empty_hidden,
    );

    let has_hl = |text: &SharedString,
                  byte_range: Option<&std::ops::Range<usize>>,
                  hl: &gpui_kit::component::highlighter::SyntaxHighlighter| {
        !line_syntax_highlights(text.as_str(), byte_range, Some(hl), &theme).is_empty()
    };

    assert!(curr_rows.iter().any(|r| matches!(
        r,
        SideDisplayRow::HunkLine { text, byte_range, .. }
            if text.contains("ours") && has_hl(text, byte_range.as_ref(), &curr_hl)
    )));
    assert!(curr_rows.iter().any(|r| matches!(
        r,
        SideDisplayRow::BaseLine { text, byte_range, .. }
            if text.contains("base_val") && has_hl(text, byte_range.as_ref(), &base_hl)
    )));
    assert!(inc_rows.iter().any(|r| matches!(
        r,
        SideDisplayRow::HunkLine { text, byte_range, .. }
            if text.contains("theirs") && has_hl(text, byte_range.as_ref(), &inc_hl)
    )));
    assert!(inline_rows.iter().any(|r| matches!(
        r,
        InlineDisplayRow::CurrentLine { text, byte_range, .. }
            if text.contains("ours") && has_hl(text, byte_range.as_ref(), &curr_hl)
    )));
    assert!(inline_rows.iter().any(|r| matches!(
        r,
        InlineDisplayRow::IncomingLine { text, byte_range, .. }
            if text.contains("theirs") && has_hl(text, byte_range.as_ref(), &inc_hl)
    )));
    assert!(inline_rows.iter().any(|r| matches!(
        r,
        InlineDisplayRow::BaseLine { text, byte_range, .. }
            if text.contains("base_val") && has_hl(text, byte_range.as_ref(), &base_hl)
    )));
}

#[test]
fn conflict_row_index_maps_lines_and_hunks_accurately() {
    let working = "line1\nline2\n<<<<<<< HEAD\nours1\n=======\ntheirs1\n>>>>>>> feat\nline4\n";
    let model = ThreeWayConflictModel::parse(working, None);
    assert_eq!(
        conflict_row_index_for_line(&model, ConflictSide::Current, false, 1),
        Some(0)
    );
    assert_eq!(
        conflict_row_index_for_hunk(&model, ConflictSide::Current, false, 0),
        Some(2)
    );
    assert_eq!(
        conflict_row_index_for_line(&model, ConflictSide::Current, false, 3),
        Some(3)
    );
    assert_eq!(
        conflict_row_index_for_line(&model, ConflictSide::Incoming, false, 3),
        Some(3)
    );
}

#[test]
fn three_way_model_undo_redo_tracks_choices_and_overrides() {
    let choice_at = |model: &ThreeWayConflictModel, idx: usize| {
        model.segments.iter().find_map(|seg| match seg {
            ConflictSegment::Conflict(h) if h.index == idx => Some(h.choice),
            _ => None,
        })
    };
    let working = "top\n<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> feat\nbottom\n";
    let mut model = ThreeWayConflictModel::parse(working, None);
    assert!(!model.has_undo());
    assert!(!model.has_redo());

    model.toggle_side(0, ConflictSide::Current);
    assert_eq!(choice_at(&model, 0), Some(ConflictHunkChoice::Current));
    assert!(model.has_undo());
    assert!(!model.has_redo());

    model.set_choice(0, ConflictHunkChoice::BothCurrentFirst);
    assert_eq!(
        choice_at(&model, 0),
        Some(ConflictHunkChoice::BothCurrentFirst)
    );
    assert_eq!(model.live_result(), "top\nours\ntheirs\nbottom\n");

    assert!(model.undo());
    assert_eq!(choice_at(&model, 0), Some(ConflictHunkChoice::Current));
    assert!(model.has_redo());

    assert!(model.undo());
    assert_eq!(choice_at(&model, 0), Some(ConflictHunkChoice::Unresolved));
    assert!(!model.has_undo());

    assert!(model.redo());
    assert_eq!(choice_at(&model, 0), Some(ConflictHunkChoice::Current));

    // New edit clears redo history.
    model.apply_all(ConflictHunkChoice::Incoming);
    assert_eq!(choice_at(&model, 0), Some(ConflictHunkChoice::Incoming));
    assert!(!model.has_redo());

    // Clearing manual override is undoable.
    model.manual_override = Some("custom\n".to_owned());
    model.clear_manual_override();
    assert!(model.manual_override.is_none());
    assert!(model.undo());
    assert_eq!(model.manual_override.as_deref(), Some("custom\n"));
}

#[test]
fn inline_display_rows_and_hunk_index_reflect_resolved_and_base_states() {
    let working =
        "ctx\n<<<<<<< HEAD\nours\n||||||| base\nbase_line\n=======\ntheirs\n>>>>>>> feat\nend\n";
    let mut model = ThreeWayConflictModel::parse(working, None);
    let empty_ranges = HashMap::new();
    let empty_base = HashMap::new();
    let empty_hidden = HashSet::new();

    let (rows_no_base, _, _, _) = inline_display_rows_for(
        false,
        &model,
        &empty_ranges,
        &empty_ranges,
        &empty_base,
        &empty_hidden,
        &empty_hidden,
    );
    assert_eq!(
        conflict_inline_row_index_for_hunk(&model, false, 0),
        Some(1)
    );
    assert!(
        rows_no_base
            .iter()
            .any(|r| matches!(r, InlineDisplayRow::HunkHeader { hunk_index: 0, .. }))
    );
    assert!(
        !rows_no_base
            .iter()
            .any(|r| matches!(r, InlineDisplayRow::BaseLine { .. }))
    );

    let (rows_with_base, _, _, _) = inline_display_rows_for(
        true,
        &model,
        &empty_ranges,
        &empty_ranges,
        &empty_base,
        &empty_hidden,
        &empty_hidden,
    );
    assert!(
        rows_with_base
            .iter()
            .any(|r| matches!(r, InlineDisplayRow::BaseLine { .. }))
    );

    model.set_choice(0, ConflictHunkChoice::Incoming);
    let (resolved_rows, _, _, _) = inline_display_rows_for(
        false,
        &model,
        &empty_ranges,
        &empty_ranges,
        &empty_base,
        &empty_hidden,
        &empty_hidden,
    );
    assert_eq!(
        conflict_inline_row_index_for_hunk(&model, false, 0),
        Some(1)
    );
    assert!(resolved_rows.iter().any(|r| matches!(
        r,
        InlineDisplayRow::ResolvedLine { side: ConflictSide::Incoming, text, .. }
            if text.as_ref() == "theirs"
    )));
    assert!(!resolved_rows.iter().any(|r| matches!(
        r,
        InlineDisplayRow::CurrentLine { text, .. } if text.as_ref() == "ours"
    )));
}

#[gpui_kit::test]
fn initial_conflict_scrolls_to_first_hunk_and_result_active_line_reaches_right_edge(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{Context, Focusable as _, Render, ScrollStrategy};

    struct Harness {
        model: ThreeWayConflictModel,
        result_editor: Entity<EditorState>,
        current_scroll: ConflictPaneScroll,
        incoming_scroll: ConflictPaneScroll,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let colors = cx.theme().colors;
            div()
                .w(px(800.0))
                .h(px(420.0))
                .flex()
                .child(render_conflict_workspace(
                    ConflictWorkspaceProps {
                        path: Some(Path::new("src/demo.rs")),
                        mode: ConflictViewMode::TwoPlusOne,
                        show_base: false,
                        inline_editing: false,
                        busy: false,
                        model: &self.model,
                        result_textarea: &self.result_editor,
                        cursor: None,
                        focus_handle: None,
                        current_scroll: &self.current_scroll,
                        incoming_scroll: &self.incoming_scroll,
                        span_highlights: &[],
                        search_overlays: Vec::new(),
                        result_search_overlay: None,
                        font_size: px(12.0),
                        ui_zoom: 1.0,
                        labels: &ConflictEditorLabels::default(),
                        render_line_trailing: None,
                    },
                    ConflictWorkspaceCallbacks {
                        on_toggle_side: Rc::new(|_, _, _, _| {}),
                        on_set_choice: Rc::new(|_, _, _, _| {}),
                        on_sync_result_from_choices: Rc::new(|_, _, _| {}),
                        on_toggle_inline_editing: Rc::new(|_, _, _| {}),
                        on_click_line: Rc::new(|_, _, _, _| {}),
                        on_select_word: Rc::new(|_, _, _, _, _, _| {}),
                        on_line_context_menu: None,
                        on_request_redraw: None,
                    },
                    colors,
                    cx,
                ))
        }
    }

    cx.update(gpui_kit::init);
    let mut working = String::new();
    for i in 1..=80 {
        working.push_str(&format!("let leading_{i} = {i};\n"));
    }
    working.push_str("<<<<<<< HEAD\nlet ours = 1;\n=======\nlet theirs = 2;\n>>>>>>> feat\n");
    for i in 1..=20 {
        working.push_str(&format!("let trailing_{i} = {i};\n"));
    }

    let model = ThreeWayConflictModel::parse(&working, None);
    let current_scroll = ConflictPaneScroll::new();
    let incoming_scroll = ConflictPaneScroll::new();
    let current_hunk_row =
        conflict_row_index_for_hunk(&model, ConflictSide::Current, false, 0).expect("hunk 0");
    let incoming_hunk_row =
        conflict_row_index_for_hunk(&model, ConflictSide::Incoming, false, 0).expect("hunk 0");
    current_scroll
        .vertical
        .scroll_to_item(current_hunk_row, ScrollStrategy::Center);
    incoming_scroll
        .vertical
        .scroll_to_item(incoming_hunk_row, ScrollStrategy::Center);

    let initial_result = model.live_result();
    let first_conflict_offset = initial_result
        .find("\n<<<<<<<")
        .map(|ix| ix + 1)
        .expect("conflict marker");

    let (view, vcx) = cx.add_window_view({
        let current_scroll = current_scroll.clone();
        let incoming_scroll = incoming_scroll.clone();
        move |window, cx| {
            let result_editor = cx.new(|cx| {
                let mut state = EditorState::new(window, cx)
                    .line_number(true)
                    .soft_wrap(false)
                    .searchable(true);
                configure_conflict_result_scrollbar(&mut state);
                state.set_value(initial_result, window, cx);
                state.set_selected_range(first_conflict_offset..first_conflict_offset, cx);
                state
            });
            Harness {
                model,
                result_editor,
                current_scroll,
                incoming_scroll,
            }
        }
    });
    vcx.update(|window, cx| window.draw(cx).clear(cx));

    // 1. Current and Incoming side panes auto-scrolled down to hunk 0.
    let current_y = current_scroll.vertical.0.borrow().base_handle.offset().y;
    let incoming_y = incoming_scroll.vertical.0.borrow().base_handle.offset().y;
    assert!(
        current_y < px(-500.0),
        "current pane should auto-scroll to hunk 0, got {current_y:?}"
    );
    assert!(
        incoming_y < px(-500.0),
        "incoming pane should auto-scroll to hunk 0, got {incoming_y:?}"
    );

    // 2. Result editor scrolled down to the first conflict without stealing focus.
    let result_editor = view.read_with(vcx, |h, _| h.result_editor.clone());
    let (result_scroll_y, result_focused) = vcx.update(|window, cx| {
        let state = result_editor.read(cx);
        (
            state.scroll_offset().y,
            state.focus_handle(cx).is_focused(window),
        )
    });
    assert!(
        result_scroll_y < px(-500.0),
        "result editor should auto-scroll to first conflict, got {result_scroll_y:?}"
    );
    assert!(
        !result_focused,
        "auto-scrolling result editor must not steal focus"
    );

    // 3. Clicking / focusing the result editor paints the active-line quad flush to
    //    the right edge of conflict-pane-result (no 4px right-side gap).
    vcx.update(|window, cx| {
        result_editor.read(cx).focus_handle(cx).focus(window, cx);
        window.draw(cx).clear(cx);
    });
    let pane_bounds = vcx
        .debug_bounds("conflict-pane-result")
        .expect("conflict-pane-result bounds");
    let active_line_color = vcx.update(|_, cx| {
        cx.theme()
            .highlight_theme
            .style
            .editor_active_line
            .expect("editor_active_line color")
    });
    let (scale, max_active_right) = vcx.update(|window, _| {
        let scale = window.scale_factor();
        let active_bg = gpui_kit::Background::from(active_line_color);
        let max_right = window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.background == active_bg)
            .map(|quad| px(quad.bounds.right().0 / scale))
            .fold(px(0.0), |acc, r| acc.max(r));
        (scale, max_right)
    });
    assert!(
        max_active_right >= pane_bounds.right() - px(1.0 / scale),
        "result active-line quad must reach flush to pane right edge: active_right={max_active_right:?} pane_right={:?}",
        pane_bounds.right()
    );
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
fn parser_recovers_after_stray_open_marker_and_blocks_diff3_base_marker() {
    let working = concat!(
        "<<<<<<< stray unclosed header\n",
        "plain text line\n",
        "<<<<<<< HEAD\n",
        "ours\n",
        "||||||| base\n",
        "ancestor\n",
        "=======\n",
        "theirs\n",
        ">>>>>>> feature\n",
    );
    let mut model = ThreeWayConflictModel::parse(working, None);
    assert_eq!(model.total_conflicts(), 1);
    let hunks: Vec<&ConflictHunk> = model
        .segments
        .iter()
        .filter_map(|seg| match seg {
            ConflictSegment::Conflict(hunk) => Some(hunk),
            ConflictSegment::Common { .. } => None,
        })
        .collect();
    assert_eq!(hunks.len(), 1);
    assert_eq!(hunks[0].current_lines, vec!["ours"]);
    assert_eq!(
        hunks[0].base_lines.as_deref(),
        Some(&["ancestor".to_owned()][..])
    );
    assert_eq!(hunks[0].incoming_lines, vec!["theirs"]);

    assert!(ThreeWayConflictModel::has_conflict_markers(
        "||||||| base\n"
    ));
    model.set_choice(0, ConflictHunkChoice::Current);
    assert!(
        !model.is_ready_to_save(),
        "stray <<<<<<< in common must block save"
    );
    model.manual_override = Some("clean\n||||||| leftover\n".to_owned());
    assert!(!model.is_ready_to_save());
    model.manual_override = Some("clean\n".to_owned());
    assert!(model.is_ready_to_save());
}

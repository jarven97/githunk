mod scroll_and_splice;

use std::time::Duration;

use gpui_kit::base::test_support;
use gpui_kit::component::Theme;
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, Modifiers, ParentElement as _, Render,
    ScrollDelta, ScrollEvent, Styled as _, TestAppContext, TouchPhase, VisualTestContext, Window,
    div, point, px,
};

use crate::viewport::line_number_column_width;
use crate::*;

struct Host {
    state: Entity<NativeDiffState>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(500.0))
            .h(px(260.0))
            .child(NativeDiff::new(&self.state))
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
}

fn find_source_in_row(
    cx: &mut VisualTestContext,
    row_id: gpui_kit::ElementId,
) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    cx.update(|window, _| {
        let scope = test_support::scope(window, &[], &row_id);
        test_support::find(window, &scope, &"source".into())
            .unwrap_or_else(|| {
                panic!("source element not found inside {row_id:?} (scope={scope:?})")
            })
            .bounds()
    })
}

#[gpui_kit::test]
fn caret_blinks_when_focused_and_stops_immediately_on_blur(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let patch = "\
diff --git a/blink.rs b/blink.rs
--- a/blink.rs
+++ b/blink.rs
@@ -1,3 +1,3 @@
 fn demo() {
-    let a = 1;
+    let a = 2;
 }
";
    let state = cx.new(|cx| NativeDiffState::from_patch(patch, cx));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    for _ in 0..3 {
        draw(cx);
    }

    let src = find_source_in_row(cx, ("new", 1usize).into());
    cx.simulate_click(
        point(src.left() + px(24.0), src.center().y),
        Modifiers::default(),
    );
    draw(cx);
    assert!(cx.debug_bounds("diff-text-caret").is_some());
    assert!(cx.update(|_, cx| state.read(cx).is_caret_blink_task_running()));

    // After 500ms blink interval, caret hides.
    cx.executor().advance_clock(Duration::from_millis(500));
    draw(cx);
    assert!(cx.debug_bounds("diff-text-caret").is_none());

    // After another 500ms, caret reappears.
    cx.executor().advance_clock(Duration::from_millis(500));
    draw(cx);
    assert!(cx.debug_bounds("diff-text-caret").is_some());

    // Blurring focus hides caret immediately AND cancels background blink task.
    cx.update(|window, cx| {
        window.blur(cx);
    });
    draw(cx);
    assert!(cx.debug_bounds("diff-text-caret").is_none());
    assert!(!cx.update(|_, cx| state.read(cx).is_caret_blink_task_running()));
}

#[gpui_kit::test]
fn long_file_list_state_has_stable_height_hint_on_first_frame(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let mut patch = String::from(
        "diff --git a/huge.rs b/huge.rs\n--- a/huge.rs\n+++ b/huge.rs\n@@ -1,2000 +1,2000 @@\n",
    );
    for i in 1..=2000 {
        patch.push_str(&format!(" let line_{i} = {i};\n"));
    }
    let state = cx.new(|cx| NativeDiffState::from_patch(&patch, cx).with_context_lines(None));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    for _ in 0..3 {
        draw(cx);
    }

    let max_offset_initial =
        cx.update(|_, cx| state.read(cx).list_state().max_offset_for_scrollbar().y);
    assert!(
        max_offset_initial > px(30_000.0),
        "uniform height hint must estimate full 2000-line scroll height on frame 1, got {max_offset_initial:?}"
    );
}

#[gpui_kit::test]
fn multi_file_append_keeps_max_offset_accurate_immediately(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let make_patch = |name: &str, lines: usize| {
        let mut p = format!(
            "diff --git a/{name} b/{name}\n--- a/{name}\n+++ b/{name}\n@@ -1,{lines} +1,{lines} @@\n"
        );
        for i in 1..=lines {
            p.push_str(&format!(" let l_{i} = {i};\n"));
        }
        p
    };
    let state = cx.new(|cx| {
        NativeDiffState::from_patch(&make_patch("a.rs", 20), cx)
            .with_context_lines(None)
            .with_show_file_headers(true)
    });
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    for _ in 0..2 {
        draw(cx);
    }
    let before = cx.update(|_, cx| state.read(cx).list_state().max_offset_for_scrollbar().y);
    let extra = [
        parse_unified_patch(&make_patch("b.rs", 200)),
        parse_unified_patch(&make_patch("c.rs", 200)),
    ]
    .concat();
    let order = vec!["a.rs".to_string(), "b.rs".to_string(), "c.rs".to_string()];
    state.update(cx, |s, cx| {
        s.append_files_ordered(extra, &order, cx);
    });
    draw(cx);
    let after = cx.update(|_, cx| state.read(cx).list_state().max_offset_for_scrollbar().y);
    assert!(
        after > before + px(6_000.0),
        "appended multi-file rows must carry uniform height hints immediately (before={before:?}, after={after:?})"
    );
}

#[gpui_kit::test]
fn bottom_spacer_is_counted_in_max_offset_on_first_frame(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let mut patch = String::from(
        "diff --git a/hundred.rs b/hundred.rs\n--- a/hundred.rs\n+++ b/hundred.rs\n@@ -1,100 +1,100 @@\n",
    );
    for i in 1..=100 {
        patch.push_str(&format!(" let line_{i} = {i};\n"));
    }
    let state = cx.new(|cx| NativeDiffState::from_patch(&patch, cx).with_context_lines(None));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    for _ in 0..3 {
        draw(cx);
    }
    let (max_y, row_h, viewport_h, spacer_h, non_spacer) = cx.update(|_, cx| {
        let s = state.read(cx);
        (
            s.list_state().max_offset_for_scrollbar().y,
            s.estimated_row_height(),
            s.list_state().viewport_bounds().size.height,
            s.bottom_spacer_height_px(),
            s.non_spacer_row_count(),
        )
    });
    let expected = row_h * non_spacer as f32 + spacer_h - viewport_h;
    assert!(
        (max_y - expected).abs() <= row_h * 1.5,
        "max_offset_for_scrollbar must include off-screen bottom spacer on frame 1 (max_y={max_y:?}, expected≈{expected:?})"
    );
}

#[gpui_kit::test]
fn vertical_trackpad_scroll_with_horizontal_noise_does_not_drift_horizontally(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let wide = "very_long_identifier_segment_".repeat(20);
    let mut patch = String::from(
        "diff --git a/wide.rs b/wide.rs\n--- a/wide.rs\n+++ b/wide.rs\n@@ -1,80 +1,80 @@\n",
    );
    for i in 1..=80 {
        patch.push_str(&format!(
            "-let a_{i} = \"{wide}\";\n+let b_{i} = \"{wide}\";\n"
        ));
    }
    let state = cx.new(|cx| NativeDiffState::from_patch(&patch, cx).with_mode(DiffMode::Split));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    for _ in 0..3 {
        draw(cx);
    }

    // Vertical trackpad swipe with horizontal diagonal jitter (matching GPUI's
    // `OngoingScroll` lifecycle, which resets axis lock on `TouchPhase::Ended`).
    for (phase, dx, dy) in [
        (TouchPhase::Started, px(-3.0), px(-28.0)),
        (TouchPhase::Moved, px(-4.0), px(-32.0)),
        (TouchPhase::Moved, px(-2.5), px(-20.0)),
        (TouchPhase::Moved, px(-1.8), px(-0.6)),
        (TouchPhase::Ended, px(0.0), px(0.0)),
    ] {
        cx.simulate_event(ScrollEvent {
            position: point(px(120.0), px(120.0)),
            delta: ScrollDelta::Pixels(point(dx, dy)),
            touch_phase: phase,
            ..Default::default()
        });
        draw(cx);
    }
    let hx = cx.update(|_, cx| state.read(cx).horizontal_scroll_x());
    assert_eq!(
        hx,
        px(0.0),
        "vertical trackpad scroll must not drift horizontally"
    );
}

#[gpui_kit::test]
fn diff_view_renders_indent_guides_and_highlights_active_block(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let patch = "\
diff --git a/guides.rs b/guides.rs
--- a/guides.rs
+++ b/guides.rs
@@ -1,5 +1,5 @@
 fn outer() {
-    let a = 1;
+    let a = 2;
     let b = 3;
 }
";
    let state = cx.new(|cx| NativeDiffState::from_patch(patch, cx));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    for _ in 0..3 {
        draw(cx);
    }

    assert!(
        cx.debug_bounds("diff-indent-guide").is_some(),
        "indented diff lines must render indent guide vertical lines"
    );

    // Click inside the function body -> active block guide appears.
    let src = find_source_in_row(cx, ("new", 1usize).into());
    cx.simulate_click(
        point(src.left() + px(40.0), src.center().y),
        Modifiers::default(),
    );
    draw(cx);
    assert!(
        cx.debug_bounds("diff-indent-guide-active").is_some(),
        "cursor inside block must highlight active indent guide"
    );
}

#[test]
fn shared_line_number_width_matches_symmetrically_across_digit_counts() {
    let w1 = line_number_column_width(9, px(12.0));
    let w2 = line_number_column_width(99, px(12.0));
    let w3 = line_number_column_width(999, px(12.0));
    let w4 = line_number_column_width(1_000, px(12.0));
    let w5 = line_number_column_width(12_345, px(12.0));
    assert_eq!(w1, w2, "minimum 2-digit width keeps gutter compact");
    assert!(w3 > w2);
    assert!(w4 > w3);
    assert!(w5 > w4);
}

#[gpui_kit::test]
fn diff_view_has_no_code_fold_toggle_and_uses_min_two_digits(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let patch = "\
diff --git a/fold.rs b/fold.rs
--- a/fold.rs
+++ b/fold.rs
@@ -1,5 +1,5 @@
 fn demo() {
-    let a = 1;
+    let a = 2;
     let b = 3;
     let c = 4;
 }
";
    let state = cx.new(|cx| NativeDiffState::from_patch(patch, cx));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    for _ in 0..2 {
        draw(cx);
    }

    assert_eq!(crate::viewport::MIN_LINE_NUMBER_DIGITS, 2);
    assert!(
        cx.debug_bounds("diff-fold-toggle").is_none(),
        "diff view must not render code-block fold toggles"
    );
}

#[gpui_kit::test]
fn horizontal_swipe_without_horizontal_overflow_does_not_scroll_vertically(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let mut patch = String::from(
        "diff --git a/narrow.rs b/narrow.rs\n--- a/narrow.rs\n+++ b/narrow.rs\n@@ -1,120 +1,120 @@\n",
    );
    for i in 1..=120 {
        patch.push_str(&format!(" let x{i} = {i};\n"));
    }
    let state = cx.new(|cx| NativeDiffState::from_patch(&patch, cx).with_context_lines(None));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    for _ in 0..3 {
        draw(cx);
    }

    for (phase, dx, dy) in [
        (TouchPhase::Started, px(-24.0), px(-4.0)),
        (TouchPhase::Moved, px(-30.0), px(-5.0)),
        (TouchPhase::Ended, px(0.0), px(0.0)),
    ] {
        cx.simulate_event(ScrollEvent {
            position: point(px(120.0), px(120.0)),
            delta: ScrollDelta::Pixels(point(dx, dy)),
            touch_phase: phase,
            ..Default::default()
        });
        draw(cx);
    }

    let top = cx.update(|_, cx| state.read(cx).list_state().logical_scroll_top());
    assert_eq!(
        (top.item_ix, top.offset_in_item),
        (0, px(0.0)),
        "horizontal swipe without horizontal overflow must not drift vertically"
    );
    assert_eq!(
        cx.update(|_, cx| state.read(cx).horizontal_scroll_x()),
        px(0.0)
    );
}

#[gpui_kit::test]
#[allow(clippy::single_range_in_vec_init)]
fn inline_highlights_populated_on_initial_load_set_files_and_mode_switches(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let patch = "\
diff --git a/inline.rs b/inline.rs
--- a/inline.rs
+++ b/inline.rs
@@ -1,3 +1,3 @@
 fn demo() {
-let label = foo_bar;
+let label = foo_baz;
 }
";
    let state = cx.new(|cx| NativeDiffState::from_patch(patch, cx));

    let collect_unified = |state: &Entity<NativeDiffState>, cx: &mut TestAppContext| {
        cx.update(|cx| {
            state
                .read(cx)
                .projected()
                .rows
                .iter()
                .filter_map(|r| match &r.kind {
                    DisplayRowKind::UnifiedLine {
                        kind: LineKind::Removed | LineKind::Added,
                        word_highlights,
                        ..
                    } => Some(word_highlights.as_slice().to_vec()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
    };

    // 1. Default Word mode populates highlights immediately on Unified and Split.
    assert_eq!(
        collect_unified(&state, cx),
        vec![vec![12..19], vec![12..19]]
    );
    state.update(cx, |s, cx| s.set_mode(DiffMode::Split, cx));
    let split_highlights = cx.update(|cx| {
        state
            .read(cx)
            .projected()
            .rows
            .iter()
            .filter_map(|r| match &r.kind {
                DisplayRowKind::SplitLine {
                    left: Some(l),
                    right: Some(rt),
                    ..
                } if l.kind == LineKind::Removed && rt.kind == LineKind::Added => Some((
                    l.word_highlights.as_slice().to_vec(),
                    rt.word_highlights.as_slice().to_vec(),
                )),
                _ => None,
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(split_highlights, vec![(vec![12..19], vec![12..19])]);

    // 2. set_files followed by set_inline_unit with the SAME unit still computes highlights.
    state.update(cx, |s, cx| {
        s.set_mode(DiffMode::Unified, cx);
        let files = DiffDocumentFile::parse(patch).expect("parse patch");
        s.set_files(files, cx);
        s.set_inline_unit(Some(DiffInlineUnit::Word), cx);
    });
    assert_eq!(
        collect_unified(&state, cx),
        vec![vec![12..19], vec![12..19]]
    );

    // 3. Switching to Character narrows highlights to the changed character only.
    state.update(cx, |s, cx| {
        s.set_inline_unit(Some(DiffInlineUnit::Character), cx);
    });
    assert_eq!(
        collect_unified(&state, cx),
        vec![vec![18..19], vec![18..19]]
    );

    // 4. set_files while in Character mode preserves character-level highlights.
    state.update(cx, |s, cx| {
        let files = DiffDocumentFile::parse(patch).expect("parse patch");
        s.set_files(files, cx);
    });
    assert_eq!(
        collect_unified(&state, cx),
        vec![vec![18..19], vec![18..19]]
    );

    // 5. None clears all highlights; switching back to Word restores them.
    state.update(cx, |s, cx| s.set_inline_unit(None, cx));
    assert_eq!(
        collect_unified(&state, cx),
        vec![Vec::<std::ops::Range<usize>>::new(), Vec::new()]
    );
    state.update(cx, |s, cx| {
        s.set_inline_unit(Some(DiffInlineUnit::Word), cx);
    });
    assert_eq!(
        collect_unified(&state, cx),
        vec![vec![12..19], vec![12..19]]
    );
}

#[gpui_kit::test]
fn inline_word_and_char_highlights_paint_distinct_quads_on_screen(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let patch = "\
diff --git a/sample.rs b/sample.rs
--- a/sample.rs
+++ b/sample.rs
@@ -1,4 +1,4 @@
 fn demo() {
-    let label = foo_bar;
+    let label = foo_baz;
 }
";
    let inline_quad_widths = |cx: &mut VisualTestContext, kind: LineKind| -> Vec<f32> {
        cx.update(|window, cx| {
            let colors = Theme::global(cx).colors;
            let expected = gpui_kit::Background::from(
                crate::row_chrome::word_highlight_bg(kind, &colors).expect("inline bg color"),
            );
            window
                .painted_quads()
                .into_iter()
                .filter(|q| q.background == expected)
                .map(|q| q.bounds.size.width.0)
                .collect()
        })
    };

    for mode in [DiffMode::Unified, DiffMode::Split] {
        let state = cx.new(|cx| NativeDiffState::from_patch(patch, cx).with_mode(mode));
        let (_, cx) = cx.add_window_view({
            let state = state.clone();
            move |_, _| Host { state }
        });
        for _ in 0..3 {
            draw(cx);
        }

        // 1. Default Word mode paints full-identifier quads on both sides.
        let word_rem = inline_quad_widths(cx, LineKind::Removed);
        let word_add = inline_quad_widths(cx, LineKind::Added);
        assert!(
            !word_rem.is_empty() && !word_add.is_empty(),
            "{mode:?}: Word mode must paint inline quads on both sides (rem={word_rem:?}, add={word_add:?})"
        );
        let word_rem_w = word_rem[0];
        let word_add_w = word_add[0];
        assert!(
            word_rem_w > 20.0 && word_add_w > 20.0,
            "{mode:?}: Word quads must cover foo_bar/foo_baz (rem={word_rem_w}, add={word_add_w})"
        );

        // 2. Switching to Character paints much narrower quads covering only `r`/`z`.
        state.update(cx, |s, cx| {
            s.set_inline_unit(Some(DiffInlineUnit::Character), cx);
        });
        draw(cx);
        draw(cx);
        let char_rem = inline_quad_widths(cx, LineKind::Removed);
        let char_add = inline_quad_widths(cx, LineKind::Added);
        assert!(
            !char_rem.is_empty() && !char_add.is_empty(),
            "{mode:?}: Character mode must paint inline quads on both sides (rem={char_rem:?}, add={char_add:?})"
        );
        assert!(
            char_rem[0] > 0.0 && char_rem[0] < word_rem_w * 0.5,
            "{mode:?}: Character removed quad ({}) should be < half of Word quad ({word_rem_w})",
            char_rem[0]
        );
        assert!(
            char_add[0] > 0.0 && char_add[0] < word_add_w * 0.5,
            "{mode:?}: Character added quad ({}) should be < half of Word quad ({word_add_w})",
            char_add[0]
        );

        // 3. WholeLines (`None`) paints zero inline quads.
        state.update(cx, |s, cx| {
            s.set_inline_unit(None, cx);
        });
        draw(cx);
        draw(cx);
        assert!(
            inline_quad_widths(cx, LineKind::Removed).is_empty(),
            "{mode:?}: WholeLines must paint zero removed inline quads"
        );
        assert!(
            inline_quad_widths(cx, LineKind::Added).is_empty(),
            "{mode:?}: WholeLines must paint zero added inline quads"
        );

        // 4. Switching back to Word restores the original Word-width quads.
        state.update(cx, |s, cx| {
            s.set_inline_unit(Some(DiffInlineUnit::Word), cx);
        });
        draw(cx);
        draw(cx);
        let back_rem = inline_quad_widths(cx, LineKind::Removed);
        let back_add = inline_quad_widths(cx, LineKind::Added);
        assert!(
            !back_rem.is_empty() && (back_rem[0] - word_rem_w).abs() < 1.0,
            "{mode:?}: Word removed quad should restore to {word_rem_w}, got {back_rem:?}"
        );
        assert!(
            !back_add.is_empty() && (back_add[0] - word_add_w).abs() < 1.0,
            "{mode:?}: Word added quad should restore to {word_add_w}, got {back_add:?}"
        );
    }
}

#[gpui_kit::test]
fn scroll_to_file_brings_target_file_to_viewport_top(cx: &mut TestAppContext) {
    struct TallHost {
        state: Entity<NativeDiffState>,
    }

    impl Render for TallHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(640.0))
                .h(px(260.0))
                .child(NativeDiff::new(&self.state))
        }
    }

    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let make_patch = |name: &str, lines: usize| {
        let mut p = format!(
            "diff --git a/{name} b/{name}\n--- a/{name}\n+++ b/{name}\n@@ -1,{lines} +1,{lines} @@\n"
        );
        for i in 1..=lines {
            p.push_str(&format!(
                " let {}_{i} = {i};\n",
                name.trim_end_matches(".rs")
            ));
        }
        p
    };
    let patch = format!(
        "{}{}{}",
        make_patch("a.rs", 15),
        make_patch("b.rs", 15),
        make_patch("c.rs", 15),
    );
    let state = cx.new(|cx| NativeDiffState::from_patch(&patch, cx).with_context_lines(None));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| TallHost { state }
    });
    for _ in 0..3 {
        draw(cx);
    }

    let c_header_row = cx.update(|_, cx| {
        state
            .read(cx)
            .projected()
            .file_header_rows
            .iter()
            .find(|(_, p)| p == "c.rs")
            .map(|(ix, _)| *ix)
            .expect("c.rs header row")
    });
    assert!(c_header_row > 0);

    let scrolled = state.update(cx, |s, cx| s.scroll_to_file("c.rs", cx));
    assert!(scrolled);
    for _ in 0..3 {
        draw(cx);
    }
    let top = cx.update(|_, cx| state.read(cx).list_state().logical_scroll_top());
    assert_eq!(
        top.item_ix, c_header_row,
        "scroll_to_file must bring target file header to viewport top"
    );
}

#[gpui_kit::test]
fn scroll_to_file_first_change_centers_deep_hunk_and_clamps_near_top_to_header(
    cx: &mut TestAppContext,
) {
    struct TallHost {
        state: Entity<NativeDiffState>,
    }

    impl Render for TallHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(640.0))
                .h(px(260.0))
                .child(NativeDiff::new(&self.state))
        }
    }

    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });

    // a.rs: context-only (no change) -> falls back to file header.
    let mut patch_a =
        String::from("diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,15 +1,15 @@\n");
    for i in 1..=15 {
        patch_a.push_str(&format!(" let a_{i} = {i};\n"));
    }

    // b.rs: 60 lines with first change deep inside at line 35 -> centered in viewport.
    let mut patch_b =
        String::from("diff --git a/b.rs b/b.rs\n--- a/b.rs\n+++ b/b.rs\n@@ -1,60 +1,60 @@\n");
    for i in 1..=60 {
        if i == 35 {
            patch_b.push_str("-let b_35 = old;\n+let b_35 = new;\n");
        } else {
            patch_b.push_str(&format!(" let b_{i} = {i};\n"));
        }
    }

    // c.rs: first change right at line 2 -> clamped to c.rs header row (never shows b.rs).
    let mut patch_c =
        String::from("diff --git a/c.rs b/c.rs\n--- a/c.rs\n+++ b/c.rs\n@@ -1,20 +1,20 @@\n");
    for i in 1..=20 {
        if i == 2 {
            patch_c.push_str("-let c_2 = old;\n+let c_2 = new;\n");
        } else {
            patch_c.push_str(&format!(" let c_{i} = {i};\n"));
        }
    }

    let patch = format!("{patch_a}{patch_b}{patch_c}");
    let state = cx.new(|cx| NativeDiffState::from_patch(&patch, cx).with_context_lines(None));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| TallHost { state }
    });
    for _ in 0..3 {
        draw(cx);
    }

    let header_of = |cx: &mut gpui_kit::VisualTestContext, name: &str| {
        cx.update(|_, cx| {
            state
                .read(cx)
                .projected()
                .file_header_rows
                .iter()
                .find(|(_, p)| p == name)
                .map(|(ix, _)| *ix)
                .expect("file header row")
        })
    };
    let a_hdr = header_of(cx, "a.rs");
    let b_hdr = header_of(cx, "b.rs");
    let c_hdr = header_of(cx, "c.rs");

    // 1. Deep change in b.rs lands near viewport vertical center and keeps sticky header on b.rs.
    let b_change_row = cx.update(|_, cx| {
        let s = state.read(cx);
        let b_file = s.files().iter().find(|f| f.path == "b.rs").unwrap();
        let pos = crate::first_change_position(std::slice::from_ref(b_file)).unwrap();
        s.projected().row_for_line(&pos).unwrap()
    });
    assert!(state.update(cx, |s, cx| s.scroll_to_file_first_change("b.rs", cx)));
    for _ in 0..3 {
        draw(cx);
    }
    let (b_top, b_bounds, vp_bounds, sticky_b) = cx.update(|_, cx| {
        let s = state.read(cx);
        (
            s.list_state().logical_scroll_top(),
            s.list_state().bounds_for_item(b_change_row),
            s.list_state().viewport_bounds(),
            s.sticky_file(),
        )
    });
    assert!(
        b_top.item_ix > b_hdr,
        "deep first change must scroll past b.rs header"
    );
    assert_eq!(
        sticky_b.as_ref().map(|(_, p)| p.as_str()),
        Some("b.rs"),
        "sticky header must stay on b.rs"
    );
    let b_bounds = b_bounds.expect("b.rs first change row should be visible");
    let row_mid = f32::from(b_bounds.top()) + f32::from(b_bounds.size.height) * 0.5;
    let vp_mid = f32::from(vp_bounds.top()) + f32::from(vp_bounds.size.height) * 0.5;
    assert!(
        (row_mid - vp_mid).abs() <= f32::from(b_bounds.size.height) * 1.5,
        "deep first change should land near viewport center (row_mid={row_mid}, vp_mid={vp_mid})"
    );

    // 2. Near-top change in c.rs clamps to c.rs header so b.rs does not leak above it.
    assert!(state.update(cx, |s, cx| s.scroll_to_file_first_change("c.rs", cx)));
    for _ in 0..3 {
        draw(cx);
    }
    let c_top = cx.update(|_, cx| state.read(cx).list_state().logical_scroll_top());
    assert_eq!(
        c_top.item_ix, c_hdr,
        "near-top first change must clamp to target file header"
    );

    // 3. Unchanged file a.rs falls back to its file header row.
    assert!(state.update(cx, |s, cx| s.scroll_to_file_first_change("a.rs", cx)));
    for _ in 0..3 {
        draw(cx);
    }
    let a_top = cx.update(|_, cx| state.read(cx).list_state().logical_scroll_top());
    assert_eq!(
        a_top.item_ix, a_hdr,
        "unchanged file must fall back to its file header"
    );
}

#[gpui_kit::test]
fn diff_bottom_spacer_matches_code_view_padding_y(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let patch = "\
diff --git a/pad.rs b/pad.rs
--- a/pad.rs
+++ b/pad.rs
@@ -1,3 +1,3 @@
 fn demo() {
-    let a = 1;
+    let a = 2;
 }
";
    let state = cx.new(|cx| NativeDiffState::from_patch(patch, cx));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    for _ in 0..3 {
        draw(cx);
    }

    let (spacer_h, spacer_slots) = cx.update(|_, cx| {
        let s = state.read(cx);
        (s.bottom_spacer_height_px(), s.bottom_spacer_slot_count())
    });
    assert_eq!(spacer_h, CODE_VIEW_PADDING_Y);
    assert_eq!(spacer_slots, 1);
    assert_eq!(
        compute_bottom_spacer_height(px(800.0), px(20.0)),
        CODE_VIEW_PADDING_Y
    );
    assert_eq!(compute_bottom_spacer_rows(px(800.0), px(20.0)), 0);
}

#[gpui_kit::test]
fn append_files_ordered_preserves_selected_file_when_earlier_files_arrive(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let mut patch_z = String::from(
        "diff --git a/z.rs b/z.rs\n--- a/z.rs\n+++ b/z.rs\n@@ -1,15 +1,15 @@\n-let z = 1;\n+let z = 2;\n",
    );
    for i in 2..=15 {
        patch_z.push_str(&format!(" let z_{i} = {i};\n"));
    }
    let patch_a =
        "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1 +1 @@\n-let a = 1;\n+let a = 2;\n";
    let patch_b =
        "diff --git a/b.rs b/b.rs\n--- a/b.rs\n+++ b/b.rs\n@@ -1 +1 @@\n-let b = 1;\n+let b = 2;\n";
    let canonical = vec!["a.rs".to_string(), "b.rs".to_string(), "z.rs".to_string()];

    let state = cx.new(|cx| {
        NativeDiffState::from_patch(&patch_z, cx)
            .with_context_lines(None)
            .with_show_file_headers(true)
    });
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    for _ in 0..2 {
        draw(cx);
    }
    assert_eq!(
        cx.update(|_, cx| state.read(cx).list_state().logical_scroll_top().item_ix),
        0
    );

    let extra = [parse_unified_patch(patch_a), parse_unified_patch(patch_b)].concat();
    state.update(cx, |s, cx| {
        s.append_files_ordered(extra, &canonical, cx);
    });
    for _ in 0..2 {
        draw(cx);
    }

    let (top, z_header_row) = cx.update(|_, cx| {
        let s = state.read(cx);
        let z_row = s
            .projected()
            .file_header_rows
            .iter()
            .find(|(_, p)| p == "z.rs")
            .map(|(ix, _)| *ix)
            .expect("z.rs header row");
        (s.list_state().logical_scroll_top().item_ix, z_row)
    });
    assert!(z_header_row > 0);
    assert_eq!(
        top, z_header_row,
        "arriving earlier files must preserve z.rs header anchor instead of snapping to a.rs"
    );
}

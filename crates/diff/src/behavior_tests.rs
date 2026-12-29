use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use gpui_kit::base::test_support;
use gpui_kit::component::Theme;
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ListOffset, Modifiers, ParentElement as _,
    Render, ScrollDelta, ScrollEvent, Styled as _, TestAppContext, VisualTestContext, Window, div,
    point, px,
};

use crate::highlight::file_line_syntax_spans;
use crate::*;

struct FixedHost {
    state: Entity<NativeDiffState>,
}

impl Render for FixedHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(400.0))
            .h(px(200.0))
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

fn build_single_hunk_60_line_patch() -> String {
    let mut patch = String::from(
        "diff --git a/review.txt b/review.txt\n--- a/review.txt\n+++ b/review.txt\n@@ -1,60 +1,60 @@\n",
    );
    for line in 1..=60 {
        if line == 30 || line == 60 {
            patch.push_str(&format!("-line {line}\n+changed {line}\n"));
        } else {
            patch.push_str(&format!(" line {line}\n"));
        }
    }
    patch
}

fn build_long_changed_patch(lines: usize) -> String {
    let mut patch = format!(
        "diff --git a/long.txt b/long.txt\n--- a/long.txt\n+++ b/long.txt\n@@ -1,{lines} +1,{lines} @@\n"
    );
    for i in 1..=lines {
        patch.push_str(&format!("-old {i}\n"));
    }
    for i in 1..=lines {
        patch.push_str(&format!("+new {i}\n"));
    }
    patch
}

#[gpui_kit::test]
fn split_panes_scroll_horizontally_linked_and_headers_stay_fixed(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let long_left = "left_segment_".repeat(25);
    let long_right = "right_segment_".repeat(25);
    let patch = format!(
        "diff --git a/wide.txt b/wide.txt\n--- a/wide.txt\n+++ b/wide.txt\n@@ -1,2 +1,2 @@\n-{long_left}\n+{long_right}\n shared\n"
    );
    let state = cx.new(|cx| {
        NativeDiffState::from_patch(&patch, cx)
            .with_mode(DiffMode::Split)
            .with_show_file_headers(true)
    });
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| FixedHost { state }
    });
    for _ in 0..3 {
        draw(cx);
    }

    let header_before = cx
        .debug_bounds("file-header")
        .expect("file header rendered");

    // Scroll from left pane -> advances shared linked scroll_x.
    cx.simulate_event(ScrollEvent {
        position: point(px(80.0), px(60.0)),
        delta: ScrollDelta::Pixels(point(px(-140.0), px(0.0))),
        ..Default::default()
    });
    draw(cx);
    let after_left = cx.update(|_, cx| state.read(cx).horizontal_scroll_x());
    assert!(
        after_left > px(0.0),
        "left swipe should scroll linked offset: {after_left:?}"
    );

    // Scroll from right pane -> continues advancing the same shared linked scroll_x.
    cx.simulate_event(ScrollEvent {
        position: point(px(320.0), px(60.0)),
        delta: ScrollDelta::Pixels(point(px(-140.0), px(0.0))),
        ..Default::default()
    });
    draw(cx);
    let after_right = cx.update(|_, cx| state.read(cx).horizontal_scroll_x());
    assert!(
        after_right > after_left,
        "right swipe should advance shared linked offset: {after_left:?} -> {after_right:?}"
    );

    let header_after = cx
        .debug_bounds("file-header")
        .expect("file header rendered");
    assert_eq!(header_before, header_after, "file header stays fixed");

    // Verify Unified mode header also stays fixed under horizontal scroll.
    state.update(cx, |s, cx| s.set_mode(DiffMode::Unified, cx));
    for _ in 0..2 {
        draw(cx);
    }
    let u_header_before = cx
        .debug_bounds("file-header")
        .expect("unified file header rendered");
    cx.simulate_event(ScrollEvent {
        position: point(px(120.0), px(60.0)),
        delta: ScrollDelta::Pixels(point(px(-140.0), px(0.0))),
        ..Default::default()
    });
    draw(cx);
    let u_header_after = cx
        .debug_bounds("file-header")
        .expect("unified file header rendered");
    assert_eq!(u_header_before, u_header_after);
}

#[gpui_kit::test]
fn diagonal_trackpad_scroll_moves_linked_split_panes_on_tall_diff(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let long_left = "left_segment_".repeat(25);
    let long_right = "right_segment_".repeat(25);
    let mut patch = String::from(
        "diff --git a/tall.txt b/tall.txt\n--- a/tall.txt\n+++ b/tall.txt\n@@ -1,80 +1,80 @@\n",
    );
    for i in 1..=80 {
        patch.push_str(&format!("-{long_left}{i}\n+{long_right}{i}\n"));
    }
    let state = cx.new(|cx| NativeDiffState::from_patch(&patch, cx).with_mode(DiffMode::Split));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| FixedHost { state }
    });
    for _ in 0..3 {
        draw(cx);
    }

    // Diagonal trackpad swipe on left pane (both delta.x and delta.y non-zero).
    cx.simulate_event(ScrollEvent {
        position: point(px(80.0), px(80.0)),
        delta: ScrollDelta::Pixels(point(px(-100.0), px(-3.0))),
        ..Default::default()
    });
    draw(cx);
    let after_left = cx.update(|_, cx| state.read(cx).horizontal_scroll_x());
    assert!(
        after_left > px(0.0),
        "linked split should scroll on left diagonal swipe: {after_left:?}"
    );

    // Diagonal trackpad swipe on right pane advances the same shared offset.
    cx.simulate_event(ScrollEvent {
        position: point(px(320.0), px(80.0)),
        delta: ScrollDelta::Pixels(point(px(-100.0), px(-3.0))),
        ..Default::default()
    });
    draw(cx);
    let after_right = cx.update(|_, cx| state.read(cx).horizontal_scroll_x());
    assert!(after_right > after_left);
}

#[gpui_kit::test]
fn wheel_scroll_emits_scrolled_and_top_visible_line_skips_other_side(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let patch = build_long_changed_patch(120);
    let state = cx.new(|cx| NativeDiffState::from_patch(&patch, cx).with_show_file_headers(true));
    let scrolled_count = Rc::new(RefCell::new(0usize));
    let counter = Rc::clone(&scrolled_count);
    let _sub = cx.update(|cx| {
        cx.subscribe(&state, move |_, event, _| {
            if matches!(event, NativeDiffEvent::Scrolled) {
                *counter.borrow_mut() += 1;
            }
        })
    });
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| FixedHost { state }
    });
    for _ in 0..3 {
        draw(cx);
    }

    assert_eq!(
        cx.update(|_, cx| state.read(cx).top_visible_line(DiffSide::Original)),
        Some(DiffLinePosition::new("long.txt", DiffSide::Original, 1))
    );
    assert_eq!(
        cx.update(|_, cx| state.read(cx).top_visible_line(DiffSide::Modified)),
        None
    );

    for _ in 0..10 {
        cx.simulate_event(ScrollEvent {
            position: point(px(100.0), px(100.0)),
            delta: ScrollDelta::Pixels(point(px(0.0), px(-40.0))),
            ..Default::default()
        });
        draw(cx);
    }
    assert!(*scrolled_count.borrow() > 0, "wheel scroll emits Scrolled");
    let top_orig = cx.update(|_, cx| state.read(cx).top_visible_line(DiffSide::Original));
    assert!(top_orig.is_some_and(|p| p.line() > 1));
}

#[gpui_kit::test]
fn both_sides_receive_syntax_highlighting_in_split_mode(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let patch = "\
diff --git a/src/sample.rs b/src/sample.rs
--- a/src/sample.rs
+++ b/src/sample.rs
@@ -1,4 +1,4 @@
 pub fn greet(name: &str) -> usize {
-    let count = 1;
+    let count = 42;
     name.len() + count
 }
";
    let file = DiffDocumentFile::parse(patch)
        .expect("parse rust patch")
        .into_iter()
        .next()
        .expect("file");
    let orig_lines = file.side_source_lines(DiffSide::Original);
    let mod_lines = file.side_source_lines(DiffSide::Modified);
    assert_eq!(orig_lines.len(), 4);
    assert_eq!(mod_lines.len(), 4);

    let hl_theme = cx.update(|cx| Theme::global(cx).highlight_theme.clone());
    let orig_texts: Vec<&str> = orig_lines.iter().map(|(_, t)| *t).collect();
    let mod_texts: Vec<&str> = mod_lines.iter().map(|(_, t)| *t).collect();
    let orig_spans = file_line_syntax_spans(
        "src/sample.rs:original",
        Path::new("src/sample.rs"),
        &orig_texts,
        &hl_theme,
    );
    let mod_spans = file_line_syntax_spans(
        "src/sample.rs:modified",
        Path::new("src/sample.rs"),
        &mod_texts,
        &hl_theme,
    );
    // Both context line 1 (`pub fn greet`) and changed line 2 (`let count`) must highlight on both sides.
    assert!(!orig_spans[0].is_empty(), "original context highlighted");
    assert!(!orig_spans[1].is_empty(), "original removed highlighted");
    assert!(!mod_spans[0].is_empty(), "modified context highlighted");
    assert!(!mod_spans[1].is_empty(), "modified added highlighted");
}

#[gpui_kit::test]
fn cursor_row_has_zero_shift_and_renders_text_caret(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let patch = "\
diff --git a/a.rs b/a.rs
--- a/a.rs
+++ b/a.rs
@@ -1,3 +1,3 @@
 fn alpha() {
-    let old = 1;
+    let new = 2;
 }
";
    for mode in [DiffMode::Unified, DiffMode::Split] {
        let state = cx.new(|cx| NativeDiffState::from_patch(patch, cx).with_mode(mode));
        let (_, cx) = cx.add_window_view({
            let state = state.clone();
            move |_, _| FixedHost { state }
        });
        for _ in 0..3 {
            draw(cx);
        }

        let source_before = find_source_in_row(cx, ("new", 1usize).into());
        cx.simulate_click(
            point(source_before.left() + px(24.0), source_before.center().y),
            Modifiers::default(),
        );
        for _ in 0..2 {
            draw(cx);
        }
        let source_after = find_source_in_row(cx, ("new", 1usize).into());
        assert_eq!(
            source_before.left(),
            source_after.left(),
            "{mode:?}: cursor row must not shift horizontally"
        );
        assert!(
            cx.update(|_, cx| state.read(cx).text_caret().is_some()),
            "{mode:?}: click records text caret"
        );
        // Clearing line selection (as workbench does on line click) must keep text caret visible.
        state.update(cx, |s, cx| s.set_selected_lines(None, cx));
        draw(cx);
        let caret_bounds = cx.debug_bounds("diff-text-caret");
        assert!(
            caret_bounds.is_some(),
            "{mode:?}: text caret bar must remain rendered after clearing selection"
        );
    }
}

#[gpui_kit::test]
fn double_click_word_triple_click_line_cmd_c_and_cmd_a(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let patch = "\
diff --git a/code.rs b/code.rs
--- a/code.rs
+++ b/code.rs
@@ -1,2 +1,2 @@
 alpha_token beta_token
-old_value
+new_value
";
    let state = cx.new(|cx| NativeDiffState::from_patch(patch, cx));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| FixedHost { state }
    });
    for _ in 0..3 {
        draw(cx);
    }

    let src = find_source_in_row(cx, ("new", 0usize).into());
    let word_pt = point(src.left() + px(18.0), src.center().y);
    cx.simulate_event(gpui_kit::MouseDownEvent {
        button: gpui_kit::MouseButton::Left,
        position: word_pt,
        click_count: 2,
        ..Default::default()
    });
    cx.simulate_event(gpui_kit::MouseUpEvent {
        button: gpui_kit::MouseButton::Left,
        position: word_pt,
        click_count: 2,
        ..Default::default()
    });
    draw(cx);
    assert_eq!(
        cx.update(|_, cx| state.read(cx).selected_text()),
        "alpha_token"
    );

    // Cmd+C copies selected word to clipboard.
    cx.simulate_keystrokes("cmd-c");
    draw(cx);
    let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|i| i.text()));
    assert_eq!(copied.as_deref(), Some("alpha_token"));

    // Triple-click selects the entire line.
    cx.simulate_event(gpui_kit::MouseDownEvent {
        button: gpui_kit::MouseButton::Left,
        position: word_pt,
        click_count: 3,
        ..Default::default()
    });
    cx.simulate_event(gpui_kit::MouseUpEvent {
        button: gpui_kit::MouseButton::Left,
        position: word_pt,
        click_count: 3,
        ..Default::default()
    });
    draw(cx);
    assert_eq!(
        cx.update(|_, cx| state.read(cx).selected_text()),
        "alpha_token beta_token"
    );

    // Cmd+A selects all lines on active side.
    cx.simulate_keystrokes("cmd-a");
    draw(cx);
    assert_eq!(
        cx.update(|_, cx| state.read(cx).selected_text()),
        "alpha_token beta_token\nnew_value"
    );
}

#[gpui_kit::test]
fn in_hunk_context_folding_and_unchanged_file_rules(cx: &mut TestAppContext) {
    let patch = build_single_hunk_60_line_patch();
    let state = cx.new(|cx| {
        NativeDiffState::from_patch(&patch, cx)
            .with_mode(DiffMode::Split)
            .with_context_lines(Some(2))
            .with_expansion_lines(5)
    });
    let folds = |s: &NativeDiffState| {
        s.projected()
            .rows
            .iter()
            .filter_map(|r| match r.kind {
                DisplayRowKind::CollapsedContext {
                    hunk_fold: Some(hf),
                    hidden_lines,
                    ..
                } => Some((hf, hidden_lines)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    state.update(cx, |s, cx| {
        let initial = folds(s);
        assert_eq!(initial.len(), 2);
        assert_eq!(initial[0].1, 27);
        assert_eq!(initial[1].1, 25);

        let ((h, fs, tot), _) = initial[1];
        assert!(s.expand_in_hunk_fold(0, h, fs, tot, ExpandDirection::Down(5), cx));
        assert_eq!(folds(s)[1].1, 20);
        assert!(s.expand_in_hunk_fold(0, h, fs, tot, ExpandDirection::Up(5), cx));
        assert_eq!(folds(s)[1].1, 15);

        let ((h0, fs0, tot0), _) = initial[0];
        assert!(s.expand_in_hunk_fold(0, h0, fs0, tot0, ExpandDirection::All, cx));
        assert_eq!(folds(s).len(), 1);

        s.collapse_unchanged(cx);
        assert_eq!(s.context_lines(), Some(2));
        assert_eq!(folds(s).len(), 2);

        s.expand_unchanged(cx);
        assert!(folds(s).is_empty());

        s.set_context_lines(Some(0), cx);
        let code_count = s
            .projected()
            .rows
            .iter()
            .filter(|r| matches!(r.kind, DisplayRowKind::SplitLine { .. }))
            .count();
        assert_eq!(code_count, 2);
    });

    // Unchanged files never fold.
    let unchanged_text: String = (1..=40).map(|i| format!("line {i}\n")).collect();
    let unchanged = cx.new(|cx| {
        NativeDiffState::new(
            DiffDocument::new(vec![DiffDocumentFile::unchanged(
                "notes.txt",
                &unchanged_text,
            )]),
            cx,
        )
        .with_mode(DiffMode::Split)
    });
    cx.update(|cx| {
        let s = unchanged.read(cx);
        assert!(folds(s).is_empty());
        let code_count = s
            .projected()
            .rows
            .iter()
            .filter(|r| matches!(r.kind, DisplayRowKind::SplitLine { .. }))
            .count();
        assert_eq!(code_count, 40);
    });
}

#[gpui_kit::test]
fn reprojection_preserves_scroll_anchor_across_fold_mode_inline_and_collapse(
    cx: &mut TestAppContext,
) {
    let patch = build_single_hunk_60_line_patch();
    let state = cx.new(|cx| {
        NativeDiffState::from_patch(&patch, cx)
            .with_mode(DiffMode::Split)
            .with_context_lines(Some(1))
    });
    state.update(cx, |s, cx| {
        // Scroll to line 29 (just below the top fold).
        let target_line = DiffLinePosition::new("review.txt", DiffSide::Modified, 29);
        let row_before = s.projected().row_for_line(&target_line).expect("line 29");
        s.list_state().scroll_to(ListOffset {
            item_ix: row_before,
            offset_in_item: px(0.0),
        });
        let ((h, fs, tot), _) = s
            .projected()
            .rows
            .iter()
            .find_map(|r| match r.kind {
                DisplayRowKind::CollapsedContext {
                    hunk_fold: Some(hf),
                    ..
                } => Some((hf, ())),
                _ => None,
            })
            .expect("top fold");
        s.expand_in_hunk_fold(0, h, fs, tot, ExpandDirection::All, cx);
        let row_after = s
            .projected()
            .row_for_line(&target_line)
            .expect("line 29 after expand");
        assert!(row_after > row_before);
        assert_eq!(s.list_state().logical_scroll_top().item_ix, row_after);

        // Mode switch keeps anchored line at viewport top.
        s.set_mode(DiffMode::Unified, cx);
        let row_unified = s
            .projected()
            .row_for_line(&target_line)
            .expect("line 29 unified");
        assert_eq!(s.list_state().logical_scroll_top().item_ix, row_unified);

        // Adding/removing inline widget anchors must NOT jump to top.
        let anchor = DiffInlineSlotAnchor::line(
            "card-1",
            DiffLinePosition::new("review.txt", DiffSide::Modified, 30),
        );
        assert!(s.sync_inline_anchors(&[anchor]));
        assert_eq!(s.list_state().logical_scroll_top().item_ix, row_unified);
        assert!(s.sync_inline_anchors(&[]));
        assert_eq!(s.list_state().logical_scroll_top().item_ix, row_unified);

        // Changing presentation options preserves selection and scroll.
        let sel = DiffLineRange::new("review.txt", DiffSide::Modified, 30, 30);
        s.set_selected_lines(Some(sel.clone()), cx);
        let top_before = s.list_state().logical_scroll_top().item_ix;
        s.set_inline_unit(Some(DiffInlineUnit::Character), cx);
        s.set_expansion_lines(5, cx);
        s.set_min_collapsed_lines(3, cx);
        assert_eq!(s.selected_lines(), Some(sel));
        assert_eq!(s.list_state().logical_scroll_top().item_ix, top_before);

        // Out-of-range scroll_to_line leaves fold state untouched.
        s.collapse_unchanged(cx);
        let count = s.projected().rows.len();
        assert!(!s.scroll_to_line(
            DiffLinePosition::new("review.txt", DiffSide::Modified, 9999),
            cx
        ));
        assert_eq!(s.projected().rows.len(), count);

        // In-range folded scroll_to_line expands the fold containing it.
        assert!(s.scroll_to_line(
            DiffLinePosition::new("review.txt", DiffSide::Modified, 15),
            cx
        ));
        assert!(s.projected().rows.len() > count);
    });

    // Collapsing a scrolled multi-file entry jumps to its header row.
    let multi = format!(
        "{}\n{}",
        build_long_changed_patch(40).replace("long.txt", "first.txt"),
        build_long_changed_patch(40).replace("long.txt", "second.txt"),
    );
    let mstate = cx.new(|cx| NativeDiffState::from_patch(&multi, cx));
    mstate.update(cx, |s, cx| {
        assert!(s.scroll_to_line(
            DiffLinePosition::new("first.txt", DiffSide::Modified, 25),
            cx
        ));
        assert!(s.set_file_collapsed("first.txt", true, cx));
        let header_row = s.projected().file_header_rows[0].0;
        assert_eq!(s.list_state().logical_scroll_top().item_ix, header_row);
    });
}

#[gpui_kit::test]
fn hidden_hunk_headers_by_default_and_change_navigation_still_works(cx: &mut TestAppContext) {
    let patch = build_single_hunk_60_line_patch();
    let state = cx.new(|cx| NativeDiffState::from_patch(&patch, cx).with_context_lines(None));
    state.update(cx, |s, cx| {
        assert_eq!(s.hunk_header_mode(), DiffHunkHeaderMode::Hidden);
        assert!(
            !s.projected()
                .rows
                .iter()
                .any(|r| matches!(r.kind, DisplayRowKind::HunkHeader { .. })),
            "raw @@ hunk header rows are hidden by default"
        );
        assert!(
            s.projected().hunk_rows.len() >= 2,
            "change blocks stay indexed for next/prev change navigation"
        );
        let first_change = s.projected().hunk_rows[0].0;
        let second_change = s.projected().hunk_rows[1].0;
        assert!(second_change > first_change);
        s.next_change(cx);
        assert!(s.list_state().logical_scroll_top().item_ix <= first_change);
    });
}

#[gpui_kit::test]
fn next_and_previous_change_step_through_visible_and_offscreen_hunks(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    // 1. Multiple change blocks all visible inside one viewport advance cursor & wrap cleanly.
    let compact_patch = "\
diff --git a/compact.rs b/compact.rs
--- a/compact.rs
+++ b/compact.rs
@@ -1,9 +1,9 @@
-let a = 1;
+let a = 10;
 let k1 = 1;
 let k2 = 2;
-let b = 2;
+let b = 20;
 let k3 = 3;
 let k4 = 4;
-let c = 3;
+let c = 30;
";
    let state =
        cx.new(|cx| NativeDiffState::from_patch(compact_patch, cx).with_context_lines(None));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| FixedHost { state }
    });
    for _ in 0..3 {
        draw(cx);
    }
    let hunk_rows = cx.update(|_, cx| state.read(cx).projected().hunk_rows.clone());
    assert_eq!(hunk_rows.len(), 3);
    let mut visited = Vec::new();
    for _ in 0..4 {
        state.update(cx, |s, cx| {
            assert!(s.scroll_to_hunk(true, cx));
        });
        draw(cx);
        let cur_line = cx.update(|_, cx| state.read(cx).cursor().map(|p| p.line()));
        visited.push(cur_line);
    }
    // Hunk 0 sits at row 0 (= viewport top), so the first Next jumps to hunk 1 (line 4),
    // then hunk 2 (line 7), wraps to hunk 0 (line 1), and advances again to hunk 1 (line 4).
    assert_eq!(visited, vec![Some(4), Some(7), Some(1), Some(4)]);
    state.update(cx, |s, cx| {
        assert!(s.scroll_to_hunk(false, cx));
    });
    draw(cx);
    assert_eq!(
        cx.update(|_, cx| state.read(cx).cursor().map(|p| p.line())),
        Some(1)
    );
    state.update(cx, |s, cx| {
        assert!(s.scroll_to_hunk(false, cx));
    });
    draw(cx);
    assert_eq!(
        cx.update(|_, cx| state.read(cx).cursor().map(|p| p.line())),
        Some(7)
    );

    // 2. Off-screen hunks scroll the viewport forward and backward cleanly.
    let mut tall = String::from(
        "diff --git a/tall.rs b/tall.rs\n--- a/tall.rs\n+++ a/tall.rs\n@@ -1,100 +1,100 @@\n",
    );
    for i in 1..=100 {
        if i == 5 || i == 45 || i == 85 {
            tall.push_str(&format!("-let v{i} = 1;\n+let v{i} = 2;\n"));
        } else {
            tall.push_str(&format!(" let v{i} = {i};\n"));
        }
    }
    let tall_state = cx.new(|cx| NativeDiffState::from_patch(&tall, cx).with_context_lines(None));
    let (_, cx) = cx.add_window_view({
        let state = tall_state.clone();
        move |_, _| FixedHost { state }
    });
    for _ in 0..3 {
        draw(cx);
    }
    let tall_hunks = cx.update(|_, cx| tall_state.read(cx).projected().hunk_rows.clone());
    assert_eq!(tall_hunks.len(), 3);
    tall_state.update(cx, |s, cx| assert!(s.scroll_to_hunk(true, cx)));
    draw(cx);
    let top_1 = cx.update(|_, cx| {
        tall_state
            .read(cx)
            .list_state()
            .logical_scroll_top()
            .item_ix
    });
    tall_state.update(cx, |s, cx| assert!(s.scroll_to_hunk(true, cx)));
    draw(cx);
    let top_2 = cx.update(|_, cx| {
        tall_state
            .read(cx)
            .list_state()
            .logical_scroll_top()
            .item_ix
    });
    tall_state.update(cx, |s, cx| assert!(s.scroll_to_hunk(true, cx)));
    draw(cx);
    let top_3 = cx.update(|_, cx| {
        tall_state
            .read(cx)
            .list_state()
            .logical_scroll_top()
            .item_ix
    });
    assert!(
        top_2 > top_1 && top_3 > top_2,
        "{top_1} < {top_2} < {top_3}"
    );
    tall_state.update(cx, |s, cx| assert!(s.scroll_to_hunk(false, cx)));
    draw(cx);
    let top_back = cx.update(|_, cx| {
        tall_state
            .read(cx)
            .list_state()
            .logical_scroll_top()
            .item_ix
    });
    assert_eq!(top_back, top_2);
}

#[gpui_kit::test]
fn split_center_seam_spans_full_viewport_height(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let patch = "\
diff --git a/short.rs b/short.rs
--- a/short.rs
+++ b/short.rs
@@ -1,2 +1,2 @@
-let a = 1;
+let a = 2;
 let b = 3;
";
    let state = cx.new(|cx| NativeDiffState::from_patch(patch, cx).with_mode(DiffMode::Split));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| FixedHost { state }
    });
    for _ in 0..3 {
        draw(cx);
    }
    let seam = cx
        .debug_bounds("diff-split-seam")
        .expect("split center seam rendered");
    assert!(
        seam.size.height >= px(190.0),
        "split seam must span full viewport height even on short files: {seam:?}"
    );
}

#[gpui_kit::test]
fn compact_dynamic_gutter_width_scales_with_line_digits(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let short_patch = "\
diff --git a/small.rs b/small.rs
--- a/small.rs
+++ b/small.rs
@@ -1,1 +1,1 @@
-let a = 1;
+let a = 2;
";
    let big_patch = "\
diff --git a/big.rs b/big.rs
--- a/big.rs
+++ b/big.rs
@@ -10000,1 +10000,1 @@
-let a = 1;
+let a = 2;
";
    let small = cx.new(|cx| NativeDiffState::from_patch(short_patch, cx));
    let (_, cx_small) = cx.add_window_view({
        let state = small.clone();
        move |_, _| FixedHost { state }
    });
    for _ in 0..3 {
        draw(cx_small);
    }
    let small_left = find_source_in_row(cx_small, ("new", 0usize).into()).left();

    let big = cx.new(|cx| NativeDiffState::from_patch(big_patch, cx));
    let (_, cx_big) = cx.add_window_view({
        let state = big.clone();
        move |_, _| FixedHost { state }
    });
    for _ in 0..3 {
        draw(cx_big);
    }
    let big_left = find_source_in_row(cx_big, ("new", 9999usize).into()).left();
    assert!(
        big_left > small_left + px(20.0),
        "5-digit gutter ({big_left:?}) should be wider than 2-digit compact gutter ({small_left:?})"
    );
}

#[gpui_kit::test]
fn split_inline_annotations_align_to_owning_side(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let patch = "\
diff --git a/review.rs b/review.rs
--- a/review.rs
+++ b/review.rs
@@ -1,2 +1,2 @@
-let old_val = 1;
+let new_val = 2;
 let stay = 3;
";
    let overlay = DiffOverlayLayer::empty().with_inline_widgets(
        vec![
            DiffInlineSlotAnchor::file_top("top-note", "review.rs"),
            DiffInlineSlotAnchor::line(
                "orig-note",
                DiffLinePosition::new("review.rs", DiffSide::Original, 1),
            ),
            DiffInlineSlotAnchor::line(
                "mod-note",
                DiffLinePosition::new("review.rs", DiffSide::Modified, 1),
            ),
        ],
        Rc::new(|anchor, _, _| {
            Some(
                div()
                    .child(format!("note:{}", anchor.id()))
                    .into_any_element(),
            )
        }),
    );
    struct WideHost {
        state: Entity<NativeDiffState>,
        overlay: DiffOverlayLayer,
    }
    impl Render for WideHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(900.0)).h(px(300.0)).child(
                NativeDiff::new(&self.state)
                    .overlay(Some(self.overlay.clone()))
                    .inline_slot_layout(InlineSlotLayout::SideAligned),
            )
        }
    }
    let state = cx.new(|cx| NativeDiffState::from_patch(patch, cx).with_mode(DiffMode::Split));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| WideHost { state, overlay }
    });
    for _ in 0..3 {
        draw(cx);
    }
    let seam_x = cx
        .debug_bounds("diff-split-seam")
        .expect("split seam")
        .left();
    let full = cx
        .debug_bounds("diff-inline-slot-full")
        .expect("file top note full width");
    let orig = cx
        .debug_bounds("diff-inline-slot-original")
        .expect("original side note");
    let modi = cx
        .debug_bounds("diff-inline-slot-modified")
        .expect("modified side note");

    assert!(full.size.width >= px(850.0));
    assert!(
        orig.right() <= seam_x + px(2.0),
        "original note {orig:?} must stay left of seam {seam_x:?}"
    );
    assert!(
        modi.left() >= seam_x,
        "modified note {modi:?} must start right of seam {seam_x:?}"
    );
}

#[gpui_kit::test]
fn append_files_preserves_mode_and_computes_inline_highlights(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let patch_a = "\
diff --git a/a.rs b/a.rs
--- a/a.rs
+++ b/a.rs
@@ -1 +1 @@
-let foo = old_val;
+let foo = new_val;
";
    let patch_b = "\
diff --git a/b.rs b/b.rs
--- a/b.rs
+++ b/b.rs
@@ -1 +1 @@
-let bar = alpha_one;
+let bar = alpha_two;
";
    let state = cx.new(|cx| NativeDiffState::from_patch(patch_a, cx).with_mode(DiffMode::Split));
    let extra_files = crate::parse_unified_patch(patch_b);
    cx.update(|cx| {
        state.update(cx, |s, cx| {
            s.set_inline_unit(Some(DiffInlineUnit::Character), cx);
            s.append_files(extra_files, cx);
        });
    });
    let (mode, inline_unit, file_paths, b_has_inline) = state.read_with(cx, |s, _| {
        let paths: Vec<String> = s.files().iter().map(|f| f.path.clone()).collect();
        let has_inline = s.files()[1]
            .hunks
            .iter()
            .any(|h| h.lines.iter().any(|l| !l.word_highlights.is_empty()));
        (s.mode(), s.inline_unit(), paths, has_inline)
    });
    assert_eq!(mode, DiffMode::Split);
    assert_eq!(inline_unit, Some(DiffInlineUnit::Character));
    assert_eq!(file_paths, vec!["a.rs", "b.rs"]);
    assert!(
        b_has_inline,
        "appended file should have inline highlights computed"
    );
}

#[gpui_kit::test]
fn append_files_ordered_enables_headers_and_respects_canonical_order(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let patch_z = "\
diff --git a/z.rs b/z.rs
--- a/z.rs
+++ b/z.rs
@@ -1 +1 @@
-let z = 1;
+let z = 2;
";
    let patch_a = "\
diff --git a/src/a.rs b/src/a.rs
--- a/src/a.rs
+++ b/src/a.rs
@@ -1 +1 @@
-let a = 1;
+let a = 2;
";
    let patch_m = "\
diff --git a/m.rs b/m.rs
--- a/m.rs
+++ b/m.rs
@@ -1 +1 @@
-let m = 1;
+let m = 2;
";
    let canonical = vec![
        "src/a.rs".to_string(),
        "m.rs".to_string(),
        "z.rs".to_string(),
    ];
    let state = cx.new(|cx| NativeDiffState::from_patch(patch_z, cx).with_show_file_headers(false));
    assert!(!state.read_with(cx, |s, _| s.show_file_headers()));

    let extra = [
        crate::parse_unified_patch(patch_m),
        crate::parse_unified_patch(patch_a),
    ]
    .concat();
    cx.update(|cx| {
        state.update(cx, |s, cx| {
            s.append_files_ordered(extra, &canonical, cx);
        });
    });

    let (headers, paths) = state.read_with(cx, |s, _| {
        let paths: Vec<String> = s.files().iter().map(|f| f.path.clone()).collect();
        (s.show_file_headers(), paths)
    });
    assert!(headers, "appending past 1 file must enable file headers");
    assert_eq!(paths, canonical);
}

#[gpui_kit::test]
fn native_diff_view_scales_row_height_with_window_rem_size(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let patch = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1 +1 @@\n-old\n+new\n";
    let state = cx.new(|cx| NativeDiffState::from_patch(patch, cx));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| FixedHost { state }
    });
    cx.update(|window, cx| {
        window.set_rem_size(px(16.0));
        window.draw(cx).clear(cx);
    });
    let base_h = state.read_with(cx, |s, _| s.estimated_row_height());

    cx.update(|window, cx| {
        window.set_rem_size(px(20.0));
        window.draw(cx).clear(cx);
    });
    let zoomed_h = state.read_with(cx, |s, _| s.estimated_row_height());

    assert!(
        zoomed_h > base_h,
        "expected diff row height to scale with rem_size: {base_h:?} -> {zoomed_h:?}"
    );
}

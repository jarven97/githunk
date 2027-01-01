use super::*;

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

#[gpui_kit::test]
fn viewport_anchor_preserves_line_and_offset_across_single_and_multi_file_views(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let mut patch_a =
        String::from("diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ a/a.rs\n@@ -1,40 +1,40 @@\n");
    for i in 1..=40 {
        patch_a.push_str(&format!(" let a_{i} = {i};\n"));
    }
    let mut patch_b =
        String::from("diff --git a/b.rs b/b.rs\n--- a/b.rs\n+++ a/b.rs\n@@ -1,60 +1,60 @@\n");
    for i in 1..=60 {
        patch_b.push_str(&format!(" let b_{i} = {i};\n"));
    }

    // 1. Single-file view on b.rs scrolled to line 25 with a sub-row pixel offset.
    let single = cx.new(|cx| {
        NativeDiffState::from_patch(&patch_b, cx)
            .with_context_lines(None)
            .with_show_file_headers(false)
    });
    let (_, cx_single) = cx.add_window_view({
        let state = single.clone();
        move |_, _| FixedHost { state }
    });
    for _ in 0..2 {
        draw(cx_single);
    }
    single.update(cx_single, |s, cx| {
        s.list_state().scroll_to(gpui_kit::ListOffset {
            item_ix: 24,
            offset_in_item: px(6.0),
        });
        cx.notify();
    });
    draw(cx_single);
    let anchor_to_multi = single.read_with(cx_single, |s, _| s.capture_viewport_anchor());
    assert_eq!(anchor_to_multi.file_path(), Some("b.rs"));

    // 2. Multi-file view containing a.rs + b.rs restores exact line & sub-row offset in b.rs.
    let combined = format!("{patch_a}{patch_b}");
    let multi = cx.new(|cx| {
        NativeDiffState::from_patch(&combined, cx)
            .with_context_lines(None)
            .with_show_file_headers(true)
    });
    let (_, cx_multi) = cx.add_window_view({
        let state = multi.clone();
        move |_, _| FixedHost { state }
    });
    for _ in 0..2 {
        draw(cx_multi);
    }
    let restored_multi = multi.update(cx_multi, |s, cx| {
        s.restore_viewport_anchor(&anchor_to_multi, cx)
    });
    assert!(
        restored_multi,
        "multi-file view must restore single-file anchor"
    );
    draw(cx_multi);
    let multi_top = multi.read_with(cx_multi, |s, _| s.list_state().logical_scroll_top());
    let multi_anchor = multi.read_with(cx_multi, |s, _| s.capture_viewport_anchor());
    assert_eq!(multi_anchor.file_path(), Some("b.rs"));
    assert!(
        multi_top.item_ix > 40,
        "b.rs row in multi-file view must be positioned after a.rs: {multi_top:?}"
    );
    assert!(
        (multi_top.offset_in_item - px(6.0)).abs() <= px(1.0),
        "sub-row pixel offset must be preserved: {multi_top:?}"
    );

    // 3. Restoring multi-file anchor back to single-file view lands on the exact original row.
    let single_back = cx.new(|cx| {
        NativeDiffState::from_patch(&patch_b, cx)
            .with_context_lines(None)
            .with_show_file_headers(false)
    });
    let (_, cx_back) = cx.add_window_view({
        let state = single_back.clone();
        move |_, _| FixedHost { state }
    });
    for _ in 0..2 {
        draw(cx_back);
    }
    let restored_single = single_back.update(cx_back, |s, cx| {
        s.restore_viewport_anchor(&multi_anchor, cx)
    });
    assert!(
        restored_single,
        "single-file view must restore multi-file anchor"
    );
    draw(cx_back);
    let back_top = single_back.read_with(cx_back, |s, _| s.list_state().logical_scroll_top());
    assert_eq!(back_top.item_ix, 24);
    assert!((back_top.offset_in_item - px(6.0)).abs() <= px(1.0));
}

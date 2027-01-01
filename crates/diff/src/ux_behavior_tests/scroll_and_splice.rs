use super::*;

#[gpui_kit::test]
fn scroll_to_line_if_needed_skips_scroll_for_visible_match_and_scrolls_when_offscreen(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let mut patch = String::from(
        "diff --git a/search.rs b/search.rs\n--- a/search.rs\n+++ b/search.rs\n@@ -1,100 +1,100 @@\n",
    );
    for i in 1..=100 {
        if matches!(i, 3 | 6 | 75 | 78) {
            patch.push_str(&format!("+let needle_{i} = {i};\n"));
        } else {
            patch.push_str(&format!(" let line_{i} = {i};\n"));
        }
    }
    let state = cx.new(|cx| NativeDiffState::from_patch(&patch, cx).with_context_lines(None));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    for _ in 0..3 {
        draw(cx);
    }

    let pos = |line: usize| DiffLinePosition::new("search.rs", DiffSide::Modified, line);
    cx.update(|_, cx| {
        let s = state.read(cx);
        assert!(s.is_line_visible(&pos(3)));
        assert!(s.is_line_visible(&pos(6)));
        assert!(!s.is_line_visible(&pos(75)));
        assert!(!s.is_line_visible(&pos(78)));
    });

    // Visible match does not scroll.
    assert!(state.update(cx, |s, cx| s.scroll_to_line_if_needed(pos(6), cx)));
    draw(cx);
    assert_eq!(
        cx.update(|_, cx| state.read(cx).list_state().logical_scroll_top()),
        gpui_kit::ListOffset {
            item_ix: 0,
            offset_in_item: px(0.0),
        }
    );

    // Off-screen match scrolls into view with surrounding context.
    assert!(state.update(cx, |s, cx| s.scroll_to_line_if_needed(pos(75), cx)));
    for _ in 0..2 {
        draw(cx);
    }
    let offset_after_75 = cx.update(|_, cx| {
        let s = state.read(cx);
        assert!(s.is_line_visible(&pos(75)));
        let top = s.list_state().logical_scroll_top();
        assert!(top.item_ix > 0);
        top
    });

    // Nearby visible match does not scroll.
    assert!(state.update(cx, |s, cx| s.scroll_to_line_if_needed(pos(78), cx)));
    draw(cx);
    assert_eq!(
        cx.update(|_, cx| state.read(cx).list_state().logical_scroll_top()),
        offset_after_75
    );

    // Match above viewport scrolls back up into view.
    assert!(state.update(cx, |s, cx| s.scroll_to_line_if_needed(pos(3), cx)));
    for _ in 0..2 {
        draw(cx);
    }
    cx.update(|_, cx| {
        let s = state.read(cx);
        assert!(s.is_line_visible(&pos(3)));
        assert!(s.list_state().logical_scroll_top().item_ix < offset_after_75.item_ix);
    });
}

#[gpui_kit::test]
fn is_line_visible_excludes_row_behind_sticky_header(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let mut patch = String::from(
        "diff --git a/one.rs b/one.rs\n--- a/one.rs\n+++ a/one.rs\n@@ -1,40 +1,40 @@\n",
    );
    for i in 1..=40 {
        patch.push_str(&format!(" let one_{i} = {i};\n"));
    }
    patch.push_str(
        "diff --git a/two.rs b/two.rs\n--- a/two.rs\n+++ a/two.rs\n@@ -1 +1 @@\n-old\n+new\n",
    );
    let state = cx.new(|cx| NativeDiffState::from_patch(&patch, cx).with_context_lines(None));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    for _ in 0..3 {
        draw(cx);
    }

    let covered = DiffLinePosition::new("one.rs", DiffSide::Modified, 10);
    assert!(state.update(cx, |s, cx| s.scroll_to_line(covered.clone(), cx)));
    for _ in 0..2 {
        draw(cx);
    }
    cx.update(|_, cx| {
        let s = state.read(cx);
        assert!(s.sticky_file().is_some());
        assert!(
            !s.is_line_visible(&covered),
            "row at viewport top behind sticky file header must not count as visible"
        );
    });
    assert!(state.update(cx, |s, cx| s.scroll_to_line_if_needed(covered.clone(), cx)));
    for _ in 0..2 {
        draw(cx);
    }
    cx.update(|_, cx| {
        assert!(state.read(cx).is_line_visible(&covered));
    });
}

#[gpui_kit::test]
fn scroll_to_row_centered_aligns_diff_hunk_with_overview_marker_and_thumb_center(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let mut patch = String::from(
        "diff --git a/center.rs b/center.rs\n--- a/center.rs\n+++ a/center.rs\n@@ -1,200 +1,200 @@\n",
    );
    for i in 1..=200 {
        if i == 106 {
            patch.push_str("-let old_106 = 0;\n+let new_106 = 1;\n");
        } else {
            patch.push_str(&format!(" let line_{i} = {i};\n"));
        }
    }
    let state = cx.new(|cx| NativeDiffState::from_patch(&patch, cx).with_context_lines(None));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    for _ in 0..3 {
        draw(cx);
    }

    let marker_row = cx.update(|_, cx| {
        let s = state.read(cx);
        let m = s
            .projected()
            .overview_markers
            .first()
            .expect("single changed marker");
        (m.start_row + m.end_row.saturating_sub(1)) / 2
    });
    assert!(state.update(cx, |s, cx| s.scroll_to_row_centered(marker_row, None, cx)));
    for _ in 0..2 {
        draw(cx);
    }

    cx.update(|_, cx| {
        let s = state.read(cx);
        let vp = s.list_state().viewport_bounds();
        let row_bounds = s
            .list_state()
            .bounds_for_item(marker_row)
            .expect("centered row must be visible");
        let row_mid = f32::from(row_bounds.center().y - vp.top());
        let vp_mid = f32::from(vp.size.height) * 0.5;
        assert!(
            (row_mid - vp_mid).abs() <= f32::from(s.estimated_row_height()) * 0.6,
            "scroll_to_row_centered must place diff hunk at viewport center (row_mid={row_mid}, vp_mid={vp_mid})"
        );

        let max_y = s.list_state().max_offset_for_scrollbar().y;
        let scroll_y = -f32::from(s.list_state().scroll_px_offset_for_scrollbar().y);
        let track_h = f32::from(vp.size.height);
        let content_h = track_h + f32::from(max_y);
        let logical_thumb = ((track_h / content_h) * track_h).max(48.0).min(track_h);
        let thumb_center =
            logical_thumb * 0.5 + (scroll_y / f32::from(max_y)).clamp(0.0, 1.0) * (track_h - logical_thumb);

        let m = &s.projected().overview_markers[0];
        let bottom_spacer_rows =
            f32::from(s.bottom_spacer_height_px()) / f32::from(s.estimated_row_height()).max(1.0);
        let (m_top, m_bottom) = crate::overview::compute_overview_marker_track_range(
            m.start_row,
            m.end_row,
            m.file_headers_before,
            crate::overview::OverviewMarkerLayout {
                total_rows: s.projected().overview_total_rows,
                total_file_headers: s.projected().overview_total_file_headers,
                row_height: s.estimated_row_height(),
                file_header_height: crate::viewport::FILE_HEADER_ROW_HEIGHT,
                bottom_spacer_rows,
            },
            vp.size.height,
            max_y,
            vp.size.height,
        );
        let marker_center = (m_top + m_bottom) * 0.5;
        assert!(
            (marker_center - thumb_center).abs() <= 2.5,
            "overview marker center ({marker_center}) must align with scrollbar thumb center ({thumb_center})"
        );
    });
}

#[gpui_kit::test]
fn replace_files_preserving_scroll_keeps_position_and_content_equality_ignores_ui_flags(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let mut patch =
        String::from("diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ a/a.rs\n@@ -1,50 +1,50 @@\n");
    for i in 1..=50 {
        patch.push_str(&format!(" let a_{i} = {i};\n"));
    }
    patch.push_str("diff --git a/b.rs b/b.rs\n--- a/b.rs\n+++ a/b.rs\n@@ -1,30 +1,30 @@\n");
    for i in 1..=30 {
        patch.push_str(&format!(" let b_{i} = {i};\n"));
    }

    let files_a = crate::DiffDocumentFile::parse(&patch).unwrap();
    let mut files_b = crate::DiffDocumentFile::parse(&patch).unwrap();
    files_b[0].viewed = true;
    files_b[1].collapsed = true;
    assert!(
        files_a[0].has_same_diff_content(&files_b[0])
            && files_a[1].has_same_diff_content(&files_b[1]),
        "content equality must ignore viewed/collapsed UI flags"
    );
    files_b[0].hunks[0].lines[5].text = std::sync::Arc::from("let a_6 = 999;");
    assert!(
        !files_a[0].has_same_diff_content(&files_b[0]),
        "content equality must detect changed diff lines"
    );

    let state = cx.new(|cx| NativeDiffState::from_patch(&patch, cx).with_context_lines(None));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    for _ in 0..3 {
        draw(cx);
    }

    // Scroll deep into b.rs and mark a.rs as viewed + collapsed.
    let target = DiffLinePosition::new("b.rs", DiffSide::Modified, 15);
    assert!(state.update(cx, |s, cx| {
        s.toggle_file_viewed("a.rs", cx);
        s.scroll_to_line(target.clone(), cx)
    }));
    for _ in 0..2 {
        draw(cx);
    }
    let before_top = cx.update(|_, cx| state.read(cx).list_state().logical_scroll_top().item_ix);
    assert!(before_top > 5, "should be scrolled past top");

    // In-place refresh with modified content must preserve scroll position and viewed flag.
    let mut updated_files = crate::DiffDocumentFile::parse(&patch).unwrap();
    updated_files[0].hunks[0].lines[2].text = std::sync::Arc::from("let a_3 = 300;");
    state.update(cx, |s, cx| {
        s.replace_files_preserving_scroll_with_options(
            updated_files,
            DiffMode::Unified,
            None,
            None,
            true,
            cx,
        );
    });
    for _ in 0..2 {
        draw(cx);
    }
    cx.update(|_, cx| {
        let s = state.read(cx);
        let after_top = s.list_state().logical_scroll_top().item_ix;
        assert_eq!(
            after_top, before_top,
            "in-place refresh must preserve scroll position instead of jumping to top"
        );
        assert!(
            s.files()[0].viewed,
            "in-place refresh must preserve per-file viewed state"
        );
    });
}

#[gpui_kit::test]
fn replace_files_preserving_scroll_splices_without_wiping_untouched_selection_or_drifting_scroll(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let build_patch = |a_lines: usize, c_text: &str| {
        let mut patch = format!(
            "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ a/a.rs\n@@ -1,{a_lines} +1,{a_lines} @@\n"
        );
        for i in 1..=a_lines {
            patch.push_str(&format!(" let a_{i} = {i};\n"));
        }
        patch.push_str("diff --git a/b.rs b/b.rs\n--- a/b.rs\n+++ a/b.rs\n@@ -1,40 +1,40 @@\n");
        for i in 1..=40 {
            patch.push_str(&format!(" let b_{i} = {i};\n"));
        }
        patch.push_str(&format!(
            "diff --git a/c.rs b/c.rs\n--- a/c.rs\n+++ a/c.rs\n@@ -1,10 +1,10 @@\n-{c_text}_old\n+{c_text}_new\n"
        ));
        for i in 2..=10 {
            patch.push_str(&format!(" let c_{i} = {i};\n"));
        }
        patch
    };

    let initial_patch = build_patch(20, "c_v1");
    let initial_files = crate::DiffDocumentFile::parse(&initial_patch).unwrap();
    let state = cx.new(|cx| {
        let mut s = NativeDiffState::new(Vec::new(), cx);
        s.replace_files_with_options(initial_files, DiffMode::Unified, None, None, true, cx);
        s
    });
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    for _ in 0..3 {
        draw(cx);
    }

    let target = DiffLinePosition::new("b.rs", DiffSide::Modified, 15);
    let sel_range = DiffLineRange::new("b.rs", DiffSide::Modified, 16, 18);
    assert!(state.update(cx, |s, cx| {
        s.set_selected_lines(Some(sel_range.clone()), cx);
        s.scroll_to_line(target.clone(), cx)
    }));
    for _ in 0..2 {
        draw(cx);
    }
    let before_top = cx.update(|_, cx| state.read(cx).list_state().logical_scroll_top());
    assert!(before_top.item_ix > 20, "should be scrolled into b.rs");

    // 1) Editing c.rs strictly below the viewport top must keep scroll top and
    //    untouched selection on b.rs completely intact.
    let edited_below = crate::DiffDocumentFile::parse(&build_patch(20, "c_v2")).unwrap();
    state.update(cx, |s, cx| {
        s.replace_files_preserving_scroll_with_options(
            edited_below,
            DiffMode::Unified,
            None,
            None,
            true,
            cx,
        );
    });
    for _ in 0..2 {
        draw(cx);
    }
    cx.update(|_, cx| {
        let s = state.read(cx);
        let after_below = s.list_state().logical_scroll_top();
        assert_eq!(after_below.item_ix, before_top.item_ix);
        assert!(
            (after_below.offset_in_item - before_top.offset_in_item).abs() <= px(0.5),
            "editing below viewport top must not drift scroll offset"
        );
        assert_eq!(
            s.selected_lines(),
            Some(sel_range.clone()),
            "editing another file must preserve selection on untouched file"
        );
    });

    // 2) Inserting 5 lines into a.rs above the viewport must anchor b.rs line 15
    //    at its shifted row without jumping to top or clearing b.rs selection.
    let edited_above = crate::DiffDocumentFile::parse(&build_patch(25, "c_v2")).unwrap();
    state.update(cx, |s, cx| {
        s.replace_files_preserving_scroll_with_options(
            edited_above,
            DiffMode::Unified,
            None,
            None,
            true,
            cx,
        );
    });
    for _ in 0..2 {
        draw(cx);
    }
    cx.update(|_, cx| {
        let s = state.read(cx);
        let after_above = s.list_state().logical_scroll_top();
        assert_eq!(
            after_above.item_ix,
            before_top.item_ix + 5,
            "inserting 5 rows above viewport should shift anchored scroll top by +5"
        );
        assert!(
            (after_above.offset_in_item - before_top.offset_in_item).abs() <= px(0.5),
            "inserting rows above viewport must preserve sub-row scroll offset"
        );
        assert_eq!(
            s.selected_lines(),
            Some(sel_range),
            "inserting rows in a.rs must preserve selection on untouched b.rs"
        );
    });
}

#[gpui_kit::test]
fn diff_vertical_scroll_reveals_scrollbar_without_hovering_track(cx: &mut TestAppContext) {
    for mode in [
        gpui_kit::component::scroll::ScrollbarMode::Hover,
        gpui_kit::component::scroll::ScrollbarMode::Scrolling,
    ] {
        cx.update(|cx| {
            gpui_kit::init(cx);
            Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
            Theme::set_scrollbar_mode(mode, cx);
        });
        let mut patch = String::from(
            "diff --git a/tall.rs b/tall.rs\n--- a/tall.rs\n+++ b/tall.rs\n@@ -1,120 +1,120 @@\n",
        );
        for i in 1..=120 {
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

        // Before any user scroll, clicking the vertical scrollbar track without hovering
        // must not jump because the overlay scrollbar is hidden.
        let before_initial_click = cx.update(|_, cx| {
            state
                .read(cx)
                .list_state()
                .scroll_px_offset_for_scrollbar()
                .y
        });
        cx.simulate_click(point(px(492.0), px(200.0)), Modifiers::default());
        draw(cx);
        assert_eq!(
            cx.update(|_, cx| state
                .read(cx)
                .list_state()
                .scroll_px_offset_for_scrollbar()
                .y),
            before_initial_click,
            "hidden vertical scrollbar must ignore track clicks before scrolling ({mode:?})"
        );

        // User vertical wheel scroll inside the diff viewport reveals the vertical scrollbar.
        cx.simulate_event(ScrollEvent {
            position: point(px(150.0), px(120.0)),
            delta: ScrollDelta::Pixels(point(px(0.0), px(-60.0))),
            touch_phase: TouchPhase::Moved,
            ..Default::default()
        });
        draw(cx);
        let after_wheel = cx.update(|_, cx| {
            state
                .read(cx)
                .list_state()
                .scroll_px_offset_for_scrollbar()
                .y
        });
        assert!(
            after_wheel < px(0.0),
            "vertical wheel must scroll the diff list ({mode:?})"
        );

        // Clicking the vertical track now jumps directly without hovering it first.
        cx.simulate_click(point(px(492.0), px(200.0)), Modifiers::default());
        draw(cx);
        let after_track_click = cx.update(|_, cx| {
            state
                .read(cx)
                .list_state()
                .scroll_px_offset_for_scrollbar()
                .y
        });
        assert!(
            after_track_click < after_wheel - px(100.0),
            "vertical scrollbar must become visible during scrolling without hovering track ({mode:?}: after_wheel={after_wheel:?}, after_track_click={after_track_click:?})"
        );
    }
}

#[gpui_kit::test]
fn diff_horizontal_scroll_and_shift_wheel_reveal_scrollbar_without_hovering_track(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        Theme::set_scrollbar_mode(gpui_kit::component::scroll::ScrollbarMode::Hover, cx);
    });
    let wide = "very_long_horizontal_segment_".repeat(20);
    let mut patch = String::from(
        "diff --git a/wide.rs b/wide.rs\n--- a/wide.rs\n+++ b/wide.rs\n@@ -1,40 +1,40 @@\n",
    );
    for i in 1..=40 {
        patch.push_str(&format!(" let line_{i} = \"{wide}\";\n"));
    }
    let state = cx.new(|cx| NativeDiffState::from_patch(&patch, cx).with_context_lines(None));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    for _ in 0..3 {
        draw(cx);
    }

    // Hidden horizontal scrollbar ignores direct track click before any scroll.
    cx.simulate_click(point(px(300.0), px(252.0)), Modifiers::default());
    draw(cx);
    assert_eq!(
        cx.update(|_, cx| state.read(cx).horizontal_scroll_x()),
        px(0.0),
        "hidden horizontal scrollbar must ignore track clicks before scrolling"
    );

    // 1. Trackpad horizontal scroll reveals the horizontal scrollbar.
    cx.simulate_event(ScrollEvent {
        position: point(px(150.0), px(120.0)),
        delta: ScrollDelta::Pixels(point(px(-80.0), px(0.0))),
        touch_phase: TouchPhase::Moved,
        ..Default::default()
    });
    draw(cx);
    let after_h_swipe = cx.update(|_, cx| state.read(cx).horizontal_scroll_x());
    assert!(
        after_h_swipe > px(0.0),
        "horizontal swipe must advance horizontal_scroll_x"
    );

    cx.simulate_click(point(px(350.0), px(252.0)), Modifiers::default());
    draw(cx);
    let after_track_click = cx.update(|_, cx| state.read(cx).horizontal_scroll_x());
    assert!(
        after_track_click > after_h_swipe + px(50.0),
        "horizontal scrollbar must become visible during horizontal scrolling without hovering track (after_h_swipe={after_h_swipe:?}, after_track_click={after_track_click:?})"
    );

    // 2. Shift + vertical mouse wheel scrolls horizontally instead of vertically.
    let top_before_shift = cx.update(|_, cx| {
        state
            .read(cx)
            .list_state()
            .scroll_px_offset_for_scrollbar()
            .y
    });
    let x_before_shift = cx.update(|_, cx| state.read(cx).horizontal_scroll_x());
    cx.simulate_event(ScrollEvent {
        position: point(px(150.0), px(120.0)),
        delta: ScrollDelta::Lines(point(0.0, 2.0)),
        modifiers: Modifiers::shift(),
        ..Default::default()
    });
    draw(cx);
    assert_eq!(
        cx.update(|_, cx| state
            .read(cx)
            .list_state()
            .scroll_px_offset_for_scrollbar()
            .y),
        top_before_shift,
        "Shift+Wheel must not scroll vertically"
    );
    assert!(
        cx.update(|_, cx| state.read(cx).horizontal_scroll_x()) < x_before_shift,
        "Shift+Wheel must scroll horizontally"
    );
}

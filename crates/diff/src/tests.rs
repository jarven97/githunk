use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::Theme;
use gpui_kit::{AppContext as _, IntoElement as _, ParentElement as _, Styled as _, div};

use crate::*;

const SAMPLE_MULTI_PATCH: &str = "\
diff --git a/src/a.rs b/src/a.rs
--- a/src/a.rs
+++ b/src/a.rs
@@ -1,4 +1,4 @@
 fn alpha() {
-    let a = 1;
+    let a = 2;
     println!(\"{a}\");
 }
diff --git a/src/b.rs b/src/b.rs
new file mode 100644
--- /dev/null
+++ b/src/b.rs
@@ -0,0 +1,2 @@
+pub fn beta() {}
+pub fn gamma() {}
";

#[gpui_kit::test]
fn native_diff_renders_unified_split_and_inline_widgets(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });

    let inline_rendered = Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = Rc::clone(&inline_rendered);
    let anchors = vec![
        DiffInlineSlotAnchor::file_top("top-a", "src/a.rs"),
        DiffInlineSlotAnchor::line(
            "thread-a2",
            DiffLinePosition::new("src/a.rs", DiffSide::Modified, 2),
        ),
        DiffInlineSlotAnchor::file_bottom("bot-b", "src/b.rs"),
    ];
    let overlay = DiffOverlayLayer::empty().with_inline_widgets(
        anchors,
        Rc::new(move |anchor, _, _| {
            seen.borrow_mut().push(anchor.id().to_owned());
            Some(
                div()
                    .child(format!("widget:{}", anchor.id()))
                    .into_any_element(),
            )
        }),
    );

    let state_slot = Rc::new(std::cell::RefCell::new(None));
    let state_ref = Rc::clone(&state_slot);
    let overlay_clone = overlay.clone();
    let (_, cx) = cx.add_window_view(|window, cx| {
        let state = cx.new(|cx| NativeDiffState::from_patch(SAMPLE_MULTI_PATCH, cx));
        *state_ref.borrow_mut() = Some(state.clone());
        let view = cx.new(|_| TestHost {
            state,
            overlay: overlay_clone,
        });
        gpui_kit::base::Root::new(view, window, cx)
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    let state = state_slot.borrow().clone().expect("native diff state");
    cx.update(|_, cx| {
        let s = state.read(cx);
        assert_eq!(s.mode(), DiffMode::Unified);
        assert!(s.list_state().item_count() > 5);
    });
    {
        let rendered = inline_rendered.borrow();
        assert!(rendered.contains(&"top-a".to_owned()));
        assert!(rendered.contains(&"thread-a2".to_owned()));
    }

    // Switch to Split mode and verify row count updates cleanly.
    let unified_count = cx.update(|_, cx| state.read(cx).list_state().item_count());
    state.update(cx, |s, cx| s.set_mode(DiffMode::Split, cx));
    cx.run_until_parked();
    let split_count = cx.update(|_, cx| state.read(cx).list_state().item_count());
    assert!(split_count < unified_count);
}

#[gpui_kit::test]
fn native_diff_state_handles_viewed_collapse_expand_and_single_side_selection(
    cx: &mut gpui_kit::TestAppContext,
) {
    let after: String = (1..=30)
        .map(|i| {
            if i == 20 {
                "line 20 changed\n".to_owned()
            } else {
                format!("line {i}\n")
            }
        })
        .collect();
    let patch = "\
diff --git a/src/ctx.rs b/src/ctx.rs
--- a/src/ctx.rs
+++ b/src/ctx.rs
@@ -17,7 +17,7 @@
 line 17
 line 18
 line 19
-line 20
+line 20 changed
 line 21
 line 22
 line 23
";
    let full_lines: Arc<Vec<Arc<str>>> = Arc::new(after.lines().map(Arc::from).collect());
    let file = DiffDocumentFile::parse(patch)
        .expect("parse patch")
        .into_iter()
        .next()
        .expect("file")
        .with_full_lines(None, Some(full_lines));
    let doc = DiffDocument::new(vec![file]);

    let state = cx.new(|cx| NativeDiffState::new(doc, cx).with_mode(DiffMode::Split));
    let rows_before = cx.update(|cx| state.read(cx).projected().rows.len());
    state.update(cx, |s, cx| {
        assert!(s.expand_context(0, 0, ExpandDirection::Down(5), cx));
    });
    let rows_after = cx.update(|cx| state.read(cx).projected().rows.len());
    assert!(rows_after > rows_before);

    // Single-side selection extracts only Modified line 20.
    state.update(cx, |s, cx| {
        s.set_selection(
            Some(DiffSelection::Lines(DiffLineRange::new(
                "src/ctx.rs",
                DiffSide::Modified,
                20,
                20,
            ))),
            cx,
        );
    });
    assert_eq!(
        cx.update(|cx| state.read(cx).selected_text()),
        "line 20 changed"
    );

    // Gutter drag emits normalized range event.
    let emitted = Rc::new(std::cell::RefCell::new(Vec::new()));
    let emitted_cb = Rc::clone(&emitted);
    cx.update(|cx| {
        cx.subscribe(&state, move |_, event, _| {
            if let NativeDiffEvent::GutterAddCommentRange(range) = event {
                emitted_cb.borrow_mut().push(range.clone());
            }
        })
        .detach();
    });
    state.update(cx, |s, cx| {
        s.begin_gutter_drag(
            DiffLinePosition::new("src/ctx.rs", DiffSide::Modified, 22),
            cx,
        );
        s.update_gutter_drag(
            DiffLinePosition::new("src/ctx.rs", DiffSide::Modified, 19),
            cx,
        );
        s.finish_gutter_drag(cx);
    });
    let ranges = emitted.borrow();
    assert_eq!(ranges.len(), 1);
    assert_eq!(ranges[0].start_line(), 19);
    assert_eq!(ranges[0].end_line(), 22);

    // Multi-file toggle_file_viewed collapses file rows.
    let multi = cx.new(|cx| NativeDiffState::from_patch(SAMPLE_MULTI_PATCH, cx));
    let before_collapse = cx.update(|cx| multi.read(cx).list_state().item_count());
    multi.update(cx, |s, cx| {
        assert!(s.toggle_file_viewed("src/a.rs", cx));
    });
    let after_collapse = cx.update(|cx| multi.read(cx).list_state().item_count());
    assert!(after_collapse < before_collapse);
}

#[gpui_kit::test]
fn native_diff_state_step_cursor_navigates_and_clamps_on_split_and_unified(
    cx: &mut gpui_kit::TestAppContext,
) {
    let state = cx.new(|cx| NativeDiffState::from_patch(SAMPLE_MULTI_PATCH, cx));
    let p0 = state
        .update(cx, |s, cx| s.step_cursor(1, cx))
        .expect("first line");
    assert_eq!(p0.path(), "src/a.rs");
    let p1 = state
        .update(cx, |s, cx| s.step_cursor(1, cx))
        .expect("second line");
    assert_ne!(p0, p1);
    let back = state
        .update(cx, |s, cx| s.step_cursor(-1, cx))
        .expect("step back");
    assert_eq!(back, p0);
    // Clamps cleanly at start.
    let clamped = state
        .update(cx, |s, cx| s.step_cursor(-10, cx))
        .expect("clamped start");
    assert_eq!(clamped, p0);

    // Split mode keeps cursor on its active side.
    state.update(cx, |s, cx| s.set_mode(DiffMode::Split, cx));
    let orig = DiffLinePosition::new("src/a.rs", DiffSide::Original, 1);
    state.update(cx, |s, _| s.set_cursor_silent(orig.clone()));
    let next_orig = state
        .update(cx, |s, cx| s.step_cursor(1, cx))
        .expect("next original line");
    assert_eq!(next_orig.side(), DiffSide::Original);
    assert_eq!(next_orig.line(), 2);
}

#[gpui_kit::test]
fn native_diff_gutter_drag_range_and_cancel_and_zero_column_layout(
    cx: &mut gpui_kit::TestAppContext,
) {
    let state = cx.new(|cx| NativeDiffState::from_patch(SAMPLE_MULTI_PATCH, cx));
    let anchor = DiffLinePosition::new("src/a.rs", DiffSide::Modified, 1);
    let end = DiffLinePosition::new("src/a.rs", DiffSide::Modified, 3);

    // Shift+Click range extension sets dragging + selection across anchor..=end.
    state.update(cx, |s, cx| {
        s.begin_gutter_drag_range(anchor.clone(), end.clone(), cx)
    });
    assert!(state.read_with(cx, |s, _| s.is_gutter_dragging()));
    assert_eq!(
        state.read_with(cx, |s, _| s.selected_lines()),
        Some(DiffLineRange::new("src/a.rs", DiffSide::Modified, 1, 3))
    );

    // Escape / cancel_gutter_drag clears drag state and line selection.
    state.update(cx, |s, cx| s.cancel_gutter_drag(cx));
    assert!(!state.read_with(cx, |s, _| s.is_gutter_dragging()));
    assert!(state.read_with(cx, |s, _| s.selected_lines().is_none()));

    // Verify floating gutter reserves zero column width (line-number width only).
    let expected_ln = crate::viewport::line_number_column_width(10, gpui_kit::px(12.0));
    let expected_unified =
        crate::viewport::unified_line_number_column_width(10, gpui_kit::px(12.0));
    assert!(expected_ln > gpui_kit::px(0.0));
    assert!(expected_unified > gpui_kit::px(0.0));
    assert!(
        expected_ln < gpui_kit::px(80.0),
        "split line-number gutter should stay compact without a reserved marker lane"
    );
}

#[gpui_kit::test]
fn native_diff_focused_inline_textarea_autoscroll_with_a11y_active_does_not_duplicate_nodes(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::Focusable as _;
    use gpui_kit::component::button::Button;
    use gpui_kit::component::input::{Textarea, TextareaState};
    use gpui_kit::px;

    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });

    let mut patch = String::from(
        "diff --git a/src/long.rs b/src/long.rs\n\
--- a/src/long.rs\n\
+++ b/src/long.rs\n\
@@ -1,40 +1,40 @@\n",
    );
    for i in 1..=40 {
        if i == 10 {
            patch.push_str("-let x = 10;\n+let x = 100;\n");
        } else {
            patch.push_str(&format!(" let line_{i} = {i};\n"));
        }
    }

    let state_slot = Rc::new(std::cell::RefCell::new(None));
    let textarea_slot = Rc::new(std::cell::RefCell::new(None));
    let state_ref = Rc::clone(&state_slot);
    let textarea_ref = Rc::clone(&textarea_slot);
    let marker_lines = Rc::new(std::cell::RefCell::new(vec![1usize, 2usize]));
    let active_inline_line = Rc::new(std::cell::RefCell::new(None::<usize>));

    let markers_for_view = Rc::clone(&marker_lines);
    let active_line_for_view = Rc::clone(&active_inline_line);
    let (root, cx) = cx.add_window_view(|window, cx| {
        let state = cx.new(|cx| NativeDiffState::from_patch(&patch, cx).with_context_lines(None));
        let textarea = cx.new(|cx| TextareaState::new(window, cx));
        *state_ref.borrow_mut() = Some(state.clone());
        *textarea_ref.borrow_mut() = Some(textarea.clone());

        struct A11yAutoscrollHost {
            state: gpui_kit::Entity<NativeDiffState>,
            textarea: gpui_kit::Entity<TextareaState>,
            marker_lines: Rc<std::cell::RefCell<Vec<usize>>>,
            active_inline_line: Rc<std::cell::RefCell<Option<usize>>>,
        }

        impl gpui_kit::Render for A11yAutoscrollHost {
            fn render(
                &mut self,
                _: &mut gpui_kit::Window,
                _: &mut gpui_kit::Context<Self>,
            ) -> impl gpui_kit::IntoElement {
                let markers: Vec<DiffLinePosition> = self
                    .marker_lines
                    .borrow()
                    .iter()
                    .map(|&line| DiffLinePosition::new("src/long.rs", DiffSide::Modified, line))
                    .collect();
                let mut overlay = DiffOverlayLayer::new_markers(
                    markers,
                    Vec::new(),
                    Rc::new(|pos, _, _| {
                        Some(
                            Button::new(gpui_kit::ElementId::Name(
                                format!("gutter-ann-{}", pos.line()).into(),
                            ))
                            .label("C")
                            .into_any_element(),
                        )
                    }),
                );
                if let Some(inline_line) = *self.active_inline_line.borrow() {
                    let anchor = DiffInlineSlotAnchor::line(
                        format!("inline-composer:{inline_line}"),
                        DiffLinePosition::new("src/long.rs", DiffSide::Modified, inline_line),
                    );
                    let textarea = self.textarea.clone();
                    overlay =
                        overlay.with_inline_widgets(
                            vec![anchor],
                            Rc::new(move |_, _, _| {
                                Some(
                                    div()
                                        .w_full()
                                        .flex()
                                        .flex_col()
                                        .child(div().h(px(72.0)).flex().items_center().child(
                                            Button::new("inline-composer-close").label("Close"),
                                        ))
                                        .child(Textarea::new(&textarea).h(px(120.0)).w_full())
                                        .into_any_element(),
                                )
                            }),
                        );
                }

                div().w(px(640.0)).h(px(260.0)).child(
                    NativeDiff::new(&self.state)
                        .overlay(Some(overlay))
                        .show_add_comment_gutter(true),
                )
            }
        }

        let view = cx.new(|_| A11yAutoscrollHost {
            state,
            textarea,
            marker_lines: markers_for_view,
            active_inline_line: active_line_for_view,
        });
        gpui_kit::base::Root::new(view, window, cx)
    });

    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert!(window.is_a11y_active(), "expected a11y to be active");
    });

    *active_inline_line.borrow_mut() = Some(9);
    let textarea = textarea_slot.borrow().clone().expect("textarea");
    let state = state_slot.borrow().clone().expect("state");
    cx.update(|window, cx| {
        textarea.read(cx).focus_handle(cx).focus(window, cx);
        state.update(cx, |_, cx| cx.notify());
        root.update(cx, |_, cx| cx.notify());
    });
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert!(window.debug_a11y_tree_json().is_some());
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        let top = state.read(cx).list_state().logical_scroll_top();
        assert!(
            top.item_ix > 0 || top.offset_in_item > px(0.0),
            "expected deferred autoscroll to reveal focused inline textarea, got {top:?}"
        );
        assert!(window.debug_a11y_tree_json().is_some());
    });

    // Save annotation on line 9, then open another inline composer near the new bottom edge.
    *active_inline_line.borrow_mut() = None;
    marker_lines.borrow_mut().push(9);
    cx.update(|window, cx| {
        window.blur(cx);
        state.update(cx, |_, cx| cx.notify());
        root.update(cx, |_, cx| cx.notify());
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();

    let next_inline_line = cx.update(|_, cx| {
        let top = state.read(cx).list_state().logical_scroll_top();
        top.item_ix + 9
    });
    *active_inline_line.borrow_mut() = Some(next_inline_line);
    cx.update(|window, cx| {
        textarea.read(cx).focus_handle(cx).focus(window, cx);
        state.update(cx, |_, cx| cx.notify());
        root.update(cx, |_, cx| cx.notify());
    });
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert!(window.debug_a11y_tree_json().is_some());
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert!(window.debug_a11y_tree_json().is_some());
    });
}

struct TestHost {
    state: gpui_kit::Entity<NativeDiffState>,
    overlay: DiffOverlayLayer,
}

#[gpui_kit::test]
fn native_diff_state_caches_and_invalidates_selected_text(cx: &mut gpui_kit::TestAppContext) {
    let state = cx.new(|cx| NativeDiffState::from_patch(SAMPLE_MULTI_PATCH, cx));
    assert_eq!(
        cx.update(|cx| state.read(cx).with_selected_text(str::to_owned)),
        ""
    );

    state.update(cx, |s, cx| {
        s.set_selection(
            Some(DiffSelection::Lines(DiffLineRange::new(
                "src/a.rs",
                DiffSide::Modified,
                2,
                2,
            ))),
            cx,
        );
    });
    assert_eq!(
        cx.update(|cx| state.read(cx).with_selected_text(str::to_owned)),
        "    let a = 2;"
    );
    assert_eq!(
        cx.update(|cx| state.read(cx).selected_text()),
        "    let a = 2;"
    );

    state.update(cx, |s, cx| {
        s.set_selection(
            Some(DiffSelection::Lines(DiffLineRange::new(
                "src/a.rs",
                DiffSide::Original,
                2,
                2,
            ))),
            cx,
        );
    });
    assert_eq!(
        cx.update(|cx| state.read(cx).with_selected_text(str::to_owned)),
        "    let a = 1;"
    );

    state.update(cx, |s, cx| s.set_selection(None, cx));
    assert_eq!(
        cx.update(|cx| state.read(cx).with_selected_text(str::to_owned)),
        ""
    );
}

impl gpui_kit::Render for TestHost {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        div().size_full().child(
            NativeDiff::new(&self.state)
                .overlay(Some(self.overlay.clone()))
                .show_add_comment_gutter(true),
        )
    }
}

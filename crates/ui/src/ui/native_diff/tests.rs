use std::rc::Rc;
use std::sync::Arc;

use githunk_core::{
    DiffDocument, DiffDocumentFile, DiffInlineSlotAnchor, DiffLinePosition, DiffLineRange,
    DiffMode, DiffSelection, DiffSide, ExpandDirection,
};
use githunk_plugin_api::DiffOverlayLayer;
use gpui_kit::component::Theme;
use gpui_kit::{AppContext as _, IntoElement as _, ParentElement as _, Styled as _, div};

use super::*;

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
    let before: String = (1..=30).map(|i| format!("line {i}\n")).collect();
    let after: String = (1..=30)
        .map(|i| {
            if i == 20 {
                "line 20 changed\n".to_owned()
            } else {
                format!("line {i}\n")
            }
        })
        .collect();
    let blob = githunk_core::diff_blobs(
        std::path::Path::new("src/ctx.rs"),
        before.as_bytes(),
        after.as_bytes(),
    )
    .expect("diff_blobs");
    let diff = githunk_core::FileDiff {
        path: std::path::PathBuf::from("src/ctx.rs"),
        old_path: None,
        rows: blob.rows,
        patch: Arc::new(blob.patch),
        full_patch: Arc::new(blob.full_patch),
        added: blob.added,
        removed: blob.removed,
        fingerprint: 1,
        submodule: None,
        image: None,
        markdown_preview: None,
        markdown_before: None,
        conflict_stages: None,
    };
    let full_lines: Arc<Vec<Arc<str>>> = Arc::new(after.lines().map(Arc::from).collect());
    let file = DiffDocumentFile::from_file_diff(&diff).with_full_lines(None, Some(full_lines));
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

struct TestHost {
    state: gpui_kit::Entity<NativeDiffState>,
    overlay: DiffOverlayLayer,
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

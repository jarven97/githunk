use gpui_kit::{AppContext as _, TestAppContext};

use crate::document::{build_unified_patch_from_texts, copy_hunk_between_texts};
use crate::state::{EditableCaretMotion, NativeDiffState};
use crate::types::DiffSide;

#[gpui_kit::test]
fn editable_diff_live_insert_delete_undo_redo(cx: &mut TestAppContext) {
    let state = cx.new(|cx| {
        let mut s = NativeDiffState::new(Vec::new(), cx);
        s.enable_editable(
            "compare.txt",
            "alpha\nbeta".to_owned(),
            "alpha\ngamma".to_owned(),
            None,
            false,
            cx,
        );
        s
    });

    state.update(cx, |s, cx| {
        assert!(s.is_editable());
        assert_eq!(s.editable_texts(), Some(("alpha\nbeta", "alpha\ngamma")));
        assert_eq!(s.files().len(), 1);
        assert_eq!(s.files()[0].added, 1);
        assert_eq!(s.files()[0].removed, 1);

        s.focus_editable_side(DiffSide::Modified, Some(2), Some(5), cx);
        s.editable_insert_text("!", cx);
        assert_eq!(s.editable_texts(), Some(("alpha\nbeta", "alpha\ngamma!")));

        s.editable_delete_backward(false, cx);
        assert_eq!(s.editable_texts(), Some(("alpha\nbeta", "alpha\ngamma")));

        assert!(s.editable_undo(cx));
        assert_eq!(s.editable_texts(), Some(("alpha\nbeta", "alpha\ngamma!")));

        assert!(s.editable_redo(cx));
        assert_eq!(s.editable_texts(), Some(("alpha\nbeta", "alpha\ngamma")));
    });
}

#[gpui_kit::test]
fn editable_diff_cut_select_all_and_copy_hunk(cx: &mut TestAppContext) {
    let state = cx.new(|cx| {
        let mut s = NativeDiffState::new(Vec::new(), cx);
        s.enable_editable(
            "compare.txt",
            "a\nb\nc".to_owned(),
            "a\nB\nc".to_owned(),
            None,
            false,
            cx,
        );
        s
    });

    state.update(cx, |s, cx| {
        assert!(s.editable_copy_hunk(0, DiffSide::Original, cx));
        assert_eq!(s.editable_texts(), Some(("a\nb\nc", "a\nb\nc")));
        assert_eq!(s.files()[0].added, 0);
        assert_eq!(s.files()[0].removed, 0);

        assert!(s.editable_undo(cx));
        assert_eq!(s.editable_texts(), Some(("a\nb\nc", "a\nB\nc")));

        s.select_all_active_side(cx);
        let cut = s.editable_cut(cx);
        assert_eq!(cut.as_deref(), Some("a\nB\nc"));
        assert_eq!(s.editable_texts(), Some(("a\nb\nc", "")));
    });
}

#[gpui_kit::test]
fn editable_diff_caret_motion_and_multibyte_text(cx: &mut TestAppContext) {
    let state = cx.new(|cx| {
        let mut s = NativeDiffState::new(Vec::new(), cx);
        s.enable_editable("compare.txt", String::new(), String::new(), None, false, cx);
        s
    });

    state.update(cx, |s, cx| {
        s.focus_editable_side(DiffSide::Original, Some(1), Some(0), cx);
        s.editable_insert_text("你好\n世界", cx);
        assert_eq!(s.editable_texts(), Some(("你好\n世界", "")));

        s.editable_move_caret(EditableCaretMotion::Left, false, cx);
        s.editable_insert_text("！", cx);
        assert_eq!(s.editable_texts(), Some(("你好\n世！界", "")));

        s.editable_move_caret(EditableCaretMotion::LineStart, false, cx);
        s.editable_move_caret(EditableCaretMotion::LineEnd, true, cx);
        assert_eq!(s.editable_cut(cx).as_deref(), Some("世！界"));
        assert_eq!(s.editable_texts(), Some(("你好\n", "")));
    });
}

#[test]
fn two_texts_unified_patch_and_hunk_copy() {
    let patch = build_unified_patch_from_texts("compare.rs", "let a = 1;\n", "let a = 2;\n");
    assert!(patch.contains("--- a/compare.rs"));
    assert!(patch.contains("+++ b/compare.rs"));
    assert!(patch.contains("-let a = 1;"));
    assert!(patch.contains("+let a = 2;"));

    let identical_patch = build_unified_patch_from_texts("compare.rs", "same\n", "same\n");
    assert!(identical_patch.is_empty());

    let (next_l, next_r) =
        copy_hunk_between_texts("a\nb\nc", "a\nB\nc", false, 0, DiffSide::Modified)
            .expect("hunk 0 exists");
    assert_eq!(next_l, "a\nB\nc");
    assert_eq!(next_r, "a\nB\nc");
}

#[gpui_kit::test]
fn cached_search_by_line_reuses_rc_and_invalidates_on_change(cx: &mut TestAppContext) {
    use std::rc::Rc;

    use crate::overlay::DiffSpanHighlight;
    use crate::types::DiffLinePosition;

    let patch = "\
diff --git a/a.rs b/a.rs
--- a/a.rs
+++ a/a.rs
@@ -1,1 +1,1 @@
-let a = 1;
+let a = 2;
";
    let state = cx.new(|cx| NativeDiffState::from_patch(patch, cx));
    let h1 = vec![
        DiffSpanHighlight::new(DiffLinePosition::new("a.rs", DiffSide::Modified, 1), 0..3)
            .active(true),
    ];
    let h2 = vec![
        DiffSpanHighlight::new(DiffLinePosition::new("a.rs", DiffSide::Modified, 1), 4..5)
            .active(false),
    ];

    state.read_with(cx, |s, _| {
        let m1 = s.cached_search_by_line(&h1);
        let m2 = s.cached_search_by_line(&h1);
        assert!(Rc::ptr_eq(&m1, &m2));
        assert_eq!(m1.get(&(0, DiffSide::Modified, 1)).map(Vec::len), Some(1));

        let m3 = s.cached_search_by_line(&h2);
        assert!(!Rc::ptr_eq(&m1, &m3));
        assert_eq!(m3.get(&(0, DiffSide::Modified, 1)).map(Vec::len), Some(1));

        let empty1 = s.cached_search_by_line(&[]);
        let empty2 = s.cached_search_by_line(&[]);
        assert!(Rc::ptr_eq(&empty1, &empty2));
        assert!(empty1.is_empty());
    });
}

use std::sync::Arc;

use super::*;
use crate::types::{
    DiffHunkHeaderMode, DiffInlineSlotAnchor, DiffLinePosition, DiffLineRange, DiffMode, DiffSide,
};

const MULTI_FILE_PATCH: &str = "\
diff --git a/src/a.rs b/src/a.rs
index 1111111..2222222 100644
--- a/src/a.rs
+++ b/src/a.rs
@@ -1,4 +1,4 @@
 fn alpha() {
-    let x = 1;
+    let x = 2;
     println!(\"{x}\");
 }
diff --git a/src/b.rs b/src/b.rs
new file mode 100644
index 0000000..3333333
--- /dev/null
+++ b/src/b.rs
@@ -0,0 +1,2 @@
+pub fn beta() {}
+pub fn gamma() {}
diff --git a/assets/logo.png b/assets/logo.png
Binary files a/assets/logo.png and b/assets/logo.png differ
";

#[test]
fn parses_multi_file_patch_with_statuses_and_binary() {
    let doc = DiffDocument::from_patch(MULTI_FILE_PATCH);
    assert_eq!(doc.files().len(), 3);
    assert_eq!(doc.files()[0].path, "src/a.rs");
    assert_eq!(doc.files()[0].status, DiffFileStatus::Modified);
    assert_eq!(doc.files()[0].added, 1);
    assert_eq!(doc.files()[0].removed, 1);
    assert_eq!(doc.files()[1].path, "src/b.rs");
    assert_eq!(doc.files()[1].status, DiffFileStatus::Added);
    assert_eq!(doc.files()[1].added, 2);
    assert_eq!(doc.files()[2].path, "assets/logo.png");
    assert!(doc.files()[2].is_binary);
}

#[test]
fn projects_unified_and_split_modes_with_inline_widgets_and_sticky_header() {
    let doc = DiffDocument::from_patch(MULTI_FILE_PATCH);
    let anchors = vec![
        DiffInlineSlotAnchor::file_top("top-a", "src/a.rs"),
        DiffInlineSlotAnchor::line(
            "line-a2",
            DiffLinePosition::new("src/a.rs", DiffSide::Modified, 2),
        ),
        DiffInlineSlotAnchor::file_bottom("bot-b", "src/b.rs"),
    ];
    let split = project_document(
        &doc,
        &ProjectionOptions {
            mode: DiffMode::Split,
            show_file_headers: true,
            hunk_header_mode: DiffHunkHeaderMode::Hidden,
            inline_anchors: anchors.clone(),
            bottom_spacer: false,
            context_lines: Some(3),
            min_collapsed_lines: 4,
        },
    );
    assert_eq!(split.file_header_rows.len(), 3);
    assert_eq!(
        split.sticky_file_for_row(0).map(|(_, p)| p),
        Some("src/a.rs")
    );
    let second_hdr = split.file_header_rows[1].0;
    assert_eq!(
        split.sticky_file_for_row(second_hdr + 1).map(|(_, p)| p),
        Some("src/b.rs")
    );

    let split_pair_row = split
        .rows
        .iter()
        .find_map(|r| match &r.kind {
            DisplayRowKind::SplitLine {
                left: Some(l),
                right: Some(rt),
                ..
            } if l.kind == LineKind::Removed && rt.kind == LineKind::Added => Some((l, rt)),
            _ => None,
        })
        .expect("removed+added pair in split mode");
    assert!(split_pair_row.0.text.contains("let x = 1;"));
    assert!(split_pair_row.1.text.contains("let x = 2;"));

    let inline_ids: Vec<&str> = split
        .rows
        .iter()
        .filter_map(|r| match &r.kind {
            DisplayRowKind::InlineWidget { anchor } => Some(anchor.id()),
            _ => None,
        })
        .collect();
    assert_eq!(inline_ids, vec!["top-a", "line-a2", "bot-b"]);

    // Marking file A viewed collapses its body and inline widgets.
    let mut collapsed_doc = doc.clone();
    assert!(collapsed_doc.set_file_viewed("src/a.rs", true));
    let collapsed = project_document(
        &collapsed_doc,
        &ProjectionOptions {
            mode: DiffMode::Unified,
            show_file_headers: true,
            hunk_header_mode: DiffHunkHeaderMode::Hidden,
            inline_anchors: anchors,
            bottom_spacer: false,
            context_lines: Some(3),
            min_collapsed_lines: 4,
        },
    );
    let collapsed_inline_ids: Vec<&str> = collapsed
        .rows
        .iter()
        .filter_map(|r| match &r.kind {
            DisplayRowKind::InlineWidget { anchor } => Some(anchor.id()),
            _ => None,
        })
        .collect();
    assert_eq!(collapsed_inline_ids, vec!["bot-b"]);
}

#[test]
fn expands_collapsed_context_gaps_from_full_lines() {
    let after: String = (1..=30)
        .map(|i| {
            if i == 20 {
                "line 20 modified\n".to_owned()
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
+line 20 modified
 line 21
 line 22
 line 23
";
    let full_lines: Arc<Vec<Arc<str>>> = Arc::new(after.lines().map(Arc::from).collect());
    let mut file = DiffDocumentFile::parse(patch)
        .expect("parse patch")
        .into_iter()
        .next()
        .expect("file")
        .with_full_lines(None, Some(full_lines));
    let doc = DiffDocument::new(vec![file.clone()]);
    let projected = project_document(&doc, &ProjectionOptions::default());
    let gap = projected
        .rows
        .iter()
        .find_map(|r| match r.kind {
            DisplayRowKind::CollapsedContext {
                gap_ix,
                hidden_lines,
                ..
            } => Some((gap_ix, hidden_lines)),
            _ => None,
        })
        .expect("collapsed context gap before hunk");
    assert_eq!(gap.0, 0);
    assert!(gap.1 > 10);

    assert!(file.expand_context_gap(0, ExpandDirection::Down(5)));
    assert_eq!(file.expanded_gaps[&0].from_top.len(), 5);
    assert!(file.expand_context_gap(0, ExpandDirection::All));
    assert!(file.expanded_gaps[&0].fully_expanded);
}

#[test]
fn single_side_split_selection_extracts_only_target_side() {
    let doc = DiffDocument::from_patch(MULTI_FILE_PATCH);
    let orig_sel = DiffSelection::Lines(DiffLineRange::new("src/a.rs", DiffSide::Original, 2, 2));
    assert_eq!(extract_selected_text(&doc, &orig_sel), "    let x = 1;");

    let mod_sel = DiffSelection::Lines(DiffLineRange::new("src/a.rs", DiffSide::Modified, 2, 2));
    assert_eq!(extract_selected_text(&doc, &mod_sel), "    let x = 2;");

    // Cross-side text anchor clamps focus to anchor's side.
    let clamped = DiffSelection::text(
        DiffTextAnchor {
            path: "src/a.rs".to_owned(),
            side: DiffSide::Original,
            line: 2,
            byte_offset: 8,
        },
        DiffTextAnchor {
            path: "src/a.rs".to_owned(),
            side: DiffSide::Modified,
            line: 2,
            byte_offset: 20,
        },
    );
    assert_eq!(clamped.side(), DiffSide::Original);
}

#[test]
fn interval_merge_handles_utf8_and_overlapping_layers() {
    let text = "你好 world";
    let merged = merge_line_intervals(
        text,
        &[0..6, 7..12],
        std::slice::from_ref(&(3..10)),
        &[(7..12, true)],
        Some(1..11), // deliberately mid-char on '你'
    );
    assert!(!merged.is_empty());
    for layer in &merged {
        assert!(layer.range.start < layer.range.end);
        assert!(text.is_char_boundary(layer.range.start));
        assert!(text.is_char_boundary(layer.range.end));
    }
    assert!(merged.iter().any(|l| l.search == Some(true) && l.selected));
    assert!(
        merged
            .iter()
            .any(|l| l.word_diff && l.syntax_idx == Some(0))
    );
}

#[test]
#[allow(clippy::single_range_in_vec_init)]
fn inline_pair_diff_distinguishes_words_characters_and_multiple_edits() {
    // Two edits on one line: unchanged middle `" * "` must not be highlighted.
    let (w_old, w_new) = compute_inline_pair_diff(
        "let total = price * count;",
        "let total = cost * quantity;",
        DiffInlineUnit::Word,
    );
    assert_eq!(w_old.as_slice(), &[12..17, 20..25]);
    assert_eq!(w_new.as_slice(), &[12..16, 19..27]);
    let (c_old, c_new) = compute_inline_pair_diff(
        "let total = price * count;",
        "let total = cost * quantity;",
        DiffInlineUnit::Character,
    );
    assert!(!c_old.is_empty() && !c_new.is_empty());
    assert_ne!(c_old.as_slice(), w_old.as_slice());

    // Partial identifier edit: Word covers full identifier, Character covers only changed chars.
    let (w_old, w_new) = compute_inline_pair_diff(
        "let label = foo_bar;",
        "let label = foo_baz;",
        DiffInlineUnit::Word,
    );
    assert_eq!(w_old.as_slice(), &[12..19]);
    assert_eq!(w_new.as_slice(), &[12..19]);
    let (c_old, c_new) = compute_inline_pair_diff(
        "let label = foo_bar;",
        "let label = foo_baz;",
        DiffInlineUnit::Character,
    );
    assert_eq!(c_old.as_slice(), &[18..19]);
    assert_eq!(c_new.as_slice(), &[18..19]);

    // Single-character deletion.
    let (w_old, w_new) = compute_inline_pair_diff(
        "let word = colour;",
        "let word = color;",
        DiffInlineUnit::Word,
    );
    assert_eq!(w_old.as_slice(), &[11..17]);
    assert_eq!(w_new.as_slice(), &[11..16]);
    let (c_old, c_new) = compute_inline_pair_diff(
        "let word = colour;",
        "let word = color;",
        DiffInlineUnit::Character,
    );
    assert_eq!(c_old.as_slice(), &[15..16]);
    assert!(c_new.is_empty());

    // Adjacent changed words separated only by whitespace merge into one run.
    let (w_old, w_new) = compute_inline_pair_diff("a b c", "a x y c", DiffInlineUnit::Word);
    assert_eq!(w_new.as_slice(), &[2..5]);
    assert!(w_old.is_empty() || w_old.as_slice() == [2..3]);

    // Low-similarity lines skip noisy highlights.
    let (low_old, low_new) = compute_inline_pair_diff("alpha", "zzzzzzzzz", DiffInlineUnit::Word);
    assert!(low_old.is_empty() && low_new.is_empty());

    // Overlong lines skip inline diff computation.
    let long_a = format!("prefix {} suffix", "a".repeat(MAX_INLINE_DIFF_LINE_BYTES));
    let long_b = format!("prefix {} suffix", "b".repeat(MAX_INLINE_DIFF_LINE_BYTES));
    let (lo, ln) = compute_inline_pair_diff(&long_a, &long_b, DiffInlineUnit::Character);
    assert!(lo.is_empty() && ln.is_empty());

    // UTF-8 / CJK boundaries stay valid and highlight changed text.
    let zh_old = "按词对比功能正常";
    let zh_new = "按字符对比功能正常";
    let (zo, zn) = compute_inline_pair_diff(zh_old, zh_new, DiffInlineUnit::Character);
    assert!(!zo.is_empty() && !zn.is_empty());
    for r in &zo {
        assert!(zh_old.is_char_boundary(r.start) && zh_old.is_char_boundary(r.end));
    }
    for r in &zn {
        assert!(zh_new.is_char_boundary(r.start) && zh_new.is_char_boundary(r.end));
    }
    assert_eq!(&zh_old[zo[0].clone()], "词");
    assert_eq!(&zh_new[zn[0].clone()], "字符");
}

use super::*;

#[test]
fn resolves_context_target_inside_outside_and_cursor_fallback() {
    let sel = DiffLineRange::new("src/app.rs", DiffSide::Modified, 2, 5);
    // Right-clicking inside selection keeps selection.
    let inside = resolve_context_menu_target(
        Some(sel.clone()),
        Some(DiffLinePosition::new("src/app.rs", DiffSide::Modified, 3)),
        None,
    )
    .expect("inside target");
    assert!(inside.preserve_selection);
    assert_eq!(inside.range, sel);

    // Right-clicking outside selection retargets to hovered line and clears selection.
    let outside = resolve_context_menu_target(
        Some(sel.clone()),
        Some(DiffLinePosition::new("src/app.rs", DiffSide::Modified, 8)),
        None,
    )
    .expect("outside target");
    assert!(!outside.preserve_selection);
    assert_eq!(
        outside.range,
        DiffLineRange::new("src/app.rs", DiffSide::Modified, 8, 8)
    );

    // Opposite side counts as outside.
    let other_side = resolve_context_menu_target(
        Some(sel),
        Some(DiffLinePosition::new("src/app.rs", DiffSide::Original, 3)),
        None,
    )
    .expect("other side target");
    assert!(!other_side.preserve_selection);
    assert_eq!(
        other_side.range,
        DiffLineRange::new("src/app.rs", DiffSide::Original, 3, 3)
    );

    // Without selection or hover, falls back to cursor.
    let from_cursor = resolve_context_menu_target(
        None,
        None,
        Some(DiffLinePosition::new("src/app.rs", DiffSide::Modified, 7)),
    )
    .expect("cursor fallback");
    assert!(!from_cursor.preserve_selection);
    assert_eq!(
        from_cursor.range,
        DiffLineRange::new("src/app.rs", DiffSide::Modified, 7, 7)
    );
}

#[test]
fn formats_single_and_multiline_line_references() {
    assert_eq!(
        format_line_reference("src/app.rs", 10, 10),
        "src/app.rs:L10"
    );
    assert_eq!(
        format_line_reference("src/app.rs", 10, 15),
        "src/app.rs:L10–L15"
    );
    assert_eq!(
        format_line_reference("src/app.rs", 15, 10),
        "src/app.rs:L10–L15"
    );
}

#[test]
fn finds_enclosing_hunk_index_for_modified_and_original_lines() {
    let patch = "\
diff --git a/a.rs b/a.rs
--- a/a.rs
+++ b/a.rs
@@ -1,3 +1,3 @@
 fn a() {}
-let x = 1;
+let x = 2;
 fn b() {}
@@ -20,3 +20,4 @@
 fn tail() {}
+let y = 3;
 fn end() {}
";
    let parsed = githunk_core::parse_single_file_patch(patch).expect("parsed patch");
    assert_eq!(
        hunk_index_for_line(&parsed, PatchSelectionSide::Modified, 2),
        Some(0)
    );
    assert_eq!(
        hunk_index_for_line(&parsed, PatchSelectionSide::Original, 2),
        Some(0)
    );
    assert_eq!(
        hunk_index_for_line(&parsed, PatchSelectionSide::Modified, 21),
        Some(1)
    );
    assert_eq!(
        hunk_index_for_line(&parsed, PatchSelectionSide::Modified, 12),
        None
    );
}

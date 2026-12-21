use super::*;

#[test]
fn resolve_code_selection_range_and_view_popover_header_edge_cases() {
    use gpui_kit::component::diff::DiffLineRange;

    use crate::app::resolve_code_selection_range;
    use crate::ui::review_view_popover_header_label;

    let mod_lines = vec![
        (
            DiffLinePosition::new("src/app.rs", DiffSide::Modified, 1),
            "fn dup() {".to_string(),
        ),
        (
            DiffLinePosition::new("src/app.rs", DiffSide::Modified, 2),
            "    let a = 1;".to_string(),
        ),
        (
            DiffLinePosition::new("src/app.rs", DiffSide::Modified, 3),
            "}".to_string(),
        ),
        (
            DiffLinePosition::new("src/app.rs", DiffSide::Modified, 10),
            "fn dup() {".to_string(),
        ),
        (
            DiffLinePosition::new("src/app.rs", DiffSide::Modified, 11),
            "    let a = 1;".to_string(),
        ),
        (
            DiffLinePosition::new("src/app.rs", DiffSide::Modified, 12),
            "    let b = 2;".to_string(),
        ),
        (
            DiffLinePosition::new("src/app.rs", DiffSide::Modified, 13),
            "}".to_string(),
        ),
    ];
    let orig_lines = vec![(
        DiffLinePosition::new("src/app.rs", DiffSide::Original, 8),
        "fn removed_fn() {}".to_string(),
    )];

    // 1. Gutter selected_lines wins over text selection.
    let gutter = Some(DiffLineRange::new("src/app.rs", DiffSide::Modified, 4, 2));
    assert_eq!(
        resolve_code_selection_range(
            "src/app.rs",
            gutter,
            "ignored",
            None,
            &orig_lines,
            &mod_lines,
            DiffSide::Modified,
            None,
            &[],
        ),
        Some(DiffLineRange::new("src/app.rs", DiffSide::Modified, 2, 4))
    );

    // 2. Empty selected_text returns None even when stale drag endpoints remain.
    let p10 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 10);
    let p12 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 12);
    assert_eq!(
        resolve_code_selection_range(
            "src/app.rs",
            None,
            "",
            Some((&p10, &p12)),
            &orig_lines,
            &mod_lines,
            DiffSide::Modified,
            None,
            &[],
        ),
        None
    );

    // 3. Downward multi-line text drag resolves exact span.
    assert_eq!(
        resolve_code_selection_range(
            "src/app.rs",
            None,
            "dup() {\n    let a = 1;\n    let b",
            Some((&p10, &p12)),
            &orig_lines,
            &mod_lines,
            DiffSide::Modified,
            None,
            &[],
        ),
        Some(DiffLineRange::new("src/app.rs", DiffSide::Modified, 10, 12))
    );

    // 4. Trailing newline at start of next line does not inflate end line.
    let p13 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 13);
    assert_eq!(
        resolve_code_selection_range(
            "src/app.rs",
            None,
            "fn dup() {\n    let a = 1;\n    let b = 2;\n",
            Some((&p10, &p13)),
            &orig_lines,
            &mod_lines,
            DiffSide::Modified,
            None,
            &[],
        ),
        Some(DiffLineRange::new("src/app.rs", DiffSide::Modified, 10, 12))
    );

    // 5. Upward drag (anchor > focus) normalizes start..=end.
    assert_eq!(
        resolve_code_selection_range(
            "src/app.rs",
            None,
            "dup() {\n    let a = 1;\n}",
            Some((
                &DiffLinePosition::new("src/app.rs", DiffSide::Modified, 3),
                &DiffLinePosition::new("src/app.rs", DiffSide::Modified, 1),
            )),
            &orig_lines,
            &mod_lines,
            DiffSide::Modified,
            None,
            &[],
        ),
        Some(DiffLineRange::new("src/app.rs", DiffSide::Modified, 1, 3))
    );

    // 6. Duplicate snippet disambiguated by cursor hint when drag endpoints absent (e.g. Cmd+A/double-click).
    assert_eq!(
        resolve_code_selection_range(
            "src/app.rs",
            None,
            "fn dup() {\n    let a = 1;",
            None,
            &orig_lines,
            &mod_lines,
            DiffSide::Modified,
            Some(&DiffLinePosition::new("src/app.rs", DiffSide::Modified, 11)),
            &[],
        ),
        Some(DiffLineRange::new("src/app.rs", DiffSide::Modified, 10, 11))
    );

    // 7. Original-side text selection resolves Original side even if preferred_side is Modified.
    assert_eq!(
        resolve_code_selection_range(
            "src/app.rs",
            None,
            "removed_fn()",
            Some((
                &DiffLinePosition::new("src/app.rs", DiffSide::Original, 8),
                &DiffLinePosition::new("src/app.rs", DiffSide::Original, 8),
            )),
            &orig_lines,
            &mod_lines,
            DiffSide::Modified,
            None,
            &[],
        ),
        Some(DiffLineRange::new("src/app.rs", DiffSide::Original, 8, 8))
    );

    // 8. Full-file Cmd+A selection without drag endpoints spans L1..=L13.
    let full_text = mod_lines
        .iter()
        .map(|(_, t)| t.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(
        resolve_code_selection_range(
            "src/app.rs",
            None,
            &full_text,
            None,
            &orig_lines,
            &mod_lines,
            DiffSide::Modified,
            None,
            &[],
        ),
        Some(DiffLineRange::new("src/app.rs", DiffSide::Modified, 1, 13))
    );

    // 9. View popover header shows full shared range or clicked line when mixed.
    let pos_l3 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 3);
    assert_eq!(
        review_view_popover_header_label(
            &pos_l3,
            &[make_annotation("a", 2, 5, ReviewSeverity::Major, false)]
        ),
        "L2–L5"
    );
    assert_eq!(
        review_view_popover_header_label(
            &pos_l3,
            &[
                make_annotation("a", 2, 5, ReviewSeverity::Major, false),
                make_annotation("b", 2, 5, ReviewSeverity::Note, true),
            ]
        ),
        "L2–L5"
    );
    assert_eq!(
        review_view_popover_header_label(
            &pos_l3,
            &[
                make_annotation("a", 2, 5, ReviewSeverity::Major, false),
                make_annotation("b", 3, 4, ReviewSeverity::Note, false),
            ]
        ),
        "L3"
    );
}

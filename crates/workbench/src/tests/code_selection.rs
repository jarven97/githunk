use githunk_diff::{DiffLinePosition, DiffLineRange, DiffSide};

use crate::app::resolve_code_selection_range;

#[test]
fn resolve_code_selection_range_edge_cases() {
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
}

#[gpui_kit::test]
fn apply_working_tree_line_replacement_patches_file_and_rejects_drift(
    cx: &mut gpui_kit::TestAppContext,
) {
    use std::fs;

    let repo = super::test_repo();
    let target_file = repo.path.join("suggestion_target.txt");
    fs::write(&target_file, "line1\r\nline2\r\nline3\r\n").expect("write target file");

    let (app, cx) = super::mount_repo(cx, &repo);
    let diff_host = cx.update(|_, cx| {
        app.read(cx)
            .plugins
            .services()
            .get::<githunk_plugin_api::WorkbenchDiffHostKey>()
            .expect("WorkbenchDiffHost registered")
    });

    assert!(cx.update(|_, cx| diff_host.can_edit_working_tree_file("suggestion_target.txt", cx)));

    // Happy path: replaces line 2 preserving CRLF and trailing newline.
    let ok = cx.update(|_, cx| {
        diff_host.apply_working_tree_line_replacement(
            "suggestion_target.txt",
            2,
            2,
            &["line2".to_owned()],
            "line2_updated",
            cx,
        )
    });
    assert!(ok.is_ok(), "expected apply to succeed: {ok:?}");
    let after = fs::read_to_string(&target_file).expect("read updated file");
    assert_eq!(after, "line1\r\nline2_updated\r\nline3\r\n");

    // Drift protection: mismatched expected_lines fails and leaves file untouched.
    let err = cx
        .update(|_, cx| {
            diff_host.apply_working_tree_line_replacement(
                "suggestion_target.txt",
                2,
                2,
                &["line2".to_owned()],
                "should_not_apply",
                cx,
            )
        })
        .expect_err("expected drift error");
    assert!(
        err.contains("line 2"),
        "error should mention mismatched line: {err}"
    );
    let unchanged = fs::read_to_string(&target_file).expect("read unchanged file");
    assert_eq!(unchanged, "line1\r\nline2_updated\r\nline3\r\n");
}

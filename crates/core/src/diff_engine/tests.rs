use super::*;

#[test]
fn patch_header_normalizes_windows_backslashes_to_posix() {
    let header = patch_header_for_os(Path::new(r"src\nested\main.rs"), false, false, true);
    assert!(header.starts_with("diff --git a/src/nested/main.rs b/src/nested/main.rs\n"));
    assert!(header.contains("--- a/src/nested/main.rs\n"));
    assert!(header.contains("+++ b/src/nested/main.rs\n"));
    assert!(!header.contains('\\'));
}

#[test]
fn emits_line_numbers_and_hunk_header() {
    let diff = diff_blobs(Path::new("a.rs"), b"one\ntwo\n", b"one\nthree\n").unwrap();
    assert_eq!(diff.added, 1);
    assert_eq!(diff.removed, 1);
    assert!(diff.patch.contains("@@ -1,2 +1,2 @@\n one\n-two\n+three\n"));
    assert!(matches!(&diff.rows[1], DiffRow::HunkHeader { .. }));
    assert!(diff.rows.iter().any(|row| matches!(
        row,
        DiffRow::CodeLine {
            old_line: Some(2),
            new_line: None,
            kind: LineKind::Removed,
            ..
        }
    )));
    assert!(diff.rows.iter().any(|row| matches!(
        row,
        DiffRow::CodeLine {
            old_line: None,
            new_line: Some(2),
            kind: LineKind::Added,
            ..
        }
    )));
}

#[test]
fn binary_content_short_circuits() {
    let diff = diff_blobs(Path::new("image.png"), b"abc", b"a\0c").unwrap();
    assert!(matches!(
        diff.rows[1],
        DiffRow::LargeFileNotice {
            is_binary: true,
            ..
        }
    ));
}

#[test]
fn skipped_diff_reports_the_original_size_without_content() {
    let diff = skipped_file_diff(Path::new("large.bin"), u64::MAX, false, false, false);
    assert!(diff.patch.contains("Large file skipped\n"));
    assert!(matches!(
        diff.rows[1],
        DiffRow::LargeFileNotice {
            size_bytes: u64::MAX,
            is_binary: false,
        }
    ));
    let added = skipped_file_diff(Path::new("large.bin"), u64::MAX, false, true, false);
    assert!(
        added
            .patch
            .contains("new file mode 100644\n--- /dev/null\n")
    );
    let deleted = skipped_file_diff(Path::new("large.bin"), u64::MAX, false, false, true);
    assert!(
        deleted
            .patch
            .contains("deleted file mode 100644\n--- a/large.bin\n+++ /dev/null\n")
    );
}

#[test]
fn empty_additions_and_deletions_keep_their_file_headers() {
    let added = diff_blobs_with_presence(Path::new("empty.txt"), None, Some(b"")).unwrap();
    assert!(
        added
            .patch
            .contains("new file mode 100644\n--- /dev/null\n")
    );
    assert!(!added.patch.contains("+++ /dev/null"));

    let deleted = diff_blobs_with_presence(Path::new("empty.txt"), Some(b""), None).unwrap();
    assert!(deleted.patch.contains("deleted file mode 100644\n"));
    assert!(deleted.patch.contains("+++ /dev/null\n"));
    assert!(!deleted.patch.contains("--- /dev/null"));
}

#[test]
fn identical_content_has_only_file_header() {
    let diff = diff_blobs(Path::new("a.rs"), b"same\n", b"same\n").unwrap();
    assert_eq!(diff.rows.len(), 1);
    assert_eq!(diff.added, 0);
    assert_eq!(diff.removed, 0);
}

#[test]
fn multiple_hunks_keep_line_numbers_and_statistics() {
    let before =
        b"alpha\nbeta\ngamma\ndelta\nepsilon\nzeta\neta\ntheta\niota\nkappa\nlambda\nmu\n";
    let after =
        b"ALPHA\nbeta\ngamma\ndelta\nepsilon\nzeta\neta\ntheta\niota\nkappa\nLAMBDA\nmu\n";
    let diff = diff_blobs(Path::new("multi.rs"), before, after).unwrap();

    assert_eq!(diff.added, 2);
    assert_eq!(diff.removed, 2);
    assert!(matches!(
        &diff.rows[0],
        DiffRow::FileHeader {
            added: 2,
            removed: 2,
            ..
        }
    ));
    let headers: Vec<_> = diff
        .rows
        .iter()
        .filter_map(|row| match row {
            DiffRow::HunkHeader {
                hunk_idx,
                header_text,
                ..
            } => Some((*hunk_idx, header_text.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(
        headers,
        vec![(0, "@@ -1,4 +1,4 @@"), (6, "@@ -8,5 +8,5 @@")]
    );

    let code_lines: Vec<_> = diff
        .rows
        .iter()
        .filter_map(|row| match row {
            DiffRow::CodeLine {
                old_line,
                new_line,
                kind,
                content,
                ..
            } => Some((*old_line, *new_line, *kind, content.as_ref())),
            _ => None,
        })
        .collect();
    assert_eq!(code_lines.len(), 11);
    for expected in [
        (Some(1), None, LineKind::Removed, "alpha"),
        (None, Some(1), LineKind::Added, "ALPHA"),
        (Some(2), Some(2), LineKind::Context, "beta"),
        (Some(11), None, LineKind::Removed, "lambda"),
        (None, Some(11), LineKind::Added, "LAMBDA"),
        (Some(12), Some(12), LineKind::Context, "mu"),
    ] {
        assert!(code_lines.contains(&expected), "missing {expected:?}");
    }
}

#[test]
fn no_trailing_newlines_emit_markers_for_both_sides() {
    let diff = diff_blobs(Path::new("eof.txt"), b"one\ntwo", b"one\nthree").unwrap();

    assert_eq!(diff.added, 1);
    assert_eq!(diff.removed, 1);
    assert!(diff.patch.contains(
        "-two\n\\ No newline at end of file\n+three\n\\ No newline at end of file\n"
    ));
    assert_eq!(
        diff.patch.matches("\\ No newline at end of file\n").count(),
        2
    );
    let contents: Vec<_> = diff
        .rows
        .iter()
        .filter_map(|row| match row {
            DiffRow::CodeLine { content, .. } => Some(content.as_ref()),
            _ => None,
        })
        .collect();
    assert_eq!(contents, ["one", "two", "three"]);
}

#[test]
fn invalid_utf8_decodes_without_panicking() {
    let auto_diff =
        diff_blobs(Path::new("invalid.txt"), b"same\n\xff\n", b"same\n\xfe\n").unwrap();
    assert_eq!(auto_diff.added, 1);
    assert_eq!(auto_diff.removed, 1);
    assert_ne!(auto_diff.encoding, crate::TextEncoding::Utf8);

    let utf8_diff = diff_blobs_with_encoding(
        Path::new("invalid.txt"),
        Some(b"same\n\xffa\n"),
        Some(b"same\n\xfeb\n"),
        crate::TextEncoding::Utf8,
    )
    .unwrap();
    assert_eq!(utf8_diff.added, 1);
    assert_eq!(utf8_diff.removed, 1);
    assert!(utf8_diff.patch.contains("-\u{fffd}a\n+\u{fffd}b\n"));
    let changed: Vec<_> = utf8_diff
        .rows
        .iter()
        .filter_map(|row| match row {
            DiffRow::CodeLine { kind, content, .. } if *kind != LineKind::Context => {
                Some(content.as_ref())
            }
            _ => None,
        })
        .collect();
    assert_eq!(changed, ["\u{fffd}a", "\u{fffd}b"]);
}

#[test]
fn binary_detection_stops_at_the_probe_window_boundary() {
    let mut inside = vec![b'x'; 8000];
    inside[7999] = 0;
    let binary = diff_blobs(Path::new("inside.bin"), b"old", &inside).unwrap();
    assert!(binary.is_binary);
    assert!(matches!(
        binary.rows[1],
        DiffRow::LargeFileNotice {
            is_binary: true,
            ..
        }
    ));

    let mut outside = vec![b'x'; 8001];
    outside[8000] = 0;
    let text = diff_blobs(Path::new("outside.bin"), b"old", &outside).unwrap();
    assert!(!text.is_binary);
    assert_eq!(text.size_bytes, 8001);
    assert_eq!(text.added, 1);
    assert_eq!(text.removed, 1);
    assert!(text.rows.len() > 2);
    assert!(!text.patch.contains("Binary files differ\n"));
}

#[test]
fn diff_size_limit_is_inclusive() {
    let at_limit = vec![b'x'; MAX_DIFF_BYTES];
    let allowed = diff_blobs(Path::new("limit.txt"), b"old", &at_limit).unwrap();
    assert!(!allowed.is_binary);
    assert_eq!(allowed.size_bytes, MAX_DIFF_BYTES as u64);
    assert_eq!(allowed.added, 1);
    assert_eq!(allowed.removed, 1);
    assert!(matches!(allowed.rows[1], DiffRow::HunkHeader { .. }));
    assert!(!allowed.patch.contains("Large file skipped\n"));

    let over_limit = vec![b'x'; MAX_DIFF_BYTES + 1];
    let skipped = diff_blobs(Path::new("limit.txt"), b"old", &over_limit).unwrap();
    assert!(!skipped.is_binary);
    assert_eq!(skipped.size_bytes, MAX_DIFF_BYTES as u64 + 1);
    assert_eq!(skipped.added, 0);
    assert_eq!(skipped.removed, 0);
    assert_eq!(skipped.rows.len(), 2);
    assert!(matches!(
        skipped.rows[1],
        DiffRow::LargeFileNotice {
            size_bytes,
            is_binary: false,
        } if size_bytes == MAX_DIFF_BYTES as u64 + 1
    ));
    assert!(skipped.patch.ends_with("Large file skipped\n"));
}

#[test]
fn patch_headers_quote_spaces_and_special_path_characters() {
    let spaced = diff_blobs(
        Path::new("dir with space/file name.txt"),
        b"old\n",
        b"new\n",
    )
    .unwrap();
    assert!(spaced.patch.starts_with(concat!(
        "diff --git a/dir with space/file name.txt b/dir with space/file name.txt\n",
        "--- a/dir with space/file name.txt\n",
        "+++ b/dir with space/file name.txt\n",
    )));

    let unix_special_header = patch_header_for_os(
        Path::new("dir with space/quote\"back\\slash\nname.txt"),
        false,
        false,
        false,
    );
    let quoted_old = r#""a/dir with space/quote\"back\\slash\nname.txt""#;
    let quoted_new = r#""b/dir with space/quote\"back\\slash\nname.txt""#;
    let expected =
        format!("diff --git {quoted_old} {quoted_new}\n--- {quoted_old}\n+++ {quoted_new}\n");
    assert_eq!(unix_special_header, expected);

    #[cfg(not(windows))]
    {
        let special = diff_blobs(
            Path::new("dir with space/quote\"back\\slash\nname.txt"),
            b"old\n",
            b"new\n",
        )
        .unwrap();
        assert!(special.patch.starts_with(&expected), "{:?}", special.patch);
    }
}

#[test]
fn full_patch_retains_entire_file_while_patch_uses_standard_context() {
    let before = (1..=20).map(|i| format!("line {i}\n")).collect::<String>();
    let after = (1..=20)
        .map(|i| {
            if i == 10 {
                "line 10 changed\n".to_string()
            } else {
                format!("line {i}\n")
            }
        })
        .collect::<String>();
    let diff = diff_blobs(Path::new("long.txt"), before.as_bytes(), after.as_bytes()).unwrap();

    assert!(diff.patch.contains(" line 7\n"));
    assert!(!diff.patch.contains(" line 1\n"));
    assert!(!diff.patch.contains(" line 20\n"));

    assert!(diff.full_patch.contains("@@ -1,20 +1,20 @@\n"));
    assert!(diff.full_patch.contains(" line 1\n"));
    assert!(diff.full_patch.contains("-line 10\n+line 10 changed\n"));
    assert!(diff.full_patch.contains(" line 20\n"));
}

#[test]
fn truncates_huge_single_line_rows_without_altering_patches() {
    let mut huge_utf8 = "a".repeat(MAX_DISPLAY_LINE_BYTES - 1);
    huge_utf8.push('界'); // 3-byte char straddling MAX_DISPLAY_LINE_BYTES
    huge_utf8.push_str(&"b".repeat(512));
    let after = format!("{huge_utf8}\n");

    let diff = diff_blobs(Path::new("bundle.min.js"), b"old\n", after.as_bytes()).unwrap();
    let added_row = diff
        .rows
        .iter()
        .find_map(|row| match row {
            DiffRow::CodeLine {
                kind: LineKind::Added,
                content,
                ..
            } => Some(content.as_ref()),
            _ => None,
        })
        .expect("added row");

    assert!(added_row.contains("… [truncated "));
    assert!(added_row.len() < huge_utf8.len());
    assert!(diff.patch.contains(&huge_utf8));
    assert!(diff.full_patch.contains(&huge_utf8));
}

#[test]
fn emits_full_context_hunk_in_full_patch_for_identical_blobs() {
    let content = b"alpha\nbeta\ngamma\n";
    let diff = diff_blobs(Path::new("renamed.rs"), content, content).unwrap();
    assert_eq!(diff.added, 0);
    assert_eq!(diff.removed, 0);
    assert!(!diff.patch.contains("@@ "));
    assert!(
        diff.full_patch
            .contains("@@ -1,3 +1,3 @@\n alpha\n beta\n gamma\n")
    );
}

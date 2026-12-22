use std::path::Path;

use githunk_core::DiffDocumentFile as DiffFile;

use super::*;

#[test]
fn bottom_spacer_matches_vscode_viewport_minus_one_row() {
    use gpui_kit::px;
    assert_eq!(
        super::super::compute_bottom_spacer_height(px(600.0), px(20.0)),
        px(580.0)
    );
    assert_eq!(
        super::super::compute_bottom_spacer_height(px(16.0), px(20.0)),
        px(0.0)
    );
    assert_eq!(
        super::super::compute_bottom_spacer_rows(px(600.0), px(20.0)),
        29
    );
    assert_eq!(
        super::super::compute_bottom_spacer_rows(px(615.0), px(20.0)),
        29
    );
    assert_eq!(
        super::super::compute_bottom_spacer_rows(px(20.0), px(20.0)),
        0
    );
    assert_eq!(
        super::super::compute_bottom_spacer_rows(px(10.0), px(20.0)),
        0
    );
}

#[test]
fn bottom_spacer_border_mask_x_range_excludes_vertical_scrollbar_track() {
    use gpui_kit::px;
    let sb = gpui_kit::component::scroll::Scrollbar::width();

    // Full-width (Unified / File Preview) and Split right-pane spacers stop
    // before the vertical scrollbar track so the thumb is never bisected.
    assert_eq!(
        super::super::bottom_spacer_border_mask_x_range(px(0.0), px(900.0), px(0.0), px(900.0), sb),
        Some((px(0.0), px(900.0) - sb))
    );
    assert_eq!(
        super::super::bottom_spacer_border_mask_x_range(
            px(450.0),
            px(900.0),
            px(0.0),
            px(900.0),
            sb
        ),
        Some((px(450.0), px(900.0) - sb))
    );

    // Split left-pane spacer is already left of the scrollbar and stays intact.
    assert_eq!(
        super::super::bottom_spacer_border_mask_x_range(px(0.0), px(449.0), px(0.0), px(900.0), sb),
        Some((px(0.0), px(449.0)))
    );

    // Very narrow viewport produces no mask quad.
    assert_eq!(
        super::super::bottom_spacer_border_mask_x_range(px(0.0), sb, px(0.0), sb, sb),
        None
    );
}

#[test]
fn split_empty_side_matches_added_and_deleted_single_file_split_diffs() {
    let added_diff = githunk_core::diff_engine::diff_blobs_with_presence(
        Path::new("src/new_file.rs"),
        None,
        Some(b"fn hello() {}\n".as_slice()),
    )
    .unwrap();
    let added_files = DiffFile::parse(&added_diff.patch).unwrap();
    assert_eq!(
        super::super::split_empty_side(DiffMode::Split, &added_files),
        Some(super::super::SplitEmptySide::Left)
    );
    assert_eq!(
        super::super::split_empty_side(DiffMode::Unified, &added_files),
        None
    );

    let deleted_diff = githunk_core::diff_engine::diff_blobs_with_presence(
        Path::new("src/old_file.rs"),
        Some(b"fn goodbye() {}\n".as_slice()),
        None,
    )
    .unwrap();
    let deleted_files = DiffFile::parse(&deleted_diff.patch).unwrap();
    assert_eq!(
        super::super::split_empty_side(DiffMode::Split, &deleted_files),
        Some(super::super::SplitEmptySide::Right)
    );
    assert_eq!(
        super::super::split_empty_side(DiffMode::Unified, &deleted_files),
        None
    );

    let modified_diff =
        githunk_git_core::diff_contents(Path::new("src/existing.rs"), b"old\n", b"new\n").unwrap();
    let modified_files = DiffFile::parse(&modified_diff.patch).unwrap();
    assert_eq!(
        super::super::split_empty_side(DiffMode::Split, &modified_files),
        None
    );
}

#[test]
fn overview_marker_fractions_account_for_bottom_spacer_rows() {
    let (top_without_spacer, height_without_spacer) =
        super::super::compute_overview_marker_fractions(29, 30, 30, 0.0);
    let (top_with_spacer, height_with_spacer) =
        super::super::compute_overview_marker_fractions(29, 30, 30, 29.0);

    assert!((top_without_spacer - (29.0 / 30.0)).abs() < 1e-5);
    assert!((height_without_spacer - (1.0 / 30.0)).abs() < 1e-5);

    assert!((top_with_spacer - (29.0 / 59.0)).abs() < 1e-5);
    assert!((height_with_spacer - (1.0 / 59.0)).abs() < 1e-5);
    assert!(top_with_spacer < top_without_spacer);

    // Negative or zero denominators are handled safely.
    assert_eq!(
        super::super::compute_overview_marker_fractions(0, 1, 0, 0.0),
        (0.0, 0.0)
    );
    let (top_neg, height_neg) = super::super::compute_overview_marker_fractions(5, 10, 20, -10.0);
    assert!((top_neg - 0.25).abs() < 1e-5);
    assert!((height_neg - 0.25).abs() < 1e-5);
}

#[test]
fn overview_marker_opacity_is_translucent() {
    let opacity = std::hint::black_box(super::super::DIFF_OVERVIEW_MARKER_OPACITY);
    assert!(
        opacity > 0.2 && opacity <= 0.5,
        "overview marker opacity should be subtly translucent, got {opacity}",
    );
}

#[test]
fn split_divider_seam_x_aligns_with_left_pane_right_border() {
    use gpui_kit::px;
    assert_eq!(
        super::super::split_divider_seam_x(px(10.0), px(800.0), 0.5),
        Some(px(409.0))
    );
    assert_eq!(
        super::super::split_divider_seam_x(px(0.0), px(1.0), 0.5),
        None
    );
}

#[test]
fn bottom_spacer_opposite_pane_x_range_excludes_seam_and_scrollbar() {
    use gpui_kit::px;
    let sb = px(12.0);
    assert_eq!(
        super::super::bottom_spacer_opposite_pane_x_range(
            super::super::SplitEmptySide::Left,
            px(409.0),
            px(10.0),
            px(810.0),
            sb,
        ),
        Some((px(10.0), px(409.0)))
    );
    assert_eq!(
        super::super::bottom_spacer_opposite_pane_x_range(
            super::super::SplitEmptySide::Right,
            px(409.0),
            px(10.0),
            px(810.0),
            sb,
        ),
        Some((px(410.0), px(798.0)))
    );
    assert_eq!(
        super::super::bottom_spacer_opposite_pane_x_range(
            super::super::SplitEmptySide::Left,
            px(10.0),
            px(10.0),
            px(810.0),
            sb,
        ),
        None
    );
    assert_eq!(
        super::super::bottom_spacer_opposite_pane_x_range(
            super::super::SplitEmptySide::Right,
            px(798.0),
            px(10.0),
            px(810.0),
            sb,
        ),
        None
    );
}

#[test]
fn split_bottom_spacer_empty_opposite_side_detects_unpaired_trailing_lines() {
    // Trailing pure additions (D=0, A=3): left cell stretches gray.
    let trailing_add_patch = concat!(
        "diff --git a/.cargo/config.toml b/.cargo/config.toml\n",
        "--- a/.cargo/config.toml\n",
        "+++ b/.cargo/config.toml\n",
        "@@ -7,3 +7,6 @@\n",
        " \n",
        " [target.wasm32-unknown-unknown]\n",
        " rustflags = []\n",
        "+\n",
        "+[env]\n",
        "+MACOSX_DEPLOYMENT_TARGET = \"13.0\"\n",
    );
    let files = DiffFile::parse(trailing_add_patch).unwrap();
    assert_eq!(
        super::super::split_bottom_spacer_empty_opposite_side(
            DiffMode::Split,
            &files,
            Some(trailing_add_patch),
        ),
        Some(super::super::SplitEmptySide::Left)
    );
    assert_eq!(
        super::super::split_bottom_spacer_empty_opposite_side(
            DiffMode::Unified,
            &files,
            Some(trailing_add_patch),
        ),
        None
    );

    // Trailing mixed change run with A > D (D=1, A=3): last addition is unpaired on left.
    let more_adds_patch = concat!(
        "diff --git a/a.rs b/a.rs\n",
        "--- a/a.rs\n",
        "+++ b/a.rs\n",
        "@@ -1,2 +1,4 @@\n",
        " ctx\n",
        "-old\n",
        "+new1\n",
        "+new2\n",
        "+new3\n",
    );
    let files = DiffFile::parse(more_adds_patch).unwrap();
    assert_eq!(
        super::super::split_bottom_spacer_empty_opposite_side(
            DiffMode::Split,
            &files,
            Some(more_adds_patch),
        ),
        Some(super::super::SplitEmptySide::Left)
    );

    // Trailing pure deletions (D=2, A=0): right cell stretches gray.
    let trailing_del_patch = concat!(
        "diff --git a/a.rs b/a.rs\n",
        "--- a/a.rs\n",
        "+++ b/a.rs\n",
        "@@ -1,3 +1,1 @@\n",
        " ctx\n",
        "-old1\n",
        "-old2\n",
    );
    let files = DiffFile::parse(trailing_del_patch).unwrap();
    assert_eq!(
        super::super::split_bottom_spacer_empty_opposite_side(
            DiffMode::Split,
            &files,
            Some(trailing_del_patch),
        ),
        Some(super::super::SplitEmptySide::Right)
    );

    // Trailing mixed change run with D >= A > 0: last source line is paired with a deletion.
    for patch in [
        concat!(
            "diff --git a/a.rs b/a.rs\n",
            "--- a/a.rs\n",
            "+++ b/a.rs\n",
            "@@ -1,3 +1,2 @@\n",
            " ctx\n",
            "-old1\n",
            "-old2\n",
            "+new1\n",
        ),
        concat!(
            "diff --git a/a.rs b/a.rs\n",
            "--- a/a.rs\n",
            "+++ b/a.rs\n",
            "@@ -1,3 +1,3 @@\n",
            " ctx\n",
            "-old1\n",
            "-old2\n",
            "+new1\n",
            "+new2\n",
        ),
    ] {
        let files = DiffFile::parse(patch).unwrap();
        assert_eq!(
            super::super::split_bottom_spacer_empty_opposite_side(
                DiffMode::Split,
                &files,
                Some(patch),
            ),
            None
        );
    }

    // Trailing context line is paired on both sides.
    let trailing_ctx_patch = concat!(
        "diff --git a/a.rs b/a.rs\n",
        "--- a/a.rs\n",
        "+++ b/a.rs\n",
        "@@ -1,2 +1,3 @@\n",
        "+added\n",
        " ctx1\n",
        " ctx2\n",
    );
    let files = DiffFile::parse(trailing_ctx_patch).unwrap();
    assert_eq!(
        super::super::split_bottom_spacer_empty_opposite_side(
            DiffMode::Split,
            &files,
            Some(trailing_ctx_patch),
        ),
        None
    );

    // Trailing no-newline marker does not hide the unpaired change run.
    let no_newline_patch = concat!(
        "diff --git a/a.rs b/a.rs\n",
        "--- a/a.rs\n",
        "+++ b/a.rs\n",
        "@@ -1,1 +1,2 @@\n",
        " ctx\n",
        "+added\n",
        "\\ No newline at end of file\n",
    );
    let files = DiffFile::parse(no_newline_patch).unwrap();
    assert_eq!(
        super::super::split_bottom_spacer_empty_opposite_side(
            DiffMode::Split,
            &files,
            Some(no_newline_patch),
        ),
        Some(super::super::SplitEmptySide::Left)
    );

    // Multi-file patch inspects only the last file's trailing hunk.
    let multi_file_patch = format!("{trailing_add_patch}{trailing_del_patch}");
    let files = DiffFile::parse(&multi_file_patch).unwrap();
    assert_eq!(
        super::super::split_bottom_spacer_empty_opposite_side(
            DiffMode::Split,
            &files,
            Some(&multi_file_patch),
        ),
        Some(super::super::SplitEmptySide::Right)
    );
}

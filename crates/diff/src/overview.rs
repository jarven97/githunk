use gpui_kit::component::ThemeColor;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Entity, MouseButton, Pixels, div, px, relative};

use crate::document::{DiffDocumentFile, DisplayRowKind, ProjectedDiff};
use crate::state::NativeDiffState;
use crate::types::{DiffLinePosition, DiffSide, LineKind};

pub const DIFF_OVERVIEW_MARKER_OPACITY: f32 = 0.4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffOverviewKind {
    Added,
    Removed,
    Modified,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffOverviewMarker {
    pub start_row: usize,
    pub end_row: usize,
    pub file_headers_before: usize,
    pub kind: DiffOverviewKind,
    pub jump_pos: DiffLinePosition,
}

pub fn compute_overview_marker_fractions(
    start_row: usize,
    end_row: usize,
    total_rows: usize,
    bottom_spacer_rows: f32,
) -> (f32, f32) {
    let denom = total_rows as f32 + bottom_spacer_rows.max(0.0);
    if denom <= 0.0 {
        return (0.0, 0.0);
    }
    let top_frac = (start_row as f32 / denom).clamp(0.0, 0.99);
    let height_frac =
        ((end_row.saturating_sub(start_row)) as f32 / denom).clamp(0.0, 1.0 - top_frac);
    (top_frac, height_frac)
}

#[derive(Clone, Copy, Debug)]
pub struct OverviewMarkerLayout {
    pub total_rows: usize,
    pub total_file_headers: usize,
    pub row_height: Pixels,
    pub file_header_height: Pixels,
    pub bottom_spacer_rows: f32,
}

/// Computes `(top_frac, height_frac)` accounting for taller `FileHeader` rows
/// so overview ruler markers stay aligned with the scrollbar thumb in multi-file
/// diffs.
pub fn compute_overview_marker_fractions_weighted(
    start_row: usize,
    end_row: usize,
    file_headers_before: usize,
    layout: OverviewMarkerLayout,
) -> (f32, f32) {
    let rh = f32::from(layout.row_height).max(1.0);
    let extra_per_header = f32::from(layout.file_header_height) - rh;
    let total_height = (layout.total_rows as f32 + layout.bottom_spacer_rows.max(0.0)) * rh
        + layout.total_file_headers as f32 * extra_per_header;
    if total_height <= 0.0 {
        return (0.0, 0.0);
    }
    let start_y = start_row as f32 * rh + file_headers_before as f32 * extra_per_header;
    let marker_h = end_row.saturating_sub(start_row) as f32 * rh;
    let top_frac = (start_y / total_height).clamp(0.0, 0.99);
    let height_frac = (marker_h / total_height).clamp(0.0, 1.0 - top_frac);
    (top_frac, height_frac)
}

/// Returns the position of the first added or removed line across `files`.
pub fn first_change_position(files: &[DiffDocumentFile]) -> Option<DiffLinePosition> {
    for file in files {
        for hunk in &file.hunks {
            for line in &hunk.lines {
                match line.kind {
                    LineKind::Added => {
                        if let Some(new_line) = line.new_line {
                            return Some(DiffLinePosition::new(
                                file.path.as_str(),
                                DiffSide::Modified,
                                new_line,
                            ));
                        }
                    }
                    LineKind::Removed => {
                        if let Some(old_line) = line.old_line {
                            return Some(DiffLinePosition::new(
                                file.path.as_str(),
                                DiffSide::Original,
                                old_line,
                            ));
                        }
                    }
                    LineKind::Context => {}
                }
            }
        }
    }
    None
}

/// Extracts contiguous change markers directly from a [`ProjectedDiff`] so the
/// overview ruler stays aligned with collapsed files, context folds, and mode
/// switches without re-parsing raw unified patches.
pub fn extract_overview_markers(
    projected: &ProjectedDiff,
    files: &[DiffDocumentFile],
) -> (usize, Vec<DiffOverviewMarker>) {
    let mut total_rows = 0usize;
    let mut file_headers_seen = 0usize;
    let mut markers: Vec<DiffOverviewMarker> = Vec::new();
    let mut run_start: Option<usize> = None;
    let mut run_file_headers_before = 0usize;
    let mut run_has_add = false;
    let mut run_has_del = false;
    let mut run_jump: Option<DiffLinePosition> = None;

    let flush = |markers: &mut Vec<DiffOverviewMarker>,
                 run_start: &mut Option<usize>,
                 run_file_headers_before: &mut usize,
                 run_has_add: &mut bool,
                 run_has_del: &mut bool,
                 run_jump: &mut Option<DiffLinePosition>,
                 end_row: usize| {
        if let (Some(start), Some(jump_pos)) = (run_start.take(), run_jump.take()) {
            let kind = match (*run_has_add, *run_has_del) {
                (true, true) => DiffOverviewKind::Modified,
                (true, false) => DiffOverviewKind::Added,
                _ => DiffOverviewKind::Removed,
            };
            markers.push(DiffOverviewMarker {
                start_row: start,
                end_row: end_row.max(start + 1),
                file_headers_before: *run_file_headers_before,
                kind,
                jump_pos,
            });
        }
        *run_has_add = false;
        *run_has_del = false;
    };

    for (row_ix, row) in projected.rows.iter().enumerate() {
        if matches!(row.kind, DisplayRowKind::BottomSpacer) {
            break;
        }
        total_rows = row_ix + 1;
        let path = files.get(row.file_ix).map(|f| f.path.as_str());

        match &row.kind {
            DisplayRowKind::FileHeader { .. } => {
                flush(
                    &mut markers,
                    &mut run_start,
                    &mut run_file_headers_before,
                    &mut run_has_add,
                    &mut run_has_del,
                    &mut run_jump,
                    row_ix,
                );
                file_headers_seen += 1;
            }
            DisplayRowKind::UnifiedLine {
                kind: LineKind::Removed,
                old_line,
                new_line,
                ..
            } => {
                if run_start.is_none()
                    && let Some(path) = path
                {
                    let (side, line) = old_line
                        .map(|n| (DiffSide::Original, n))
                        .or_else(|| new_line.map(|n| (DiffSide::Modified, n)))
                        .unwrap_or((DiffSide::Original, 1));
                    run_start = Some(row_ix);
                    run_file_headers_before = file_headers_seen;
                    run_jump = Some(DiffLinePosition::new(path, side, line));
                }
                run_has_del = true;
            }
            DisplayRowKind::UnifiedLine {
                kind: LineKind::Added,
                new_line,
                old_line,
                ..
            } => {
                if run_start.is_none()
                    && let Some(path) = path
                {
                    let (side, line) = new_line
                        .map(|n| (DiffSide::Modified, n))
                        .or_else(|| old_line.map(|n| (DiffSide::Original, n)))
                        .unwrap_or((DiffSide::Modified, 1));
                    run_start = Some(row_ix);
                    run_file_headers_before = file_headers_seen;
                    run_jump = Some(DiffLinePosition::new(path, side, line));
                }
                run_has_add = true;
            }
            DisplayRowKind::SplitLine { left, right, .. } => {
                let left_del = left.as_ref().is_some_and(|c| c.kind == LineKind::Removed);
                let right_add = right.as_ref().is_some_and(|c| c.kind == LineKind::Added);
                if left_del || right_add {
                    if run_start.is_none()
                        && let Some(path) = path
                    {
                        let jump = if right_add {
                            right
                                .as_ref()
                                .map(|c| DiffLinePosition::new(path, DiffSide::Modified, c.line_no))
                        } else {
                            left.as_ref()
                                .map(|c| DiffLinePosition::new(path, DiffSide::Original, c.line_no))
                        };
                        if let Some(pos) = jump {
                            run_start = Some(row_ix);
                            run_file_headers_before = file_headers_seen;
                            run_jump = Some(pos);
                        }
                    }
                    run_has_del |= left_del;
                    run_has_add |= right_add;
                } else {
                    flush(
                        &mut markers,
                        &mut run_start,
                        &mut run_file_headers_before,
                        &mut run_has_add,
                        &mut run_has_del,
                        &mut run_jump,
                        row_ix,
                    );
                }
            }
            _ => {
                flush(
                    &mut markers,
                    &mut run_start,
                    &mut run_file_headers_before,
                    &mut run_has_add,
                    &mut run_has_del,
                    &mut run_jump,
                    row_ix,
                );
            }
        }
    }
    flush(
        &mut markers,
        &mut run_start,
        &mut run_file_headers_before,
        &mut run_has_add,
        &mut run_has_del,
        &mut run_jump,
        total_rows,
    );

    (total_rows, markers)
}

pub(crate) fn render_overview_strip(
    projected: &ProjectedDiff,
    diff_state: &Entity<NativeDiffState>,
    row_height: Pixels,
    bottom_spacer_rows: f32,
    colors: ThemeColor,
) -> Option<AnyElement> {
    let total_rows = projected.overview_total_rows;
    if total_rows == 0 || projected.overview_markers.is_empty() {
        return None;
    }
    let total_file_headers = projected.overview_total_file_headers;
    let state = diff_state.clone();
    Some(
        div()
            .debug_selector(|| "diff-overview-ruler".into())
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(4.0))
            .w(px(6.0))
            .children(projected.overview_markers.iter().map(|marker| {
                let (top_frac, height_frac) = compute_overview_marker_fractions_weighted(
                    marker.start_row,
                    marker.end_row,
                    marker.file_headers_before,
                    OverviewMarkerLayout {
                        total_rows,
                        total_file_headers,
                        row_height,
                        file_header_height: crate::viewport::FILE_HEADER_ROW_HEIGHT,
                        bottom_spacer_rows,
                    },
                );
                let color = match marker.kind {
                    DiffOverviewKind::Added => colors.success,
                    DiffOverviewKind::Removed => colors.danger,
                    DiffOverviewKind::Modified => colors.warning,
                };
                let state = state.clone();
                let jump_pos = marker.jump_pos.clone();
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(relative(top_frac))
                    .h(relative(height_frac))
                    .min_h(px(3.0))
                    .rounded_xs()
                    .bg(color.opacity(DIFF_OVERVIEW_MARKER_OPACITY))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        state.update(cx, |s, cx| s.scroll_to_line(jump_pos.clone(), cx));
                    })
            }))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{DiffDocument, ProjectionOptions, project_document};
    use crate::types::DiffMode;

    #[test]
    fn overview_marker_fractions_account_for_bottom_spacer_rows() {
        let (top_without_spacer, height_without_spacer) =
            compute_overview_marker_fractions(29, 30, 30, 0.0);
        let (top_with_spacer, height_with_spacer) =
            compute_overview_marker_fractions(29, 30, 30, 29.0);

        assert!((top_without_spacer - (29.0 / 30.0)).abs() < 1e-5);
        assert!((height_without_spacer - (1.0 / 30.0)).abs() < 1e-5);
        assert!((top_with_spacer - (29.0 / 59.0)).abs() < 1e-5);
        assert!((height_with_spacer - (1.0 / 59.0)).abs() < 1e-5);
        assert!(top_with_spacer < top_without_spacer);
        assert_eq!(compute_overview_marker_fractions(0, 1, 0, 0.0), (0.0, 0.0));
        let (top_neg, height_neg) = compute_overview_marker_fractions(5, 10, 20, -10.0);
        assert!((top_neg - 0.25).abs() < 1e-5);
        assert!((height_neg - 0.25).abs() < 1e-5);
    }

    #[test]
    fn extract_overview_markers_reads_projected_unified_and_split() {
        let patch = "\
diff --git a/src/a.rs b/src/a.rs
--- a/src/a.rs
+++ b/src/a.rs
@@ -1,5 +1,6 @@
 ctx1
-old_line
+new_line
 ctx2
+added_only
 ctx3
";
        let files = DiffDocumentFile::parse(patch).unwrap();
        let doc = DiffDocument::new(files.clone());

        let first = first_change_position(&files).expect("first change");
        assert_eq!(first.path(), "src/a.rs");
        assert_eq!(first.side(), DiffSide::Original);
        assert_eq!(first.line(), 2);

        let unified = project_document(
            &doc,
            &ProjectionOptions {
                mode: DiffMode::Unified,
                bottom_spacer: true,
                ..Default::default()
            },
        );
        let (total_u, markers_u) = extract_overview_markers(&unified, &files);
        assert_eq!(total_u, 6);
        assert_eq!(markers_u.len(), 2);
        assert_eq!(markers_u[0].kind, DiffOverviewKind::Modified);
        assert_eq!(markers_u[1].kind, DiffOverviewKind::Added);

        let split = project_document(
            &doc,
            &ProjectionOptions {
                mode: DiffMode::Split,
                bottom_spacer: true,
                ..Default::default()
            },
        );
        let (total_s, markers_s) = extract_overview_markers(&split, &files);
        assert_eq!(total_s, 5);
        assert_eq!(markers_s.len(), 2);
        assert_eq!(markers_s[0].kind, DiffOverviewKind::Modified);
        assert_eq!(markers_s[1].kind, DiffOverviewKind::Added);
    }

    #[test]
    fn overview_marker_fractions_account_for_file_header_heights() {
        let row_h = px(20.0);
        let header_h = px(30.0); // +10px per file header
        // 2 file headers total: row 5 has 1 header before it -> start_y = 5*20 + 10 = 110
        // total_height = 10*20 + 2*10 = 220
        let (top, height) = compute_overview_marker_fractions_weighted(
            5,
            6,
            1,
            OverviewMarkerLayout {
                total_rows: 10,
                total_file_headers: 2,
                row_height: row_h,
                file_header_height: header_h,
                bottom_spacer_rows: 0.0,
            },
        );
        assert!((top - 0.5).abs() < 1e-5);
        assert!((height - (20.0 / 220.0)).abs() < 1e-5);
        // 1 header before row 2 out of 10 rows total -> start_y = 50, total = 210
        let (top_asym, _) = compute_overview_marker_fractions_weighted(
            2,
            3,
            1,
            OverviewMarkerLayout {
                total_rows: 10,
                total_file_headers: 1,
                row_height: row_h,
                file_header_height: header_h,
                bottom_spacer_rows: 0.0,
            },
        );
        assert!((top_asym - (50.0 / 210.0)).abs() < 1e-5);
        assert!(top_asym > 0.2);
    }

    #[test]
    fn overview_marker_opacity_is_translucent() {
        let opacity = std::hint::black_box(DIFF_OVERVIEW_MARKER_OPACITY);
        assert!(opacity > 0.2 && opacity <= 0.5);
    }
}

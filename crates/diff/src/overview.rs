use gpui_kit::component::ThemeColor;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Bounds, DispatchPhase, Entity, HitboxBehavior, ListState, MouseButton,
    MouseDownEvent, Pixels, canvas, div, fill, point, px, size,
};

use crate::document::{DiffDocumentFile, DisplayRowKind, ProjectedDiff};
use crate::state::NativeDiffState;
use crate::types::{DiffLinePosition, DiffSide, LineKind};

pub const DIFF_OVERVIEW_MARKER_OPACITY: f32 = 0.25;
/// Matches `gpui_base::scrollbar::MIN_THUMB_SIZE` (`px(48.0)`).
const SCROLLBAR_MIN_THUMB_PX: f32 = 48.0;
/// Matches `gpui_base::scrollbar::THUMB_INSET` (`px(4.0)`).
const SCROLLBAR_THUMB_INSET_PX: f32 = 4.0;
const MIN_MARKER_HEIGHT_PX: f32 = 3.0;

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

/// Maps a vertical document coordinate `doc_y` (pixels from the top of the list)
/// to the exact Y coordinate on the vertical scrollbar track `[0, track_h]`
/// where `gpui_base::Scrollbar`'s thumb CENTER sits when `doc_y` is at the
/// vertical center of the viewport (`scroll = doc_y - viewport_h / 2`).
///
/// Mirrors `gpui_base::scrollbar::ThumbGeometry` (including its 48 px minimum
/// thumb length), so placing the scrollbar thumb center over an overview marker
/// always places that diff block at the vertical center of the viewport.
pub fn map_doc_y_to_scrollbar_track(
    doc_y: f32,
    viewport_h: f32,
    max_scroll_y: f32,
    track_h: f32,
) -> f32 {
    if track_h <= 0.0 || viewport_h <= 0.0 {
        return 0.0;
    }
    if max_scroll_y <= 0.5 {
        return ((doc_y / viewport_h) * track_h).clamp(0.0, track_h);
    }
    let content_h = viewport_h + max_scroll_y;
    let logical_thumb = ((viewport_h / content_h) * track_h)
        .max(SCROLLBAR_MIN_THUMB_PX)
        .min(track_h);
    let half_v = viewport_h * 0.5;
    let half_l = logical_thumb * 0.5;
    let travel = (track_h - logical_thumb).max(0.0);

    let y = doc_y.clamp(0.0, content_h);
    if y <= half_v {
        (y / half_v) * half_l
    } else if y >= content_h - half_v {
        let tail = y - (content_h - half_v);
        (track_h - half_l) + (tail / half_v) * half_l
    } else {
        half_l + ((y - half_v) / max_scroll_y) * travel
    }
}

/// Computes the vertical pixel span `(top_px, bottom_px)` of an overview marker
/// on a track of height `track_height`, aligned to `gpui_base::Scrollbar`'s live
/// thumb geometry so a marker in the middle of the scrollbar corresponds to a
/// diff block in the middle of the viewport.
pub fn compute_overview_marker_track_range(
    start_row: usize,
    end_row: usize,
    file_headers_before: usize,
    layout: OverviewMarkerLayout,
    viewport_height: Pixels,
    max_scroll_y: Pixels,
    track_height: Pixels,
) -> (f32, f32) {
    let track_h = f32::from(track_height);
    if track_h <= 0.0 {
        return (0.0, 0.0);
    }
    let rh = f32::from(layout.row_height).max(1.0);
    let extra_per_header = f32::from(layout.file_header_height) - rh;
    let est_total_h = (layout.total_rows as f32 + layout.bottom_spacer_rows.max(0.0)) * rh
        + layout.total_file_headers as f32 * extra_per_header;
    if est_total_h <= 0.0 {
        return (0.0, 0.0);
    }
    let start_y_est = start_row as f32 * rh + file_headers_before as f32 * extra_per_header;
    let end_y_est =
        end_row.max(start_row + 1) as f32 * rh + file_headers_before as f32 * extra_per_header;

    let vh = f32::from(viewport_height).max(track_h);
    let max_sy = f32::from(max_scroll_y).max(0.0);
    let actual_total_h = if max_sy > 0.5 {
        vh + max_sy
    } else {
        est_total_h
    };
    let scale = actual_total_h / est_total_h;
    let y0 = start_y_est * scale;
    let y1 = end_y_est * scale;

    let py0 = map_doc_y_to_scrollbar_track(y0, vh, max_sy, track_h);
    let py1 = map_doc_y_to_scrollbar_track(y1, vh, max_sy, track_h);
    let min_inset = SCROLLBAR_THUMB_INSET_PX.min(track_h * 0.5);
    let max_bottom = (track_h - min_inset).max(min_inset);
    let span = (py1 - py0).max(MIN_MARKER_HEIGHT_PX);
    let mid = (py0 + py1) * 0.5;
    let max_top = (max_bottom - span).max(min_inset);
    let top = (mid - span * 0.5).clamp(min_inset, max_top);
    let bottom = (top + span).min(max_bottom);
    (top, bottom)
}

/// Coalesces overlapping/adjacent markers of the same kind into flat pixel bands
/// so multi-file diffs with 100+ files and thousands of hunks paint in a single
/// lightweight pass without alpha stacking.
pub(crate) fn coalesce_overview_bands(
    markers: &[DiffOverviewMarker],
    layout: OverviewMarkerLayout,
    viewport_height: Pixels,
    max_scroll_y: Pixels,
    track_height: Pixels,
) -> Vec<(f32, f32, DiffOverviewKind)> {
    let mut bands: Vec<(f32, f32, DiffOverviewKind)> = Vec::with_capacity(markers.len().min(256));
    for marker in markers {
        let (top, bottom) = compute_overview_marker_track_range(
            marker.start_row,
            marker.end_row,
            marker.file_headers_before,
            layout,
            viewport_height,
            max_scroll_y,
            track_height,
        );
        if bottom <= top {
            continue;
        }
        if let Some(last) = bands.last_mut()
            && last.2 == marker.kind
            && top <= last.1 + 0.5
        {
            last.1 = last.1.max(bottom);
        } else {
            bands.push((top, bottom, marker.kind));
        }
    }
    bands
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
    projected: &std::sync::Arc<ProjectedDiff>,
    diff_state: &Entity<NativeDiffState>,
    list_state: &ListState,
    row_height: Pixels,
    bottom_spacer_rows: f32,
    colors: ThemeColor,
) -> Option<AnyElement> {
    let total_rows = projected.overview_total_rows;
    if total_rows == 0 || projected.overview_markers.is_empty() {
        return None;
    }
    let layout = OverviewMarkerLayout {
        total_rows,
        total_file_headers: projected.overview_total_file_headers,
        row_height,
        file_header_height: crate::viewport::FILE_HEADER_ROW_HEIGHT,
        bottom_spacer_rows,
    };
    let projected = std::sync::Arc::clone(projected);
    let state = diff_state.clone();
    let list_state = list_state.clone();

    Some(
        div()
            .debug_selector(|| "diff-overview-ruler".into())
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(4.0))
            .w(px(6.0))
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hitbox, window, _| {
                        if bounds.size.height <= px(0.0) || bounds.size.width <= px(0.0) {
                            return;
                        }
                        let viewport_h = list_state.viewport_bounds().size.height;
                        let max_scroll_y = list_state.max_offset_for_scrollbar().y;
                        let bands = coalesce_overview_bands(
                            &projected.overview_markers,
                            layout,
                            viewport_h,
                            max_scroll_y,
                            bounds.size.height,
                        );
                        for (top, bottom, kind) in bands {
                            let color = match kind {
                                DiffOverviewKind::Added => colors.success,
                                DiffOverviewKind::Removed => colors.danger,
                                DiffOverviewKind::Modified => colors.warning,
                            };
                            let rect = Bounds::new(
                                point(bounds.left(), bounds.top() + px(top)),
                                size(bounds.size.width, px((bottom - top).max(1.0))),
                            );
                            window.paint_quad(
                                fill(rect, color.opacity(DIFF_OVERVIEW_MARKER_OPACITY))
                                    .corner_radii(px(1.5)),
                            );
                        }

                        let state = state.clone();
                        let projected = std::sync::Arc::clone(&projected);
                        let hitbox_id = hitbox.id;
                        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble
                                || event.button != MouseButton::Left
                                || !hitbox_id.is_hovered(window)
                            {
                                return;
                            }
                            let click_y = f32::from(event.position.y - bounds.top());
                            let mut best: Option<(f32, usize, DiffLinePosition)> = None;
                            for marker in &projected.overview_markers {
                                let (top, bottom) = compute_overview_marker_track_range(
                                    marker.start_row,
                                    marker.end_row,
                                    marker.file_headers_before,
                                    layout,
                                    viewport_h,
                                    max_scroll_y,
                                    bounds.size.height,
                                );
                                let dist = if click_y >= top && click_y <= bottom {
                                    0.0
                                } else {
                                    (click_y - top).abs().min((click_y - bottom).abs())
                                };
                                if dist <= 8.0 && best.as_ref().is_none_or(|(d, _, _)| dist < *d) {
                                    let mid_row =
                                        (marker.start_row + marker.end_row.saturating_sub(1)) / 2;
                                    best = Some((dist, mid_row, marker.jump_pos.clone()));
                                }
                            }
                            if let Some((_, mid_row, jump_pos)) = best {
                                state.update(cx, |s, cx| {
                                    s.scroll_to_row_centered(mid_row, Some(jump_pos), cx);
                                });
                                cx.stop_propagation();
                            }
                        });
                    },
                )
                .size_full(),
            )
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
        assert!(opacity > 0.2 && opacity <= 0.35);
    }

    #[test]
    fn overview_marker_aligns_thumb_center_with_viewport_center_for_short_and_long_diffs() {
        // 1. Unclamped thumb: 100-line file (20px rows) + 380px bottom spacer, 400px viewport.
        //    Midpoint of scrollable range is scroll = 990px -> viewport center = 1190px (row 59..60).
        let layout_100 = OverviewMarkerLayout {
            total_rows: 100,
            total_file_headers: 0,
            row_height: px(20.0),
            file_header_height: px(30.0),
            bottom_spacer_rows: 19.0,
        };
        let (top, bottom) = compute_overview_marker_track_range(
            59,
            60,
            0,
            layout_100,
            px(400.0),
            px(1980.0),
            px(400.0),
        );
        let mid = (top + bottom) * 0.5;
        assert!(
            (mid - 200.0).abs() < 0.5,
            "middle diff block must sit at exact middle of 400px scrollbar (got mid={mid})"
        );

        // 2. Clamped 48px thumb: 3000-line file (20px rows) + 580px bottom spacer, 600px viewport.
        //    At scroll = 110px (viewport center = 410px, row 20..21), ThumbGeometry thumb center
        //    is 24.0 + (110 / 59980) * (600 - 48) = 25.012px.
        let layout_3000 = OverviewMarkerLayout {
            total_rows: 3000,
            total_file_headers: 0,
            row_height: px(20.0),
            file_header_height: px(30.0),
            bottom_spacer_rows: 29.0,
        };
        let (top_near, bottom_near) = compute_overview_marker_track_range(
            20,
            21,
            0,
            layout_3000,
            px(600.0),
            px(59980.0),
            px(600.0),
        );
        let mid_near = (top_near + bottom_near) * 0.5;
        let expected_thumb_center = 24.0 + (110.0 / 59980.0) * (600.0 - 48.0);
        assert!(
            (mid_near - expected_thumb_center).abs() < 0.5,
            "near-top marker on long file must match clamped 48px thumb center (got {mid_near}, expected {expected_thumb_center})"
        );

        //    Midpoint row 1514..1515 (y_mid = 30290 = 59980/2 + 300) sits at exact 300.0px.
        let (top_mid, bottom_mid) = compute_overview_marker_track_range(
            1514,
            1515,
            0,
            layout_3000,
            px(600.0),
            px(59980.0),
            px(600.0),
        );
        assert!(((top_mid + bottom_mid) * 0.5 - 300.0).abs() < 0.5);
    }

    #[test]
    fn coalesce_overview_bands_collapses_dense_multi_file_markers() {
        let mut markers = Vec::new();
        for i in 0..1000usize {
            markers.push(DiffOverviewMarker {
                start_row: i * 10,
                end_row: i * 10 + 2,
                file_headers_before: i / 8,
                kind: DiffOverviewKind::Added,
                jump_pos: DiffLinePosition::new("f.rs", DiffSide::Modified, i + 1),
            });
        }
        let bands = coalesce_overview_bands(
            &markers,
            OverviewMarkerLayout {
                total_rows: 10_000,
                total_file_headers: 125,
                row_height: px(20.0),
                file_header_height: px(30.0),
                bottom_spacer_rows: 29.0,
            },
            px(600.0),
            px(200_000.0),
            px(600.0),
        );
        assert!(
            bands.len() < markers.len() / 10,
            "dense markers should coalesce into few flat bands (got {} from {})",
            bands.len(),
            markers.len()
        );
    }
}

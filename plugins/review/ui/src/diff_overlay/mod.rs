mod inline_card;
mod popover;
#[cfg(test)]
mod tests;

pub use inline_card::render_review_inline_card;
pub use popover::render_review_gutter_popover;

use std::collections::HashMap;

use githunk_plugin_api::{DiffDecoration, DiffLinePosition, DiffLineRange, DiffSide};
use githunk_plugin_review_api::{ActiveDiffPopover, DiffPopoverMode, ReviewAnnotationData};
use gpui_kit::Hsla;
use gpui_kit::component::ThemeColor;

/// Structural role of a review gutter marker cell within single- or multi-line spans.
///
/// The interactive bubble always anchors on the bottom line (`max(start, end)`)
/// to match GitHub PR review placement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffGutterMarkerKind {
    Anchor { count: usize, continues_above: bool },
    RangeStart,
    RangeMiddle,
}

/// Formats a normalized 1-based line or inclusive line range label (`L3` or `L2–L5`).
pub fn format_diff_line_range_label(start: usize, end: usize) -> String {
    githunk_core::format_line_range_label(start, end)
}

/// Builds line-range background decorations for the currently open popover only.
///
/// Resting state returns an empty vector so unhovered code stays visually quiet.
pub fn build_diff_decorations(
    data: &[ReviewAnnotationData],
    active_popover: Option<&ActiveDiffPopover>,
    pending_range: Option<&DiffLineRange>,
    pending_accent: Option<Hsla>,
    editing_annotation_id: Option<&str>,
    colors: ThemeColor,
) -> Vec<DiffDecoration> {
    let Some(active) = active_popover else {
        return Vec::new();
    };
    if active.mode == DiffPopoverMode::Compose {
        if let Some(edit_id) = editing_annotation_id {
            let ranges: Vec<DiffDecoration> = data
                .iter()
                .filter(|item| item.id == edit_id)
                .map(|item| {
                    let start = item.line.min(item.end_line).max(1);
                    let end = item.line.max(item.end_line).max(start);
                    let accent = if item.resolved {
                        colors.muted_foreground
                    } else {
                        pending_accent.unwrap_or(colors.primary)
                    };
                    DiffDecoration::new(DiffLineRange::new(
                        item.path.clone(),
                        item.side,
                        start,
                        end,
                    ))
                    .with_background(accent.opacity(0.14))
                })
                .collect();
            if !ranges.is_empty() {
                return ranges;
            }
        }
        return pending_range
            .cloned()
            .map(|range| {
                let accent = pending_accent.unwrap_or(colors.primary);
                DiffDecoration::new(range).with_background(accent.opacity(0.14))
            })
            .into_iter()
            .collect();
    }
    let anchor = &active.anchor;
    data.iter()
        .filter(|item| {
            let start = item.line.min(item.end_line).max(1);
            let end = item.line.max(item.end_line).max(start);
            item.path == anchor.path()
                && item.side == anchor.side()
                && anchor.line() >= start
                && anchor.line() <= end
        })
        .map(|item| {
            let start = item.line.min(item.end_line).max(1);
            let end = item.line.max(item.end_line).max(start);
            let accent = if item.resolved {
                colors.muted_foreground
            } else {
                colors.primary
            };
            DiffDecoration::new(DiffLineRange::new(item.path.clone(), item.side, start, end))
                .with_background(accent.opacity(0.14))
        })
        .collect()
}

/// Projects review annotations onto sorted per-line marker positions and lookup groups.
pub fn build_diff_gutter_markers(
    data: &[ReviewAnnotationData],
    annotations_visible: bool,
    active_popover: Option<&ActiveDiffPopover>,
) -> (
    Vec<DiffLinePosition>,
    HashMap<DiffLinePosition, Vec<ReviewAnnotationData>>,
) {
    let mut groups: HashMap<DiffLinePosition, Vec<ReviewAnnotationData>> = HashMap::new();
    if annotations_visible {
        for item in data {
            let start = item.line.min(item.end_line).max(1);
            let end = item.line.max(item.end_line).max(start);
            for line in start..=end {
                let pos = DiffLinePosition::new(item.path.clone(), item.side, line);
                groups.entry(pos).or_default().push(item.clone());
            }
        }
    }
    if let Some(active) = active_popover {
        groups.entry(active.anchor.clone()).or_default();
    }
    let mut keys: Vec<DiffLinePosition> = groups.keys().cloned().collect();
    keys.sort_by(|a, b| {
        let side_rank = |side: DiffSide| match side {
            DiffSide::Original => 0u8,
            DiffSide::Modified => 1u8,
        };
        a.path()
            .cmp(b.path())
            .then_with(|| side_rank(a.side()).cmp(&side_rank(b.side())))
            .then_with(|| a.line().cmp(&b.line()))
    });
    (keys, groups)
}

/// Classifies a gutter marker cell as a bottom-line anchor, range start, or range middle.
pub fn classify_diff_gutter_marker(
    pos: &DiffLinePosition,
    comments: &[ReviewAnnotationData],
    active_popover: Option<&ActiveDiffPopover>,
) -> DiffGutterMarkerKind {
    let line = pos.line();
    let continues_above = comments
        .iter()
        .any(|c| c.line.min(c.end_line).max(1) < line);
    let is_compose_anchor = comments.is_empty()
        || active_popover
            .is_some_and(|active| &active.anchor == pos && active.mode == DiffPopoverMode::Compose);
    let ending_count = comments
        .iter()
        .filter(|c| c.line.max(c.end_line).max(1) == line)
        .count();

    if is_compose_anchor || ending_count > 0 {
        DiffGutterMarkerKind::Anchor {
            count: if ending_count > 0 {
                ending_count
            } else {
                comments.len()
            },
            continues_above,
        }
    } else if !continues_above {
        DiffGutterMarkerKind::RangeStart
    } else {
        DiffGutterMarkerKind::RangeMiddle
    }
}

/// Formats the header line label for a view popover (shared range or anchor line).
pub fn diff_popover_header_label(
    pos: &DiffLinePosition,
    comments: &[ReviewAnnotationData],
) -> String {
    if let Some(first) = comments.first() {
        let first_lo = first.line.min(first.end_line).max(1);
        let first_hi = first.line.max(first.end_line).max(first_lo);
        let all_same_range = comments.iter().all(|item| {
            let lo = item.line.min(item.end_line).max(1);
            let hi = item.line.max(item.end_line).max(lo);
            lo == first_lo && hi == first_hi
        });
        if all_same_range {
            return format_diff_line_range_label(first_lo, first_hi);
        }
    }
    format!("L{}", pos.line())
}

mod inline_card;
mod popover;
#[cfg(test)]
mod tests;

pub use inline_card::{ReviewInlineCardState, ReviewInlineCardView};
pub use popover::render_review_gutter_popover;

use std::collections::HashMap;

use crate::{ActiveDiffPopover, DiffPopoverMode, ReviewAnnotationData};
use githunk_plugin_api::{DiffDecoration, DiffLinePosition, DiffLineRange, DiffSide};
use gpui_kit::Hsla;
use gpui_kit::component::ThemeColor;

/// Structural role of a review gutter marker cell within single- or multi-line spans.
///
/// Multi-line annotations render a left-gutter `[` bracket with the interactive
/// comment bubble vertically centered at the midpoint line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffGutterMarkerKind {
    SingleAnchor {
        count: usize,
    },
    BracketTop,
    BracketMiddle,
    BracketBottom,
    BracketAnchor {
        count: usize,
        continues_above: bool,
        continues_below: bool,
        cap_top: bool,
        cap_bottom: bool,
    },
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

/// Classifies a gutter marker cell as a centered anchor bubble or `[` bracket segment.
pub fn classify_diff_gutter_marker(
    pos: &DiffLinePosition,
    comments: &[ReviewAnnotationData],
    active_popover: Option<&ActiveDiffPopover>,
) -> DiffGutterMarkerKind {
    let line = pos.line();
    let mut continues_above = false;
    let mut continues_below = false;
    let mut cap_top = false;
    let mut cap_bottom = false;
    let mut mid_count = 0usize;
    let mut has_multi_line = false;

    for c in comments {
        let start = c.line.min(c.end_line).max(1);
        let end = c.line.max(c.end_line).max(start);
        if start < line {
            continues_above = true;
        }
        if end > line {
            continues_below = true;
        }
        if start < end {
            has_multi_line = true;
            if start == line {
                cap_top = true;
            }
            if end == line {
                cap_bottom = true;
            }
        }
        let mid = start + (end - start) / 2;
        if mid == line {
            mid_count += 1;
        }
    }

    let is_compose_anchor = comments.is_empty()
        || active_popover
            .is_some_and(|active| &active.anchor == pos && active.mode == DiffPopoverMode::Compose);

    if is_compose_anchor || mid_count > 0 {
        let count = if mid_count > 0 {
            mid_count
        } else {
            comments.len()
        };
        if has_multi_line || continues_above || continues_below {
            DiffGutterMarkerKind::BracketAnchor {
                count,
                continues_above,
                continues_below,
                cap_top,
                cap_bottom,
            }
        } else {
            DiffGutterMarkerKind::SingleAnchor { count }
        }
    } else if !continues_above && continues_below {
        DiffGutterMarkerKind::BracketTop
    } else if continues_above && !continues_below {
        DiffGutterMarkerKind::BracketBottom
    } else {
        DiffGutterMarkerKind::BracketMiddle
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

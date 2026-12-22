mod popover;
#[cfg(test)]
mod tests;

pub use popover::render_review_gutter_popover;

use std::collections::HashMap;

use githunk_plugin_review_api::{
    ActiveDiffPopover, DiffPopoverMode, ReviewAnnotationData, ReviewCategory, ReviewSeverity,
    review_severity_color,
};
use gpui_kit::component::ThemeColor;
use gpui_kit::component::diff::{DiffDecoration, DiffLinePosition, DiffLineRange, DiffSide};
use gpui_kit::Hsla;

pub(super) const REVIEW_SEVERITIES: [ReviewSeverity; 4] = [
    ReviewSeverity::Blocker,
    ReviewSeverity::Major,
    ReviewSeverity::Suggestion,
    ReviewSeverity::Note,
];

pub(super) const REVIEW_CATEGORIES: [ReviewCategory; 7] = [
    ReviewCategory::Bug,
    ReviewCategory::Security,
    ReviewCategory::Performance,
    ReviewCategory::Design,
    ReviewCategory::Style,
    ReviewCategory::Test,
    ReviewCategory::General,
];

/// Structural role of a review gutter marker cell within single- or multi-line spans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffGutterMarkerKind {
    Anchor {
        count: usize,
        continues_above: bool,
        continues_below: bool,
    },
    RangeMiddle,
    RangeEnd,
}

/// Formats a normalized 1-based line or inclusive line range label (`L3` or `L2–L5`).
pub fn format_diff_line_range_label(start: usize, end: usize) -> String {
    let lo = start.min(end).max(1);
    let hi = start.max(end).max(lo);
    if hi > lo {
        format!("L{lo}–L{hi}")
    } else {
        format!("L{lo}")
    }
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
                        pending_accent.unwrap_or_else(|| review_severity_color(item.severity, colors))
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
                let accent = pending_accent.unwrap_or(colors.info);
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
            item.path == anchor.path().as_str()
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
                review_severity_color(item.severity, colors)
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
            .as_str()
            .cmp(b.path().as_str())
            .then_with(|| side_rank(a.side()).cmp(&side_rank(b.side())))
            .then_with(|| a.line().cmp(&b.line()))
    });
    (keys, groups)
}

/// Classifies a gutter marker cell as an anchor, middle continuation, or range end.
pub fn classify_diff_gutter_marker(
    pos: &DiffLinePosition,
    comments: &[ReviewAnnotationData],
    active_popover: Option<&ActiveDiffPopover>,
) -> DiffGutterMarkerKind {
    let line = pos.line();
    let continues_above = comments.iter().any(|c| c.line.min(c.end_line).max(1) < line);
    let continues_below = comments.iter().any(|c| {
        let start = c.line.min(c.end_line).max(1);
        let end = c.line.max(c.end_line).max(start);
        end > line
    });
    let is_compose_anchor = comments.is_empty()
        || active_popover
            .is_some_and(|active| &active.anchor == pos && active.mode == DiffPopoverMode::Compose);
    let has_starting_annotation = comments
        .iter()
        .any(|c| c.line.min(c.end_line).max(1) == line);

    if is_compose_anchor || has_starting_annotation {
        DiffGutterMarkerKind::Anchor {
            count: comments.len(),
            continues_above,
            continues_below,
        }
    } else if continues_below {
        DiffGutterMarkerKind::RangeMiddle
    } else {
        DiffGutterMarkerKind::RangeEnd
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

pub(super) fn severity_label(severity: ReviewSeverity) -> String {
    match severity {
        ReviewSeverity::Blocker => rust_i18n::t!("inspector.severity_blocker").into_owned(),
        ReviewSeverity::Major => rust_i18n::t!("inspector.severity_major").into_owned(),
        ReviewSeverity::Suggestion => rust_i18n::t!("inspector.severity_suggestion").into_owned(),
        ReviewSeverity::Note => rust_i18n::t!("inspector.severity_note").into_owned(),
    }
}

pub(super) fn category_label(category: ReviewCategory) -> String {
    match category {
        ReviewCategory::Bug => rust_i18n::t!("popover.category_bug").into_owned(),
        ReviewCategory::Security => rust_i18n::t!("popover.category_security").into_owned(),
        ReviewCategory::Performance => rust_i18n::t!("popover.category_performance").into_owned(),
        ReviewCategory::Design => rust_i18n::t!("popover.category_design").into_owned(),
        ReviewCategory::Style => rust_i18n::t!("popover.category_style").into_owned(),
        ReviewCategory::Test => rust_i18n::t!("popover.category_test").into_owned(),
        ReviewCategory::General => rust_i18n::t!("popover.category_general").into_owned(),
    }
}


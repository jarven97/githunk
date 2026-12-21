use std::collections::HashMap;
use std::rc::Rc;

use githunk_plugin_api::ServiceKey;
use gpui_kit::component::ThemeColor;
use gpui_kit::component::diff::{
    DiffDecoration, DiffGutterMarker, DiffLinePosition, DiffLineRange, DiffSide,
};
use gpui_kit::component::input::TextareaState;
use gpui_kit::{AnyElement, App, ElementId, Entity, Hsla, Pixels, Window};

use crate::{ReviewCategory, ReviewSeverity};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewPopoverMode {
    View,
    Compose,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveReviewPopover {
    pub anchor: DiffLinePosition,
    pub mode: ReviewPopoverMode,
}

/// A saved review comment projected onto a diff line or range.
#[derive(Clone)]
pub struct ReviewAnnotationData {
    pub id: String,
    pub path: String,
    pub side: DiffSide,
    pub line: usize,
    pub end_line: usize,
    pub severity: ReviewSeverity,
    pub category: ReviewCategory,
    pub resolved: bool,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewSnippetChipData {
    pub path: String,
    pub side: DiffSide,
    pub start_line: usize,
    pub end_line: usize,
    pub label: String,
    pub is_primary: bool,
}

#[derive(Clone)]
pub struct ReviewPopoverComposerData {
    pub target_label: String,
    pub comment_input: Entity<TextareaState>,
    pub severity: ReviewSeverity,
    pub category: ReviewCategory,
    pub is_editing: bool,
    pub editing_comment_id: Option<String>,
    pub resolved: bool,
    pub sibling_comments: Vec<ReviewAnnotationData>,
    pub snippets: Vec<ReviewSnippetChipData>,
    pub pending_range: Option<DiffLineRange>,
}

pub type ToggleReviewPopoverCallback = Rc<dyn Fn(DiffLinePosition, bool, &mut Window, &mut App)>;
pub type BeginLineCommentCallback = Rc<dyn Fn(DiffLinePosition, &mut Window, &mut App)>;
pub type CopyAnnotationCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type EditAnnotationCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type ToggleResolvedAnnotationCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type DeleteAnnotationCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type SetReviewSeverityCallback = Rc<dyn Fn(ReviewSeverity, &mut Window, &mut App)>;
pub type SetReviewCategoryCallback = Rc<dyn Fn(ReviewCategory, &mut Window, &mut App)>;
pub type SaveReviewCommentCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type CancelReviewCommentCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type StartAppendSnippetCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type RemoveSnippetCallback = Rc<dyn Fn(usize, &mut Window, &mut App)>;
pub type JumpSnippetCallback = Rc<dyn Fn(String, DiffSide, usize, &mut Window, &mut App)>;

/// Renderer service provided by the Code Review plugin for rendering Diff and
/// Blame inline review gutter markers and view/compose popovers.
pub trait ReviewDiffOverlayRenderer {
    fn render_gutter_popover(
        &self,
        pos: &DiffLinePosition,
        comments: &[ReviewAnnotationData],
        layer: &Rc<ReviewDiffLayer>,
        row_height: Pixels,
        colors: ThemeColor,
        cx: &App,
    ) -> AnyElement;
}

/// Service registry key exposing [`ReviewDiffOverlayRenderer`].
pub struct ReviewDiffOverlayRendererKey;

impl ServiceKey for ReviewDiffOverlayRendererKey {
    type Service = dyn ReviewDiffOverlayRenderer;
}

#[derive(Clone)]
pub struct ReviewDiffLayer {
    pub renderer: Rc<dyn ReviewDiffOverlayRenderer>,
    pub annotations: Vec<ReviewAnnotationData>,
    pub annotations_visible: bool,
    pub active_popover: Option<ActiveReviewPopover>,
    pub composer: Option<ReviewPopoverComposerData>,
    pub on_toggle_popover: ToggleReviewPopoverCallback,
    pub on_begin_line_comment: BeginLineCommentCallback,
    pub on_copy: CopyAnnotationCallback,
    pub on_edit: EditAnnotationCallback,
    pub on_toggle_resolved: ToggleResolvedAnnotationCallback,
    pub on_delete: DeleteAnnotationCallback,
    pub on_set_severity: SetReviewSeverityCallback,
    pub on_set_category: SetReviewCategoryCallback,
    pub on_save_comment: SaveReviewCommentCallback,
    pub on_cancel_comment: CancelReviewCommentCallback,
    pub on_start_append_snippet: StartAppendSnippetCallback,
    pub on_remove_snippet: RemoveSnippetCallback,
    pub on_jump_snippet: JumpSnippetCallback,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewGutterMarkerKind {
    Anchor {
        count: usize,
        continues_above: bool,
        continues_below: bool,
    },
    RangeMiddle,
    RangeEnd,
}

pub fn review_severity_rank(severity: ReviewSeverity) -> u8 {
    match severity {
        ReviewSeverity::Blocker => 4,
        ReviewSeverity::Major => 3,
        ReviewSeverity::Suggestion => 2,
        ReviewSeverity::Note => 1,
    }
}

pub fn review_severity_color(severity: ReviewSeverity, colors: ThemeColor) -> Hsla {
    match severity {
        ReviewSeverity::Blocker => colors.danger,
        ReviewSeverity::Major => colors.warning,
        ReviewSeverity::Suggestion => colors.info,
        ReviewSeverity::Note => colors.muted_foreground,
    }
}

pub fn format_review_line_range_label(start: usize, end: usize) -> String {
    let lo = start.min(end).max(1);
    let hi = start.max(end).max(lo);
    if hi > lo {
        format!("L{lo}–L{hi}")
    } else {
        format!("L{lo}")
    }
}

pub fn build_review_decorations(
    data: &[ReviewAnnotationData],
    active_popover: Option<&ActiveReviewPopover>,
    composer: Option<&ReviewPopoverComposerData>,
    colors: ThemeColor,
) -> Vec<DiffDecoration> {
    let Some(active) = active_popover else {
        return Vec::new();
    };
    if active.mode == ReviewPopoverMode::Compose {
        if let Some(c) = composer {
            if let Some(edit_id) = c.editing_comment_id.as_deref() {
                let accent = if c.resolved {
                    colors.muted_foreground
                } else {
                    review_severity_color(c.severity, colors)
                };
                let ranges: Vec<DiffDecoration> = data
                    .iter()
                    .filter(|item| item.id == edit_id)
                    .map(|item| {
                        let start = item.line.min(item.end_line).max(1);
                        let end = item.line.max(item.end_line).max(start);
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
            return c
                .pending_range
                .clone()
                .map(|range| DiffDecoration::new(range).with_background(colors.info.opacity(0.14)))
                .into_iter()
                .collect();
        }
        return Vec::new();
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

pub fn build_review_gutter_markers(
    data: &[ReviewAnnotationData],
    annotations_visible: bool,
    active_popover: Option<&ActiveReviewPopover>,
) -> (
    Vec<DiffGutterMarker>,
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
    let markers = keys
        .into_iter()
        .map(|pos| {
            let count = groups.get(&pos).map(Vec::len).unwrap_or(0);
            let side_tag = match pos.side() {
                DiffSide::Original => "orig",
                DiffSide::Modified => "mod",
            };
            let id = ElementId::Name(
                format!("review-marker:{}:{side_tag}:{}", pos.path(), pos.line()).into(),
            );
            let label = if count > 0 {
                format!("L{} ({count})", pos.line())
            } else {
                format!("L{}", pos.line())
            };
            DiffGutterMarker::new(id, pos).with_label(label)
        })
        .collect();
    (markers, groups)
}

pub fn classify_review_gutter_marker(
    pos: &DiffLinePosition,
    comments: &[ReviewAnnotationData],
    active_popover: Option<&ActiveReviewPopover>,
) -> ReviewGutterMarkerKind {
    let line = pos.line();
    let continues_above = comments
        .iter()
        .any(|c| c.line.min(c.end_line).max(1) < line);
    let continues_below = comments.iter().any(|c| {
        let start = c.line.min(c.end_line).max(1);
        let end = c.line.max(c.end_line).max(start);
        end > line
    });
    let is_compose_anchor = comments.is_empty()
        || active_popover
            .is_some_and(|active| &active.anchor == pos && active.mode == ReviewPopoverMode::Compose);
    let has_starting_comment = comments
        .iter()
        .any(|c| c.line.min(c.end_line).max(1) == line);

    if is_compose_anchor || has_starting_comment {
        ReviewGutterMarkerKind::Anchor {
            count: comments.len(),
            continues_above,
            continues_below,
        }
    } else if continues_below {
        ReviewGutterMarkerKind::RangeMiddle
    } else {
        ReviewGutterMarkerKind::RangeEnd
    }
}

pub fn review_view_popover_header_label(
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
            return format_review_line_range_label(first_lo, first_hi);
        }
    }
    format!("L{}", pos.line())
}

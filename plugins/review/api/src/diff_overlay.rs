use std::rc::Rc;

use githunk_plugin_api::{DiffLinePosition, DiffLineRange, DiffSide};
use gpui_kit::component::ThemeColor;
use gpui_kit::component::input::TextareaState;
use gpui_kit::{App, Entity, Hsla, Window};

pub use githunk_plugin_api::{
    DiffDecoration, DiffOverlayLayer, GutterMarkerRenderFn, InlineWidgetRenderFn,
};

use crate::{ReviewCategory, ReviewSeverity};

/// Mode of an inline review gutter popover anchored to a diff line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffPopoverMode {
    View,
    Compose,
}

/// Active inline review gutter popover state (anchor line + mode).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveDiffPopover {
    pub anchor: DiffLinePosition,
    pub mode: DiffPopoverMode,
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

/// Review-specific overlay context captured by the Code Review plugin's
/// diff gutter marker renderer closure.
#[derive(Clone)]
pub struct ReviewOverlayContext {
    pub review_comments: Vec<ReviewAnnotationData>,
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

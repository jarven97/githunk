use std::rc::Rc;

use githunk_plugin_api::{DiffLinePosition, DiffLineRange, DiffSide};
use gpui_kit::{App, Entity, Window};

pub use githunk_plugin_api::{
    DiffDecoration, DiffOverlayLayer, GutterMarkerRenderFn, InlineWidgetRenderFn,
};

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
    pub resolved: bool,
    pub body: String,
    pub original_lines: Vec<String>,
}

#[derive(Clone)]
pub struct ReviewPopoverComposerData {
    pub target_label: String,
    pub comment_input: Entity<gpui_kit::component::input::TextareaState>,
    pub is_editing: bool,
    pub editing_comment_id: Option<String>,
    pub resolved: bool,
    pub sibling_comments: Vec<ReviewAnnotationData>,
    pub pending_range: Option<DiffLineRange>,
    pub original_lines: Vec<String>,
}

pub type ToggleReviewPopoverCallback = Rc<dyn Fn(DiffLinePosition, bool, &mut Window, &mut App)>;
pub type BeginLineCommentCallback = Rc<dyn Fn(DiffLinePosition, &mut Window, &mut App)>;
pub type CopyAnnotationCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type EditAnnotationCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type ToggleResolvedAnnotationCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type DeleteAnnotationCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type ApplySuggestionCallback = Rc<dyn Fn(String, String, &mut Window, &mut App)>;
pub type SaveReviewCommentCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type CancelReviewCommentCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Review-specific overlay context captured by the Code Review plugin's
/// diff gutter marker renderer closure.
#[derive(Clone)]
pub struct ReviewOverlayContext {
    pub review_comments: Vec<ReviewAnnotationData>,
    pub composer: Option<ReviewPopoverComposerData>,
    pub can_apply_suggestion: bool,
    pub on_toggle_popover: ToggleReviewPopoverCallback,
    pub on_begin_line_comment: BeginLineCommentCallback,
    pub on_copy: CopyAnnotationCallback,
    pub on_edit: EditAnnotationCallback,
    pub on_toggle_resolved: ToggleResolvedAnnotationCallback,
    pub on_delete: DeleteAnnotationCallback,
    pub on_apply_suggestion: Option<ApplySuggestionCallback>,
    pub on_save_comment: SaveReviewCommentCallback,
    pub on_cancel_comment: CancelReviewCommentCallback,
}

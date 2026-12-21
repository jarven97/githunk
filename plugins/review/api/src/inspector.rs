use std::rc::Rc;

use githunk_plugin_api::ServiceKey;
use githunk_plugin_review_ledger::{ReviewComment, ReviewVerdict};
use gpui_kit::component::input::TextareaState;
use gpui_kit::{AnyElement, App, Entity, Window};

/// Filter controlling which comments are listed in the right-side Code Review
/// inspector section.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReviewCommentFilter {
    #[default]
    All,
    Unresolved,
    Blockers,
    Majors,
}

pub type ReviewVerdictCallback = Rc<dyn Fn(ReviewVerdict, &mut App)>;
pub type ReviewFilterCallback = Rc<dyn Fn(ReviewCommentFilter, &mut App)>;
pub type ReviewBoolCallback = Rc<dyn Fn(bool, &mut App)>;
pub type ReviewStringCallback = Rc<dyn Fn(String, &mut App)>;
pub type ReviewStringWindowCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type ReviewActionCallback = Rc<dyn Fn(&mut App)>;
pub type ReviewWindowActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Props passed to [`ReviewInspectorRenderer::render_pane_parts`] when
/// rendering the right-side Code Review inspector accordion section.
pub struct ReviewBarProps {
    pub collapsed: bool,
    pub verdict: ReviewVerdict,
    pub summary_input: Entity<TextareaState>,
    pub blockers: usize,
    pub majors: usize,
    pub suggestions: usize,
    pub notes: usize,
    pub can_advance_bookmark: bool,
    pub bookmark_advance: bool,
    pub bookmark_label: Option<String>,
    pub context_label: Option<String>,
    pub has_content: bool,
    pub finish_tab_active: bool,
    pub comment_filter: ReviewCommentFilter,
    pub annotations_visible: bool,
    pub comments: Vec<ReviewComment>,
}

/// Action callbacks passed to [`ReviewInspectorRenderer::render_pane_parts`].
pub struct ReviewBarCallbacks {
    pub on_toggle_collapsed: ReviewActionCallback,
    pub on_set_finish_tab: ReviewBoolCallback,
    pub on_set_filter: ReviewFilterCallback,
    pub on_set_verdict: ReviewVerdictCallback,
    pub on_jump_comment: ReviewStringWindowCallback,
    pub on_copy_comment: ReviewStringCallback,
    pub on_edit_comment: ReviewStringWindowCallback,
    pub on_toggle_resolved: ReviewStringCallback,
    pub on_delete_comment: ReviewStringCallback,
    pub on_toggle_bookmark: ReviewActionCallback,
    pub on_preview_markdown: ReviewWindowActionCallback,
    pub on_copy: ReviewActionCallback,
    pub on_export_markdown: ReviewActionCallback,
    pub on_export_multi_repo: ReviewWindowActionCallback,
    pub on_save: ReviewWindowActionCallback,
    pub on_toggle_annotations_visible: ReviewActionCallback,
}

/// Plugin-provided renderer for the right-side Code Review inspector section
/// (accordion header + scrollable body).
pub trait ReviewInspectorRenderer {
    fn render_pane_parts(
        &self,
        props: ReviewBarProps,
        callbacks: ReviewBarCallbacks,
        cx: &App,
    ) -> (AnyElement, AnyElement);
}

/// Service registry key exposing the active [`ReviewInspectorRenderer`]
/// provided by `ReviewPlugin` while active.
pub struct ReviewInspectorRendererKey;

impl ServiceKey for ReviewInspectorRendererKey {
    type Service = dyn ReviewInspectorRenderer;
}

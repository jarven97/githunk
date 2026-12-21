use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use githunk_core::{ImageDiff, ReviewCategory, ReviewSeverity, SubmoduleDiff};
use gpui_kit::component::diff::{
    DiffDecoration, DiffFile, DiffFileStatus, DiffLinePosition, DiffLineRange, DiffMode, DiffSide,
    DiffSpanHighlight, DiffState, DiffTextPosition,
};
use gpui_kit::component::input::TextareaState;
use gpui_kit::{AnyElement, App, ClickEvent, Context, Entity, Window};

use crate::ui::image_viewer::{ImageViewCallbacks, ImageViewState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitEmptySide {
    Left,
    Right,
}

pub fn split_empty_side(mode: DiffMode, files: &[DiffFile]) -> Option<SplitEmptySide> {
    if mode != DiffMode::Split {
        return None;
    }
    match files {
        [file] if file.status() == DiffFileStatus::Added => Some(SplitEmptySide::Left),
        [file] if file.status() == DiffFileStatus::Deleted => Some(SplitEmptySide::Right),
        _ => None,
    }
}

pub struct DiffViewerProps {
    pub selected_path: Option<PathBuf>,
    pub old_path: Option<PathBuf>,
    pub has_diff: bool,
    pub error: Option<String>,
    pub is_worktree: bool,
    pub has_change: bool,
    pub change_is_staged: bool,
    pub change_is_conflict: bool,
    pub added: u32,
    pub removed: u32,
    pub diff_state: Entity<DiffState>,
    pub busy: bool,
    pub staging_selected: bool,
    pub saving_resolved: bool,
    pub submodule: Option<SubmoduleDiff>,
    pub submodule_exists: bool,
    pub image: Option<ImageDiff>,
    pub markdown_preview: Option<Arc<String>>,
    pub markdown_before: Option<Arc<String>>,
    pub patch: Option<Arc<String>>,
    pub overview_patch: Option<Arc<String>>,
    pub active_hunk_index: usize,
    pub split_ratio: f32,
    pub markdown_preview_active: bool,
    pub full_context: bool,
    pub inline_mode: crate::settings::DiffInlineMode,
    pub search_open: bool,
    pub span_highlights: Vec<DiffSpanHighlight>,
    pub decorations: Vec<DiffDecoration>,
    pub selected_range: Option<DiffLineRange>,
    pub search_overlays: Vec<AnyElement>,
    pub image_view: ImageViewState,
    pub review: Option<ReviewDiffLayer>,
    pub blame: Option<BlameViewLayer>,
    pub file_history: Option<FileHistoryViewLayer>,
    pub conflict: Option<ConflictViewLayer>,
}

pub type ConflictModeCallback =
    Rc<dyn Fn(crate::settings::ConflictViewMode, &mut Window, &mut App)>;
pub type ConflictStepCallback = Rc<dyn Fn(bool, &mut Window, &mut App)>;
pub type ConflictApplyAllCallback =
    Rc<dyn Fn(crate::ui::ConflictHunkChoice, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct ConflictViewLayer {
    pub mode: crate::settings::ConflictViewMode,
    pub show_base: bool,
    pub inline_editing: bool,
    pub remaining_conflicted_files: usize,
    pub model: Option<crate::ui::ThreeWayConflictModel>,
    pub result_textarea: Entity<gpui_kit::component::input::EditorState>,
    pub cursor: Option<(crate::ui::ConflictSide, usize)>,
    pub focus_handle: Option<gpui_kit::FocusHandle>,
    pub current_scroll: crate::ui::ConflictPaneScroll,
    pub incoming_scroll: crate::ui::ConflictPaneScroll,
    pub on_set_mode: ConflictModeCallback,
    pub on_toggle_show_base: DiffClickCallback,
    pub on_toggle_inline_editing: crate::ui::ConflictActionCallback,
    pub on_undo: crate::ui::ConflictActionCallback,
    pub on_redo: crate::ui::ConflictActionCallback,
    pub on_step_unresolved: ConflictStepCallback,
    pub on_toggle_side: crate::ui::ConflictHunkSideCallback,
    pub on_set_choice: crate::ui::ConflictHunkChoiceCallback,
    pub on_apply_all: ConflictApplyAllCallback,
    pub on_sync_result_from_choices: crate::ui::ConflictActionCallback,
    pub on_click_line: crate::ui::ConflictLineClickCallback,
    pub on_select_word: crate::ui::ConflictWordSelectCallback,
    pub on_line_context_menu: Option<crate::ui::ConflictLineContextMenuCallback>,
}

pub type BlameOpenCommitCallback = Rc<dyn Fn([u8; 20], &mut Window, &mut App)>;
pub type BlameToggleLineCallback = Rc<dyn Fn(DiffLinePosition, &mut Window, &mut App)>;
pub type BlameCloseDetailCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type BlameAnnotatePreviousCallback = Rc<dyn Fn(PathBuf, String, &mut Window, &mut App)>;
pub type BlameRowContextMenuCallback = Rc<
    dyn Fn(
        usize,
        gpui_kit::component::menu::PopupMenu,
        &mut Window,
        &mut Context<gpui_kit::component::menu::PopupMenu>,
    ) -> gpui_kit::component::menu::PopupMenu,
>;
pub type FileHistorySelectionCallback = Rc<dyn Fn(usize, usize, &mut Window, &mut App)>;

pub type FileHistoryRevisionCallback = Rc<dyn Fn([u8; 20], PathBuf, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct FileHistoryViewLayer {
    pub open: bool,
    pub loading: bool,
    pub error: Option<String>,
    pub current_path: Option<PathBuf>,
    pub line_range: Option<(usize, usize)>,
    pub entries: Option<Arc<Vec<githunk_core::FileHistoryEntry>>>,
    pub selected_oid: Option<[u8; 20]>,
    pub expanded_oid: Option<[u8; 20]>,
    pub on_toggle: DiffClickCallback,
    pub on_open_selection: FileHistorySelectionCallback,
    pub on_clear_range: BlameCloseDetailCallback,
    pub on_close: BlameCloseDetailCallback,
    pub on_open_commit: BlameOpenCommitCallback,
    pub on_toggle_patch: BlameOpenCommitCallback,
    pub on_select_revision: FileHistoryRevisionCallback,
    pub on_compare_with_worktree: FileHistoryRevisionCallback,
    pub on_restore_version: FileHistoryRevisionCallback,
}

#[derive(Clone)]
pub struct BlameViewLayer {
    pub enabled: bool,
    pub loading: bool,
    pub error: Option<String>,
    pub file_blame: Option<Arc<githunk_core::FileBlame>>,
    pub expanded_line: Option<DiffLinePosition>,
    pub cursor_line: Option<usize>,
    pub focus_handle: Option<gpui_kit::FocusHandle>,
    pub rev_override: Option<(PathBuf, String)>,
    pub can_go_back: bool,
    pub scroll_handle: gpui_kit::UniformListScrollHandle,
    pub on_toggle: DiffClickCallback,
    pub on_toggle_line: BlameToggleLineCallback,
    pub on_click_code_line: Option<BlameToggleLineCallback>,
    pub on_close_detail: BlameCloseDetailCallback,
    pub on_open_commit: BlameOpenCommitCallback,
    pub on_annotate_previous: BlameAnnotatePreviousCallback,
    pub on_blame_back: BlameCloseDetailCallback,
    pub on_blame_reset: BlameCloseDetailCallback,
    pub on_row_context_menu: Option<BlameRowContextMenuCallback>,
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

#[derive(Clone)]
pub struct ReviewDiffLayer {
    pub annotations: Vec<ReviewAnnotationData>,
    pub annotations_visible: bool,
    pub active_popover: Option<crate::app::review::ActiveReviewPopover>,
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

pub type DiffModeCallback = Rc<dyn Fn(Entity<DiffState>, DiffMode, &mut Window, &mut App)>;
pub type DiffInlineModeCallback =
    Rc<dyn Fn(Entity<DiffState>, crate::settings::DiffInlineMode, &mut Window, &mut App)>;
pub type DiffSplitRatioCallback = Rc<dyn Fn(f32, bool, &mut Window, &mut App)>;
pub type DiffStateCallback = Rc<dyn Fn(Entity<DiffState>, &mut Window, &mut App)>;
pub type DiffClickCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
pub type DiffPatchCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type DiffSubmoduleCallback = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;
pub type DiffTextHoverCallback = Rc<dyn Fn(&DiffTextPosition, &mut Window, &mut App)>;
pub type DiffLineHoverCallback = Rc<dyn Fn(Option<&DiffLinePosition>, &mut Window, &mut App)>;
pub type DiffLineClickCallback = Rc<dyn Fn(&DiffLinePosition, &mut Window, &mut App)>;
pub type DiffCodeMouseDownCallback = Rc<dyn Fn(bool, &mut Window, &mut App)>;
pub type DiffCodeMouseUpCallback = Rc<dyn Fn(bool, &mut Window, &mut App)>;
pub type DiffCodeHoverExitCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type DiffCodeContextMenuCallback = Rc<
    dyn Fn(
        gpui_kit::component::menu::PopupMenu,
        &mut Window,
        &mut Context<gpui_kit::component::menu::PopupMenu>,
    ) -> gpui_kit::component::menu::PopupMenu,
>;
pub type DiffSaveResolvedCallback = Rc<dyn Fn(PathBuf, String, &mut Window, &mut App)>;
pub type DiffSubmoduleConflictCallback =
    Rc<dyn Fn(PathBuf, githunk_core::SubmoduleConflictResolution, &mut Window, &mut App)>;
pub type DiffSelectHunkCallback = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct CodePointerCallbacks {
    pub on_line_hover: DiffLineHoverCallback,
    pub on_hover_exit: DiffCodeHoverExitCallback,
    pub on_mouse_down: DiffCodeMouseDownCallback,
    pub on_mouse_up: DiffCodeMouseUpCallback,
    pub on_context_menu: Option<DiffCodeContextMenuCallback>,
}

impl Default for CodePointerCallbacks {
    fn default() -> Self {
        Self {
            on_line_hover: Rc::new(|_, _, _| {}),
            on_hover_exit: Rc::new(|_, _| {}),
            on_mouse_down: Rc::new(|_, _, _| {}),
            on_mouse_up: Rc::new(|_, _, _| {}),
            on_context_menu: None,
        }
    }
}

pub struct DiffViewerCallbacks {
    pub on_set_mode: DiffModeCallback,
    pub on_set_split_ratio: DiffSplitRatioCallback,
    pub on_toggle_markdown_preview: DiffClickCallback,
    pub on_toggle_full_context: DiffStateCallback,
    pub on_set_inline_mode: DiffInlineModeCallback,
    pub on_toggle_search: DiffClickCallback,
    pub on_text_hover: DiffTextHoverCallback,
    pub on_line_click: DiffLineClickCallback,
    pub pointer: CodePointerCallbacks,
    pub on_copy_patch: DiffPatchCallback,
    pub on_enter_submodule: DiffSubmoduleCallback,
    pub on_resolve_submodule_conflict: DiffSubmoduleConflictCallback,
    pub on_stage_selected: DiffClickCallback,
    pub on_select_hunk: DiffSelectHunkCallback,
    pub on_stage_patch: DiffPatchCallback,
    pub on_unstage_patch: DiffPatchCallback,
    pub on_discard_patch: DiffPatchCallback,
    pub on_save_resolved: DiffSaveResolvedCallback,
    pub on_close: DiffClickCallback,
    pub image_view: ImageViewCallbacks,
    pub on_request_redraw: Option<super::super::RedrawCallback>,
}

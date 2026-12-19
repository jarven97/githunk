use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use githunk_git_types::{ImageDiff, SubmoduleDiff};
use githunk_review_ledger::{ReviewCategory, ReviewSeverity};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::{SelectableText, TestSupportExt as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::diff::{
    Diff, DiffAnnotation, DiffConflictResolution, DiffDecoration, DiffFile, DiffFileStatus,
    DiffGutterMarker, DiffHunkSeparator, DiffLinePosition, DiffLineRange, DiffMode, DiffSide,
    DiffSpanHighlight, DiffState, DiffTextPosition,
};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, Selectable as _, Sizable as _, ThemeColor,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    Anchor, AnyElement, App, Bounds, ClickEvent, Element, ElementId, Entity, Focusable,
    GlobalElementId, InputEvent as _, InspectorElementId, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, Position, ScrollDelta, ScrollEvent, SharedString,
    Style, Window, div, point, px, relative, rems, size,
};

use crate::ui::image_viewer::{ImageViewCallbacks, ImageViewState, render_image_diff_view};

pub const DIFF_BOTTOM_SPACER_ID: &str = "diff-bottom-spacer";
pub const DIFF_BOTTOM_SCROLL_SPACE_FALLBACK: f32 = 320.0;
const BLAME_BOTTOM_SPACER_ROWS_FALLBACK: usize = 12;

#[derive(Clone, Copy)]
struct ViewportMetrics {
    height: Pixels,
    row_height: Pixels,
}

thread_local! {
    static VIEWPORT_METRICS: RefCell<HashMap<&'static str, ViewportMetrics>> = RefCell::new(HashMap::new());
}

/// Matches `gpui-component`'s Diff row height calculation (`font_size * 1.6`).
pub fn diff_row_height(window: &Window, cx: &App) -> Pixels {
    let rem = window.rem_size();
    let font_size = rem * (f32::from(cx.theme().mono_font_size) / 16.0);
    font_size * 1.6
}

/// VS Code `editor.scrollBeyondLastLine` spacing: viewport height minus one row.
pub fn compute_bottom_spacer_height(viewport_height: Pixels, row_height: Pixels) -> Pixels {
    (viewport_height - row_height).max(px(0.0))
}

/// VS Code-style blank trailing row count for uniform-height lists (Blame view).
pub fn compute_bottom_spacer_rows(viewport_height: Pixels, row_height: Pixels) -> usize {
    if row_height <= px(0.0) || viewport_height <= row_height {
        return 0;
    }
    ((f32::from(viewport_height) / f32::from(row_height)).floor() as usize).saturating_sub(1)
}

fn record_viewport_metrics(
    key: &'static str,
    height: Pixels,
    row_height: Pixels,
    on_change: Option<&super::RedrawCallback>,
    window: &mut Window,
    cx: &mut App,
) {
    if height <= px(0.0) {
        return;
    }
    let changed = VIEWPORT_METRICS.with(|map| {
        let mut map = map.borrow_mut();
        let prev = map.get(key).copied();
        if prev.is_some_and(|p| {
            (p.height - height).abs() <= px(1.0) && (p.row_height - row_height).abs() <= px(0.5)
        }) {
            false
        } else {
            map.insert(key, ViewportMetrics { height, row_height });
            true
        }
    });
    if changed {
        if let Some(cb) = on_change {
            cb(cx);
        } else {
            window.refresh();
        }
    }
}

pub fn bottom_spacer_height_for(key: &'static str) -> Pixels {
    VIEWPORT_METRICS.with(|map| {
        map.borrow()
            .get(key)
            .map(|m| compute_bottom_spacer_height(m.height, m.row_height))
            .unwrap_or_else(|| px(DIFF_BOTTOM_SCROLL_SPACE_FALLBACK))
    })
}

pub fn bottom_spacer_rows_for(key: &'static str) -> usize {
    VIEWPORT_METRICS.with(|map| {
        map.borrow()
            .get(key)
            .map(|m| compute_bottom_spacer_rows(m.height, m.row_height))
            .unwrap_or(BLAME_BOTTOM_SPACER_ROWS_FALLBACK)
    })
}

fn bottom_spacer_fractional_rows_for(key: &'static str, cx: &App) -> f32 {
    VIEWPORT_METRICS.with(|map| {
        if let Some(m) = map.borrow().get(key).copied()
            && m.row_height > px(0.0)
        {
            return f32::from(compute_bottom_spacer_height(m.height, m.row_height))
                / f32::from(m.row_height);
        }
        let row_height = (crate::app::current_code_diff_font_size_f32(cx) * 1.6).max(1.0);
        (DIFF_BOTTOM_SCROLL_SPACE_FALLBACK / row_height).max(0.0)
    })
}

/// Non-interactive observer that tracks a container's viewport height for
/// dynamic `viewport_height - row_height` bottom scroll space.
pub fn render_viewport_height_observer(
    key: &'static str,
    on_change: Option<super::RedrawCallback>,
) -> AnyElement {
    gpui_kit::canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let row_height = diff_row_height(window, cx);
            record_viewport_metrics(
                key,
                bounds.size.height,
                row_height,
                on_change.as_ref(),
                window,
                cx,
            );
        },
    )
    .absolute()
    .size_full()
    .into_any_element()
}

pub fn bottom_spacer_annotation(files: &[DiffFile]) -> Option<DiffAnnotation> {
    let last_file = files.last()?;
    if let Some((pos, _)) = last_file.source_lines().last() {
        Some(DiffAnnotation::line(DIFF_BOTTOM_SPACER_ID, pos))
    } else {
        Some(DiffAnnotation::file(
            DIFF_BOTTOM_SPACER_ID,
            last_file.path().clone(),
        ))
    }
}

pub type BottomSpacerBounds = Rc<std::cell::Cell<Option<Bounds<Pixels>>>>;

pub fn new_bottom_spacer_bounds() -> BottomSpacerBounds {
    Rc::new(std::cell::Cell::new(None))
}

pub fn render_bottom_spacer(
    surface_key: &'static str,
    background: gpui_kit::Hsla,
    bounds_slot: BottomSpacerBounds,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let pad = gpui_kit::rems(0.75).to_pixels(window.rem_size());
    let v_bleed = pad + px(1.0);
    let row_height = diff_row_height(window, cx);
    let spacer_height = VIEWPORT_METRICS.with(|map| {
        map.borrow()
            .get(surface_key)
            .map(|m| compute_bottom_spacer_height(m.height, row_height))
            .unwrap_or_else(|| px(DIFF_BOTTOM_SCROLL_SPACE_FALLBACK))
    });
    div()
        .relative()
        .ml(-pad)
        .mr(-pad)
        .mt(-v_bleed)
        .mb(-v_bleed)
        .h(spacer_height)
        .bg(background)
        .child(
            gpui_kit::canvas(
                |_, _, _| {},
                move |bounds, _, _, _| {
                    bounds_slot.set(Some(bounds));
                },
            )
            .absolute()
            .size_full(),
        )
        .into_any_element()
}

/// Computes the horizontal span `[left, right]` to mask `DiffAnnotation`'s
/// 1px top/bottom borders without painting over `Diff`'s right-edge vertical
/// scrollbar track and thumb.
pub fn bottom_spacer_border_mask_x_range(
    spacer_left: Pixels,
    spacer_right: Pixels,
    clip_left: Pixels,
    clip_right: Pixels,
    scrollbar_width: Pixels,
) -> Option<(Pixels, Pixels)> {
    let left = spacer_left.max(clip_left);
    let right = spacer_right.min(clip_right - scrollbar_width);
    (right > left).then_some((left, right))
}

pub fn split_divider_seam_x(
    clip_left: Pixels,
    clip_width: Pixels,
    split_ratio: f32,
) -> Option<Pixels> {
    (clip_width > px(1.0)).then(|| clip_left + clip_width * split_ratio - px(1.0))
}

/// Covers the 1px top and bottom borders painted by `gpui-component`'s
/// `DiffAnnotation` wrapper after its children, extends the split-view center
/// divider edge-to-edge during macOS rubber-band overscroll (or on short
/// files), and measures the viewport height for VS Code-style
/// `viewport_height - row_height` scroll space.
pub fn render_bottom_spacer_border_mask(
    surface_key: &'static str,
    bounds_slot: BottomSpacerBounds,
    background: gpui_kit::Hsla,
    split_divider: Option<(f32, gpui_kit::Hsla)>,
    full_height_split_divider: bool,
    on_change: Option<super::RedrawCallback>,
) -> AnyElement {
    gpui_kit::canvas(
        |_, _, _| {},
        move |clip_bounds, _, window, cx| {
            let row_height = diff_row_height(window, cx);
            record_viewport_metrics(
                surface_key,
                clip_bounds.size.height,
                row_height,
                on_change.as_ref(),
                window,
                cx,
            );
            let spacer = bounds_slot.get();
            if let Some(spacer) = spacer {
                let scrollbar_width = gpui_kit::component::scroll::Scrollbar::width();
                if let Some((left, right)) = bottom_spacer_border_mask_x_range(
                    spacer.left(),
                    spacer.right(),
                    clip_bounds.left(),
                    clip_bounds.right(),
                    scrollbar_width,
                ) {
                    let paint_strip = |y_start: Pixels, y_end: Pixels, window: &mut Window| {
                        let top = y_start.max(clip_bounds.top());
                        let bottom = y_end.min(clip_bounds.bottom());
                        if bottom > top {
                            window.paint_quad(gpui_kit::fill(
                                Bounds::new(point(left, top), size(right - left, bottom - top)),
                                background,
                            ));
                        }
                    };
                    paint_strip(spacer.top(), spacer.top() + px(2.0), window);
                    paint_strip(spacer.bottom() - px(2.0), spacer.bottom(), window);
                }
            }
            if let Some((split_ratio, border_color)) = split_divider
                && let Some(seam_x) =
                    split_divider_seam_x(clip_bounds.left(), clip_bounds.size.width, split_ratio)
            {
                let paint_seam = |y_start: Pixels, y_end: Pixels, window: &mut Window| {
                    let top = y_start.max(clip_bounds.top());
                    let bottom = y_end.min(clip_bounds.bottom());
                    if bottom > top {
                        window.paint_quad(gpui_kit::fill(
                            Bounds::new(point(seam_x, top), size(px(1.0), bottom - top)),
                            border_color,
                        ));
                    }
                };
                if full_height_split_divider {
                    // Single-file split diffs have no file headers, so keep the
                    // center vertical seam flush against both top and bottom
                    // viewport edges at rest and throughout macOS ScrollBounce.
                    paint_seam(clip_bounds.top(), clip_bounds.bottom(), window);
                } else if let Some(spacer) = spacer {
                    paint_seam(spacer.top(), spacer.top() + px(2.0), window);
                    paint_seam(spacer.bottom() - px(2.0), clip_bounds.bottom(), window);
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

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
    pub entries: Option<Arc<Vec<githunk_git_types::FileHistoryEntry>>>,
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
    pub file_blame: Option<Arc<githunk_git_types::FileBlame>>,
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

#[derive(Clone)]
pub struct ReviewPopoverComposerData {
    pub target_label: String,
    pub comment_input: Entity<TextareaState>,
    pub severity: ReviewSeverity,
    pub category: ReviewCategory,
    pub is_editing: bool,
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
    Rc<dyn Fn(PathBuf, githunk_git_types::SubmoduleConflictResolution, &mut Window, &mut App)>;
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
    pub on_request_redraw: Option<super::RedrawCallback>,
}

pub fn render_diff(
    props: DiffViewerProps,
    callbacks: DiffViewerCallbacks,
    cx: &App,
) -> impl IntoElement {
    let DiffViewerProps {
        selected_path,
        old_path,
        has_diff,
        error,
        is_worktree,
        has_change,
        change_is_staged,
        change_is_conflict,
        added,
        removed,
        diff_state,
        busy,
        staging_selected,
        saving_resolved,
        submodule,
        submodule_exists,
        image,
        markdown_preview,
        markdown_before,
        patch,
        overview_patch,
        active_hunk_index,
        split_ratio,
        markdown_preview_active,
        full_context,
        inline_mode,
        search_open,
        span_highlights,
        mut decorations,
        selected_range,
        search_overlays,
        image_view,
        review,
        blame,
        file_history,
        conflict,
    } = props;
    let mode = diff_state.read(cx).mode();
    let colors = cx.theme().colors;

    let path_label = selected_path
        .as_ref()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| crate::t!("diff.no_file_selected").to_string());
    let action_id = selected_path
        .as_ref()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();

    let has_markdown = markdown_preview.is_some() || markdown_before.is_some();
    let has_image = image.is_some();
    let is_submodule = submodule.is_some();
    let is_submodule_conflict = is_worktree && change_is_conflict && has_diff && is_submodule;
    let is_conflict_view =
        is_worktree && change_is_conflict && has_diff && !is_submodule && !has_image;
    let conflict_mode = conflict
        .as_ref()
        .map(|c| c.mode)
        .unwrap_or(crate::settings::ConflictViewMode::Inline);
    let showing_structured_conflict =
        is_conflict_view && conflict.as_ref().and_then(|c| c.model.as_ref()).is_some();
    let renamed_from = old_path
        .as_ref()
        .filter(|old| selected_path.as_deref() != Some(old.as_path()));
    let showing_markdown_preview =
        has_diff && has_markdown && markdown_preview_active && !is_conflict_view;
    let showing_image_visual = has_diff && has_image;
    let is_pure_rename = has_diff
        && renamed_from.is_some()
        && !is_submodule
        && !showing_image_visual
        && !showing_markdown_preview
        && !showing_structured_conflict
        && added == 0
        && removed == 0
        && diff_state
            .read(cx)
            .files()
            .iter()
            .all(|f| !f.has_changes());
    let showing_text_diff = has_diff
        && !is_submodule
        && !showing_markdown_preview
        && !showing_image_visual
        && !showing_structured_conflict
        && !is_pure_rename;
    let showing_blame_view = showing_text_diff && blame.as_ref().is_some_and(|b| b.enabled);

    let conflict_bar = is_conflict_view.then(|| {
        let state_ref = diff_state.read(cx);
        let conflict_file = state_ref
            .files()
            .first()
            .filter(|file| file.status() == DiffFileStatus::Conflicted);
        let conflict_path_str = conflict_file
            .map(|file| file.path().clone())
            .unwrap_or_default();

        let (total_conflicts, resolved_conflicts, all_resolved, resolved_text) =
            if showing_structured_conflict
                && let Some(model) = conflict.as_ref().and_then(|c| c.model.as_ref())
            {
                let total = model.total_conflicts();
                let resolved = model.resolved_conflicts();
                let ready = model.is_ready_to_save();
                let text = ready.then(|| model.live_result());
                (total, resolved, ready, text)
            } else {
                let total = conflict_file.map_or(0, |file| file.conflicts().len());
                let resolved = if total > 0 {
                    (0..total)
                        .filter(|&ix| {
                            state_ref
                                .conflict_resolution(&conflict_path_str, ix)
                                .is_some()
                        })
                        .count()
                } else {
                    0
                };
                let all = total == 0 || resolved == total;
                let text = (total > 0 && all)
                    .then(|| state_ref.resolved_text(&conflict_path_str))
                    .flatten();
                (total, resolved, all, text)
            };

        let status_color = if all_resolved {
            colors.success
        } else {
            colors.warning
        };
        let status_icon = if all_resolved {
            AssetIconName::Check
        } else {
            AssetIconName::TriangleAlert
        };
        let status_text = if total_conflicts == 0 {
            crate::t!("conflict.no_markers").to_string()
        } else if all_resolved {
            crate::t!("conflict.all_resolved", count = total_conflicts).to_string()
        } else {
            crate::t!(
                "conflict.progress",
                resolved = resolved_conflicts,
                total = total_conflicts
            )
            .to_string()
        };

        let remaining_files = conflict
            .as_ref()
            .map(|c| c.remaining_conflicted_files)
            .unwrap_or(0);
        let show_base = conflict.as_ref().is_some_and(|c| c.show_base);
        let has_base_stage = conflict
            .as_ref()
            .and_then(|c| c.model.as_ref())
            .is_some_and(|m| m.has_base_stage);

        let apply_all = |resolution: Option<DiffConflictResolution>,
                         choice: crate::ui::ConflictHunkChoice| {
            let state = diff_state.clone();
            let path = conflict_path_str.clone();
            let on_apply = conflict.as_ref().map(|c| c.on_apply_all.clone());
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                if showing_structured_conflict && let Some(on_apply) = on_apply.as_ref() {
                    on_apply(choice, window, cx);
                } else {
                    state.update(cx, |state, cx| {
                        for ix in 0..total_conflicts {
                            state.resolve_conflict(&path, ix, resolution, cx);
                        }
                    });
                }
            }
        };

        div()
            .debug_selector(|| "diff-conflict-bar".into())
            .flex_shrink_0()
            .px_3()
            .py_1p5()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .bg(status_color.opacity(0.08))
            .border_b_1()
            .border_color(colors.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .text_color(status_color)
                    .child(Icon::new(status_icon).size_3p5().text_color(status_color))
                    .child(status_text),
            )
            .when(remaining_files > 1, |bar| {
                bar.child(Tag::new().text_color(colors.muted_foreground).child(
                    crate::t!("conflict.queue_badge", remaining = remaining_files).to_string(),
                ))
            })
            .when_some(conflict.as_ref(), |bar, layer| {
                let on_mode_inline = layer.on_set_mode.clone();
                let on_mode_2plus1 = layer.on_set_mode.clone();
                let on_mode_3col = layer.on_set_mode.clone();
                let on_toggle_base = layer.on_toggle_show_base.clone();
                let on_prev_unresolved = layer.on_step_unresolved.clone();
                let on_next_unresolved = layer.on_step_unresolved.clone();
                bar.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_0p5()
                        .child(
                            Button::new("conflict-mode-inline")
                                .debug_selector(|| "conflict-mode-inline".into())
                                .label(crate::t!("conflict.mode_inline").to_string())
                                .when(
                                    conflict_mode == crate::settings::ConflictViewMode::Inline,
                                    |b| b.secondary(),
                                )
                                .when(
                                    conflict_mode != crate::settings::ConflictViewMode::Inline,
                                    |b| b.ghost(),
                                )
                                .compact()
                                .on_click(move |_, window, cx| {
                                    on_mode_inline(
                                        crate::settings::ConflictViewMode::Inline,
                                        window,
                                        cx,
                                    );
                                }),
                        )
                        .child(
                            Button::new("conflict-mode-2plus1")
                                .debug_selector(|| "conflict-mode-2plus1".into())
                                .label(crate::t!("conflict.mode_2plus1").to_string())
                                .when(
                                    conflict_mode == crate::settings::ConflictViewMode::TwoPlusOne,
                                    |b| b.secondary(),
                                )
                                .when(
                                    conflict_mode != crate::settings::ConflictViewMode::TwoPlusOne,
                                    |b| b.ghost(),
                                )
                                .compact()
                                .on_click(move |_, window, cx| {
                                    on_mode_2plus1(
                                        crate::settings::ConflictViewMode::TwoPlusOne,
                                        window,
                                        cx,
                                    );
                                }),
                        )
                        .child(
                            Button::new("conflict-mode-3col")
                                .debug_selector(|| "conflict-mode-3col".into())
                                .label(crate::t!("conflict.mode_3col").to_string())
                                .when(
                                    conflict_mode == crate::settings::ConflictViewMode::ThreeColumn,
                                    |b| b.secondary(),
                                )
                                .when(
                                    conflict_mode != crate::settings::ConflictViewMode::ThreeColumn,
                                    |b| b.ghost(),
                                )
                                .compact()
                                .on_click(move |_, window, cx| {
                                    on_mode_3col(
                                        crate::settings::ConflictViewMode::ThreeColumn,
                                        window,
                                        cx,
                                    );
                                }),
                        ),
                )
                .when(showing_structured_conflict, |bar| {
                    let inline_editing = layer.inline_editing;
                    let on_toggle_inline_edit = layer.on_toggle_inline_editing.clone();
                    let on_undo = layer.on_undo.clone();
                    let on_redo = layer.on_redo.clone();
                    let can_undo = layer.model.as_ref().is_some_and(|m| m.has_undo());
                    let can_redo = layer.model.as_ref().is_some_and(|m| m.has_redo());
                    bar.child(
                        Button::new("conflict-toggle-base")
                            .debug_selector(|| "conflict-toggle-base".into())
                            .label(crate::t!("conflict.show_base").to_string())
                            .when(show_base, |b| b.secondary())
                            .when(!show_base, |b| b.ghost())
                            .toggled(show_base)
                            .compact()
                            .disabled(!has_base_stage)
                            .tooltip(crate::t!("conflict.show_base_tooltip").to_string())
                            .on_click(move |event, window, cx| {
                                on_toggle_base(event, window, cx);
                            }),
                    )
                    .when(
                        conflict_mode == crate::settings::ConflictViewMode::Inline,
                        |bar| {
                            bar.child(
                                Button::new("conflict-toggle-inline-edit")
                                    .debug_selector(|| "conflict-toggle-inline-edit".into())
                                    .label(if inline_editing {
                                        crate::t!("conflict.back_to_hunks").to_string()
                                    } else {
                                        crate::t!("conflict.edit_inline").to_string()
                                    })
                                    .when(inline_editing, |b| b.secondary())
                                    .when(!inline_editing, |b| b.ghost())
                                    .toggled(inline_editing)
                                    .compact()
                                    .disabled(busy)
                                    .on_click(move |event, window, cx| {
                                        on_toggle_inline_edit(event, window, cx);
                                    }),
                            )
                        },
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_0p5()
                            .child(
                                Button::new("conflict-undo")
                                    .debug_selector(|| "conflict-undo".into())
                                    .label(crate::t!("conflict.undo").to_string())
                                    .ghost()
                                    .compact()
                                    .disabled(busy || !can_undo)
                                    .on_click(move |event, window, cx| {
                                        on_undo(event, window, cx);
                                    }),
                            )
                            .child(
                                Button::new("conflict-redo")
                                    .debug_selector(|| "conflict-redo".into())
                                    .label(crate::t!("conflict.redo").to_string())
                                    .ghost()
                                    .compact()
                                    .disabled(busy || !can_redo)
                                    .on_click(move |event, window, cx| {
                                        on_redo(event, window, cx);
                                    }),
                            ),
                    )
                })
                .when(total_conflicts > 0, |bar| {
                    bar.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_0p5()
                            .child(
                                Button::new("conflict-prev-unresolved")
                                    .debug_selector(|| "conflict-prev-unresolved".into())
                                    .icon(Icon::new(AssetIconName::ChevronUp).size_3())
                                    .ghost()
                                    .compact()
                                    .disabled(busy || all_resolved)
                                    .tooltip(crate::t!("conflict.prev_unresolved").to_string())
                                    .on_click(move |_, window, cx| {
                                        on_prev_unresolved(false, window, cx);
                                    }),
                            )
                            .child(
                                Button::new("conflict-next-unresolved")
                                    .debug_selector(|| "conflict-next-unresolved".into())
                                    .icon(Icon::new(AssetIconName::ChevronDown).size_3())
                                    .ghost()
                                    .compact()
                                    .disabled(busy || all_resolved)
                                    .tooltip(crate::t!("conflict.next_unresolved").to_string())
                                    .on_click(move |_, window, cx| {
                                        on_next_unresolved(true, window, cx);
                                    }),
                            ),
                    )
                })
            })
            .child(div().flex_1())
            .when(total_conflicts > 0, |bar| {
                bar.child(
                    Button::new("conflict-accept-all-current")
                        .label(crate::t!("conflict.accept_all_current").to_string())
                        .secondary()
                        .compact()
                        .disabled(busy)
                        .on_click(apply_all(
                            Some(DiffConflictResolution::Current),
                            crate::ui::ConflictHunkChoice::Current,
                        )),
                )
                .child(
                    Button::new("conflict-accept-all-incoming")
                        .label(crate::t!("conflict.accept_all_incoming").to_string())
                        .secondary()
                        .compact()
                        .disabled(busy)
                        .on_click(apply_all(
                            Some(DiffConflictResolution::Incoming),
                            crate::ui::ConflictHunkChoice::Incoming,
                        )),
                )
                .child(
                    Button::new("conflict-accept-all-both")
                        .label(crate::t!("conflict.accept_all_both").to_string())
                        .ghost()
                        .compact()
                        .disabled(busy)
                        .on_click(apply_all(
                            Some(DiffConflictResolution::Both),
                            crate::ui::ConflictHunkChoice::BothCurrentFirst,
                        )),
                )
                .child(
                    Button::new("conflict-reset-all")
                        .label(crate::t!("conflict.reset").to_string())
                        .ghost()
                        .compact()
                        .disabled(busy || resolved_conflicts == 0)
                        .on_click(apply_all(None, crate::ui::ConflictHunkChoice::Unresolved)),
                )
            })
            .child({
                let save_path = selected_path.clone();
                let on_save_resolved = callbacks.on_save_resolved.clone();
                let on_stage_selected = callbacks.on_stage_selected.clone();
                Button::new("conflict-save-and-stage")
                    .label(crate::t!("conflict.save_and_stage").to_string())
                    .primary()
                    .compact()
                    .loading(saving_resolved)
                    .disabled(busy || !all_resolved)
                    .on_click(move |event, window, cx| {
                        if let (Some(path), Some(text)) = (save_path.clone(), resolved_text.clone())
                        {
                            on_save_resolved(path, text, window, cx);
                        } else {
                            on_stage_selected(event, window, cx);
                        }
                    })
            })
    });

    let submodule_conflict_bar = is_submodule_conflict.then(|| {
        let path = selected_path.clone();
        let on_resolve = callbacks.on_resolve_submodule_conflict.clone();
        div()
            .debug_selector(|| "diff-submodule-conflict-bar".into())
            .flex_shrink_0()
            .px_3()
            .py_1p5()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .bg(colors.warning.opacity(0.08))
            .border_b_1()
            .border_color(colors.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(colors.warning)
                    .child(
                        Icon::new(AssetIconName::TriangleAlert)
                            .size_3p5()
                            .text_color(colors.warning),
                    )
                    .child(crate::t!("conflict.submodule_banner").to_string()),
            )
            .child(div().flex_1())
            .child(
                Button::new("submodule-conflict-accept-current")
                    .debug_selector(|| "submodule-conflict-accept-current".into())
                    .label(crate::t!("conflict.accept_current").to_string())
                    .secondary()
                    .compact()
                    .disabled(busy)
                    .on_click({
                        let path = path.clone();
                        let on_resolve = on_resolve.clone();
                        move |_, window, cx| {
                            if let Some(path) = path.clone() {
                                on_resolve(
                                    path,
                                    githunk_git_types::SubmoduleConflictResolution::Current,
                                    window,
                                    cx,
                                );
                            }
                        }
                    }),
            )
            .child(
                Button::new("submodule-conflict-accept-incoming")
                    .debug_selector(|| "submodule-conflict-accept-incoming".into())
                    .label(crate::t!("conflict.accept_incoming").to_string())
                    .secondary()
                    .compact()
                    .disabled(busy)
                    .on_click({
                        let path = path.clone();
                        let on_resolve = on_resolve.clone();
                        move |_, window, cx| {
                            if let Some(path) = path.clone() {
                                on_resolve(
                                    path,
                                    githunk_git_types::SubmoduleConflictResolution::Incoming,
                                    window,
                                    cx,
                                );
                            }
                        }
                    }),
            )
            .child(
                Button::new("submodule-conflict-use-worktree")
                    .debug_selector(|| "submodule-conflict-use-worktree".into())
                    .label(crate::t!("conflict.submodule_use_worktree").to_string())
                    .ghost()
                    .compact()
                    .disabled(busy || !submodule_exists)
                    .on_click(move |_, window, cx| {
                        if let Some(path) = path.clone() {
                            on_resolve(
                                path,
                                githunk_git_types::SubmoduleConflictResolution::WorkingTree,
                                window,
                                cx,
                            );
                        }
                    }),
            )
    });

    let content: AnyElement = if let Some(sub) = submodule {
        render_submodule_diff(
            selected_path.as_deref(),
            &sub,
            submodule_exists,
            is_submodule_conflict,
            callbacks.on_enter_submodule.clone(),
            colors,
        )
    } else if showing_image_visual {
        if let Some(image_diff) = image {
            render_image_diff_view(&image_diff, &image_view, callbacks.image_view, colors)
        } else {
            div().into_any_element()
        }
    } else if showing_markdown_preview {
        render_markdown_preview(
            markdown_before.as_ref(),
            markdown_preview.as_ref(),
            callbacks.on_request_redraw.clone(),
            colors,
        )
    } else if showing_structured_conflict
        && let Some(layer) = conflict.as_ref()
        && let Some(model) = layer.model.as_ref()
    {
        crate::ui::render_conflict_workspace(
            crate::ui::ConflictWorkspaceProps {
                path: selected_path.as_deref(),
                mode: layer.mode,
                show_base: layer.show_base,
                inline_editing: layer.inline_editing,
                busy,
                model,
                result_textarea: &layer.result_textarea,
                cursor: layer.cursor,
                focus_handle: layer.focus_handle.as_ref(),
                current_scroll: &layer.current_scroll,
                incoming_scroll: &layer.incoming_scroll,
                span_highlights: &span_highlights,
                search_overlays,
            },
            crate::ui::ConflictWorkspaceCallbacks {
                on_toggle_side: layer.on_toggle_side.clone(),
                on_set_choice: layer.on_set_choice.clone(),
                on_sync_result_from_choices: layer.on_sync_result_from_choices.clone(),
                on_toggle_inline_editing: layer.on_toggle_inline_editing.clone(),
                on_click_line: layer.on_click_line.clone(),
                on_select_word: layer.on_select_word.clone(),
                on_line_context_menu: layer.on_line_context_menu.clone(),
                on_request_redraw: callbacks.on_request_redraw.clone(),
            },
            colors,
            cx,
        )
    } else if showing_blame_view && let Some(blame_layer) = blame.as_ref() {
        render_idea_blame_container(
            selected_path.as_deref(),
            blame_layer,
            review.as_ref(),
            &span_highlights,
            &decorations,
            search_overlays,
            callbacks.on_request_redraw.clone(),
            colors,
            cx,
        )
    } else if is_pure_rename
        && let (Some(old), Some(new)) = (renamed_from, selected_path.as_ref())
    {
        let old_display = old.display().to_string();
        let new_display = new.display().to_string();
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .debug_selector(|| "diff-pure-rename-view".into())
            .child(
                div()
                    .w_full()
                    .max_w(px(560.0))
                    .p_5()
                    .rounded_lg()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.sidebar)
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_sm()
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .bg(colors.info.opacity(0.14))
                                    .text_color(colors.info)
                                    .child(crate::t!("diff.renamed_badge").to_string()),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(colors.foreground)
                                    .child(crate::t!("diff.renamed_no_changes_title").to_string()),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(crate::t!("diff.renamed_no_changes_desc").to_string()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .p_3()
                            .rounded_md()
                            .bg(colors.background)
                            .border_1()
                            .border_color(colors.border)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .w(px(56.0))
                                            .flex_shrink_0()
                                            .text_xs()
                                            .text_color(colors.muted_foreground)
                                            .child(crate::t!("diff.renamed_from").to_string()),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_xs()
                                            .text_color(colors.muted_foreground)
                                            .child(old_display),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .w(px(56.0))
                                            .flex_shrink_0()
                                            .text_xs()
                                            .text_color(colors.muted_foreground)
                                            .child(crate::t!("diff.renamed_to").to_string()),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_xs()
                                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                                            .text_color(colors.foreground)
                                            .child(new_display),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    } else if has_diff {
        let show_file_headers = diff_state.read(cx).files().len() > 1;
        let on_text_hover = callbacks.on_text_hover.clone();
        let on_line_click = callbacks.on_line_click.clone();
        let pointer = callbacks.pointer.clone();
        let overview_strip = overview_patch
            .as_deref()
            .or(patch.as_deref())
            .map(String::as_str)
            .and_then(|source| render_diff_overview_strip(source, &diff_state, colors, cx));
        let split_has_center_divider = mode == DiffMode::Split
            && diff_state.read(cx).files().last().is_some_and(|file| {
                !matches!(
                    file.status(),
                    DiffFileStatus::Unchanged | DiffFileStatus::Conflicted
                )
            });
        let empty_side = (!show_file_headers)
            .then(|| split_empty_side(mode, diff_state.read(cx).files()))
            .flatten();
        let mut diff_element = Diff::new(&diff_state)
            .size_full()
            .border_0()
            .horizontal_scrollbar_mode(gpui_kit::component::scroll::ScrollbarMode::Scrolling)
            .text_cursor(gpui_kit::CursorStyle::IBeam)
            .split_ratio(split_ratio)
            .header_visible(show_file_headers)
            .hunk_separator(DiffHunkSeparator::LineInfo)
            .span_highlights(span_highlights);

        if let Some(layer) = review {
            decorations.extend(build_review_decorations(
                &layer.annotations,
                layer.active_popover.as_ref(),
                layer.composer.as_ref(),
                colors,
            ));
            let (mut markers, groups) = build_review_gutter_markers(
                &layer.annotations,
                layer.annotations_visible,
                layer.active_popover.as_ref(),
            );
            // Reserve a constant marker lane width throughout review mode so
            // opening the first comment composer never shifts code horizontally.
            markers.push(DiffGutterMarker::new(
                "__review-lane-reserve",
                DiffLinePosition::new("", DiffSide::Modified, 1),
            ));
            let layer_rc = Rc::new(layer);
            let groups_rc = Rc::new(groups);
            diff_element = diff_element.gutter_markers(markers).render_gutter_marker(
                move |marker, window, cx| {
                    let pos = marker.position();
                    let Some(group) = groups_rc.get(pos) else {
                        return div().into_any_element();
                    };
                    let row_height =
                        window.rem_size() * (f32::from(cx.theme().mono_font_size) / 16.) * 1.6;
                    render_review_gutter_popover(
                        pos,
                        group,
                        &layer_rc,
                        row_height,
                        cx.theme().colors,
                        cx,
                    )
                },
            );
        }

        let mut annotations = Vec::new();
        if let Some(spacer) = bottom_spacer_annotation(diff_state.read(cx).files()) {
            annotations.push(spacer);
        }
        diff_element = diff_element.decorations(decorations);

        let spacer_bounds = new_bottom_spacer_bounds();
        if !annotations.is_empty() {
            let spacer_id = ElementId::Name(DIFF_BOTTOM_SPACER_ID.into());
            let spacer_bounds_for_ann = spacer_bounds.clone();
            diff_element = diff_element.annotations(annotations).render_annotation(
                move |annotation, window, cx| {
                    if annotation.id() == &spacer_id {
                        return render_bottom_spacer(
                            "diff",
                            cx.theme().colors.background,
                            spacer_bounds_for_ann.clone(),
                            window,
                            cx,
                        );
                    }
                    div().into_any_element()
                },
            );
        }
        let on_line_hover = pointer.on_line_hover.clone();
        let on_hover_exit = pointer.on_hover_exit.clone();
        let on_mouse_down = pointer.on_mouse_down.clone();
        let on_mouse_up = pointer.on_mouse_up.clone();
        let on_mouse_up_out = pointer.on_mouse_up.clone();
        let on_context_menu = pointer.on_context_menu.clone();
        let surface = div()
            .id("diff-code-surface")
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .on_hover(move |hovered, window, cx| {
                if !*hovered {
                    on_hover_exit(window, cx);
                }
            })
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                on_mouse_down(event.modifiers.shift, window, cx);
            })
            .on_mouse_up(MouseButton::Left, move |_, window, cx| {
                on_mouse_up(true, window, cx);
            })
            .on_mouse_up_out(MouseButton::Left, move |_, window, cx| {
                on_mouse_up_out(false, window, cx);
            })
            .child(
                diff_element
                    .on_text_hover(move |pos, _, window, cx| {
                        if let Some(pos) = pos {
                            on_text_hover(pos, window, cx);
                        }
                    })
                    .on_line_hover(move |pos, window, cx| {
                        on_line_hover(pos, window, cx);
                    })
                    .on_line_click(move |pos, _, window, cx| {
                        on_line_click(pos, window, cx);
                    }),
            )
            .when_some(empty_side, |container, side| {
                let bg = colors.background;
                let scrollbar_width = gpui_kit::component::scroll::Scrollbar::width();
                container.child(
                    gpui_kit::canvas(
                        |_, _, _| {},
                        move |clip_bounds, _, window, _| {
                            if clip_bounds.size.width <= px(1.0)
                                || clip_bounds.size.height <= px(0.0)
                            {
                                return;
                            }
                            let divider_x =
                                clip_bounds.left() + clip_bounds.size.width * split_ratio;
                            let (left, right) = match side {
                                SplitEmptySide::Left => (
                                    clip_bounds.left(),
                                    (divider_x - px(1.0)).max(clip_bounds.left()),
                                ),
                                SplitEmptySide::Right => (
                                    divider_x,
                                    (clip_bounds.right() - scrollbar_width).max(divider_x),
                                ),
                            };
                            if right > left {
                                window.paint_quad(gpui_kit::fill(
                                    Bounds::new(
                                        point(left, clip_bounds.top()),
                                        size(right - left, clip_bounds.size.height),
                                    ),
                                    bg,
                                ));
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .child(render_bottom_spacer_border_mask(
                "diff",
                spacer_bounds,
                colors.background,
                split_has_center_divider.then_some((split_ratio, colors.border)),
                !show_file_headers && split_has_center_divider,
                callbacks.on_request_redraw.clone(),
            ))
            .children(overview_strip)
            .child(selection_auto_scroll(mode == DiffMode::Split, split_ratio))
            .when(mode == DiffMode::Split, |container| {
                let on_set_split_ratio = callbacks.on_set_split_ratio.clone();
                container
                    .child(
                        // Span the borderless Diff viewport so the interactive handle
                        // straddles Diff's built-in split border without painting
                        // a second resting hairline.
                        div().absolute().inset_0().child(
                            div()
                                .id("diff-split-divider")
                                .debug_selector(|| "diff-split-divider".into())
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(relative(split_ratio))
                                .ml(px(-4.5))
                                .w(px(8.0))
                                .flex()
                                .justify_center()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(
                                    gpui_kit::base::resize_handle(
                                        "diff-split-divider-handle",
                                        gpui_kit::Axis::Horizontal,
                                    )
                                    .with_appearance(split_divider_pill_appearance())
                                    .on_drag(
                                        SplitDividerDrag,
                                        |value, _, _, cx| {
                                            cx.stop_propagation();
                                            cx.new(|_| value.clone())
                                        },
                                    ),
                                ),
                        ),
                    )
                    .child(split_divider_overlay(split_ratio, on_set_split_ratio))
            })
            .children(search_overlays);
        if let Some(build_menu) = on_context_menu {
            use gpui_kit::component::menu::ContextMenuExt as _;
            surface
                .context_menu(move |menu, window, cx| build_menu(menu, window, cx))
                .occlude(true)
                .into_any_element()
        } else {
            surface.into_any_element()
        }
    } else if selected_path.is_some()
        && let Some(error) = error
    {
        div()
            .debug_selector(|| "diff-error".into())
            .flex_1()
            .p_6()
            .text_sm()
            .text_color(colors.danger)
            .child(crate::t!("diff.load_failed", error = error).to_string())
            .into_any_element()
    } else if selected_path.is_some() {
        div()
            .flex_1()
            .p_6()
            .text_sm()
            .text_color(colors.muted_foreground)
            .child(crate::t!("diff.loading").to_string())
            .into_any_element()
    } else {
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(colors.muted_foreground)
            .child(crate::t!("diff.select_file_hint").to_string())
            .into_any_element()
    };

    div()
        .flex_1()
        .size_full()
        .min_w_0()
        .bg(colors.background)
        .text_color(colors.foreground)
        .flex()
        .flex_col()
        .debug_selector(|| "diff-view".into())
        .child(
            div()
                .h_11()
                .flex_shrink_0()
                .px_3()
                .flex()
                .items_center()
                .gap_2()
                .border_b_1()
                .border_color(colors.border)
                .bg(colors.sidebar)
                .child(if let (Some(old), Some(new)) = (renamed_from, selected_path.as_ref()) {
                    let old_display = old.display().to_string();
                    let new_display = new.display().to_string();
                    let full_rename = format!("{old_display} → {new_display}");
                    div()
                        .id("diff-header-rename-path")
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(full_rename.clone())
                                .build(window, cx)
                        })
                        .child(
                            div()
                                .flex_shrink_0()
                                .px_1p5()
                                .py_0p5()
                                .rounded_sm()
                                .text_xs()
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .bg(colors.info.opacity(0.14))
                                .text_color(colors.info)
                                .child(crate::t!("diff.renamed_badge").to_string()),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(colors.muted_foreground)
                                .child(old_display),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(colors.muted_foreground)
                                .child("→"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .child(new_display),
                        )
                        .into_any_element()
                } else {
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .child(path_label)
                        .into_any_element()
                })
                .when(has_diff && has_image, |toolbar| {
                    toolbar.child(
                        Button::new("diff-image-visual")
                            .label(crate::t!("diff.visual").to_string())
                            .secondary()
                            .toggled(true),
                    )
                })
                .when(has_diff && has_markdown, |toolbar| {
                    let on_toggle_md = callbacks.on_toggle_markdown_preview.clone();
                    toolbar.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("diff-markdown-diff")
                                    .label(crate::t!("diff.diff").to_string())
                                    .when(!markdown_preview_active, |b| b.secondary())
                                    .when(markdown_preview_active, |b| b.ghost())
                                    .toggled(!markdown_preview_active)
                                    .on_click({
                                        let on_toggle = on_toggle_md.clone();
                                        move |event, window, cx| {
                                            if markdown_preview_active {
                                                on_toggle(event, window, cx);
                                            }
                                        }
                                    }),
                            )
                            .child(
                                Button::new("diff-markdown-preview")
                                    .label(crate::t!("diff.preview").to_string())
                                    .when(markdown_preview_active, |b| b.secondary())
                                    .when(!markdown_preview_active, |b| b.ghost())
                                    .toggled(markdown_preview_active)
                                    .debug_selector(|| "diff-markdown-preview-btn".into())
                                    .on_click(move |event, window, cx| {
                                        if !markdown_preview_active {
                                            on_toggle_md(event, window, cx);
                                        }
                                    }),
                            ),
                    )
                })
                .when(has_diff, |toolbar| {
                    let on_set_mode_split = callbacks.on_set_mode.clone();
                    let on_set_mode_unified = callbacks.on_set_mode.clone();
                    let on_toggle_full_context = callbacks.on_toggle_full_context.clone();
                    let on_set_inline_mode = callbacks.on_set_inline_mode.clone();
                    let on_toggle_search = callbacks.on_toggle_search.clone();
                    let on_toggle_search_conflict = callbacks.on_toggle_search.clone();
                    let on_copy_patch = callbacks.on_copy_patch.clone();
                    toolbar
                        .when(!has_image, |toolbar| {
                            toolbar.child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(
                                        div().text_color(colors.success).child(format!("+{added}")),
                                    )
                                    .child(
                                        div()
                                            .text_color(colors.danger)
                                            .child(format!("−{removed}")),
                                    ),
                            )
                        })
                        .when(showing_structured_conflict, |toolbar| {
                            toolbar.child(
                                Button::new("diff-toggle-search")
                                    .icon(Icon::new(AssetIconName::Search))
                                    .when(search_open, |b| b.secondary())
                                    .when(!search_open, |b| b.ghost())
                                    .toggled(search_open)
                                    .tooltip(crate::t!("diff.search").to_string())
                                    .accessibility_label(crate::t!("diff.search").to_string())
                                    .debug_selector(|| "diff-toggle-search".into())
                                    .on_click(move |event, window, cx| {
                                        on_toggle_search_conflict(event, window, cx);
                                    }),
                            )
                        })
                        .when(showing_text_diff, |toolbar| {
                            let blame_toggle =
                                blame.as_ref().map(|b| (b.enabled, b.on_toggle.clone()));
                            let history_toggle =
                                file_history.as_ref().map(|h| (h.open, h.on_toggle.clone()));
                            let selection_history = (!showing_blame_view)
                                .then(|| selected_range.clone().or_else(|| diff_state.read(cx).selected_lines()))
                                .flatten()
                                .and_then(|range| {
                                    let lo = range.start().min(range.end());
                                    let hi = range.start().max(range.end());
                                    file_history
                                        .as_ref()
                                        .map(|h| (lo, hi, h.on_open_selection.clone()))
                                });
                            toolbar
                                .when_some(
                                    selection_history,
                                    |toolbar, (lo, hi, on_open_selection)| {
                                        toolbar.child(
                                            Button::new("diff-selection-history")
                                                .label(
                                                    crate::t!(
                                                        "history.selection_button",
                                                        start = lo,
                                                        end = hi
                                                    )
                                                    .to_string(),
                                                )
                                                .ghost()
                                                .compact()
                                                .debug_selector(|| "diff-selection-history".into())
                                                .on_click(move |_, window, cx| {
                                                    on_open_selection(lo, hi, window, cx);
                                                }),
                                        )
                                    },
                                )
                                .when_some(
                                    history_toggle,
                                    |toolbar, (history_open, on_toggle_history)| {
                                        toolbar.child(
                                            Button::new("diff-toggle-history")
                                                .label(crate::t!("history.toggle").to_string())
                                                .when(history_open, |b| b.secondary())
                                                .when(!history_open, |b| b.ghost())
                                                .toggled(history_open)
                                                .tooltip(crate::t!("history.tooltip").to_string())
                                                .accessibility_label(
                                                    crate::t!("history.tooltip").to_string(),
                                                )
                                                .debug_selector(|| "diff-toggle-history".into())
                                                .on_click(move |event, window, cx| {
                                                    on_toggle_history(event, window, cx);
                                                }),
                                        )
                                    },
                                )
                                .when_some(
                                    blame_toggle,
                                    |toolbar, (blame_enabled, on_toggle_blame)| {
                                        toolbar.child(
                                            Button::new("diff-toggle-blame")
                                                .label(crate::t!("blame.toggle").to_string())
                                                .when(blame_enabled, |b| b.secondary())
                                                .when(!blame_enabled, |b| b.ghost())
                                                .toggled(blame_enabled)
                                                .tooltip(crate::t!("blame.tooltip").to_string())
                                                .accessibility_label(
                                                    crate::t!("blame.tooltip").to_string(),
                                                )
                                                .debug_selector(|| "diff-toggle-blame".into())
                                                .on_click(move |event, window, cx| {
                                                    on_toggle_blame(event, window, cx);
                                                }),
                                        )
                                    },
                                )
                                .child(
                                    Button::new("diff-toggle-search")
                                        .icon(Icon::new(AssetIconName::Search))
                                        .when(search_open, |b| b.secondary())
                                        .when(!search_open, |b| b.ghost())
                                        .toggled(search_open)
                                        .tooltip(crate::t!("diff.search").to_string())
                                        .accessibility_label(crate::t!("diff.search").to_string())
                                        .debug_selector(|| "diff-toggle-search".into())
                                        .on_click(move |event, window, cx| {
                                            on_toggle_search(event, window, cx);
                                        }),
                                )
                                .when(!showing_blame_view, |toolbar| {
                                    toolbar
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .child(
                                                    Button::new("diff-previous-change")
                                                        .icon(Icon::new(AssetIconName::ArrowUp))
                                                        .ghost()
                                                        .tooltip(
                                                            crate::t!("diff.previous_change")
                                                                .to_string(),
                                                        )
                                                        .accessibility_label(
                                                            crate::t!("diff.previous_change")
                                                                .to_string(),
                                                        )
                                                        .debug_selector(|| {
                                                            "diff-previous-change".into()
                                                        })
                                                        .on_click({
                                                            let state = diff_state.clone();
                                                            move |_: &ClickEvent, _, cx| {
                                                                state.update(cx, |state, cx| {
                                                                    state.previous_change(cx)
                                                                });
                                                            }
                                                        }),
                                                )
                                                .child(
                                                    Button::new("diff-next-change")
                                                        .icon(Icon::new(AssetIconName::ArrowDown))
                                                        .ghost()
                                                        .tooltip(
                                                            crate::t!("diff.next_change")
                                                                .to_string(),
                                                        )
                                                        .accessibility_label(
                                                            crate::t!("diff.next_change")
                                                                .to_string(),
                                                        )
                                                        .debug_selector(|| {
                                                            "diff-next-change".into()
                                                        })
                                                        .on_click({
                                                            let state = diff_state.clone();
                                                            move |_: &ClickEvent, _, cx| {
                                                                state.update(cx, |state, cx| {
                                                                    state.next_change(cx)
                                                                });
                                                            }
                                                        }),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .child(
                                                    Button::new("diff-toggle-context")
                                                        .icon(Icon::new(
                                                            AssetIconName::ChevronsUpDown,
                                                        ))
                                                        .when(full_context, |b| b.secondary())
                                                        .when(!full_context, |b| b.ghost())
                                                        .toggled(full_context)
                                                        .tooltip(if full_context {
                                                            crate::t!("diff.collapse_context")
                                                                .to_string()
                                                        } else {
                                                            crate::t!("diff.expand_context")
                                                                .to_string()
                                                        })
                                                        .debug_selector(|| {
                                                            "diff-toggle-context".into()
                                                        })
                                                        .on_click({
                                                            let state = diff_state.clone();
                                                            move |_: &ClickEvent, window, cx| {
                                                                on_toggle_full_context(
                                                                    state.clone(),
                                                                    window,
                                                                    cx,
                                                                );
                                                            }
                                                        }),
                                                )
                                                .child({
                                                    use crate::settings::DiffInlineMode;
                                                    let on_words = on_set_inline_mode.clone();
                                                    let on_chars = on_set_inline_mode.clone();
                                                    let on_lines = on_set_inline_mode.clone();
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap_0p5()
                                                        .child(
                                                            Button::new("diff-inline-words")
                                                                .label("W")
                                                                .when(
                                                                    inline_mode == DiffInlineMode::Words,
                                                                    |b| b.secondary(),
                                                                )
                                                                .when(
                                                                    inline_mode != DiffInlineMode::Words,
                                                                    |b| b.ghost(),
                                                                )
                                                                .toggled(
                                                                    inline_mode == DiffInlineMode::Words,
                                                                )
                                                                .tooltip(
                                                                    crate::t!("diff.inline_word")
                                                                        .to_string(),
                                                                )
                                                                .debug_selector(|| {
                                                                    "diff-inline-words".into()
                                                                })
                                                                .on_click({
                                                                    let state = diff_state.clone();
                                                                    move |_: &ClickEvent, window, cx| {
                                                                        on_words(
                                                                            state.clone(),
                                                                            DiffInlineMode::Words,
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    }
                                                                }),
                                                        )
                                                        .child(
                                                            Button::new("diff-inline-chars")
                                                                .label("Aa")
                                                                .when(
                                                                    inline_mode == DiffInlineMode::Characters,
                                                                    |b| b.secondary(),
                                                                )
                                                                .when(
                                                                    inline_mode != DiffInlineMode::Characters,
                                                                    |b| b.ghost(),
                                                                )
                                                                .toggled(
                                                                    inline_mode == DiffInlineMode::Characters,
                                                                )
                                                                .tooltip(
                                                                    crate::t!("diff.inline_char")
                                                                        .to_string(),
                                                                )
                                                                .debug_selector(|| {
                                                                    "diff-inline-chars".into()
                                                                })
                                                                .on_click({
                                                                    let state = diff_state.clone();
                                                                    move |_: &ClickEvent, window, cx| {
                                                                        on_chars(
                                                                            state.clone(),
                                                                            DiffInlineMode::Characters,
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    }
                                                                }),
                                                        )
                                                        .child(
                                                            Button::new("diff-inline-lines")
                                                                .label("≡")
                                                                .when(
                                                                    inline_mode == DiffInlineMode::WholeLines,
                                                                    |b| b.secondary(),
                                                                )
                                                                .when(
                                                                    inline_mode != DiffInlineMode::WholeLines,
                                                                    |b| b.ghost(),
                                                                )
                                                                .toggled(
                                                                    inline_mode == DiffInlineMode::WholeLines,
                                                                )
                                                                .tooltip(
                                                                    crate::t!("diff.inline_lines")
                                                                        .to_string(),
                                                                )
                                                                .debug_selector(|| {
                                                                    "diff-inline-lines".into()
                                                                })
                                                                .on_click({
                                                                    let state = diff_state.clone();
                                                                    move |_: &ClickEvent, window, cx| {
                                                                        on_lines(
                                                                            state.clone(),
                                                                            DiffInlineMode::WholeLines,
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    }
                                                                }),
                                                        )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .child(
                                                    Button::new("diff-mode-split")
                                                        .icon(Icon::new(AssetIconName::Columns2))
                                                        .when(mode == DiffMode::Split, |button| {
                                                            button.secondary()
                                                        })
                                                        .when(mode != DiffMode::Split, |button| {
                                                            button.ghost()
                                                        })
                                                        .toggled(mode == DiffMode::Split)
                                                        .tooltip(
                                                            crate::t!("diff.mode_split")
                                                                .to_string(),
                                                        )
                                                        .accessibility_label(
                                                            crate::t!("diff.mode_split")
                                                                .to_string(),
                                                        )
                                                        .debug_selector(|| "diff-mode-split".into())
                                                        .on_click({
                                                            let state = diff_state.clone();
                                                            move |_: &ClickEvent, window, cx| {
                                                                on_set_mode_split(
                                                                    state.clone(),
                                                                    DiffMode::Split,
                                                                    window,
                                                                    cx,
                                                                );
                                                            }
                                                        }),
                                                )
                                                .child(
                                                    Button::new("diff-mode-unified")
                                                        .icon(Icon::new(AssetIconName::Rows3))
                                                        .when(mode == DiffMode::Unified, |button| {
                                                            button.secondary()
                                                        })
                                                        .when(mode != DiffMode::Unified, |button| {
                                                            button.ghost()
                                                        })
                                                        .toggled(mode == DiffMode::Unified)
                                                        .tooltip(
                                                            crate::t!("diff.mode_unified")
                                                                .to_string(),
                                                        )
                                                        .accessibility_label(
                                                            crate::t!("diff.mode_unified")
                                                                .to_string(),
                                                        )
                                                        .debug_selector(|| {
                                                            "diff-mode-unified".into()
                                                        })
                                                        .on_click({
                                                            let state = diff_state.clone();
                                                            move |_: &ClickEvent, window, cx| {
                                                                on_set_mode_unified(
                                                                    state.clone(),
                                                                    DiffMode::Unified,
                                                                    window,
                                                                    cx,
                                                                );
                                                            }
                                                        }),
                                                ),
                                        )
                                })
                        })
                        .when_some(
                            (!has_image).then(|| patch.clone()).flatten(),
                            |toolbar, patch| {
                                toolbar.child(
                                    Button::new("diff-copy-patch")
                                        .icon(Icon::new(AssetIconName::Copy))
                                        .ghost()
                                        .tooltip(crate::t!("diff.copy_patch").to_string())
                                        .accessibility_label(
                                            crate::t!("diff.copy_patch").to_string(),
                                        )
                                        .debug_selector(|| "diff-copy-patch".into())
                                        .on_click(move |_: &ClickEvent, window, cx| {
                                            on_copy_patch(patch.as_ref().clone(), window, cx);
                                        }),
                                )
                            },
                        )
                })
                .when(
                    is_worktree && selected_path.is_some() && has_change,
                    |toolbar| {
                        let on_stage_selected = callbacks.on_stage_selected.clone();
                        toolbar
                            .child(
                                Button::new(format!("stage:{action_id}"))
                                    .label(if change_is_staged {
                                        crate::t!("diff.unstage").to_string()
                                    } else {
                                        crate::t!("diff.stage").to_string()
                                    })
                                    .primary()
                                    .loading(staging_selected)
                                    .disabled(busy || !has_change)
                                    .on_click(move |event, window, cx| {
                                        on_stage_selected(event, window, cx)
                                    }),
                            )
                    },
                )
                .child(
                    Button::new("diff-close")
                        .icon(Icon::new(AssetIconName::X))
                        .ghost()
                        .tooltip(crate::t!("diff.close").to_string())
                        .accessibility_label(crate::t!("diff.close").to_string())
                        .debug_selector(|| "diff-close".into())
                        .on_click({
                            let on_close = callbacks.on_close.clone();
                            move |event, window, cx| on_close(event, window, cx)
                        }),
                ),
        )
        .children(conflict_bar)
        .children(submodule_conflict_bar)
        .children(
            (is_worktree
                && has_change
                && !is_conflict_view
                && showing_text_diff
                && !showing_blame_view)
                .then(|| {
                    render_hunk_action_bar(
                        patch.as_deref().map(String::as_str),
                        selected_path.as_deref(),
                        active_hunk_index,
                        change_is_staged,
                        busy,
                        &diff_state,
                        selected_range.as_ref(),
                        &callbacks.on_select_hunk,
                        &callbacks.on_stage_patch,
                        &callbacks.on_unstage_patch,
                        &callbacks.on_discard_patch,
                        colors,
                        cx,
                    )
                })
                .flatten(),
        )
        .child(
            div()
                .flex_1()
                .w_full()
                .min_h_0()
                .min_w_0()
                .flex()
                .flex_row()
                .child(content)
                .children(
                    file_history
                        .as_ref()
                        .filter(|h| h.open)
                        .map(|h| render_file_history_panel(h, colors)),
                ),
        )
}

#[allow(clippy::too_many_arguments)]
fn render_hunk_action_bar(
    patch: Option<&str>,
    selected_path: Option<&Path>,
    active_hunk_index: usize,
    change_is_staged: bool,
    busy: bool,
    diff_state: &Entity<DiffState>,
    selected_range_override: Option<&DiffLineRange>,
    on_select_hunk: &DiffSelectHunkCallback,
    on_stage_patch: &DiffPatchCallback,
    on_unstage_patch: &DiffPatchCallback,
    on_discard_patch: &DiffPatchCallback,
    colors: ThemeColor,
    cx: &App,
) -> Option<AnyElement> {
    let patch_str = patch?;
    let parsed = cached_parsed_single_file_patch(patch_str)?;
    let total_hunks = parsed.hunks.len();
    if total_hunks == 0 {
        return None;
    }
    let hunk_ix = active_hunk_index.min(total_hunks - 1);
    let active_hunk = &parsed.hunks[hunk_ix];

    let path_str = selected_path
        .map(|p| p.display().to_string())
        .or_else(|| {
            diff_state
                .read(cx)
                .files()
                .first()
                .map(|f| f.path().to_string())
        })
        .unwrap_or_default();

    let jump_to_hunk = |target_ix: usize| {
        let target = &parsed.hunks[target_ix];
        let (side, line) = if let Some(l) = target.first_new_change {
            (DiffSide::Modified, l)
        } else if let Some(l) = target.first_old_change {
            (DiffSide::Original, l)
        } else {
            (DiffSide::Modified, target.new_start.max(1))
        };
        DiffLinePosition::new(path_str.clone(), side, line)
    };

    let prev_ix = if hunk_ix == 0 {
        total_hunks - 1
    } else {
        hunk_ix - 1
    };
    let next_ix = (hunk_ix + 1) % total_hunks;
    let prev_pos = jump_to_hunk(prev_ix);
    let next_pos = jump_to_hunk(next_ix);

    let selected_range = selected_range_override
        .cloned()
        .or_else(|| diff_state.read(cx).selected_lines());
    let line_selection = selected_range.and_then(|range| {
        let side = match range.side() {
            DiffSide::Original => githunk_git_types::PatchSelectionSide::Original,
            DiffSide::Modified => githunk_git_types::PatchSelectionSide::Modified,
        };
        let lo = range.start().min(range.end());
        let hi = range.start().max(range.end());
        githunk_git_types::has_line_selection_changes(&parsed, side, lo, hi)
            .then_some((side, lo, hi))
    });

    let on_select_prev = on_select_hunk.clone();
    let on_select_next = on_select_hunk.clone();
    let state_prev = diff_state.clone();
    let state_next = diff_state.clone();
    let on_stage_hunk = on_stage_patch.clone();
    let on_unstage_hunk = on_unstage_patch.clone();
    let on_discard_hunk = on_discard_patch.clone();
    let on_stage_lines = on_stage_patch.clone();
    let on_unstage_lines = on_unstage_patch.clone();
    let on_discard_lines = on_discard_patch.clone();
    let heading = active_hunk.heading.clone();

    Some(
        div()
            .debug_selector(|| "diff-hunk-bar".into())
            .flex_shrink_0()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(colors.border)
            .bg(colors.sidebar.opacity(0.65))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .text_xs()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .when(total_hunks > 1, |row| {
                        row.child(
                            Button::new("diff-hunk-prev")
                                .debug_selector(|| "diff-hunk-prev".into())
                                .icon(Icon::new(AssetIconName::ChevronUp).size_3())
                                .ghost()
                                .compact()
                                .disabled(busy)
                                .on_click(move |_, window, cx| {
                                    on_select_prev(prev_ix, window, cx);
                                    state_prev
                                        .update(cx, |s, cx| s.scroll_to_line(prev_pos.clone(), cx));
                                }),
                        )
                    })
                    .child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .bg(colors.accent.opacity(0.14))
                            .border_1()
                            .border_color(colors.accent.opacity(0.35))
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(colors.foreground)
                            .child(
                                crate::t!(
                                    "diff.hunk_counter",
                                    current = hunk_ix + 1,
                                    total = total_hunks
                                )
                                .to_string(),
                            ),
                    )
                    .when(total_hunks > 1, |row| {
                        row.child(
                            Button::new("diff-hunk-next")
                                .debug_selector(|| "diff-hunk-next".into())
                                .icon(Icon::new(AssetIconName::ChevronDown).size_3())
                                .ghost()
                                .compact()
                                .disabled(busy)
                                .on_click(move |_, window, cx| {
                                    on_select_next(next_ix, window, cx);
                                    state_next
                                        .update(cx, |s, cx| s.scroll_to_line(next_pos.clone(), cx));
                                }),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .text_color(colors.success)
                            .child(format!("+{}", active_hunk.added)),
                    )
                    .child(
                        div()
                            .text_color(colors.danger)
                            .child(format!("−{}", active_hunk.removed)),
                    ),
            )
            .when(!heading.is_empty(), |bar| {
                bar.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(colors.muted_foreground)
                        .child(heading),
                )
            })
            .when(active_hunk.heading.is_empty(), |bar| {
                bar.child(div().flex_1())
            })
            .when(change_is_staged, |bar| {
                let parsed_unstage = Arc::clone(&parsed);
                bar.child(
                    Button::new("diff-unstage-hunk")
                        .debug_selector(|| "diff-unstage-hunk".into())
                        .label(crate::t!("diff.unstage_hunk").to_string())
                        .secondary()
                        .compact()
                        .disabled(busy)
                        .on_click(move |_, window, cx| {
                            if let Some(p) =
                                githunk_git_types::build_hunk_patch(&parsed_unstage, hunk_ix)
                            {
                                on_unstage_hunk(p, window, cx);
                            }
                        }),
                )
            })
            .when(!change_is_staged, |bar| {
                let parsed_stage = Arc::clone(&parsed);
                let parsed_discard = Arc::clone(&parsed);
                bar.child(
                    Button::new("diff-stage-hunk")
                        .debug_selector(|| "diff-stage-hunk".into())
                        .label(crate::t!("diff.stage_hunk").to_string())
                        .secondary()
                        .compact()
                        .disabled(busy)
                        .on_click(move |_, window, cx| {
                            if let Some(p) =
                                githunk_git_types::build_hunk_patch(&parsed_stage, hunk_ix)
                            {
                                on_stage_hunk(p, window, cx);
                            }
                        }),
                )
                .child(
                    Button::new("diff-discard-hunk")
                        .debug_selector(|| "diff-discard-hunk".into())
                        .label(crate::t!("diff.discard_hunk").to_string())
                        .ghost()
                        .compact()
                        .disabled(busy)
                        .on_click(move |_, window, cx| {
                            if let Some(p) =
                                githunk_git_types::build_hunk_patch(&parsed_discard, hunk_ix)
                            {
                                on_discard_hunk(p, window, cx);
                            }
                        }),
                )
            })
            .when_some(line_selection, |bar, (side, lo, hi)| {
                if change_is_staged {
                    let parsed_unstage = Arc::clone(&parsed);
                    bar.child(
                        Button::new("diff-unstage-lines")
                            .debug_selector(|| "diff-unstage-lines".into())
                            .label(
                                crate::t!("diff.unstage_lines", start = lo, end = hi).to_string(),
                            )
                            .primary()
                            .compact()
                            .disabled(busy)
                            .on_click(move |_, window, cx| {
                                if let Some(p) = githunk_git_types::build_line_selection_patch(
                                    &parsed_unstage,
                                    side,
                                    lo,
                                    hi,
                                    githunk_git_types::PartialPatchMode::Reverse,
                                ) {
                                    on_unstage_lines(p, window, cx);
                                }
                            }),
                    )
                } else {
                    let parsed_stage = Arc::clone(&parsed);
                    let parsed_discard = Arc::clone(&parsed);
                    bar.child(
                        Button::new("diff-stage-lines")
                            .debug_selector(|| "diff-stage-lines".into())
                            .label(crate::t!("diff.stage_lines", start = lo, end = hi).to_string())
                            .primary()
                            .compact()
                            .disabled(busy)
                            .on_click(move |_, window, cx| {
                                if let Some(p) = githunk_git_types::build_line_selection_patch(
                                    &parsed_stage,
                                    side,
                                    lo,
                                    hi,
                                    githunk_git_types::PartialPatchMode::Forward,
                                ) {
                                    on_stage_lines(p, window, cx);
                                }
                            }),
                    )
                    .child(
                        Button::new("diff-discard-lines")
                            .debug_selector(|| "diff-discard-lines".into())
                            .label(
                                crate::t!("diff.discard_lines", start = lo, end = hi).to_string(),
                            )
                            .ghost()
                            .compact()
                            .disabled(busy)
                            .on_click(move |_, window, cx| {
                                if let Some(p) = githunk_git_types::build_line_selection_patch(
                                    &parsed_discard,
                                    side,
                                    lo,
                                    hi,
                                    githunk_git_types::PartialPatchMode::Reverse,
                                ) {
                                    on_discard_lines(p, window, cx);
                                }
                            }),
                    )
                }
            })
            .into_any_element(),
    )
}

fn active_blame_highlight_oid(blame: &BlameViewLayer) -> Option<[u8; 20]> {
    let pos = blame.expanded_line.as_ref()?;
    let source = blame.file_blame.as_deref()?;
    source.line(pos.line())?.oid
}

/// Renders the collapsible right-hand File History / Selection History panel.
pub fn render_file_history_panel(history: &FileHistoryViewLayer, colors: ThemeColor) -> AnyElement {
    let title = match history.line_range {
        Some((lo, hi)) => crate::t!("history.selection_title", start = lo, end = hi).to_string(),
        None => crate::t!("history.title").to_string(),
    };
    let on_close = history.on_close.clone();
    let on_clear_range = history.on_clear_range.clone();
    let in_selection_mode = history.line_range.is_some();

    let body: AnyElement = if history.loading {
        div()
            .flex_1()
            .p_4()
            .text_xs()
            .text_color(colors.muted_foreground)
            .child(crate::t!("history.loading").to_string())
            .into_any_element()
    } else if let Some(err) = history.error.as_deref() {
        div()
            .flex_1()
            .p_4()
            .text_xs()
            .text_color(colors.danger)
            .child(crate::t!("history.failed", error = err).to_string())
            .into_any_element()
    } else if let Some(entries) = history.entries.as_ref() {
        if entries.is_empty() {
            div()
                .flex_1()
                .p_4()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(crate::t!("history.empty").to_string())
                .into_any_element()
        } else {
            let current_path = history.current_path.as_deref();
            let selected_oid = history.selected_oid;
            let expanded_oid = history.expanded_oid;
            let on_open_commit = history.on_open_commit.clone();
            let on_toggle_patch = history.on_toggle_patch.clone();
            let on_select_revision = history.on_select_revision.clone();
            let on_compare_with_worktree = history.on_compare_with_worktree.clone();
            let on_restore_version = history.on_restore_version.clone();
            div()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .flex()
                .flex_col()
                .children(entries.iter().map(|entry| {
                    let oid = entry.oid;
                    let oid_hex_str = githunk_git_types::oid_hex(&oid);
                    let entry_path = entry.path.clone();
                    let on_open = on_open_commit.clone();
                    let on_patch = on_toggle_patch.clone();
                    let on_select = on_select_revision.clone();
                    let select_path = entry_path.clone();
                    let on_compare = on_compare_with_worktree.clone();
                    let compare_path = entry_path.clone();
                    let on_restore = on_restore_version.clone();
                    let restore_path = entry_path.clone();
                    let date = format_blame_date(entry.author_time);
                    let renamed = current_path.is_some_and(|p| p != entry.path.as_path());
                    let has_patch = entry.patch.is_some();
                    let is_selected = selected_oid == Some(oid);
                    let is_expanded = expanded_oid == Some(oid);
                    let row_id = SharedString::from(format!("file-history-row-{oid_hex_str}"));
                    let oid_btn_id = SharedString::from(format!("file-history-oid-{oid_hex_str}"));
                    let compare_btn_id =
                        SharedString::from(format!("file-history-compare-wt-{oid_hex_str}"));
                    let restore_btn_id =
                        SharedString::from(format!("file-history-restore-{oid_hex_str}"));
                    let patch_btn_id =
                        SharedString::from(format!("file-history-patch-toggle-{oid_hex_str}"));
                    div()
                        .id(row_id)
                        .px_3()
                        .py_2()
                        .border_b_1()
                        .border_color(colors.border.opacity(0.6))
                        .cursor_pointer()
                        .when(is_selected, |row| row.bg(colors.list_active.opacity(0.65)))
                        .when(!is_selected, |row| {
                            row.hover(|row| row.bg(colors.sidebar.opacity(0.55)))
                        })
                        .on_click(move |_, window, cx| {
                            on_select(oid, select_path.clone(), window, cx);
                        })
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    Button::new(oid_btn_id)
                                        .label(entry.short_oid.clone())
                                        .secondary()
                                        .compact()
                                        .tooltip(crate::t!("blame.open_commit").to_string())
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            on_open(oid, window, cx);
                                        }),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .text_color(colors.foreground)
                                        .child(entry.author.clone()),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(date),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.foreground)
                                .truncate()
                                .child(entry.summary.clone()),
                        )
                        .when(renamed, |row| {
                            row.child(
                                div().text_xs().text_color(colors.info).truncate().child(
                                    crate::t!(
                                        "history.renamed_from",
                                        path = entry.path.display().to_string()
                                    )
                                    .to_string(),
                                ),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_1()
                                .child(
                                    Button::new(compare_btn_id)
                                        .label(crate::t!("history.compare_worktree").to_string())
                                        .ghost()
                                        .compact()
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            on_compare(oid, compare_path.clone(), window, cx);
                                        }),
                                )
                                .child(
                                    Button::new(restore_btn_id)
                                        .label(crate::t!("history.restore_version").to_string())
                                        .ghost()
                                        .compact()
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            on_restore(oid, restore_path.clone(), window, cx);
                                        }),
                                ),
                        )
                        .when(has_patch, |row| {
                            row.child(
                                div().flex().items_center().child(
                                    Button::new(patch_btn_id)
                                        .label(if is_expanded {
                                            crate::t!("history.hide_patch").to_string()
                                        } else {
                                            crate::t!("history.show_patch").to_string()
                                        })
                                        .ghost()
                                        .compact()
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            on_patch(oid, window, cx);
                                        }),
                                ),
                            )
                            .when_some(
                                is_expanded.then(|| entry.patch.clone()).flatten(),
                                |row, patch| {
                                    row.child(
                                        div()
                                            .mt_1()
                                            .p_2()
                                            .rounded_sm()
                                            .border_1()
                                            .border_color(colors.border)
                                            .bg(colors.background)
                                            .font_family(crate::ui::MONO_FONT_FAMILY)
                                            .text_xs()
                                            .text_color(colors.foreground)
                                            .overflow_hidden()
                                            .child(patch),
                                    )
                                },
                            )
                        })
                }))
                .into_any_element()
        }
    } else {
        div()
            .flex_1()
            .p_4()
            .text_xs()
            .text_color(colors.muted_foreground)
            .child(crate::t!("history.loading").to_string())
            .into_any_element()
    };

    div()
        .debug_selector(|| "file-history-panel".into())
        .w(gpui_kit::rems(20.0))
        .flex_shrink_0()
        .h_full()
        .min_h_0()
        .border_l_1()
        .border_color(colors.border)
        .bg(colors.sidebar.opacity(0.45))
        .flex()
        .flex_col()
        .child(
            div()
                .h_9()
                .flex_shrink_0()
                .px_3()
                .border_b_1()
                .border_color(colors.border)
                .bg(colors.sidebar)
                .flex()
                .items_center()
                .gap_1p5()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .child(title),
                )
                .when(in_selection_mode, |hdr| {
                    hdr.child(
                        Button::new("file-history-full-file")
                            .label(crate::t!("history.full_file").to_string())
                            .ghost()
                            .compact()
                            .on_click(move |_, window, cx| on_clear_range(window, cx)),
                    )
                })
                .child(
                    Button::new("file-history-close")
                        .icon(Icon::new(AssetIconName::X).size_3())
                        .ghost()
                        .compact()
                        .on_click(move |_, window, cx| on_close(window, cx)),
                ),
        )
        .child(body)
        .into_any_element()
}

pub fn render_blame_annotation(
    line: &githunk_git_types::BlameLine,
    blame: &BlameViewLayer,
    colors: ThemeColor,
) -> AnyElement {
    let on_open_commit = blame.on_open_commit.clone();
    let on_annotate_previous = blame.on_annotate_previous.clone();
    let on_close = blame.on_close_detail.clone();
    let date = format_blame_date(line.author_time);
    let full_oid = line.oid.map(|oid| githunk_git_types::oid_hex(&oid));
    let prev_target = line
        .previous_oid
        .clone()
        .zip(line.previous_filename.clone());
    div()
        .debug_selector(|| "blame-detail-card".into())
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_shrink_0()
                .text_xs()
                .font_family(crate::ui::MONO_FONT_FAMILY)
                .text_color(colors.muted_foreground)
                .child(format!("L{}", line.line)),
        )
        .child(if let Some(oid) = line.oid {
            let short = line.short_oid.clone();
            Button::new("blame-open-commit")
                .debug_selector(|| "blame-open-commit".into())
                .label(short)
                .secondary()
                .compact()
                .tooltip(crate::t!("blame.open_commit").to_string())
                .on_click(move |_, window, cx| on_open_commit(oid, window, cx))
                .into_any_element()
        } else {
            Tag::new()
                .text_color(colors.warning)
                .child(crate::t!("blame.uncommitted").to_string())
                .into_any_element()
        })
        .when_some(full_oid, |row, hex| {
            row.child(
                Button::new("blame-copy-sha")
                    .icon(Icon::new(AssetIconName::Copy))
                    .ghost()
                    .compact()
                    .tooltip(crate::t!("commit_menu.copy_sha").to_string())
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(hex.clone()));
                    }),
            )
        })
        .when_some(prev_target, |row, (prev_oid, prev_path)| {
            row.child(
                Button::new("blame-annotate-previous")
                    .debug_selector(|| "blame-annotate-previous".into())
                    .label(crate::t!("blame.annotate_previous").to_string())
                    .secondary()
                    .compact()
                    .on_click(move |_, window, cx| {
                        on_annotate_previous(prev_path.clone(), prev_oid.clone(), window, cx)
                    }),
            )
        })
        .child(
            div()
                .flex_shrink_0()
                .text_xs()
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .text_color(colors.foreground)
                .child(line.author.clone()),
        )
        .when(!date.is_empty(), |row| {
            row.child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(date),
            )
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(colors.foreground)
                .child(if line.oid.is_some() {
                    line.summary.clone()
                } else {
                    crate::t!("blame.uncommitted").to_string()
                }),
        )
        .child(
            Button::new("blame-close-detail")
                .icon(Icon::new(AssetIconName::X))
                .ghost()
                .compact()
                .on_click(move |_, window, cx| on_close(window, cx)),
        )
        .into_any_element()
}

/// Renders the full IDEA-style Blame container, handling loading, error/empty,
/// and loaded states while always keeping search overlays mounted on top.
#[allow(clippy::too_many_arguments)]
pub fn render_idea_blame_container(
    path: Option<&Path>,
    blame: &BlameViewLayer,
    review: Option<&ReviewDiffLayer>,
    span_highlights: &[DiffSpanHighlight],
    _decorations: &[DiffDecoration],
    search_overlays: Vec<AnyElement>,
    on_request_redraw: Option<super::RedrawCallback>,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    if let (Some(path), Some(file_blame)) = (path, blame.file_blame.as_ref())
        && !file_blame.is_empty()
    {
        return render_idea_blame_view(
            path,
            file_blame,
            blame,
            review,
            span_highlights,
            search_overlays,
            on_request_redraw,
            colors,
            cx,
        );
    }

    let message = if blame.loading {
        crate::t!("blame.loading").to_string()
    } else if let Some(err) = blame.error.as_deref() {
        format!("{} ({err})", crate::t!("blame.unavailable"))
    } else {
        crate::t!("blame.unavailable").to_string()
    };
    div()
        .debug_selector(|| "idea-blame-status".into())
        .relative()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .bg(colors.background)
        .p_6()
        .text_sm()
        .text_color(colors.muted_foreground)
        .child(message)
        .children(search_overlays)
        .into_any_element()
}

struct PreparedBlameRow {
    prev_same: bool,
    recency: f32,
    date: SharedString,
    author: SharedString,
    short_oid: SharedString,
    line_label: SharedString,
    content: SharedString,
    tooltip: SharedString,
    byte_range: std::ops::Range<usize>,
}

struct CachedBlameRender {
    source: std::sync::Weak<githunk_git_types::FileBlame>,
    path: String,
    rows: Arc<Vec<PreparedBlameRow>>,
    highlighter: Option<Arc<gpui_kit::component::highlighter::SyntaxHighlighter>>,
}

thread_local! {
    static BLAME_RENDER_CACHE: RefCell<Option<CachedBlameRender>> = const { RefCell::new(None) };
}

pub fn clear_blame_render_cache() {
    BLAME_RENDER_CACHE.with(|cache| {
        *cache.borrow_mut() = None;
    });
}

pub fn clear_diff_viewer_caches() {
    clear_blame_render_cache();
    PARSED_PATCH_CACHE.with(|cache| {
        *cache.borrow_mut() = None;
    });
    DIFF_OVERVIEW_CACHE.with(|cache| {
        *cache.borrow_mut() = None;
    });
    MARKDOWN_SHARED_CACHE.with(|cache| {
        cache.borrow_mut().clear();
    });
    MARKDOWN_DIFF_CACHE.with(|cache| {
        *cache.borrow_mut() = None;
    });
}

fn cached_blame_render(
    path: &Path,
    file_blame: &Arc<githunk_git_types::FileBlame>,
) -> (
    Arc<Vec<PreparedBlameRow>>,
    Option<Arc<gpui_kit::component::highlighter::SyntaxHighlighter>>,
) {
    let len = file_blame.lines.len();
    let path_str = path.display().to_string();

    BLAME_RENDER_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(entry) = cache.as_ref()
            && entry
                .source
                .upgrade()
                .is_some_and(|prev| Arc::ptr_eq(&prev, file_blame))
            && entry.path == path_str
        {
            return (Arc::clone(&entry.rows), entry.highlighter.clone());
        }

        let uncommitted_label = crate::t!("blame.uncommitted").to_string();
        let total_bytes: usize = file_blame.lines.iter().map(|l| l.content.len() + 1).sum();
        let mut full_text = String::with_capacity(total_bytes);
        let mut rows = Vec::with_capacity(len);
        let time_span = (file_blame.max_time - file_blame.min_time) as f32;

        for (ix, entry) in file_blame.lines.iter().enumerate() {
            let prev_same = ix > 0
                && file_blame.lines[ix - 1].oid == entry.oid
                && file_blame.lines[ix - 1].short_oid == entry.short_oid;
            let recency = if file_blame.max_time > file_blame.min_time && entry.oid.is_some() {
                ((entry.author_time - file_blame.min_time) as f32 / time_span).clamp(0.0, 1.0)
            } else {
                0.7
            };
            let date_str = if entry.oid.is_some() {
                format_blame_date(entry.author_time)
            } else {
                "—".to_owned()
            };
            let tooltip_str = if entry.oid.is_some() {
                format!(
                    "{} · {} ({}) · {}",
                    entry.short_oid, entry.author, date_str, entry.summary
                )
            } else {
                uncommitted_label.clone()
            };
            let author_str = if entry.oid.is_some() {
                entry.author.clone()
            } else {
                uncommitted_label.clone()
            };
            let short_oid_str = if entry.oid.is_some() {
                entry.short_oid.clone()
            } else {
                String::new()
            };

            let start = full_text.len();
            full_text.push_str(&entry.content);
            let end = full_text.len();
            full_text.push('\n');

            rows.push(PreparedBlameRow {
                prev_same,
                recency,
                date: SharedString::from(date_str),
                author: SharedString::from(author_str),
                short_oid: SharedString::from(short_oid_str),
                line_label: SharedString::from(entry.line.to_string()),
                content: SharedString::from(entry.content.clone()),
                tooltip: SharedString::from(tooltip_str),
                byte_range: start..end,
            });
        }

        // Skip tree-sitter parsing on huge files (> 1 MB) to keep opening instant.
        let highlighter = if full_text.len() <= 1024 * 1024 {
            super::language::detect_language(path).map(|lang| {
                if lang == "vue" || lang == "scss" {
                    crate::app::register_extra_languages();
                }
                let mut hl = gpui_kit::component::highlighter::SyntaxHighlighter::new(&lang);
                let rope = gpui_kit::component::Rope::from_str(&full_text);
                hl.update(None, &rope, None);
                Arc::new(hl)
            })
        } else {
            None
        };

        let rows = Arc::new(rows);
        *cache = Some(CachedBlameRender {
            source: Arc::downgrade(file_blame),
            path: path_str,
            rows: Arc::clone(&rows),
            highlighter: highlighter.clone(),
        });
        (rows, highlighter)
    })
}

/// Renders IntelliJ IDEA-style full-file Blame view with a dedicated left
/// Blame gutter column (Date + Author + Short SHA with consecutive same-commit
/// coalescing, commit-age heatmap, revision time-travel breadcrumb, Tree-sitter
/// syntax highlighting, vertical scrollbar, and search overlays).
#[allow(clippy::too_many_arguments)]
pub fn render_idea_blame_view(
    path: &Path,
    file_blame: &Arc<githunk_git_types::FileBlame>,
    blame: &BlameViewLayer,
    review: Option<&ReviewDiffLayer>,
    span_highlights: &[DiffSpanHighlight],
    search_overlays: Vec<AnyElement>,
    on_request_redraw: Option<super::RedrawCallback>,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    let path_str = SharedString::from(path.display().to_string());
    let line_count = file_blame.lines.len();
    let review_layer_arc = review.map(|layer| Rc::new(layer.clone()));
    let review_groups = review.map(|layer| {
        let (_, groups) = build_review_gutter_markers(
            &layer.annotations,
            layer.annotations_visible,
            layer.active_popover.as_ref(),
        );
        Rc::new(
            groups
                .into_iter()
                .filter(|(pos, _)| pos.path() == &path_str && pos.side() == DiffSide::Modified)
                .map(|(pos, group)| (pos.line(), group))
                .collect::<HashMap<usize, Vec<ReviewAnnotationData>>>(),
        )
    });
    let highlight_oid = active_blame_highlight_oid(blame);
    let selected_line = blame
        .expanded_line
        .as_ref()
        .and_then(|pos| file_blame.line(pos.line()).cloned());
    type BlameLineSpans = Vec<(std::ops::Range<usize>, Option<gpui_kit::Hsla>)>;
    let mut spans_by_line: HashMap<usize, BlameLineSpans> = HashMap::new();
    for h in span_highlights {
        spans_by_line
            .entry(h.position().line())
            .or_default()
            .push((h.span().clone(), h.background()));
    }
    let matched_spans = Arc::new(spans_by_line);
    let rev_controls = blame.rev_override.as_ref().map(|(_, rev)| {
        let short_rev: String = rev.chars().take(7).collect();
        let on_back = blame.on_blame_back.clone();
        let on_reset = blame.on_blame_reset.clone();
        let can_go_back = blame.can_go_back;
        div()
            .debug_selector(|| "blame-revision-bar".into())
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1p5()
            .pr_2()
            .border_r_1()
            .border_color(colors.border)
            .text_xs()
            .child(
                div()
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .text_color(colors.info)
                    .child(crate::t!("blame.revision_label", rev = short_rev).to_string()),
            )
            .when(can_go_back, |bar| {
                bar.child(
                    Button::new("blame-rev-back")
                        .debug_selector(|| "blame-rev-back".into())
                        .label(crate::t!("blame.back").to_string())
                        .secondary()
                        .compact()
                        .on_click(move |_, window, cx| on_back(window, cx)),
                )
            })
            .child(
                Button::new("blame-rev-reset")
                    .debug_selector(|| "blame-rev-reset".into())
                    .label(crate::t!("blame.reset_current").to_string())
                    .ghost()
                    .compact()
                    .on_click(move |_, window, cx| on_reset(window, cx)),
            )
    });

    // Always reserve a constant fixed-height header bar so clicking a line or
    // time-traveling revisions never shifts the code list vertically (zero jitter).
    let top_bar = div()
        .debug_selector(|| "blame-top-bar".into())
        .h_9()
        .flex_shrink_0()
        .px_3()
        .border_b_1()
        .border_color(colors.border)
        .bg(if blame.rev_override.is_some() {
            colors.info.opacity(0.08)
        } else {
            colors.sidebar.opacity(0.65)
        })
        .flex()
        .items_center()
        .gap_2()
        .overflow_hidden()
        .children(rev_controls)
        .child(if let Some(line) = selected_line.as_ref() {
            render_blame_annotation(line, blame, colors)
        } else {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(crate::t!("blame.hover_hint").to_string())
                .into_any_element()
        });

    let (prepared_rows, syntax_highlighter) = cached_blame_render(path, file_blame);
    let lines_arc = Arc::clone(file_blame);
    let on_toggle_line = blame.on_toggle_line.clone();
    let on_click_code_line = blame
        .on_click_code_line
        .clone()
        .unwrap_or_else(|| blame.on_toggle_line.clone());
    let expanded_line_no = blame.expanded_line.as_ref().map(|p| p.line());
    let cursor_line_no = blame.cursor_line;
    let scroll_handle = blame.scroll_handle.clone();
    let on_row_context_menu = blame.on_row_context_menu.clone();
    let blame_gutter_width = crate::app::current_code_diff_font_size(cx) * 19.5;
    let review_layer_for_rows = review_layer_arc.clone();
    let review_groups_for_rows = review_groups.clone();

    div()
        .debug_selector(|| "idea-blame-view".into())
        .relative()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .flex()
        .flex_col()
        .bg(colors.background)
        .when_some(blame.focus_handle.as_ref(), |el, handle| {
            el.track_focus(handle).key_context("CodeCursorView")
        })
        .child(top_bar)
        .child(
            div()
                .debug_selector(|| "idea-blame-list-container".into())
                .flex_1()
                .min_h_0()
                .min_w_0()
                .relative()
                .overflow_hidden()
                .child(
                    // Full-height left Blame sidebar backdrop so short files
                    // still keep the gutter column and divider aligned down to
                    // the bottom edge, matching Diff's full-height frame.
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .w(blame_gutter_width)
                        .bg(colors.sidebar.opacity(0.35))
                        .border_r_1()
                        .border_color(colors.border),
                )
                .child(render_viewport_height_observer("blame", on_request_redraw))
                .child(
                    gpui_kit::uniform_list(
                        "idea-blame-rows",
                        line_count + bottom_spacer_rows_for("blame"),
                        move |range, window, cx| {
                            let theme = cx.theme();
                            let colors = theme.colors;
                            let rem = window.rem_size();
                            let font_size = rem * (f32::from(theme.mono_font_size) / 16.);
                            let font_family = theme.mono_font_family.clone();
                            let row_height = font_size * 1.6;
                            let line_digits = line_count.max(1).ilog10() as usize + 1;
                            let line_number_width = font_size * 0.7 * line_digits as f32 + rem;
                            let date_width = font_size * 6.4;
                            let hl_theme = theme.highlight_theme.as_ref();
                            range
                                .map(|ix| {
                                    if ix >= line_count {
                                        return div()
                                            .id(("idea-blame-spacer", ix))
                                            .h(row_height)
                                            .w_full()
                                            .into_any_element();
                                    }
                                    let entry = &lines_arc.lines[ix];
                                    let row = &prepared_rows[ix];
                                    let is_selected = expanded_line_no == Some(entry.line);
                                    let is_cursor = cursor_line_no == Some(entry.line);
                                    let line_search_spans = matched_spans.get(&entry.line);
                                    let same_commit = entry.oid.is_some()
                                        && highlight_oid.is_some()
                                        && entry.oid == highlight_oid;
                                    let gutter_bg = if entry.oid.is_none() {
                                        colors.warning.opacity(if same_commit || is_selected {
                                            0.24
                                        } else {
                                            0.12
                                        })
                                    } else if same_commit || is_selected {
                                        colors.primary.opacity(0.24)
                                    } else {
                                        colors.primary.opacity(0.04 + 0.14 * row.recency)
                                    };
                                    let bar_color = if entry.oid.is_none() {
                                        colors.warning
                                    } else {
                                        colors.primary.opacity(if same_commit || is_selected {
                                            1.0
                                        } else {
                                            0.25 + 0.65 * row.recency
                                        })
                                    };
                                    let code_bg = if is_cursor {
                                        colors.primary.opacity(0.11)
                                    } else if is_selected {
                                        colors.primary.opacity(0.14)
                                    } else if same_commit {
                                        colors.primary.opacity(0.08)
                                    } else if line_search_spans.is_some() {
                                        colors.warning.opacity(0.08)
                                    } else {
                                        colors.background
                                    };
                                    let pos = DiffLinePosition::new(
                                        path_str.clone(),
                                        DiffSide::Modified,
                                        entry.line,
                                    );
                                    let pos_for_code = pos.clone();
                                    let pos_for_marker = pos.clone();
                                    let line_no_for_menu = entry.line;
                                    let on_row_menu = on_row_context_menu.clone();
                                    let on_toggle = on_toggle_line.clone();
                                    let on_click_code = on_click_code_line.clone();
                                    let tooltip = row.tooltip.clone();

                                    // Compute Tree-sitter syntax highlights + search span highlights
                                    // only for the currently visible rows.
                                    let content_len = row.content.len();
                                    let line_start = row.byte_range.start;
                                    let mut highlights = if content_len > 0
                                        && let Some(hl) = syntax_highlighter.as_ref()
                                    {
                                        hl.styles(&row.byte_range, hl_theme)
                                            .into_iter()
                                            .filter_map(|(r, style)| {
                                                let start = r.start.saturating_sub(line_start);
                                                let end = r.end.saturating_sub(line_start);
                                                (start < end
                                                    && end <= content_len
                                                    && row.content.is_char_boundary(start)
                                                    && row.content.is_char_boundary(end))
                                                .then_some((start..end, style))
                                            })
                                            .collect::<Vec<_>>()
                                    } else {
                                        Vec::new()
                                    };
                                    if let Some(spans) = line_search_spans {
                                        for (span, bg) in spans {
                                            let start = span.start.min(content_len);
                                            let end = span.end.min(content_len);
                                            if start < end
                                                && row.content.is_char_boundary(start)
                                                && row.content.is_char_boundary(end)
                                            {
                                                highlights.push((
                                                    start..end,
                                                    gpui_kit::HighlightStyle {
                                                        background_color: Some(bg.unwrap_or_else(
                                                            || colors.warning.opacity(0.45),
                                                        )),
                                                        ..Default::default()
                                                    },
                                                ));
                                            }
                                        }
                                    }
                                    let code_el: AnyElement = if highlights.is_empty() {
                                        row.content.clone().into_any_element()
                                    } else {
                                        gpui_kit::StyledText::new(row.content.clone())
                                            .with_highlights(highlights)
                                            .into_any_element()
                                    };

                                    div()
                                        .id(("idea-blame-row", ix))
                                        .h(row_height)
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .bg(code_bg)
                                        .font_family(font_family.clone())
                                        .text_size(font_size)
                                        .line_height(row_height)
                                        .child(
                                            div()
                                                .id(("idea-blame-gutter", ix))
                                                .w(blame_gutter_width)
                                                .h_full()
                                                .flex_shrink_0()
                                                .flex()
                                                .items_center()
                                                .gap_1p5()
                                                .pr_2()
                                                .bg(gutter_bg)
                                                .hover(|g| g.bg(colors.primary.opacity(0.18)))
                                                .border_r_1()
                                                .border_color(colors.border)
                                                .when(!row.prev_same && ix > 0, |g| {
                                                    g.border_t_1()
                                                        .border_color(colors.border.opacity(0.5))
                                                })
                                                .cursor_pointer()
                                                .tooltip(move |window, cx| {
                                                    gpui_kit::component::tooltip::Tooltip::new(
                                                        tooltip.clone(),
                                                    )
                                                    .build(window, cx)
                                                })
                                                .on_click(move |_, window, cx| {
                                                    on_toggle(pos.clone(), window, cx);
                                                })
                                                .child(
                                                    div()
                                                        .w(px(3.0))
                                                        .h_full()
                                                        .flex_shrink_0()
                                                        .bg(bar_color),
                                                )
                                                .when(!row.prev_same, |g| {
                                                    g.child(
                                                        div()
                                                            .w(date_width)
                                                            .flex_shrink_0()
                                                            .text_color(colors.muted_foreground)
                                                            .child(row.date.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .truncate()
                                                            .text_color(if entry.oid.is_some() {
                                                                colors.foreground
                                                            } else {
                                                                colors.warning
                                                            })
                                                            .child(row.author.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .text_color(colors.muted_foreground)
                                                            .child(row.short_oid.clone()),
                                                    )
                                                }),
                                        )
                                        .child({
                                            let code_cell = div()
                                                .id(("idea-blame-code", ix))
                                                .test_support()
                                                .when(is_cursor, |el| {
                                                    el.debug_selector(|| "blame-cursor-row".into())
                                                })
                                                .flex_1()
                                                .min_w_0()
                                                .h_full()
                                                .flex()
                                                .items_center()
                                                .on_click(move |_, window, cx| {
                                                    on_click_code(
                                                        pos_for_code.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                })
                                                .child(
                                                    div()
                                                        .w(px(2.0))
                                                        .h_full()
                                                        .flex_shrink_0()
                                                        .when(is_cursor, |bar| {
                                                            bar.bg(colors.primary)
                                                        }),
                                                )
                                                .when_some(
                                                    review_layer_for_rows.as_ref(),
                                                    |el, review_layer| {
                                                        let group = review_groups_for_rows
                                                            .as_ref()
                                                            .and_then(|map| {
                                                                map.get(&entry.line)
                                                            });
                                                        el.child(
                                                            div()
                                                                .id((
                                                                    "blame-review-marker-slot",
                                                                    ix,
                                                                ))
                                                                .w(row_height)
                                                                .h_full()
                                                                .flex_shrink_0()
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .on_mouse_down(
                                                                    MouseButton::Left,
                                                                    |_, _, cx| {
                                                                        cx.stop_propagation()
                                                                    },
                                                                )
                                                                .when_some(
                                                                    group,
                                                                    |slot, group| {
                                                                        slot.child(
                                                                            render_review_gutter_popover(
                                                                                &pos_for_marker,
                                                                                group,
                                                                                review_layer,
                                                                                row_height,
                                                                                colors,
                                                                                cx,
                                                                            ),
                                                                        )
                                                                    },
                                                                ),
                                                        )
                                                    },
                                                )
                                                .child(
                                                    div()
                                                        .w(line_number_width)
                                                        .flex_shrink_0()
                                                        .pr_2()
                                                        .text_right()
                                                        .text_color(if is_cursor {
                                                            colors.primary
                                                        } else {
                                                            colors.muted_foreground
                                                        })
                                                        .child(row.line_label.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .debug_selector(move || {
                                                            format!("idea-blame-code-{ix}")
                                                        })
                                                        .flex_1()
                                                        .min_w_0()
                                                        .px_2()
                                                        .overflow_hidden()
                                                        .whitespace_nowrap()
                                                        .cursor_text()
                                                        .text_color(colors.foreground)
                                                        .child(code_el),
                                                );
                                            if let Some(build_menu) = on_row_menu {
                                                use gpui_kit::component::menu::ContextMenuExt as _;
                                                code_cell
                                                    .context_menu(move |menu, window, cx| {
                                                        build_menu(
                                                            line_no_for_menu,
                                                            menu,
                                                            window,
                                                            cx,
                                                        )
                                                    })
                                                    .occlude(true)
                                                    .into_any_element()
                                            } else {
                                                code_cell.into_any_element()
                                            }
                                        })
                                        .into_any_element()
                                })
                                .collect()
                        },
                    )
                    .size_full()
                    .track_scroll(&scroll_handle),
                )
                .vertical_scrollbar(&scroll_handle),
        )
        .children(search_overlays)
        .into_any_element()
}

fn format_blame_date(unix_secs: i64) -> String {
    if unix_secs <= 0 {
        return String::new();
    }
    let days = unix_secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    format!("{year:04}-{m:02}-{d:02}")
}

const REVIEW_SEVERITIES: [ReviewSeverity; 4] = [
    ReviewSeverity::Blocker,
    ReviewSeverity::Major,
    ReviewSeverity::Suggestion,
    ReviewSeverity::Note,
];

const REVIEW_CATEGORIES: [ReviewCategory; 7] = [
    ReviewCategory::Bug,
    ReviewCategory::Security,
    ReviewCategory::Performance,
    ReviewCategory::Design,
    ReviewCategory::Style,
    ReviewCategory::Test,
    ReviewCategory::General,
];

fn review_severity_rank(severity: ReviewSeverity) -> u8 {
    match severity {
        ReviewSeverity::Blocker => 4,
        ReviewSeverity::Major => 3,
        ReviewSeverity::Suggestion => 2,
        ReviewSeverity::Note => 1,
    }
}

pub fn build_review_decorations(
    data: &[ReviewAnnotationData],
    active_popover: Option<&crate::app::review::ActiveReviewPopover>,
    composer: Option<&ReviewPopoverComposerData>,
    colors: ThemeColor,
) -> Vec<DiffDecoration> {
    let Some(active) = active_popover else {
        return Vec::new();
    };
    if active.mode == crate::app::review::ReviewPopoverMode::Compose {
        return composer
            .and_then(|c| c.pending_range.clone())
            .map(|range| DiffDecoration::new(range).with_background(colors.info.opacity(0.14)))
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

pub fn build_review_gutter_markers(
    data: &[ReviewAnnotationData],
    annotations_visible: bool,
    active_popover: Option<&crate::app::review::ActiveReviewPopover>,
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

fn review_severity_color(severity: ReviewSeverity, colors: ThemeColor) -> gpui_kit::Hsla {
    match severity {
        ReviewSeverity::Blocker => colors.danger,
        ReviewSeverity::Major => colors.warning,
        ReviewSeverity::Suggestion => colors.info,
        ReviewSeverity::Note => colors.muted_foreground,
    }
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

pub fn classify_review_gutter_marker(
    pos: &DiffLinePosition,
    comments: &[ReviewAnnotationData],
    active_popover: Option<&crate::app::review::ActiveReviewPopover>,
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
        || active_popover.is_some_and(|active| {
            &active.anchor == pos && active.mode == crate::app::review::ReviewPopoverMode::Compose
        });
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

fn render_review_gutter_popover(
    pos: &DiffLinePosition,
    comments: &[ReviewAnnotationData],
    layer: &Rc<ReviewDiffLayer>,
    row_height: Pixels,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    let side_tag = match pos.side() {
        DiffSide::Original => "orig",
        DiffSide::Modified => "mod",
    };
    let is_open = layer
        .active_popover
        .as_ref()
        .is_some_and(|active| &active.anchor == pos);
    let active_mode = layer.active_popover.as_ref().map(|active| active.mode);
    let tint = if comments.is_empty() {
        colors.primary
    } else if let Some(highest) = comments
        .iter()
        .filter(|c| !c.resolved)
        .max_by_key(|c| review_severity_rank(c.severity))
    {
        review_severity_color(highest.severity, colors)
    } else {
        colors.muted_foreground
    };

    let marker_kind = classify_review_gutter_marker(pos, comments, layer.active_popover.as_ref());
    let bar_color = tint.opacity(if is_open { 0.95 } else { 0.55 });
    let marker_visual: AnyElement = match marker_kind {
        ReviewGutterMarkerKind::Anchor {
            count,
            continues_above,
            continues_below,
        } => div()
            .relative()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .when(continues_above, |el| {
                el.child(div().absolute().top_0().w(px(2.5)).h(px(3.0)).bg(bar_color))
            })
            .when(continues_below, |el| {
                el.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .w(px(2.5))
                        .h(px(3.0))
                        .bg(bar_color),
                )
            })
            .child(
                Icon::new(AssetIconName::MessageSquare)
                    .size_3()
                    .text_color(tint),
            )
            .when(count > 1, |el| {
                el.child(
                    div()
                        .absolute()
                        .right(px(0.0))
                        .bottom(px(0.0))
                        .px(px(2.0))
                        .rounded_xs()
                        .bg(tint)
                        .text_color(colors.primary_foreground)
                        .text_size(px(8.0))
                        .line_height(px(9.0))
                        .child(count.to_string()),
                )
            })
            .into_any_element(),
        ReviewGutterMarkerKind::RangeMiddle => div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(div().w(px(2.5)).h_full().bg(bar_color))
            .into_any_element(),
        ReviewGutterMarkerKind::RangeEnd => {
            let endpoint_color = tint.opacity(if is_open { 1.0 } else { 0.85 });
            div()
                .relative()
                .size_full()
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left(relative(0.5))
                        .ml(px(-1.25))
                        .w(px(2.5))
                        .h(relative(0.5))
                        .bg(bar_color),
                )
                .child(
                    div()
                        .absolute()
                        .top(relative(0.5))
                        .mt(px(-1.25))
                        .left(relative(0.5))
                        .ml(px(-1.25))
                        .w(px(7.5))
                        .h(px(2.5))
                        .rounded_bl_xs()
                        .rounded_r_full()
                        .bg(endpoint_color),
                )
                .into_any_element()
        }
    };

    let selector = format!("review-gutter-marker-{side_tag}-{}", pos.line());
    let trigger = Button::new(ElementId::Name(
        format!("review-gutter-btn:{}:{side_tag}:{}", pos.path(), pos.line()).into(),
    ))
    .debug_selector(move || selector.clone())
    .ghost()
    .p_0()
    .size(row_height)
    .rounded_xs()
    .child(marker_visual);

    let on_toggle_popover = layer.on_toggle_popover.clone();
    let pos_for_open = pos.clone();
    let pos_for_content = pos.clone();
    let layer_for_content = Rc::clone(layer);
    let comments_for_content: Vec<ReviewAnnotationData> = comments.to_vec();
    let popover_id = ElementId::Name(
        format!(
            "review-gutter-popover:{}:{side_tag}:{}",
            pos.path(),
            pos.line()
        )
        .into(),
    );
    let compose_focus = (is_open
        && active_mode == Some(crate::app::review::ReviewPopoverMode::Compose))
    .then(|| {
        layer
            .composer
            .as_ref()
            .map(|c| c.comment_input.read(cx).focus_handle(cx))
    })
    .flatten();

    let mut popover = Popover::new(popover_id)
        .anchor(Anchor::TopLeft)
        .offset(px(6.0))
        .arrow(true)
        .overlay_closable(true)
        .open(is_open)
        .on_open_change(move |open, window, cx| {
            on_toggle_popover(pos_for_open.clone(), *open, window, cx);
        })
        .trigger(trigger);
    if let Some(handle) = compose_focus {
        popover = popover.track_focus(&handle);
    }
    popover
        .content(move |_, _, cx| {
            let colors = cx.theme().colors;
            let show_compose = layer_for_content
                .active_popover
                .as_ref()
                .is_some_and(|active| {
                    active.mode == crate::app::review::ReviewPopoverMode::Compose
                });
            if show_compose && let Some(composer) = layer_for_content.composer.as_ref() {
                return render_review_compose_popover_body(composer, &layer_for_content, colors);
            }
            render_review_view_popover_body(
                &pos_for_content,
                &comments_for_content,
                &layer_for_content,
                colors,
            )
        })
        .into_any_element()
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
            return crate::app::format_line_range_label(first_lo, first_hi);
        }
    }
    format!("L{}", pos.line())
}

fn render_review_view_popover_body(
    pos: &DiffLinePosition,
    comments: &[ReviewAnnotationData],
    layer: &Rc<ReviewDiffLayer>,
    colors: ThemeColor,
) -> AnyElement {
    let on_begin_line = layer.on_begin_line_comment.clone();
    let on_toggle_popover = layer.on_toggle_popover.clone();
    let pos_for_add = pos.clone();
    let pos_for_close = pos.clone();
    let header_range = review_view_popover_header_label(pos, comments);
    let header_range_tooltip = header_range.clone();

    div()
        .debug_selector(|| "review-popover-content".into())
        .w(rems(22.0))
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .min_w_0()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .id("review-popover-header-range")
                        .debug_selector(|| "review-popover-header-range".into())
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(header_range_tooltip.clone())
                                .build(window, cx)
                        })
                        .child(header_range),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            Button::new("review-popover-add-here")
                                .debug_selector(|| "review-popover-add-here".into())
                                .xsmall()
                                .secondary()
                                .icon(Icon::new(AssetIconName::Plus).size_3())
                                .label(crate::t!("review.comment_add").to_string())
                                .on_click(move |_, window, cx| {
                                    on_begin_line(pos_for_add.clone(), window, cx);
                                }),
                        )
                        .child(
                            Button::new("review-popover-close")
                                .xsmall()
                                .ghost()
                                .icon(Icon::new(AssetIconName::Close).size_3())
                                .on_click(move |_, window, cx| {
                                    on_toggle_popover(pos_for_close.clone(), false, window, cx);
                                }),
                        ),
                ),
        )
        .child(
            div()
                .id("review-popover-comments-scroll")
                .max_h(rems(16.0))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_1p5()
                .children(comments.iter().map(|item| {
                    let accent = if item.resolved {
                        colors.muted_foreground
                    } else {
                        review_severity_color(item.severity, colors)
                    };
                    let range_label = if item.end_line > item.line {
                        format!("L{}–L{}", item.line, item.end_line)
                    } else {
                        format!("L{}", item.line)
                    };
                    let id_copy = item.id.clone();
                    let id_resolve = item.id.clone();
                    let id_edit = item.id.clone();
                    let id_delete = item.id.clone();
                    let on_copy = layer.on_copy.clone();
                    let on_resolve = layer.on_toggle_resolved.clone();
                    let on_edit = layer.on_edit.clone();
                    let on_delete = layer.on_delete.clone();
                    let resolve_tip = if item.resolved {
                        crate::t!("review.comment_unresolve").to_string()
                    } else {
                        crate::t!("review.comment_resolve").to_string()
                    };

                    div()
                        .p_2()
                        .rounded_md()
                        .border_1()
                        .border_color(accent.opacity(0.4))
                        .bg(colors
                            .sidebar
                            .opacity(if item.resolved { 0.45 } else { 0.85 }))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    Tag::new()
                                        .small()
                                        .text_color(accent)
                                        .child(crate::app::review::severity_label(item.severity)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(crate::app::review::category_label(item.category)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_family(crate::ui::MONO_FONT_FAMILY)
                                        .text_color(colors.muted_foreground)
                                        .child(range_label),
                                )
                                .child(div().flex_1())
                                .child(
                                    Button::new(ElementId::Name(
                                        format!("review-popover-copy:{}", item.id).into(),
                                    ))
                                    .debug_selector({
                                        let id = item.id.clone();
                                        move || format!("review-popover-copy-{id}")
                                    })
                                    .xsmall()
                                    .ghost()
                                    .icon(Icon::new(AssetIconName::Copy).size_3())
                                    .tooltip(crate::t!("review.comment_copy").to_string())
                                    .on_click(
                                        move |_, window, cx| {
                                            on_copy(id_copy.clone(), window, cx);
                                        },
                                    ),
                                )
                                .child(
                                    Button::new(ElementId::Name(
                                        format!("review-popover-resolve:{}", item.id).into(),
                                    ))
                                    .debug_selector({
                                        let id = item.id.clone();
                                        move || format!("review-popover-resolve-{id}")
                                    })
                                    .xsmall()
                                    .ghost()
                                    .icon(Icon::new(AssetIconName::Check).size_3())
                                    .tooltip(resolve_tip)
                                    .on_click(
                                        move |_, window, cx| {
                                            on_resolve(id_resolve.clone(), window, cx);
                                        },
                                    ),
                                )
                                .child(
                                    Button::new(ElementId::Name(
                                        format!("review-popover-edit:{}", item.id).into(),
                                    ))
                                    .debug_selector({
                                        let id = item.id.clone();
                                        move || format!("review-popover-edit-{id}")
                                    })
                                    .xsmall()
                                    .ghost()
                                    .icon(Icon::new(AssetIconName::Pencil).size_3())
                                    .tooltip(crate::t!("review.comment_edit").to_string())
                                    .on_click(
                                        move |_, window, cx| {
                                            on_edit(id_edit.clone(), window, cx);
                                        },
                                    ),
                                )
                                .child(
                                    Button::new(ElementId::Name(
                                        format!("review-popover-delete:{}", item.id).into(),
                                    ))
                                    .debug_selector({
                                        let id = item.id.clone();
                                        move || format!("review-popover-delete-{id}")
                                    })
                                    .xsmall()
                                    .ghost()
                                    .icon(Icon::new(AssetIconName::Trash).size_3())
                                    .tooltip(crate::t!("review.comment_delete").to_string())
                                    .on_click(
                                        move |_, window, cx| {
                                            on_delete(id_delete.clone(), window, cx);
                                        },
                                    ),
                                ),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(if item.resolved {
                                    colors.muted_foreground
                                } else {
                                    colors.foreground
                                })
                                .whitespace_normal()
                                .child(item.body.clone()),
                        )
                        .into_any_element()
                })),
        )
        .into_any_element()
}

fn render_review_compose_popover_body(
    composer: &ReviewPopoverComposerData,
    layer: &Rc<ReviewDiffLayer>,
    colors: ThemeColor,
) -> AnyElement {
    let on_cancel_top = layer.on_cancel_comment.clone();
    let on_cancel_btn = layer.on_cancel_comment.clone();
    let on_save = layer.on_save_comment.clone();
    let save_label = if composer.is_editing {
        crate::t!("review.comment_update").to_string()
    } else {
        crate::t!("review.comment_add").to_string()
    };

    let target_label_tooltip = composer.target_label.clone();

    div()
        .debug_selector(|| "review-popover-content".into())
        .w(rems(22.0))
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .min_w_0()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .id("review-popover-compose-target")
                        .debug_selector(|| "review-popover-compose-target".into())
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(target_label_tooltip.clone())
                                .build(window, cx)
                        })
                        .child(composer.target_label.clone()),
                )
                .child(
                    div().flex_shrink_0().child(
                        Button::new("review-popover-compose-close")
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(AssetIconName::Close).size_3())
                            .on_click(move |_, window, cx| on_cancel_top(window, cx)),
                    ),
                ),
        )
        .child(div().flex().items_center().flex_wrap().gap_1().children(
            REVIEW_SEVERITIES.into_iter().map(|severity| {
                let on_set = layer.on_set_severity.clone();
                let active = composer.severity == severity;
                let accent = review_severity_color(severity, colors);
                Button::new(ElementId::Name(
                    format!("review-popover-sev:{severity:?}").into(),
                ))
                .xsmall()
                .when(active, |b| b.secondary())
                .when(!active, |b| b.ghost())
                .selected(active)
                .on_click(move |_, window, cx| on_set(severity, window, cx))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(div().size(px(6.0)).rounded_full().bg(accent))
                        .child(crate::app::review::severity_label(severity)),
                )
            }),
        ))
        .child(div().flex().items_center().flex_wrap().gap_1().children(
            REVIEW_CATEGORIES.into_iter().map(|category| {
                let on_set = layer.on_set_category.clone();
                let active = composer.category == category;
                Button::new(ElementId::Name(
                    format!("review-popover-cat:{category:?}").into(),
                ))
                .xsmall()
                .when(active, |b| b.secondary())
                .when(!active, |b| b.ghost())
                .selected(active)
                .label(crate::app::review::category_label(category))
                .on_click(move |_, window, cx| on_set(category, window, cx))
            }),
        ))
        .child(
            div()
                .id("review-popover-input")
                .debug_selector(|| "review-popover-input".into())
                .h(rems(4.5))
                .w_full()
                .child(
                    Textarea::new(&composer.comment_input)
                        .aria_label(crate::t!("review.comment_label").to_string())
                        .h_full()
                        .w_full(),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap_1p5()
                .child(
                    Button::new("review-popover-cancel")
                        .debug_selector(|| "review-popover-cancel".into())
                        .compact()
                        .ghost()
                        .label(crate::t!("review.comment_cancel").to_string())
                        .on_click(move |_, window, cx| on_cancel_btn(window, cx)),
                )
                .child(
                    Button::new("review-popover-save")
                        .debug_selector(|| "review-popover-save".into())
                        .compact()
                        .primary()
                        .label(save_label)
                        .on_click(move |_, window, cx| on_save(window, cx)),
                ),
        )
        .into_any_element()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DiffOverviewKind {
    Added,
    Removed,
    Modified,
}

#[derive(Clone, Debug)]
struct DiffOverviewMarker {
    start_row: usize,
    end_row: usize,
    kind: DiffOverviewKind,
    jump_pos: DiffLinePosition,
}

struct CachedDiffOverview {
    patch_hash: u64,
    patch_len: usize,
    total_rows: usize,
    markers: Arc<Vec<DiffOverviewMarker>>,
}

thread_local! {
    static DIFF_OVERVIEW_CACHE: RefCell<Option<CachedDiffOverview>> = const { RefCell::new(None) };
}

fn parse_hunk_starts(line: &str) -> Option<(usize, usize)> {
    let rest = line.strip_prefix("@@ -")?;
    let end = rest.find(" @@")?;
    let (old_part, new_part) = rest[..end].split_once(" +")?;
    let old_start = old_part.split(',').next()?.parse::<usize>().ok()?;
    let new_start = new_part.split(',').next()?.parse::<usize>().ok()?;
    Some((old_start, new_start))
}

fn extract_diff_overview_markers(
    patch: &str,
    files: &[DiffFile],
) -> (usize, Vec<DiffOverviewMarker>) {
    if patch.is_empty() || files.is_empty() {
        return (0, Vec::new());
    }

    let mut sections: Vec<&str> = Vec::new();
    let mut current_start: Option<usize> = None;
    let mut offset = 0usize;
    for line in patch.split_inclusive('\n') {
        if line.starts_with("diff --git ") {
            if let Some(start) = current_start {
                sections.push(&patch[start..offset]);
            }
            current_start = Some(offset);
        }
        offset += line.len();
    }
    if let Some(start) = current_start {
        sections.push(&patch[start..]);
    } else {
        sections.push(patch);
    }

    let mut total_rows = 0usize;
    let mut markers: Vec<DiffOverviewMarker> = Vec::new();

    for (file_ix, section) in sections.into_iter().enumerate() {
        let Some(file) = files.get(file_ix) else {
            break;
        };
        let path = file.path().clone();
        let mut old_line = 0usize;
        let mut new_line = 0usize;
        let mut in_hunk = false;

        let mut run_start: Option<usize> = None;
        let mut run_has_add = false;
        let mut run_has_del = false;
        let mut run_jump: Option<DiffLinePosition> = None;

        let flush_run = |markers: &mut Vec<DiffOverviewMarker>,
                         run_start: &mut Option<usize>,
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
                    kind,
                    jump_pos,
                });
            }
            *run_has_add = false;
            *run_has_del = false;
        };

        for raw_line in section.lines() {
            let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
            if let Some((o_start, n_start)) = parse_hunk_starts(line) {
                flush_run(
                    &mut markers,
                    &mut run_start,
                    &mut run_has_add,
                    &mut run_has_del,
                    &mut run_jump,
                    total_rows,
                );
                old_line = o_start;
                new_line = n_start;
                in_hunk = true;
                continue;
            }
            if !in_hunk {
                continue;
            }
            if line.starts_with(' ') {
                flush_run(
                    &mut markers,
                    &mut run_start,
                    &mut run_has_add,
                    &mut run_has_del,
                    &mut run_jump,
                    total_rows,
                );
                if old_line > 0 {
                    old_line += 1;
                }
                if new_line > 0 {
                    new_line += 1;
                }
                total_rows += 1;
            } else if line.starts_with('-') {
                if run_start.is_none() {
                    run_start = Some(total_rows);
                    run_jump = Some(DiffLinePosition::new(
                        path.clone(),
                        DiffSide::Original,
                        old_line.max(1),
                    ));
                }
                run_has_del = true;
                if old_line > 0 {
                    old_line += 1;
                }
                total_rows += 1;
            } else if line.starts_with('+') {
                if run_start.is_none() {
                    run_start = Some(total_rows);
                    run_jump = Some(DiffLinePosition::new(
                        path.clone(),
                        DiffSide::Modified,
                        new_line.max(1),
                    ));
                }
                run_has_add = true;
                if new_line > 0 {
                    new_line += 1;
                }
                total_rows += 1;
            }
        }
        flush_run(
            &mut markers,
            &mut run_start,
            &mut run_has_add,
            &mut run_has_del,
            &mut run_jump,
            total_rows,
        );
    }

    (total_rows, markers)
}

struct CachedParsedPatch {
    ptr: usize,
    len: usize,
    sample_hash: u64,
    parsed: Option<Arc<githunk_git_types::ParsedPatch>>,
}

thread_local! {
    static PARSED_PATCH_CACHE: RefCell<Option<CachedParsedPatch>> = const { RefCell::new(None) };
}

fn patch_sample_hash(patch: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let bytes = patch.as_bytes();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

fn cached_parsed_single_file_patch(patch: &str) -> Option<Arc<githunk_git_types::ParsedPatch>> {
    let ptr = patch.as_ptr() as usize;
    let len = patch.len();
    let sample_hash = patch_sample_hash(patch);
    PARSED_PATCH_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(entry) = cache.as_ref()
            && entry.ptr == ptr
            && entry.len == len
            && entry.sample_hash == sample_hash
        {
            return entry.parsed.clone();
        }
        let parsed = githunk_git_types::parse_single_file_patch(patch).map(Arc::new);
        *cache = Some(CachedParsedPatch {
            ptr,
            len,
            sample_hash,
            parsed: parsed.clone(),
        });
        parsed
    })
}

fn cached_diff_overview(patch: &str, files: &[DiffFile]) -> (usize, Arc<Vec<DiffOverviewMarker>>) {
    let patch_len = patch.len();
    let patch_hash = patch_sample_hash(patch) ^ (files.len() as u64).rotate_left(17);

    DIFF_OVERVIEW_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(entry) = cache.as_ref()
            && entry.patch_hash == patch_hash
            && entry.patch_len == patch_len
        {
            return (entry.total_rows, Arc::clone(&entry.markers));
        }
        let (total_rows, markers) = extract_diff_overview_markers(patch, files);
        let markers = Arc::new(markers);
        *cache = Some(CachedDiffOverview {
            patch_hash,
            patch_len,
            total_rows,
            markers: Arc::clone(&markers),
        });
        (total_rows, markers)
    })
}

pub fn first_diff_change_position(patch: &str, files: &[DiffFile]) -> Option<DiffLinePosition> {
    let (_, markers) = extract_diff_overview_markers(patch, files);
    markers.into_iter().next().map(|m| m.jump_pos)
}

pub const DIFF_OVERVIEW_MARKER_OPACITY: f32 = 0.4;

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

fn render_diff_overview_strip(
    patch: &str,
    diff_state: &Entity<DiffState>,
    colors: ThemeColor,
    cx: &App,
) -> Option<AnyElement> {
    let files = diff_state.read(cx).files();
    let (total_rows, markers) = cached_diff_overview(patch, files);
    if total_rows == 0 || markers.is_empty() {
        return None;
    }
    let bottom_spacer_rows = if bottom_spacer_annotation(files).is_some() {
        bottom_spacer_fractional_rows_for("diff", cx)
    } else {
        0.0
    };
    let state = diff_state.clone();

    Some(
        div()
            .debug_selector(|| "diff-overview-ruler".into())
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(4.0))
            .w(px(6.0))
            .children(markers.iter().map(|marker| {
                let (top_frac, height_frac) = compute_overview_marker_fractions(
                    marker.start_row,
                    marker.end_row,
                    total_rows,
                    bottom_spacer_rows,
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

fn render_submodule_diff(
    path: Option<&Path>,
    sub: &SubmoduleDiff,
    submodule_exists: bool,
    is_conflict: bool,
    on_enter_submodule: DiffSubmoduleCallback,
    colors: ThemeColor,
) -> AnyElement {
    let before_label = if is_conflict {
        crate::t!("conflict.pane_current").to_string()
    } else {
        crate::t!("diff.submodule_before").to_string()
    };
    let after_label = if is_conflict {
        crate::t!("conflict.pane_incoming").to_string()
    } else {
        crate::t!("diff.submodule_after").to_string()
    };
    let path_buf = path.map(Path::to_path_buf);
    let side_card = |selector: &'static str,
                     label: String,
                     oid: Option<&str>,
                     accent: gpui_kit::Hsla,
                     dirty: bool| {
        div()
            .debug_selector(move || selector.into())
            .flex_1()
            .min_w_0()
            .p_4()
            .rounded_md()
            .border_1()
            .border_color(accent.opacity(0.45))
            .bg(colors.sidebar)
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(accent)
                            .child(label),
                    )
                    .when(dirty, |row| {
                        row.child(
                            Tag::new()
                                .text_color(colors.warning)
                                .child(crate::t!("diff.submodule_dirty").to_string()),
                        )
                    }),
            )
            .child(match oid {
                Some(oid) if !oid.is_empty() => {
                    let copy_label = crate::t!("commit_menu.copy_sha").to_string();
                    let oid_selector = format!("{selector}-oid");
                    let copy_selector = format!("{selector}-copy");
                    div()
                        .p_2()
                        .rounded_sm()
                        .bg(colors.background)
                        .border_1()
                        .border_color(colors.border)
                        .flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .child(
                            div()
                                .debug_selector(move || oid_selector.clone())
                                .flex_1()
                                .min_w_0()
                                .cursor_text()
                                .font_family(crate::ui::MONO_FONT_FAMILY)
                                .text_color(accent)
                                .child(SelectableText::new(
                                    ElementId::Name(format!("{selector}-oid-{oid}").into()),
                                    oid.to_owned(),
                                )),
                        )
                        .child(
                            div()
                                .debug_selector(move || copy_selector.clone())
                                .flex_shrink_0()
                                .child(
                                    Clipboard::new(ElementId::Name(
                                        format!("{selector}-copy-{oid}").into(),
                                    ))
                                    .value(oid.to_owned())
                                    .tooltip(copy_label.clone())
                                    .accessibility_label(copy_label),
                                ),
                        )
                        .into_any_element()
                }
                _ => div()
                    .p_2()
                    .rounded_sm()
                    .bg(colors.background)
                    .border_1()
                    .border_color(colors.border)
                    .text_color(colors.muted_foreground)
                    .child(crate::t!("diff.not_present").to_string())
                    .into_any_element(),
            })
    };

    div()
        .debug_selector(|| "diff-submodule-view".into())
        .flex_1()
        .min_h_0()
        .p_6()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(crate::t!("diff.submodule_title").to_string()),
                )
                .when(submodule_exists, |row| {
                    if let Some(path_buf) = path_buf {
                        row.child(
                            Button::new("diff-open-submodule")
                                .debug_selector(|| "diff-open-submodule".into())
                                .label(crate::t!("diff.submodule_open").to_string())
                                .secondary()
                                .on_click(move |_, window, cx| {
                                    on_enter_submodule(path_buf.clone(), window, cx);
                                }),
                        )
                    } else {
                        row
                    }
                }),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap_4()
                .min_w_0()
                .child(side_card(
                    "diff-submodule-before",
                    before_label,
                    sub.before_oid.as_deref(),
                    colors.danger,
                    false,
                ))
                .child(side_card(
                    "diff-submodule-after",
                    after_label,
                    sub.after_oid.as_deref(),
                    colors.success,
                    sub.dirty,
                )),
        )
        .into_any_element()
}

struct CachedSharedMarkdown {
    source: std::sync::Weak<String>,
    shared: SharedString,
}

thread_local! {
    static MARKDOWN_SHARED_CACHE: RefCell<Vec<CachedSharedMarkdown>> = const { RefCell::new(Vec::new()) };
}

pub fn cached_shared_markdown(text: &Arc<String>) -> SharedString {
    MARKDOWN_SHARED_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(entry) = cache.iter().find(|e| {
            e.source
                .upgrade()
                .is_some_and(|prev| Arc::ptr_eq(&prev, text))
        }) {
            return entry.shared.clone();
        }
        let shared = SharedString::from(text.as_ref().clone());
        if cache.len() >= 4 {
            cache.remove(0);
        }
        cache.push(CachedSharedMarkdown {
            source: Arc::downgrade(text),
            shared: shared.clone(),
        });
        shared
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MarkdownDiffRow {
    Unchanged(SharedString),
    Removed(SharedString),
    Added(SharedString),
    Modified {
        before: SharedString,
        after: SharedString,
    },
}

fn split_markdown_blocks(source: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current = String::new();
    let mut fence: Option<(char, usize)> = None;

    let flush = |blocks: &mut Vec<String>, current: &mut String| {
        let trimmed = current.trim();
        if !trimmed.is_empty() {
            blocks.push(trimmed.to_owned());
        }
        current.clear();
    };

    for raw_line in source.lines() {
        let trimmed_start = raw_line.trim_start();
        if let Some((ch, min_len)) = fence {
            current.push_str(raw_line);
            current.push('\n');
            let count = trimmed_start.chars().take_while(|&c| c == ch).count();
            if count >= min_len && trimmed_start[count..].trim().is_empty() {
                fence = None;
                flush(&mut blocks, &mut current);
            }
            continue;
        }

        let first = trimmed_start.chars().next();
        if matches!(first, Some('`' | '~')) {
            let ch = first.unwrap();
            let count = trimmed_start.chars().take_while(|&c| c == ch).count();
            if count >= 3 {
                flush(&mut blocks, &mut current);
                fence = Some((ch, count));
                current.push_str(raw_line);
                current.push('\n');
                continue;
            }
        }

        if raw_line.trim().is_empty() {
            flush(&mut blocks, &mut current);
            continue;
        }

        if trimmed_start.starts_with('#')
            && trimmed_start
                .trim_start_matches('#')
                .starts_with(|c: char| c.is_whitespace())
        {
            flush(&mut blocks, &mut current);
            blocks.push(raw_line.trim().to_owned());
            continue;
        }

        current.push_str(raw_line);
        current.push('\n');
    }
    flush(&mut blocks, &mut current);
    blocks
}

fn coalesce_unchanged_rows(rows: Vec<MarkdownDiffRow>) -> Vec<MarkdownDiffRow> {
    let mut merged: Vec<MarkdownDiffRow> = Vec::with_capacity(rows.len());
    let mut pending_unchanged: Vec<String> = Vec::new();

    let flush_unchanged = |merged: &mut Vec<MarkdownDiffRow>, pending: &mut Vec<String>| {
        if !pending.is_empty() {
            merged.push(MarkdownDiffRow::Unchanged(SharedString::from(
                pending.join("\n\n"),
            )));
            pending.clear();
        }
    };

    for row in rows {
        match row {
            MarkdownDiffRow::Unchanged(text) => pending_unchanged.push(text.to_string()),
            other => {
                flush_unchanged(&mut merged, &mut pending_unchanged);
                merged.push(other);
            }
        }
    }
    flush_unchanged(&mut merged, &mut pending_unchanged);
    merged
}

fn align_markdown_blocks(before: Option<&str>, after: Option<&str>) -> Vec<MarkdownDiffRow> {
    let before_trimmed = before.map(str::trim).filter(|s| !s.is_empty());
    let after_trimmed = after.map(str::trim).filter(|s| !s.is_empty());

    match (before_trimmed, after_trimmed) {
        (None, None) => return Vec::new(),
        (None, Some(after_text)) => {
            return vec![MarkdownDiffRow::Added(SharedString::from(
                after_text.to_owned(),
            ))];
        }
        (Some(before_text), None) => {
            return vec![MarkdownDiffRow::Removed(SharedString::from(
                before_text.to_owned(),
            ))];
        }
        (Some(b), Some(a)) if b == a => {
            return vec![MarkdownDiffRow::Unchanged(SharedString::from(a.to_owned()))];
        }
        _ => {}
    }

    let before_blocks = before.map(split_markdown_blocks).unwrap_or_default();
    let after_blocks = after.map(split_markdown_blocks).unwrap_or_default();

    let n = before_blocks.len();
    let m = after_blocks.len();
    if n.saturating_mul(m) > 250_000 {
        let len = n.max(m);
        let mut rows = Vec::with_capacity(len);
        for i in 0..len {
            match (before_blocks.get(i), after_blocks.get(i)) {
                (Some(b), Some(a)) if b == a => {
                    rows.push(MarkdownDiffRow::Unchanged(SharedString::from(b.clone())));
                }
                (Some(b), Some(a)) => rows.push(MarkdownDiffRow::Modified {
                    before: SharedString::from(b.clone()),
                    after: SharedString::from(a.clone()),
                }),
                (Some(b), None) => {
                    rows.push(MarkdownDiffRow::Removed(SharedString::from(b.clone())));
                }
                (None, Some(a)) => {
                    rows.push(MarkdownDiffRow::Added(SharedString::from(a.clone())));
                }
                (None, None) => {}
            }
        }
        return coalesce_unchanged_rows(rows);
    }

    let mut dp = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if before_blocks[i] == after_blocks[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }

    let mut rows = Vec::new();
    let mut pending_removed: Vec<String> = Vec::new();
    let mut pending_added: Vec<String> = Vec::new();

    let flush_pending =
        |rows: &mut Vec<MarkdownDiffRow>, removed: &mut Vec<String>, added: &mut Vec<String>| {
            let pairs = removed.len().min(added.len());
            let mut rem_iter = removed.drain(..);
            let mut add_iter = added.drain(..);
            for _ in 0..pairs {
                rows.push(MarkdownDiffRow::Modified {
                    before: SharedString::from(rem_iter.next().unwrap()),
                    after: SharedString::from(add_iter.next().unwrap()),
                });
            }
            for b in rem_iter {
                rows.push(MarkdownDiffRow::Removed(SharedString::from(b)));
            }
            for a in add_iter {
                rows.push(MarkdownDiffRow::Added(SharedString::from(a)));
            }
        };

    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && before_blocks[i] == after_blocks[j] {
            flush_pending(&mut rows, &mut pending_removed, &mut pending_added);
            rows.push(MarkdownDiffRow::Unchanged(SharedString::from(
                before_blocks[i].clone(),
            )));
            i += 1;
            j += 1;
        } else if i < n && (j == m || dp[i + 1][j] >= dp[i][j + 1]) {
            pending_removed.push(before_blocks[i].clone());
            i += 1;
        } else {
            pending_added.push(after_blocks[j].clone());
            j += 1;
        }
    }
    flush_pending(&mut rows, &mut pending_removed, &mut pending_added);
    coalesce_unchanged_rows(rows)
}

struct CachedMarkdownDiff {
    before_src: Option<std::sync::Weak<String>>,
    after_src: Option<std::sync::Weak<String>>,
    rows: Arc<Vec<MarkdownDiffRow>>,
}

thread_local! {
    static MARKDOWN_DIFF_CACHE: RefCell<Option<CachedMarkdownDiff>> = const { RefCell::new(None) };
}

fn weak_arc_eq(cached: Option<&std::sync::Weak<String>>, live: Option<&Arc<String>>) -> bool {
    match (cached, live) {
        (None, None) => true,
        (Some(w), Some(a)) => w.upgrade().is_some_and(|prev| Arc::ptr_eq(&prev, a)),
        _ => false,
    }
}

fn cached_markdown_diff_rows(
    before: Option<&Arc<String>>,
    after: Option<&Arc<String>>,
) -> Arc<Vec<MarkdownDiffRow>> {
    MARKDOWN_DIFF_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(entry) = cache.as_ref()
            && weak_arc_eq(entry.before_src.as_ref(), before)
            && weak_arc_eq(entry.after_src.as_ref(), after)
        {
            return Arc::clone(&entry.rows);
        }
        let rows = Arc::new(align_markdown_blocks(
            before.map(|s| s.as_str()),
            after.map(|s| s.as_str()),
        ));
        *cache = Some(CachedMarkdownDiff {
            before_src: before.map(Arc::downgrade),
            after_src: after.map(Arc::downgrade),
            rows: Arc::clone(&rows),
        });
        rows
    })
}

fn render_markdown_preview(
    before: Option<&Arc<String>>,
    after: Option<&Arc<String>>,
    on_request_redraw: Option<super::RedrawCallback>,
    colors: ThemeColor,
) -> AnyElement {
    let rows = cached_markdown_diff_rows(before, after);
    let removed_bg = colors.danger.opacity(0.10);
    let added_bg = colors.success.opacity(0.10);
    let empty_bg = colors.background;

    let render_cell = |id: (&'static str, usize),
                       block: Option<SharedString>,
                       bg: Option<gpui_kit::Hsla>,
                       accent_bar: Option<gpui_kit::Hsla>| {
        let mut cell = div().flex_1().min_w_0().flex().flex_row();
        if let Some(bg) = bg {
            cell = cell.bg(bg);
        }
        if let Some(accent) = accent_bar {
            cell = cell.child(div().w(px(3.0)).flex_shrink_0().bg(accent));
        }
        match block {
            Some(markdown) => cell
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .px_3()
                        .py_2()
                        .child(TextView::markdown(id, markdown).selectable(true)),
                )
                .into_any_element(),
            None => cell
                .bg(empty_bg)
                .child(div().flex_1().min_h(px(24.0)))
                .into_any_element(),
        }
    };

    div()
        .debug_selector(|| "diff-markdown-preview".into())
        .relative()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .bg(colors.background)
        .child(render_viewport_height_observer(
            "diff-markdown",
            on_request_redraw,
        ))
        .child(if rows.is_empty() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .text_color(colors.muted_foreground)
                .child(crate::t!("diff.not_present").to_string())
                .into_any_element()
        } else {
            div()
                .debug_selector(|| "diff-markdown-synced-scroll".into())
                .flex_1()
                .min_h_0()
                .min_w_0()
                .flex()
                .flex_col()
                .overflow_y_scrollbar()
                .children(rows.iter().enumerate().map(|(ix, row)| {
                    let (left, right) = match row {
                        MarkdownDiffRow::Unchanged(text) => (
                            render_cell(("diff-md-l", ix), Some(text.clone()), None, None),
                            render_cell(("diff-md-r", ix), Some(text.clone()), None, None),
                        ),
                        MarkdownDiffRow::Removed(text) => (
                            render_cell(
                                ("diff-md-l", ix),
                                Some(text.clone()),
                                Some(removed_bg),
                                Some(colors.danger),
                            ),
                            render_cell(("diff-md-r", ix), None, None, None),
                        ),
                        MarkdownDiffRow::Added(text) => (
                            render_cell(("diff-md-l", ix), None, None, None),
                            render_cell(
                                ("diff-md-r", ix),
                                Some(text.clone()),
                                Some(added_bg),
                                Some(colors.success),
                            ),
                        ),
                        MarkdownDiffRow::Modified { before, after } => (
                            render_cell(
                                ("diff-md-l", ix),
                                Some(before.clone()),
                                Some(removed_bg),
                                Some(colors.danger),
                            ),
                            render_cell(
                                ("diff-md-r", ix),
                                Some(after.clone()),
                                Some(added_bg),
                                Some(colors.success),
                            ),
                        ),
                    };
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .when(ix == 0, |d| {
                                    d.debug_selector(|| "diff-markdown-before".into())
                                })
                                .child(left),
                        )
                        .child(div().w_px().flex_shrink_0().bg(colors.border))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .when(ix == 0, |d| {
                                    d.debug_selector(|| "diff-markdown-after".into())
                                })
                                .child(right),
                        )
                }))
                .child(
                    div()
                        .h(bottom_spacer_height_for("diff-markdown"))
                        .flex_shrink_0(),
                )
                .into_any_element()
        })
        .into_any_element()
}

#[derive(Default)]
struct SelectionAutoScrollState {
    dragging: bool,
    pane_x: (Pixels, Pixels),
    viewport_center: Point<Pixels>,
    last_pointer: Point<Pixels>,
    scroll_delta: Point<Pixels>,
    dispatching_synthetic: bool,
    auto_scroll: gpui_kit::base::AutoScroll,
}

impl SelectionAutoScrollState {
    fn stop(&mut self) {
        self.dragging = false;
        self.scroll_delta = Point::default();
        self.auto_scroll.stop();
    }
}

/// Computes the horizontal auto-scroll delta (in pixels per frame) when the
/// user drags a text selection near or past the left/right edges of a pane.
///
/// Positive delta means scrolling right (revealing content further right);
/// negative delta means scrolling left (revealing content further left).
pub fn compute_horizontal_auto_scroll_delta(
    x: Pixels,
    pane_left: Pixels,
    pane_right: Pixels,
) -> Option<Pixels> {
    const MIN_SPEED: f32 = 12.0;
    const MAX_SPEED: f32 = 64.0;
    const LEFT_INNER_ZONE: f32 = 36.0;
    const RIGHT_INNER_ZONE: f32 = 24.0;
    const OUTER_RAMP: f32 = 80.0;

    if pane_right - pane_left <= px(LEFT_INNER_ZONE + RIGHT_INNER_ZONE + 4.0) {
        return None;
    }

    let right_trigger = pane_right - px(RIGHT_INNER_ZONE);
    let left_trigger = pane_left + px(LEFT_INNER_ZONE);

    if x > right_trigger {
        let t = ((x - right_trigger) / px(RIGHT_INNER_ZONE + OUTER_RAMP)).min(1.0);
        Some(px(MIN_SPEED + t * (MAX_SPEED - MIN_SPEED)))
    } else if x < left_trigger {
        let t = ((left_trigger - x) / px(LEFT_INNER_ZONE + OUTER_RAMP)).min(1.0);
        Some(px(-(MIN_SPEED + t * (MAX_SPEED - MIN_SPEED))))
    } else {
        None
    }
}

/// Computes the vertical auto-scroll delta (in pixels per frame) when the
/// user drags a text selection near or past the top/bottom edges of a viewport.
///
/// Positive delta means scrolling down (revealing lines further down);
/// negative delta means scrolling up (revealing lines further up).
pub fn compute_vertical_auto_scroll_delta(
    y: Pixels,
    viewport_top: Pixels,
    viewport_bottom: Pixels,
) -> Option<Pixels> {
    const MIN_SPEED: f32 = 10.0;
    const MAX_SPEED: f32 = 56.0;
    const TOP_INNER_ZONE: f32 = 24.0;
    const BOTTOM_INNER_ZONE: f32 = 36.0;
    const OUTER_RAMP: f32 = 80.0;

    if viewport_bottom - viewport_top <= px(TOP_INNER_ZONE + BOTTOM_INNER_ZONE + 4.0) {
        return None;
    }

    let bottom_trigger = viewport_bottom - px(BOTTOM_INNER_ZONE);
    let top_trigger = viewport_top + px(TOP_INNER_ZONE);

    if y > bottom_trigger {
        let t = ((y - bottom_trigger) / px(BOTTOM_INNER_ZONE + OUTER_RAMP)).min(1.0);
        Some(px(MIN_SPEED + t * (MAX_SPEED - MIN_SPEED)))
    } else if y < top_trigger {
        let t = ((top_trigger - y) / px(TOP_INNER_ZONE + OUTER_RAMP)).min(1.0);
        Some(px(-(MIN_SPEED + t * (MAX_SPEED - MIN_SPEED))))
    } else {
        None
    }
}

const SPLIT_DIVIDER_HIT_HALF_WIDTH: f32 = 5.0;

/// Renders only the animated hover/press/drag pill (without a resting 1px
/// hairline) because `gpui_kit::component::diff::Diff` already draws the
/// resting 1px vertical border between the original and modified panes.
fn split_divider_pill_appearance() -> gpui_kit::base::ResizeHandleRenderer {
    Rc::new(|handle, window, cx| {
        use gpui_kit::base::{ResizeHandleState, Transition, transition};
        let (target_length, target_opacity) = match handle.state() {
            ResizeHandleState::Idle => (px(0.), 0.),
            ResizeHandleState::Hovered => (px(20.), 0.35),
            ResizeHandleState::Pressed => (px(28.), 0.6),
            ResizeHandleState::Dragging => (px(44.), 0.9),
        };
        let motion = cx.theme().motion_tokens();
        let policy = Transition::new(motion.duration_fast).easing(motion.easing_move.clone());
        let length = transition(
            "diff-split-divider-indicator-length",
            target_length,
            policy.clone(),
            window,
            cx,
        );
        let opacity = transition(
            "diff-split-divider-indicator-opacity",
            target_opacity,
            policy,
            window,
            cx,
        )
        .clamp(0., 1.);
        const INDICATOR_THICKNESS: Pixels = px(3.);
        Some(
            div()
                .flex_none()
                .flex()
                .w(px(1.))
                .h_full()
                .items_center()
                .when(length > px(0.5), |line| {
                    line.child(
                        div()
                            .flex_none()
                            .rounded(cx.theme().radius_full())
                            .bg(cx.theme().colors.muted_foreground)
                            .opacity(opacity)
                            .w(INDICATOR_THICKNESS)
                            .h(length)
                            .ml((INDICATOR_THICKNESS - px(1.)) * -0.5),
                    )
                })
                .into_any_element(),
        )
    })
}

#[derive(Clone)]
struct SplitDividerDrag;

impl gpui_kit::Render for SplitDividerDrag {
    fn render(&mut self, _: &mut Window, _: &mut gpui_kit::Context<Self>) -> impl IntoElement {
        gpui_kit::Empty
    }
}

#[derive(Default)]
struct SplitDividerDragState {
    dragging: bool,
    last_ratio: f32,
}

struct SplitDividerOverlay {
    split_ratio: f32,
    on_set_split_ratio: DiffSplitRatioCallback,
}

fn split_divider_overlay(
    split_ratio: f32,
    on_set_split_ratio: DiffSplitRatioCallback,
) -> impl IntoElement {
    SplitDividerOverlay {
        split_ratio,
        on_set_split_ratio,
    }
}

impl Element for SplitDividerOverlay {
    type RequestLayoutState = ();
    type PrepaintState = (Bounds<Pixels>, Entity<SplitDividerDragState>);

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::Name("diff-split-divider-overlay".into()))
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    #[allow(clippy::field_reassign_with_default)]
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.position = Position::Absolute;
        style.inset.top = px(0.).into();
        style.inset.left = px(0.).into();
        style.size = size(relative(1.).into(), relative(1.).into());
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let state = window.use_keyed_state(
            ElementId::Name("diff-split-divider-drag-state".into()),
            cx,
            |_, _| SplitDividerDragState {
                dragging: false,
                last_ratio: crate::settings::DEFAULT_DIFF_SPLIT_RATIO,
            },
        );
        (bounds, state)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        (bounds, state): &mut Self::PrepaintState,
        window: &mut Window,
        _: &mut App,
    ) {
        let bounds = *bounds;
        let split_ratio = self.split_ratio;
        let on_set_split_ratio = self.on_set_split_ratio.clone();

        window.on_mouse_event({
            let state = state.clone();
            let on_set = on_set_split_ratio.clone();
            move |event: &MouseDownEvent, phase, window, cx| {
                if !phase.capture() || event.button != MouseButton::Left {
                    return;
                }
                if !bounds.contains(&event.position) || bounds.size.width <= px(1.0) {
                    return;
                }
                let seam_x = bounds.left() + bounds.size.width * split_ratio;
                if (event.position.x - seam_x).abs() > px(SPLIT_DIVIDER_HIT_HALF_WIDTH) {
                    return;
                }
                if event.click_count >= 2 {
                    let default_ratio = crate::settings::DEFAULT_DIFF_SPLIT_RATIO;
                    state.update(cx, |s, _| {
                        s.dragging = false;
                        s.last_ratio = default_ratio;
                    });
                    on_set(default_ratio, true, window, cx);
                } else {
                    state.update(cx, |s, _| {
                        s.dragging = true;
                        s.last_ratio = split_ratio;
                    });
                }
            }
        });

        window.on_mouse_event({
            let state = state.clone();
            let on_set = on_set_split_ratio.clone();
            move |event: &MouseMoveEvent, phase, window, cx| {
                if !phase.capture() || !state.read(cx).dragging {
                    return;
                }
                if event.pressed_button != Some(MouseButton::Left) {
                    let ratio = state.read(cx).last_ratio;
                    state.update(cx, |s, _| s.dragging = false);
                    on_set(ratio, true, window, cx);
                    return;
                }
                if bounds.size.width <= px(1.0) {
                    return;
                }
                let next = ((event.position.x - bounds.left()) / bounds.size.width).clamp(
                    crate::settings::DIFF_SPLIT_RATIO_MIN,
                    crate::settings::DIFF_SPLIT_RATIO_MAX,
                );
                state.update(cx, |s, _| s.last_ratio = next);
                on_set(next, false, window, cx);
            }
        });

        window.on_mouse_event({
            let state = state.clone();
            let on_set = on_set_split_ratio;
            move |event: &MouseUpEvent, phase, window, cx| {
                if !phase.capture() || event.button != MouseButton::Left || !state.read(cx).dragging
                {
                    return;
                }
                let ratio = if bounds.size.width > px(1.0) {
                    ((event.position.x - bounds.left()) / bounds.size.width).clamp(
                        crate::settings::DIFF_SPLIT_RATIO_MIN,
                        crate::settings::DIFF_SPLIT_RATIO_MAX,
                    )
                } else {
                    state.read(cx).last_ratio
                };
                state.update(cx, |s, _| {
                    s.dragging = false;
                    s.last_ratio = ratio;
                });
                on_set(ratio, true, window, cx);
            }
        });
    }
}

struct SelectionAutoScroll {
    split_mode: bool,
    split_ratio: f32,
}

/// Overlay element that enables both horizontal and vertical auto-scrolling
/// while dragging a text selection toward or beyond any edge of a `Diff`
/// viewport (covering both Diff view in Unified/Split modes and File Preview).
pub fn selection_auto_scroll(split_mode: bool, split_ratio: f32) -> impl IntoElement {
    SelectionAutoScroll {
        split_mode,
        split_ratio,
    }
}

impl Element for SelectionAutoScroll {
    type RequestLayoutState = ();
    type PrepaintState = (Bounds<Pixels>, Entity<SelectionAutoScrollState>);

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::Name("diff-selection-auto-scroll".into()))
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    #[allow(clippy::field_reassign_with_default)]
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.position = Position::Absolute;
        style.inset.top = px(0.).into();
        style.inset.left = px(0.).into();
        style.size = size(relative(1.).into(), relative(1.).into());
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let state = window.use_keyed_state(
            ElementId::Name("diff-selection-auto-scroll-state".into()),
            cx,
            |_, _| SelectionAutoScrollState::default(),
        );
        (bounds, state)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        (bounds, state): &mut Self::PrepaintState,
        window: &mut Window,
        _: &mut App,
    ) {
        let bounds = *bounds;
        let split_mode = self.split_mode;
        let split_ratio = self.split_ratio;

        window.on_mouse_event({
            let state = state.clone();
            move |event: &MouseDownEvent, phase, _, cx| {
                if !phase.capture() || event.button != MouseButton::Left {
                    return;
                }
                if bounds.contains(&event.position) {
                    let mid_x = bounds.left() + bounds.size.width * split_ratio;
                    if split_mode
                        && (event.position.x - mid_x).abs() <= px(SPLIT_DIVIDER_HIT_HALF_WIDTH)
                    {
                        return;
                    }
                    let pane_x = if split_mode {
                        if event.position.x < mid_x {
                            (bounds.left(), mid_x)
                        } else {
                            (mid_x, bounds.right())
                        }
                    } else {
                        (bounds.left(), bounds.right())
                    };
                    state.update(cx, |s, _| {
                        s.dragging = true;
                        s.pane_x = pane_x;
                        s.viewport_center = bounds.center();
                        s.last_pointer = event.position;
                        s.scroll_delta = Point::default();
                        s.auto_scroll.stop();
                    });
                } else if state.read(cx).dragging {
                    state.update(cx, |s, _| s.stop());
                }
            }
        });

        window.on_mouse_event({
            let state = state.clone();
            move |event: &MouseMoveEvent, phase, window, cx| {
                if !phase.capture() {
                    return;
                }
                let (dispatching, dragging, pane_x) = {
                    let s = state.read(cx);
                    (s.dispatching_synthetic, s.dragging, s.pane_x)
                };
                if dispatching {
                    return;
                }
                if event.pressed_button != Some(MouseButton::Left) {
                    if dragging {
                        state.update(cx, |s, _| s.stop());
                    }
                    return;
                }
                if !dragging {
                    return;
                }

                let dx = compute_horizontal_auto_scroll_delta(event.position.x, pane_x.0, pane_x.1)
                    .unwrap_or(px(0.));
                let dy = compute_vertical_auto_scroll_delta(
                    event.position.y,
                    bounds.top(),
                    bounds.bottom(),
                )
                .unwrap_or(px(0.));
                let active = (dx != px(0.) || dy != px(0.)).then_some(px(1.));
                let window_handle = window.window_handle();
                state.update(cx, |s, cx| {
                    s.last_pointer = event.position;
                    s.viewport_center = bounds.center();
                    s.scroll_delta = point(dx, dy);
                    s.auto_scroll.set(active, cx, move |_, state, cx| {
                        let scroll_pos = state.viewport_center;
                        let pointer_pos = state.last_pointer;
                        let delta = state.scroll_delta;
                        let weak = cx.weak_entity();
                        cx.defer(move |cx| {
                            _ = window_handle.update(cx, |_, window, cx| {
                                if delta.x != px(0.) {
                                    window.dispatch_event(
                                        ScrollEvent {
                                            position: scroll_pos,
                                            delta: ScrollDelta::Pixels(point(-delta.x, px(0.))),
                                            ..Default::default()
                                        }
                                        .to_platform_input(),
                                        cx,
                                    );
                                }
                                if delta.y != px(0.) {
                                    window.dispatch_event(
                                        ScrollEvent {
                                            position: scroll_pos,
                                            delta: ScrollDelta::Pixels(point(px(0.), -delta.y)),
                                            ..Default::default()
                                        }
                                        .to_platform_input(),
                                        cx,
                                    );
                                }
                                if let Some(entity) = weak.upgrade() {
                                    entity.update(cx, |s, _| s.dispatching_synthetic = true);
                                    window.dispatch_event(
                                        MouseMoveEvent {
                                            position: pointer_pos,
                                            pressed_button: Some(MouseButton::Left),
                                            modifiers: window.modifiers(),
                                        }
                                        .to_platform_input(),
                                        cx,
                                    );
                                    entity.update(cx, |s, _| s.dispatching_synthetic = false);
                                }
                            });
                        });
                    });
                });
            }
        });

        window.on_mouse_event({
            let state = state.clone();
            move |event: &MouseUpEvent, phase, _, cx| {
                if phase.capture() && event.button == MouseButton::Left && state.read(cx).dragging {
                    state.update(cx, |s, _| s.stop());
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::AppContext;
    use gpui_kit::component::diff::{DiffFile, DiffMode, DiffState};
    use std::path::Path;

    #[test]
    fn first_diff_change_position_locates_first_hunk_in_full_context_patch() {
        let mut before = String::new();
        let mut after = String::new();
        for i in 1..=30 {
            before.push_str(&format!("line {i}\n"));
            if i == 20 {
                after.push_str("line 20 changed\n");
            } else {
                after.push_str(&format!("line {i}\n"));
            }
        }
        let diff = githunk_git_core::diff_contents(
            Path::new("src/demo.rs"),
            before.as_bytes(),
            after.as_bytes(),
        )
        .unwrap();
        let source = if !diff.full_patch.is_empty() {
            diff.full_patch.as_str()
        } else {
            diff.patch.as_str()
        };
        let files = DiffFile::parse(source).unwrap();
        let pos =
            super::first_diff_change_position(source, &files).expect("should locate first change");
        assert_eq!(pos.path(), "src/demo.rs");
        assert_eq!(pos.line(), 20);
    }

    #[test]
    fn vertical_auto_scroll_delta_has_dead_zone_and_ramps_at_edges() {
        let top = super::px(50.0);
        let bottom = super::px(450.0);

        // Inside dead zone: no scrolling.
        assert_eq!(
            super::compute_vertical_auto_scroll_delta(super::px(250.0), top, bottom),
            None
        );

        // Near / past bottom edge: positive delta (scroll down) that increases with distance.
        let near_bottom = super::compute_vertical_auto_scroll_delta(super::px(440.0), top, bottom)
            .expect("near bottom edge triggers scroll down");
        let far_bottom = super::compute_vertical_auto_scroll_delta(super::px(520.0), top, bottom)
            .expect("past bottom edge triggers faster scroll down");
        assert!(near_bottom > super::px(0.0));
        assert!(far_bottom > near_bottom);

        // Near / past top edge: negative delta (scroll up) that increases in magnitude with distance.
        let near_top = super::compute_vertical_auto_scroll_delta(super::px(60.0), top, bottom)
            .expect("near top edge triggers scroll up");
        let far_top = super::compute_vertical_auto_scroll_delta(super::px(-20.0), top, bottom)
            .expect("past top edge triggers faster scroll up");
        assert!(near_top < super::px(0.0));
        assert!(far_top < near_top);

        // Too short viewport: disabled safely.
        assert_eq!(
            super::compute_vertical_auto_scroll_delta(
                super::px(60.0),
                super::px(50.0),
                super::px(90.0),
            ),
            None
        );
    }

    #[test]
    fn horizontal_auto_scroll_delta_has_dead_zone_and_ramps_at_edges() {
        let left = super::px(100.0);
        let right = super::px(500.0);

        // Inside dead zone: no scrolling.
        assert_eq!(
            super::compute_horizontal_auto_scroll_delta(super::px(250.0), left, right),
            None
        );

        // Near / past right edge: positive delta that increases with distance.
        let near_right = super::compute_horizontal_auto_scroll_delta(super::px(490.0), left, right)
            .expect("near right edge triggers scroll right");
        let far_right = super::compute_horizontal_auto_scroll_delta(super::px(560.0), left, right)
            .expect("past right edge triggers faster scroll right");
        assert!(near_right > super::px(0.0));
        assert!(far_right > near_right);

        // Near / past left edge: negative delta that increases in magnitude with distance.
        let near_left = super::compute_horizontal_auto_scroll_delta(super::px(120.0), left, right)
            .expect("near left edge triggers scroll left");
        let far_left = super::compute_horizontal_auto_scroll_delta(super::px(40.0), left, right)
            .expect("past left edge triggers faster scroll left");
        assert!(near_left < super::px(0.0));
        assert!(far_left < near_left);

        // Too narrow pane: disabled safely.
        assert_eq!(
            super::compute_horizontal_auto_scroll_delta(
                super::px(110.0),
                super::px(100.0),
                super::px(140.0),
            ),
            None
        );
    }

    #[test]
    fn empty_file_additions_and_deletions_are_accepted_by_native_diff() {
        for (before, after) in [(None, Some(b"".as_slice())), (Some(b"".as_slice()), None)] {
            let diff = githunk_review_model::diff_engine::diff_blobs_with_presence(
                Path::new("empty.txt"),
                before,
                after,
            )
            .unwrap();
            let files = DiffFile::parse(&diff.patch).unwrap();
            assert_eq!(files.len(), 1);
            assert_eq!(files[0].path(), "empty.txt");
        }
    }

    #[test]
    fn generated_patch_is_accepted_by_native_diff() {
        let diff = githunk_git_core::diff_contents(
            Path::new("src/a b.rs"),
            b"one\ntwo\n",
            b"one\nthree\n",
        )
        .unwrap();
        let files = DiffFile::parse(&diff.patch).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path(), "src/a b.rs");
    }

    #[test]
    fn generated_binary_patch_is_accepted_by_native_diff() {
        let diff =
            githunk_git_core::diff_contents(Path::new("image.png"), b"abc", b"a\0c").unwrap();
        let files = DiffFile::parse(&diff.patch).unwrap();
        assert_eq!(files.len(), 1);
        assert!(files[0].is_binary());
    }

    #[gpui_kit::test]
    fn native_diff_state_switches_modes_without_replacing_files(cx: &mut gpui_kit::TestAppContext) {
        let diff =
            githunk_git_core::diff_contents(Path::new("a.rs"), b"before\n", b"after\n").unwrap();
        let files = DiffFile::parse(&diff.patch).unwrap();
        let state = cx.new(|cx| DiffState::new(files, cx));
        assert_eq!(cx.update(|cx| state.read(cx).mode()), DiffMode::Unified);

        state.update(cx, |state, cx| state.set_mode(DiffMode::Split, cx));
        assert_eq!(cx.update(|cx| state.read(cx).mode()), DiffMode::Split);
        assert_eq!(cx.update(|cx| state.read(cx).files().len()), 1);

        state.update(cx, |state, cx| state.set_mode(DiffMode::Unified, cx));
        assert_eq!(cx.update(|cx| state.read(cx).mode()), DiffMode::Unified);
        assert_eq!(cx.update(|cx| state.read(cx).files().len()), 1);
    }

    #[gpui_kit::test]
    fn resource_diffs_render_side_by_side_before_and_after_panes(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::prelude::*;
        use gpui_kit::{Context, Render, Window, div};

        enum ResourceFixture {
            Submodule,
            Image,
            Markdown,
        }

        struct Harness(ResourceFixture);

        impl Render for Harness {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                use super::ActiveTheme as _;
                let colors = cx.theme().colors;
                let body = match self.0 {
                    ResourceFixture::Submodule => super::render_submodule_diff(
                        Some(Path::new("vendor/lib")),
                        &super::SubmoduleDiff {
                            before_oid: Some("1111111".into()),
                            after_oid: Some("2222222".into()),
                            dirty: true,
                        },
                        true,
                        false,
                        super::Rc::new(|_, _, _| {}),
                        colors,
                    ),
                    ResourceFixture::Image => super::render_image_diff_view(
                        &super::ImageDiff {
                            before: None,
                            after: None,
                        },
                        &super::ImageViewState::default(),
                        super::ImageViewCallbacks {
                            on_zoom_in: super::Rc::new(|_, _| {}),
                            on_zoom_out: super::Rc::new(|_, _| {}),
                            on_reset: super::Rc::new(|_, _| {}),
                            on_wheel_zoom: super::Rc::new(|_, _, _| {}),
                            on_pinch_zoom: super::Rc::new(|_, _, _| {}),
                            on_drag_start: super::Rc::new(|_, _, _, _| {}),
                            on_drag_move: super::Rc::new(|_, _, _, _| {}),
                            on_drag_end: super::Rc::new(|_, _| {}),
                        },
                        colors,
                    ),
                    ResourceFixture::Markdown => {
                        let before = super::Arc::new("# Old Title\n\nOld body".to_owned());
                        let after = super::Arc::new("# New Title\n\nNew body".to_owned());
                        super::render_markdown_preview(Some(&before), Some(&after), None, colors)
                    }
                };
                div()
                    .w(super::px(900.0))
                    .h(super::px(500.0))
                    .flex()
                    .child(body)
            }
        }

        cx.update(gpui_kit::init);
        for (fixture, before_sel, after_sel) in [
            (
                ResourceFixture::Submodule,
                "diff-submodule-before",
                "diff-submodule-after",
            ),
            (
                ResourceFixture::Image,
                "diff-image-before",
                "diff-image-after",
            ),
            (
                ResourceFixture::Markdown,
                "diff-markdown-before",
                "diff-markdown-after",
            ),
        ] {
            let (_, vcx) = cx.add_window_view(move |_, _| Harness(fixture));
            vcx.update(|window, cx| window.draw(cx).clear(cx));
            let before = vcx
                .debug_bounds(before_sel)
                .unwrap_or_else(|| panic!("missing {before_sel}"));
            let after = vcx
                .debug_bounds(after_sel)
                .unwrap_or_else(|| panic!("missing {after_sel}"));
            assert!(
                before.right() <= after.left() + super::px(1.0),
                "{before_sel} ({before:?}) must be to the left of {after_sel} ({after:?})"
            );
            assert!(
                (before.origin.y - after.origin.y).abs() <= super::px(1.0),
                "{before_sel} and {after_sel} must align horizontally"
            );
        }
    }

    #[gpui_kit::test]
    fn split_divider_drag_resizes_and_double_click_resets(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::prelude::*;
        use gpui_kit::{Context, Entity, Modifiers, MouseButton, Render, Window, div, point, px};

        struct Harness {
            diff_state: Entity<DiffState>,
            split_ratio: f32,
            persisted: Option<f32>,
        }

        impl Render for Harness {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let entity = cx.weak_entity();
                div()
                    .w(px(800.0))
                    .h(px(400.0))
                    .flex()
                    .child(super::render_diff(
                        super::DiffViewerProps {
                            selected_path: Some(std::path::PathBuf::from("a.rs")),
                            old_path: None,
                            has_diff: true,
                            error: None,
                            is_worktree: false,
                            has_change: false,
                            change_is_staged: false,
                            change_is_conflict: false,
                            added: 1,
                            removed: 1,
                            diff_state: self.diff_state.clone(),
                            busy: false,
                            staging_selected: false,
                            saving_resolved: false,
                            submodule: None,
                            submodule_exists: false,
                            image: None,
                            markdown_preview: None,
                            markdown_before: None,
                            patch: None,
                            overview_patch: None,
                            active_hunk_index: 0,
                            split_ratio: self.split_ratio,
                            markdown_preview_active: false,
                            full_context: false,
                            inline_mode: crate::settings::DiffInlineMode::Words,
                            search_open: false,
                            span_highlights: Vec::new(),
                            decorations: Vec::new(),
                            selected_range: None,
                            search_overlays: Vec::new(),
                            image_view: super::ImageViewState::default(),
                            review: None,
                            blame: None,
                            file_history: None,
                            conflict: None,
                        },
                        super::DiffViewerCallbacks {
                            on_set_mode: super::Rc::new(|_, _, _, _| {}),
                            on_set_split_ratio: super::Rc::new(move |ratio, persist, _, cx| {
                                entity
                                    .update(cx, |this, cx| {
                                        this.split_ratio = ratio;
                                        if persist {
                                            this.persisted = Some(ratio);
                                        }
                                        cx.notify();
                                    })
                                    .ok();
                            }),
                            on_toggle_markdown_preview: super::Rc::new(|_, _, _| {}),
                            on_toggle_full_context: super::Rc::new(|_, _, _| {}),
                            on_set_inline_mode: super::Rc::new(|_, _, _, _| {}),
                            on_toggle_search: super::Rc::new(|_, _, _| {}),
                            on_text_hover: super::Rc::new(|_, _, _| {}),
                            on_line_click: super::Rc::new(|_, _, _| {}),
                            pointer: super::CodePointerCallbacks::default(),
                            on_copy_patch: super::Rc::new(|_, _, _| {}),
                            on_enter_submodule: super::Rc::new(|_, _, _| {}),
                            on_resolve_submodule_conflict: super::Rc::new(|_, _, _, _| {}),
                            on_stage_selected: super::Rc::new(|_, _, _| {}),
                            on_select_hunk: super::Rc::new(|_, _, _| {}),
                            on_stage_patch: super::Rc::new(|_, _, _| {}),
                            on_unstage_patch: super::Rc::new(|_, _, _| {}),
                            on_discard_patch: super::Rc::new(|_, _, _| {}),
                            on_save_resolved: super::Rc::new(|_, _, _, _| {}),
                            on_close: super::Rc::new(|_, _, _| {}),
                            image_view: super::ImageViewCallbacks {
                                on_zoom_in: super::Rc::new(|_, _| {}),
                                on_zoom_out: super::Rc::new(|_, _| {}),
                                on_reset: super::Rc::new(|_, _| {}),
                                on_wheel_zoom: super::Rc::new(|_, _, _| {}),
                                on_pinch_zoom: super::Rc::new(|_, _, _| {}),
                                on_drag_start: super::Rc::new(|_, _, _, _| {}),
                                on_drag_move: super::Rc::new(|_, _, _, _| {}),
                                on_drag_end: super::Rc::new(|_, _| {}),
                            },
                            on_request_redraw: None,
                        },
                        cx,
                    ))
            }
        }

        cx.update(gpui_kit::init);
        let diff =
            githunk_git_core::diff_contents(Path::new("a.rs"), b"before\n", b"after\n").unwrap();
        let files = DiffFile::parse(&diff.patch).unwrap();
        let diff_state = cx.new(|cx| DiffState::new(files, cx).with_mode(DiffMode::Split));
        let (view, vcx) = cx.add_window_view(|_, _| Harness {
            diff_state,
            split_ratio: 0.5,
            persisted: None,
        });
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        let divider = vcx
            .debug_bounds("diff-split-divider")
            .expect("split divider must be visible in Split mode");
        let start = divider.center();
        let drag_target = point(start.x + px(160.0), start.y);

        vcx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        vcx.simulate_mouse_move(drag_target, Some(MouseButton::Left), Modifiers::default());
        vcx.simulate_mouse_up(drag_target, MouseButton::Left, Modifiers::default());
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        let (ratio_after_drag, persisted) =
            vcx.read_entity(&view, |h, _| (h.split_ratio, h.persisted));
        assert!(
            ratio_after_drag > 0.65 && ratio_after_drag < 0.75,
            "expected ratio around 0.7 after dragging +160px on 800px view, got {ratio_after_drag}"
        );
        assert_eq!(persisted, Some(ratio_after_drag));

        let moved_divider = vcx
            .debug_bounds("diff-split-divider")
            .expect("split divider must remain visible after drag");
        assert!(
            moved_divider.center().x > start.x + px(140.0),
            "divider should move right after drag: before={start:?} after={moved_divider:?}"
        );

        // Double-clicking the divider resets the ratio back to 0.5.
        let reset_point = moved_divider.center();
        vcx.simulate_event(gpui_kit::MouseDownEvent {
            button: MouseButton::Left,
            position: reset_point,
            modifiers: Modifiers::default(),
            click_count: 2,
            first_mouse: false,
        });
        vcx.simulate_mouse_up(reset_point, MouseButton::Left, Modifiers::default());
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        let ratio_after_reset = vcx.read_entity(&view, |h, _| h.split_ratio);
        assert!(
            (ratio_after_reset - 0.5).abs() < 0.001,
            "expected double-click to reset ratio to 0.5, got {ratio_after_reset}"
        );
    }

    #[gpui_kit::test]
    fn blame_switches_diff_directly_to_scrollable_idea_view_with_search(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::prelude::*;
        use gpui_kit::{
            Context, Entity, Render, ScrollDelta, ScrollStrategy, Window, div, point, px,
        };

        struct Harness {
            diff_state: Entity<DiffState>,
            blame_enabled: bool,
            expanded_line: Option<super::DiffLinePosition>,
            opened_commit: Option<[u8; 20]>,
            file_blame: super::Arc<githunk_git_types::FileBlame>,
            scroll_handle: gpui_kit::UniformListScrollHandle,
        }

        impl Render for Harness {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let entity = cx.weak_entity();
                let blame = super::BlameViewLayer {
                    enabled: self.blame_enabled,
                    loading: false,
                    error: None,
                    file_blame: Some(super::Arc::clone(&self.file_blame)),
                    expanded_line: self.expanded_line.clone(),
                    cursor_line: self.expanded_line.as_ref().map(|pos| pos.line()),
                    focus_handle: None,
                    rev_override: None,
                    can_go_back: false,
                    scroll_handle: self.scroll_handle.clone(),
                    on_toggle: super::Rc::new({
                        let entity = entity.clone();
                        move |_, _, cx| {
                            entity
                                .update(cx, |this, cx| {
                                    this.blame_enabled = !this.blame_enabled;
                                    if !this.blame_enabled {
                                        this.expanded_line = None;
                                    }
                                    cx.notify();
                                })
                                .ok();
                        }
                    }),
                    on_toggle_line: super::Rc::new({
                        let entity = entity.clone();
                        move |pos, _, cx| {
                            entity
                                .update(cx, |this, cx| {
                                    if this.expanded_line.as_ref() == Some(&pos) {
                                        this.expanded_line = None;
                                    } else {
                                        this.expanded_line = Some(pos);
                                    }
                                    cx.notify();
                                })
                                .ok();
                        }
                    }),
                    on_click_code_line: None,
                    on_close_detail: super::Rc::new({
                        let entity = entity.clone();
                        move |_, cx| {
                            entity
                                .update(cx, |this, cx| {
                                    this.expanded_line = None;
                                    cx.notify();
                                })
                                .ok();
                        }
                    }),
                    on_open_commit: super::Rc::new(move |oid, _, cx| {
                        entity
                            .update(cx, |this, cx| {
                                this.opened_commit = Some(oid);
                                cx.notify();
                            })
                            .ok();
                    }),
                    on_annotate_previous: super::Rc::new(|_, _, _, _| {}),
                    on_blame_back: super::Rc::new(|_, _| {}),
                    on_blame_reset: super::Rc::new(|_, _| {}),
                    on_row_context_menu: None,
                };
                let mock_search_overlay = div()
                    .debug_selector(|| "mock-blame-search-bar".into())
                    .absolute()
                    .top_2()
                    .right_4()
                    .w(px(220.0))
                    .h(px(32.0))
                    .into_any_element();
                div()
                    .w(px(800.0))
                    .h(px(300.0))
                    .flex()
                    .child(super::render_diff(
                        super::DiffViewerProps {
                            selected_path: Some(std::path::PathBuf::from("a.rs")),
                            old_path: None,
                            has_diff: true,
                            error: None,
                            is_worktree: false,
                            has_change: false,
                            change_is_staged: false,
                            change_is_conflict: false,
                            added: 1,
                            removed: 1,
                            diff_state: self.diff_state.clone(),
                            busy: false,
                            staging_selected: false,
                            saving_resolved: false,
                            submodule: None,
                            submodule_exists: false,
                            image: None,
                            markdown_preview: None,
                            markdown_before: None,
                            patch: None,
                            overview_patch: None,
                            active_hunk_index: 0,
                            split_ratio: 0.5,
                            markdown_preview_active: false,
                            full_context: false,
                            inline_mode: crate::settings::DiffInlineMode::Words,
                            search_open: true,
                            span_highlights: Vec::new(),
                            decorations: Vec::new(),
                            selected_range: None,
                            search_overlays: vec![mock_search_overlay],
                            image_view: super::ImageViewState::default(),
                            review: None,
                            blame: Some(blame),
                            file_history: None,
                            conflict: None,
                        },
                        super::DiffViewerCallbacks {
                            on_set_mode: super::Rc::new(|_, _, _, _| {}),
                            on_set_split_ratio: super::Rc::new(|_, _, _, _| {}),
                            on_toggle_markdown_preview: super::Rc::new(|_, _, _| {}),
                            on_toggle_full_context: super::Rc::new(|_, _, _| {}),
                            on_set_inline_mode: super::Rc::new(|_, _, _, _| {}),
                            on_toggle_search: super::Rc::new(|_, _, _| {}),
                            on_text_hover: super::Rc::new(|_, _, _| {}),
                            on_line_click: super::Rc::new(|_, _, _| {}),
                            pointer: super::CodePointerCallbacks::default(),
                            on_copy_patch: super::Rc::new(|_, _, _| {}),
                            on_enter_submodule: super::Rc::new(|_, _, _| {}),
                            on_resolve_submodule_conflict: super::Rc::new(|_, _, _, _| {}),
                            on_stage_selected: super::Rc::new(|_, _, _| {}),
                            on_select_hunk: super::Rc::new(|_, _, _| {}),
                            on_stage_patch: super::Rc::new(|_, _, _| {}),
                            on_unstage_patch: super::Rc::new(|_, _, _| {}),
                            on_discard_patch: super::Rc::new(|_, _, _| {}),
                            on_save_resolved: super::Rc::new(|_, _, _, _| {}),
                            on_close: super::Rc::new(|_, _, _| {}),
                            image_view: super::ImageViewCallbacks {
                                on_zoom_in: super::Rc::new(|_, _| {}),
                                on_zoom_out: super::Rc::new(|_, _| {}),
                                on_reset: super::Rc::new(|_, _| {}),
                                on_wheel_zoom: super::Rc::new(|_, _, _| {}),
                                on_pinch_zoom: super::Rc::new(|_, _, _| {}),
                                on_drag_start: super::Rc::new(|_, _, _, _| {}),
                                on_drag_move: super::Rc::new(|_, _, _, _| {}),
                                on_drag_end: super::Rc::new(|_, _| {}),
                            },
                            on_request_redraw: None,
                        },
                        cx,
                    ))
            }
        }

        cx.update(gpui_kit::init);
        let diff =
            githunk_git_core::diff_contents(Path::new("a.rs"), b"before\n", b"after\n").unwrap();
        let files = DiffFile::parse(&diff.patch).unwrap();
        let diff_state = cx.new(|cx| DiffState::new(files, cx));
        let oid = [0xAB; 20];
        let lines = (1..=120)
            .map(|line| githunk_git_types::BlameLine {
                line,
                oid: Some(oid),
                short_oid: "abababa".into(),
                author: "Alice".into(),
                author_mail: "alice@example.com".into(),
                author_time: 1_700_000_000,
                summary: "Update a.rs".into(),
                previous_oid: None,
                previous_filename: None,
                content: format!("let line_{line} = {line};"),
            })
            .collect();
        let file_blame = super::Arc::new(githunk_git_types::FileBlame {
            lines,
            min_time: 1_700_000_000,
            max_time: 1_700_000_000,
        });
        let scroll_handle = gpui_kit::UniformListScrollHandle::new();
        let expanded = super::DiffLinePosition::new("a.rs", super::DiffSide::Modified, 1);
        let (view, vcx) = cx.add_window_view({
            let scroll_handle = scroll_handle.clone();
            move |_, _| Harness {
                diff_state,
                blame_enabled: true,
                expanded_line: Some(expanded),
                opened_commit: None,
                file_blame,
                scroll_handle,
            }
        });
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        assert!(
            vcx.debug_bounds("diff-toggle-blame").is_some(),
            "blame toggle button should be rendered"
        );
        let blame_bounds = vcx
            .debug_bounds("idea-blame-view")
            .expect("clicking Blame in Diff should switch directly to full IDEA Blame view");
        assert!(
            vcx.debug_bounds("mock-blame-search-bar").is_some(),
            "search overlay must remain rendered inside Blame view"
        );
        assert!(
            vcx.debug_bounds("blame-detail-card").is_some(),
            "blame detail bar should render when a line is selected"
        );

        // Verify wheel scrolling actually moves the vertical offset on a 120-line file.
        vcx.simulate_event(gpui_kit::ScrollEvent {
            position: blame_bounds.center(),
            delta: ScrollDelta::Pixels(point(px(0.0), px(-240.0))),
            ..Default::default()
        });
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        let offset_after_wheel = scroll_handle.0.borrow().base_handle.offset().y;
        assert!(
            offset_after_wheel < px(0.0),
            "blame view must scroll vertically on wheel event, got offset_y={offset_after_wheel:?}"
        );

        // Verify programmatic scroll_to_item (used by search) also scrolls.
        scroll_handle.scroll_to_item(80, ScrollStrategy::Center);
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        let offset_after_jump = scroll_handle.0.borrow().base_handle.offset().y;
        assert!(
            offset_after_jump < offset_after_wheel,
            "scroll_to_item(80) must scroll further down: wheel={offset_after_wheel:?} jump={offset_after_jump:?}"
        );

        let open_commit = vcx
            .debug_bounds("blame-open-commit")
            .expect("blame-open-commit button must be visible");
        vcx.simulate_click(open_commit.center(), gpui_kit::Modifiers::default());
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        let opened = vcx.read_entity(&view, |h, _| h.opened_commit);
        assert_eq!(opened, Some(oid));
    }

    #[test]
    fn bottom_spacer_matches_vscode_viewport_minus_one_row() {
        use gpui_kit::px;
        assert_eq!(
            super::compute_bottom_spacer_height(px(600.0), px(20.0)),
            px(580.0)
        );
        assert_eq!(
            super::compute_bottom_spacer_height(px(16.0), px(20.0)),
            px(0.0)
        );
        assert_eq!(super::compute_bottom_spacer_rows(px(600.0), px(20.0)), 29);
        assert_eq!(super::compute_bottom_spacer_rows(px(615.0), px(20.0)), 29);
        assert_eq!(super::compute_bottom_spacer_rows(px(20.0), px(20.0)), 0);
        assert_eq!(super::compute_bottom_spacer_rows(px(10.0), px(20.0)), 0);
    }

    #[test]
    fn bottom_spacer_border_mask_x_range_excludes_vertical_scrollbar_track() {
        use gpui_kit::px;
        let sb = gpui_kit::component::scroll::Scrollbar::width();

        // Full-width (Unified / File Preview) and Split right-pane spacers stop
        // before the vertical scrollbar track so the thumb is never bisected.
        assert_eq!(
            super::bottom_spacer_border_mask_x_range(px(0.0), px(900.0), px(0.0), px(900.0), sb),
            Some((px(0.0), px(900.0) - sb))
        );
        assert_eq!(
            super::bottom_spacer_border_mask_x_range(px(450.0), px(900.0), px(0.0), px(900.0), sb),
            Some((px(450.0), px(900.0) - sb))
        );

        // Split left-pane spacer is already left of the scrollbar and stays intact.
        assert_eq!(
            super::bottom_spacer_border_mask_x_range(px(0.0), px(449.0), px(0.0), px(900.0), sb),
            Some((px(0.0), px(449.0)))
        );

        // Very narrow viewport produces no mask quad.
        assert_eq!(
            super::bottom_spacer_border_mask_x_range(px(0.0), sb, px(0.0), sb, sb),
            None
        );
    }

    #[test]
    fn split_empty_side_matches_added_and_deleted_single_file_split_diffs() {
        let added_diff = githunk_review_model::diff_engine::diff_blobs_with_presence(
            Path::new("src/new_file.rs"),
            None,
            Some(b"fn hello() {}\n".as_slice()),
        )
        .unwrap();
        let added_files = DiffFile::parse(&added_diff.patch).unwrap();
        assert_eq!(
            super::split_empty_side(DiffMode::Split, &added_files),
            Some(super::SplitEmptySide::Left)
        );
        assert_eq!(
            super::split_empty_side(DiffMode::Unified, &added_files),
            None
        );

        let deleted_diff = githunk_review_model::diff_engine::diff_blobs_with_presence(
            Path::new("src/old_file.rs"),
            Some(b"fn goodbye() {}\n".as_slice()),
            None,
        )
        .unwrap();
        let deleted_files = DiffFile::parse(&deleted_diff.patch).unwrap();
        assert_eq!(
            super::split_empty_side(DiffMode::Split, &deleted_files),
            Some(super::SplitEmptySide::Right)
        );
        assert_eq!(
            super::split_empty_side(DiffMode::Unified, &deleted_files),
            None
        );

        let modified_diff =
            githunk_git_core::diff_contents(Path::new("src/existing.rs"), b"old\n", b"new\n")
                .unwrap();
        let modified_files = DiffFile::parse(&modified_diff.patch).unwrap();
        assert_eq!(
            super::split_empty_side(DiffMode::Split, &modified_files),
            None
        );
    }

    #[test]
    fn overview_marker_fractions_account_for_bottom_spacer_rows() {
        let (top_without_spacer, height_without_spacer) =
            super::compute_overview_marker_fractions(29, 30, 30, 0.0);
        let (top_with_spacer, height_with_spacer) =
            super::compute_overview_marker_fractions(29, 30, 30, 29.0);

        assert!((top_without_spacer - (29.0 / 30.0)).abs() < 1e-5);
        assert!((height_without_spacer - (1.0 / 30.0)).abs() < 1e-5);

        assert!((top_with_spacer - (29.0 / 59.0)).abs() < 1e-5);
        assert!((height_with_spacer - (1.0 / 59.0)).abs() < 1e-5);
        assert!(top_with_spacer < top_without_spacer);

        // Negative or zero denominators are handled safely.
        assert_eq!(
            super::compute_overview_marker_fractions(0, 1, 0, 0.0),
            (0.0, 0.0)
        );
        let (top_neg, height_neg) = super::compute_overview_marker_fractions(5, 10, 20, -10.0);
        assert!((top_neg - 0.25).abs() < 1e-5);
        assert!((height_neg - 0.25).abs() < 1e-5);
    }

    #[test]
    fn overview_marker_opacity_is_translucent() {
        let opacity = std::hint::black_box(super::DIFF_OVERVIEW_MARKER_OPACITY);
        assert!(
            opacity > 0.2 && opacity <= 0.5,
            "overview marker opacity should be subtly translucent, got {opacity}",
        );
    }

    #[test]
    fn split_divider_seam_x_aligns_with_left_pane_right_border() {
        use gpui_kit::px;
        assert_eq!(
            super::split_divider_seam_x(px(10.0), px(800.0), 0.5),
            Some(px(409.0))
        );
        assert_eq!(super::split_divider_seam_x(px(0.0), px(1.0), 0.5), None);
    }
}

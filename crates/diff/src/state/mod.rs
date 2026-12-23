mod interaction;

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use crate::document::{
    DiffConflictResolution, DiffDocument, DiffDocumentFile, DiffSelection, DiffSourceLine,
    DiffTextAnchor, DisplayRow, DisplayRowKind, ExpandDirection, ProjectedDiff, ProjectionOptions,
    extract_selected_text, project_document,
};
use crate::hover_popover::{DiffHoverPopover, DiffHoverProviderFn};
use crate::types::{
    DiffHunkHeaderMode, DiffInlineSlotAnchor, DiffInlineUnit, DiffLinePosition, DiffLineRange,
    DiffMode, DiffSide,
};
use gpui_kit::{
    Context, EventEmitter, FocusHandle, Focusable, HighlightStyle, ListAlignment, ListOffset,
    ListState, Pixels, Task, px,
};

pub const DEFAULT_DIFF_SPLIT_RATIO: f32 = 0.5;
pub const DIFF_SPLIT_RATIO_MIN: f32 = 0.15;
pub const DIFF_SPLIT_RATIO_MAX: f32 = 0.85;
const HOVER_DEBOUNCE: Duration = Duration::from_millis(250);

pub type CustomSyntaxHighlighterFn = Rc<dyn Fn(&str, &str) -> Vec<(Range<usize>, HighlightStyle)>>;

#[derive(Clone, Debug)]
enum TextDragMode {
    Char(DiffTextAnchor),
    Word {
        path: String,
        side: DiffSide,
        line: usize,
        range: Range<usize>,
    },
    Line {
        path: String,
        side: DiffSide,
        line: usize,
    },
}

#[derive(Clone, Debug)]
struct HorizontalScrollbarDrag {
    start_x: Pixels,
    start_scroll: Pixels,
    track_width: Pixels,
    max_scroll: Pixels,
}

#[derive(Clone, Debug)]
struct ScrollAnchor {
    at_top: bool,
    primary_line: Option<DiffLinePosition>,
    alt_line: Option<DiffLinePosition>,
    file_path: Option<String>,
    row_key: String,
    offset_in_item: Pixels,
}

#[derive(Clone, Debug)]
pub enum NativeDiffEvent {
    LineClicked(DiffLinePosition),
    LineHovered(Option<DiffLinePosition>),
    SelectionStarted(DiffLinePosition),
    SelectionChanged(Option<DiffLineRange>),
    SelectionEnded(DiffLineRange),
    Scrolled,
    SplitRatioChanged(f32),
    ExpandContext {
        path: String,
        gap_ix: usize,
        direction: ExpandDirection,
    },
    FileViewedToggled {
        path: String,
        viewed: bool,
    },
    GutterAddCommentRange(DiffLineRange),
}

/// Retained state owner for GitHunk's native variable-height diff viewer.
pub struct NativeDiffState {
    document: DiffDocument,
    mode: DiffMode,
    inline_unit: Option<DiffInlineUnit>,
    split_ratio: f32,
    show_file_headers: bool,
    hunk_header_mode: DiffHunkHeaderMode,
    sticky_header: bool,
    bottom_spacer: bool,
    context_lines: Option<usize>,
    expansion_lines: usize,
    min_collapsed_lines: usize,
    all_unchanged_expanded: bool,
    list_state: ListState,
    horizontal_scroll_x: Pixels,
    selection: Option<DiffSelection>,
    text_caret: Option<DiffTextAnchor>,
    cursor: Option<DiffLinePosition>,
    hovered_line: Option<DiffLinePosition>,
    gutter_drag: Option<(DiffLinePosition, DiffLinePosition)>,
    line_number_drag: Option<(DiffLinePosition, DiffLinePosition)>,
    text_drag: Option<TextDragMode>,
    h_scrollbar_drag: Option<HorizontalScrollbarDrag>,
    split_divider_dragging: bool,
    conflict_resolutions: HashMap<(String, usize), DiffConflictResolution>,
    custom_highlighter: Option<CustomSyntaxHighlighterFn>,
    hover_provider: Option<DiffHoverProviderFn>,
    hover_popover: Option<DiffHoverPopover>,
    hover_task: Option<Task<()>>,
    last_sticky_path: Option<String>,
    full_context: bool,
    projected: Arc<ProjectedDiff>,
    inline_anchors_key: Vec<DiffInlineSlotAnchor>,
    focus_handle: FocusHandle,
}

impl EventEmitter<NativeDiffEvent> for NativeDiffState {}

impl Focusable for NativeDiffState {
    fn focus_handle(&self, _cx: &gpui_kit::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl NativeDiffState {
    pub fn new(document: impl Into<DiffDocument>, cx: &mut Context<Self>) -> Self {
        let document = document.into();
        let show_file_headers = document.files().len() > 1;
        let opts = ProjectionOptions {
            mode: DiffMode::Unified,
            show_file_headers,
            hunk_header_mode: DiffHunkHeaderMode::Hidden,
            inline_anchors: Vec::new(),
            bottom_spacer: true,
            context_lines: Some(3),
            min_collapsed_lines: 4,
        };
        let projected = Arc::new(project_document(&document, &opts));
        let list_state = ListState::new(projected.rows.len(), ListAlignment::Top, px(240.0));
        let weak = cx.entity().downgrade();
        list_state.set_scroll_handler(move |_, _, cx| {
            let weak = weak.clone();
            cx.defer(move |cx| {
                let _ = weak.update(cx, |s, cx| {
                    let had_popover = s.dismiss_hover_popover_silent();
                    let next_sticky = s.sticky_file().map(|(_, p)| p);
                    let sticky_changed = next_sticky != s.last_sticky_path;
                    if sticky_changed {
                        s.last_sticky_path = next_sticky;
                    }
                    cx.emit(NativeDiffEvent::Scrolled);
                    if had_popover || sticky_changed {
                        cx.notify();
                    }
                });
            });
        });
        Self {
            document,
            mode: DiffMode::Unified,
            inline_unit: Some(DiffInlineUnit::Word),
            split_ratio: DEFAULT_DIFF_SPLIT_RATIO,
            show_file_headers,
            hunk_header_mode: DiffHunkHeaderMode::Hidden,
            sticky_header: true,
            bottom_spacer: true,
            context_lines: Some(3),
            expansion_lines: 20,
            min_collapsed_lines: 4,
            all_unchanged_expanded: false,
            list_state,
            horizontal_scroll_x: px(0.0),
            selection: None,
            text_caret: None,
            cursor: None,
            hovered_line: None,
            gutter_drag: None,
            line_number_drag: None,
            text_drag: None,
            h_scrollbar_drag: None,
            split_divider_dragging: false,
            conflict_resolutions: HashMap::new(),
            custom_highlighter: None,
            hover_provider: None,
            hover_popover: None,
            hover_task: None,
            last_sticky_path: None,
            full_context: false,
            projected,
            inline_anchors_key: Vec::new(),
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn from_patch(patch: &str, cx: &mut Context<Self>) -> Self {
        Self::new(DiffDocument::from_patch(patch), cx)
    }

    pub fn with_mode(mut self, mode: DiffMode) -> Self {
        self.mode = mode;
        self.reproject_preserving_scroll(true);
        self
    }

    pub fn with_split_ratio(mut self, ratio: f32) -> Self {
        self.split_ratio = sanitize_split_ratio(ratio);
        self
    }

    pub fn with_inline_unit(mut self, unit: Option<DiffInlineUnit>) -> Self {
        self.inline_unit = unit;
        for file in self.document.files_mut() {
            file.recompute_inline_highlights(unit);
        }
        self.reproject_preserving_scroll(true);
        self
    }

    pub fn with_show_file_headers(mut self, show: bool) -> Self {
        self.show_file_headers = show;
        self.reproject_preserving_scroll(true);
        self
    }

    pub fn with_hunk_header_mode(mut self, mode: DiffHunkHeaderMode) -> Self {
        self.hunk_header_mode = mode;
        self.reproject_preserving_scroll(true);
        self
    }

    pub fn with_sticky_header(mut self, sticky: bool) -> Self {
        self.sticky_header = sticky;
        self
    }

    pub fn with_bottom_spacer(mut self, bottom_spacer: bool) -> Self {
        self.bottom_spacer = bottom_spacer;
        self.reproject_preserving_scroll(true);
        self
    }

    pub fn with_context_lines(mut self, lines: Option<usize>) -> Self {
        self.context_lines = lines;
        self.all_unchanged_expanded = lines.is_none();
        self.full_context = lines.is_none();
        self.reproject_preserving_scroll(true);
        self
    }

    pub fn with_expansion_lines(mut self, lines: usize) -> Self {
        self.expansion_lines = lines.max(1);
        self
    }

    pub fn with_min_collapsed_lines(mut self, lines: usize) -> Self {
        self.min_collapsed_lines = lines.max(1);
        self.reproject_preserving_scroll(true);
        self
    }

    fn projection_options(&self) -> ProjectionOptions {
        ProjectionOptions {
            mode: self.mode,
            show_file_headers: self.show_file_headers,
            hunk_header_mode: self.hunk_header_mode,
            inline_anchors: self.inline_anchors_key.clone(),
            bottom_spacer: self.bottom_spacer,
            context_lines: if self.all_unchanged_expanded {
                None
            } else {
                self.context_lines
            },
            min_collapsed_lines: self.min_collapsed_lines,
        }
    }

    fn capture_scroll_anchor(&self) -> ScrollAnchor {
        let top = self.list_state.logical_scroll_top();
        if top.item_ix == 0 && top.offset_in_item <= px(0.5) {
            return ScrollAnchor {
                at_top: true,
                primary_line: None,
                alt_line: None,
                file_path: None,
                row_key: String::new(),
                offset_in_item: px(0.0),
            };
        }
        let rows = &self.projected.rows;
        let clamped_ix = top.item_ix.min(rows.len().saturating_sub(1));
        let Some(top_row) = rows.get(clamped_ix) else {
            return ScrollAnchor {
                at_top: true,
                primary_line: None,
                alt_line: None,
                file_path: None,
                row_key: String::new(),
                offset_in_item: px(0.0),
            };
        };
        let file_path = self
            .document
            .files()
            .get(top_row.file_ix)
            .map(|f| f.path.clone());
        let mut primary_line = None;
        let mut alt_line = None;
        for row in rows.iter().skip(clamped_ix) {
            if row.file_ix != top_row.file_ix {
                break;
            }
            if let Some((p, a)) = row_line_anchors(row, file_path.as_deref()) {
                primary_line = p;
                alt_line = a;
                break;
            }
        }
        ScrollAnchor {
            at_top: false,
            primary_line,
            alt_line,
            file_path,
            row_key: top_row.key.clone(),
            offset_in_item: top.offset_in_item,
        }
    }

    fn reproject_preserving_scroll(&mut self, reset_to_top: bool) {
        let anchor = (!reset_to_top).then(|| self.capture_scroll_anchor());
        let old_rows = self.projected.rows.clone();
        let projected = project_document(&self.document, &self.projection_options());
        if reset_to_top {
            self.list_state.reset(projected.rows.len());
        } else {
            let prefix = old_rows
                .iter()
                .zip(&projected.rows)
                .take_while(|(a, b)| a.key == b.key)
                .count();
            let suffix = old_rows
                .iter()
                .rev()
                .zip(projected.rows.iter().rev())
                .take(old_rows.len().min(projected.rows.len()) - prefix)
                .take_while(|(a, b)| a.key == b.key)
                .count();
            let old_len = old_rows.len();
            let new_len = projected.rows.len();
            if prefix < old_len || prefix < new_len {
                self.list_state
                    .splice(prefix..old_len - suffix, new_len - prefix - suffix);
            }
        }
        self.projected = Arc::new(projected);
        if let Some(anchor) = anchor {
            self.restore_scroll_anchor(&anchor);
        }
        self.last_sticky_path = self.sticky_file().map(|(_, p)| p);
    }

    fn restore_scroll_anchor(&self, anchor: &ScrollAnchor) {
        if self.projected.rows.is_empty() {
            return;
        }
        if anchor.at_top {
            self.list_state.scroll_to(ListOffset {
                item_ix: 0,
                offset_in_item: px(0.0),
            });
            return;
        }
        if let Some(row_ix) = anchor
            .primary_line
            .as_ref()
            .and_then(|p| self.projected.row_for_line(p))
            .or_else(|| {
                anchor
                    .alt_line
                    .as_ref()
                    .and_then(|p| self.projected.row_for_line(p))
            })
            .or_else(|| {
                self.projected
                    .rows
                    .iter()
                    .position(|r| r.key == anchor.row_key)
            })
        {
            self.list_state.scroll_to(ListOffset {
                item_ix: row_ix,
                offset_in_item: anchor.offset_in_item,
            });
            return;
        }
        if let Some(path) = anchor.file_path.as_deref()
            && let Some((hdr_ix, _)) = self
                .projected
                .file_header_rows
                .iter()
                .find(|(_, p)| p == path)
        {
            self.list_state.scroll_to(ListOffset {
                item_ix: *hdr_ix,
                offset_in_item: px(0.0),
            });
            return;
        }
        let fallback = self
            .list_state
            .logical_scroll_top()
            .item_ix
            .min(self.projected.rows.len().saturating_sub(1));
        self.list_state.scroll_to(ListOffset {
            item_ix: fallback,
            offset_in_item: px(0.0),
        });
    }

    /// Synchronizes variable-height inline widget anchors without resetting
    /// scroll or mutating `ListState` when the anchor set has not changed.
    pub fn sync_inline_anchors(&mut self, anchors: &[DiffInlineSlotAnchor]) -> bool {
        let mut sorted = anchors.to_vec();
        sorted.sort();
        if sorted == self.inline_anchors_key {
            return false;
        }
        self.inline_anchors_key = sorted;
        self.reproject_preserving_scroll(false);
        true
    }

    pub fn set_document(&mut self, document: DiffDocument, cx: &mut Context<Self>) {
        self.show_file_headers = document.files().len() > 1;
        self.document = document;
        self.horizontal_scroll_x = px(0.0);
        self.selection = None;
        self.text_caret = None;
        self.gutter_drag = None;
        self.line_number_drag = None;
        self.text_drag = None;
        self.h_scrollbar_drag = None;
        self.dismiss_hover_popover_silent();
        self.conflict_resolutions.clear();
        self.reproject_preserving_scroll(true);
        cx.notify();
    }

    pub fn set_files(&mut self, files: Vec<DiffDocumentFile>, cx: &mut Context<Self>) {
        self.set_document(DiffDocument::new(files), cx);
    }

    pub fn set_inline_unit(&mut self, unit: Option<DiffInlineUnit>, cx: &mut Context<Self>) {
        if self.inline_unit == unit {
            return;
        }
        self.inline_unit = unit;
        for file in self.document.files_mut() {
            file.recompute_inline_highlights(unit);
        }
        self.reproject_preserving_scroll(false);
        cx.notify();
    }

    pub fn set_expansion_lines(&mut self, lines: usize, cx: &mut Context<Self>) {
        let next = lines.max(1);
        if self.expansion_lines == next {
            return;
        }
        self.expansion_lines = next;
        cx.notify();
    }

    pub fn set_min_collapsed_lines(&mut self, lines: usize, cx: &mut Context<Self>) {
        let next = lines.max(1);
        if self.min_collapsed_lines == next {
            return;
        }
        self.min_collapsed_lines = next;
        self.reproject_preserving_scroll(false);
        cx.notify();
    }

    pub fn set_context_lines(&mut self, lines: Option<usize>, cx: &mut Context<Self>) {
        let want_full = lines.is_none();
        self.context_lines = lines;
        self.all_unchanged_expanded = want_full;
        self.full_context = want_full;
        for file in self.document.files_mut() {
            if want_full {
                file.expand_all_context();
            } else {
                file.collapse_all_context();
            }
        }
        self.reproject_preserving_scroll(false);
        cx.notify();
    }

    pub fn expand_unchanged(&mut self, cx: &mut Context<Self>) {
        self.all_unchanged_expanded = true;
        self.full_context = true;
        for file in self.document.files_mut() {
            file.expand_all_context();
        }
        self.reproject_preserving_scroll(false);
        cx.notify();
    }

    pub fn collapse_unchanged(&mut self, cx: &mut Context<Self>) {
        self.all_unchanged_expanded = false;
        self.full_context = self.context_lines.is_none();
        for file in self.document.files_mut() {
            file.collapse_all_context();
        }
        self.reproject_preserving_scroll(false);
        cx.notify();
    }

    pub fn set_syntax_highlighter<F>(&mut self, highlighter: F, cx: &mut Context<Self>)
    where
        F: Fn(&str, &str) -> Vec<(Range<usize>, HighlightStyle)> + 'static,
    {
        self.custom_highlighter = Some(Rc::new(highlighter));
        cx.notify();
    }

    pub fn clear_syntax_highlighter(&mut self, cx: &mut Context<Self>) {
        if self.custom_highlighter.take().is_some() {
            cx.notify();
        }
    }

    pub fn toggle_file_viewed(&mut self, path: &str, cx: &mut Context<Self>) -> bool {
        let next_viewed = self.document.file(path).is_some_and(|f| !f.viewed);
        if !self.document.set_file_viewed(path, next_viewed) {
            return false;
        }
        let scrolled_in_file = next_viewed && self.is_scrolled_inside_file(path);
        self.reproject_preserving_scroll(false);
        if scrolled_in_file {
            self.scroll_to_file_header_top(path);
        }
        cx.emit(NativeDiffEvent::FileViewedToggled {
            path: path.to_owned(),
            viewed: next_viewed,
        });
        cx.notify();
        true
    }

    fn is_scrolled_inside_file(&self, path: &str) -> bool {
        let top = self.list_state.logical_scroll_top().item_ix;
        self.projected
            .rows
            .get(top)
            .and_then(|r| self.document.files().get(r.file_ix))
            .is_some_and(|f| f.path == path)
    }

    fn scroll_to_file_header_top(&self, path: &str) {
        if let Some((hdr_ix, _)) = self
            .projected
            .file_header_rows
            .iter()
            .find(|(_, p)| p == path)
        {
            self.list_state.scroll_to(ListOffset {
                item_ix: *hdr_ix,
                offset_in_item: px(0.0),
            });
        }
    }

    pub fn toggle_file_collapsed(&mut self, path: &str, cx: &mut Context<Self>) -> bool {
        let will_collapse = self.document.file(path).is_some_and(|f| !f.collapsed);
        let scrolled_in_file = will_collapse && self.is_scrolled_inside_file(path);
        if !self.document.toggle_file_collapsed(path) {
            return false;
        }
        self.reproject_preserving_scroll(false);
        if scrolled_in_file {
            self.scroll_to_file_header_top(path);
        }
        cx.notify();
        true
    }

    pub fn set_file_collapsed(
        &mut self,
        path: &str,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(file) = self
            .document
            .files_mut()
            .iter_mut()
            .find(|f| f.path == path)
        else {
            return false;
        };
        if file.collapsed == collapsed {
            return false;
        }
        let scrolled_in_file = collapsed && self.is_scrolled_inside_file(path);
        if let Some(f) = self
            .document
            .files_mut()
            .iter_mut()
            .find(|f| f.path == path)
        {
            f.collapsed = collapsed;
        }
        self.reproject_preserving_scroll(false);
        if scrolled_in_file {
            self.scroll_to_file_header_top(path);
        }
        cx.notify();
        true
    }

    pub fn set_all_files_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        let mut changed = false;
        for file in self.document.files_mut() {
            if file.collapsed != collapsed {
                file.collapsed = collapsed;
                changed = true;
            }
        }
        if changed {
            self.reproject_preserving_scroll(false);
            cx.notify();
        }
    }

    pub fn is_file_collapsed(&self, path: &str) -> bool {
        self.document.file(path).is_some_and(|f| f.collapsed)
    }

    pub fn expand_context(
        &mut self,
        file_ix: usize,
        gap_ix: usize,
        direction: ExpandDirection,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(path) = self.document.files().get(file_ix).map(|f| f.path.clone()) else {
            return false;
        };
        if self.document.expand_context_gap(file_ix, gap_ix, direction) {
            self.reproject_preserving_scroll(false);
            cx.emit(NativeDiffEvent::ExpandContext {
                path,
                gap_ix,
                direction,
            });
            cx.notify();
            return true;
        }
        cx.emit(NativeDiffEvent::ExpandContext {
            path,
            gap_ix,
            direction,
        });
        false
    }

    pub fn expand_in_hunk_fold(
        &mut self,
        file_ix: usize,
        hunk_ix: usize,
        fold_start: usize,
        total_foldable: usize,
        direction: ExpandDirection,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.document.expand_in_hunk_fold(
            file_ix,
            hunk_ix,
            fold_start,
            total_foldable,
            direction,
        ) {
            self.reproject_preserving_scroll(false);
            cx.notify();
            return true;
        }
        false
    }

    pub fn inject_expanded_gap(
        &mut self,
        file_ix: usize,
        gap_ix: usize,
        lines: Vec<DiffSourceLine>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.document.inject_expanded_gap(file_ix, gap_ix, lines) {
            return false;
        }
        self.reproject_preserving_scroll(false);
        cx.notify();
        true
    }

    pub fn document(&self) -> &DiffDocument {
        &self.document
    }

    pub fn files(&self) -> &[DiffDocumentFile] {
        self.document.files()
    }

    pub fn mode(&self) -> DiffMode {
        self.mode
    }

    pub fn inline_unit(&self) -> Option<DiffInlineUnit> {
        self.inline_unit
    }

    pub fn split_ratio(&self) -> f32 {
        self.split_ratio
    }

    pub fn show_file_headers(&self) -> bool {
        self.show_file_headers
    }

    pub fn hunk_header_mode(&self) -> DiffHunkHeaderMode {
        self.hunk_header_mode
    }

    pub fn set_hunk_header_mode(&mut self, mode: DiffHunkHeaderMode, cx: &mut Context<Self>) {
        if self.hunk_header_mode == mode {
            return;
        }
        self.hunk_header_mode = mode;
        self.reproject_preserving_scroll(false);
        cx.notify();
    }

    pub fn is_sticky_header_enabled(&self) -> bool {
        self.sticky_header
    }

    pub fn context_lines(&self) -> Option<usize> {
        self.context_lines
    }

    pub fn expansion_lines(&self) -> usize {
        self.expansion_lines
    }

    pub fn min_collapsed_lines(&self) -> usize {
        self.min_collapsed_lines
    }

    pub fn projected(&self) -> &Arc<ProjectedDiff> {
        &self.projected
    }

    pub fn list_state(&self) -> &ListState {
        &self.list_state
    }

    pub fn horizontal_scroll_x(&self) -> Pixels {
        self.horizontal_scroll_x
    }

    pub fn selection(&self) -> Option<&DiffSelection> {
        self.selection.as_ref()
    }

    pub fn text_caret(&self) -> Option<&DiffTextAnchor> {
        self.text_caret.as_ref()
    }

    pub fn selected_lines(&self) -> Option<DiffLineRange> {
        match self.selection.as_ref()? {
            DiffSelection::Lines(range) => Some(range.clone()),
            DiffSelection::Text { anchor, focus } => (anchor != focus)
                .then(|| DiffSelection::text(anchor.clone(), focus.clone()).line_range()),
        }
    }

    pub fn selected_text(&self) -> String {
        self.selection
            .as_ref()
            .map(|sel| extract_selected_text(&self.document, sel))
            .unwrap_or_default()
    }

    pub fn cursor(&self) -> Option<&DiffLinePosition> {
        self.cursor.as_ref()
    }

    pub fn hovered_line(&self) -> Option<&DiffLinePosition> {
        self.hovered_line.as_ref()
    }

    pub fn is_gutter_dragging(&self) -> bool {
        self.gutter_drag.is_some()
    }

    pub fn set_split_divider_dragging(&mut self, dragging: bool) {
        self.split_divider_dragging = dragging;
    }

    pub fn is_split_divider_dragging(&self) -> bool {
        self.split_divider_dragging
    }

    pub fn has_line(&self, pos: &DiffLinePosition) -> bool {
        self.document.has_line(pos)
    }

    pub fn top_visible_line(&self, side: DiffSide) -> Option<DiffLinePosition> {
        let top = self
            .list_state
            .logical_scroll_top()
            .item_ix
            .min(self.projected.rows.len());
        let viewport_bottom = self.list_state.viewport_bounds().bottom();
        let has_viewport = viewport_bottom > px(0.0);
        let carried = |row: &DisplayRow| -> Option<DiffLinePosition> {
            let file = self.document.files().get(row.file_ix)?;
            match &row.kind {
                DisplayRowKind::UnifiedLine {
                    old_line, new_line, ..
                } => {
                    let line = match side {
                        DiffSide::Original => *old_line,
                        DiffSide::Modified => *new_line,
                    };
                    line.map(|n| DiffLinePosition::new(file.path.as_str(), side, n))
                }
                DisplayRowKind::SplitLine { left, right, .. } => {
                    let cell = match side {
                        DiffSide::Original => left.as_ref(),
                        DiffSide::Modified => right.as_ref(),
                    };
                    cell.map(|c| DiffLinePosition::new(file.path.as_str(), side, c.line_no))
                }
                _ => None,
            }
        };
        for (ix, row) in self.projected.rows.iter().enumerate().skip(top) {
            if has_viewport {
                let Some(bounds) = self.list_state.bounds_for_item(ix) else {
                    break;
                };
                if bounds.top() >= viewport_bottom {
                    break;
                }
            }
            if let Some(pos) = carried(row) {
                return Some(pos);
            }
        }
        self.projected.rows[..top].iter().rev().find_map(carried)
    }

    pub fn selected_text_for_compat(&self, _cx: &gpui_kit::App) -> String {
        self.selected_text()
    }

    pub fn sticky_file(&self) -> Option<(usize, String)> {
        if !self.sticky_header || !self.show_file_headers || self.document.files().len() <= 1 {
            return None;
        }
        let top = self.list_state.logical_scroll_top().item_ix;
        let (header_row, path) = self.projected.sticky_file_for_row(top)?;
        (top > header_row).then(|| (header_row, path.to_owned()))
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    pub fn custom_highlighter(&self) -> Option<&CustomSyntaxHighlighterFn> {
        self.custom_highlighter.as_ref()
    }

    pub fn full_context(&self) -> bool {
        self.full_context
    }

    pub fn set_scroll_handler_notify(&self) {
        // Handled natively via `ListState::set_scroll_handler`.
    }
}

fn row_line_anchors(
    row: &DisplayRow,
    file_path: Option<&str>,
) -> Option<(Option<DiffLinePosition>, Option<DiffLinePosition>)> {
    let path = file_path?;
    match &row.kind {
        DisplayRowKind::UnifiedLine {
            old_line, new_line, ..
        } => {
            let p = new_line
                .map(|n| DiffLinePosition::new(path, DiffSide::Modified, n))
                .or_else(|| old_line.map(|o| DiffLinePosition::new(path, DiffSide::Original, o)));
            let a = (new_line.is_some() && old_line.is_some())
                .then(|| old_line.map(|o| DiffLinePosition::new(path, DiffSide::Original, o)))
                .flatten();
            Some((p, a))
        }
        DisplayRowKind::SplitLine { left, right, .. } => {
            let p = right
                .as_ref()
                .map(|r| DiffLinePosition::new(path, DiffSide::Modified, r.line_no))
                .or_else(|| {
                    left.as_ref()
                        .map(|l| DiffLinePosition::new(path, DiffSide::Original, l.line_no))
                });
            let a = (right.is_some() && left.is_some())
                .then(|| {
                    left.as_ref()
                        .map(|l| DiffLinePosition::new(path, DiffSide::Original, l.line_no))
                })
                .flatten();
            Some((p, a))
        }
        _ => None,
    }
}

pub(crate) fn sanitize_split_ratio(ratio: f32) -> f32 {
    if ratio.is_finite() {
        ratio.clamp(DIFF_SPLIT_RATIO_MIN, DIFF_SPLIT_RATIO_MAX)
    } else {
        DEFAULT_DIFF_SPLIT_RATIO
    }
}

#[allow(dead_code)]
pub(crate) fn side_tag(side: DiffSide) -> &'static str {
    side.as_str()
}

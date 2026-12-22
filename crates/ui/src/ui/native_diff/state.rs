use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use githunk_core::{
    DiffConflictResolution, DiffDocument, DiffDocumentFile, DiffInlineSlotAnchor, DiffInlineUnit,
    DiffLinePosition, DiffLineRange, DiffMode, DiffSelection, DiffSide, DiffSourceLine,
    DiffTextAnchor, ExpandDirection, ProjectedDiff, ProjectionOptions, extract_selected_text,
    project_document, resolve_conflict_text,
};
use gpui_kit::{
    Context, EventEmitter, FocusHandle, Focusable, HighlightStyle, ListAlignment, ListState,
    Pixels, px,
};

use crate::settings::{DEFAULT_DIFF_SPLIT_RATIO, DIFF_SPLIT_RATIO_MAX, DIFF_SPLIT_RATIO_MIN};

pub type CustomSyntaxHighlighterFn = Rc<dyn Fn(&str, &str) -> Vec<(Range<usize>, HighlightStyle)>>;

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
    sticky_header: bool,
    bottom_spacer: bool,
    min_collapsed_lines: usize,
    list_state: ListState,
    horizontal_scroll_x: Pixels,
    split_right_scroll_x: Pixels,
    selection: Option<DiffSelection>,
    cursor: Option<DiffLinePosition>,
    hovered_line: Option<DiffLinePosition>,
    gutter_drag: Option<(DiffLinePosition, DiffLinePosition)>,
    line_number_drag: Option<(DiffLinePosition, DiffLinePosition)>,
    text_drag_anchor: Option<DiffTextAnchor>,
    split_divider_dragging: bool,
    conflict_resolutions: HashMap<(String, usize), DiffConflictResolution>,
    custom_highlighter: Option<CustomSyntaxHighlighterFn>,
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
            inline_anchors: Vec::new(),
            bottom_spacer: true,
            min_collapsed_lines: 4,
        };
        let projected = Arc::new(project_document(&document, &opts));
        let list_state = ListState::new(projected.rows.len(), ListAlignment::Top, px(240.0));
        Self {
            document,
            mode: DiffMode::Unified,
            inline_unit: Some(DiffInlineUnit::Word),
            split_ratio: DEFAULT_DIFF_SPLIT_RATIO,
            show_file_headers,
            sticky_header: true,
            bottom_spacer: true,
            min_collapsed_lines: 4,
            list_state,
            horizontal_scroll_x: px(0.0),
            split_right_scroll_x: px(0.0),
            selection: None,
            cursor: None,
            hovered_line: None,
            gutter_drag: None,
            line_number_drag: None,
            text_drag_anchor: None,
            split_divider_dragging: false,
            conflict_resolutions: HashMap::new(),
            custom_highlighter: None,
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
        self.reproject_internal();
        self
    }

    pub fn with_split_ratio(mut self, ratio: f32) -> Self {
        self.split_ratio = sanitize_split_ratio(ratio);
        self
    }

    pub fn with_inline_unit(mut self, unit: Option<DiffInlineUnit>) -> Self {
        self.inline_unit = unit;
        self
    }

    pub fn with_show_file_headers(mut self, show: bool) -> Self {
        self.show_file_headers = show;
        self.reproject_internal();
        self
    }

    pub fn with_sticky_header(mut self, sticky: bool) -> Self {
        self.sticky_header = sticky;
        self
    }

    pub fn with_bottom_spacer(mut self, bottom_spacer: bool) -> Self {
        self.bottom_spacer = bottom_spacer;
        self.reproject_internal();
        self
    }

    fn projection_options(&self) -> ProjectionOptions {
        ProjectionOptions {
            mode: self.mode,
            show_file_headers: self.show_file_headers,
            inline_anchors: self.inline_anchors_key.clone(),
            bottom_spacer: self.bottom_spacer,
            min_collapsed_lines: self.min_collapsed_lines,
        }
    }

    fn reproject_internal(&mut self) {
        let projected = project_document(&self.document, &self.projection_options());
        self.list_state.reset(projected.rows.len());
        self.projected = Arc::new(projected);
    }

    /// Synchronizes variable-height inline widget anchors without mutating or
    /// resetting `ListState` when the anchor set has not changed.
    pub fn sync_inline_anchors(&mut self, anchors: &[DiffInlineSlotAnchor]) -> bool {
        let mut sorted = anchors.to_vec();
        sorted.sort();
        if sorted == self.inline_anchors_key {
            return false;
        }
        self.inline_anchors_key = sorted;
        self.reproject_internal();
        true
    }

    pub fn set_document(&mut self, document: DiffDocument, cx: &mut Context<Self>) {
        self.show_file_headers = document.files().len() > 1;
        self.document = document;
        self.horizontal_scroll_x = px(0.0);
        self.split_right_scroll_x = px(0.0);
        self.selection = None;
        self.gutter_drag = None;
        self.line_number_drag = None;
        self.text_drag_anchor = None;
        self.conflict_resolutions.clear();
        self.reproject_internal();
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
        self.reproject_internal();
        cx.notify();
    }

    pub fn set_context_lines(&mut self, lines: Option<usize>, cx: &mut Context<Self>) {
        let want_full = lines.is_none();
        if self.full_context == want_full && lines.is_some() {
            return;
        }
        self.full_context = want_full;
        for file in self.document.files_mut() {
            if want_full {
                let gap_count = file.hunks.len().saturating_add(1);
                for gap_ix in 0..gap_count {
                    file.expand_context_gap(gap_ix, ExpandDirection::All);
                }
            } else {
                file.expanded_gaps.clear();
            }
        }
        self.reproject_internal();
        cx.notify();
    }

    pub fn expand_unchanged(&mut self, cx: &mut Context<Self>) {
        self.set_context_lines(None, cx);
    }

    pub fn collapse_unchanged(&mut self, cx: &mut Context<Self>) {
        self.set_context_lines(Some(3), cx);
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

    pub fn conflict_resolution(&self, path: &str, ix: usize) -> Option<DiffConflictResolution> {
        self.conflict_resolutions
            .get(&(path.to_owned(), ix))
            .copied()
    }

    pub fn resolve_conflict(
        &mut self,
        path: &str,
        ix: usize,
        resolution: Option<DiffConflictResolution>,
        cx: &mut Context<Self>,
    ) {
        let key = (path.to_owned(), ix);
        match resolution {
            Some(res) => {
                self.conflict_resolutions.insert(key, res);
            }
            None => {
                self.conflict_resolutions.remove(&key);
            }
        }
        cx.notify();
    }

    pub fn resolved_text(&self, path: &str) -> Option<String> {
        let file = self.document.file(path)?;
        let raw = file.raw_conflict_text.as_deref()?;
        let resolutions: Vec<Option<DiffConflictResolution>> = (0..file.conflicts.len())
            .map(|ix| self.conflict_resolution(path, ix))
            .collect();
        resolve_conflict_text(raw, &resolutions)
    }

    pub fn previous_change(&mut self, cx: &mut Context<Self>) {
        self.scroll_to_hunk(false, cx);
    }

    pub fn next_change(&mut self, cx: &mut Context<Self>) {
        self.scroll_to_hunk(true, cx);
    }

    pub fn set_mode(&mut self, mode: DiffMode, cx: &mut Context<Self>) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        self.horizontal_scroll_x = px(0.0);
        self.split_right_scroll_x = px(0.0);
        self.reproject_internal();
        cx.notify();
    }

    pub fn set_split_ratio(&mut self, ratio: f32, cx: &mut Context<Self>) {
        let clamped = sanitize_split_ratio(ratio);
        if (self.split_ratio - clamped).abs() < 0.001 {
            return;
        }
        self.split_ratio = clamped;
        cx.emit(NativeDiffEvent::SplitRatioChanged(clamped));
        cx.notify();
    }

    pub fn set_selected_lines(&mut self, range: Option<DiffLineRange>, cx: &mut Context<Self>) {
        let next = range.clone().map(DiffSelection::Lines);
        if self.selection == next {
            return;
        }
        self.selection = next;
        cx.emit(NativeDiffEvent::SelectionChanged(range));
        cx.notify();
    }

    pub fn set_selection(&mut self, selection: Option<DiffSelection>, cx: &mut Context<Self>) {
        if self.selection == selection {
            return;
        }
        let range = selection.as_ref().map(DiffSelection::line_range);
        self.selection = selection;
        cx.emit(NativeDiffEvent::SelectionChanged(range));
        cx.notify();
    }

    pub fn set_cursor(&mut self, pos: Option<DiffLinePosition>, cx: &mut Context<Self>) {
        if self.cursor == pos {
            return;
        }
        self.cursor = pos;
        cx.notify();
    }

    pub fn set_hovered_line(&mut self, pos: Option<DiffLinePosition>, cx: &mut Context<Self>) {
        if self.hovered_line == pos {
            return;
        }
        self.hovered_line = pos.clone();
        cx.emit(NativeDiffEvent::LineHovered(pos));
        cx.notify();
    }

    pub fn begin_gutter_drag(&mut self, pos: DiffLinePosition, cx: &mut Context<Self>) {
        self.gutter_drag = Some((pos.clone(), pos.clone()));
        let range = DiffLineRange::new(pos.path(), pos.side(), pos.line(), pos.line());
        self.selection = Some(DiffSelection::Lines(range));
        cx.notify();
    }

    pub fn update_gutter_drag(&mut self, pos: DiffLinePosition, cx: &mut Context<Self>) {
        let Some((start, end)) = self.gutter_drag.as_mut() else {
            return;
        };
        if start.path() != pos.path() || start.side() != pos.side() || *end == pos {
            return;
        }
        *end = pos.clone();
        let range = DiffLineRange::new(start.path(), start.side(), start.line(), pos.line());
        self.selection = Some(DiffSelection::Lines(range));
        cx.notify();
    }

    pub fn finish_gutter_drag(&mut self, cx: &mut Context<Self>) -> Option<DiffLineRange> {
        let (start, end) = self.gutter_drag.take()?;
        let range = DiffLineRange::new(start.path(), start.side(), start.line(), end.line());
        self.selection = Some(DiffSelection::Lines(range.clone()));
        cx.emit(NativeDiffEvent::SelectionChanged(Some(range.clone())));
        cx.emit(NativeDiffEvent::GutterAddCommentRange(range.clone()));
        cx.notify();
        Some(range)
    }

    pub fn begin_line_number_drag(&mut self, pos: DiffLinePosition, cx: &mut Context<Self>) {
        self.line_number_drag = Some((pos.clone(), pos.clone()));
        let range = DiffLineRange::new(pos.path(), pos.side(), pos.line(), pos.line());
        self.selection = Some(DiffSelection::Lines(range.clone()));
        cx.emit(NativeDiffEvent::SelectionStarted(pos));
        cx.emit(NativeDiffEvent::SelectionChanged(Some(range)));
        cx.notify();
    }

    pub fn update_line_number_drag(&mut self, pos: DiffLinePosition, cx: &mut Context<Self>) {
        let Some((start, end)) = self.line_number_drag.as_mut() else {
            return;
        };
        if start.path() != pos.path() || start.side() != pos.side() || *end == pos {
            return;
        }
        *end = pos.clone();
        let range = DiffLineRange::new(start.path(), start.side(), start.line(), pos.line());
        self.selection = Some(DiffSelection::Lines(range.clone()));
        cx.emit(NativeDiffEvent::SelectionChanged(Some(range)));
        cx.notify();
    }

    pub fn finish_line_number_drag(&mut self, cx: &mut Context<Self>) -> Option<DiffLineRange> {
        let (start, end) = self.line_number_drag.take()?;
        let range = DiffLineRange::new(start.path(), start.side(), start.line(), end.line());
        self.selection = Some(DiffSelection::Lines(range.clone()));
        cx.emit(NativeDiffEvent::SelectionEnded(range.clone()));
        cx.notify();
        Some(range)
    }

    pub fn is_line_number_dragging(&self) -> bool {
        self.line_number_drag.is_some()
    }

    pub fn begin_text_drag(&mut self, anchor: DiffTextAnchor, cx: &mut Context<Self>) {
        let sel = DiffSelection::text(anchor.clone(), anchor.clone());
        self.text_drag_anchor = Some(anchor);
        self.selection = Some(sel);
        cx.notify();
    }

    pub fn update_text_drag(&mut self, focus: DiffTextAnchor, cx: &mut Context<Self>) {
        let Some(anchor) = self.text_drag_anchor.clone() else {
            return;
        };
        let next = DiffSelection::text(anchor, focus);
        if self.selection.as_ref() != Some(&next) {
            self.selection = Some(next);
            cx.notify();
        }
    }

    pub fn finish_text_drag(&mut self, cx: &mut Context<Self>) {
        if self.text_drag_anchor.take().is_some() {
            let range = self.selection.as_ref().map(DiffSelection::line_range);
            cx.emit(NativeDiffEvent::SelectionChanged(range));
            cx.notify();
        }
    }

    pub fn toggle_file_viewed(&mut self, path: &str, cx: &mut Context<Self>) -> bool {
        let next_viewed = self.document.file(path).is_some_and(|f| !f.viewed);
        if !self.document.set_file_viewed(path, next_viewed) {
            return false;
        }
        self.reproject_internal();
        cx.emit(NativeDiffEvent::FileViewedToggled {
            path: path.to_owned(),
            viewed: next_viewed,
        });
        cx.notify();
        true
    }

    pub fn toggle_file_collapsed(&mut self, path: &str, cx: &mut Context<Self>) -> bool {
        if !self.document.toggle_file_collapsed(path) {
            return false;
        }
        self.reproject_internal();
        cx.notify();
        true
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
            self.reproject_internal();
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
        self.reproject_internal();
        cx.notify();
        true
    }

    pub fn scroll_to_line(&mut self, pos: DiffLinePosition, cx: &mut Context<Self>) -> bool {
        let Some(row_ix) = self.projected.row_for_line(&pos) else {
            return false;
        };
        self.cursor = Some(pos);
        self.list_state.scroll_to_reveal_item(row_ix);
        cx.emit(NativeDiffEvent::Scrolled);
        cx.notify();
        true
    }

    pub fn scroll_to_file(&mut self, path: &str, cx: &mut Context<Self>) -> bool {
        let Some((row_ix, _)) = self
            .projected
            .file_header_rows
            .iter()
            .find(|(_, p)| p == path)
        else {
            return false;
        };
        self.list_state.scroll_to_reveal_item(*row_ix);
        cx.notify();
        true
    }

    pub fn scroll_to_hunk(&mut self, next: bool, cx: &mut Context<Self>) -> bool {
        let top = self.list_state.logical_scroll_top().item_ix;
        let target = if next {
            self.projected.next_hunk_row(top)
        } else {
            self.projected.prev_hunk_row(top)
        };
        let Some(row_ix) = target else {
            return false;
        };
        self.list_state.scroll_to_reveal_item(row_ix);
        cx.notify();
        true
    }

    pub fn scroll_horizontal_by(
        &mut self,
        is_right_split: bool,
        delta_x: Pixels,
        max_x: Pixels,
        cx: &mut Context<Self>,
    ) {
        let max_clamped = max_x.max(px(0.0));
        let slot = if is_right_split && self.mode == DiffMode::Split {
            &mut self.split_right_scroll_x
        } else {
            &mut self.horizontal_scroll_x
        };
        let next = (*slot + delta_x).clamp(px(0.0), max_clamped);
        if (*slot - next).abs() < px(0.5) {
            return;
        }
        *slot = next;
        cx.notify();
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

    pub fn is_sticky_header_enabled(&self) -> bool {
        self.sticky_header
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

    pub fn split_right_scroll_x(&self) -> Pixels {
        self.split_right_scroll_x
    }

    pub fn selection(&self) -> Option<&DiffSelection> {
        self.selection.as_ref()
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
        let top = self.list_state.logical_scroll_top().item_ix;
        for row in self.projected.rows.get(top..)? {
            let file = self.document.files().get(row.file_ix)?;
            match &row.kind {
                githunk_core::DisplayRowKind::UnifiedLine {
                    old_line, new_line, ..
                } => {
                    let line = match side {
                        DiffSide::Original => *old_line,
                        DiffSide::Modified => *new_line,
                    };
                    if let Some(n) = line {
                        return Some(DiffLinePosition::new(file.path.as_str(), side, n));
                    }
                }
                githunk_core::DisplayRowKind::SplitLine { left, right, .. } => {
                    let cell = match side {
                        DiffSide::Original => left.as_ref(),
                        DiffSide::Modified => right.as_ref(),
                    };
                    if let Some(c) = cell {
                        return Some(DiffLinePosition::new(file.path.as_str(), side, c.line_no));
                    }
                }
                _ => {}
            }
        }
        None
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
        // Placeholder hook for consumers observing `ListState`.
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

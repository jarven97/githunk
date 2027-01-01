use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use crate::document::{
    DiffDocument, DiffDocumentFile, DiffSelection, DiffTextAnchor, DisplayRow, DisplayRowKind,
    ProjectedDiff, extract_selected_text,
};
use crate::h_scrollbar::DiffHorizontalScrollHandle;
use crate::highlight::{PreparedDiffHighlighters, prepare_diff_highlighters};
use crate::types::{
    DiffHunkHeaderMode, DiffInlineUnit, DiffLinePosition, DiffLineRange, DiffMode, DiffSide,
};
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::{Context, FocusHandle, ListState, OngoingScroll, Pixels, px};

use super::{
    CustomSyntaxHighlighterFn, DEFAULT_DIFF_SPLIT_RATIO, DIFF_SPLIT_RATIO_MAX,
    DIFF_SPLIT_RATIO_MIN, NativeDiffState,
};

impl NativeDiffState {
    pub fn document(&self) -> &DiffDocument {
        &self.document
    }

    pub fn files(&self) -> &[DiffDocumentFile] {
        self.document.files()
    }

    pub(crate) fn files_arc(&self) -> Arc<[Arc<DiffDocumentFile>]> {
        Arc::clone(&self.files_snapshot)
    }

    pub(crate) fn ongoing_scroll(&self) -> Rc<RefCell<OngoingScroll>> {
        Rc::clone(&self.ongoing_scroll)
    }

    pub(crate) fn shaped_line_cache(&self) -> Rc<RefCell<crate::code_cell::ShapedLineCache>> {
        Rc::clone(&self.shaped_line_cache)
    }

    pub(crate) fn cached_space_width(
        &self,
        font_family: &gpui_kit::SharedString,
        font_size: Pixels,
        color: gpui_kit::Hsla,
        window: &gpui_kit::Window,
    ) -> Pixels {
        let size_bits = f32::from(font_size).to_bits();
        if let Some((fam, bits, width)) = self.space_width_cache.borrow().as_ref()
            && fam == font_family
            && *bits == size_bits
        {
            return *width;
        }
        let width = window
            .text_system()
            .shape_line(
                gpui_kit::SharedString::from(" "),
                font_size,
                &[gpui_kit::TextRun {
                    len: 1,
                    font: gpui_kit::Font {
                        family: font_family.clone(),
                        ..Default::default()
                    },
                    color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }],
                None,
            )
            .width;
        *self.space_width_cache.borrow_mut() = Some((font_family.clone(), size_bits, width));
        width
    }

    pub(crate) fn prepared_highlighters(
        &self,
        hl_theme_arc: &Arc<HighlightTheme>,
    ) -> PreparedDiffHighlighters {
        let theme_ptr = Arc::as_ptr(hl_theme_arc) as usize;
        if let Some((rev, ptr, cached)) = self.hl_cache.borrow().as_ref()
            && *rev == self.doc_revision
            && *ptr == theme_ptr
        {
            return Rc::clone(cached);
        }
        let prepared = prepare_diff_highlighters(
            hl_theme_arc,
            self.custom_highlighter.clone(),
            Rc::clone(&self.custom_hl_cache),
        );
        *self.hl_cache.borrow_mut() = Some((self.doc_revision, theme_ptr, Rc::clone(&prepared)));
        prepared
    }

    pub(crate) fn clear_prepared_highlighters_quiet(&mut self) {
        *self.hl_cache.borrow_mut() = None;
    }

    pub(crate) fn invalidate_prepared_highlighters(&mut self, cx: &mut Context<Self>) {
        *self.hl_cache.borrow_mut() = None;
        cx.notify();
    }

    /// Returns cached syntax highlight spans for a single source line using the
    /// diff view's active `HighlightTheme`, avoiding redundant Tree-sitter parses.
    pub fn syntax_styles_for_line(
        &self,
        path: &str,
        side: DiffSide,
        line_no: usize,
        text: &str,
        hl_theme_arc: &Arc<HighlightTheme>,
    ) -> Vec<(std::ops::Range<usize>, gpui_kit::HighlightStyle)> {
        let Some((file_ix, file)) = self
            .document
            .files()
            .iter()
            .enumerate()
            .find(|(_, f)| f.path == path)
        else {
            return Vec::new();
        };
        self.prepared_highlighters(hl_theme_arc)
            .styles_for_line(file_ix, file, side, line_no, text)
            .map(|spans| spans.to_vec())
            .unwrap_or_default()
    }

    /// Batch variant of [`Self::syntax_styles_for_line`] that resolves the file
    /// index and prepared highlighters once for all requested lines.
    pub fn syntax_styles_for_lines(
        &self,
        path: &str,
        side: DiffSide,
        lines: &[(usize, &str)],
        hl_theme_arc: &Arc<HighlightTheme>,
    ) -> Vec<Vec<(std::ops::Range<usize>, gpui_kit::HighlightStyle)>> {
        if lines.is_empty() {
            return Vec::new();
        }
        let Some((file_ix, file)) = self
            .document
            .files()
            .iter()
            .enumerate()
            .find(|(_, f)| f.path == path)
        else {
            return vec![Vec::new(); lines.len()];
        };
        let highlighters = self.prepared_highlighters(hl_theme_arc);
        lines
            .iter()
            .map(|(line_no, text)| {
                highlighters
                    .styles_for_line(file_ix, file, side, *line_no, text)
                    .map(|spans| spans.to_vec())
                    .unwrap_or_default()
            })
            .collect()
    }

    pub fn mode(&self) -> DiffMode {
        self.mode
    }

    pub fn inline_unit(&self) -> Option<DiffInlineUnit> {
        self.inline_unit
    }

    pub fn inline_max_line_length(&self) -> usize {
        self.inline_max_line_length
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

    pub(crate) fn last_list_width(&self) -> Pixels {
        self.last_list_width
    }

    pub(crate) fn last_list_height(&self) -> Pixels {
        self.last_list_height
    }

    pub fn horizontal_scroll_x(&self) -> Pixels {
        self.h_scroll.scroll_x()
    }

    pub(crate) fn horizontal_scroll_handle(&self) -> DiffHorizontalScrollHandle {
        self.h_scroll.clone()
    }

    pub fn is_h_scrollbar_dragging(&self) -> bool {
        self.h_scroll.is_dragging()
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

    pub fn with_selected_text<R>(&self, f: impl FnOnce(&str) -> R) -> R {
        let Some(sel) = self.selection.as_ref() else {
            return f("");
        };
        let rev = self.doc_revision;
        {
            let cache = self.selected_text_cache.borrow();
            if let Some((cached_rev, cached_sel, text)) = cache.as_ref()
                && *cached_rev == rev
                && cached_sel == sel
            {
                return f(text.as_str());
            }
        }
        let extracted = extract_selected_text(&self.document, sel);
        let result = f(extracted.as_str());
        *self.selected_text_cache.borrow_mut() = Some((rev, sel.clone(), extracted));
        result
    }

    pub fn selected_text(&self) -> String {
        self.with_selected_text(str::to_owned)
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

    pub fn is_text_dragging(&self) -> bool {
        self.text_drag.is_some()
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
        let start_file_ix = self.projected.rows.get(top).map(|r| r.file_ix);
        self.projected.rows[..top]
            .iter()
            .rev()
            .take_while(|row| start_file_ix.is_none_or(|f_ix| row.file_ix == f_ix))
            .find_map(carried)
    }

    /// Returns whether `pos` is at or after the current top visible row of the
    /// viewport. Used by multi-file diff search to anchor fresh queries to the
    /// user's current scroll position instead of jumping back to the first file.
    pub fn is_position_at_or_after_viewport_top(&self, pos: &DiffLinePosition) -> bool {
        let top_row = self.list_state.logical_scroll_top().item_ix;
        if top_row == 0 {
            return true;
        }
        if let Some(row_ix) = self.projected.row_for_line(pos) {
            return row_ix >= top_row;
        }
        let Some(pos_file_ix) = self
            .document
            .files()
            .iter()
            .position(|f| f.path == pos.path())
        else {
            return false;
        };
        let Some(top_file_ix) = self.projected.rows.get(top_row).map(|r| r.file_ix) else {
            return false;
        };
        if pos_file_ix != top_file_ix {
            return pos_file_ix > top_file_ix;
        }
        self.top_visible_line(pos.side())
            .is_none_or(|top_pos| pos.line() >= top_pos.line())
    }

    pub fn sticky_file(&self) -> Option<(usize, String)> {
        if !self.sticky_header || !self.show_file_headers || self.document.files().len() <= 1 {
            return None;
        }
        let scroll_top = self.list_state.logical_scroll_top();
        let top = scroll_top.item_ix;
        let (header_row, path) = self.projected.sticky_file_for_row(top)?;
        let pinned = top > header_row
            || (top == header_row && scroll_top.offset_in_item > gpui_kit::px(0.5));
        pinned.then(|| (header_row, path.to_owned()))
    }

    pub(crate) fn sticky_file_with_index(&self) -> Option<(usize, usize, String)> {
        if !self.sticky_header || !self.show_file_headers || self.files_snapshot.len() <= 1 {
            return None;
        }
        let scroll_top = self.list_state.logical_scroll_top();
        let top = scroll_top.item_ix;
        let (header_row, path) = self.projected.sticky_file_for_row(top)?;
        let pinned = top > header_row
            || (top == header_row && scroll_top.offset_in_item > gpui_kit::px(0.5));
        if !pinned {
            return None;
        }
        let file_ix = self.projected.rows.get(header_row)?.file_ix;
        Some((header_row, file_ix, path.to_owned()))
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

    pub fn hunk_count(&self) -> usize {
        self.projected.hunk_rows.len()
    }

    pub fn active_hunk_index(&self) -> Option<usize> {
        let active_row = self.active_hunk_nav_row?;
        self.projected
            .hunk_rows
            .iter()
            .position(|(row_ix, _, _)| *row_ix == active_row)
    }

    pub fn set_scroll_handler_notify(&self) {
        // Handled natively via `ListState::set_scroll_handler`.
    }
}

pub(super) fn row_line_anchors(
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

use std::ops::Range;

use githunk_util::text::clamp_char_boundary;
use gpui_kit::{
    Bounds, ClipboardItem, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window,
    point, px, size,
};

use crate::document::{
    DiffDocument, DiffSelection, DiffTextAnchor, build_editable_diff_file, copy_hunk_between_texts,
    word_range,
};
use crate::types::{DiffLinePosition, DiffSide};

use super::{NativeDiffEvent, NativeDiffState};

const MAX_UNDO_STACK: usize = 200;

#[derive(Clone, Debug)]
struct EditSnapshot {
    text: String,
    caret_offset: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditableCaretMotion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    LineStart,
    LineEnd,
    DocumentStart,
    DocumentEnd,
}

#[derive(Clone, Debug)]
pub(crate) struct EditableDiffState {
    pub(crate) path: String,
    pub(crate) language: Option<String>,
    pub(crate) ignore_whitespace: bool,
    pub(crate) left_text: String,
    pub(crate) right_text: String,
    left_undo: Vec<EditSnapshot>,
    left_redo: Vec<EditSnapshot>,
    right_undo: Vec<EditSnapshot>,
    right_redo: Vec<EditSnapshot>,
    marked_range: Option<Range<usize>>,
    pub(crate) active_side: DiffSide,
}

impl EditableDiffState {
    pub(crate) fn new(
        path: String,
        left_text: String,
        right_text: String,
        language: Option<String>,
        ignore_whitespace: bool,
    ) -> Self {
        Self {
            path,
            language,
            ignore_whitespace,
            left_text: normalize_line_endings(&left_text),
            right_text: normalize_line_endings(&right_text),
            left_undo: Vec::new(),
            left_redo: Vec::new(),
            right_undo: Vec::new(),
            right_redo: Vec::new(),
            marked_range: None,
            active_side: DiffSide::Original,
        }
    }

    pub(crate) fn side_text(&self, side: DiffSide) -> &str {
        match side {
            DiffSide::Original => &self.left_text,
            DiffSide::Modified => &self.right_text,
        }
    }

    fn side_text_mut(&mut self, side: DiffSide) -> &mut String {
        match side {
            DiffSide::Original => &mut self.left_text,
            DiffSide::Modified => &mut self.right_text,
        }
    }

    fn push_undo(&mut self, side: DiffSide, caret_offset: usize) {
        let snapshot = EditSnapshot {
            text: self.side_text(side).to_owned(),
            caret_offset,
        };
        let (undo, redo) = match side {
            DiffSide::Original => (&mut self.left_undo, &mut self.left_redo),
            DiffSide::Modified => (&mut self.right_undo, &mut self.right_redo),
        };
        undo.push(snapshot);
        if undo.len() > MAX_UNDO_STACK {
            undo.remove(0);
        }
        redo.clear();
    }
}

fn normalize_line_endings(text: &str) -> String {
    if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        text.to_owned()
    }
}

pub(crate) fn line_col_to_offset(text: &str, line: usize, byte_offset: usize) -> usize {
    let target_line_ix = line.saturating_sub(1);
    let mut offset = 0usize;
    for (ix, segment) in text.split('\n').enumerate() {
        if ix == target_line_ix {
            let clamped = clamp_char_boundary(segment, byte_offset.min(segment.len()));
            return offset + clamped;
        }
        offset += segment.len() + 1;
    }
    text.len()
}

pub(crate) fn offset_to_line_col(text: &str, offset: usize) -> (usize, usize) {
    let clamped = clamp_char_boundary(text, offset.min(text.len()));
    let prefix = &text[..clamped];
    let newlines = prefix.bytes().filter(|&b| b == b'\n').count();
    let line_start = prefix.rfind('\n').map_or(0, |idx| idx + 1);
    (newlines + 1, clamped - line_start)
}

fn byte_to_utf16(text: &str, byte_offset: usize) -> usize {
    let clamped = clamp_char_boundary(text, byte_offset.min(text.len()));
    text[..clamped].encode_utf16().count()
}

fn utf16_to_byte(text: &str, utf16_offset: usize) -> usize {
    let mut utf16_count = 0usize;
    for (byte_ix, ch) in text.char_indices() {
        if utf16_count >= utf16_offset {
            return byte_ix;
        }
        utf16_count += ch.len_utf16();
    }
    text.len()
}

fn prev_char_boundary(text: &str, offset: usize) -> usize {
    let clamped = clamp_char_boundary(text, offset.min(text.len()));
    if clamped == 0 {
        return 0;
    }
    text[..clamped]
        .char_indices()
        .next_back()
        .map_or(0, |(idx, _)| idx)
}

fn next_char_boundary(text: &str, offset: usize) -> usize {
    let clamped = clamp_char_boundary(text, offset.min(text.len()));
    if clamped >= text.len() {
        return text.len();
    }
    text[clamped..]
        .chars()
        .next()
        .map_or(text.len(), |ch| clamped + ch.len_utf8())
}

fn prev_word_boundary(text: &str, offset: usize) -> usize {
    let clamped = clamp_char_boundary(text, offset.min(text.len()));
    if clamped == 0 {
        return 0;
    }
    let mut pos = prev_char_boundary(text, clamped);
    while pos > 0 {
        let ch = text[pos..].chars().next().unwrap_or(' ');
        if !ch.is_whitespace() {
            break;
        }
        pos = prev_char_boundary(text, pos);
    }
    let (line, col) = offset_to_line_col(text, pos);
    let line_start = line_col_to_offset(text, line, 0);
    let line_str = text[line_start..].split('\n').next().unwrap_or("");
    if let Some(wr) = word_range(line_str, col) {
        line_start + wr.start
    } else {
        pos
    }
}

fn next_word_boundary(text: &str, offset: usize) -> usize {
    let clamped = clamp_char_boundary(text, offset.min(text.len()));
    if clamped >= text.len() {
        return text.len();
    }
    let mut pos = clamped;
    while pos < text.len() {
        let ch = text[pos..].chars().next().unwrap_or(' ');
        if !ch.is_whitespace() {
            break;
        }
        pos = next_char_boundary(text, pos);
    }
    let (line, col) = offset_to_line_col(text, pos);
    let line_start = line_col_to_offset(text, line, 0);
    let line_str = text[line_start..].split('\n').next().unwrap_or("");
    if let Some(wr) = word_range(line_str, col) {
        (line_start + wr.end).max(next_char_boundary(text, clamped))
    } else {
        next_char_boundary(text, clamped)
    }
}

impl NativeDiffState {
    pub fn is_editable(&self) -> bool {
        self.editable.is_some()
    }

    pub fn editable_texts(&self) -> Option<(&str, &str)> {
        let ed = self.editable.as_ref()?;
        Some((&ed.left_text, &ed.right_text))
    }

    /// Enables live side-by-side editable diffing on this [`NativeDiffState`].
    pub fn enable_editable(
        &mut self,
        path: impl Into<String>,
        left_text: String,
        right_text: String,
        language: Option<String>,
        ignore_whitespace: bool,
        cx: &mut Context<Self>,
    ) {
        let path = path.into();
        self.editable = Some(EditableDiffState::new(
            path.clone(),
            left_text,
            right_text,
            language,
            ignore_whitespace,
        ));
        self.context_lines = None;
        self.all_unchanged_expanded = true;
        self.full_context = true;
        self.show_file_headers = false;
        self.rebuild_editable_document(false, cx);
        self.set_editable_caret_at(DiffSide::Original, 1, 0, false, cx);
    }

    /// Updates editable buffers from an external action (paste, open file, swap,
    /// clear, format JSON, switch session, language/option change).
    #[allow(clippy::too_many_arguments)]
    pub fn set_editable_texts(
        &mut self,
        path: impl Into<String>,
        left_text: String,
        right_text: String,
        language: Option<String>,
        ignore_whitespace: bool,
        record_undo: bool,
        reset_history: bool,
        cx: &mut Context<Self>,
    ) {
        let path = path.into();
        let norm_left = normalize_line_endings(&left_text);
        let norm_right = normalize_line_endings(&right_text);
        if let Some(ed) = self.editable.as_mut() {
            if reset_history {
                ed.left_undo.clear();
                ed.left_redo.clear();
                ed.right_undo.clear();
                ed.right_redo.clear();
            } else if record_undo {
                if ed.left_text != norm_left {
                    ed.push_undo(DiffSide::Original, 0);
                }
                if ed.right_text != norm_right {
                    ed.push_undo(DiffSide::Modified, 0);
                }
            }
            ed.path = path;
            ed.language = language;
            ed.ignore_whitespace = ignore_whitespace;
            ed.left_text = norm_left;
            ed.right_text = norm_right;
            ed.marked_range = None;
        } else {
            self.editable = Some(EditableDiffState::new(
                path,
                norm_left,
                norm_right,
                language,
                ignore_whitespace,
            ));
        }
        self.rebuild_editable_document(false, cx);
        self.clamp_editable_caret_to_bounds(cx);
    }

    /// Places the caret on `side` (defaulting to line 1 col 0 or end of last line).
    pub fn focus_editable_side(
        &mut self,
        side: DiffSide,
        line: Option<usize>,
        byte_offset: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some((path, target_line, target_col)) = self.editable.as_mut().map(|ed| {
            ed.active_side = side;
            ed.marked_range = None;
            let text = ed.side_text(side);
            let total_lines = text.split('\n').count().max(1);
            let line_no = line.unwrap_or(total_lines).clamp(1, total_lines);
            let line_str = text.split('\n').nth(line_no - 1).unwrap_or("");
            let col = byte_offset
                .map(|b| clamp_char_boundary(line_str, b.min(line_str.len())))
                .unwrap_or(line_str.len());
            (ed.path.clone(), line_no, col)
        }) else {
            return;
        };
        let anchor = DiffTextAnchor {
            path: path.clone(),
            side,
            line: target_line,
            byte_offset: target_col,
        };
        self.text_caret = Some(anchor.clone());
        self.selection = Some(DiffSelection::text(anchor.clone(), anchor));
        self.cursor = Some(DiffLinePosition::new(path, side, target_line));
        if self.window_active_override {
            self.caret_blink.touch_or_pause(cx);
        }
        cx.notify();
    }

    fn active_editable_side(&self) -> DiffSide {
        self.text_caret
            .as_ref()
            .map(|c| c.side)
            .or_else(|| self.selection.as_ref().map(DiffSelection::side))
            .or_else(|| self.cursor.as_ref().map(DiffLinePosition::side))
            .or_else(|| self.editable.as_ref().map(|e| e.active_side))
            .unwrap_or(DiffSide::Original)
    }

    fn active_selection_byte_range(&self) -> Option<(DiffSide, Range<usize>, bool)> {
        let ed = self.editable.as_ref()?;
        let side = self.active_editable_side();
        let text = ed.side_text(side);

        match self.selection.as_ref() {
            Some(DiffSelection::Text { anchor, focus }) if anchor.side == side => {
                let a = line_col_to_offset(text, anchor.line, anchor.byte_offset);
                let f = line_col_to_offset(text, focus.line, focus.byte_offset);
                let (lo, hi, reversed) = if a <= f { (a, f, false) } else { (f, a, true) };
                Some((side, lo..hi, reversed))
            }
            Some(DiffSelection::Lines(range)) if range.side() == side => {
                let lo = line_col_to_offset(text, range.start_line(), 0);
                let end_line_str = text
                    .split('\n')
                    .nth(range.end_line().saturating_sub(1))
                    .unwrap_or("");
                let hi = line_col_to_offset(text, range.end_line(), end_line_str.len());
                Some((side, lo..hi, false))
            }
            _ => {
                let caret = self.text_caret.as_ref().filter(|c| c.side == side);
                let off = caret
                    .map(|c| line_col_to_offset(text, c.line, c.byte_offset))
                    .unwrap_or(0);
                Some((side, off..off, false))
            }
        }
    }

    fn set_editable_caret_at(
        &mut self,
        side: DiffSide,
        line: usize,
        byte_offset: usize,
        extend_selection: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.editable.as_mut().map(|ed| {
            ed.active_side = side;
            ed.path.clone()
        }) else {
            return;
        };
        let next_focus = DiffTextAnchor {
            path: path.clone(),
            side,
            line,
            byte_offset,
        };
        let next_sel = if extend_selection {
            let anchor = match self.selection.as_ref() {
                Some(DiffSelection::Text { anchor, .. }) if anchor.side == side => anchor.clone(),
                _ => self
                    .text_caret
                    .as_ref()
                    .filter(|c| c.side == side)
                    .cloned()
                    .unwrap_or_else(|| next_focus.clone()),
            };
            DiffSelection::text(anchor, next_focus.clone())
        } else {
            DiffSelection::text(next_focus.clone(), next_focus.clone())
        };
        self.text_caret = Some(next_focus);
        self.selection = Some(next_sel);
        self.cursor = Some(DiffLinePosition::new(path, side, line));
        if self.can_show_caret() && self.window_active_override {
            self.caret_blink.touch_or_pause(cx);
        } else {
            self.caret_blink.stop(cx);
        }
        cx.notify();
    }

    fn clamp_editable_caret_to_bounds(&mut self, cx: &mut Context<Self>) {
        let Some((path, side, line, col)) = self.editable.as_ref().map(|ed| {
            let side = self.active_editable_side();
            let text = ed.side_text(side);
            let total_lines = text.split('\n').count().max(1);
            let cur_line = self
                .text_caret
                .as_ref()
                .filter(|c| c.side == side)
                .map_or(1, |c| c.line)
                .clamp(1, total_lines);
            let line_str = text.split('\n').nth(cur_line - 1).unwrap_or("");
            let cur_col = self
                .text_caret
                .as_ref()
                .filter(|c| c.side == side)
                .map_or(0, |c| c.byte_offset)
                .min(line_str.len());
            let cur_col = clamp_char_boundary(line_str, cur_col);
            (ed.path.clone(), side, cur_line, cur_col)
        }) else {
            return;
        };
        let anchor = DiffTextAnchor {
            path: path.clone(),
            side,
            line,
            byte_offset: col,
        };
        self.text_caret = Some(anchor.clone());
        self.selection = Some(DiffSelection::text(anchor.clone(), anchor));
        self.cursor = Some(DiffLinePosition::new(path, side, line));
        cx.notify();
    }

    fn rebuild_editable_document(&mut self, emit_change: bool, cx: &mut Context<Self>) {
        let Some((file, side, left_text, right_text)) = self.editable.as_ref().map(|ed| {
            let mut file = build_editable_diff_file(
                &ed.path,
                &ed.left_text,
                &ed.right_text,
                ed.language.clone(),
                ed.ignore_whitespace,
            );
            file.recompute_inline_highlights_with_limit(
                self.inline_unit,
                self.inline_max_line_length,
            );
            (
                file,
                ed.active_side,
                ed.left_text.clone(),
                ed.right_text.clone(),
            )
        }) else {
            return;
        };

        self.show_file_headers = false;
        self.context_lines = None;
        self.all_unchanged_expanded = true;
        self.full_context = true;
        self.document = DiffDocument::new(vec![file]);
        self.active_hunk_nav_row = None;
        self.reproject_preserving_scroll(false);
        if emit_change {
            cx.emit(NativeDiffEvent::BuffersChanged {
                side,
                left_text,
                right_text,
            });
        }
        cx.notify();
    }

    fn replace_range_internal(
        &mut self,
        side: DiffSide,
        byte_range: Range<usize>,
        replacement: &str,
        record_undo: bool,
        new_marked: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        let normalized = normalize_line_endings(replacement);
        let Some((new_line, new_col)) = self.editable.as_mut().map(|ed| {
            ed.active_side = side;
            let text_len = ed.side_text(side).len();
            let lo = clamp_char_boundary(ed.side_text(side), byte_range.start.min(text_len));
            let hi = clamp_char_boundary(ed.side_text(side), byte_range.end.min(text_len).max(lo));
            if record_undo {
                ed.push_undo(side, hi);
            }
            let buf = ed.side_text_mut(side);
            buf.replace_range(lo..hi, &normalized);
            let next_offset = lo + normalized.len();
            let pos = offset_to_line_col(buf, next_offset);
            ed.marked_range = new_marked;
            pos
        }) else {
            return;
        };
        self.rebuild_editable_document(true, cx);
        self.set_editable_caret_at(side, new_line, new_col, false, cx);
        self.ensure_editable_caret_visible(cx);
    }

    fn ensure_editable_caret_visible(&mut self, cx: &mut Context<Self>) {
        let Some(pos) = self.cursor.clone() else {
            return;
        };
        if !self.is_line_visible(&pos) {
            self.scroll_to_line_if_needed(pos, cx);
        }
    }

    pub fn editable_insert_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some((side, range, _)) = self.active_selection_byte_range() else {
            return;
        };
        let replace_range = self
            .editable
            .as_ref()
            .and_then(|ed| ed.marked_range.clone())
            .unwrap_or(range);
        self.replace_range_internal(side, replace_range, text, true, None, cx);
    }

    pub fn editable_delete_backward(&mut self, word: bool, cx: &mut Context<Self>) {
        let Some((side, range, _)) = self.active_selection_byte_range() else {
            return;
        };
        let delete_range = if range.start < range.end {
            range
        } else {
            let Some(ed) = self.editable.as_ref() else {
                return;
            };
            let text = ed.side_text(side);
            if range.start == 0 {
                return;
            }
            let prev = if word {
                prev_word_boundary(text, range.start)
            } else {
                prev_char_boundary(text, range.start)
            };
            prev..range.start
        };
        self.replace_range_internal(side, delete_range, "", true, None, cx);
    }

    pub fn editable_delete_forward(&mut self, word: bool, cx: &mut Context<Self>) {
        let Some((side, range, _)) = self.active_selection_byte_range() else {
            return;
        };
        let delete_range = if range.start < range.end {
            range
        } else {
            let Some(ed) = self.editable.as_ref() else {
                return;
            };
            let text = ed.side_text(side);
            if range.end >= text.len() {
                return;
            }
            let next = if word {
                next_word_boundary(text, range.end)
            } else {
                next_char_boundary(text, range.end)
            };
            range.end..next
        };
        self.replace_range_internal(side, delete_range, "", true, None, cx);
    }

    pub fn editable_cut(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let (side, range, _) = self.active_selection_byte_range()?;
        if range.start >= range.end {
            return None;
        }
        let cut_text = self.editable.as_ref()?.side_text(side)[range.clone()].to_owned();
        self.replace_range_internal(side, range, "", true, None, cx);
        Some(cut_text)
    }

    pub fn editable_undo(&mut self, cx: &mut Context<Self>) -> bool {
        let side = self.active_editable_side();
        let Some((line, col)) = self.editable.as_mut().and_then(|ed| {
            let (undo, redo, buf) = match side {
                DiffSide::Original => (&mut ed.left_undo, &mut ed.left_redo, &mut ed.left_text),
                DiffSide::Modified => (&mut ed.right_undo, &mut ed.right_redo, &mut ed.right_text),
            };
            let prev = undo.pop()?;
            let current_offset = buf.len();
            redo.push(EditSnapshot {
                text: buf.clone(),
                caret_offset: current_offset,
            });
            *buf = prev.text;
            ed.marked_range = None;
            Some(offset_to_line_col(buf, prev.caret_offset))
        }) else {
            return false;
        };
        self.rebuild_editable_document(true, cx);
        self.set_editable_caret_at(side, line, col, false, cx);
        self.ensure_editable_caret_visible(cx);
        true
    }

    pub fn editable_redo(&mut self, cx: &mut Context<Self>) -> bool {
        let side = self.active_editable_side();
        let Some((line, col)) = self.editable.as_mut().and_then(|ed| {
            let (undo, redo, buf) = match side {
                DiffSide::Original => (&mut ed.left_undo, &mut ed.left_redo, &mut ed.left_text),
                DiffSide::Modified => (&mut ed.right_undo, &mut ed.right_redo, &mut ed.right_text),
            };
            let next = redo.pop()?;
            let current_offset = buf.len();
            undo.push(EditSnapshot {
                text: buf.clone(),
                caret_offset: current_offset,
            });
            *buf = next.text;
            ed.marked_range = None;
            Some(offset_to_line_col(buf, next.caret_offset))
        }) else {
            return false;
        };
        self.rebuild_editable_document(true, cx);
        self.set_editable_caret_at(side, line, col, false, cx);
        self.ensure_editable_caret_visible(cx);
        true
    }

    pub fn editable_move_caret(
        &mut self,
        motion: EditableCaretMotion,
        extend_selection: bool,
        cx: &mut Context<Self>,
    ) {
        let Some((side, range, reversed)) = self.active_selection_byte_range() else {
            return;
        };
        let Some((next_line, next_col)) = self.editable.as_ref().map(|ed| {
            let text = ed.side_text(side);
            let current_offset = if reversed { range.start } else { range.end };
            let next_offset = match motion {
                EditableCaretMotion::Left => {
                    if !extend_selection && range.start < range.end {
                        range.start
                    } else {
                        prev_char_boundary(text, current_offset)
                    }
                }
                EditableCaretMotion::Right => {
                    if !extend_selection && range.start < range.end {
                        range.end
                    } else {
                        next_char_boundary(text, current_offset)
                    }
                }
                EditableCaretMotion::WordLeft => prev_word_boundary(text, current_offset),
                EditableCaretMotion::WordRight => next_word_boundary(text, current_offset),
                EditableCaretMotion::LineStart => {
                    let (line, _) = offset_to_line_col(text, current_offset);
                    line_col_to_offset(text, line, 0)
                }
                EditableCaretMotion::LineEnd => {
                    let (line, _) = offset_to_line_col(text, current_offset);
                    let line_str = text.split('\n').nth(line.saturating_sub(1)).unwrap_or("");
                    line_col_to_offset(text, line, line_str.len())
                }
                EditableCaretMotion::DocumentStart => 0,
                EditableCaretMotion::DocumentEnd => text.len(),
                EditableCaretMotion::Up => {
                    let (line, col) = offset_to_line_col(text, current_offset);
                    if line <= 1 {
                        0
                    } else {
                        line_col_to_offset(text, line - 1, col)
                    }
                }
                EditableCaretMotion::Down => {
                    let (line, col) = offset_to_line_col(text, current_offset);
                    let total_lines = text.split('\n').count().max(1);
                    if line >= total_lines {
                        text.len()
                    } else {
                        line_col_to_offset(text, line + 1, col)
                    }
                }
            };
            offset_to_line_col(text, next_offset)
        }) else {
            return;
        };
        if let Some(ed) = self.editable.as_mut() {
            ed.marked_range = None;
        }
        self.set_editable_caret_at(side, next_line, next_col, extend_selection, cx);
        self.ensure_editable_caret_visible(cx);
    }

    /// Copies the `change_block_ix`-th change block from `from_side` onto the
    /// opposite side, recording an undo snapshot on the destination side.
    pub fn editable_copy_hunk(
        &mut self,
        change_block_ix: usize,
        from_side: DiffSide,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((next_left, next_right, dest_side)) = self.editable.as_ref().and_then(|ed| {
            let (l, r) = copy_hunk_between_texts(
                &ed.left_text,
                &ed.right_text,
                ed.ignore_whitespace,
                change_block_ix,
                from_side,
            )?;
            let dest_side = match from_side {
                DiffSide::Original => DiffSide::Modified,
                DiffSide::Modified => DiffSide::Original,
            };
            Some((l, r, dest_side))
        }) else {
            return false;
        };
        if let Some(ed) = self.editable.as_mut() {
            ed.push_undo(dest_side, 0);
            ed.left_text = next_left;
            ed.right_text = next_right;
            ed.active_side = dest_side;
            ed.marked_range = None;
        }
        self.rebuild_editable_document(true, cx);
        self.focus_editable_side(dest_side, Some(1), Some(0), cx);
        true
    }
}

impl EntityInputHandler for NativeDiffState {
    fn accepts_text_input(&self, _window: &mut Window, _cx: &mut Context<Self>) -> bool {
        self.editable.is_some()
    }

    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let ed = self.editable.as_ref()?;
        let side = self.active_editable_side();
        let text = ed.side_text(side);
        let lo = utf16_to_byte(text, range_utf16.start);
        let hi = utf16_to_byte(text, range_utf16.end).max(lo);
        *adjusted_range = Some(byte_to_utf16(text, lo)..byte_to_utf16(text, hi));
        Some(text[lo..hi].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let ed = self.editable.as_ref()?;
        let (side, range, reversed) = self.active_selection_byte_range()?;
        let text = ed.side_text(side);
        Some(UTF16Selection {
            range: byte_to_utf16(text, range.start)..byte_to_utf16(text, range.end),
            reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        let ed = self.editable.as_ref()?;
        let marked = ed.marked_range.as_ref()?;
        let text = ed.side_text(ed.active_side);
        Some(byte_to_utf16(text, marked.start)..byte_to_utf16(text, marked.end))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        if let Some(ed) = self.editable.as_mut() {
            ed.marked_range = None;
        }
    }

    fn paste(&mut self, item: ClipboardItem, _window: &mut Window, cx: &mut Context<Self>) {
        if self.editable.is_none() {
            return;
        }
        if let Some(text) = item.text() {
            self.editable_insert_text(&text, cx);
        }
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((side, active_range, _)) = self.active_selection_byte_range() else {
            return;
        };
        let byte_range = if let Some(r16) = range_utf16 {
            let Some(ed) = self.editable.as_ref() else {
                return;
            };
            let buf = ed.side_text(side);
            let lo = utf16_to_byte(buf, r16.start);
            let hi = utf16_to_byte(buf, r16.end).max(lo);
            lo..hi
        } else if let Some(marked) = self.editable.as_ref().and_then(|e| e.marked_range.clone()) {
            marked
        } else {
            active_range
        };
        self.replace_range_internal(side, byte_range, text, true, None, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((side, active_range, _)) = self.active_selection_byte_range() else {
            return;
        };
        let byte_range = if let Some(r16) = range_utf16 {
            let Some(ed) = self.editable.as_ref() else {
                return;
            };
            let buf = ed.side_text(side);
            let lo = utf16_to_byte(buf, r16.start);
            let hi = utf16_to_byte(buf, r16.end).max(lo);
            lo..hi
        } else if let Some(marked) = self.editable.as_ref().and_then(|e| e.marked_range.clone()) {
            marked
        } else {
            active_range
        };
        let normalized = normalize_line_endings(new_text);
        let lo = byte_range.start;
        let marked = (!normalized.is_empty()).then_some(lo..(lo + normalized.len()));
        self.replace_range_internal(side, byte_range, &normalized, false, marked, cx);

        if let Some(sel16) = new_selected_range_utf16
            && let Some(ed) = self.editable.as_ref()
        {
            let buf = ed.side_text(side);
            let rel_end = utf16_to_byte(&normalized, sel16.end);
            let (line, col) = offset_to_line_col(buf, lo + rel_end);
            self.set_editable_caret_at(side, line, col, false, cx);
        }
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let row_h = self.estimated_row_height.max(px(20.0));
        let top_y = self
            .cursor
            .as_ref()
            .and_then(|c| self.projected.row_for_line(c))
            .and_then(|row_ix| self.list_state.bounds_for_item(row_ix))
            .map(|b| b.top())
            .unwrap_or(element_bounds.top() + px(8.0));
        let left_x = match self.active_editable_side() {
            DiffSide::Original => element_bounds.left() + px(60.0),
            DiffSide::Modified => {
                element_bounds.left() + element_bounds.size.width * self.split_ratio + px(60.0)
            }
        };
        Some(Bounds::new(point(left_x, top_y), size(px(1.0), row_h)))
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let ed = self.editable.as_ref()?;
        let side = self.active_editable_side();
        Some(ed.side_text(side).encode_utf16().count())
    }
}

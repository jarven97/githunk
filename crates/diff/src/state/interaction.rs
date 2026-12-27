use std::ops::Range;

use crate::document::{DiffFileStatus, DiffSelection, DiffTextAnchor, word_range};
use crate::types::{DiffLinePosition, DiffLineRange, DiffMode, DiffSide};
use gpui_kit::{Context, ListOffset, Pixels, px};

use super::{NativeDiffEvent, NativeDiffState, TextDragMode, sanitize_split_ratio};

impl NativeDiffState {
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
        self.h_scroll.reset();
        self.reproject_preserving_scroll(false);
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
        if !self.can_show_caret() {
            self.caret_blink.stop(cx);
        } else if self.window_active_override {
            self.caret_blink.touch_or_pause(cx);
        }
        cx.emit(NativeDiffEvent::SelectionChanged(range));
        cx.notify();
    }

    pub fn set_selection(&mut self, selection: Option<DiffSelection>, cx: &mut Context<Self>) {
        if self.selection == selection {
            return;
        }
        let range = selection.as_ref().map(DiffSelection::line_range);
        self.selection = selection;
        if !self.can_show_caret() {
            self.caret_blink.stop(cx);
        } else if self.window_active_override {
            self.caret_blink.touch_or_pause(cx);
        }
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
        self.caret_blink.stop(cx);
        cx.notify();
    }

    /// Starts a gutter drag anchored at `start` and extended immediately to `end`
    /// (used for `Shift + Click` on the floating `+` icon).
    pub fn begin_gutter_drag_range(
        &mut self,
        start: DiffLinePosition,
        end: DiffLinePosition,
        cx: &mut Context<Self>,
    ) {
        if start.path() != end.path() || start.side() != end.side() {
            self.begin_gutter_drag(end, cx);
            return;
        }
        self.gutter_drag = Some((start.clone(), end.clone()));
        let range = DiffLineRange::new(start.path(), start.side(), start.line(), end.line());
        self.selection = Some(DiffSelection::Lines(range));
        self.caret_blink.stop(cx);
        cx.notify();
    }

    /// Cancels an active gutter drag (for example when pressing Escape).
    pub fn cancel_gutter_drag(&mut self, cx: &mut Context<Self>) -> bool {
        if self.gutter_drag.take().is_some() {
            self.selection = None;
            cx.notify();
            true
        } else {
            false
        }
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
        self.caret_blink.stop(cx);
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

    pub fn begin_text_drag(&mut self, anchor: DiffTextAnchor, shift: bool, cx: &mut Context<Self>) {
        if shift {
            let prev_anchor = match self.selection.as_ref() {
                Some(DiffSelection::Text { anchor: a, .. })
                    if a.path == anchor.path && a.side == anchor.side =>
                {
                    a.clone()
                }
                _ => self
                    .text_caret
                    .as_ref()
                    .filter(|c| c.path == anchor.path && c.side == anchor.side)
                    .cloned()
                    .unwrap_or_else(|| anchor.clone()),
            };
            self.text_caret = Some(anchor.clone());
            self.text_drag = Some(TextDragMode::Char(prev_anchor.clone()));
            self.selection = Some(DiffSelection::text(prev_anchor, anchor));
            if self.can_show_caret() && self.window_active_override {
                self.caret_blink.touch_or_pause(cx);
            } else {
                self.caret_blink.stop(cx);
            }
            cx.emit(NativeDiffEvent::SelectionChanged(self.selected_lines()));
            cx.notify();
            return;
        }
        self.text_caret = Some(anchor.clone());
        self.text_drag = Some(TextDragMode::Char(anchor.clone()));
        self.selection = Some(DiffSelection::text(anchor.clone(), anchor));
        if self.window_active_override {
            self.caret_blink.touch_or_pause(cx);
        }
        cx.notify();
    }

    pub fn begin_word_drag(
        &mut self,
        path: String,
        side: DiffSide,
        line: usize,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) {
        let start = DiffTextAnchor {
            path: path.clone(),
            side,
            line,
            byte_offset: range.start,
        };
        let end = DiffTextAnchor {
            path: path.clone(),
            side,
            line,
            byte_offset: range.end,
        };
        self.text_caret = Some(end.clone());
        self.selection = Some(DiffSelection::text(start, end));
        self.text_drag = Some(TextDragMode::Word {
            path,
            side,
            line,
            range,
        });
        self.caret_blink.stop(cx);
        cx.emit(NativeDiffEvent::SelectionChanged(self.selected_lines()));
        cx.notify();
    }

    pub fn begin_line_text_drag(
        &mut self,
        path: String,
        side: DiffSide,
        line: usize,
        line_len: usize,
        cx: &mut Context<Self>,
    ) {
        let start = DiffTextAnchor {
            path: path.clone(),
            side,
            line,
            byte_offset: 0,
        };
        let end = DiffTextAnchor {
            path: path.clone(),
            side,
            line,
            byte_offset: line_len,
        };
        self.text_caret = Some(end.clone());
        self.selection = Some(DiffSelection::text(start, end));
        self.text_drag = Some(TextDragMode::Line { path, side, line });
        self.caret_blink.stop(cx);
        cx.emit(NativeDiffEvent::SelectionChanged(self.selected_lines()));
        cx.notify();
    }

    pub fn update_text_drag(
        &mut self,
        focus: DiffTextAnchor,
        line_text: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(mode) = self.text_drag.clone() else {
            return;
        };
        let (next, caret) = match mode {
            TextDragMode::Char(anchor) => {
                let c = DiffTextAnchor {
                    path: anchor.path.clone(),
                    side: anchor.side,
                    line: focus.line,
                    byte_offset: focus.byte_offset,
                };
                (DiffSelection::text(anchor, focus), c)
            }
            TextDragMode::Word {
                path,
                side,
                line,
                range,
            } => {
                let wr = word_range(line_text, focus.byte_offset)
                    .unwrap_or(focus.byte_offset..focus.byte_offset);
                let orig_start = (line, range.start);
                let orig_end = (line, range.end);
                let cur_start = (focus.line, wr.start);
                let cur_end = (focus.line, wr.end);
                let (a, f) = if cur_start < orig_start {
                    (orig_end, cur_start)
                } else {
                    (orig_start, cur_end.max(orig_end))
                };
                let anchor = DiffTextAnchor {
                    path: path.clone(),
                    side,
                    line: a.0,
                    byte_offset: a.1,
                };
                let foc = DiffTextAnchor {
                    path,
                    side,
                    line: f.0,
                    byte_offset: f.1,
                };
                (DiffSelection::text(anchor, foc.clone()), foc)
            }
            TextDragMode::Line { path, side, line } => {
                let (a_line, a_off, f_line, f_off) = if focus.line < line {
                    let orig_len = self
                        .document
                        .file(&path)
                        .and_then(|f| f.line_text(side, line))
                        .map_or(0, str::len);
                    (line, orig_len, focus.line, 0)
                } else {
                    (line, 0, focus.line, line_text.len())
                };
                let anchor = DiffTextAnchor {
                    path: path.clone(),
                    side,
                    line: a_line,
                    byte_offset: a_off,
                };
                let foc = DiffTextAnchor {
                    path,
                    side,
                    line: f_line,
                    byte_offset: f_off,
                };
                (DiffSelection::text(anchor, foc.clone()), foc)
            }
        };
        if self.selection.as_ref() != Some(&next) || self.text_caret.as_ref() != Some(&caret) {
            self.selection = Some(next);
            self.text_caret = Some(caret);
            if self.can_show_caret() && self.window_active_override {
                self.caret_blink.touch_or_pause(cx);
            } else {
                self.caret_blink.stop(cx);
            }
            cx.notify();
        }
    }

    pub fn finish_text_drag(&mut self, cx: &mut Context<Self>) {
        if self.text_drag.take().is_some() {
            let range = self.selection.as_ref().map(DiffSelection::line_range);
            cx.emit(NativeDiffEvent::SelectionChanged(range));
            cx.notify();
        }
    }

    pub fn select_all_active_side(&mut self, cx: &mut Context<Self>) {
        let target = self
            .text_caret
            .as_ref()
            .map(|c| (c.path.clone(), c.side))
            .or_else(|| {
                self.cursor
                    .as_ref()
                    .map(|c| (c.path().to_owned(), c.side()))
            })
            .or_else(|| {
                self.selection
                    .as_ref()
                    .map(|s| (s.path().to_owned(), s.side()))
            })
            .or_else(|| {
                self.document.files().first().map(|f| {
                    let side = if f.status == crate::document::DiffFileStatus::Deleted {
                        DiffSide::Original
                    } else {
                        DiffSide::Modified
                    };
                    (f.path.clone(), side)
                })
            });
        let Some((path, side)) = target else {
            return;
        };
        let Some(file) = self.document.file(&path) else {
            return;
        };
        let lines = file.side_source_lines(side);
        let (Some((first, _)), Some((last, _))) = (lines.first(), lines.last()) else {
            return;
        };
        let range = DiffLineRange::new(path, side, *first, *last);
        self.selection = Some(DiffSelection::Lines(range.clone()));
        self.caret_blink.stop(cx);
        cx.emit(NativeDiffEvent::SelectionChanged(Some(range)));
        cx.notify();
    }

    pub fn scroll_horizontal_by(&mut self, delta_x: Pixels, max_x: Pixels, cx: &mut Context<Self>) {
        if !self
            .h_scroll
            .set_scroll_x(self.h_scroll.scroll_x() + delta_x, max_x)
        {
            return;
        }
        cx.emit(NativeDiffEvent::Scrolled);
        cx.notify();
    }

    pub fn set_horizontal_scroll(&mut self, x: Pixels, max_x: Pixels, cx: &mut Context<Self>) {
        if !self.h_scroll.set_scroll_x(x, max_x) {
            return;
        }
        cx.emit(NativeDiffEvent::Scrolled);
        cx.notify();
    }

    fn prepare_row_for_line(&mut self, pos: &DiffLinePosition) -> Option<(usize, bool)> {
        if !self.has_line(pos) {
            return None;
        }
        let mut reprojected = false;
        let path_owned = pos.path().to_owned();
        if let Some(file) = self
            .document
            .files_mut()
            .iter_mut()
            .find(|f| f.path == path_owned)
            && file.collapsed
        {
            file.collapsed = false;
            reprojected = true;
        }
        if reprojected {
            self.reproject_preserving_scroll(false);
        }
        if self.projected.row_for_line(pos).is_none() {
            let ctx_lines = if self.all_unchanged_expanded {
                None
            } else {
                self.context_lines
            };
            let min_collapsed = self.min_collapsed_lines;
            if let Some(file) = self
                .document
                .files_mut()
                .iter_mut()
                .find(|f| f.path == path_owned)
                && file.expand_for_line(pos, ctx_lines, min_collapsed)
            {
                self.reproject_preserving_scroll(false);
                reprojected = true;
            }
        }
        self.projected
            .row_for_line(pos)
            .map(|row_ix| (row_ix, reprojected))
    }

    fn is_row_visible_in_viewport(&self, row_ix: usize) -> bool {
        let viewport = self.list_state.viewport_bounds();
        if viewport.size.height <= px(0.0) {
            return false;
        }
        let Some(item_bounds) = self.list_state.bounds_for_item(row_ix) else {
            return false;
        };
        let sticky_inset = if self.sticky_file().is_some() {
            crate::viewport::FILE_HEADER_ROW_HEIGHT
        } else {
            px(0.0)
        };
        let visible_top = viewport.top() + sticky_inset;
        let visible_bottom = viewport.bottom();
        item_bounds.top() >= visible_top - px(0.5)
            && item_bounds.bottom() <= visible_bottom + px(0.5)
    }

    pub fn is_line_visible(&self, pos: &DiffLinePosition) -> bool {
        self.projected
            .row_for_line(pos)
            .is_some_and(|row_ix| self.is_row_visible_in_viewport(row_ix))
    }

    pub fn scroll_to_line_if_needed(
        &mut self,
        pos: DiffLinePosition,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((row_ix, reprojected)) = self.prepare_row_for_line(&pos) else {
            return false;
        };
        if !reprojected && self.is_row_visible_in_viewport(row_ix) {
            self.cursor = Some(pos);
            cx.notify();
            return true;
        }
        let viewport = self.list_state.viewport_bounds();
        let desired_above = if viewport.size.height > px(0.0) && self.estimated_row_height > px(0.0)
        {
            ((f32::from(viewport.size.height) / f32::from(self.estimated_row_height)) * 0.35)
                .floor() as usize
        } else {
            0
        };
        let mut target_row = row_ix;
        let min_row = row_ix.saturating_sub(desired_above);
        while target_row > min_row {
            let prev = target_row - 1;
            if matches!(
                self.projected.rows.get(prev).map(|r| &r.kind),
                Some(crate::document::DisplayRowKind::InlineWidget { .. })
            ) {
                break;
            }
            target_row = prev;
        }
        if target_row == row_ix
            && self.sticky_header
            && self.show_file_headers
            && self.document.files().len() > 1
            && self
                .projected
                .sticky_file_for_row(row_ix)
                .is_some_and(|(hdr_ix, _)| row_ix > hdr_ix)
        {
            target_row = row_ix.saturating_sub(1);
        }
        self.cursor = Some(pos);
        self.list_state.scroll_to(ListOffset {
            item_ix: target_row,
            offset_in_item: px(0.0),
        });
        self.last_sticky_path = self.sticky_file().map(|(_, p)| p);
        cx.emit(NativeDiffEvent::Scrolled);
        cx.notify();
        true
    }

    pub fn scroll_to_line(&mut self, pos: DiffLinePosition, cx: &mut Context<Self>) -> bool {
        let Some((row_ix, _)) = self.prepare_row_for_line(&pos) else {
            return false;
        };
        let target_row = if self.sticky_header
            && self.show_file_headers
            && self.document.files().len() > 1
            && self
                .projected
                .sticky_file_for_row(row_ix)
                .is_some_and(|(hdr_ix, _)| row_ix > hdr_ix)
        {
            row_ix.saturating_sub(1)
        } else {
            row_ix
        };
        self.cursor = Some(pos);
        self.list_state.scroll_to(ListOffset {
            item_ix: target_row,
            offset_in_item: px(0.0),
        });
        self.last_sticky_path = self.sticky_file().map(|(_, p)| p);
        cx.emit(NativeDiffEvent::Scrolled);
        cx.notify();
        true
    }

    pub fn scroll_to_file(&mut self, path: &str, cx: &mut Context<Self>) -> bool {
        let normalized = path.contains('\\').then(|| path.replace('\\', "/"));
        let Some((row_ix, _)) = self
            .projected
            .file_header_rows
            .iter()
            .find(|(_, p)| p == path || normalized.as_deref().is_some_and(|norm| p == norm))
        else {
            return false;
        };
        self.list_state.scroll_to(ListOffset {
            item_ix: *row_ix,
            offset_in_item: px(0.0),
        });
        self.last_sticky_path = self.sticky_file().map(|(_, p)| p);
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

    pub fn set_cursor_silent(&mut self, pos: DiffLinePosition) {
        self.cursor = Some(pos);
    }

    pub fn step_cursor(
        &mut self,
        delta: isize,
        cx: &mut Context<Self>,
    ) -> Option<DiffLinePosition> {
        let files = self.document.files();
        if files.is_empty() {
            return None;
        }
        let current = self.cursor.as_ref();
        let file = current
            .and_then(|pos| files.iter().find(|f| f.path == pos.path()))
            .unwrap_or(&files[0]);
        let path = file.path.as_str();
        let single_column = matches!(
            file.status,
            DiffFileStatus::Unchanged | DiffFileStatus::Conflicted
        );
        let ordered: Vec<DiffLinePosition> = if self.mode == DiffMode::Split && !single_column {
            let target_side = current.map(DiffLinePosition::side).unwrap_or_else(|| {
                if !file.side_source_lines(DiffSide::Modified).is_empty() {
                    DiffSide::Modified
                } else {
                    DiffSide::Original
                }
            });
            file.side_source_lines(target_side)
                .into_iter()
                .map(|(line_no, _)| DiffLinePosition::new(path, target_side, line_no))
                .collect()
        } else {
            file.source_lines()
                .into_iter()
                .map(|(pos, _)| pos)
                .collect()
        };
        if ordered.is_empty() {
            return None;
        }
        let current_ix = current.filter(|pos| pos.path() == path).and_then(|pos| {
            ordered.iter().position(|c| c == pos).or_else(|| {
                if self.mode != DiffMode::Split && pos.side() == DiffSide::Original {
                    file.hunks
                        .iter()
                        .flat_map(|h| &h.lines)
                        .find_map(|line| {
                            (line.old_line == Some(pos.line()))
                                .then_some(line.new_line)
                                .flatten()
                        })
                        .and_then(|new_no| {
                            ordered
                                .iter()
                                .position(|c| c.side() == DiffSide::Modified && c.line() == new_no)
                        })
                } else {
                    None
                }
            })
        });
        let next_ix = match current_ix {
            Some(ix) => ix.saturating_add_signed(delta).min(ordered.len() - 1),
            None if delta >= 0 => 0,
            None => ordered.len() - 1,
        };
        let next_pos = ordered[next_ix].clone();
        self.cursor = Some(next_pos.clone());
        self.set_selected_lines(None, cx);
        self.scroll_to_line(next_pos.clone(), cx);
        Some(next_pos)
    }
}

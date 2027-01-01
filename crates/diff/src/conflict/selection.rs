use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, ClipboardItem, KeyDownEvent, SharedString, Window};

use githunk_util::text::clamp_char_boundary;

use super::{ConflictCaretState, ConflictSide, ConflictViewMode, InlineDisplayRow, SideDisplayRow};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConflictSelectionPane {
    Current,
    Incoming,
    Inline,
}

impl ConflictSelectionPane {
    const fn index(self) -> usize {
        match self {
            Self::Current => 0,
            Self::Incoming => 1,
            Self::Inline => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ConflictTextAnchor {
    pub(crate) pane: ConflictSelectionPane,
    pub(crate) row_ix: usize,
    pub(crate) byte_offset: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConflictDragMode {
    Char,
    Word {
        anchor_start: usize,
        anchor_end: usize,
    },
    Line,
}

struct PaneRowCache {
    key: (u64, usize, usize),
    rows: Vec<Option<(ConflictSide, usize, SharedString)>>,
}

#[derive(Default)]
pub(crate) struct ConflictSelectionState {
    model_id: u64,
    anchor: Option<ConflictTextAnchor>,
    focus: Option<ConflictTextAnchor>,
    dragging: Option<ConflictDragMode>,
    panes: [Option<PaneRowCache>; 3],
}

impl ConflictSelectionState {
    fn reset_if_model_changed(&mut self, model_id: u64) {
        if self.model_id != model_id {
            self.model_id = model_id;
            self.anchor = None;
            self.focus = None;
            self.dragging = None;
            self.panes = [None, None, None];
        }
    }

    pub(super) fn sync_side_rows(
        &mut self,
        side: ConflictSide,
        model_id: u64,
        rows: &Arc<Vec<SideDisplayRow>>,
    ) {
        self.reset_if_model_changed(model_id);
        let pane = match side {
            ConflictSide::Current => ConflictSelectionPane::Current,
            ConflictSide::Incoming => ConflictSelectionPane::Incoming,
        };
        let key = (model_id, Arc::as_ptr(rows) as usize, rows.len());
        if self.panes[pane.index()]
            .as_ref()
            .is_some_and(|c| c.key == key)
        {
            return;
        }
        let mapped = rows
            .iter()
            .map(|row| match row {
                SideDisplayRow::CommonLine { line_no, text, .. }
                | SideDisplayRow::HunkLine { line_no, text, .. }
                | SideDisplayRow::BaseLine { line_no, text, .. } => {
                    Some((side, *line_no, text.clone()))
                }
                _ => None,
            })
            .collect();
        self.panes[pane.index()] = Some(PaneRowCache { key, rows: mapped });
    }

    pub(super) fn sync_inline_rows(&mut self, model_id: u64, rows: &Arc<Vec<InlineDisplayRow>>) {
        self.reset_if_model_changed(model_id);
        let pane = ConflictSelectionPane::Inline;
        let key = (model_id, Arc::as_ptr(rows) as usize, rows.len());
        if self.panes[pane.index()]
            .as_ref()
            .is_some_and(|c| c.key == key)
        {
            return;
        }
        let mapped = rows
            .iter()
            .map(|row| match row {
                InlineDisplayRow::CommonLine { line_no, text, .. } => {
                    Some((ConflictSide::Current, *line_no, text.clone()))
                }
                InlineDisplayRow::CurrentLine { line_no, text, .. } => {
                    Some((ConflictSide::Current, *line_no, text.clone()))
                }
                InlineDisplayRow::IncomingLine { line_no, text, .. } => {
                    Some((ConflictSide::Incoming, *line_no, text.clone()))
                }
                InlineDisplayRow::ResolvedLine {
                    side,
                    line_no,
                    text,
                    ..
                } => Some((*side, *line_no, text.clone())),
                InlineDisplayRow::BaseLine { line_no, text, .. } => {
                    Some((ConflictSide::Current, *line_no, text.clone()))
                }
                _ => None,
            })
            .collect();
        self.panes[pane.index()] = Some(PaneRowCache { key, rows: mapped });
    }

    pub(crate) fn begin_char_drag(
        &mut self,
        pane: ConflictSelectionPane,
        row_ix: usize,
        byte_offset: usize,
        shift: bool,
    ) {
        let next = ConflictTextAnchor {
            pane,
            row_ix,
            byte_offset,
        };
        if shift && self.anchor.is_some_and(|a| a.pane == pane) {
            self.focus = Some(next);
        } else {
            self.anchor = Some(next);
            self.focus = Some(next);
        }
        self.dragging = Some(ConflictDragMode::Char);
    }

    pub(crate) fn begin_word_drag(
        &mut self,
        pane: ConflictSelectionPane,
        row_ix: usize,
        range: Range<usize>,
    ) {
        self.anchor = Some(ConflictTextAnchor {
            pane,
            row_ix,
            byte_offset: range.start,
        });
        self.focus = Some(ConflictTextAnchor {
            pane,
            row_ix,
            byte_offset: range.end,
        });
        self.dragging = Some(ConflictDragMode::Word {
            anchor_start: range.start,
            anchor_end: range.end,
        });
    }

    pub(crate) fn begin_line_drag(
        &mut self,
        pane: ConflictSelectionPane,
        row_ix: usize,
        line_len: usize,
    ) {
        self.anchor = Some(ConflictTextAnchor {
            pane,
            row_ix,
            byte_offset: 0,
        });
        self.focus = Some(ConflictTextAnchor {
            pane,
            row_ix,
            byte_offset: line_len,
        });
        self.dragging = Some(ConflictDragMode::Line);
    }

    pub(crate) fn update_drag(
        &mut self,
        pane: ConflictSelectionPane,
        row_ix: usize,
        byte_offset: usize,
        line_text: &str,
    ) -> bool {
        let (Some(mode), Some(anchor)) = (self.dragging, self.anchor) else {
            return false;
        };
        if anchor.pane != pane {
            return false;
        }
        let prev_anchor = self.anchor;
        let prev_focus = self.focus;
        let clamped = clamp_char_boundary(line_text, byte_offset);
        match mode {
            ConflictDragMode::Char => {
                self.focus = Some(ConflictTextAnchor {
                    pane,
                    row_ix,
                    byte_offset: clamped,
                });
            }
            ConflictDragMode::Word {
                anchor_start,
                anchor_end,
            } => {
                let wr =
                    crate::document::word_range(line_text, clamped).unwrap_or(clamped..clamped);
                let forward = (row_ix, clamped) >= (anchor.row_ix, anchor_start);
                if forward {
                    self.anchor = Some(ConflictTextAnchor {
                        pane,
                        row_ix: anchor.row_ix,
                        byte_offset: anchor_start,
                    });
                    self.focus = Some(ConflictTextAnchor {
                        pane,
                        row_ix,
                        byte_offset: if row_ix == anchor.row_ix {
                            wr.end.max(anchor_end)
                        } else {
                            wr.end
                        },
                    });
                } else {
                    self.anchor = Some(ConflictTextAnchor {
                        pane,
                        row_ix: anchor.row_ix,
                        byte_offset: anchor_end,
                    });
                    self.focus = Some(ConflictTextAnchor {
                        pane,
                        row_ix,
                        byte_offset: wr.start,
                    });
                }
            }
            ConflictDragMode::Line => {
                if row_ix >= anchor.row_ix {
                    self.anchor = Some(ConflictTextAnchor {
                        pane,
                        row_ix: anchor.row_ix,
                        byte_offset: 0,
                    });
                    self.focus = Some(ConflictTextAnchor {
                        pane,
                        row_ix,
                        byte_offset: line_text.len(),
                    });
                } else {
                    let anchor_len = self.panes[pane.index()]
                        .as_ref()
                        .and_then(|c| c.rows.get(anchor.row_ix))
                        .and_then(|opt| opt.as_ref())
                        .map(|(_, _, t)| t.len())
                        .unwrap_or(anchor.byte_offset);
                    self.anchor = Some(ConflictTextAnchor {
                        pane,
                        row_ix: anchor.row_ix,
                        byte_offset: anchor_len,
                    });
                    self.focus = Some(ConflictTextAnchor {
                        pane,
                        row_ix,
                        byte_offset: 0,
                    });
                }
            }
        }
        self.anchor != prev_anchor || self.focus != prev_focus
    }

    pub(crate) fn finish_drag(&mut self) {
        self.dragging = None;
    }

    pub(crate) fn is_dragging(&self) -> bool {
        self.dragging.is_some()
    }

    pub(crate) fn clear_if_non_empty(&mut self) -> bool {
        let had = self.anchor.is_some() || self.focus.is_some() || self.dragging.is_some();
        self.anchor = None;
        self.focus = None;
        self.dragging = None;
        had
    }

    pub(crate) fn active_pane(&self) -> Option<ConflictSelectionPane> {
        self.anchor.map(|a| a.pane)
    }

    pub(crate) fn select_all(&mut self, pane: ConflictSelectionPane) -> bool {
        let Some(cache) = self.panes[pane.index()].as_ref() else {
            return false;
        };
        let first = cache.rows.iter().position(Option::is_some);
        let last = cache.rows.iter().rposition(Option::is_some);
        let (Some(start_ix), Some(end_ix)) = (first, last) else {
            return false;
        };
        let end_len = cache.rows[end_ix]
            .as_ref()
            .map(|(_, _, t)| t.len())
            .unwrap_or(0);
        let next_anchor = Some(ConflictTextAnchor {
            pane,
            row_ix: start_ix,
            byte_offset: 0,
        });
        let next_focus = Some(ConflictTextAnchor {
            pane,
            row_ix: end_ix,
            byte_offset: end_len,
        });
        let changed = self.anchor != next_anchor || self.focus != next_focus;
        self.anchor = next_anchor;
        self.focus = next_focus;
        self.dragging = None;
        changed
    }

    fn ordered_range(
        &self,
    ) -> Option<(
        ConflictSelectionPane,
        ConflictTextAnchor,
        ConflictTextAnchor,
    )> {
        let (a, f) = (self.anchor?, self.focus?);
        if a.pane != f.pane {
            return None;
        }
        let a_pos = (a.row_ix, a.byte_offset);
        let f_pos = (f.row_ix, f.byte_offset);
        if a_pos == f_pos {
            return None;
        }
        if a_pos <= f_pos {
            Some((a.pane, a, f))
        } else {
            Some((a.pane, f, a))
        }
    }

    pub(crate) fn selected_byte_range_for_row(
        &self,
        pane: ConflictSelectionPane,
        row_ix: usize,
        text_len: usize,
    ) -> Option<Range<usize>> {
        let (sel_pane, start_anchor, end_anchor) = self.ordered_range()?;
        let (start_row, start_off) = (start_anchor.row_ix, start_anchor.byte_offset);
        let (end_row, end_off) = (end_anchor.row_ix, end_anchor.byte_offset);
        if sel_pane != pane || row_ix < start_row || row_ix > end_row {
            return None;
        }
        let start = if row_ix == start_row {
            start_off.min(text_len)
        } else {
            0
        };
        let end = if row_ix == end_row {
            end_off.min(text_len)
        } else {
            text_len
        };
        (start < end).then_some(start..end)
    }

    pub(crate) fn selected_text(&self) -> String {
        let Some((pane, start_anchor, end_anchor)) = self.ordered_range() else {
            return String::new();
        };
        let (start_row, start_off) = (start_anchor.row_ix, start_anchor.byte_offset);
        let (end_row, end_off) = (end_anchor.row_ix, end_anchor.byte_offset);
        let Some(cache) = self.panes[pane.index()].as_ref() else {
            return String::new();
        };
        let mut parts = Vec::new();
        let last = end_row.min(cache.rows.len().saturating_sub(1));
        for row_ix in start_row..=last {
            let Some((_, _, text)) = cache.rows.get(row_ix).and_then(Option::as_ref) else {
                continue;
            };
            let s = text.as_str();
            let start = if row_ix == start_row {
                clamp_char_boundary(s, start_off)
            } else {
                0
            };
            let end = if row_ix == end_row {
                clamp_char_boundary(s, end_off)
            } else {
                s.len()
            };
            if start <= end {
                parts.push(&s[start..end]);
            }
        }
        parts.join("\n")
    }

    pub(crate) fn contains_line(&self, side: ConflictSide, line_no: usize) -> bool {
        let Some((pane, start_anchor, end_anchor)) = self.ordered_range() else {
            return false;
        };
        let (start_row, end_row) = (start_anchor.row_ix, end_anchor.row_ix);
        let Some(cache) = self.panes[pane.index()].as_ref() else {
            return false;
        };
        let last = end_row.min(cache.rows.len().saturating_sub(1));
        (start_row..=last).any(|ix| {
            cache
                .rows
                .get(ix)
                .and_then(Option::as_ref)
                .is_some_and(|(s, ln, _)| *s == side && *ln == line_no)
        })
    }
}

pub(super) struct ConflictKeyDownCtx<'a> {
    pub(super) focus_handle: Option<&'a gpui_kit::FocusHandle>,
    pub(super) mode: ConflictViewMode,
    pub(super) cursor: Option<(ConflictSide, usize)>,
    pub(super) caret: &'a Rc<RefCell<ConflictCaretState>>,
    pub(super) selection: &'a Rc<RefCell<ConflictSelectionState>>,
    pub(super) on_redraw: Option<&'a crate::RedrawCallback>,
}

pub(super) fn handle_conflict_workspace_key_down(
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut App,
    ctx: ConflictKeyDownCtx<'_>,
) {
    let ConflictKeyDownCtx {
        focus_handle,
        mode,
        cursor,
        caret,
        selection,
        on_redraw,
    } = ctx;
    if !focus_handle.is_none_or(|fh| fh.is_focused(window)) {
        return;
    }
    let mods = event.keystroke.modifiers;
    let key = event.keystroke.key.as_str();
    let primary = (mods.platform || mods.control) && !mods.alt;

    if primary && key.eq_ignore_ascii_case("c") {
        let text = selection.borrow().selected_text();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            cx.stop_propagation();
        }
        return;
    }
    if primary && key.eq_ignore_ascii_case("a") {
        let pane = match mode {
            ConflictViewMode::Inline => ConflictSelectionPane::Inline,
            ConflictViewMode::TwoPlusOne | ConflictViewMode::ThreeColumn => selection
                .borrow()
                .active_pane()
                .filter(|p| *p != ConflictSelectionPane::Inline)
                .or_else(|| {
                    caret.borrow().position().map(|(s, _, _)| match s {
                        ConflictSide::Current => ConflictSelectionPane::Current,
                        ConflictSide::Incoming => ConflictSelectionPane::Incoming,
                    })
                })
                .or_else(|| {
                    cursor.map(|(s, _)| match s {
                        ConflictSide::Current => ConflictSelectionPane::Current,
                        ConflictSide::Incoming => ConflictSelectionPane::Incoming,
                    })
                })
                .unwrap_or(ConflictSelectionPane::Current),
        };
        if selection.borrow_mut().select_all(pane) {
            if let Some(cb) = on_redraw {
                cb(cx);
            } else {
                window.refresh();
            }
        }
        cx.stop_propagation();
        return;
    }
    if key == "escape" && selection.borrow_mut().clear_if_non_empty() {
        if let Some(cb) = on_redraw {
            cb(cx);
        } else {
            window.refresh();
        }
        cx.stop_propagation();
        return;
    }
    if focus_handle.is_some_and(|fh| fh.is_focused(window))
        && crate::should_swallow_read_only_text_key(&event.keystroke)
    {
        cx.stop_propagation();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_side_rows() -> Arc<Vec<SideDisplayRow>> {
        Arc::new(vec![
            SideDisplayRow::CommonLine {
                line_no: 1,
                text: "let a = 1;".into(),
                byte_range: None,
            },
            SideDisplayRow::HunkHeader {
                hunk_index: 0,
                side_label: "HEAD".into(),
            },
            SideDisplayRow::HunkLine {
                hunk_index: 0,
                line_no: 2,
                text: "let 你好 = 2;".into(),
                byte_range: None,
                changed_from_base: true,
            },
            SideDisplayRow::HunkLine {
                hunk_index: 0,
                line_no: 3,
                text: "let c = 3;".into(),
                byte_range: None,
                changed_from_base: false,
            },
        ])
    }

    #[test]
    fn selection_spans_across_headers_and_handles_backward_drag() {
        let mut sel = ConflictSelectionState::default();
        let rows = sample_side_rows();
        sel.sync_side_rows(ConflictSide::Current, 1, &rows);

        // Forward drag across HunkHeader (row 1 is skipped).
        sel.begin_char_drag(ConflictSelectionPane::Current, 0, 4, false);
        assert!(sel.update_drag(ConflictSelectionPane::Current, 3, 5, "let c = 3;"));
        sel.finish_drag();
        assert_eq!(sel.selected_text(), "a = 1;\nlet 你好 = 2;\nlet c");
        assert!(sel.contains_line(ConflictSide::Current, 1));
        assert!(sel.contains_line(ConflictSide::Current, 2));
        assert!(sel.contains_line(ConflictSide::Current, 3));
        assert!(!sel.contains_line(ConflictSide::Incoming, 2));

        // Backward drag produces identical normalized slice.
        sel.begin_char_drag(ConflictSelectionPane::Current, 3, 5, false);
        sel.update_drag(ConflictSelectionPane::Current, 0, 4, "let a = 1;");
        sel.finish_drag();
        assert_eq!(sel.selected_text(), "a = 1;\nlet 你好 = 2;\nlet c");
    }

    #[test]
    fn word_line_select_all_utf8_clamp_and_model_reset() {
        let mut sel = ConflictSelectionState::default();
        let rows = sample_side_rows();
        sel.sync_side_rows(ConflictSide::Current, 10, &rows);

        // Word drag on row 0 ("a" at 4..5 -> drag to "1" at 8..9).
        sel.begin_word_drag(ConflictSelectionPane::Current, 0, 4..5);
        sel.update_drag(ConflictSelectionPane::Current, 0, 8, "let a = 1;");
        assert_eq!(sel.selected_text(), "a = 1");

        // Triple-click line drag across rows 2..=3.
        sel.begin_line_drag(ConflictSelectionPane::Current, 2, "let 你好 = 2;".len());
        sel.update_drag(ConflictSelectionPane::Current, 3, 1, "let c = 3;");
        assert_eq!(sel.selected_text(), "let 你好 = 2;\nlet c = 3;");

        // UTF-8 mid-codepoint offset clamps cleanly.
        sel.begin_char_drag(ConflictSelectionPane::Current, 2, 5, false);
        sel.update_drag(ConflictSelectionPane::Current, 2, 10, "let 你好 = 2;");
        assert_eq!(sel.selected_text(), "你好");

        // Select all skips non-code HunkHeader.
        assert!(sel.select_all(ConflictSelectionPane::Current));
        assert_eq!(sel.selected_text(), "let a = 1;\nlet 你好 = 2;\nlet c = 3;");

        // Changing model_id automatically resets selection.
        sel.sync_side_rows(ConflictSide::Current, 11, &rows);
        assert!(sel.selected_text().is_empty());
    }
}

use gpui_kit::{
    Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window, point, px, size,
};

use super::*;

/// Converts a UTF-16 code unit offset in `text` to a valid UTF-8 byte index.
fn utf16_offset_to_byte_index(text: &str, utf16_offset: usize) -> usize {
    let mut utf16_count = 0usize;
    for (byte_idx, ch) in text.char_indices() {
        if utf16_count >= utf16_offset {
            return byte_idx;
        }
        utf16_count += ch.len_utf16();
    }
    text.len()
}

/// Replaces an optional UTF-16 subrange within `existing` with `replacement`.
pub(super) fn splice_marked_text(
    existing: Option<&str>,
    range_utf16: Option<std::ops::Range<usize>>,
    replacement: &str,
) -> String {
    let Some(existing) = existing else {
        return replacement.to_owned();
    };
    let Some(range) = range_utf16 else {
        return replacement.to_owned();
    };
    let start = utf16_offset_to_byte_index(existing, range.start);
    let end = utf16_offset_to_byte_index(existing, range.end.max(range.start));
    let mut out = String::with_capacity(existing.len() - (end - start) + replacement.len());
    out.push_str(&existing[..start]);
    out.push_str(replacement);
    out.push_str(&existing[end..]);
    out
}

/// Estimates monospace terminal cell width for IME candidate positioning (2 cells for CJK/fullwidth).
pub(super) fn ime_display_columns(text: &str) -> usize {
    text.chars()
        .map(|ch| {
            let cp = ch as u32;
            let is_wide = matches!(
                cp,
                0x1100..=0x115F
                    | 0x2E80..=0xA4CF
                    | 0xAC00..=0xD7A3
                    | 0xF900..=0xFAFF
                    | 0xFE10..=0xFE19
                    | 0xFE30..=0xFE6F
                    | 0xFF00..=0xFF60
                    | 0xFFE0..=0xFFE6
                    | 0x20000..=0x3FFFD
            );
            if is_wide { 2 } else { 1 }
        })
        .sum()
}

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        range_utf16: std::ops::Range<usize>,
        adjusted_range: &mut Option<std::ops::Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.marked_text.as_deref()?;
        let utf16_len = text.encode_utf16().count();
        let start = range_utf16.start.min(utf16_len);
        let end = range_utf16.end.min(utf16_len).max(start);
        *adjusted_range = Some(start..end);
        let start_byte = utf16_offset_to_byte_index(text, start);
        let end_byte = utf16_offset_to_byte_index(text, end);
        Some(text[start_byte..end_byte].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let utf16_len = self
            .marked_text
            .as_deref()
            .map_or(0, |text| text.encode_utf16().count());
        let range = self
            .marked_selected_range
            .clone()
            .map(|r| {
                let start = r.start.min(utf16_len);
                let end = r.end.min(utf16_len).max(start);
                start..end
            })
            .unwrap_or(utf16_len..utf16_len);
        Some(UTF16Selection {
            range,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<std::ops::Range<usize>> {
        self.marked_text
            .as_deref()
            .filter(|text| !text.is_empty())
            .map(|text| 0..text.encode_utf16().count())
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.marked_selected_range = None;
        if self.marked_text.take().is_some() {
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let committed = splice_marked_text(self.marked_text.as_deref(), range, text);
        self.marked_text = None;
        self.marked_selected_range = None;
        if !committed.is_empty() {
            self.backend.commit_text(&committed, cx);
            self.scroll_to_bottom();
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        new_text: &str,
        new_selected_range: Option<std::ops::Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let updated = splice_marked_text(self.marked_text.as_deref(), range, new_text);
        if updated.is_empty() {
            self.marked_text = None;
            self.marked_selected_range = None;
        } else {
            let utf16_len = updated.encode_utf16().count();
            self.marked_selected_range = Some(
                new_selected_range
                    .map(|r| {
                        let start = r.start.min(utf16_len);
                        let end = r.end.min(utf16_len).max(start);
                        start..end
                    })
                    .unwrap_or(utf16_len..utf16_len),
            );
            self.marked_text = Some(updated);
        }
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: std::ops::Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let cell_size = self.last_cell_size.unwrap_or(size(px(8.0), px(18.0)));
        let (col, row) = self.backend.cursor_viewport_position();

        let (prefix_cols, span_cols) = if let Some(marked) = self.marked_text.as_deref() {
            let start_byte = utf16_offset_to_byte_index(marked, range_utf16.start);
            let end_byte =
                utf16_offset_to_byte_index(marked, range_utf16.end.max(range_utf16.start));
            let prefix = ime_display_columns(&marked[..start_byte]);
            let span = ime_display_columns(&marked[start_byte..end_byte]).max(1);
            (prefix, span)
        } else {
            (0, 1)
        };

        let min_x = element_bounds.left() + px(TERMINAL_PADDING_X);
        let max_x = (element_bounds.right() - px(TERMINAL_PADDING_X) - cell_size.width).max(min_x);
        let raw_x = min_x + cell_size.width * (col + prefix_cols) as f32;
        let x = raw_x.clamp(min_x, max_x);
        let y = element_bounds.top() + px(TERMINAL_PADDING_Y) + cell_size.height * row as f32;
        let width = (cell_size.width * span_cols as f32)
            .min((element_bounds.right() - x).max(cell_size.width));
        Some(Bounds::new(point(x, y), size(width, cell_size.height)))
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

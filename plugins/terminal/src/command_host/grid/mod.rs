//! Pure-Rust ANSI SGR + cell-grid buffer powering [`super::CommandTerminalBackend`].
//!
//! Emits the exact [`TerminalRenderSnapshot`] consumed by `githunk-plugin-terminal`'s
//! shared `TerminalElement` renderer (ANSI 16/256/24-bit colors, bold/dim/italic/
//! underline/strikeout/inverse, wide CJK chars, soft wrapping, scrollback, and
//! mouse text selection).

mod ansi;
use ansi::*;
#[cfg(test)]
mod tests;

use crate::{
    RenderedCell, RenderedCursor, TerminalCursorShape, TerminalRenderSnapshot,
    TerminalUnderlineStyle,
};
use gpui_kit::component::ThemeColor;
use gpui_kit::{Hsla, Rgba};

const MAX_SCROLLBACK_LINES: usize = 2_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutputTone {
    Prompt,
    Stdout,
    Stderr,
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GridColor {
    DefaultFg,
    Accent,
    Danger,
    Muted,
    Ansi16(u8),
    Ansi256(u8),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SgrStyle {
    fg: GridColor,
    bg: Option<GridColor>,
    bold: bool,
    dim: bool,
    italic: bool,
    underline: bool,
    inverse: bool,
    hidden: bool,
    strikeout: bool,
}

impl SgrStyle {
    fn for_tone(tone: OutputTone) -> Self {
        let (fg, bold) = match tone {
            OutputTone::Prompt => (GridColor::Accent, true),
            OutputTone::Stdout => (GridColor::DefaultFg, false),
            OutputTone::Stderr => (GridColor::Danger, false),
            OutputTone::System => (GridColor::Muted, false),
        };
        Self {
            fg,
            bg: None,
            bold,
            dim: false,
            italic: false,
            underline: false,
            inverse: false,
            hidden: false,
            strikeout: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StyledChar {
    c: char,
    style: SgrStyle,
    wide: bool,
}

#[derive(Clone, Debug)]
struct LogicalLine {
    cells: Vec<StyledChar>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct VisualPoint {
    pub(crate) line: usize,
    pub(crate) col: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct VisualSelection {
    start: VisualPoint,
    end: VisualPoint,
}

impl VisualSelection {
    fn normalized(self) -> (VisualPoint, VisualPoint) {
        if self.start <= self.end {
            (self.start, self.end)
        } else {
            (self.end, self.start)
        }
    }

    fn contains(self, line: usize, col: usize) -> bool {
        let (start, end) = self.normalized();
        let pt = VisualPoint { line, col };
        pt >= start && pt <= end
    }
}

pub(crate) struct PromptRenderState<'a> {
    pub(crate) prompt: &'a str,
    pub(crate) prompt_error: bool,
    pub(crate) input: &'a str,
    pub(crate) cursor_chars: usize,
    pub(crate) running_command: Option<&'a str>,
}

pub(crate) struct CommandTerminalGrid {
    lines: Vec<LogicalLine>,
    display_offset: usize,
    selection: Option<VisualSelection>,
    last_cols: usize,
    last_rows: usize,
    last_total_visual_lines: usize,
    last_cursor_viewport: (usize, usize),
}

impl CommandTerminalGrid {
    pub(crate) fn new(cols: usize, rows: usize) -> Self {
        Self {
            lines: Vec::new(),
            display_offset: 0,
            selection: None,
            last_cols: cols.max(1),
            last_rows: rows.max(1),
            last_cursor_viewport: (0, 0),
            last_total_visual_lines: 1,
        }
    }

    pub(crate) fn resize(&mut self, cols: usize, rows: usize) {
        self.last_cols = cols.max(1);
        self.last_rows = rows.max(1);
    }

    pub(crate) fn cols(&self) -> usize {
        self.last_cols
    }

    pub(crate) fn rows(&self) -> usize {
        self.last_rows
    }

    pub(crate) fn display_offset(&self) -> usize {
        self.display_offset
    }

    pub(crate) fn history_size(&self) -> usize {
        self.last_total_visual_lines.saturating_sub(self.last_rows)
    }

    pub(crate) fn cursor_viewport_position(&self) -> (usize, usize) {
        self.last_cursor_viewport
    }

    pub(crate) fn clear(&mut self) {
        self.lines.clear();
        self.display_offset = 0;
        self.selection = None;
    }

    pub(crate) fn push_plain_line(&mut self, tone: OutputTone, text: &str) {
        let base = SgrStyle::for_tone(tone);
        let cells = push_plain_chars(text, base);
        self.push_logical_line(LogicalLine { cells });
    }

    pub(crate) fn push_prompt_command_line(
        &mut self,
        prompt: &str,
        prompt_error: bool,
        command: &str,
    ) {
        let mut prompt_style = SgrStyle::for_tone(OutputTone::Prompt);
        if prompt_error {
            prompt_style.fg = GridColor::Danger;
        }
        let cmd_style = SgrStyle::for_tone(OutputTone::Stdout);
        let mut cells = push_plain_chars(prompt, prompt_style);
        cells.push(StyledChar {
            c: ' ',
            style: cmd_style,
            wide: false,
        });
        cells.extend(push_plain_chars(command, cmd_style));
        self.push_logical_line(LogicalLine { cells });
    }

    pub(crate) fn push_ansi_block(&mut self, tone: OutputTone, text: &str) {
        let base = SgrStyle::for_tone(tone);
        let mut style = base;
        for raw_line in text.split('\n') {
            let line = raw_line.trim_end_matches('\r');
            let cells = parse_ansi_line(line, base, &mut style);
            self.push_logical_line(LogicalLine { cells });
        }
    }

    fn push_logical_line(&mut self, line: LogicalLine) {
        self.lines.push(line);
        if self.lines.len() > MAX_SCROLLBACK_LINES {
            let excess = self.lines.len() - MAX_SCROLLBACK_LINES;
            self.lines.drain(0..excess);
            self.selection = None;
        }
    }

    pub(crate) fn scroll_to_bottom(&mut self) -> bool {
        if self.display_offset == 0 {
            return false;
        }
        self.display_offset = 0;
        true
    }

    pub(crate) fn scroll_display_delta(&mut self, delta: i32) -> bool {
        let history = self.history_size();
        let next = if delta >= 0 {
            self.display_offset
                .saturating_add(delta as usize)
                .min(history)
        } else {
            self.display_offset
                .saturating_sub(delta.unsigned_abs() as usize)
        };
        if next == self.display_offset {
            return false;
        }
        self.display_offset = next;
        true
    }

    pub(crate) fn scroll_to_display_offset(&mut self, target: usize) -> bool {
        let clamped = target.min(self.history_size());
        if clamped == self.display_offset {
            return false;
        }
        self.display_offset = clamped;
        true
    }

    pub(crate) fn clear_selection(&mut self) {
        self.selection = None;
    }

    pub(crate) fn has_selection(&self) -> bool {
        self.selection.is_some()
    }

    pub(crate) fn viewport_to_visual_point(&self, viewport_row: usize, col: usize) -> VisualPoint {
        let total = self.last_total_visual_lines.max(1);
        let visible_start = total
            .saturating_sub(self.last_rows)
            .saturating_sub(self.display_offset);
        let line = (visible_start + viewport_row).min(total - 1);
        VisualPoint {
            line,
            col: col.min(self.last_cols.saturating_sub(1)),
        }
    }

    pub(crate) fn update_selection(&mut self, anchor: VisualPoint, point: VisualPoint) -> bool {
        if let Some(sel) = &mut self.selection {
            if sel.end != point {
                sel.end = point;
                return true;
            }
            return false;
        }
        if anchor != point {
            self.selection = Some(VisualSelection {
                start: anchor,
                end: point,
            });
            return true;
        }
        false
    }

    pub(crate) fn select_word_at(
        &mut self,
        point: VisualPoint,
        prompt_state: &PromptRenderState<'_>,
    ) {
        let (visual_rows, _) = self.build_visual_rows(self.last_cols, prompt_state);
        let Some(row) = visual_rows.get(point.line) else {
            return;
        };
        let col = point.col.min(row.len().saturating_sub(1));
        let is_word =
            |ch: char| ch.is_alphanumeric() || ch == '_' || ch == '-' || ch == '.' || ch == '/';
        let target_is_word = row.get(col).is_some_and(|cell| is_word(cell.c));
        let mut start = col;
        while start > 0
            && row
                .get(start - 1)
                .is_some_and(|c| is_word(c.c) == target_is_word)
        {
            start -= 1;
        }
        let mut end = col;
        while end + 1 < row.len()
            && row
                .get(end + 1)
                .is_some_and(|c| is_word(c.c) == target_is_word)
        {
            end += 1;
        }
        self.selection = Some(VisualSelection {
            start: VisualPoint {
                line: point.line,
                col: start,
            },
            end: VisualPoint {
                line: point.line,
                col: end,
            },
        });
    }

    pub(crate) fn select_line_at(&mut self, point: VisualPoint) {
        self.selection = Some(VisualSelection {
            start: VisualPoint {
                line: point.line,
                col: 0,
            },
            end: VisualPoint {
                line: point.line,
                col: self.last_cols.saturating_sub(1),
            },
        });
    }

    pub(crate) fn select_all(&mut self, prompt_state: &PromptRenderState<'_>) -> bool {
        let (visual_rows, _) = self.build_visual_rows(self.last_cols, prompt_state);
        if visual_rows.is_empty() {
            return false;
        }
        self.selection = Some(VisualSelection {
            start: VisualPoint { line: 0, col: 0 },
            end: VisualPoint {
                line: visual_rows.len() - 1,
                col: self.last_cols.saturating_sub(1),
            },
        });
        true
    }

    pub(crate) fn selected_text(&self, prompt_state: &PromptRenderState<'_>) -> Option<String> {
        let sel = self.selection?;
        let (start, end) = sel.normalized();
        let (visual_rows, _) = self.build_visual_rows(self.last_cols, prompt_state);
        if visual_rows.is_empty() || start.line >= visual_rows.len() {
            return None;
        }
        let last_line = end.line.min(visual_rows.len() - 1);
        let mut out = Vec::new();
        for (line_idx, row) in visual_rows
            .iter()
            .enumerate()
            .take(last_line + 1)
            .skip(start.line)
        {
            let col_start = if line_idx == start.line { start.col } else { 0 };
            let col_end = if line_idx == last_line {
                end.col.min(row.len().saturating_sub(1))
            } else {
                row.len().saturating_sub(1)
            };
            if col_start > col_end || row.is_empty() {
                out.push(String::new());
                continue;
            }
            let mut s = String::new();
            for cell in &row[col_start..=col_end] {
                if !cell.spacer {
                    s.push(cell.c);
                }
            }
            out.push(s.trim_end().to_owned());
        }
        let joined = out.join("\n");
        (!joined.is_empty()).then_some(joined)
    }

    pub(crate) fn screen_text(&self, prompt_state: &PromptRenderState<'_>) -> String {
        let (visual_rows, _) = self.build_visual_rows(self.last_cols, prompt_state);
        visual_rows
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .filter(|cell| !cell.spacer)
                    .map(|cell| cell.c)
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub(crate) fn render_snapshot(
        &mut self,
        cols: usize,
        rows: usize,
        colors: ThemeColor,
        prompt_state: &PromptRenderState<'_>,
    ) -> TerminalRenderSnapshot {
        let screen_cols = cols.max(1);
        let screen_lines = rows.max(1);
        self.last_cols = screen_cols;
        self.last_rows = screen_lines;

        let (visual_rows, cursor_visual) = self.build_visual_rows(screen_cols, prompt_state);
        let total = visual_rows.len().max(1);
        self.last_total_visual_lines = total;

        let history_size = total.saturating_sub(screen_lines);
        if self.display_offset > history_size {
            self.display_offset = history_size;
        }
        let visible_start = history_size.saturating_sub(self.display_offset);

        let default_cell = RenderedCell {
            c: ' ',
            zerowidth: None,
            fg: colors.foreground,
            bg: None,
            bold: false,
            italic: false,
            underline_style: TerminalUnderlineStyle::None,
            underline_color: None,
            strikeout: false,
            wide: false,
            spacer: false,
        };
        let mut grid_rows = vec![vec![default_cell; screen_cols]; screen_lines];

        for (view_row, dst_row) in grid_rows.iter_mut().enumerate().take(screen_lines) {
            let visual_idx = visible_start + view_row;
            let Some(src_row) = visual_rows.get(visual_idx) else {
                break;
            };
            for (col_idx, cell) in src_row.iter().enumerate().take(screen_cols) {
                let selected = self
                    .selection
                    .is_some_and(|sel| sel.contains(visual_idx, col_idx));
                let mut fg =
                    resolve_grid_color(cell.style.fg, colors, cell.style.bold, cell.style.dim);
                let mut bg = cell
                    .style
                    .bg
                    .map(|c| resolve_grid_color(c, colors, false, false));
                if cell.style.inverse {
                    let prev_fg = fg;
                    fg = bg.unwrap_or(colors.background);
                    bg = Some(prev_fg);
                }
                if selected {
                    bg = Some(colors.primary.opacity(0.28));
                }
                if cell.style.hidden {
                    fg = bg.unwrap_or(colors.background);
                } else if !selected && !matches!(cell.style.fg, GridColor::Rgb(..)) {
                    fg = crate::glyph_draw::enforce_min_contrast(
                        fg,
                        bg.unwrap_or(colors.background),
                        3.0,
                    );
                }
                dst_row[col_idx] = RenderedCell {
                    c: cell.c,
                    zerowidth: None,
                    fg,
                    bg,
                    bold: cell.style.bold,
                    italic: cell.style.italic,
                    underline_style: if cell.style.underline {
                        TerminalUnderlineStyle::Single
                    } else {
                        TerminalUnderlineStyle::None
                    },
                    underline_color: None,
                    strikeout: cell.style.strikeout,
                    wide: cell.wide,
                    spacer: cell.spacer,
                };
            }
        }

        let cursor = cursor_visual.map(|(v_line, v_col, shape)| {
            let row = v_line as i32 - visible_start as i32;
            let clamped_row = (row.max(0) as usize).min(screen_lines.saturating_sub(1));
            self.last_cursor_viewport = (v_col.min(screen_cols.saturating_sub(1)), clamped_row);
            RenderedCursor {
                row,
                col: v_col.min(screen_cols.saturating_sub(1)),
                shape,
            }
        });

        TerminalRenderSnapshot {
            screen_lines,
            screen_cols,
            history_size,
            grid_rows,
            cursor,
            display_offset: self.display_offset,
        }
    }

    #[allow(clippy::type_complexity)]
    fn build_visual_rows(
        &self,
        cols: usize,
        prompt_state: &PromptRenderState<'_>,
    ) -> (
        Vec<Vec<VisualCell>>,
        Option<(usize, usize, TerminalCursorShape)>,
    ) {
        let cols = cols.max(1);
        let mut visual_rows: Vec<Vec<VisualCell>> = Vec::with_capacity(self.lines.len() + 2);

        for line in &self.lines {
            wrap_styled_chars(&line.cells, cols, &mut visual_rows);
        }

        if let Some(cmd) = prompt_state.running_command {
            let style = SgrStyle::for_tone(OutputTone::System);
            let running_cells = push_plain_chars(&format!("Running: {cmd} ..."), style);
            wrap_styled_chars(&running_cells, cols, &mut visual_rows);
            return (visual_rows, None);
        }

        let mut prompt_style = SgrStyle::for_tone(OutputTone::Prompt);
        if prompt_state.prompt_error {
            prompt_style.fg = GridColor::Danger;
        }
        let input_style = SgrStyle::for_tone(OutputTone::Stdout);

        let mut live_cells = push_plain_chars(prompt_state.prompt, prompt_style);
        live_cells.push(StyledChar {
            c: ' ',
            style: input_style,
            wide: false,
        });
        let cursor_cell_idx = live_cells.len() + prompt_state.cursor_chars;
        live_cells.extend(push_plain_chars(prompt_state.input, input_style));

        let start_visual_row = visual_rows.len();
        let cursor_pos = wrap_styled_chars_with_cursor(
            &live_cells,
            cols,
            start_visual_row,
            cursor_cell_idx,
            &mut visual_rows,
        );
        (
            visual_rows,
            Some((cursor_pos.0, cursor_pos.1, TerminalCursorShape::Block)),
        )
    }
}

//! Pure-Rust ANSI SGR + cell-grid buffer powering [`crate::CommandTerminalBackend`].
//!
//! Emits the exact [`TerminalRenderSnapshot`] consumed by `githunk-terminal`'s
//! shared `TerminalElement` renderer (ANSI 16/256/24-bit colors, bold/dim/italic/
//! underline/strikeout/inverse, wide CJK chars, soft wrapping, scrollback, and
//! mouse text selection).

use githunk_terminal::{RenderedCell, RenderedCursor, TerminalCursorShape, TerminalRenderSnapshot};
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
            fg: colors.foreground,
            bg: None,
            bold: false,
            italic: false,
            underline: false,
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
                }
                dst_row[col_idx] = RenderedCell {
                    c: cell.c,
                    fg,
                    bg,
                    bold: cell.style.bold,
                    italic: cell.style.italic,
                    underline: cell.style.underline,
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

#[derive(Clone, Copy, Debug)]
struct VisualCell {
    c: char,
    style: SgrStyle,
    wide: bool,
    spacer: bool,
}

fn empty_visual_cell() -> VisualCell {
    VisualCell {
        c: ' ',
        style: SgrStyle::for_tone(OutputTone::Stdout),
        wide: false,
        spacer: false,
    }
}

fn wrap_styled_chars(cells: &[StyledChar], cols: usize, out: &mut Vec<Vec<VisualCell>>) {
    if cells.is_empty() {
        out.push(vec![empty_visual_cell(); cols]);
        return;
    }
    let mut row = vec![empty_visual_cell(); cols];
    let mut col = 0usize;
    for ch in cells {
        let width = if ch.wide && cols >= 2 { 2 } else { 1 };
        if col + width > cols {
            out.push(row);
            row = vec![empty_visual_cell(); cols];
            col = 0;
        }
        row[col] = VisualCell {
            c: ch.c,
            style: ch.style,
            wide: width == 2,
            spacer: false,
        };
        if width == 2 && col + 1 < cols {
            row[col + 1] = VisualCell {
                c: ' ',
                style: ch.style,
                wide: false,
                spacer: true,
            };
        }
        col += width;
    }
    out.push(row);
}

fn wrap_styled_chars_with_cursor(
    cells: &[StyledChar],
    cols: usize,
    start_row: usize,
    cursor_cell_idx: usize,
    out: &mut Vec<Vec<VisualCell>>,
) -> (usize, usize) {
    let mut row = vec![empty_visual_cell(); cols];
    let mut col = 0usize;
    let mut row_idx = start_row;
    let mut cursor_pos = None;

    for (idx, ch) in cells.iter().enumerate() {
        let width = if ch.wide && cols >= 2 { 2 } else { 1 };
        if col + width > cols {
            out.push(row);
            row = vec![empty_visual_cell(); cols];
            col = 0;
            row_idx += 1;
        }
        if idx == cursor_cell_idx {
            cursor_pos = Some((row_idx, col));
        }
        row[col] = VisualCell {
            c: ch.c,
            style: ch.style,
            wide: width == 2,
            spacer: false,
        };
        if width == 2 && col + 1 < cols {
            row[col + 1] = VisualCell {
                c: ' ',
                style: ch.style,
                wide: false,
                spacer: true,
            };
        }
        col += width;
    }

    if cursor_pos.is_none() {
        if col >= cols {
            out.push(row);
            out.push(vec![empty_visual_cell(); cols]);
            return (row_idx + 1, 0);
        }
        cursor_pos = Some((row_idx, col));
    }
    out.push(row);
    cursor_pos.unwrap_or((row_idx, col.min(cols.saturating_sub(1))))
}

fn is_wide_char(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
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
    )
}

fn push_plain_chars(text: &str, style: SgrStyle) -> Vec<StyledChar> {
    let mut out = Vec::with_capacity(text.len());
    for ch in text.chars() {
        if ch == '\t' {
            let spaces = 4 - (out.len() % 4);
            for _ in 0..spaces {
                out.push(StyledChar {
                    c: ' ',
                    style,
                    wide: false,
                });
            }
        } else if !ch.is_control() {
            out.push(StyledChar {
                c: ch,
                style,
                wide: is_wide_char(ch),
            });
        }
    }
    out
}

fn parse_ansi_line(input: &str, base: SgrStyle, style: &mut SgrStyle) -> Vec<StyledChar> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == 0x1B {
            i += 1;
            if i >= bytes.len() {
                break;
            }
            match bytes[i] {
                b'[' => {
                    i += 1;
                    let params_start = i;
                    while i < bytes.len() && !(0x40..=0x7E).contains(&bytes[i]) {
                        i += 1;
                    }
                    if i < bytes.len() {
                        let final_byte = bytes[i];
                        if final_byte == b'm' {
                            let params = &input[params_start..i];
                            apply_sgr(params, base, style);
                        }
                        i += 1;
                    }
                }
                b']' => {
                    i += 1;
                    while i < bytes.len() {
                        if bytes[i] == 0x07 {
                            i += 1;
                            break;
                        }
                        if bytes[i] == 0x1B && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                            i += 2;
                            break;
                        }
                        i += 1;
                    }
                }
                _ => {
                    i += 1;
                }
            }
            continue;
        }
        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        i += ch.len_utf8();
        match ch {
            '\t' => {
                let spaces = 4 - (out.len() % 4);
                for _ in 0..spaces {
                    out.push(StyledChar {
                        c: ' ',
                        style: *style,
                        wide: false,
                    });
                }
            }
            '\r' => {
                out.clear();
            }
            c if !c.is_control() => {
                out.push(StyledChar {
                    c,
                    style: *style,
                    wide: is_wide_char(c),
                });
            }
            _ => {}
        }
    }
    out
}

fn apply_sgr(params_str: &str, base: SgrStyle, style: &mut SgrStyle) {
    if params_str.is_empty() {
        *style = base;
        return;
    }
    let nums: Vec<u16> = params_str
        .split(';')
        .map(|part| part.parse::<u16>().unwrap_or(0))
        .collect();
    let mut idx = 0usize;
    while idx < nums.len() {
        match nums[idx] {
            0 => *style = base,
            1 => style.bold = true,
            2 => style.dim = true,
            3 => style.italic = true,
            4 => style.underline = true,
            7 => style.inverse = true,
            8 => style.hidden = true,
            9 => style.strikeout = true,
            22 => {
                style.bold = false;
                style.dim = false;
            }
            23 => style.italic = false,
            24 => style.underline = false,
            27 => style.inverse = false,
            28 => style.hidden = false,
            29 => style.strikeout = false,
            30..=37 => style.fg = GridColor::Ansi16((nums[idx] - 30) as u8),
            39 => style.fg = base.fg,
            40..=47 => style.bg = Some(GridColor::Ansi16((nums[idx] - 40) as u8)),
            49 => style.bg = base.bg,
            90..=97 => style.fg = GridColor::Ansi16((nums[idx] - 90 + 8) as u8),
            100..=107 => style.bg = Some(GridColor::Ansi16((nums[idx] - 100 + 8) as u8)),
            38 | 48 => {
                let is_fg = nums[idx] == 38;
                if idx + 2 < nums.len() && nums[idx + 1] == 5 {
                    let color = GridColor::Ansi256(nums[idx + 2].min(255) as u8);
                    if is_fg {
                        style.fg = color;
                    } else {
                        style.bg = Some(color);
                    }
                    idx += 2;
                } else if idx + 4 < nums.len() && nums[idx + 1] == 2 {
                    let color = GridColor::Rgb(
                        nums[idx + 2].min(255) as u8,
                        nums[idx + 3].min(255) as u8,
                        nums[idx + 4].min(255) as u8,
                    );
                    if is_fg {
                        style.fg = color;
                    } else {
                        style.bg = Some(color);
                    }
                    idx += 4;
                }
            }
            _ => {}
        }
        idx += 1;
    }
}

fn rgb_to_hsla(r: u8, g: u8, b: u8) -> Hsla {
    Rgba {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: 1.0,
    }
    .into()
}

fn resolve_grid_color(color: GridColor, theme: ThemeColor, bold: bool, dim: bool) -> Hsla {
    let dark = theme.background.l < 0.5;
    let mut hsla = match color {
        GridColor::DefaultFg => theme.foreground,
        GridColor::Accent => theme.primary,
        GridColor::Danger => theme.danger,
        GridColor::Muted => theme.muted_foreground,
        GridColor::Ansi16(idx) => {
            let promoted = if bold && idx < 8 { idx + 8 } else { idx };
            ansi16_to_hsla(promoted, dark)
        }
        GridColor::Ansi256(idx) => ansi256_to_hsla(idx, dark),
        GridColor::Rgb(r, g, b) => rgb_to_hsla(r, g, b),
    };
    if dim {
        hsla = hsla.opacity(0.66);
    }
    hsla
}

fn ansi16_to_hsla(index: u8, dark: bool) -> Hsla {
    let (r, g, b) = if dark {
        match index {
            0 => (0x24, 0x29, 0x2F),
            1 => (0xF8, 0x51, 0x49),
            2 => (0x3F, 0xB9, 0x50),
            3 => (0xD2, 0x99, 0x22),
            4 => (0x58, 0xA6, 0xFF),
            5 => (0xBC, 0x8C, 0xFF),
            6 => (0x39, 0xC5, 0xCF),
            7 => (0xD0, 0xD7, 0xDE),
            8 => (0x6E, 0x76, 0x81),
            9 => (0xFF, 0x7B, 0x72),
            10 => (0x56, 0xD3, 0x64),
            11 => (0xE3, 0xB3, 0x41),
            12 => (0x79, 0xC0, 0xFF),
            13 => (0xD2, 0xA8, 0xFF),
            14 => (0x56, 0xD4, 0xDD),
            _ => (0xF0, 0xF6, 0xFC),
        }
    } else {
        match index {
            0 => (0x24, 0x29, 0x2F),
            1 => (0xCF, 0x22, 0x2E),
            2 => (0x11, 0x63, 0x29),
            3 => (0x9A, 0x67, 0x00),
            4 => (0x09, 0x69, 0xDA),
            5 => (0x82, 0x50, 0xDF),
            6 => (0x1B, 0x7C, 0x83),
            7 => (0x6E, 0x77, 0x81),
            8 => (0x57, 0x60, 0x6A),
            9 => (0xA4, 0x0E, 0x26),
            10 => (0x1A, 0x7F, 0x37),
            11 => (0xBF, 0x87, 0x00),
            12 => (0x21, 0x8B, 0xFF),
            13 => (0xA4, 0x75, 0xF9),
            14 => (0x31, 0x92, 0xAA),
            _ => (0x8C, 0x95, 0x9F),
        }
    };
    rgb_to_hsla(r, g, b)
}

fn ansi256_to_hsla(index: u8, dark: bool) -> Hsla {
    match index {
        0..=15 => ansi16_to_hsla(index, dark),
        16..=231 => {
            let idx = index - 16;
            let r = idx / 36;
            let g = (idx % 36) / 6;
            let b = idx % 6;
            let to_u8 = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            rgb_to_hsla(to_u8(r), to_u8(g), to_u8(b))
        }
        232..=255 => {
            let level = 8 + (index - 232) * 10;
            rgb_to_hsla(level, level, level)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_prompt<'a>(input: &'a str, cursor: usize) -> PromptRenderState<'a> {
        PromptRenderState {
            prompt: "repo $",
            prompt_error: false,
            input,
            cursor_chars: cursor,
            running_command: None,
        }
    }

    #[test]
    fn parses_ansi_sgr_colors_and_styles_into_grid_cells() {
        let mut grid = CommandTerminalGrid::new(40, 10);
        grid.push_ansi_block(
            OutputTone::Stdout,
            "\x1b[1;31mERR\x1b[0m \x1b[38;2;10;20;30mRGB\x1b[0m \x1b[4mUL\x1b[0m",
        );
        let snap = grid.render_snapshot(40, 10, *ThemeColor::dark(), &default_prompt("", 0));
        let row = &snap.grid_rows[0];
        assert_eq!(row[0].c, 'E');
        assert!(row[0].bold);
        assert_eq!(row[4].c, 'R');
        assert_eq!(row[4].fg, rgb_to_hsla(10, 20, 30));
        assert_eq!(row[8].c, 'U');
        assert!(row[8].underline);
    }

    #[test]
    fn wraps_long_lines_and_tracks_scrollback_offset() {
        let mut grid = CommandTerminalGrid::new(10, 3);
        for i in 0..6 {
            grid.push_plain_line(OutputTone::Stdout, &format!("line-{i}"));
        }
        let prompt = default_prompt("", 0);
        let snap = grid.render_snapshot(10, 3, *ThemeColor::dark(), &prompt);
        assert_eq!(snap.history_size, 4);
        assert_eq!(snap.display_offset, 0);

        assert!(grid.scroll_display_delta(2));
        let scrolled = grid.render_snapshot(10, 3, *ThemeColor::dark(), &prompt);
        assert_eq!(scrolled.display_offset, 2);
        let first_line: String = scrolled.grid_rows[0].iter().map(|c| c.c).collect();
        assert!(first_line.starts_with("line-2"));
    }

    #[test]
    fn supports_selection_and_copy_across_lines() {
        let mut grid = CommandTerminalGrid::new(20, 5);
        grid.push_plain_line(OutputTone::Stdout, "hello world");
        grid.push_plain_line(OutputTone::Stdout, "second line");
        let prompt = default_prompt("", 0);
        let _ = grid.render_snapshot(20, 5, *ThemeColor::dark(), &prompt);

        assert!(grid.update_selection(
            VisualPoint { line: 0, col: 6 },
            VisualPoint { line: 1, col: 5 },
        ));
        assert_eq!(
            grid.selected_text(&prompt).as_deref(),
            Some("world\nsecond")
        );

        assert!(grid.select_all(&prompt));
        let all = grid.selected_text(&prompt).expect("select all text");
        assert!(all.contains("hello world"));
        assert!(all.contains("second line"));
        assert!(all.contains("repo $"));
    }

    #[test]
    fn places_cursor_on_live_prompt_and_handles_wide_chars() {
        let mut grid = CommandTerminalGrid::new(30, 5);
        let prompt = default_prompt("你好", 1);
        let snap = grid.render_snapshot(30, 5, *ThemeColor::dark(), &prompt);
        let cursor = snap.cursor.expect("cursor present");
        assert_eq!(cursor.row, 0);
        assert_eq!(cursor.col, 9);
        assert!(snap.grid_rows[0][7].wide);
        assert!(snap.grid_rows[0][8].spacer);
    }
}

use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct VisualCell {
    pub(super) c: char,
    pub(super) style: SgrStyle,
    pub(super) wide: bool,
    pub(super) spacer: bool,
}

pub(super) fn empty_visual_cell() -> VisualCell {
    VisualCell {
        c: ' ',
        style: SgrStyle::for_tone(OutputTone::Stdout),
        wide: false,
        spacer: false,
    }
}

pub(super) fn wrap_styled_chars(cells: &[StyledChar], cols: usize, out: &mut Vec<Vec<VisualCell>>) {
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

pub(super) fn wrap_styled_chars_with_cursor(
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

pub(super) fn is_wide_char(ch: char) -> bool {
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

pub(super) fn push_plain_chars(text: &str, style: SgrStyle) -> Vec<StyledChar> {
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

pub(super) fn parse_ansi_line(
    input: &str,
    base: SgrStyle,
    style: &mut SgrStyle,
) -> Vec<StyledChar> {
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

pub(super) fn apply_sgr(params_str: &str, base: SgrStyle, style: &mut SgrStyle) {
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

pub(super) fn rgb_to_hsla(r: u8, g: u8, b: u8) -> Hsla {
    Rgba {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: 1.0,
    }
    .into()
}

pub(super) fn resolve_grid_color(
    color: GridColor,
    theme: ThemeColor,
    bold: bool,
    dim: bool,
) -> Hsla {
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

pub(super) fn ansi16_to_hsla(index: u8, dark: bool) -> Hsla {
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

pub(super) fn ansi256_to_hsla(index: u8, dark: bool) -> Hsla {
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

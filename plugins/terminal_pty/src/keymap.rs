use alacritty_terminal::term::TermMode;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};

use crate::{PtyColor, PtyKeystroke, PtyModifiers, PtyNamedColor, PtyRgb};

pub fn indexed_ansi_rgb(index: u8) -> Option<PtyRgb> {
    match index {
        16..=231 => {
            let value = index - 16;
            let r = value / 36;
            let g = (value % 36) / 6;
            let b = value % 6;
            let scale = |component: u8| {
                if component == 0 {
                    0
                } else {
                    55 + component * 40
                }
            };
            Some(PtyRgb {
                r: scale(r),
                g: scale(g),
                b: scale(b),
            })
        }
        232..=255 => {
            let level = 8 + (index - 232) * 10;
            Some(PtyRgb {
                r: level,
                g: level,
                b: level,
            })
        }
        _ => None,
    }
}

pub(super) fn map_named_color(name: NamedColor) -> PtyNamedColor {
    match name {
        NamedColor::Black => PtyNamedColor::Black,
        NamedColor::Red => PtyNamedColor::Red,
        NamedColor::Green => PtyNamedColor::Green,
        NamedColor::Yellow => PtyNamedColor::Yellow,
        NamedColor::Blue => PtyNamedColor::Blue,
        NamedColor::Magenta => PtyNamedColor::Magenta,
        NamedColor::Cyan => PtyNamedColor::Cyan,
        NamedColor::White => PtyNamedColor::White,
        NamedColor::BrightBlack => PtyNamedColor::BrightBlack,
        NamedColor::BrightRed => PtyNamedColor::BrightRed,
        NamedColor::BrightGreen => PtyNamedColor::BrightGreen,
        NamedColor::BrightYellow => PtyNamedColor::BrightYellow,
        NamedColor::BrightBlue => PtyNamedColor::BrightBlue,
        NamedColor::BrightMagenta => PtyNamedColor::BrightMagenta,
        NamedColor::BrightCyan => PtyNamedColor::BrightCyan,
        NamedColor::BrightWhite => PtyNamedColor::BrightWhite,
        NamedColor::Foreground => PtyNamedColor::Foreground,
        NamedColor::Background => PtyNamedColor::Background,
        NamedColor::Cursor => PtyNamedColor::Cursor,
        NamedColor::DimBlack => PtyNamedColor::DimBlack,
        NamedColor::DimRed => PtyNamedColor::DimRed,
        NamedColor::DimGreen => PtyNamedColor::DimGreen,
        NamedColor::DimYellow => PtyNamedColor::DimYellow,
        NamedColor::DimBlue => PtyNamedColor::DimBlue,
        NamedColor::DimMagenta => PtyNamedColor::DimMagenta,
        NamedColor::DimCyan => PtyNamedColor::DimCyan,
        NamedColor::DimWhite => PtyNamedColor::DimWhite,
        NamedColor::BrightForeground => PtyNamedColor::BrightForeground,
        NamedColor::DimForeground => PtyNamedColor::DimForeground,
    }
}

pub(super) fn resolve_pty_color(
    color: Color,
    term_colors: &alacritty_terminal::term::color::Colors,
    bold: bool,
) -> PtyColor {
    match color {
        Color::Spec(Rgb { r, g, b }) => PtyColor::Rgb(PtyRgb { r, g, b }),
        Color::Named(name) => {
            let resolved_name = if bold {
                match name {
                    NamedColor::Black => NamedColor::BrightBlack,
                    NamedColor::Red => NamedColor::BrightRed,
                    NamedColor::Green => NamedColor::BrightGreen,
                    NamedColor::Yellow => NamedColor::BrightYellow,
                    NamedColor::Blue => NamedColor::BrightBlue,
                    NamedColor::Magenta => NamedColor::BrightMagenta,
                    NamedColor::Cyan => NamedColor::BrightCyan,
                    NamedColor::White => NamedColor::BrightWhite,
                    other => other,
                }
            } else {
                name
            };
            if let Some(Rgb { r, g, b }) = term_colors[resolved_name] {
                PtyColor::Rgb(PtyRgb { r, g, b })
            } else {
                PtyColor::Named(map_named_color(resolved_name))
            }
        }
        Color::Indexed(index) => {
            if let Some(Rgb { r, g, b }) = term_colors[usize::from(index)] {
                return PtyColor::Rgb(PtyRgb { r, g, b });
            }
            if let Some(rgb) = indexed_ansi_rgb(index) {
                return PtyColor::Rgb(rgb);
            }
            let named = match index {
                0 => PtyNamedColor::Black,
                1 => PtyNamedColor::Red,
                2 => PtyNamedColor::Green,
                3 => PtyNamedColor::Yellow,
                4 => PtyNamedColor::Blue,
                5 => PtyNamedColor::Magenta,
                6 => PtyNamedColor::Cyan,
                7 => PtyNamedColor::White,
                8 => PtyNamedColor::BrightBlack,
                9 => PtyNamedColor::BrightRed,
                10 => PtyNamedColor::BrightGreen,
                11 => PtyNamedColor::BrightYellow,
                12 => PtyNamedColor::BrightBlue,
                13 => PtyNamedColor::BrightMagenta,
                14 => PtyNamedColor::BrightCyan,
                15 => PtyNamedColor::BrightWhite,
                _ => PtyNamedColor::Foreground,
            };
            PtyColor::Named(named)
        }
    }
}

pub(super) fn csi_modifier_code(modifiers: PtyModifiers) -> u8 {
    1 + u8::from(modifiers.shift)
        + if modifiers.alt { 2 } else { 0 }
        + if modifiers.control { 4 } else { 0 }
}

pub(super) fn csi_cursor_or_tilde(
    final_byte: u8,
    mode: TermMode,
    modifiers: PtyModifiers,
) -> Vec<u8> {
    let mod_code = csi_modifier_code(modifiers);
    if mod_code > 1 {
        format!("\x1b[1;{mod_code}{}", final_byte as char).into_bytes()
    } else if mode.contains(TermMode::APP_CURSOR) {
        vec![0x1b, b'O', final_byte]
    } else {
        vec![0x1b, b'[', final_byte]
    }
}

pub(super) fn csi_tilde(code: u8, modifiers: PtyModifiers) -> Vec<u8> {
    let mod_code = csi_modifier_code(modifiers);
    if mod_code > 1 {
        format!("\x1b[{code};{mod_code}~").into_bytes()
    } else {
        format!("\x1b[{code}~").into_bytes()
    }
}

pub(super) fn encode_terminal_keystroke(
    keystroke: &PtyKeystroke<'_>,
    mode: TermMode,
) -> Option<Vec<u8>> {
    let modifiers = keystroke.modifiers;
    let key = keystroke.key;

    if modifiers.platform {
        if !modifiers.control && !modifiers.alt && !modifiers.shift {
            return match key {
                "left" => Some(vec![0x01]),      // Ctrl-A: start of line
                "right" => Some(vec![0x05]),     // Ctrl-E: end of line
                "backspace" => Some(vec![0x15]), // Ctrl-U: kill line backward
                "delete" => Some(vec![0x0b]),    // Ctrl-K: kill line forward
                _ => None,
            };
        }
        return None;
    }

    match key {
        "enter" | "return" => {
            if modifiers.alt && !modifiers.shift && !modifiers.control {
                return Some(vec![0x1b, b'\r']);
            }
            if modifiers.shift || modifiers.control || modifiers.alt {
                let mod_code = csi_modifier_code(modifiers);
                return Some(format!("\x1b[13;{mod_code}u").into_bytes());
            }
            if mode.contains(TermMode::LINE_FEED_NEW_LINE) {
                return Some(b"\r\n".to_vec());
            }
            return Some(vec![b'\r']);
        }
        "backspace" => {
            if modifiers.alt {
                return Some(vec![0x1b, 0x7f]);
            }
            return Some(vec![0x7f]);
        }
        "tab" => {
            if modifiers.shift {
                return Some(b"\x1b[Z".to_vec());
            }
            return Some(vec![b'\t']);
        }
        "escape" => return Some(vec![0x1b]),
        "up" => return Some(csi_cursor_or_tilde(b'A', mode, modifiers)),
        "down" => return Some(csi_cursor_or_tilde(b'B', mode, modifiers)),
        "right" => {
            if modifiers.alt && !modifiers.control && !modifiers.shift {
                return Some(b"\x1bf".to_vec());
            }
            return Some(csi_cursor_or_tilde(b'C', mode, modifiers));
        }
        "left" => {
            if modifiers.alt && !modifiers.control && !modifiers.shift {
                return Some(b"\x1bb".to_vec());
            }
            return Some(csi_cursor_or_tilde(b'D', mode, modifiers));
        }
        "home" => return Some(csi_cursor_or_tilde(b'H', mode, modifiers)),
        "end" => return Some(csi_cursor_or_tilde(b'F', mode, modifiers)),
        "insert" => return Some(csi_tilde(2, modifiers)),
        "delete" => return Some(csi_tilde(3, modifiers)),
        "pageup" => return Some(csi_tilde(5, modifiers)),
        "pagedown" => return Some(csi_tilde(6, modifiers)),
        "f1" => return Some(csi_cursor_or_tilde(b'P', mode, modifiers)),
        "f2" => return Some(csi_cursor_or_tilde(b'Q', mode, modifiers)),
        "f3" => return Some(csi_cursor_or_tilde(b'R', mode, modifiers)),
        "f4" => return Some(csi_cursor_or_tilde(b'S', mode, modifiers)),
        "f5" => return Some(csi_tilde(15, modifiers)),
        "f6" => return Some(csi_tilde(17, modifiers)),
        "f7" => return Some(csi_tilde(18, modifiers)),
        "f8" => return Some(csi_tilde(19, modifiers)),
        "f9" => return Some(csi_tilde(20, modifiers)),
        "f10" => return Some(csi_tilde(21, modifiers)),
        "f11" => return Some(csi_tilde(23, modifiers)),
        "f12" => return Some(csi_tilde(24, modifiers)),
        "space" if modifiers.control => {
            return Some(if modifiers.alt {
                vec![0x1b, 0x00]
            } else {
                vec![0x00]
            });
        }
        "space" if modifiers.alt => return Some(vec![0x1b, b' ']),
        _ => {}
    }

    if modifiers.control {
        let mut bytes = key.as_bytes();
        if bytes.len() == 1 {
            let b = bytes[0];
            let ctrl_byte = match b {
                b'a'..=b'z' => Some(b - b'a' + 1),
                b'@' => Some(0x00),
                b'[' => Some(0x1b),
                b'\\' => Some(0x1c),
                b']' => Some(0x1d),
                b'^' | b'6' => Some(0x1e),
                b'_' | b'-' | b'/' => Some(0x1f),
                b'2' => Some(0x00),
                b'3' => Some(0x1b),
                b'4' => Some(0x1c),
                b'5' => Some(0x1d),
                b'7' => Some(0x1f),
                b'8' => Some(0x7f),
                _ => None,
            };
            if let Some(byte) = ctrl_byte {
                return Some(if modifiers.alt {
                    vec![0x1b, byte]
                } else {
                    vec![byte]
                });
            }
        }
        bytes = keystroke.key_char.map(str::as_bytes).unwrap_or(&[]);
        if bytes.len() == 1 && bytes[0].is_ascii_alphabetic() {
            let lower = bytes[0].to_ascii_lowercase();
            let byte = lower - b'a' + 1;
            return Some(if modifiers.alt {
                vec![0x1b, byte]
            } else {
                vec![byte]
            });
        }
        return None;
    }

    if modifiers.alt {
        if let Some(text) = keystroke.key_char
            && !text.is_empty()
        {
            let mut out = vec![0x1b];
            out.extend_from_slice(text.as_bytes());
            return Some(out);
        }
        if key.len() == 1 && key.is_ascii() {
            return Some(vec![0x1b, key.as_bytes()[0]]);
        }
    }

    // Plain printable keys are intentionally left to the host IME / input handler
    // so IME composition works and ASCII keystrokes are never injected twice.
    None
}

pub(super) fn alternate_screen_scroll_bytes(lines: i32, mode: TermMode) -> Option<Vec<u8>> {
    if lines == 0
        || !mode.contains(TermMode::ALT_SCREEN)
        || !mode.contains(TermMode::ALTERNATE_SCROLL)
    {
        return None;
    }
    let seq: &[u8] = match (lines > 0, mode.contains(TermMode::APP_CURSOR)) {
        (true, true) => b"\x1bOA",
        (true, false) => b"\x1b[A",
        (false, true) => b"\x1bOB",
        (false, false) => b"\x1b[B",
    };
    let count = lines.unsigned_abs().min(32) as usize;
    let mut out = Vec::with_capacity(seq.len() * count);
    for _ in 0..count {
        out.extend_from_slice(seq);
    }
    Some(out)
}

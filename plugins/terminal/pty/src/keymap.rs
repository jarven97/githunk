use super::*;

pub(super) fn rgb_to_hsla(rgb: Rgb, dim: bool) -> Hsla {
    let scale = if dim { 0.65 } else { 1.0 };
    Hsla::from(Rgba {
        r: (f32::from(rgb.r) / 255.0) * scale,
        g: (f32::from(rgb.g) / 255.0) * scale,
        b: (f32::from(rgb.b) / 255.0) * scale,
        a: 1.0,
    })
}

pub(super) fn indexed_ansi_rgb(index: u8) -> Option<Rgb> {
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
            Some(Rgb {
                r: scale(r),
                g: scale(g),
                b: scale(b),
            })
        }
        232..=255 => {
            let level = 8 + (index - 232) * 10;
            Some(Rgb {
                r: level,
                g: level,
                b: level,
            })
        }
        _ => None,
    }
}

pub(super) fn named_ansi_color(name: NamedColor, colors: ThemeColor, dim: bool) -> Hsla {
    let base = match name {
        NamedColor::Black => colors.background,
        NamedColor::Red | NamedColor::DimRed => colors.red,
        NamedColor::Green | NamedColor::DimGreen => colors.green,
        NamedColor::Yellow | NamedColor::DimYellow => colors.yellow,
        NamedColor::Blue | NamedColor::DimBlue => colors.blue,
        NamedColor::Magenta | NamedColor::DimMagenta => colors.magenta,
        NamedColor::Cyan | NamedColor::DimCyan => colors.cyan,
        NamedColor::White | NamedColor::DimWhite => colors.foreground,
        NamedColor::BrightBlack | NamedColor::DimBlack => colors.muted_foreground,
        NamedColor::BrightRed => colors.red_light,
        NamedColor::BrightGreen => colors.green_light,
        NamedColor::BrightYellow => colors.yellow_light,
        NamedColor::BrightBlue => colors.blue_light,
        NamedColor::BrightMagenta => colors.magenta_light,
        NamedColor::BrightCyan => colors.cyan_light,
        NamedColor::BrightWhite | NamedColor::BrightForeground => colors.foreground,
        NamedColor::Foreground | NamedColor::DimForeground => colors.foreground,
        NamedColor::Background => colors.background,
        NamedColor::Cursor => colors.primary,
    };
    if dim { base.opacity(0.68) } else { base }
}

pub(super) fn ansi_color_to_hsla(
    color: Color,
    term_colors: &alacritty_terminal::term::color::Colors,
    theme_colors: ThemeColor,
    bold: bool,
    dim: bool,
) -> Hsla {
    match color {
        Color::Spec(rgb) => rgb_to_hsla(rgb, dim),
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
            if let Some(rgb) = term_colors[resolved_name] {
                rgb_to_hsla(rgb, dim)
            } else {
                named_ansi_color(resolved_name, theme_colors, dim)
            }
        }
        Color::Indexed(index) => {
            if let Some(rgb) = term_colors[usize::from(index)] {
                return rgb_to_hsla(rgb, dim);
            }
            if let Some(rgb) = indexed_ansi_rgb(index) {
                return rgb_to_hsla(rgb, dim);
            }
            let named = match index {
                0 => NamedColor::Black,
                1 => NamedColor::Red,
                2 => NamedColor::Green,
                3 => NamedColor::Yellow,
                4 => NamedColor::Blue,
                5 => NamedColor::Magenta,
                6 => NamedColor::Cyan,
                7 => NamedColor::White,
                8 => NamedColor::BrightBlack,
                9 => NamedColor::BrightRed,
                10 => NamedColor::BrightGreen,
                11 => NamedColor::BrightYellow,
                12 => NamedColor::BrightBlue,
                13 => NamedColor::BrightMagenta,
                14 => NamedColor::BrightCyan,
                15 => NamedColor::BrightWhite,
                _ => NamedColor::Foreground,
            };
            named_ansi_color(named, theme_colors, dim)
        }
    }
}

pub(super) fn csi_modifier_code(modifiers: gpui_kit::Modifiers) -> u8 {
    1 + u8::from(modifiers.shift)
        + if modifiers.alt { 2 } else { 0 }
        + if modifiers.control { 4 } else { 0 }
}

pub(super) fn csi_cursor_or_tilde(
    final_byte: u8,
    mode: TermMode,
    modifiers: gpui_kit::Modifiers,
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

pub(super) fn csi_tilde(code: u8, modifiers: gpui_kit::Modifiers) -> Vec<u8> {
    let mod_code = csi_modifier_code(modifiers);
    if mod_code > 1 {
        format!("\x1b[{code};{mod_code}~").into_bytes()
    } else {
        format!("\x1b[{code}~").into_bytes()
    }
}

pub(super) fn encode_terminal_keystroke(keystroke: &Keystroke, mode: TermMode) -> Option<Vec<u8>> {
    let modifiers = keystroke.modifiers;
    let key = keystroke.key.as_str();

    if modifiers.platform {
        return None;
    }

    match key {
        "enter" | "return" => {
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
        "right" => return Some(csi_cursor_or_tilde(b'C', mode, modifiers)),
        "left" => return Some(csi_cursor_or_tilde(b'D', mode, modifiers)),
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
        bytes = keystroke
            .key_char
            .as_deref()
            .map(str::as_bytes)
            .unwrap_or(&[]);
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
        if let Some(text) = keystroke.key_char.as_deref()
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

    // Plain printable keys are intentionally left to EntityInputHandler::replace_text_in_range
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

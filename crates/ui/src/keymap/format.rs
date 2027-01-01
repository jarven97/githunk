use gpui_kit::Keystroke;
use super::is_macos_platform;

pub fn normalize_binding_string(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut cmd = false;
    let mut key: Option<String> = None;

    // Handle trailing `-` key (e.g. "cmd--" or "ctrl--").
    let (prefix_part, explicit_dash_key) = if let Some(stripped) = trimmed.strip_suffix("--") {
        (stripped, true)
    } else if trimmed == "-" {
        ("", true)
    } else {
        (trimmed, false)
    };

    if explicit_dash_key {
        key = Some("-".to_owned());
    }

    for part in prefix_part.split('-').filter(|p| !p.is_empty()) {
        let lower = part.to_ascii_lowercase();
        match lower.as_str() {
            "ctrl" | "control" => ctrl = true,
            "alt" | "option" | "opt" => alt = true,
            "shift" => shift = true,
            "cmd" | "command" | "super" | "meta" | "platform" => cmd = true,
            _ => {
                key = Some(lower);
            }
        }
    }

    let key = key?;
    if is_bare_modifier_key(&key) {
        return None;
    }

    let mut parts: Vec<&str> = Vec::with_capacity(5);
    if ctrl {
        parts.push("ctrl");
    }
    if alt {
        parts.push("alt");
    }
    if shift {
        parts.push("shift");
    }
    if cmd {
        parts.push("cmd");
    }
    parts.push(&key);
    Some(parts.join("-"))
}

fn is_bare_modifier_key(key: &str) -> bool {
    matches!(
        key,
        "shift"
            | "control"
            | "ctrl"
            | "alt"
            | "option"
            | "platform"
            | "cmd"
            | "command"
            | "meta"
            | "super"
            | "fn"
            | "function"
    )
}

/// Maps a US-layout unshifted ASCII punctuation key to its shifted character.
fn macos_shifted_punctuation(key: &str) -> Option<&'static str> {
    match key {
        "[" => Some("{"),
        "]" => Some("}"),
        ";" => Some(":"),
        "'" => Some("\""),
        "," => Some("<"),
        "." => Some(">"),
        "/" => Some("?"),
        "\\" => Some("|"),
        "`" => Some("~"),
        "-" => Some("_"),
        "=" => Some("+"),
        _ => None,
    }
}

/// Reverse-maps a shifted ASCII punctuation key emitted by macOS GPUI back to
/// its canonical unshifted key so recorded shortcuts keep `shift-<key>` form.
fn macos_unshifted_punctuation(key: &str) -> Option<&'static str> {
    match key {
        "{" => Some("["),
        "}" => Some("]"),
        ":" => Some(";"),
        "\"" => Some("'"),
        "<" => Some(","),
        ">" => Some("."),
        "?" => Some("/"),
        "|" => Some("\\"),
        "~" => Some("`"),
        "_" => Some("-"),
        "+" => Some("="),
        _ => None,
    }
}

/// Translates a canonical binding string into the keystroke string GPUI's
/// platform event parser actually emits when matching bindings.
///
/// On macOS, `gpui`'s `parse_keystroke` clears `shift` and sets `key` to the
/// shifted character whenever `shift` is combined with a non-letter ASCII key
/// (e.g. `Cmd+Shift+[` arrives as `cmd-{` with `shift = false`). Keeping
/// canonical `cmd-shift-[` in `KeymapStore` preserves clean UI display (`⇧⌘[`)
/// while loading `cmd-{` into GPUI makes the binding actually fire.
pub(crate) fn gpui_binding_string_for_platform(raw: &str, mac: bool) -> String {
    if !mac {
        return raw.to_owned();
    }
    let Some(normalized) = normalize_binding_string(raw) else {
        return raw.to_owned();
    };
    let (prefix_part, is_dash_key) = if let Some(stripped) = normalized.strip_suffix("--") {
        (stripped, true)
    } else if normalized == "-" {
        ("", true)
    } else {
        (normalized.as_str(), false)
    };
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut cmd = false;
    let mut key = if is_dash_key { "-" } else { "" };
    for part in prefix_part.split('-').filter(|p| !p.is_empty()) {
        match part {
            "ctrl" => ctrl = true,
            "alt" => alt = true,
            "shift" => shift = true,
            "cmd" => cmd = true,
            other => key = other,
        }
    }
    if shift && let Some(shifted_key) = macos_shifted_punctuation(key) {
        let mut parts: Vec<&str> = Vec::with_capacity(4);
        if ctrl {
            parts.push("ctrl");
        }
        if alt {
            parts.push("alt");
        }
        if cmd {
            parts.push("cmd");
        }
        parts.push(shifted_key);
        return parts.join("-");
    }
    raw.to_owned()
}

pub(super) fn gpui_binding_string(raw: &str) -> String {
    gpui_binding_string_for_platform(raw, is_macos_platform())
}

/// Converts a live GPUI `Keystroke` captured in the Settings Key Recorder into
/// a canonical binding string. Returns `None` for bare modifier presses.
pub fn keystroke_to_binding_string(ks: &Keystroke) -> Option<String> {
    let raw_key = ks.key.to_ascii_lowercase();
    if raw_key.is_empty() || is_bare_modifier_key(&raw_key) {
        return None;
    }
    let has_non_shift_mod = ks.modifiers.control || ks.modifiers.alt || ks.modifiers.platform;
    let (shift, key) = if is_macos_platform()
        && !ks.modifiers.shift
        && has_non_shift_mod
        && let Some(unshifted) = macos_unshifted_punctuation(&raw_key)
    {
        (true, unshifted)
    } else {
        (ks.modifiers.shift, raw_key.as_str())
    };
    let mut parts: Vec<&str> = Vec::with_capacity(5);
    if ks.modifiers.control {
        parts.push("ctrl");
    }
    if ks.modifiers.alt {
        parts.push("alt");
    }
    if shift {
        parts.push("shift");
    }
    if ks.modifiers.platform {
        parts.push("cmd");
    }
    parts.push(key);
    Some(parts.join("-"))
}

/// Splits a canonical binding string into individual keycap tokens in strict
/// canonical modifier order:
/// - macOS: `⌃` -> `⌥` -> `⇧` -> `⌘` -> Key
/// - Windows/Linux: `Ctrl` -> `Alt` -> `Shift` -> `Meta` -> Key
pub fn keycap_tokens_for_binding_on(raw: &str, mac: bool) -> Vec<String> {
    let Some(normalized) = normalize_binding_string(raw) else {
        let trimmed = raw.trim();
        return if trimmed.is_empty() {
            Vec::new()
        } else {
            vec![trimmed.to_owned()]
        };
    };
    let (prefix_part, is_dash_key) = if let Some(stripped) = normalized.strip_suffix("--") {
        (stripped, true)
    } else if normalized == "-" {
        ("", true)
    } else {
        (normalized.as_str(), false)
    };

    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut cmd = false;
    let mut key = if is_dash_key { "-" } else { "" };

    for part in prefix_part.split('-').filter(|p| !p.is_empty()) {
        match part {
            "ctrl" => ctrl = true,
            "alt" => alt = true,
            "shift" => shift = true,
            "cmd" => cmd = true,
            other => key = other,
        }
    }

    let mut tokens = Vec::with_capacity(5);
    if mac {
        if ctrl {
            tokens.push("⌃".to_owned());
        }
        if alt {
            tokens.push("⌥".to_owned());
        }
        if shift {
            tokens.push("⇧".to_owned());
        }
        if cmd {
            tokens.push("⌘".to_owned());
        }
        tokens.push(format_key_name(key, true));
    } else {
        if ctrl {
            tokens.push("Ctrl".to_owned());
        }
        if alt {
            tokens.push("Alt".to_owned());
        }
        if shift {
            tokens.push("Shift".to_owned());
        }
        if cmd {
            tokens.push("Meta".to_owned());
        }
        tokens.push(format_key_name(key, false));
    }
    tokens
}

/// Splits a canonical binding string into platform-native keycap tokens using
/// the active runtime platform.
pub fn keycap_tokens_for_binding(raw: &str) -> Vec<String> {
    keycap_tokens_for_binding_on(raw, is_macos_platform())
}

/// Formats a canonical binding string for platform-native UI display
/// (e.g. `"cmd-shift-a"` -> `"⇧⌘A"` on macOS, `"ctrl-shift-a"` -> `"Ctrl+Shift+A"` elsewhere).
pub fn format_keystroke_for_display(raw: &str) -> String {
    let tokens = keycap_tokens_for_binding(raw);
    if is_macos_platform() {
        tokens.concat()
    } else {
        tokens.join("+")
    }
}

fn format_key_name(key: &str, mac: bool) -> String {
    match key {
        "enter" | "return" => {
            if mac {
                "↵".to_owned()
            } else {
                "Enter".to_owned()
            }
        }
        "escape" | "esc" => "Esc".to_owned(),
        "space" => "Space".to_owned(),
        "tab" => "Tab".to_owned(),
        "backspace" => {
            if mac {
                "⌫".to_owned()
            } else {
                "Backspace".to_owned()
            }
        }
        "delete" => "Del".to_owned(),
        "pageup" => "PgUp".to_owned(),
        "pagedown" => "PgDn".to_owned(),
        "up" => "↑".to_owned(),
        "down" => "↓".to_owned(),
        "left" => "←".to_owned(),
        "right" => "→".to_owned(),
        other if other.len() == 1 => other.to_ascii_uppercase(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        }
    }
}

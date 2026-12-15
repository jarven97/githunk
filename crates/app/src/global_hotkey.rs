//! System-wide global hotkey to activate or reopen the main GitHunk window
//! even when all windows are closed and the app is running in the system tray.

use std::sync::atomic::{AtomicBool, Ordering};

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use gpui_kit::{App, Global};

static PAUSED: AtomicBool = AtomicBool::new(false);

/// Sentinel key used by the Settings shortcut recorder when capturing the
/// system-wide global hotkey.
pub(crate) const RECORD_ACTION_ID: &str = "__global_hotkey__";

/// Temporarily pauses or resumes global hotkey activation (used while the user
/// is recording a new global shortcut in Settings).
pub(crate) fn set_paused(paused: bool) {
    PAUSED.store(paused, Ordering::Relaxed);
}

/// Installs the global hotkey event handler that forwards presses into the
/// unified app event channel as `AppAction::ActivateWindow`.
pub(crate) fn install(events: crate::events::Events) {
    GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
        if event.state == HotKeyState::Pressed && !PAUSED.load(Ordering::Relaxed) {
            events.send(crate::events::AppEvent::Action(
                crate::events::AppAction::ActivateWindow,
            ));
        }
    }));
}

struct GlobalHotkeyService {
    manager: GlobalHotKeyManager,
    registered: Option<(String, HotKey)>,
}

impl Global for GlobalHotkeyService {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HotkeyParseError {
    Empty,
    MissingPrimaryModifier,
    UnsupportedKey(String),
}

impl HotkeyParseError {
    pub(crate) fn to_user_message(&self) -> String {
        match self {
            Self::Empty => crate::t!("settings.startup.global_hotkey.invalid").to_string(),
            Self::MissingPrimaryModifier => {
                crate::t!("settings.startup.global_hotkey.modifier_required").to_string()
            }
            Self::UnsupportedKey(key) => {
                crate::t!("settings.startup.global_hotkey.unsupported_key", key = key).to_string()
            }
        }
    }
}

/// Parses a shortcut string (either GPUI canonical `ctrl-alt-shift-cmd-<key>`
/// or `+`-separated like `Alt+Shift+G`) into a canonical binding string and a
/// `global_hotkey::hotkey::HotKey`.
///
/// Requires at least one primary modifier (`Ctrl`, `Alt`/`Option`, or
/// `Cmd`/`Meta`/`Super`) so a bare letter or `Shift+letter` cannot hijack
/// system-wide typing.
pub(crate) fn parse_global_hotkey(raw: &str) -> Result<(String, HotKey), HotkeyParseError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(HotkeyParseError::Empty);
    }

    // Allow users who hand-edit settings.json to use '+' separators like "Alt+Shift+G".
    let hyphenated = normalize_separator(trimmed);
    let canonical =
        crate::keymap::normalize_binding_string(&hyphenated).ok_or(HotkeyParseError::Empty)?;

    let (prefix_part, is_dash_key) = if let Some(stripped) = canonical.strip_suffix("--") {
        (stripped, true)
    } else if canonical == "-" {
        ("", true)
    } else {
        (canonical.as_str(), false)
    };

    let mut mods = Modifiers::empty();
    let mut key_token: Option<&str> = is_dash_key.then_some("-");
    for part in prefix_part.split('-').filter(|p| !p.is_empty()) {
        match part {
            "ctrl" => mods.insert(Modifiers::CONTROL),
            "alt" => mods.insert(Modifiers::ALT),
            "shift" => mods.insert(Modifiers::SHIFT),
            "cmd" => mods.insert(Modifiers::META),
            other => key_token = Some(other),
        }
    }

    let primary_mods = Modifiers::CONTROL | Modifiers::ALT | Modifiers::META;
    if !mods.intersects(primary_mods) {
        return Err(HotkeyParseError::MissingPrimaryModifier);
    }

    let key = key_token.ok_or(HotkeyParseError::Empty)?;
    let code = parse_key_code(key).ok_or_else(|| HotkeyParseError::UnsupportedKey(key.to_owned()))?;
    Ok((canonical, HotKey::new(Some(mods), code)))
}

fn normalize_separator(raw: &str) -> String {
    if !raw.contains('+') {
        return raw.to_owned();
    }
    // Preserve a trailing literal '+' key such as "Cmd++" or "Ctrl++".
    if let Some(prefix) = raw.strip_suffix("++") {
        let mut out = prefix.replace('+', "-");
        out.push_str("-+");
        return out;
    }
    raw.replace('+', "-")
}

fn parse_key_code(key: &str) -> Option<Code> {
    let code = match key {
        "a" => Code::KeyA,
        "b" => Code::KeyB,
        "c" => Code::KeyC,
        "d" => Code::KeyD,
        "e" => Code::KeyE,
        "f" => Code::KeyF,
        "g" => Code::KeyG,
        "h" => Code::KeyH,
        "i" => Code::KeyI,
        "j" => Code::KeyJ,
        "k" => Code::KeyK,
        "l" => Code::KeyL,
        "m" => Code::KeyM,
        "n" => Code::KeyN,
        "o" => Code::KeyO,
        "p" => Code::KeyP,
        "q" => Code::KeyQ,
        "r" => Code::KeyR,
        "s" => Code::KeyS,
        "t" => Code::KeyT,
        "u" => Code::KeyU,
        "v" => Code::KeyV,
        "w" => Code::KeyW,
        "x" => Code::KeyX,
        "y" => Code::KeyY,
        "z" => Code::KeyZ,
        "0" => Code::Digit0,
        "1" => Code::Digit1,
        "2" => Code::Digit2,
        "3" => Code::Digit3,
        "4" => Code::Digit4,
        "5" => Code::Digit5,
        "6" => Code::Digit6,
        "7" => Code::Digit7,
        "8" => Code::Digit8,
        "9" => Code::Digit9,
        "f1" => Code::F1,
        "f2" => Code::F2,
        "f3" => Code::F3,
        "f4" => Code::F4,
        "f5" => Code::F5,
        "f6" => Code::F6,
        "f7" => Code::F7,
        "f8" => Code::F8,
        "f9" => Code::F9,
        "f10" => Code::F10,
        "f11" => Code::F11,
        "f12" => Code::F12,
        "space" => Code::Space,
        "enter" | "return" => Code::Enter,
        "tab" => Code::Tab,
        "escape" | "esc" => Code::Escape,
        "backspace" => Code::Backspace,
        "delete" => Code::Delete,
        "up" => Code::ArrowUp,
        "down" => Code::ArrowDown,
        "left" => Code::ArrowLeft,
        "right" => Code::ArrowRight,
        "home" => Code::Home,
        "end" => Code::End,
        "pageup" => Code::PageUp,
        "pagedown" => Code::PageDown,
        "-" => Code::Minus,
        "=" | "+" => Code::Equal,
        "[" => Code::BracketLeft,
        "]" => Code::BracketRight,
        "\\" => Code::Backslash,
        ";" => Code::Semicolon,
        "'" => Code::Quote,
        "," => Code::Comma,
        "." => Code::Period,
        "/" => Code::Slash,
        "`" => Code::Backquote,
        _ => return None,
    };
    Some(code)
}

/// Initializes the OS global hotkey manager on the main thread and registers
/// the configured shortcut if present. Failures are logged without blocking startup.
pub(crate) fn init(shortcut: Option<&str>, cx: &mut App) {
    let manager = match GlobalHotKeyManager::new() {
        Ok(manager) => manager,
        Err(error) => {
            log::warn!("Global hotkey manager unavailable: {error}");
            crate::app_log::warn("app", "global-hotkey", format!("init failed: {error}"));
            return;
        }
    };

    let mut registered = None;
    if let Some(raw) = shortcut.map(str::trim).filter(|s| !s.is_empty()) {
        match parse_global_hotkey(raw) {
            Ok((canonical, hotkey)) => match manager.register(hotkey) {
                Ok(()) => {
                    crate::app_log::info(
                        "app",
                        "global-hotkey",
                        format!("registered {canonical}"),
                    );
                    registered = Some((canonical, hotkey));
                }
                Err(error) => {
                    log::warn!("Failed to register global hotkey '{canonical}': {error}");
                    crate::app_log::warn(
                        "app",
                        "global-hotkey",
                        format!("register '{canonical}' failed: {error}"),
                    );
                }
            },
            Err(error) => {
                log::warn!("Ignoring invalid saved global hotkey '{raw}': {error:?}");
            }
        }
    }

    cx.set_global(GlobalHotkeyService {
        manager,
        registered,
    });
}

/// Updates the active OS global hotkey registration. Returns the canonical
/// binding string (or `None` when cleared) on success, or a user-facing error
/// message if parsing or OS registration fails.
pub(crate) fn update(shortcut: Option<&str>, cx: &mut App) -> Result<Option<String>, String> {
    let parsed = match shortcut.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => Some(parse_global_hotkey(raw).map_err(|e| e.to_user_message())?),
        None => None,
    };

    if cfg!(test) {
        return Ok(parsed.map(|(canonical, _)| canonical));
    }

    if !cx.has_global::<GlobalHotkeyService>() {
        return Ok(parsed.map(|(canonical, _)| canonical));
    }
    let service = cx.global_mut::<GlobalHotkeyService>();

    // Short-circuit if the requested hotkey is already registered.
    if let (Some((current_str, _)), Some((next_str, _))) = (&service.registered, &parsed)
        && current_str == next_str
    {
        return Ok(Some(next_str.clone()));
    }

    let previous = service.registered.take();
    if let Some((_, old_hotkey)) = previous {
        let _ = service.manager.unregister(old_hotkey);
    }

    let Some((canonical, next_hotkey)) = parsed else {
        crate::app_log::info("app", "global-hotkey", "unregistered");
        return Ok(None);
    };

    match service.manager.register(next_hotkey) {
        Ok(()) => {
            crate::app_log::info("app", "global-hotkey", format!("registered {canonical}"));
            service.registered = Some((canonical.clone(), next_hotkey));
            Ok(Some(canonical))
        }
        Err(error) => {
            // Roll back to the previous hotkey if the new one could not be registered.
            if let Some((prev_str, prev_hotkey)) = previous
                && service.manager.register(prev_hotkey).is_ok()
            {
                service.registered = Some((prev_str, prev_hotkey));
            }
            crate::app_log::warn(
                "app",
                "global-hotkey",
                format!("register '{canonical}' failed: {error}"),
            );
            Err(crate::t!(
                "settings.startup.global_hotkey.register_failed",
                error = error.to_string()
            )
            .to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_canonical_and_plus_separated_shortcuts() {
        let (canon, hk) = parse_global_hotkey("Shift-Alt-G").expect("parse alt-shift-g");
        assert_eq!(canon, "alt-shift-g");
        assert_eq!(hk.mods, Modifiers::ALT | Modifiers::SHIFT);
        assert_eq!(hk.key, Code::KeyG);

        let (canon_plus, hk_plus) = parse_global_hotkey("Ctrl+Alt+Space").expect("parse plus");
        assert_eq!(canon_plus, "ctrl-alt-space");
        assert_eq!(hk_plus.mods, Modifiers::CONTROL | Modifiers::ALT);
        assert_eq!(hk_plus.key, Code::Space);

        let (canon_cmd, hk_cmd) = parse_global_hotkey("cmd-shift-f12").expect("parse cmd-shift-f12");
        assert_eq!(canon_cmd, "shift-cmd-f12");
        assert_eq!(hk_cmd.mods, Modifiers::SHIFT | Modifiers::META);
        assert_eq!(hk_cmd.key, Code::F12);

        let (canon_dash, hk_dash) = parse_global_hotkey("cmd--").expect("parse cmd--");
        assert_eq!(canon_dash, "cmd--");
        assert_eq!(hk_dash.mods, Modifiers::META);
        assert_eq!(hk_dash.key, Code::Minus);
    }

    #[test]
    fn rejects_missing_primary_modifier_or_invalid_keys() {
        assert_eq!(parse_global_hotkey(""), Err(HotkeyParseError::Empty));
        assert_eq!(parse_global_hotkey("   "), Err(HotkeyParseError::Empty));
        assert_eq!(
            parse_global_hotkey("g"),
            Err(HotkeyParseError::MissingPrimaryModifier)
        );
        assert_eq!(
            parse_global_hotkey("shift-g"),
            Err(HotkeyParseError::MissingPrimaryModifier)
        );
        assert_eq!(
            parse_global_hotkey("alt-unknownkey"),
            Err(HotkeyParseError::UnsupportedKey("unknownkey".to_owned()))
        );
    }
}

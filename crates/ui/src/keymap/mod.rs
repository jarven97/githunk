//! Central action registry, versioned `keymap.json` persistence, dynamic GPUI
//! keybinding application (with `NoAction` shadowing for unbind/rebind),
//! conflict detection, and platform shortcut formatting.

mod registry;
pub use registry::*;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::{
    Action, App, Global, KeyBinding, KeyBindingContextPredicate, Keystroke, NoAction, SharedString,
};
use serde::{Deserialize, Serialize};

#[cfg(debug_assertions)]
use crate::actions::ToggleInspector;
use crate::actions::{
    ClearCommitSearch, ClearSidebarSearch, CloseDiffSearch, CodeCursorDown, CodeCursorUp,
    NextCommitSearchMatch, NextDiffSearchMatch, OpenSettings, PreviousCommitSearchMatch,
    PreviousDiffSearchMatch,
};
use crate::settings;

pub const KEYMAP_SCHEMA_VERSION: u32 = 1;

static IS_MACOS_PLATFORM: AtomicBool = AtomicBool::new(cfg!(target_os = "macos"));

/// Overrides whether default shortcuts and display symbols use macOS (`⌘`) or
/// Windows/Linux (`Ctrl+`) conventions. Call once during Web startup based on
/// `navigator.platform` / `navigator.userAgent`.
pub fn set_macos_platform(is_macos: bool) {
    IS_MACOS_PLATFORM.store(is_macos, Ordering::Relaxed);
}

/// Returns whether macOS shortcut conventions are active for this runtime.
pub fn is_macos_platform() -> bool {
    IS_MACOS_PLATFORM.load(Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActionCategory {
    Navigation,
    Git,
    Search,
    Diff,
    View,
}

impl ActionCategory {
    pub const ALL: [Self; 5] = [
        Self::Navigation,
        Self::Git,
        Self::Search,
        Self::Diff,
        Self::View,
    ];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Navigation => "settings.keymap.category.navigation",
            Self::Git => "settings.keymap.category.git",
            Self::Search => "settings.keymap.category.search",
            Self::Diff => "settings.keymap.category.diff",
            Self::View => "settings.keymap.category.view",
        }
    }
}

pub struct ActionSpec {
    pub id: &'static str,
    pub category: ActionCategory,
    pub label_key: &'static str,
    pub context: Option<&'static str>,
    pub default_macos: &'static [&'static str],
    pub default_other: &'static [&'static str],
    pub build_action: fn() -> Box<dyn Action>,
}

impl ActionSpec {
    pub fn platform_defaults(&self) -> &'static [&'static str] {
        if is_macos_platform() {
            self.default_macos
        } else {
            self.default_other
        }
    }
}

pub fn action_spec(action_id: &str) -> Option<&'static ActionSpec> {
    ACTION_REGISTRY.iter().find(|spec| spec.id == action_id)
}

fn default_schema_version() -> u32 {
    KEYMAP_SCHEMA_VERSION
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeymapBindingOverride {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keystrokes: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub unbound: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeymapStore {
    #[serde(default = "default_schema_version")]
    pub version: u32,
    #[serde(default)]
    pub bindings: BTreeMap<String, KeymapBindingOverride>,
}

impl Default for KeymapStore {
    fn default() -> Self {
        Self {
            version: KEYMAP_SCHEMA_VERSION,
            bindings: BTreeMap::new(),
        }
    }
}

pub fn default_path() -> PathBuf {
    settings::default_path().with_file_name("keymap.json")
}

impl KeymapStore {
    pub fn load(path: &Path) -> Self {
        #[cfg(target_family = "wasm")]
        {
            let _ = path;
            Self::default()
        }
        #[cfg(not(target_family = "wasm"))]
        {
            let Ok(raw) = std::fs::read_to_string(path) else {
                return Self::default();
            };
            let Ok(mut store) = serde_json::from_str::<Self>(&raw) else {
                return Self::default();
            };
            if store.version == 0 {
                store.version = KEYMAP_SCHEMA_VERSION;
            }
            // Drop unknown non-plugin action IDs gracefully while retaining
            // dotted plugin shortcut IDs (e.g. "terminal.toggle") and normalizing
            // valid overrides.
            store.bindings.retain(|id, entry| {
                if action_spec(id).is_none() && !is_plugin_shortcut_id(id) {
                    return false;
                }
                if !entry.unbound {
                    entry.keystrokes = entry
                        .keystrokes
                        .iter()
                        .filter_map(|ks| normalize_binding_string(ks))
                        .collect();
                    if entry.keystrokes.is_empty() {
                        return false;
                    }
                } else {
                    entry.keystrokes.clear();
                }
                true
            });
            store
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let content = serde_json::to_string_pretty(self)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        githunk_platform::write_atomic_bytes(path, content.as_bytes())
    }

    pub fn effective_keystrokes(&self, action_id: &str) -> Vec<String> {
        let Some(spec) = action_spec(action_id) else {
            return Vec::new();
        };
        if let Some(override_entry) = self.bindings.get(action_id) {
            if override_entry.unbound {
                return Vec::new();
            }
            if !override_entry.keystrokes.is_empty() {
                return override_entry.keystrokes.clone();
            }
        }
        spec.platform_defaults()
            .iter()
            .map(|s| normalize_binding_string(s).unwrap_or_else(|| (*s).to_owned()))
            .collect()
    }

    pub fn primary_keystroke(&self, action_id: &str) -> Option<String> {
        self.effective_keystrokes(action_id).into_iter().next()
    }

    pub fn is_unbound(&self, action_id: &str) -> bool {
        self.bindings
            .get(action_id)
            .is_some_and(|entry| entry.unbound)
    }

    pub fn is_customized(&self, action_id: &str) -> bool {
        self.bindings.contains_key(action_id)
    }

    pub fn set_keystroke(&mut self, action_id: &str, keystroke: &str) -> bool {
        let Some(spec) = action_spec(action_id) else {
            return false;
        };
        let Some(normalized) = normalize_binding_string(keystroke) else {
            return false;
        };
        let defaults: Vec<String> = spec
            .platform_defaults()
            .iter()
            .map(|s| normalize_binding_string(s).unwrap_or_else(|| (*s).to_owned()))
            .collect();
        if defaults.len() == 1 && defaults[0] == normalized {
            self.bindings.remove(action_id);
        } else {
            self.bindings.insert(
                action_id.to_owned(),
                KeymapBindingOverride {
                    keystrokes: vec![normalized],
                    unbound: false,
                },
            );
        }
        true
    }

    pub fn unbind(&mut self, action_id: &str) -> bool {
        if action_spec(action_id).is_none() {
            return false;
        }
        self.bindings.insert(
            action_id.to_owned(),
            KeymapBindingOverride {
                keystrokes: Vec::new(),
                unbound: true,
            },
        );
        true
    }

    pub fn reset_action(&mut self, action_id: &str) -> bool {
        self.bindings.remove(action_id).is_some()
    }

    pub fn reset_all(&mut self) -> bool {
        if self.bindings.is_empty() {
            return false;
        }
        self.bindings.clear();
        true
    }

    /// Resolves effective keystrokes for a plugin-contributed shortcut,
    /// honoring any user override or unbind stored in `keymap.json`.
    pub fn effective_plugin_shortcut_keystrokes(
        &self,
        spec: &githunk_plugin_api::PluginShortcutSpec,
    ) -> Vec<String> {
        if let Some(override_entry) = self.bindings.get(&spec.command_id) {
            if override_entry.unbound {
                return Vec::new();
            }
            if !override_entry.keystrokes.is_empty() {
                return override_entry.keystrokes.clone();
            }
        }
        spec.default_keybinding
            .as_ref()
            .and_then(|kb| normalize_binding_string(kb.effective_keystroke(is_macos_platform())))
            .into_iter()
            .collect()
    }

    pub fn primary_plugin_shortcut_keystroke(
        &self,
        spec: &githunk_plugin_api::PluginShortcutSpec,
    ) -> Option<String> {
        self.effective_plugin_shortcut_keystrokes(spec)
            .into_iter()
            .next()
    }

    pub fn set_plugin_keystroke(
        &mut self,
        spec: &githunk_plugin_api::PluginShortcutSpec,
        keystroke: &str,
    ) -> bool {
        let Some(normalized) = normalize_binding_string(keystroke) else {
            return false;
        };
        let default_ks = spec
            .default_keybinding
            .as_ref()
            .and_then(|kb| normalize_binding_string(kb.effective_keystroke(is_macos_platform())));
        if default_ks.as_deref() == Some(normalized.as_str()) {
            self.bindings.remove(&spec.command_id);
        } else {
            self.bindings.insert(
                spec.command_id.clone(),
                KeymapBindingOverride {
                    keystrokes: vec![normalized],
                    unbound: false,
                },
            );
        }
        true
    }

    pub fn unbind_plugin(&mut self, spec: &githunk_plugin_api::PluginShortcutSpec) -> bool {
        if spec.default_keybinding.is_none() {
            return self.bindings.remove(&spec.command_id).is_some();
        }
        self.bindings.insert(
            spec.command_id.clone(),
            KeymapBindingOverride {
                keystrokes: Vec::new(),
                unbound: true,
            },
        );
        true
    }

    /// Detects conflicting effective bindings across registered built-in actions.
    /// Returns a map of `action_id -> conflicting_action_ids`.
    pub fn detect_conflicts(&self) -> HashMap<String, Vec<String>> {
        self.detect_conflicts_with_plugins(&[])
    }

    /// Detects conflicting effective bindings across both built-in actions and
    /// plugin-contributed shortcuts.
    pub fn detect_conflicts_with_plugins(
        &self,
        plugin_shortcuts: &[githunk_plugin_api::PluginShortcutSpec],
    ) -> HashMap<String, Vec<String>> {
        let mut entries: Vec<(String, Option<&'static str>, String)> = Vec::new();
        for spec in ACTION_REGISTRY {
            for ks in self.effective_keystrokes(spec.id) {
                entries.push((spec.id.to_owned(), spec.context, ks));
            }
        }
        for spec in plugin_shortcuts {
            let ctx = plugin_keybinding_context_str(spec.context);
            for ks in self.effective_plugin_shortcut_keystrokes(spec) {
                entries.push((spec.command_id.clone(), ctx, ks));
            }
        }
        let mut conflicts: HashMap<String, Vec<String>> = HashMap::new();
        for i in 0..entries.len() {
            let (id_a, ctx_a, ks_a) = &entries[i];
            for (id_b, ctx_b, ks_b) in &entries[(i + 1)..] {
                if id_a == id_b || ks_a != ks_b {
                    continue;
                }
                if contexts_overlap(*ctx_a, *ctx_b) {
                    let list_a = conflicts.entry(id_a.clone()).or_default();
                    if !list_a.iter().any(|existing| existing == id_b) {
                        list_a.push(id_b.clone());
                    }
                    let list_b = conflicts.entry(id_b.clone()).or_default();
                    if !list_b.iter().any(|existing| existing == id_a) {
                        list_b.push(id_a.clone());
                    }
                }
            }
        }
        conflicts
    }
}

#[cfg(not(target_family = "wasm"))]
fn is_plugin_shortcut_id(id: &str) -> bool {
    id.contains('.') && !id.starts_with('.') && !id.ends_with('.')
}

fn contexts_overlap(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (None, _) | (_, None) => true,
        (Some(left), Some(right)) => left == right,
    }
}

/// Normalizes a GPUI keystroke string such as `"Cmd-Shift-P"` into canonical
/// lowercase modifier order (`ctrl-alt-shift-cmd-<key>`).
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

fn gpui_binding_string(raw: &str) -> String {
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

// ---------------------------------------------------------------------------
// Global runtime state & live GPUI keybinding application
// ---------------------------------------------------------------------------

#[derive(Default)]
struct ActiveKeymapGlobal {
    store: KeymapStore,
    applied: Vec<(String, Option<&'static str>)>,
}

impl Global for ActiveKeymapGlobal {}

/// Applies the given `KeymapStore` to GPUI's live keymap without disturbing
/// built-in `gpui-kit` widget bindings. Previously applied GitHunk bindings
/// are shadowed with `NoAction` before the new set is bound.
fn parse_context_predicate(context: Option<&str>) -> Option<Rc<KeyBindingContextPredicate>> {
    context.and_then(|ctx| KeyBindingContextPredicate::parse(ctx).ok().map(Rc::new))
}

pub fn apply_keybindings(store: &KeymapStore, cx: &mut App) {
    let previous = cx
        .try_global::<ActiveKeymapGlobal>()
        .map(|g| g.applied.clone())
        .unwrap_or_default();

    let mut bindings: Vec<KeyBinding> = Vec::new();
    for (old_ks, old_ctx) in previous {
        let predicate = parse_context_predicate(old_ctx);
        if let Ok(binding) =
            KeyBinding::load(&old_ks, Box::new(NoAction {}), predicate, false, None, cx)
        {
            bindings.push(binding);
        }
    }

    let mut next_applied: Vec<(String, Option<&'static str>)> = Vec::new();
    for spec in ACTION_REGISTRY {
        let predicate = parse_context_predicate(spec.context);
        for ks in store.effective_keystrokes(spec.id) {
            let gpui_ks = gpui_binding_string(&ks);
            if let Ok(binding) = KeyBinding::load(
                &gpui_ks,
                (spec.build_action)(),
                predicate.clone(),
                false,
                None,
                cx,
            ) {
                bindings.push(binding);
                next_applied.push((gpui_ks, spec.context));
            }
        }
    }

    let settings_ks = if is_macos_platform() {
        "cmd-,"
    } else {
        "ctrl-,"
    };
    if let Ok(binding) =
        KeyBinding::load(settings_ks, Box::new(OpenSettings), None, false, None, cx)
    {
        bindings.push(binding);
    }

    #[cfg(debug_assertions)]
    {
        let inspector_ks = if is_macos_platform() {
            "cmd-alt-i"
        } else {
            "ctrl-alt-i"
        };
        if let Ok(binding) = KeyBinding::load(
            inspector_ks,
            Box::new(ToggleInspector),
            None,
            false,
            None,
            cx,
        ) {
            bindings.push(binding);
        }
    }

    cx.bind_keys(bindings);
    cx.set_global(ActiveKeymapGlobal {
        store: store.clone(),
        applied: next_applied,
    });
}

/// Maps a plugin [`githunk_plugin_api::KeybindingContext`] to a GPUI keymap
/// context predicate string.
pub fn plugin_keybinding_context_str(
    ctx: githunk_plugin_api::KeybindingContext,
) -> Option<&'static str> {
    match ctx {
        githunk_plugin_api::KeybindingContext::Global => None,
        githunk_plugin_api::KeybindingContext::ActiveRepo => Some("Workspace"),
        githunk_plugin_api::KeybindingContext::DiffFocus => Some("Diff"),
        githunk_plugin_api::KeybindingContext::BottomPanelOpen => Some("BottomPanel"),
        githunk_plugin_api::KeybindingContext::SidebarFocus => Some("Sidebar"),
    }
}

/// Resolves the effective keystrokes for a plugin command ID, honoring any user
/// override or unbind stored in [`KeymapStore`].
pub fn effective_plugin_keystrokes(
    command_id: &str,
    default_spec: &githunk_plugin_api::KeybindingSpec,
    store: &KeymapStore,
) -> Vec<String> {
    if let Some(ov) = store.bindings.get(command_id) {
        if ov.unbound {
            return Vec::new();
        }
        return ov.keystrokes.clone();
    }
    vec![
        default_spec
            .effective_keystroke(is_macos_platform())
            .to_owned(),
    ]
}

#[derive(Default)]
struct ActivePluginKeymapGlobal {
    applied: Vec<(String, Option<&'static str>)>,
}

impl Global for ActivePluginKeymapGlobal {}

/// Registers plugin-declared keybindings and customizable [`githunk_plugin_api::PluginShortcutSpec`]s
/// (with user overrides/unbinds from [`KeymapStore`]) into GPUI's keymap using
/// [`crate::actions::DispatchCommand`]. Previously applied plugin bindings are shadowed with
/// `NoAction` before applying the updated set so live rebinding/unbinding works.
pub fn apply_plugin_keybindings(
    command_specs: &[(String, githunk_plugin_api::KeybindingSpec)],
    shortcut_specs: &[githunk_plugin_api::PluginShortcutSpec],
    store: &KeymapStore,
    cx: &mut App,
) {
    let previous = cx
        .try_global::<ActivePluginKeymapGlobal>()
        .map(|g| g.applied.clone())
        .unwrap_or_default();

    let mut bindings: Vec<KeyBinding> = Vec::new();
    for (old_ks, old_ctx) in previous {
        let predicate = parse_context_predicate(old_ctx);
        if let Ok(binding) =
            KeyBinding::load(&old_ks, Box::new(NoAction {}), predicate, false, None, cx)
        {
            bindings.push(binding);
        }
    }

    let mut seen_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut next_applied: Vec<(String, Option<&'static str>)> = Vec::new();

    for spec in shortcut_specs {
        seen_ids.insert(spec.command_id.clone());
        let ctx_str = plugin_keybinding_context_str(spec.context);
        let predicate = parse_context_predicate(ctx_str);
        for keystroke in store.effective_plugin_shortcut_keystrokes(spec) {
            let gpui_ks = gpui_binding_string(&keystroke);
            if let Ok(binding) = KeyBinding::load(
                &gpui_ks,
                Box::new(crate::actions::DispatchCommand::new(
                    spec.command_id.clone(),
                )),
                predicate.clone(),
                false,
                None,
                cx,
            ) {
                bindings.push(binding);
                next_applied.push((gpui_ks, ctx_str));
            }
        }
    }

    for (command_id, spec) in command_specs {
        if seen_ids.contains(command_id) {
            continue;
        }
        let ctx_str = plugin_keybinding_context_str(spec.context);
        let predicate = parse_context_predicate(ctx_str);
        for keystroke in effective_plugin_keystrokes(command_id, spec, store) {
            let gpui_ks = gpui_binding_string(&keystroke);
            if let Ok(binding) = KeyBinding::load(
                &gpui_ks,
                Box::new(crate::actions::DispatchCommand::new(command_id.clone())),
                predicate.clone(),
                false,
                None,
                cx,
            ) {
                bindings.push(binding);
                next_applied.push((gpui_ks, ctx_str));
            }
        }
    }

    if !bindings.is_empty() {
        cx.bind_keys(bindings);
    }
    cx.set_global(ActivePluginKeymapGlobal {
        applied: next_applied,
    });
}

/// Parses a canonical or user-supplied keybinding string into an owned GPUI
/// `Keystroke` suitable for `Kbd::new`.
pub fn parse_keystroke(raw: &str) -> Option<Keystroke> {
    let normalized = normalize_binding_string(raw)?;
    let mut modifiers = gpui_kit::Modifiers::default();
    let mut parts = normalized.split('-').peekable();
    let mut key_parts: Vec<&str> = Vec::new();
    while let Some(part) = parts.next() {
        let has_more = parts.peek().is_some();
        if has_more && key_parts.is_empty() {
            match part {
                "ctrl" => {
                    modifiers.control = true;
                    continue;
                }
                "alt" => {
                    modifiers.alt = true;
                    continue;
                }
                "shift" => {
                    modifiers.shift = true;
                    continue;
                }
                "cmd" => {
                    modifiers.platform = true;
                    continue;
                }
                _ => {}
            }
        }
        key_parts.push(part);
    }
    let key = if normalized.ends_with("--") {
        "-".to_owned()
    } else {
        key_parts.join("-")
    };
    if key.is_empty() {
        return None;
    }
    Some(Keystroke {
        modifiers,
        key,
        key_char: None,
    })
}

/// Builds a single GPUI `Kbd` element for a canonical keybinding string, using
/// platform-native formatting in canonical modifier order.
pub fn kbd_for_binding(raw: &str) -> gpui_kit::component::kbd::Kbd {
    gpui_kit::component::kbd::Kbd::label(format_keystroke_for_display(raw))
}

/// Renders a keybinding as individual outlined keycaps separated by a tight gap
/// (e.g. `[⌥] [⌘] [A]` on macOS or `[Ctrl] [Shift] [A]` on Windows/Linux).
pub fn kbd_keycaps_for_binding(raw: &str) -> gpui_kit::AnyElement {
    use gpui_kit::component::h_flex;
    use gpui_kit::prelude::*;

    let tokens = keycap_tokens_for_binding(raw);
    h_flex()
        .items_center()
        .gap_1()
        .children(
            tokens
                .into_iter()
                .map(|token| gpui_kit::component::kbd::Kbd::label(token).outline()),
        )
        .into_any_element()
}

/// Returns the formatted primary shortcut for `action_id` from the live
/// `KeymapStore` (or `None` if unbound).
pub fn display_shortcut(action_id: &str, cx: &App) -> Option<SharedString> {
    let primary = match cx.try_global::<ActiveKeymapGlobal>() {
        Some(global) => global.store.primary_keystroke(action_id),
        None => KeymapStore::default().primary_keystroke(action_id),
    }?;
    Some(SharedString::from(format_keystroke_for_display(&primary)))
}

/// Returns the formatted primary shortcut for a plugin command from the live
/// `KeymapStore`, honoring user overrides and unbinds.
pub fn display_plugin_shortcut(
    command_id: &str,
    default_keybinding: Option<&githunk_plugin_api::KeybindingSpec>,
    plugin_shortcuts: &[githunk_plugin_api::PluginShortcutSpec],
    cx: &App,
) -> Option<SharedString> {
    let default_store = KeymapStore::default();
    let store = cx
        .try_global::<ActiveKeymapGlobal>()
        .map(|global| &global.store)
        .unwrap_or(&default_store);
    let primary = if let Some(spec) = plugin_shortcuts
        .iter()
        .find(|spec| spec.command_id == command_id)
    {
        store.primary_plugin_shortcut_keystroke(spec)
    } else if let Some(override_entry) = store.bindings.get(command_id) {
        if override_entry.unbound {
            None
        } else {
            override_entry.keystrokes.first().cloned()
        }
    } else {
        default_keybinding
            .and_then(|kb| normalize_binding_string(kb.effective_keystroke(is_macos_platform())))
    }?;
    Some(SharedString::from(format_keystroke_for_display(&primary)))
}

/// Appends a formatted shortcut suffix (`" (⇧⌘P)"`) to `label` when present.
pub fn append_shortcut_to_tooltip(label: impl Into<String>, shortcut: Option<&str>) -> String {
    let label = label.into();
    match shortcut {
        Some(ks) if !ks.is_empty() => format!("{label} ({ks})"),
        _ => label,
    }
}

/// Formats a tooltip by appending the live shortcut for built-in `action_id`.
pub fn format_tooltip_with_shortcut(
    label: impl Into<String>,
    action_id: &str,
    cx: &App,
) -> String {
    let shortcut = display_shortcut(action_id, cx);
    append_shortcut_to_tooltip(label, shortcut.as_deref())
}

/// Formats the Command Palette tooltip using live shortcuts for
/// `view.command_palette` and `view.file_palette`.
pub fn format_command_palette_tooltip(cx: &App) -> String {
    let cmd_part = format_tooltip_with_shortcut(
        crate::t!("command_palette.title").to_string(),
        "view.command_palette",
        cx,
    );
    let file_part = format_tooltip_with_shortcut(
        crate::t!("settings.keymap.action.file_palette").to_string(),
        "view.file_palette",
        cx,
    );
    format!("{cmd_part} · {file_part}")
}

/// Registers standard scoped navigation/search/editor keybindings shared by
/// both Desktop and Web runtimes (`CommitSearch`, `SidebarSearch`, `DiffSearch`,
/// `CodeCursorView`).
pub fn bind_default_context_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", NextCommitSearchMatch, Some("CommitSearch")),
        KeyBinding::new(
            "shift-enter",
            PreviousCommitSearchMatch,
            Some("CommitSearch"),
        ),
        KeyBinding::new("escape", ClearCommitSearch, Some("CommitSearch")),
        KeyBinding::new("escape", ClearSidebarSearch, Some("SidebarSearch")),
        KeyBinding::new("enter", NextDiffSearchMatch, Some("DiffSearch")),
        KeyBinding::new("shift-enter", PreviousDiffSearchMatch, Some("DiffSearch")),
        KeyBinding::new("escape", CloseDiffSearch, Some("DiffSearch")),
        KeyBinding::new("up", CodeCursorUp, Some("CodeCursorView")),
        KeyBinding::new("down", CodeCursorDown, Some("CodeCursorView")),
    ]);
}

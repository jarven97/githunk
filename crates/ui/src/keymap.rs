//! Central action registry, versioned `keymap.json` persistence, dynamic GPUI
//! keybinding application (with `NoAction` shadowing for unbind/rebind),
//! conflict detection, and platform shortcut formatting.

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
    ClearCommitSearch, ClearSidebarSearch, CloseDiff, CloseDiffSearch, CodeCursorDown,
    CodeCursorUp, CommitActive, ConflictRedo, ConflictUndo, DiffDiscardHunk, DiffNextHunk,
    DiffPrevHunk, DiffSelectNextMatch, DiffStageHunk, DiffUnstageHunk, FocusBranchSearch,
    FocusCommitSearch, NextCommitSearchMatch, NextDiffSearchMatch, NextWorkspaceGroup,
    OpenActivity, OpenCommandPalette, OpenFilePalette, OpenRepository, OpenSettings,
    PrevWorkspaceGroup, PreviousCommitSearchMatch, PreviousDiffSearchMatch, Refresh,
    SaveResolvedConflict, ZoomIn, ZoomOut, ZoomReset,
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

pub static ACTION_REGISTRY: &[ActionSpec] = &[
    ActionSpec {
        id: "repo.open",
        category: ActionCategory::Navigation,
        label_key: "settings.keymap.action.open_repository",
        context: Some("GitHunk"),
        default_macos: &["cmd-o"],
        default_other: &["ctrl-o"],
        build_action: || Box::new(OpenRepository),
    },
    ActionSpec {
        id: "view.command_palette",
        category: ActionCategory::Navigation,
        label_key: "settings.keymap.action.command_palette",
        context: None,
        default_macos: &["cmd-shift-p"],
        default_other: &["ctrl-shift-p"],
        build_action: || Box::new(OpenCommandPalette),
    },
    ActionSpec {
        id: "view.file_palette",
        category: ActionCategory::Navigation,
        label_key: "settings.keymap.action.file_palette",
        context: None,
        default_macos: &["cmd-p"],
        default_other: &["ctrl-p"],
        build_action: || Box::new(OpenFilePalette),
    },
    ActionSpec {
        id: "view.activity",
        category: ActionCategory::Navigation,
        label_key: "settings.keymap.action.open_activity",
        context: Some("GitHunk"),
        default_macos: &["cmd-shift-a"],
        default_other: &["ctrl-shift-a"],
        build_action: || Box::new(OpenActivity),
    },
    ActionSpec {
        id: "workspace.prev_group",
        category: ActionCategory::Navigation,
        label_key: "settings.keymap.action.prev_workspace_group",
        context: Some("GitHunk"),
        default_macos: &["cmd-shift-["],
        default_other: &["ctrl-alt-["],
        build_action: || Box::new(PrevWorkspaceGroup),
    },
    ActionSpec {
        id: "workspace.next_group",
        category: ActionCategory::Navigation,
        label_key: "settings.keymap.action.next_workspace_group",
        context: Some("GitHunk"),
        default_macos: &["cmd-shift-]"],
        default_other: &["ctrl-alt-]"],
        build_action: || Box::new(NextWorkspaceGroup),
    },
    ActionSpec {
        id: "git.refresh",
        category: ActionCategory::Git,
        label_key: "settings.keymap.action.refresh",
        context: Some("GitHunk"),
        default_macos: &["cmd-r"],
        default_other: &["ctrl-r"],
        build_action: || Box::new(Refresh),
    },
    ActionSpec {
        id: "git.commit",
        category: ActionCategory::Git,
        label_key: "settings.keymap.action.commit",
        context: Some("GitHunk"),
        default_macos: &["cmd-enter"],
        default_other: &["ctrl-enter"],
        build_action: || Box::new(CommitActive),
    },
    ActionSpec {
        id: "search.commits",
        category: ActionCategory::Search,
        label_key: "settings.keymap.action.search_commits",
        context: Some("GitHunk"),
        default_macos: &["cmd-f"],
        default_other: &["ctrl-f"],
        build_action: || Box::new(FocusCommitSearch),
    },
    ActionSpec {
        id: "search.branches",
        category: ActionCategory::Search,
        label_key: "settings.keymap.action.search_branches",
        context: Some("GitHunk"),
        default_macos: &["cmd-shift-f"],
        default_other: &["ctrl-shift-f"],
        build_action: || Box::new(FocusBranchSearch),
    },
    ActionSpec {
        id: "diff.select_next_match",
        category: ActionCategory::Diff,
        label_key: "settings.keymap.action.diff_select_next_match",
        context: Some("GitHunk"),
        default_macos: &["cmd-d"],
        default_other: &["ctrl-d"],
        build_action: || Box::new(DiffSelectNextMatch),
    },
    ActionSpec {
        id: "diff.next_hunk",
        category: ActionCategory::Diff,
        label_key: "settings.keymap.action.diff_next_hunk",
        context: Some("CodeCursorView"),
        default_macos: &["]"],
        default_other: &["]"],
        build_action: || Box::new(DiffNextHunk),
    },
    ActionSpec {
        id: "diff.prev_hunk",
        category: ActionCategory::Diff,
        label_key: "settings.keymap.action.diff_prev_hunk",
        context: Some("CodeCursorView"),
        default_macos: &["["],
        default_other: &["["],
        build_action: || Box::new(DiffPrevHunk),
    },
    ActionSpec {
        id: "diff.stage_hunk",
        category: ActionCategory::Diff,
        label_key: "settings.keymap.action.diff_stage_hunk",
        context: Some("CodeCursorView"),
        default_macos: &["s"],
        default_other: &["s"],
        build_action: || Box::new(DiffStageHunk),
    },
    ActionSpec {
        id: "diff.unstage_hunk",
        category: ActionCategory::Diff,
        label_key: "settings.keymap.action.diff_unstage_hunk",
        context: Some("CodeCursorView"),
        default_macos: &["u"],
        default_other: &["u"],
        build_action: || Box::new(DiffUnstageHunk),
    },
    ActionSpec {
        id: "diff.discard_hunk",
        category: ActionCategory::Diff,
        label_key: "settings.keymap.action.diff_discard_hunk",
        context: Some("CodeCursorView"),
        default_macos: &["shift-d"],
        default_other: &["shift-d"],
        build_action: || Box::new(DiffDiscardHunk),
    },
    ActionSpec {
        id: "diff.close",
        category: ActionCategory::Diff,
        label_key: "settings.keymap.action.close_diff",
        context: Some("GitHunk"),
        default_macos: &["escape"],
        default_other: &["escape"],
        build_action: || Box::new(CloseDiff),
    },
    ActionSpec {
        id: "conflict.save",
        category: ActionCategory::Diff,
        label_key: "settings.keymap.action.save_conflict",
        context: Some("GitHunk"),
        default_macos: &["cmd-s"],
        default_other: &["ctrl-s"],
        build_action: || Box::new(SaveResolvedConflict),
    },
    ActionSpec {
        id: "conflict.undo",
        category: ActionCategory::Diff,
        label_key: "settings.keymap.action.conflict_undo",
        context: Some("CodeCursorView"),
        default_macos: &["cmd-z"],
        default_other: &["ctrl-z"],
        build_action: || Box::new(ConflictUndo),
    },
    ActionSpec {
        id: "conflict.redo",
        category: ActionCategory::Diff,
        label_key: "settings.keymap.action.conflict_redo",
        context: Some("CodeCursorView"),
        default_macos: &["cmd-shift-z"],
        default_other: &["ctrl-shift-z"],
        build_action: || Box::new(ConflictRedo),
    },
    ActionSpec {
        id: "view.zoom_in",
        category: ActionCategory::View,
        label_key: "settings.keymap.action.zoom_in",
        context: None,
        default_macos: &["cmd-="],
        default_other: &["ctrl-="],
        build_action: || Box::new(ZoomIn),
    },
    ActionSpec {
        id: "view.zoom_out",
        category: ActionCategory::View,
        label_key: "settings.keymap.action.zoom_out",
        context: None,
        default_macos: &["cmd--"],
        default_other: &["ctrl--"],
        build_action: || Box::new(ZoomOut),
    },
    ActionSpec {
        id: "view.zoom_reset",
        category: ActionCategory::View,
        label_key: "settings.keymap.action.zoom_reset",
        context: None,
        default_macos: &["cmd-0"],
        default_other: &["ctrl-0"],
        build_action: || Box::new(ZoomReset),
    },
];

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
            // Drop unknown action IDs gracefully while normalizing valid overrides.
            store.bindings.retain(|id, entry| {
                if action_spec(id).is_none() {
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
            .map(|s| (*s).to_owned())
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
            .map(|s| (*s).to_owned())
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

    /// Detects conflicting effective bindings across registered actions.
    /// Returns a map of `action_id -> conflicting_action_ids`.
    pub fn detect_conflicts(&self) -> HashMap<String, Vec<String>> {
        let mut entries: Vec<(&'static str, Option<&'static str>, String)> = Vec::new();
        for spec in ACTION_REGISTRY {
            for ks in self.effective_keystrokes(spec.id) {
                entries.push((spec.id, spec.context, ks));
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
                    let list_a = conflicts.entry((*id_a).to_owned()).or_default();
                    if !list_a.iter().any(|existing| existing == id_b) {
                        list_a.push((*id_b).to_owned());
                    }
                    let list_b = conflicts.entry((*id_b).to_owned()).or_default();
                    if !list_b.iter().any(|existing| existing == id_a) {
                        list_b.push((*id_a).to_owned());
                    }
                }
            }
        }
        conflicts
    }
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

/// Converts a live GPUI `Keystroke` captured in the Settings Key Recorder into
/// a canonical binding string. Returns `None` for bare modifier presses.
pub fn keystroke_to_binding_string(ks: &Keystroke) -> Option<String> {
    let key = ks.key.to_ascii_lowercase();
    if key.is_empty() || is_bare_modifier_key(&key) {
        return None;
    }
    let mut parts: Vec<&str> = Vec::with_capacity(5);
    if ks.modifiers.control {
        parts.push("ctrl");
    }
    if ks.modifiers.alt {
        parts.push("alt");
    }
    if ks.modifiers.shift {
        parts.push("shift");
    }
    if ks.modifiers.platform {
        parts.push("cmd");
    }
    parts.push(&key);
    Some(parts.join("-"))
}

/// Formats a canonical binding string for platform-native UI display
/// (e.g. `"cmd-shift-a"` -> `"⌘⇧A"` on macOS, `"ctrl-shift-a"` -> `"Ctrl+Shift+A"` elsewhere).
pub fn format_keystroke_for_display(raw: &str) -> String {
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

    if is_macos_platform() {
        let mut out = String::new();
        if ctrl {
            out.push('⌃');
        }
        if alt {
            out.push('⌥');
        }
        if shift {
            out.push('⇧');
        }
        if cmd {
            out.push('⌘');
        }
        out.push_str(&format_key_name(key, true));
        out
    } else {
        let mut parts: Vec<String> = Vec::new();
        if ctrl {
            parts.push("Ctrl".to_owned());
        }
        if alt {
            parts.push("Alt".to_owned());
        }
        if shift {
            parts.push("Shift".to_owned());
        }
        if cmd {
            parts.push("Meta".to_owned());
        }
        parts.push(format_key_name(key, false));
        parts.join("+")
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
            if let Ok(binding) = KeyBinding::load(
                &ks,
                (spec.build_action)(),
                predicate.clone(),
                false,
                None,
                cx,
            ) {
                bindings.push(binding);
                next_applied.push((ks, spec.context));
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
        githunk_plugin_api::KeybindingContext::DiffFocus => Some("DiffView"),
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

/// Registers plugin-declared default keybindings (with user overrides from
/// [`KeymapStore`]) into GPUI's keymap using [`DispatchCommand`].
pub fn apply_plugin_keybindings(
    specs: &[(String, githunk_plugin_api::KeybindingSpec)],
    store: &KeymapStore,
    cx: &mut App,
) {
    let mut bindings: Vec<KeyBinding> = Vec::new();
    for (command_id, spec) in specs {
        let predicate = parse_context_predicate(plugin_keybinding_context_str(spec.context));
        for keystroke in effective_plugin_keystrokes(command_id, spec, store) {
            if let Ok(binding) = KeyBinding::load(
                &keystroke,
                Box::new(crate::actions::DispatchCommand::new(command_id.clone())),
                predicate.clone(),
                false,
                None,
                cx,
            ) {
                bindings.push(binding);
            }
        }
    }
    if !bindings.is_empty() {
        cx.bind_keys(bindings);
    }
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

/// Builds a GPUI `Kbd` element for a canonical keybinding string, using
/// platform-native keycap rendering (`⌘⇧P` on macOS, `Ctrl+Shift+P` elsewhere).
pub fn kbd_for_binding(raw: &str) -> gpui_kit::component::kbd::Kbd {
    match parse_keystroke(raw) {
        Some(stroke) => gpui_kit::component::kbd::Kbd::new(stroke),
        None => gpui_kit::component::kbd::Kbd::label(format_keystroke_for_display(raw)),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keymap_store_round_trips_override_and_unbound() {
        let dir = std::env::temp_dir().join(format!("githunk-keymap-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("keymap.json");

        let mut store = KeymapStore::default();
        assert!(store.set_keystroke("git.refresh", "Shift-Cmd-R"));
        assert!(store.unbind("view.activity"));
        assert!(store.is_customized("git.refresh"));
        assert!(store.is_unbound("view.activity"));
        assert_eq!(
            store.effective_keystrokes("git.refresh"),
            vec!["shift-cmd-r"]
        );
        assert!(store.effective_keystrokes("view.activity").is_empty());

        store.save(&path).expect("save keymap.json");
        let loaded = KeymapStore::load(&path);
        assert_eq!(loaded, store);
        assert_eq!(loaded.version, KEYMAP_SCHEMA_VERSION);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn conflict_detection_flags_overlapping_contexts_and_ignores_disjoint_contexts() {
        let mut store = KeymapStore::default();
        // Bind git.refresh to the same keystroke as repo.open (both in "GitHunk" context).
        let open_key = store.primary_keystroke("repo.open").unwrap();
        assert!(store.set_keystroke("git.refresh", &open_key));
        let conflicts = store.detect_conflicts();
        assert!(
            conflicts
                .get("git.refresh")
                .is_some_and(|list| list.contains(&"repo.open".to_owned()))
        );
        assert!(
            conflicts
                .get("repo.open")
                .is_some_and(|list| list.contains(&"git.refresh".to_owned()))
        );

        // Resetting resolves the conflict.
        assert!(store.reset_action("git.refresh"));
        let after = store.detect_conflicts();
        assert!(!after.contains_key("git.refresh"));
    }

    #[test]
    fn normalize_and_format_handles_dash_and_modifiers() {
        assert_eq!(normalize_binding_string("Cmd--").as_deref(), Some("cmd--"));
        assert_eq!(
            normalize_binding_string("Shift-Ctrl-P").as_deref(),
            Some("ctrl-shift-p")
        );
        assert_eq!(normalize_binding_string("shift"), None);
        #[cfg(target_os = "macos")]
        {
            assert_eq!(format_keystroke_for_display("cmd-shift-a"), "⇧⌘A");
            assert_eq!(format_keystroke_for_display("cmd-enter"), "⌘↵");
            assert_eq!(format_keystroke_for_display("cmd--"), "⌘-");
        }
    }

    #[test]
    fn diff_hunk_actions_are_registered_in_code_cursor_context_without_conflicts() {
        let store = KeymapStore::default();
        for id in [
            "diff.next_hunk",
            "diff.prev_hunk",
            "diff.stage_hunk",
            "diff.unstage_hunk",
            "diff.discard_hunk",
        ] {
            let spec = action_spec(id).expect("diff hunk action spec must exist");
            assert_eq!(spec.category, ActionCategory::Diff);
            assert_eq!(spec.context, Some("CodeCursorView"));
            assert!(!store.effective_keystrokes(id).is_empty());
        }
        assert!(store.detect_conflicts().is_empty());
    }

    #[test]
    fn every_action_has_a_single_default_shortcut_per_platform() {
        let store = KeymapStore::default();
        for spec in ACTION_REGISTRY {
            assert_eq!(
                spec.default_macos.len(),
                1,
                "action {} must have exactly one default macOS shortcut",
                spec.id
            );
            assert_eq!(
                spec.default_other.len(),
                1,
                "action {} must have exactly one default non-macOS shortcut",
                spec.id
            );
            assert_eq!(
                store.effective_keystrokes(spec.id).len(),
                1,
                "action {} must resolve to a single default keystroke",
                spec.id
            );
        }
    }

    #[test]
    fn parse_keystroke_handles_modifiers_dash_and_single_keys() {
        let cmd_shift_p = parse_keystroke("cmd-shift-p").expect("parse cmd-shift-p");
        assert!(cmd_shift_p.modifiers.platform && cmd_shift_p.modifiers.shift);
        assert_eq!(cmd_shift_p.key, "p");

        let cmd_minus = parse_keystroke("cmd--").expect("parse cmd--");
        assert!(cmd_minus.modifiers.platform);
        assert_eq!(cmd_minus.key, "-");

        let bracket = parse_keystroke("]").expect("parse ]");
        assert!(!bracket.modifiers.modified());
        assert_eq!(bracket.key, "]");

        assert!(parse_keystroke("shift").is_none());
        assert!(parse_keystroke("").is_none());
    }
}

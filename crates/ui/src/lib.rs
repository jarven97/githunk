#![cfg_attr(test, allow(dead_code))]

rust_i18n::i18n!("locales", fallback = "en");

pub mod actions;
pub mod assets;
pub mod host;
pub mod i18n;
pub mod keymap;
pub mod review;
pub mod settings;
pub mod state;
pub mod sync_registry;
pub mod themes;
pub mod types;
pub mod ui;

pub use host::{
    CommandPalettePresentation, RefreshNativeMenusCallback, ShellPlatformCallbacks,
    SyncRecentReposCallback, UpdateGlobalHotkeyCallback, WarmupEnvironmentCallback,
    WindowChromeOptions, WorkspaceHost, WorkspaceHostAdapter,
};
pub use rust_i18n::t;
pub use types::{
    AppTabId, BASE_REM_SIZE, BottomPanelTab, CommitGraphColumn, CommitHistoryAction,
    CurrentCodeDiffFontSize, CurrentUiZoom, DEFAULT_APP_FONT_SIZE, DragInsertSide,
    SIDEBAR_COLLAPSE_SLACK, SIDEBAR_COLLAPSE_THRESHOLD, SIDEBAR_DEFAULT_WIDTH, SIDEBAR_MAX_WIDTH,
    SIDEBAR_RAIL_WIDTH, SettingsSection, base_code_diff_font_size_f32, current_code_diff_font_size,
    current_code_diff_font_size_f32, current_ui_zoom, layout_history_graph_with_colors,
    new_repo_id,
};

/// Hook invoked before syntax-highlighting a file in the diff/preview viewer.
/// On Desktop native builds, the host can register extra Tree-sitter languages
/// via [`set_extra_languages_hook`]. On WebAssembly, syntax highlighting uses
/// `gpui-kit`'s built-in non-tree-sitter highlighter.
static EXTRA_LANGUAGES_HOOK: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

pub fn set_extra_languages_hook(hook: fn()) {
    let _ = EXTRA_LANGUAGES_HOOK.set(hook);
}

pub(crate) fn register_extra_languages() {
    if let Some(hook) = EXTRA_LANGUAGES_HOOK.get() {
        hook();
    }
}

type CommitBodyLoader = fn(&githunk_git_types::RepoContext, [u8; 20]) -> Option<String>;
static COMMIT_BODY_LOADER_HOOK: std::sync::OnceLock<CommitBodyLoader> = std::sync::OnceLock::new();

pub fn set_commit_body_loader_hook(hook: CommitBodyLoader) {
    let _ = COMMIT_BODY_LOADER_HOOK.set(hook);
}

pub(crate) fn has_commit_body_loader() -> bool {
    COMMIT_BODY_LOADER_HOOK.get().is_some()
}

pub(crate) fn load_commit_body(
    context: &githunk_git_types::RepoContext,
    oid: [u8; 20],
) -> Option<String> {
    COMMIT_BODY_LOADER_HOOK
        .get()
        .and_then(|loader| loader(context, oid))
}

pub fn format_line_range_label(start: usize, end: usize) -> String {
    let lo = start.min(end).max(1);
    let hi = start.max(end).max(lo);
    if hi > lo {
        format!("L{lo}–L{hi}")
    } else {
        format!("L{lo}")
    }
}

// Internal compatibility shims for moved desktop modules that reference `crate::app::*` or `crate::workspaces::*`.
pub(crate) mod app {
    pub(crate) use crate::format_line_range_label;
    pub(crate) use crate::register_extra_languages;
    pub(crate) use crate::review;
    pub(crate) use crate::types::{
        SIDEBAR_COLLAPSE_THRESHOLD, SIDEBAR_MAX_WIDTH, SIDEBAR_RAIL_WIDTH,
        current_code_diff_font_size, current_code_diff_font_size_f32, current_ui_zoom,
        layout_history_graph_with_colors,
    };
}

pub(crate) mod workspaces {
    pub(crate) use crate::types::new_repo_id;
}

#![cfg_attr(test, allow(dead_code))]

rust_i18n::i18n!("locales", fallback = "en");

pub mod actions;
pub mod assets;
pub mod host;
pub mod i18n;
pub mod keymap;
pub mod settings;
pub mod state;
pub mod sync_registry;
pub mod syntax;
pub mod themes;
pub mod types;
pub mod ui;

pub use host::{
    CommandPalettePresentation, RefreshNativeMenusCallback, ShellPlatformCallbacks,
    SyncRecentReposCallback, UpdateGlobalHotkeyCallback, WarmupEnvironmentCallback,
    WindowChromeOptions, WorkspaceHost, WorkspaceHostAdapter,
};
pub use rust_i18n::t;
pub use settings::{
    BranchSortOrder, BranchViewMode, SidebarPlacement, StandaloneTabBarSide, TabBarPlacement,
};
pub use syntax::highlight_source_with_injections;
pub use types::{
    AppTabId, BASE_REM_SIZE, BottomPanelTab, CommitGraphColumn, CommitHistoryAction,
    CurrentCodeDiffFontSize, CurrentUiZoom, DEFAULT_APP_FONT_SIZE, DragInsertSide,
    SIDEBAR_COLLAPSE_SLACK, SIDEBAR_COLLAPSE_THRESHOLD, SIDEBAR_DEFAULT_WIDTH, SIDEBAR_MAX_WIDTH,
    SIDEBAR_RAIL_WIDTH, SettingsSection, VERTICAL_TAB_BAR_DEFAULT_WIDTH,
    VERTICAL_TAB_BAR_MAX_WIDTH, VERTICAL_TAB_BAR_MIN_WIDTH, VERTICAL_TAB_BAR_RAIL_WIDTH,
    base_code_diff_font_size_f32, current_code_diff_font_size, current_code_diff_font_size_f32,
    current_ui_zoom, layout_history_graph_with_colors, new_repo_id,
};

/// Registers built-in SCSS/Vue Tree-sitter grammars and wires `githunk-diff`'s
/// lazy syntax hook so diff/preview viewers automatically pick them up on
/// native targets (no-op on WebAssembly).
pub fn register_extra_languages() {
    githunk_diff::set_extra_languages_hook(syntax::register_extra_languages);
    syntax::register_extra_languages();
}

pub use githunk_core::format_line_range_label;

// Internal compatibility shims for moved desktop modules that reference `crate::app::*` or `crate::workspaces::*`.
pub(crate) mod app {
    pub(crate) use crate::register_extra_languages;
    pub(crate) use crate::types::{
        SIDEBAR_COLLAPSE_THRESHOLD, SIDEBAR_MAX_WIDTH, SIDEBAR_RAIL_WIDTH,
        current_code_diff_font_size, current_ui_zoom, layout_history_graph_with_colors,
    };
}

pub(crate) mod workspaces {
    pub(crate) use crate::types::new_repo_id;
}

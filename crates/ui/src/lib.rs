#![cfg_attr(test, allow(dead_code))]

rust_i18n::i18n!("locales", fallback = "en");

pub mod actions;
pub mod assets;
pub mod fonts;
pub mod host;
pub mod i18n;
pub mod keymap;
pub mod settings;
pub mod state;
pub mod sync_registry;
pub mod syntax;
pub use githunk_theme as themes;
pub mod types;
pub mod ui;

pub use host::{
    CommandPalettePresentation, RefreshNativeMenusCallback, ShellPlatformCallbacks,
    SyncRecentReposCallback, UpdateGlobalHotkeyCallback, WarmupEnvironmentCallback, WorkspaceHost,
    WorkspaceHostAdapter,
};
pub use rust_i18n::t;
pub use settings::{
    BranchSortOrder, BranchViewMode, SidebarPlacement, StandaloneTabBarSide, TabBarPlacement,
};
pub use syntax::highlight_source;
pub use types::{
    AppTabId, BASE_REM_SIZE, BottomPanelTab, CommitGraphColumn, CommitHistoryAction,
    CurrentCodeDiffFontSize, CurrentCodeFontFamily, CurrentUiZoom, DEFAULT_APP_FONT_SIZE,
    DragInsertSide, SIDEBAR_COLLAPSE_SLACK, SIDEBAR_COLLAPSE_THRESHOLD, SIDEBAR_DEFAULT_WIDTH,
    SIDEBAR_MAX_WIDTH, SIDEBAR_RAIL_WIDTH, SettingsSection, VERTICAL_TAB_BAR_DEFAULT_WIDTH,
    VERTICAL_TAB_BAR_MAX_WIDTH, VERTICAL_TAB_BAR_MIN_WIDTH, VERTICAL_TAB_BAR_RAIL_WIDTH,
    base_code_diff_font_size_f32, current_code_diff_font_size, current_code_diff_font_size_f32,
    current_code_font_family, current_ui_zoom, layout_history_graph_with_colors, new_repo_id,
};

pub use githunk_core::format_line_range_label;

#[cfg(test)]
static TEST_LOCALE_LOCK: std::sync::RwLock<()> = std::sync::RwLock::new(());

#[cfg(test)]
pub(crate) struct TestLocaleWriteGuard(
    #[allow(dead_code)] std::sync::RwLockWriteGuard<'static, ()>,
);

#[cfg(test)]
impl Drop for TestLocaleWriteGuard {
    fn drop(&mut self) {
        rust_i18n::set_locale("en");
    }
}

/// Shared read guard for UI tests whose layout depends on stable `rust_i18n` locale.
#[cfg(test)]
pub(crate) fn lock_locale_read_for_test() -> std::sync::RwLockReadGuard<'static, ()> {
    TEST_LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner())
}

/// Exclusive write guard for tests that mutate the global `rust_i18n` locale.
/// Restores `"en"` automatically on drop.
#[cfg(test)]
pub(crate) fn lock_locale_write_for_test() -> TestLocaleWriteGuard {
    TestLocaleWriteGuard(TEST_LOCALE_LOCK.write().unwrap_or_else(|e| e.into_inner()))
}

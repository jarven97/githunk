mod app_log_view;
mod log_viewer;
mod panel;
mod plugin;
mod repo_log;

rust_i18n::i18n!("locales", fallback = "en");

pub fn set_locale(locale: &str) {
    rust_i18n::set_locale(locale);
}

pub use app_log_view::{AppLogCache, build_app_log_cache};
pub use panel::{AppLogFilter, ReflogRecoveryAction};
pub use plugin::{
    LOG_PANEL_APP_LOG_TAB_ID, LOG_PANEL_PLUGIN_ID, LOG_PANEL_REFLOG_TAB_ID,
    LOG_PANEL_REPO_LOG_TAB_ID, LogOpenAppCommand, LogOpenReflogCommand, LogOpenRepoCommand,
    LogPanelPlugin, LogTogglePanelCommand,
};
pub use repo_log::{RepoLogCache, build_repo_log_cache};

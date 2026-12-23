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
pub use panel::{DraggedTerminalTab, render as render_log_panel, render_list_body};
pub use plugin::{LogOpenAppCommand, LogOpenReflogCommand, LogOpenRepoCommand, LogPanelPlugin};
pub use repo_log::{RepoLogCache, build_repo_log_cache};

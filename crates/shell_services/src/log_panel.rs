//! Plugin runtime contract for the bottom Log Panel (`Terminal`, `RepoLog`,
//! `Reflog`, and `AppLog` tabs).

use std::path::PathBuf;
use std::rc::Rc;

use githunk_core::ReflogEntry;
use githunk_plugin_api::ServiceKey;
use gpui_kit::{
    AnyElement, App, Bounds, Pixels, Point, ScrollHandle, UniformListScrollHandle, Window,
};

pub const LOG_PANEL_PLUGIN_ID: &str = "log_panel";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LogPanelTabKind {
    Terminal,
    #[default]
    RepoLog,
    Reflog,
    AppLog,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogPanelDragSide {
    Before,
    After,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LogPanelAppLogFilter {
    #[default]
    All,
    Warnings,
    Errors,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogPanelReflogAction {
    Checkout,
    CreateBranch(String),
    ResetMixed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogPanelTerminalTab {
    pub id: u64,
    pub title: String,
}

pub type LogPanelSelectTabCallback = Rc<dyn Fn(LogPanelTabKind, &mut Window, &mut App)>;
pub type LogPanelWindowCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type LogPanelToggleFilterCallback = Rc<dyn Fn(bool, &mut App)>;
pub type LogPanelSelectAppLogFilterCallback = Rc<dyn Fn(LogPanelAppLogFilter, &mut App)>;
pub type LogPanelToggleEntryCallback = Rc<dyn Fn(u64, &mut App)>;
pub type LogPanelClearRepoLogCallback = Rc<dyn Fn(Vec<PathBuf>, &mut App)>;
pub type LogPanelClearAppLogCallback = Rc<dyn Fn(&mut App)>;
pub type LogPanelOpenDirCallback = Rc<dyn Fn(&PathBuf)>;
pub type LogPanelTerminalIndexCallback = Rc<dyn Fn(usize, &mut Window, &mut App)>;
pub type LogPanelTerminalDragIndicatorCallback =
    Rc<dyn Fn(Option<(u64, LogPanelDragSide)>, &mut App)>;
pub type LogPanelTerminalDragAutoScrollCallback =
    Rc<dyn Fn(Point<Pixels>, Bounds<Pixels>, &mut App)>;
pub type LogPanelTerminalDropCallback = Rc<dyn Fn(u64, u64, &mut App)>;
pub type LogPanelTerminalDropIndicatorCallback = Rc<dyn Fn(u64, &mut App)>;
pub type LogPanelReflogActionCallback = Rc<dyn Fn([u8; 20], LogPanelReflogAction, &mut App)>;
pub type LogPanelReflogRefreshCallback = Rc<dyn Fn(&mut App)>;

pub struct LogPanelRenderInput<'a> {
    pub active_tab: LogPanelTabKind,
    pub minimized: bool,
    pub has_repo: bool,
    pub terminal: Option<AnyElement>,
    pub terminal_tabs: Vec<LogPanelTerminalTab>,
    pub active_terminal_index: usize,
    pub terminal_tabs_scroll: ScrollHandle,
    pub terminal_tab_drag_indicator: Option<(u64, LogPanelDragSide)>,
    pub repo_log_directories: Vec<PathBuf>,
    pub repo_log_errors_only: bool,
    pub repo_log_expanded_entry: Option<u64>,
    pub repo_log_scroll: UniformListScrollHandle,
    pub reflog_entries: &'a [ReflogEntry],
    pub reflog_loading: bool,
    pub reflog_error: Option<&'a str>,
    pub reflog_scroll: ScrollHandle,
    pub app_log_filter: LogPanelAppLogFilter,
    pub app_log_scroll: UniformListScrollHandle,
    pub cached_list_body: Option<AnyElement>,
}

pub struct LogPanelHostCallbacks {
    pub on_select_tab: LogPanelSelectTabCallback,
    pub on_toggle_minimize: LogPanelWindowCallback,
    pub on_close: LogPanelWindowCallback,
    pub on_new_terminal: LogPanelWindowCallback,
    pub on_select_terminal: LogPanelTerminalIndexCallback,
    pub on_close_terminal: LogPanelTerminalIndexCallback,
    pub on_restart_terminal: LogPanelWindowCallback,
    pub on_clear_terminal: LogPanelWindowCallback,
    pub on_terminal_drag_indicator: LogPanelTerminalDragIndicatorCallback,
    pub on_terminal_drag_auto_scroll: LogPanelTerminalDragAutoScrollCallback,
    pub on_terminal_drop: LogPanelTerminalDropCallback,
    pub on_terminal_drop_indicator: LogPanelTerminalDropIndicatorCallback,
    pub on_set_repo_log_errors_only: LogPanelToggleFilterCallback,
    pub on_toggle_repo_log_entry: LogPanelToggleEntryCallback,
    pub on_clear_repo_log: LogPanelClearRepoLogCallback,
    pub on_refresh_reflog: LogPanelReflogRefreshCallback,
    pub on_reflog_action: LogPanelReflogActionCallback,
    pub on_set_app_log_filter: LogPanelSelectAppLogFilterCallback,
    pub on_clear_app_log: LogPanelClearAppLogCallback,
    pub on_open_dir: LogPanelOpenDirCallback,
}

/// Service provided by the Log Panel plugin to render bottom-panel views and
/// manage background-built log caches outside `githunk-workbench`.
pub trait LogPanelRuntimeService: 'static {
    fn render_panel(
        &self,
        props: LogPanelRenderInput<'_>,
        callbacks: LogPanelHostCallbacks,
        cx: &App,
    ) -> AnyElement;

    fn render_list_body(
        &self,
        props: LogPanelRenderInput<'_>,
        callbacks: LogPanelHostCallbacks,
        cx: &App,
    ) -> AnyElement;

    fn ensure_repo_log_loaded(
        &self,
        directories: Vec<PathBuf>,
        errors_only: bool,
        on_ready: Rc<dyn Fn(&mut App)>,
        cx: &mut App,
    );

    fn ensure_app_log_loaded(
        &self,
        filter: LogPanelAppLogFilter,
        on_ready: Rc<dyn Fn(&mut App)>,
        cx: &mut App,
    );

    fn clear_repo_log_cache(&self);
    fn clear_app_log_cache(&self);
    fn release_hidden_caches(&self);
    fn reset_revisions(&self, reset_repo: bool, reset_app: bool);
}

pub struct LogPanelRuntimeServiceKey;

impl ServiceKey for LogPanelRuntimeServiceKey {
    type Service = dyn LogPanelRuntimeService;
}

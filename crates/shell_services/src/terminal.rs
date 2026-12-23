//! Plugin runtime contract for the integrated terminal panel.

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use githunk_backend::AsyncTerminalExecutor;
use githunk_plugin_api::ServiceKey;
use gpui_kit::{AnyElement, App, EntityId, Window};

use crate::{LogPanelDragSide, LogPanelTerminalTab};

pub const TERMINAL_PLUGIN_ID: &str = "terminal";

pub type TerminalPidInspector = Arc<dyn Fn(&[u32]) -> Vec<String> + Send + Sync>;
pub type TerminalAlertCallback = Rc<dyn Fn(EntityId, &mut App)>;

/// Scoped key identifying a repository tab/worktree terminal session group.
/// `None` identifies the fallback (non-repo / Hub) session group.
pub type TerminalScope = Option<(u64, PathBuf)>;

/// Service provided by `githunk-terminal`'s `TerminalPlugin` so `AppShell`
/// can host integrated terminals without depending on `githunk-terminal`.
pub trait TerminalRuntimeService: 'static {
    fn has_callbacks(&self) -> bool;
    fn set_callbacks(&self, on_notify: Rc<dyn Fn(&mut App)>, on_alert: TerminalAlertCallback);
    fn set_executor(&self, executor: Option<Rc<dyn AsyncTerminalExecutor>>, cx: &mut App);

    fn sync_visibility(&self, visible: bool, scope: TerminalScope, cx: &mut App);
    fn active_tabs_and_view(
        &self,
        scope: TerminalScope,
        dir: PathBuf,
        cx: &mut App,
    ) -> (Vec<LogPanelTerminalTab>, usize, AnyElement);
    fn focus_active(&self, scope: TerminalScope, dir: PathBuf, window: &mut Window, cx: &mut App);
    fn add_session(
        &self,
        scope: TerminalScope,
        dir: PathBuf,
        window: &mut Window,
        cx: &mut App,
    ) -> usize;
    fn select_session(&self, scope: TerminalScope, index: usize, window: &mut Window, cx: &mut App);
    fn close_session(&self, scope: TerminalScope, index: usize, window: &mut Window, cx: &mut App);
    fn reorder_session(
        &self,
        scope: TerminalScope,
        dragged_id: u64,
        target_id: u64,
        side: LogPanelDragSide,
        cx: &mut App,
    ) -> bool;
    fn restart_active(&self, scope: TerminalScope, dir: PathBuf, window: &mut Window, cx: &mut App);
    fn clear_active(&self, scope: TerminalScope, dir: PathBuf, window: &mut Window, cx: &mut App);

    fn session_count(&self, scope: Option<&(u64, PathBuf)>) -> usize;
    fn active_index(&self, scope: Option<&(u64, PathBuf)>) -> usize;
    fn retain_open_tabs(&self, open_tab_ids: &HashSet<u64>);
    fn clear_all_repo_sessions(&self);
    fn clear_fallback_sessions(&self);

    fn is_active_terminal_focused(
        &self,
        scope: Option<&(u64, PathBuf)>,
        window: &Window,
        cx: &App,
    ) -> bool;
    fn is_terminal_entity_focused(&self, entity_id: EntityId, window: &Window, cx: &App) -> bool;

    fn shell_pids_for_tabs(
        &self,
        tab_ids: &HashSet<u64>,
        include_fallback: bool,
        cx: &App,
    ) -> Vec<u32>;
    fn running_commands_sync_for_tabs(
        &self,
        tab_ids: &HashSet<u64>,
        include_fallback: bool,
        cx: &App,
    ) -> Vec<String>;
    fn running_commands_all(&self, cx: &App) -> Vec<String>;
    fn running_commands_for_scope(&self, has_repo: bool, cx: &App) -> Vec<String>;
    fn shell_pids_for_scope(&self, has_repo: bool, cx: &App) -> Vec<u32>;
    fn pid_inspector(&self) -> Option<TerminalPidInspector>;
}

pub struct TerminalRuntimeServiceKey;

impl ServiceKey for TerminalRuntimeServiceKey {
    type Service = dyn TerminalRuntimeService;
}

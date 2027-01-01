use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use githunk_backend::AsyncTerminalExecutor;
use gpui_kit::{App, EntityId, Focusable as _, Window};
#[cfg(any(test, feature = "test-support"))]
use gpui_kit::Entity;

#[cfg(any(test, feature = "test-support"))]
use crate::TerminalView;
use crate::backend::TerminalPidInspector;
use crate::runtime::{TerminalRuntimeController, TerminalScope, TerminalSessionGroup};

impl TerminalRuntimeController {
    pub(crate) fn close_session_by_id(
        &self,
        scope: TerminalScope,
        instance_id: u64,
        window: &mut Window,
        cx: &mut App,
    ) {
        let idx = {
            let state = self.state.borrow();
            state.group(scope.as_ref()).and_then(|group| {
                group
                    .instances
                    .iter()
                    .position(|inst| inst.id == instance_id)
            })
        };
        if let Some(index) = idx {
            self.close_session(scope.clone(), index, window, cx);
            self.sync_visibility(true, scope, cx);
            self.notify(cx);
        }
    }

    fn open_close_session_confirm_dialog(
        self: &Rc<Self>,
        scope: TerminalScope,
        instance_id: u64,
        commands: Vec<String>,
        window: &mut Window,
        cx: &mut App,
    ) {
        use gpui_kit::Styled as _;
        use gpui_kit::assets::IconName as AssetIconName;
        use gpui_kit::component::button::ButtonVariant;
        use gpui_kit::component::{ActiveTheme as _, Icon, WindowExt as _};

        let runtime = Rc::clone(self);
        let cmds = commands.join(", ");
        let title = rust_i18n::t!("terminal.close_confirm_title").to_string();
        let description = rust_i18n::t!("terminal.close_confirm_desc", commands = cmds).to_string();
        let ok_text = rust_i18n::t!("terminal.close_anyway").to_string();
        let cancel_text = rust_i18n::t!("terminal.cancel").to_string();
        let danger = cx.theme().colors.danger;

        window.open_alert_dialog(cx, move |alert, _, _| {
            let runtime = Rc::clone(&runtime);
            let scope = scope.clone();
            alert
                .title(title.clone())
                .description(description.clone())
                .icon(Icon::new(AssetIconName::TriangleAlert).text_color(danger))
                .confirm()
                .ok_text(ok_text.clone())
                .cancel_text(cancel_text.clone())
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    runtime.close_session_by_id(scope.clone(), instance_id, window, cx);
                    true
                })
        });
    }

    pub(crate) fn request_close_session_in_last_scope(
        self: &Rc<Self>,
        index: usize,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (scope, instance_id, view) = {
            let state = self.state.borrow();
            let scope = state.last_scope.clone();
            let Some(group) = state.group(scope.as_ref()) else {
                return;
            };
            if group.instances.len() <= 1 || index >= group.instances.len() {
                return;
            }
            let inst = &group.instances[index];
            (scope, inst.id, inst.active_view())
        };

        if cfg!(any(test, feature = "test-support")) {
            let commands = view.read(cx).running_child_commands();
            if commands.is_empty() {
                self.close_session_by_id(scope, instance_id, window, cx);
            } else {
                self.open_close_session_confirm_dialog(scope, instance_id, commands, window, cx);
            }
            return;
        }

        let shell_pid = view.read(cx).shell_pid();
        let Some(pid) = shell_pid else {
            let commands = view.read(cx).running_child_commands();
            if commands.is_empty() {
                self.close_session_by_id(scope, instance_id, window, cx);
            } else {
                self.open_close_session_confirm_dialog(scope, instance_id, commands, window, cx);
            }
            return;
        };

        let Some(inspector) = self.pid_inspector() else {
            self.close_session_by_id(scope, instance_id, window, cx);
            return;
        };

        let runtime = Rc::clone(self);
        let window_handle = window.window_handle();
        cx.spawn(async move |cx| {
            let commands = cx
                .background_executor()
                .spawn(async move { inspector(&[pid]) })
                .await;
            let _ = window_handle.update(cx, |_, window, cx| {
                if commands.is_empty() {
                    runtime.close_session_by_id(scope, instance_id, window, cx);
                } else {
                    runtime.open_close_session_confirm_dialog(
                        scope,
                        instance_id,
                        commands,
                        window,
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    pub(crate) fn close_active_session_if_multiple(
        self: &Rc<Self>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let (count, active_index) = {
            let state = self.state.borrow();
            let scope = state.last_scope.clone();
            let count = state.group(scope.as_ref()).map_or(0, |g| g.instances.len());
            let active_index = state.group(scope.as_ref()).map_or(0, |g| g.active_index);
            (count, active_index)
        };
        if count <= 1 {
            return false;
        }
        self.request_close_session_in_last_scope(active_index, window, cx);
        true
    }

    pub(crate) fn send_text_to_active_in_last_scope(
        &self,
        text: String,
        execute: bool,
        fallback_dir: PathBuf,
        window: &mut Window,
        cx: &mut App,
    ) {
        let scope = self.state.borrow().last_scope.clone();
        let view = self.ensure_group_active(&scope, fallback_dir, cx);
        let focus = view.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        view.update(cx, |view, cx| {
            let mut payload = text;
            if execute && !payload.ends_with('\r') && !payload.ends_with('\n') {
                payload.push('\r');
            }
            view.write_bytes(payload.into_bytes());
            view.scroll_to_bottom();
            cx.notify();
        });
    }

    pub(crate) fn clear_all(&self) {
        let mut state = self.state.borrow_mut();
        state.sessions.clear();
        state.fallback.instances.clear();
        state.fallback.active_index = 0;
        state.last_scope = None;
        state.last_visible_ids.clear();
        state.visibility_dirty = false;
        self.ui.borrow_mut().clear_drag();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn session_count_for_scope(&self, scope: Option<&(u64, PathBuf)>) -> usize {
        self.state
            .borrow()
            .group(scope)
            .map_or(0, |group| group.instances.len())
    }

    pub(crate) fn active_index_for_scope(&self, scope: Option<&(u64, PathBuf)>) -> usize {
        self.state
            .borrow()
            .group(scope)
            .map_or(0, |group| group.active_index)
    }

    pub(crate) fn shell_pids_for_tabs(
        &self,
        tab_ids: &HashSet<u64>,
        include_fallback: bool,
        cx: &App,
    ) -> Vec<u32> {
        let state = self.state.borrow();
        let mut pids = Vec::new();
        let mut collect = |group: &TerminalSessionGroup| {
            for inst in &group.instances {
                for view in inst.all_views() {
                    if let Some(pid) = view.read(cx).shell_pid()
                        && !pids.contains(&pid)
                    {
                        pids.push(pid);
                    }
                }
            }
        };
        for ((tab_id, _), group) in &state.sessions {
            if tab_ids.contains(tab_id) {
                collect(group);
            }
        }
        if include_fallback {
            collect(&state.fallback);
        }
        pids
    }

    pub(crate) fn running_commands_sync_for_tabs(
        &self,
        tab_ids: &HashSet<u64>,
        include_fallback: bool,
        cx: &App,
    ) -> Vec<String> {
        let state = self.state.borrow();
        let mut commands = Vec::new();
        let mut collect = |group: &TerminalSessionGroup| {
            for inst in &group.instances {
                for view in inst.all_views() {
                    for cmd in view.read(cx).running_child_commands() {
                        if !commands.contains(&cmd) {
                            commands.push(cmd);
                        }
                    }
                }
            }
        };
        for ((tab_id, _), group) in &state.sessions {
            if tab_ids.contains(tab_id) {
                collect(group);
            }
        }
        if include_fallback {
            collect(&state.fallback);
        }
        commands
    }

    pub(crate) fn running_commands_for_scope(&self, has_repo: bool, cx: &App) -> Vec<String> {
        let state = self.state.borrow();
        let mut commands = Vec::new();
        let mut collect = |group: &TerminalSessionGroup| {
            for inst in &group.instances {
                for view in inst.all_views() {
                    for cmd in view.read(cx).running_child_commands() {
                        if !commands.contains(&cmd) {
                            commands.push(cmd);
                        }
                    }
                }
            }
        };
        if has_repo {
            for group in state.sessions.values() {
                collect(group);
            }
        } else {
            collect(&state.fallback);
        }
        commands
    }

    pub(crate) fn shell_pids_for_scope(&self, has_repo: bool, cx: &App) -> Vec<u32> {
        let state = self.state.borrow();
        let mut pids = Vec::new();
        let mut collect = |group: &TerminalSessionGroup| {
            for inst in &group.instances {
                for view in inst.all_views() {
                    if let Some(pid) = view.read(cx).shell_pid()
                        && !pids.contains(&pid)
                    {
                        pids.push(pid);
                    }
                }
            }
        };
        if has_repo {
            for group in state.sessions.values() {
                collect(group);
            }
        } else {
            collect(&state.fallback);
        }
        pids
    }

    pub(crate) fn pid_inspector(&self) -> Option<TerminalPidInspector> {
        self.backend_factory.as_ref().map(|f| f.pid_inspector())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn test_active_view(
        &self,
        scope: TerminalScope,
        dir: PathBuf,
        cx: &mut App,
    ) -> Entity<TerminalView> {
        self.ensure_group_active(&scope, dir, cx)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn test_view_for_scope(
        &self,
        scope: Option<&(u64, PathBuf)>,
    ) -> Option<Entity<TerminalView>> {
        self.state
            .borrow()
            .group(scope)
            .and_then(TerminalSessionGroup::active_view)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn test_total_sessions(&self) -> usize {
        let state = self.state.borrow();
        state
            .sessions
            .values()
            .map(|g| g.instances.len())
            .sum::<usize>()
            + state.fallback.instances.len()
    }

    pub(crate) fn set_executor(
        &self,
        executor: Option<Rc<dyn AsyncTerminalExecutor>>,
        cx: &mut App,
    ) {
        let views = {
            let mut state = self.state.borrow_mut();
            state.executor = executor.clone();
            state.all_views()
        };
        for view in views {
            let exec = executor.clone();
            view.update(cx, |view, cx| view.set_executor(exec, cx));
        }
    }

    pub(crate) fn sync_visibility(&self, visible: bool, scope: TerminalScope, cx: &mut App) {
        let (visible_ids, views) = {
            let mut state = self.state.borrow_mut();
            state.last_scope = scope.clone();
            let visible_ids: HashSet<EntityId> = if visible {
                state
                    .group(scope.as_ref())
                    .and_then(TerminalSessionGroup::active_instance)
                    .map(|inst| inst.all_views().map(|v| v.entity_id()).collect())
                    .unwrap_or_default()
            } else {
                HashSet::new()
            };
            if !state.visibility_dirty && state.last_visible_ids == visible_ids {
                return;
            }
            state.last_visible_ids = visible_ids.clone();
            state.visibility_dirty = false;
            (visible_ids, state.all_views())
        };
        for view in views {
            let target_visible = visible_ids.contains(&view.entity_id());
            if view.read(cx).is_visible() != target_visible {
                view.update(cx, |view, cx| view.set_visible(target_visible, cx));
            }
        }
    }

    pub(crate) fn retain_open_tabs(&self, open_tab_ids: &HashSet<u64>) {
        let mut state = self.state.borrow_mut();
        state
            .sessions
            .retain(|(id, _), _| open_tab_ids.contains(id));
        state.visibility_dirty = true;
    }

    pub(crate) fn clear_all_repo_sessions(&self) {
        let mut state = self.state.borrow_mut();
        state.sessions.clear();
        state.last_visible_ids.clear();
        state.visibility_dirty = true;
    }

    pub(crate) fn clear_fallback_sessions(&self) {
        let mut state = self.state.borrow_mut();
        state.fallback.instances.clear();
        state.fallback.active_index = 0;
        state.last_visible_ids.clear();
        state.visibility_dirty = true;
    }
}

#[cfg(any(test, feature = "test-support"))]
pub trait TerminalTestService: 'static {
    fn active_view(&self, scope: TerminalScope, dir: PathBuf, cx: &mut App)
    -> Entity<TerminalView>;
    fn view_for_scope(&self, scope: Option<&(u64, PathBuf)>) -> Option<Entity<TerminalView>>;
    fn total_sessions(&self) -> usize;
    fn session_count(&self, scope: Option<&(u64, PathBuf)>) -> usize;
    fn active_index(&self, scope: Option<&(u64, PathBuf)>) -> usize;
}

#[cfg(any(test, feature = "test-support"))]
impl TerminalTestService for TerminalRuntimeController {
    fn active_view(
        &self,
        scope: TerminalScope,
        dir: PathBuf,
        cx: &mut App,
    ) -> Entity<TerminalView> {
        self.test_active_view(scope, dir, cx)
    }

    fn view_for_scope(&self, scope: Option<&(u64, PathBuf)>) -> Option<Entity<TerminalView>> {
        self.test_view_for_scope(scope)
    }

    fn total_sessions(&self) -> usize {
        self.test_total_sessions()
    }

    fn session_count(&self, scope: Option<&(u64, PathBuf)>) -> usize {
        self.session_count_for_scope(scope)
    }

    fn active_index(&self, scope: Option<&(u64, PathBuf)>) -> usize {
        self.active_index_for_scope(scope)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub struct TerminalTestServiceKey;

#[cfg(any(test, feature = "test-support"))]
impl githunk_plugin_api::ServiceKey for TerminalTestServiceKey {
    type Service = dyn TerminalTestService;
}

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use githunk_backend::AsyncTerminalExecutor;
use githunk_plugin_api::{
    GitOperationKind, ServiceRegistryView, WorkbenchDiffHostKey, WorkbenchEvent,
};
use githunk_shell_services::HostTerminalExecutorKey;
use gpui_kit::{
    AnyElement, App, AppContext as _, Entity, EntityId, Focusable, IntoElement as _, ScrollHandle,
    Subscription, Task, Window,
};
use web_time::Instant;

use crate::backend::{TerminalBackendFactory, TerminalPidInspector};
use crate::panel::{TerminalDragSide, TerminalPanelUiState, TerminalTabItem};
use crate::{TerminalView, TerminalViewEvent};

/// Scoped key identifying a repository tab/worktree terminal session group.
/// `None` identifies the fallback (non-repo / Hub) session group.
pub type TerminalScope = Option<(u64, PathBuf)>;

const TERMINAL_COMMAND_ALERT_COOLDOWN: Duration = Duration::from_secs(15);

struct TerminalInstance {
    id: u64,
    view: Entity<TerminalView>,
    _subscription: Subscription,
    _event_subscription: Subscription,
}

#[derive(Default)]
struct TerminalSessionGroup {
    instances: Vec<TerminalInstance>,
    active_index: usize,
}

impl TerminalSessionGroup {
    fn active_view(&self) -> Option<Entity<TerminalView>> {
        self.instances
            .get(self.active_index)
            .or_else(|| self.instances.first())
            .map(|instance| instance.view.clone())
    }
}

#[derive(Default)]
struct TerminalRuntimeState {
    sessions: HashMap<(u64, PathBuf), TerminalSessionGroup>,
    fallback: TerminalSessionGroup,
    next_id: u64,
    last_scope: TerminalScope,
    last_visible_id: Option<EntityId>,
    visibility_dirty: bool,
    executor: Option<Rc<dyn AsyncTerminalExecutor>>,
}

impl TerminalRuntimeState {
    fn group(&self, scope: Option<&(u64, PathBuf)>) -> Option<&TerminalSessionGroup> {
        match scope {
            Some(key) => self.sessions.get(key),
            None => Some(&self.fallback),
        }
    }

    fn group_mut(&mut self, scope: Option<&(u64, PathBuf)>) -> Option<&mut TerminalSessionGroup> {
        match scope {
            Some(key) => self.sessions.get_mut(key),
            None => Some(&mut self.fallback),
        }
    }

    fn all_views(&self) -> Vec<Entity<TerminalView>> {
        self.sessions
            .values()
            .chain(std::iter::once(&self.fallback))
            .flat_map(|group| group.instances.iter().map(|inst| inst.view.clone()))
            .collect()
    }
}

pub(crate) struct TerminalRuntimeController {
    backend_factory: Option<Rc<dyn TerminalBackendFactory>>,
    services: ServiceRegistryView,
    last_command_alert: Rc<Cell<Option<Instant>>>,
    state: RefCell<TerminalRuntimeState>,
    ui: RefCell<TerminalPanelUiState>,
}

pub(crate) fn should_emit_terminal_command_alert(
    is_visible_and_focused: bool,
    last_alert: &Cell<Option<Instant>>,
    now: Instant,
) -> bool {
    if is_visible_and_focused {
        return false;
    }
    if last_alert
        .get()
        .is_some_and(|prev| now.saturating_duration_since(prev) < TERMINAL_COMMAND_ALERT_COOLDOWN)
    {
        return false;
    }
    last_alert.set(Some(now));
    true
}

impl TerminalRuntimeController {
    pub(crate) fn new(
        backend_factory: Option<Rc<dyn TerminalBackendFactory>>,
        services: ServiceRegistryView,
    ) -> Self {
        let executor = services
            .get::<HostTerminalExecutorKey>()
            .and_then(|slot| slot.get());
        let initial = TerminalRuntimeState {
            next_id: 1,
            executor,
            ..Default::default()
        };
        Self {
            backend_factory,
            services,
            last_command_alert: Rc::new(Cell::new(None)),
            state: RefCell::new(initial),
            ui: RefCell::new(TerminalPanelUiState::default()),
        }
    }

    pub(crate) fn last_scope(&self) -> TerminalScope {
        self.state.borrow().last_scope.clone()
    }

    pub(crate) fn notify(&self, cx: &mut App) {
        if let Some(diff_host) = self.services.get::<WorkbenchDiffHostKey>() {
            diff_host.notify_shell(cx);
        }
    }

    pub(crate) fn tabs_scroll(&self) -> ScrollHandle {
        self.ui.borrow().tabs_scroll.clone()
    }

    pub(crate) fn drag_indicator(&self) -> Option<(u64, TerminalDragSide)> {
        self.ui.borrow().drag_indicator
    }

    pub(crate) fn set_drag_indicator(
        &self,
        indicator: Option<(u64, TerminalDragSide)>,
        cx: &mut App,
    ) {
        let changed = {
            let mut ui = self.ui.borrow_mut();
            if ui.drag_indicator != indicator {
                ui.drag_indicator = indicator;
                true
            } else {
                false
            }
        };
        if changed {
            self.notify(cx);
        }
    }

    pub(crate) fn clear_drag_state(&self) {
        self.ui.borrow_mut().clear_drag();
    }

    pub(crate) fn clear_drag_auto_scroll(&self) {
        let mut ui = self.ui.borrow_mut();
        ui.drag_cursor_x = None;
        ui.drag_auto_scroll_task = None;
    }

    pub(crate) fn clear_drag_auto_scroll_task(&self) {
        self.ui.borrow_mut().drag_auto_scroll_task = None;
    }

    pub(crate) fn has_drag_auto_scroll_task(&self) -> bool {
        self.ui.borrow().drag_auto_scroll_task.is_some()
    }

    pub(crate) fn set_drag_auto_scroll_task(&self, task: Option<Task<()>>) {
        self.ui.borrow_mut().drag_auto_scroll_task = task;
    }

    pub(crate) fn drag_cursor_x(&self) -> Option<f32> {
        self.ui.borrow().drag_cursor_x
    }

    pub(crate) fn set_drag_cursor_x(&self, x: Option<f32>) {
        self.ui.borrow_mut().drag_cursor_x = x;
    }

    fn spawn_instance(&self, dir: PathBuf, cx: &mut App) -> TerminalInstance {
        let (id, executor) = {
            let mut state = self.state.borrow_mut();
            let id = state.next_id;
            state.next_id += 1;
            state.visibility_dirty = true;
            (id, state.executor.clone())
        };
        let factory = self.backend_factory.as_deref();
        let services_for_links = self.services.clone();
        let view = cx.new(|cx| {
            let mut tv = TerminalView::new_with_factory(factory, dir, executor, cx);
            tv.set_link_opener(Rc::new(move |target, working_dir, cx| {
                if let crate::links::TerminalLinkTarget::FilePath { path, line, .. } = target
                    && let Some(nav) = services_for_links.get::<githunk_plugin_api::ShellNavigatorKey>()
                {
                    let rel = path.to_string_lossy().to_string();
                    let _ = nav.0.open_repo_file_at(working_dir.to_path_buf(), rel, line, cx);
                }
            }));
            tv
        });
        let services_for_notify = self.services.clone();
        let _subscription = cx.observe(&view, move |view, cx| {
            if view.read(cx).is_visible()
                && let Some(diff_host) = services_for_notify.get::<WorkbenchDiffHostKey>()
            {
                diff_host.notify_shell(cx);
            }
        });
        let services_for_alert = self.services.clone();
        let last_alert = Rc::clone(&self.last_command_alert);
        let _event_subscription =
            cx.subscribe(&view, move |view, _event: &TerminalViewEvent, cx| {
                let view_weak = view.downgrade();
                let services = services_for_alert.clone();
                let last_alert = Rc::clone(&last_alert);
                cx.defer(move |cx| {
                    let Some(view) = view_weak.upgrade() else {
                        return;
                    };
                    let is_visible_and_focused = view.read(cx).is_visible()
                        && cx.active_window().is_some_and(|handle| {
                            handle
                                .update(cx, |_, window, cx| {
                                    view.read(cx).focus_handle(cx).is_focused(window)
                                })
                                .unwrap_or(false)
                        });
                    if should_emit_terminal_command_alert(
                        is_visible_and_focused,
                        &last_alert,
                        Instant::now(),
                    ) && let Some(diff_host) = services.get::<WorkbenchDiffHostKey>()
                    {
                        diff_host.emit_event(
                            WorkbenchEvent::GitOperationCompleted {
                                kind: GitOperationKind::TerminalCommandFinished,
                            },
                            cx,
                        );
                    }
                });
            });
        TerminalInstance {
            id,
            view,
            _subscription,
            _event_subscription,
        }
    }

    fn ensure_group_active(
        &self,
        scope: &TerminalScope,
        dir: PathBuf,
        cx: &mut App,
    ) -> Entity<TerminalView> {
        let existing = {
            let state = self.state.borrow();
            state
                .group(scope.as_ref())
                .and_then(TerminalSessionGroup::active_view)
        };
        if let Some(view) = existing {
            return view;
        }
        let instance = self.spawn_instance(dir, cx);
        let view = instance.view.clone();
        let mut state = self.state.borrow_mut();
        let group = match scope {
            Some(key) => state.sessions.entry(key.clone()).or_default(),
            None => &mut state.fallback,
        };
        group.instances.push(instance);
        group.active_index = 0;
        view
    }

    pub(crate) fn active_tabs_and_view(
        &self,
        scope: TerminalScope,
        dir: PathBuf,
        cx: &mut App,
    ) -> (Vec<TerminalTabItem>, usize, AnyElement) {
        let view = self.ensure_group_active(&scope, dir, cx);
        let state = self.state.borrow();
        let Some(group) = state.group(scope.as_ref()) else {
            return (Vec::new(), 0, view.into_any_element());
        };
        let items = group
            .instances
            .iter()
            .map(|inst| TerminalTabItem {
                id: inst.id,
                title: inst.view.read(cx).display_title().to_owned(),
            })
            .collect();
        let active_index = group
            .active_index
            .min(group.instances.len().saturating_sub(1));
        (items, active_index, view.into_any_element())
    }

    fn focus_active(&self, scope: TerminalScope, dir: PathBuf, window: &mut Window, cx: &mut App) {
        let view = self.ensure_group_active(&scope, dir, cx);
        window.focus(&view.read(cx).focus_handle(cx), cx);
    }

    fn add_session(
        &self,
        scope: TerminalScope,
        dir: PathBuf,
        window: &mut Window,
        cx: &mut App,
    ) -> usize {
        let _ = self.ensure_group_active(&scope, dir.clone(), cx);
        let instance = self.spawn_instance(dir, cx);
        let view = instance.view.clone();
        let active_index = {
            let mut state = self.state.borrow_mut();
            let group = match scope {
                Some(key) => state.sessions.entry(key).or_default(),
                None => &mut state.fallback,
            };
            group.instances.push(instance);
            let idx = group.instances.len() - 1;
            group.active_index = idx;
            idx
        };
        window.focus(&view.read(cx).focus_handle(cx), cx);
        active_index
    }

    fn select_session(
        &self,
        scope: TerminalScope,
        index: usize,
        window: &mut Window,
        cx: &mut App,
    ) {
        let view = {
            let mut state = self.state.borrow_mut();
            let Some(group) = state.group_mut(scope.as_ref()) else {
                return;
            };
            if index >= group.instances.len() {
                return;
            }
            group.active_index = index;
            group.active_view()
        };
        if let Some(view) = view {
            window.focus(&view.read(cx).focus_handle(cx), cx);
        }
    }

    fn close_session(&self, scope: TerminalScope, index: usize, window: &mut Window, cx: &mut App) {
        let view = {
            let mut state = self.state.borrow_mut();
            let Some(group) = state.group_mut(scope.as_ref()) else {
                return;
            };
            if group.instances.len() <= 1 || index >= group.instances.len() {
                return;
            }
            group.instances.remove(index);
            if group.active_index >= group.instances.len() {
                group.active_index = group.instances.len() - 1;
            } else if index < group.active_index {
                group.active_index = group.active_index.saturating_sub(1);
            }
            group.active_view()
        };
        if let Some(view) = view {
            window.focus(&view.read(cx).focus_handle(cx), cx);
        }
    }

    fn reorder_session(
        &self,
        scope: TerminalScope,
        dragged_id: u64,
        target_id: u64,
        side: TerminalDragSide,
    ) -> bool {
        let mut state = self.state.borrow_mut();
        let Some(group) = state.group_mut(scope.as_ref()) else {
            return false;
        };
        let (Some(from), Some(target_idx)) = (
            group
                .instances
                .iter()
                .position(|inst| inst.id == dragged_id),
            group.instances.iter().position(|inst| inst.id == target_id),
        ) else {
            return false;
        };
        if from == target_idx {
            return true;
        }
        let desired_slot = match side {
            TerminalDragSide::Before => target_idx,
            TerminalDragSide::After => target_idx + 1,
        };
        let to = if from < desired_slot {
            desired_slot - 1
        } else {
            desired_slot
        };
        if from == to || to >= group.instances.len() {
            return true;
        }
        let moved = group.instances.remove(from);
        group.instances.insert(to, moved);
        let active = group.active_index;
        group.active_index = if active == from {
            to
        } else if from < to && active > from && active <= to {
            active - 1
        } else if from > to && active >= to && active < from {
            active + 1
        } else {
            active
        };
        true
    }

    fn restart_active(
        &self,
        scope: TerminalScope,
        dir: PathBuf,
        window: &mut Window,
        cx: &mut App,
    ) {
        let view = self.ensure_group_active(&scope, dir, cx);
        view.update(cx, |view, cx| view.restart(cx));
        window.focus(&view.read(cx).focus_handle(cx), cx);
    }

    fn clear_active(&self, scope: TerminalScope, dir: PathBuf, window: &mut Window, cx: &mut App) {
        let view = self.ensure_group_active(&scope, dir, cx);
        view.update(cx, |view, cx| view.clear(cx));
        window.focus(&view.read(cx).focus_handle(cx), cx);
    }

    pub(crate) fn focus_last_scope(&self, dir: PathBuf, window: &mut Window, cx: &mut App) {
        let scope = self.state.borrow().last_scope.clone();
        self.focus_active(scope, dir, window, cx);
    }

    pub(crate) fn add_session_in_last_scope(
        &self,
        dir: PathBuf,
        window: &mut Window,
        cx: &mut App,
    ) {
        let scope = self.state.borrow().last_scope.clone();
        let active_index = self.add_session(scope.clone(), dir, window, cx);
        self.ui.borrow().tabs_scroll.scroll_to_item(active_index);
        self.sync_visibility(true, scope, cx);
        self.notify(cx);
    }

    pub(crate) fn select_session_in_last_scope(
        &self,
        index: usize,
        window: &mut Window,
        cx: &mut App,
    ) {
        let scope = self.state.borrow().last_scope.clone();
        self.select_session(scope.clone(), index, window, cx);
        self.ui.borrow().tabs_scroll.scroll_to_item(index);
        self.sync_visibility(true, scope, cx);
        self.notify(cx);
    }

    pub(crate) fn select_adjacent_session_in_last_scope(
        &self,
        delta: isize,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let next_index = {
            let state = self.state.borrow();
            let Some(group) = state.group(state.last_scope.as_ref()) else {
                return false;
            };
            let len = group.instances.len();
            if len <= 1 {
                return false;
            }
            let current = group.active_index.min(len - 1);
            ((current as isize + delta).rem_euclid(len as isize)) as usize
        };
        self.select_session_in_last_scope(next_index, window, cx);
        true
    }

    fn close_session_by_id(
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
            (scope, inst.id, inst.view.clone())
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

    #[allow(dead_code)]
    pub(crate) fn close_session_in_last_scope(
        &self,
        index: usize,
        window: &mut Window,
        cx: &mut App,
    ) {
        let scope = self.state.borrow().last_scope.clone();
        self.close_session(scope.clone(), index, window, cx);
        self.sync_visibility(true, scope, cx);
        self.notify(cx);
    }

    pub(crate) fn restart_active_in_last_scope(
        &self,
        dir: PathBuf,
        window: &mut Window,
        cx: &mut App,
    ) {
        let scope = self.state.borrow().last_scope.clone();
        self.restart_active(scope, dir, window, cx);
    }

    pub(crate) fn clear_active_in_last_scope(
        &self,
        dir: PathBuf,
        window: &mut Window,
        cx: &mut App,
    ) {
        let scope = self.state.borrow().last_scope.clone();
        self.clear_active(scope, dir, window, cx);
    }

    pub(crate) fn drop_session_in_last_scope(&self, dragged_id: u64, target_id: u64, cx: &mut App) {
        let indicator = {
            let mut ui = self.ui.borrow_mut();
            ui.drag_cursor_x = None;
            ui.drag_auto_scroll_task = None;
            ui.drag_indicator.take()
        };
        let side = match indicator {
            Some((indicator_target, side)) if indicator_target == target_id => side,
            _ => TerminalDragSide::Before,
        };
        self.move_session_with_side(dragged_id, target_id, side, cx);
    }

    pub(crate) fn drop_session_at_indicator_in_last_scope(&self, dragged_id: u64, cx: &mut App) {
        let indicator = {
            let mut ui = self.ui.borrow_mut();
            ui.drag_cursor_x = None;
            ui.drag_auto_scroll_task = None;
            ui.drag_indicator.take()
        };
        if let Some((target_id, side)) = indicator {
            self.move_session_with_side(dragged_id, target_id, side, cx);
        }
    }

    fn move_session_with_side(
        &self,
        dragged_id: u64,
        target_id: u64,
        side: TerminalDragSide,
        cx: &mut App,
    ) {
        self.ui.borrow_mut().clear_drag();
        let scope = self.state.borrow().last_scope.clone();
        if self.reorder_session(scope.clone(), dragged_id, target_id, side) {
            let active_index = self.active_index_for_scope(scope.as_ref());
            self.ui.borrow().tabs_scroll.scroll_to_item(active_index);
            self.notify(cx);
        }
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

    pub(crate) fn clear_all(&self) {
        let mut state = self.state.borrow_mut();
        state.sessions.clear();
        state.fallback.instances.clear();
        state.fallback.active_index = 0;
        state.last_scope = None;
        state.last_visible_id = None;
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
                if let Some(pid) = inst.view.read(cx).shell_pid()
                    && !pids.contains(&pid)
                {
                    pids.push(pid);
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
                for cmd in inst.view.read(cx).running_child_commands() {
                    if !commands.contains(&cmd) {
                        commands.push(cmd);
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
                for cmd in inst.view.read(cx).running_child_commands() {
                    if !commands.contains(&cmd) {
                        commands.push(cmd);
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
                if let Some(pid) = inst.view.read(cx).shell_pid()
                    && !pids.contains(&pid)
                {
                    pids.push(pid);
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
        let (visible_id, views) = {
            let mut state = self.state.borrow_mut();
            state.last_scope = scope.clone();
            let visible_id = if visible {
                state
                    .group(scope.as_ref())
                    .and_then(TerminalSessionGroup::active_view)
                    .map(|view| view.entity_id())
            } else {
                None
            };
            if !state.visibility_dirty && state.last_visible_id == visible_id {
                return;
            }
            state.last_visible_id = visible_id;
            state.visibility_dirty = false;
            (visible_id, state.all_views())
        };
        for view in views {
            let target_visible = Some(view.entity_id()) == visible_id;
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
        state.last_visible_id = None;
        state.visibility_dirty = true;
    }

    pub(crate) fn clear_fallback_sessions(&self) {
        let mut state = self.state.borrow_mut();
        state.fallback.instances.clear();
        state.fallback.active_index = 0;
        state.last_visible_id = None;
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

#[cfg(test)]
mod alert_tests {
    use super::*;

    #[test]
    fn terminal_command_alert_throttles_and_suppresses_when_focused() {
        let last = Cell::new(None);
        let t0 = Instant::now();
        assert!(!should_emit_terminal_command_alert(true, &last, t0));
        assert!(last.get().is_none());

        assert!(should_emit_terminal_command_alert(false, &last, t0));
        assert_eq!(last.get(), Some(t0));

        // Within 15s cooldown: suppressed.
        assert!(!should_emit_terminal_command_alert(
            false,
            &last,
            t0 + Duration::from_secs(10)
        ));
        assert_eq!(last.get(), Some(t0));

        // After 15s cooldown: allowed again.
        let t2 = t0 + TERMINAL_COMMAND_ALERT_COOLDOWN;
        assert!(should_emit_terminal_command_alert(false, &last, t2));
        assert_eq!(last.get(), Some(t2));
    }
}

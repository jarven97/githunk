use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use githunk_backend::AsyncTerminalExecutor;
use githunk_plugin_api::{
    GitOperationKind, ServiceRegistryView, WorkbenchDiffHostKey, WorkbenchEvent,
};
use githunk_shell_services::{BuiltinPanelNavigatorKey, HostTerminalExecutorKey};
use gpui_kit::{
    App, AppContext as _, Entity, EntityId, Focusable, ScrollHandle, Subscription, Task, Window,
};
use web_time::Instant;

use crate::backend::TerminalBackendFactory;
use crate::panel::{TerminalDragSide, TerminalPanelUiState, TerminalTabItem};
#[cfg(any(test, feature = "test-support"))]
pub use crate::runtime_lifecycle::{TerminalTestService, TerminalTestServiceKey};
use crate::split_layout::{SplitAxis, SplitNode, SplitTree};
use crate::{TerminalView, TerminalViewEvent};

/// Scoped key identifying a repository tab/worktree terminal session group.
/// `None` identifies the fallback (non-repo / Hub) session group.
pub type TerminalScope = Option<(u64, PathBuf)>;

const TERMINAL_COMMAND_ALERT_COOLDOWN: Duration = Duration::from_secs(15);

struct TerminalPane {
    view: Entity<TerminalView>,
    _subscription: Subscription,
    _event_subscription: Subscription,
}

pub(crate) struct TerminalInstance {
    pub(crate) id: u64,
    custom_title: Option<String>,
    panes: HashMap<u64, TerminalPane>,
    layout: SplitTree,
    active_pane_id: u64,
}

impl TerminalInstance {
    pub(crate) fn active_view(&self) -> Entity<TerminalView> {
        self.panes
            .get(&self.active_pane_id)
            .or_else(|| self.panes.values().next())
            .expect("terminal instance always has at least one pane")
            .view
            .clone()
    }

    fn display_title(&self, cx: &App) -> String {
        if let Some(custom) = self
            .custom_title
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            return custom.to_owned();
        }
        self.active_view().read(cx).display_title().to_owned()
    }

    pub(crate) fn all_views(&self) -> impl Iterator<Item = Entity<TerminalView>> + '_ {
        self.panes.values().map(|pane| pane.view.clone())
    }
}

#[derive(Default)]
pub(crate) struct TerminalSessionGroup {
    pub(crate) instances: Vec<TerminalInstance>,
    pub(crate) active_index: usize,
}

impl TerminalSessionGroup {
    pub(crate) fn active_instance(&self) -> Option<&TerminalInstance> {
        self.instances
            .get(self.active_index)
            .or_else(|| self.instances.first())
    }

    fn active_instance_mut(&mut self) -> Option<&mut TerminalInstance> {
        let idx = self
            .active_index
            .min(self.instances.len().saturating_sub(1));
        self.instances.get_mut(idx)
    }

    pub(crate) fn active_view(&self) -> Option<Entity<TerminalView>> {
        self.active_instance().map(TerminalInstance::active_view)
    }
}

#[derive(Default)]
pub(crate) struct TerminalRuntimeState {
    pub(crate) sessions: HashMap<(u64, PathBuf), TerminalSessionGroup>,
    pub(crate) fallback: TerminalSessionGroup,
    next_id: u64,
    pub(crate) last_scope: TerminalScope,
    pub(crate) last_visible_ids: HashSet<EntityId>,
    pub(crate) visibility_dirty: bool,
    pub(crate) executor: Option<Rc<dyn AsyncTerminalExecutor>>,
}

impl TerminalRuntimeState {
    pub(crate) fn group(&self, scope: Option<&(u64, PathBuf)>) -> Option<&TerminalSessionGroup> {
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

    pub(crate) fn all_views(&self) -> Vec<Entity<TerminalView>> {
        self.sessions
            .values()
            .chain(std::iter::once(&self.fallback))
            .flat_map(|group| group.instances.iter().flat_map(TerminalInstance::all_views))
            .collect()
    }
}

pub(crate) struct TerminalRuntimeController {
    pub(crate) backend_factory: Option<Rc<dyn TerminalBackendFactory>>,
    services: ServiceRegistryView,
    settings: Option<githunk_plugin_api::PluginSettingsView>,
    last_command_alert: Rc<Cell<Option<Instant>>>,
    pub(crate) state: RefCell<TerminalRuntimeState>,
    pub(crate) ui: RefCell<TerminalPanelUiState>,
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
        settings: Option<githunk_plugin_api::PluginSettingsView>,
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
            settings,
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

    fn spawn_pane(&self, dir: PathBuf, cx: &mut App) -> (u64, TerminalPane) {
        let (id, executor) = {
            let mut state = self.state.borrow_mut();
            let id = state.next_id;
            state.next_id += 1;
            state.visibility_dirty = true;
            (id, state.executor.clone())
        };
        let factory = self.backend_factory.as_deref();
        let services_for_links = self.services.clone();
        let settings_view = self.settings.clone();
        let view = cx.new(|cx| {
            let mut tv = TerminalView::new_with_factory(factory, dir, executor, cx);
            if let Some(settings) = settings_view {
                tv.set_settings(settings);
            }
            tv.set_link_opener(Rc::new(move |target, working_dir, cx| {
                if let crate::links::TerminalLinkTarget::FilePath { path, line, .. } = target
                    && let Some(nav) =
                        services_for_links.get::<githunk_plugin_api::ShellNavigatorKey>()
                {
                    let rel = path.to_string_lossy().to_string();
                    let _ = nav
                        .0
                        .open_repo_file_at(working_dir.to_path_buf(), rel, line, cx);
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
            cx.subscribe(&view, move |view, event: &TerminalViewEvent, cx| {
                if matches!(event, TerminalViewEvent::Bell) {
                    view.update(cx, |v, cx| v.trigger_visual_bell(cx));
                    if let Some(diff_host) = services_for_alert.get::<WorkbenchDiffHostKey>() {
                        diff_host.notify_shell(cx);
                    }
                }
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
        (
            id,
            TerminalPane {
                view,
                _subscription,
                _event_subscription,
            },
        )
    }

    fn spawn_instance(&self, dir: PathBuf, cx: &mut App) -> TerminalInstance {
        let (pane_id, pane) = self.spawn_pane(dir, cx);
        let mut panes = HashMap::new();
        panes.insert(pane_id, pane);
        TerminalInstance {
            id: pane_id,
            custom_title: None,
            panes,
            layout: SplitTree::new(pane_id),
            active_pane_id: pane_id,
        }
    }

    pub(crate) fn ensure_group_active(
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
        let view = instance.active_view();
        let mut state = self.state.borrow_mut();
        let group = match scope {
            Some(key) => state.sessions.entry(key.clone()).or_default(),
            None => &mut state.fallback,
        };
        group.instances.push(instance);
        group.active_index = 0;
        view
    }

    pub(crate) fn active_tabs_and_layout(
        &self,
        scope: TerminalScope,
        dir: PathBuf,
        cx: &mut App,
    ) -> (
        Vec<TerminalTabItem>,
        usize,
        SplitNode,
        u64,
        HashMap<u64, Entity<TerminalView>>,
    ) {
        let fallback_view = self.ensure_group_active(&scope, dir, cx);
        let state = self.state.borrow();
        let Some(group) = state.group(scope.as_ref()) else {
            let mut map = HashMap::new();
            map.insert(0, fallback_view);
            return (Vec::new(), 0, SplitNode::Leaf { pane_id: 0 }, 0, map);
        };
        let items = group
            .instances
            .iter()
            .map(|inst| TerminalTabItem {
                id: inst.id,
                title: inst.display_title(cx),
                has_unread_bell: inst.all_views().any(|v| v.read(cx).has_unread_bell()),
            })
            .collect();
        let active_index = group
            .active_index
            .min(group.instances.len().saturating_sub(1));
        let active_inst = &group.instances[active_index];
        let views = active_inst
            .panes
            .iter()
            .map(|(&pid, pane)| (pid, pane.view.clone()))
            .collect();
        (
            items,
            active_index,
            active_inst.layout.root().clone(),
            active_inst.active_pane_id,
            views,
        )
    }

    pub(crate) fn toggle_panel_maximized(&self, cx: &mut App) {
        if let Some(nav) = self.services.get::<BuiltinPanelNavigatorKey>() {
            nav.0.toggle_bottom_panel_maximized(cx);
        }
    }

    pub(crate) fn is_panel_maximized(&self, cx: &App) -> bool {
        self.services
            .get::<BuiltinPanelNavigatorKey>()
            .is_some_and(|nav| nav.0.is_bottom_panel_maximized(cx))
    }

    pub(crate) fn split_active_in_last_scope(
        &self,
        axis: SplitAxis,
        dir: PathBuf,
        window: &mut Window,
        cx: &mut App,
    ) {
        let scope = self.state.borrow().last_scope.clone();
        let _ = self.ensure_group_active(&scope, dir.clone(), cx);
        let (new_pane_id, pane) = self.spawn_pane(dir, cx);
        let new_view = pane.view.clone();
        {
            let mut state = self.state.borrow_mut();
            if let Some(group) = state.group_mut(scope.as_ref())
                && let Some(inst) = group.active_instance_mut()
            {
                let target = inst.active_pane_id;
                if inst.layout.split_pane(target, axis, new_pane_id) {
                    inst.panes.insert(new_pane_id, pane);
                    inst.active_pane_id = new_pane_id;
                    state.visibility_dirty = true;
                }
            }
        }
        window.focus(&new_view.read(cx).focus_handle(cx), cx);
        self.sync_visibility(true, scope, cx);
        self.notify(cx);
    }

    pub(crate) fn focus_pane_in_last_scope(&self, pane_id: u64, window: &mut Window, cx: &mut App) {
        let view = {
            let mut state = self.state.borrow_mut();
            let scope = state.last_scope.clone();
            state
                .group_mut(scope.as_ref())
                .and_then(TerminalSessionGroup::active_instance_mut)
                .and_then(|inst| {
                    let pane = inst.panes.get(&pane_id)?;
                    inst.active_pane_id = pane_id;
                    Some(pane.view.clone())
                })
        };
        if let Some(view) = view {
            window.focus(&view.read(cx).focus_handle(cx), cx);
            self.notify(cx);
        }
    }

    pub(crate) fn close_active_pane_in_last_scope(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let scope = self.state.borrow().last_scope.clone();
        let next_view = {
            let mut state = self.state.borrow_mut();
            let Some(group) = state.group_mut(scope.as_ref()) else {
                return false;
            };
            let Some(inst) = group.active_instance_mut() else {
                return false;
            };
            let current = inst.active_pane_id;
            let Some(next_id) = inst.layout.close_pane(current) else {
                return false;
            };
            inst.panes.remove(&current);
            inst.active_pane_id = next_id;
            let view = inst.panes.get(&next_id).map(|p| p.view.clone());
            state.visibility_dirty = true;
            view
        };
        if let Some(view) = next_view {
            window.focus(&view.read(cx).focus_handle(cx), cx);
        }
        self.sync_visibility(true, scope, cx);
        self.notify(cx);
        true
    }

    pub(crate) fn rename_session_in_last_scope(
        &self,
        session_id: u64,
        name: Option<String>,
        cx: &mut App,
    ) {
        let normalized = name.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        let changed = {
            let mut state = self.state.borrow_mut();
            let scope = state.last_scope.clone();
            state
                .group_mut(scope.as_ref())
                .and_then(|group| group.instances.iter_mut().find(|i| i.id == session_id))
                .map(|inst| {
                    inst.custom_title = normalized;
                    true
                })
                .unwrap_or(false)
        };
        if changed {
            self.notify(cx);
        }
    }

    pub(crate) fn close_other_sessions_in_last_scope(
        &self,
        keep_id: u64,
        window: &mut Window,
        cx: &mut App,
    ) {
        let scope = self.state.borrow().last_scope.clone();
        let active_view = {
            let mut state = self.state.borrow_mut();
            let Some(group) = state.group_mut(scope.as_ref()) else {
                return;
            };
            if group.instances.len() <= 1 || !group.instances.iter().any(|i| i.id == keep_id) {
                return;
            }
            group.instances.retain(|i| i.id == keep_id);
            group.active_index = 0;
            let view = group.active_view();
            state.visibility_dirty = true;
            view
        };
        if let Some(view) = active_view {
            window.focus(&view.read(cx).focus_handle(cx), cx);
        }
        self.sync_visibility(true, scope, cx);
        self.notify(cx);
    }

    pub(crate) fn start_renaming_tab(
        self: &Rc<Self>,
        session_id: u64,
        current_title: String,
        window: &mut Window,
        cx: &mut App,
    ) {
        use gpui_kit::component::input::{InputEvent, InputState};

        let input = cx.new(|cx| InputState::new(window, cx).default_value(current_title));
        let rt = Rc::clone(self);
        let window_handle = window.window_handle();
        let sub = cx.subscribe(&input, move |input, event, cx| match event {
            InputEvent::PressEnter { .. } => {
                let val = input.read(cx).value().to_string();
                rt.ui.borrow_mut().renaming_tab = None;
                rt.rename_session_in_last_scope(session_id, Some(val), cx);
                let active = {
                    let state = rt.state.borrow();
                    state
                        .group(state.last_scope.as_ref())
                        .and_then(TerminalSessionGroup::active_view)
                };
                if let Some(view) = active {
                    let _ = window_handle.update(cx, |_, window, cx| {
                        window.focus(&view.read(cx).focus_handle(cx), cx);
                    });
                }
            }
            InputEvent::Blur => {
                let val = input.read(cx).value().to_string();
                let still_same = rt
                    .ui
                    .borrow()
                    .renaming_tab
                    .as_ref()
                    .is_some_and(|(id, _, _)| *id == session_id);
                if still_same {
                    rt.ui.borrow_mut().renaming_tab = None;
                    rt.rename_session_in_last_scope(session_id, Some(val), cx);
                }
            }
            _ => {}
        });
        input.update(cx, |state, cx| state.focus(window, cx));
        self.ui.borrow_mut().renaming_tab = Some((session_id, input, sub));
        self.notify(cx);
    }

    pub(crate) fn cancel_renaming_tab(&self, cx: &mut App) {
        if self.ui.borrow_mut().renaming_tab.take().is_some() {
            self.notify(cx);
        }
    }

    pub(crate) fn renaming_tab_input(
        &self,
        session_id: u64,
    ) -> Option<Entity<gpui_kit::component::input::InputState>> {
        self.ui
            .borrow()
            .renaming_tab
            .as_ref()
            .filter(|(id, _, _)| *id == session_id)
            .map(|(_, input, _)| input.clone())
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
        let view = instance.active_view();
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

    pub(crate) fn close_session(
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

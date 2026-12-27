use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use githunk_backend::AsyncTerminalExecutor;
use githunk_shell_services::{
    LogPanelDragSide, LogPanelTerminalTab, TerminalAlertCallback, TerminalPidInspector,
    TerminalRuntimeService, TerminalScope,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Entity, EntityId, Focusable, IntoElement as _, Subscription,
    Window,
};

use crate::backend::TerminalBackendFactory;
use crate::{TerminalView, TerminalViewEvent};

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

type TerminalNotifyCallback = Rc<dyn Fn(&mut App)>;

#[derive(Default)]
struct TerminalRuntimeState {
    sessions: HashMap<(u64, PathBuf), TerminalSessionGroup>,
    fallback: TerminalSessionGroup,
    next_id: u64,
    last_scope: TerminalScope,
    last_visible_id: Option<EntityId>,
    visibility_dirty: bool,
    executor: Option<Rc<dyn AsyncTerminalExecutor>>,
    on_notify: Option<TerminalNotifyCallback>,
    on_alert: Option<TerminalAlertCallback>,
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
    state: RefCell<TerminalRuntimeState>,
}

impl TerminalRuntimeController {
    pub(crate) fn new(backend_factory: Option<Rc<dyn TerminalBackendFactory>>) -> Self {
        let initial = TerminalRuntimeState {
            next_id: 1,
            ..Default::default()
        };
        Self {
            backend_factory,
            state: RefCell::new(initial),
        }
    }

    fn spawn_instance(&self, dir: PathBuf, cx: &mut App) -> TerminalInstance {
        let (id, executor, on_notify, on_alert) = {
            let mut state = self.state.borrow_mut();
            let id = state.next_id;
            state.next_id += 1;
            state.visibility_dirty = true;
            (
                id,
                state.executor.clone(),
                state.on_notify.clone(),
                state.on_alert.clone(),
            )
        };
        let factory = self.backend_factory.as_deref();
        let view = cx.new(|cx| TerminalView::new_with_factory(factory, dir, executor, cx));
        let _subscription = cx.observe(&view, move |view, cx| {
            if view.read(cx).is_visible()
                && let Some(notify) = on_notify.as_ref()
            {
                notify(cx);
            }
        });
        let _event_subscription =
            cx.subscribe(&view, move |view, _event: &TerminalViewEvent, cx| {
                if let Some(alert) = on_alert.as_ref() {
                    alert(view.entity_id(), cx);
                }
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
        let _ = self.add_session(scope.clone(), dir, window, cx);
        self.sync_visibility(true, scope, cx);
        if let Some(on_notify) = self.state.borrow().on_notify.clone() {
            on_notify(cx);
        }
    }

    pub(crate) fn close_active_session_if_multiple(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let (scope, count, active_index) = {
            let state = self.state.borrow();
            let scope = state.last_scope.clone();
            let count = state.group(scope.as_ref()).map_or(0, |g| g.instances.len());
            let active_index = state.group(scope.as_ref()).map_or(0, |g| g.active_index);
            (scope, count, active_index)
        };
        if count <= 1 {
            return false;
        }
        self.close_session(scope.clone(), active_index, window, cx);
        self.sync_visibility(true, scope, cx);
        if let Some(on_notify) = self.state.borrow().on_notify.clone() {
            on_notify(cx);
        }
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
}

impl TerminalRuntimeService for TerminalRuntimeController {
    fn has_callbacks(&self) -> bool {
        self.state.borrow().on_notify.is_some()
    }

    fn set_callbacks(&self, on_notify: Rc<dyn Fn(&mut App)>, on_alert: TerminalAlertCallback) {
        let mut state = self.state.borrow_mut();
        state.on_notify = Some(on_notify);
        state.on_alert = Some(on_alert);
    }

    fn set_executor(&self, executor: Option<Rc<dyn AsyncTerminalExecutor>>, cx: &mut App) {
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

    fn sync_visibility(&self, visible: bool, scope: TerminalScope, cx: &mut App) {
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

    fn active_tabs_and_view(
        &self,
        scope: TerminalScope,
        dir: PathBuf,
        cx: &mut App,
    ) -> (Vec<LogPanelTerminalTab>, usize, AnyElement) {
        let view = self.ensure_group_active(&scope, dir, cx);
        let state = self.state.borrow();
        let Some(group) = state.group(scope.as_ref()) else {
            return (Vec::new(), 0, view.into_any_element());
        };
        let items = group
            .instances
            .iter()
            .map(|inst| LogPanelTerminalTab {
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
        side: LogPanelDragSide,
        _cx: &mut App,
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
            LogPanelDragSide::Before => target_idx,
            LogPanelDragSide::After => target_idx + 1,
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

    fn session_count(&self, scope: Option<&(u64, PathBuf)>) -> usize {
        self.state
            .borrow()
            .group(scope)
            .map_or(0, |group| group.instances.len())
    }

    fn active_index(&self, scope: Option<&(u64, PathBuf)>) -> usize {
        self.state
            .borrow()
            .group(scope)
            .map_or(0, |group| group.active_index)
    }

    fn retain_open_tabs(&self, open_tab_ids: &HashSet<u64>) {
        let mut state = self.state.borrow_mut();
        state
            .sessions
            .retain(|(id, _), _| open_tab_ids.contains(id));
        state.visibility_dirty = true;
    }

    fn clear_all_repo_sessions(&self) {
        let mut state = self.state.borrow_mut();
        state.sessions.clear();
        state.last_visible_id = None;
        state.visibility_dirty = true;
    }

    fn clear_fallback_sessions(&self) {
        let mut state = self.state.borrow_mut();
        state.fallback.instances.clear();
        state.fallback.active_index = 0;
        state.last_visible_id = None;
        state.visibility_dirty = true;
    }

    fn is_active_terminal_focused(
        &self,
        scope: Option<&(u64, PathBuf)>,
        window: &Window,
        cx: &App,
    ) -> bool {
        let view = self
            .state
            .borrow()
            .group(scope)
            .and_then(TerminalSessionGroup::active_view);
        view.is_some_and(|view| view.read(cx).focus_handle(cx).is_focused(window))
    }

    fn is_terminal_entity_focused(&self, entity_id: EntityId, window: &Window, cx: &App) -> bool {
        let view = self
            .state
            .borrow()
            .all_views()
            .into_iter()
            .find(|view| view.entity_id() == entity_id);
        view.is_some_and(|view| view.read(cx).focus_handle(cx).is_focused(window))
    }

    fn shell_pids_for_tabs(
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

    fn running_commands_sync_for_tabs(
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

    fn running_commands_all(&self, cx: &App) -> Vec<String> {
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
        for group in state.sessions.values() {
            collect(group);
        }
        collect(&state.fallback);
        commands
    }

    fn running_commands_for_scope(&self, has_repo: bool, cx: &App) -> Vec<String> {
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

    fn shell_pids_for_scope(&self, has_repo: bool, cx: &App) -> Vec<u32> {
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

    fn pid_inspector(&self) -> Option<TerminalPidInspector> {
        self.backend_factory.as_ref().map(|f| f.pid_inspector())
    }
}

#[cfg(any(test, feature = "test-support"))]
pub trait TerminalTestService: 'static {
    fn active_view(&self, scope: TerminalScope, dir: PathBuf, cx: &mut App)
    -> Entity<TerminalView>;
    fn view_for_scope(&self, scope: Option<&(u64, PathBuf)>) -> Option<Entity<TerminalView>>;
    fn total_sessions(&self) -> usize;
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
}

#[cfg(any(test, feature = "test-support"))]
pub struct TerminalTestServiceKey;

#[cfg(any(test, feature = "test-support"))]
impl githunk_plugin_api::ServiceKey for TerminalTestServiceKey {
    type Service = dyn TerminalTestService;
}

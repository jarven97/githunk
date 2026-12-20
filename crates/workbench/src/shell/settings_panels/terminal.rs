use super::*;

impl AppShell {
    pub fn set_bottom_panel_tab(
        &mut self,
        tab: BottomPanelTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.bottom_panel.bottom_panel_tab != tab {
            self.bottom_panel.bottom_panel_tab = tab;
            app_log::info("ui", "switch-bottom-panel-tab", format!("{tab:?}"));
        }
        if self.settings_form.settings.dock.bottom_tab != tab {
            self.settings_form.settings.dock.bottom_tab = tab;
            self.save_settings();
        }
        if self.bottom_panel.log_panel_minimized {
            self.set_log_panel_minimized(false, window, cx);
            return;
        }
        match tab {
            BottomPanelTab::Terminal => {
                self.release_hidden_log_caches();
                let terminal = self.active_terminal_view(cx);
                window.focus(&terminal.read(cx).focus_handle(cx), cx);
            }
            BottomPanelTab::Reflog => {
                self.release_hidden_log_caches();
                self.ensure_reflog_loaded(false, cx);
            }
            BottomPanelTab::RepoLog => {
                self.bottom_panel.app_log_cache = None;
                self.ensure_repo_log_loaded(cx);
            }
            BottomPanelTab::AppLog => {
                self.bottom_panel.log_panel_cache = None;
                self.ensure_app_log_loaded(cx);
            }
        }
        self.sync_terminal_visibility(cx);
        cx.notify();
    }

    pub(crate) fn default_terminal_dir(&self) -> PathBuf {
        self.host
            .home_dir()
            .or_else(|| self.host.default_export_dir())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    pub fn active_terminal_scope(&self, cx: &App) -> (Option<(u64, PathBuf)>, PathBuf) {
        if let Some(tab) = self.active_tab() {
            let tab = tab.read(cx);
            let dir = tab.active_worktree.clone();
            (Some((tab.id, dir.clone())), dir)
        } else {
            (None, self.default_terminal_dir())
        }
    }

    pub fn sync_terminal_visibility(&mut self, cx: &mut Context<Self>) {
        let terminal_visible = self.active_tab().is_some()
            && self.bottom_panel.log_panel_open
            && !self.bottom_panel.log_panel_minimized
            && self.bottom_panel.bottom_panel_tab == BottomPanelTab::Terminal;
        if terminal_visible {
            self.notify_plugin_view_opened("terminal");
        }
        let visible_id = if terminal_visible {
            let (scope, _) = self.active_terminal_scope(cx);
            match scope {
                Some(ref key) => self
                    .bottom_panel
                    .terminal_sessions
                    .get(key)
                    .and_then(TerminalSessionGroup::active_view),
                None => self.bottom_panel.fallback_terminal_sessions.active_view(),
            }
            .map(|view| view.entity_id())
        } else {
            None
        };

        if !self.bottom_panel.terminal_visibility_dirty
            && self.bottom_panel.last_visible_terminal_id == visible_id
        {
            return;
        }
        self.bottom_panel.last_visible_terminal_id = visible_id;
        self.bottom_panel.terminal_visibility_dirty = false;

        let views: Vec<_> = self
            .bottom_panel
            .terminal_sessions
            .values()
            .chain(std::iter::once(
                &self.bottom_panel.fallback_terminal_sessions,
            ))
            .flat_map(|group| group.instances.iter().map(|instance| instance.view.clone()))
            .collect();
        for view in views {
            let target_visible = Some(view.entity_id()) == visible_id;
            if view.read(cx).is_visible() != target_visible {
                view.update(cx, |view, cx| view.set_visible(target_visible, cx));
            }
        }
    }

    pub fn set_terminal_executor(
        &mut self,
        executor: Option<Rc<dyn githunk_backend::AsyncTerminalExecutor>>,
        cx: &mut Context<Self>,
    ) {
        self.services.terminal = executor.clone();
        let views: Vec<_> = self
            .bottom_panel
            .terminal_sessions
            .values()
            .chain(std::iter::once(
                &self.bottom_panel.fallback_terminal_sessions,
            ))
            .flat_map(|group| group.instances.iter().map(|instance| instance.view.clone()))
            .collect();
        for view in views {
            let exec = executor.clone();
            view.update(cx, |view, cx| view.set_executor(exec, cx));
        }
    }

    pub(crate) fn spawn_terminal_instance(
        &mut self,
        dir: PathBuf,
        cx: &mut Context<Self>,
    ) -> TerminalInstance {
        let id = self.bottom_panel.next_terminal_id;
        self.bottom_panel.next_terminal_id += 1;
        let factory = self
            .plugins
            .services()
            .get::<githunk_terminal::TerminalBackendKey>();
        let executor = self.services.terminal.clone();
        let view =
            cx.new(|cx| ui::TerminalView::new_with_factory(factory.as_deref(), dir, executor, cx));
        let _subscription = cx.observe(&view, |_, view, cx| {
            if view.read(cx).is_visible() {
                cx.notify();
            }
        });
        self.bottom_panel.terminal_visibility_dirty = true;
        let _event_subscription =
            cx.subscribe(&view, |app, view, _event: &ui::TerminalViewEvent, cx| {
                app.notify_terminal_pet_alert(&view, cx);
            });
        TerminalInstance {
            id,
            view,
            _subscription,
            _event_subscription,
        }
    }

    pub(crate) fn ensure_active_terminal_group(&mut self, cx: &mut Context<Self>) {
        let (scope, dir) = self.active_terminal_scope(cx);
        let is_empty = match &scope {
            Some(key) => self
                .bottom_panel
                .terminal_sessions
                .get(key)
                .is_none_or(|group| group.instances.is_empty()),
            None => self
                .bottom_panel
                .fallback_terminal_sessions
                .instances
                .is_empty(),
        };
        if !is_empty {
            return;
        }
        let instance = self.spawn_terminal_instance(dir, cx);
        let group = match scope {
            Some(key) => self.bottom_panel.terminal_sessions.entry(key).or_default(),
            None => &mut self.bottom_panel.fallback_terminal_sessions,
        };
        group.instances.push(instance);
        group.active_index = 0;
    }

    pub fn active_terminal_view(&mut self, cx: &mut Context<Self>) -> Entity<ui::TerminalView> {
        self.ensure_active_terminal_group(cx);
        let (scope, _) = self.active_terminal_scope(cx);
        let group = match scope {
            Some(key) => self
                .bottom_panel
                .terminal_sessions
                .get(&key)
                .expect("terminal group ensured"),
            None => &self.bottom_panel.fallback_terminal_sessions,
        };
        group.active_view().expect("active terminal ensured")
    }

    pub fn restart_active_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.active_terminal_view(cx);
        view.update(cx, |view, cx| view.restart(cx));
        window.focus(&view.read(cx).focus_handle(cx), cx);
    }

    pub fn clear_active_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.active_terminal_view(cx);
        view.update(cx, |view, cx| view.clear(cx));
        window.focus(&view.read(cx).focus_handle(cx), cx);
    }

    pub fn active_terminal_tabs(
        &mut self,
        cx: &mut Context<Self>,
    ) -> (Vec<ui::TerminalTabItem>, usize, Entity<ui::TerminalView>) {
        self.ensure_active_terminal_group(cx);
        let (scope, _) = self.active_terminal_scope(cx);
        let group = match scope {
            Some(key) => self
                .bottom_panel
                .terminal_sessions
                .get(&key)
                .expect("terminal group ensured"),
            None => &self.bottom_panel.fallback_terminal_sessions,
        };
        let items = group
            .instances
            .iter()
            .map(|instance| ui::TerminalTabItem {
                id: instance.id,
                title: instance.view.read(cx).display_title().to_owned(),
            })
            .collect();
        let active_index = group
            .active_index
            .min(group.instances.len().saturating_sub(1));
        let view = group.active_view().expect("active terminal ensured");
        (items, active_index, view)
    }

    pub fn add_terminal_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_active_terminal_group(cx);
        let (scope, dir) = self.active_terminal_scope(cx);
        let instance = self.spawn_terminal_instance(dir, cx);
        let view = instance.view.clone();
        let group = match scope {
            Some(key) => self.bottom_panel.terminal_sessions.entry(key).or_default(),
            None => &mut self.bottom_panel.fallback_terminal_sessions,
        };
        group.instances.push(instance);
        let active_index = group.instances.len() - 1;
        group.active_index = active_index;
        self.bottom_panel
            .terminal_tabs_scroll
            .scroll_to_item(active_index);
        window.focus(&view.read(cx).focus_handle(cx), cx);
        self.sync_terminal_visibility(cx);
        cx.notify();
    }

    pub fn select_terminal_session(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (scope, _) = self.active_terminal_scope(cx);
        let view = {
            let group = match scope {
                Some(key) => self.bottom_panel.terminal_sessions.get_mut(&key),
                None => Some(&mut self.bottom_panel.fallback_terminal_sessions),
            };
            let Some(group) = group else {
                return;
            };
            if index >= group.instances.len() {
                return;
            }
            group.active_index = index;
            group.active_view()
        };
        self.bottom_panel.terminal_tabs_scroll.scroll_to_item(index);
        if let Some(view) = view {
            window.focus(&view.read(cx).focus_handle(cx), cx);
        }
        self.sync_terminal_visibility(cx);
        cx.notify();
    }

    pub fn close_terminal_session(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (scope, _) = self.active_terminal_scope(cx);
        let view = {
            let group = match scope {
                Some(key) => self.bottom_panel.terminal_sessions.get_mut(&key),
                None => Some(&mut self.bottom_panel.fallback_terminal_sessions),
            };
            let Some(group) = group else {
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
        self.sync_terminal_visibility(cx);
        cx.notify();
    }

    pub fn update_terminal_tab_drag_auto_scroll(
        &mut self,
        cursor: gpui_kit::Point<gpui_kit::Pixels>,
        viewport_bounds: gpui_kit::Bounds<gpui_kit::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let within_y = cursor.y >= viewport_bounds.top() - gpui_kit::px(24.0)
            && cursor.y <= viewport_bounds.bottom() + gpui_kit::px(24.0);
        if !within_y {
            self.bottom_panel.terminal_tab_drag_cursor_x = None;
            self.bottom_panel.terminal_tab_drag_auto_scroll_task = None;
            return;
        }
        self.bottom_panel.terminal_tab_drag_cursor_x = Some(f32::from(cursor.x));
        if tabs::auto_scroll_horizontal_tab_bar(&self.bottom_panel.terminal_tabs_scroll, cursor.x) {
            cx.notify();
            if self
                .bottom_panel
                .terminal_tab_drag_auto_scroll_task
                .is_none()
            {
                let task = cx.spawn(async move |app, cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(16))
                            .await;
                        let keep_going = app
                            .update(cx, |app, cx| {
                                if !cx.has_active_drag() {
                                    app.bottom_panel.terminal_tab_drag_cursor_x = None;
                                    app.bottom_panel.terminal_tab_drag_auto_scroll_task = None;
                                    return false;
                                }
                                let Some(cursor_x) = app.bottom_panel.terminal_tab_drag_cursor_x
                                else {
                                    app.bottom_panel.terminal_tab_drag_auto_scroll_task = None;
                                    return false;
                                };
                                if tabs::auto_scroll_horizontal_tab_bar(
                                    &app.bottom_panel.terminal_tabs_scroll,
                                    gpui_kit::px(cursor_x),
                                ) {
                                    cx.notify();
                                    true
                                } else {
                                    app.bottom_panel.terminal_tab_drag_auto_scroll_task = None;
                                    false
                                }
                            })
                            .unwrap_or(false);
                        if !keep_going {
                            break;
                        }
                    }
                });
                self.bottom_panel.terminal_tab_drag_auto_scroll_task = Some(task);
            }
        } else {
            self.bottom_panel.terminal_tab_drag_auto_scroll_task = None;
        }
    }

    pub fn set_terminal_tab_drag_indicator(
        &mut self,
        indicator: Option<(u64, DragInsertSide)>,
        cx: &mut Context<Self>,
    ) {
        if self.bottom_panel.terminal_tab_drag_indicator != indicator {
            self.bottom_panel.terminal_tab_drag_indicator = indicator;
            cx.notify();
        }
    }

    pub fn drop_terminal_session(
        &mut self,
        dragged_id: u64,
        target_id: u64,
        cx: &mut Context<Self>,
    ) {
        self.bottom_panel.terminal_tab_drag_cursor_x = None;
        self.bottom_panel.terminal_tab_drag_auto_scroll_task = None;
        let indicator = self.bottom_panel.terminal_tab_drag_indicator.take();
        if let Some((indicator_target, side)) = indicator
            && indicator_target == target_id
        {
            self.move_terminal_session_with_side(dragged_id, target_id, side, cx);
        } else {
            self.move_terminal_session_with_side(dragged_id, target_id, DragInsertSide::Before, cx);
        }
    }

    pub fn drop_terminal_session_at_indicator(&mut self, dragged_id: u64, cx: &mut Context<Self>) {
        self.bottom_panel.terminal_tab_drag_cursor_x = None;
        self.bottom_panel.terminal_tab_drag_auto_scroll_task = None;
        if let Some((target_id, side)) = self.bottom_panel.terminal_tab_drag_indicator.take() {
            self.move_terminal_session_with_side(dragged_id, target_id, side, cx);
        }
    }

    pub fn move_terminal_session_with_side(
        &mut self,
        dragged_id: u64,
        target_id: u64,
        side: DragInsertSide,
        cx: &mut Context<Self>,
    ) {
        self.bottom_panel.terminal_tab_drag_indicator = None;
        self.bottom_panel.terminal_tab_drag_cursor_x = None;
        self.bottom_panel.terminal_tab_drag_auto_scroll_task = None;
        let (scope, _) = self.active_terminal_scope(cx);
        let group = match scope {
            Some(key) => self.bottom_panel.terminal_sessions.get_mut(&key),
            None => Some(&mut self.bottom_panel.fallback_terminal_sessions),
        };
        let Some(group) = group else {
            return;
        };
        let (Some(from), Some(target_idx)) = (
            group
                .instances
                .iter()
                .position(|inst| inst.id == dragged_id),
            group.instances.iter().position(|inst| inst.id == target_id),
        ) else {
            return;
        };
        if from == target_idx {
            cx.notify();
            return;
        }
        let desired_slot = match side {
            DragInsertSide::Before => target_idx,
            DragInsertSide::After => target_idx + 1,
        };
        let to = if from < desired_slot {
            desired_slot - 1
        } else {
            desired_slot
        };
        if from == to || to >= group.instances.len() {
            cx.notify();
            return;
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
        self.bottom_panel
            .terminal_tabs_scroll
            .scroll_to_item(group.active_index);
        cx.notify();
    }

    pub fn ensure_inspector_expanded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.inspector_collapsed {
            self.set_inspector_collapsed(false, window, cx);
        }
    }

    pub fn set_inspector_collapsed(
        &mut self,
        collapsed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.inspector_collapsed != collapsed {
            self.inspector_collapsed = collapsed;
        }
        if self.settings_form.settings.dock.right_collapsed != collapsed {
            self.settings_form.settings.dock.right_collapsed = collapsed;
            self.save_settings();
        }
        self.workspace_dock
            .set_inspector_collapsed(collapsed, window, cx);
        cx.notify();
    }

    pub fn toggle_log_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_log_panel_open(!self.bottom_panel.log_panel_open, window, cx);
    }

    pub fn active_tab_log_directories(&self, cx: &Context<Self>) -> Vec<PathBuf> {
        let Some(tab) = self.active_tab() else {
            return Vec::new();
        };
        let tab = tab.read(cx);
        let mut directories = Vec::new();
        let mut push_unique = |path: PathBuf| {
            if !directories.contains(&path) {
                directories.push(path);
            }
        };
        push_unique(tab.active_worktree.clone());
        push_unique(tab.path.clone());
        if let Some(snapshot) = &tab.snapshot {
            push_unique(snapshot.context.work_dir.clone());
            for worktree in &snapshot.worktrees {
                push_unique(worktree.path.clone());
            }
        }
        directories
    }
}

pub fn is_conflict_error_message(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    const PATTERNS: &[&str] = &[
        "conflict (",
        "merge conflict",
        "automatic merge failed",
        "fix conflicts",
        "resolve all conflicts",
        "resolve any other conflicts",
        "after resolving the conflicts",
        "unresolved conflict",
        "unmerged files",
        "unmerged paths",
        "needs merge",
        "failed to merge submodule",
        "conflicted submodule",
        "submodulemergeconflict",
        "could not apply",
        "合并冲突",
    ];
    PATTERNS.iter().any(|pattern| lower.contains(pattern))
}

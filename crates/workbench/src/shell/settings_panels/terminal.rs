use super::*;

impl AppShell {
    pub(crate) fn terminal_runtime(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<Rc<dyn githunk_shell_services::TerminalRuntimeService>> {
        let svc = self
            .plugins
            .services()
            .get::<githunk_shell_services::TerminalRuntimeServiceKey>()?;
        if !svc.has_callbacks() {
            let app_weak = cx.weak_entity();
            let app_alert = cx.weak_entity();
            svc.set_callbacks(
                Rc::new(move |cx| {
                    let _ = app_weak.update(cx, |_, cx| cx.notify());
                }),
                Rc::new(move |_entity_id, cx| {
                    let _ = app_alert.update(cx, |app, cx| app.trigger_terminal_command_alert(cx));
                }),
            );
            if self.services.terminal.is_some() {
                svc.set_executor(self.services.terminal.clone(), cx);
            }
        }
        Some(svc)
    }

    pub fn set_bottom_panel_tab(
        &mut self,
        tab: BottomPanelTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.bottom_panel.bottom_panel_tab != tab {
            self.bottom_panel.bottom_panel_tab = tab.clone();
            app_log::info("ui", "switch-bottom-panel-tab", format!("{tab:?}"));
        }
        if self.settings_form.settings.dock.bottom_tab != tab {
            self.settings_form.settings.dock.bottom_tab = tab.clone();
            self.save_settings();
        }
        if self.is_active_log_panel_minimized() {
            self.set_log_panel_minimized(false, window, cx);
            return;
        }
        self.sync_terminal_visibility(cx);
        match tab.id() {
            githunk_shell_services::LOG_PANEL_REFLOG_TAB_ID => {
                self.release_hidden_log_caches();
                self.ensure_reflog_loaded(false, cx);
            }
            githunk_shell_services::LOG_PANEL_REPO_LOG_TAB_ID => {
                if let Some(svc) = self
                    .plugins
                    .services()
                    .get::<githunk_shell_services::LogPanelRuntimeServiceKey>()
                {
                    svc.clear_app_log_cache();
                }
                self.ensure_repo_log_loaded(cx);
            }
            githunk_shell_services::LOG_PANEL_APP_LOG_TAB_ID => {
                if let Some(svc) = self
                    .plugins
                    .services()
                    .get::<githunk_shell_services::LogPanelRuntimeServiceKey>()
                {
                    svc.clear_repo_log_cache();
                }
                self.ensure_app_log_loaded(cx);
            }
            other => {
                self.release_hidden_log_caches();
                self.activate_bottom_panel_plugin_tab(other, window, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn activate_bottom_panel_plugin_tab(
        &mut self,
        tab_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let views = self.visible_plugin_views_for_slot(crate::plugin::ViewSlot::BottomPanelTab, cx);
        if let Some(view) = views.into_iter().find(|v| v.id == tab_id) {
            let read_ctx = self.plugin_read_context_for(view.plugin_id, cx);
            view.activate_isolated(&read_ctx, window, cx);
        }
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
        let panel_visible = self.is_active_log_panel_open() && !self.is_active_log_panel_minimized();
        if panel_visible && !is_log_panel_tab(&self.bottom_panel.bottom_panel_tab) {
            let plugin_tab_id = self.bottom_panel.bottom_panel_tab.0.clone();
            self.notify_plugin_view_opened(plugin_tab_id.as_ref(), cx);
        }
        let terminal_visible =
            panel_visible && is_terminal_bottom_tab(&self.bottom_panel.bottom_panel_tab);
        let (scope, _) = self.active_terminal_scope(cx);
        if let Some(svc) = self.terminal_runtime(cx) {
            svc.sync_visibility(terminal_visible, scope, cx);
        }
    }

    pub fn set_terminal_executor(
        &mut self,
        executor: Option<Rc<dyn githunk_backend::AsyncTerminalExecutor>>,
        cx: &mut Context<Self>,
    ) {
        self.services.terminal = executor.clone();
        if let Some(svc) = self.terminal_runtime(cx) {
            svc.set_executor(executor, cx);
        }
    }

    pub fn restart_active_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (scope, dir) = self.active_terminal_scope(cx);
        if let Some(svc) = self.terminal_runtime(cx) {
            svc.restart_active(scope, dir, window, cx);
        }
    }

    pub fn clear_active_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (scope, dir) = self.active_terminal_scope(cx);
        if let Some(svc) = self.terminal_runtime(cx) {
            svc.clear_active(scope, dir, window, cx);
        }
    }

    pub fn active_terminal_tabs(
        &mut self,
        cx: &mut Context<Self>,
    ) -> (Vec<ui::TerminalTabItem>, usize, Option<AnyElement>) {
        let (scope, dir) = self.active_terminal_scope(cx);
        if let Some(svc) = self.terminal_runtime(cx) {
            let (tabs, active_index, view) = svc.active_tabs_and_view(scope, dir, cx);
            (tabs, active_index, Some(view))
        } else {
            (Vec::new(), 0, None)
        }
    }

    pub fn add_terminal_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (scope, dir) = self.active_terminal_scope(cx);
        if let Some(svc) = self.terminal_runtime(cx) {
            let active_index = svc.add_session(scope, dir, window, cx);
            self.bottom_panel
                .terminal_tabs_scroll
                .scroll_to_item(active_index);
        }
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
        if let Some(svc) = self.terminal_runtime(cx) {
            svc.select_session(scope, index, window, cx);
            self.bottom_panel.terminal_tabs_scroll.scroll_to_item(index);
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
        if let Some(svc) = self.terminal_runtime(cx) {
            svc.close_session(scope, index, window, cx);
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
        if let Some(svc) = self.terminal_runtime(cx)
            && svc.reorder_session(
                scope.clone(),
                dragged_id,
                target_id,
                Self::to_log_panel_drag_side(side),
                cx,
            )
        {
            let active_index = svc.active_index(scope.as_ref());
            self.bottom_panel
                .terminal_tabs_scroll
                .scroll_to_item(active_index);
            cx.notify();
        }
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
        self.set_log_panel_open(!self.is_active_log_panel_open(), window, cx);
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

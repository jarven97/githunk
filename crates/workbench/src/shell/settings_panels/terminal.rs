use super::*;

impl AppShell {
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
        self.sync_bottom_panel_visibility(cx);
        self.activate_bottom_panel_plugin_tab(tab.id(), window, cx);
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

    pub fn sync_bottom_panel_visibility(&mut self, cx: &mut Context<Self>) {
        let panel_visible =
            self.is_active_log_panel_open() && !self.is_active_log_panel_minimized();
        let active_tab_id = self.bottom_panel.bottom_panel_tab.0.to_string();
        if panel_visible {
            self.notify_plugin_view_opened(&active_tab_id, cx);
        }
        let (scope, _) = self.active_terminal_scope(cx);
        let next_key = (panel_visible, active_tab_id.clone(), scope.clone());
        if self.bottom_panel.last_bottom_panel_visibility.as_ref() == Some(&next_key) {
            return;
        }
        self.bottom_panel.last_bottom_panel_visibility = Some(next_key);
        self.emit_plugin_event(
            crate::plugin::WorkbenchEvent::BottomPanelVisibilityChanged {
                visible: panel_visible,
                active_tab_id,
                scope,
            },
            cx,
        );
    }

    pub fn set_terminal_executor(
        &mut self,
        executor: Option<Rc<dyn githunk_backend::AsyncTerminalExecutor>>,
        cx: &mut Context<Self>,
    ) {
        self.services.terminal = executor.clone();
        if let Some(slot) = self
            .plugins
            .services()
            .get::<githunk_shell_services::HostTerminalExecutorKey>()
        {
            slot.set(executor);
        }
        self.emit_plugin_event(crate::plugin::WorkbenchEvent::BackendServicesUpdated, cx);
    }

    pub fn set_activity_backend(
        &mut self,
        backend: Option<Rc<dyn githunk_backend::AsyncActivityBackend>>,
        cx: &mut Context<Self>,
    ) {
        self.services.activity = backend.clone();
        if let Some(slot) = self
            .plugins
            .services()
            .get::<githunk_shell_services::HostActivityBackendKey>()
        {
            slot.set(backend);
        }
        self.sync_workspace_catalog(cx);
        self.emit_plugin_event(crate::plugin::WorkbenchEvent::BackendServicesUpdated, cx);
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
        let next = !self.is_active_log_panel_open() || self.is_active_log_panel_minimized();
        self.set_log_panel_open(next, window, cx);
    }
}

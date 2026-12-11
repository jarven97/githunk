use super::*;

impl GitHunk {
    pub(crate) fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.command_palette_open && window.has_active_dialog(cx) {
            window.close_dialog(cx);
            self.command_palette_open = false;
            return;
        }
        let snapshot = self.command_palette_snapshot(cx);
        let app_weak = cx.weak_entity();
        let on_execute = std::rc::Rc::new({
            let app = app_weak.clone();
            move |action: ui::CommandPaletteAction, window: &mut Window, cx: &mut App| {
                app.update(cx, |app, cx| {
                    app.execute_command_palette_action(action, window, cx);
                })
                .ok();
            }
        });
        let on_close = std::rc::Rc::new(move |_window: &mut Window, cx: &mut App| {
            app_weak
                .update(cx, |app, _| {
                    app.command_palette_open = false;
                })
                .ok();
        });
        self.command_palette_open = true;
        ui::open_command_palette(snapshot, on_execute, on_close, window, cx);
    }

    pub(crate) fn record_command_palette_mru(&mut self, key: String) {
        if key.trim().is_empty() {
            return;
        }
        let mru = &mut self.settings_form.settings.command_palette_mru;
        mru.retain(|existing| existing != &key);
        mru.insert(0, key);
        mru.truncate(ui::COMMAND_PALETTE_MRU_LIMIT);
        self.save_settings();
    }

    pub(crate) fn command_palette_snapshot(&self, cx: &App) -> ui::CommandPaletteSnapshot {
        let diff_search_open = self.search_inputs.diff_search.is_any_open();
        let repo = self.active_tab().map(|tab| {
            let tab = tab.read(cx);
            let changes = tab.changes();
            let staged_count = changes.iter().filter(|change| change.is_staged()).count();
            let unstaged_count = changes.len().saturating_sub(staged_count);
            let (current_branch, branches, worktrees, stash_count) =
                tab.snapshot.as_ref().map_or_else(
                    || (String::new(), Vec::new(), Vec::new(), 0),
                    |snapshot| {
                        let worktrees = snapshot
                            .worktrees
                            .iter()
                            .map(|wt| ui::CommandPaletteWorktree {
                                label: wt
                                    .path
                                    .file_name()
                                    .map(|name| name.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| wt.path.display().to_string()),
                                branch: wt.branch.clone(),
                                path: wt.path.clone(),
                                is_current: wt.is_current,
                                is_main: wt.is_main,
                            })
                            .collect();
                        (
                            snapshot.branch.clone(),
                            snapshot.branches.clone(),
                            worktrees,
                            snapshot.stashes.len(),
                        )
                    },
                );
            ui::CommandPaletteRepoSnapshot {
                tab_id: tab.id,
                busy: tab.busy.is_some(),
                current_branch,
                branches,
                worktrees,
                unstaged_count,
                staged_count,
                stash_count,
                can_commit: tab.can_commit(),
                sidebar_collapsed: tab.is_sidebar_collapsed(),
                center_view: tab.center_view(),
                diff_search_open,
                active_worktree: tab.active_worktree.clone(),
            }
        });

        let mut name_counts: HashMap<String, usize> = HashMap::new();
        for tab in self.repository_tabs() {
            *name_counts.entry(tab.read(cx).repo_name()).or_insert(0) += 1;
        }
        let duplicate_names: HashSet<String> = name_counts
            .into_iter()
            .filter_map(|(name, count)| (count > 1).then_some(name))
            .collect();

        let active_tab_index = self.tab_state.active_tab;
        let open_tabs = self
            .tab_state
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                let (label, detail) = match tab.id {
                    AppTabId::Repository(_) => {
                        if let Some(repo_tab) = &tab.repository {
                            let repo_tab = repo_tab.read(cx);
                            let label = repository_tab_label(repo_tab, &duplicate_names);
                            let detail = repo_tab
                                .snapshot
                                .as_ref()
                                .map(|snap| snap.branch.clone())
                                .filter(|b| !b.is_empty());
                            (label, detail)
                        } else {
                            (t!("welcome.tab").to_string(), None)
                        }
                    }
                    AppTabId::Welcome => (t!("welcome.tab").to_string(), None),
                    AppTabId::Settings => (t!("settings.title").to_string(), None),
                    AppTabId::Activity => (t!("activity.tab").to_string(), None),
                };
                ui::CommandPaletteOpenTab {
                    id: tab.id,
                    label,
                    detail,
                    is_active: active_tab_index == Some(index),
                }
            })
            .collect();

        let selected_app =
            open_in::resolve_selected_app(self.settings_form.settings.open_in_app.as_deref());
        let mut external_apps: Vec<ui::CommandPaletteExternalApp> = open_in::installed_apps()
            .iter()
            .map(|app| ui::CommandPaletteExternalApp {
                id: app.id.to_owned(),
                label: open_in::display_label(app),
                is_default: app.id == selected_app.id,
            })
            .collect();
        if !external_apps.iter().any(|app| app.id == selected_app.id) {
            external_apps.insert(
                0,
                ui::CommandPaletteExternalApp {
                    id: selected_app.id.to_owned(),
                    label: open_in::display_label(&selected_app),
                    is_default: true,
                },
            );
        }
        external_apps.sort_by_key(|app| !app.is_default);

        let terminal_session_count = if let Some(tab) = self.active_tab() {
            let tab = tab.read(cx);
            let key = (tab.id, tab.active_worktree.clone());
            self.bottom_panel
                .terminal_sessions
                .get(&key)
                .map_or(0, |group| group.instances.len())
        } else {
            self.bottom_panel.fallback_terminal_sessions.instances.len()
        };

        ui::CommandPaletteSnapshot {
            repo,
            open_tabs,
            active_tab_index,
            default_pull: self.settings_form.settings.pull_action,
            external_apps,
            inspector_collapsed: self.inspector_collapsed,
            log_panel_open: self.bottom_panel.log_panel_open,
            bottom_panel_tab: self.bottom_panel.bottom_panel_tab,
            terminal_session_count,
            diff_mode: self.file_tree_diff.diff_mode,
            recent_repositories: self.tab_state.recent_repositories.paths().to_vec(),
            current_theme: self.settings_form.settings.theme,
            mru_keys: self.settings_form.settings.command_palette_mru.clone(),
        }
    }

    pub(crate) fn close_other_tabs(&mut self, cx: &mut Context<Self>) {
        let Some(active_id) = self.active_app_tab().map(|tab| tab.id) else {
            return;
        };
        let ids_to_close: Vec<AppTabId> = self
            .tab_state
            .tabs
            .iter()
            .filter(|tab| tab.id != active_id)
            .map(|tab| tab.id)
            .collect();
        for id in ids_to_close {
            if let Some(index) = self.app_tab_index(id) {
                self.close_tab(index, cx);
            }
        }
    }

    pub(crate) fn close_tabs_to_right(&mut self, cx: &mut Context<Self>) {
        let Some(active_index) = self.tab_state.active_tab else {
            return;
        };
        let ids_to_close: Vec<AppTabId> = self
            .tab_state
            .tabs
            .iter()
            .skip(active_index + 1)
            .map(|tab| tab.id)
            .collect();
        for id in ids_to_close {
            if let Some(index) = self.app_tab_index(id) {
                self.close_tab(index, cx);
            }
        }
    }

    pub(crate) fn close_all_tabs(&mut self, cx: &mut Context<Self>) {
        let ids_to_close: Vec<AppTabId> = self.tab_state.tabs.iter().map(|tab| tab.id).collect();
        for id in ids_to_close {
            if let Some(index) = self.app_tab_index(id) {
                self.close_tab(index, cx);
            }
        }
    }

    pub(crate) fn close_active_terminal_or_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active_terminal = if let Some(tab) = self.active_tab() {
            let tab = tab.read(cx);
            let key = (tab.id, tab.active_worktree.clone());
            self.bottom_panel
                .terminal_sessions
                .get(&key)
                .map(|group| (group.instances.len(), group.active_index))
        } else {
            let group = &self.bottom_panel.fallback_terminal_sessions;
            Some((group.instances.len(), group.active_index))
        };

        if let Some((count, active_index)) = active_terminal
            && count > 1
        {
            self.close_terminal_session(active_index, window, cx);
        } else if self.bottom_panel.log_panel_open
            && self.bottom_panel.bottom_panel_tab == BottomPanelTab::Terminal
        {
            self.set_log_panel_open(false, window, cx);
        }
    }

    pub(crate) fn execute_command_palette_action(
        &mut self,
        action: ui::CommandPaletteAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use ui::CommandPaletteAction;
        self.record_command_palette_mru(action.mru_key());
        match action {
            CommandPaletteAction::FetchAll => {
                self.run_pull_action(settings::PullAction::FetchAll, cx);
            }
            CommandPaletteAction::PullDefault => {
                let pull = self.settings_form.settings.pull_action;
                self.run_pull_action(pull, cx);
            }
            CommandPaletteAction::PullRebase => {
                self.run_pull_action(settings::PullAction::Rebase, cx);
            }
            CommandPaletteAction::Push => self.run_push_action(cx),
            CommandPaletteAction::Refresh => {
                if let Some(tab) = self.active_tab() {
                    self.refresh_tab_with_fetch(tab, cx);
                }
            }
            CommandPaletteAction::StageAll => self.stage_all(cx),
            CommandPaletteAction::UnstageAll => self.unstage_all(cx),
            CommandPaletteAction::Commit => self.commit_active(cx),
            CommandPaletteAction::Stash => self.stash_changes(false, cx),
            CommandPaletteAction::PopStash => self.stash_changes(true, cx),
            CommandPaletteAction::SwitchBranch(branch) => self.switch_branch(branch, cx),
            CommandPaletteAction::SwitchWorktree { tab_id, path } => {
                self.switch_worktree(tab_id, path, cx);
            }
            CommandPaletteAction::SwitchTab(tab_id) => {
                if let Some(index) = self.app_tab_index(tab_id) {
                    self.activate_app_tab(index, cx);
                }
            }
            CommandPaletteAction::CloseCurrentTab => {
                if let Some(index) = self.tab_state.active_tab {
                    self.close_tab(index, cx);
                }
            }
            CommandPaletteAction::CloseOtherTabs => self.close_other_tabs(cx),
            CommandPaletteAction::CloseTabsToRight => self.close_tabs_to_right(cx),
            CommandPaletteAction::CloseAllTabs => self.close_all_tabs(cx),
            CommandPaletteAction::OpenRepository => self.open_picker(window, cx),
            CommandPaletteAction::OpenWorkspace => self.open_workspace_picker(window, cx),
            CommandPaletteAction::SearchCommits => self.focus_commit_search(window, cx),
            CommandPaletteAction::SearchSidebar => self.focus_left_sidebar_search(window, cx),
            CommandPaletteAction::OpenDiffSearch => self.open_diff_search(window, cx),
            CommandPaletteAction::CloseDiffSearch => self.close_all_diff_searches(window, cx),
            CommandPaletteAction::OpenActivity => self.open_activity(None, window, cx),
            CommandPaletteAction::OpenSettings => self.open_settings(cx),
            CommandPaletteAction::OpenSettingsSection(section) => {
                self.open_settings_section(section, cx);
            }
            CommandPaletteAction::OpenWelcome => self.open_welcome(cx),
            CommandPaletteAction::OpenInExternalApp(app_id) => {
                let target_id = open_in::resolve_selected_app(Some(app_id.as_str())).id;
                self.open_active_repo_in_app(target_id, cx);
            }
            CommandPaletteAction::SetSidebarCollapsed(collapsed) => {
                self.set_sidebar_collapsed(collapsed, window, cx);
            }
            CommandPaletteAction::SetInspectorCollapsed(collapsed) => {
                self.set_inspector_collapsed(collapsed, window, cx);
            }
            CommandPaletteAction::SetLogPanelOpen(open) => {
                self.set_log_panel_open(open, window, cx);
            }
            CommandPaletteAction::OpenTerminal => {
                self.set_log_panel_open(true, window, cx);
                self.set_bottom_panel_tab(BottomPanelTab::Terminal, window, cx);
            }
            CommandPaletteAction::NewTerminal => {
                self.set_log_panel_open(true, window, cx);
                self.set_bottom_panel_tab(BottomPanelTab::Terminal, window, cx);
                self.add_terminal_session(window, cx);
            }
            CommandPaletteAction::CloseTerminal => {
                self.close_active_terminal_or_panel(window, cx);
            }
            CommandPaletteAction::ToggleDiffMode => {
                let next_mode = match self.file_tree_diff.diff_mode {
                    DiffMode::Split => DiffMode::Unified,
                    _ => DiffMode::Split,
                };
                if let Some(tab) = self.active_tab() {
                    let state = self.diff_state(&tab, cx);
                    self.set_diff_mode(&state, next_mode, cx);
                } else {
                    self.file_tree_diff.diff_mode = next_mode;
                    self.settings_form.settings.diff_mode = next_mode;
                    self.save_settings();
                    cx.notify();
                }
            }
            CommandPaletteAction::ShowCommitGraph => self.show_graph(cx),
            CommandPaletteAction::OpenRecentRepository(path) => self.open_repository(path, cx),
            CommandPaletteAction::SetTheme(theme) => self.set_theme(theme, cx),
        }
    }
}

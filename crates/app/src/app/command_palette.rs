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

    pub(crate) fn command_palette_snapshot(&self, cx: &App) -> ui::CommandPaletteSnapshot {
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
                active_worktree: tab.active_worktree.clone(),
            }
        });
        let selected_app =
            open_in::resolve_selected_app(self.settings_form.settings.open_in_app.as_deref());
        ui::CommandPaletteSnapshot {
            repo,
            default_pull: self.settings_form.settings.pull_action,
            external_app_label: open_in::display_label(&selected_app),
            inspector_collapsed: self.inspector_collapsed,
            log_panel_open: self.bottom_panel.log_panel_open,
            diff_mode: self.file_tree_diff.diff_mode,
            recent_repositories: self.tab_state.recent_repositories.paths().to_vec(),
            current_theme: self.settings_form.settings.theme,
        }
    }

    pub(crate) fn execute_command_palette_action(
        &mut self,
        action: ui::CommandPaletteAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use ui::CommandPaletteAction;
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
            CommandPaletteAction::OpenRepository => self.open_picker(window, cx),
            CommandPaletteAction::OpenWorkspace => self.open_workspace_picker(window, cx),
            CommandPaletteAction::SearchCommits => self.focus_commit_search(window, cx),
            CommandPaletteAction::SearchSidebar => self.focus_left_sidebar_search(window, cx),
            CommandPaletteAction::OpenActivity => self.open_activity(None, window, cx),
            CommandPaletteAction::OpenSettings => self.open_settings(cx),
            CommandPaletteAction::OpenWelcome => self.open_welcome(cx),
            CommandPaletteAction::OpenInExternalApp => {
                let app_id = open_in::resolve_selected_app(
                    self.settings_form.settings.open_in_app.as_deref(),
                )
                .id;
                self.open_active_repo_in_app(app_id, cx);
            }
            CommandPaletteAction::ToggleSidebar => {
                let collapsed = self
                    .active_tab()
                    .is_some_and(|tab| tab.read(cx).is_sidebar_collapsed());
                self.set_sidebar_collapsed(!collapsed, window, cx);
            }
            CommandPaletteAction::ToggleInspector => {
                let collapsed = self.inspector_collapsed;
                self.set_inspector_collapsed(!collapsed, window, cx);
            }
            CommandPaletteAction::ToggleLogPanel => self.toggle_log_panel(window, cx),
            CommandPaletteAction::NewTerminal => {
                self.set_log_panel_open(true, window, cx);
                self.set_bottom_panel_tab(BottomPanelTab::Terminal, window, cx);
                self.add_terminal_session(window, cx);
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

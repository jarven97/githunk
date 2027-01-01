use super::*;

impl AppShell {
    pub fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette_with_mode(true, window, cx);
    }

    pub fn open_file_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette_with_mode(false, window, cx);
    }

    pub(crate) fn open_palette_with_mode(
        &mut self,
        is_commands: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let initial_query = if is_commands { ">" } else { "" };
        let inline_overlay = self.platform_callbacks.command_palette_presentation
            == githunk_ui::CommandPalettePresentation::InlineOverlay;
        if self.command_palette_open && (inline_overlay || window.has_active_dialog(cx)) {
            if self.command_palette_is_commands == is_commands {
                let dialog_id = self.command_palette_dialog_id.take();
                self.command_palette_open = false;
                self.command_palette_view = None;
                if let Some(dialog_id) = dialog_id {
                    window.close_dialog_by_id(dialog_id, cx);
                } else if inline_overlay {
                    self.focus_handle.focus(window, cx);
                } else {
                    window.close_dialog(cx);
                }
                if !inline_overlay
                    && window.focused(cx).is_none()
                    && !window.has_active_dialog(cx)
                    && !window.has_active_sheet(cx)
                {
                    self.focus_handle.focus(window, cx);
                }
                cx.notify();
            } else {
                self.command_palette_is_commands = is_commands;
                if let Some(view) = self.command_palette_view.clone() {
                    view.update(cx, |view, cx| view.set_query(initial_query, window, cx));
                }
            }
            return;
        }
        let active_tab = self.active_tab();
        if let Some(tab) = active_tab.as_ref() {
            let state = tab.read(cx);
            if state.snapshot.is_some() && !state.repo_files_loaded() && !state.repo_files_loading()
            {
                self.load_repo_files(tab.clone(), cx);
            }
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
        let on_switch_mode = std::rc::Rc::new({
            let app = app_weak.clone();
            move |next_is_commands: bool, window: &mut Window, cx: &mut App| {
                app.update(cx, |app, cx| {
                    app.open_palette_with_mode(next_is_commands, window, cx);
                })
                .ok();
            }
        });
        let query_provider: ui::CommandPaletteQueryProvider = std::rc::Rc::new({
            let app = app_weak.clone();
            move |query: &str, cx: &App| {
                app.upgrade()
                    .map(|entity| entity.read(cx).command_palette_query_commands(query, cx))
                    .unwrap_or_default()
            }
        });
        let closed_dialog_id = std::rc::Rc::new(std::cell::Cell::new(None));
        let on_close = std::rc::Rc::new({
            let closed_dialog_id = closed_dialog_id.clone();
            move |window: &mut Window, cx: &mut App| {
                let app_weak = app_weak.clone();
                let target_id = closed_dialog_id.get();
                // Defer clearing state so closing the dialog synchronously from
                // inside a `AppShell` method (e.g. toggling Cmd+K) cannot
                // re-entrantly borrow `AppShell`.
                window.defer(cx, move |window, cx| {
                    app_weak
                        .update(cx, |app, cx| {
                            if target_id.is_none() || app.command_palette_dialog_id == target_id {
                                app.command_palette_open = false;
                                app.command_palette_dialog_id = None;
                                app.command_palette_view = None;
                                if target_id.is_none()
                                    || (window.focused(cx).is_none()
                                        && !window.has_active_dialog(cx)
                                        && !window.has_active_sheet(cx))
                                {
                                    app.focus_handle.focus(window, cx);
                                }
                                cx.notify();
                            }
                        })
                        .ok();
                });
            }
        });
        self.command_palette_open = true;
        self.command_palette_is_commands = is_commands;
        if inline_overlay {
            let view = ui::create_inline_command_palette(
                snapshot,
                active_tab,
                initial_query,
                on_execute,
                on_switch_mode,
                on_close,
                Some(query_provider),
                window,
                cx,
            );
            view.update(cx, |palette, cx| palette.focus_input(window, cx));
            self.command_palette_dialog_id = None;
            self.command_palette_view = Some(view);
            cx.notify();
        } else {
            let (dialog_id, view) = ui::open_command_palette(
                snapshot,
                active_tab,
                initial_query,
                on_execute,
                on_switch_mode,
                on_close,
                Some(query_provider),
                window,
                cx,
            );
            closed_dialog_id.set(Some(dialog_id));
            self.command_palette_dialog_id = Some(dialog_id);
            self.command_palette_view = Some(view);
        }
    }

    pub fn record_command_palette_mru(&mut self, key: String) {
        if crate::mru::record_mru_key(
            &mut self.settings_form.settings.command_palette_mru,
            key,
            ui::COMMAND_PALETTE_MRU_LIMIT,
        ) {
            self.save_settings();
        }
    }

    pub fn command_palette_snapshot(&self, cx: &App) -> ui::CommandPaletteSnapshot {
        let diff_search_open = self.search_inputs.diff_search.is_any_open();
        let repo = self.active_tab().map(|tab| {
            let tab = tab.read(cx);
            let changes = tab.changes();
            let staged_count = changes.iter().filter(|change| change.is_staged()).count();
            let unstaged_count = changes.len().saturating_sub(staged_count);
            let (current_branch, branches, worktrees, submodules, stash_count) =
                tab.snapshot.as_ref().map_or_else(
                    || (String::new(), Vec::new(), Vec::new(), Vec::new(), 0),
                    |snapshot| {
                        let active_wt = &tab.active_worktree;
                        let worktrees = snapshot
                            .worktrees
                            .iter()
                            .map(|wt| {
                                let label = if let Ok(rel) = wt.path.strip_prefix(active_wt) {
                                    let rel_str = rel.to_string_lossy().replace('\\', "/");
                                    if rel_str.is_empty() {
                                        wt.path
                                            .file_name()
                                            .map(|n| n.to_string_lossy().into_owned())
                                            .unwrap_or_else(|| wt.path.display().to_string())
                                    } else {
                                        rel_str
                                    }
                                } else if let (Some(parent), Some(wt_parent), Some(wt_name)) =
                                    (active_wt.parent(), wt.path.parent(), wt.path.file_name())
                                    && parent == wt_parent
                                {
                                    format!("../{}", wt_name.to_string_lossy())
                                } else {
                                    wt.path
                                        .file_name()
                                        .map(|name| name.to_string_lossy().into_owned())
                                        .unwrap_or_else(|| wt.path.display().to_string())
                                };
                                ui::CommandPaletteWorktree {
                                    label,
                                    branch: wt.branch.clone(),
                                    path: wt.path.clone(),
                                    is_current: wt.is_current,
                                    is_main: wt.is_main,
                                }
                            })
                            .collect();
                        let submodules = snapshot
                            .submodules
                            .iter()
                            .filter_map(|sub_rel| {
                                Self::resolve_submodule_entry_path(
                                    self.host.as_ref(),
                                    &tab.origin,
                                    &tab.active_worktree,
                                    std::path::Path::new(sub_rel),
                                )
                                .map(|path| {
                                    ui::CommandPaletteSubmodule {
                                        name: sub_rel.clone(),
                                        path,
                                    }
                                })
                            })
                            .collect();
                        (
                            snapshot.branch.clone(),
                            snapshot.branches.iter().map(|b| b.to_string()).collect(),
                            worktrees,
                            submodules,
                            snapshot.stashes.len(),
                        )
                    },
                );
            let parent_repo_path = tab.parent_stack.last().cloned();
            let parent_repo_name = parent_repo_path.as_ref().map(|p| {
                p.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| p.display().to_string())
            });
            ui::CommandPaletteRepoSnapshot {
                tab_id: tab.id,
                origin: tab.origin.clone(),
                busy: tab.busy.is_some(),
                current_branch,
                branches,
                worktrees,
                submodules,
                parent_repo_name,
                parent_repo_path,
                unstaged_count,
                staged_count,
                stash_count,
                can_commit: tab.is_committable(),
                can_undo: tab.has_undo(),
                can_redo: tab.has_redo(),
                has_head: tab.snapshot.as_ref().and_then(|s| s.head).is_some(),
                has_visibility_filter: !tab.history_visibility().is_empty(),
                sidebar_collapsed: tab.is_sidebar_collapsed(),
                center_view: tab.center_view(),
                diff_search_open,
                active_worktree: tab.active_worktree.clone(),
                workspace_files: tab.repo_files_arc(),
            }
        });

        let active_tab_index = self.tab_state.active_tab;
        let tab_count = self.tab_state.tabs.len();

        let external_apps = if self.host.capabilities().can_open_in_external_app
            && self
                .active_tab_capabilities(cx)
                .is_none_or(|c| c.supports_local_filesystem)
        {
            let ext_snapshot = self
                .host
                .external_apps_snapshot(self.settings_form.settings.open_in_app.as_deref(), true);
            let selected_id = ext_snapshot.selected.as_ref().map(|app| app.id);
            let mut apps: Vec<ui::CommandPaletteExternalApp> = ext_snapshot
                .installed
                .iter()
                .map(|app| ui::CommandPaletteExternalApp {
                    id: app.id.to_owned(),
                    label: githunk_ui::ui::external_apps::display_label(app),
                    is_default: Some(app.id) == selected_id,
                })
                .collect();
            if let Some(selected_app) = ext_snapshot.selected.as_ref()
                && !apps.iter().any(|app| app.id == selected_app.id)
            {
                apps.insert(
                    0,
                    ui::CommandPaletteExternalApp {
                        id: selected_app.id.to_owned(),
                        label: githunk_ui::ui::external_apps::display_label(selected_app),
                        is_default: true,
                    },
                );
            }
            apps.sort_by_key(|app| !app.is_default);
            apps
        } else {
            Vec::new()
        };

        let to_palette_repo =
            |entry: &githunk_core::workspace::RepositoryEntry| -> ui::CommandPaletteRecentRepository {
                ui::CommandPaletteRecentRepository {
                    origin: entry.origin.clone(),
                    path: entry.path.clone(),
                    display_name: entry.display_name.clone(),
                    display_path: self.plugins.origin_display_path(&entry.origin),
                    icon_path: self
                        .plugins
                        .origin_tab_icon(&entry.origin)
                        .map(|(path, _)| path),
                }
            };
        let recent_repositories: Vec<ui::CommandPaletteRecentRepository> = self
            .tab_state
            .workspaces
            .repositories()
            .iter()
            .map(to_palette_repo)
            .collect();
        let recent_workspace_groups = if self.tab_state.workspaces.should_group() {
            let mut buckets: Vec<(
                &str,
                String,
                Vec<&str>,
                Vec<ui::CommandPaletteRecentRepository>,
            )> = self
                .tab_state
                .workspaces
                .workspaces()
                .iter()
                .map(|ws| {
                    let mut seen_ids = Vec::new();
                    let mut repos = Vec::new();
                    for id in &ws.repositories {
                        if let Some(entry) = self.tab_state.workspaces.repo_entry(id)
                            && !seen_ids.contains(&entry.id.as_str())
                        {
                            seen_ids.push(entry.id.as_str());
                            repos.push(to_palette_repo(entry));
                        }
                    }
                    (ws.id.as_str(), ws.name.clone(), seen_ids, repos)
                })
                .collect();
            let mut ungrouped = Vec::new();
            for entry in self.tab_state.workspaces.repositories() {
                if let Some(ws) = self.tab_state.workspaces.workspace_for_repo_id(&entry.id) {
                    if let Some((_, _, seen_ids, repos)) =
                        buckets.iter_mut().find(|(id, _, _, _)| *id == ws.id)
                        && !seen_ids.contains(&entry.id.as_str())
                    {
                        seen_ids.push(entry.id.as_str());
                        repos.push(to_palette_repo(entry));
                    }
                } else {
                    ungrouped.push(to_palette_repo(entry));
                }
            }
            let mut out: Vec<(String, Vec<ui::CommandPaletteRecentRepository>)> = buckets
                .into_iter()
                .filter(|(_, _, _, repos)| !repos.is_empty())
                .map(|(_, name, _, repos)| (name, repos))
                .collect();
            if !ungrouped.is_empty() {
                out.push((crate::t!("workspace.ungrouped").to_string(), ungrouped));
            }
            out
        } else {
            Vec::new()
        };

        ui::CommandPaletteSnapshot {
            repo,
            tab_count,
            active_tab_index,
            plugin_commands: self
                .plugins
                .collect_commands(&self.plugin_read_context(cx))
                .into_iter()
                .map(|spec| {
                    let shortcut = githunk_ui::keymap::display_plugin_shortcut(
                        &spec.id,
                        spec.default_keybinding.as_ref(),
                        self.plugins.shortcuts(),
                        cx,
                    );
                    crate::plugin::command_spec_to_palette_item(spec, shortcut)
                })
                .collect(),
            default_pull: self.settings_form.settings.pull_action,
            external_apps,
            inspector_collapsed: self.inspector_collapsed,
            tab_bar_placement: self.settings_form.settings.dock.tab_bar_placement,
            standalone_tab_bar_side: self.settings_form.settings.dock.standalone_tab_bar_side,
            sidebar_placement: self.settings_form.settings.dock.sidebar_placement,
            nav_sidebar_hover_open: self.settings_form.settings.dock.nav_sidebar_hover_open,
            diff_mode: self.file_tree_diff.diff_mode,
            detached_diff_open: self.detached_diff.has_any_repo_window(cx),
            recent_repositories,
            recent_workspace_groups,
            current_theme: self.settings_form.settings.theme.clone(),
            mru_keys: self.settings_form.settings.command_palette_mru.clone(),
            shortcuts: githunk_ui::keymap::ACTION_REGISTRY
                .iter()
                .filter_map(|spec| {
                    githunk_ui::keymap::display_shortcut(spec.id, cx)
                        .map(|label| (spec.id.to_owned(), label))
                })
                .collect(),
        }
    }

    pub fn execute_command_palette_action(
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
            CommandPaletteAction::Undo => self.undo_active(cx),
            CommandPaletteAction::Redo => self.redo_active(cx),
            CommandPaletteAction::SoloCurrentBranch => {
                if let Some(tab) = self.active_tab() {
                    let branch = tab
                        .read(cx)
                        .snapshot
                        .as_ref()
                        .map(|s| s.branch.clone())
                        .unwrap_or_default();
                    if !branch.is_empty() && branch != "HEAD" {
                        let target = githunk_core::VisibilityTarget::LocalBranch(branch);
                        if self.update_visibility(&tab, cx, |tab| {
                            let mut changed = tab.clear_history_visibility();
                            changed |= tab.toggle_solo(target);
                            changed
                        }) {
                            self.scroll_commit_graph_to_top(&tab);
                        }
                    }
                }
            }
            CommandPaletteAction::SoloCurrentBranchWithRemote => {
                if let Some(tab) = self.active_tab() {
                    let targets = tab.read(cx).snapshot.as_ref().and_then(|snapshot| {
                        if snapshot.branch.is_empty() || snapshot.branch == "HEAD" {
                            return None;
                        }
                        let mut targets = vec![githunk_core::VisibilityTarget::LocalBranch(
                            snapshot.branch.clone(),
                        )];
                        if let Some((_, upstream)) = snapshot
                            .branch_upstreams
                            .iter()
                            .find(|(local, _)| local.as_ref() == snapshot.branch.as_str())
                        {
                            targets.push(githunk_core::VisibilityTarget::RemoteBranch(
                                upstream.to_string(),
                            ));
                        } else {
                            let suffix = format!("/{}", snapshot.branch);
                            let origin_match = format!("origin/{}", snapshot.branch);
                            if let Some(remote) = snapshot
                                .remote_branches
                                .iter()
                                .find(|rb| rb.as_ref() == origin_match.as_str())
                                .or_else(|| {
                                    snapshot
                                        .remote_branches
                                        .iter()
                                        .find(|rb| rb.as_ref().ends_with(&suffix))
                                })
                            {
                                targets.push(githunk_core::VisibilityTarget::RemoteBranch(
                                    remote.to_string(),
                                ));
                            }
                        }
                        Some(targets)
                    });
                    if let Some(targets) = targets
                        && self.update_visibility(&tab, cx, |tab| {
                            let mut changed = tab.clear_history_visibility();
                            changed |= tab.add_solo_targets(targets);
                            changed
                        })
                    {
                        self.scroll_commit_graph_to_top(&tab);
                    }
                }
            }
            CommandPaletteAction::SoloBranch(branch) => {
                if let Some(tab) = self.active_tab() {
                    self.toggle_solo(
                        &tab,
                        githunk_core::VisibilityTarget::LocalBranch(branch),
                        cx,
                    );
                }
            }
            CommandPaletteAction::ClearHistoryVisibility => {
                if let Some(tab) = self.active_tab() {
                    self.clear_history_visibility(&tab, cx);
                }
            }
            CommandPaletteAction::JumpToHead => {
                if let Some(tab) = self.active_tab() {
                    let (tab_id, head) = {
                        let tab_ref = tab.read(cx);
                        (tab_ref.id, tab_ref.snapshot.as_ref().and_then(|s| s.head))
                    };
                    if let Some(oid) = head {
                        self.reveal_sidebar_commit(tab_id, oid, cx);
                    }
                }
            }
            CommandPaletteAction::SwitchBranch(branch) => self.switch_branch(branch, cx),
            CommandPaletteAction::SwitchWorktree { tab_id, path }
            | CommandPaletteAction::ReturnToParentRepo { tab_id, path } => {
                self.switch_worktree(tab_id, path, cx);
            }
            CommandPaletteAction::EnterSubmodule { tab_id, path } => {
                self.enter_submodule(tab_id, path, cx);
            }
            CommandPaletteAction::CloseCurrentTab => {
                if let Some(index) = self.tab_state.active_tab {
                    self.request_close_tab(index, window, cx);
                }
            }
            CommandPaletteAction::CloseOtherTabs => {
                if let Some(id) = self.active_app_tab().map(|tab| tab.id) {
                    self.request_close_other_tabs(id, window, cx);
                }
            }
            CommandPaletteAction::CloseTabsToRight => {
                if let Some(id) = self.active_app_tab().map(|tab| tab.id) {
                    self.request_close_tabs_to_right(id, window, cx);
                }
            }
            CommandPaletteAction::CloseAllTabs => self.request_close_all_tabs(window, cx),
            CommandPaletteAction::OpenRepository => self.open_picker(window, cx),
            CommandPaletteAction::PluginCommand { id, .. } => {
                self.execute_plugin_command(&id, window, cx);
            }
            CommandPaletteAction::CloneRepository => self.open_clone_dialog(window, cx),
            CommandPaletteAction::InitRepository => self.open_init_dialog(window, cx),
            CommandPaletteAction::OpenWorkspace => self.open_picker(window, cx),
            CommandPaletteAction::CreateWorkspace => self.open_create_workspace_dialog(window, cx),
            CommandPaletteAction::SearchCommits => self.focus_commit_search(window, cx),
            CommandPaletteAction::SearchSidebar => self.focus_left_sidebar_search(window, cx),
            CommandPaletteAction::FocusBranchSearch => self.focus_branch_search(window, cx),
            CommandPaletteAction::OpenDiffSearch => self.open_diff_search(window, cx),
            CommandPaletteAction::CloseDiffSearch => self.close_all_diff_searches(window, cx),
            CommandPaletteAction::DiffNextHunk => {
                self.diff_step_hunk(1, cx);
            }
            CommandPaletteAction::DiffPrevHunk => {
                self.diff_step_hunk(-1, cx);
            }
            CommandPaletteAction::DiffStageHunk => {
                self.diff_active_hunk_action(PartialPatchKind::Stage, window, cx);
            }
            CommandPaletteAction::DiffUnstageHunk => {
                self.diff_active_hunk_action(PartialPatchKind::Unstage, window, cx);
            }
            CommandPaletteAction::DiffDiscardHunk => {
                self.diff_active_hunk_action(PartialPatchKind::Discard, window, cx);
            }
            CommandPaletteAction::OpenSettings => self.open_settings(cx),
            CommandPaletteAction::OpenSettingsSection(section) => {
                self.open_settings_section(section, cx);
            }
            CommandPaletteAction::InstallCli => self.install_cli_command(cx),
            CommandPaletteAction::UninstallCli => self.uninstall_cli_command(cx),
            CommandPaletteAction::OpenHub => self.open_hub(cx),
            CommandPaletteAction::OpenInExternalApp(app_id) => {
                let ext_snapshot = self
                    .host
                    .external_apps_snapshot(Some(app_id.as_str()), true);
                if let Some(target_id) = ext_snapshot
                    .installed
                    .iter()
                    .find(|app| app.id == app_id)
                    .or(ext_snapshot.selected.as_ref())
                    .map(|app| app.id)
                {
                    self.open_active_repo_in_app(target_id, cx);
                }
            }
            CommandPaletteAction::SetSidebarCollapsed(collapsed) => {
                self.set_sidebar_collapsed(collapsed, window, cx);
            }
            CommandPaletteAction::SetInspectorCollapsed(collapsed) => {
                self.set_inspector_collapsed(collapsed, window, cx);
            }
            CommandPaletteAction::ToggleTabBarDisplayMode => {
                self.toggle_tab_bar_display_mode(cx);
            }
            CommandPaletteAction::SetTabBarPlacement(placement) => {
                self.set_tab_bar_placement(placement, window, cx);
            }
            CommandPaletteAction::SetStandaloneTabBarSide(side) => {
                if !self
                    .settings_form
                    .settings
                    .dock
                    .tab_bar_placement
                    .is_standalone()
                {
                    self.set_tab_bar_placement(
                        githunk_ui::settings::TabBarPlacement::SidebarStandalone,
                        window,
                        cx,
                    );
                }
                self.set_standalone_tab_bar_side(side, cx);
            }
            CommandPaletteAction::SwapSidebars => {
                let next = self.settings_form.settings.dock.sidebar_placement.flipped();
                self.set_sidebar_placement(next, window, cx);
            }
            CommandPaletteAction::ToggleNavSidebarHoverOpen => {
                let next = !self.settings_form.settings.dock.nav_sidebar_hover_open;
                self.set_nav_sidebar_hover_open(next, cx);
            }
            CommandPaletteAction::ResetCommitGraphColumns => {
                self.reset_commit_graph_columns(cx);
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
            CommandPaletteAction::OpenCompareWindow => self.open_scratch_compare(window, cx),
            CommandPaletteAction::PopOutDiff => self.pop_out_active_diff(window, cx),
            CommandPaletteAction::DockBackDiff => self.dock_back_detached_diff(cx),
            CommandPaletteAction::OpenWorkspaceFile(path) => self.open_repo_file(path, cx),
            CommandPaletteAction::OpenRecentRepository { origin, path } => {
                let effective_origin = if origin.is_local() {
                    self.default_origin()
                } else {
                    origin
                };
                self.open_repository_for_origin(effective_origin, path, true, cx);
            }
            CommandPaletteAction::SetTheme(theme) => self.set_theme(theme, cx),
        }
    }
}

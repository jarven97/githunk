use super::*;

impl GitHunk {
    pub(crate) fn active_app_tab(&self) -> Option<&AppTab> {
        self.tab_state
            .active_tab
            .and_then(|index| self.tab_state.tabs.get(index))
    }

    pub(crate) fn active_tab(&self) -> Option<Entity<RepoTab>> {
        self.active_app_tab().and_then(|tab| tab.repository.clone())
    }

    pub(crate) fn repository_tabs(&self) -> impl Iterator<Item = Entity<RepoTab>> + '_ {
        self.tab_state
            .tabs
            .iter()
            .filter_map(|tab| tab.repository.clone())
    }

    pub(crate) fn repository_tab(&self, id: u64, cx: &App) -> Option<Entity<RepoTab>> {
        self.repository_tabs().find(|tab| tab.read(cx).id == id)
    }

    pub(crate) fn app_tab_index(&self, id: AppTabId) -> Option<usize> {
        self.tab_state.tabs.iter().position(|tab| tab.id == id)
    }

    pub(crate) fn move_app_tab(
        &mut self,
        dragged: AppTabId,
        target: AppTabId,
        cx: &mut Context<Self>,
    ) {
        let (Some(from), Some(to)) = (self.app_tab_index(dragged), self.app_tab_index(target))
        else {
            return;
        };
        if from == to {
            return;
        }
        let tab = self.tab_state.tabs.remove(from);
        self.tab_state.tabs.insert(to, tab);
        self.tab_state.active_tab = self.tab_state.active_tab.map(|active| {
            if active == from {
                to
            } else if from < to && active > from && active <= to {
                active - 1
            } else if from > to && active >= to && active < from {
                active + 1
            } else {
                active
            }
        });
        if let Some(active) = self.tab_state.active_tab {
            self.tab_state.tab_bar_scroll.scroll_to_item(active);
        }
        self.sync_recent_repositories(cx);
        cx.notify();
    }

    pub(crate) fn update_tab(
        &mut self,
        id: u64,
        update: impl FnOnce(&mut RepoTab, &mut Context<RepoTab>),
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.repository_tab(id, cx) {
            tab.update(cx, update);
        }
    }

    pub(crate) fn open_repositories(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        for path in paths {
            self.open_repository(path, cx);
        }
    }

    pub(crate) fn open_repository(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        self.tab_state.open_error = None;
        let nested = self.repository_tabs().find(|tab| {
            let tab = tab.read(cx);
            tab.snapshot.is_some() && path != tab.path && path.starts_with(&tab.path)
        });
        if let Some(tab) = nested {
            let id = tab.read(cx).id;
            self.enter_submodule(id, path, cx);
            return;
        }
        let existing = self
            .repository_tabs()
            .find(|tab| tab.read(cx).owns_worktree(&path));
        if let Some(tab) = existing {
            let id = tab.read(cx).id;
            let still_loading = {
                let state = tab.read(cx);
                state.loading && state.snapshot.is_none()
            };
            if let Some(index) = self.app_tab_index(AppTabId::Repository(id)) {
                self.activate_app_tab(index, cx);
            }
            if !still_loading {
                self.switch_worktree(id, path, cx);
            }
            return;
        }
        if self.tab_state.pending_repositories.contains(&path) {
            return;
        }

        let id = self.tab_state.next_tab_id;
        self.tab_state.next_tab_id += 1;
        let sidebar_collapsed = self.settings_form.settings.dock.left_collapsed;
        let placeholder = cx.new(|_| {
            let mut tab = RepoTab::new(id, path.clone());
            tab.set_sidebar_collapsed(sidebar_collapsed);
            tab
        });
        self.tab_state
            .tabs
            .push(AppTab::repository(id, placeholder));
        self.activate_app_tab(self.tab_state.tabs.len() - 1, cx);
        app_log::info("repo", "open-repository", path.display().to_string());
        cx.notify();

        self.start_repository_load(id, path, true, cx);
    }

    pub(crate) fn dismiss_restore_welcome(&mut self) {
        if let Some(index) = self.app_tab_index(AppTabId::Welcome) {
            self.tab_state.tabs.remove(index);
            self.tab_state.tool_return_tabs.remove(&AppTabId::Welcome);
            if self
                .tab_state
                .active_tab
                .is_some_and(|active| active > index)
            {
                self.tab_state.active_tab = self.tab_state.active_tab.map(|active| active - 1);
            } else if self.tab_state.active_tab == Some(index) {
                self.tab_state.active_tab = None;
            }
        }
    }

    pub(crate) fn has_recent_repositories(&self) -> bool {
        !self.tab_state.recent_repositories.is_empty()
    }

    /// Brings the previous session back: every recorded tab reappears at once,
    /// but only the tab that was active gets its repository read. The other
    /// tabs load when they are first shown, so a session with four open
    /// repositories pays for one snapshot instead of four.
    pub(crate) fn restore_repositories(&mut self, cx: &mut Context<Self>) {
        let paths = self.tab_state.recent_repositories.tab_paths();
        if paths.is_empty() {
            self.show_initial_welcome(cx);
            return;
        }
        let active_path = self.tab_state.recent_repositories.active_path();
        let should_activate = self.tab_state.tabs.is_empty()
            || (self.tab_state.tabs.len() == 1
                && self.active_app_tab().map(|tab| tab.id) == Some(AppTabId::Welcome));
        self.tab_state.last_active_repository = active_path.clone();
        if should_activate {
            self.dismiss_restore_welcome();
        }

        let mut active_index = None;
        let mut first_index = None;
        let mut missing_paths = Vec::new();
        for path in paths {
            // A recorded tab whose directory is gone would only come back as a
            // strip entry that fails the moment it is clicked.
            if !path.exists() {
                missing_paths.push(path);
                continue;
            }
            if self
                .repository_tabs()
                .any(|tab| tab.read(cx).owns_worktree(&path))
            {
                continue;
            }
            let id = self.tab_state.next_tab_id;
            self.tab_state.next_tab_id += 1;
            let sidebar_collapsed = self.settings_form.settings.dock.left_collapsed;
            let tab = cx.new(|_| {
                let mut tab = RepoTab::new(id, path.clone());
                tab.set_sidebar_collapsed(sidebar_collapsed);
                tab
            });
            self.tab_state.tabs.push(AppTab::repository(id, tab));
            let index = self.tab_state.tabs.len() - 1;
            first_index.get_or_insert(index);
            if active_index.is_none()
                && active_path.as_ref().is_some_and(|active| {
                    active == &path
                        || std::fs::canonicalize(active).ok() == std::fs::canonicalize(&path).ok()
                })
            {
                active_index = Some(index);
            }
            self.tab_state.restored_tabs.insert(id);
        }

        if !missing_paths.is_empty() {
            for path in &missing_paths {
                self.tab_state.recent_repositories.remove(path);
                if self.tab_state.last_active_repository.as_deref() == Some(path.as_path()) {
                    self.tab_state.last_active_repository = None;
                }
            }
            self.save_recent_repositories();
        }

        if let (true, Some(index)) = (should_activate, active_index.or(first_index)) {
            // Selecting the restored tab is what reads its repository.
            self.activate_app_tab(index, cx);
        } else if self.tab_state.tabs.is_empty() {
            self.show_initial_welcome(cx);
        } else {
            self.sync_recent_repositories(cx);
            cx.notify();
        }
    }

    fn persisted_tab_path(tab: &RepoTab) -> PathBuf {
        let path = tab
            .snapshot
            .as_ref()
            .and_then(|snapshot| {
                snapshot
                    .worktrees
                    .iter()
                    .find(|wt| wt.is_main)
                    .map(|wt| wt.path.clone())
            })
            .unwrap_or_else(|| tab.navigation_root());
        std::fs::canonicalize(&path).unwrap_or(path)
    }

    pub(crate) fn sync_recent_repositories(&mut self, cx: &Context<Self>) {
        let paths = self
            .repository_tabs()
            .map(|tab| Self::persisted_tab_path(tab.read(cx)))
            .collect::<Vec<_>>();
        for path in &paths {
            self.tab_state.recent_repositories.record(path);
        }
        if !paths.is_empty() {
            self.tab_state.recent_repositories.set_tab_order(&paths);
        }
        if let Some(tab) = self.active_tab() {
            self.tab_state.last_active_repository = Some(Self::persisted_tab_path(tab.read(cx)));
        }
        if let Some(active) = self.tab_state.last_active_repository.take() {
            let canonical = std::fs::canonicalize(&active).unwrap_or(active);
            if self.tab_state.recent_repositories.contains(&canonical) {
                self.tab_state.recent_repositories.set_active(&canonical);
                self.tab_state.last_active_repository = Some(canonical);
            }
        }
        self.save_recent_repositories();
    }

    pub(crate) fn save_recent_repositories(&self) {
        let Some(path) = &self.tab_state.recent_repositories_path else {
            return;
        };
        if let Err(error) = recent_repositories::save(path, &self.tab_state.recent_repositories) {
            log::warn!(
                "Could not save recent repositories in {}: {error}",
                path.display()
            );
        }
    }

    pub(crate) fn show_initial_welcome(&mut self, cx: &mut Context<Self>) {
        if let Some(index) = self.app_tab_index(AppTabId::Welcome) {
            self.activate_app_tab(index, cx);
        } else {
            self.tab_state.tabs.push(AppTab::welcome());
            self.activate_app_tab(self.tab_state.tabs.len() - 1, cx);
        }
    }

    pub(crate) fn open_welcome(&mut self, cx: &mut Context<Self>) {
        self.tab_state.open_error = None;
        self.open_tool_tab(AppTabId::Welcome, cx);
    }

    pub(crate) fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.open_tool_tab(AppTabId::Settings, cx);
    }

    pub(crate) fn open_tool_tab(&mut self, id: AppTabId, cx: &mut Context<Self>) {
        if let Some(index) = self.app_tab_index(id) {
            if let Some(active) = self.active_app_tab().map(|tab| tab.id) {
                self.set_tool_return_tab(id, active);
            }
            self.activate_app_tab(index, cx);
            return;
        }
        if let Some(active) = self.active_app_tab().map(|tab| tab.id) {
            self.set_tool_return_tab(id, active);
        }
        self.tab_state.tabs.push(match id {
            AppTabId::Welcome => AppTab::welcome(),
            AppTabId::Settings => AppTab::settings(),
            AppTabId::Repository(_) => return,
        });
        self.activate_app_tab(self.tab_state.tabs.len() - 1, cx);
    }

    pub(crate) fn set_tool_return_tab(&mut self, id: AppTabId, active: AppTabId) {
        if id == active {
            return;
        }
        if self.tab_state.tool_return_tabs.get(&active) == Some(&id) {
            self.tab_state.tool_return_tabs.remove(&active);
        }
        self.tab_state.tool_return_tabs.insert(id, active);
    }

    pub(crate) fn activate_app_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.tab_state.tabs.len() {
            return;
        }
        self.tab_state.active_tab = Some(index);
        self.graph_ui.pending_reveal = None;
        self.tab_state.tab_bar_scroll.scroll_to_item(index);
        match self.tab_state.tabs[index].id {
            AppTabId::Repository(_) => {
                if let Some(tab) = self.active_tab() {
                    let path = tab.read(cx).active_worktree.display().to_string();
                    app_log::info("app", "switch-tab", path);
                }
            }
            AppTabId::Welcome => app_log::info("app", "switch-tab", "welcome"),
            AppTabId::Settings => app_log::info("app", "switch-tab", "settings"),
        }
        self.graph_ui.commit_graph_offset_y = 0.0;
        self.graph_ui
            .commit_graph_scroll
            .set_offset(gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(0.0)));
        // A tab restored from the previous session has no snapshot yet: read
        // its repository now that it is on screen.
        let pending_load = self.active_tab().and_then(|tab| {
            let tab = tab.read(cx);
            (tab.snapshot.is_none() && self.tab_state.restored_tabs.contains(&tab.id))
                .then(|| (tab.id, tab.active_worktree.clone()))
        });
        if let Some((id, path)) = pending_load {
            self.tab_state.restored_tabs.remove(&id);
            self.start_repository_load(id, path, false, cx);
        }
        self.watch_active(cx);
        if let Some(tab) = self.active_tab() {
            let path = Self::persisted_tab_path(tab.read(cx));
            self.tab_state.last_active_repository = Some(path);
            self.sync_file_tree(cx);
            self.sync_commit_file_tree(cx);
            if self.active_sidebar_panel == settings::SidebarPanel::FileTree
                && !tab.read(cx).is_sidebar_collapsed()
            {
                if tab.read(cx).snapshot.is_some()
                    && !tab.read(cx).repo_files_loaded()
                    && !tab.read(cx).repo_files_loading()
                {
                    self.load_repo_files(tab.clone(), cx);
                } else {
                    self.sync_repo_file_tree(cx);
                }
            }
            self.load_active_diff(tab.clone(), cx);
            if let Some(target) = tab.read(cx).comparison_target() {
                self.load_comparison_files(tab.clone(), target, cx);
            } else if let Some(oid) = tab.read(cx).selected_commit() {
                self.load_commit_files(tab.clone(), oid, cx);
            }
            if tab.read(cx).history_needs_load() {
                self.load_history(tab, cx);
            }
        }
        self.sync_recent_repositories(cx);
        cx.notify();
    }

    pub(crate) fn close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.tab_state.tabs.len() {
            return;
        }
        let was_active = self.tab_state.active_tab == Some(index);
        let closed = self.tab_state.tabs.remove(index);
        let return_tab = self.tab_state.tool_return_tabs.get(&closed.id).copied();
        if let Some(ref repository) = closed.repository {
            let (tab_id, closed_path) = {
                let tab = repository.read(cx);
                (tab.id, tab.active_worktree.clone())
            };
            app_log::info("repo", "close-tab", closed_path.display().to_string());
            // A tab that is closed before its working-tree scan started would
            // otherwise keep its path in `pending_repositories` forever, and
            // reopening that repository would be ignored as "already loading".
            if let Some(snapshot) = self.tab_state.deferred_working_tree.remove(&tab_id) {
                self.tab_state
                    .pending_repositories
                    .remove(&snapshot.context.work_dir);
            }
            let open_tab_ids = self
                .repository_tabs()
                .map(|tab| tab.read(cx).id)
                .collect::<HashSet<_>>();
            retain_cached(&mut self.file_tree_diff.diff_states, |(id, _, _)| {
                open_tab_ids.contains(id)
            });
            retain_cached(
                &mut self.file_tree_diff.comparison_diff_states,
                |(id, _, _, _)| open_tab_ids.contains(id),
            );
            retain_cached(
                &mut self.file_tree_diff.comparison_diffs,
                |(id, _, _, _)| open_tab_ids.contains(id),
            );
            self.file_tree_diff
                .comparison_file_requests
                .retain(|key| open_tab_ids.contains(&key.0));
            self.search_inputs
                .commit_author_filter_comboboxes
                .retain(|key, _| open_tab_ids.contains(&key.0));
            self.search_inputs
                .commit_author_filter_subscriptions
                .retain(|key, _| open_tab_ids.contains(&key.0));
            self.search_inputs
                .commit_author_filter_authors
                .retain(|key, _| open_tab_ids.contains(&key.0));
            self.search_inputs
                .branch_switcher_comboboxes
                .retain(|key, _| open_tab_ids.contains(&key.0));
            self.search_inputs
                .branch_switcher_subscriptions
                .retain(|key, _| open_tab_ids.contains(&key.0));
            self.search_inputs
                .branch_switcher_branches
                .retain(|key, _| open_tab_ids.contains(&key.0));
            self.bottom_panel
                .terminal_sessions
                .retain(|(id, _), _| open_tab_ids.contains(id));
            if self
                .tab_state
                .last_active_repository
                .as_ref()
                .is_some_and(|path| repository.read(cx).owns_worktree(path))
            {
                self.tab_state.last_active_repository = None;
            }
            log::debug!("Closed repository tab {tab_id}");
        }
        self.tab_state
            .tool_return_tabs
            .retain(|_, return_tab| self.tab_state.tabs.iter().any(|tab| tab.id == *return_tab));
        if was_active {
            if closed.repository.is_some() && self.repository_tabs().next().is_none() {
                self.show_initial_welcome(cx);
            } else if let Some(return_tab) = return_tab.and_then(|id| self.app_tab_index(id)) {
                self.activate_app_tab(return_tab, cx);
            } else if self.tab_state.tabs.is_empty() {
                self.show_initial_welcome(cx);
            } else {
                let next = index.min(self.tab_state.tabs.len() - 1);
                self.activate_app_tab(next, cx);
            }
        } else if let Some(active) = self.tab_state.active_tab {
            self.tab_state.active_tab = Some(active.saturating_sub(usize::from(active > index)));
        }
        self.sync_file_tree(cx);
        self.sync_commit_file_tree(cx);
        self.sync_recent_repositories(cx);
        cx.notify();
    }

    pub(crate) fn switch_worktree(&mut self, tab_id: u64, path: PathBuf, cx: &mut Context<Self>) {
        self.switch_view(tab_id, path, Vec::new(), cx);
    }

    pub(crate) fn enter_submodule(&mut self, tab_id: u64, path: PathBuf, cx: &mut Context<Self>) {
        let Some(tab) = self.repository_tab(tab_id, cx) else {
            return;
        };
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        let chain = tab.update(cx, |tab, _| {
            if tab.active_worktree == path {
                return None;
            }
            let mut chain = tab.parent_stack.clone();
            chain.push(tab.active_worktree.clone());
            Some(chain)
        });
        let Some(chain) = chain else {
            return;
        };
        self.switch_view(tab_id, path, chain, cx);
    }

    pub(crate) fn switch_view(
        &mut self,
        tab_id: u64,
        path: PathBuf,
        parent_stack: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.repository_tab(tab_id, cx) else {
            return;
        };
        if !tab.update(cx, |tab, _| {
            tab.begin_context_switch(path.clone(), parent_stack.clone())
        }) {
            return;
        }
        let action = if parent_stack.is_empty() {
            "switch-worktree"
        } else {
            "enter-submodule"
        };
        app_log::info("repo", action, path.display().to_string());
        if let Some(index) = self.app_tab_index(AppTabId::Repository(tab_id)) {
            self.activate_app_tab(index, cx);
        }
        self.refresh_tab_inner(tab, cx, false, false, false);
        cx.notify();
    }

    pub(crate) fn open_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.entity();
        let paths = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t!("common.open_repository").to_string().into()),
        });
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(mut paths))) = paths.await
                && let Some(path) = paths.pop()
            {
                app.update(cx, |app, cx| app.open_repository(path, cx));
            }
        })
        .detach();
        let _ = window;
    }

    /// Starts the session: brings back the repositories from the last run (or
    /// the welcome page when there are none) and refreshes the login shell
    /// environment behind it.
    pub(crate) fn start_session(&mut self, cx: &mut Context<Self>) {
        #[cfg(windows)]
        {
            self.finish_startup(cx);
            return;
        }
        #[cfg(not(windows))]
        {
            let shell = std::env::var_os("SHELL")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/bin/sh"));
            // Reading the login shell costs a whole shell startup. A cached copy
            // makes the difference between showing the loading tab right away and
            // keeping the window empty until the shell answers.
            let cached = self
                .tab_state
                .shell_environment_path
                .as_ref()
                .and_then(|path| shell_environment::load(path, &shell));
            let reused = cached.is_some();
            if let Some(environment) = cached {
                self.cli = GitCli::with_environment(environment);
            }

            let started = Instant::now();
            let app = cx.entity();
            let cache_path = self.tab_state.shell_environment_path.clone();
            cx.spawn(async move |_, cx| {
                let environment = cx
                    .background_executor()
                    .spawn({
                        let shell = shell.clone();
                        async move { capture_login_shell_environment(&shell) }
                    })
                    .await;
                match environment {
                    Ok(environment) => {
                        app_log::timed(
                            "env",
                            "shell-env-capture",
                            format!("{} (cached_before={reused})", shell.display()),
                            started,
                        );
                        if let Some(path) = cache_path.as_deref()
                            && let Err(error) = shell_environment::save(path, &shell, &environment)
                        {
                            log::warn!(
                                "Could not cache the login shell environment in {}: {error}",
                                path.display()
                            );
                        }
                        app.update(cx, |app, cx| {
                            app.cli = GitCli::with_environment(environment);
                            cx.notify();
                        });
                    }
                    Err(error) => {
                        app_log::timed_level(
                            app_log::AppLogLevel::Warn,
                            "env",
                            "shell-env-capture",
                            format!("{}: {error}", shell.display()),
                            started,
                        );
                        log::warn!("Could not capture login shell environment: {error}");
                    }
                }
                // Without a cache the repositories had to wait for the environment,
                // because git itself is found through it.
                if !reused {
                    app.update(cx, |app, cx| app.finish_startup(cx));
                }
            })
            .detach();

            if reused {
                self.finish_startup(cx);
            }
        }
    }

    pub(crate) fn finish_startup(&mut self, cx: &mut Context<Self>) {
        if self.has_recent_repositories() {
            self.restore_repositories(cx);
        } else {
            self.show_initial_welcome(cx);
        }
    }
}

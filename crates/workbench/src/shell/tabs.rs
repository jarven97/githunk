use super::*;

/// Independent GPUI entity holding read-only snapshots queried by `ActivityView`.
/// Kept separate from `AppShell` so `ActivityHost` read callbacks never borrow
/// `AppShell` while it holds an active `update` lease.
#[derive(Clone)]
pub struct ActivityHostState {
    pub services: githunk_backend::AppServices,
    pub host: Arc<dyn githunk_platform::AppHost>,
    pub open_repo_tabs: Vec<(String, githunk_git_types::RepoOrigin, PathBuf)>,
    pub workspaces: workspaces::WorkspaceStore,
}

impl ActivityHostState {
    pub fn repo_sources(&self) -> githunk_activity::ActivityRepoSnapshotInput {
        let default_origin = self.services.router.default_origin();
        githunk_activity::ActivityRepoSnapshotInput {
            open_paths: self
                .open_repo_tabs
                .iter()
                .filter(|(_, origin, _)| *origin == default_origin)
                .map(|(_, _, path)| path.clone())
                .collect(),
            recent_paths: self
                .workspaces
                .repositories()
                .iter()
                .filter(|entry| entry.origin == default_origin)
                .map(|entry| entry.path.clone())
                .collect(),
        }
    }

    pub fn activity_backend(&self) -> std::sync::Arc<dyn githunk_backend::ActivityBackend> {
        std::sync::Arc::new(githunk_backend::NoopActivityBackend)
    }

    pub fn ledger_store(&self) -> Option<std::sync::Arc<dyn githunk_backend::ReviewLedgerStore>> {
        None
    }

    pub fn resolve_repo_id_for_path(&self, path: &Path) -> Option<String> {
        self.workspaces
            .repo_id_for_path_with(path, |p| self.host.normalize_path(p))
            .map(str::to_owned)
    }

    fn resolve_review_root_path(&self, repo_id: &str) -> Option<PathBuf> {
        self.workspaces.repo_path(repo_id).cloned().or_else(|| {
            self.open_repo_tabs
                .iter()
                .find_map(|(session_id, _, path)| (session_id == repo_id).then(|| path.clone()))
        })
    }

    fn resolve_review_origin(&self, repo_id: &str) -> githunk_git_types::RepoOrigin {
        if let Some(entry) = self.workspaces.repo_entry(repo_id) {
            return entry.origin.clone();
        }
        if let Some((_, origin, _)) = self
            .open_repo_tabs
            .iter()
            .find(|(session_id, _, _)| session_id == repo_id)
        {
            return origin.clone();
        }
        self.services.router.default_origin()
    }

    fn display_name_for_root_path(&self, path: &Path) -> String {
        self.workspaces
            .display_name_for_path_with(path, |p| self.host.normalize_path(p))
            .map(str::to_owned)
            .unwrap_or_else(|| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string())
            })
    }

    pub fn resolve_review_repo_display_name(
        &self,
        repo_id: &str,
        submodule_path: Option<&str>,
    ) -> String {
        let root_name = self
            .resolve_review_root_path(repo_id)
            .map(|path| self.display_name_for_root_path(&path))
            .unwrap_or_else(|| repo_id.to_owned());
        super::review::format_review_repo_breadcrumb(&root_name, submodule_path)
    }

    fn resolve_review_work_dir(
        &self,
        repo_id: &str,
        submodule_path: Option<&str>,
    ) -> Option<PathBuf> {
        let root = self.resolve_review_root_path(repo_id)?;
        super::review::join_safe_submodule_dir(&root, submodule_path)
    }

    pub fn format_review_record_markdown(
        &self,
        record: &githunk_review_ledger::ReviewRecord,
    ) -> (String, String, String) {
        let display_name = self
            .resolve_review_repo_display_name(&record.repo_id, record.submodule_path.as_deref());
        let excerpts = HashMap::new();
        let markdown =
            githunk_review_ledger::format_review_markdown(record, &display_name, &excerpts);
        let filename =
            githunk_review_ledger::suggested_review_markdown_filename(record, &display_name);
        (display_name, filename, markdown)
    }

    pub fn format_review_record_markdown_async(
        &self,
        record: githunk_review_ledger::ReviewRecord,
    ) -> githunk_backend::BoxFuture<'static, (String, String, String)> {
        let display_name = self
            .resolve_review_repo_display_name(&record.repo_id, record.submodule_path.as_deref());
        let resolved_work_dir =
            self.resolve_review_work_dir(&record.repo_id, record.submodule_path.as_deref());
        let origin = self.resolve_review_origin(&record.repo_id);
        let bundle = self.services.router.resolve(&origin);
        Box::pin(async move {
            let excerpts = match bundle {
                Some(bundle) => {
                    super::review::extract_excerpts_async(
                        &bundle,
                        resolved_work_dir.as_deref(),
                        &record.target,
                        &record.comments,
                    )
                    .await
                }
                None => HashMap::new(),
            };
            let markdown =
                githunk_review_ledger::format_review_markdown(&record, &display_name, &excerpts);
            let filename =
                githunk_review_ledger::suggested_review_markdown_filename(&record, &display_name);
            (display_name, filename, markdown)
        })
    }
}

impl AppShell {
    pub fn active_app_tab(&self) -> Option<&AppTab> {
        self.tab_state
            .active_tab
            .and_then(|index| self.tab_state.tabs.get(index))
    }

    pub fn active_tab(&self) -> Option<Entity<RepoTab>> {
        self.active_app_tab().and_then(|tab| tab.repository.clone())
    }

    pub fn repository_tabs(&self) -> impl Iterator<Item = Entity<RepoTab>> + '_ {
        self.tab_state
            .tabs
            .iter()
            .filter_map(|tab| tab.repository.clone())
    }

    pub fn repository_tab(&self, id: u64, cx: &App) -> Option<Entity<RepoTab>> {
        self.repository_tabs().find(|tab| tab.read(cx).id == id)
    }

    pub fn app_tab_index(&self, id: AppTabId) -> Option<usize> {
        self.tab_state.tabs.iter().position(|tab| tab.id == id)
    }

    pub fn move_app_tab(&mut self, dragged: AppTabId, target: AppTabId, cx: &mut Context<Self>) {
        let (Some(from), Some(to)) = (self.app_tab_index(dragged), self.app_tab_index(target))
        else {
            return;
        };
        self.move_app_tab_indices(from, to, cx);
    }

    pub fn drop_app_tab(&mut self, dragged: AppTabId, target: AppTabId, cx: &mut Context<Self>) {
        self.tab_state.tab_drag_cursor_x = None;
        self.tab_state.tab_drag_auto_scroll_task = None;
        let indicator = self.tab_state.tab_drag_indicator.take();
        if let Some((indicator_target, side)) = indicator
            && indicator_target == target
        {
            self.move_app_tab_with_side(dragged, target, side, cx);
        } else {
            self.move_app_tab(dragged, target, cx);
        }
    }

    pub fn drop_app_tab_at_indicator(&mut self, dragged: AppTabId, cx: &mut Context<Self>) {
        self.tab_state.tab_drag_cursor_x = None;
        self.tab_state.tab_drag_auto_scroll_task = None;
        if let Some((target, side)) = self.tab_state.tab_drag_indicator.take() {
            self.move_app_tab_with_side(dragged, target, side, cx);
        }
    }

    pub fn update_app_tab_drag_auto_scroll(
        &mut self,
        cursor: gpui_kit::Point<gpui_kit::Pixels>,
        viewport_bounds: gpui_kit::Bounds<gpui_kit::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let within_y = cursor.y >= viewport_bounds.top() - gpui_kit::px(24.0)
            && cursor.y <= viewport_bounds.bottom() + gpui_kit::px(24.0);
        if !within_y {
            self.tab_state.tab_drag_cursor_x = None;
            self.tab_state.tab_drag_auto_scroll_task = None;
            return;
        }
        self.tab_state.tab_drag_cursor_x = Some(f32::from(cursor.x));
        if auto_scroll_horizontal_tab_bar(&self.tab_state.tab_bar_scroll, cursor.x) {
            cx.notify();
            if self.tab_state.tab_drag_auto_scroll_task.is_none() {
                let task = cx.spawn(async move |app, cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(16))
                            .await;
                        let keep_going = app
                            .update(cx, |app, cx| {
                                if !cx.has_active_drag() {
                                    app.tab_state.tab_drag_cursor_x = None;
                                    app.tab_state.tab_drag_auto_scroll_task = None;
                                    return false;
                                }
                                let Some(cursor_x) = app.tab_state.tab_drag_cursor_x else {
                                    app.tab_state.tab_drag_auto_scroll_task = None;
                                    return false;
                                };
                                if auto_scroll_horizontal_tab_bar(
                                    &app.tab_state.tab_bar_scroll,
                                    gpui_kit::px(cursor_x),
                                ) {
                                    cx.notify();
                                    true
                                } else {
                                    app.tab_state.tab_drag_auto_scroll_task = None;
                                    false
                                }
                            })
                            .unwrap_or(false);
                        if !keep_going {
                            break;
                        }
                    }
                });
                self.tab_state.tab_drag_auto_scroll_task = Some(task);
            }
        } else {
            self.tab_state.tab_drag_auto_scroll_task = None;
        }
    }

    pub fn move_app_tab_with_side(
        &mut self,
        dragged: AppTabId,
        target: AppTabId,
        side: DragInsertSide,
        cx: &mut Context<Self>,
    ) {
        self.tab_state.tab_drag_indicator = None;
        self.tab_state.tab_drag_cursor_x = None;
        self.tab_state.tab_drag_auto_scroll_task = None;
        let (Some(from), Some(target_idx)) =
            (self.app_tab_index(dragged), self.app_tab_index(target))
        else {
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
        self.move_app_tab_indices(from, to, cx);
    }

    fn move_app_tab_indices(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from == to || from >= self.tab_state.tabs.len() || to >= self.tab_state.tabs.len() {
            cx.notify();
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
            self.tab_state.pending_tab_bar_scroll = self.tab_state.tabs.get(active).map(|t| t.id);
        }
        self.sync_recent_repositories(cx);
        self.sync_remote_connection_badge(cx);
        cx.notify();
    }

    pub fn close_other_tabs(&mut self, keep: AppTabId, cx: &mut Context<Self>) {
        let Some(keep_index) = self.app_tab_index(keep) else {
            return;
        };
        if self.tab_state.active_tab != Some(keep_index) {
            self.activate_app_tab(keep_index, cx);
        }
        let indices: Vec<usize> = (0..self.tab_state.tabs.len())
            .filter(|&i| self.tab_state.tabs[i].id != keep)
            .rev()
            .collect();
        for index in indices {
            self.close_tab(index, cx);
        }
    }

    pub fn close_tabs_to_right(&mut self, anchor: AppTabId, cx: &mut Context<Self>) {
        let Some(anchor_index) = self.app_tab_index(anchor) else {
            return;
        };
        if self
            .tab_state
            .active_tab
            .is_some_and(|active| active > anchor_index)
        {
            self.activate_app_tab(anchor_index, cx);
        }
        for index in (anchor_index + 1..self.tab_state.tabs.len()).rev() {
            self.close_tab(index, cx);
        }
    }

    pub fn close_tabs_to_left(&mut self, anchor: AppTabId, cx: &mut Context<Self>) {
        let Some(anchor_index) = self.app_tab_index(anchor) else {
            return;
        };
        if self
            .tab_state
            .active_tab
            .is_some_and(|active| active < anchor_index)
        {
            self.activate_app_tab(anchor_index, cx);
        }
        for index in (0..anchor_index).rev() {
            self.close_tab(index, cx);
        }
    }

    pub fn close_all_tabs(&mut self, cx: &mut Context<Self>) {
        if self.tab_state.tabs.is_empty() {
            return;
        }
        self.tab_state.active_tab = None;
        for index in (0..self.tab_state.tabs.len()).rev() {
            self.close_tab(index, cx);
        }
        self.show_initial_hub(cx);
    }

    pub fn update_tab(
        &mut self,
        id: u64,
        update: impl FnOnce(&mut RepoTab, &mut Context<RepoTab>),
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.repository_tab(id, cx) {
            tab.update(cx, update);
        }
    }

    pub fn open_repositories(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let origin = self.default_origin();
        for path in paths {
            self.open_folder_for_origin(origin.clone(), path, cx);
        }
    }

    pub fn open_repository(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.open_repository_with_activation(path, true, cx);
    }

    fn report_invalid_repository_open(
        &mut self,
        origin: &githunk_git_types::RepoOrigin,
        path: &Path,
        error: &str,
        report_error: bool,
        cx: &mut Context<Self>,
    ) {
        log::warn!("Could not open repository {}: {error}", path.display());
        let host = &self.host;
        self.tab_state
            .workspaces
            .remove_repository_with_origin(origin, path, |p| {
                if origin.is_local() {
                    host.normalize_path(p)
                } else {
                    githunk_platform::normalize_lexical_path(p)
                }
            });
        if origin.is_local() && self.tab_state.last_active_repository.as_deref() == Some(path) {
            self.tab_state.last_active_repository = None;
        }
        self.save_workspaces(cx);
        if report_error {
            let full_error = format!("{}: {error}", path.display());
            self.tab_state.open_error = Some(full_error.clone());
            if let Some(welcome_index) = self.app_tab_index(AppTabId::Hub) {
                self.activate_app_tab(welcome_index, cx);
            } else if let Some(active_tab) = self.active_tab() {
                let message = t!("hub.open_error", error = full_error).to_string();
                active_tab.update(cx, |tab, cx| {
                    tab.error = Some(message);
                    cx.notify();
                });
            } else {
                self.show_initial_hub(cx);
            }
        }
        if self.repository_tabs().next().is_none()
            && !matches!(
                self.active_app_tab().map(|tab| tab.id),
                Some(AppTabId::Settings | AppTabId::Activity)
            )
        {
            self.show_initial_hub(cx);
        }
        cx.notify();
    }

    pub fn default_origin(&self) -> githunk_git_types::RepoOrigin {
        self.services.router.default_origin()
    }

    pub fn normalize_path_for_origin(
        &self,
        origin: &githunk_git_types::RepoOrigin,
        path: &Path,
    ) -> PathBuf {
        if origin.is_local() {
            self.host.normalize_path(path)
        } else {
            githunk_platform::normalize_lexical_path(path)
        }
    }

    pub fn persisted_tab_path_for(&self, tab: &RepoTab) -> PathBuf {
        self.normalize_path_for_origin(&tab.origin, &tab.root_repo_path)
    }

    pub fn sync_remote_connection_badge(&mut self, cx: &mut Context<Self>) {
        use githunk_backend::OriginConnectionState;
        use githunk_ui::ui::status_bar::{RemoteConnectionBadge, RemoteStatusKind};

        let next = self.active_tab().and_then(|tab| {
            let origin = tab.read(cx).origin.clone();
            if origin.is_local() {
                return None;
            }
            let label = SharedString::from(
                origin
                    .short_badge_label()
                    .unwrap_or_else(|| origin.connection_key()),
            );
            match self.services.router.connection_state(&origin) {
                OriginConnectionState::Local => None,
                OriginConnectionState::Disconnected => Some(RemoteConnectionBadge {
                    kind: RemoteStatusKind::Disconnected,
                    label,
                    detail: None,
                }),
                OriginConnectionState::Connecting => Some(RemoteConnectionBadge {
                    kind: RemoteStatusKind::Connecting,
                    label,
                    detail: None,
                }),
                OriginConnectionState::Connected {
                    server_version,
                    read_only,
                } => {
                    let detail = if read_only {
                        Some(SharedString::from("RO"))
                    } else if !server_version.is_empty() {
                        Some(SharedString::from(server_version))
                    } else {
                        None
                    };
                    Some(RemoteConnectionBadge {
                        kind: RemoteStatusKind::Connected,
                        label,
                        detail,
                    })
                }
                OriginConnectionState::Error(msg) => Some(RemoteConnectionBadge {
                    kind: RemoteStatusKind::Error,
                    label,
                    detail: Some(SharedString::from(msg)),
                }),
            }
        });
        if self.remote_connection_badge != next {
            self.remote_connection_badge = next;
            cx.notify();
        }
    }

    pub fn open_repository_with_activation(
        &mut self,
        path: PathBuf,
        activate: bool,
        cx: &mut Context<Self>,
    ) {
        self.open_repository_for_origin(self.default_origin(), path, activate, cx);
    }

    pub fn open_repository_for_origin(
        &mut self,
        origin: githunk_git_types::RepoOrigin,
        path: PathBuf,
        activate: bool,
        cx: &mut Context<Self>,
    ) {
        let path = self.normalize_path_for_origin(&origin, &path);
        let origin_key = origin.connection_key();
        self.tab_state.open_error = None;
        if origin.is_local() {
            let nested = self.repository_tabs().find(|tab| {
                let tab = tab.read(cx);
                tab.origin == origin
                    && tab.snapshot.is_some()
                    && path != tab.active_worktree
                    && path.starts_with(&tab.active_worktree)
                    && self.host.path_exists(&path.join(".git"))
            });
            if let Some(tab) = nested {
                let id = tab.read(cx).id;
                self.enter_submodule(id, path, cx);
                return;
            }
        }
        let existing = self
            .repository_tabs()
            .find(|tab| tab.read(cx).owns_origin_and_worktree(&origin, &path));
        if let Some(tab) = existing {
            let id = tab.read(cx).id;
            let (is_parked, still_loading) = {
                let state = tab.read(cx);
                (
                    state.snapshot.is_none() && self.tab_state.restored_tabs.contains(&id),
                    state.loading && state.snapshot.is_none(),
                )
            };
            if is_parked {
                tab.update(cx, |tab, _| {
                    tab.prepare_for_unpark_target(path.clone(), Vec::new());
                });
                if activate && let Some(index) = self.app_tab_index(AppTabId::Repository(id)) {
                    self.activate_app_tab(index, cx);
                }
                return;
            }
            if activate && let Some(index) = self.app_tab_index(AppTabId::Repository(id)) {
                self.activate_app_tab(index, cx);
            }
            if !still_loading {
                self.switch_worktree(id, path, cx);
            }
            return;
        }
        if self
            .tab_state
            .pending_repositories
            .contains(&(origin_key.clone(), path.clone()))
        {
            return;
        }

        let sidebar_collapsed = self.settings_form.settings.dock.left_collapsed;
        let sync_probe = self
            .bundle_for_origin(&origin)
            .and_then(|bundle| bundle.read.try_resolve_repository_target_sync(&path));
        match sync_probe {
            Some(Ok(resolved)) => {
                let existing = self.repository_tabs().find(|tab| {
                    let state = tab.read(cx);
                    state.owns_origin_and_worktree(&origin, &resolved.root_work_dir)
                        || state.owns_origin_and_repository(&origin, &resolved.common_dir)
                });
                if let Some(tab) = existing {
                    let id = tab.read(cx).id;
                    let (is_parked, still_loading) = {
                        let state = tab.read(cx);
                        (
                            state.snapshot.is_none() && self.tab_state.restored_tabs.contains(&id),
                            state.loading && state.snapshot.is_none(),
                        )
                    };
                    if is_parked {
                        tab.update(cx, |tab, _| {
                            tab.prepare_for_unpark_target(
                                resolved.active_worktree.clone(),
                                resolved.parent_stack.clone(),
                            );
                        });
                        if activate
                            && let Some(index) = self.app_tab_index(AppTabId::Repository(id))
                        {
                            self.activate_app_tab(index, cx);
                        }
                        return;
                    }
                    if activate && let Some(index) = self.app_tab_index(AppTabId::Repository(id)) {
                        self.activate_app_tab(index, cx);
                    }
                    if !still_loading {
                        if resolved.parent_stack.is_empty() {
                            self.switch_worktree(id, resolved.active_worktree, cx);
                        } else {
                            self.switch_view(
                                id,
                                resolved.active_worktree,
                                resolved.parent_stack,
                                cx,
                            );
                        }
                    }
                    return;
                }
                if self
                    .tab_state
                    .pending_repositories
                    .contains(&(origin_key, resolved.active_worktree.clone()))
                {
                    return;
                }

                let canonical_root =
                    self.normalize_path_for_origin(&origin, &resolved.root_work_dir);
                let host = Arc::clone(&self.host);
                let session_id = self.tab_state.workspaces.record_repository_with_origin(
                    origin.clone(),
                    &canonical_root,
                    None,
                    |p| {
                        if origin.is_local() {
                            host.normalize_path(p)
                        } else {
                            githunk_platform::normalize_lexical_path(p)
                        }
                    },
                );
                let id = self.tab_state.next_tab_id;
                self.tab_state.next_tab_id += 1;
                let load_target = resolved.active_worktree.clone();
                let placeholder = cx.new(|_| {
                    let mut tab = RepoTab::new_with_origin(id, origin.clone(), load_target.clone());
                    tab.set_session_id(session_id);
                    tab.set_resolved_root(canonical_root);
                    tab.parent_stack = resolved.parent_stack;
                    tab.common_dir = Some(resolved.common_dir);
                    tab.mark_session_confirmed();
                    tab.set_sidebar_collapsed(sidebar_collapsed);
                    tab
                });
                self.tab_state
                    .tabs
                    .push(AppTab::repository(id, placeholder));
                if activate {
                    self.activate_app_tab(self.tab_state.tabs.len() - 1, cx);
                } else {
                    self.sync_remote_connection_badge(cx);
                }
                app_log::info("repo", "open-repository", load_target.display().to_string());
                if activate {
                    self.pet_git_event(githunk_pet::PetGitEvent::RepoOpened, cx);
                }
                cx.notify();

                self.start_repository_load(id, load_target, activate, cx);
            }
            Some(Err(error)) => {
                let message = error.to_string();
                app_log::warn(
                    "repo",
                    "open-repository-invalid",
                    format!("{}: {message}", path.display()),
                );
                self.report_invalid_repository_open(&origin, &path, &message, activate, cx);
            }
            None => {
                let id = self.tab_state.next_tab_id;
                self.tab_state.next_tab_id += 1;
                let load_target = path.clone();
                let placeholder = cx.new(|_| {
                    let mut tab = RepoTab::new_with_origin(id, origin.clone(), load_target.clone());
                    tab.set_sidebar_collapsed(sidebar_collapsed);
                    tab
                });
                self.tab_state
                    .tabs
                    .push(AppTab::repository(id, placeholder));
                if activate {
                    self.activate_app_tab(self.tab_state.tabs.len() - 1, cx);
                } else {
                    self.sync_remote_connection_badge(cx);
                }
                app_log::info(
                    "repo",
                    "open-repository-async",
                    format!("{} @ {}", origin.connection_key(), load_target.display()),
                );
                if activate {
                    self.pet_git_event(githunk_pet::PetGitEvent::RepoOpened, cx);
                }
                cx.notify();

                self.start_repository_load(id, load_target, activate, cx);
            }
        }
    }

    /// Adds a validated repository tab to the strip without loading it until
    /// the user selects it, keeping multi-repo workspace imports instantaneous.
    pub fn open_repository_lazy(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let origin = self.default_origin();
        self.open_repository_lazy_for_origin(origin, path, cx);
    }

    /// Origin-aware variant of [`Self::open_repository_lazy`].
    pub fn open_repository_lazy_for_origin(
        &mut self,
        origin: githunk_git_types::RepoOrigin,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let origin_key = origin.connection_key();
        let path = self.normalize_path_for_origin(&origin, &path);
        if self
            .repository_tabs()
            .any(|tab| tab.read(cx).owns_origin_and_worktree(&origin, &path))
            || self
                .tab_state
                .pending_repositories
                .contains(&(origin_key.clone(), path.clone()))
        {
            return;
        }
        let sync_probe = match self.bundle_for_origin(&origin) {
            Some(bundle) => bundle.read.try_resolve_repository_target_sync(&path),
            None if origin.is_local() => return,
            None => None,
        };
        let sidebar_collapsed = self.settings_form.settings.dock.left_collapsed;
        match sync_probe {
            Some(Ok(resolved)) => {
                if self.repository_tabs().any(|tab| {
                    let state = tab.read(cx);
                    state.owns_origin_and_worktree(&origin, &resolved.root_work_dir)
                        || state.owns_origin_and_repository(&origin, &resolved.common_dir)
                }) || self
                    .tab_state
                    .pending_repositories
                    .contains(&(origin_key, resolved.active_worktree.clone()))
                {
                    return;
                }
                let canonical_root =
                    self.normalize_path_for_origin(&origin, &resolved.root_work_dir);
                let host = Arc::clone(&self.host);
                let session_id = self.tab_state.workspaces.record_repository_with_origin(
                    origin.clone(),
                    &canonical_root,
                    None,
                    |p| {
                        if origin.is_local() {
                            host.normalize_path(p)
                        } else {
                            githunk_platform::normalize_lexical_path(p)
                        }
                    },
                );
                let id = self.tab_state.next_tab_id;
                self.tab_state.next_tab_id += 1;
                let load_target = resolved.active_worktree;
                let tab = cx.new(|_| {
                    let mut tab = RepoTab::new_with_origin(id, origin, load_target.clone());
                    tab.set_session_id(session_id);
                    tab.set_resolved_root(canonical_root);
                    tab.parent_stack = resolved.parent_stack;
                    tab.common_dir = Some(resolved.common_dir);
                    tab.mark_session_confirmed();
                    tab.set_sidebar_collapsed(sidebar_collapsed);
                    tab
                });
                self.tab_state.tabs.push(AppTab::repository(id, tab));
                self.tab_state.restored_tabs.insert(id);
                app_log::info(
                    "repo",
                    "open-repository-lazy",
                    load_target.display().to_string(),
                );
            }
            Some(Err(_)) => {
                app_log::warn(
                    "repo",
                    "open-repository-lazy-invalid",
                    path.display().to_string(),
                );
            }
            None => {
                let host = Arc::clone(&self.host);
                let session_id = self.tab_state.workspaces.record_repository_with_origin(
                    origin.clone(),
                    &path,
                    None,
                    |p| {
                        if origin.is_local() {
                            host.normalize_path(p)
                        } else {
                            githunk_platform::normalize_lexical_path(p)
                        }
                    },
                );
                let id = self.tab_state.next_tab_id;
                self.tab_state.next_tab_id += 1;
                let load_target = path;
                let tab = cx.new(|_| {
                    let mut tab = RepoTab::new_with_origin(id, origin, load_target.clone());
                    tab.set_session_id(session_id);
                    tab.mark_session_confirmed();
                    tab.set_sidebar_collapsed(sidebar_collapsed);
                    tab
                });
                self.tab_state.tabs.push(AppTab::repository(id, tab));
                self.tab_state.restored_tabs.insert(id);
                app_log::info(
                    "repo",
                    "open-repository-lazy-async",
                    load_target.display().to_string(),
                );
            }
        }
    }

    /// Unified folder open flow for both local and remote origins.
    ///
    /// - If `folder` is itself a Git repository, opens it directly.
    /// - Otherwise scans immediate children (and one nested level) via
    ///   `discover_workspace_repositories`:
    ///   - 0 repos -> surfaces `hub.workspace_empty` error.
    ///   - 1 repo -> opens that single repository directly.
    ///   - >= 2 repos -> creates or reuses an origin-aware workspace and opens
    ///     the first repository active and the rest lazily.
    pub fn open_folder_for_origin(
        &mut self,
        origin: githunk_git_types::RepoOrigin,
        folder: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let folder = self.normalize_path_for_origin(&origin, &folder);
        self.tab_state.open_error = None;

        let sync_probe = self
            .bundle_for_origin(&origin)
            .and_then(|bundle| bundle.read.try_resolve_repository_target_sync(&folder));

        if let Some(Ok(_)) = sync_probe {
            self.open_repository_for_origin(origin, folder, true, cx);
            return;
        }

        let needs_async_direct_probe = sync_probe.is_none();
        let existing_bundle = self.bundle_for_origin(&origin);
        let router = std::rc::Rc::clone(&self.services.router);
        let app = cx.entity();

        cx.spawn(async move |_, cx| {
            let bundle = match existing_bundle {
                Some(bundle) => bundle,
                None => match router.connect(origin.clone()).await {
                    Ok(bundle) => bundle,
                    Err(err) => {
                        let error = err.to_string();
                        app.update(cx, |app, cx| {
                            app.report_invalid_repository_open(&origin, &folder, &error, true, cx);
                            app.sync_remote_connection_badge(cx);
                        });
                        return;
                    }
                },
            };

            if needs_async_direct_probe
                && bundle
                    .read
                    .resolve_repository_target(folder.clone())
                    .await
                    .is_ok()
            {
                app.update(cx, |app, cx| {
                    app.open_repository_for_origin(origin, folder, true, cx);
                });
                return;
            }

            let repos = bundle
                .read
                .discover_workspace_repositories(folder.clone())
                .await
                .unwrap_or_default();

            app.update(cx, |app, cx| {
                if repos.is_empty() {
                    let message = t!(
                        "hub.workspace_empty",
                        path = folder.display().to_string()
                    )
                    .to_string();
                    app.tab_state.open_error = Some(message.clone());
                    if let Some(welcome_index) = app.app_tab_index(AppTabId::Hub) {
                        app.activate_app_tab(welcome_index, cx);
                    } else if let Some(active_tab) = app.active_tab() {
                        active_tab.update(cx, |tab, cx| {
                            tab.error = Some(message);
                            cx.notify();
                        });
                    } else {
                        app.show_initial_hub(cx);
                    }
                    cx.notify();
                    return;
                }

                if repos.len() == 1 {
                    let repo = repos.into_iter().next().unwrap();
                    app.open_repository_for_origin(origin, repo, true, cx);
                    return;
                }

                app_log::info(
                    "repo",
                    "open-folder-workspace",
                    format!("{} ({} repos)", folder.display(), repos.len()),
                );
                let host = Arc::clone(&app.host);
                let (_ws_id, _created) = app
                    .tab_state
                    .workspaces
                    .open_or_create_for_folder_with_origin(
                        origin.clone(),
                        &folder,
                        &repos,
                        |p| {
                            if origin.is_local() {
                                host.normalize_path(p)
                            } else {
                                githunk_platform::normalize_lexical_path(p)
                            }
                        },
                    );
                app.save_workspaces(cx);
                for (index, repo) in repos.into_iter().enumerate() {
                    if index == 0 {
                        app.open_repository_for_origin(origin.clone(), repo, true, cx);
                    } else {
                        app.open_repository_lazy_for_origin(origin.clone(), repo, cx);
                    }
                }
                app.sync_recent_repositories(cx);
                app.sync_remote_connection_badge(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn dismiss_restore_hub(&mut self) {
        if let Some(index) = self.app_tab_index(AppTabId::Hub) {
            self.tab_state.tabs.remove(index);
            self.tab_state.tool_return_tabs.remove(&AppTabId::Hub);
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

    pub fn has_recent_repositories(&self) -> bool {
        self.tab_state.workspaces.has_saved_session()
    }

    /// Brings the previous session back: every recorded tab (repositories and
    /// tool tabs such as Welcome, Settings, and Activity) reappears in order,
    /// and whichever tab was active on exit becomes active again.
    pub fn restore_repositories(&mut self, cx: &mut Context<Self>) {
        self.tab_state.session_restored = true;
        let session_tabs = self.tab_state.workspaces.tabs().to_vec();
        if session_tabs.is_empty() {
            self.show_initial_hub(cx);
            return;
        }
        let active_tab_id = self.tab_state.workspaces.active_tab_id().map(str::to_owned);
        let should_activate = self.tab_state.tabs.is_empty()
            || (self.tab_state.tabs.len() == 1
                && self.active_app_tab().map(|tab| tab.id) == Some(AppTabId::Hub));
        self.tab_state.last_active_repository = active_tab_id
            .as_deref()
            .and_then(|active_id| self.tab_state.workspaces.repo_path(active_id).cloned());
        if should_activate {
            self.dismiss_restore_hub();
        }

        let mut active_index = None;
        let mut first_index = None;
        let mut missing_paths = Vec::new();
        for tab_id in session_tabs {
            let pushed_index = match tab_id.as_str() {
                workspaces::HUB_TAB_ID => {
                    if self.app_tab_index(AppTabId::Hub).is_some() {
                        continue;
                    }
                    self.tab_state.tabs.push(AppTab::hub());
                    self.tab_state.tabs.len() - 1
                }
                workspaces::SETTINGS_TAB_ID => {
                    if self.app_tab_index(AppTabId::Settings).is_some() {
                        continue;
                    }
                    self.tab_state.tabs.push(AppTab::settings());
                    self.tab_state.tabs.len() - 1
                }
                workspaces::ACTIVITY_TAB_ID => {
                    if self.app_tab_index(AppTabId::Activity).is_some() {
                        continue;
                    }
                    self.tab_state.tabs.push(AppTab::activity());
                    self.tab_state.tabs.len() - 1
                }
                _ => {
                    let Some(entry) = self.tab_state.workspaces.repo_entry(&tab_id).cloned() else {
                        continue;
                    };
                    if !self.host.capabilities().can_connect_ssh
                        && matches!(
                            entry.origin,
                            githunk_git_types::RepoOrigin::RemoteSsh { .. }
                        )
                    {
                        continue;
                    }
                    // A recorded local tab whose directory is gone would only come back
                    // as a strip entry that fails the moment it is clicked. Remote
                    // entries cannot be probed via the local filesystem.
                    if entry.origin.is_local() && !self.host.path_exists(&entry.path) {
                        missing_paths.push(entry.path);
                        continue;
                    }
                    if self.repository_tabs().any(|tab| {
                        tab.read(cx)
                            .owns_origin_and_worktree(&entry.origin, &entry.path)
                    }) {
                        continue;
                    }
                    let id = self.tab_state.next_tab_id;
                    self.tab_state.next_tab_id += 1;
                    let sidebar_collapsed = self.settings_form.settings.dock.left_collapsed;
                    let session_id = tab_id.clone();
                    let tab = cx.new(|_| {
                        let mut tab = RepoTab::new_with_origin(id, entry.origin, entry.path);
                        tab.set_session_id(session_id);
                        tab.mark_session_confirmed();
                        tab.set_sidebar_collapsed(sidebar_collapsed);
                        tab
                    });
                    self.tab_state.tabs.push(AppTab::repository(id, tab));
                    self.tab_state.restored_tabs.insert(id);
                    self.tab_state.tabs.len() - 1
                }
            };
            first_index.get_or_insert(pushed_index);
            if active_index.is_none() && active_tab_id.as_deref() == Some(tab_id.as_str()) {
                active_index = Some(pushed_index);
            }
        }

        if !missing_paths.is_empty() {
            let host = &self.host;
            for path in &missing_paths {
                self.tab_state.workspaces.remove_repository_with_origin(
                    &githunk_git_types::RepoOrigin::Local,
                    path,
                    |p| host.normalize_path(p),
                );
                if self.tab_state.last_active_repository.as_deref() == Some(path.as_path()) {
                    self.tab_state.last_active_repository = None;
                }
            }
            self.save_workspaces(cx);
        }

        if let (true, Some(index)) = (should_activate, active_index.or(first_index)) {
            // Selecting the restored tab is what reads its repository.
            self.activate_app_tab(index, cx);
        } else if self.tab_state.tabs.is_empty() {
            self.show_initial_hub(cx);
        } else {
            self.sync_recent_repositories(cx);
            self.sync_remote_connection_badge(cx);
            cx.notify();
        }
    }

    pub fn persisted_tab_path_fast(tab: &RepoTab) -> PathBuf {
        tab.root_repo_path.clone()
    }

    pub fn persisted_tab_path(tab: &RepoTab) -> PathBuf {
        let path = Self::persisted_tab_path_fast(tab);
        githunk_platform::normalize_lexical_path(&path)
    }

    fn persisted_session_tab_id_for(&self, tab: &AppTab, cx: &Context<Self>) -> Option<String> {
        match tab.id {
            AppTabId::Hub => Some(workspaces::HUB_TAB_ID.to_string()),
            AppTabId::Settings => Some(workspaces::SETTINGS_TAB_ID.to_string()),
            AppTabId::Activity => Some(workspaces::ACTIVITY_TAB_ID.to_string()),
            AppTabId::Repository(_) => {
                let repo = tab.repository.as_ref()?.read(cx);
                (repo.session_confirmed || self.tab_state.restored_tabs.contains(&repo.id))
                    .then(|| repo.session_id.clone())
            }
        }
    }

    pub fn sync_recent_repositories(&mut self, cx: &mut Context<Self>) {
        let confirmed = self
            .repository_tabs()
            .filter(|tab| {
                let tab_ref = tab.read(cx);
                tab_ref.session_confirmed || self.tab_state.restored_tabs.contains(&tab_ref.id)
            })
            .map(|tab| {
                let tab_ref = tab.read(cx);
                (
                    tab.clone(),
                    tab_ref.origin.clone(),
                    self.persisted_tab_path_for(tab_ref),
                )
            })
            .collect::<Vec<_>>();
        if !self.tab_state.session_restored
            && confirmed.is_empty()
            && self.tab_state.workspaces.has_saved_session()
        {
            return;
        }
        let host = Arc::clone(&self.host);
        for (tab_entity, origin, path) in &confirmed {
            let preferred_id = tab_entity.read(cx).session_id.clone();
            let canonical_id = self.tab_state.workspaces.record_repository_with_origin(
                origin.clone(),
                path,
                Some(&preferred_id),
                |p| {
                    if origin.is_local() {
                        host.normalize_path(p)
                    } else {
                        githunk_platform::normalize_lexical_path(p)
                    }
                },
            );
            if canonical_id != preferred_id {
                tab_entity.update(cx, |tab, _| tab.set_session_id(canonical_id));
            }
        }
        let session_tabs = self
            .tab_state
            .tabs
            .iter()
            .filter_map(|tab| self.persisted_session_tab_id_for(tab, cx))
            .collect::<Vec<_>>();
        let active_tab_id = self
            .active_app_tab()
            .and_then(|tab| self.persisted_session_tab_id_for(tab, cx));
        self.tab_state
            .workspaces
            .set_session_tabs(session_tabs, active_tab_id);
        if let Some(tab) = self.active_tab() {
            let tab_ref = tab.read(cx);
            if tab_ref.origin.is_local()
                && (tab_ref.session_confirmed || self.tab_state.restored_tabs.contains(&tab_ref.id))
            {
                self.tab_state.last_active_repository = Some(self.persisted_tab_path_for(tab_ref));
            }
        }
        if let Some(active) = self.tab_state.last_active_repository.take() {
            let canonical = self.host.normalize_path(&active);
            if self
                .tab_state
                .workspaces
                .repo_id_for_path_with(&canonical, |p| host.normalize_path(p))
                .is_some()
            {
                self.tab_state.last_active_repository = Some(canonical);
            }
        }
        let changed = self.save_workspaces(cx);
        if changed && self.tab_state.workspaces_path.is_some() {
            let recent_paths = self.tab_state.workspaces.repository_paths();
            let aliases = self.tab_state.workspaces.display_names_map();
            let active_repo = self.tab_state.last_active_repository.clone();
            (self.platform_callbacks.on_sync_recent_repos)(
                &recent_paths,
                &aliases,
                active_repo.as_deref(),
                cx,
            );
        }
    }

    pub fn show_initial_hub(&mut self, cx: &mut Context<Self>) {
        if let Some(index) = self.app_tab_index(AppTabId::Hub) {
            self.activate_app_tab(index, cx);
        } else {
            self.tab_state.tabs.push(AppTab::hub());
            self.activate_app_tab(self.tab_state.tabs.len() - 1, cx);
        }
    }

    pub fn open_hub(&mut self, cx: &mut Context<Self>) {
        self.tab_state.open_error = None;
        self.open_tool_tab(AppTabId::Hub, cx);
    }

    pub fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.open_tool_tab(AppTabId::Settings, cx);
    }

    pub fn open_tool_tab(&mut self, id: AppTabId, cx: &mut Context<Self>) {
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
            AppTabId::Hub => AppTab::hub(),
            AppTabId::Settings => AppTab::settings(),
            AppTabId::Activity => AppTab::activity(),
            AppTabId::Repository(_) => return,
        });
        self.activate_app_tab(self.tab_state.tabs.len() - 1, cx);
    }

    pub fn open_settings_section(&mut self, section: SettingsSection, cx: &mut Context<Self>) {
        self.set_settings_section(section, cx);
        self.open_settings(cx);
    }

    pub fn is_activity_visible(&self) -> bool {
        match self.active_app_tab().map(|tab| tab.id) {
            Some(AppTabId::Activity) => true,
            Some(AppTabId::Hub) => self.tab_state.hub_section == HubSection::Activity,
            _ => false,
        }
    }

    pub fn sync_activity_host_state(&self, cx: &mut App) {
        let open_repo_tabs: Vec<(String, githunk_git_types::RepoOrigin, PathBuf)> = self
            .repository_tabs()
            .map(|tab| {
                let t = tab.read(cx);
                (
                    t.session_id.clone(),
                    t.origin.clone(),
                    self.persisted_tab_path_for(t),
                )
            })
            .collect();
        let services = self.services.clone();
        let host = Arc::clone(&self.host);
        let workspaces = self.tab_state.workspaces.clone();
        self.activity_host_state.update(cx, |state, _| {
            state.services = services;
            state.host = host;
            state.open_repo_tabs = open_repo_tabs;
            state.workspaces = workspaces;
        });
    }

    pub fn ensure_activity_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<githunk_activity::ActivityView> {
        self.activity_view_last_active_at = Some(Instant::now());
        self.sync_activity_host_state(cx);
        if let Some(view) = &self.activity_view {
            return view.clone();
        }
        let app_weak = cx.weak_entity();
        let host_state = self.activity_host_state.clone();
        let host = githunk_activity::ActivityHost {
            repo_sources: std::rc::Rc::new({
                let host_state = host_state.clone();
                move |cx| host_state.read(cx).repo_sources()
            }),
            activity_backend: std::rc::Rc::new({
                let host_state = host_state.clone();
                move |cx| host_state.read(cx).activity_backend()
            }),
            async_activity_backend: Some(std::rc::Rc::new({
                let host_state = host_state.clone();
                move |cx| host_state.read(cx).services.activity.clone()
            })),
            ledger_store: std::rc::Rc::new({
                let host_state = host_state.clone();
                move |cx| host_state.read(cx).ledger_store()
            }),
            async_review_store: Some(std::rc::Rc::new({
                let host_state = host_state.clone();
                move |cx| Some(host_state.read(cx).services.review_store.clone())
            })),
            resolve_review_repo_name: std::rc::Rc::new({
                let host_state = host_state.clone();
                move |record, cx| {
                    host_state.read(cx).resolve_review_repo_display_name(
                        &record.repo_id,
                        record.submodule_path.as_deref(),
                    )
                }
            }),
            resolve_repo_id_for_path: std::rc::Rc::new({
                let host_state = host_state.clone();
                move |path, cx| host_state.read(cx).resolve_repo_id_for_path(path)
            }),
            format_review_markdown: std::rc::Rc::new({
                let host_state = host_state.clone();
                move |record, cx| host_state.read(cx).format_review_record_markdown(record)
            }),
            format_review_markdown_async: Some(std::rc::Rc::new({
                let host_state = host_state.clone();
                move |record, cx| {
                    host_state
                        .read(cx)
                        .format_review_record_markdown_async(record)
                }
            })),
            on_open_hub: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, cx| {
                    let app = app.clone();
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| {
                            app.tab_state.hub_section = HubSection::Workspaces;
                            if let Some(view) = app.activity_view.clone() {
                                app.activity_view_last_active_at = Some(Instant::now());
                                view.update(cx, |view, cx| view.set_visible(false, cx));
                            }
                            app.open_hub(cx);
                        })
                        .ok();
                    });
                }
            }),
            on_open_repo: std::rc::Rc::new({
                let app = app_weak.clone();
                move |work_dir, _, cx| {
                    let app = app.clone();
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| app.open_repository(work_dir, cx))
                            .ok();
                    });
                }
            }),
            on_reveal_commit: std::rc::Rc::new({
                let app = app_weak.clone();
                move |work_dir, oid, _, cx| {
                    let app = app.clone();
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| app.open_and_reveal_commit(work_dir, oid, cx))
                            .ok();
                    });
                }
            }),
            on_open_review_target: std::rc::Rc::new({
                let app = app_weak.clone();
                move |record, first_path, _, cx| {
                    let app = app.clone();
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| {
                            app.open_review_record_target(&record, first_path, cx)
                        })
                        .ok();
                    });
                }
            }),
            on_filter_author_in_repo: std::rc::Rc::new({
                let app = app_weak.clone();
                move |work_dir, emails, _, cx| {
                    let app = app.clone();
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| {
                            app.open_repository(work_dir.clone(), cx);
                            if let Some(tab) = app.active_tab() {
                                let lower_emails: HashSet<String> =
                                    emails.iter().map(|e| e.trim().to_lowercase()).collect();
                                let identities: Vec<String> = tab
                                    .read(cx)
                                    .commit_authors()
                                    .iter()
                                    .filter(|author| {
                                        lower_emails.contains(&author.email.trim().to_lowercase())
                                    })
                                    .map(|author| author.identity.clone())
                                    .collect();
                                if !identities.is_empty() {
                                    tab.update(cx, |tab, _| {
                                        tab.set_commit_author_filter(&identities)
                                    });
                                }
                                cx.notify();
                            }
                        })
                        .ok();
                    });
                }
            }),
            on_open_alias_settings: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, cx| {
                    let app = app.clone();
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| {
                            app.open_settings_section(SettingsSection::Activity, cx);
                        })
                        .ok();
                    });
                }
            }),
            on_create_alias_group: std::rc::Rc::new({
                let app = app_weak.clone();
                move |name, emails, window, cx| {
                    let app = app.clone();
                    window.defer(cx, move |window, cx| {
                        app.update(cx, |app, cx| {
                            app.add_author_alias_group_with_values(name, emails, window, cx);
                            app.open_settings_section(SettingsSection::Activity, cx);
                        })
                        .ok();
                    });
                }
            }),
            on_update_preferences: std::rc::Rc::new({
                let app = app_weak.clone();
                move |prefs, _, cx| {
                    let app = app.clone();
                    // Defer so ActivityView methods called synchronously from
                    // inside `&mut AppShell` (e.g. `select_dimension`,
                    // `set_sidebar_collapsed`) never re-entrantly lease `AppShell`.
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| {
                            app.settings_form
                                .settings
                                .activity
                                .apply_activity_preferences(&prefs);
                            app.save_settings();
                            cx.notify();
                        })
                        .ok();
                    });
                }
            }),
            on_export_file: std::rc::Rc::new({
                let app = app_weak.clone();
                let host = self.host.clone();
                move |filename, bytes, _, cx| {
                    super::review::export_file_bytes_with_host(
                        "activity",
                        filename,
                        bytes,
                        host.clone(),
                        cx,
                    );
                    let _ = app.update(cx, |_, cx| cx.notify());
                }
            }),
            on_preview_markdown: std::rc::Rc::new({
                let host = self.host.clone();
                move |title, filename, markdown, window, cx| {
                    super::review::open_markdown_preview_dialog(
                        title,
                        filename,
                        markdown,
                        host.clone(),
                        window,
                        cx,
                    );
                }
            }),
            on_notify_toast: std::rc::Rc::new(move |msg, _, _| {
                app_log::info("activity", "notice", msg);
            }),
            pet_controller: Some(self.pet_controller.clone()),
            on_pet_activity_summary: Some(std::rc::Rc::new({
                let app = app_weak.clone();
                move |summary, cx| {
                    let app = app.clone();
                    // Defer so ActivityView recomputations triggered from inside
                    // `&mut AppShell` (e.g. `select_dimension`, `open_target`,
                    // `update_preferences`) never re-entrantly lease `AppShell`.
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| {
                            app.update_pet_activity_summary(summary, cx);
                        })
                        .ok();
                    });
                }
            })),
        };

        let prefs = self
            .settings_form
            .settings
            .activity
            .to_activity_preferences();
        let cache_dir = self.activity_cache_dir.clone();
        let reviews_dir = self.reviews_dir.clone();
        let view = cx.new(|cx| {
            githunk_activity::ActivityView::new(prefs, cache_dir, reviews_dir, host, window, cx)
        });
        view.update(cx, |view, cx| view.refresh(false, cx));
        self.activity_view = Some(view.clone());
        view
    }

    pub fn open_activity(
        &mut self,
        target: Option<githunk_activity::ActivityLaunchTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.ensure_activity_view(window, cx);
        self.tab_state.hub_section = HubSection::Activity;
        self.open_tool_tab(AppTabId::Hub, cx);
        view.update(cx, |view, cx| {
            view.set_visible(true, cx);
            if let Some(target) = target {
                view.open_target(target, cx);
            } else {
                view.refresh_if_needed(cx);
            }
        });
    }

    pub fn invalidate_activity_repo(&mut self, common_dir: &Path, cx: &mut Context<Self>) {
        self.sync_activity_host_state(cx);
        if let Some(view) = self.activity_view.clone() {
            if self.is_activity_visible() {
                view.update(cx, |view, cx| view.invalidate_repo(common_dir, cx));
            } else {
                view.update(cx, |view, _| view.mark_repo_dirty(common_dir));
                self.schedule_pet_activity_summary_refresh(cx);
            }
        } else {
            self.schedule_pet_activity_summary_refresh(cx);
        }
    }

    pub fn open_and_reveal_commit(
        &mut self,
        work_dir: PathBuf,
        oid: [u8; 20],
        cx: &mut Context<Self>,
    ) {
        self.open_repository(work_dir, cx);
        if let Some(tab) = self.active_tab() {
            let (tab_id, has_history) = {
                let tab = tab.read(cx);
                (tab.id, tab.history().is_some())
            };
            if has_history {
                self.reveal_sidebar_commit(tab_id, oid, cx);
            } else {
                self.graph_ui.pending_reveal = Some((tab_id, oid));
            }
        }
    }

    pub fn open_review_record_target(
        &mut self,
        record: &githunk_review_ledger::ReviewRecord,
        first_path: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let open_match = self.repository_tabs().find(|tab| {
            let t = tab.read(cx);
            t.session_id == record.repo_id
                || self.tab_state.workspaces.repo_id_for_origin_and_path_with(
                    &t.origin,
                    &self.persisted_tab_path_for(t),
                    |p| {
                        if t.origin.is_local() {
                            self.host.normalize_path(p)
                        } else {
                            githunk_platform::normalize_lexical_path(p)
                        }
                    },
                ) == Some(record.repo_id.as_str())
        });
        if let Some(tab) = open_match {
            let (tab_id, origin, root_path) = {
                let t = tab.read(cx);
                (t.id, t.origin.clone(), self.persisted_tab_path_for(t))
            };
            if let Some(index) = self.app_tab_index(AppTabId::Repository(tab_id)) {
                self.activate_app_tab(index, cx);
            }
            let canonical_root = self.normalize_path_for_origin(&origin, &root_path);
            if let Some(sub) = record.submodule_path.as_deref() {
                if let Some(sub_path) = Self::resolve_submodule_entry_path(
                    self.host.as_ref(),
                    &origin,
                    &canonical_root,
                    Path::new(sub),
                ) {
                    let already_in_sub = {
                        let current = tab.read(cx).active_worktree.clone();
                        self.normalize_path_for_origin(&origin, &current) == sub_path
                    };
                    if !already_in_sub {
                        self.switch_view(tab_id, sub_path, vec![canonical_root], cx);
                    }
                }
            } else if !tab.read(cx).parent_stack.is_empty() {
                self.switch_view(tab_id, canonical_root, Vec::new(), cx);
            }
        } else {
            let Some(entry) = self
                .tab_state
                .workspaces
                .repo_entry(&record.repo_id)
                .cloned()
            else {
                return;
            };
            let canonical_root = self.normalize_path_for_origin(&entry.origin, &entry.path);
            if let Some(sub) = record.submodule_path.as_deref()
                && let Some(sub_path) = Self::resolve_submodule_entry_path(
                    self.host.as_ref(),
                    &entry.origin,
                    &canonical_root,
                    Path::new(sub),
                )
            {
                self.open_repository_for_origin(entry.origin, canonical_root, true, cx);
                if let Some(tab) = self.active_tab() {
                    let tab_id = tab.read(cx).id;
                    self.enter_submodule(tab_id, sub_path, cx);
                }
            } else {
                self.open_repository_for_origin(entry.origin, canonical_root, true, cx);
            }
        }

        if let Some(tab) = self.active_tab() {
            let (tab_id, has_history) = {
                let tab = tab.read(cx);
                (tab.id, tab.history().is_some())
            };
            if has_history {
                self.restore_review_record(record, first_path, cx);
            } else {
                self.graph_ui.pending_review_restore = Some((tab_id, record.clone(), first_path));
            }
        }
    }

    pub fn set_tool_return_tab(&mut self, id: AppTabId, active: AppTabId) {
        if id == active {
            return;
        }
        if self.tab_state.tool_return_tabs.get(&active) == Some(&id) {
            self.tab_state.tool_return_tabs.remove(&active);
        }
        self.tab_state.tool_return_tabs.insert(id, active);
    }

    pub fn activate_app_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.tab_state.tabs.len() {
            return;
        }
        let was_activity_visible = self.is_activity_visible();
        let previous_repo_tab = self.active_tab();
        self.reset_blame_view();
        self.reset_code_pointer_state();
        self.review.active_popover = None;
        self.review.pending_jump_popover = None;
        self.tab_state.active_tab = Some(index);
        if self.is_activity_visible() {
            self.activity_view_last_active_at = Some(Instant::now());
            if let Some(view) = self.activity_view.clone() {
                view.update(cx, |view, cx| {
                    view.set_visible(true, cx);
                    view.refresh_if_needed(cx);
                });
            }
        } else if was_activity_visible && let Some(view) = self.activity_view.clone() {
            self.activity_view_last_active_at = Some(Instant::now());
            view.update(cx, |view, cx| view.set_visible(false, cx));
        }
        self.graph_ui.pending_reveal = None;
        self.tab_state.pending_tab_bar_scroll = Some(self.tab_state.tabs[index].id);
        if self.tab_state.tabs[index].id != AppTabId::Settings {
            self.settings_form.recording_keymap_action = None;
            self.host.set_global_hotkey_paused(false);
        }
        match self.tab_state.tabs[index].id {
            AppTabId::Repository(_) => {
                if let Some(tab) = self.active_tab() {
                    self.tab_state.tab_activation_seq += 1;
                    let seq = self.tab_state.tab_activation_seq;
                    let now = Instant::now();
                    let (tab_id, worktree, path) = tab.update(cx, |tab, _| {
                        tab.last_active_seq = seq;
                        tab.last_active_at = now;
                        (
                            tab.id,
                            tab.active_worktree.clone(),
                            tab.active_worktree.display().to_string(),
                        )
                    });
                    self.active_sidebar_panel = self
                        .sidebar_panel_overrides
                        .get(&(tab_id, worktree))
                        .copied()
                        .unwrap_or(settings::SidebarPanel::Local);
                    app_log::info("app", "switch-tab", path);
                    if self.settings_form.settings.pet.activity_scope
                        == githunk_pet::PetActivityScope::CurrentRepository
                    {
                        self.refresh_pet_activity_summary(cx);
                    }
                }
            }
            AppTabId::Hub => {
                app_log::info("app", "switch-tab", "hub");
                self.graph_ui
                    .commit_graph_view
                    .update(cx, |view, cx| view.clear(cx));
            }
            AppTabId::Settings => {
                app_log::info("app", "switch-tab", "settings");
                self.graph_ui
                    .commit_graph_view
                    .update(cx, |view, cx| view.clear(cx));
                self.refresh_settings_storage_summaries(cx);
            }
            AppTabId::Activity => {
                app_log::info("app", "switch-tab", "activity");
                self.graph_ui
                    .commit_graph_view
                    .update(cx, |view, cx| view.clear(cx));
            }
        }
        self.graph_ui.commit_graph_offset_y = 0.0;
        self.graph_ui
            .commit_graph_scroll
            .set_offset(gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(0.0)));
        // Stamp deactivation time on the tab we just left so its idle TTL
        // counts from when the user switched away; when switching to another
        // repository tab, also trim reloadable caches so warm tabs stay lean.
        if let Some(prev) = previous_repo_tab {
            let switching_to_other_repo = self.active_tab().is_some_and(|next| next != prev);
            let left_prev = self.active_tab().as_ref() != Some(&prev);
            if left_prev {
                let now = Instant::now();
                prev.update(cx, |tab, _| {
                    tab.last_active_at = now;
                    if switching_to_other_repo {
                        tab.trim_inactive();
                    }
                });
                self.clear_file_preview_editor();
                self.file_tree_diff
                    .diff_center_view
                    .update(cx, |view, _| view.clear());
                if self
                    .file_tree_diff
                    .conflict_model
                    .as_ref()
                    .is_none_or(|model| model.manual_override.is_none())
                {
                    self.clear_conflict_editor_state();
                }
            }
        }
        // A tab restored from the previous session or parked while inactive has
        // no snapshot yet: transparently reload its repository now that it is on screen.
        let pending_load = self.active_tab().and_then(|tab| {
            let state = tab.read(cx);
            (state.snapshot.is_none() && self.tab_state.restored_tabs.contains(&state.id))
                .then(|| (tab.clone(), state.id, state.active_worktree.clone()))
        });
        if let Some((tab, id, path)) = pending_load {
            self.tab_state.restored_tabs.remove(&id);
            tab.update(cx, |tab, cx| {
                tab.begin_unpark();
                cx.notify();
            });
            self.start_repository_load(id, path, false, cx);
        }
        self.enforce_warm_repository_budget(cx);
        self.watch_active(cx);
        if let Some(tab) = self.active_tab() {
            let path = self.persisted_tab_path_for(tab.read(cx));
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
            if tab.read(cx).snapshot.is_some()
                && tab.read(cx).center_view() == CenterView::FilePreview
                && tab.read(cx).file_preview().is_none()
                && let Some(preview_path) = tab.read(cx).file_preview_path().map(Path::to_path_buf)
            {
                self.open_repo_file(preview_path, cx);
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
        self.sync_remote_connection_badge(cx);
        self.sync_terminal_visibility(cx);
        cx.notify();
    }

    fn has_unsaved_conflict_override_for_tab(&self, tab_id: u64) -> bool {
        self.file_tree_diff
            .conflict_model_key
            .as_ref()
            .is_some_and(|key| key.0 == tab_id)
            && self
                .file_tree_diff
                .conflict_model
                .as_ref()
                .is_some_and(|model| model.manual_override.is_some())
    }

    /// Evicts per-tab UI/diff/combobox caches without closing terminal sessions.
    fn evict_tab_ui_caches(&mut self, tab_id: u64, cx: &mut Context<Self>) {
        retain_cached(&mut self.file_tree_diff.diff_states, |(id, _, _)| {
            *id != tab_id
        });
        retain_cached(&mut self.file_tree_diff.code_cursors, |(id, _, _)| {
            *id != tab_id
        });
        retain_cached(
            &mut self.file_tree_diff.comparison_diff_states,
            |(id, _, _, _)| *id != tab_id,
        );
        retain_cached(
            &mut self.file_tree_diff.comparison_diffs,
            |(id, _, _, _)| *id != tab_id,
        );
        retain_cached(&mut self.file_tree_diff.blame_cache, |(id, _, _, _)| {
            *id != tab_id
        });
        retain_cached(
            &mut self.file_tree_diff.file_history_cache,
            |(id, _, _, _)| *id != tab_id,
        );
        self.file_tree_diff
            .comparison_file_requests
            .retain(|key| key.0 != tab_id);
        self.search_inputs
            .commit_author_filter_comboboxes
            .retain(|key, _| key.0 != tab_id);
        self.search_inputs
            .commit_author_filter_subscriptions
            .retain(|key, _| key.0 != tab_id);
        self.search_inputs
            .commit_author_filter_authors
            .retain(|key, _| key.0 != tab_id);
        self.search_inputs
            .branch_switcher_comboboxes
            .retain(|key, _| key.0 != tab_id);
        self.search_inputs
            .branch_switcher_subscriptions
            .retain(|key, _| key.0 != tab_id);
        self.search_inputs
            .branch_switcher_revisions
            .retain(|key, _| key.0 != tab_id);
        self.git_slots.refresh_snapshot.remove(&tab_id);
        self.graph_ui
            .commit_graph_view
            .update(cx, |view, cx| view.clear_if_tab(tab_id, cx));
        if self
            .file_tree_diff
            .file_preview_editor_key
            .as_ref()
            .is_none_or(|key| key.0 == tab_id)
        {
            self.clear_file_preview_editor();
        }
        if self
            .file_tree_diff
            .conflict_model_key
            .as_ref()
            .is_some_and(|key| key.0 == tab_id)
            && !self.has_unsaved_conflict_override_for_tab(tab_id)
        {
            self.clear_conflict_editor_state();
        }
        self.file_tree_diff
            .diff_center_view
            .update(cx, |view, _| view.clear_if_tab(tab_id));
        if self
            .active_tab()
            .is_none_or(|active| active.read(cx).id == tab_id)
        {
            self.search_inputs.diff_search.clear_results();
            ui::clear_diff_viewer_caches();
            ui::clear_conflict_editor_caches();
            ui::clear_image_viewer_cache();
        }
        self.bottom_panel.terminal_visibility_dirty = true;
    }

    /// Returns the active cooperative cancellation token for `tab_id`.
    pub fn tab_cancel_token(&mut self, tab_id: u64) -> githunk_executor::CancellationToken {
        self.tab_state
            .tab_cancel_tokens
            .entry(tab_id)
            .or_default()
            .clone()
    }

    /// Cancels any in-flight background scans for `tab_id` and installs a fresh
    /// token for upcoming work.
    pub fn reset_tab_cancel_token(&mut self, tab_id: u64) -> githunk_executor::CancellationToken {
        if let Some(previous) = self.tab_state.tab_cancel_tokens.remove(&tab_id) {
            previous.cancel();
        }
        let next = githunk_executor::CancellationToken::new();
        self.tab_state
            .tab_cancel_tokens
            .insert(tab_id, next.clone());
        next
    }

    /// Cancels and removes the cancellation token for `tab_id`.
    pub fn cancel_tab_token(&mut self, tab_id: u64) {
        if let Some(token) = self.tab_state.tab_cancel_tokens.remove(&tab_id) {
            token.cancel();
        }
    }

    /// Parks a single idle inactive repository tab, releasing its snapshot and
    /// caches while marking it for transparent lazy reload on next activation.
    pub fn park_repository_tab(&mut self, tab_id: u64, cx: &mut Context<Self>) -> bool {
        if self.has_unsaved_conflict_override_for_tab(tab_id) {
            return false;
        }
        let Some(tab) = self.repository_tab(tab_id, cx) else {
            return false;
        };
        let (origin, worktree_path, common_dir) = {
            let state = tab.read(cx);
            if !state.is_parkable() {
                return false;
            }
            (
                state.origin.clone(),
                state.active_worktree.clone(),
                state.common_dir.clone().or_else(|| {
                    state
                        .snapshot
                        .as_ref()
                        .map(|s| s.context.common_dir.clone())
                }),
            )
        };
        self.cancel_tab_token(tab_id);
        tab.update(cx, |tab, cx| {
            tab.park();
            cx.notify();
        });
        if let Some(bundle) = self.bundle_for_origin(&origin) {
            bundle
                .read
                .evict_repo_cache(&worktree_path, common_dir.as_deref());
        }
        if let Some(snapshot) = self.tab_state.deferred_working_tree.remove(&tab_id) {
            self.tab_state
                .pending_repositories
                .remove(&(origin.connection_key(), snapshot.context.work_dir));
        }
        self.tab_state.restored_tabs.insert(tab_id);
        self.evict_tab_ui_caches(tab_id, cx);
        app_log::info(
            "repo",
            "park-tab",
            format!("{} (tab_id={})", worktree_path.display(), tab_id),
        );
        true
    }

    /// Enforces the MRU warm inactive repository budget by parking the oldest
    /// idle inactive tabs beyond `warm_inactive_repo_budget`.
    pub fn enforce_warm_repository_budget(&mut self, cx: &mut Context<Self>) {
        let active_repo_id = self.active_tab().map(|tab| tab.read(cx).id);
        let budget = self.tab_state.warm_inactive_repo_budget;
        let mut inactive_warm: Vec<(u64, u64)> = self
            .repository_tabs()
            .filter_map(|tab| {
                let state = tab.read(cx);
                if Some(state.id) == active_repo_id || state.snapshot.is_none() {
                    return None;
                }
                Some((state.id, state.last_active_seq))
            })
            .collect();
        if inactive_warm.len() <= budget {
            return;
        }
        // Most recently active first; keep the top `budget` warm and park older idle ones.
        inactive_warm.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
        for (tab_id, _) in inactive_warm.into_iter().skip(budget) {
            self.park_repository_tab(tab_id, cx);
        }
    }

    /// Parks warm inactive repository tabs that have been untouched for at
    /// least `WARM_INACTIVE_REPO_IDLE_TTL`, returning how many were parked.
    pub fn park_idle_inactive_repositories(
        &mut self,
        now: Instant,
        cx: &mut Context<Self>,
    ) -> usize {
        let active_repo_id = self.active_tab().map(|tab| tab.read(cx).id);
        let expired: Vec<u64> = self
            .repository_tabs()
            .filter_map(|tab| {
                let state = tab.read(cx);
                if Some(state.id) == active_repo_id || state.snapshot.is_none() {
                    return None;
                }
                (now.saturating_duration_since(state.last_active_at) >= WARM_INACTIVE_REPO_IDLE_TTL)
                    .then_some(state.id)
            })
            .collect();
        let mut parked = 0;
        for tab_id in expired {
            if self.park_repository_tab(tab_id, cx) {
                parked += 1;
            }
        }
        if !self.is_activity_visible()
            && self.activity_view.is_some()
            && self
                .activity_view_last_active_at
                .is_some_and(|at| now.saturating_duration_since(at) >= ACTIVITY_VIEW_IDLE_TTL)
        {
            self.activity_view = None;
            self.activity_view_last_active_at = None;
            parked += 1;
        }
        parked
    }

    pub fn start_idle_repo_park_timer(&self, cx: &mut Context<Self>) {
        if cfg!(any(test, feature = "test-support")) {
            return;
        }
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            loop {
                cx.background_executor()
                    .timer(IDLE_PARK_SWEEP_INTERVAL)
                    .await;
                let keep_running = app
                    .update(cx, |app, cx| {
                        app.park_idle_inactive_repositories(Instant::now(), cx);
                        true
                    })
                    .unwrap_or(false);
                if !keep_running {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.tab_state.tabs.len() {
            return;
        }
        let was_active = self.tab_state.active_tab == Some(index);
        let closed = self.tab_state.tabs.remove(index);
        if closed.id == AppTabId::Activity {
            self.activity_view = None;
            self.activity_view_last_active_at = None;
        } else if closed.id == AppTabId::Settings {
            self.reset_settings_view_state();
        }
        let return_tab = self.tab_state.tool_return_tabs.get(&closed.id).copied();
        if let Some(ref repository) = closed.repository {
            let (tab_id, closed_origin, closed_path, closed_common_dir) = {
                let tab = repository.read(cx);
                (
                    tab.id,
                    tab.origin.clone(),
                    tab.active_worktree.clone(),
                    tab.common_dir
                        .clone()
                        .or_else(|| tab.snapshot.as_ref().map(|s| s.context.common_dir.clone())),
                )
            };
            let shared_common_dir = closed_common_dir.as_ref().is_some_and(|cd| {
                self.repository_tabs()
                    .any(|tab| tab.read(cx).owns_origin_and_repository(&closed_origin, cd))
            });
            if let Some(bundle) = self.bundle_for_origin(&closed_origin) {
                bundle.read.evict_repo_cache(
                    &closed_path,
                    (!shared_common_dir)
                        .then_some(closed_common_dir.as_deref())
                        .flatten(),
                );
            }
            app_log::info("repo", "close-tab", closed_path.display().to_string());
            self.cancel_tab_token(tab_id);
            self.tab_state.restored_tabs.remove(&tab_id);
            // A tab that is closed before its working-tree scan started would
            // otherwise keep its path in `pending_repositories` forever, and
            // reopening that repository would be ignored as "already loading".
            if let Some(snapshot) = self.tab_state.deferred_working_tree.remove(&tab_id) {
                self.tab_state
                    .pending_repositories
                    .remove(&(closed_origin.connection_key(), snapshot.context.work_dir));
            }
            let open_tab_ids = self
                .repository_tabs()
                .map(|tab| tab.read(cx).id)
                .collect::<HashSet<_>>();
            retain_cached(&mut self.file_tree_diff.diff_states, |(id, _, _)| {
                open_tab_ids.contains(id)
            });
            retain_cached(&mut self.file_tree_diff.code_cursors, |(id, _, _)| {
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
            retain_cached(&mut self.file_tree_diff.blame_cache, |(id, _, _, _)| {
                open_tab_ids.contains(id)
            });
            retain_cached(
                &mut self.file_tree_diff.file_history_cache,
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
                .branch_switcher_revisions
                .retain(|key, _| open_tab_ids.contains(&key.0));
            self.bottom_panel
                .terminal_sessions
                .retain(|(id, _), _| open_tab_ids.contains(id));
            self.bottom_panel.terminal_visibility_dirty = true;
            self.graph_ui
                .commit_graph_view
                .update(cx, |view, cx| view.clear_if_tab(tab_id, cx));
            if self
                .file_tree_diff
                .file_preview_editor_key
                .as_ref()
                .is_none_or(|key| key.0 == tab_id)
            {
                self.clear_file_preview_editor();
            }
            if self
                .file_tree_diff
                .conflict_model_key
                .as_ref()
                .is_none_or(|key| key.0 == tab_id)
            {
                self.clear_conflict_editor_state();
            }
            self.git_slots
                .refresh_snapshot
                .retain(|id, _| open_tab_ids.contains(id));
            self.sidebar_panel_overrides
                .retain(|(id, _), _| open_tab_ids.contains(id));
            if self
                .tab_state
                .last_active_repository
                .as_ref()
                .is_some_and(|path| {
                    let tab_ref = repository.read(cx);
                    tab_ref.origin.is_local() && tab_ref.owns_worktree(path)
                })
            {
                self.tab_state.last_active_repository = None;
            }
            if was_active || self.repository_tabs().next().is_none() {
                self.file_tree_diff
                    .diff_center_view
                    .update(cx, |view, _| view.clear());
                self.search_inputs.diff_search.clear_results();
                ui::clear_diff_viewer_caches();
                ui::clear_conflict_editor_caches();
                ui::clear_image_viewer_cache();
            }
            log::debug!("Closed repository tab {tab_id}");
        }
        self.tab_state
            .tool_return_tabs
            .retain(|_, return_tab| self.tab_state.tabs.iter().any(|tab| tab.id == *return_tab));
        if was_active {
            if closed.repository.is_some() && self.repository_tabs().next().is_none() {
                self.show_initial_hub(cx);
            } else if let Some(return_tab) = return_tab.and_then(|id| self.app_tab_index(id)) {
                self.activate_app_tab(return_tab, cx);
            } else if self.tab_state.tabs.is_empty() {
                self.show_initial_hub(cx);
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
        self.sync_remote_connection_badge(cx);
        self.sync_terminal_visibility(cx);
        cx.notify();
    }

    pub fn switch_worktree(&mut self, tab_id: u64, path: PathBuf, cx: &mut Context<Self>) {
        let Some(tab) = self.repository_tab(tab_id, cx) else {
            return;
        };
        let origin = tab.read(cx).origin.clone();
        let canonical_target = self.normalize_path_for_origin(&origin, &path);
        let (is_already_current, next_parent_stack) =
            {
                let tab_ref = tab.read(cx);
                let canonical_active =
                    self.normalize_path_for_origin(&origin, &tab_ref.active_worktree);
                if canonical_active == canonical_target {
                    (true, Vec::new())
                } else if !tab_ref.parent_stack.is_empty() {
                    // If switching worktrees while inside a submodule, preserve the
                    // parent stack unless the target is one of the parent repositories.
                    if let Some(pos) = tab_ref.parent_stack.iter().position(|p| {
                        self.normalize_path_for_origin(&origin, p) == canonical_target
                    }) {
                        (false, tab_ref.parent_stack[..pos].to_vec())
                    } else {
                        (false, tab_ref.parent_stack.clone())
                    }
                } else {
                    (false, Vec::new())
                }
            };
        if is_already_current {
            return;
        }
        self.switch_view(tab_id, canonical_target, next_parent_stack, cx);
        self.pet_git_event(githunk_pet::PetGitEvent::WorktreeSwitched, cx);
    }

    pub fn resolve_submodule_entry_path(
        host: &dyn githunk_platform::AppHost,
        origin: &githunk_git_types::RepoOrigin,
        active_worktree: &std::path::Path,
        path: &std::path::Path,
    ) -> Option<PathBuf> {
        if path.as_os_str().is_empty() {
            return None;
        }
        if origin.is_local() {
            let canonical_worktree = host.normalize_path(active_worktree);
            let canonical = if path.is_absolute() {
                host.normalize_path(path)
            } else {
                if path.components().any(|component| {
                    matches!(
                        component,
                        std::path::Component::ParentDir
                            | std::path::Component::RootDir
                            | std::path::Component::Prefix(_)
                    )
                }) {
                    return None;
                }
                host.normalize_path(&canonical_worktree.join(path))
            };
            return (host.is_dir(&canonical)
                && canonical != canonical_worktree
                && canonical.starts_with(&canonical_worktree)
                && host.path_exists(&canonical.join(".git")))
            .then_some(canonical);
        }

        let norm_worktree = githunk_platform::normalize_lexical_path(active_worktree);
        let norm_target = if path.is_absolute() {
            githunk_platform::normalize_lexical_path(path)
        } else {
            if path.components().any(|component| {
                matches!(
                    component,
                    std::path::Component::ParentDir
                        | std::path::Component::RootDir
                        | std::path::Component::Prefix(_)
                )
            }) {
                return None;
            }
            githunk_platform::normalize_lexical_path(&norm_worktree.join(path))
        };
        (norm_target != norm_worktree && norm_target.starts_with(&norm_worktree))
            .then_some(norm_target)
    }

    pub fn enter_submodule(&mut self, tab_id: u64, path: PathBuf, cx: &mut Context<Self>) {
        let Some(tab) = self.repository_tab(tab_id, cx) else {
            return;
        };
        let (origin, active_worktree) = {
            let tab_ref = tab.read(cx);
            (tab_ref.origin.clone(), tab_ref.active_worktree.clone())
        };
        let Some(path) = Self::resolve_submodule_entry_path(
            self.host.as_ref(),
            &origin,
            &active_worktree,
            &path,
        ) else {
            return;
        };
        let current = self.normalize_path_for_origin(&origin, &active_worktree);
        let chain = tab.update(cx, |tab, _| {
            if current == path {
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
        self.pet_git_event(githunk_pet::PetGitEvent::SubmoduleEntered, cx);
    }

    pub fn switch_view(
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
            if tab.begin_context_switch(path.clone(), parent_stack.clone()) {
                tab.evict_inactive_review_histories();
                true
            } else {
                false
            }
        }) {
            return;
        }
        self.reset_tab_cancel_token(tab_id);
        let origin_key = tab.read(cx).origin.connection_key();
        if let Some(stale) = self.tab_state.deferred_working_tree.remove(&tab_id) {
            self.tab_state
                .pending_repositories
                .remove(&(origin_key, stale.context.work_dir));
        }
        self.file_tree_diff.file_tree_revision = None;
        self.file_tree_diff.commit_file_tree_revision = None;
        let action = if parent_stack.is_empty() {
            "switch-worktree"
        } else {
            "enter-submodule"
        };
        app_log::info("repo", action, path.display().to_string());
        if let Some(index) = self.app_tab_index(AppTabId::Repository(tab_id)) {
            self.activate_app_tab(index, cx);
        }
        // On a cache miss, reuse the fast `snapshot-head` -> parallel
        // `history-first-page` + `working-tree-scan` flow instead of serializing
        // `history-first-page` behind a full `refresh-snapshot`.
        if tab.read(cx).snapshot.is_none() {
            self.start_repository_load(tab_id, path, false, cx);
        } else {
            self.refresh_tab_inner(tab, cx, false, false, false);
        }
        cx.notify();
    }

    pub fn open_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                app.update(cx, |app, cx| {
                    let origin = app.default_origin();
                    app.open_folder_for_origin(origin, path, cx);
                });
            }
        })
        .detach();
        let _ = window;
    }

    pub fn open_clone_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app_weak = cx.weak_entity();
        ui::open_clone_repository_dialog(
            Arc::clone(&self.host),
            std::rc::Rc::new(move |url, destination, branch, recursive, cx| {
                app_weak
                    .update(cx, |app, cx| {
                        app.clone_repository_into(url, destination, branch, recursive, cx);
                    })
                    .ok();
            }),
            window,
            cx,
        );
    }

    pub fn open_init_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app_weak = cx.weak_entity();
        ui::open_init_repository_dialog(
            Arc::clone(&self.host),
            std::rc::Rc::new(move |path, branch, cx| {
                app_weak
                    .update(cx, |app, cx| {
                        app.init_repository_at(path, branch, cx);
                    })
                    .ok();
            }),
            window,
            cx,
        );
    }

    pub fn clone_repository_into(
        &mut self,
        url: String,
        destination: PathBuf,
        branch: Option<String>,
        recursive: bool,
        cx: &mut Context<Self>,
    ) {
        self.tab_state.open_error = None;
        let Some(bundle) = self.bundle_for_origin(&self.default_origin()) else {
            self.tab_state.open_error = Some("backend unavailable".to_owned());
            cx.notify();
            return;
        };
        self.tab_state.open_busy = Some(
            t!(
                "repo_dialog.cloning_status",
                target = destination.display().to_string()
            )
            .to_string(),
        );
        app_log::info(
            "repo",
            "clone",
            format!("{url} -> {}", destination.display()),
        );
        cx.notify();

        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = bundle
                .advanced
                .clone_repository(url.clone(), destination.clone(), branch, recursive)
                .await;
            app.update(cx, |app, cx| {
                app.tab_state.open_busy = None;
                match result {
                    Ok(()) => {
                        app_log::info("repo", "clone-complete", destination.display().to_string());
                        app.open_repository(destination, cx);
                    }
                    Err(error) => {
                        let message = error.to_string();
                        app_log::warn("repo", "clone-failed", format!("{url}: {message}"));
                        app.tab_state.open_error = Some(message.clone());
                        if let Some(tab) = app.active_tab() {
                            tab.update(cx, |tab, cx| {
                                tab.error = Some(message);
                                cx.notify();
                            });
                        }
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn init_repository_at(
        &mut self,
        path: PathBuf,
        initial_branch: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.tab_state.open_error = None;
        let Some(bundle) = self.bundle_for_origin(&self.default_origin()) else {
            self.tab_state.open_error = Some("backend unavailable".to_owned());
            cx.notify();
            return;
        };
        self.tab_state.open_busy = Some(
            t!(
                "repo_dialog.initializing_status",
                target = path.display().to_string()
            )
            .to_string(),
        );
        app_log::info("repo", "init", path.display().to_string());
        cx.notify();

        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = bundle
                .advanced
                .init_repository(path.clone(), initial_branch)
                .await;
            app.update(cx, |app, cx| {
                app.tab_state.open_busy = None;
                match result {
                    Ok(()) => {
                        app_log::info("repo", "init-complete", path.display().to_string());
                        app.open_repository(path, cx);
                    }
                    Err(error) => {
                        let message = error.to_string();
                        app_log::warn(
                            "repo",
                            "init-failed",
                            format!("{}: {message}", path.display()),
                        );
                        app.tab_state.open_error = Some(message.clone());
                        if let Some(tab) = app.active_tab() {
                            tab.update(cx, |tab, cx| {
                                tab.error = Some(message);
                                cx.notify();
                            });
                        }
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn open_workspace_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_picker(window, cx);
    }

    pub fn save_workspaces(&mut self, cx: &mut Context<Self>) -> bool {
        self.sync_activity_host_state(cx);
        if self.tab_state.last_saved_workspaces.as_ref() == Some(&self.tab_state.workspaces) {
            return false;
        }
        let snapshot = self.tab_state.workspaces.clone();
        let persisted = if self.tab_state.workspaces_path.is_none() {
            let default_origin = self.default_origin();
            if matches!(
                default_origin,
                githunk_git_types::RepoOrigin::RemoteWeb { .. }
            ) {
                let mut normalized = snapshot.clone();
                for entry in normalized.repositories_mut() {
                    if entry.origin == default_origin {
                        entry.origin = githunk_git_types::RepoOrigin::Local;
                    }
                }
                normalized
            } else {
                snapshot.clone()
            }
        } else {
            snapshot.clone()
        };
        let json = match serde_json::to_string_pretty(&persisted) {
            Ok(json) => json,
            Err(error) => {
                log::warn!("Could not serialize workspaces: {error}");
                return false;
            }
        };
        let Some(path) = self.tab_state.workspaces_path.clone() else {
            self.tab_state.last_saved_workspaces = Some(snapshot);
            let persistence = self.services.persistence.clone();
            cx.spawn(async move |_, _| {
                if let Err(error) = persistence.save_workspaces_json(json).await {
                    log::warn!("Could not save remote workspaces: {error}");
                }
            })
            .detach();
            return true;
        };
        self.tab_state.last_saved_workspaces = Some(snapshot);
        #[cfg(any(test, feature = "test-support"))]
        {
            let _ = cx;
            if let Err(error) = self.host.write_exported_file(&path, json.as_bytes()) {
                log::warn!("Could not save workspaces in {}: {error}", path.display());
            }
        }
        #[cfg(not(any(test, feature = "test-support")))]
        {
            let host = Arc::clone(&self.host);
            cx.background_executor()
                .spawn(async move {
                    static SAVE_LOCK: std::sync::OnceLock<std::sync::Mutex<()>> =
                        std::sync::OnceLock::new();
                    let _guard = SAVE_LOCK
                        .get_or_init(|| std::sync::Mutex::new(()))
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    if let Err(error) = host.write_exported_file(&path, json.as_bytes()) {
                        log::warn!("Could not save workspaces in {}: {error}", path.display());
                    }
                })
                .detach();
        }
        true
    }

    pub fn all_known_repositories(&self, cx: &Context<Self>) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        let mut push_unique = |origin: &githunk_git_types::RepoOrigin, path: &Path| {
            let canonical = self.normalize_path_for_origin(origin, path);
            if !paths.contains(&canonical) {
                paths.push(canonical);
            }
        };
        for tab in self.repository_tabs() {
            let tab_ref = tab.read(cx);
            push_unique(&tab_ref.origin, &tab_ref.root_repo_path);
        }
        for entry in self.tab_state.workspaces.repositories() {
            push_unique(&entry.origin, &entry.path);
        }
        paths
    }

    pub fn open_create_workspace_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let default_color = self.tab_state.workspaces.next_unused_color();
        let candidates = self.all_known_repositories(cx);
        let app_weak = cx.weak_entity();
        ui::open_workspace_dialog(
            None,
            default_color,
            candidates,
            std::rc::Rc::new(move |name, color, repos, cx| {
                app_weak
                    .update(cx, |app, cx| {
                        let host = Arc::clone(&app.host);
                        app.tab_state.workspaces.create_workspace_with(
                            name,
                            color,
                            None,
                            repos,
                            |p| host.normalize_path(p),
                        );
                        app.save_workspaces(cx);
                        cx.notify();
                    })
                    .ok();
            }),
            None,
            window,
            cx,
        );
    }

    pub fn open_edit_workspace_dialog(
        &mut self,
        workspace_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(existing) = self.tab_state.workspaces.get(&workspace_id).cloned() else {
            return;
        };
        let existing_repos = self.tab_state.workspaces.workspace_repo_paths(&existing);
        let default_color = existing.color;
        let candidates = self.all_known_repositories(cx);
        let app_save = cx.weak_entity();
        let save_id = workspace_id.clone();
        let app_delete = cx.weak_entity();
        let delete_id = workspace_id;
        ui::open_workspace_dialog(
            Some((existing, existing_repos)),
            default_color,
            candidates,
            std::rc::Rc::new(move |name, color, repos, cx| {
                app_save
                    .update(cx, |app, cx| {
                        let host = Arc::clone(&app.host);
                        app.tab_state.workspaces.update_workspace_with(
                            &save_id,
                            name,
                            color,
                            repos,
                            |p| host.normalize_path(p),
                        );
                        app.save_workspaces(cx);
                        cx.notify();
                    })
                    .ok();
            }),
            Some(std::rc::Rc::new(move |cx| {
                app_delete
                    .update(cx, |app, cx| {
                        app.delete_workspace(&delete_id, cx);
                    })
                    .ok();
            })),
            window,
            cx,
        );
    }

    pub fn delete_workspace(&mut self, workspace_id: &str, cx: &mut Context<Self>) {
        if self.tab_state.workspaces.delete_workspace(workspace_id) {
            self.save_workspaces(cx);
            cx.notify();
        }
    }

    pub fn set_workspace_color(
        &mut self,
        workspace_id: &str,
        color: WorkspaceColor,
        cx: &mut Context<Self>,
    ) {
        if self
            .tab_state
            .workspaces
            .set_workspace_color(workspace_id, color)
        {
            self.save_workspaces(cx);
            cx.notify();
        }
    }

    pub fn assign_repo_to_workspace(
        &mut self,
        repo_path: &Path,
        workspace_id: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let host = &self.host;
        if self
            .tab_state
            .workspaces
            .assign_repo_with(repo_path, workspace_id, |p| host.normalize_path(p))
        {
            self.save_workspaces(cx);
            cx.notify();
        }
    }

    pub fn remove_repository_from_hub(&mut self, path: &Path, cx: &mut Context<Self>) {
        let canonical = self.host.normalize_path(path);
        let removed_repo_id = self
            .tab_state
            .workspaces
            .repo_id_for_path_with(path, |p| self.host.normalize_path(p))
            .or_else(|| self.tab_state.workspaces.repo_id_for_path(&canonical))
            .map(str::to_owned);
        let tab_indices: Vec<usize> = self
            .tab_state
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(idx, tab)| {
                let repo = tab.repository.as_ref()?.read(cx);
                let matches_id = removed_repo_id
                    .as_deref()
                    .is_some_and(|rid| rid == repo.session_id);
                let matches_path = repo.origin.is_local()
                    && (self.persisted_tab_path_for(repo) == canonical
                        || repo.owns_worktree(path)
                        || repo.owns_worktree(&canonical));
                (matches_id || matches_path).then_some(idx)
            })
            .rev()
            .collect();
        for idx in tab_indices {
            self.close_tab(idx, cx);
        }

        let host = &self.host;
        self.tab_state
            .workspaces
            .remove_repository_with(path, |p| host.normalize_path(p));
        if canonical != path {
            self.tab_state
                .workspaces
                .remove_repository_with(&canonical, |p| host.normalize_path(p));
        }
        if self
            .tab_state
            .last_active_repository
            .as_deref()
            .is_some_and(|active| active == path || active == canonical.as_path())
        {
            self.tab_state.last_active_repository = None;
        }
        self.save_workspaces(cx);

        if self.tab_state.workspaces_path.is_some() {
            let recent_paths = self.tab_state.workspaces.repository_paths();
            let aliases = self.tab_state.workspaces.display_names_map();
            (self.platform_callbacks.on_sync_recent_repos)(&recent_paths, &aliases, None, cx);
        }
        cx.notify();
    }

    pub fn set_repository_display_name(
        &mut self,
        path: &Path,
        display_name: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let host = &self.host;
        self.tab_state
            .workspaces
            .ensure_repository_with(path, |p| host.normalize_path(p));
        if !self
            .tab_state
            .workspaces
            .set_display_name_with(path, display_name, |p| host.normalize_path(p))
        {
            return;
        }
        self.save_workspaces(cx);
        if self.tab_state.workspaces_path.is_some() {
            let recent_paths = self.tab_state.workspaces.repository_paths();
            let aliases = self.tab_state.workspaces.display_names_map();
            (self.platform_callbacks.on_sync_recent_repos)(&recent_paths, &aliases, None, cx);
        }
        cx.notify();
    }

    pub fn open_rename_repository_dialog(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current_alias = self
            .tab_state
            .workspaces
            .display_name_for_path_with(&path, |p| self.host.normalize_path(p))
            .map(ToOwned::to_owned);
        let default_name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        let full_path = path.display().to_string();
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx)
                .placeholder(t!("hub.rename_repo_placeholder").to_string());
            if let Some(alias) = current_alias.as_deref() {
                state.set_value(alias.to_owned(), window, cx);
            }
            state
        });
        input.update(cx, |state, cx| state.focus(window, cx));
        let app_save = cx.weak_entity();
        let app_reset = cx.weak_entity();
        let save_path = path.clone();
        let reset_path = path;
        let has_alias = current_alias.is_some();
        let input_for_ok = input.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
            use gpui_kit::component::input::Input;
            use gpui_kit::component::v_flex;
            let colors = cx.theme().colors;
            let app_save = app_save.clone();
            let app_reset = app_reset.clone();
            let save_path = save_path.clone();
            let reset_path = reset_path.clone();
            let input_for_ok = input_for_ok.clone();
            let input_for_body = input.clone();
            let full_path_body = full_path.clone();
            let default_name_body = default_name.clone();
            let mut footer = DialogFooter::new();
            if has_alias {
                footer = footer.child(
                    Button::new("rename-repo-reset")
                        .ghost()
                        .label(t!("hub.rename_repo_reset").to_string())
                        .on_click(move |_, window, cx| {
                            app_reset
                                .update(cx, |app, cx| {
                                    app.set_repository_display_name(&reset_path, None, cx);
                                })
                                .ok();
                            window.close_dialog(cx);
                        }),
                );
            }
            footer = footer
                .child(
                    DialogClose::new()
                        .trigger(|button| button.label(t!("common.cancel").to_string())),
                )
                .child(
                    DialogAction::new().child(
                        Button::new("rename-repo-save")
                            .primary()
                            .label(t!("common.save").to_string())
                            .on_click(move |_, window, cx| {
                                let next = input_for_ok.read(cx).value().to_string();
                                app_save
                                    .update(cx, |app, cx| {
                                        app.set_repository_display_name(&save_path, Some(next), cx);
                                    })
                                    .ok();
                                window.close_dialog(cx);
                            }),
                    ),
                );
            dialog
                .title(t!("hub.rename_repo_title").to_string())
                .w(px(440.0))
                .child(
                    v_flex()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .truncate()
                                .child(format!("{default_name_body} — {full_path_body}")),
                        )
                        .child(Input::new(&input_for_body))
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(t!("hub.rename_repo_hint").to_string()),
                        ),
                )
                .footer(footer)
        });
    }

    /// Schedules a debounced `workspaces.json` write so batch/background fetch
    /// timestamp updates coalesce into a single disk write.
    pub fn schedule_workspaces_save(&mut self, cx: &mut Context<Self>) {
        self.tab_state.workspaces_save_generation =
            self.tab_state.workspaces_save_generation.wrapping_add(1);
        #[cfg(any(test, feature = "test-support"))]
        {
            self.save_workspaces(cx);
        }
        #[cfg(not(any(test, feature = "test-support")))]
        {
            let generation = self.tab_state.workspaces_save_generation;
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(1500))
                    .await;
                let _ = this.update(cx, |app, cx| {
                    if app.tab_state.workspaces_save_generation == generation {
                        app.save_workspaces(cx);
                    }
                });
            })
            .detach();
        }
    }

    /// Re-inspects a single repository's Hub badge status after a fetch or
    /// background sync finishes so Hub cards stay fresh without rescanning
    /// every other repository.
    pub fn refresh_hub_repo_badge_for_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(repo_id) = self
            .tab_state
            .workspaces
            .repo_id_for_path_with(&path, |p| self.host.normalize_path(p))
        else {
            return;
        };
        let Some(entry) = self.tab_state.workspaces.repo_entry(repo_id).cloned() else {
            return;
        };
        let Some(bundle) = self.bundle_for_origin(&entry.origin) else {
            return;
        };
        let canonical_path = entry.path;
        cx.spawn(async move |this, cx| {
            let Ok(status) = bundle
                .read
                .inspect_repo_badge_status(canonical_path.clone())
                .await
            else {
                return;
            };
            let completed_at = Instant::now();
            let _ = this.update(cx, |app, cx| {
                if app
                    .tab_state
                    .workspaces
                    .repo_id_for_path_with(&canonical_path, |p| app.host.normalize_path(p))
                    .is_some()
                {
                    app.tab_state.hub_repo_statuses.insert(
                        canonical_path,
                        (ui::HubRepoBadgeState::Loaded(status), completed_at),
                    );
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Pumps the sliding-window background fetch queue up to
    /// `MAX_CONCURRENT_BG_FETCHES` (3) on the isolated `BackgroundFetch`
    /// thread pool. Whenever a fetch finishes, immediately backfills the freed
    /// slot from the priority queue (`HubBatch` ahead of `Auto`).
    pub fn pump_background_fetch_queue(&mut self, cx: &mut Context<Self>) {
        while let Some(req) = self.sync_registry.pop_next_runnable() {
            let origin = self
                .tab_state
                .workspaces
                .repo_entry(&req.repo_id)
                .map(|entry| entry.origin.clone())
                .unwrap_or_else(|| self.default_origin());
            let Some(bundle) = self.bundle_for_origin(&origin) else {
                self.sync_registry
                    .finish(&req.repo_id, Some("backend unavailable".to_owned()));
                continue;
            };
            let app = cx.entity();
            let queued_started = Instant::now();
            cx.spawn(async move |_, cx| {
                let scan_path = req.repo_path.clone();
                let fetch_path = req.fetch_worktree_path.clone();
                let is_hub_batch = req.trigger == sync_registry::SyncTrigger::HubBatch;
                let (fetch_result, fetch_started) = match bundle.read.open_repo_context(fetch_path).await {
                    Ok(ctx) => {
                        let has_remotes = bundle
                            .read
                            .repo_has_remotes(ctx.clone())
                            .await
                            .unwrap_or(false);
                        let has_submodules = if has_remotes {
                            false
                        } else {
                            bundle
                                .read
                                .repo_has_fetchable_submodules(ctx.clone())
                                .await
                                .unwrap_or(false)
                        };
                        if has_remotes || has_submodules {
                            let fetch_started = Instant::now();
                            let result = bundle
                                .write
                                .fetch_all_background(ctx)
                                .await
                                .map_err(|e| e.to_string());
                            (Some(result), fetch_started)
                        } else {
                            (None, queued_started)
                        }
                    }
                    Err(_) => (None, queued_started),
                };
                let status = if is_hub_batch {
                    bundle.read.inspect_repo_badge_status(scan_path).await.ok()
                } else {
                    None
                };

                let completed_at = Instant::now();
                app.update(cx, |app, cx| {
                    let fetch_err = match &fetch_result {
                        Some(Err(msg)) => Some(msg.clone()),
                        _ => None,
                    };
                    let final_trigger = app.sync_registry.finish(&req.repo_id, fetch_err.clone());
                    let promoted_to_manual =
                        final_trigger == Some(sync_registry::SyncTrigger::Manual);

                    if matches!(fetch_result, Some(Ok(()))) {
                        let op_name = if is_hub_batch {
                            "hub-fetch-all"
                        } else {
                            "auto-fetch-all"
                        };
                        let prep_ms = fetch_started
                            .saturating_duration_since(queued_started)
                            .as_millis();
                        let detail = if prep_ms >= 50 {
                            format!("{} (prep={}ms)", req.repo_path.display(), prep_ms)
                        } else {
                            req.repo_path.display().to_string()
                        };
                        app_log::timed("git", op_name, detail, fetch_started);
                        let recorded_at = if !is_hub_batch && !promoted_to_manual {
                            req.enqueued_at_unix
                        } else {
                            sync_registry::now_unix_secs()
                        };
                        app.tab_state
                            .workspaces
                            .record_fetch_timestamp(&req.repo_id, recorded_at);
                        app.schedule_workspaces_save(cx);
                        if !is_hub_batch {
                            if app
                                .active_app_tab()
                                .is_some_and(|tab| tab.id == AppTabId::Hub)
                            {
                                app.refresh_hub_repo_badge_for_path(req.repo_path.clone(), cx);
                            } else {
                                app.tab_state.hub_repo_statuses.remove(&req.repo_path);
                            }
                        }
                        app.suppress_watcher_after_internal_op();
                    } else if let Some(err) = &fetch_err {
                        let op_name = if is_hub_batch {
                            "hub-fetch-all"
                        } else {
                            "auto-fetch-all"
                        };
                        let failures = app.sync_registry.consecutive_failures(&req.repo_id);
                        app_log::warn(
                            "git",
                            op_name,
                            format!("{} (failures={failures}): {err}", req.repo_path.display()),
                        );
                    }

                    if is_hub_batch
                        && req.hub_scan_generation == Some(app.tab_state.hub_status_scan_generation)
                        && let Some(status) = status
                    {
                        app.tab_state.hub_repo_statuses.insert(
                            req.repo_path.clone(),
                            (ui::HubRepoBadgeState::Loaded(status), completed_at),
                        );
                    }

                    // Update matching open tabs (including submodule views inside that worktree).
                    let matching_tabs: Vec<Entity<RepoTab>> = app
                        .repository_tabs()
                        .filter(|tab| {
                            let t = tab.read(cx);
                            !app.tab_state.restored_tabs.contains(&t.id)
                                && (t.session_id == req.repo_id
                                    || app.tab_state.workspaces.repo_id_for_origin_and_path_with(
                                        &t.origin,
                                        &t.root_repo_path,
                                        |p| {
                                            if t.origin.is_local() {
                                                app.host.normalize_path(p)
                                            } else {
                                                githunk_platform::normalize_lexical_path(p)
                                            }
                                        },
                                    ) == Some(req.repo_id.as_str()))
                        })
                        .collect();

                    for tab in matching_tabs {
                        if promoted_to_manual {
                            let mut keep_messages = false;
                            tab.update(cx, |t, cx| {
                                t.refreshing = false;
                                t.manual_refreshing = false;
                                t.busy = None;
                                if let Some(err) = &fetch_err {
                                    t.error = Some(err.clone());
                                    keep_messages = true;
                                }
                                cx.notify();
                            });
                            if tab.read(cx).repo_files_loaded()
                                && !tab.read(cx).repo_files_loading()
                            {
                                app.load_repo_files(tab.clone(), cx);
                            }
                            app.refresh_tab_after_promoted_manual_fetch(tab, keep_messages, cx);
                        } else if matches!(fetch_result, Some(Ok(()))) {
                            let idle = {
                                let t = tab.read(cx);
                                t.snapshot.is_some()
                                    && !t.loading
                                    && !t.refreshing
                                    && t.busy.is_none()
                            };
                            if idle {
                                app.refresh_tab_after_auto_fetch(tab, cx);
                            }
                        }
                    }

                    let is_hub_active = app
                        .active_app_tab()
                        .is_some_and(|tab| tab.id == AppTabId::Hub);
                    let is_active_repo = app.active_tab().is_some_and(|tab| {
                        let t = tab.read(cx);
                        t.session_id == req.repo_id
                            || app.tab_state.workspaces.repo_id_for_origin_and_path_with(
                                &t.origin,
                                &t.root_repo_path,
                                |p| {
                                    if t.origin.is_local() {
                                        app.host.normalize_path(p)
                                    } else {
                                        githunk_platform::normalize_lexical_path(p)
                                    }
                                },
                            ) == Some(req.repo_id.as_str())
                    });
                    app.pump_background_fetch_queue(cx);
                    if is_hub_active || is_active_repo || promoted_to_manual {
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    /// Triggered by the Hub top-right Refresh button: enqueues all Hub root
    /// repositories into the sliding-window background fetch queue (max
    /// concurrency = 3, `HubBatch` priority ahead of `Auto`). Clicking again
    /// while a Hub batch is in progress cancels all queued (Pending) tasks.
    pub fn refresh_hub_repositories_with_fetch(&mut self, cx: &mut Context<Self>) {
        if self.sync_registry.is_any_hub_batch_syncing() {
            let cancelled = self.sync_registry.cancel_pending_hub_batch();
            if !cancelled.is_empty() {
                app_log::info(
                    "git",
                    "hub-fetch-batch-cancel",
                    format!("cancelled {} pending repositories", cancelled.len()),
                );
                for req in cancelled {
                    if matches!(
                        self.tab_state.hub_repo_statuses.get(&req.repo_path),
                        Some((ui::HubRepoBadgeState::Loading, _))
                    ) {
                        self.tab_state.hub_repo_statuses.remove(&req.repo_path);
                    }
                }
                cx.notify();
            }
            return;
        }

        if self.tab_state.hub_status_scan_task.is_some() {
            self.tab_state.hub_status_scan_task = None;
        }

        let all_paths = self
            .tab_state
            .workspaces
            .hub_display_order_repository_paths();
        let active_set: HashSet<PathBuf> = all_paths.iter().cloned().collect();
        self.tab_state
            .hub_repo_statuses
            .retain(|path, _| active_set.contains(path));

        if all_paths.is_empty() {
            return;
        }

        self.tab_state.hub_status_scan_generation =
            self.tab_state.hub_status_scan_generation.wrapping_add(1);
        let generation = self.tab_state.hub_status_scan_generation;
        let now = Instant::now();

        for path in all_paths {
            let host = &self.host;
            let repo_id = self
                .tab_state
                .workspaces
                .ensure_repository_with(&path, |p| host.normalize_path(p));
            let outcome = self.sync_registry.enqueue_background(
                repo_id,
                path.clone(),
                None,
                sync_registry::SyncTrigger::HubBatch,
                Some(generation),
            );
            if matches!(
                outcome,
                sync_registry::EnqueueOutcome::Queued
                    | sync_registry::EnqueueOutcome::UpgradedPending
            ) {
                self.tab_state
                    .hub_repo_statuses
                    .insert(path, (ui::HubRepoBadgeState::Loading, now));
            }
        }
        self.pump_background_fetch_queue(cx);
        cx.notify();
    }

    pub fn ensure_hub_repo_statuses(&mut self, force: bool, cx: &mut Context<Self>) {
        if !force && self.sync_registry.is_any_hub_batch_syncing() {
            return;
        }
        const HUB_STATUS_TTL: Duration = Duration::from_secs(15);
        const HUB_STATUS_SCAN_CONCURRENCY: usize = 2;
        const HUB_STATUS_INITIAL_DELAY: Duration = Duration::from_millis(200);

        let all_paths = self
            .tab_state
            .workspaces
            .hub_display_order_repository_paths();
        let active_set: HashSet<PathBuf> = all_paths.iter().cloned().collect();
        self.tab_state
            .hub_repo_statuses
            .retain(|path, _| active_set.contains(path));

        let target_paths = if force {
            all_paths
        } else {
            self.tab_state.workspaces.visible_hub_repository_paths()
        };

        let now = Instant::now();
        let default_origin = self.default_origin();
        let mut to_scan = Vec::new();
        for path in target_paths {
            let needs_scan = match self.tab_state.hub_repo_statuses.get(&path) {
                None => true,
                Some((ui::HubRepoBadgeState::Loading, _)) => force,
                Some((ui::HubRepoBadgeState::Loaded(_), updated_at)) => {
                    force || now.saturating_duration_since(*updated_at) >= HUB_STATUS_TTL
                }
            };
            if needs_scan {
                let origin = self
                    .tab_state
                    .workspaces
                    .repo_id_for_path_with(&path, |p| self.host.normalize_path(p))
                    .and_then(|id| self.tab_state.workspaces.repo_entry(id))
                    .map(|entry| entry.origin.clone())
                    .unwrap_or_else(|| default_origin.clone());
                if let Some(bundle) = self.bundle_for_origin(&origin) {
                    to_scan.push((path, bundle));
                }
            }
        }

        if to_scan.is_empty() {
            return;
        }

        if force {
            self.tab_state.hub_status_scan_generation =
                self.tab_state.hub_status_scan_generation.wrapping_add(1);
        }
        let generation = self.tab_state.hub_status_scan_generation;

        for (path, _) in &to_scan {
            self.tab_state
                .hub_repo_statuses
                .insert(path.clone(), (ui::HubRepoBadgeState::Loading, now));
        }
        if force {
            cx.notify();
        }

        let initial_delay = (!force && !cfg!(any(test, feature = "test-support")))
            .then_some(HUB_STATUS_INITIAL_DELAY);
        self.tab_state.hub_status_scan_task = Some(cx.spawn(async move |this, cx| {
            if let Some(delay) = initial_delay {
                cx.background_executor().timer(delay).await;
            }
            for chunk in to_scan.chunks(HUB_STATUS_SCAN_CONCURRENCY) {
                let futures = chunk.iter().cloned().map(|(path, bundle)| async move {
                    let status = bundle
                        .read
                        .inspect_repo_badge_status(path.clone())
                        .await
                        .ok();
                    (path, status)
                });
                let results = futures::future::join_all(futures).await;
                let completed_at = Instant::now();
                let keep_going = this
                    .update(cx, |app, cx| {
                        if app.tab_state.hub_status_scan_generation != generation {
                            return false;
                        }
                        for (path, status) in results {
                            if let Some(status) = status {
                                app.tab_state.hub_repo_statuses.insert(
                                    path,
                                    (ui::HubRepoBadgeState::Loaded(status), completed_at),
                                );
                            } else {
                                app.tab_state.hub_repo_statuses.remove(&path);
                            }
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    return;
                }
            }
            let _ = this.update(cx, |app, cx| {
                if app.tab_state.hub_status_scan_generation == generation {
                    app.tab_state.hub_status_scan_task = None;
                    cx.notify();
                }
            });
        }));
    }

    pub fn batch_pull_workspace(
        &mut self,
        workspace_id: &str,
        strategy: githunk_git_types::BatchPullStrategy,
        cx: &mut Context<Self>,
    ) {
        const BATCH_PULL_CONCURRENCY: usize = 3;

        if self
            .tab_state
            .hub_batch_pull_tasks
            .contains_key(workspace_id)
        {
            return;
        }
        let Some(repos) = self
            .tab_state
            .workspaces
            .get(workspace_id)
            .map(|ws| self.tab_state.workspaces.workspace_repo_paths(ws))
        else {
            return;
        };
        let default_origin = self.default_origin();
        let pull_targets: Vec<(PathBuf, std::rc::Rc<githunk_backend::RepoServiceBundle>)> = repos
            .into_iter()
            .filter_map(|path| {
                let origin = self
                    .tab_state
                    .workspaces
                    .repo_id_for_path_with(&path, |p| self.host.normalize_path(p))
                    .and_then(|id| self.tab_state.workspaces.repo_entry(id))
                    .map(|entry| entry.origin.clone())
                    .unwrap_or_else(|| default_origin.clone());
                self.bundle_for_origin(&origin).map(|bundle| (path, bundle))
            })
            .collect();
        if pull_targets.is_empty() {
            return;
        }

        for (path, _) in &pull_targets {
            self.tab_state
                .hub_batch_pull_states
                .insert(path.clone(), ui::HubBatchPullState::Queued);
        }
        cx.notify();

        let ws_id = workspace_id.to_owned();
        let ws_id_for_task = ws_id.clone();

        let task = cx.spawn(async move |this, cx| {
            for chunk in pull_targets.chunks(BATCH_PULL_CONCURRENCY) {
                let chunk_targets: Vec<(PathBuf, std::rc::Rc<githunk_backend::RepoServiceBundle>)> =
                    chunk.to_vec();
                let _ = this.update(cx, |app, cx| {
                    for (path, _) in &chunk_targets {
                        app.tab_state
                            .hub_batch_pull_states
                            .insert(path.clone(), ui::HubBatchPullState::Pulling);
                    }
                    cx.notify();
                });

                let futures = chunk_targets.into_iter().map(|(path, bundle)| async move {
                    let res = bundle
                        .write
                        .batch_pull_repository(path.clone(), strategy)
                        .await
                        .ok();
                    (path, res)
                });
                let results = futures::future::join_all(futures).await;
                let completed_at = Instant::now();
                let _ = this.update(cx, |app, cx| {
                    for (path, res) in results {
                        if let Some((outcome, badge_status)) = res {
                            app.tab_state
                                .hub_batch_pull_states
                                .insert(path.clone(), ui::HubBatchPullState::Done(outcome));
                            app.tab_state.hub_repo_statuses.insert(
                                path,
                                (ui::HubRepoBadgeState::Loaded(badge_status), completed_at),
                            );
                        }
                    }
                    cx.notify();
                });
            }
            let _ = this.update(cx, |app, cx| {
                app.tab_state.hub_batch_pull_tasks.remove(&ws_id_for_task);
                cx.notify();
            });
        });

        self.tab_state.hub_batch_pull_tasks.insert(ws_id, task);
    }

    pub fn toggle_workspace_home_collapsed(&mut self, workspace_id: &str, cx: &mut Context<Self>) {
        if self
            .tab_state
            .workspaces
            .toggle_home_collapsed(workspace_id)
        {
            self.save_workspaces(cx);
            let expanded = self
                .tab_state
                .workspaces
                .get(workspace_id)
                .is_some_and(|ws| !ws.collapsed_in_home);
            if expanded {
                self.ensure_hub_repo_statuses(false, cx);
            }
            cx.notify();
        }
    }

    pub fn toggle_workspace_tabbar_collapsed(
        &mut self,
        workspace_id: &str,
        cx: &mut Context<Self>,
    ) {
        if self
            .tab_state
            .workspaces
            .toggle_tabbar_collapsed(workspace_id)
        {
            self.save_workspaces(cx);
            cx.notify();
        }
    }

    pub fn set_workspace_tabbar_collapsed(
        &mut self,
        workspace_id: &str,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) {
        if self
            .tab_state
            .workspaces
            .set_tabbar_collapsed(workspace_id, collapsed)
        {
            self.save_workspaces(cx);
            cx.notify();
        }
    }

    /// Jumps to the previous (`direction < 0`) or next (`direction > 0`)
    /// workspace group in the tab bar's visual display order, expanding the
    /// target group if collapsed and activating its first open tab.
    pub fn switch_workspace_group(&mut self, direction: isize, cx: &mut Context<Self>) {
        if direction == 0 {
            return;
        }
        let repo_tabs: Vec<(usize, Option<String>)> = self
            .tab_state
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(idx, tab)| {
                let repo = tab.repository.as_ref()?.read(cx);
                let ws_id = self
                    .tab_state
                    .workspaces
                    .workspace_for_repo_id(&repo.session_id)
                    .map(|ws| ws.id.clone());
                Some((idx, ws_id))
            })
            .collect();

        // Build groups in the exact same order as `titlebar.rs`:
        // configured workspaces with open tabs, followed by ungrouped tabs (if any).
        let mut groups: Vec<(Option<String>, Vec<usize>)> = Vec::new();
        for ws in self.tab_state.workspaces.workspaces() {
            let member_indices: Vec<usize> = repo_tabs
                .iter()
                .filter_map(|(idx, ws_id)| {
                    (ws_id.as_deref() == Some(ws.id.as_str())).then_some(*idx)
                })
                .collect();
            if !member_indices.is_empty() {
                groups.push((Some(ws.id.clone()), member_indices));
            }
        }
        let ungrouped: Vec<usize> = repo_tabs
            .iter()
            .filter_map(|(idx, ws_id)| ws_id.is_none().then_some(*idx))
            .collect();
        if !ungrouped.is_empty() {
            groups.push((None, ungrouped));
        }

        if groups.len() < 2 {
            return;
        }

        let current_group_idx = self.tab_state.active_tab.and_then(|active_idx| {
            groups
                .iter()
                .position(|(_, indices)| indices.contains(&active_idx))
        });

        let target_group_idx = match current_group_idx {
            Some(idx) => {
                let len = groups.len() as isize;
                ((idx as isize + direction).rem_euclid(len)) as usize
            }
            None if direction > 0 => 0,
            None => groups.len() - 1,
        };

        let (target_ws_id, target_indices) = &groups[target_group_idx];
        let Some(&first_tab_idx) = target_indices.first() else {
            return;
        };
        if let Some(ws_id) = target_ws_id {
            self.set_workspace_tabbar_collapsed(ws_id, false, cx);
        }
        self.activate_app_tab(first_tab_idx, cx);
    }

    pub fn open_workspace_repositories(&mut self, workspace_id: &str, cx: &mut Context<Self>) {
        let default_origin = self.default_origin();
        let Some(repos): Option<Vec<(githunk_git_types::RepoOrigin, PathBuf)>> = self
            .tab_state
            .workspaces
            .get(workspace_id)
            .map(|ws| {
                ws.repositories
                    .iter()
                    .filter_map(|id| {
                        self.tab_state.workspaces.repo_entry(id).map(|entry| {
                            let origin = if entry.origin.is_local() && !default_origin.is_local() {
                                default_origin.clone()
                            } else {
                                entry.origin.clone()
                            };
                            (origin, entry.path.clone())
                        })
                    })
                    .collect()
            })
        else {
            return;
        };
        for (index, (origin, repo)) in repos.into_iter().enumerate() {
            if index == 0 {
                self.open_repository_for_origin(origin, repo, true, cx);
            } else {
                self.open_repository_lazy_for_origin(origin, repo, cx);
            }
        }
        self.sync_recent_repositories(cx);
        self.sync_remote_connection_badge(cx);
        cx.notify();
    }

    pub fn close_workspace_tabs(&mut self, workspace_id: &str, cx: &mut Context<Self>) {
        let indices: Vec<usize> = self
            .tab_state
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(idx, tab)| {
                let repo = tab.repository.as_ref()?.read(cx);
                self.tab_state
                    .workspaces
                    .workspace_for_repo_id(&repo.session_id)
                    .is_some_and(|ws| ws.id == workspace_id)
                    .then_some(idx)
            })
            .rev()
            .collect();
        for idx in indices {
            self.close_tab(idx, cx);
        }
    }

    pub fn toggle_tab_bar_display_mode(&mut self, cx: &mut Context<Self>) {
        self.settings_form.settings.tab_bar_display_mode =
            match self.settings_form.settings.tab_bar_display_mode {
                TabBarDisplayMode::WorkspaceGroups => TabBarDisplayMode::Flat,
                TabBarDisplayMode::Flat => TabBarDisplayMode::WorkspaceGroups,
            };
        self.save_settings();
        cx.notify();
    }

    pub fn open_path_in_app(&mut self, target: &Path, app_id: &'static str) {
        app_log::info("app", "open-in", format!("{app_id} {}", target.display()));
        if let Err(error) = self.host.open_in_external_app(Some(app_id), target) {
            log::warn!("Could not open {} in {app_id}: {error}", target.display());
            app_log::warn(
                "app",
                "open-in-failed",
                format!("{app_id} {}: {error}", target.display()),
            );
        }
    }

    pub fn select_and_open_path_in_app(
        &mut self,
        target: &Path,
        app_id: &'static str,
        cx: &mut Context<Self>,
    ) {
        if self.settings_form.settings.open_in_app.as_deref() != Some(app_id) {
            self.settings_form.settings.open_in_app = Some(app_id.to_owned());
            self.save_settings();
            cx.notify();
        }
        self.open_path_in_app(target, app_id);
    }

    pub fn select_and_open_repo_relative_path_in_app(
        &mut self,
        relative: &Path,
        app_id: &'static str,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let worktree = tab.read(cx).active_worktree.clone();
        let target = if relative.is_absolute() {
            relative.to_path_buf()
        } else {
            worktree.join(relative)
        };
        self.select_and_open_path_in_app(&target, app_id, cx);
    }

    pub fn append_open_with_menu_for_path(
        app_weak: WeakEntity<AppShell>,
        menu: gpui_kit::component::menu::PopupMenu,
        target: PathBuf,
        is_repo_relative: bool,
        window: &mut Window,
        cx: &mut Context<gpui_kit::component::menu::PopupMenu>,
    ) -> gpui_kit::component::menu::PopupMenu {
        let snapshot = app_weak
            .upgrade()
            .map(|app| {
                let app_ref = app.read(cx);
                app_ref.host.external_apps_snapshot(
                    app_ref.settings_form.settings.open_in_app.as_deref(),
                    false,
                )
            })
            .unwrap_or_default();
        githunk_ui::ui::external_apps::append_open_with_menu_items(
            menu,
            &snapshot,
            window,
            cx,
            std::rc::Rc::new(move |app_id, _, cx| {
                app_weak
                    .update(cx, |app, cx| {
                        if is_repo_relative {
                            app.select_and_open_repo_relative_path_in_app(&target, app_id, cx);
                        } else {
                            app.select_and_open_path_in_app(&target, app_id, cx);
                        }
                    })
                    .ok();
            }),
        )
    }

    pub fn open_active_repo_in_app(&mut self, app_id: &'static str, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let worktree = tab.read(cx).active_worktree.clone();
        self.open_path_in_app(&worktree, app_id);
    }

    pub fn select_and_open_in_app(&mut self, app_id: &'static str, cx: &mut Context<Self>) {
        if self.settings_form.settings.open_in_app.as_deref() != Some(app_id) {
            self.settings_form.settings.open_in_app = Some(app_id.to_owned());
            self.save_settings();
            cx.notify();
        }
        self.open_active_repo_in_app(app_id, cx);
    }

    /// Starts the session: brings back the repositories from the last run (or
    /// the welcome page when there are none) and warms up external app icons and
    /// login shell environment via the platform callbacks.
    pub fn start_session(&mut self, cx: &mut Context<Self>) {
        let icon_app = cx.weak_entity();
        let host = Arc::clone(&self.host);
        cx.spawn(async move |_, cx| {
            let should_notify = cx
                .background_executor()
                .spawn(async move { host.warm_external_apps_cache() })
                .await;
            if should_notify {
                icon_app.update(cx, |_, cx| cx.notify()).ok();
            }
        })
        .detach();
        if let Some(warmup) = self.platform_callbacks.on_warmup_environment.clone() {
            let app_weak = cx.weak_entity();
            let on_ready: std::rc::Rc<dyn Fn(&mut App)> = std::rc::Rc::new(move |cx| {
                let app_weak = app_weak.clone();
                // Defer so hosts that invoke `on_ready` synchronously during
                // `start_session` never re-entrantly lease `AppShell`.
                cx.defer(move |cx| {
                    let _ = app_weak.update(cx, |app, cx| {
                        app.sync_activity_host_state(cx);
                        cx.notify();
                    });
                });
            });
            warmup(on_ready, cx);
        }
        self.finish_startup(cx);
    }

    pub fn open_remote_ssh_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let connected_ssh_origins: Vec<githunk_git_types::RepoOrigin> = self
            .services
            .router
            .connected_origins()
            .into_iter()
            .filter(|origin| origin.is_ssh())
            .collect();

        let destination_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("remote_ssh.destination_placeholder").to_string())
        });
        let path_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("remote_ssh.path_placeholder").to_string())
        });
        let port_input = cx.new(|cx| InputState::new(window, cx).placeholder("22"));
        let socket_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("remote_ssh.socket_placeholder").to_string())
        });
        let identity_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("remote_ssh.identity_placeholder").to_string())
        });
        let alias_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("remote_ssh.alias_placeholder").to_string())
        });
        let save_to_config_state: Entity<bool> = cx.new(|_| false);
        let show_advanced_state: Entity<bool> = cx.new(|_| false);
        let connecting_state: Entity<bool> = cx.new(|_| false);
        let error_state: Entity<Option<String>> = cx.new(|_| None);

        #[cfg(not(target_family = "wasm"))]
        let ssh_config_hosts_state: Entity<Option<Vec<githunk_remote_client::SshConfigHost>>> =
            cx.new(|_| None);
        #[cfg(not(target_family = "wasm"))]
        {
            let hosts_entity = ssh_config_hosts_state.clone();
            window
                .spawn(cx, async move |cx| {
                    let hosts = cx
                        .background_executor()
                        .spawn(async { githunk_remote_client::load_ssh_config_hosts() })
                        .await;
                    let _ = cx.update(|window, cx| {
                        hosts_entity.update(cx, |slot, cx| {
                            *slot = Some(hosts);
                            cx.notify();
                        });
                        window.refresh();
                    });
                })
                .detach();
        }

        destination_input.update(cx, |state, cx| state.focus(window, cx));

        let app_weak = cx.weak_entity();
        let router = std::rc::Rc::clone(&self.services.router);

        window.open_dialog(cx, move |dialog, _, cx| {
            use gpui_kit::assets::IconName;
            use gpui_kit::base::StyledExt as _;
            use gpui_kit::component::checkbox::Checkbox;
            use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
            use gpui_kit::component::input::Input;
            use gpui_kit::component::Icon;
            use gpui_kit::component::{Disableable, Sizable, h_flex, v_flex};

            let colors = cx.theme().colors;
            let dest_input = destination_input.clone();
            let repo_path_input = path_input.clone();
            let ssh_port_input = port_input.clone();
            let ssh_socket_input = socket_input.clone();
            let ssh_identity_input = identity_input.clone();
            let ssh_alias_input = alias_input.clone();
            let save_to_config = *save_to_config_state.read(cx);
            let show_advanced = *show_advanced_state.read(cx);
            let is_connecting = *connecting_state.read(cx);
            let error_msg = error_state.read(cx).clone();

            let app_weak_for_ok = app_weak.clone();
            let router_for_ok = std::rc::Rc::clone(&router);
            let dest_for_ok = destination_input.clone();
            let path_for_ok = path_input.clone();
            let port_for_ok = port_input.clone();
            let socket_for_ok = socket_input.clone();
            let identity_for_ok = identity_input.clone();
            let alias_for_ok = alias_input.clone();
            let save_for_ok = save_to_config_state.clone();
            let show_advanced_for_ok = show_advanced_state.clone();
            let connecting_for_ok = connecting_state.clone();
            let err_for_ok = error_state.clone();

            let toggle_save = save_to_config_state.clone();
            let toggle_advanced = show_advanced_state.clone();

            let footer = DialogFooter::new()
                .child(DialogClose::new().trigger(|button| {
                    button
                        .label(t!("common.cancel").to_string())
                        .disabled(is_connecting)
                }))
                .child(
                    DialogAction::new().child(
                        Button::new("remote-ssh-connect")
                            .primary()
                            .disabled(is_connecting)
                            .label(if is_connecting {
                                t!("remote_ssh.connecting_action").to_string()
                            } else {
                                t!("remote_ssh.connect_action").to_string()
                            })
                            .on_click(move |_, window, cx| {
                                if *connecting_for_ok.read(cx) {
                                    return;
                                }
                                let destination = dest_for_ok.read(cx).value().trim().to_owned();
                                let remote_path = path_for_ok.read(cx).value().trim().to_owned();
                                if destination.is_empty() || remote_path.is_empty() {
                                    let msg = t!("remote_ssh.validation_error").to_string();
                                    err_for_ok.update(cx, |err, cx| {
                                        *err = Some(msg);
                                        cx.notify();
                                    });
                                    window.refresh();
                                    return;
                                }
                                let port_text = port_for_ok.read(cx).value().trim().to_owned();
                                let port = if port_text.is_empty() {
                                    None
                                } else {
                                    match port_text.parse::<u16>().ok().filter(|&p| p > 0) {
                                        Some(port) => Some(port),
                                        None => {
                                            let msg = t!("remote_ssh.invalid_port").to_string();
                                            show_advanced_for_ok.update(cx, |open, cx| {
                                                *open = true;
                                                cx.notify();
                                            });
                                            err_for_ok.update(cx, |err, cx| {
                                                *err = Some(msg);
                                                cx.notify();
                                            });
                                            window.refresh();
                                            return;
                                        }
                                    }
                                };
                                let socket_text = socket_for_ok.read(cx).value().trim().to_owned();
                                let remote_socket =
                                    (!socket_text.is_empty()).then_some(socket_text);
                                let identity_text =
                                    identity_for_ok.read(cx).value().trim().to_owned();
                                let identity_file = (!identity_text.is_empty())
                                    .then(|| PathBuf::from(identity_text));

                                let should_save_config = *save_for_ok.read(cx);
                                let alias_text = alias_for_ok.read(cx).value().trim().to_owned();
                                if should_save_config && alias_text.is_empty() {
                                    let msg = t!("remote_ssh.alias_required").to_string();
                                    err_for_ok.update(cx, |err, cx| {
                                        *err = Some(msg);
                                        cx.notify();
                                    });
                                    window.refresh();
                                    return;
                                }

                                let origin = githunk_git_types::RepoOrigin::RemoteSsh {
                                    destination: destination.clone(),
                                    port,
                                    remote_binary: None,
                                    remote_socket,
                                    identity_file: identity_file.clone(),
                                };

                                connecting_for_ok.update(cx, |busy, cx| {
                                    *busy = true;
                                    cx.notify();
                                });
                                err_for_ok.update(cx, |err, cx| {
                                    *err = None;
                                    cx.notify();
                                });
                                window.refresh();

                                let router = std::rc::Rc::clone(&router_for_ok);
                                let app_weak = app_weak_for_ok.clone();
                                let connecting_done = connecting_for_ok.clone();
                                let err_done = err_for_ok.clone();

                                window
                                    .spawn(cx, async move |cx| {
                                        let connect_res = router.connect(origin.clone()).await;
                                        let _ = cx.update(|window, cx| match connect_res {
                                            Ok(_) => {
                                                #[cfg(not(target_family = "wasm"))]
                                                if should_save_config {
                                                    let (user, host_name) =
                                                        match destination.split_once('@') {
                                                            Some((u, h)) => (
                                                                Some(u.to_owned()),
                                                                Some(h.to_owned()),
                                                            ),
                                                            None => (None, Some(destination.clone())),
                                                        };
                                                    let entry =
                                                        githunk_remote_client::SshConfigHost {
                                                            alias: alias_text.clone(),
                                                            host_name,
                                                            user,
                                                            port,
                                                            identity_file: identity_file.clone(),
                                                            proxy_jump: None,
                                                            source_file: None,
                                                        };
                                                    if let Err(err) =
                                                        githunk_remote_client::append_ssh_config_host(
                                                            &entry,
                                                        )
                                                    {
                                                        app_log::warn(
                                                            "remote-ssh",
                                                            "save-ssh-config-failed",
                                                            err.to_string(),
                                                        );
                                                    }
                                                }
                                                connecting_done.update(cx, |busy, cx| {
                                                    *busy = false;
                                                    cx.notify();
                                                });
                                                app_weak
                                                    .update(cx, |app, cx| {
                                                        app.open_folder_for_origin(
                                                            origin,
                                                            PathBuf::from(remote_path),
                                                            cx,
                                                        );
                                                        app.sync_remote_connection_badge(cx);
                                                    })
                                                    .ok();
                                                window.close_dialog(cx);
                                            }
                                            Err(err) => {
                                                let msg = err.to_string();
                                                connecting_done.update(cx, |busy, cx| {
                                                    *busy = false;
                                                    cx.notify();
                                                });
                                                err_done.update(cx, |slot, cx| {
                                                    *slot = Some(msg);
                                                    cx.notify();
                                                });
                                                app_weak
                                                    .update(cx, |app, cx| {
                                                        app.sync_remote_connection_badge(cx);
                                                        cx.notify();
                                                    })
                                                    .ok();
                                                window.refresh();
                                            }
                                        });
                                    })
                                    .detach();
                            }),
                    ),
                );

            let connected_section = (!connected_ssh_origins.is_empty()).then(|| {
                let mut chips = h_flex().flex_wrap().gap_1p5();
                for (idx, origin) in connected_ssh_origins.iter().enumerate() {
                    let githunk_git_types::RepoOrigin::RemoteSsh {
                        destination,
                        port,
                        remote_socket,
                        identity_file,
                        ..
                    } = origin
                    else {
                        continue;
                    };
                    let label = origin
                        .short_badge_label()
                        .unwrap_or_else(|| destination.clone());
                    let dest_val = destination.clone();
                    let port_val = port.map(|p| p.to_string()).unwrap_or_default();
                    let sock_val = remote_socket.clone().unwrap_or_default();
                    let id_val = identity_file
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default();
                    let d_in = destination_input.clone();
                    let p_in = port_input.clone();
                    let s_in = socket_input.clone();
                    let i_in = identity_input.clone();
                    let path_in = path_input.clone();
                    chips = chips.child(
                        Button::new(SharedString::from(format!("ssh-connected-chip:{idx}")))
                            .xsmall()
                            .outline()
                            .disabled(is_connecting)
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(div().size(px(6.0)).rounded_full().bg(colors.success))
                                    .child(label),
                            )
                            .on_click(move |_, window, cx| {
                                d_in.update(cx, |s, cx| s.set_value(dest_val.clone(), window, cx));
                                p_in.update(cx, |s, cx| s.set_value(port_val.clone(), window, cx));
                                s_in.update(cx, |s, cx| s.set_value(sock_val.clone(), window, cx));
                                i_in.update(cx, |s, cx| s.set_value(id_val.clone(), window, cx));
                                path_in.update(cx, |s, cx| s.focus(window, cx));
                            }),
                    );
                }
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(colors.muted_foreground)
                            .child(t!("remote_ssh.connected_hosts_label").to_string()),
                    )
                    .child(chips)
            });

            #[cfg(not(target_family = "wasm"))]
            let ssh_config_section = {
                let loaded_hosts = ssh_config_hosts_state.read(cx).clone();
                let content: gpui_kit::AnyElement = match loaded_hosts {
                    None => div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(t!("remote_ssh.ssh_config_loading").to_string())
                        .into_any_element(),
                    Some(hosts) if hosts.is_empty() => div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(t!("remote_ssh.ssh_config_empty").to_string())
                        .into_any_element(),
                    Some(hosts) => {
                        let mut chips = h_flex().flex_wrap().gap_1p5();
                        for (idx, host) in hosts.into_iter().take(16).enumerate() {
                            let alias = host.alias.clone();
                            let subtitle = host.display_subtitle();
                            let label = match subtitle {
                                Some(sub) => format!("{alias} ({sub})"),
                                None => alias.clone(),
                            };
                            let d_in = destination_input.clone();
                            let p_in = port_input.clone();
                            let i_in = identity_input.clone();
                            let path_in = path_input.clone();
                            chips = chips.child(
                                Button::new(SharedString::from(format!("ssh-config-host:{idx}")))
                                    .xsmall()
                                    .outline()
                                    .disabled(is_connecting)
                                    .icon(Icon::new(IconName::Globe))
                                    .label(label)
                                    .on_click(move |_, window, cx| {
                                        d_in.update(cx, |s, cx| {
                                            s.set_value(alias.clone(), window, cx)
                                        });
                                        // Clear explicit port/identity so OpenSSH resolves
                                        // the Host block directly from ~/.ssh/config.
                                        p_in.update(cx, |s, cx| s.set_value("", window, cx));
                                        i_in.update(cx, |s, cx| s.set_value("", window, cx));
                                        path_in.update(cx, |s, cx| s.focus(window, cx));
                                    }),
                            );
                        }
                        chips.into_any_element()
                    }
                };
                Some(
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(colors.muted_foreground)
                                .child(t!("remote_ssh.ssh_config_label").to_string()),
                        )
                        .child(content),
                )
            };
            #[cfg(target_family = "wasm")]
            let ssh_config_section: Option<gpui_kit::Div> = None;

            dialog
                .title(t!("remote_ssh.dialog_title").to_string())
                .w(px(520.0))
                .child(
                    v_flex()
                        .gap_3()
                        .when_some(connected_section, |col, sec| col.child(sec))
                        .when_some(ssh_config_section, |col, sec| col.child(sec))
                        .child(
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(t!("remote_ssh.destination_label").to_string()),
                                )
                                .child(Input::new(&dest_input)),
                        )
                        .child(
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(t!("remote_ssh.path_label").to_string()),
                                )
                                .child(Input::new(&repo_path_input)),
                        )
                        .when(!cfg!(target_family = "wasm"), |col| {
                            col.child(
                                v_flex()
                                    .gap_1p5()
                                    .child(
                                        Checkbox::new("remote-ssh-save-config")
                                            .checked(save_to_config)
                                            .label(t!("remote_ssh.save_to_config").to_string())
                                            .on_click(move |checked, window, cx| {
                                                toggle_save.update(cx, |slot, cx| {
                                                    *slot = *checked;
                                                    cx.notify();
                                                });
                                                window.refresh();
                                            }),
                                    )
                                    .when(save_to_config, |inner| {
                                        inner.child(
                                            v_flex()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(colors.muted_foreground)
                                                        .child(
                                                            t!("remote_ssh.alias_label")
                                                                .to_string(),
                                                        ),
                                                )
                                                .child(Input::new(&ssh_alias_input)),
                                        )
                                    }),
                            )
                        })
                        .child(
                            h_flex()
                                .id("remote-ssh-advanced-toggle")
                                .items_center()
                                .gap_1()
                                .pt_1()
                                .cursor_pointer()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .hover(|s| s.text_color(colors.foreground))
                                .on_click(move |_, window, cx| {
                                    toggle_advanced.update(cx, |open, cx| {
                                        *open = !*open;
                                        cx.notify();
                                    });
                                    window.refresh();
                                })
                                .child(
                                    Icon::new(if show_advanced {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronRight
                                    })
                                    .size(px(12.0)),
                                )
                                .child(t!("remote_ssh.advanced_options").to_string()),
                        )
                        .when(show_advanced, |col| {
                            col.child(
                                v_flex()
                                    .gap_2p5()
                                    .pl_3()
                                    .border_l_1()
                                    .border_color(colors.border.opacity(0.6))
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .child(
                                                v_flex()
                                                    .w(px(120.0))
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(colors.muted_foreground)
                                                            .child(
                                                                t!("remote_ssh.port_label")
                                                                    .to_string(),
                                                            ),
                                                    )
                                                    .child(Input::new(&ssh_port_input)),
                                            )
                                            .child(
                                                v_flex()
                                                    .flex_1()
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(colors.muted_foreground)
                                                            .child(
                                                                t!("remote_ssh.socket_label")
                                                                    .to_string(),
                                                            ),
                                                    )
                                                    .child(Input::new(&ssh_socket_input)),
                                            ),
                                    )
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(colors.muted_foreground)
                                                    .child(
                                                        t!("remote_ssh.identity_label").to_string(),
                                                    ),
                                            )
                                            .child(Input::new(&ssh_identity_input)),
                                    ),
                            )
                        })
                        .when_some(error_msg, |col, msg| {
                            col.child(
                                v_flex()
                                    .gap_1()
                                    .p_2()
                                    .rounded_md()
                                    .bg(colors.danger.opacity(0.08))
                                    .border_1()
                                    .border_color(colors.danger.opacity(0.35))
                                    .child(div().text_xs().text_color(colors.danger).child(msg))
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(colors.muted_foreground)
                                            .child(t!("remote_ssh.connect_hint").to_string()),
                                    ),
                            )
                        }),
                )
                .footer(footer)
        });
    }

    pub fn finish_startup(&mut self, cx: &mut Context<Self>) {
        if self.has_recent_repositories() {
            self.restore_repositories(cx);
        } else {
            self.show_initial_hub(cx);
        }
        self.schedule_startup_pet_activity_summary_refresh(cx);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn push_test_repository_tab(
        &mut self,
        id: u64,
        tab: Entity<RepoTab>,
        cx: &mut Context<Self>,
    ) {
        let (preferred_id, origin, root_path) = {
            let state = tab.read(cx);
            (
                state.session_id.clone(),
                state.origin.clone(),
                self.persisted_tab_path_for(state),
            )
        };
        let host = Arc::clone(&self.host);
        let canonical_id = self.tab_state.workspaces.record_repository_with_origin(
            origin.clone(),
            &root_path,
            Some(&preferred_id),
            |p| {
                if origin.is_local() {
                    host.normalize_path(p)
                } else {
                    githunk_platform::normalize_lexical_path(p)
                }
            },
        );
        tab.update(cx, |tab, _| {
            tab.set_session_id(canonical_id);
            tab.mark_session_confirmed();
        });
        self.tab_state.tabs.push(AppTab::repository(id, tab));
    }
}

/// Computes the horizontal scroll offset delta for edge auto-scrolling a
/// horizontally scrollable tab bar while dragging a tab near (or past) its
/// left or right viewport edges.
pub fn horizontal_drag_scroll_delta(
    cursor_x: f32,
    viewport_left: f32,
    viewport_width: f32,
    content_width: f32,
) -> f32 {
    if content_width <= viewport_width || viewport_width <= 0.0 {
        return 0.0;
    }
    let edge_zone = (viewport_width * 0.15).clamp(24.0, 44.0);
    let left_edge = viewport_left + edge_zone;
    let right_edge = viewport_left + viewport_width - edge_zone;
    if cursor_x < left_edge {
        let depth = (left_edge - cursor_x).max(0.0);
        let ratio = (depth / edge_zone).clamp(0.15, 2.5);
        14.0 * ratio
    } else if cursor_x > right_edge {
        let depth = (cursor_x - right_edge).max(0.0);
        let ratio = (depth / edge_zone).clamp(0.15, 2.5);
        -14.0 * ratio
    } else {
        0.0
    }
}

/// Advances a horizontal `ScrollHandle` when `cursor_x` is in the left/right
/// auto-scroll hot-zone of its viewport. Returns `true` if the offset changed.
pub fn auto_scroll_horizontal_tab_bar(
    scroll: &gpui_kit::ScrollHandle,
    cursor_x: gpui_kit::Pixels,
) -> bool {
    let content = gpui_kit::base::ScrollbarHandle::content_size(scroll);
    let viewport = gpui_kit::base::ScrollbarHandle::viewport_bounds(scroll);
    let max_offset = (content.width - viewport.size.width).max(gpui_kit::px(0.0));
    if max_offset <= gpui_kit::px(0.0) || viewport.size.width <= gpui_kit::px(0.0) {
        return false;
    }
    let delta = horizontal_drag_scroll_delta(
        f32::from(cursor_x),
        f32::from(viewport.left()),
        f32::from(viewport.size.width),
        f32::from(content.width),
    );
    if delta == 0.0 {
        return false;
    }
    let current = scroll.offset().x.clamp(-max_offset, gpui_kit::px(0.0));
    let next = (current + gpui_kit::px(delta)).clamp(-max_offset, gpui_kit::px(0.0));
    if next != current {
        scroll.set_offset(gpui_kit::point(next, gpui_kit::px(0.0)));
        true
    } else {
        false
    }
}

#[cfg(test)]
mod drag_scroll_tests {
    use super::horizontal_drag_scroll_delta;

    #[test]
    fn no_scroll_when_tabs_fit_or_cursor_in_middle() {
        assert_eq!(horizontal_drag_scroll_delta(10.0, 0.0, 400.0, 300.0), 0.0);
        assert_eq!(horizontal_drag_scroll_delta(200.0, 0.0, 400.0, 900.0), 0.0);
    }

    #[test]
    fn scrolls_left_and_right_near_or_past_edges() {
        let left_delta = horizontal_drag_scroll_delta(10.0, 0.0, 400.0, 900.0);
        assert!(left_delta > 0.0, "expected positive left scroll delta");
        let past_left = horizontal_drag_scroll_delta(-20.0, 0.0, 400.0, 900.0);
        assert!(
            past_left > left_delta,
            "further past left edge scrolls faster"
        );

        let right_delta = horizontal_drag_scroll_delta(390.0, 0.0, 400.0, 900.0);
        assert!(right_delta < 0.0, "expected negative right scroll delta");
        let past_right = horizontal_drag_scroll_delta(430.0, 0.0, 400.0, 900.0);
        assert!(
            past_right < right_delta,
            "further past right edge scrolls faster"
        );
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod submodule_path_tests {
    use super::AppShell;
    use githunk_git_types::RepoOrigin;
    use githunk_platform::{AppHost, HostCapabilities};
    use std::path::{Path, PathBuf};

    struct TestLocalSubmoduleHost;

    impl AppHost for TestLocalSubmoduleHost {
        fn capabilities(&self) -> HostCapabilities {
            HostCapabilities::desktop()
        }

        fn normalize_path(&self, path: &Path) -> PathBuf {
            std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
        }

        fn path_exists(&self, path: &Path) -> bool {
            path.exists()
        }

        fn is_dir(&self, path: &Path) -> bool {
            path.is_dir()
        }
    }

    #[test]
    fn resolves_relative_initialized_submodule_and_rejects_invalid_targets() {
        let host = TestLocalSubmoduleHost;
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "githunk-submodule-path-test-{}-{unique}",
            std::process::id()
        ));
        let worktree = root.join("repo");
        let sub_dir = worktree.join("vendor").join("lib");
        let uninitialized = worktree.join("vendor").join("empty");
        let outside = root.join("outside");
        std::fs::create_dir_all(&sub_dir).expect("create initialized submodule");
        std::fs::write(
            sub_dir.join(".git"),
            "gitdir: ../../.git/modules/vendor/lib\n",
        )
        .expect("write submodule .git");
        std::fs::create_dir_all(&uninitialized).expect("create uninitialized dir");
        std::fs::create_dir_all(&outside).expect("create outside dir");

        let expected = std::fs::canonicalize(&sub_dir).expect("canonical sub_dir");
        assert_eq!(
            AppShell::resolve_submodule_entry_path(
                &host,
                &RepoOrigin::Local,
                &worktree,
                Path::new("vendor/lib"),
            ),
            Some(expected.clone())
        );
        assert_eq!(
            AppShell::resolve_submodule_entry_path(&host, &RepoOrigin::Local, &worktree, &sub_dir,),
            Some(expected)
        );
        assert_eq!(
            AppShell::resolve_submodule_entry_path(
                &host,
                &RepoOrigin::Local,
                &worktree,
                Path::new(""),
            ),
            None
        );
        assert_eq!(
            AppShell::resolve_submodule_entry_path(
                &host,
                &RepoOrigin::Local,
                &worktree,
                Path::new("vendor/empty"),
            ),
            None
        );
        assert_eq!(
            AppShell::resolve_submodule_entry_path(
                &host,
                &RepoOrigin::Local,
                &worktree,
                Path::new("vendor/missing"),
            ),
            None
        );
        assert_eq!(
            AppShell::resolve_submodule_entry_path(
                &host,
                &RepoOrigin::Local,
                &worktree,
                Path::new("../outside"),
            ),
            None
        );
        assert_eq!(
            AppShell::resolve_submodule_entry_path(
                &host,
                &RepoOrigin::Local,
                &worktree,
                &outside.join("nonexistent"),
            ),
            None
        );

        let remote = RepoOrigin::RemoteSsh {
            destination: "dev@remote".to_owned(),
            port: None,
            remote_binary: None,
            remote_socket: None,
            identity_file: None,
        };
        assert_eq!(
            AppShell::resolve_submodule_entry_path(
                &host,
                &remote,
                Path::new("/srv/repo"),
                Path::new("vendor/lib"),
            ),
            Some(PathBuf::from("/srv/repo/vendor/lib"))
        );
        assert_eq!(
            AppShell::resolve_submodule_entry_path(
                &host,
                &remote,
                Path::new("/srv/repo"),
                Path::new("../outside"),
            ),
            None
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}

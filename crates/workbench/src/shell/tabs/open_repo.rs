use super::*;

impl AppShell {
    pub fn open_repositories(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let origin = self.default_origin();
        for path in paths {
            self.open_folder_for_origin(origin.clone(), path, cx);
        }
    }

    pub fn open_repository(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.open_repository_with_activation(path, true, cx);
    }

    pub(crate) fn report_invalid_repository_open(
        &mut self,
        origin: &githunk_core::RepoOrigin,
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
        if origin.is_local()
            && self
                .tab_state
                .last_active_repository
                .as_deref()
                .is_some_and(|p| githunk_platform::paths_equivalent(p, path))
        {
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
                Some(AppTabId::Settings | AppTabId::Plugin(_))
            )
        {
            self.show_initial_hub(cx);
        }
        cx.notify();
    }

    pub fn default_origin(&self) -> githunk_core::RepoOrigin {
        self.services.router.default_origin()
    }

    pub fn normalize_path_for_origin(
        &self,
        origin: &githunk_core::RepoOrigin,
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
        origin: githunk_core::RepoOrigin,
        path: PathBuf,
        activate: bool,
        cx: &mut Context<Self>,
    ) {
        let path = self.normalize_path_for_origin(&origin, &path);
        self.emit_plugin_event(
            crate::plugin::WorkbenchEvent::RepoOpened {
                origin: origin.clone(),
                worktree_path: path.clone(),
            },
            cx,
        );
        let origin_key = origin.connection_key();
        self.tab_state.open_error = None;
        let nested = self.repository_tabs().find(|tab| {
            let tab = tab.read(cx);
            if tab.origin != origin
                || tab.snapshot.is_none()
                || path == tab.active_worktree
                || !path.starts_with(&tab.active_worktree)
            {
                return false;
            }
            if origin.is_local() {
                self.host.path_exists(&path.join(".git"))
            } else {
                let rel = path
                    .strip_prefix(&tab.active_worktree)
                    .ok()
                    .map(|p| p.to_string_lossy().replace('\\', "/"));
                rel.is_some_and(|rel| {
                    tab.snapshot
                        .as_ref()
                        .is_some_and(|s| s.submodules.iter().any(|sub| sub == &rel))
                })
            }
        });
        if let Some(tab) = nested {
            let id = tab.read(cx).id;
            self.enter_submodule(id, path, cx);
            return;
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
                        || resolved
                            .parent_stack
                            .first()
                            .is_some_and(|parent| state.owns_origin_and_worktree(&origin, parent))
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
                if let Some((group_name, group_color)) =
                    self.plugins.origin_default_workspace(&origin)
                    && self.tab_state.workspaces.assign_repo_id_to_named_workspace(
                        &session_id,
                        &group_name,
                        group_color,
                    )
                {
                    self.save_workspaces(cx);
                }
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
                    self.emit_git_operation_event(
                        githunk_plugin_api::GitOperationKind::RepoOpened,
                        cx,
                    );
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
                    self.emit_git_operation_event(
                        githunk_plugin_api::GitOperationKind::RepoOpened,
                        cx,
                    );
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
        origin: githunk_core::RepoOrigin,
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
                if let Some((group_name, group_color)) =
                    self.plugins.origin_default_workspace(&origin)
                    && self.tab_state.workspaces.assign_repo_id_to_named_workspace(
                        &session_id,
                        &group_name,
                        group_color,
                    )
                {
                    self.save_workspaces(cx);
                }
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
    ///   - 2 or more repos -> creates or reuses an origin-aware workspace and opens
    ///     the first repository active and the rest lazily.
    pub fn open_folder_for_origin(
        &mut self,
        origin: githunk_core::RepoOrigin,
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
        let app = cx.weak_entity();

        cx.spawn(async move |_, cx| {
            let bundle = match existing_bundle {
                Some(bundle) => bundle,
                None => match router.connect(origin.clone()).await {
                    Ok(bundle) => bundle,
                    Err(err) => {
                        let error = err.to_string();
                        let _ = app.update(cx, |app, cx| {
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
                let _ = app.update(cx, |app, cx| {
                    app.open_repository_for_origin(origin, folder, true, cx);
                });
                return;
            }

            let repos = bundle
                .read
                .discover_workspace_repositories(folder.clone())
                .await
                .unwrap_or_default();

            let _ = app.update(cx, |app, cx| {
                if repos.is_empty() {
                    let message =
                        t!("hub.workspace_empty", path = folder.display().to_string()).to_string();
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

                if let [repo] = repos.as_slice() {
                    app.open_repository_for_origin(origin, repo.clone(), true, cx);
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
                    .open_or_create_for_folder_with_origin(origin.clone(), &folder, &repos, |p| {
                        if origin.is_local() {
                            host.normalize_path(p)
                        } else {
                            githunk_platform::normalize_lexical_path(p)
                        }
                    });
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
            .and_then(|active_id| self.tab_state.workspaces.repo_entry(active_id))
            .filter(|entry| entry.origin.is_local())
            .map(|entry| entry.path.clone());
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
                _ => {
                    if let Some(plugin) = self.plugins.get(tab_id.as_str()) {
                        let plugin_tab_id = AppTabId::plugin(plugin.id());
                        if self.app_tab_index(plugin_tab_id).is_some() {
                            continue;
                        }
                        self.tab_state.tabs.push(AppTab::plugin(plugin.id()));
                        self.tab_state.tabs.len() - 1
                    } else {
                        let Some(entry) = self.tab_state.workspaces.repo_entry(&tab_id).cloned()
                        else {
                            continue;
                        };
                        if !self.services.router.supports(&entry.origin) {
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
                    &githunk_core::RepoOrigin::Local,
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

    pub(crate) fn persisted_session_tab_id_for(
        &self,
        tab: &AppTab,
        cx: &Context<Self>,
    ) -> Option<String> {
        match tab.id {
            AppTabId::Hub => Some(workspaces::HUB_TAB_ID.to_string()),
            AppTabId::Settings => Some(workspaces::SETTINGS_TAB_ID.to_string()),
            AppTabId::Plugin(id) => Some(id.to_owned()),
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
            if let Some((group_name, group_color)) = self.plugins.origin_default_workspace(origin) {
                self.tab_state.workspaces.assign_repo_id_to_named_workspace(
                    &canonical_id,
                    &group_name,
                    group_color,
                );
            }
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
}

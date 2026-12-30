use super::*;

impl AppShell {
    pub fn open_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.weak_entity();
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
                let _ = app.update(cx, |app, cx| {
                    let origin = app.default_origin();
                    app.open_folder_for_origin(origin, path, cx);
                });
            }
        })
        .detach();
        let _ = window;
    }

    pub fn open_clone_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_clone_dialog_with_url(None, window, cx);
    }

    pub fn open_clone_dialog_with_url(
        &mut self,
        initial_url: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app_weak = cx.weak_entity();
        ui::open_clone_repository_dialog_with_url(
            Arc::clone(&self.host),
            initial_url,
            std::rc::Rc::new(move |url, destination, options, cx| {
                match app_weak.update(cx, |app, cx| {
                    app.start_clone_repository(url, destination, options, cx)
                }) {
                    Ok(task) => task,
                    Err(_) => Task::ready(Err("workbench unavailable".to_owned())),
                }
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

    pub fn start_clone_repository(
        &mut self,
        url: String,
        destination: PathBuf,
        options: githunk_core::CloneOptions,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), String>> {
        self.tab_state.open_error = None;
        let origin = self.default_origin();
        let Some(bundle) = self.bundle_for_origin(&origin) else {
            let err = "backend unavailable".to_owned();
            self.tab_state.open_error = Some(err.clone());
            cx.notify();
            return Task::ready(Err(err));
        };
        let clone_label = t!(
            "repo_dialog.cloning_status",
            target = destination.display().to_string()
        )
        .to_string();
        self.tab_state.open_busy = Some(clone_label.clone());
        self.emit_plugin_event(
            crate::plugin::WorkbenchEvent::BusyStateChanged {
                busy: true,
                label: Some(clone_label),
            },
            cx,
        );
        app_log::info(
            "repo",
            "clone",
            format!("{url} -> {}", destination.display()),
        );
        cx.notify();

        let resolved_auth = self.resolve_https_auth_for_clone(&url);
        let ephemeral_auth = resolved_auth.as_ref().map(|r| r.auth.clone());
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = bundle
                .advanced
                .clone_repository_with_auth(
                    url.clone(),
                    destination.clone(),
                    options,
                    ephemeral_auth,
                )
                .await;
            app.update(cx, |app, cx| {
                app.tab_state.open_busy = None;
                app.emit_plugin_event(
                    crate::plugin::WorkbenchEvent::BusyStateChanged {
                        busy: false,
                        label: None,
                    },
                    cx,
                );
                match result {
                    Ok(()) => {
                        app_log::info("repo", "clone-complete", destination.display().to_string());
                        app.open_repository(destination, cx);
                        Ok(())
                    }
                    Err(error) => {
                        let raw = error.to_string();
                        if let Some(resolved) = resolved_auth.as_ref() {
                            app.handle_ephemeral_http_auth_failure(
                                None,
                                resolved,
                                error.stderr_text(),
                                true,
                                cx,
                            );
                        }
                        let message = super::git_ops::format_git_remote_error(&raw, &origin);
                        app_log::warn("repo", "clone-failed", format!("{url}: {raw}"));
                        app.tab_state.open_error = Some(message.clone());
                        if let Some(tab) = app.active_tab() {
                            tab.update(cx, |tab, cx| {
                                tab.error = Some(message.clone());
                                cx.notify();
                            });
                        }
                        cx.notify();
                        Err(message)
                    }
                }
            })
            .unwrap_or_else(|_| Err("workbench unavailable".to_owned()))
        })
    }

    pub fn clone_repository_into(
        &mut self,
        url: String,
        destination: PathBuf,
        branch: Option<String>,
        recursive: bool,
        cx: &mut Context<Self>,
    ) {
        self.start_clone_repository(
            url,
            destination,
            githunk_core::CloneOptions {
                branch,
                recursive,
                ..githunk_core::CloneOptions::default()
            },
            cx,
        )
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
        let init_label = t!(
            "repo_dialog.initializing_status",
            target = path.display().to_string()
        )
        .to_string();
        self.tab_state.open_busy = Some(init_label.clone());
        self.emit_plugin_event(
            crate::plugin::WorkbenchEvent::BusyStateChanged {
                busy: true,
                label: Some(init_label),
            },
            cx,
        );
        app_log::info("repo", "init", path.display().to_string());
        cx.notify();

        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = bundle
                .advanced
                .init_repository(path.clone(), initial_branch)
                .await;
            let _ = app.update(cx, |app, cx| {
                app.tab_state.open_busy = None;
                app.emit_plugin_event(
                    crate::plugin::WorkbenchEvent::BusyStateChanged {
                        busy: false,
                        label: None,
                    },
                    cx,
                );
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
        self.sync_workspace_catalog(cx);
        if self.tab_state.last_saved_workspaces.as_ref() == Some(&self.tab_state.workspaces) {
            return false;
        }
        let active_set: HashSet<PathBuf> = self
            .tab_state
            .workspaces
            .hub_display_order_repository_paths()
            .into_iter()
            .collect();
        self.tab_state
            .hub_repo_statuses
            .retain(|path, _| active_set.contains(path));
        self.tab_state
            .hub_batch_pull_states
            .retain(|path, _| active_set.contains(path));
        let snapshot = self.tab_state.workspaces.clone();
        let persisted = if self.tab_state.workspaces_path.is_none() {
            let default_origin = self.default_origin();
            if matches!(default_origin, githunk_core::RepoOrigin::RemoteWeb { .. }) {
                let mut normalized = snapshot.clone();
                for entry in normalized.repositories_mut() {
                    if entry.origin == default_origin {
                        entry.origin = githunk_core::RepoOrigin::Local;
                    }
                }
                normalized
            } else {
                snapshot.clone()
            }
        } else {
            snapshot.clone()
        };
        let Some(path) = self.tab_state.workspaces_path.clone() else {
            let json = match serde_json::to_string_pretty(&persisted) {
                Ok(json) => json,
                Err(error) => {
                    log::warn!("Could not serialize workspaces: {error}");
                    return false;
                }
            };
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
            let json = match serde_json::to_string_pretty(&persisted) {
                Ok(json) => json,
                Err(error) => {
                    log::warn!("Could not serialize workspaces: {error}");
                    return false;
                }
            };
            if let Err(error) = self.host.write_exported_file(&path, json.as_bytes()) {
                log::warn!("Could not save workspaces in {}: {error}", path.display());
            }
        }
        #[cfg(not(any(test, feature = "test-support")))]
        {
            let host = Arc::clone(&self.host);
            cx.background_executor()
                .spawn(async move {
                    let json = match serde_json::to_string_pretty(&persisted) {
                        Ok(json) => json,
                        Err(error) => {
                            log::warn!("Could not serialize workspaces: {error}");
                            return;
                        }
                    };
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
        let mut push_unique = |origin: &githunk_core::RepoOrigin, path: &Path| {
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

    fn normalize_workspace_path_for_known_entry(&self, path: &Path) -> PathBuf {
        if let Some(entry) = self.hub_repo_entry_for_path(path) {
            return self.normalize_path_for_origin(&entry.origin, path);
        }
        self.host.normalize_path(path)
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
                        let non_local: Vec<PathBuf> = app
                            .tab_state
                            .workspaces
                            .repositories()
                            .iter()
                            .filter(|entry| !entry.origin.is_local())
                            .map(|entry| entry.path.clone())
                            .collect();
                        let host = Arc::clone(&app.host);
                        app.tab_state.workspaces.create_workspace_with(
                            name,
                            color,
                            None,
                            repos,
                            |p| {
                                if non_local.iter().any(|nl| nl == p) {
                                    githunk_platform::normalize_lexical_path(p)
                                } else {
                                    host.normalize_path(p)
                                }
                            },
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
                        let non_local: Vec<PathBuf> = app
                            .tab_state
                            .workspaces
                            .repositories()
                            .iter()
                            .filter(|entry| !entry.origin.is_local())
                            .map(|entry| entry.path.clone())
                            .collect();
                        let host = Arc::clone(&app.host);
                        app.tab_state.workspaces.update_workspace_with(
                            &save_id,
                            name,
                            color,
                            repos,
                            |p| {
                                if non_local.iter().any(|nl| nl == p) {
                                    githunk_platform::normalize_lexical_path(p)
                                } else {
                                    host.normalize_path(p)
                                }
                            },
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
        let normalized = self.normalize_workspace_path_for_known_entry(repo_path);
        if self
            .tab_state
            .workspaces
            .assign_repo_with(repo_path, workspace_id, |_| normalized.clone())
        {
            self.save_workspaces(cx);
            cx.notify();
        }
    }

    pub(crate) fn hub_repo_entry_for_path(
        &self,
        path: &Path,
    ) -> Option<workspaces::RepositoryEntry> {
        if let Some(entry) = self
            .tab_state
            .workspaces
            .repositories()
            .iter()
            .find(|entry| {
                if entry.origin.is_local() {
                    githunk_platform::paths_equivalent_lexical(&entry.path, path)
                } else {
                    githunk_platform::normalize_posix_path(&entry.path.to_string_lossy())
                        == githunk_platform::normalize_posix_path(&path.to_string_lossy())
                }
            })
        {
            return Some(entry.clone());
        }
        if let Some(id) = self
            .tab_state
            .workspaces
            .repo_id_for_path_with(path, |p| self.host.normalize_path(p))
            && let Some(entry) = self.tab_state.workspaces.repo_entry(id)
        {
            return Some(entry.clone());
        }
        None
    }

    pub fn remove_repository_from_hub(&mut self, path: &Path, cx: &mut Context<Self>) {
        let entry = self.hub_repo_entry_for_path(path);
        let canonical = match &entry {
            Some(e) => self.normalize_path_for_origin(&e.origin, &e.path),
            None => self.host.normalize_path(path),
        };
        let removed_repo_id = entry.as_ref().map(|e| e.id.clone()).or_else(|| {
            self.tab_state
                .workspaces
                .repo_id_for_path(&canonical)
                .map(str::to_owned)
        });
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
                let matches_entry = entry.as_ref().is_some_and(|e| {
                    repo.origin == e.origin
                        && (self.persisted_tab_path_for(repo) == canonical
                            || repo.owns_origin_and_worktree(&e.origin, path))
                });
                let matches_local = entry.is_none()
                    && repo.origin.is_local()
                    && (self.persisted_tab_path_for(repo) == canonical
                        || repo.owns_worktree(path)
                        || repo.owns_worktree(&canonical));
                (matches_id || matches_entry || matches_local).then_some(idx)
            })
            .rev()
            .collect();
        for idx in tab_indices {
            self.close_tab(idx, cx);
        }

        let host = &self.host;
        if let Some(entry) = &entry {
            self.tab_state.workspaces.remove_repository_with_origin(
                &entry.origin,
                &entry.path,
                |p| {
                    if entry.origin.is_local() {
                        host.normalize_path(p)
                    } else {
                        githunk_platform::normalize_lexical_path(p)
                    }
                },
            );
        } else {
            self.tab_state
                .workspaces
                .remove_repository_with(path, |p| host.normalize_path(p));
            if canonical != path {
                self.tab_state
                    .workspaces
                    .remove_repository_with(&canonical, |p| host.normalize_path(p));
            }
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
        let normalized = self.normalize_workspace_path_for_known_entry(path);
        if self.hub_repo_entry_for_path(path).is_none() {
            self.tab_state
                .workspaces
                .ensure_repository_with(path, |_| normalized.clone());
        }
        if !self
            .tab_state
            .workspaces
            .set_display_name_with(path, display_name, |_| normalized.clone())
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
        let normalized = self.normalize_workspace_path_for_known_entry(&path);
        let current_alias = self
            .tab_state
            .workspaces
            .display_name_for_path_with(&path, |_| normalized.clone())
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
        let input_for_focus = input.clone();
        let initial_focus = std::rc::Rc::new(std::cell::Cell::new(true));
        let app_save = cx.weak_entity();
        let app_reset = cx.weak_entity();
        let save_path = path.clone();
        let reset_path = path;
        let has_alias = current_alias.is_some();
        let input_for_ok = input.clone();
        window.open_dialog(cx, move |dialog, window, cx| {
            if initial_focus.replace(false) {
                input_for_focus.focus_handle(cx).focus(window, cx);
            }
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
                .w(gpui_kit::px(440.0))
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
}

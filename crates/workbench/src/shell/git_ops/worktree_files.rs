use super::*;

impl AppShell {
    pub fn stash_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("files.stashing_file").to_string());
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let started = Instant::now();
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = bundle.write.stash_file(context, path.clone()).await;
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut failed = false;
                let succeeded = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return false;
                    }
                    if !tab.finish_operation(operation_generation) {
                        return false;
                    }
                    match result {
                        Ok(()) => {
                            app_log::timed(
                                "git",
                                "stash-file",
                                path.display().to_string(),
                                started,
                            );
                            tab.notice = Some(t!("files.stashed_file").to_string());
                            cx.notify();
                            true
                        }
                        Err(error) => {
                            tab.error = Some(error.to_string());
                            failed = true;
                            cx.notify();
                            false
                        }
                    }
                });
                if succeeded {
                    app.suppress_watcher_after_internal_op();
                    app.emit_git_operation_event(
                        githunk_plugin_api::GitOperationKind::StashSaved,
                        cx,
                    );
                    app.refresh_tab(current, cx);
                } else if failed {
                    app.refresh_tab_after_failure(current, cx);
                }
            });
        })
        .detach();
    }

    pub fn stash_directory(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let mut blocked_by_conflict = false;
        let Some((id, context, worktree)) = tab.update(cx, |tab, cx| {
            if tab.busy.is_some() {
                return None;
            }
            let has_conflict = tab
                .changes()
                .iter()
                .any(|change| change.path.starts_with(&dir) && change.is_conflict());
            if has_conflict {
                blocked_by_conflict = true;
                tab.error = Some(
                    t!(
                        "files.stash_dir_conflict_blocked",
                        dir = dir.display().to_string()
                    )
                    .to_string(),
                );
                cx.notify();
                return None;
            }
            if !tab
                .changes()
                .iter()
                .any(|change| change.path.starts_with(&dir))
            {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            let _ = blocked_by_conflict;
            return;
        };
        let draft_summary = self
            .search_inputs
            .commit_summary_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let stash_message = if draft_summary.is_empty() {
            format!("Partial stash: {}", dir.display())
        } else {
            draft_summary
        };
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("files.stashing_dir").to_string());
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let started = Instant::now();
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = bundle
                .write
                .stash_directory(context, dir.clone(), Some(stash_message), true)
                .await;
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut failed = false;
                let succeeded = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return false;
                    }
                    if !tab.finish_operation(operation_generation) {
                        return false;
                    }
                    match result {
                        Ok(()) => {
                            app_log::timed(
                                "git",
                                "stash-directory",
                                dir.display().to_string(),
                                started,
                            );
                            tab.notice = Some(t!("files.stashed_dir").to_string());
                            cx.notify();
                            true
                        }
                        Err(error) => {
                            tab.error = Some(error.to_string());
                            failed = true;
                            cx.notify();
                            false
                        }
                    }
                });
                if succeeded {
                    app.suppress_watcher_after_internal_op();
                    app.emit_git_operation_event(
                        githunk_plugin_api::GitOperationKind::StashSaved,
                        cx,
                    );
                    app.refresh_tab(current, cx);
                } else if failed {
                    app.refresh_tab_after_failure(current, cx);
                }
            });
        })
        .detach();
    }

    pub fn ignore_path_pattern(&mut self, pattern: String, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((tab_id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("files.ignore").to_string());
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = bundle.write.ignore_pattern(context, pattern.clone()).await;
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(tab_id, cx) else {
                    return;
                };
                let mut failed = false;
                let succeeded = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return false;
                    }
                    if !tab.finish_operation(operation_generation) {
                        return false;
                    }
                    match result {
                        Ok(()) => {
                            tab.notice =
                                Some(t!("files.ignored_pattern", pattern = pattern).to_string());
                            cx.notify();
                            true
                        }
                        Err(error) => {
                            tab.error = Some(error.to_string());
                            failed = true;
                            cx.notify();
                            false
                        }
                    }
                });
                if succeeded {
                    app.suppress_watcher_after_internal_op();
                    app.refresh_tab(current, cx);
                } else if failed {
                    app.refresh_tab_after_failure(current, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn confirm_delete_path(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        if tab.read(cx).busy.is_some() || tab.read(cx).snapshot.is_none() {
            return;
        }
        let display_path = path.display().to_string();
        let app = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _window, cx| {
            let app = app.clone();
            let path = path.clone();
            alert
                .title(t!("files.delete_file_confirm_title").to_string())
                .description(
                    t!(
                        "files.delete_file_confirm_description",
                        path = &display_path
                    )
                    .to_string(),
                )
                .icon(Icon::new(AssetIconName::TriangleAlert).text_color(cx.theme().colors.danger))
                .confirm()
                .ok_text(t!("files.delete_file").to_string())
                .cancel_text(t!("common.cancel").to_string())
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    app.update(cx, |app, cx| app.delete_path(path.clone(), cx))
                        .is_ok()
                })
        });
    }

    pub fn delete_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((tab_id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("files.delete_file").to_string());
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = bundle.write.delete_worktree_file(context, path).await;
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(tab_id, cx) else {
                    return;
                };
                let mut failed = false;
                let succeeded = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return false;
                    }
                    if !tab.finish_operation(operation_generation) {
                        return false;
                    }
                    match result {
                        Ok(()) => {
                            tab.notice = Some(t!("files.deleted_file").to_string());
                            cx.notify();
                            true
                        }
                        Err(error) => {
                            tab.error = Some(error.to_string());
                            failed = true;
                            cx.notify();
                            false
                        }
                    }
                });
                if succeeded {
                    app.suppress_watcher_after_internal_op();
                    app.refresh_tab(current, cx);
                } else if failed {
                    app.refresh_tab_after_failure(current, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn open_worktree_path_default(
        &mut self,
        path: PathBuf,
        reveal_in_finder: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let (tab_id, worktree) = {
            let tab_ref = tab.read(cx);
            (tab_ref.id, tab_ref.active_worktree.clone())
        };
        let host = self.host.clone();
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let worktree_for_op = worktree.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut normalized = PathBuf::new();
                    let mut saw_normal = false;
                    for component in path.components() {
                        match component {
                            std::path::Component::CurDir => {}
                            std::path::Component::Normal(name) => {
                                if name.to_string_lossy().eq_ignore_ascii_case(".git") {
                                    return Err(format!(
                                        "refusing to access .git metadata path: {}",
                                        path.display()
                                    ));
                                }
                                saw_normal = true;
                                normalized.push(name);
                            }
                            std::path::Component::ParentDir
                            | std::path::Component::RootDir
                            | std::path::Component::Prefix(_) => {
                                return Err(format!("invalid worktree path: {}", path.display()));
                            }
                        }
                    }
                    if !saw_normal {
                        return Err(format!("invalid worktree path: {}", path.display()));
                    }
                    let root = host.normalize_path(&worktree_for_op);
                    let abs = host.normalize_path(&root.join(&normalized));
                    if !abs.starts_with(&root) {
                        return Err(format!("target escapes repository: {}", path.display()));
                    }
                    if reveal_in_finder {
                        host.reveal_in_file_manager(&abs)
                    } else {
                        host.open_path_default(&abs)
                    }
                    .map_err(|error| error.to_string())
                })
                .await;
            if let Err(error) = result {
                app.update(cx, |app, cx| {
                    if let Some(current) = app.repository_tab(tab_id, cx)
                        && current.read(cx).active_worktree == worktree
                    {
                        current.update(cx, |tab, cx| {
                            tab.error = Some(error);
                            cx.notify();
                        });
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    pub fn copy_worktree_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
            path.display().to_string(),
        ));
    }

    pub fn create_patch_for_path(&mut self, path: PathBuf, staged: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let (tab_id, context, change, worktree, generation) = {
            let tab_ref = tab.read(cx);
            let Some(context) = tab_ref.snapshot.as_ref().map(|s| s.context.clone()) else {
                return;
            };
            let Some(change) = tab_ref.changes().iter().find(|c| c.path == path).cloned() else {
                return;
            };
            (
                tab_ref.id,
                context,
                change,
                tab_ref.active_worktree.clone(),
                tab_ref.generation,
            )
        };
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let res = bundle
                .read
                .load_worktree_file_diffs(context, vec![change], staged)
                .await
                .and_then(|mut diffs| {
                    diffs.drain(..).next().ok_or_else(|| {
                        githunk_backend::BackendError::NotFound(
                            "patch unavailable for file".to_owned(),
                        )
                    })
                });
            app.update(cx, |app, cx| {
                let current = app
                    .active_tab()
                    .is_some_and(|active| active.read(cx).id == tab_id);
                tab.update(cx, |tab, cx| {
                    if !current || tab.active_worktree != worktree || tab.generation != generation {
                        return;
                    }
                    match res {
                        Ok(diff) => {
                            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                diff.patch.as_ref().clone(),
                            ));
                        }
                        Err(error) => {
                            tab.error = Some(error.to_string());
                            cx.notify();
                        }
                    }
                });
            })
            .ok();
        })
        .detach();
    }

    pub fn sync_commit_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (scope, message) = self
            .active_tab()
            .map(|tab| {
                let tab = tab.read(cx);
                (
                    Some((tab.id, tab.active_worktree.clone())),
                    tab.commit_message().to_string(),
                )
            })
            .unwrap_or_default();
        if self.search_inputs.commit_input_scope != scope
            || self.search_inputs.commit_input_last_synced_message != message
        {
            self.search_inputs.commit_input_scope = scope;
            self.search_inputs.commit_input_last_synced_message = message.clone();
            let (summary, description) = ui::split_commit_message(&message);
            self.search_inputs
                .commit_summary_input
                .update(cx, |input, cx| {
                    input.set_value(summary, window, cx);
                });
            self.search_inputs.commit_input.update(cx, |input, cx| {
                input.set_value(description, window, cx);
            });
        }
    }

    pub fn apply_commit_inputs(
        &mut self,
        summary: String,
        description: String,
        focus_description: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let joined = ui::join_commit_message(&summary, &description);
        self.search_inputs.commit_input_last_synced_message = joined.clone();
        self.search_inputs
            .commit_summary_input
            .update(cx, |input, cx| {
                input.set_value(summary, window, cx);
            });
        self.search_inputs.commit_input.update(cx, |input, cx| {
            input.set_value(description, window, cx);
        });
        if focus_description {
            let body_focus = self.search_inputs.commit_input.read(cx).focus_handle(cx);
            body_focus.focus(window, cx);
        }
        if let Some(tab) = self.active_tab() {
            tab.update(cx, |tab, cx| {
                tab.set_commit_message(joined);
                cx.notify();
            });
        }
        cx.notify();
    }

    pub fn commit_action_is_current(
        &self,
        tab_id: u64,
        worktree: &Path,
        oid: [u8; 20],
        cx: &gpui_kit::App,
    ) -> bool {
        self.repository_tab(tab_id, cx).is_some_and(|tab| {
            let tab = tab.read(cx);
            tab.active_worktree.as_path() == worktree
                && tab
                    .history()
                    .is_some_and(|history| history.commits.iter().any(|commit| commit.oid == oid))
        })
    }

    pub(crate) fn worktree_for_branch(
        &self,
        tab: &Entity<RepoTab>,
        branch: &str,
        cx: &gpui_kit::App,
    ) -> Option<(u64, PathBuf)> {
        let tab = tab.read(cx);
        if tab.busy.is_some() {
            return None;
        }
        let snapshot = tab.snapshot.as_ref()?;
        let wt = snapshot.worktrees.iter().find(|wt| {
            !wt.is_current && wt.path != tab.active_worktree && wt.branch.as_deref() == Some(branch)
        })?;
        Some((tab.id, wt.path.clone()))
    }
}

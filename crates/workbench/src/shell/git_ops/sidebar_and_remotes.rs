use super::*;

impl AppShell {
    pub fn sidebar_action_is_current(
        &self,
        tab: &Entity<RepoTab>,
        worktree: &Path,
        cx: &gpui_kit::App,
    ) -> bool {
        self.active_tab().is_some_and(|active| {
            let active = active.read(cx);
            active.id == tab.read(cx).id && active.active_worktree == worktree
        })
    }

    pub fn sidebar_action_can_run(tab: &RepoTab, action: &ui::sidebar::SidebarGitAction) -> bool {
        if tab.busy.is_some() {
            return false;
        }
        use ui::sidebar::{RemoteBranchDoubleClickPlan, SidebarGitAction};
        let current = tab
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.branch.as_str());
        match action {
            SidebarGitAction::CheckoutBranch(branch) => current != Some(branch.as_str()),
            SidebarGitAction::CheckoutRemoteBranch(remote_branch) => {
                tab.snapshot.as_ref().is_some_and(|snapshot| {
                    !matches!(
                        ui::sidebar::resolve_remote_branch_double_click(snapshot, remote_branch),
                        None | Some(RemoteBranchDoubleClickPlan::SwitchExisting {
                            already_checked_out: true,
                            ..
                        })
                    )
                })
            }
            SidebarGitAction::RemoveWorktree(path) => tab.active_worktree != *path,
            _ => true,
        }
    }

    pub fn run_sidebar_git_action(
        &mut self,
        tab: Entity<RepoTab>,
        action: ui::sidebar::SidebarGitAction,
        worktree: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if action.is_dangerous() {
            let (title, description, confirm) = action.confirmation();
            let app = cx.weak_entity();
            let confirm_action = action.clone();
            let confirm_tab = tab.clone();
            let confirm_worktree = worktree.clone();
            window.open_alert_dialog(cx, move |alert, _window, cx| {
                let app = app.clone();
                let action = confirm_action.clone();
                let tab = confirm_tab.clone();
                let worktree = confirm_worktree.clone();
                alert
                    .title(title.clone())
                    .description(description.clone())
                    .icon(
                        Icon::new(AssetIconName::TriangleAlert)
                            .text_color(cx.theme().colors.danger),
                    )
                    .confirm()
                    .ok_text(confirm.clone())
                    .cancel_text(t!("common.cancel").to_string())
                    .ok_variant(ButtonVariant::Danger)
                    .on_ok(move |_, window, cx| {
                        app.update(cx, |app, cx| {
                            app.execute_sidebar_git_action(
                                tab.clone(),
                                action.clone(),
                                worktree.clone(),
                                window,
                                cx,
                            )
                        })
                        .unwrap_or(false)
                    })
            });
            return;
        }
        self.execute_sidebar_git_action(tab, action, worktree, window, cx);
    }

    pub fn execute_sidebar_git_action(
        &mut self,
        tab: Entity<RepoTab>,
        action: ui::sidebar::SidebarGitAction,
        worktree: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.sidebar_action_is_current(&tab, &worktree, cx)
            || !Self::sidebar_action_can_run(tab.read(cx), &action)
        {
            return false;
        }
        use ui::sidebar::{SidebarGitAction, SidebarStashAction};
        if let SidebarGitAction::CheckoutRemoteBranch(remote_branch) = action {
            return self.checkout_remote_branch_for_tab(tab, remote_branch, window, cx);
        }
        if let SidebarGitAction::CheckoutBranch(ref name) = action
            && let Some((tab_id, path)) = self.worktree_for_branch(&tab, name, cx)
        {
            self.switch_worktree(tab_id, path, cx);
            return true;
        }
        if let SidebarGitAction::RemoveWorktree(path) = action {
            self.run_remove_worktree(tab, path, false, cx);
            return true;
        }
        if matches!(action, SidebarGitAction::ResolveSubmoduleConflict { .. }) {
            tab.update(cx, |tab, _| tab.clear_commit_selection());
            self.file_tree_diff.conflict_advance_after_resolve = true;
            self.file_tree_diff.conflict_model_key = None;
            self.file_tree_diff.conflict_model = None;
        }
        let busy_message = action.busy_message();
        let success_message = action.success_message();
        let log_detail = action.log_detail();
        self.run_toolbar_git_operation(
            tab,
            busy_message,
            log_detail,
            move |bundle, context| {
                Box::pin(async move {
                    match action {
                        SidebarGitAction::CheckoutBranch(name) => {
                            bundle.write.checkout_branch(context, name).await
                        }
                        SidebarGitAction::CheckoutRemoteBranch(_) => {
                            Err(githunk_backend::BackendError::Unsupported(
                                "remote branch checkout handled before dispatch".to_owned(),
                            ))
                        }
                        SidebarGitAction::CheckoutTag(name) => {
                            bundle.write.checkout_tag(context, name).await
                        }
                        SidebarGitAction::DeleteTag(name) => {
                            bundle.write.delete_tag(context, name).await
                        }
                        SidebarGitAction::Stash { reference, action } => match action {
                            SidebarStashAction::Apply => {
                                bundle.write.stash_apply(context, reference).await
                            }
                            SidebarStashAction::Pop => {
                                bundle.write.stash_pop(context, Some(reference)).await
                            }
                            SidebarStashAction::Drop => {
                                bundle.write.stash_drop(context, reference).await
                            }
                        },
                        SidebarGitAction::RemoveWorktree(_) => {
                            Err(githunk_backend::BackendError::Unsupported(
                                "worktree removal handled before dispatch".to_owned(),
                            ))
                        }
                        SidebarGitAction::InitSubmodule(path) => {
                            bundle.write.init_submodule(context, path).await
                        }
                        SidebarGitAction::UpdateSubmodule(path) => {
                            bundle.write.update_submodule(context, path).await
                        }
                        SidebarGitAction::CommitSubmodule { path, message } => {
                            bundle.write.commit_submodule(context, path, message).await
                        }
                        SidebarGitAction::DiscardSubmoduleChanges(path) => {
                            bundle.write.discard_submodule_changes(context, path).await
                        }
                        SidebarGitAction::RemoveSubmodule(path) => {
                            bundle.write.remove_submodule(context, path).await
                        }
                        SidebarGitAction::AddSubmodule { url, path } => {
                            bundle.write.add_submodule(context, url, path).await
                        }
                        SidebarGitAction::ResolveSubmoduleConflict { path, resolution } => {
                            bundle
                                .write
                                .resolve_submodule_conflict(context, path, resolution)
                                .await
                        }
                    }
                })
            },
            Some(success_message),
            cx,
        );
        true
    }

    pub fn run_remove_worktree(
        &mut self,
        tab: Entity<RepoTab>,
        path: PathBuf,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree, generation)) = tab.update(cx, |tab, cx| {
            if tab.busy.is_some() {
                return None;
            }
            let context = tab.snapshot.as_ref()?.context.clone();
            let worktree = tab.active_worktree.clone();
            tab.busy = Some(if force {
                t!("worktree_force_remove.forcing").to_string()
            } else {
                t!("sidebar_menu.removing_worktree").to_string()
            });
            tab.error = None;
            tab.notice = None;
            tab.generation += 1;
            cx.notify();
            Some((tab.id, context, worktree, tab.begin_operation()))
        }) else {
            return;
        };
        cx.notify();
        let started = Instant::now();
        let log_detail = if force {
            format!("worktree remove --force {}", path.display())
        } else {
            format!("worktree remove {}", path.display())
        };
        githunk_logger::oplog::repo_action(&worktree, "git-op", &log_detail);
        let app = cx.weak_entity();
        spawn_log_refresh_while_busy(id, generation, cx.weak_entity(), cx);
        let op_path = path.clone();
        cx.spawn(async move |_, cx| {
            let result = if force {
                bundle.write.remove_worktree_force(context, op_path).await
            } else {
                bundle.write.remove_worktree(context, op_path).await
            };
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut outcome = None;
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree || !tab.accepts_operation(generation) {
                        return;
                    }
                    if !tab.finish_operation(generation) {
                        return;
                    }
                    match result {
                        Ok(()) => {
                            app_log::timed("git", "git-op", &log_detail, started);
                            tab.notice = Some(t!("sidebar_menu.worktree_removed").to_string());
                            cx.notify();
                            outcome = Some(Ok(()));
                        }
                        Err(error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                "git-op",
                                format!("{log_detail}: {error}"),
                                started,
                            );
                            if !force
                                && let Some(blocker) =
                                    githunk_core::classify_worktree_removal_blocker_stderr(
                                        error.stderr_text(),
                                    )
                            {
                                tab.error = None;
                                cx.notify();
                                outcome = Some(Err(Some(blocker)));
                            } else {
                                tab.error = Some(error.to_string());
                                cx.notify();
                                outcome = Some(Err(None));
                            }
                        }
                    }
                });
                match outcome {
                    Some(Ok(())) => {
                        app.suppress_watcher_after_internal_op();
                        app.refresh_tab(current, cx);
                    }
                    Some(Err(Some(blocker))) => {
                        app.pending_force_remove_worktree = Some(PendingForceRemoveWorktree {
                            tab: current,
                            path,
                            blocker,
                        });
                    }
                    Some(Err(None)) => {
                        app.emit_git_operation_event(
                            githunk_plugin_api::GitOperationKind::OperationFailed,
                            cx,
                        );
                        app.refresh_tab_after_failure(current, cx);
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_force_remove_worktree_dialog(
        &mut self,
        pending: PendingForceRemoveWorktree,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app = cx.weak_entity();
        let tab = pending.tab;
        let path = pending.path;
        let display_path = path.display().to_string();
        let title = t!("worktree_force_remove.title").to_string();
        let description = match pending.blocker {
            WorktreeRemovalBlocker::Changes => t!(
                "worktree_force_remove.description_changes",
                path = &display_path
            )
            .to_string(),
            WorktreeRemovalBlocker::Submodules => t!(
                "worktree_force_remove.description_submodules",
                path = &display_path
            )
            .to_string(),
        };
        let confirm = t!("worktree_force_remove.confirm").to_string();
        let cancel = t!("common.cancel").to_string();

        window.defer(cx, move |window, cx| {
            window.open_alert_dialog(cx, move |alert, _window, cx| {
                let app = app.clone();
                let tab = tab.clone();
                let path = path.clone();
                alert
                    .title(title.clone())
                    .description(description.clone())
                    .icon(
                        Icon::new(AssetIconName::TriangleAlert)
                            .text_color(cx.theme().colors.danger),
                    )
                    .confirm()
                    .ok_text(confirm.clone())
                    .cancel_text(cancel.clone())
                    .ok_variant(ButtonVariant::Danger)
                    .on_ok(move |_, _, cx| {
                        app.update(cx, |app, cx| {
                            app.run_remove_worktree(tab.clone(), path.clone(), true, cx);
                        })
                        .is_ok()
                    })
            });
        });
    }

    pub fn fetch_remote(&mut self, tab: Entity<RepoTab>, name: String, cx: &mut Context<Self>) {
        let log_detail = format!("git fetch --prune {name}");
        let op_name = name.clone();
        let remote_auth::PreparedRemoteAuth::Proceed(resolved_auth) =
            self.prepare_https_auth_for_tab_remote(&tab, Some(&name), cx)
        else {
            return;
        };
        let op_auth = resolved_auth.clone();
        self.run_remote_operation_with_auth(
            tab,
            t!("sidebar_menu.fetching_remote", name = &name).to_string(),
            t!("sidebar_menu.remote_fetched", name = &name).to_string(),
            log_detail,
            resolved_auth,
            move |bundle, context| {
                let write =
                    remote_auth::write_service_for_ephemeral_auth(&bundle, op_auth.as_ref());
                Box::pin(async move { write.fetch_remote(context, op_name).await })
            },
            |_| {},
            cx,
        );
    }

    pub fn add_remote(
        &mut self,
        tab: Entity<RepoTab>,
        name: String,
        fetch_url: String,
        push_url: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let log_detail = format!("git remote add {name} {fetch_url}");
        let op_name = name.clone();
        self.run_remote_operation(
            tab,
            t!("sidebar_menu.adding_remote", name = &name).to_string(),
            t!("sidebar_menu.remote_added", name = &name).to_string(),
            log_detail,
            move |bundle, context| {
                Box::pin(async move {
                    bundle
                        .write
                        .add_remote(context, op_name, fetch_url, push_url)
                        .await
                })
            },
            |tab| tab.expand_sidebar_group(SidebarGroup::Remote),
            cx,
        );
    }

    pub fn edit_remote(
        &mut self,
        tab: Entity<RepoTab>,
        current_name: String,
        new_name: String,
        fetch_url: String,
        push_url: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let log_detail = format!("git remote edit {current_name} -> {new_name}");
        let old_name = current_name.clone();
        let renamed_to = new_name.clone();
        self.run_remote_operation(
            tab,
            t!("sidebar_menu.editing_remote", name = &current_name).to_string(),
            t!("sidebar_menu.remote_updated", name = &new_name).to_string(),
            log_detail,
            move |bundle, context| {
                Box::pin(async move {
                    bundle
                        .write
                        .edit_remote(context, current_name, new_name, fetch_url, push_url)
                        .await
                })
            },
            move |tab| tab.rename_remote_visibility(&old_name, &renamed_to),
            cx,
        );
    }

    pub fn remove_remote(&mut self, tab: Entity<RepoTab>, name: String, cx: &mut Context<Self>) {
        let log_detail = format!("git remote remove {name}");
        let op_name = name.clone();
        self.run_remote_operation(
            tab,
            t!("sidebar_menu.removing_remote", name = &name).to_string(),
            t!("sidebar_menu.remote_removed", name = &name).to_string(),
            log_detail,
            move |bundle, context| {
                Box::pin(async move { bundle.write.remove_remote(context, op_name).await })
            },
            |_| {},
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn run_remote_operation(
        &mut self,
        tab: Entity<RepoTab>,
        busy_message: String,
        success_message: String,
        log_detail: String,
        operation: impl FnOnce(
            Rc<githunk_backend::RepoServiceBundle>,
            githunk_core::RepoContext,
        ) -> githunk_backend::BoxFuture<
            'static,
            Result<(), githunk_backend::BackendError>,
        > + 'static,
        on_success: impl FnOnce(&mut RepoTab) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.run_remote_operation_with_auth(
            tab,
            busy_message,
            success_message,
            log_detail,
            None,
            operation,
            on_success,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_remote_operation_with_auth(
        &mut self,
        tab: Entity<RepoTab>,
        busy_message: String,
        success_message: String,
        log_detail: String,
        ephemeral_auth: Option<githunk_plugin_api::ResolvedGitHttpAuth>,
        operation: impl FnOnce(
            Rc<githunk_backend::RepoServiceBundle>,
            githunk_core::RepoContext,
        ) -> githunk_backend::BoxFuture<
            'static,
            Result<(), githunk_backend::BackendError>,
        > + 'static,
        on_success: impl FnOnce(&mut RepoTab) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree, generation)) = tab.update(cx, |tab, cx| {
            let context = tab.snapshot.as_ref()?.context.clone();
            if tab.busy.is_some() {
                return None;
            }
            let worktree = tab.active_worktree.clone();
            tab.busy = Some(busy_message);
            tab.error = None;
            tab.notice = None;
            tab.generation += 1;
            cx.notify();
            Some((tab.id, context, worktree, tab.begin_operation()))
        }) else {
            return;
        };
        let started = Instant::now();
        githunk_logger::oplog::repo_action(&worktree, "remote-op", &log_detail);
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = operation(bundle, context).await;
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut on_success = Some(on_success);
                let mut err_stderr: Option<String> = None;
                let succeeded = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree || !tab.accepts_operation(generation) {
                        return false;
                    }
                    if !tab.finish_operation(generation) {
                        return false;
                    }
                    match result {
                        Ok(()) => {
                            app_log::timed("git", "remote-op", &log_detail, started);
                            if let Some(callback) = on_success.take() {
                                callback(tab);
                            }
                            tab.notice = Some(success_message);
                            cx.notify();
                            true
                        }
                        Err(error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                "remote-op",
                                format!("{log_detail}: {error}"),
                                started,
                            );
                            err_stderr = Some(error.stderr_text().to_owned());
                            tab.error =
                                Some(format_git_remote_error(&error.to_string(), &tab.origin));
                            cx.notify();
                            false
                        }
                    }
                });
                if succeeded {
                    app.suppress_watcher_after_internal_op();
                    app.refresh_tab(current, cx);
                } else {
                    let handled_ephemeral = err_stderr.as_deref().is_some_and(|stderr| {
                        ephemeral_auth.as_ref().is_some_and(|resolved| {
                            app.handle_ephemeral_http_auth_failure(
                                Some(&current),
                                resolved,
                                stderr,
                                true,
                                cx,
                            )
                        })
                    });
                    if !handled_ephemeral {
                        app.maybe_queue_missing_git_lfs_from_tab_error(&current, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn stash_changes(&mut self, pop: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        if pop {
            let stash_message = tab
                .read(cx)
                .snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.stashes.first().map(|s| s.subject.clone()));
            if stash_message.is_none() {
                tab.update(cx, |tab, cx| {
                    tab.notice = Some(t!("commit.no_stash").to_string());
                    cx.notify();
                });
                return;
            }
            let undo_entry = Some(state::RepoUndoEntry {
                label: t!("toolbar.pop").to_string(),
                expected_post_head: None,
                action: state::RepoUndoAction::StashPop {
                    message: stash_message,
                },
            });
            self.run_toolbar_git_operation_full(
                tab,
                Some(state::ActiveToolbarOperation::Pop),
                t!("commit.popping_stash").to_string(),
                "stash pop".to_owned(),
                |bundle, context| {
                    Box::pin(async move { bundle.write.stash_pop(context, None).await })
                },
                Some(t!("commit.stash_popped").to_string()),
                false,
                undo_entry,
                cx,
            );
        } else {
            let (has_changes, draft) = {
                let state = tab.read(cx);
                (
                    !state.changes().is_empty(),
                    state.commit_message().trim().to_owned(),
                )
            };
            if !has_changes {
                tab.update(cx, |tab, cx| {
                    tab.notice = Some(t!("commit.no_changes_to_stash").to_string());
                    cx.notify();
                });
                return;
            }
            let clear_commit_draft = !draft.is_empty();
            let message = (!draft.is_empty()).then_some(draft);
            let undo_entry = Some(state::RepoUndoEntry {
                label: t!("toolbar.stash").to_string(),
                expected_post_head: None,
                action: state::RepoUndoAction::StashPush {
                    message: message.clone(),
                },
            });
            self.run_toolbar_git_operation_full(
                tab,
                Some(state::ActiveToolbarOperation::Stash),
                t!("commit.stashing_changes").to_string(),
                "stash push".to_owned(),
                move |bundle, context| {
                    Box::pin(async move { bundle.write.stash_push(context, message).await })
                },
                Some(t!("commit.changes_stashed").to_string()),
                clear_commit_draft,
                undo_entry,
                cx,
            );
        }
    }
}

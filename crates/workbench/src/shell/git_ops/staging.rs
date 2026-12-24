use super::*;

impl AppShell {
    pub fn stage_selected(&mut self, cx: &mut Context<Self>) {
        let Some((path, unstage)) = self.active_tab().and_then(|tab| {
            let tab = tab.read(cx);
            tab.selected_change()
                .map(|change| (change.path.clone(), tab.selected_change_is_staged()))
        }) else {
            return;
        };
        self.stage_path(path, unstage, cx);
    }

    pub fn stage_path(&mut self, path: PathBuf, unstage: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some()
                || !tab.changes().iter().any(|change| {
                    change.path == path
                        && ((!unstage && change.unstaged.is_some())
                            || (unstage && change.staged.is_some()))
                })
            {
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
            tab.busy = Some(if unstage {
                t!("commit.unstaging").to_string()
            } else {
                t!("commit.staging").to_string()
            });
            tab.active_toolbar_op = Some(state::ActiveToolbarOperation::StageSelected);
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let started = Instant::now();
        let action_path = path.clone();
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = if unstage {
                bundle.write.unstage_file(context, path).await
            } else {
                bundle.write.stage_file(context, path).await
            };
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
                    let op = if unstage {
                        "unstage-file"
                    } else {
                        "stage-file"
                    };
                    match result {
                        Ok(()) => {
                            app_log::timed("git", op, action_path.display().to_string(), started);
                            tab.finish_operation(operation_generation)
                        }
                        Err(error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                op,
                                format!("{}: {error}", action_path.display()),
                                started,
                            );
                            if !tab.finish_operation(operation_generation) {
                                return false;
                            }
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
                    app.maybe_queue_missing_git_lfs_from_tab_error(&current, cx);
                    app.refresh_tab_after_failure(current, cx);
                }
            });
        })
        .detach();
    }

    pub fn stage_directory(&mut self, dir: PathBuf, unstage: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some()
                || !tab.changes().iter().any(|change| {
                    change.path.starts_with(&dir)
                        && ((!unstage && change.unstaged.is_some())
                            || (unstage && change.staged.is_some()))
                })
            {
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
            tab.busy = Some(if unstage {
                t!("commit.unstaging").to_string()
            } else {
                t!("commit.staging").to_string()
            });
            tab.active_toolbar_op = Some(state::ActiveToolbarOperation::StageSelected);
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let started = Instant::now();
        let action_dir = dir.clone();
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = if unstage {
                bundle.write.unstage_directory(context, dir).await
            } else {
                bundle.write.stage_directory(context, dir).await
            };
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
                    let op = if unstage {
                        "unstage-directory"
                    } else {
                        "stage-directory"
                    };
                    match result {
                        Ok(()) => {
                            app_log::timed("git", op, action_dir.display().to_string(), started);
                            tab.finish_operation(operation_generation)
                        }
                        Err(error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                op,
                                format!("{}: {error}", action_dir.display()),
                                started,
                            );
                            if !tab.finish_operation(operation_generation) {
                                return false;
                            }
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
                    app.maybe_queue_missing_git_lfs_from_tab_error(&current, cx);
                    app.refresh_tab_after_failure(current, cx);
                }
            });
        })
        .detach();
    }

    pub fn stage_all(&mut self, cx: &mut Context<Self>) {
        self.set_all_staged(true, cx);
    }

    pub fn unstage_all(&mut self, cx: &mut Context<Self>) {
        self.set_all_staged(false, cx);
    }

    pub fn set_all_staged(&mut self, staged: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some()
                || !tab.changes().iter().any(|change| {
                    if staged {
                        change.staged.is_none() && change.unstaged.is_some()
                    } else {
                        change.staged.is_some()
                    }
                })
            {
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
            tab.busy = Some(if staged {
                t!("commit.staging").to_string()
            } else {
                t!("commit.unstaging").to_string()
            });
            tab.active_toolbar_op = Some(if staged {
                state::ActiveToolbarOperation::StageAll
            } else {
                state::ActiveToolbarOperation::UnstageAll
            });
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let started = Instant::now();
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = if staged {
                bundle.write.stage_all_changes(context).await
            } else {
                bundle.write.unstage_all_changes(context).await
            };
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
                    let op = if staged { "stage-all" } else { "unstage-all" };
                    match result {
                        Ok(()) => {
                            app_log::timed("git", op, worktree.display().to_string(), started);
                            tab.finish_operation(operation_generation)
                        }
                        Err(error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                op,
                                format!("{}: {error}", worktree.display()),
                                started,
                            );
                            if !tab.finish_operation(operation_generation) {
                                return false;
                            }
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
                    app.maybe_queue_missing_git_lfs_from_tab_error(&current, cx);
                    app.refresh_tab_after_failure(current, cx);
                }
            });
        })
        .detach();
    }

    pub fn set_amend(&mut self, id: u64, amend: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.repository_tab(id, cx) else {
            return;
        };
        if tab.read(cx).busy.is_some() {
            return;
        }
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((context, worktree, generation)) = tab.update(cx, |tab, cx| {
            let should_load = tab.set_amend(amend);
            if !amend {
                return None;
            }
            if !tab.is_amendable() {
                tab.error = Some(t!("commit.amend_no_head").to_string());
                cx.notify();
                return None;
            }
            if !should_load {
                tab.notice = Some(t!("commit.amend_draft_kept").to_string());
                cx.notify();
                return None;
            }
            let generation = tab.begin_amend_message_load()?;
            let context = tab.snapshot.as_ref()?.context.clone();
            tab.busy = Some(t!("commit.loading_head_message").to_string());
            tab.error = None;
            tab.notice = None;
            cx.notify();
            Some((context, tab.active_worktree.clone(), generation))
        }) else {
            return;
        };
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = bundle.read.head_commit_message(context).await;
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree || !tab.accepts_operation(generation) {
                        return;
                    }
                    match result {
                        Ok(Some(message)) => {
                            tab.apply_amend_message(generation, message);
                        }
                        Ok(None) => {
                            tab.error = Some(t!("commit.amend_no_head").to_string());
                        }
                        Err(error) => tab.error = Some(error.to_string()),
                    }
                    tab.finish_operation(generation);
                    cx.notify();
                });
            });
        })
        .detach();
    }

    pub fn commit_active(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((id, context, message, no_verify, amend, push_after_commit, worktree)) = tab
            .update(cx, |tab, _| {
                if tab.busy.is_some() || !tab.is_committable() {
                    return None;
                }
                Some((
                    tab.id,
                    tab.snapshot.as_ref()?.context.clone(),
                    tab.commit_message().to_string(),
                    tab.no_verify(),
                    tab.amend(),
                    tab.push_after_commit(),
                    tab.active_worktree.clone(),
                ))
            })
        else {
            return;
        };
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(if amend {
                t!("commit.amending").to_string()
            } else {
                t!("commit.committing").to_string()
            });
            tab.active_toolbar_op = Some(state::ActiveToolbarOperation::Commit);
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let started = Instant::now();
        let app = cx.weak_entity();
        let undo_message = message.clone();
        let commit_summary_for_event = message.lines().next().unwrap_or("").to_owned();
        cx.spawn(async move |_, cx| {
            let prev_head = resolve_head_hex(&bundle, &context).await;
            let result = bundle
                .write
                .commit(context.clone(), message, no_verify, amend)
                .await;
            let undo_entry = if result.is_ok() {
                let next_head = resolve_head_hex(&bundle, &context).await;
                match (prev_head, next_head) {
                    (Some(prev_head), Some(next_head)) if prev_head != next_head => {
                        Some(state::RepoUndoEntry {
                            label: if amend {
                                t!("commit.amend").to_string()
                            } else {
                                t!("commit.action").to_string()
                            },
                            expected_post_head: Some(next_head.clone()),
                            action: state::RepoUndoAction::Commit {
                                prev_head,
                                next_head,
                                message: undo_message,
                            },
                        })
                    }
                    _ => None,
                }
            } else {
                None
            };
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let (succeeded, refresh_after_stale_success) = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return (false, result.is_ok() && tab.active_worktree == worktree);
                    }
                    let op = if amend { "amend-commit" } else { "commit" };
                    match result {
                        Ok(()) => {
                            app_log::timed("git", op, worktree.display().to_string(), started);
                            if !tab.finish_operation(operation_generation) {
                                return (false, true);
                            }
                            if let Some(entry) = undo_entry {
                                tab.push_undo_entry(entry);
                            }
                            tab.clear_commit_draft();
                            tab.notice = Some(if amend {
                                t!("commit.amended").to_string()
                            } else {
                                t!("commit.created").to_string()
                            });
                            cx.notify();
                            (true, false)
                        }
                        Err(error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                op,
                                format!("{}: {error}", worktree.display()),
                                started,
                            );
                            if !tab.finish_operation(operation_generation) {
                                return (false, false);
                            }
                            tab.error = Some(error.to_string());
                            cx.notify();
                            (false, false)
                        }
                    }
                });
                if succeeded {
                    app.suppress_watcher_after_internal_op();
                    app.notify_commit_success(&commit_summary_for_event, cx);
                    if push_after_commit {
                        app.run_toolbar_git_operation_with_kind(
                            current.clone(),
                            Some(state::ActiveToolbarOperation::Push),
                            t!("commit.pushing").to_string(),
                            "push".to_owned(),
                            |bundle, context| {
                                Box::pin(async move { bundle.write.push(context).await })
                            },
                            Some(t!("commit.push_complete").to_string()),
                            cx,
                        );
                    } else {
                        app.refresh_tab(current, cx);
                    }
                } else if refresh_after_stale_success {
                    app.refresh_tab(current, cx);
                } else {
                    app.emit_git_operation_event(
                        githunk_plugin_api::GitOperationKind::OperationFailed,
                        cx,
                    );
                    app.maybe_queue_missing_git_lfs_from_tab_error(&current, cx);
                }
            });
        })
        .detach();
    }

    pub fn confirm_discard_path(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        if tab.read(cx).busy.is_some() {
            return;
        }
        let display_path = path.display().to_string();
        let app = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _window, cx| {
            let app = app.clone();
            let path = path.clone();
            alert
                .title(t!("files.discard_changes_confirm_title").to_string())
                .description(
                    t!(
                        "files.discard_changes_confirm_description",
                        path = &display_path
                    )
                    .to_string(),
                )
                .icon(Icon::new(AssetIconName::TriangleAlert).text_color(cx.theme().colors.danger))
                .confirm()
                .ok_text(t!("files.discard_changes").to_string())
                .cancel_text(t!("common.cancel").to_string())
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    app.update(cx, |app, cx| app.discard_path(path.clone(), cx))
                        .is_ok()
                })
        });
    }

    pub fn confirm_discard_patch(
        &mut self,
        patch: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        if tab.read(cx).busy.is_some() {
            return;
        }
        let app = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _window, cx| {
            let app = app.clone();
            let patch = patch.clone();
            alert
                .title(t!("diff.discard_hunk_confirm_title").to_string())
                .description(t!("diff.discard_hunk_confirm_description").to_string())
                .icon(Icon::new(AssetIconName::TriangleAlert).text_color(cx.theme().colors.danger))
                .confirm()
                .ok_text(t!("diff.discard_hunk").to_string())
                .cancel_text(t!("common.cancel").to_string())
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    app.update(cx, |app, cx| {
                        app.apply_partial_patch(patch.clone(), PartialPatchKind::Discard, cx);
                    })
                    .is_ok()
                })
        });
    }

    pub fn discard_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((id, context, worktree, is_untracked)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            let is_untracked = tab
                .changes()
                .iter()
                .find(|c| c.path == path)
                .is_some_and(|c| c.is_untracked());
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
                is_untracked,
            ))
        }) else {
            return;
        };
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("files.discarding").to_string());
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
                .discard_file_changes(context, path.clone(), is_untracked)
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
                                "discard-file",
                                path.display().to_string(),
                                started,
                            );
                            tab.notice = Some(t!("files.discarded").to_string());
                            cx.notify();
                            true
                        }
                        Err(error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                "discard-file",
                                format!("{}: {error}", path.display()),
                                started,
                            );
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
                    app.maybe_queue_missing_git_lfs_from_tab_error(&current, cx);
                    app.refresh_tab_after_failure(current, cx);
                }
            });
        })
        .detach();
    }

    pub fn confirm_discard_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let count = {
            let tab = tab.read(cx);
            if tab.busy.is_some() || tab.changes().is_empty() {
                return;
            }
            tab.changes().len()
        };
        let app = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _window, cx| {
            let app = app.clone();
            alert
                .title(t!("files.discard_all_confirm_title").to_string())
                .description(t!("files.discard_all_confirm_description", count = count).to_string())
                .icon(Icon::new(AssetIconName::TriangleAlert).text_color(cx.theme().colors.danger))
                .confirm()
                .ok_text(t!("files.discard_all").to_string())
                .cancel_text(t!("common.cancel").to_string())
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| app.update(cx, |app, cx| app.discard_all(cx)).is_ok())
        });
    }

    pub fn discard_all(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() || tab.changes().is_empty() {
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
            tab.busy = Some(t!("files.discarding").to_string());
            tab.active_toolbar_op = Some(state::ActiveToolbarOperation::DiscardAll);
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let started = Instant::now();
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = bundle.write.discard_all_changes(context).await;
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
                                "discard-all",
                                worktree.display().to_string(),
                                started,
                            );
                            tab.notice = Some(t!("files.discarded").to_string());
                            cx.notify();
                            true
                        }
                        Err(error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                "discard-all",
                                format!("{}: {error}", worktree.display()),
                                started,
                            );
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
                    app.maybe_queue_missing_git_lfs_from_tab_error(&current, cx);
                    app.refresh_tab_after_failure(current, cx);
                }
            });
        })
        .detach();
    }
}

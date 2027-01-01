use super::*;

struct ToolbarGitOpOptions {
    toolbar_op: Option<state::ActiveToolbarOperation>,
    busy_message: String,
    log_detail: String,
    success: Option<String>,
    clear_commit_draft: bool,
    undo_entry: Option<state::RepoUndoEntry>,
    ephemeral_auth: Option<githunk_plugin_api::ResolvedGitHttpAuth>,
}

impl AppShell {
    pub(crate) fn git_lfs_install_command() -> &'static str {
        #[cfg(target_os = "macos")]
        {
            "brew install git-lfs && git lfs install --skip-repo"
        }
        #[cfg(target_os = "windows")]
        {
            "winget install GitHub.GitLFS"
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            "git lfs install --skip-repo"
        }
    }

    pub fn check_repo_git_lfs_on_open(
        &mut self,
        tab: Entity<RepoTab>,
        worktree: PathBuf,
        cx: &mut Context<Self>,
    ) {
        if cfg!(any(test, feature = "test-support")) {
            return;
        }
        if !self.git_lfs_checked_repos.insert(worktree.clone()) {
            return;
        }
        let context = tab
            .read(cx)
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.context.clone())
            .unwrap_or_else(|| githunk_core::RepoContext {
                work_dir: worktree.clone(),
                git_dir: worktree.join(".git"),
                common_dir: worktree.join(".git"),
                parent_stack: Vec::new(),
            });
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let uses_lfs = bundle
                .read
                .repo_uses_git_lfs(context.clone())
                .await
                .unwrap_or(false);
            if !uses_lfs {
                return;
            }
            let missing = !bundle
                .read
                .is_git_lfs_available(context)
                .await
                .unwrap_or(true);
            if !missing {
                return;
            }
            let _ = this.update(cx, |app, cx| {
                if app.active_tab().is_some_and(|active| active == tab)
                    && app.pending_missing_git_lfs.is_none()
                {
                    app.pending_missing_git_lfs = Some(PendingMissingGitLfs {
                        tab,
                        from_error: false,
                    });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn maybe_queue_missing_git_lfs_dialog(
        &mut self,
        tab: &Entity<RepoTab>,
        error: &githunk_backend::BackendError,
        cx: &mut Context<Self>,
    ) -> bool {
        if !githunk_core::error_mentions_git_lfs_stderr(error.stderr_text()) {
            return false;
        }
        self.verify_and_queue_missing_git_lfs_dialog(tab, cx);
        true
    }

    pub fn maybe_queue_missing_git_lfs_from_tab_error(
        &mut self,
        tab: &Entity<RepoTab>,
        cx: &mut Context<Self>,
    ) -> bool {
        let mentions = tab.read(cx).error.as_deref().is_some_and(|text| {
            let lower = text.to_ascii_lowercase();
            lower.contains("git-lfs")
                || lower.contains("'lfs' is not a git command")
                || lower.contains("git lfs")
        });
        if !mentions {
            return false;
        }
        self.verify_and_queue_missing_git_lfs_dialog(tab, cx);
        true
    }

    pub fn verify_and_queue_missing_git_lfs_dialog(
        &mut self,
        tab: &Entity<RepoTab>,
        cx: &mut Context<Self>,
    ) {
        if cfg!(any(test, feature = "test-support")) {
            return;
        }
        let context = {
            let tab_ref = tab.read(cx);
            let worktree = tab_ref.path.clone();
            tab_ref
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.context.clone())
                .unwrap_or_else(|| githunk_core::RepoContext {
                    work_dir: worktree.clone(),
                    git_dir: worktree.join(".git"),
                    common_dir: worktree.join(".git"),
                    parent_stack: Vec::new(),
                })
        };
        let Some(bundle) = self.bundle_for_tab(tab, cx) else {
            return;
        };
        let tab = tab.clone();
        cx.spawn(async move |this, cx| {
            let missing = !bundle
                .read
                .is_git_lfs_available(context)
                .await
                .unwrap_or(true);
            if !missing {
                return;
            }
            let _ = this.update(cx, |app, cx| {
                tab.update(cx, |tab, cx| {
                    tab.error = None;
                    cx.notify();
                });
                app.pending_missing_git_lfs = Some(PendingMissingGitLfs {
                    tab,
                    from_error: true,
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_missing_git_lfs_dialog(
        &mut self,
        pending: PendingMissingGitLfs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};

        let title = t!("git_lfs_missing.title").to_string();
        let description = if pending.from_error {
            t!("git_lfs_missing.description_error").to_string()
        } else {
            t!("git_lfs_missing.description_open").to_string()
        };
        let install_hint = t!("git_lfs_missing.install_hint").to_string();
        let install_cmd = Self::git_lfs_install_command().to_owned();
        let copy_label = t!("git_lfs_missing.copy_command").to_string();
        let copied_notice = t!("git_lfs_missing.copied_notice").to_string();
        let dismiss_label = t!("common.dismiss").to_string();
        let tab = pending.tab;

        window.defer(cx, move |window, cx| {
            let dialog_id = std::rc::Rc::new(std::cell::Cell::new(None));
            let dialog_id_for_copy = dialog_id.clone();
            let opened_id = window.open_dialog(cx, move |dialog, _window, cx| {
                let theme = cx.theme();
                let colors = theme.colors;
                let mono_font = theme.mono_font_family.clone();
                let dialog_id_for_copy = dialog_id_for_copy.clone();
                let copy_cmd = install_cmd.clone();
                let copy_tab = tab.clone();
                let copy_notice = copied_notice.clone();

                let footer = DialogFooter::new()
                    .child(DialogClose::new().trigger({
                        let dismiss_label = dismiss_label.clone();
                        move |button| button.label(dismiss_label.clone())
                    }))
                    .child(
                        DialogAction::new().child(
                            Button::new("git-lfs-copy-install-cmd")
                                .primary()
                                .label(copy_label.clone())
                                .debug_selector(|| "git-lfs-copy-install-cmd".into())
                                .on_click(move |_, window, cx| {
                                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                        copy_cmd.clone(),
                                    ));
                                    copy_tab.update(cx, |tab, cx| {
                                        tab.notice = Some(copy_notice.clone());
                                        cx.notify();
                                    });
                                    if let Some(id) = dialog_id_for_copy.get() {
                                        window.close_dialog_by_id(id, cx);
                                    } else {
                                        window.close_dialog(cx);
                                    }
                                }),
                        ),
                    );

                let body = div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(
                        div()
                            .text_sm()
                            .text_color(colors.muted_foreground)
                            .child(description.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(install_hint.clone()),
                    )
                    .child(
                        div()
                            .px_2p5()
                            .py_2()
                            .rounded_md()
                            .bg(colors.secondary)
                            .border_1()
                            .border_color(colors.border)
                            .font_family(mono_font)
                            .text_xs()
                            .text_color(colors.foreground)
                            .child(install_cmd.clone()),
                    );

                dialog
                    .width(gpui_kit::px(460.0))
                    .title(title.clone())
                    .child(body)
                    .footer(footer)
            });
            dialog_id.set(Some(opened_id));
        });
    }

    pub fn select_and_run_pull_action(
        &mut self,
        action: settings::PullAction,
        cx: &mut Context<Self>,
    ) {
        if self.settings_form.settings.pull_action != action {
            self.settings_form.settings.pull_action = action;
            self.save_settings();
            cx.notify();
        }
        self.run_pull_action(action, cx);
    }

    pub fn run_toolbar_git_operation(
        &mut self,
        tab: Entity<RepoTab>,
        busy_message: String,
        log_detail: String,
        operation: impl FnOnce(
            Rc<githunk_backend::RepoServiceBundle>,
            githunk_core::RepoContext,
        ) -> githunk_backend::BoxFuture<
            'static,
            Result<(), githunk_backend::BackendError>,
        > + 'static,
        success: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.run_toolbar_git_operation_inner(
            tab,
            busy_message,
            log_detail,
            operation,
            success,
            false,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn run_toolbar_git_operation_with_kind(
        &mut self,
        tab: Entity<RepoTab>,
        toolbar_op: Option<state::ActiveToolbarOperation>,
        busy_message: String,
        log_detail: String,
        operation: impl FnOnce(
            Rc<githunk_backend::RepoServiceBundle>,
            githunk_core::RepoContext,
        ) -> githunk_backend::BoxFuture<
            'static,
            Result<(), githunk_backend::BackendError>,
        > + 'static,
        success: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.run_toolbar_git_operation_impl(
            tab,
            ToolbarGitOpOptions {
                toolbar_op,
                busy_message,
                log_detail,
                success,
                clear_commit_draft: false,
                undo_entry: None,
                ephemeral_auth: None,
            },
            operation,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_toolbar_git_operation_with_auth(
        &mut self,
        tab: Entity<RepoTab>,
        toolbar_op: Option<state::ActiveToolbarOperation>,
        busy_message: String,
        log_detail: String,
        ephemeral_auth: Option<githunk_plugin_api::ResolvedGitHttpAuth>,
        operation: impl FnOnce(
            Rc<githunk_backend::RepoServiceBundle>,
            githunk_core::RepoContext,
        ) -> githunk_backend::BoxFuture<
            'static,
            Result<(), githunk_backend::BackendError>,
        > + 'static,
        success: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.run_toolbar_git_operation_impl(
            tab,
            ToolbarGitOpOptions {
                toolbar_op,
                busy_message,
                log_detail,
                success,
                clear_commit_draft: false,
                undo_entry: None,
                ephemeral_auth,
            },
            operation,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn run_toolbar_git_operation_inner(
        &mut self,
        tab: Entity<RepoTab>,
        busy_message: String,
        log_detail: String,
        operation: impl FnOnce(
            Rc<githunk_backend::RepoServiceBundle>,
            githunk_core::RepoContext,
        ) -> githunk_backend::BoxFuture<
            'static,
            Result<(), githunk_backend::BackendError>,
        > + 'static,
        success: Option<String>,
        clear_commit_draft: bool,
        cx: &mut Context<Self>,
    ) {
        self.run_toolbar_git_operation_impl(
            tab,
            ToolbarGitOpOptions {
                toolbar_op: None,
                busy_message,
                log_detail,
                success,
                clear_commit_draft,
                undo_entry: None,
                ephemeral_auth: None,
            },
            operation,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn run_toolbar_git_operation_with_undo(
        &mut self,
        tab: Entity<RepoTab>,
        busy_message: String,
        log_detail: String,
        operation: impl FnOnce(
            Rc<githunk_backend::RepoServiceBundle>,
            githunk_core::RepoContext,
        ) -> githunk_backend::BoxFuture<
            'static,
            Result<(), githunk_backend::BackendError>,
        > + 'static,
        success: Option<String>,
        clear_commit_draft: bool,
        undo_entry: Option<state::RepoUndoEntry>,
        cx: &mut Context<Self>,
    ) {
        self.run_toolbar_git_operation_impl(
            tab,
            ToolbarGitOpOptions {
                toolbar_op: None,
                busy_message,
                log_detail,
                success,
                clear_commit_draft,
                undo_entry,
                ephemeral_auth: None,
            },
            operation,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_toolbar_git_operation_full(
        &mut self,
        tab: Entity<RepoTab>,
        toolbar_op: Option<state::ActiveToolbarOperation>,
        busy_message: String,
        log_detail: String,
        operation: impl FnOnce(
            Rc<githunk_backend::RepoServiceBundle>,
            githunk_core::RepoContext,
        ) -> githunk_backend::BoxFuture<
            'static,
            Result<(), githunk_backend::BackendError>,
        > + 'static,
        success: Option<String>,
        clear_commit_draft: bool,
        undo_entry: Option<state::RepoUndoEntry>,
        cx: &mut Context<Self>,
    ) {
        self.run_toolbar_git_operation_impl(
            tab,
            ToolbarGitOpOptions {
                toolbar_op,
                busy_message,
                log_detail,
                success,
                clear_commit_draft,
                undo_entry,
                ephemeral_auth: None,
            },
            operation,
            cx,
        );
    }

    fn run_toolbar_git_operation_impl(
        &mut self,
        tab: Entity<RepoTab>,
        options: ToolbarGitOpOptions,
        operation: impl FnOnce(
            Rc<githunk_backend::RepoServiceBundle>,
            githunk_core::RepoContext,
        ) -> githunk_backend::BoxFuture<
            'static,
            Result<(), githunk_backend::BackendError>,
        > + 'static,
        cx: &mut Context<Self>,
    ) {
        let ToolbarGitOpOptions {
            toolbar_op,
            busy_message,
            log_detail,
            success,
            clear_commit_draft,
            undo_entry,
            ephemeral_auth,
        } = options;
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let is_push = matches!(toolbar_op, Some(state::ActiveToolbarOperation::Push));
        let Some((id, context, worktree, op_token)) = tab.update(cx, |tab, cx| {
            let context = tab.snapshot.as_ref()?.context.clone();
            let worktree = tab.active_worktree.clone();
            let op_token = if is_push {
                let push_key = tab.current_branch_push_key();
                let push_id = tab.begin_push(push_key, busy_message)?;
                Err(push_id)
            } else {
                if tab.busy.is_some() {
                    return None;
                }
                tab.busy = Some(busy_message);
                tab.active_toolbar_op = toolbar_op;
                tab.generation += 1;
                Ok(tab.begin_operation())
            };
            tab.error = None;
            tab.notice = None;
            cx.notify();
            Some((tab.id, context, worktree, op_token))
        }) else {
            return;
        };
        cx.notify();
        let started = Instant::now();
        let needs_post_head = undo_entry
            .as_ref()
            .is_some_and(|entry| entry.expected_post_head.is_none());
        let pull_mode = if toolbar_op == Some(state::ActiveToolbarOperation::Pull) {
            match log_detail.as_str() {
                "pull-ff" => Some(githunk_core::PullMode::FastForwardIfPossible),
                "pull-ff-only" => Some(githunk_core::PullMode::FastForwardOnly),
                "pull-rebase" => Some(githunk_core::PullMode::Rebase),
                _ => None,
            }
        } else {
            None
        };
        githunk_logger::oplog::repo_action(&worktree, "git-op", &log_detail);
        let app = cx.weak_entity();
        match op_token {
            Ok(generation) => {
                spawn_log_refresh_while_busy(id, generation, cx.weak_entity(), cx);
            }
            Err(push_id) => {
                spawn_log_refresh_while_pushing(id, push_id, cx.weak_entity(), cx);
            }
        }
        cx.spawn(async move |_, cx| {
            let result = operation(Rc::clone(&bundle), context.clone()).await;
            let post_head = if result.is_ok() && needs_post_head {
                resolve_head_hex(&bundle, &context).await
            } else {
                None
            };
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut failed = false;
                let succeeded = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree {
                        return false;
                    }
                    let finished = match op_token {
                        Ok(generation) => {
                            tab.accepts_operation(generation) && tab.finish_operation(generation)
                        }
                        Err(push_id) => tab.finish_push(push_id),
                    };
                    if !finished {
                        return false;
                    }
                    match result {
                        Ok(()) => {
                            app_log::timed("git", "git-op", &log_detail, started);
                            if let Some(mut entry) = undo_entry {
                                if entry.expected_post_head.is_none() {
                                    entry.expected_post_head = post_head;
                                }
                                tab.push_undo_entry(entry);
                            }
                            if clear_commit_draft {
                                tab.clear_commit_draft();
                            }
                            tab.notice = success;
                            cx.notify();
                            true
                        }
                        Err(ref error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                "git-op",
                                format!("{log_detail}: {error}"),
                                started,
                            );
                            tab.error =
                                Some(format_git_remote_error(&error.to_string(), &tab.origin));
                            failed = true;
                            cx.notify();
                            false
                        }
                    }
                });
                if succeeded {
                    app.suppress_watcher_after_internal_op();
                    if matches!(toolbar_op, Some(state::ActiveToolbarOperation::Push)) {
                        app.emit_git_operation_event(
                            githunk_plugin_api::GitOperationKind::PushSuccess,
                            cx,
                        );
                    } else if matches!(toolbar_op, Some(state::ActiveToolbarOperation::Pull)) {
                        app.emit_git_operation_event(
                            githunk_plugin_api::GitOperationKind::PullUpdated,
                            cx,
                        );
                    } else if matches!(
                        toolbar_op,
                        Some(
                            state::ActiveToolbarOperation::AbortRebase
                                | state::ActiveToolbarOperation::AbortMerge
                                | state::ActiveToolbarOperation::AbortCherryPick
                                | state::ActiveToolbarOperation::AbortRevert
                        )
                    ) {
                        app.emit_git_operation_event(
                            githunk_plugin_api::GitOperationKind::OperationAborted,
                            cx,
                        );
                    } else if matches!(
                        toolbar_op,
                        Some(state::ActiveToolbarOperation::ContinueMerge)
                    ) || log_detail.starts_with("merge")
                    {
                        app.emit_git_operation_event(
                            githunk_plugin_api::GitOperationKind::MergeSuccess,
                            cx,
                        );
                    } else if matches!(
                        toolbar_op,
                        Some(state::ActiveToolbarOperation::ContinueCherryPick)
                    ) {
                        app.emit_git_operation_event(
                            githunk_plugin_api::GitOperationKind::CherryPickSuccess,
                            cx,
                        );
                    } else if matches!(
                        toolbar_op,
                        Some(state::ActiveToolbarOperation::ContinueRevert)
                    ) {
                        app.emit_git_operation_event(
                            githunk_plugin_api::GitOperationKind::RevertSuccess,
                            cx,
                        );
                    } else if log_detail.starts_with("checkout") {
                        app.emit_git_operation_event(
                            githunk_plugin_api::GitOperationKind::BranchSwitched,
                            cx,
                        );
                    } else if matches!(toolbar_op, Some(state::ActiveToolbarOperation::Stash))
                        || log_detail.starts_with("stash push")
                    {
                        app.emit_git_operation_event(
                            githunk_plugin_api::GitOperationKind::StashSaved,
                            cx,
                        );
                    } else if matches!(toolbar_op, Some(state::ActiveToolbarOperation::Pop))
                        || log_detail.starts_with("stash pop")
                        || log_detail.starts_with("stash apply")
                    {
                        app.emit_git_operation_event(
                            githunk_plugin_api::GitOperationKind::StashPopped,
                            cx,
                        );
                    } else if matches!(
                        toolbar_op,
                        Some(state::ActiveToolbarOperation::SaveResolved)
                    ) {
                        app.emit_git_operation_event(
                            githunk_plugin_api::GitOperationKind::ConflictResolved,
                            cx,
                        );
                    }
                    if is_push {
                        app.refresh_tab_after_push(current, cx);
                    } else if matches!(toolbar_op, Some(state::ActiveToolbarOperation::Pull)) {
                        app.refresh_tab_inner(current, cx, true, false, true);
                    } else {
                        app.refresh_tab(current, cx);
                    }
                } else if failed {
                    if let Err(error) = &result {
                        let handled_ephemeral = ephemeral_auth.as_ref().is_some_and(|resolved| {
                            app.handle_ephemeral_http_auth_failure(
                                Some(&current),
                                resolved,
                                error.stderr_text(),
                                true,
                                cx,
                            )
                        });
                        let handled_by_dialog = if handled_ephemeral {
                            true
                        } else if log_detail == "push"
                            && githunk_core::is_push_rejected_non_fast_forward_stderr(
                                error.stderr_text(),
                            )
                        {
                            app.queue_push_rejected_dialog(
                                &current,
                                PushRejectedTarget::CurrentBranch,
                                cx,
                            );
                            true
                        } else if log_detail == "push" {
                            app.maybe_queue_remote_branch_prompt(
                                &current,
                                error,
                                RemoteBranchPromptKind::Push,
                                cx,
                            )
                        } else if let Some(mode) = pull_mode {
                            app.maybe_queue_remote_branch_prompt(
                                &current,
                                error,
                                RemoteBranchPromptKind::Pull { mode },
                                cx,
                            )
                        } else {
                            false
                        };
                        let queued_lfs_check = !handled_ephemeral
                            && app.maybe_queue_missing_git_lfs_dialog(&current, error, cx);
                        if !handled_by_dialog && !queued_lfs_check {
                            let lower = error.to_string().to_lowercase();
                            if lower.contains("conflict") || lower.contains("冲突") {
                                app.emit_git_operation_event(
                                    githunk_plugin_api::GitOperationKind::MergeConflict,
                                    cx,
                                );
                            } else {
                                app.emit_git_operation_event(
                                    githunk_plugin_api::GitOperationKind::OperationFailed,
                                    cx,
                                );
                            }
                        }
                    }
                    if is_push {
                        app.refresh_tab_after_push(current, cx);
                    } else {
                        app.refresh_tab_after_failure(current, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn undo_active(&mut self, cx: &mut Context<Self>) {
        self.undo_active_with_window(None, cx);
    }

    pub fn undo_active_with_window(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let precheck = {
            let tab_ref = tab.read(cx);
            if tab_ref.busy.is_some() {
                return;
            }
            let Some(entry) = tab_ref.peek_undo() else {
                return;
            };
            let current_head = tab_ref
                .snapshot
                .as_ref()
                .and_then(|s| s.head)
                .map(|oid| githunk_core::oid_hex(&oid));
            let has_worktree_changes = !tab_ref.changes().is_empty();
            (
                entry.label.clone(),
                state::validate_undo_preconditions(
                    entry.expected_head_for_undo(),
                    current_head.as_deref(),
                    has_worktree_changes,
                    entry.action.requires_clean_worktree_check(),
                ),
            )
        };
        match precheck.1 {
            state::UndoPrecheck::Proceed => self.run_undo_or_redo(true, cx),
            state::UndoPrecheck::HeadMovedExternally => {
                tab.update(cx, |tab, cx| {
                    tab.error = Some(t!("undo.head_moved_externally").to_string());
                    cx.notify();
                });
                cx.notify();
            }
            state::UndoPrecheck::NeedsDirtyConfirmation => {
                if let Some(window) = window {
                    let app = cx.entity().downgrade();
                    let action_label = precheck.0;
                    window.open_alert_dialog(cx, move |alert, _window, cx| {
                        let app = app.clone();
                        alert
                            .title(t!("undo.dirty_confirm_title").to_string())
                            .description(
                                t!("undo.dirty_confirm_description", action = &action_label)
                                    .to_string(),
                            )
                            .icon(
                                Icon::new(AssetIconName::TriangleAlert)
                                    .text_color(cx.theme().colors.danger),
                            )
                            .confirm()
                            .ok_text(t!("undo.dirty_confirm_ok").to_string())
                            .cancel_text(t!("common.cancel").to_string())
                            .ok_variant(ButtonVariant::Danger)
                            .on_ok(move |_, _, cx| {
                                app.update(cx, |app, cx| app.run_undo_or_redo(true, cx))
                                    .is_ok()
                            })
                    });
                } else {
                    tab.update(cx, |tab, cx| {
                        tab.error = Some(t!("undo.dirty_worktree_blocked").to_string());
                        cx.notify();
                    });
                    cx.notify();
                }
            }
        }
    }

    pub fn redo_active(&mut self, cx: &mut Context<Self>) {
        self.run_undo_or_redo(false, cx);
    }

    pub(crate) fn run_undo_or_redo(&mut self, is_undo: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree, generation, entry)) = tab.update(cx, |tab, cx| {
            if tab.busy.is_some() {
                return None;
            }
            let context = tab.snapshot.as_ref()?.context.clone();
            let entry = if is_undo {
                tab.pop_undo()?
            } else {
                tab.pop_redo()?
            };
            let worktree = tab.active_worktree.clone();
            tab.busy = Some(if is_undo {
                t!("toolbar.undoing", action = &entry.label).to_string()
            } else {
                t!("toolbar.redoing", action = &entry.label).to_string()
            });
            tab.active_toolbar_op = Some(if is_undo {
                state::ActiveToolbarOperation::Undo
            } else {
                state::ActiveToolbarOperation::Redo
            });
            tab.error = None;
            tab.notice = None;
            tab.generation += 1;
            cx.notify();
            Some((tab.id, context, worktree, tab.begin_operation(), entry))
        }) else {
            return;
        };
        cx.notify();
        let started = Instant::now();
        let op_name = if is_undo { "undo" } else { "redo" };
        let log_detail = format!("{op_name} {}", entry.label);
        githunk_logger::oplog::repo_action(&worktree, op_name, &log_detail);
        let app = cx.weak_entity();
        spawn_log_refresh_while_busy(id, generation, cx.weak_entity(), cx);
        let action = entry.action.clone();
        let expected_head = is_undo
            .then(|| entry.expected_head_for_undo().map(str::to_owned))
            .flatten();
        cx.spawn(async move |_, cx| {
            let result = if let Some(expected) = expected_head.as_deref()
                && resolve_head_hex(&bundle, &context).await.as_deref() != Some(expected)
            {
                Err(githunk_backend::BackendError::Git(
                    t!("undo.head_moved_externally").to_string(),
                ))
            } else {
                execute_undo_action(&bundle, &context, &action, is_undo).await
            };
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut failed = false;
                let succeeded = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree || !tab.accepts_operation(generation) {
                        return false;
                    }
                    if !tab.finish_operation(generation) {
                        return false;
                    }
                    match result {
                        Ok(()) => {
                            app_log::timed("git", op_name, &log_detail, started);
                            let label = entry.label.clone();
                            if is_undo {
                                if let state::RepoUndoAction::Commit { ref message, .. } =
                                    entry.action
                                    && !message.trim().is_empty()
                                {
                                    tab.set_commit_message(message.clone());
                                }
                                tab.push_redo_entry(entry);
                                tab.notice = Some(t!("toolbar.undone", action = label).to_string());
                            } else {
                                if matches!(entry.action, state::RepoUndoAction::Commit { .. }) {
                                    tab.clear_commit_draft();
                                }
                                tab.push_undo_only(entry);
                                tab.notice = Some(t!("toolbar.redone", action = label).to_string());
                            }
                            cx.notify();
                            true
                        }
                        Err(error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                op_name,
                                format!("{log_detail}: {error}"),
                                started,
                            );
                            if is_undo {
                                tab.push_undo_only(entry);
                            } else {
                                tab.push_redo_entry(entry);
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
                cx.notify();
            });
        })
        .detach();
    }
}

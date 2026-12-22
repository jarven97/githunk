use super::*;

impl AppShell {
    pub fn switch_branch(&mut self, branch: String, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        if let Some((tab_id, path)) = self.worktree_for_branch(&tab, &branch, cx) {
            self.switch_worktree(tab_id, path, cx);
            return;
        }
        let prev_target = {
            let tab = tab.read(cx);
            let Some(snapshot) = tab.snapshot.as_ref() else {
                return;
            };
            if snapshot.branch.as_str() == branch.as_str() {
                return;
            }
            current_checkout_target(snapshot)
        };
        let log_detail = format!("switch {branch}");
        let undo_entry = prev_target.map(|prev_target| state::RepoUndoEntry {
            label: format!("{} {branch}", t!("toolbar.branch")),
            expected_post_head: None,
            action: state::RepoUndoAction::Checkout {
                prev_target,
                next_target: state::CheckoutTarget::Branch(branch.clone()),
            },
        });
        self.run_toolbar_git_operation_full(
            tab,
            Some(state::ActiveToolbarOperation::Branch),
            t!("commit.switching_branch").to_string(),
            log_detail,
            move |bundle, context| {
                Box::pin(async move { bundle.write.checkout_branch(context, branch).await })
            },
            Some(t!("commit.branch_switched").to_string()),
            false,
            undo_entry,
            cx,
        );
    }

    pub fn checkout_local_branch_ref(&mut self, branch: String, cx: &mut Context<Self>) {
        self.switch_branch(branch, cx);
    }

    pub fn checkout_remote_branch_ref(
        &mut self,
        remote_branch: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.checkout_remote_branch_for_tab(tab, remote_branch, window, cx);
    }

    pub fn checkout_remote_branch_for_tab(
        &mut self,
        tab: Entity<RepoTab>,
        remote_branch: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (plan, fast_forward_check, worktree, generation) = {
            let tab_ref = tab.read(cx);
            if tab_ref.busy.is_some() {
                return false;
            }
            let Some(snapshot) = tab_ref.snapshot.as_ref() else {
                return false;
            };
            let plan = ui::sidebar::resolve_remote_branch_double_click(snapshot, &remote_branch);
            let fast_forward_check = match &plan {
                Some(ui::sidebar::RemoteBranchDoubleClickPlan::PromptDiverged {
                    local_branch,
                    remote_branch,
                    ..
                }) if snapshot.changes.is_empty() => snapshot
                    .ref_tip(local_branch)
                    .zip(snapshot.ref_tip(remote_branch))
                    .map(|(local_oid, remote_oid)| {
                        (snapshot.context.clone(), local_oid, remote_oid)
                    }),
                _ => None,
            };
            (
                plan,
                fast_forward_check,
                tab_ref.active_worktree.clone(),
                tab_ref.generation,
            )
        };
        let Some(plan) = plan else {
            return false;
        };
        match plan {
            ui::sidebar::RemoteBranchDoubleClickPlan::CreateTracking {
                local_branch,
                remote_branch,
            } => self.execute_remote_branch_checkout(
                tab,
                remote_branch,
                local_branch,
                true,
                false,
                cx,
            ),
            ui::sidebar::RemoteBranchDoubleClickPlan::SwitchExisting {
                local_branch,
                already_checked_out,
            } => {
                if already_checked_out {
                    return false;
                }
                self.execute_remote_branch_checkout(
                    tab,
                    remote_branch,
                    local_branch,
                    false,
                    false,
                    cx,
                )
            }
            ui::sidebar::RemoteBranchDoubleClickPlan::PromptDiverged {
                local_branch,
                remote_branch,
                local_short_oid,
                remote_short_oid,
                already_checked_out,
            } => {
                if let Some((context, local_oid, remote_oid)) = fast_forward_check {
                    let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
                        return false;
                    };
                    let window_handle = window.window_handle();
                    let app = cx.weak_entity();
                    cx.spawn(async move |_, cx| {
                        let can_fast_forward = bundle
                            .read
                            .is_ancestor_oid(context, local_oid, remote_oid)
                            .await
                            .unwrap_or(false);
                        if can_fast_forward {
                            let _ = app.update(cx, |app, cx| {
                                let is_current = {
                                    let tab_ref = tab.read(cx);
                                    tab_ref.active_worktree == worktree
                                        && tab_ref.generation == generation
                                };
                                if is_current {
                                    app.execute_remote_branch_checkout(
                                        tab,
                                        remote_branch,
                                        local_branch,
                                        false,
                                        true,
                                        cx,
                                    );
                                }
                            });
                        } else {
                            let _ = window_handle.update(cx, |_, window, cx| {
                                let _ = app.update(cx, |app, cx| {
                                    let is_current = {
                                        let tab_ref = tab.read(cx);
                                        tab_ref.active_worktree == worktree
                                            && tab_ref.generation == generation
                                    };
                                    if is_current {
                                        app.open_diverged_remote_checkout_dialog(
                                            tab,
                                            remote_branch,
                                            local_branch,
                                            local_short_oid,
                                            remote_short_oid,
                                            already_checked_out,
                                            window,
                                            cx,
                                        );
                                    }
                                });
                            });
                        }
                    })
                    .detach();
                    return true;
                }
                self.open_diverged_remote_checkout_dialog(
                    tab,
                    remote_branch,
                    local_branch,
                    local_short_oid,
                    remote_short_oid,
                    already_checked_out,
                    window,
                    cx,
                );
                true
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn open_diverged_remote_checkout_dialog(
        &mut self,
        tab: Entity<RepoTab>,
        remote_branch: String,
        local_branch: String,
        local_short_oid: String,
        remote_short_oid: String,
        already_checked_out: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
        let app = cx.weak_entity();
        let title = t!("remote_checkout.diverged_title", local = &local_branch).to_string();
        let description = t!(
            "remote_checkout.diverged_description",
            local = &local_branch,
            local_oid = &local_short_oid,
            remote = &remote_branch,
            remote_oid = &remote_short_oid
        )
        .to_string();
        let reset_label = t!("remote_checkout.reset_local").to_string();
        let switch_label = t!("remote_checkout.switch_local", local = &local_branch).to_string();
        let cancel_label = t!("common.cancel").to_string();

        window.defer(cx, move |window, cx| {
            let reset_app = app.clone();
            let reset_tab = tab.clone();
            let reset_remote = remote_branch.clone();
            let reset_local = local_branch.clone();
            let switch_app = app.clone();
            let switch_tab = tab.clone();
            let switch_remote = remote_branch.clone();
            let switch_local = local_branch.clone();

            let dialog_id = std::rc::Rc::new(std::cell::Cell::new(None));
            let dialog_id_for_switch = dialog_id.clone();
            let opened_id = window.open_dialog(cx, move |dialog, _window, cx| {
                let dialog_id_for_switch = dialog_id_for_switch.clone();
                let colors = cx.theme().colors;
                let reset_app = reset_app.clone();
                let reset_tab = reset_tab.clone();
                let reset_remote = reset_remote.clone();
                let reset_local = reset_local.clone();
                let switch_app = switch_app.clone();
                let switch_tab = switch_tab.clone();
                let switch_remote = switch_remote.clone();
                let switch_local = switch_local.clone();

                let mut footer = DialogFooter::new().child(DialogClose::new().trigger({
                    let cancel_label = cancel_label.clone();
                    move |button| button.label(cancel_label.clone())
                }));
                if !already_checked_out {
                    footer = footer.child(
                        Button::new("remote-checkout-switch-local")
                            .secondary()
                            .label(switch_label.clone())
                            .debug_selector(|| "remote-checkout-switch-local".into())
                            .on_click({
                                let switch_app = switch_app.clone();
                                let switch_tab = switch_tab.clone();
                                let switch_remote = switch_remote.clone();
                                let switch_local = switch_local.clone();
                                let dialog_id_for_switch = dialog_id_for_switch.clone();
                                move |_, window, cx| {
                                    if let Some(id) = dialog_id_for_switch.get() {
                                        window.close_dialog_by_id(id, cx);
                                    } else {
                                        window.close_dialog(cx);
                                    }
                                    switch_app
                                        .update(cx, |app, cx| {
                                            app.execute_remote_branch_checkout(
                                                switch_tab.clone(),
                                                switch_remote.clone(),
                                                switch_local.clone(),
                                                false,
                                                false,
                                                cx,
                                            );
                                        })
                                        .ok();
                                }
                            }),
                    );
                }
                footer = footer.child(
                    DialogAction::new().child(
                        Button::new("remote-checkout-reset-local")
                            .danger()
                            .label(reset_label.clone())
                            .debug_selector(|| "remote-checkout-reset-local".into()),
                    ),
                );

                dialog
                    .title(title.clone())
                    .child(
                        div()
                            .debug_selector(|| "remote-checkout-diverged-dialog".into())
                            .text_sm()
                            .text_color(colors.muted_foreground)
                            .child(description.clone()),
                    )
                    .footer(footer)
                    .on_ok(move |_, _, cx| {
                        reset_app
                            .update(cx, |app, cx| {
                                app.execute_remote_branch_checkout(
                                    reset_tab.clone(),
                                    reset_remote.clone(),
                                    reset_local.clone(),
                                    false,
                                    true,
                                    cx,
                                )
                            })
                            .unwrap_or(false)
                    })
            });
            dialog_id.set(Some(opened_id));
        });
    }

    pub fn execute_remote_branch_checkout(
        &mut self,
        tab: Entity<RepoTab>,
        remote_branch: String,
        local_branch: String,
        create_tracking: bool,
        reset_to_remote: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if !create_tracking
            && !reset_to_remote
            && let Some((tab_id, path)) = self.worktree_for_branch(&tab, &local_branch, cx)
        {
            self.switch_worktree(tab_id, path, cx);
            return true;
        }
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return false;
        };
        let Some((id, worktree, context, generation)) = tab.update(cx, |tab, cx| {
            if tab.busy.is_some() {
                return None;
            }
            let snapshot = tab.snapshot.as_ref()?;
            let context = snapshot.context.clone();
            let worktree = tab.active_worktree.clone();
            tab.busy = Some(t!("commit.switching_branch").to_string());
            tab.active_toolbar_op = Some(state::ActiveToolbarOperation::Branch);
            tab.error = None;
            tab.notice = None;
            tab.generation += 1;
            cx.notify();
            Some((tab.id, worktree, context, tab.begin_operation()))
        }) else {
            return false;
        };
        githunk_logger::oplog::repo_action(
            &worktree,
            "git-op",
            &format!(
                "{} remote {remote_branch} -> {local_branch}",
                if reset_to_remote { "reset" } else { "checkout" }
            ),
        );
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = if reset_to_remote {
                bundle
                    .write
                    .reset_branch_to_remote(context, remote_branch, local_branch.clone())
                    .await
            } else {
                bundle
                    .write
                    .checkout_remote_branch(
                        context,
                        remote_branch,
                        local_branch.clone(),
                        create_tracking,
                    )
                    .await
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
                            tab.notice = Some(if reset_to_remote {
                                t!("remote_checkout.reset_complete", local = &local_branch)
                                    .to_string()
                            } else {
                                t!("commit.branch_switched").to_string()
                            });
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
                        githunk_plugin_api::GitOperationKind::BranchSwitched,
                        cx,
                    );
                    app.refresh_tab(current, cx);
                } else if failed {
                    app.maybe_queue_missing_git_lfs_from_tab_error(&current, cx);
                    app.refresh_tab_after_failure(current, cx);
                }
                cx.notify();
            });
        })
        .detach();
        true
    }
}

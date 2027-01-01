use super::*;

impl AppShell {
    pub fn run_pull_action(&mut self, action: settings::PullAction, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let mode = action.to_pull_mode();
        let remote_auth::PreparedRemoteAuth::Proceed(resolved_auth) =
            self.prepare_https_auth_for_tab_remote(&tab, None, cx)
        else {
            return;
        };
        let op_auth = resolved_auth.clone();
        self.run_toolbar_git_operation_with_auth(
            tab,
            Some(state::ActiveToolbarOperation::Pull),
            action.busy_message(),
            action.log_label().to_owned(),
            resolved_auth,
            move |bundle, context| {
                let write =
                    remote_auth::write_service_for_ephemeral_auth(&bundle, op_auth.as_ref());
                Box::pin(async move { write.pull_with_mode(context, mode).await })
            },
            Some(action.success_message()),
            cx,
        );
    }

    pub fn run_push_action(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let remote_auth::PreparedRemoteAuth::Proceed(resolved_auth) =
            self.prepare_https_auth_for_tab_remote(&tab, None, cx)
        else {
            return;
        };
        let op_auth = resolved_auth.clone();
        self.run_toolbar_git_operation_with_auth(
            tab,
            Some(state::ActiveToolbarOperation::Push),
            t!("commit.pushing").to_string(),
            "push".to_owned(),
            resolved_auth,
            move |bundle, context| {
                let write =
                    remote_auth::write_service_for_ephemeral_auth(&bundle, op_auth.as_ref());
                Box::pin(async move { write.push(context).await })
            },
            Some(t!("commit.push_complete").to_string()),
            cx,
        );
    }

    pub fn run_force_push_for_tab(
        &mut self,
        tab: Entity<RepoTab>,
        target: PushRejectedTarget,
        cx: &mut Context<Self>,
    ) {
        match target {
            PushRejectedTarget::Branch {
                remote,
                local_branch,
                remote_branch,
            } => {
                let log_detail = format!("push --force {remote} {local_branch}:{remote_branch}");
                let remote_auth::PreparedRemoteAuth::Proceed(resolved_auth) =
                    self.prepare_https_auth_for_tab_remote(&tab, Some(&remote), cx)
                else {
                    return;
                };
                let op_auth = resolved_auth.clone();
                self.run_toolbar_git_operation_with_auth(
                    tab,
                    Some(state::ActiveToolbarOperation::Push),
                    t!("push_rejected.force_pushing").to_string(),
                    log_detail,
                    resolved_auth,
                    move |bundle, context| {
                        let write = remote_auth::write_service_for_ephemeral_auth(
                            &bundle,
                            op_auth.as_ref(),
                        );
                        Box::pin(async move {
                            write
                                .push_branch_force(context, remote, local_branch, remote_branch)
                                .await
                        })
                    },
                    Some(t!("push_rejected.force_push_complete").to_string()),
                    cx,
                );
            }
            PushRejectedTarget::Tag { remote, tag } => {
                let log_detail = format!("push --force {remote} refs/tags/{tag}");
                let remote_auth::PreparedRemoteAuth::Proceed(resolved_auth) =
                    self.prepare_https_auth_for_tab_remote(&tab, Some(&remote), cx)
                else {
                    return;
                };
                let op_auth = resolved_auth.clone();
                self.run_toolbar_git_operation_with_auth(
                    tab,
                    Some(state::ActiveToolbarOperation::Push),
                    t!("push_rejected.force_pushing").to_string(),
                    log_detail,
                    resolved_auth,
                    move |bundle, context| {
                        let write = remote_auth::write_service_for_ephemeral_auth(
                            &bundle,
                            op_auth.as_ref(),
                        );
                        Box::pin(async move { write.push_tag_force(context, remote, tag).await })
                    },
                    Some(t!("push_rejected.force_push_complete").to_string()),
                    cx,
                );
            }
            PushRejectedTarget::CurrentBranch => {
                let remote_auth::PreparedRemoteAuth::Proceed(resolved_auth) =
                    self.prepare_https_auth_for_tab_remote(&tab, None, cx)
                else {
                    return;
                };
                let op_auth = resolved_auth.clone();
                self.run_toolbar_git_operation_with_auth(
                    tab,
                    Some(state::ActiveToolbarOperation::Push),
                    t!("push_rejected.force_pushing").to_string(),
                    "push --force".to_owned(),
                    resolved_auth,
                    move |bundle, context| {
                        let write = remote_auth::write_service_for_ephemeral_auth(
                            &bundle,
                            op_auth.as_ref(),
                        );
                        Box::pin(async move { write.push_force(context).await })
                    },
                    Some(t!("push_rejected.force_push_complete").to_string()),
                    cx,
                );
            }
        }
    }

    pub fn run_pull_after_push_rejected(
        &mut self,
        tab: Entity<RepoTab>,
        target: PushRejectedTarget,
        cx: &mut Context<Self>,
    ) {
        match target {
            PushRejectedTarget::Branch {
                remote,
                local_branch,
                remote_branch,
            } => {
                let log_detail = format!("fetch {remote} {remote_branch}:{local_branch}");
                let remote_auth::PreparedRemoteAuth::Proceed(resolved_auth) =
                    self.prepare_https_auth_for_tab_remote(&tab, Some(&remote), cx)
                else {
                    return;
                };
                let op_auth = resolved_auth.clone();
                self.run_toolbar_git_operation_with_auth(
                    tab,
                    Some(state::ActiveToolbarOperation::Pull),
                    t!("commit.pulling").to_string(),
                    log_detail,
                    resolved_auth,
                    move |bundle, context| {
                        let write = remote_auth::write_service_for_ephemeral_auth(
                            &bundle,
                            op_auth.as_ref(),
                        );
                        Box::pin(async move {
                            write
                                .pull_branch(context, remote, remote_branch, local_branch)
                                .await
                        })
                    },
                    Some(t!("commit.pull_complete").to_string()),
                    cx,
                );
            }
            PushRejectedTarget::CurrentBranch => {
                let action = match self.settings_form.settings.pull_action {
                    settings::PullAction::FetchAll => settings::PullAction::FastForwardIfPossible,
                    other => other,
                };
                let mode = action.to_pull_mode();
                let remote_auth::PreparedRemoteAuth::Proceed(resolved_auth) =
                    self.prepare_https_auth_for_tab_remote(&tab, None, cx)
                else {
                    return;
                };
                let op_auth = resolved_auth.clone();
                self.run_toolbar_git_operation_with_auth(
                    tab,
                    Some(state::ActiveToolbarOperation::Pull),
                    action.busy_message(),
                    action.log_label().to_owned(),
                    resolved_auth,
                    move |bundle, context| {
                        let write = remote_auth::write_service_for_ephemeral_auth(
                            &bundle,
                            op_auth.as_ref(),
                        );
                        Box::pin(async move { write.pull_with_mode(context, mode).await })
                    },
                    Some(action.success_message()),
                    cx,
                );
            }
            PushRejectedTarget::Tag { .. } => {}
        }
    }

    pub fn queue_push_rejected_dialog(
        &mut self,
        tab: &Entity<RepoTab>,
        target: PushRejectedTarget,
        cx: &mut Context<Self>,
    ) {
        tab.update(cx, |tab, cx| {
            tab.error = None;
            cx.notify();
        });
        self.pending_push_rejected = Some(PendingPushRejected {
            tab: tab.clone(),
            target,
        });
    }

    pub fn open_push_rejected_dialog(
        &mut self,
        pending: PendingPushRejected,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
        let app = cx.weak_entity();
        let is_tag = matches!(pending.target, PushRejectedTarget::Tag { .. });
        let title = if is_tag {
            t!("push_rejected.title_tag").to_string()
        } else {
            t!("push_rejected.title").to_string()
        };
        let description = match &pending.target {
            PushRejectedTarget::Branch {
                remote,
                local_branch,
                remote_branch,
            } => t!(
                "push_rejected.description_branch",
                remote = remote,
                local = local_branch,
                remote_branch = remote_branch
            )
            .to_string(),
            PushRejectedTarget::Tag { remote, tag } => {
                t!("push_rejected.description_tag", remote = remote, tag = tag).to_string()
            }
            PushRejectedTarget::CurrentBranch => t!("push_rejected.description").to_string(),
        };
        let pull_label = t!("push_rejected.pull").to_string();
        let force_push_label = t!("push_rejected.force_push").to_string();
        let cancel_label = t!("common.cancel").to_string();
        let tab = pending.tab;
        let target = pending.target;

        window.defer(cx, move |window, cx| {
            let pull_app = app.clone();
            let pull_tab = tab.clone();
            let pull_target = target.clone();
            let force_app = app.clone();
            let force_tab = tab.clone();
            let force_target = target.clone();

            let dialog_id = std::rc::Rc::new(std::cell::Cell::new(None));
            let dialog_id_for_pull = dialog_id.clone();
            let opened_id = window.open_dialog(cx, move |dialog, _window, cx| {
                let dialog_id_for_pull = dialog_id_for_pull.clone();
                let colors = cx.theme().colors;
                let pull_app = pull_app.clone();
                let pull_tab = pull_tab.clone();
                let pull_target = pull_target.clone();
                let force_app = force_app.clone();
                let force_tab = force_tab.clone();
                let force_target = force_target.clone();

                let footer = DialogFooter::new()
                    .child(DialogClose::new().trigger({
                        let cancel_label = cancel_label.clone();
                        move |button| button.label(cancel_label.clone())
                    }))
                    .when(!is_tag, |footer| {
                        footer.child(
                            Button::new("push-rejected-pull")
                                .secondary()
                                .label(pull_label.clone())
                                .debug_selector(|| "push-rejected-pull".into())
                                .on_click({
                                    let pull_app = pull_app.clone();
                                    let pull_tab = pull_tab.clone();
                                    let pull_target = pull_target.clone();
                                    let dialog_id_for_pull = dialog_id_for_pull.clone();
                                    move |_, window, cx| {
                                        if let Some(id) = dialog_id_for_pull.get() {
                                            window.close_dialog_by_id(id, cx);
                                        } else {
                                            window.close_dialog(cx);
                                        }
                                        pull_app
                                            .update(cx, |app, cx| {
                                                app.run_pull_after_push_rejected(
                                                    pull_tab.clone(),
                                                    pull_target.clone(),
                                                    cx,
                                                );
                                            })
                                            .ok();
                                    }
                                }),
                        )
                    })
                    .child(
                        DialogAction::new().child(
                            Button::new("push-rejected-force-push")
                                .danger()
                                .label(force_push_label.clone())
                                .debug_selector(|| "push-rejected-force-push".into()),
                        ),
                    );

                dialog
                    .title(title.clone())
                    .child(
                        div()
                            .debug_selector(|| "push-rejected-dialog".into())
                            .text_sm()
                            .text_color(colors.muted_foreground)
                            .child(description.clone()),
                    )
                    .footer(footer)
                    .on_ok(move |_, _, cx| {
                        force_app
                            .update(cx, |app, cx| {
                                app.run_force_push_for_tab(
                                    force_tab.clone(),
                                    force_target.clone(),
                                    cx,
                                );
                            })
                            .is_ok()
                    })
            });
            dialog_id.set(Some(opened_id));
        });
    }

    pub fn run_pull_with_remote_branch(
        &mut self,
        tab: Entity<RepoTab>,
        mode: githunk_core::PullMode,
        remote: String,
        remote_branch: String,
        local_branch: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let log_detail = format!("pull {remote} {remote_branch}");
        let remote_auth::PreparedRemoteAuth::Proceed(resolved_auth) =
            self.prepare_https_auth_for_tab_remote(&tab, Some(&remote), cx)
        else {
            return;
        };
        let op_auth = resolved_auth.clone();
        self.run_toolbar_git_operation_with_auth(
            tab,
            Some(state::ActiveToolbarOperation::Pull),
            t!("commit.pulling").to_string(),
            log_detail,
            resolved_auth,
            move |bundle, context| {
                let write =
                    remote_auth::write_service_for_ephemeral_auth(&bundle, op_auth.as_ref());
                Box::pin(async move {
                    write
                        .pull_from_remote_branch_and_track(
                            context,
                            mode,
                            remote,
                            remote_branch,
                            local_branch,
                        )
                        .await
                })
            },
            Some(t!("commit.pull_complete").to_string()),
            cx,
        );
    }

    pub fn run_push_with_remote_branch(
        &mut self,
        tab: Entity<RepoTab>,
        remote: String,
        local_branch: String,
        remote_branch: String,
        cx: &mut Context<Self>,
    ) {
        let log_detail = format!("push -u {remote} {local_branch}:{remote_branch}");
        let remote_auth::PreparedRemoteAuth::Proceed(resolved_auth) =
            self.prepare_https_auth_for_tab_remote(&tab, Some(&remote), cx)
        else {
            return;
        };
        let op_auth = resolved_auth.clone();
        self.run_toolbar_git_operation_with_auth(
            tab,
            Some(state::ActiveToolbarOperation::Push),
            t!("commit.pushing").to_string(),
            log_detail,
            resolved_auth,
            move |bundle, context| {
                let write =
                    remote_auth::write_service_for_ephemeral_auth(&bundle, op_auth.as_ref());
                Box::pin(async move {
                    write
                        .push_to_remote_branch_and_track(
                            context,
                            remote,
                            local_branch,
                            remote_branch,
                        )
                        .await
                })
            },
            Some(t!("commit.push_complete").to_string()),
            cx,
        );
    }

    pub fn maybe_queue_remote_branch_prompt(
        &mut self,
        tab: &Entity<RepoTab>,
        error: &githunk_backend::BackendError,
        kind: RemoteBranchPromptKind,
        cx: &mut Context<Self>,
    ) -> bool {
        let stderr = error.stderr_text();
        let matches_error = match kind {
            RemoteBranchPromptKind::Pull { .. } => {
                githunk_core::is_pull_no_tracking_information_stderr(stderr)
            }
            RemoteBranchPromptKind::Push => {
                githunk_core::is_push_no_upstream_branch_stderr(stderr)
                    || githunk_core::is_push_upstream_branch_mismatch_stderr(stderr)
            }
        };
        if !matches_error {
            return false;
        }
        let can_prompt = tab.read(cx).snapshot.as_ref().is_some_and(|s| match kind {
            RemoteBranchPromptKind::Pull { .. } => !s.remotes.is_empty(),
            RemoteBranchPromptKind::Push => {
                !s.remotes.is_empty() && !s.branch.is_empty() && s.branch != "HEAD"
            }
        });
        if !can_prompt {
            return false;
        }
        tab.update(cx, |tab, cx| {
            tab.error = None;
            cx.notify();
        });
        self.pending_remote_branch_prompt = Some(PendingRemoteBranchPrompt {
            tab: tab.clone(),
            kind,
        });
        true
    }

    pub fn open_remote_branch_tracking_dialog(
        &mut self,
        pending: PendingRemoteBranchPrompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
        use gpui_kit::component::input::Input;

        let tab = pending.tab;
        let kind = pending.kind;
        let (remotes, local_branch, is_local_branch, existing_upstream) = {
            let tab_ref = tab.read(cx);
            let Some(snapshot) = tab_ref.snapshot.as_ref() else {
                return;
            };
            let local_branch = snapshot.branch.clone();
            let is_local_branch = !local_branch.is_empty()
                && local_branch != "HEAD"
                && snapshot.branches.iter().any(|b| b.as_ref() == local_branch);
            let existing_upstream = snapshot
                .branch_upstreams
                .iter()
                .find(|(b, _)| b.as_ref() == local_branch)
                .map(|(_, u)| u.to_string());
            (
                snapshot.remotes.clone(),
                local_branch,
                is_local_branch,
                existing_upstream,
            )
        };
        if matches!(kind, RemoteBranchPromptKind::Push) && !is_local_branch {
            return;
        }
        let Some(default_remote) = default_pull_remote_name(&remotes) else {
            return;
        };

        let remote_names: Vec<String> = remotes.iter().map(|r| r.name.clone()).collect();
        let remote_items = branch_switcher_items(&remote_names);
        let default_remote_index = remote_names
            .iter()
            .position(|name| name == &default_remote)
            .map(|index| IndexPath::default().row(index))
            .into_iter()
            .collect::<Vec<_>>();
        let remote_combobox = cx.new(|cx| {
            ComboboxState::new(
                SearchableVec::new(remote_items),
                default_remote_index,
                window,
                cx,
            )
            .multiple(false)
            .searchable(remote_names.len() > 5)
        });

        let (
            key_prefix,
            dialog_selector,
            branch_input_id,
            submit_id,
            title,
            description,
            submit_label,
        ) = match kind {
            RemoteBranchPromptKind::Pull { .. } => (
                "pull_no_tracking",
                "pull-no-tracking-dialog",
                "pull-no-tracking-branch-input",
                "pull-no-tracking-submit",
                t!("pull_no_tracking.title").to_string(),
                if is_local_branch {
                    t!("pull_no_tracking.description", local = &local_branch).to_string()
                } else {
                    t!("pull_no_tracking.description_detached").to_string()
                },
                if is_local_branch {
                    t!("pull_no_tracking.submit").to_string()
                } else {
                    t!("pull_no_tracking.submit_detached").to_string()
                },
            ),
            RemoteBranchPromptKind::Push => {
                let (title, description) = if let Some(upstream) = existing_upstream.as_deref() {
                    (
                        t!("push_upstream_mismatch.title").to_string(),
                        t!(
                            "push_upstream_mismatch.description",
                            local = &local_branch,
                            upstream = upstream
                        )
                        .to_string(),
                    )
                } else {
                    (
                        t!("push_no_upstream.title").to_string(),
                        t!("push_no_upstream.description", local = &local_branch).to_string(),
                    )
                };
                (
                    "push_no_upstream",
                    "push-no-upstream-dialog",
                    "push-no-upstream-branch-input",
                    "push-no-upstream-submit",
                    title,
                    description,
                    t!("push_no_upstream.submit").to_string(),
                )
            }
        };

        let branch_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!(format!("{key_prefix}.branch_placeholder")).to_string())
        });
        if is_local_branch {
            branch_input.update(cx, |input, cx| {
                input.set_value(local_branch.clone(), window, cx);
            });
        }

        let selected_remote = cx.new(|_| default_remote.clone());
        let remote_sub = cx.subscribe(&remote_combobox, {
            let selected_remote = selected_remote.clone();
            move |_, _, event: &ComboboxEvent<SearchableVec<BranchSwitcherItem>>, cx| {
                if let ComboboxEvent::Change(values) = event
                    && let Some(next_remote) = values.first()
                {
                    let next_remote = next_remote.clone();
                    selected_remote.update(cx, |slot, cx| {
                        *slot = next_remote;
                        cx.notify();
                    });
                }
            }
        });

        let validation_error: Entity<Option<String>> = cx.new(|_| None);
        let app = cx.weak_entity();
        let remote_label = t!(format!("{key_prefix}.remote_label")).to_string();
        let branch_label = t!(format!("{key_prefix}.branch_label")).to_string();
        let cancel_label = t!("common.cancel").to_string();
        let branch_required = t!(format!("{key_prefix}.branch_required")).to_string();

        window.defer(cx, move |window, cx| {
            let focus_target = branch_input.clone();
            window.defer(cx, move |window, cx| {
                focus_target.read(cx).focus_handle(cx).focus(window, cx);
                if is_local_branch {
                    focus_target.update(cx, |input, cx| input.select_all(window, cx));
                }
            });
            let remote_sub = std::rc::Rc::new(remote_sub);
            window.open_dialog(cx, move |dialog, window, cx| {
                let colors = cx.theme().colors;
                let current_remote = selected_remote.read(cx).clone();
                let current_branch = branch_input.read(cx).value().trim().to_string();
                let error_message = validation_error.read(cx).clone();
                let submit_app = app.clone();
                let submit_tab = tab.clone();
                let submit_remote = selected_remote.clone();
                let submit_branch = branch_input.clone();
                let submit_error = validation_error.clone();
                let submit_local = local_branch.clone();
                let submit_required = branch_required.clone();
                let keep_sub = remote_sub.clone();

                dialog
                    .title(title.clone())
                    .child(
                        div()
                            .debug_selector(move || dialog_selector.into())
                            .w(rems(26.).to_pixels(window.rem_size()))
                            .max_w_full()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .text_sm()
                            .child(
                                div()
                                    .text_color(colors.muted_foreground)
                                    .child(description.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_color(colors.foreground)
                                            .child(remote_label.clone()),
                                    )
                                    .child(Combobox::new(&remote_combobox).w_full()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_color(colors.foreground)
                                            .child(branch_label.clone()),
                                    )
                                    .child(
                                        Input::new(&branch_input)
                                            .id(branch_input_id)
                                            .aria_label(branch_label.clone())
                                            .prefix(Icon::new(AssetIconName::GitBranch))
                                            .cleanable(true)
                                            .w_full(),
                                    ),
                            )
                            .when(is_local_branch && !current_branch.is_empty(), |container| {
                                let hint_key = format!("{key_prefix}.tracking_hint");
                                container.child(
                                    div().text_xs().text_color(colors.muted_foreground).child(
                                        t!(
                                            hint_key,
                                            remote = &current_remote,
                                            branch = &current_branch,
                                            local = &local_branch
                                        )
                                        .to_string(),
                                    ),
                                )
                            })
                            .when_some(error_message, |container, message| {
                                container.child(div().text_color(colors.danger).child(message))
                            }),
                    )
                    .footer(
                        DialogFooter::new()
                            .child(DialogClose::new().trigger({
                                let cancel_label = cancel_label.clone();
                                move |button| button.label(cancel_label.clone())
                            }))
                            .child(
                                DialogAction::new().child(
                                    Button::new(submit_id)
                                        .primary()
                                        .label(submit_label.clone())
                                        .debug_selector(move || submit_id.into()),
                                ),
                            ),
                    )
                    .on_ok(move |_, window, cx| {
                        let _ = &keep_sub;
                        let branch = submit_branch.read(cx).value().trim().to_string();
                        if branch.is_empty() {
                            submit_error.update(cx, |slot, cx| {
                                *slot = Some(submit_required.clone());
                                cx.notify();
                            });
                            window.refresh();
                            return false;
                        }
                        let remote = submit_remote.read(cx).clone();
                        submit_app
                            .update(cx, |app, cx| match kind {
                                RemoteBranchPromptKind::Pull { mode } => {
                                    app.run_pull_with_remote_branch(
                                        submit_tab.clone(),
                                        mode,
                                        remote,
                                        branch,
                                        is_local_branch.then(|| submit_local.clone()),
                                        cx,
                                    );
                                }
                                RemoteBranchPromptKind::Push => {
                                    app.run_push_with_remote_branch(
                                        submit_tab.clone(),
                                        remote,
                                        submit_local.clone(),
                                        branch,
                                        cx,
                                    );
                                }
                            })
                            .is_ok()
                    })
            });
        });
    }
}

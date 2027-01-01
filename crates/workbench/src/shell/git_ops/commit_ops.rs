use super::*;

impl AppShell {
    pub fn run_commit_operation(
        &mut self,
        tab: Entity<RepoTab>,
        oid: [u8; 20],
        action: CommitHistoryAction,
        cx: &mut Context<Self>,
    ) -> bool {
        if let CommitHistoryAction::CheckoutBranch(ref branch) = action
            && let Some((tab_id, path)) = self.worktree_for_branch(&tab, branch, cx)
        {
            self.switch_worktree(tab_id, path, cx);
            return true;
        }
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return false;
        };
        let Some((id, context, worktree, prev_checkout, op_token)) = tab.update(cx, |tab, cx| {
            // Deleting a branch is about the branch, not the commit being on
            // screen: a branch whose tip sits past the loaded page of history
            // is still a branch the sidebar row can name.
            let needs_commit = action.needs_commit();
            let commit_loaded = tab
                .history()
                .is_some_and(|history| history.commits.iter().any(|commit| commit.oid == oid));
            if needs_commit && !commit_loaded {
                return None;
            }
            let push_key = match &action {
                CommitHistoryAction::Push => Some(tab.current_branch_push_key()),
                CommitHistoryAction::PushBranch { local_branch, .. } => {
                    Some(state::RepoTab::push_branch_key(local_branch))
                }
                CommitHistoryAction::PushTag { remote, tag } => {
                    Some(state::RepoTab::push_tag_key(remote, tag))
                }
                _ => None,
            };
            let snapshot = tab.snapshot.as_ref()?;
            let context = snapshot.context.clone();
            let prev_checkout = current_checkout_target(snapshot);
            let worktree = tab.active_worktree.clone();
            let op_token = if let Some(push_key) = push_key {
                let push_id = tab.begin_push(push_key, action.busy_message())?;
                Err(push_id)
            } else {
                if tab.busy.is_some() {
                    return None;
                }
                tab.busy = Some(action.busy_message());
                tab.active_toolbar_op = match &action {
                    CommitHistoryAction::Pull | CommitHistoryAction::PullBranch { .. } => {
                        Some(state::ActiveToolbarOperation::Pull)
                    }
                    _ => None,
                };
                Ok(tab.begin_operation())
            };
            tab.error = None;
            tab.notice = None;
            cx.notify();
            Some((tab.id, context, worktree, prev_checkout, op_token))
        }) else {
            return false;
        };
        let oid_hex = githunk_core::oid_hex(&oid);
        githunk_logger::oplog::repo_action(
            &worktree,
            "commit-op",
            &format!("{action:?} oid={oid_hex}"),
        );
        let started = Instant::now();
        let log_action = format!("{action:?}");
        let log_oid = oid_hex.clone();
        let is_create_tag = matches!(&action, CommitHistoryAction::CreateTag { .. });
        let is_push_action = op_token.is_err();
        let git_success_event = match &action {
            CommitHistoryAction::Push
            | CommitHistoryAction::PushBranch { .. }
            | CommitHistoryAction::PushTag { .. } => {
                Some(githunk_plugin_api::GitOperationKind::PushSuccess)
            }
            CommitHistoryAction::CreateTag { .. } => {
                Some(githunk_plugin_api::GitOperationKind::TagCreated)
            }
            CommitHistoryAction::RebaseOnto(_) => {
                Some(githunk_plugin_api::GitOperationKind::RebaseSuccess)
            }
            CommitHistoryAction::CherryPick => {
                Some(githunk_plugin_api::GitOperationKind::CherryPickSuccess)
            }
            CommitHistoryAction::Revert => {
                Some(githunk_plugin_api::GitOperationKind::RevertSuccess)
            }
            CommitHistoryAction::Reset(githunk_core::ResetMode::Hard) => {
                Some(githunk_plugin_api::GitOperationKind::HardResetCompleted)
            }
            _ => None,
        };
        let is_pull_action = matches!(&action, CommitHistoryAction::Pull);
        let is_pull_history_op = matches!(
            &action,
            CommitHistoryAction::Pull | CommitHistoryAction::PullBranch { .. }
        );
        let push_rejected_target = match &action {
            CommitHistoryAction::Push => Some(PushRejectedTarget::CurrentBranch),
            CommitHistoryAction::PushBranch {
                remote,
                local_branch,
                remote_branch,
            } => Some(PushRejectedTarget::Branch {
                remote: remote.clone(),
                local_branch: local_branch.clone(),
                remote_branch: remote_branch.clone(),
            }),
            CommitHistoryAction::PushTag { remote, tag } => Some(PushRejectedTarget::Tag {
                remote: remote.clone(),
                tag: tag.clone(),
            }),
            _ => None,
        };
        let success_message = action.success_message();
        let operation_worktree = worktree.clone();
        let operation_oid = oid_hex;
        let app = cx.weak_entity();
        match op_token {
            Ok(operation_generation) => {
                spawn_log_refresh_while_busy(id, operation_generation, cx.weak_entity(), cx);
            }
            Err(push_id) => {
                spawn_log_refresh_while_pushing(id, push_id, cx.weak_entity(), cx);
            }
        }
        cx.spawn(async move |_, cx| {
            let oid = operation_oid;
            let prev_head = resolve_head_hex(&bundle, &context).await;
            let deleted_branch_oid = match &action {
                CommitHistoryAction::DeleteBranch(name) => {
                    resolve_branch_oid(&bundle, &context, name).await
                }
                _ => None,
            };
            let result = match &action {
                CommitHistoryAction::Checkout => {
                    bundle
                        .write
                        .checkout_commit(context.clone(), oid.clone())
                        .await
                }
                CommitHistoryAction::CheckoutBranch(branch) => {
                    bundle
                        .write
                        .checkout_branch(context.clone(), branch.clone())
                        .await
                }
                CommitHistoryAction::CheckoutRemoteBranch {
                    remote_branch,
                    local_branch,
                    create_tracking,
                } => {
                    bundle
                        .write
                        .checkout_remote_branch(
                            context.clone(),
                            remote_branch.clone(),
                            local_branch.clone(),
                            *create_tracking,
                        )
                        .await
                }
                CommitHistoryAction::CreateBranch(name) => {
                    bundle
                        .write
                        .create_branch(context.clone(), name.clone(), oid.clone())
                        .await
                }
                CommitHistoryAction::DeleteBranch(name) => {
                    bundle
                        .write
                        .delete_branch(context.clone(), name.clone())
                        .await
                }
                CommitHistoryAction::DeleteRemoteBranch { remote, branch } => {
                    bundle
                        .write
                        .delete_remote_branch(context.clone(), remote.clone(), branch.clone())
                        .await
                }
                CommitHistoryAction::DeleteBranchEverywhere { remote, branch } => {
                    match bundle
                        .write
                        .delete_remote_branch(context.clone(), remote.clone(), branch.clone())
                        .await
                    {
                        Ok(()) => {
                            bundle
                                .write
                                .delete_branch(context.clone(), branch.clone())
                                .await
                        }
                        Err(err) => Err(err),
                    }
                }
                CommitHistoryAction::RenameBranch { from, to } => {
                    bundle
                        .write
                        .rename_branch(context.clone(), from.clone(), to.clone())
                        .await
                }
                CommitHistoryAction::CreateTag { name, message } => {
                    bundle
                        .write
                        .create_tag(context.clone(), name.clone(), oid.clone(), message.clone())
                        .await
                }
                CommitHistoryAction::PushTag { remote, tag } => {
                    bundle
                        .write
                        .push_tag(context.clone(), remote.clone(), tag.clone())
                        .await
                }
                CommitHistoryAction::AnnotateTag { tag, message } => {
                    bundle
                        .write
                        .annotate_tag(context.clone(), tag.clone(), message.clone())
                        .await
                }
                CommitHistoryAction::RebaseOnto(target) => {
                    bundle
                        .advanced
                        .rebase_onto(context.clone(), target.clone())
                        .await
                }
                CommitHistoryAction::CherryPick => {
                    bundle
                        .advanced
                        .cherry_pick_commit(context.clone(), oid.clone())
                        .await
                }
                CommitHistoryAction::Reset(mode) => {
                    bundle
                        .advanced
                        .reset_commit(context.clone(), oid.clone(), *mode)
                        .await
                }
                CommitHistoryAction::Revert => {
                    bundle
                        .advanced
                        .revert_commit(context.clone(), oid.clone())
                        .await
                }
                CommitHistoryAction::Pull => bundle.write.pull(context.clone()).await,
                CommitHistoryAction::PullBranch {
                    remote,
                    remote_branch,
                    local_branch,
                } => {
                    bundle
                        .write
                        .pull_branch(
                            context.clone(),
                            remote.clone(),
                            remote_branch.clone(),
                            local_branch.clone(),
                        )
                        .await
                }
                CommitHistoryAction::Push => bundle.write.push(context.clone()).await,
                CommitHistoryAction::PushBranch {
                    remote,
                    local_branch,
                    remote_branch,
                } => {
                    bundle
                        .write
                        .push_branch(
                            context.clone(),
                            remote.clone(),
                            local_branch.clone(),
                            remote_branch.clone(),
                        )
                        .await
                }
                CommitHistoryAction::MergeBranch(branch) => {
                    bundle
                        .advanced
                        .merge_branch(context.clone(), branch.clone())
                        .await
                }
                CommitHistoryAction::SetUpstream { tracking, branch } => {
                    bundle
                        .write
                        .set_upstream(context.clone(), tracking.clone(), branch.clone())
                        .await
                }
                CommitHistoryAction::AddWorktree {
                    path,
                    branch,
                    start,
                } => {
                    bundle
                        .write
                        .add_worktree(context.clone(), path.clone(), branch.clone(), start.clone())
                        .await
                }
                CommitHistoryAction::ApplyPatch(patch) => {
                    bundle
                        .advanced
                        .apply_patch(context.clone(), patch.clone())
                        .await
                }
                CommitHistoryAction::EditMessage(message) => {
                    bundle
                        .advanced
                        .rewrite(
                            context.clone(),
                            oid.clone(),
                            githunk_core::Rewrite::Message,
                            Some(message.clone()),
                        )
                        .await
                }
                CommitHistoryAction::DropCommit => {
                    bundle
                        .advanced
                        .rewrite(
                            context.clone(),
                            oid.clone(),
                            githunk_core::Rewrite::Drop,
                            None,
                        )
                        .await
                }
                CommitHistoryAction::MoveUp => {
                    bundle
                        .advanced
                        .rewrite(
                            context.clone(),
                            oid.clone(),
                            githunk_core::Rewrite::MoveUp,
                            None,
                        )
                        .await
                }
                CommitHistoryAction::MoveDown => {
                    bundle
                        .advanced
                        .rewrite(
                            context.clone(),
                            oid.clone(),
                            githunk_core::Rewrite::MoveDown,
                            None,
                        )
                        .await
                }
            };
            let undo_entry = if result.is_ok() {
                let next_head = resolve_head_hex(&bundle, &context).await;
                match action {
                    CommitHistoryAction::Checkout => {
                        prev_head
                            .zip(prev_checkout)
                            .map(|(_, prev_target)| state::RepoUndoEntry {
                                label: t!("commit_menu.checkout").to_string(),
                                expected_post_head: next_head.clone(),
                                action: state::RepoUndoAction::Checkout {
                                    prev_target,
                                    next_target: state::CheckoutTarget::Detached(oid),
                                },
                            })
                    }
                    CommitHistoryAction::CheckoutBranch(branch) => {
                        prev_checkout.map(|prev_target| state::RepoUndoEntry {
                            label: format!("{} {branch}", t!("toolbar.branch")),
                            expected_post_head: next_head.clone(),
                            action: state::RepoUndoAction::Checkout {
                                prev_target,
                                next_target: state::CheckoutTarget::Branch(branch),
                            },
                        })
                    }
                    CommitHistoryAction::CreateBranch(name) => Some(state::RepoUndoEntry {
                        label: t!("commit_menu.create_branch").to_string(),
                        expected_post_head: next_head.clone(),
                        action: state::RepoUndoAction::CreateBranch { name, oid },
                    }),
                    CommitHistoryAction::DeleteBranch(name) => {
                        deleted_branch_oid.map(|branch_oid| state::RepoUndoEntry {
                            label: t!("commit_menu.delete_branch").to_string(),
                            expected_post_head: next_head.clone(),
                            action: state::RepoUndoAction::DeleteBranch {
                                name,
                                oid: branch_oid,
                            },
                        })
                    }
                    CommitHistoryAction::RenameBranch { from, to } => Some(state::RepoUndoEntry {
                        label: t!("commit_menu.rename_branch").to_string(),
                        expected_post_head: next_head.clone(),
                        action: state::RepoUndoAction::RenameBranch { from, to },
                    }),
                    CommitHistoryAction::Reset(mode) => match (prev_head, next_head) {
                        (Some(prev_head), Some(next_head)) if prev_head != next_head => {
                            Some(state::RepoUndoEntry {
                                label: t!("commit_menu.reset").to_string(),
                                expected_post_head: Some(next_head.clone()),
                                action: state::RepoUndoAction::HeadMove {
                                    prev_head,
                                    next_head,
                                    mode,
                                },
                            })
                        }
                        _ => None,
                    },
                    CommitHistoryAction::CherryPick
                    | CommitHistoryAction::Revert
                    | CommitHistoryAction::MergeBranch(_)
                    | CommitHistoryAction::RebaseOnto(_)
                    | CommitHistoryAction::EditMessage(_)
                    | CommitHistoryAction::DropCommit
                    | CommitHistoryAction::MoveUp
                    | CommitHistoryAction::MoveDown => match (prev_head, next_head) {
                        (Some(prev_head), Some(next_head)) if prev_head != next_head => {
                            let label = match action {
                                CommitHistoryAction::CherryPick => {
                                    t!("commit_menu.cherry_pick").to_string()
                                }
                                CommitHistoryAction::Revert => t!("commit_menu.revert").to_string(),
                                CommitHistoryAction::MergeBranch(branch) => {
                                    format!("Merge {branch}")
                                }
                                CommitHistoryAction::RebaseOnto(target) => {
                                    format!("Rebase onto {target}")
                                }
                                CommitHistoryAction::EditMessage(_) => {
                                    t!("commit_menu.edit_message").to_string()
                                }
                                CommitHistoryAction::DropCommit => {
                                    t!("commit_menu.drop_commit").to_string()
                                }
                                CommitHistoryAction::MoveUp => {
                                    t!("commit_menu.move_up").to_string()
                                }
                                CommitHistoryAction::MoveDown => {
                                    t!("commit_menu.move_down").to_string()
                                }
                                _ => format!("{action:?}"),
                            };
                            Some(state::RepoUndoEntry {
                                label,
                                expected_post_head: Some(next_head.clone()),
                                action: state::RepoUndoAction::HeadMove {
                                    prev_head,
                                    next_head,
                                    mode: githunk_core::ResetMode::Mixed,
                                },
                            })
                        }
                        _ => None,
                    },
                    _ => None,
                }
            } else {
                None
            };
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut failed = false;
                let succeeded = current.update(cx, |tab, cx| {
                    // Guard with `operation_generation` / `push_id` (not `tab.generation`):
                    // the file watcher increments `tab.generation` while `git pull`/`push`/etc.
                    // is writing to `.git/`, which must never discard the operation's
                    // completion or leave `tab.busy` permanently stuck.
                    if tab.active_worktree != operation_worktree {
                        return false;
                    }
                    let finished = match op_token {
                        Ok(operation_generation) => {
                            tab.accepts_operation(operation_generation)
                                && tab.finish_operation(operation_generation)
                        }
                        Err(push_id) => tab.finish_push(push_id),
                    };
                    if !finished {
                        return false;
                    }
                    match result {
                        Ok(()) => {
                            app_log::timed(
                                "git",
                                "commit-op",
                                format!("{log_action} oid={log_oid}"),
                                started,
                            );
                            if let Some(entry) = undo_entry {
                                tab.push_undo_entry(entry);
                            }
                            tab.notice = Some(success_message);
                            cx.notify();
                            true
                        }
                        Err(ref error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                "commit-op",
                                format!("{log_action} oid={log_oid}: {error}"),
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
                    if let Some(git_event) = git_success_event {
                        app.emit_git_operation_event(git_event, cx);
                    } else if is_create_tag {
                        app.emit_git_operation_event(
                            githunk_plugin_api::GitOperationKind::TagCreated,
                            cx,
                        );
                    }
                    if is_push_action {
                        app.refresh_tab_after_push(current, cx);
                    } else if is_pull_history_op {
                        app.refresh_tab_inner(current, cx, true, false, true);
                    } else {
                        app.refresh_tab(current, cx);
                    }
                } else if failed {
                    if let (Err(error), Some(target)) = (&result, &push_rejected_target)
                        && githunk_core::is_push_rejected_non_fast_forward_stderr(
                            error.stderr_text(),
                        )
                    {
                        app.queue_push_rejected_dialog(&current, target.clone(), cx);
                    } else if let (Err(error), Some(PushRejectedTarget::CurrentBranch)) =
                        (&result, &push_rejected_target)
                    {
                        app.maybe_queue_remote_branch_prompt(
                            &current,
                            error,
                            RemoteBranchPromptKind::Push,
                            cx,
                        );
                    } else if let Err(error) = &result
                        && is_pull_action
                    {
                        app.maybe_queue_remote_branch_prompt(
                            &current,
                            error,
                            RemoteBranchPromptKind::Pull {
                                mode: githunk_core::PullMode::FastForwardIfPossible,
                            },
                            cx,
                        );
                    }
                    if let Err(error) = &result {
                        app.maybe_queue_missing_git_lfs_dialog(&current, error, cx);
                    }
                    if is_push_action {
                        app.refresh_tab_after_push(current, cx);
                    } else {
                        app.refresh_tab_after_failure(current, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        true
    }
}

mod branches;
mod commit_compare_menu;
mod commit_ops;
mod lfs_and_toolbar;
pub(crate) mod remote_auth;
mod remote_sync;
mod sidebar_and_remotes;
mod staging;
#[cfg(test)]
mod tests;
mod worktree_files;

use super::*;

/// Formats a foreground Git remote error, appending a localized host-environment
/// troubleshooting hint when the stderr indicates a transport authentication failure.
pub(crate) fn format_git_remote_error(error: &str, origin: &githunk_core::RepoOrigin) -> String {
    if !githunk_core::is_git_auth_error_stderr(error) {
        return error.to_owned();
    }
    let hint = if origin.is_remote() {
        t!("sync.auth_hint_remote").to_string()
    } else {
        t!("sync.auth_hint_local").to_string()
    };
    format!("{error}\n\n{hint}")
}

async fn resolve_head_hex(
    bundle: &githunk_backend::RepoServiceBundle,
    context: &githunk_core::RepoContext,
) -> Option<String> {
    bundle
        .read
        .resolve_head_hex(context.clone())
        .await
        .ok()
        .flatten()
}

async fn resolve_branch_oid(
    bundle: &githunk_backend::RepoServiceBundle,
    context: &githunk_core::RepoContext,
    branch: &str,
) -> Option<String> {
    let reference = format!("refs/heads/{branch}");
    bundle
        .read
        .resolve_ref_hex(context.clone(), reference)
        .await
        .ok()
        .flatten()
}

fn current_checkout_target(snapshot: &githunk_core::RepoSnapshot) -> Option<state::CheckoutTarget> {
    if snapshot
        .branches
        .iter()
        .any(|b| b.as_ref() == snapshot.branch)
    {
        Some(state::CheckoutTarget::Branch(snapshot.branch.clone()))
    } else {
        snapshot
            .head
            .map(|oid| state::CheckoutTarget::Detached(githunk_core::oid_hex(&oid)))
    }
}

async fn execute_checkout_target(
    bundle: &githunk_backend::RepoServiceBundle,
    context: &githunk_core::RepoContext,
    target: &state::CheckoutTarget,
) -> Result<(), githunk_backend::BackendError> {
    match target {
        state::CheckoutTarget::Branch(branch) => {
            bundle
                .write
                .checkout_branch(context.clone(), branch.clone())
                .await
        }
        state::CheckoutTarget::Detached(oid) => {
            bundle
                .write
                .checkout_commit(context.clone(), oid.clone())
                .await
        }
    }
}

async fn execute_undo_action(
    bundle: &githunk_backend::RepoServiceBundle,
    context: &githunk_core::RepoContext,
    action: &state::RepoUndoAction,
    is_undo: bool,
) -> Result<(), githunk_backend::BackendError> {
    use state::RepoUndoAction;
    match action {
        RepoUndoAction::Checkout {
            prev_target,
            next_target,
        } => {
            execute_checkout_target(
                bundle,
                context,
                if is_undo { prev_target } else { next_target },
            )
            .await
        }
        RepoUndoAction::Commit {
            prev_head,
            next_head,
            ..
        } => {
            bundle
                .advanced
                .reset_commit(
                    context.clone(),
                    if is_undo { prev_head } else { next_head }.clone(),
                    githunk_core::ResetMode::Soft,
                )
                .await
        }
        RepoUndoAction::CreateBranch { name, oid } => {
            if is_undo {
                bundle
                    .write
                    .delete_branch(context.clone(), name.clone())
                    .await
            } else {
                bundle
                    .write
                    .create_branch(context.clone(), name.clone(), oid.clone())
                    .await
            }
        }
        RepoUndoAction::DeleteBranch { name, oid } => {
            if is_undo {
                bundle
                    .write
                    .create_branch(context.clone(), name.clone(), oid.clone())
                    .await
            } else {
                bundle
                    .write
                    .delete_branch(context.clone(), name.clone())
                    .await
            }
        }
        RepoUndoAction::RenameBranch { from, to } => {
            if is_undo {
                bundle
                    .write
                    .rename_branch(context.clone(), to.clone(), from.clone())
                    .await
            } else {
                bundle
                    .write
                    .rename_branch(context.clone(), from.clone(), to.clone())
                    .await
            }
        }
        RepoUndoAction::HeadMove {
            prev_head,
            next_head,
            mode,
        } => {
            bundle
                .advanced
                .reset_commit(
                    context.clone(),
                    if is_undo { prev_head } else { next_head }.clone(),
                    *mode,
                )
                .await
        }
        RepoUndoAction::StashPush { message } => {
            if is_undo {
                bundle.write.stash_pop(context.clone(), None).await
            } else {
                bundle
                    .write
                    .stash_push(context.clone(), message.clone())
                    .await
            }
        }
        RepoUndoAction::StashPop { message } => {
            if is_undo {
                bundle
                    .write
                    .stash_push(context.clone(), message.clone())
                    .await
            } else {
                bundle.write.stash_pop(context.clone(), None).await
            }
        }
    }
}

pub fn spawn_log_refresh_while_busy(
    tab_id: u64,
    operation_generation: u64,
    app: WeakEntity<AppShell>,
    cx: &mut Context<AppShell>,
) {
    cx.spawn(async move |_, cx| {
        let mut last_rev = githunk_logger::oplog::revision();
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let still_running = app
                .update(cx, |app, cx| {
                    let Some(tab) = app.repository_tab(tab_id, cx) else {
                        return false;
                    };
                    if !tab.read(cx).accepts_operation(operation_generation) {
                        return false;
                    }
                    let rev = githunk_logger::oplog::revision();
                    if rev != last_rev {
                        last_rev = rev;
                        cx.notify();
                    }
                    true
                })
                .unwrap_or(false);
            if !still_running {
                break;
            }
        }
    })
    .detach();
}

pub fn spawn_log_refresh_while_pushing(
    tab_id: u64,
    push_id: u64,
    app: WeakEntity<AppShell>,
    cx: &mut Context<AppShell>,
) {
    cx.spawn(async move |_, cx| {
        let mut last_rev = githunk_logger::oplog::revision();
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let still_running = app
                .update(cx, |app, cx| {
                    let Some(tab) = app.repository_tab(tab_id, cx) else {
                        return false;
                    };
                    if !tab.read(cx).has_in_flight_push(push_id) {
                        return false;
                    }
                    let rev = githunk_logger::oplog::revision();
                    if rev != last_rev {
                        last_rev = rev;
                        cx.notify();
                    }
                    true
                })
                .unwrap_or(false);
            if !still_running {
                break;
            }
        }
    })
    .detach();
}

pub fn default_pull_remote_name(remotes: &[githunk_core::RemoteInfo]) -> Option<String> {
    remotes
        .iter()
        .find(|remote| remote.name == "origin")
        .or_else(|| remotes.first())
        .map(|remote| remote.name.clone())
}

impl AppShell {
    /// Leaves a rewrite that stopped on a conflict, putting the branch back.
    pub fn abort_rebase(&mut self, tab: &Entity<RepoTab>, cx: &mut Context<Self>) {
        self.run_toolbar_git_operation_full(
            tab.clone(),
            Some(state::ActiveToolbarOperation::AbortRebase),
            t!("commit_menu.aborting_rebase").to_string(),
            "rebase --abort".to_owned(),
            |bundle, context| Box::pin(async move { bundle.advanced.abort_rebase(context).await }),
            Some(t!("commit_menu.rebase_aborted").to_string()),
            false,
            None,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn run_active_tab_conflict_operation<F>(
        &mut self,
        op: state::ActiveToolbarOperation,
        busy_label: String,
        log_detail: &str,
        notice: String,
        action: F,
        cx: &mut Context<Self>,
    ) where
        F: FnOnce(
                Rc<githunk_backend::RepoServiceBundle>,
                githunk_core::RepoContext,
            )
                -> githunk_backend::BoxFuture<'static, Result<(), githunk_backend::BackendError>>
            + 'static,
    {
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.run_toolbar_git_operation_full(
            tab,
            Some(op),
            busy_label,
            log_detail.to_owned(),
            action,
            Some(notice),
            true,
            None,
            cx,
        );
    }

    pub fn abort_merge(&mut self, cx: &mut Context<Self>) {
        self.run_active_tab_conflict_operation(
            state::ActiveToolbarOperation::AbortMerge,
            t!("conflict.aborting_merge").to_string(),
            "merge --abort",
            t!("conflict.merge_aborted").to_string(),
            |bundle, context| Box::pin(async move { bundle.advanced.abort_merge(context).await }),
            cx,
        );
    }

    pub fn continue_merge(&mut self, cx: &mut Context<Self>) {
        self.run_active_tab_conflict_operation(
            state::ActiveToolbarOperation::ContinueMerge,
            t!("conflict.completing_merge").to_string(),
            "merge --continue",
            t!("conflict.merge_completed").to_string(),
            |bundle, context| {
                Box::pin(async move { bundle.advanced.continue_merge(context).await })
            },
            cx,
        );
    }

    pub fn abort_cherry_pick(&mut self, cx: &mut Context<Self>) {
        self.run_active_tab_conflict_operation(
            state::ActiveToolbarOperation::AbortCherryPick,
            t!("conflict.aborting_cherry_pick").to_string(),
            "cherry-pick --abort",
            t!("conflict.cherry_pick_aborted").to_string(),
            |bundle, context| {
                Box::pin(async move { bundle.advanced.abort_cherry_pick(context).await })
            },
            cx,
        );
    }

    pub fn continue_cherry_pick(&mut self, cx: &mut Context<Self>) {
        self.run_active_tab_conflict_operation(
            state::ActiveToolbarOperation::ContinueCherryPick,
            t!("conflict.continuing_cherry_pick").to_string(),
            "cherry-pick --continue",
            t!("conflict.cherry_pick_completed").to_string(),
            |bundle, context| {
                Box::pin(async move { bundle.advanced.continue_cherry_pick(context).await })
            },
            cx,
        );
    }

    pub fn abort_revert(&mut self, cx: &mut Context<Self>) {
        self.run_active_tab_conflict_operation(
            state::ActiveToolbarOperation::AbortRevert,
            t!("conflict.aborting_revert").to_string(),
            "revert --abort",
            t!("conflict.revert_aborted").to_string(),
            |bundle, context| Box::pin(async move { bundle.advanced.abort_revert(context).await }),
            cx,
        );
    }

    pub fn continue_revert(&mut self, cx: &mut Context<Self>) {
        self.run_active_tab_conflict_operation(
            state::ActiveToolbarOperation::ContinueRevert,
            t!("conflict.continuing_revert").to_string(),
            "revert --continue",
            t!("conflict.revert_completed").to_string(),
            |bundle, context| {
                Box::pin(async move { bundle.advanced.continue_revert(context).await })
            },
            cx,
        );
    }

    pub fn save_and_stage_resolved_conflict(
        &mut self,
        path: PathBuf,
        content: String,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let log_detail = format!("resolve {}", path.display());
        let notice = t!("conflict.file_resolved", path = path.display().to_string()).to_string();
        self.file_tree_diff.conflict_advance_after_resolve = true;
        self.run_toolbar_git_operation_full(
            tab,
            Some(state::ActiveToolbarOperation::SaveResolved),
            t!("conflict.saving_resolved").to_string(),
            log_detail,
            move |bundle, context| {
                Box::pin(async move {
                    bundle
                        .write
                        .write_resolved_file(context, path, content)
                        .await
                })
            },
            Some(notice),
            false,
            None,
            cx,
        );
    }

    pub fn resolve_submodule_conflict(
        &mut self,
        path: PathBuf,
        resolution: githunk_core::SubmoduleConflictResolution,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        tab.update(cx, |tab, _| tab.clear_commit_selection());
        let log_detail = format!("resolve-submodule {} ({resolution:?})", path.display());
        let notice = t!(
            "conflict.submodule_resolved",
            path = path.display().to_string()
        )
        .to_string();
        self.file_tree_diff.conflict_advance_after_resolve = true;
        self.file_tree_diff.conflict_model_key = None;
        self.file_tree_diff.conflict_model = None;
        self.run_toolbar_git_operation_full(
            tab,
            Some(state::ActiveToolbarOperation::SaveResolved),
            t!("conflict.saving_resolved").to_string(),
            log_detail,
            move |bundle, context| {
                Box::pin(async move {
                    bundle
                        .write
                        .resolve_submodule_conflict(context, path, resolution)
                        .await
                })
            },
            Some(notice),
            false,
            None,
            cx,
        );
    }
}

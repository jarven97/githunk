mod branches;
mod commit_ops;
pub(crate) mod remote_auth;
mod lfs_and_toolbar;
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

pub fn default_pull_remote_name(remotes: &[githunk_core::RemoteInfo]) -> Option<String> {
    remotes
        .iter()
        .find(|remote| remote.name == "origin")
        .or_else(|| remotes.first())
        .map(|remote| remote.name.clone())
}

impl AppShell {
    pub fn commit_copy_patch_menu(
        &mut self,
        tab: &Entity<RepoTab>,
        commit: githunk_core::CommitInfo,
        preferred_branch: Option<String>,
        menu: PopupMenu,
        cx: &mut Context<Self>,
    ) -> PopupMenu {
        let tab = tab.clone();
        let tab_state = tab.read(cx);
        let id = tab_state.id;
        let worktree = tab_state.active_worktree.clone();
        let generation = tab_state.generation;
        let remote = tab_state
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.remote_url.clone());
        let scope = (id, worktree, generation);
        let full_oid = githunk_core::oid_hex(&commit.oid);
        let branch = preferred_branch.or_else(|| commit_branch_name(&commit).map(str::to_owned));
        let branch_link = branch.as_deref().and_then(|branch_name| {
            let snapshot = tab_state.snapshot.as_ref()?;
            let (remote_name, remote_branch_name) = if snapshot
                .remote_branches
                .iter()
                .any(|remote_branch| remote_branch.as_ref() == branch_name)
            {
                let (remote, branch) = branch_name.split_once('/')?;
                (remote.to_owned(), branch.to_owned())
            } else if let Some((_, upstream)) = snapshot
                .branch_upstreams
                .iter()
                .find(|(local, _)| local.as_ref() == branch_name)
            {
                let (remote, branch) = upstream.split_once('/')?;
                (remote.to_owned(), branch.to_owned())
            } else if let Some(remote) = snapshot.remotes.iter().find(|remote| {
                snapshot.remote_branches.iter().any(|remote_branch| {
                    remote_branch.as_ref() == format!("{}/{branch_name}", remote.name)
                })
            }) {
                (remote.name.clone(), branch_name.to_owned())
            } else {
                let remote_name = default_pull_remote_name(&snapshot.remotes)?;
                (remote_name, branch_name.to_owned())
            };
            let info = snapshot
                .remotes
                .iter()
                .find(|remote| remote.name == remote_name)?;
            let web_url_service = self
                .plugins
                .services()
                .get::<githunk_plugin_api::RemoteWebUrlServiceKey>();
            let url = web_url_service
                .as_ref()
                .and_then(|svc| svc.branch_url(&info.fetch_url, &remote_branch_name))
                .or_else(|| {
                    githunk_core::branch_url_from_remote(&info.fetch_url, &remote_branch_name)
                })?;
            Some((info.name.clone(), url))
        });
        let web_url_service = self
            .plugins
            .services()
            .get::<githunk_plugin_api::RemoteWebUrlServiceKey>();
        let remote_url = remote.and_then(|remote| {
            web_url_service
                .as_ref()
                .and_then(|svc| svc.commit_url(&remote, &full_oid))
                .or_else(|| commit_url_from_remote(&remote, &commit.oid))
        });
        let app = cx.weak_entity();
        let mut menu = menu;

        if let Some(branch) = branch {
            let app = app.clone();
            let tab = tab.clone();
            let value = branch;
            let scope = scope.clone();
            menu = menu.item(
                PopupMenuItem::new(t!("commit_menu.copy_branch").to_string())
                    .icon(AssetIconName::GitBranch)
                    .on_click(move |_, _, cx| {
                        let scope = scope.clone();
                        app.update(cx, |app, cx| {
                            app.copy_commit_text(
                                &tab,
                                scope,
                                value.clone(),
                                t!("commit_menu.branch_copied").to_string(),
                                cx,
                            )
                        })
                        .ok();
                    }),
            );
        }

        for (label, value, icon, notice) in [
            (
                t!("commit_menu.copy_sha").to_string(),
                full_oid,
                AssetIconName::Copy,
                t!("commit_menu.sha_copied").to_string(),
            ),
            (
                t!("commit_menu.copy_short_sha").to_string(),
                commit.short_oid(),
                AssetIconName::Hash,
                t!("commit_menu.short_sha_copied").to_string(),
            ),
        ] {
            let app = app.clone();
            let tab = tab.clone();
            let scope = scope.clone();
            menu = menu.item(
                PopupMenuItem::new(label)
                    .icon(icon)
                    .on_click(move |_, _, cx| {
                        let scope = scope.clone();
                        app.update(cx, |app, cx| {
                            app.copy_commit_text(&tab, scope, value.clone(), notice.clone(), cx)
                        })
                        .ok();
                    }),
            );
        }

        let link_item = match remote_url {
            Some(url) => {
                let app = app.clone();
                let tab = tab.clone();
                let scope = scope.clone();
                PopupMenuItem::new(t!("commit_menu.copy_remote_link").to_string())
                    .icon(AssetIconName::Link)
                    .on_click(move |_, _, cx| {
                        let scope = scope.clone();
                        app.update(cx, |app, cx| {
                            app.copy_commit_text(
                                &tab,
                                scope,
                                url.clone(),
                                t!("commit_menu.link_copied").to_string(),
                                cx,
                            )
                        })
                        .ok();
                    })
            }
            None => PopupMenuItem::new(t!("commit_menu.copy_remote_link_unavailable").to_string())
                .icon(AssetIconName::Link)
                .disabled(true),
        };
        menu = menu.item(link_item);

        if let Some((remote_name, branch_url)) = branch_link {
            let app = app.clone();
            let tab = tab.clone();
            let scope = scope.clone();
            menu = menu.item(
                PopupMenuItem::new(
                    t!("commit_menu.copy_branch_link", remote = &remote_name).to_string(),
                )
                .icon(AssetIconName::Link)
                .on_click(move |_, _, cx| {
                    let scope = scope.clone();
                    app.update(cx, |app, cx| {
                        app.copy_commit_text(
                            &tab,
                            scope,
                            branch_url.clone(),
                            t!("commit_menu.link_copied").to_string(),
                            cx,
                        )
                    })
                    .ok();
                }),
            );
        }

        menu = menu.separator();
        for (kind, label, icon, notice) in [
            (
                CommitPatchKind::FormatPatch,
                t!("commit_menu.create_patch_from_commit").to_string(),
                AssetIconName::FileDiff,
                t!("commit_menu.format_patch_copied").to_string(),
            ),
            (
                CommitPatchKind::ParentDiff,
                t!("commit_menu.create_patch").to_string(),
                AssetIconName::FileCode,
                t!("commit_menu.patch_copied").to_string(),
            ),
        ] {
            let app = app.clone();
            let tab = tab.clone();
            let scope = scope.clone();
            menu = menu.item(
                PopupMenuItem::new(label)
                    .icon(icon)
                    .on_click(move |_, _, cx| {
                        let scope = scope.clone();
                        app.update(cx, |app, cx| {
                            app.copy_commit_patch(&tab, commit.oid, kind, scope, notice.clone(), cx)
                        })
                        .ok();
                    }),
            );
        }
        menu
    }

    pub fn commit_compare_menu(
        &mut self,
        tab: &Entity<RepoTab>,
        commit: githunk_core::CommitInfo,
        menu: PopupMenu,
        cx: &mut Context<Self>,
    ) -> PopupMenu {
        let tab = tab.clone();
        let tab_state = tab.read(cx);
        let scope = (
            tab_state.id,
            tab_state.active_worktree.clone(),
            tab_state.generation,
        );
        let default_base = tab_state.snapshot.as_ref().and_then(|snapshot| {
            let branch = githunk_core::default_review_base_branch(&snapshot.branches)?;
            let oid = snapshot.ref_tip(&branch)?;
            Some((branch, oid))
        });
        let app = cx.weak_entity();
        let app_for_compare = app.clone();
        let tab_for_worktree = tab.clone();
        let scope_for_compare = scope.clone();
        let mut menu = menu.item(
            PopupMenuItem::new(t!("commit_menu.compare_working_tree").to_string())
                .icon(AssetIconName::GitCompareArrows)
                .on_click(move |_, _, cx| {
                    let scope = scope_for_compare.clone();
                    app_for_compare
                        .update(cx, |app, cx| {
                            app.compare_commit_with_working_tree(
                                &tab_for_worktree,
                                commit.oid,
                                scope,
                                cx,
                            )
                        })
                        .ok();
                }),
        );

        if let Some((base_branch, base_oid)) = default_base {
            let same_as_base = base_oid == commit.oid;
            let app_branch = app.clone();
            let tab_branch = tab.clone();
            let scope_branch = scope.clone();
            menu = menu.item(
                PopupMenuItem::new(
                    t!("commit_menu.compare_default_branch", branch = &base_branch).to_string(),
                )
                .icon(AssetIconName::GitCompareArrows)
                .disabled(same_as_base)
                .on_click(move |_, _, cx| {
                    let scope = scope_branch.clone();
                    app_branch
                        .update(cx, |app, cx| {
                            app.compare_commit_with_base(
                                &tab_branch,
                                base_oid,
                                commit.oid,
                                scope,
                                cx,
                            )
                        })
                        .ok();
                }),
            );

            let merge_base_branch = base_branch.clone();
            menu = menu.item(
                PopupMenuItem::new(
                    t!("commit_menu.compare_merge_base", branch = &base_branch).to_string(),
                )
                .icon(AssetIconName::GitCompareArrows)
                .disabled(same_as_base)
                .on_click(move |_, _, cx| {
                    let scope = scope.clone();
                    let branch = merge_base_branch.clone();
                    app.update(cx, |app, cx| {
                        app.compare_commit_with_merge_base(
                            &tab, commit.oid, branch, base_oid, scope, cx,
                        )
                    })
                    .ok();
                }),
            );
        }
        menu
    }

    pub fn finish_aborted_tab_operation(
        &mut self,
        id: u64,
        worktree: &Path,
        operation_generation: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = self.repository_tab(id, cx) else {
            return;
        };
        current.update(cx, |tab, cx| {
            if tab.active_worktree == worktree && tab.accepts_operation(operation_generation) {
                tab.finish_operation(operation_generation);
                cx.notify();
            }
        });
    }

    pub fn copy_commit_text(
        &mut self,
        tab: &Entity<RepoTab>,
        scope: (u64, PathBuf, u64),
        value: String,
        _notice: String,
        cx: &mut Context<Self>,
    ) {
        let current = self
            .active_tab()
            .is_some_and(|active| active.read(cx).id == scope.0);
        tab.update(cx, |tab, cx| {
            if !current || tab.active_worktree != scope.1 || tab.generation != scope.2 {
                return;
            }
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(value));
        });
    }

    pub fn copy_commit_patch(
        &mut self,
        tab: &Entity<RepoTab>,
        oid: [u8; 20],
        kind: CommitPatchKind,
        scope: (u64, PathBuf, u64),
        _notice: String,
        cx: &mut Context<Self>,
    ) {
        let Some(context) = tab
            .read(cx)
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.context.clone())
        else {
            return;
        };
        let Some(bundle) = self.bundle_for_tab(tab, cx) else {
            return;
        };
        let tab = tab.clone();
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = bundle.read.load_commit_patch(context, oid, kind).await;
            app.update(cx, |app, cx| {
                let current = app
                    .active_tab()
                    .is_some_and(|active| active.read(cx).id == scope.0);
                tab.update(cx, |tab, cx| {
                    if !current || tab.active_worktree != scope.1 || tab.generation != scope.2 {
                        return;
                    }
                    match result {
                        Ok(patch) => {
                            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(patch));
                        }
                        Err(error) => {
                            tab.notice = None;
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

    pub fn compare_commit_with_working_tree(
        &mut self,
        tab: &Entity<RepoTab>,
        oid: [u8; 20],
        scope: (u64, PathBuf, u64),
        cx: &mut Context<Self>,
    ) {
        let current = self
            .active_tab()
            .is_some_and(|active| active.read(cx).id == scope.0);
        let updated = tab.update(cx, |tab, cx| {
            if !current || tab.active_worktree != scope.1 || tab.generation != scope.2 {
                return false;
            }
            tab.select_commit_single(oid);
            tab.compare_commit_with_working_tree(oid);
            tab.error = None;
            tab.notice = None;
            cx.notify();
            true
        });
        if !updated {
            return;
        }
        let target = Comparison::WorkingTree { oid };
        self.search_inputs.pending_blur_commit_inputs = true;
        self.sync_commit_file_tree(cx);
        self.load_comparison_files(tab.clone(), target, cx);
        self.load_comparison_diff(tab.clone(), cx);
        cx.notify();
    }

    pub fn compare_commit_with_base(
        &mut self,
        tab: &Entity<RepoTab>,
        base_oid: [u8; 20],
        target_oid: [u8; 20],
        scope: (u64, PathBuf, u64),
        cx: &mut Context<Self>,
    ) {
        if base_oid == target_oid {
            return;
        }
        let current = self
            .active_tab()
            .is_some_and(|active| active.read(cx).id == scope.0);
        let applied = tab.update(cx, |tab, cx| {
            if !current || tab.active_worktree != scope.1 || tab.generation != scope.2 {
                return false;
            }
            tab.compare_commit_pair(base_oid, target_oid);
            tab.error = None;
            tab.notice = None;
            cx.notify();
            true
        });
        if !applied {
            return;
        }
        let target = Comparison::Commits(githunk_core::CommitPair::new(base_oid, target_oid));
        self.search_inputs.pending_blur_commit_inputs = true;
        self.sync_commit_file_tree(cx);
        self.load_comparison_files(tab.clone(), target, cx);
        self.load_comparison_diff(tab.clone(), cx);
        cx.notify();
    }

    pub fn compare_commit_with_merge_base(
        &mut self,
        tab: &Entity<RepoTab>,
        target_oid: [u8; 20],
        base_branch: String,
        base_oid: [u8; 20],
        scope: (u64, PathBuf, u64),
        cx: &mut Context<Self>,
    ) {
        let Some(context) = tab
            .read(cx)
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.context.clone())
        else {
            return;
        };
        let Some(bundle) = self.bundle_for_tab(tab, cx) else {
            return;
        };
        let tab = tab.clone();
        let app = cx.weak_entity();
        let base_hex = githunk_core::oid_hex(&base_oid);
        let target_hex = githunk_core::oid_hex(&target_oid);
        cx.spawn(async move |_, cx| {
            let result = bundle
                .read
                .merge_base_oid(context, base_hex, target_hex)
                .await;
            app.update(cx, |app, cx| {
                let current = app
                    .active_tab()
                    .is_some_and(|active| active.read(cx).id == scope.0);
                if !current {
                    return;
                }
                let matches_scope = {
                    let tab_ref = tab.read(cx);
                    tab_ref.active_worktree == scope.1 && tab_ref.generation == scope.2
                };
                if !matches_scope {
                    return;
                }
                match result {
                    Ok(Some(mb_oid)) if mb_oid == target_oid => {
                        tab.update(cx, |tab, cx| {
                            tab.error = None;
                            tab.notice = Some(
                                t!("commit_menu.compare_already_at_base", branch = &base_branch)
                                    .to_string(),
                            );
                            cx.notify();
                        });
                    }
                    Ok(Some(mb_oid)) => {
                        app.compare_commit_with_base(&tab, mb_oid, target_oid, scope, cx);
                    }
                    Ok(None) => {
                        tab.update(cx, |tab, cx| {
                            tab.error = None;
                            tab.notice = Some(
                                t!("commit_menu.compare_no_merge_base", branch = &base_branch)
                                    .to_string(),
                            );
                            cx.notify();
                        });
                    }
                    Err(error) => {
                        tab.update(cx, |tab, cx| {
                            tab.notice = None;
                            tab.error = Some(error.to_string());
                            cx.notify();
                        });
                    }
                }
            })
            .ok();
        })
        .detach();
    }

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

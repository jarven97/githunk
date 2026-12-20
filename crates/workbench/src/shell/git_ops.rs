use super::*;

/// Formats a foreground Git remote error, appending a localized host-environment
/// troubleshooting hint when the stderr indicates a transport authentication failure.
pub(super) fn format_git_remote_error(
    error: &str,
    origin: &githunk_git_types::RepoOrigin,
) -> String {
    if !githunk_git_types::is_git_auth_error_stderr(error) {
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
    context: &githunk_git_types::RepoContext,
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
    context: &githunk_git_types::RepoContext,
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

fn current_checkout_target(
    snapshot: &githunk_git_types::RepoSnapshot,
) -> Option<state::CheckoutTarget> {
    if snapshot
        .branches
        .iter()
        .any(|b| b.as_ref() == snapshot.branch)
    {
        Some(state::CheckoutTarget::Branch(snapshot.branch.clone()))
    } else {
        snapshot
            .head
            .map(|oid| state::CheckoutTarget::Detached(githunk_git_types::oid_hex(&oid)))
    }
}

async fn execute_checkout_target(
    bundle: &githunk_backend::RepoServiceBundle,
    context: &githunk_git_types::RepoContext,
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
    context: &githunk_git_types::RepoContext,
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
                    githunk_git_types::ResetMode::Soft,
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
    app: Entity<AppShell>,
    cx: &mut Context<AppShell>,
) {
    cx.spawn(async move |_, cx| {
        let mut last_rev = githunk_logger::oplog::revision();
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let still_running = app.update(cx, |app, cx| {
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
            });
            if !still_running {
                break;
            }
        }
    })
    .detach();
}

pub fn default_pull_remote_name(remotes: &[githunk_git_types::RemoteInfo]) -> Option<String> {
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
        commit: githunk_git_types::CommitInfo,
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
        let full_oid = githunk_git_types::oid_hex(&commit.oid);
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
            let url =
                githunk_git_types::branch_url_from_remote(&info.fetch_url, &remote_branch_name)?;
            Some((info.name.clone(), url))
        });
        let remote_url = remote.and_then(|remote| commit_url_from_remote(&remote, &commit.oid));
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
        commit: githunk_git_types::CommitInfo,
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
            let branch = githunk_git_types::default_review_base_branch(&snapshot.branches)?;
            let oid = snapshot.ref_tip(&branch)?;
            Some((branch, oid))
        });
        let app = cx.weak_entity();
        let app_for_compare = app.clone();
        let tab_for_worktree = tab.clone();
        let scope_for_compare = scope.clone();
        let mut menu = menu.item(
            PopupMenuItem::new(t!("commit_menu.compare_worktree").to_string())
                .icon(AssetIconName::GitCompareArrows)
                .on_click(move |_, _, cx| {
                    let scope = scope_for_compare.clone();
                    app_for_compare
                        .update(cx, |app, cx| {
                            app.compare_commit_with_worktree(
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

    pub fn compare_commit_with_worktree(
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
            tab.compare_commit_with_worktree(oid);
            tab.error = None;
            tab.notice = None;
            cx.notify();
            true
        });
        if !updated {
            return;
        }
        let target = Comparison::Worktree { oid };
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
        let target = Comparison::Commits(githunk_git_types::CommitPair::new(base_oid, target_oid));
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
        let base_hex = githunk_git_types::oid_hex(&base_oid);
        let target_hex = githunk_git_types::oid_hex(&target_oid);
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

    pub fn abort_merge(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.run_toolbar_git_operation_full(
            tab,
            Some(state::ActiveToolbarOperation::AbortMerge),
            t!("conflict.aborting_merge").to_string(),
            "merge --abort".to_owned(),
            |bundle, context| Box::pin(async move { bundle.advanced.abort_merge(context).await }),
            Some(t!("conflict.merge_aborted").to_string()),
            true,
            None,
            cx,
        );
    }

    pub fn continue_merge(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.run_toolbar_git_operation_full(
            tab,
            Some(state::ActiveToolbarOperation::ContinueMerge),
            t!("conflict.completing_merge").to_string(),
            "merge --continue".to_owned(),
            |bundle, context| {
                Box::pin(async move { bundle.advanced.continue_merge(context).await })
            },
            Some(t!("conflict.merge_completed").to_string()),
            true,
            None,
            cx,
        );
    }

    pub fn abort_cherry_pick(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.run_toolbar_git_operation_full(
            tab,
            Some(state::ActiveToolbarOperation::AbortCherryPick),
            t!("conflict.aborting_cherry_pick").to_string(),
            "cherry-pick --abort".to_owned(),
            |bundle, context| {
                Box::pin(async move { bundle.advanced.abort_cherry_pick(context).await })
            },
            Some(t!("conflict.cherry_pick_aborted").to_string()),
            true,
            None,
            cx,
        );
    }

    pub fn continue_cherry_pick(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.run_toolbar_git_operation_full(
            tab,
            Some(state::ActiveToolbarOperation::ContinueCherryPick),
            t!("conflict.continuing_cherry_pick").to_string(),
            "cherry-pick --continue".to_owned(),
            |bundle, context| {
                Box::pin(async move { bundle.advanced.continue_cherry_pick(context).await })
            },
            Some(t!("conflict.cherry_pick_completed").to_string()),
            true,
            None,
            cx,
        );
    }

    pub fn abort_revert(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.run_toolbar_git_operation_full(
            tab,
            Some(state::ActiveToolbarOperation::AbortRevert),
            t!("conflict.aborting_revert").to_string(),
            "revert --abort".to_owned(),
            |bundle, context| Box::pin(async move { bundle.advanced.abort_revert(context).await }),
            Some(t!("conflict.revert_aborted").to_string()),
            true,
            None,
            cx,
        );
    }

    pub fn continue_revert(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.run_toolbar_git_operation_full(
            tab,
            Some(state::ActiveToolbarOperation::ContinueRevert),
            t!("conflict.continuing_revert").to_string(),
            "revert --continue".to_owned(),
            |bundle, context| {
                Box::pin(async move { bundle.advanced.continue_revert(context).await })
            },
            Some(t!("conflict.revert_completed").to_string()),
            true,
            None,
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
        resolution: githunk_git_types::SubmoduleConflictResolution,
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
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = if unstage {
                bundle.write.unstage_file(context, path).await
            } else {
                bundle.write.stage_file(context, path).await
            };
            app.update(cx, |app, cx| {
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
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = if unstage {
                bundle.write.unstage_directory(context, dir).await
            } else {
                bundle.write.stage_directory(context, dir).await
            };
            app.update(cx, |app, cx| {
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
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = if staged {
                bundle.write.stage_all_changes(context).await
            } else {
                bundle.write.unstage_all_changes(context).await
            };
            app.update(cx, |app, cx| {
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
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = bundle.read.head_commit_message(context).await;
            app.update(cx, |app, cx| {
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
        let app = cx.entity();
        let undo_message = message.clone();
        let commit_summary_for_pet = message.lines().next().unwrap_or("").to_owned();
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
            app.update(cx, |app, cx| {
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
                    app.pet_commit_success(&commit_summary_for_pet, cx);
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
                    app.pet_git_event(githunk_pet::PetGitEvent::OperationFailed, cx);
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
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = bundle
                .write
                .discard_file_changes(context, path.clone(), is_untracked)
                .await;
            app.update(cx, |app, cx| {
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
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = bundle.write.discard_all_changes(context).await;
            app.update(cx, |app, cx| {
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
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = bundle.write.stash_file(context, path.clone()).await;
            app.update(cx, |app, cx| {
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
                    app.pet_git_event(githunk_pet::PetGitEvent::StashSaved, cx);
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
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = bundle
                .write
                .stash_directory(context, dir.clone(), Some(stash_message), true)
                .await;
            app.update(cx, |app, cx| {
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
                    app.pet_git_event(githunk_pet::PetGitEvent::StashSaved, cx);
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

    fn worktree_for_branch(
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
        let Some((id, context, worktree, prev_checkout)) = tab.update(cx, |tab, cx| {
            // Deleting a branch is about the branch, not the commit being on
            // screen: a branch whose tip sits past the loaded page of history
            // is still a branch the sidebar row can name.
            let needs_commit = action.needs_commit();
            let commit_loaded = tab
                .history()
                .is_some_and(|history| history.commits.iter().any(|commit| commit.oid == oid));
            if tab.busy.is_some() || (needs_commit && !commit_loaded) {
                return None;
            }
            let snapshot = tab.snapshot.as_ref()?;
            let context = snapshot.context.clone();
            let prev_checkout = current_checkout_target(snapshot);
            let worktree = tab.active_worktree.clone();
            tab.busy = Some(action.busy_message());
            tab.active_toolbar_op = match &action {
                CommitHistoryAction::Pull | CommitHistoryAction::PullBranch { .. } => {
                    Some(state::ActiveToolbarOperation::Pull)
                }
                CommitHistoryAction::Push
                | CommitHistoryAction::PushBranch { .. }
                | CommitHistoryAction::PushTag { .. } => Some(state::ActiveToolbarOperation::Push),
                _ => None,
            };
            tab.error = None;
            tab.notice = None;
            cx.notify();
            Some((tab.id, context, worktree, prev_checkout))
        }) else {
            return false;
        };
        let operation_generation = tab.update(cx, |tab, _| tab.begin_operation());
        let oid_hex = githunk_git_types::oid_hex(&oid);
        githunk_logger::oplog::repo_action(
            &worktree,
            "commit-op",
            &format!("{action:?} oid={oid_hex}"),
        );
        let started = Instant::now();
        let log_action = format!("{action:?}");
        let log_oid = oid_hex.clone();
        let is_create_tag = matches!(&action, CommitHistoryAction::CreateTag { .. });
        let pet_success_event = match &action {
            CommitHistoryAction::CreateTag { .. } => Some(githunk_pet::PetGitEvent::TagCreated),
            CommitHistoryAction::RebaseOnto(_) => Some(githunk_pet::PetGitEvent::RebaseSuccess),
            CommitHistoryAction::CherryPick => Some(githunk_pet::PetGitEvent::CherryPickSuccess),
            CommitHistoryAction::Revert => Some(githunk_pet::PetGitEvent::RevertSuccess),
            CommitHistoryAction::Reset(githunk_git_types::ResetMode::Hard) => {
                Some(githunk_pet::PetGitEvent::HardResetCompleted)
            }
            _ => None,
        };
        let is_pull_action = matches!(&action, CommitHistoryAction::Pull);
        let is_remote_history_op = matches!(
            &action,
            CommitHistoryAction::Pull
                | CommitHistoryAction::PullBranch { .. }
                | CommitHistoryAction::Push
                | CommitHistoryAction::PushBranch { .. }
        );
        let push_branch_target = match &action {
            CommitHistoryAction::Push => Some(None),
            CommitHistoryAction::PushBranch {
                remote,
                local_branch,
                remote_branch,
            } => Some(Some((
                remote.clone(),
                local_branch.clone(),
                remote_branch.clone(),
            ))),
            _ => None,
        };
        let success_message = action.success_message();
        let operation_worktree = worktree.clone();
        let operation_oid = oid_hex;
        let app = cx.entity();
        spawn_log_refresh_while_busy(id, operation_generation, app.clone(), cx);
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
                            githunk_git_types::Rewrite::Message,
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
                            githunk_git_types::Rewrite::Drop,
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
                            githunk_git_types::Rewrite::MoveUp,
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
                            githunk_git_types::Rewrite::MoveDown,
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
                                _ => unreachable!(),
                            };
                            Some(state::RepoUndoEntry {
                                label,
                                expected_post_head: Some(next_head.clone()),
                                action: state::RepoUndoAction::HeadMove {
                                    prev_head,
                                    next_head,
                                    mode: githunk_git_types::ResetMode::Mixed,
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
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut failed = false;
                let succeeded = current.update(cx, |tab, cx| {
                    // Guard with `operation_generation` (not `tab.generation`): the file
                    // watcher increments `tab.generation` while `git pull`/`push`/etc.
                    // is writing to `.git/`, which must never discard the operation's
                    // completion or leave `tab.busy` permanently stuck.
                    if tab.active_worktree != operation_worktree
                        || !tab.accepts_operation(operation_generation)
                        || !tab.finish_operation(operation_generation)
                    {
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
                    if let Some(pet_event) = pet_success_event {
                        app.pet_git_event(pet_event, cx);
                    } else if is_create_tag {
                        app.pet_git_event(githunk_pet::PetGitEvent::TagCreated, cx);
                    }
                    if is_remote_history_op {
                        app.refresh_tab_inner(current, cx, true, false, true);
                    } else {
                        app.refresh_tab(current, cx);
                    }
                } else if failed {
                    if let (Err(error), Some(branch_target)) = (&result, &push_branch_target)
                        && githunk_git_types::is_push_rejected_non_fast_forward_stderr(
                            error.stderr_text(),
                        )
                    {
                        app.queue_push_rejected_dialog(&current, branch_target.clone(), cx);
                    } else if let (Err(error), Some(None)) = (&result, &push_branch_target) {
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
                                mode: githunk_git_types::PullMode::FastForwardIfPossible,
                            },
                            cx,
                        );
                    }
                    if let Err(error) = &result {
                        app.maybe_queue_missing_git_lfs_dialog(&current, error, cx);
                    }
                    app.refresh_tab_after_failure(current, cx);
                }
                cx.notify();
            });
        })
        .detach();
        true
    }

    pub fn run_pull_action(&mut self, action: settings::PullAction, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let mode = action.to_pull_mode();
        self.run_toolbar_git_operation_with_kind(
            tab,
            Some(state::ActiveToolbarOperation::Pull),
            action.busy_message(),
            action.log_label().to_owned(),
            move |bundle, context| {
                Box::pin(async move { bundle.write.pull_with_mode(context, mode).await })
            },
            Some(action.success_message()),
            cx,
        );
    }

    pub fn run_push_action(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.run_toolbar_git_operation_with_kind(
            tab,
            Some(state::ActiveToolbarOperation::Push),
            t!("commit.pushing").to_string(),
            "push".to_owned(),
            |bundle, context| Box::pin(async move { bundle.write.push(context).await }),
            Some(t!("commit.push_complete").to_string()),
            cx,
        );
    }

    pub fn run_force_push_for_tab(
        &mut self,
        tab: Entity<RepoTab>,
        branch_target: Option<(String, String, String)>,
        cx: &mut Context<Self>,
    ) {
        match branch_target {
            Some((remote, local_branch, remote_branch)) => {
                let log_detail = format!("push --force {remote} {local_branch}:{remote_branch}");
                self.run_toolbar_git_operation_with_kind(
                    tab,
                    Some(state::ActiveToolbarOperation::Push),
                    t!("push_rejected.force_pushing").to_string(),
                    log_detail,
                    move |bundle, context| {
                        Box::pin(async move {
                            bundle
                                .write
                                .push_branch_force(context, remote, local_branch, remote_branch)
                                .await
                        })
                    },
                    Some(t!("push_rejected.force_push_complete").to_string()),
                    cx,
                );
            }
            None => {
                self.run_toolbar_git_operation_with_kind(
                    tab,
                    Some(state::ActiveToolbarOperation::Push),
                    t!("push_rejected.force_pushing").to_string(),
                    "push --force".to_owned(),
                    |bundle, context| {
                        Box::pin(async move { bundle.write.push_force(context).await })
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
        branch_target: Option<(String, String, String)>,
        cx: &mut Context<Self>,
    ) {
        match branch_target {
            Some((remote, local_branch, remote_branch)) => {
                let log_detail = format!("fetch {remote} {remote_branch}:{local_branch}");
                self.run_toolbar_git_operation_with_kind(
                    tab,
                    Some(state::ActiveToolbarOperation::Pull),
                    t!("commit.pulling").to_string(),
                    log_detail,
                    move |bundle, context| {
                        Box::pin(async move {
                            bundle
                                .write
                                .pull_branch(context, remote, remote_branch, local_branch)
                                .await
                        })
                    },
                    Some(t!("commit.pull_complete").to_string()),
                    cx,
                );
            }
            None => {
                let action = match self.settings_form.settings.pull_action {
                    settings::PullAction::FetchAll => settings::PullAction::FastForwardIfPossible,
                    other => other,
                };
                let mode = action.to_pull_mode();
                self.run_toolbar_git_operation_with_kind(
                    tab,
                    Some(state::ActiveToolbarOperation::Pull),
                    action.busy_message(),
                    action.log_label().to_owned(),
                    move |bundle, context| {
                        Box::pin(async move { bundle.write.pull_with_mode(context, mode).await })
                    },
                    Some(action.success_message()),
                    cx,
                );
            }
        }
    }

    pub fn queue_push_rejected_dialog(
        &mut self,
        tab: &Entity<RepoTab>,
        branch_target: Option<(String, String, String)>,
        cx: &mut Context<Self>,
    ) {
        tab.update(cx, |tab, cx| {
            tab.error = None;
            cx.notify();
        });
        self.pending_push_rejected = Some(PendingPushRejected {
            tab: tab.clone(),
            branch_target,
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
        let title = t!("push_rejected.title").to_string();
        let description = match &pending.branch_target {
            Some((remote, local, remote_branch)) => t!(
                "push_rejected.description_branch",
                remote = remote,
                local = local,
                remote_branch = remote_branch
            )
            .to_string(),
            None => t!("push_rejected.description").to_string(),
        };
        let pull_label = t!("push_rejected.pull").to_string();
        let force_push_label = t!("push_rejected.force_push").to_string();
        let cancel_label = t!("common.cancel").to_string();
        let tab = pending.tab;
        let branch_target = pending.branch_target;

        window.defer(cx, move |window, cx| {
            let pull_app = app.clone();
            let pull_tab = tab.clone();
            let pull_target = branch_target.clone();
            let force_app = app.clone();
            let force_tab = tab.clone();
            let force_target = branch_target.clone();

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
                    .child(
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
        mode: githunk_git_types::PullMode,
        remote: String,
        remote_branch: String,
        local_branch: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let log_detail = format!("pull {remote} {remote_branch}");
        self.run_toolbar_git_operation_with_kind(
            tab,
            Some(state::ActiveToolbarOperation::Pull),
            t!("commit.pulling").to_string(),
            log_detail,
            move |bundle, context| {
                Box::pin(async move {
                    bundle
                        .write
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
        self.run_toolbar_git_operation_with_kind(
            tab,
            Some(state::ActiveToolbarOperation::Push),
            t!("commit.pushing").to_string(),
            log_detail,
            move |bundle, context| {
                Box::pin(async move {
                    bundle
                        .write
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
                githunk_git_types::is_pull_no_tracking_information_stderr(stderr)
            }
            RemoteBranchPromptKind::Push => {
                githunk_git_types::is_push_no_upstream_branch_stderr(stderr)
                    || githunk_git_types::is_push_upstream_branch_mismatch_stderr(stderr)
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

    fn git_lfs_install_command() -> &'static str {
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
            .unwrap_or_else(|| githunk_git_types::RepoContext {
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
        if !githunk_git_types::error_mentions_git_lfs_stderr(error.stderr_text()) {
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
                .unwrap_or_else(|| githunk_git_types::RepoContext {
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
                    .gap(px(10.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(colors.muted_foreground)
                            .child(description.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(colors.muted_foreground)
                            .child(install_hint.clone()),
                    )
                    .child(
                        div()
                            .px(px(10.))
                            .py(px(8.))
                            .rounded(px(6.))
                            .bg(colors.secondary)
                            .border_1()
                            .border_color(colors.border)
                            .font_family(mono_font)
                            .text_size(px(12.))
                            .text_color(colors.foreground)
                            .child(install_cmd.clone()),
                    );

                dialog
                    .width(px(460.))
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
            githunk_git_types::RepoContext,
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
            githunk_git_types::RepoContext,
        ) -> githunk_backend::BoxFuture<
            'static,
            Result<(), githunk_backend::BackendError>,
        > + 'static,
        success: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.run_toolbar_git_operation_full(
            tab,
            toolbar_op,
            busy_message,
            log_detail,
            operation,
            success,
            false,
            None,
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
            githunk_git_types::RepoContext,
        ) -> githunk_backend::BoxFuture<
            'static,
            Result<(), githunk_backend::BackendError>,
        > + 'static,
        success: Option<String>,
        clear_commit_draft: bool,
        cx: &mut Context<Self>,
    ) {
        self.run_toolbar_git_operation_with_undo(
            tab,
            busy_message,
            log_detail,
            operation,
            success,
            clear_commit_draft,
            None,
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
            githunk_git_types::RepoContext,
        ) -> githunk_backend::BoxFuture<
            'static,
            Result<(), githunk_backend::BackendError>,
        > + 'static,
        success: Option<String>,
        clear_commit_draft: bool,
        undo_entry: Option<state::RepoUndoEntry>,
        cx: &mut Context<Self>,
    ) {
        self.run_toolbar_git_operation_full(
            tab,
            None,
            busy_message,
            log_detail,
            operation,
            success,
            clear_commit_draft,
            undo_entry,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn run_toolbar_git_operation_full(
        &mut self,
        tab: Entity<RepoTab>,
        toolbar_op: Option<state::ActiveToolbarOperation>,
        busy_message: String,
        log_detail: String,
        operation: impl FnOnce(
            Rc<githunk_backend::RepoServiceBundle>,
            githunk_git_types::RepoContext,
        ) -> githunk_backend::BoxFuture<
            'static,
            Result<(), githunk_backend::BackendError>,
        > + 'static,
        success: Option<String>,
        clear_commit_draft: bool,
        undo_entry: Option<state::RepoUndoEntry>,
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
            tab.busy = Some(busy_message);
            tab.active_toolbar_op = toolbar_op;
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
        let needs_post_head = undo_entry
            .as_ref()
            .is_some_and(|entry| entry.expected_post_head.is_none());
        let pull_mode = if toolbar_op == Some(state::ActiveToolbarOperation::Pull) {
            match log_detail.as_str() {
                "pull-ff" => Some(githunk_git_types::PullMode::FastForwardIfPossible),
                "pull-ff-only" => Some(githunk_git_types::PullMode::FastForwardOnly),
                "pull-rebase" => Some(githunk_git_types::PullMode::Rebase),
                _ => None,
            }
        } else {
            None
        };
        githunk_logger::oplog::repo_action(&worktree, "git-op", &log_detail);
        let app = cx.entity();
        spawn_log_refresh_while_busy(id, generation, app.clone(), cx);
        cx.spawn(async move |_, cx| {
            let result = operation(Rc::clone(&bundle), context.clone()).await;
            let post_head = if result.is_ok() && needs_post_head {
                resolve_head_hex(&bundle, &context).await
            } else {
                None
            };
            app.update(cx, |app, cx| {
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
                        app.pet_git_event(githunk_pet::PetGitEvent::PushSuccess, cx);
                    } else if matches!(toolbar_op, Some(state::ActiveToolbarOperation::Pull)) {
                        app.pet_git_event(githunk_pet::PetGitEvent::PullUpdated, cx);
                    } else if matches!(
                        toolbar_op,
                        Some(
                            state::ActiveToolbarOperation::AbortRebase
                                | state::ActiveToolbarOperation::AbortMerge
                                | state::ActiveToolbarOperation::AbortCherryPick
                                | state::ActiveToolbarOperation::AbortRevert
                        )
                    ) {
                        app.pet_git_event(githunk_pet::PetGitEvent::OperationAborted, cx);
                    } else if matches!(
                        toolbar_op,
                        Some(state::ActiveToolbarOperation::ContinueMerge)
                    ) || log_detail.starts_with("merge")
                    {
                        app.pet_git_event(githunk_pet::PetGitEvent::MergeSuccess, cx);
                    } else if matches!(
                        toolbar_op,
                        Some(state::ActiveToolbarOperation::ContinueCherryPick)
                    ) {
                        app.pet_git_event(githunk_pet::PetGitEvent::CherryPickSuccess, cx);
                    } else if matches!(
                        toolbar_op,
                        Some(state::ActiveToolbarOperation::ContinueRevert)
                    ) {
                        app.pet_git_event(githunk_pet::PetGitEvent::RevertSuccess, cx);
                    } else if log_detail.starts_with("checkout") {
                        app.pet_git_event(githunk_pet::PetGitEvent::BranchSwitched, cx);
                    } else if matches!(toolbar_op, Some(state::ActiveToolbarOperation::Stash))
                        || log_detail.starts_with("stash push")
                    {
                        app.pet_git_event(githunk_pet::PetGitEvent::StashSaved, cx);
                    } else if matches!(toolbar_op, Some(state::ActiveToolbarOperation::Pop))
                        || log_detail.starts_with("stash pop")
                        || log_detail.starts_with("stash apply")
                    {
                        app.pet_git_event(githunk_pet::PetGitEvent::StashPopped, cx);
                    } else if matches!(
                        toolbar_op,
                        Some(state::ActiveToolbarOperation::SaveResolved)
                    ) {
                        app.pet_git_event(githunk_pet::PetGitEvent::ConflictResolved, cx);
                    }
                    if matches!(
                        toolbar_op,
                        Some(
                            state::ActiveToolbarOperation::Pull
                                | state::ActiveToolbarOperation::Push
                        )
                    ) {
                        app.refresh_tab_inner(current, cx, true, false, true);
                    } else {
                        app.refresh_tab(current, cx);
                    }
                } else if failed {
                    if let Err(error) = &result {
                        let lower = error.to_string().to_lowercase();
                        if lower.contains("conflict") || lower.contains("冲突") {
                            app.pet_git_event(githunk_pet::PetGitEvent::MergeConflict, cx);
                        } else {
                            app.pet_git_event(githunk_pet::PetGitEvent::OperationFailed, cx);
                        }
                        if log_detail == "push"
                            && githunk_git_types::is_push_rejected_non_fast_forward_stderr(
                                error.stderr_text(),
                            )
                        {
                            app.queue_push_rejected_dialog(&current, None, cx);
                        } else if log_detail == "push" {
                            app.maybe_queue_remote_branch_prompt(
                                &current,
                                error,
                                RemoteBranchPromptKind::Push,
                                cx,
                            );
                        } else if let Some(mode) = pull_mode {
                            app.maybe_queue_remote_branch_prompt(
                                &current,
                                error,
                                RemoteBranchPromptKind::Pull { mode },
                                cx,
                            );
                        }
                        app.maybe_queue_missing_git_lfs_dialog(&current, error, cx);
                    }
                    app.refresh_tab_after_failure(current, cx);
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
                .map(|oid| githunk_git_types::oid_hex(&oid));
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

    fn run_undo_or_redo(&mut self, is_undo: bool, cx: &mut Context<Self>) {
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
        let app = cx.entity();
        spawn_log_refresh_while_busy(id, generation, app.clone(), cx);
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
            app.update(cx, |app, cx| {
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
                    app.bottom_panel.reflog_loaded_scope = None;
                    if app.bottom_panel.log_panel_open
                        && matches!(app.bottom_panel.bottom_panel_tab, BottomPanelTab::Reflog)
                    {
                        app.ensure_reflog_loaded(true, cx);
                    }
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
    fn open_diverged_remote_checkout_dialog(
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
        let app = cx.entity();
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
            app.update(cx, |app, cx| {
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
                    app.pet_git_event(githunk_pet::PetGitEvent::BranchSwitched, cx);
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
                        SidebarGitAction::CheckoutRemoteBranch(_) => unreachable!(),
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
                        SidebarGitAction::RemoveWorktree(_) => unreachable!(),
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
        let app = cx.entity();
        spawn_log_refresh_while_busy(id, generation, app.clone(), cx);
        let op_path = path.clone();
        cx.spawn(async move |_, cx| {
            let result = if force {
                bundle.write.remove_worktree_force(context, op_path).await
            } else {
                bundle.write.remove_worktree(context, op_path).await
            };
            app.update(cx, |app, cx| {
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
                                    githunk_git_types::classify_worktree_removal_blocker_stderr(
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
                        app.pet_git_event(githunk_pet::PetGitEvent::OperationFailed, cx);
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
        self.run_remote_operation(
            tab,
            t!("sidebar_menu.fetching_remote", name = &name).to_string(),
            t!("sidebar_menu.remote_fetched", name = &name).to_string(),
            log_detail,
            move |bundle, context| {
                Box::pin(async move { bundle.write.fetch_remote(context, op_name).await })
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
            githunk_git_types::RepoContext,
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
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = operation(bundle, context).await;
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut on_success = Some(on_success);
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
                    app.maybe_queue_missing_git_lfs_from_tab_error(&current, cx);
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

#[cfg(test)]
mod pull_no_tracking_tests {
    use super::default_pull_remote_name;
    use githunk_git_types::RemoteInfo;

    fn remote(name: &str) -> RemoteInfo {
        RemoteInfo {
            name: name.to_owned(),
            fetch_url: format!("https://example.com/{name}.git"),
            push_url: None,
        }
    }

    #[test]
    fn default_pull_remote_prefers_origin_then_first() {
        assert_eq!(default_pull_remote_name(&[]), None);
        assert_eq!(
            default_pull_remote_name(&[remote("upstream"), remote("fork")]),
            Some("upstream".to_owned())
        );
        assert_eq!(
            default_pull_remote_name(&[remote("upstream"), remote("origin")]),
            Some("origin".to_owned())
        );
    }

    #[test]
    fn format_git_remote_error_appends_localized_hint_only_on_auth_errors() {
        use super::format_git_remote_error;
        use githunk_git_types::RepoOrigin;

        let non_auth = "fatal: Could not resolve host: github.com";
        assert_eq!(
            format_git_remote_error(non_auth, &RepoOrigin::Local),
            non_auth
        );

        let auth_err = "git@github.com: Permission denied (publickey).";
        let local_msg = format_git_remote_error(auth_err, &RepoOrigin::Local);
        assert!(local_msg.starts_with(auth_err));
        assert!(local_msg.len() > auth_err.len());

        let remote_msg = format_git_remote_error(
            auth_err,
            &RepoOrigin::RemoteWeb {
                endpoint: "https://git.example.com".into(),
            },
        );
        assert!(remote_msg.starts_with(auth_err));
        assert!(remote_msg.len() > auth_err.len());
        assert_ne!(local_msg, remote_msg);
    }
}

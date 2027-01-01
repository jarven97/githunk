use super::*;

fn resolve_branch_remote_pair(facts: &CommitMenuFacts, branch: &str) -> Option<(String, String)> {
    facts
        .branch_upstreams
        .iter()
        .find(|(local, _)| local == branch)
        .map(|(_, tracking)| split_remote(tracking))
        .or_else(|| {
            facts
                .associated_remotes_for(branch)
                .first()
                .map(|r| split_remote(r))
        })
        .or_else(|| {
            facts
                .remote
                .as_ref()
                .map(|remote| (remote.clone(), branch.to_owned()))
        })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build(
    menu: PopupMenu,
    host: CommitMenuHost,
    tab: Entity<RepoTab>,
    scope: CommitMenuScope,
    oid: Option<[u8; 20]>,
    focused_branch: Option<String>,
    fallback_owner_oid: Option<[u8; 20]>,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let Some(oid) = oid else {
        let rem_size = window.rem_size();
        return menu
            .min_w(gpui_kit::rems(15.0).to_pixels(rem_size))
            .max_h(gpui_kit::rems(28.75).to_pixels(rem_size))
            .scrollable(true);
    };
    let target = CommitMenuTarget {
        host,
        tab,
        scope,
        oid,
    };
    let facts = facts(&target, focused_branch, fallback_owner_oid, cx);
    let commit = target.tab.read(cx).history().and_then(|history| {
        history
            .commits
            .iter()
            .find(|commit| commit.oid == target.oid)
            .cloned()
    });
    let parent_count = commit.as_ref().map_or(1, |c| c.parents.len());
    let is_head = target
        .tab
        .read(cx)
        .history()
        .and_then(|history| history.head)
        == Some(oid);
    let caps = CommitRowMenuCapabilities::from_context(&facts, parent_count, is_head);
    let current = (target.host.commit_action_is_current)(
        target.scope.tab_id,
        target.scope.worktree.as_path(),
        target.oid,
        cx,
    );
    let scope_active = target.scope.is_active(&target.host, cx);
    let tab_busy = target.tab.read(cx).busy.is_some();
    let disabled = tab_busy || !scope_active || !current;
    let custom_disabled = tab_busy || !scope_active;
    let rem_size = window.rem_size();
    let max_height = (window.viewport_size().height - rems(7.5).to_pixels(rem_size))
        .max(rems(15.0).to_pixels(rem_size));
    let mut menu = menu
        .min_w(rems(18.75).to_pixels(rem_size))
        .max_h(max_height)
        .scrollable(true);

    // A stopped rebase has to be escapable from here, and GitKraken keeps it out
    // of the regular order, so it leads the menu and never leaves a stray rule
    // at the top.
    if facts.mid_rebase {
        let continue_target = target.clone();
        let skip_target = target.clone();
        let abort_target = target.clone();
        let rebase_disabled = custom_disabled || !scope_active;
        menu = menu
            .item(
                PopupMenuItem::new(crate::t!("rebase.continue_action").to_string())
                    .icon(Icon::new(IconName::Check))
                    .disabled(rebase_disabled)
                    .on_click(move |_, _, cx| {
                        if continue_target.scope.is_active(&continue_target.host, cx)
                            && continue_target.tab.read(cx).busy.is_none()
                        {
                            (continue_target.host.continue_rebase)(&continue_target.tab, cx);
                        }
                    }),
            )
            .item(
                PopupMenuItem::new(crate::t!("rebase.skip_action").to_string())
                    .icon(Icon::new(IconName::ArrowRight))
                    .disabled(rebase_disabled)
                    .on_click(move |_, _, cx| {
                        if skip_target.scope.is_active(&skip_target.host, cx)
                            && skip_target.tab.read(cx).busy.is_none()
                        {
                            (skip_target.host.skip_rebase)(&skip_target.tab, cx);
                        }
                    }),
            )
            .item(
                PopupMenuItem::new(crate::t!("commit_menu.abort_rebase").to_string())
                    .icon(Icon::new(IconName::TriangleAlert))
                    .disabled(rebase_disabled)
                    .on_click(move |_, _, cx| {
                        if abort_target.scope.is_active(&abort_target.host, cx)
                            && abort_target.tab.read(cx).busy.is_none()
                        {
                            (abort_target.host.abort_rebase)(&abort_target.tab, cx);
                        }
                    }),
            )
            .separator();
    }

    // Remote sync & branch actions aligned with GitKraken:
    // - Current HEAD tip: Pull / Push / Set Upstream
    // - Non-current local branches: Pull (fast-forward) / Push / Merge into HEAD
    // - Remote branches (when no local branch on this commit): Merge into HEAD
    if caps.show_remote_sync {
        let tip_of_current = facts.tip_of_current() && !custom_disabled;
        let head_push_key = target.tab.read(cx).current_branch_push_key();
        let can_push_head = scope_active
            && facts.tip_of_current()
            && target.tab.read(cx).can_push_target(&head_push_key);
        menu = menu
            .item(menu_action(
                crate::t!("commit_menu.pull").to_string(),
                IconName::CloudDownload,
                &target,
                CommitHistoryAction::Pull,
                !tip_of_current,
            ))
            .item(menu_push_action(
                crate::t!("commit_menu.push").to_string(),
                IconName::CloudUpload,
                &target,
                CommitHistoryAction::Push,
                head_push_key,
                !can_push_head,
            ));
        let upstream =
            facts
                .current_branch
                .clone()
                .zip(facts.remote.clone())
                .map(|(branch, remote)| CommitHistoryAction::SetUpstream {
                    tracking: format!("{remote}/{branch}"),
                    branch,
                });
        menu = menu
            .item(match upstream {
                Some(action) => menu_branch_action(
                    crate::t!("commit_menu.set_upstream").to_string(),
                    IconName::Link,
                    &target,
                    action,
                    custom_disabled,
                ),
                None => PopupMenuItem::new(crate::t!("commit_menu.set_upstream").to_string())
                    .icon(Icon::new(IconName::Link))
                    .disabled(true),
            })
            .separator();
    } else if !facts.branches.is_empty() || !facts.remote_branches.is_empty() {
        let focused_local = facts
            .focused_local_branch()
            .filter(|branch| facts.current_branch.as_deref() != Some(branch.as_str()));
        let focused_remote = facts.focused_remote_branch();
        let local_targets: Vec<String> = match focused_local {
            Some(branch) => vec![branch],
            None if focused_remote.is_some() => Vec::new(),
            None => facts.branches.clone(),
        };
        let remote_targets: Vec<String> = match focused_remote {
            Some(branch) => vec![branch],
            None if local_targets.is_empty() => facts.remote_branches.clone(),
            None => Vec::new(),
        };

        if !local_targets.is_empty() {
            let pull_target = target.clone();
            let push_target = target.clone();
            let pull_facts = facts.clone();
            let push_facts = facts.clone();
            let syncable: Vec<String> = local_targets
                .iter()
                .filter(|b| resolve_branch_remote_pair(&facts, b).is_some())
                .cloned()
                .collect();
            if !syncable.is_empty() {
                menu = branch_picker(
                    menu,
                    IconName::CloudDownload,
                    crate::t!("commit_menu.pull").to_string(),
                    |branch| crate::t!("commit_menu.pull_named", name = branch).to_string(),
                    syncable.clone(),
                    crate::t!("commit_menu.pull").to_string(),
                    custom_disabled,
                    window,
                    cx,
                    move |branch, _, cx| {
                        if let Some((remote, remote_branch)) =
                            resolve_branch_remote_pair(&pull_facts, &branch)
                        {
                            let ready = pull_target.scope.is_active(&pull_target.host, cx)
                                && pull_target.tab.read(cx).busy.is_none();
                            if ready {
                                (pull_target.host.run_commit_operation)(
                                    pull_target.tab.clone(),
                                    pull_target.oid,
                                    CommitHistoryAction::PullBranch {
                                        remote,
                                        remote_branch,
                                        local_branch: branch,
                                    },
                                    cx,
                                );
                            }
                        }
                    },
                );
                let push_disabled_by_branch: std::collections::HashMap<String, bool> = {
                    let tab_read = target.tab.read(cx);
                    syncable
                        .iter()
                        .map(|branch| {
                            let key = RepoTab::push_branch_key(branch);
                            (
                                branch.clone(),
                                !scope_active || !tab_read.can_push_target(&key),
                            )
                        })
                        .collect()
                };
                menu = branch_picker_with_disabled(
                    menu,
                    IconName::CloudUpload,
                    crate::t!("commit_menu.push").to_string(),
                    |branch| crate::t!("commit_menu.push_named", name = branch).to_string(),
                    syncable,
                    crate::t!("commit_menu.push").to_string(),
                    move |branch| push_disabled_by_branch.get(branch).copied().unwrap_or(true),
                    window,
                    cx,
                    move |branch, _, cx| {
                        if let Some((remote, remote_branch)) =
                            resolve_branch_remote_pair(&push_facts, &branch)
                        {
                            let push_key = RepoTab::push_branch_key(&branch);
                            let ready = push_target.scope.is_active(&push_target.host, cx)
                                && push_target.tab.read(cx).can_push_target(&push_key);
                            if ready {
                                (push_target.host.run_commit_operation)(
                                    push_target.tab.clone(),
                                    push_target.oid,
                                    CommitHistoryAction::PushBranch {
                                        remote,
                                        local_branch: branch,
                                        remote_branch,
                                    },
                                    cx,
                                );
                            }
                        }
                    },
                );
            }
        }

        if let Some(checked_out) = facts.checked_out.clone() {
            let merge_sources: Vec<String> = if !local_targets.is_empty() {
                local_targets.clone()
            } else {
                remote_targets.clone()
            };
            if !merge_sources.is_empty() {
                let merge_target = target.clone();
                let current_name = checked_out.clone();
                menu = branch_picker(
                    menu,
                    IconName::GitMerge,
                    crate::t!(
                        "commit_menu.merge_into",
                        source = "...",
                        target = &current_name
                    )
                    .to_string(),
                    move |branch| {
                        crate::t!(
                            "commit_menu.merge_into",
                            source = branch,
                            target = &current_name
                        )
                        .to_string()
                    },
                    merge_sources,
                    String::new(),
                    custom_disabled,
                    window,
                    cx,
                    move |branch, _, cx| {
                        let ready = merge_target.scope.is_active(&merge_target.host, cx)
                            && merge_target.tab.read(cx).busy.is_none();
                        if ready {
                            (merge_target.host.run_commit_operation)(
                                merge_target.tab.clone(),
                                merge_target.oid,
                                CommitHistoryAction::MergeBranch(branch),
                                cx,
                            );
                        }
                    },
                );
            }
        }
        menu = menu.separator();
    }

    // Checkout: submenu when branches label this commit, flat item on plain commits.
    let checkout_branches = facts.branches.clone();
    let checkout_remote_entries = facts.checkoutable_remote_branches();
    let checkout_target = target.clone();
    if caps.show_checkout_submenu {
        menu = menu.submenu_with_icon(
            Some(Icon::new(IconName::GitCommitVertical)),
            crate::t!("commit_menu.checkout").to_string(),
            window,
            cx,
            move |submenu, window, _| {
                let mut submenu = submenu.min_w(rems(17.5).to_pixels(window.rem_size()));
                for branch in &checkout_branches {
                    let label = crate::t!("commit_menu.checkout_named", name = branch).to_string();
                    let action = CommitHistoryAction::CheckoutBranch(branch.clone());
                    submenu = submenu.item(menu_branch_action(
                        label,
                        IconName::GitBranch,
                        &checkout_target,
                        action,
                        custom_disabled,
                    ));
                }
                for (remote_branch, local_branch, create_tracking) in &checkout_remote_entries {
                    let label =
                        crate::t!("commit_menu.checkout_named", name = remote_branch).to_string();
                    let action = CommitHistoryAction::CheckoutRemoteBranch {
                        remote_branch: remote_branch.clone(),
                        local_branch: local_branch.clone(),
                        create_tracking: *create_tracking,
                    };
                    submenu = submenu.item(menu_branch_action(
                        label,
                        IconName::Globe,
                        &checkout_target,
                        action,
                        custom_disabled,
                    ));
                }
                submenu.item(menu_action(
                    crate::t!("commit_menu.checkout_detached").to_string(),
                    IconName::GitCommitVertical,
                    &checkout_target,
                    CommitHistoryAction::Checkout,
                    disabled,
                ))
            },
        );
    } else {
        menu = menu.item(menu_action(
            crate::t!("commit_menu.checkout_detached").to_string(),
            IconName::GitCommitVertical,
            &checkout_target,
            CommitHistoryAction::Checkout,
            disabled,
        ));
    }

    // A worktree starts at a commit or at one of its branches.
    let worktree_target = target.clone();
    let worktree_branches = facts.targeted_local_branches();
    let worktree_start = githunk_core::oid_hex(&oid);
    if caps.show_worktree_submenu {
        menu = menu.submenu_with_icon(
            Some(Icon::new(IconName::FolderPlus)),
            crate::t!("commit_menu.worktree").to_string(),
            window,
            cx,
            move |submenu, window, _| {
                let mut submenu = submenu.min_w(rems(17.5).to_pixels(window.rem_size()));
                for branch in &worktree_branches {
                    let label = crate::t!("commit_menu.worktree_named", name = branch).to_string();
                    let target = worktree_target.clone();
                    let start = branch.clone();
                    submenu = submenu.item(
                        PopupMenuItem::new(label)
                            .icon(Icon::new(IconName::GitBranch))
                            .disabled(disabled)
                            .on_click(move |_, window, cx| {
                                open_worktree_dialog(&target, start.clone(), window, cx);
                            }),
                    );
                }
                let target = worktree_target.clone();
                let start = worktree_start.clone();
                submenu.item(
                    PopupMenuItem::new(crate::t!("commit_menu.worktree_commit").to_string())
                        .icon(Icon::new(IconName::GitCommitVertical))
                        .disabled(disabled)
                        .on_click(move |_, window, cx| {
                            open_worktree_dialog(&target, start.clone(), window, cx);
                        }),
                )
            },
        );
    } else {
        let target = worktree_target;
        let start = worktree_start;
        menu = menu.item(
            PopupMenuItem::new(crate::t!("commit_menu.worktree_from_commit").to_string())
                .icon(Icon::new(IconName::FolderPlus))
                .disabled(disabled)
                .on_click(move |_, window, cx| {
                    open_worktree_dialog(&target, start.clone(), window, cx);
                }),
        );
    }

    menu = menu.separator().item(name_dialog_action(
        crate::t!("commit_menu.create_branch").to_string(),
        IconName::GitBranch,
        &target,
        NameDialogKind::Branch,
        disabled,
    ));

    let reset_target = target.clone();
    // GitKraken names the branch the reset moves, so the row cannot be mistaken
    // for one that rewrites the commit itself.
    let reset_label = match facts.checked_out.as_deref() {
        Some(branch) => crate::t!("commit_menu.reset_named", name = branch).to_string(),
        None => crate::t!("commit_menu.reset").to_string(),
    };
    menu = menu.submenu_with_icon(
        Some(Icon::new(IconName::RotateCcw)),
        reset_label,
        window,
        cx,
        move |submenu, window, _| {
            submenu
                .min_w(rems(20.25).to_pixels(window.rem_size()))
                .item(reset_menu_item(
                    crate::t!("commit_menu.reset_soft").to_string(),
                    ResetMode::Soft,
                    &reset_target,
                    disabled,
                ))
                .item(reset_menu_item(
                    crate::t!("commit_menu.reset_mixed").to_string(),
                    ResetMode::Mixed,
                    &reset_target,
                    disabled,
                ))
                .item(reset_menu_item(
                    crate::t!("commit_menu.reset_hard").to_string(),
                    ResetMode::Hard,
                    &reset_target,
                    disabled,
                ))
        },
    );

    menu = menu.separator();

    // Level-2: Rewrite & history
    let has_rewrite_section = caps.show_cherry_pick
        || facts.checked_out.is_some()
        || caps.show_edit_message
        || caps.show_revert
        || caps.show_drop_and_move;
    if has_rewrite_section {
        let rewrite_target = target.clone();
        let checked_out_name = facts.checked_out.clone();
        let mid_rebase = facts.mid_rebase;
        menu = menu.submenu_with_icon(
            Some(Icon::new(IconName::GitCommitVertical)),
            crate::t!("commit_menu.submenu_rewrite").to_string(),
            window,
            cx,
            move |submenu, window, _| {
                let mut submenu = submenu.min_w(rems(18.75).to_pixels(window.rem_size()));
                let mut has_top = false;
                if caps.show_cherry_pick {
                    submenu = submenu.item(menu_action(
                        crate::t!("commit_menu.cherry_pick").to_string(),
                        IconName::GitFork,
                        &rewrite_target,
                        CommitHistoryAction::CherryPick,
                        disabled,
                    ));
                    has_top = true;
                }
                if let Some(checked_out) = checked_out_name.as_deref() {
                    let target_hex = githunk_core::oid_hex(&oid);
                    submenu = submenu.item(menu_action(
                        crate::t!("commit_menu.rebase_onto_commit", current = checked_out)
                            .to_string(),
                        IconName::GitBranch,
                        &rewrite_target,
                        CommitHistoryAction::RebaseOnto(target_hex),
                        disabled || mid_rebase,
                    ));
                    has_top = true;
                }
                if caps.show_drop_and_move {
                    let rebase_target = rewrite_target.clone();
                    submenu = submenu.item(
                        PopupMenuItem::new(crate::t!("rebase.menu_action").to_string())
                            .icon(Icon::new(IconName::GitBranch))
                            .disabled(disabled || mid_rebase)
                            .on_click(move |_, window, cx| {
                                if is_action_available(&rebase_target, cx) {
                                    (rebase_target.host.open_interactive_rebase)(
                                        rebase_target.tab.clone(),
                                        rebase_target.oid,
                                        window,
                                        cx,
                                    );
                                }
                            }),
                    );
                    has_top = true;
                }

                let has_mid = caps.show_edit_message || caps.show_revert || caps.show_drop_and_move;
                if has_top && has_mid {
                    submenu = submenu.separator();
                }

                if caps.show_edit_message {
                    submenu = submenu.item(edit_message_action(&rewrite_target, disabled));
                }
                if caps.show_revert {
                    submenu = submenu.item(menu_action(
                        crate::t!("commit_menu.revert").to_string(),
                        IconName::Undo2,
                        &rewrite_target,
                        CommitHistoryAction::Revert,
                        disabled,
                    ));
                }
                if caps.show_drop_and_move {
                    submenu = submenu.item(menu_action(
                        crate::t!("commit_menu.drop_commit").to_string(),
                        IconName::Trash,
                        &rewrite_target,
                        CommitHistoryAction::DropCommit,
                        disabled,
                    ));
                    if caps.show_move_up {
                        submenu = submenu.item(menu_action(
                            crate::t!("commit_menu.move_up").to_string(),
                            IconName::ArrowUp,
                            &rewrite_target,
                            CommitHistoryAction::MoveUp,
                            disabled,
                        ));
                    }
                    submenu = submenu
                        .item(menu_action(
                            crate::t!("commit_menu.move_down").to_string(),
                            IconName::ArrowDown,
                            &rewrite_target,
                            CommitHistoryAction::MoveDown,
                            disabled,
                        ))
                        .separator()
                        .item({
                            let bisect_target = rewrite_target.clone();
                            PopupMenuItem::new(crate::t!("bisect.menu_start_good").to_string())
                                .icon(Icon::new(IconName::Search))
                                .disabled(disabled || mid_rebase)
                                .on_click(move |_, _, cx| {
                                    if is_action_available(&bisect_target, cx) {
                                        (bisect_target.host.start_bisect_good)(
                                            bisect_target.tab.clone(),
                                            bisect_target.oid,
                                            cx,
                                        );
                                    }
                                })
                        });
                }
                submenu
            },
        );
    }

    // Level-2: Compare & review
    let primary_branch = facts.primary_branch_on_commit();
    if commit.is_some() || primary_branch.is_some() {
        let compare_target = target.clone();
        let compare_commit = commit.clone();
        let review_branch = primary_branch.clone();
        menu = menu.submenu_with_icon(
            Some(Icon::new(IconName::GitCompareArrows)),
            crate::t!("commit_menu.submenu_compare_review").to_string(),
            window,
            cx,
            move |submenu, window, cx| {
                let mut submenu = submenu.min_w(rems(18.75).to_pixels(window.rem_size()));
                if let Some(commit) = compare_commit.clone() {
                    submenu = (compare_target.host.append_compare_menu)(
                        &compare_target.tab,
                        commit,
                        submenu,
                        cx,
                    );
                }
                if let Some(review_branch) = review_branch.clone() {
                    let plugin_items = (compare_target.host.branch_plugin_items)(cx);
                    if !plugin_items.is_empty() {
                        if compare_commit.is_some() {
                            submenu = submenu.separator();
                        }
                        for item in plugin_items {
                            let on_run = compare_target.host.run_branch_plugin_item.clone();
                            let command_id = item.id;
                            let branch_name = review_branch.clone();
                            submenu = submenu.item(
                                PopupMenuItem::new(item.label)
                                    .icon(Icon::new(item.icon))
                                    .disabled(custom_disabled)
                                    .on_click(move |_, window, cx| {
                                        on_run(command_id.clone(), branch_name.clone(), window, cx);
                                    }),
                            );
                        }
                    }
                }
                if let Some(commit) = compare_commit.as_ref() {
                    let commit_items = (compare_target.host.commit_plugin_items)(cx);
                    if !commit_items.is_empty() {
                        let author_email = commit.author_email().to_owned();
                        let author_name = commit.author_name().to_owned();
                        submenu = submenu.separator();
                        for item in commit_items {
                            let on_run = compare_target.host.run_commit_plugin_item.clone();
                            let command_id = item.id;
                            let email = author_email.clone();
                            let name = author_name.clone();
                            submenu = submenu.item(
                                PopupMenuItem::new(item.label)
                                    .icon(Icon::new(item.icon))
                                    .on_click(move |_, window, cx| {
                                        on_run(
                                            command_id.clone(),
                                            email.clone(),
                                            name.clone(),
                                            window,
                                            cx,
                                        );
                                    }),
                            );
                        }
                    }
                }
                submenu
            },
        );
    }

    // Level-2: Copy & patch
    let clipboard_patch = cx.read_from_clipboard().and_then(|item| item.text());
    let copy_target = target.clone();
    let copy_commit = commit;
    let copy_branch = primary_branch;
    menu = menu.submenu_with_icon(
        Some(Icon::new(IconName::Copy)),
        crate::t!("commit_menu.submenu_copy_patch").to_string(),
        window,
        cx,
        move |submenu, window, cx| {
            let mut submenu = submenu.min_w(rems(18.75).to_pixels(window.rem_size()));
            let mut has_copy_items = false;
            if let Some(commit) = copy_commit.clone() {
                submenu = (copy_target.host.append_copy_patch_menu)(
                    &copy_target.tab,
                    commit,
                    copy_branch.clone(),
                    submenu,
                    cx,
                );
                has_copy_items = true;
            } else if let Some(branch) = copy_branch.clone() {
                submenu = submenu.item(
                    PopupMenuItem::new(crate::t!("commit_menu.copy_branch").to_string())
                        .icon(Icon::new(IconName::GitBranch))
                        .disabled(!scope_active)
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                branch.clone(),
                            ));
                        }),
                );
                has_copy_items = true;
            }
            if has_copy_items {
                submenu = submenu.separator();
            }
            submenu.item(match clipboard_patch.clone() {
                Some(patch) if !patch.trim().is_empty() => menu_branch_action(
                    crate::t!("commit_menu.apply_patch").to_string(),
                    IconName::FileDiff,
                    &copy_target,
                    CommitHistoryAction::ApplyPatch(patch.into_bytes()),
                    custom_disabled,
                ),
                _ => PopupMenuItem::new(crate::t!("commit_menu.apply_patch").to_string())
                    .icon(Icon::new(IconName::FileDiff))
                    .disabled(true),
            })
        },
    );

    // Level-2: Create tag
    let tag_target = target.clone();
    menu = menu.submenu_with_icon(
        Some(Icon::new(IconName::TagPlus)),
        crate::t!("commit_menu.submenu_tag").to_string(),
        window,
        cx,
        move |submenu, window, _| {
            submenu
                .min_w(rems(16.25).to_pixels(window.rem_size()))
                .item(name_dialog_action(
                    crate::t!("commit_menu.create_tag").to_string(),
                    IconName::TagPlus,
                    &tag_target,
                    NameDialogKind::Tag,
                    disabled,
                ))
                .item(name_dialog_action(
                    crate::t!("commit_menu.create_annotated_tag").to_string(),
                    IconName::Tag,
                    &tag_target,
                    NameDialogKind::AnnotatedTag,
                    disabled,
                ))
        },
    );

    // Keep graph visibility (Solo / Hide) at Level 1 so multi-branch pickers
    // remain at most 2 levels deep.
    menu = menu.separator();
    menu = solo_submenu(menu, &target, &facts, custom_disabled, window, cx);
    menu = hide_menu_entry(menu, &target, &facts, custom_disabled, window, cx);

    // Branch management & danger zone (rename + consolidated delete submenu)
    menu = branch_section(menu, &target, &facts, &caps, custom_disabled, window, cx);

    menu
}

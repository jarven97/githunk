use super::*;

/// A specific Git reference (Tag, Local Branch, or Remote Branch) targeted
/// either from the Graph `BRANCH / TAG` dropdown or from the Left Sidebar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RefMenuTarget {
    Tag(String),
    LocalBranch(String),
    RemoteBranch(String),
}

fn copy_text_item(label: String, icon: IconName, value: String, disabled: bool) -> PopupMenuItem {
    PopupMenuItem::new(label)
        .icon(Icon::new(icon))
        .disabled(disabled)
        .on_click(move |_, _, cx| {
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(value.clone()));
        })
}

fn reset_submenu(
    menu: PopupMenu,
    target: &CommitMenuTarget,
    checked_out: Option<&str>,
    disabled: bool,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let reset_target = target.clone();
    let reset_label = match checked_out {
        Some(branch) => crate::t!("commit_menu.reset_named", name = branch).to_string(),
        None => crate::t!("commit_menu.reset").to_string(),
    };
    menu.submenu_with_icon(
        Some(Icon::new(IconName::RotateCcw)),
        reset_label,
        window,
        cx,
        move |submenu, _, _| {
            submenu
                .min_w(px(324.0))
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
    )
}

fn remote_info_list(tab: &RepoTab) -> Vec<githunk_git_core::RemoteInfo> {
    tab.snapshot
        .as_ref()
        .map(|s| s.remotes.clone())
        .unwrap_or_default()
}

/// Builds a GitKraken-aligned context menu for a specific reference (Tag,
/// Local Branch, or Remote Branch), shared identically between the Graph
/// `BRANCH / TAG` column and the Left Sidebar.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_ref_menu(
    menu: PopupMenu,
    host: CommitMenuHost,
    tab: Entity<RepoTab>,
    scope: CommitMenuScope,
    oid: Option<[u8; 20]>,
    ref_target: RefMenuTarget,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    match ref_target {
        RefMenuTarget::Tag(tag) => build_tag_menu(menu, host, tab, scope, oid, tag, window, cx),
        RefMenuTarget::LocalBranch(branch) => {
            build_local_branch_menu(menu, host, tab, scope, oid, branch, window, cx)
        }
        RefMenuTarget::RemoteBranch(remote_branch) => {
            build_remote_branch_menu(menu, host, tab, scope, oid, remote_branch, window, cx)
        }
    }
}

/// GitKraken-aligned Tag context menu (used by both Graph tag pills and Sidebar Tags).
#[allow(clippy::too_many_arguments)]
fn build_tag_menu(
    menu: PopupMenu,
    host: CommitMenuHost,
    tab: Entity<RepoTab>,
    scope: CommitMenuScope,
    oid: Option<[u8; 20]>,
    tag: String,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let max_height = (window.viewport_size().height - px(120.0)).max(px(240.0));
    let mut menu = menu.min_w(px(290.0)).max_h(max_height).scrollable(true);

    let resolved_oid = oid.unwrap_or([0u8; 20]);
    let target = CommitMenuTarget {
        host: host.clone(),
        tab: tab.clone(),
        scope: scope.clone(),
        oid: resolved_oid,
    };
    let facts = facts(&target, None, None, cx);
    let remotes = remote_info_list(tab.read(cx));
    let scope_active = scope.is_active(&host, cx);
    let tab_busy = tab.read(cx).busy.is_some();
    let op_disabled = tab_busy || !scope_active;
    let commit_current = oid.is_some_and(|id| {
        (host.commit_action_is_current)(scope.tab_id, scope.worktree.as_path(), id, cx)
    });
    let commit_disabled = op_disabled || !commit_current;

    // 1. Push <tag> to <remote>
    if !remotes.is_empty() {
        if remotes.len() == 1 {
            let remote = remotes[0].name.clone();
            menu = menu.item(menu_branch_action(
                crate::t!("commit_menu.push_tag_named", name = &tag, remote = &remote).to_string(),
                IconName::CloudUpload,
                &target,
                CommitHistoryAction::PushTag {
                    remote,
                    tag: tag.clone(),
                },
                op_disabled,
            ));
        } else {
            let push_remotes: Vec<String> = remotes.iter().map(|r| r.name.clone()).collect();
            let push_target = target.clone();
            let push_tag = tag.clone();
            menu = menu.submenu_with_icon(
                Some(Icon::new(IconName::CloudUpload)),
                crate::t!("commit_menu.push_tag").to_string(),
                window,
                cx,
                move |mut submenu, _, _| {
                    submenu = submenu.min_w(px(240.0));
                    for remote in &push_remotes {
                        let label = crate::t!(
                            "commit_menu.push_tag_named",
                            name = &push_tag,
                            remote = remote
                        )
                        .to_string();
                        submenu = submenu.item(menu_branch_action(
                            label,
                            IconName::CloudUpload,
                            &push_target,
                            CommitHistoryAction::PushTag {
                                remote: remote.clone(),
                                tag: push_tag.clone(),
                            },
                            op_disabled,
                        ));
                    }
                    submenu
                },
            );
        }
    }

    // 2. Rebase <current_branch> onto <tag>
    if let Some(checked_out) = facts.checked_out.as_deref() {
        menu = menu.item(menu_branch_action(
            crate::t!(
                "commit_menu.rebase_onto",
                current = checked_out,
                target = &tag
            )
            .to_string(),
            IconName::GitBranch,
            &target,
            CommitHistoryAction::RebaseOnto(tag.clone()),
            op_disabled || facts.mid_rebase,
        ));
    }

    // 3. Checkout this commit & Create worktree from this commit
    let worktree_target = target.clone();
    let worktree_start = oid
        .map(|id| githunk_git_core::oid_hex(&id))
        .unwrap_or_else(|| tag.clone());
    menu = menu
        .separator()
        .item(menu_action(
            crate::t!("commit_menu.checkout_detached").to_string(),
            IconName::GitCommitVertical,
            &target,
            CommitHistoryAction::Checkout,
            commit_disabled,
        ))
        .item(
            PopupMenuItem::new(crate::t!("commit_menu.worktree_from_commit").to_string())
                .icon(Icon::new(IconName::FolderPlus))
                .disabled(commit_disabled)
                .on_click(move |_, window, cx| {
                    open_worktree_dialog(&worktree_target, worktree_start.clone(), window, cx);
                }),
        );

    // 4. Create branch here, Reset <current> to this commit >, Revert commit
    menu = menu.separator().item(name_dialog_action(
        crate::t!("commit_menu.create_branch").to_string(),
        IconName::GitBranch,
        &target,
        NameDialogKind::Branch,
        commit_disabled,
    ));
    menu = reset_submenu(
        menu,
        &target,
        facts.checked_out.as_deref(),
        commit_disabled,
        window,
        cx,
    );
    menu = menu.item(menu_action(
        crate::t!("commit_menu.revert").to_string(),
        IconName::Undo2,
        &target,
        CommitHistoryAction::Revert,
        commit_disabled,
    ));

    // 5. Delete <tag> locally / from <remote> / everywhere
    let del_local_tab = tab.clone();
    let del_local_host = host.clone();
    let del_local_scope = scope.clone();
    let del_local_tag = tag.clone();
    menu = menu.separator().item(
        PopupMenuItem::new(crate::t!("commit_menu.delete_tag_locally", name = &tag).to_string())
            .icon(Icon::new(IconName::Trash))
            .disabled(op_disabled)
            .on_click(move |_, window, cx| {
                confirm_delete_local_tag(
                    del_local_tab.clone(),
                    del_local_host.clone(),
                    del_local_scope.clone(),
                    del_local_tag.clone(),
                    window,
                    cx,
                );
            }),
    );

    if !remotes.is_empty() {
        if remotes.len() == 1 {
            let remote = remotes[0].name.clone();
            let tab_r = tab.clone();
            let host_r = host.clone();
            let scope_r = scope.clone();
            let tag_r = tag.clone();
            let remote_r = remote.clone();
            let tab_b = tab.clone();
            let host_b = host.clone();
            let scope_b = scope.clone();
            let tag_b = tag.clone();
            let remote_b = remote.clone();
            menu = menu
                .item(
                    PopupMenuItem::new(
                        crate::t!(
                            "commit_menu.delete_tag_from_remote",
                            name = &tag,
                            remote = &remote
                        )
                        .to_string(),
                    )
                    .icon(Icon::new(IconName::CloudOff))
                    .disabled(op_disabled)
                    .on_click(move |_, window, cx| {
                        confirm_delete_remote_tag(
                            tab_r.clone(),
                            host_r.clone(),
                            scope_r.clone(),
                            remote_r.clone(),
                            tag_r.clone(),
                            window,
                            cx,
                        );
                    }),
                )
                .item(
                    PopupMenuItem::new(
                        crate::t!(
                            "commit_menu.delete_tag_everywhere_named",
                            name = &tag,
                            remote = &remote
                        )
                        .to_string(),
                    )
                    .icon(Icon::new(IconName::TriangleAlert))
                    .disabled(op_disabled)
                    .on_click(move |_, window, cx| {
                        confirm_delete_tag_everywhere(
                            tab_b.clone(),
                            host_b.clone(),
                            scope_b.clone(),
                            remote_b.clone(),
                            tag_b.clone(),
                            window,
                            cx,
                        );
                    }),
                );
        } else {
            let remotes_r: Vec<String> = remotes.iter().map(|r| r.name.clone()).collect();
            let tab_r = tab.clone();
            let host_r = host.clone();
            let scope_r = scope.clone();
            let tag_r = tag.clone();
            menu = menu.submenu_with_icon(
                Some(Icon::new(IconName::CloudOff)),
                crate::t!("commit_menu.delete_remote_tag").to_string(),
                window,
                cx,
                move |mut submenu, _, _| {
                    submenu = submenu.min_w(px(240.0));
                    for remote in &remotes_r {
                        let tab = tab_r.clone();
                        let host = host_r.clone();
                        let scope = scope_r.clone();
                        let tag = tag_r.clone();
                        let remote = remote.clone();
                        submenu = submenu.item(
                            PopupMenuItem::new(
                                crate::t!(
                                    "commit_menu.delete_tag_from_remote",
                                    name = &tag,
                                    remote = &remote
                                )
                                .to_string(),
                            )
                            .disabled(op_disabled)
                            .on_click(move |_, window, cx| {
                                confirm_delete_remote_tag(
                                    tab.clone(),
                                    host.clone(),
                                    scope.clone(),
                                    remote.clone(),
                                    tag.clone(),
                                    window,
                                    cx,
                                );
                            }),
                        );
                    }
                    submenu
                },
            );

            let remotes_b: Vec<String> = remotes.iter().map(|r| r.name.clone()).collect();
            let tab_b = tab.clone();
            let host_b = host.clone();
            let scope_b = scope.clone();
            let tag_b = tag.clone();
            menu = menu.submenu_with_icon(
                Some(Icon::new(IconName::TriangleAlert)),
                crate::t!("commit_menu.delete_tag_everywhere").to_string(),
                window,
                cx,
                move |mut submenu, _, _| {
                    submenu = submenu.min_w(px(240.0));
                    for remote in &remotes_b {
                        let tab = tab_b.clone();
                        let host = host_b.clone();
                        let scope = scope_b.clone();
                        let tag = tag_b.clone();
                        let remote = remote.clone();
                        submenu = submenu.item(
                            PopupMenuItem::new(
                                crate::t!(
                                    "commit_menu.delete_tag_everywhere_named",
                                    name = &tag,
                                    remote = &remote
                                )
                                .to_string(),
                            )
                            .disabled(op_disabled)
                            .on_click(move |_, window, cx| {
                                confirm_delete_tag_everywhere(
                                    tab.clone(),
                                    host.clone(),
                                    scope.clone(),
                                    remote.clone(),
                                    tag.clone(),
                                    window,
                                    cx,
                                );
                            }),
                        );
                    }
                    submenu
                },
            );
        }
    }

    // 6. Copy tag name & Copy link to this tag on remote: <remote>
    menu = menu.separator().item(copy_text_item(
        crate::t!("commit_menu.copy_tag_name").to_string(),
        IconName::Copy,
        tag.clone(),
        !scope_active,
    ));
    for remote in &remotes {
        if let Some(url) = githunk_git_core::tag_url_from_remote(&remote.fetch_url, &tag) {
            menu = menu.item(copy_text_item(
                crate::t!("commit_menu.copy_tag_link", remote = &remote.name).to_string(),
                IconName::Link,
                url,
                !scope_active,
            ));
        }
    }

    // 7. Solo & Hide
    let vis_target = VisibilityTarget::Tag(tag.clone());
    menu = menu.separator();
    menu = solo_visibility_item(
        menu,
        vis_target.clone(),
        &target,
        &facts.visibility,
        IconName::Eye,
        op_disabled,
    );
    menu = hide_visibility_item(menu, vis_target, &target, &facts.visibility, op_disabled);

    // 8. Annotate <tag>
    let annotate_target = target.clone();
    let annotate_tag_name = tag.clone();
    menu = menu.separator().item(
        PopupMenuItem::new(crate::t!("commit_menu.annotate_tag", name = &tag).to_string())
            .icon(Icon::new(IconName::Tag))
            .disabled(op_disabled)
            .on_click(move |_, window, cx| {
                open_annotate_tag_dialog(&annotate_target, annotate_tag_name.clone(), window, cx);
            }),
    );

    menu
}

/// GitKraken-aligned Local Branch context menu (used by both Graph branch pills and Sidebar Local).
#[allow(clippy::too_many_arguments)]
fn build_local_branch_menu(
    menu: PopupMenu,
    host: CommitMenuHost,
    tab: Entity<RepoTab>,
    scope: CommitMenuScope,
    oid: Option<[u8; 20]>,
    branch: String,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let max_height = (window.viewport_size().height - px(120.0)).max(px(240.0));
    let mut menu = menu.min_w(px(290.0)).max_h(max_height).scrollable(true);

    let resolved_oid = oid.unwrap_or([0u8; 20]);
    let target = CommitMenuTarget {
        host: host.clone(),
        tab: tab.clone(),
        scope: scope.clone(),
        oid: resolved_oid,
    };
    let facts = facts(&target, Some(branch.clone()), None, cx);
    let remotes = remote_info_list(tab.read(cx));
    let scope_active = scope.is_active(&host, cx);
    let tab_busy = tab.read(cx).busy.is_some();
    let op_disabled = tab_busy || !scope_active;
    let commit_current = oid.is_some_and(|id| {
        (host.commit_action_is_current)(scope.tab_id, scope.worktree.as_path(), id, cx)
    });
    let commit_disabled = op_disabled || !commit_current;
    let is_current = facts.checked_out.as_deref() == Some(branch.as_str());

    let remote_pair: Option<(String, String)> = facts
        .branch_upstreams
        .iter()
        .find(|(local, _)| local == &branch)
        .map(|(_, tracking)| split_remote(tracking))
        .or_else(|| {
            facts
                .associated_remotes_for(&branch)
                .first()
                .map(|r| split_remote(r))
        })
        .or_else(|| {
            facts
                .remote
                .as_ref()
                .map(|remote| (remote.clone(), branch.clone()))
        });

    // 1. Primary branch sync / switch / merge / rebase section
    if is_current {
        menu = menu
            .item(menu_branch_action(
                crate::t!("commit_menu.pull").to_string(),
                IconName::CloudDownload,
                &target,
                CommitHistoryAction::Pull,
                op_disabled,
            ))
            .item(menu_branch_action(
                crate::t!("commit_menu.push").to_string(),
                IconName::CloudUpload,
                &target,
                CommitHistoryAction::Push,
                op_disabled,
            ));
        if let Some(remote) = facts.remote.clone() {
            menu = menu.item(menu_branch_action(
                crate::t!("commit_menu.set_upstream").to_string(),
                IconName::Link,
                &target,
                CommitHistoryAction::SetUpstream {
                    tracking: format!("{remote}/{branch}"),
                    branch: branch.clone(),
                },
                op_disabled,
            ));
        }
    } else {
        menu = menu.item(menu_branch_action(
            crate::t!("commit_menu.checkout_named", name = &branch).to_string(),
            IconName::GitBranch,
            &target,
            CommitHistoryAction::CheckoutBranch(branch.clone()),
            op_disabled,
        ));
        if let Some((remote, remote_branch)) = remote_pair.clone() {
            menu = menu
                .item(menu_branch_action(
                    crate::t!("commit_menu.pull_named", name = &branch).to_string(),
                    IconName::CloudDownload,
                    &target,
                    CommitHistoryAction::PullBranch {
                        remote: remote.clone(),
                        remote_branch: remote_branch.clone(),
                        local_branch: branch.clone(),
                    },
                    op_disabled,
                ))
                .item(menu_branch_action(
                    crate::t!("commit_menu.push_named", name = &branch).to_string(),
                    IconName::CloudUpload,
                    &target,
                    CommitHistoryAction::PushBranch {
                        remote,
                        local_branch: branch.clone(),
                        remote_branch,
                    },
                    op_disabled,
                ));
        }
        if let Some(checked_out) = facts.checked_out.as_deref() {
            menu = menu
                .separator()
                .item(menu_branch_action(
                    crate::t!(
                        "commit_menu.merge_into",
                        source = &branch,
                        target = checked_out
                    )
                    .to_string(),
                    IconName::GitMerge,
                    &target,
                    CommitHistoryAction::MergeBranch(branch.clone()),
                    op_disabled || facts.mid_rebase,
                ))
                .item(menu_branch_action(
                    crate::t!(
                        "commit_menu.rebase_onto",
                        current = checked_out,
                        target = &branch
                    )
                    .to_string(),
                    IconName::GitBranch,
                    &target,
                    CommitHistoryAction::RebaseOnto(branch.clone()),
                    op_disabled || facts.mid_rebase,
                ));
        }
    }

    // 2. Worktree & Create branch & Reset
    let worktree_target = target.clone();
    let worktree_branch = branch.clone();
    menu = menu
        .separator()
        .item(
            PopupMenuItem::new(
                crate::t!("commit_menu.worktree_from_branch", name = &branch).to_string(),
            )
            .icon(Icon::new(IconName::FolderPlus))
            .disabled(op_disabled)
            .on_click(move |_, window, cx| {
                open_worktree_dialog(&worktree_target, worktree_branch.clone(), window, cx);
            }),
        )
        .item(name_dialog_action(
            crate::t!("commit_menu.create_branch").to_string(),
            IconName::GitBranch,
            &target,
            NameDialogKind::Branch,
            commit_disabled,
        ));
    if !is_current {
        menu = reset_submenu(
            menu,
            &target,
            facts.checked_out.as_deref(),
            commit_disabled,
            window,
            cx,
        );
    }

    // 3. Rename & Delete (local / remote / both)
    let rename_target = target.clone();
    let rename_branch = branch.clone();
    menu = menu.separator().item(
        PopupMenuItem::new(crate::t!("commit_menu.rename_named", name = &branch).to_string())
            .icon(Icon::new(IconName::Pencil))
            .disabled(op_disabled)
            .on_click(move |_, window, cx| {
                open_rename_dialog(&rename_target, rename_branch.clone(), window, cx);
            }),
    );

    if is_current {
        menu = menu.item(
            PopupMenuItem::new(crate::t!("commit_menu.delete_branch_is_current").to_string())
                .icon(Icon::new(IconName::GitBranchMinus))
                .disabled(true),
        );
    } else {
        let del_target = target.clone();
        let del_branch = branch.clone();
        menu = menu.item(
            PopupMenuItem::new(
                crate::t!("commit_menu.delete_branch_named", name = &branch).to_string(),
            )
            .icon(Icon::new(IconName::GitBranchMinus))
            .disabled(op_disabled)
            .on_click(move |_, window, cx| {
                confirm_delete_branch(&del_target, del_branch.clone(), window, cx);
            }),
        );
    }

    if let Some(tracking) = facts.associated_remotes_for(&branch).into_iter().next() {
        let (remote, remote_branch_name) = split_remote(&tracking);
        let del_remote_target = target.clone();
        let remote_for_del = remote.clone();
        let branch_for_del = remote_branch_name.clone();
        menu = menu.item(
            PopupMenuItem::new(
                crate::t!("commit_menu.delete_branch_named", name = &tracking).to_string(),
            )
            .icon(Icon::new(IconName::CloudOff))
            .disabled(op_disabled)
            .on_click(move |_, window, cx| {
                confirm_delete_remote_branch(
                    &del_remote_target,
                    remote_for_del.clone(),
                    branch_for_del.clone(),
                    window,
                    cx,
                );
            }),
        );
        if !is_current {
            let del_both_target = target.clone();
            let branch_for_both = branch.clone();
            menu = menu.item(
                PopupMenuItem::new(
                    crate::t!(
                        "commit_menu.delete_both_named",
                        name = &branch,
                        remote = &tracking
                    )
                    .to_string(),
                )
                .icon(Icon::new(IconName::Trash))
                .disabled(op_disabled)
                .on_click(move |_, window, cx| {
                    confirm_delete_both(
                        &del_both_target,
                        remote.clone(),
                        branch_for_both.clone(),
                        window,
                        cx,
                    );
                }),
            );
        }
    }

    // 4. Copy branch name & remote link
    menu = menu.separator().item(copy_text_item(
        crate::t!("commit_menu.copy_branch").to_string(),
        IconName::Copy,
        branch.clone(),
        !scope_active,
    ));
    if let Some((remote_name, remote_branch_name)) = remote_pair
        && let Some(info) = remotes.iter().find(|r| r.name == remote_name)
        && let Some(url) =
            githunk_git_core::branch_url_from_remote(&info.fetch_url, &remote_branch_name)
    {
        menu = menu.item(copy_text_item(
            crate::t!("commit_menu.copy_branch_link", remote = &info.name).to_string(),
            IconName::Link,
            url,
            !scope_active,
        ));
    }

    // 5. Solo & Hide
    menu = menu.separator();
    menu = solo_submenu(menu, &target, &facts, op_disabled, window, cx);
    menu = hide_menu_entry(menu, &target, &facts, op_disabled, window, cx);

    menu
}

/// GitKraken-aligned Remote Branch context menu (used by both Graph remote pills and Sidebar Remote).
#[allow(clippy::too_many_arguments)]
fn build_remote_branch_menu(
    menu: PopupMenu,
    host: CommitMenuHost,
    tab: Entity<RepoTab>,
    scope: CommitMenuScope,
    oid: Option<[u8; 20]>,
    remote_branch: String,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let max_height = (window.viewport_size().height - px(120.0)).max(px(240.0));
    let mut menu = menu.min_w(px(290.0)).max_h(max_height).scrollable(true);

    let resolved_oid = oid.unwrap_or([0u8; 20]);
    let target = CommitMenuTarget {
        host: host.clone(),
        tab: tab.clone(),
        scope: scope.clone(),
        oid: resolved_oid,
    };
    let facts = facts(&target, Some(remote_branch.clone()), None, cx);
    let remotes = remote_info_list(tab.read(cx));
    let scope_active = scope.is_active(&host, cx);
    let tab_busy = tab.read(cx).busy.is_some();
    let op_disabled = tab_busy || !scope_active;
    let commit_current = oid.is_some_and(|id| {
        (host.commit_action_is_current)(scope.tab_id, scope.worktree.as_path(), id, cx)
    });
    let commit_disabled = op_disabled || !commit_current;

    let (remote_name, short_branch) = split_remote(&remote_branch);
    let exists_locally = facts.all_branches.iter().any(|b| b == &short_branch);

    // 1. Checkout remote branch
    menu = menu.item(menu_branch_action(
        crate::t!("commit_menu.checkout_named", name = &remote_branch).to_string(),
        IconName::Globe,
        &target,
        CommitHistoryAction::CheckoutRemoteBranch {
            remote_branch: remote_branch.clone(),
            local_branch: short_branch.clone(),
            create_tracking: !exists_locally,
        },
        op_disabled,
    ));

    // 2. Merge & Rebase into current HEAD
    if let Some(checked_out) = facts.checked_out.as_deref() {
        menu = menu
            .separator()
            .item(menu_branch_action(
                crate::t!(
                    "commit_menu.merge_into",
                    source = &remote_branch,
                    target = checked_out
                )
                .to_string(),
                IconName::GitMerge,
                &target,
                CommitHistoryAction::MergeBranch(remote_branch.clone()),
                op_disabled || facts.mid_rebase,
            ))
            .item(menu_branch_action(
                crate::t!(
                    "commit_menu.rebase_onto",
                    current = checked_out,
                    target = &remote_branch
                )
                .to_string(),
                IconName::GitBranch,
                &target,
                CommitHistoryAction::RebaseOnto(remote_branch.clone()),
                op_disabled || facts.mid_rebase,
            ));
    }

    // 3. Worktree, Create branch, Reset
    let worktree_target = target.clone();
    let worktree_start = oid
        .map(|id| githunk_git_core::oid_hex(&id))
        .unwrap_or_else(|| remote_branch.clone());
    menu = menu
        .separator()
        .item(
            PopupMenuItem::new(crate::t!("commit_menu.worktree_from_commit").to_string())
                .icon(Icon::new(IconName::FolderPlus))
                .disabled(commit_disabled)
                .on_click(move |_, window, cx| {
                    open_worktree_dialog(&worktree_target, worktree_start.clone(), window, cx);
                }),
        )
        .item(name_dialog_action(
            crate::t!("commit_menu.create_branch").to_string(),
            IconName::GitBranch,
            &target,
            NameDialogKind::Branch,
            commit_disabled,
        ));
    menu = reset_submenu(
        menu,
        &target,
        facts.checked_out.as_deref(),
        commit_disabled,
        window,
        cx,
    );

    // 4. Delete remote branch
    let del_target = target.clone();
    let del_remote = remote_name.clone();
    let del_branch = short_branch.clone();
    menu = menu.separator().item(
        PopupMenuItem::new(
            crate::t!("commit_menu.delete_branch_named", name = &remote_branch).to_string(),
        )
        .icon(Icon::new(IconName::CloudOff))
        .disabled(op_disabled)
        .on_click(move |_, window, cx| {
            confirm_delete_remote_branch(
                &del_target,
                del_remote.clone(),
                del_branch.clone(),
                window,
                cx,
            );
        }),
    );

    // 5. Copy branch name & remote link
    menu = menu.separator().item(copy_text_item(
        crate::t!("commit_menu.copy_branch").to_string(),
        IconName::Copy,
        remote_branch.clone(),
        !scope_active,
    ));
    if let Some(info) = remotes.iter().find(|r| r.name == remote_name)
        && let Some(url) = githunk_git_core::branch_url_from_remote(&info.fetch_url, &short_branch)
    {
        menu = menu.item(copy_text_item(
            crate::t!("commit_menu.copy_branch_link", remote = &info.name).to_string(),
            IconName::Link,
            url,
            !scope_active,
        ));
    }

    // 6. Solo & Hide
    menu = menu.separator();
    menu = solo_submenu(menu, &target, &facts, op_disabled, window, cx);
    menu = hide_menu_entry(menu, &target, &facts, op_disabled, window, cx);

    menu
}

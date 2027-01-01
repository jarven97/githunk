use super::*;

/// A specific Git reference (Tag, Local Branch, or Remote Branch) targeted
/// either from the Graph `BRANCH / TAG` dropdown or from the Left Sidebar.
pub use githunk_commit_graph::GraphRefTarget as RefMenuTarget;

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
    )
}

fn remote_info_list(tab: &RepoTab) -> Vec<githunk_core::RemoteInfo> {
    tab.snapshot
        .as_ref()
        .map(|s| s.remotes.clone())
        .unwrap_or_default()
}

/// Builds a GitKraken-aligned context menu for a specific reference (Tag,
/// Local Branch, or Remote Branch), shared identically between the Graph
/// `BRANCH / TAG` column and the Left Sidebar.
#[allow(clippy::too_many_arguments)]
pub fn build_ref_menu(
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
        RefMenuTarget::LocalBranch(branch) | RefMenuTarget::RemoteBranch(branch) => {
            super::build(menu, host, tab, scope, oid, Some(branch), None, window, cx)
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
    let rem_size = window.rem_size();
    let max_height = (window.viewport_size().height - rems(7.5).to_pixels(rem_size))
        .max(rems(15.0).to_pixels(rem_size));
    let mut menu = menu
        .min_w(rems(18.125).to_pixels(rem_size))
        .max_h(max_height)
        .scrollable(true);

    let resolved_oid = oid.unwrap_or([0u8; 20]);
    let target = CommitMenuTarget {
        host: host.clone(),
        tab: tab.clone(),
        scope: scope.clone(),
        oid: resolved_oid,
    };
    let facts = facts(&target, None, None, cx);
    let parent_count = oid
        .and_then(|id| {
            tab.read(cx).history().and_then(|history| {
                history
                    .commits
                    .iter()
                    .find(|commit| commit.oid == id)
                    .map(|commit| commit.parents.len())
            })
        })
        .unwrap_or(1);
    let is_merge = parent_count > 1;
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
            let push_key = RepoTab::push_tag_key(&remote, &tag);
            let push_disabled = !scope_active || !tab.read(cx).can_push_target(&push_key);
            menu = menu.item(menu_push_action(
                crate::t!("commit_menu.push_tag_named", name = &tag, remote = &remote).to_string(),
                IconName::CloudUpload,
                &target,
                CommitHistoryAction::PushTag {
                    remote,
                    tag: tag.clone(),
                },
                push_key,
                push_disabled,
            ));
        } else {
            let push_remotes: Vec<(String, String, bool)> = {
                let tab_read = tab.read(cx);
                remotes
                    .iter()
                    .map(|r| {
                        let key = RepoTab::push_tag_key(&r.name, &tag);
                        let disabled = !scope_active || !tab_read.can_push_target(&key);
                        (r.name.clone(), key, disabled)
                    })
                    .collect()
            };
            let push_target = target.clone();
            let push_tag = tag.clone();
            menu = menu.submenu_with_icon(
                Some(Icon::new(IconName::CloudUpload)),
                crate::t!("commit_menu.push_tag").to_string(),
                window,
                cx,
                move |mut submenu, window, _| {
                    submenu = submenu.min_w(rems(15.0).to_pixels(window.rem_size()));
                    for (remote, push_key, push_disabled) in &push_remotes {
                        let label = crate::t!(
                            "commit_menu.push_tag_named",
                            name = &push_tag,
                            remote = remote
                        )
                        .to_string();
                        submenu = submenu.item(menu_push_action(
                            label,
                            IconName::CloudUpload,
                            &push_target,
                            CommitHistoryAction::PushTag {
                                remote: remote.clone(),
                                tag: push_tag.clone(),
                            },
                            push_key.clone(),
                            *push_disabled,
                        ));
                    }
                    submenu
                },
            );
        }
    }

    // 2. Merge <tag> into <current>, Rebase <current> onto <tag>, Interactive Rebase <current> onto <tag>
    if let Some(checked_out) = facts.checked_out.as_deref() {
        menu = menu
            .item(menu_branch_action(
                crate::t!(
                    "commit_menu.merge_into",
                    source = &tag,
                    target = checked_out
                )
                .to_string(),
                IconName::GitMerge,
                &target,
                CommitHistoryAction::MergeBranch(tag.clone()),
                op_disabled || facts.mid_rebase,
            ))
            .item(menu_branch_action(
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
            ))
            .item({
                let rebase_target = target.clone();
                PopupMenuItem::new(
                    crate::t!(
                        "commit_menu.interactive_rebase_onto",
                        current = checked_out,
                        target = &tag
                    )
                    .to_string(),
                )
                .icon(Icon::new(IconName::GitBranch))
                .disabled(commit_disabled || facts.mid_rebase)
                .on_click(move |_, window, cx| {
                    if is_action_available(&rebase_target, cx) {
                        (rebase_target.host.open_interactive_rebase)(
                            rebase_target.tab.clone(),
                            rebase_target.oid,
                            window,
                            cx,
                        );
                    }
                })
            });
    }

    // 3. Checkout this commit & Create worktree from this commit
    let worktree_target = target.clone();
    let worktree_start = oid
        .map(|id| githunk_core::oid_hex(&id))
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

    // 4. Create branch here, Cherry pick commit, Reset <current> to this commit >, Revert commit
    menu = menu.separator().item(name_dialog_action(
        crate::t!("commit_menu.create_branch").to_string(),
        IconName::GitBranch,
        &target,
        NameDialogKind::Branch,
        commit_disabled,
    ));
    if !is_merge {
        menu = menu.item(menu_action(
            crate::t!("commit_menu.cherry_pick").to_string(),
            IconName::GitFork,
            &target,
            CommitHistoryAction::CherryPick,
            commit_disabled,
        ));
    }
    menu = reset_submenu(
        menu,
        &target,
        facts.checked_out.as_deref(),
        commit_disabled,
        window,
        cx,
    );
    if !is_merge {
        menu = menu.item(menu_action(
            crate::t!("commit_menu.revert").to_string(),
            IconName::Undo2,
            &target,
            CommitHistoryAction::Revert,
            commit_disabled,
        ));
    }

    // 5. Delete <tag> locally / from <remote> / everywhere (consolidated Level-2 submenu)
    let del_tab = tab.clone();
    let del_host = host.clone();
    let del_scope = scope.clone();
    let del_tag = tag.clone();
    let del_remotes: Vec<String> = remotes.iter().map(|r| r.name.clone()).collect();
    menu = menu.separator().submenu_with_icon(
        Some(Icon::new(IconName::Trash)),
        crate::t!("commit_menu.delete_tag").to_string(),
        window,
        cx,
        move |mut submenu, window, _| {
            submenu = submenu.min_w(rems(17.5).to_pixels(window.rem_size()));
            let tab_l = del_tab.clone();
            let host_l = del_host.clone();
            let scope_l = del_scope.clone();
            let tag_l = del_tag.clone();
            submenu = submenu.item(
                PopupMenuItem::new(
                    crate::t!("commit_menu.delete_tag_locally", name = &del_tag).to_string(),
                )
                .icon(Icon::new(IconName::Trash))
                .disabled(op_disabled)
                .on_click(move |_, window, cx| {
                    confirm_delete_local_tag(
                        tab_l.clone(),
                        host_l.clone(),
                        scope_l.clone(),
                        tag_l.clone(),
                        window,
                        cx,
                    );
                }),
            );
            if !del_remotes.is_empty() {
                submenu = submenu.separator();
                for remote in &del_remotes {
                    let tab_r = del_tab.clone();
                    let host_r = del_host.clone();
                    let scope_r = del_scope.clone();
                    let tag_r = del_tag.clone();
                    let remote_r = remote.clone();
                    submenu = submenu.item(
                        PopupMenuItem::new(
                            crate::t!(
                                "commit_menu.delete_tag_from_remote",
                                name = &del_tag,
                                remote = remote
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
                    );
                }
                submenu = submenu.separator();
                for remote in &del_remotes {
                    let tab_b = del_tab.clone();
                    let host_b = del_host.clone();
                    let scope_b = del_scope.clone();
                    let tag_b = del_tag.clone();
                    let remote_b = remote.clone();
                    submenu = submenu.item(
                        PopupMenuItem::new(
                            crate::t!(
                                "commit_menu.delete_tag_everywhere_named",
                                name = &del_tag,
                                remote = remote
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
                }
            }
            submenu
        },
    );

    // 6. Copy tag name & Copy link to this tag on remote
    let copy_links: Vec<(String, String)> = remotes
        .iter()
        .filter_map(|remote| {
            githunk_core::tag_url_from_remote(&remote.fetch_url, &tag)
                .map(|url| (remote.name.clone(), url))
        })
        .collect();
    if copy_links.is_empty() {
        menu = menu.separator().item(copy_text_item(
            crate::t!("commit_menu.copy_tag_name").to_string(),
            IconName::Copy,
            tag.clone(),
            !scope_active,
        ));
    } else {
        let copy_tag = tag.clone();
        menu = menu.separator().submenu_with_icon(
            Some(Icon::new(IconName::Copy)),
            crate::t!("commit_menu.submenu_copy").to_string(),
            window,
            cx,
            move |mut submenu, window, _| {
                submenu =
                    submenu
                        .min_w(rems(17.5).to_pixels(window.rem_size()))
                        .item(copy_text_item(
                            crate::t!("commit_menu.copy_tag_name").to_string(),
                            IconName::Copy,
                            copy_tag.clone(),
                            !scope_active,
                        ));
                for (remote_name, url) in &copy_links {
                    submenu = submenu.item(copy_text_item(
                        crate::t!("commit_menu.copy_tag_link", remote = remote_name).to_string(),
                        IconName::Link,
                        url.clone(),
                        !scope_active,
                    ));
                }
                submenu
            },
        );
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

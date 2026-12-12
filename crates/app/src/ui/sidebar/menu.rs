use super::*;

pub(super) fn menu_target_for(
    tab: &Entity<RepoTab>,
    host: &SidebarHost,
    target: SidebarTarget,
) -> SidebarMenuTarget {
    SidebarMenuTarget {
        host: host.clone(),
        tab: tab.clone(),
        worktree: PathBuf::new(),
        target,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn open_sidebar_context_menu(
    owner: Entity<SidebarView>,
    entry_id: ElementId,
    state: Entity<SidebarEntryUiState>,
    mut target: SidebarMenuTarget,
    at: gpui_kit::Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    target.worktree = target.tab.read(cx).active_worktree.clone();
    let epoch = state.update(cx, |state, _| {
        state.menu_at = at;
        state.epoch += 1;
        state.epoch
    });
    owner.update(cx, |view, cx| {
        view.context_menu_entry = Some(entry_id.clone());
        cx.notify();
    });
    // The press that opens a context menu is dispatched before its frame is
    // painted, and building plus focusing the menu there races with focus
    // handling. Deferring it to the next effect cycle is what gpui-component's
    // own context menu does.
    window.defer(cx, move |window, cx| {
        if owner.read(cx).context_menu_entry.as_ref() != Some(&entry_id) {
            return;
        }
        let dismiss_state = state.downgrade();
        state.update(cx, |state, cx| {
            if state.epoch != epoch {
                return;
            }
            // One row draws one menu: a second open replaces the first.
            state.menu = None;
            state.deferred = None;
            // Registering as a deferred popup keeps an enclosing flyout from
            // dismissing itself while this menu is being used.
            state.deferred = Some(gpui_kit::base::GlobalState::register_deferred_popover(cx));
            let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
                build_sidebar_context_menu(menu, &target, window, cx)
            });
            let menu_focus = menu.focus_handle(cx);
            let dismiss_owner = owner.clone();
            let dismiss_entry = entry_id.clone();
            let dismiss_focus = state.focus.clone();
            state.subscription =
                Some(
                    window.subscribe(&menu, cx, move |_, _: &DismissEvent, window, cx| {
                        // A menu replaced by a newer one on the same row is not the
                        // menu this dismissal belongs to, so it must not close it.
                        let current = dismiss_state
                            .upgrade()
                            .is_some_and(|state| state.read(cx).epoch == epoch);
                        if !current {
                            return;
                        }
                        // Only take focus back when the menu was still holding it:
                        // an action may have opened a dialog and focused its input,
                        // and that focus must survive the menu closing.
                        let restore = window
                            .focused(cx)
                            .is_none_or(|focused| focused == menu_focus);
                        dismiss_owner.update(cx, |view, cx| {
                            if view.context_menu_entry.as_ref() == Some(&dismiss_entry) {
                                view.context_menu_entry = None;
                                cx.notify();
                            }
                        });
                        let _ = dismiss_state.update(cx, |state, _| {
                            state.menu = None;
                            state.deferred = None;
                        });
                        if restore {
                            dismiss_focus.focus(window, cx);
                        }
                    }),
                );
            menu.focus_handle(cx).focus(window, cx);
            state.menu = Some(menu);
            cx.notify();
        });
        // The row state owns the menu, but the row is painted by the sidebar,
        // so the sidebar is what has to redraw for it to show up.
        owner.update(cx, |_, cx| cx.notify());
    });
}

#[derive(Clone)]
pub(super) struct SidebarMenuTarget {
    pub(super) host: SidebarHost,
    pub(super) tab: Entity<RepoTab>,
    pub(super) worktree: PathBuf,
    pub(super) target: SidebarTarget,
}

impl SidebarMenuTarget {
    pub(super) fn is_active(&self, cx: &App) -> bool {
        (self.host.is_scope_active)(self.tab.read(cx).id, &self.worktree, cx)
    }

    pub(super) fn can_run(&self, action: &SidebarGitAction, cx: &App) -> bool {
        if !self.is_active(cx) || self.tab.read(cx).busy.is_some() {
            return false;
        }
        let tab = self.tab.read(cx);
        let current = tab
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.branch.as_str());
        match action {
            SidebarGitAction::RemoveWorktree(path) => tab.active_worktree != *path,
            SidebarGitAction::CheckoutBranch(branch) => current != Some(branch.as_str()),
            SidebarGitAction::CheckoutRemoteBranch(remote_branch) => tab
                .snapshot
                .as_ref()
                .and_then(|snapshot| resolve_remote_branch_checkout(snapshot, remote_branch))
                .is_some_and(|(local_branch, create_tracking)| {
                    create_tracking || current != Some(local_branch.as_str())
                }),
            SidebarGitAction::CheckoutTag(_)
            | SidebarGitAction::DeleteTag(_)
            | SidebarGitAction::Stash { .. }
            | SidebarGitAction::InitSubmodule(_)
            | SidebarGitAction::UpdateSubmodule(_)
            | SidebarGitAction::CommitSubmodule { .. }
            | SidebarGitAction::DiscardSubmoduleChanges(_)
            | SidebarGitAction::RemoveSubmodule(_)
            | SidebarGitAction::AddSubmodule { .. }
            | SidebarGitAction::ResolveSubmoduleConflict { .. } => true,
        }
    }
}

#[cfg(test)]
pub(super) fn sidebar_scope_matches(
    active_tab_id: u64,
    active_worktree: &Path,
    tab_id: u64,
    worktree: &Path,
) -> bool {
    active_tab_id == tab_id && active_worktree == worktree
}

pub(super) fn scroll_delta_is_zero(delta: gpui_kit::ScrollDelta) -> bool {
    match delta {
        gpui_kit::ScrollDelta::Pixels(delta) => delta == point(px(0.), px(0.)),
        gpui_kit::ScrollDelta::Lines(delta) => delta == point(0., 0.),
    }
}

pub(super) fn namespaced_id(id: &ElementId, namespace: &str) -> ElementId {
    match id {
        ElementId::Name(name) => ElementId::Name(format!("{namespace}:{name}").into()),
        ElementId::NamedInteger(name, value) => {
            ElementId::Name(format!("{namespace}:{name}:{value}").into())
        }
        id => ElementId::Name(format!("{namespace}:{id:?}").into()),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn sidebar_menu_action(
    label: String,
    icon: AssetIconName,
    target: &SidebarMenuTarget,
    action: SidebarGitAction,
    disabled: bool,
) -> PopupMenuItem {
    let target = target.clone();
    PopupMenuItem::new(label)
        .icon(Icon::new(icon))
        .disabled(disabled)
        .on_click(move |_, window, cx| {
            if target.can_run(&action, cx) {
                (target.host.on_run_git_action)(
                    target.tab.clone(),
                    action.clone(),
                    target.worktree.clone(),
                    window,
                    cx,
                );
            }
        })
}

pub(super) fn copy_sidebar_path(target: &SidebarMenuTarget, path: &Path, cx: &mut gpui_kit::App) {
    if !target.is_active(cx) {
        return;
    }
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
        path.display().to_string(),
    ));
}

/// The tip commit a branch row stands for, so the row can reuse the commit
/// actions that are already valid for that commit.
pub(super) fn branch_tip_oid(tab: &RepoTab, branch: &str) -> Option<[u8; 20]> {
    let snapshot = tab.snapshot.as_ref()?;
    snapshot
        .branch_tips
        .iter()
        .find(|(name, _)| name == branch)
        .map(|(_, oid)| *oid)
}

pub(super) fn tag_tip_oid(tab: &RepoTab, tag: &str) -> Option<[u8; 20]> {
    let snapshot = tab.snapshot.as_ref()?;
    snapshot
        .tag_tips
        .iter()
        .find(|(name, _)| name == tag)
        .map(|(_, oid)| *oid)
}

/// Builds the shared GitKraken-aligned branch context menu (Local or Remote).
pub(super) fn build_branch_commit_menu(
    menu: PopupMenu,
    target: &SidebarMenuTarget,
    tip: [u8; 20],
    branch_name: String,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let tab_read = target.tab.read(cx);
    let scope = crate::ui::commit_menu::CommitMenuScope::new(tab_read);
    let is_remote = tab_read
        .snapshot
        .as_ref()
        .is_some_and(|s| s.remote_branches.iter().any(|b| b == &branch_name));
    let ref_target = if is_remote {
        crate::ui::commit_menu::RefMenuTarget::RemoteBranch(branch_name)
    } else {
        crate::ui::commit_menu::RefMenuTarget::LocalBranch(branch_name)
    };
    crate::ui::commit_menu::build_ref_menu(
        menu,
        target.host.commit_menu_host.clone(),
        target.tab.clone(),
        scope,
        Some(tip),
        ref_target,
        window,
        cx,
    )
}

pub(crate) fn build_stash_context_menu(
    menu: PopupMenu,
    host: SidebarHost,
    tab: Entity<RepoTab>,
    worktree: PathBuf,
    reference: String,
    window: &mut Window,
    cx: &gpui_kit::App,
) -> PopupMenu {
    let width = rems(20.).to_pixels(window.rem_size());
    let mut menu = menu
        .min_w(width)
        .max_h(rems(28.).to_pixels(window.rem_size()))
        .scrollable(true);
    let target = SidebarMenuTarget {
        host,
        tab,
        worktree,
        target: SidebarTarget::Stash(reference.clone()),
    };
    let busy_or_stale = !target.is_active(cx) || target.tab.read(cx).busy.is_some();
    for (label, icon, action) in [
        (
            crate::t!("sidebar_menu.apply_stash", reference = &reference).to_string(),
            AssetIconName::ArrowDownToLine,
            SidebarStashAction::Apply,
        ),
        (
            crate::t!("sidebar_menu.pop_stash", reference = &reference).to_string(),
            AssetIconName::CornerDownLeft,
            SidebarStashAction::Pop,
        ),
    ] {
        let action = SidebarGitAction::Stash {
            reference: reference.clone(),
            action,
        };
        menu = menu.item(sidebar_menu_action(
            label,
            icon,
            &target,
            action.clone(),
            busy_or_stale || !target.can_run(&action, cx),
        ));
    }
    let drop = SidebarGitAction::Stash {
        reference: reference.clone(),
        action: SidebarStashAction::Drop,
    };
    menu.separator().item(sidebar_menu_action(
        crate::t!("sidebar_menu.drop_stash", reference = &reference).to_string(),
        AssetIconName::TriangleAlert,
        &target,
        drop.clone(),
        busy_or_stale || !target.can_run(&drop, cx),
    ))
}

fn append_branch_review_menu(
    mut menu: PopupMenu,
    target: &SidebarMenuTarget,
    branch: String,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let busy_or_stale = !target.is_active(cx) || target.tab.read(cx).busy.is_some();
    let on_incremental = target.host.on_start_branch_review.clone();
    let incremental_branch = branch.clone();
    let on_base = target.host.on_start_branch_review.clone();
    let base_branch = branch.clone();
    let on_clear = target.host.on_clear_branch_bookmark.clone();
    let clear_branch = branch;
    menu = menu
        .separator()
        .item(
            PopupMenuItem::new(crate::t!("review.menu.incremental").to_string())
                .icon(Icon::new(AssetIconName::MessageSquare))
                .disabled(busy_or_stale)
                .on_click(move |_, _, cx| {
                    on_incremental(incremental_branch.clone(), false, cx);
                }),
        )
        .item(
            PopupMenuItem::new(crate::t!("review.menu.compare_base").to_string())
                .icon(Icon::new(AssetIconName::GitBranch))
                .disabled(busy_or_stale)
                .on_click(move |_, _, cx| {
                    on_base(base_branch.clone(), true, cx);
                }),
        )
        .item(
            PopupMenuItem::new(crate::t!("review.menu.clear_bookmark").to_string())
                .icon(Icon::new(AssetIconName::X))
                .disabled(busy_or_stale)
                .on_click(move |_, _, cx| {
                    on_clear(clear_branch.clone(), cx);
                }),
        );
    menu
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_unified_ref_context_menu(
    menu: PopupMenu,
    host: SidebarHost,
    tab: Entity<RepoTab>,
    scope: crate::ui::commit_menu::CommitMenuScope,
    oid: Option<[u8; 20]>,
    ref_target: crate::ui::commit_menu::RefMenuTarget,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let branch_name = match &ref_target {
        crate::ui::commit_menu::RefMenuTarget::LocalBranch(name)
        | crate::ui::commit_menu::RefMenuTarget::RemoteBranch(name) => Some(name.clone()),
        crate::ui::commit_menu::RefMenuTarget::Tag(_) => None,
    };
    let menu = crate::ui::commit_menu::build_ref_menu(
        menu,
        host.commit_menu_host.clone(),
        tab.clone(),
        scope.clone(),
        oid,
        ref_target,
        window,
        cx,
    );
    if let Some(name) = branch_name {
        let worktree = tab.read(cx).active_worktree.clone();
        let target = SidebarMenuTarget {
            host,
            tab,
            worktree,
            target: SidebarTarget::Branch(name.clone()),
        };
        append_branch_review_menu(menu, &target, name, cx)
    } else {
        menu
    }
}

pub(super) fn build_sidebar_context_menu(
    menu: PopupMenu,
    target: &SidebarMenuTarget,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    if let SidebarTarget::Branch(name) = &target.target
        && let Some(tip) = branch_tip_oid(target.tab.read(cx), name)
    {
        let menu = build_branch_commit_menu(menu, target, tip, name.clone(), window, cx);
        return append_branch_review_menu(menu, target, name.clone(), cx);
    }
    if let SidebarTarget::Tag(name) = &target.target {
        let tab_read = target.tab.read(cx);
        let scope = crate::ui::commit_menu::CommitMenuScope::new(tab_read);
        let tip = tag_tip_oid(tab_read, name);
        return crate::ui::commit_menu::build_ref_menu(
            menu,
            target.host.commit_menu_host.clone(),
            target.tab.clone(),
            scope,
            tip,
            crate::ui::commit_menu::RefMenuTarget::Tag(name.clone()),
            window,
            cx,
        );
    }
    if let SidebarTarget::Stash(reference) = &target.target {
        return build_stash_context_menu(
            menu,
            target.host.clone(),
            target.tab.clone(),
            target.worktree.clone(),
            reference.clone(),
            window,
            cx,
        );
    }
    let width = rems(20.).to_pixels(window.rem_size());
    let mut menu = menu
        .min_w(width)
        .max_h(rems(28.).to_pixels(window.rem_size()))
        .scrollable(true);
    let busy_or_stale = !target.is_active(cx) || target.tab.read(cx).busy.is_some();
    match &target.target {
        SidebarTarget::RemoteGroup => {
            let on_add_remote = target.host.on_add_remote.clone();
            let add_tab = target.tab.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("sidebar.add_remote").to_string())
                    .icon(Icon::new(AssetIconName::Plus))
                    .disabled(busy_or_stale)
                    .on_click(move |_, window, cx| {
                        let on_add_remote = on_add_remote.clone();
                        let tab = add_tab.clone();
                        crate::ui::remote_dialog::open_add_remote_dialog(
                            &add_tab,
                            Rc::new(move |name, fetch_url, push_url, cx| {
                                on_add_remote(tab.clone(), name, fetch_url, push_url, cx);
                            }),
                            window,
                            cx,
                        );
                    }),
            );
        }
        SidebarTarget::Remote(name) => {
            let tab_read = target.tab.read(cx);
            let remote_info = tab_read
                .snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.remotes.iter().find(|remote| &remote.name == name))
                .cloned()
                .unwrap_or_else(|| githunk_git_core::RemoteInfo {
                    name: name.clone(),
                    fetch_url: String::new(),
                    push_url: None,
                });
            let visibility = tab_read.history_visibility();
            let remote_target = VisibilityTarget::Remote(name.clone());
            let is_hidden = visibility.is_hidden(&remote_target);
            let is_soloed = visibility.is_soloed(&remote_target);
            let active_only = !target.is_active(cx) || tab_read.busy.is_some();

            let on_fetch_remote = target.host.on_fetch_remote.clone();
            let fetch_tab = target.tab.clone();
            let fetch_name = name.clone();
            let on_edit_remote = target.host.on_edit_remote.clone();
            let edit_tab = target.tab.clone();
            let edit_info = remote_info.clone();
            let on_remove_remote = target.host.on_remove_remote.clone();
            let remove_tab = target.tab.clone();
            let remove_name = name.clone();
            let on_toggle_hide = target.host.on_toggle_hide.clone();
            let hide_tab = target.tab.clone();
            let hide_target = remote_target.clone();
            let on_toggle_solo = target.host.on_toggle_solo.clone();
            let solo_tab = target.tab.clone();
            let solo_target = remote_target;
            let copy_target = target.clone();
            let copy_url = remote_info.fetch_url.clone();

            menu = menu
                .item(
                    PopupMenuItem::new(
                        crate::t!("sidebar_menu.fetch_remote", name = name).to_string(),
                    )
                    .icon(Icon::new(AssetIconName::CloudDownload))
                    .disabled(busy_or_stale)
                    .on_click(move |_, _, cx| {
                        on_fetch_remote(fetch_tab.clone(), fetch_name.clone(), cx);
                    }),
                )
                .separator()
                .item(
                    PopupMenuItem::new(
                        crate::t!("sidebar_menu.edit_remote", name = name).to_string(),
                    )
                    .icon(Icon::new(AssetIconName::Pencil))
                    .disabled(busy_or_stale)
                    .on_click(move |_, window, cx| {
                        let on_edit_remote = on_edit_remote.clone();
                        let tab = edit_tab.clone();
                        crate::ui::remote_dialog::open_edit_remote_dialog(
                            &edit_tab,
                            &edit_info,
                            Rc::new(move |current_name, name, fetch_url, push_url, cx| {
                                on_edit_remote(
                                    tab.clone(),
                                    current_name,
                                    name,
                                    fetch_url,
                                    push_url,
                                    cx,
                                );
                            }),
                            window,
                            cx,
                        );
                    }),
                )
                .item(
                    PopupMenuItem::new(
                        crate::t!("sidebar_menu.remove_remote", name = name).to_string(),
                    )
                    .icon(Icon::new(AssetIconName::Trash))
                    .disabled(busy_or_stale)
                    .on_click(move |_, window, cx| {
                        let on_remove_remote = on_remove_remote.clone();
                        let tab = remove_tab.clone();
                        crate::ui::remote_dialog::confirm_remove_remote(
                            remove_name.clone(),
                            Rc::new(move |name, cx| {
                                on_remove_remote(tab.clone(), name, cx);
                            }),
                            window,
                            cx,
                        );
                    }),
                )
                .separator()
                .item(
                    PopupMenuItem::new(if is_hidden {
                        crate::t!("sidebar_menu.show").to_string()
                    } else {
                        crate::t!("sidebar_menu.hide").to_string()
                    })
                    .icon(Icon::new(if is_hidden {
                        AssetIconName::Eye
                    } else {
                        AssetIconName::EyeOff
                    }))
                    .disabled(active_only)
                    .on_click(move |_, _, cx| {
                        on_toggle_hide(&hide_tab, hide_target.clone(), cx);
                    }),
                )
                .item(
                    PopupMenuItem::new(crate::t!("sidebar_menu.solo").to_string())
                        .icon(Icon::new(if is_soloed {
                            AssetIconName::Check
                        } else {
                            AssetIconName::Eye
                        }))
                        .checked(is_soloed)
                        .disabled(active_only)
                        .on_click(move |_, _, cx| {
                            on_toggle_solo(&solo_tab, solo_target.clone(), cx);
                        }),
                )
                .separator()
                .item(
                    PopupMenuItem::new(
                        crate::t!("sidebar_menu.copy_remote_link", name = name).to_string(),
                    )
                    .icon(Icon::new(AssetIconName::Copy))
                    .disabled(!target.is_active(cx) || copy_url.trim().is_empty())
                    .on_click(move |_, _, cx| {
                        if !copy_target.is_active(cx) {
                            return;
                        }
                        let link = githunk_git_core::remote_web_url(&copy_url)
                            .unwrap_or_else(|| copy_url.clone());
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(link));
                    }),
                );
        }
        // A branch row resolves to the commit menu of its tip above, so this
        // arm only runs when the snapshot carries no ref for the row.
        SidebarTarget::Branch(name) => {
            menu = menu.item(
                PopupMenuItem::new(
                    crate::t!("sidebar_menu.invalid_ref", reference = name).to_string(),
                )
                .icon(Icon::new(AssetIconName::TriangleAlert))
                .disabled(true),
            );
        }
        SidebarTarget::Tag(_) | SidebarTarget::Stash(_) => unreachable!("handled above"),
        SidebarTarget::Worktree(path) => {
            let remove = SidebarGitAction::RemoveWorktree(path.clone());
            let open_target = target.clone();
            let open_path = path.clone();
            let copy_target = target.clone();
            let copy_path = path.clone();
            let current = target.tab.read(cx).active_worktree == *path;
            menu = menu
                .item(
                    PopupMenuItem::new(
                        crate::t!(
                            "sidebar_menu.open_worktree",
                            path = path.display().to_string()
                        )
                        .to_string(),
                    )
                    .icon(Icon::new(AssetIconName::FolderOpen))
                    .disabled(busy_or_stale || current)
                    .on_click(move |_, _, cx| {
                        if open_target.is_active(cx) && open_target.tab.read(cx).busy.is_none() {
                            let tab_id = open_target.tab.read(cx).id;
                            (open_target.host.on_switch_worktree)(tab_id, open_path.clone(), cx);
                        }
                    }),
                )
                .item(
                    PopupMenuItem::new(crate::t!("sidebar_menu.copy_path").to_string())
                        .icon(Icon::new(AssetIconName::Copy))
                        .disabled(busy_or_stale)
                        .on_click(move |_, _, cx| copy_sidebar_path(&copy_target, &copy_path, cx)),
                )
                .separator()
                .item(sidebar_menu_action(
                    crate::t!(
                        "sidebar_menu.remove_worktree",
                        path = path.display().to_string()
                    )
                    .to_string(),
                    AssetIconName::TriangleAlert,
                    target,
                    remove.clone(),
                    busy_or_stale || !target.can_run(&remove, cx),
                ));
        }
        SidebarTarget::Submodule {
            work_dir,
            relative,
            initialized,
            dirty,
            conflicted,
        } => {
            let open_target = target.clone();
            let open_work_dir = work_dir.clone();
            let open_relative = relative.clone();
            let can_open = *initialized && submodule_path(work_dir, relative).is_some();
            let copy_target = target.clone();
            let copy_relative = relative.clone();
            let commit_target = target.clone();
            let commit_relative = relative.clone();
            let discard = SidebarGitAction::DiscardSubmoduleChanges(relative.clone());
            let remove = SidebarGitAction::RemoveSubmodule(relative.clone());
            if *conflicted {
                for (label, icon, resolution) in [
                    (
                        crate::t!("conflict.accept_current").to_string(),
                        AssetIconName::GitBranch,
                        githunk_git_core::SubmoduleConflictResolution::Current,
                    ),
                    (
                        crate::t!("conflict.accept_incoming").to_string(),
                        AssetIconName::Download,
                        githunk_git_core::SubmoduleConflictResolution::Incoming,
                    ),
                    (
                        crate::t!("conflict.submodule_use_worktree").to_string(),
                        AssetIconName::FolderCheck,
                        githunk_git_core::SubmoduleConflictResolution::WorkingTree,
                    ),
                ] {
                    let resolve = SidebarGitAction::ResolveSubmoduleConflict {
                        path: relative.clone(),
                        resolution,
                    };
                    menu = menu.item(sidebar_menu_action(
                        label,
                        icon,
                        target,
                        resolve.clone(),
                        busy_or_stale || !target.can_run(&resolve, cx),
                    ));
                }
                menu = menu.separator();
            }
            menu = menu
                .item(
                    PopupMenuItem::new(crate::t!("sidebar_menu.open_submodule").to_string())
                        .icon(Icon::new(AssetIconName::FolderOpen))
                        .disabled(busy_or_stale || !can_open)
                        .on_click(move |_, _, cx| {
                            if open_target.is_active(cx)
                                && open_target.tab.read(cx).busy.is_none()
                                && let Some(path) = submodule_path(&open_work_dir, &open_relative)
                            {
                                (open_target.host.on_open_repository)(path, cx);
                            }
                        }),
                )
                .item(
                    PopupMenuItem::new(crate::t!("sidebar_menu.copy_path").to_string())
                        .icon(Icon::new(AssetIconName::Copy))
                        .disabled(busy_or_stale)
                        .on_click(move |_, _, cx| {
                            copy_sidebar_path(&copy_target, &copy_relative, cx)
                        }),
                )
                .separator();
            if !*initialized {
                let init = SidebarGitAction::InitSubmodule(relative.clone());
                menu = menu.item(sidebar_menu_action(
                    crate::t!("sidebar_menu.init_submodule").to_string(),
                    AssetIconName::Download,
                    target,
                    init.clone(),
                    busy_or_stale || !target.can_run(&init, cx),
                ));
            } else {
                let update = SidebarGitAction::UpdateSubmodule(relative.clone());
                menu = menu.item(sidebar_menu_action(
                    crate::t!("sidebar_menu.update_submodule").to_string(),
                    AssetIconName::RefreshCw,
                    target,
                    update.clone(),
                    busy_or_stale || !target.can_run(&update, cx),
                ));
            }
            menu = menu
                .item(
                    PopupMenuItem::new(crate::t!("sidebar_menu.commit_submodule").to_string())
                        .icon(Icon::new(AssetIconName::GitCommitHorizontal))
                        .disabled(busy_or_stale || !*dirty)
                        .on_click(move |_, window, cx| {
                            open_commit_submodule_dialog(
                                &commit_target,
                                &commit_relative,
                                window,
                                cx,
                            );
                        }),
                )
                .item(sidebar_menu_action(
                    crate::t!("sidebar_menu.discard_submodule").to_string(),
                    AssetIconName::RotateCcw,
                    target,
                    discard.clone(),
                    busy_or_stale || !*dirty || !target.can_run(&discard, cx),
                ))
                .separator()
                .item(sidebar_menu_action(
                    crate::t!("sidebar_menu.remove_submodule").to_string(),
                    AssetIconName::Trash,
                    target,
                    remove.clone(),
                    busy_or_stale || !target.can_run(&remove, cx),
                ));
        }
    }
    menu
}

fn open_commit_submodule_dialog(
    target: &SidebarMenuTarget,
    relative: &Path,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    use gpui_kit::component::button::Button;
    use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
    use gpui_kit::component::input::{Input, InputState};

    let path_str = relative.display().to_string();
    let default_message = format!("chore: update submodule {path_str}");
    let message_input = cx.new(|cx| {
        InputState::new(window, cx).placeholder(
            crate::t!(
                "submodule_dialog.commit_message_placeholder",
                path = &path_str
            )
            .to_string(),
        )
    });
    message_input.update(cx, |input, cx| {
        input.set_value(default_message, window, cx);
    });
    let validation_error = cx.new(|_| Option::<String>::None);
    let submit_target = target.clone();
    let submit_relative = relative.to_path_buf();
    let submit_input = message_input.clone();
    let submit_error = validation_error.clone();
    let submit = move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut gpui_kit::App| {
        let message = submit_input.read(cx).value().trim().to_string();
        if message.is_empty() {
            submit_error.update(cx, |error, cx| {
                *error = Some(crate::t!("submodule_dialog.commit_message_required").to_string());
                cx.notify();
            });
            return false;
        }
        let action = SidebarGitAction::CommitSubmodule {
            path: submit_relative.clone(),
            message,
        };
        if submit_target.can_run(&action, cx) {
            (submit_target.host.on_run_git_action)(
                submit_target.tab.clone(),
                action,
                submit_target.worktree.clone(),
                window,
                cx,
            );
        }
        true
    };
    let title_path = path_str.clone();
    window.defer(cx, move |window, cx| {
        let focus_target = message_input.clone();
        window.defer(cx, move |window, cx| {
            focus_target.read(cx).focus_handle(cx).focus(window, cx);
        });
        window.open_dialog(cx, move |dialog, _window, cx| {
            let colors = cx.theme().colors;
            let error_message = validation_error.read(cx).clone();
            let submit = submit.clone();
            dialog
                .title(crate::t!("submodule_dialog.commit_title", path = &title_path).to_string())
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .text_color(colors.muted_foreground)
                                        .child(
                                            crate::t!("submodule_dialog.commit_message_label")
                                                .to_string(),
                                        ),
                                )
                                .child(Input::new(&message_input).w_full()),
                        )
                        .when_some(error_message, |this, err| {
                            this.child(div().text_xs().text_color(colors.danger).child(err))
                        }),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            DialogClose::new().trigger(|button| {
                                button.label(crate::t!("common.cancel").to_string())
                            }),
                        )
                        .child(
                            DialogAction::new().child(
                                Button::new("commit-submodule-submit")
                                    .primary()
                                    .label(crate::t!("submodule_dialog.commit_submit").to_string()),
                            ),
                        ),
                )
                .on_ok(move |event, window, cx| submit(event, window, cx))
        });
    });
}

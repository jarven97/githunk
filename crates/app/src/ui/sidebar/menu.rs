use super::*;

pub(super) fn menu_target_for(
    tab: &Entity<RepoTab>,
    app: &WeakEntity<GitHunk>,
    target: SidebarTarget,
) -> SidebarMenuTarget {
    SidebarMenuTarget {
        app: app.clone(),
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
    pub(super) app: WeakEntity<GitHunk>,
    pub(super) tab: Entity<RepoTab>,
    pub(super) worktree: PathBuf,
    pub(super) target: SidebarTarget,
}

impl SidebarMenuTarget {
    pub(super) fn is_active(&self, cx: &App) -> bool {
        self.app
            .upgrade()
            .is_some_and(|app| self.is_active_with(app.read(cx), cx))
    }

    pub(super) fn is_active_with(&self, app: &GitHunk, cx: &App) -> bool {
        app.active_tab().is_some_and(|tab| {
            let tab = tab.read(cx);
            sidebar_scope_matches(
                tab.id,
                &tab.active_worktree,
                self.tab.read(cx).id,
                &self.worktree,
            )
        })
    }

    pub(super) fn can_run(&self, action: &SidebarGitAction, cx: &App) -> bool {
        self.app
            .upgrade()
            .is_some_and(|app| self.can_run_with(app.read(cx), action, cx))
    }

    pub(super) fn can_run_with(&self, app: &GitHunk, action: &SidebarGitAction, cx: &App) -> bool {
        if !self.is_active_with(app, cx) || self.tab.read(cx).busy.is_some() {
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
            | SidebarGitAction::UpdateSubmodule(_) => true,
        }
    }
}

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
            let _ = target.app.update(cx, |app, cx| {
                if target.can_run_with(app, &action, cx) {
                    app.run_sidebar_git_action(
                        target.tab.clone(),
                        action.clone(),
                        target.worktree.clone(),
                        window,
                        cx,
                    );
                }
            });
        })
}

pub(super) fn copy_sidebar_path(target: &SidebarMenuTarget, path: &Path, cx: &mut gpui_kit::App) {
    if !target.is_active(cx) {
        return;
    }
    target.tab.update(cx, |tab, cx| {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
            path.display().to_string(),
        ));
        tab.notice = Some(crate::t!("sidebar_menu.path_copied").to_string());
        cx.notify();
    });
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

/// A branch row and its tip commit are the same object to the user, so the row
/// shows exactly the menu the graph shows for that commit.
pub(super) fn build_branch_commit_menu(
    menu: PopupMenu,
    target: &SidebarMenuTarget,
    tip: [u8; 20],
    branch_name: String,
    app: Entity<GitHunk>,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let scope = crate::ui::commit_menu::CommitMenuScope::new(target.tab.read(cx));
    crate::ui::commit_menu::build(
        menu,
        app,
        target.tab.clone(),
        scope,
        Some(tip),
        Some(branch_name),
        None,
        window,
        cx,
    )
}

pub(crate) fn build_stash_context_menu(
    menu: PopupMenu,
    app: WeakEntity<GitHunk>,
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
        app,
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

pub(super) fn build_sidebar_context_menu(
    menu: PopupMenu,
    target: &SidebarMenuTarget,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    if let SidebarTarget::Branch(name) = &target.target
        && let Some(tip) = branch_tip_oid(target.tab.read(cx), name)
        && let Some(app) = target.app.upgrade()
    {
        return build_branch_commit_menu(menu, target, tip, name.clone(), app, window, cx);
    }
    if let SidebarTarget::Stash(reference) = &target.target {
        return build_stash_context_menu(
            menu,
            target.app.clone(),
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
            let add_app = target.app.clone();
            let add_tab = target.tab.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("sidebar.add_remote").to_string())
                    .icon(Icon::new(AssetIconName::Plus))
                    .disabled(busy_or_stale)
                    .on_click(move |_, window, cx| {
                        let app = add_app.clone();
                        let tab = add_tab.clone();
                        crate::ui::remote_dialog::open_add_remote_dialog(
                            &add_tab,
                            Rc::new(move |name, fetch_url, push_url, cx| {
                                let _ = app.update(cx, |app, cx| {
                                    app.add_remote(tab.clone(), name, fetch_url, push_url, cx);
                                });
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
                .unwrap_or_else(|| git_core::RemoteInfo {
                    name: name.clone(),
                    fetch_url: String::new(),
                    push_url: None,
                });
            let visibility = tab_read.history_visibility();
            let remote_target = VisibilityTarget::Remote(name.clone());
            let is_hidden = visibility.is_hidden(&remote_target);
            let is_soloed = visibility.is_soloed(&remote_target);
            let active_only = !target.is_active(cx) || tab_read.busy.is_some();

            let fetch_app = target.app.clone();
            let fetch_tab = target.tab.clone();
            let fetch_name = name.clone();
            let edit_app = target.app.clone();
            let edit_tab = target.tab.clone();
            let edit_info = remote_info.clone();
            let remove_app = target.app.clone();
            let remove_tab = target.tab.clone();
            let remove_name = name.clone();
            let hide_app = target.app.clone();
            let hide_tab = target.tab.clone();
            let hide_target = remote_target.clone();
            let solo_app = target.app.clone();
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
                        let _ = fetch_app.update(cx, |app, cx| {
                            app.fetch_remote(fetch_tab.clone(), fetch_name.clone(), cx);
                        });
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
                        let app = edit_app.clone();
                        let tab = edit_tab.clone();
                        crate::ui::remote_dialog::open_edit_remote_dialog(
                            &edit_tab,
                            &edit_info,
                            Rc::new(move |current_name, name, fetch_url, push_url, cx| {
                                let _ = app.update(cx, |app, cx| {
                                    app.edit_remote(
                                        tab.clone(),
                                        current_name,
                                        name,
                                        fetch_url,
                                        push_url,
                                        cx,
                                    );
                                });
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
                        let app = remove_app.clone();
                        let tab = remove_tab.clone();
                        crate::ui::remote_dialog::confirm_remove_remote(
                            remove_name.clone(),
                            Rc::new(move |name, cx| {
                                let _ = app.update(cx, |app, cx| {
                                    app.remove_remote(tab.clone(), name, cx);
                                });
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
                        let _ = hide_app.update(cx, |app, cx| {
                            app.toggle_hide(&hide_tab, hide_target.clone(), cx);
                        });
                    }),
                )
                .item(
                    PopupMenuItem::new(if is_soloed {
                        crate::t!("sidebar_menu.stop_solo").to_string()
                    } else {
                        crate::t!("sidebar_menu.solo").to_string()
                    })
                    .icon(Icon::new(AssetIconName::Eye))
                    .disabled(active_only)
                    .on_click(move |_, _, cx| {
                        let _ = solo_app.update(cx, |app, cx| {
                            app.toggle_solo(&solo_tab, solo_target.clone(), cx);
                        });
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
                        let link =
                            git_core::remote_web_url(&copy_url).unwrap_or_else(|| copy_url.clone());
                        copy_target.tab.update(cx, |tab, cx| {
                            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                link.clone(),
                            ));
                            tab.notice =
                                Some(crate::t!("sidebar_menu.remote_link_copied").to_string());
                            cx.notify();
                        });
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
        SidebarTarget::Tag(name) => {
            let checkout = SidebarGitAction::CheckoutTag(name.clone());
            let delete = SidebarGitAction::DeleteTag(name.clone());
            menu = menu
                .item(sidebar_menu_action(
                    crate::t!("sidebar_menu.checkout_tag", name = name).to_string(),
                    AssetIconName::Tag,
                    target,
                    checkout.clone(),
                    busy_or_stale || !target.can_run(&checkout, cx),
                ))
                .separator()
                .item(sidebar_menu_action(
                    crate::t!("sidebar_menu.delete_tag", name = name).to_string(),
                    AssetIconName::TriangleAlert,
                    target,
                    delete.clone(),
                    busy_or_stale || !target.can_run(&delete, cx),
                ));
        }
        SidebarTarget::Stash(_) => unreachable!("handled above"),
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
                        let _ = open_target.app.update(cx, |app, cx| {
                            if open_target.is_active_with(app, cx)
                                && open_target.tab.read(cx).busy.is_none()
                            {
                                let tab_id = open_target.tab.read(cx).id;
                                app.switch_worktree(tab_id, open_path.clone(), cx);
                            }
                        });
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
        } => {
            let update = SidebarGitAction::UpdateSubmodule(relative.clone());
            let open_target = target.clone();
            let open_work_dir = work_dir.clone();
            let open_relative = relative.clone();
            let can_open = *initialized && submodule_path(work_dir, relative).is_some();
            let copy_target = target.clone();
            let copy_relative = relative.clone();
            menu = menu
                .item(
                    PopupMenuItem::new(
                        crate::t!(
                            "sidebar_menu.open_submodule",
                            path = relative.display().to_string()
                        )
                        .to_string(),
                    )
                    .icon(Icon::new(AssetIconName::FolderOpen))
                    .disabled(busy_or_stale || !can_open)
                    .on_click(move |_, _, cx| {
                        let _ = open_target.app.update(cx, |app, cx| {
                            if open_target.is_active_with(app, cx)
                                && open_target.tab.read(cx).busy.is_none()
                                && let Some(path) = submodule_path(&open_work_dir, &open_relative)
                            {
                                app.open_repository(path, cx);
                            }
                        });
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
                .item(sidebar_menu_action(
                    crate::t!(
                        "sidebar_menu.update_submodule",
                        path = relative.display().to_string()
                    )
                    .to_string(),
                    AssetIconName::RefreshCw,
                    target,
                    update.clone(),
                    busy_or_stale || !target.can_run(&update, cx),
                ));
        }
    }
    menu
}

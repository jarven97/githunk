use super::*;

pub(super) fn push_unique<T: PartialEq>(items: &mut Vec<T>, item: T) {
    if !items.contains(&item) {
        items.push(item);
    }
}

pub(super) fn solo_submenu(
    menu: PopupMenu,
    target: &CommitMenuTarget,
    facts: &CommitMenuFacts,
    disabled: bool,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let mut priority_local = Vec::new();
    let mut priority_remote = Vec::new();
    if let Some(focused) = &facts.focused_branch {
        match facts.visibility_target_for_branch(focused) {
            VisibilityTarget::LocalBranch(name) => push_unique(&mut priority_local, name),
            VisibilityTarget::RemoteBranch(name) => push_unique(&mut priority_remote, name),
            VisibilityTarget::Remote(_) | VisibilityTarget::Tag(_) => {}
        }
    } else {
        if let Some(current) = &facts.current_branch {
            push_unique(&mut priority_local, current.clone());
        }
        for branch in &facts.branches {
            push_unique(&mut priority_local, branch.clone());
        }
        for branch in &facts.remote_branches {
            push_unique(&mut priority_remote, branch.clone());
        }
        if priority_local.is_empty() && priority_remote.is_empty() {
            for branch in &facts.owner_branches {
                push_unique(&mut priority_local, branch.clone());
            }
            for branch in &facts.owner_remote_branches {
                push_unique(&mut priority_remote, branch.clone());
            }
        }
    }

    let initial_local = priority_local.clone();
    let initial_remote = priority_remote.clone();
    let mut local_pairs = Vec::new();
    for local in &initial_local {
        for remote in facts.associated_remotes_for(local) {
            push_unique(&mut local_pairs, (local.clone(), remote.clone()));
            push_unique(&mut priority_remote, remote);
        }
    }
    for remote in &initial_remote {
        for local in facts.associated_locals_for(remote) {
            push_unique(&mut priority_local, local.clone());
            push_unique(&mut local_pairs, (local, remote.clone()));
        }
    }

    let solo_target = target.clone();
    let visibility = facts.visibility.clone();

    // When only a single branch can be soloed, render a direct top-level item
    // instead of wrapping a one-item submenu.
    let total_targets = priority_local.len() + priority_remote.len();
    if total_targets == 0 {
        return menu;
    }
    if total_targets == 1 {
        let single_target = if let Some(branch) = priority_local.into_iter().next() {
            VisibilityTarget::LocalBranch(branch)
        } else {
            let branch = priority_remote.into_iter().next().expect("single remote");
            VisibilityTarget::RemoteBranch(branch)
        };
        return solo_visibility_item(
            menu,
            single_target,
            &solo_target,
            &visibility,
            IconName::Eye,
            disabled,
        );
    }

    let any_target_soloed = priority_local
        .iter()
        .any(|branch| visibility.is_soloed(&VisibilityTarget::LocalBranch(branch.clone())))
        || priority_remote
            .iter()
            .any(|branch| visibility.is_soloed(&VisibilityTarget::RemoteBranch(branch.clone())));

    menu.submenu_with_icon(
        Some(Icon::new(if any_target_soloed {
            IconName::Check
        } else {
            IconName::Eye
        })),
        crate::t!("commit_menu.solo").to_string(),
        window,
        cx,
        move |submenu, window, _| {
            let rem_size = window.rem_size();
            let mut submenu = submenu
                .max_h(gpui_kit::rems(26.25).to_pixels(rem_size))
                .scrollable(true)
                .min_w(gpui_kit::rems(17.5).to_pixels(rem_size));
            let mut has_items = false;

            for branch in &priority_local {
                submenu = solo_visibility_item(
                    submenu,
                    VisibilityTarget::LocalBranch(branch.clone()),
                    &solo_target,
                    &visibility,
                    IconName::GitBranch,
                    disabled,
                );
                has_items = true;
            }
            for (branch, remote_branch) in &local_pairs {
                let both_soloed = visibility
                    .is_soloed(&VisibilityTarget::LocalBranch(branch.clone()))
                    && visibility.is_soloed(&VisibilityTarget::RemoteBranch(remote_branch.clone()));
                let target = solo_target.clone();
                let branch_name = branch.clone();
                let remote_name = remote_branch.clone();
                submenu = submenu.item(
                    PopupMenuItem::new(
                        crate::t!(
                            "commit_menu.solo_with_remote",
                            branch = branch,
                            remote = remote_branch
                        )
                        .to_string(),
                    )
                    .icon(Icon::new(if both_soloed {
                        IconName::Check
                    } else {
                        IconName::Link
                    }))
                    .checked(both_soloed)
                    .disabled(disabled || both_soloed)
                    .on_click(move |_, _, cx| {
                        let targets = vec![
                            VisibilityTarget::LocalBranch(branch_name.clone()),
                            VisibilityTarget::RemoteBranch(remote_name.clone()),
                        ];
                        (target.host.add_solo_targets)(&target.tab, targets, cx);
                    }),
                );
                has_items = true;
            }
            for branch in &priority_remote {
                submenu = solo_visibility_item(
                    submenu,
                    VisibilityTarget::RemoteBranch(branch.clone()),
                    &solo_target,
                    &visibility,
                    IconName::Globe,
                    disabled,
                );
                has_items = true;
            }

            if has_items && !visibility.is_empty() {
                submenu = submenu.separator();
                let target = solo_target.clone();
                submenu = submenu.item(
                    PopupMenuItem::new(crate::t!("commit_menu.solo_exit").to_string())
                        .disabled(disabled)
                        .on_click(move |_, _, cx| {
                            (target.host.clear_history_visibility)(&target.tab, cx);
                        }),
                );
            }
            submenu
        },
    )
}

pub(super) fn solo_visibility_item(
    menu: PopupMenu,
    item: VisibilityTarget,
    target: &CommitMenuTarget,
    visibility: &HistoryVisibility,
    icon: IconName,
    disabled: bool,
) -> PopupMenu {
    let active = visibility.is_soloed(&item);
    let label = if active {
        crate::t!("commit_menu.solo_stop_named", name = item.label()).to_string()
    } else {
        crate::t!("commit_menu.solo_named", name = item.label()).to_string()
    };
    let target = target.clone();
    menu.item(
        PopupMenuItem::new(label)
            .icon(Icon::new(if active { IconName::Check } else { icon }))
            .checked(active)
            .disabled(disabled)
            .on_click(move |_, _, cx| {
                (target.host.toggle_solo)(&target.tab, item.clone(), cx);
            }),
    )
}

pub(super) fn hide_menu_entry(
    menu: PopupMenu,
    target: &CommitMenuTarget,
    facts: &CommitMenuFacts,
    disabled: bool,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let mut candidates = Vec::new();
    if let Some(focused) = &facts.focused_branch {
        push_unique(&mut candidates, facts.visibility_target_for_branch(focused));
    }
    if let Some(current) = &facts.current_branch {
        push_unique(
            &mut candidates,
            VisibilityTarget::LocalBranch(current.clone()),
        );
    }
    for branch in &facts.branches {
        push_unique(
            &mut candidates,
            VisibilityTarget::LocalBranch(branch.clone()),
        );
    }
    for branch in &facts.remote_branches {
        push_unique(
            &mut candidates,
            VisibilityTarget::RemoteBranch(branch.clone()),
        );
    }
    for hidden in &facts.visibility.hidden {
        push_unique(&mut candidates, hidden.clone());
    }
    if candidates.is_empty() {
        return menu;
    }
    let visibility = &facts.visibility;
    if candidates.len() == 1 {
        let candidate = candidates.into_iter().next().expect("single candidate");
        return hide_visibility_item(menu, candidate, target, visibility, disabled);
    }
    let hide_target = target.clone();
    let visibility = visibility.clone();
    menu.submenu_with_icon(
        Some(Icon::new(IconName::EyeOff)),
        crate::t!("commit_menu.hide").to_string(),
        window,
        cx,
        move |mut submenu, window, _| {
            let rem_size = window.rem_size();
            submenu = submenu
                .max_h(gpui_kit::rems(22.5).to_pixels(rem_size))
                .scrollable(true)
                .min_w(gpui_kit::rems(16.25).to_pixels(rem_size));
            for candidate in &candidates {
                submenu = hide_visibility_item(
                    submenu,
                    candidate.clone(),
                    &hide_target,
                    &visibility,
                    disabled,
                );
            }
            submenu
        },
    )
}

pub(super) fn hide_visibility_item(
    menu: PopupMenu,
    item: VisibilityTarget,
    target: &CommitMenuTarget,
    visibility: &HistoryVisibility,
    disabled: bool,
) -> PopupMenu {
    let is_hidden = visibility.is_hidden(&item);
    let label = if is_hidden {
        crate::t!("commit_menu.show_named", name = item.label()).to_string()
    } else {
        crate::t!("commit_menu.hide_named", name = item.label()).to_string()
    };
    let icon = if is_hidden {
        IconName::Eye
    } else {
        IconName::EyeOff
    };
    let target = target.clone();
    menu.item(
        PopupMenuItem::new(label)
            .icon(Icon::new(icon))
            .disabled(disabled)
            .on_click(move |_, _, cx| {
                (target.host.toggle_hide)(&target.tab, item.clone(), cx);
            }),
    )
}

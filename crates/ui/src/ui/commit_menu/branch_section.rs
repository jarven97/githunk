use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{Window, rems};

use super::*;

/// Branch-scoped management actions: rename + consolidated delete submenu.
pub(super) fn branch_section(
    mut menu: PopupMenu,
    target: &CommitMenuTarget,
    facts: &CommitMenuFacts,
    caps: &CommitRowMenuCapabilities,
    custom_disabled: bool,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let deletable_local = facts.deletable_local_branches();
    let targeted_remote = facts.targeted_remote_branches();
    let both: Vec<String> = deletable_local
        .iter()
        .filter(|branch| facts.tracking_of(branch).is_some())
        .cloned()
        .collect();
    let has_any_delete =
        !deletable_local.is_empty() || !targeted_remote.is_empty() || !both.is_empty();
    let show_delete_section = has_any_delete || caps.show_delete_local_branch;

    if !caps.show_rename_branch && !show_delete_section {
        return menu;
    }
    menu = menu.separator();

    if caps.show_rename_branch {
        menu = branch_picker(
            menu,
            IconName::GitBranch,
            crate::t!("commit_menu.rename_branch").to_string(),
            |branch| crate::t!("commit_menu.rename_named", name = branch).to_string(),
            facts.targeted_local_branches(),
            crate::t!("commit_menu.rename_branch_unavailable").to_string(),
            custom_disabled,
            window,
            cx,
            {
                let target = target.clone();
                move |branch, window, cx| open_rename_dialog(&target, branch, window, cx)
            },
        );
    }

    if !has_any_delete && caps.show_delete_local_branch {
        menu = menu.item(
            PopupMenuItem::new(delete_branch_reason(facts))
                .icon(Icon::new(IconName::GitBranchMinus))
                .disabled(true),
        );
        return menu;
    }

    if has_any_delete {
        let delete_target = target.clone();
        let delete_facts = facts.clone();
        menu = menu.submenu_with_icon(
            Some(Icon::new(IconName::Trash)),
            crate::t!("commit_menu.delete_branch").to_string(),
            window,
            cx,
            move |submenu, window, _| {
                let mut submenu = submenu.min_w(rems(17.5).to_pixels(window.rem_size()));
                let mut has_prev = false;

                for branch in &deletable_local {
                    let target = delete_target.clone();
                    let branch_name = branch.clone();
                    submenu = submenu.item(
                        PopupMenuItem::new(
                            crate::t!("commit_menu.delete_branch_named", name = branch).to_string(),
                        )
                        .icon(Icon::new(IconName::GitBranchMinus))
                        .disabled(custom_disabled)
                        .on_click(move |_, window, cx| {
                            confirm_delete_branch(&target, branch_name.clone(), window, cx);
                        }),
                    );
                    has_prev = true;
                }

                if !targeted_remote.is_empty() {
                    if has_prev {
                        submenu = submenu.separator();
                    }
                    for name in &targeted_remote {
                        let target = delete_target.clone();
                        let remote_name = name.clone();
                        submenu = submenu.item(
                            PopupMenuItem::new(
                                crate::t!("commit_menu.delete_branch_named", name = name)
                                    .to_string(),
                            )
                            .icon(Icon::new(IconName::CloudOff))
                            .disabled(custom_disabled)
                            .on_click(move |_, window, cx| {
                                let (remote, branch) = split_remote(&remote_name);
                                confirm_delete_remote_branch(&target, remote, branch, window, cx);
                            }),
                        );
                    }
                    has_prev = true;
                }

                if !both.is_empty() {
                    if has_prev {
                        submenu = submenu.separator();
                    }
                    for branch in &both {
                        let Some(tracking) = delete_facts.tracking_of(branch) else {
                            continue;
                        };
                        let target = delete_target.clone();
                        let branch_name = branch.clone();
                        let tracking_name = tracking.clone();
                        submenu = submenu.item(
                            PopupMenuItem::new(
                                crate::t!(
                                    "commit_menu.delete_both_named",
                                    name = branch,
                                    remote = tracking
                                )
                                .to_string(),
                            )
                            .icon(Icon::new(IconName::Trash))
                            .disabled(custom_disabled)
                            .on_click(move |_, window, cx| {
                                let (remote, _) = split_remote(&tracking_name);
                                confirm_delete_both(
                                    &target,
                                    remote,
                                    branch_name.clone(),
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
    }

    menu
}

pub(super) fn delete_branch_reason(facts: &CommitMenuFacts) -> String {
    if facts.deletable_local_branches().is_empty() && facts.focusing_current_branch() {
        return crate::t!("commit_menu.delete_branch_is_current").to_string();
    }
    crate::t!("commit_menu.delete_branch_no_local").to_string()
}

pub(super) fn edit_message_action(target: &CommitMenuTarget, disabled: bool) -> PopupMenuItem {
    let target = target.clone();
    PopupMenuItem::new(crate::t!("commit_menu.edit_message").to_string())
        .icon(Icon::new(IconName::MessageSquare))
        .disabled(disabled)
        .on_click(move |_, window, cx| {
            if is_action_available(&target, cx) {
                open_message_dialog(&target, window, cx);
            }
        })
}

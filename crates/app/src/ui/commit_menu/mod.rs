mod dialogs;
mod facts;
mod ref_menus;
mod visibility;

use std::path::{Path, PathBuf};
use std::rc::Rc;

use githunk_git_core::{HistoryVisibility, ResetMode, VisibilityTarget};
use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariant};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, Focusable, Window, div, rems};

use crate::custom_commands::CustomCommand;
use crate::{CommitHistoryAction, state::RepoTab};

use dialogs::*;
pub(crate) use dialogs::{
    confirm_delete_remote_tag, confirm_delete_tag_everywhere, open_worktree_dialog_for_tab,
};
use facts::*;
pub(crate) use facts::{CommitMenuHost, CommitMenuScope};
pub(crate) use ref_menus::{RefMenuTarget, build_ref_menu};
use visibility::*;

fn can_use_action(target: &CommitMenuTarget, cx: &mut App) -> bool {
    target.scope.is_active(&target.host, cx)
        && target.tab.read(cx).busy.is_none()
        && (target.host.commit_action_is_current)(
            target.scope.tab_id,
            &target.scope.worktree,
            target.oid,
            cx,
        )
}

fn run_action(target: &CommitMenuTarget, action: CommitHistoryAction, cx: &mut App) -> bool {
    can_use_action(target, cx)
        && (target.host.run_commit_operation)(target.tab.clone(), target.oid, action, cx)
}

fn menu_action(
    label: String,
    icon: IconName,
    target: &CommitMenuTarget,
    action: CommitHistoryAction,
    disabled: bool,
) -> PopupMenuItem {
    let target = target.clone();
    PopupMenuItem::new(label)
        .icon(Icon::new(icon))
        .disabled(disabled)
        .on_click(move |_, _, cx| {
            run_action(&target, action.clone(), cx);
        })
}

/// Runs an action that names a branch instead of the commit on screen, so it
/// stays valid even when that commit has left the loaded page of history.
fn menu_branch_action(
    label: String,
    icon: IconName,
    target: &CommitMenuTarget,
    action: CommitHistoryAction,
    disabled: bool,
) -> PopupMenuItem {
    let target = target.clone();
    PopupMenuItem::new(label)
        .icon(Icon::new(icon))
        .disabled(disabled)
        .on_click(move |_, _, cx| {
            let ready =
                target.scope.is_active(&target.host, cx) && target.tab.read(cx).busy.is_none();
            if ready {
                (target.host.run_commit_operation)(
                    target.tab.clone(),
                    target.oid,
                    action.clone(),
                    cx,
                );
            }
        })
}

/// One item when there is a single branch to choose, a submenu when there are
/// several, and a disabled explanation when there is none.
#[allow(clippy::too_many_arguments)]
fn branch_picker(
    menu: PopupMenu,
    icon: IconName,
    submenu_label: String,
    item_label: impl Fn(&str) -> String + Clone + 'static,
    choices: Vec<String>,
    empty_label: String,
    disabled: bool,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
    on_pick: impl Fn(String, &mut Window, &mut App) + Clone + 'static,
) -> PopupMenu {
    match choices.len() {
        0 => menu.item(
            PopupMenuItem::new(empty_label)
                .icon(Icon::new(icon))
                .disabled(true),
        ),
        1 => {
            let choice = choices[0].clone();
            let label = item_label(&choice);
            let on_pick = on_pick.clone();
            menu.item(
                PopupMenuItem::new(label)
                    .icon(Icon::new(icon))
                    .disabled(disabled)
                    .on_click(move |_, window, cx| on_pick(choice.clone(), window, cx)),
            )
        }
        _ => menu.submenu_with_icon(Some(Icon::new(icon)), submenu_label, window, cx, {
            move |submenu, window, _| {
                let mut submenu = submenu.min_w(rems(15.0).to_pixels(window.rem_size()));
                for choice in &choices {
                    let label = item_label(choice);
                    let on_pick = on_pick.clone();
                    let chosen = choice.clone();
                    submenu = submenu.item(
                        PopupMenuItem::new(label)
                            .disabled(disabled)
                            .on_click(move |_, window, cx| on_pick(chosen.clone(), window, cx)),
                    );
                }
                submenu
            }
        }),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CommitRowMenuCapabilities {
    show_remote_sync: bool,
    show_checkout_submenu: bool,
    show_worktree_submenu: bool,
    show_cherry_pick: bool,
    show_edit_message: bool,
    show_revert: bool,
    show_move_up: bool,
    show_drop_and_move: bool,
    show_rename_branch: bool,
    show_delete_local_branch: bool,
    show_delete_remote_branch: bool,
    show_delete_both_branches: bool,
}

impl CommitRowMenuCapabilities {
    fn from_context(facts: &CommitMenuFacts, parent_count: usize, is_head: bool) -> Self {
        let is_root = parent_count == 0;
        let is_merge = parent_count > 1;
        let focusing_current = facts.focusing_current_branch();
        let targeted_local = facts.targeted_local_branches();
        let deletable_local = facts.deletable_local_branches();
        let targeted_remote = facts.targeted_remote_branches();
        let has_checkout_branches =
            !facts.branches.is_empty() || !facts.checkoutable_remote_branches().is_empty();
        let has_both = deletable_local
            .iter()
            .any(|branch| facts.tracking_of(branch).is_some());
        Self {
            show_remote_sync: focusing_current,
            show_checkout_submenu: has_checkout_branches,
            show_worktree_submenu: !targeted_local.is_empty(),
            show_cherry_pick: !is_merge,
            show_edit_message: !is_merge,
            show_revert: !is_merge,
            show_move_up: !is_root && !is_merge && !is_head,
            show_drop_and_move: !is_root && !is_merge,
            show_rename_branch: !targeted_local.is_empty(),
            show_delete_local_branch: !deletable_local.is_empty() || focusing_current,
            show_delete_remote_branch: !targeted_remote.is_empty(),
            show_delete_both_branches: has_both,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build(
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
    let custom_commands = (target.host.custom_menu_commands)(cx);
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
        menu = menu
            .item(
                PopupMenuItem::new(crate::t!("rebase.continue_action").to_string())
                    .icon(Icon::new(IconName::Check))
                    .on_click(move |_, _, cx| {
                        (continue_target.host.continue_rebase)(&continue_target.tab, cx);
                    }),
            )
            .item(
                PopupMenuItem::new(crate::t!("rebase.skip_action").to_string())
                    .icon(Icon::new(IconName::ArrowRight))
                    .on_click(move |_, _, cx| {
                        (skip_target.host.skip_rebase)(&skip_target.tab, cx);
                    }),
            )
            .item(
                PopupMenuItem::new(crate::t!("commit_menu.abort_rebase").to_string())
                    .icon(Icon::new(IconName::TriangleAlert))
                    .on_click(move |_, _, cx| {
                        (abort_target.host.abort_rebase)(&abort_target.tab, cx);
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
        menu = menu
            .item(menu_action(
                crate::t!("commit_menu.pull").to_string(),
                IconName::CloudDownload,
                &target,
                CommitHistoryAction::Pull,
                !tip_of_current,
            ))
            .item(menu_action(
                crate::t!("commit_menu.push").to_string(),
                IconName::CloudUpload,
                &target,
                CommitHistoryAction::Push,
                !tip_of_current,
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

        let resolve_branch_remote = |branch: &str| -> Option<(String, String)> {
            if let Some((_, tracking)) = facts
                .branch_upstreams
                .iter()
                .find(|(local, _)| local == branch)
            {
                return Some(split_remote(tracking));
            }
            if let Some(remote_branch) = facts.associated_remotes_for(branch).first() {
                return Some(split_remote(remote_branch));
            }
            facts
                .remote
                .as_ref()
                .map(|remote| (remote.clone(), branch.to_owned()))
        };

        if !local_targets.is_empty() {
            let pull_target = target.clone();
            let push_target = target.clone();
            let pull_facts = facts.clone();
            let push_facts = facts.clone();
            let syncable: Vec<String> = local_targets
                .iter()
                .filter(|b| resolve_branch_remote(b).is_some())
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
                        let remote_pair = pull_facts
                            .branch_upstreams
                            .iter()
                            .find(|(local, _)| local == &branch)
                            .map(|(_, tracking)| split_remote(tracking))
                            .or_else(|| {
                                pull_facts
                                    .associated_remotes_for(&branch)
                                    .first()
                                    .map(|r| split_remote(r))
                            })
                            .or_else(|| {
                                pull_facts
                                    .remote
                                    .as_ref()
                                    .map(|remote| (remote.clone(), branch.clone()))
                            });
                        if let Some((remote, remote_branch)) = remote_pair {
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
                menu = branch_picker(
                    menu,
                    IconName::CloudUpload,
                    crate::t!("commit_menu.push").to_string(),
                    |branch| crate::t!("commit_menu.push_named", name = branch).to_string(),
                    syncable,
                    crate::t!("commit_menu.push").to_string(),
                    custom_disabled,
                    window,
                    cx,
                    move |branch, _, cx| {
                        let remote_pair = push_facts
                            .branch_upstreams
                            .iter()
                            .find(|(local, _)| local == &branch)
                            .map(|(_, tracking)| split_remote(tracking))
                            .or_else(|| {
                                push_facts
                                    .associated_remotes_for(&branch)
                                    .first()
                                    .map(|r| split_remote(r))
                            })
                            .or_else(|| {
                                push_facts
                                    .remote
                                    .as_ref()
                                    .map(|remote| (remote.clone(), branch.clone()))
                            });
                        if let Some((remote, remote_branch)) = remote_pair {
                            let ready = push_target.scope.is_active(&push_target.host, cx)
                                && push_target.tab.read(cx).busy.is_none();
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
    let worktree_start = githunk_git_core::oid_hex(&oid);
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
                    let target_hex = githunk_git_core::oid_hex(&oid);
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
                                if can_use_action(&rebase_target, cx) {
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
                                    if can_use_action(&bisect_target, cx) {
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
                    if compare_commit.is_some() {
                        submenu = submenu.separator();
                    }
                    let on_incremental = compare_target.host.start_branch_review.clone();
                    let incremental_branch = review_branch.clone();
                    let on_base = compare_target.host.start_branch_review.clone();
                    let base_branch = review_branch.clone();
                    let on_clear = compare_target.host.clear_branch_bookmark.clone();
                    let clear_branch = review_branch;
                    submenu = submenu
                        .item(
                            PopupMenuItem::new(crate::t!("review.menu.incremental").to_string())
                                .icon(Icon::new(IconName::MessageSquare))
                                .disabled(custom_disabled)
                                .on_click(move |_, _, cx| {
                                    on_incremental(incremental_branch.clone(), false, cx);
                                }),
                        )
                        .item(
                            PopupMenuItem::new(crate::t!("review.menu.compare_base").to_string())
                                .icon(Icon::new(IconName::GitBranch))
                                .disabled(custom_disabled)
                                .on_click(move |_, _, cx| {
                                    on_base(base_branch.clone(), true, cx);
                                }),
                        )
                        .item(
                            PopupMenuItem::new(crate::t!("review.menu.clear_bookmark").to_string())
                                .icon(Icon::new(IconName::X))
                                .disabled(custom_disabled)
                                .on_click(move |_, _, cx| {
                                    on_clear(clear_branch.clone(), cx);
                                }),
                        );
                }
                if let Some(commit) = compare_commit.as_ref() {
                    let author_email = commit.author_email().to_owned();
                    let author_name = commit.author_name().to_owned();
                    let open_activity = compare_target.host.open_author_activity.clone();
                    submenu = submenu.separator().item(
                        PopupMenuItem::new(
                            crate::t!("commit_menu.view_author_activity").to_string(),
                        )
                        .icon(Icon::new(IconName::Activity))
                        .on_click(move |_, window, cx| {
                            open_activity(author_email.clone(), author_name.clone(), window, cx);
                        }),
                    );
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

    if !custom_commands.is_empty() {
        menu = menu.separator();
        if custom_commands.len() == 1 {
            let command = custom_commands.into_iter().next().expect("single command");
            let label = command.name.clone();
            let on_run = target.host.run_custom_command.clone();
            let tab = target.tab.clone();
            menu = menu.item(
                PopupMenuItem::new(label)
                    .icon(Icon::new(IconName::Terminal))
                    .disabled(custom_disabled)
                    .on_click(move |_, window, cx| {
                        if command.confirm_before_run {
                            dialogs::confirm_custom_command(
                                tab.clone(),
                                command.clone(),
                                oid,
                                on_run.clone(),
                                window,
                                cx,
                            );
                        } else {
                            on_run(tab.clone(), command.clone(), oid, cx);
                        }
                    }),
            );
        } else {
            let custom_target = target.clone();
            menu = menu.submenu_with_icon(
                Some(Icon::new(IconName::Terminal)),
                crate::t!("custom_command.section").to_string(),
                window,
                cx,
                move |mut submenu, window, _| {
                    submenu = submenu.min_w(rems(16.25).to_pixels(window.rem_size()));
                    for command in &custom_commands {
                        let label = command.name.clone();
                        let on_run = custom_target.host.run_custom_command.clone();
                        let tab = custom_target.tab.clone();
                        let cmd = command.clone();
                        submenu = submenu.item(
                            PopupMenuItem::new(label)
                                .icon(Icon::new(IconName::Terminal))
                                .disabled(custom_disabled)
                                .on_click(move |_, window, cx| {
                                    if cmd.confirm_before_run {
                                        dialogs::confirm_custom_command(
                                            tab.clone(),
                                            cmd.clone(),
                                            oid,
                                            on_run.clone(),
                                            window,
                                            cx,
                                        );
                                    } else {
                                        on_run(tab.clone(), cmd.clone(), oid, cx);
                                    }
                                }),
                        );
                    }
                    submenu
                },
            );
        }
    }
    menu
}

/// Branch-scoped management actions: rename + consolidated delete submenu.
fn branch_section(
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

fn delete_branch_reason(facts: &CommitMenuFacts) -> String {
    if facts.deletable_local_branches().is_empty() && facts.focusing_current_branch() {
        return crate::t!("commit_menu.delete_branch_is_current").to_string();
    }
    crate::t!("commit_menu.delete_branch_no_local").to_string()
}

fn edit_message_action(target: &CommitMenuTarget, disabled: bool) -> PopupMenuItem {
    let target = target.clone();
    PopupMenuItem::new(crate::t!("commit_menu.edit_message").to_string())
        .icon(Icon::new(IconName::MessageSquare))
        .disabled(disabled)
        .on_click(move |_, window, cx| {
            if can_use_action(&target, cx) {
                open_message_dialog(&target, window, cx);
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_menu_capabilities_adapt_to_row_types() {
        // Plain intermediate commit (no branches, 1 parent, not HEAD)
        let plain = CommitRowMenuCapabilities::from_context(&CommitMenuFacts::default(), 1, false);
        assert!(!plain.show_remote_sync);
        assert!(!plain.show_checkout_submenu);
        assert!(!plain.show_worktree_submenu);
        assert!(plain.show_cherry_pick);
        assert!(plain.show_edit_message);
        assert!(plain.show_revert);
        assert!(plain.show_move_up);
        assert!(plain.show_drop_and_move);
        assert!(!plain.show_rename_branch);
        assert!(!plain.show_delete_local_branch);
        assert!(!plain.show_delete_remote_branch);
        assert!(!plain.show_delete_both_branches);

        // Current HEAD tip commit (both unfocused and focused on the branch match)
        let head_facts = CommitMenuFacts {
            current_branch: Some("main".to_owned()),
            ..Default::default()
        };
        let head = CommitRowMenuCapabilities::from_context(&head_facts, 1, true);
        assert!(head.show_remote_sync);
        assert!(!head.show_checkout_submenu);
        assert!(head.show_worktree_submenu);
        assert!(head.show_rename_branch);
        assert!(!head.show_move_up);
        assert!(head.show_drop_and_move);
        assert!(head.show_delete_local_branch);
        let head_focused = CommitMenuFacts {
            focused_branch: Some("main".to_owned()),
            ..head_facts
        };
        assert_eq!(
            CommitRowMenuCapabilities::from_context(&head_focused, 1, true),
            head
        );

        // Local branch tip with matching remote tracking branch (not HEAD)
        let branch_facts = CommitMenuFacts {
            branches: vec!["feat/x".to_owned()],
            remote_branches: vec!["origin/feat/x".to_owned()],
            remote: Some("origin".to_owned()),
            ..Default::default()
        };
        let branch = CommitRowMenuCapabilities::from_context(&branch_facts, 1, false);
        assert!(!branch.show_remote_sync);
        assert!(branch.show_checkout_submenu);
        assert!(branch.show_worktree_submenu);
        assert!(branch.show_rename_branch);
        assert!(branch.show_move_up);
        assert!(branch.show_delete_local_branch);
        assert!(branch.show_delete_remote_branch);
        assert!(branch.show_delete_both_branches);
        let branch_focused = CommitMenuFacts {
            focused_branch: Some("feat/x".to_owned()),
            ..branch_facts
        };
        assert_eq!(
            CommitRowMenuCapabilities::from_context(&branch_focused, 1, false),
            branch
        );

        // Merge commit (2 parents)
        let merge = CommitRowMenuCapabilities::from_context(&CommitMenuFacts::default(), 2, false);
        assert!(!merge.show_cherry_pick);
        assert!(!merge.show_edit_message);
        assert!(!merge.show_revert);
        assert!(!merge.show_move_up);
        assert!(!merge.show_drop_and_move);

        // Root commit (0 parents)
        let root = CommitRowMenuCapabilities::from_context(&CommitMenuFacts::default(), 0, false);
        assert!(!root.show_move_up);
        assert!(!root.show_drop_and_move);
        assert!(root.show_cherry_pick);
    }
}

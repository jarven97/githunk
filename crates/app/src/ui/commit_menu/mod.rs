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
use gpui_kit::{App, Entity, Focusable, Window, div, px, rems};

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
            move |submenu, _, _| {
                let mut submenu = submenu.min_w(px(240.0));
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
    show_drop_and_move: bool,
    show_rename_branch: bool,
    show_delete_local_branch: bool,
    show_delete_remote_branch: bool,
    show_delete_both_branches: bool,
}

impl CommitRowMenuCapabilities {
    fn from_context(facts: &CommitMenuFacts, parent_count: usize) -> Self {
        let is_root = parent_count == 0;
        let is_merge = parent_count > 1;
        let has_local_branches = !facts.branches.is_empty();
        let has_remote_branches = !facts.remote_branches.is_empty();
        let has_both = facts
            .branches
            .iter()
            .any(|branch| facts.tracking_of(branch).is_some());
        Self {
            show_remote_sync: facts.tip_of_current(),
            show_checkout_submenu: true,
            show_worktree_submenu: has_local_branches,
            show_cherry_pick: !is_merge,
            show_edit_message: !is_merge,
            show_revert: !is_merge,
            show_drop_and_move: !is_root && !is_merge,
            show_rename_branch: has_local_branches,
            show_delete_local_branch: has_local_branches || facts.tip_of_current(),
            show_delete_remote_branch: has_remote_branches,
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
    let caps = CommitRowMenuCapabilities::from_context(&facts, parent_count);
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
    // The menu carries every branch action, so it follows the window height and
    // scrolls only when the window itself is short.
    let max_height = (window.viewport_size().height - px(120.0)).max(px(240.0));
    let mut menu = menu.min_w(px(300.0)).max_h(max_height).scrollable(true);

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
            .focused_branch
            .as_ref()
            .filter(|name| facts.branches.iter().any(|b| b == *name))
            .cloned();
        let focused_remote = facts
            .focused_branch
            .as_ref()
            .filter(|name| facts.remote_branches.iter().any(|b| b == *name))
            .cloned();
        let local_targets: Vec<String> = match focused_local {
            Some(branch) => vec![branch],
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
    let checkout_remote_branches = facts.remote_branches.clone();
    let all_local_branches = facts.all_branches.clone();
    let checked_out_branch = facts.checked_out.clone();
    let checkout_target = target.clone();
    if caps.show_checkout_submenu {
        menu = menu.submenu_with_icon(
            Some(Icon::new(IconName::GitCommitVertical)),
            crate::t!("commit_menu.checkout").to_string(),
            window,
            cx,
            move |submenu, _, _| {
                let mut submenu = submenu.min_w(px(280.0));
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
                for remote_branch in &checkout_remote_branches {
                    let (_, local_branch) = split_remote(remote_branch);
                    let exists_locally = all_local_branches.iter().any(|b| b == &local_branch);
                    let already_checked_out =
                        checked_out_branch.as_deref() == Some(local_branch.as_str());
                    if already_checked_out && exists_locally {
                        continue;
                    }
                    let label =
                        crate::t!("commit_menu.checkout_named", name = remote_branch).to_string();
                    let action = CommitHistoryAction::CheckoutRemoteBranch {
                        remote_branch: remote_branch.clone(),
                        local_branch,
                        create_tracking: !exists_locally,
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
    let worktree_branches = facts.branches.clone();
    let worktree_start = githunk_git_core::oid_hex(&oid);
    if caps.show_worktree_submenu {
        menu = menu.submenu_with_icon(
            Some(Icon::new(IconName::FolderPlus)),
            crate::t!("commit_menu.worktree").to_string(),
            window,
            cx,
            move |submenu, _, _| {
                let mut submenu = submenu.min_w(px(280.0));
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
            PopupMenuItem::new(crate::t!("commit_menu.worktree_commit").to_string())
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
    if caps.show_cherry_pick {
        menu = menu.item(menu_action(
            crate::t!("commit_menu.cherry_pick").to_string(),
            IconName::GitFork,
            &target,
            CommitHistoryAction::CherryPick,
            disabled,
        ));
    }
    if let Some(checked_out) = facts.checked_out.as_deref() {
        let target_hex = githunk_git_core::oid_hex(&oid);
        menu = menu.item(menu_action(
            crate::t!("commit_menu.rebase_onto_commit", current = checked_out).to_string(),
            IconName::GitBranch,
            &target,
            CommitHistoryAction::RebaseOnto(target_hex),
            disabled || facts.mid_rebase,
        ));
    }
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
    );
    if caps.show_edit_message {
        menu = menu.item(edit_message_action(&target, disabled));
    }
    if caps.show_revert {
        menu = menu.item(menu_action(
            crate::t!("commit_menu.revert").to_string(),
            IconName::Undo2,
            &target,
            CommitHistoryAction::Revert,
            disabled,
        ));
    }
    if caps.show_drop_and_move {
        let rebase_target = target.clone();
        menu = menu
            .separator()
            .item(
                PopupMenuItem::new(crate::t!("rebase.menu_action").to_string())
                    .icon(Icon::new(IconName::GitBranch))
                    .disabled(disabled || facts.mid_rebase)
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
            )
            .item(menu_action(
                crate::t!("commit_menu.drop_commit").to_string(),
                IconName::Trash,
                &target,
                CommitHistoryAction::DropCommit,
                disabled,
            ))
            .item(menu_action(
                crate::t!("commit_menu.move_down").to_string(),
                IconName::ArrowDown,
                &target,
                CommitHistoryAction::MoveDown,
                disabled,
            ))
            .item({
                let bisect_target = target.clone();
                PopupMenuItem::new(crate::t!("bisect.menu_start_good").to_string())
                    .icon(Icon::new(IconName::Search))
                    .disabled(disabled || facts.mid_rebase)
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
    menu = menu.separator();

    // Branch-scoped actions only appear for branches actually on this commit.
    menu = branch_section(menu, &target, &facts, &caps, custom_disabled, window, cx);

    let commit_tags: Vec<String> = commit
        .as_ref()
        .map(|c| {
            c.refs
                .iter()
                .filter_map(|reference| reference.strip_prefix("tag: ").map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();

    // Copying and patch extraction follow the branch actions, again flat, the
    // way GitKraken lists them.
    if let Some(commit) = commit {
        menu = menu.separator();
        menu = (target.host.append_commit_context_menu)(&target.tab, commit, menu, cx);
    }
    menu = menu.separator();

    // Solo narrows the graph to the focused/commit branches and their directly
    // linked local/remote counterparts without listing unrelated branches.
    menu = solo_submenu(menu, &target, &facts, custom_disabled, window, cx);
    menu = hide_menu_entry(menu, &target, &facts, custom_disabled, window, cx);

    menu = menu
        .separator()
        .item(name_dialog_action(
            crate::t!("commit_menu.create_tag").to_string(),
            IconName::TagPlus,
            &target,
            NameDialogKind::Tag,
            disabled,
        ))
        .item(name_dialog_action(
            crate::t!("commit_menu.create_annotated_tag").to_string(),
            IconName::Tag,
            &target,
            NameDialogKind::AnnotatedTag,
            disabled,
        ));

    if !commit_tags.is_empty() {
        let remotes = facts.remotes.clone();
        menu = branch_picker(
            menu,
            IconName::Trash,
            crate::t!("commit_menu.delete_tag").to_string(),
            |tag| crate::t!("commit_menu.delete_tag_named", name = tag).to_string(),
            commit_tags.clone(),
            String::new(),
            custom_disabled,
            window,
            cx,
            {
                let target = target.clone();
                move |tag, window, cx| {
                    confirm_delete_local_tag(
                        target.tab.clone(),
                        target.host.clone(),
                        target.scope.clone(),
                        tag,
                        window,
                        cx,
                    );
                }
            },
        );
        if !remotes.is_empty() {
            let remote_pairs: Vec<(String, String)> = commit_tags
                .iter()
                .flat_map(|tag| {
                    remotes
                        .iter()
                        .map(move |remote| (remote.clone(), tag.clone()))
                })
                .collect();
            if remote_pairs.len() == 1 {
                let (remote, tag) = remote_pairs[0].clone();
                let target_remote = target.clone();
                let target_both = target.clone();
                let remote_for_both = remote.clone();
                let tag_for_both = tag.clone();
                menu = menu
                    .item(
                        PopupMenuItem::new(
                            crate::t!(
                                "commit_menu.delete_remote_tag_named",
                                name = &tag,
                                remote = &remote
                            )
                            .to_string(),
                        )
                        .icon(Icon::new(IconName::CloudOff))
                        .disabled(custom_disabled)
                        .on_click(move |_, window, cx| {
                            confirm_delete_remote_tag(
                                target_remote.tab.clone(),
                                target_remote.host.clone(),
                                target_remote.scope.clone(),
                                remote.clone(),
                                tag.clone(),
                                window,
                                cx,
                            );
                        }),
                    )
                    .item(
                        PopupMenuItem::new(
                            crate::t!(
                                "commit_menu.delete_tag_everywhere_named",
                                name = &tag_for_both,
                                remote = &remote_for_both
                            )
                            .to_string(),
                        )
                        .icon(Icon::new(IconName::TriangleAlert))
                        .disabled(custom_disabled)
                        .on_click(move |_, window, cx| {
                            confirm_delete_tag_everywhere(
                                target_both.tab.clone(),
                                target_both.host.clone(),
                                target_both.scope.clone(),
                                remote_for_both.clone(),
                                tag_for_both.clone(),
                                window,
                                cx,
                            );
                        }),
                    );
            } else {
                let pairs_remote = remote_pairs.clone();
                let target_remote = target.clone();
                menu = menu.submenu_with_icon(
                    Some(Icon::new(IconName::CloudOff)),
                    crate::t!("commit_menu.delete_remote_tag").to_string(),
                    window,
                    cx,
                    move |submenu, _, _| {
                        let mut submenu = submenu.min_w(px(260.0));
                        for (remote, tag) in &pairs_remote {
                            let target = target_remote.clone();
                            let remote = remote.clone();
                            let tag = tag.clone();
                            submenu = submenu.item(
                                PopupMenuItem::new(
                                    crate::t!(
                                        "commit_menu.delete_remote_tag_named",
                                        name = &tag,
                                        remote = &remote
                                    )
                                    .to_string(),
                                )
                                .disabled(custom_disabled)
                                .on_click(move |_, window, cx| {
                                    confirm_delete_remote_tag(
                                        target.tab.clone(),
                                        target.host.clone(),
                                        target.scope.clone(),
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
                let target_both = target.clone();
                menu = menu.submenu_with_icon(
                    Some(Icon::new(IconName::TriangleAlert)),
                    crate::t!("commit_menu.delete_tag_everywhere").to_string(),
                    window,
                    cx,
                    move |submenu, _, _| {
                        let mut submenu = submenu.min_w(px(260.0));
                        for (remote, tag) in &remote_pairs {
                            let target = target_both.clone();
                            let remote = remote.clone();
                            let tag = tag.clone();
                            submenu = submenu.item(
                                PopupMenuItem::new(
                                    crate::t!(
                                        "commit_menu.delete_tag_everywhere_named",
                                        name = &tag,
                                        remote = &remote
                                    )
                                    .to_string(),
                                )
                                .disabled(custom_disabled)
                                .on_click(move |_, window, cx| {
                                    confirm_delete_tag_everywhere(
                                        target.tab.clone(),
                                        target.host.clone(),
                                        target.scope.clone(),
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
    }

    if !custom_commands.is_empty() {
        menu = menu
            .separator()
            .label(crate::t!("custom_command.section").to_string());
        for command in custom_commands {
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
        }
    }
    menu
}

/// Branch-scoped actions: patch, rename, delete local, delete remote, delete
/// both. Kept together because they all name a branch instead of the commit.
fn branch_section(
    mut menu: PopupMenu,
    target: &CommitMenuTarget,
    facts: &CommitMenuFacts,
    caps: &CommitRowMenuCapabilities,
    custom_disabled: bool,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let patch = cx.read_from_clipboard().and_then(|item| item.text());
    menu = menu.item(match patch {
        Some(patch) if !patch.trim().is_empty() => menu_branch_action(
            crate::t!("commit_menu.apply_patch").to_string(),
            IconName::FileDiff,
            target,
            CommitHistoryAction::ApplyPatch(patch.into_bytes()),
            custom_disabled,
        ),
        _ => PopupMenuItem::new(crate::t!("commit_menu.apply_patch").to_string())
            .icon(Icon::new(IconName::FileDiff))
            .disabled(true),
    });

    if caps.show_rename_branch {
        menu = branch_picker(
            menu,
            IconName::GitBranch,
            crate::t!("commit_menu.rename_branch").to_string(),
            |branch| crate::t!("commit_menu.rename_named", name = branch).to_string(),
            facts.branches.clone(),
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

    if caps.show_delete_local_branch {
        menu = branch_picker(
            menu,
            IconName::GitBranchMinus,
            crate::t!("commit_menu.delete_branch").to_string(),
            |branch| crate::t!("commit_menu.delete_branch_named", name = branch).to_string(),
            facts.branches.clone(),
            delete_branch_reason(facts),
            custom_disabled,
            window,
            cx,
            {
                let target = target.clone();
                move |branch, window, cx| confirm_delete_branch(&target, branch, window, cx)
            },
        );
    }

    if caps.show_delete_remote_branch {
        menu = branch_picker(
            menu,
            IconName::CloudOff,
            crate::t!("commit_menu.delete_remote_branch").to_string(),
            |name| crate::t!("commit_menu.delete_branch_named", name = name).to_string(),
            facts.remote_branches.clone(),
            crate::t!("commit_menu.delete_remote_branch_unavailable").to_string(),
            custom_disabled,
            window,
            cx,
            {
                let target = target.clone();
                move |name, window, cx| {
                    let (remote, branch) = split_remote(&name);
                    confirm_delete_remote_branch(&target, remote, branch, window, cx)
                }
            },
        );
    }

    if caps.show_delete_both_branches {
        let both_facts = facts.clone();
        let both = facts
            .branches
            .iter()
            .filter(|branch| both_facts.tracking_of(branch).is_some())
            .cloned()
            .collect::<Vec<_>>();
        let label_facts = both_facts.clone();
        menu = branch_picker(
            menu,
            IconName::Trash,
            crate::t!("commit_menu.delete_both").to_string(),
            move |branch| {
                let tracking = label_facts.tracking_of(branch).unwrap_or_default();
                crate::t!(
                    "commit_menu.delete_both_named",
                    name = branch,
                    remote = tracking
                )
                .to_string()
            },
            both,
            crate::t!("commit_menu.delete_both_unavailable").to_string(),
            custom_disabled,
            window,
            cx,
            {
                let target = target.clone();
                let facts = facts.clone();
                move |branch, window, cx| {
                    let Some(tracking) = facts.tracking_of(&branch) else {
                        return;
                    };
                    let (remote, _) = split_remote(&tracking);
                    confirm_delete_both(&target, remote, branch, window, cx);
                }
            },
        );
    }

    menu
}

fn delete_branch_reason(facts: &CommitMenuFacts) -> String {
    if facts.branches.is_empty() && facts.tip_of_current() {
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
        // Plain intermediate commit (no branches, 1 parent)
        let plain = CommitRowMenuCapabilities::from_context(&CommitMenuFacts::default(), 1);
        assert!(!plain.show_remote_sync);
        assert!(plain.show_checkout_submenu);
        assert!(!plain.show_worktree_submenu);
        assert!(plain.show_cherry_pick);
        assert!(plain.show_edit_message);
        assert!(plain.show_revert);
        assert!(plain.show_drop_and_move);
        assert!(!plain.show_rename_branch);
        assert!(!plain.show_delete_local_branch);
        assert!(!plain.show_delete_remote_branch);
        assert!(!plain.show_delete_both_branches);

        // Current HEAD tip commit
        let head_facts = CommitMenuFacts {
            current_branch: Some("main".to_owned()),
            ..Default::default()
        };
        let head = CommitRowMenuCapabilities::from_context(&head_facts, 1);
        assert!(head.show_remote_sync);
        assert!(head.show_drop_and_move);
        assert!(head.show_delete_local_branch);

        // Local branch tip with matching remote tracking branch
        let branch_facts = CommitMenuFacts {
            branches: vec!["feat/x".to_owned()],
            remote_branches: vec!["origin/feat/x".to_owned()],
            remote: Some("origin".to_owned()),
            ..Default::default()
        };
        let branch = CommitRowMenuCapabilities::from_context(&branch_facts, 1);
        assert!(!branch.show_remote_sync);
        assert!(branch.show_checkout_submenu);
        assert!(branch.show_worktree_submenu);
        assert!(branch.show_rename_branch);
        assert!(branch.show_delete_local_branch);
        assert!(branch.show_delete_remote_branch);
        assert!(branch.show_delete_both_branches);

        // Merge commit (2 parents)
        let merge = CommitRowMenuCapabilities::from_context(&CommitMenuFacts::default(), 2);
        assert!(!merge.show_cherry_pick);
        assert!(!merge.show_edit_message);
        assert!(!merge.show_revert);
        assert!(!merge.show_drop_and_move);

        // Root commit (0 parents)
        let root = CommitRowMenuCapabilities::from_context(&CommitMenuFacts::default(), 0);
        assert!(!root.show_drop_and_move);
        assert!(root.show_cherry_pick);
    }
}

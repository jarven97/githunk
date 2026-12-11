mod dialogs;
mod facts;
mod visibility;

use std::path::PathBuf;

use git_core::{HistoryVisibility, ResetMode, VisibilityTarget};
use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariant};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::prelude::*;
use gpui_kit::{Entity, Focusable, Window, div, px, rems};

use crate::{CommitHistoryAction, GitHunk, state::RepoTab};

use dialogs::*;
pub(crate) use facts::CommitMenuScope;
use facts::*;
use visibility::*;

fn can_use_action(
    app: &GitHunk,
    tab: &Entity<RepoTab>,
    scope: &CommitMenuScope,
    oid: [u8; 20],
    cx: &gpui_kit::App,
) -> bool {
    scope.is_active(app, cx)
        && tab.read(cx).busy.is_none()
        && app.commit_action_is_current(scope.tab_id, &scope.worktree, oid, cx)
}

fn run_action(
    target: &CommitMenuTarget,
    action: CommitHistoryAction,
    cx: &mut gpui_kit::App,
) -> bool {
    target.app.update(cx, |app, cx| {
        can_use_action(app, &target.tab, &target.scope, target.oid, cx)
            && app.run_commit_operation(target.tab.clone(), target.oid, action, cx)
    })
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
            let ready = {
                let app = target.app.read(cx);
                target.scope.is_active(app, cx) && target.tab.read(cx).busy.is_none()
            };
            if ready {
                target.app.update(cx, |app, cx| {
                    app.run_commit_operation(target.tab.clone(), target.oid, action.clone(), cx);
                });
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
    on_pick: impl Fn(String, &mut Window, &mut gpui_kit::App) + Clone + 'static,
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

#[allow(clippy::too_many_arguments)]
pub(super) fn build(
    menu: PopupMenu,
    app: Entity<GitHunk>,
    tab: Entity<RepoTab>,
    scope: CommitMenuScope,
    oid: Option<[u8; 20]>,
    focused_branch: Option<String>,
    fallback_owner_oid: Option<[u8; 20]>,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let Some(oid) = oid else {
        return menu.min_w(px(240.0)).max_h(px(460.0)).scrollable(true);
    };
    let target = CommitMenuTarget {
        app,
        tab,
        scope,
        oid,
    };
    let facts = facts(&target, focused_branch, fallback_owner_oid, cx);
    let current = target.app.update(cx, |app, cx| {
        app.commit_action_is_current(
            target.scope.tab_id,
            target.scope.worktree.as_path(),
            target.oid,
            cx,
        )
    });
    let (disabled, custom_commands, custom_disabled) = {
        let app_read = target.app.read(cx);
        let disabled =
            target.tab.read(cx).busy.is_some() || !target.scope.is_active(app_read, cx) || !current;
        let custom_commands = app_read.custom_menu_commands();
        let custom_disabled =
            target.tab.read(cx).busy.is_some() || !target.scope.is_active(app_read, cx);
        (disabled, custom_commands, custom_disabled)
    };
    // The menu carries every branch action, so it follows the window height and
    // scrolls only when the window itself is short.
    let max_height = (window.viewport_size().height - px(120.0)).max(px(240.0));
    let mut menu = menu.min_w(px(300.0)).max_h(max_height).scrollable(true);

    // A stopped rebase has to be escapable from here, and GitKraken keeps it out
    // of the regular order, so it leads the menu and never leaves a stray rule
    // at the top.
    if facts.mid_rebase {
        let abort_target = target.clone();
        menu = menu
            .item(
                PopupMenuItem::new(crate::t!("commit_menu.abort_rebase").to_string())
                    .icon(Icon::new(IconName::TriangleAlert))
                    .on_click(move |_, _, cx| {
                        let target = abort_target.clone();
                        target
                            .app
                            .update(cx, |app, cx| app.abort_rebase(&target.tab, cx));
                    }),
            )
            .separator();
    }

    // Remote sync acts on the checked out branch, never on the commit alone.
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
    menu = menu.item(match upstream {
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
    });

    // Checkout: every branch this commit labels, then the detached head.
    let checkout_branches = facts.branches.clone();
    let checkout_target = target.clone();
    menu = menu.separator().submenu_with_icon(
        Some(Icon::new(IconName::GitCommitVertical)),
        crate::t!("commit_menu.checkout").to_string(),
        window,
        cx,
        move |submenu, _, _| {
            let mut submenu = submenu.min_w(px(280.0));
            for branch in &checkout_branches {
                let label = crate::t!("commit_menu.checkout_named", name = branch).to_string();
                let action = CommitHistoryAction::CheckoutBranch(branch.clone());
                submenu = submenu.item(menu_action(
                    label,
                    IconName::GitBranch,
                    &checkout_target,
                    action,
                    disabled,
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

    // A worktree starts at a commit or at one of its branches.
    let worktree_target = target.clone();
    let worktree_branches = facts.branches.clone();
    let worktree_start = git_core::oid_hex(&oid);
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

    menu = menu
        .separator()
        .item(name_dialog_action(
            crate::t!("commit_menu.create_branch").to_string(),
            IconName::GitBranch,
            &target,
            NameDialogKind::Branch,
            disabled,
        ))
        .item(menu_action(
            crate::t!("commit_menu.cherry_pick").to_string(),
            IconName::GitFork,
            &target,
            CommitHistoryAction::CherryPick,
            disabled,
        ));
    let reset_target = target.clone();
    // GitKraken names the branch the reset moves, so the row cannot be mistaken
    // for one that rewrites the commit itself.
    let reset_label = match facts.checked_out.as_deref() {
        Some(branch) => crate::t!("commit_menu.reset_named", name = branch).to_string(),
        None => crate::t!("commit_menu.reset").to_string(),
    };
    menu = menu
        .submenu_with_icon(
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
        .item(edit_message_action(&target, disabled))
        .item(menu_action(
            crate::t!("commit_menu.revert").to_string(),
            IconName::Undo2,
            &target,
            CommitHistoryAction::Revert,
            disabled,
        ))
        .separator()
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
        .separator();

    // Branch-scoped actions stay flat, in the order GitKraken shows them: the
    // patch first, then rename, then the three deletes.
    menu = branch_section(menu, &target, &facts, custom_disabled, window, cx);

    // Copying and patch extraction follow the branch actions, again flat, the
    // way GitKraken lists them.
    let commit = target.tab.read(cx).history().and_then(|history| {
        history
            .commits
            .iter()
            .find(|commit| commit.oid == target.oid)
            .cloned()
    });
    if let Some(commit) = commit {
        menu = menu.separator();
        menu = target.app.update(cx, |app, cx| {
            app.commit_context_menu(&target.tab, commit, menu, cx)
        });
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

    if !custom_commands.is_empty() {
        menu = menu
            .separator()
            .label(crate::t!("custom_command.section").to_string());
        for command in custom_commands {
            let label = command.name.clone();
            let app = target.app.clone();
            let tab = target.tab.clone();
            menu = menu.item(
                PopupMenuItem::new(label)
                    .icon(Icon::new(IconName::Terminal))
                    .disabled(custom_disabled)
                    .on_click(move |_, _, cx| {
                        app.update(cx, |app, cx| {
                            app.run_custom_command(tab.clone(), command.clone(), oid, cx);
                        });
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
            let app = target.app.clone();
            app.update(cx, |app, cx| {
                if can_use_action(app, &target.tab, &target.scope, target.oid, cx) {
                    open_message_dialog(&target, window, cx);
                }
            });
        })
}

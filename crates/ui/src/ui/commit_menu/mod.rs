mod branch_section;
use branch_section::*;
#[cfg(test)]
mod tests;

mod dialogs;
mod facts;
mod ref_menus;
mod sections;
mod visibility;

use std::path::{Path, PathBuf};
use std::rc::Rc;

use githunk_core::{HistoryVisibility, ResetMode, VisibilityTarget};
use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariant};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, Focusable, Window, div, rems};

use crate::{CommitHistoryAction, state::RepoTab};

pub(crate) use dialogs::confirm_danger_dialog;
use dialogs::*;
pub use dialogs::{
    confirm_delete_remote_tag, confirm_delete_tag_everywhere, open_worktree_dialog_for_tab,
};
use facts::*;
pub use facts::{CommitMenuHost, CommitMenuScope};
pub use ref_menus::{RefMenuTarget, build_ref_menu};
pub(crate) use sections::build;
use visibility::*;

fn is_action_available(target: &CommitMenuTarget, cx: &mut App) -> bool {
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
    is_action_available(target, cx)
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

/// Runs a push action (branch, HEAD, or tag) even while another distinct push
/// is in flight, guarding only against duplicate pushes of the same target.
fn menu_push_action(
    label: String,
    icon: IconName,
    target: &CommitMenuTarget,
    action: CommitHistoryAction,
    push_key: String,
    disabled: bool,
) -> PopupMenuItem {
    let target = target.clone();
    PopupMenuItem::new(label)
        .icon(Icon::new(icon))
        .disabled(disabled)
        .on_click(move |_, _, cx| {
            let ready = target.scope.is_active(&target.host, cx)
                && target.tab.read(cx).can_push_target(&push_key);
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
    branch_picker_with_disabled(
        menu,
        icon,
        submenu_label,
        item_label,
        choices,
        empty_label,
        move |_| disabled,
        window,
        cx,
        on_pick,
    )
}

#[allow(clippy::too_many_arguments)]
fn branch_picker_with_disabled(
    menu: PopupMenu,
    icon: IconName,
    submenu_label: String,
    item_label: impl Fn(&str) -> String + Clone + 'static,
    choices: Vec<String>,
    empty_label: String,
    is_disabled: impl Fn(&str) -> bool + Clone + 'static,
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
            let disabled = is_disabled(&choice);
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
                    let disabled = is_disabled(choice);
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

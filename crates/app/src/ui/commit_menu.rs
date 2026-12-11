use std::path::PathBuf;

use git_core::ResetMode;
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

#[derive(Clone)]
pub(super) struct CommitMenuScope {
    tab_id: u64,
    worktree: PathBuf,
}

impl CommitMenuScope {
    pub(super) fn new(tab: &RepoTab) -> Self {
        Self {
            tab_id: tab.id,
            worktree: tab.active_worktree.clone(),
        }
    }

    fn is_active(&self, app: &GitHunk, cx: &gpui_kit::App) -> bool {
        app.active_tab().is_some_and(|tab| {
            let tab = tab.read(cx);
            tab.id == self.tab_id && tab.active_worktree == self.worktree
        })
    }
}

#[derive(Clone)]
struct CommitMenuTarget {
    app: Entity<GitHunk>,
    tab: Entity<RepoTab>,
    scope: CommitMenuScope,
    oid: [u8; 20],
}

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

#[allow(clippy::too_many_arguments)]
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

#[allow(clippy::too_many_arguments)]
fn input_menu_action(
    label: String,
    icon: IconName,
    target: &CommitMenuTarget,
    annotated: bool,
    disabled: bool,
) -> PopupMenuItem {
    let target = target.clone();
    PopupMenuItem::new(label)
        .icon(Icon::new(icon))
        .disabled(disabled)
        .on_click(move |_, window, cx| {
            let app = target.app.clone();
            app.update(cx, |app, cx| {
                if can_use_action(app, &target.tab, &target.scope, target.oid, cx) {
                    open_name_dialog(&target, annotated, window, cx);
                }
            });
        })
}

fn reset_menu_item(
    label: String,
    mode: ResetMode,
    target: &CommitMenuTarget,
    disabled: bool,
) -> PopupMenuItem {
    let target = target.clone();
    let hard_reset = mode == ResetMode::Hard;
    PopupMenuItem::new(label)
        .icon(Icon::new(if hard_reset {
            IconName::TriangleAlert
        } else {
            IconName::CornerUpLeft
        }))
        .disabled(disabled)
        .on_click(move |_, window, cx| {
            if hard_reset {
                let app = target.app.clone();
                app.update(cx, |app, cx| {
                    if can_use_action(app, &target.tab, &target.scope, target.oid, cx) {
                        confirm_hard_reset(&target, window, cx);
                    }
                });
            } else {
                run_action(&target, CommitHistoryAction::Reset(mode), cx);
            }
        })
}

pub(super) fn build(
    menu: PopupMenu,
    app: Entity<GitHunk>,
    tab: Entity<RepoTab>,
    scope: CommitMenuScope,
    oid: Option<[u8; 20]>,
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
    let short_oid = git_core::oid_hex(&oid)[..8].to_string();
    let mut menu = menu
        .min_w(px(292.0))
        .max_h(px(460.0))
        .scrollable(true)
        .label(crate::t!("commit_menu.commit", oid = short_oid).to_string())
        .separator()
        .label(crate::t!("commit_menu.branch_actions").to_string())
        .item(menu_action(
            crate::t!("commit_menu.checkout").to_string(),
            IconName::GitCommitVertical,
            &target,
            CommitHistoryAction::Checkout,
            disabled,
        ))
        .item(input_menu_action(
            crate::t!("commit_menu.create_branch").to_string(),
            IconName::GitBranch,
            &target,
            false,
            disabled,
        ));

    let reset_target = target.clone();
    menu = menu
        .separator()
        .item(menu_action(
            crate::t!("commit_menu.cherry_pick").to_string(),
            IconName::GitFork,
            &target,
            CommitHistoryAction::CherryPick,
            disabled,
        ))
        .submenu_with_icon(
            Some(Icon::new(IconName::RotateCcw)),
            crate::t!("commit_menu.reset").to_string(),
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
        .item(menu_action(
            crate::t!("commit_menu.revert").to_string(),
            IconName::Undo2,
            &target,
            CommitHistoryAction::Revert,
            disabled,
        ))
        .separator()
        .item(input_menu_action(
            crate::t!("commit_menu.create_tag").to_string(),
            IconName::TagPlus,
            &target,
            false,
            disabled,
        ))
        .item(input_menu_action(
            crate::t!("commit_menu.create_annotated_tag").to_string(),
            IconName::Tag,
            &target,
            true,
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
    let commit = target.tab.read(cx).history().and_then(|history| {
        history
            .commits
            .iter()
            .find(|commit| commit.oid == target.oid)
            .cloned()
    });
    match commit {
        Some(commit) => target.app.update(cx, |app, cx| {
            app.commit_context_menu(&target.tab, commit, menu, cx)
        }),
        None => menu,
    }
}

fn open_name_dialog(
    target: &CommitMenuTarget,
    annotated: bool,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let target = target.clone();
    let oid = target.oid;
    let title = if annotated {
        crate::t!("commit_menu.create_annotated_tag").to_string()
    } else {
        crate::t!("commit_menu.create_branch").to_string()
    };
    let name_label = if annotated {
        crate::t!("commit_menu.tag_name_label").to_string()
    } else {
        crate::t!("commit_menu.branch_name_label").to_string()
    };
    let name_input = cx.new(|cx| {
        InputState::new(window, cx).placeholder(if annotated {
            crate::t!("commit_menu.tag_name_placeholder").to_string()
        } else {
            crate::t!("commit_menu.branch_name_placeholder").to_string()
        })
    });
    let message_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(crate::t!("commit_menu.tag_message_placeholder").to_string())
    });
    let focus_name = name_input.clone();
    window.defer(cx, move |window, cx| {
        focus_name.read(cx).focus_handle(cx).focus(window, cx);
    });
    let submit_name = name_input.clone();
    let submit_message = message_input.clone();
    let submit = move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut gpui_kit::App| {
        let name = submit_name.read(cx).value().trim().to_string();
        let message = annotated.then(|| submit_message.read(cx).value().trim().to_string());
        if name.is_empty() {
            target.tab.update(cx, |tab, cx| {
                tab.error = Some(if annotated {
                    crate::t!("commit_menu.tag_name_required").to_string()
                } else {
                    crate::t!("commit_menu.branch_name_required").to_string()
                });
                cx.notify();
            });
            return false;
        }
        if message.as_ref().is_some_and(|message| message.is_empty()) {
            target.tab.update(cx, |tab, cx| {
                tab.error = Some(crate::t!("commit_menu.tag_message_required").to_string());
                cx.notify();
            });
            return false;
        }
        run_action(
            &target,
            if annotated {
                CommitHistoryAction::CreateTag { name, message }
            } else {
                CommitHistoryAction::CreateBranch(name)
            },
            cx,
        )
    };
    let colors = cx.theme().colors;
    window.open_dialog(cx, move |dialog, window, _cx| {
        let submit = submit.clone();
        dialog
            .title(title.clone())
            .child(
                div()
                    .w(rems(26.).to_pixels(window.rem_size()))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .text_sm()
                    .text_color(colors.muted_foreground)
                    .child(crate::t!(
                        "commit_menu.from_commit",
                        oid = git_core::oid_hex(&oid)[..8].to_string()
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.foreground)
                            .child(name_label.clone()),
                    )
                    .child(
                        Input::new(&name_input)
                            .id(if annotated {
                                "commit-tag-name-input"
                            } else {
                                "commit-branch-name-input"
                            })
                            .aria_label(name_label.clone())
                            .prefix(Icon::new(if annotated {
                                IconName::Tag
                            } else {
                                IconName::GitBranch
                            }))
                            .cleanable(true)
                            .w_full(),
                    )
                    .when(annotated, |content| {
                        content
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.foreground)
                                    .child(crate::t!("commit_menu.tag_message_label")),
                            )
                            .child(
                                Input::new(&message_input)
                                    .id("commit-tag-message-input")
                                    .aria_label(
                                        crate::t!("commit_menu.tag_message_label").to_string(),
                                    )
                                    .prefix(Icon::new(IconName::MessageSquare))
                                    .cleanable(true)
                                    .w_full(),
                            )
                    }),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        DialogClose::new()
                            .trigger(|button| button.label(crate::t!("common.cancel").to_string())),
                    )
                    .child(
                        DialogAction::new().child(
                            Button::new("commit-menu-create")
                                .label(crate::t!("common.create").to_string()),
                        ),
                    ),
            )
            .on_ok(move |event, window, cx| submit(event, window, cx))
    });
}

fn confirm_hard_reset(target: &CommitMenuTarget, window: &mut Window, cx: &mut gpui_kit::App) {
    let target = target.clone();
    let danger = cx.theme().danger;
    let on_ok_target = target.clone();
    window.open_alert_dialog(cx, move |alert, _, _| {
        alert
            .title(crate::t!("commit_menu.hard_reset_title").to_string())
            .description(crate::t!(
                "commit_menu.hard_reset_description",
                oid = git_core::oid_hex(&target.oid)[..8].to_string()
            ))
            .icon(Icon::new(IconName::TriangleAlert).text_color(danger))
            .confirm()
            .ok_text(crate::t!("commit_menu.hard_reset_confirm").to_string())
            .cancel_text(crate::t!("common.cancel").to_string())
            .ok_variant(ButtonVariant::Danger)
            .on_ok({
                let value = on_ok_target.clone();
                move |_, _, cx| run_action(&value, CommitHistoryAction::Reset(ResetMode::Hard), cx)
            })
    });
}

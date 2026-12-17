use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum NameDialogKind {
    Branch,
    Tag,
    AnnotatedTag,
}

pub(super) fn name_dialog_action(
    label: String,
    icon: IconName,
    target: &CommitMenuTarget,
    kind: NameDialogKind,
    disabled: bool,
) -> PopupMenuItem {
    let target = target.clone();
    PopupMenuItem::new(label)
        .icon(Icon::new(icon))
        .disabled(disabled)
        .on_click(move |_, window, cx| {
            if is_action_available(&target, cx) {
                open_name_dialog(&target, kind, window, cx);
            }
        })
}

pub(super) fn reset_menu_item(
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
                if is_action_available(&target, cx) {
                    confirm_hard_reset(&target, window, cx);
                }
            } else {
                run_action(&target, CommitHistoryAction::Reset(mode), cx);
            }
        })
}

pub(super) fn confirm_delete_branch(
    target: &CommitMenuTarget,
    branch: String,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    // Opening a dialog from the menu item that is being dismissed would place it
    // in the menu's own layer, so it waits for the dismissal to finish.
    let target = target.clone();
    window.defer(cx, move |window, cx| {
        let danger = cx.theme().danger;
        let value = target.clone();
        window.open_alert_dialog(cx, move |alert, _, _| {
            alert
                .title(crate::t!("commit_menu.delete_branch_title", name = &branch).to_string())
                .description(
                    crate::t!("commit_menu.delete_branch_description", name = &branch).to_string(),
                )
                .icon(Icon::new(IconName::TriangleAlert).text_color(danger))
                .confirm()
                .ok_text(crate::t!("commit_menu.delete_branch").to_string())
                .cancel_text(crate::t!("common.cancel").to_string())
                .ok_variant(ButtonVariant::Danger)
                .on_ok({
                    let value = value.clone();
                    let branch = branch.clone();
                    move |_, _, cx| {
                        run_branch_action(
                            &value,
                            CommitHistoryAction::DeleteBranch(branch.clone()),
                            cx,
                        )
                    }
                })
        });
    });
}

pub(super) fn confirm_delete_remote_branch(
    target: &CommitMenuTarget,
    remote: String,
    branch: String,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    // The dialog has to outlive the menu that opened it, so it is created once
    // the menu's dismissal has finished.
    let value = target.clone();
    window.defer(cx, move |window, cx| {
        let danger = cx.theme().danger;
        let full = format!("{remote}/{branch}");
        window.open_alert_dialog(cx, move |alert, _, _| {
            alert
                .title(
                    crate::t!("commit_menu.delete_remote_branch_title", name = &full).to_string(),
                )
                .description(
                    crate::t!(
                        "commit_menu.delete_remote_branch_description",
                        name = &branch,
                        remote = &remote
                    )
                    .to_string(),
                )
                .icon(Icon::new(IconName::TriangleAlert).text_color(danger))
                .confirm()
                .ok_text(crate::t!("commit_menu.delete_branch").to_string())
                .cancel_text(crate::t!("common.cancel").to_string())
                .ok_variant(ButtonVariant::Danger)
                .on_ok({
                    let value = value.clone();
                    let remote = remote.clone();
                    let branch = branch.clone();
                    move |_, _, cx| {
                        run_branch_action(
                            &value,
                            CommitHistoryAction::DeleteRemoteBranch {
                                remote: remote.clone(),
                                branch: branch.clone(),
                            },
                            cx,
                        )
                    }
                })
        });
    });
}

pub(super) fn confirm_delete_both(
    target: &CommitMenuTarget,
    remote: String,
    branch: String,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let value = target.clone();
    window.defer(cx, move |window, cx| {
        let danger = cx.theme().danger;
        let full = format!("{remote}/{branch}");
        window.open_alert_dialog(cx, move |alert, _, _| {
            alert
                .title(crate::t!("commit_menu.delete_both_title", name = &branch).to_string())
                .description(
                    crate::t!(
                        "commit_menu.delete_both_description",
                        name = &branch,
                        remote = &full
                    )
                    .to_string(),
                )
                .icon(Icon::new(IconName::TriangleAlert).text_color(danger))
                .confirm()
                .ok_text(crate::t!("commit_menu.delete_both").to_string())
                .cancel_text(crate::t!("common.cancel").to_string())
                .ok_variant(ButtonVariant::Danger)
                .on_ok({
                    let value = value.clone();
                    let remote = remote.clone();
                    let branch = branch.clone();
                    move |_, _, cx| {
                        run_branch_action(
                            &value,
                            CommitHistoryAction::DeleteBranchEverywhere {
                                remote: remote.clone(),
                                branch: branch.clone(),
                            },
                            cx,
                        )
                    }
                })
        });
    });
}

/// A branch action is valid without the commit being on screen, so it checks
/// only that the tab is still the one being viewed and is not mid-operation.
pub(super) fn run_branch_action(
    target: &CommitMenuTarget,
    action: CommitHistoryAction,
    cx: &mut App,
) -> bool {
    let ready = target.scope.is_active(&target.host, cx) && target.tab.read(cx).busy.is_none();
    ready && (target.host.run_commit_operation)(target.tab.clone(), target.oid, action, cx)
}

pub fn confirm_delete_local_tag(
    tab: Entity<RepoTab>,
    host: CommitMenuHost,
    scope: CommitMenuScope,
    tag: String,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    window.defer(cx, move |window, cx| {
        let danger = cx.theme().danger;
        window.open_alert_dialog(cx, move |alert, _, _| {
            alert
                .title(crate::t!("sidebar_menu.delete_tag_title").to_string())
                .description(
                    crate::t!("sidebar_menu.delete_tag_description", name = &tag).to_string(),
                )
                .icon(Icon::new(IconName::TriangleAlert).text_color(danger))
                .confirm()
                .ok_text(crate::t!("sidebar_menu.delete_tag").to_string())
                .cancel_text(crate::t!("common.cancel").to_string())
                .ok_variant(ButtonVariant::Danger)
                .on_ok({
                    let tab = tab.clone();
                    let host = host.clone();
                    let scope = scope.clone();
                    let tag = tag.clone();
                    move |_, _, cx| {
                        let ready = scope.is_active(&host, cx) && tab.read(cx).busy.is_none();
                        if ready {
                            (host.delete_tag)(tab.clone(), tag.clone(), cx);
                        }
                        true
                    }
                })
        });
    });
}

pub fn confirm_delete_remote_tag(
    tab: Entity<RepoTab>,
    host: CommitMenuHost,
    scope: CommitMenuScope,
    remote: String,
    tag: String,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    window.defer(cx, move |window, cx| {
        let danger = cx.theme().danger;
        window.open_alert_dialog(cx, move |alert, _, _| {
            alert
                .title(crate::t!("commit_menu.delete_remote_tag_title", name = &tag).to_string())
                .description(
                    crate::t!(
                        "commit_menu.delete_remote_tag_description",
                        name = &tag,
                        remote = &remote
                    )
                    .to_string(),
                )
                .icon(Icon::new(IconName::TriangleAlert).text_color(danger))
                .confirm()
                .ok_text(crate::t!("commit_menu.delete_remote_tag").to_string())
                .cancel_text(crate::t!("common.cancel").to_string())
                .ok_variant(ButtonVariant::Danger)
                .on_ok({
                    let tab = tab.clone();
                    let host = host.clone();
                    let scope = scope.clone();
                    let remote = remote.clone();
                    let tag = tag.clone();
                    move |_, _, cx| {
                        let ready = scope.is_active(&host, cx) && tab.read(cx).busy.is_none();
                        if ready {
                            (host.delete_remote_tag)(tab.clone(), remote.clone(), tag.clone(), cx);
                        }
                        true
                    }
                })
        });
    });
}

pub fn confirm_delete_tag_everywhere(
    tab: Entity<RepoTab>,
    host: CommitMenuHost,
    scope: CommitMenuScope,
    remote: String,
    tag: String,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    window.defer(cx, move |window, cx| {
        let danger = cx.theme().danger;
        window.open_alert_dialog(cx, move |alert, _, _| {
            alert
                .title(
                    crate::t!("commit_menu.delete_tag_everywhere_title", name = &tag).to_string(),
                )
                .description(
                    crate::t!(
                        "commit_menu.delete_tag_everywhere_description",
                        name = &tag,
                        remote = &remote
                    )
                    .to_string(),
                )
                .icon(Icon::new(IconName::TriangleAlert).text_color(danger))
                .confirm()
                .ok_text(crate::t!("commit_menu.delete_tag_everywhere").to_string())
                .cancel_text(crate::t!("common.cancel").to_string())
                .ok_variant(ButtonVariant::Danger)
                .on_ok({
                    let tab = tab.clone();
                    let host = host.clone();
                    let scope = scope.clone();
                    let remote = remote.clone();
                    let tag = tag.clone();
                    move |_, _, cx| {
                        let ready = scope.is_active(&host, cx) && tab.read(cx).busy.is_none();
                        if ready {
                            (host.delete_tag_everywhere)(
                                tab.clone(),
                                remote.clone(),
                                tag.clone(),
                                cx,
                            );
                        }
                        true
                    }
                })
        });
    });
}

pub(super) fn open_name_dialog(
    target: &CommitMenuTarget,
    kind: NameDialogKind,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let target = target.clone();
    let oid = target.oid;
    let annotated = kind == NameDialogKind::AnnotatedTag;
    let title = match kind {
        NameDialogKind::Branch => crate::t!("commit_menu.create_branch"),
        NameDialogKind::Tag => crate::t!("commit_menu.create_tag"),
        NameDialogKind::AnnotatedTag => crate::t!("commit_menu.create_annotated_tag"),
    }
    .to_string();
    let name_label = if kind == NameDialogKind::Branch {
        crate::t!("commit_menu.branch_name_label").to_string()
    } else {
        crate::t!("commit_menu.tag_name_label").to_string()
    };
    let placeholder = if kind == NameDialogKind::Branch {
        crate::t!("commit_menu.branch_name_placeholder").to_string()
    } else {
        crate::t!("commit_menu.tag_name_placeholder").to_string()
    };
    let name_input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    let message_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(crate::t!("commit_menu.tag_message_placeholder").to_string())
    });
    let validation_error = cx.new(|_| Option::<String>::None);
    let focus_name = name_input.clone();
    window.defer(cx, move |window, cx| {
        focus_name.read(cx).focus_handle(cx).focus(window, cx);
    });
    let submit_name = name_input.clone();
    let submit_message = message_input.clone();
    let submit_error = validation_error.clone();
    let submit = move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut gpui_kit::App| {
        let name = submit_name.read(cx).value().trim().to_string();
        let message = annotated.then(|| submit_message.read(cx).value().trim().to_string());
        if name.is_empty() {
            let msg = match kind {
                NameDialogKind::Branch => crate::t!("commit_menu.branch_name_required").to_string(),
                _ => crate::t!("commit_menu.tag_name_required").to_string(),
            };
            submit_error.update(cx, |error, cx| {
                *error = Some(msg);
                cx.notify();
            });
            return false;
        }
        if message.as_ref().is_some_and(|message| message.is_empty()) {
            submit_error.update(cx, |error, cx| {
                *error = Some(crate::t!("commit_menu.tag_message_required").to_string());
                cx.notify();
            });
            return false;
        }
        submit_error.update(cx, |error, cx| {
            *error = None;
            cx.notify();
        });
        let action = match kind {
            NameDialogKind::Branch => CommitHistoryAction::CreateBranch(name),
            NameDialogKind::Tag => CommitHistoryAction::CreateTag {
                name,
                message: None,
            },
            NameDialogKind::AnnotatedTag => CommitHistoryAction::CreateTag { name, message },
        };
        run_action(&target, action, cx)
    };
    let colors = cx.theme().colors;
    window.open_dialog(cx, move |dialog, window, cx| {
        let submit = submit.clone();
        let error_message = validation_error.read(cx).clone();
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
                        oid = githunk_git_types::oid_hex(&oid)[..8].to_string()
                    ))
                    .child(
                        div()
                            .text_color(colors.foreground)
                            .child(name_label.clone()),
                    )
                    .child(
                        Input::new(&name_input)
                            .id(if kind == NameDialogKind::Branch {
                                "commit-branch-name-input"
                            } else {
                                "commit-tag-name-input"
                            })
                            .aria_label(name_label.clone())
                            .prefix(Icon::new(if kind == NameDialogKind::Branch {
                                IconName::GitBranch
                            } else {
                                IconName::Tag
                            }))
                            .cleanable(true)
                            .w_full(),
                    )
                    .when(annotated, |content| {
                        content
                            .child(
                                div()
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
                    })
                    .when_some(error_message, |content, msg| {
                        content.child(div().text_xs().text_color(colors.danger).child(msg))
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

/// Single-input dialog used for renaming a branch and rewriting a message.
#[allow(clippy::too_many_arguments)]
pub(super) fn open_text_dialog(
    target: &CommitMenuTarget,
    title: String,
    description: String,
    label: String,
    placeholder: String,
    initial: String,
    confirm: String,
    icon: IconName,
    branch_scoped: bool,
    action: impl Fn(String) -> CommitHistoryAction + Clone + 'static,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let target = target.clone();
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    if !initial.is_empty() {
        input.update(cx, |input, cx| input.set_value(initial, window, cx));
        let select = input.clone();
        window.defer(cx, move |window, cx| {
            select.update(cx, |input, cx| input.select_all(window, cx));
        });
    }
    let validation_error = cx.new(|_| Option::<String>::None);
    let focus_input = input.clone();
    window.defer(cx, move |window, cx| {
        focus_input.read(cx).focus_handle(cx).focus(window, cx);
    });
    let submit_input = input.clone();
    let submit_error = validation_error.clone();
    let required = crate::t!("commit_menu.text_required").to_string();
    let submit = move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut gpui_kit::App| {
        let value = submit_input.read(cx).value().trim().to_string();
        if value.is_empty() {
            submit_error.update(cx, |error, cx| {
                *error = Some(required.clone());
                cx.notify();
            });
            return false;
        }
        submit_error.update(cx, |error, cx| {
            *error = None;
            cx.notify();
        });
        if branch_scoped {
            run_branch_action(&target, action(value), cx)
        } else {
            run_action(&target, action(value), cx)
        }
    };
    let colors = cx.theme().colors;
    window.open_dialog(cx, move |dialog, window, cx| {
        let submit = submit.clone();
        let error_message = validation_error.read(cx).clone();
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
                    .child(description.clone())
                    .child(div().text_color(colors.foreground).child(label.clone()))
                    .child(
                        Input::new(&input)
                            .id("commit-text-input")
                            .aria_label(label.clone())
                            .prefix(Icon::new(icon))
                            .cleanable(true)
                            .w_full(),
                    )
                    .when_some(error_message, |content, msg| {
                        content.child(div().text_xs().text_color(colors.danger).child(msg))
                    }),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        DialogClose::new()
                            .trigger(|button| button.label(crate::t!("common.cancel").to_string())),
                    )
                    .child(
                        DialogAction::new()
                            .child(Button::new("commit-text-confirm").label(confirm.clone())),
                    ),
            )
            .on_ok(move |event, window, cx| submit(event, window, cx))
    });
}

pub(super) fn open_rename_dialog(
    target: &CommitMenuTarget,
    branch: String,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let from = branch.clone();
    open_text_dialog(
        target,
        crate::t!("commit_menu.rename_branch_title", name = &branch).to_string(),
        crate::t!("commit_menu.rename_branch_description").to_string(),
        crate::t!("commit_menu.rename_branch_label").to_string(),
        crate::t!("commit_menu.branch_name_placeholder").to_string(),
        branch,
        crate::t!("commit_menu.rename_branch").to_string(),
        IconName::GitBranch,
        true,
        move |to| CommitHistoryAction::RenameBranch {
            from: from.clone(),
            to,
        },
        window,
        cx,
    );
}

pub(super) fn open_annotate_tag_dialog(
    target: &CommitMenuTarget,
    tag: String,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let target = target.clone();
    let title = crate::t!("commit_menu.annotate_tag_title", name = &tag).to_string();
    let description = crate::t!("commit_menu.annotate_tag_description").to_string();
    let label = crate::t!("commit_menu.tag_message_label").to_string();
    let placeholder = crate::t!("commit_menu.tag_message_placeholder").to_string();
    let confirm = crate::t!("commit_menu.annotate_tag", name = &tag).to_string();
    let required = crate::t!("commit_menu.tag_message_required").to_string();
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    let validation_error = cx.new(|_| Option::<String>::None);
    let focus_input = input.clone();
    window.defer(cx, move |window, cx| {
        focus_input.read(cx).focus_handle(cx).focus(window, cx);
    });
    let submit_input = input.clone();
    let submit_error = validation_error.clone();
    let submit = move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut gpui_kit::App| {
        let message = submit_input.read(cx).value().trim().to_string();
        if message.is_empty() {
            submit_error.update(cx, |error, cx| {
                *error = Some(required.clone());
                cx.notify();
            });
            return false;
        }
        submit_error.update(cx, |error, cx| {
            *error = None;
            cx.notify();
        });
        run_branch_action(
            &target,
            CommitHistoryAction::AnnotateTag {
                tag: tag.clone(),
                message,
            },
            cx,
        )
    };
    let colors = cx.theme().colors;
    window.open_dialog(cx, move |dialog, window, cx| {
        let submit = submit.clone();
        let error_message = validation_error.read(cx).clone();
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
                    .child(description.clone())
                    .child(div().text_color(colors.foreground).child(label.clone()))
                    .child(
                        Input::new(&input)
                            .id("annotate-tag-message-input")
                            .aria_label(label.clone())
                            .prefix(Icon::new(IconName::Tag))
                            .cleanable(true)
                            .w_full(),
                    )
                    .when_some(error_message, |content, msg| {
                        content.child(div().text_xs().text_color(colors.danger).child(msg))
                    }),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        DialogClose::new()
                            .trigger(|button| button.label(crate::t!("common.cancel").to_string())),
                    )
                    .child(
                        DialogAction::new()
                            .child(Button::new("annotate-tag-confirm").label(confirm.clone())),
                    ),
            )
            .on_ok(move |event, window, cx| submit(event, window, cx))
    });
}

pub(super) fn open_message_dialog(
    target: &CommitMenuTarget,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    open_text_dialog(
        target,
        crate::t!(
            "commit_menu.edit_message_title",
            oid = githunk_git_types::oid_hex(&target.oid)[..8].to_string()
        )
        .to_string(),
        crate::t!("commit_menu.edit_message_description").to_string(),
        crate::t!("commit_menu.commit_message_label").to_string(),
        crate::t!("commit_menu.commit_message_placeholder").to_string(),
        String::new(),
        crate::t!("commit_menu.edit_message").to_string(),
        IconName::MessageSquare,
        false,
        CommitHistoryAction::EditMessage,
        window,
        cx,
    );
}

pub fn open_worktree_dialog_for_tab(
    tab: &Entity<RepoTab>,
    host: &CommitMenuHost,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let (tab_id, worktree, head_oid, start) = {
        let tab = tab.read(cx);
        let head_oid = tab
            .history()
            .and_then(|history| {
                history
                    .head
                    .or_else(|| history.commits.first().map(|c| c.oid))
            })
            .unwrap_or([0u8; 20]);
        let start = tab
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.branch.clone())
            .filter(|branch| !branch.is_empty() && branch != "HEAD")
            .unwrap_or_else(|| "HEAD".to_owned());
        (tab.id, tab.active_worktree.clone(), head_oid, start)
    };
    let target = CommitMenuTarget {
        tab: tab.clone(),
        scope: CommitMenuScope { tab_id, worktree },
        oid: head_oid,
        host: host.clone(),
    };
    open_worktree_dialog(&target, start, window, cx);
}

pub(super) fn open_worktree_dialog(
    target: &CommitMenuTarget,
    start: String,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let target = target.clone();
    let worktree = target.tab.read(cx).active_worktree.clone();
    let name = worktree
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "worktree".to_owned());
    let short = githunk_git_types::oid_hex(&target.oid)[..8].to_string();
    let suggestion = worktree
        .parent()
        .map(|parent| parent.join(format!("{name}-{short}")))
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    let path_input = cx.new(|cx| InputState::new(window, cx).placeholder(suggestion.clone()));
    path_input.update(cx, |input, cx| {
        input.set_value(suggestion.clone(), window, cx)
    });
    let branch_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(crate::t!("commit_menu.worktree_branch_placeholder").to_string())
    });
    let validation_error = cx.new(|_| Option::<String>::None);
    let focus_path = path_input.clone();
    window.defer(cx, move |window, cx| {
        focus_path.read(cx).focus_handle(cx).focus(window, cx);
        let select = focus_path.clone();
        select.update(cx, |input, cx| input.select_all(window, cx));
    });
    let submit_path = path_input.clone();
    let submit_branch = branch_input.clone();
    let submit_error = validation_error.clone();
    let start = start.clone();
    let submit = move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut gpui_kit::App| {
        let path = submit_path.read(cx).value().trim().to_string();
        if path.is_empty() {
            submit_error.update(cx, |error, cx| {
                *error = Some(crate::t!("commit_menu.worktree_path_required").to_string());
                cx.notify();
            });
            return false;
        }
        submit_error.update(cx, |error, cx| {
            *error = None;
            cx.notify();
        });
        let branch = submit_branch.read(cx).value().trim().to_string();
        run_action(
            &target,
            CommitHistoryAction::AddWorktree {
                path: PathBuf::from(path),
                branch: (!branch.is_empty()).then_some(branch),
                start: start.clone(),
            },
            cx,
        )
    };
    let colors = cx.theme().colors;
    let description = crate::t!("commit_menu.from_commit", oid = short).to_string();
    window.open_dialog(cx, move |dialog, _window, cx| {
        let submit = submit.clone();
        let error_message = validation_error.read(cx).clone();
        dialog
            .title(crate::t!("commit_menu.worktree_title").to_string())
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .text_sm()
                    .text_color(colors.muted_foreground)
                    .child(description.clone())
                    .child(
                        div()
                            .text_color(colors.foreground)
                            .child(crate::t!("commit_menu.worktree_path_label")),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Input::new(&path_input)
                                    .id("worktree-path-input")
                                    .aria_label(
                                        crate::t!("commit_menu.worktree_path_label").to_string(),
                                    )
                                    .prefix(Icon::new(IconName::Folder))
                                    .cleanable(true)
                                    .flex_1()
                                    .min_w_0(),
                            )
                            .child({
                                let browse_input = path_input.clone();
                                let browse_label = crate::t!("common.choose_directory").to_string();
                                Button::new("worktree-path-browse")
                                    .icon(Icon::new(IconName::FolderOpen))
                                    .outline()
                                    .flex_none()
                                    .tooltip(browse_label.clone())
                                    .accessibility_label(browse_label.clone())
                                    .on_click(move |_, window, cx| {
                                        let browse_input = browse_input.clone();
                                        let paths =
                                            cx.prompt_for_paths(gpui_kit::PathPromptOptions {
                                                files: false,
                                                directories: true,
                                                multiple: false,
                                                prompt: Some(browse_label.clone().into()),
                                            });
                                        let window_handle = window.window_handle();
                                        cx.spawn(async move |cx| {
                                            if let Ok(Ok(Some(mut paths))) = paths.await
                                                && let Some(chosen) = paths.pop()
                                            {
                                                let value = chosen.to_string_lossy().into_owned();
                                                let _ =
                                                    window_handle.update(cx, |_, window, cx| {
                                                        browse_input.update(cx, |input, cx| {
                                                            input.set_value(value, window, cx);
                                                        });
                                                    });
                                            }
                                        })
                                        .detach();
                                    })
                            }),
                    )
                    .child(
                        div()
                            .text_color(colors.foreground)
                            .child(crate::t!("commit_menu.worktree_branch_label")),
                    )
                    .child(
                        Input::new(&branch_input)
                            .id("worktree-branch-input")
                            .aria_label(crate::t!("commit_menu.worktree_branch_label").to_string())
                            .prefix(Icon::new(IconName::GitBranch))
                            .cleanable(true)
                            .w_full(),
                    )
                    .when_some(error_message, |content, msg| {
                        content.child(div().text_xs().text_color(colors.danger).child(msg))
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
                            Button::new("worktree-create")
                                .label(crate::t!("common.create").to_string()),
                        ),
                    ),
            )
            .on_ok(move |event, window, cx| submit(event, window, cx))
    });
}

pub(super) fn confirm_hard_reset(
    target: &CommitMenuTarget,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let target = target.clone();
    window.defer(cx, move |window, cx| {
        let danger = cx.theme().danger;
        let on_ok_target = target.clone();
        window.open_alert_dialog(cx, move |alert, _, _| {
            alert
                .title(crate::t!("commit_menu.hard_reset_title").to_string())
                .description(crate::t!(
                    "commit_menu.hard_reset_description",
                    oid = githunk_git_types::oid_hex(&target.oid)[..8].to_string()
                ))
                .icon(Icon::new(IconName::TriangleAlert).text_color(danger))
                .confirm()
                .ok_text(crate::t!("commit_menu.hard_reset_confirm").to_string())
                .cancel_text(crate::t!("common.cancel").to_string())
                .ok_variant(ButtonVariant::Danger)
                .on_ok({
                    let value = on_ok_target.clone();
                    move |_, _, cx| {
                        run_action(&value, CommitHistoryAction::Reset(ResetMode::Hard), cx)
                    }
                })
        });
    });
}

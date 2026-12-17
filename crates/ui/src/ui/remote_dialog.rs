use std::rc::Rc;

use githunk_git_types::RemoteInfo;
use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, Focusable, Window, div};

use crate::state::RepoTab;

pub type AddRemoteCallback = Rc<dyn Fn(String, String, Option<String>, &mut App)>;
pub type EditRemoteCallback = Rc<dyn Fn(String, String, String, Option<String>, &mut App)>;
pub type RemoveRemoteCallback = Rc<dyn Fn(String, &mut App)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteDialogMode {
    Add,
    Edit { current_name: String },
}

enum RemoteSubmitCallback {
    Add(AddRemoteCallback),
    Edit(EditRemoteCallback),
}

pub fn open_add_remote_dialog(
    tab: &Entity<RepoTab>,
    on_add: AddRemoteCallback,
    window: &mut Window,
    cx: &mut App,
) {
    let existing = tab
        .read(cx)
        .snapshot
        .as_ref()
        .map(|snapshot| snapshot.remotes.clone())
        .unwrap_or_default();
    let default_name = if existing.iter().any(|remote| remote.name == "origin") {
        String::new()
    } else {
        "origin".to_owned()
    };
    open_remote_dialog(
        RemoteDialogMode::Add,
        default_name,
        String::new(),
        None,
        existing,
        RemoteSubmitCallback::Add(on_add),
        window,
        cx,
    );
}

pub fn open_edit_remote_dialog(
    tab: &Entity<RepoTab>,
    remote: &RemoteInfo,
    on_edit: EditRemoteCallback,
    window: &mut Window,
    cx: &mut App,
) {
    let existing = tab
        .read(cx)
        .snapshot
        .as_ref()
        .map(|snapshot| snapshot.remotes.clone())
        .unwrap_or_default();
    open_remote_dialog(
        RemoteDialogMode::Edit {
            current_name: remote.name.clone(),
        },
        remote.name.clone(),
        remote.fetch_url.clone(),
        remote.push_url.clone(),
        existing,
        RemoteSubmitCallback::Edit(on_edit),
        window,
        cx,
    );
}

#[allow(clippy::too_many_arguments)]
fn open_remote_dialog(
    mode: RemoteDialogMode,
    initial_name: String,
    initial_fetch_url: String,
    initial_push_url: Option<String>,
    existing_remotes: Vec<RemoteInfo>,
    on_submit: RemoteSubmitCallback,
    window: &mut Window,
    cx: &mut App,
) {
    let is_edit = matches!(mode, RemoteDialogMode::Edit { .. });
    let title = match &mode {
        RemoteDialogMode::Add => crate::t!("remote_dialog.add_title").to_string(),
        RemoteDialogMode::Edit { current_name } => {
            crate::t!("remote_dialog.edit_title", name = current_name).to_string()
        }
    };
    let submit_label = if is_edit {
        crate::t!("remote_dialog.save_submit").to_string()
    } else {
        crate::t!("remote_dialog.add_submit").to_string()
    };
    let name_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(crate::t!("remote_dialog.name_placeholder").to_string())
    });
    if !initial_name.is_empty() {
        name_input.update(cx, |input, cx| {
            input.set_value(initial_name.clone(), window, cx)
        });
    }
    let fetch_url_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(crate::t!("remote_dialog.fetch_url_placeholder").to_string())
    });
    if !initial_fetch_url.is_empty() {
        fetch_url_input.update(cx, |input, cx| {
            input.set_value(initial_fetch_url, window, cx)
        });
    }
    let push_url_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(crate::t!("remote_dialog.push_url_placeholder").to_string())
    });
    if let Some(push_url) = initial_push_url
        && !push_url.is_empty()
    {
        push_url_input.update(cx, |input, cx| input.set_value(push_url, window, cx));
    }

    let validation_error: Entity<Option<String>> = cx.new(|_| None);
    let on_submit = Rc::new(on_submit);
    let submit_mode = mode;
    let submit_name = name_input.clone();
    let submit_fetch = fetch_url_input.clone();
    let submit_push = push_url_input.clone();
    let submit_error = validation_error.clone();
    let submit = move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
        let name = submit_name.read(cx).value().trim().to_string();
        let fetch_url = submit_fetch.read(cx).value().trim().to_string();
        let push_url = {
            let trimmed = submit_push.read(cx).value().trim().to_string();
            (!trimmed.is_empty()).then_some(trimmed)
        };
        let error = validate_remote_form(
            &submit_mode,
            &name,
            &fetch_url,
            push_url.as_deref(),
            &existing_remotes,
        );
        if let Some(message) = error {
            submit_error.update(cx, |slot, cx| {
                *slot = Some(message);
                cx.notify();
            });
            window.refresh();
            return false;
        }
        submit_error.update(cx, |slot, cx| {
            *slot = None;
            cx.notify();
        });
        match (&submit_mode, on_submit.as_ref()) {
            (RemoteDialogMode::Add, RemoteSubmitCallback::Add(callback)) => {
                callback(name, fetch_url, push_url, cx);
            }
            (RemoteDialogMode::Edit { current_name }, RemoteSubmitCallback::Edit(callback)) => {
                callback(current_name.clone(), name, fetch_url, push_url, cx);
            }
            _ => unreachable!("remote dialog mode and submit callback always match"),
        }
        true
    };

    window.defer(cx, move |window, cx| {
        let focus_target = name_input.clone();
        let should_select = !initial_name.is_empty();
        window.defer(cx, move |window, cx| {
            focus_target.read(cx).focus_handle(cx).focus(window, cx);
            if should_select {
                focus_target.update(cx, |input, cx| input.select_all(window, cx));
            }
        });
        window.open_dialog(cx, move |dialog, _window, cx| {
            let colors = cx.theme().colors;
            let error_message = validation_error.read(cx).clone();
            let submit = submit.clone();
            dialog
                .title(title.clone())
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .text_sm()
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_color(colors.foreground)
                                        .child(crate::t!("remote_dialog.name_label")),
                                )
                                .child(
                                    Input::new(&name_input)
                                        .id("remote-name-input")
                                        .aria_label(
                                            crate::t!("remote_dialog.name_label").to_string(),
                                        )
                                        .prefix(Icon::new(AssetIconName::Globe))
                                        .cleanable(true)
                                        .w_full(),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_color(colors.foreground)
                                        .child(crate::t!("remote_dialog.fetch_url_label")),
                                )
                                .child(
                                    Input::new(&fetch_url_input)
                                        .id("remote-fetch-url-input")
                                        .aria_label(
                                            crate::t!("remote_dialog.fetch_url_label").to_string(),
                                        )
                                        .prefix(Icon::new(AssetIconName::Link))
                                        .cleanable(true)
                                        .w_full(),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_color(colors.foreground)
                                        .child(crate::t!("remote_dialog.push_url_label")),
                                )
                                .child(
                                    Input::new(&push_url_input)
                                        .id("remote-push-url-input")
                                        .aria_label(
                                            crate::t!("remote_dialog.push_url_label").to_string(),
                                        )
                                        .prefix(Icon::new(AssetIconName::Link))
                                        .cleanable(true)
                                        .w_full(),
                                ),
                        )
                        .when_some(error_message, |container, message| {
                            container.child(
                                div()
                                    .id("remote-dialog-error")
                                    .debug_selector(|| "remote-dialog-error".into())
                                    .test_support()
                                    .text_color(colors.danger)
                                    .child(message),
                            )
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
                                Button::new("remote-dialog-submit")
                                    .primary()
                                    .label(submit_label.clone()),
                            ),
                        ),
                )
                .on_ok(move |event, window, cx| submit(event, window, cx))
        });
    });
}

pub fn validate_remote_form(
    mode: &RemoteDialogMode,
    name: &str,
    fetch_url: &str,
    push_url: Option<&str>,
    existing_remotes: &[RemoteInfo],
) -> Option<String> {
    if name.is_empty() {
        return Some(crate::t!("remote_dialog.name_required").to_string());
    }
    if name.starts_with('-') || name.chars().any(char::is_whitespace) {
        return Some(crate::t!("remote_dialog.name_invalid").to_string());
    }
    let same_remote = match mode {
        RemoteDialogMode::Add => false,
        RemoteDialogMode::Edit { current_name } => current_name == name,
    };
    if !same_remote && existing_remotes.iter().any(|remote| remote.name == name) {
        return Some(crate::t!("remote_dialog.name_exists", name = name).to_string());
    }
    if fetch_url.is_empty() {
        return Some(crate::t!("remote_dialog.fetch_url_required").to_string());
    }
    if is_invalid_remote_url(fetch_url) || push_url.is_some_and(is_invalid_remote_url) {
        return Some(crate::t!("remote_dialog.url_invalid").to_string());
    }
    None
}

pub(crate) fn is_invalid_remote_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.contains(['\0', '\n', '\r']) {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("ext::") || lower.starts_with("fd::")
}

pub fn confirm_remove_remote(
    name: String,
    on_remove: RemoveRemoteCallback,
    window: &mut Window,
    cx: &mut App,
) {
    window.defer(cx, move |window, cx| {
        let danger = cx.theme().colors.danger;
        window.open_alert_dialog(cx, move |alert, _, _| {
            let on_remove = on_remove.clone();
            let remove_name = name.clone();
            alert
                .title(crate::t!("sidebar_menu.remove_remote_title", name = &name).to_string())
                .description(
                    crate::t!("sidebar_menu.remove_remote_description", name = &name).to_string(),
                )
                .icon(Icon::new(AssetIconName::TriangleAlert).text_color(danger))
                .confirm()
                .ok_text(crate::t!("sidebar_menu.remove_remote_confirm").to_string())
                .cancel_text(crate::t!("common.cancel").to_string())
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    on_remove(remove_name.clone(), cx);
                    true
                })
        });
    });
}

#[cfg(test)]
mod tests {
    use super::is_invalid_remote_url;

    #[test]
    fn remote_url_validator_blocks_flags_control_chars_and_dangerous_schemes() {
        assert!(!is_invalid_remote_url("https://github.com/org/repo.git"));
        assert!(!is_invalid_remote_url("git@github.com:org/repo.git"));
        assert!(is_invalid_remote_url("-oProxyCommand=evil"));
        assert!(is_invalid_remote_url("https://example.com\nfoo"));
        assert!(is_invalid_remote_url("ext::sh -c evil"));
        assert!(is_invalid_remote_url("FD::3"));
    }
}

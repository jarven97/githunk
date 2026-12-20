use githunk_platform::AppHost;
use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, Focusable, PathPromptOptions, Window, div};
use std::sync::Arc;

use super::*;

pub fn open_init_repository_dialog(
    host: Arc<dyn AppHost>,
    on_init: InitRepositoryCallback,
    window: &mut Window,
    cx: &mut App,
) {
    let dir_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(crate::t!("repo_dialog.init_dir_placeholder").to_string())
    });
    let branch_input = cx.new(|cx| {
        let mut input = InputState::new(window, cx)
            .placeholder(crate::t!("repo_dialog.init_branch_placeholder").to_string());
        input.set_value("main".to_owned(), window, cx);
        input
    });
    let validation_error: Entity<Option<String>> = cx.new(|_| None);

    let submit_dir = dir_input.clone();
    let submit_branch = branch_input.clone();
    let submit_error = validation_error.clone();
    let submit = move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
        let dir = submit_dir.read(cx).value().to_string();
        let branch = {
            let b = submit_branch.read(cx).value().trim().to_string();
            (!b.is_empty()).then_some(b)
        };
        match validate_init_form(host.as_ref(), &dir, branch.as_deref()) {
            Ok(path) => {
                submit_error.update(cx, |slot, cx| {
                    *slot = None;
                    cx.notify();
                });
                on_init(path, branch, cx);
                true
            }
            Err(message) => {
                submit_error.update(cx, |slot, cx| {
                    *slot = Some(message);
                    cx.notify();
                });
                window.refresh();
                false
            }
        }
    };

    window.defer(cx, move |window, cx| {
        let focus_target = dir_input.clone();
        window.defer(cx, move |window, cx| {
            focus_target.read(cx).focus_handle(cx).focus(window, cx);
        });
        window.open_dialog(cx, move |dialog, _window, cx| {
            let colors = cx.theme().colors;
            let error_message = validation_error.read(cx).clone();
            let submit = submit.clone();
            let browse_dir = dir_input.clone();
            dialog
                .title(crate::t!("repo_dialog.init_title").to_string())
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
                                        .child(crate::t!("repo_dialog.init_dir_label")),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div().flex_1().min_w_0().child(
                                                Input::new(&dir_input)
                                                    .id("init-dir-input")
                                                    .aria_label(
                                                        crate::t!("repo_dialog.init_dir_label")
                                                            .to_string(),
                                                    )
                                                    .prefix(Icon::new(AssetIconName::FolderOpen))
                                                    .cleanable(true)
                                                    .w_full(),
                                            ),
                                        )
                                        .child(
                                            Button::new("init-dir-browse")
                                                .outline()
                                                .label(crate::t!("repo_dialog.browse").to_string())
                                                .on_click(move |_, window, cx| {
                                                    let paths =
                                                        cx.prompt_for_paths(PathPromptOptions {
                                                            files: false,
                                                            directories: true,
                                                            multiple: false,
                                                            prompt: Some(
                                                                crate::t!(
                                                                    "repo_dialog.init_dir_label"
                                                                )
                                                                .to_string()
                                                                .into(),
                                                            ),
                                                        });
                                                    let input = browse_dir.clone();
                                                    let window_handle = window.window_handle();
                                                    cx.spawn(async move |cx| {
                                                        if let Ok(Ok(Some(mut picked))) =
                                                            paths.await
                                                            && let Some(dir) = picked.pop()
                                                        {
                                                            let value = dir.display().to_string();
                                                            let _ = window_handle.update(
                                                                cx,
                                                                |_, window, cx| {
                                                                    input.update(
                                                                        cx,
                                                                        |input, cx| {
                                                                            input.set_value(
                                                                                value, window, cx,
                                                                            );
                                                                        },
                                                                    );
                                                                },
                                                            );
                                                        }
                                                    })
                                                    .detach();
                                                }),
                                        ),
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
                                        .child(crate::t!("repo_dialog.init_branch_label")),
                                )
                                .child(
                                    Input::new(&branch_input)
                                        .id("init-branch-input")
                                        .aria_label(
                                            crate::t!("repo_dialog.init_branch_label").to_string(),
                                        )
                                        .prefix(Icon::new(AssetIconName::GitBranch))
                                        .cleanable(true)
                                        .w_full(),
                                ),
                        )
                        .when_some(error_message, |container, message| {
                            container.child(
                                div()
                                    .id("init-dialog-error")
                                    .debug_selector(|| "init-dialog-error".into())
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
                                Button::new("init-dialog-submit")
                                    .primary()
                                    .label(crate::t!("repo_dialog.init_submit").to_string()),
                            ),
                        ),
                )
                .on_ok(move |event, window, cx| submit(event, window, cx))
        });
    });
}

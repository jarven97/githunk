use std::path::{Path, PathBuf};
use std::rc::Rc;

use githunk_git_core::infer_repo_name_from_url;
use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, Focusable, PathPromptOptions, Window, div};

pub(crate) type CloneRepositoryCallback =
    Rc<dyn Fn(String, PathBuf, Option<String>, bool, &mut App)>;
pub(crate) type InitRepositoryCallback = Rc<dyn Fn(PathBuf, Option<String>, &mut App)>;

fn default_parent_dir() -> String {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir())
        .map(|dir| dir.display().to_string())
        .unwrap_or_default()
}

pub(crate) fn resolve_clone_destination(url: &str, dir_input: &str) -> Option<PathBuf> {
    let trimmed = dir_input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let base = PathBuf::from(trimmed);
    let Some(repo_name) = infer_repo_name_from_url(url) else {
        return Some(base);
    };
    let already_named = base
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == repo_name);
    if already_named {
        Some(base)
    } else {
        Some(base.join(repo_name))
    }
}

pub(crate) fn validate_clone_form(
    url: &str,
    dir_input: &str,
    branch: Option<&str>,
) -> Result<PathBuf, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err(crate::t!("repo_dialog.clone_url_required").to_string());
    }
    if url.starts_with('-') || url.chars().any(|c| c == '\0' || c == '\n' || c == '\r') {
        return Err(crate::t!("repo_dialog.clone_url_invalid").to_string());
    }
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("ext::") || lower.starts_with("fd::") {
        return Err(crate::t!("repo_dialog.clone_url_invalid").to_string());
    }
    if let Some(branch) = branch
        && (branch.starts_with('-') || branch.chars().any(|c| c.is_whitespace() || c.is_control()))
    {
        return Err(crate::t!("repo_dialog.branch_invalid").to_string());
    }
    let Some(destination) = resolve_clone_destination(url, dir_input) else {
        return Err(crate::t!("repo_dialog.dir_required").to_string());
    };
    if destination.exists() {
        let is_non_empty = destination.is_file()
            || std::fs::read_dir(&destination)
                .ok()
                .and_then(|mut entries| entries.next())
                .is_some();
        if is_non_empty {
            return Err(crate::t!(
                "repo_dialog.clone_dir_not_empty",
                path = destination.display().to_string()
            )
            .to_string());
        }
    }
    Ok(destination)
}

pub(crate) fn validate_init_form(dir_input: &str, branch: Option<&str>) -> Result<PathBuf, String> {
    let trimmed = dir_input.trim();
    if trimmed.is_empty() {
        return Err(crate::t!("repo_dialog.dir_required").to_string());
    }
    if let Some(branch) = branch
        && (branch.starts_with('-') || branch.chars().any(|c| c.is_whitespace() || c.is_control()))
    {
        return Err(crate::t!("repo_dialog.branch_invalid").to_string());
    }
    let path = PathBuf::from(trimmed);
    if path.is_file() {
        return Err(crate::t!(
            "repo_dialog.init_path_is_file",
            path = path.display().to_string()
        )
        .to_string());
    }
    Ok(path)
}

pub(crate) fn open_clone_repository_dialog(
    on_clone: CloneRepositoryCallback,
    window: &mut Window,
    cx: &mut App,
) {
    let url_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(crate::t!("repo_dialog.clone_url_placeholder").to_string())
    });
    let dir_input = cx.new(|cx| {
        let mut input = InputState::new(window, cx)
            .placeholder(crate::t!("repo_dialog.clone_dir_placeholder").to_string());
        let initial = default_parent_dir();
        if !initial.is_empty() {
            input.set_value(initial, window, cx);
        }
        input
    });
    let branch_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(crate::t!("repo_dialog.clone_branch_placeholder").to_string())
    });
    let recursive_state: Entity<bool> = cx.new(|_| false);
    let validation_error: Entity<Option<String>> = cx.new(|_| None);

    let submit_url = url_input.clone();
    let submit_dir = dir_input.clone();
    let submit_branch = branch_input.clone();
    let submit_recursive = recursive_state.clone();
    let submit_error = validation_error.clone();
    let submit = move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
        let url = submit_url.read(cx).value().trim().to_string();
        let dir = submit_dir.read(cx).value().to_string();
        let branch = {
            let b = submit_branch.read(cx).value().trim().to_string();
            (!b.is_empty()).then_some(b)
        };
        let recursive = *submit_recursive.read(cx);
        match validate_clone_form(&url, &dir, branch.as_deref()) {
            Ok(destination) => {
                submit_error.update(cx, |slot, cx| {
                    *slot = None;
                    cx.notify();
                });
                on_clone(url, destination, branch, recursive, cx);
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
        let focus_target = url_input.clone();
        window.defer(cx, move |window, cx| {
            focus_target.read(cx).focus_handle(cx).focus(window, cx);
        });
        window.open_dialog(cx, move |dialog, _window, cx| {
            let colors = cx.theme().colors;
            let error_message = validation_error.read(cx).clone();
            let recursive = *recursive_state.read(cx);
            let url_val = url_input.read(cx).value().to_string();
            let dir_val = dir_input.read(cx).value().to_string();
            let preview_dest = resolve_clone_destination(&url_val, &dir_val)
                .filter(|path| Path::new(dir_val.trim()) != path.as_path());
            let submit = submit.clone();
            let browse_dir = dir_input.clone();
            let toggle_recursive = recursive_state.clone();
            dialog
                .title(crate::t!("repo_dialog.clone_title").to_string())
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
                                        .child(crate::t!("repo_dialog.clone_url_label")),
                                )
                                .child(
                                    Input::new(&url_input)
                                        .id("clone-url-input")
                                        .aria_label(
                                            crate::t!("repo_dialog.clone_url_label").to_string(),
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
                                        .child(crate::t!("repo_dialog.clone_dir_label")),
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
                                                    .id("clone-dir-input")
                                                    .aria_label(
                                                        crate::t!("repo_dialog.clone_dir_label")
                                                            .to_string(),
                                                    )
                                                    .prefix(Icon::new(AssetIconName::FolderOpen))
                                                    .cleanable(true)
                                                    .w_full(),
                                            ),
                                        )
                                        .child(
                                            Button::new("clone-dir-browse")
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
                                                                    "repo_dialog.clone_dir_label"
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
                                )
                                .when_some(preview_dest, |col, dest| {
                                    col.child(
                                        div()
                                            .text_xs()
                                            .text_color(colors.muted_foreground)
                                            .truncate()
                                            .child(
                                                crate::t!(
                                                    "repo_dialog.clone_target_preview",
                                                    path = dest.display().to_string()
                                                )
                                                .to_string(),
                                            ),
                                    )
                                }),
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
                                        .child(crate::t!("repo_dialog.clone_branch_label")),
                                )
                                .child(
                                    Input::new(&branch_input)
                                        .id("clone-branch-input")
                                        .aria_label(
                                            crate::t!("repo_dialog.clone_branch_label").to_string(),
                                        )
                                        .prefix(Icon::new(AssetIconName::GitBranch))
                                        .cleanable(true)
                                        .w_full(),
                                ),
                        )
                        .child(
                            Checkbox::new("clone-recursive-checkbox")
                                .checked(recursive)
                                .label(crate::t!("repo_dialog.clone_recursive").to_string())
                                .on_click(move |checked, window, cx| {
                                    toggle_recursive.update(cx, |slot, cx| {
                                        *slot = *checked;
                                        cx.notify();
                                    });
                                    window.refresh();
                                }),
                        )
                        .when_some(error_message, |container, message| {
                            container.child(
                                div()
                                    .id("clone-dialog-error")
                                    .debug_selector(|| "clone-dialog-error".into())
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
                                Button::new("clone-dialog-submit")
                                    .primary()
                                    .label(crate::t!("repo_dialog.clone_submit").to_string()),
                            ),
                        ),
                )
                .on_ok(move |event, window, cx| submit(event, window, cx))
        });
    });
}

pub(crate) fn open_init_repository_dialog(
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
        match validate_init_form(&dir, branch.as_deref()) {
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

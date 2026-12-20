use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use githunk_git_types::infer_repo_name_from_url;
use githunk_platform::AppHost;
use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, Focusable, PathPromptOptions, Task, Window, div};

pub type CloneRepositoryCallback =
    Rc<dyn Fn(String, PathBuf, Option<String>, bool, &mut App) -> Task<Result<(), String>>>;
pub type InitRepositoryCallback = Rc<dyn Fn(PathBuf, Option<String>, &mut App)>;

pub fn resolve_clone_destination(url: &str, dir_input: &str) -> Option<PathBuf> {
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

pub fn validate_clone_form(
    host: &dyn AppHost,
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
    if host.path_exists(&destination) {
        let is_non_empty = host.is_file(&destination) || host.is_non_empty_dir(&destination);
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

pub fn validate_init_form(
    host: &dyn AppHost,
    dir_input: &str,
    branch: Option<&str>,
) -> Result<PathBuf, String> {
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
    if host.is_file(&path) {
        return Err(crate::t!(
            "repo_dialog.init_path_is_file",
            path = path.display().to_string()
        )
        .to_string());
    }
    Ok(path)
}

pub fn open_clone_repository_dialog(
    host: Arc<dyn AppHost>,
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
        if let Some(initial) = host.home_dir() {
            input.set_value(initial.display().to_string(), window, cx);
        }
        input
    });
    let branch_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(crate::t!("repo_dialog.clone_branch_placeholder").to_string())
    });
    let recursive_state: Entity<bool> = cx.new(|_| false);
    let validation_error: Entity<Option<String>> = cx.new(|_| None);
    let cloning_target: Entity<Option<PathBuf>> = cx.new(|_| None);
    let dialog_dismissed = Rc::new(Cell::new(false));

    let submit_url = url_input.clone();
    let submit_dir = dir_input.clone();
    let submit_branch = branch_input.clone();
    let submit_recursive = recursive_state.clone();
    let submit_error = validation_error.clone();
    let submit_cloning = cloning_target.clone();
    let submit_dismissed = Rc::clone(&dialog_dismissed);
    let submit = move |window: &mut Window, cx: &mut App| {
        if submit_cloning.read(cx).is_some() {
            return;
        }
        let url = submit_url.read(cx).value().trim().to_string();
        let dir = submit_dir.read(cx).value().to_string();
        let branch = {
            let b = submit_branch.read(cx).value().trim().to_string();
            (!b.is_empty()).then_some(b)
        };
        let recursive = *submit_recursive.read(cx);
        match validate_clone_form(host.as_ref(), &url, &dir, branch.as_deref()) {
            Ok(destination) => {
                submit_error.update(cx, |slot, cx| {
                    *slot = None;
                    cx.notify();
                });
                submit_cloning.update(cx, |slot, cx| {
                    *slot = Some(destination.clone());
                    cx.notify();
                });
                window.refresh();

                let task = on_clone(url, destination, branch, recursive, cx);
                let cloning_done = submit_cloning.clone();
                let error_done = submit_error.clone();
                let dismissed_done = Rc::clone(&submit_dismissed);
                window
                    .spawn(cx, async move |cx| {
                        let result = task.await;
                        let _ = cx.update(|window, cx| {
                            cloning_done.update(cx, |slot, cx| {
                                *slot = None;
                                cx.notify();
                            });
                            match result {
                                Ok(()) => {
                                    if !dismissed_done.get() {
                                        dismissed_done.set(true);
                                        window.close_dialog(cx);
                                    }
                                }
                                Err(message) => {
                                    if !dismissed_done.get() {
                                        error_done.update(cx, |slot, cx| {
                                            *slot = Some(message);
                                            cx.notify();
                                        });
                                        window.refresh();
                                    }
                                }
                            }
                        });
                    })
                    .detach();
            }
            Err(message) => {
                submit_error.update(cx, |slot, cx| {
                    *slot = Some(message);
                    cx.notify();
                });
                window.refresh();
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
            let active_clone_target = cloning_target.read(cx).clone();
            let is_cloning = active_clone_target.is_some();
            let recursive = *recursive_state.read(cx);
            let url_val = url_input.read(cx).value().to_string();
            let dir_val = dir_input.read(cx).value().to_string();
            let preview_dest = resolve_clone_destination(&url_val, &dir_val)
                .filter(|path| Path::new(dir_val.trim()) != path.as_path());
            let submit = submit.clone();
            let browse_dir = dir_input.clone();
            let toggle_recursive = recursive_state.clone();
            let dismissed_on_close = Rc::clone(&dialog_dismissed);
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
                                        .cleanable(!is_cloning)
                                        .disabled(is_cloning)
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
                                                    .cleanable(!is_cloning)
                                                    .disabled(is_cloning)
                                                    .w_full(),
                                            ),
                                        )
                                        .child(
                                            Button::new("clone-dir-browse")
                                                .outline()
                                                .disabled(is_cloning)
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
                                        .cleanable(!is_cloning)
                                        .disabled(is_cloning)
                                        .w_full(),
                                ),
                        )
                        .child(
                            Checkbox::new("clone-recursive-checkbox")
                                .checked(recursive)
                                .disabled(is_cloning)
                                .label(crate::t!("repo_dialog.clone_recursive").to_string())
                                .on_click(move |checked, window, cx| {
                                    toggle_recursive.update(cx, |slot, cx| {
                                        *slot = *checked;
                                        cx.notify();
                                    });
                                    window.refresh();
                                }),
                        )
                        .when_some(active_clone_target, |container, dest| {
                            container.child(
                                div()
                                    .id("clone-dialog-progress")
                                    .debug_selector(|| "clone-dialog-progress".into())
                                    .test_support()
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .p_2p5()
                                    .rounded_md()
                                    .bg(colors.accent.opacity(0.08))
                                    .border_1()
                                    .border_color(colors.accent.opacity(0.3))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .text_xs()
                                            .font_medium()
                                            .text_color(colors.foreground)
                                            .child(
                                                Icon::new(AssetIconName::Loader)
                                                    .size_4()
                                                    .text_color(colors.accent),
                                            )
                                            .child(
                                                div().min_w_0().truncate().child(
                                                    crate::t!(
                                                        "repo_dialog.cloning_status",
                                                        target = dest.display().to_string()
                                                    )
                                                    .to_string(),
                                                ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(colors.muted_foreground)
                                            .child(crate::t!("repo_dialog.cloning_hint").to_string()),
                                    ),
                            )
                        })
                        .when_some(error_message, |container, message| {
                            container.child(
                                div()
                                    .id("clone-dialog-error")
                                    .debug_selector(|| "clone-dialog-error".into())
                                    .test_support()
                                    .p_2()
                                    .rounded_md()
                                    .bg(colors.danger.opacity(0.08))
                                    .border_1()
                                    .border_color(colors.danger.opacity(0.35))
                                    .text_xs()
                                    .text_color(colors.danger)
                                    .child(message),
                            )
                        }),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("clone-dialog-cancel")
                                .outline()
                                .label(if is_cloning {
                                    crate::t!("repo_dialog.clone_in_background").to_string()
                                } else {
                                    crate::t!("common.cancel").to_string()
                                })
                                .on_click(move |_, window, cx| {
                                    dismissed_on_close.set(true);
                                    window.close_dialog(cx);
                                }),
                        )
                        .child(
                            Button::new("clone-dialog-submit")
                                .primary()
                                .loading(is_cloning)
                                .disabled(is_cloning)
                                .label(if is_cloning {
                                    crate::t!("repo_dialog.clone_submitting").to_string()
                                } else {
                                    crate::t!("repo_dialog.clone_submit").to_string()
                                })
                                .on_click(move |_, window, cx| submit(window, cx)),
                        ),
                )
        });
    });
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::component::Root;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{Context, ElementId, Render, TestAppContext, VisualTestContext};
    use std::cell::RefCell;
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Poll, Waker};

    struct TestHost;

    impl AppHost for TestHost {
        fn capabilities(&self) -> githunk_platform::HostCapabilities {
            githunk_platform::HostCapabilities::desktop()
        }

        fn home_dir(&self) -> Option<PathBuf> {
            Some(PathBuf::from("/tmp/githunk-clone-test"))
        }
    }

    struct TestDialogHost;

    impl Render for TestDialogHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    #[derive(Default)]
    struct ManualSignalState {
        result: Option<Result<(), String>>,
        waker: Option<Waker>,
    }

    #[derive(Clone, Default)]
    struct ManualSignal(Rc<RefCell<ManualSignalState>>);

    impl ManualSignal {
        fn resolve(&self, value: Result<(), String>) {
            let mut state = self.0.borrow_mut();
            state.result = Some(value);
            if let Some(waker) = state.waker.take() {
                waker.wake();
            }
        }
    }

    impl Future for ManualSignal {
        type Output = Result<(), String>;

        fn poll(self: Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> Poll<Self::Output> {
            let mut state = self.0.borrow_mut();
            if let Some(res) = state.result.take() {
                Poll::Ready(res)
            } else {
                state.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }

    #[gpui_kit::test]
    async fn clone_dialog_stays_open_during_clone_shows_error_and_closes_on_success(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            let inner = cx.new(|_| TestDialogHost);
            Root::new(inner, window, cx)
        });
        let cx: &mut VisualTestContext = cx;

        let sig1 = ManualSignal::default();
        let sig2 = ManualSignal::default();
        let signals = Rc::new(RefCell::new(vec![sig2.clone(), sig1.clone()]));
        let signals_cb = Rc::clone(&signals);

        view.update_in(cx, |_, window, cx| {
            open_clone_repository_dialog(
                Arc::new(TestHost),
                Rc::new(move |_url, _dest, _branch, _recursive, cx| {
                    let sig = signals_cb.borrow_mut().pop().expect("signal");
                    cx.spawn(async move |_| sig.await)
                }),
                window,
                cx,
            );
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        // Fill URL and click submit -> dialog must stay open with progress banner.
        cx.simulate_input("https://github.com/org/demo.git");
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.update(|window, cx| {
            window.click(ElementId::Name("clone-dialog-submit".into()), cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert!(
            cx.update(|w, cx| w.has_active_dialog(cx)),
            "dialog should stay open while cloning is in progress"
        );
        assert!(
            cx.debug_bounds("clone-dialog-progress").is_some(),
            "cloning progress banner should be visible while clone is running"
        );

        // Simulate clone failure -> dialog stays open and shows inline error.
        sig1.resolve(Err("authentication failed".to_owned()));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert!(
            cx.update(|w, cx| w.has_active_dialog(cx)),
            "dialog should stay open after clone failure so user can retry"
        );
        assert!(
            cx.debug_bounds("clone-dialog-progress").is_none(),
            "progress banner should clear after clone failure"
        );
        assert!(
            cx.debug_bounds("clone-dialog-error").is_some(),
            "inline error banner should appear after clone failure"
        );

        // Retry -> succeeds -> dialog closes automatically.
        cx.update(|window, cx| {
            window.click(ElementId::Name("clone-dialog-submit".into()), cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("clone-dialog-progress").is_some());

        sig2.resolve(Ok(()));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert!(
            !cx.update(|w, cx| w.has_active_dialog(cx)),
            "dialog should auto-close after clone succeeds"
        );
    }
}

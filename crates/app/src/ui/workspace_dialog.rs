use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme, Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, Focusable, Window, div, px, rems};

use crate::workspaces::{Workspace, WorkspaceColor};

pub(crate) type WorkspaceSaveCallback = Rc<dyn Fn(String, WorkspaceColor, Vec<PathBuf>, &mut App)>;
pub(crate) type WorkspaceDeleteCallback = Rc<dyn Fn(&mut App)>;

pub(crate) fn open_workspace_dialog(
    existing: Option<Workspace>,
    default_color: WorkspaceColor,
    candidate_repos: Vec<PathBuf>,
    on_save: WorkspaceSaveCallback,
    on_delete: Option<WorkspaceDeleteCallback>,
    window: &mut Window,
    cx: &mut App,
) {
    let is_edit = existing.is_some();
    let initial_name = existing
        .as_ref()
        .map(|ws| ws.name.clone())
        .unwrap_or_default();
    let initial_color = existing
        .as_ref()
        .map(|ws| ws.color)
        .unwrap_or(default_color);
    let initial_repos: HashSet<PathBuf> = existing
        .as_ref()
        .map(|ws| ws.repositories.iter().cloned().collect())
        .unwrap_or_default();

    let mut all_repos = candidate_repos;
    for repo in &initial_repos {
        if !all_repos.contains(repo) {
            all_repos.push(repo.clone());
        }
    }

    let name_input = cx.new(|cx| {
        let mut input = InputState::new(window, cx)
            .placeholder(crate::t!("workspace.name_placeholder").to_string());
        if !initial_name.is_empty() {
            input.set_value(initial_name, window, cx);
        }
        input
    });
    let selected_color: Entity<WorkspaceColor> = cx.new(|_| initial_color);
    let selected_repos: Entity<HashSet<PathBuf>> = cx.new(|_| initial_repos);
    let validation_error: Entity<Option<String>> = cx.new(|_| None);

    let submit_name = name_input.clone();
    let submit_color = selected_color.clone();
    let submit_repos = selected_repos.clone();
    let submit_error = validation_error.clone();
    let ordered_repos = all_repos.clone();
    let submit = move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
        let name = submit_name.read(cx).value().trim().to_string();
        if name.is_empty() {
            submit_error.update(cx, |slot, cx| {
                *slot = Some(crate::t!("workspace.name_required").to_string());
                cx.notify();
            });
            window.refresh();
            return false;
        }
        let color = *submit_color.read(cx);
        let chosen = submit_repos.read(cx);
        let repos: Vec<PathBuf> = ordered_repos
            .iter()
            .filter(|repo| chosen.contains(*repo))
            .cloned()
            .collect();
        submit_error.update(cx, |slot, cx| {
            *slot = None;
            cx.notify();
        });
        on_save(name, color, repos, cx);
        true
    };

    window.defer(cx, move |window, cx| {
        let focus_target = name_input.clone();
        window.defer(cx, move |window, cx| {
            focus_target.read(cx).focus_handle(cx).focus(window, cx);
        });
        window.open_dialog(cx, move |dialog, _window, cx| {
            let theme = cx.theme();
            let colors = theme.colors;
            let is_dark = theme.is_dark();
            let current_color = *selected_color.read(cx);
            let chosen_repos = selected_repos.read(cx).clone();
            let error_message = validation_error.read(cx).clone();
            let submit = submit.clone();
            let on_delete = on_delete.clone();

            let title = if is_edit {
                crate::t!("workspace.edit_title").to_string()
            } else {
                crate::t!("workspace.create_title").to_string()
            };
            let submit_label = if is_edit {
                crate::t!("workspace.save").to_string()
            } else {
                crate::t!("workspace.create_submit").to_string()
            };

            let swatches = h_flex().flex_wrap().items_center().gap_2().children(
                WorkspaceColor::ALL.into_iter().map(|color| {
                    let is_selected = color == current_color;
                    let accent = color.accent(is_dark);
                    let color_entity = selected_color.clone();
                    div()
                        .id(gpui_kit::SharedString::from(format!(
                            "workspace-color-swatch:{}",
                            color.id()
                        )))
                        .size(px(24.0))
                        .rounded_full()
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .border_2()
                        .border_color(if is_selected {
                            colors.foreground
                        } else {
                            gpui_kit::transparent_black()
                        })
                        .p(px(2.0))
                        .child(div().size_full().rounded_full().bg(accent))
                        .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                            color_entity.update(cx, |slot, cx| {
                                *slot = color;
                                cx.notify();
                            });
                            window.refresh();
                        })
                }),
            );

            let repos_section = if all_repos.is_empty() {
                div()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(crate::t!("workspace.repos_empty").to_string())
                    .into_any_element()
            } else {
                v_flex()
                    .id("workspace-dialog-repos")
                    .max_h(rems(14.0))
                    .overflow_y_scrollbar()
                    .gap_1()
                    .p_2()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(colors.border)
                    .children(all_repos.iter().enumerate().map(|(idx, repo)| {
                        let checked = chosen_repos.contains(repo);
                        let repo_for_click = repo.clone();
                        let repos_entity = selected_repos.clone();
                        let name = repo
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .filter(|n| !n.is_empty())
                            .unwrap_or_else(|| repo.display().to_string());
                        let label = format!("{name}  ({})", repo.display());
                        Checkbox::new(("workspace-dialog-repo", idx))
                            .checked(checked)
                            .label(label)
                            .on_click(move |is_checked, window, cx| {
                                let repo_path = repo_for_click.clone();
                                repos_entity.update(cx, |set, cx| {
                                    if *is_checked {
                                        set.insert(repo_path);
                                    } else {
                                        set.remove(&repo_path);
                                    }
                                    cx.notify();
                                });
                                window.refresh();
                            })
                    }))
                    .into_any_element()
            };

            let mut footer = DialogFooter::new();
            if let Some(delete_cb) = on_delete {
                footer = footer.child(
                    Button::new("workspace-dialog-delete")
                        .danger()
                        .ghost()
                        .label(crate::t!("workspace.delete").to_string())
                        .on_click(move |_, window, cx| {
                            delete_cb(cx);
                            window.close_dialog(cx);
                        }),
                );
            }
            footer = footer
                .child(
                    DialogClose::new()
                        .trigger(|button| button.label(crate::t!("common.cancel").to_string())),
                )
                .child(
                    DialogAction::new().child(
                        Button::new("workspace-dialog-submit")
                            .primary()
                            .label(submit_label),
                    ),
                );

            dialog
                .title(title)
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap_3()
                        .text_sm()
                        .child(
                            v_flex()
                                .w_full()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    div()
                                        .text_color(colors.foreground)
                                        .child(crate::t!("workspace.name_label").to_string()),
                                )
                                .child(
                                    Input::new(&name_input)
                                        .id("workspace-name-input")
                                        .aria_label(crate::t!("workspace.name_label").to_string())
                                        .prefix(
                                            Icon::new(AssetIconName::FolderGit2)
                                                .text_color(current_color.accent(is_dark)),
                                        )
                                        .cleanable(true)
                                        .w_full(),
                                ),
                        )
                        .child(
                            v_flex()
                                .w_full()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_color(colors.foreground)
                                        .child(crate::t!("workspace.color_label").to_string()),
                                )
                                .child(swatches),
                        )
                        .child(
                            v_flex()
                                .w_full()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    div()
                                        .text_color(colors.foreground)
                                        .child(crate::t!("workspace.repos_label").to_string()),
                                )
                                .child(repos_section),
                        )
                        .when_some(error_message, |container, message| {
                            container.child(
                                div()
                                    .id("workspace-dialog-error")
                                    .debug_selector(|| "workspace-dialog-error".into())
                                    .test_support()
                                    .text_color(colors.danger)
                                    .child(message),
                            )
                        }),
                )
                .footer(footer)
                .on_ok(move |event, window, cx| submit(event, window, cx))
        });
    });
}

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState, ColorSelect};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme, Icon, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, Focusable, SharedString, Window, div, rems};

use crate::types::WorkspaceColorExt as _;

use githunk_git_types::workspace::{Workspace, WorkspaceColor};

pub type WorkspaceSaveCallback = Rc<dyn Fn(String, WorkspaceColor, Vec<PathBuf>, &mut App)>;
pub type WorkspaceDeleteCallback = Rc<dyn Fn(&mut App)>;

pub fn open_workspace_dialog(
    existing: Option<(Workspace, Vec<PathBuf>)>,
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
        .map(|(ws, _)| ws.name.clone())
        .unwrap_or_default();
    let initial_color = existing
        .as_ref()
        .map(|(ws, _)| ws.color)
        .unwrap_or(default_color);
    let initial_repos: HashSet<PathBuf> = existing
        .as_ref()
        .map(|(_, repos)| repos.iter().cloned().collect())
        .unwrap_or_default();

    let mut all_repos = candidate_repos;
    for repo in &initial_repos {
        if !all_repos.contains(repo) {
            all_repos.push(repo.clone());
        }
    }

    let is_dark_initial = cx.theme().is_dark();

    let name_input = cx.new(|cx| {
        let mut input = InputState::new(window, cx)
            .placeholder(crate::t!("workspace.name_placeholder").to_string());
        if !initial_name.is_empty() {
            input.set_value(initial_name, window, cx);
        }
        input
    });
    let color_picker_state = cx.new(|cx| {
        ColorPickerState::new(window, cx).default_value(initial_color.accent(is_dark_initial))
    });
    let selected_color: Entity<WorkspaceColor> = cx.new(|_| initial_color);
    let selected_repos: Entity<HashSet<PathBuf>> = cx.new(|_| initial_repos);
    let validation_error: Entity<Option<String>> = cx.new(|_| None);

    let color_sub_target = selected_color.clone();
    let _color_subscription = window.subscribe(
        &color_picker_state,
        cx,
        move |_, event: &ColorPickerEvent, window, cx| {
            let ColorPickerEvent::Change(Some(hsla)) = event else {
                return;
            };
            let is_dark = cx.theme().is_dark();
            let parsed = WorkspaceColor::from_hsla(*hsla, is_dark);
            color_sub_target.update(cx, |slot, cx| {
                *slot = parsed;
                cx.notify();
            });
            window.refresh();
        },
    );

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
        let _keep_color_sub = _color_subscription;
        let focus_target = name_input.clone();
        window.defer(cx, move |window, cx| {
            focus_target.read(cx).focus_handle(cx).focus(window, cx);
        });
        let dialog_id = std::rc::Rc::new(std::cell::Cell::new(None));
        let dialog_id_for_delete = dialog_id.clone();
        let opened_id = window.open_dialog(cx, move |dialog, _window, cx| {
            let _ = &_keep_color_sub;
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

            let featured_colors: Vec<gpui_kit::Hsla> = WorkspaceColor::ALL
                .into_iter()
                .map(|c| c.accent(is_dark))
                .collect();

            let color_select = ColorSelect::new(&color_picker_state)
                .featured_colors(featured_colors)
                .accessibility_label(crate::t!("workspace.color_label").to_string())
                .w_full();

            let repos_section = if all_repos.is_empty() {
                div()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(crate::t!("workspace.repos_empty").to_string())
                    .into_any_element()
            } else {
                v_flex()
                    .id("workspace-dialog-repos")
                    .max_h(rems(12.0))
                    .overflow_y_scrollbar()
                    .gap_1()
                    .p_2()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(colors.border)
                    .children(all_repos.iter().map(|repo| {
                        let checked = chosen_repos.contains(repo);
                        let repo_for_click = repo.clone();
                        let repos_entity = selected_repos.clone();
                        let name = repo
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .filter(|n| !n.is_empty())
                            .unwrap_or_else(|| repo.display().to_string());
                        let label = format!("{name}  ({})", repo.display());
                        let repo_id =
                            SharedString::from(format!("workspace-dialog-repo:{}", repo.display()));
                        Checkbox::new(repo_id)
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
                let dialog_id_for_delete = dialog_id_for_delete.clone();
                footer = footer.child(
                    Button::new("workspace-dialog-delete")
                        .danger()
                        .ghost()
                        .label(crate::t!("workspace.delete").to_string())
                        .on_click(move |_, window, cx| {
                            delete_cb(cx);
                            if let Some(id) = dialog_id_for_delete.get() {
                                window.close_dialog_by_id(id, cx);
                            } else {
                                window.close_dialog(cx);
                            }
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
                                .gap_1()
                                .child(
                                    div()
                                        .text_color(colors.foreground)
                                        .child(crate::t!("workspace.color_label").to_string()),
                                )
                                .child(color_select),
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
        dialog_id.set(Some(opened_id));
    });
}

mod tree_builder;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tree::{Tree, TreeItem};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Sizable, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, SharedString, Window, div, px, relative};

use git_core::FileChange;

use crate::GitHunk;
use crate::file_order::compare_file_names;
use crate::file_order::compare_paths;

use tree_builder::*;
pub(crate) use tree_builder::{
    ChangeSection, FileTreeView, build_change_items, build_commit_items, change_expansion_ids,
    commit_expansion_ids, commit_items_all_expanded, file_action_id, file_path_from_tree_id,
    file_selection_from_item_id, path_from_file_tree_id, path_from_item_id,
    selected_file_id_for_section, selected_item_id_for_section, selected_tree_item_id,
};

pub(crate) fn render(
    app: &mut GitHunk,
    cx: &mut Context<GitHunk>,
    _window: &mut Window,
) -> impl IntoElement {
    let Some(tab) = app.active_tab() else {
        return div();
    };
    let total = tab.read(cx).changes().len();
    let reviewed = tab.read(cx).reviewed_count();
    let busy = tab.read(cx).busy.is_some();
    let working_tree_loading = tab.read(cx).is_working_tree_loading();
    let view = app.file_tree_diff.file_tree_view;
    let mut viewed = HashSet::with_capacity(reviewed.min(total));
    let mut folder_counts: HashMap<SharedString, usize> = HashMap::new();
    let mut section_counts = [0; 2];
    {
        let tab = tab.read(cx);
        for change in tab.changes() {
            for (index, section) in ChangeSection::ALL.into_iter().enumerate() {
                if !section.contains(change) {
                    continue;
                }
                section_counts[index] += 1;
                if view == FileTreeView::Tree {
                    for parent in change.path.ancestors().skip(1) {
                        if !parent.as_os_str().is_empty() {
                            let id: SharedString =
                                format!("dir:{}:{}", section.id(), parent.display()).into();
                            *folder_counts.entry(id).or_default() += 1;
                        }
                    }
                }
                if tab.is_viewed(&change.path) {
                    viewed.insert(change.path.clone());
                }
            }
        }
    }
    let colors = cx.theme().colors;
    let state = app.file_tree_diff.file_tree.clone();
    let tree_state = state.clone();
    let app_entity: Entity<GitHunk> = cx.entity();
    let view_entity = app_entity.clone();
    let tree_entity = app_entity.clone();
    let all_expanded = all_file_items_expanded(
        tab.read(cx).changes(),
        &app.file_tree_diff.expanded_tree_items,
    );
    let (view_icon, view_label) = match view {
        FileTreeView::Tree => (
            AssetIconName::FolderTree,
            crate::t!("files.list_view").to_string(),
        ),
        FileTreeView::List => (
            AssetIconName::List,
            crate::t!("files.tree_view").to_string(),
        ),
    };
    let (expansion_icon, expansion_label) = if all_expanded {
        (
            AssetIconName::ChevronsUp,
            crate::t!("files.collapse_all").to_string(),
        )
    } else {
        (
            AssetIconName::ChevronsDown,
            crate::t!("files.expand_all").to_string(),
        )
    };

    div()
        .size_full()
        .bg(colors.sidebar)
        .text_color(colors.sidebar_foreground)
        .flex()
        .flex_col()
        .child(
            div()
                .h_9()
                .flex_shrink_0()
                .px_3()
                .flex()
                .items_center()
                .gap_2()
                .border_b_1()
                .border_color(colors.sidebar_border)
                .child(if working_tree_loading {
                    div().flex_1().min_w_0().child(
                        Skeleton::new()
                            .w(px(96.0))
                            .h(px(9.0))
                            .rounded_sm()
                            .secondary(),
                    )
                } else {
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(crate::t!("files.changed_count", count = total).to_string())
                })
                .child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(
                            crate::t!("files.reviewed", reviewed = reviewed, total = total)
                                .to_string(),
                        ),
                )
                .child(
                    Button::new("refresh-changed-files")
                        .icon(Icon::new(AssetIconName::RefreshCw))
                        .xsmall()
                        .ghost()
                        .disabled(busy)
                        .accessibility_label(crate::t!("common.refresh").to_string())
                        .tooltip(crate::t!("common.refresh").to_string())
                        .on_click({
                            let refresh_entity = view_entity.clone();
                            move |_, _, cx| {
                                refresh_entity.update(cx, |app, cx| {
                                    if let Some(tab) = app.active_tab() {
                                        app.refresh_tab(tab, cx);
                                    }
                                });
                            }
                        }),
                ),
        )
        .child(
            div()
                .h_8()
                .flex_shrink_0()
                .px_2()
                .flex()
                .items_center()
                .border_b_1()
                .border_color(colors.sidebar_border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            Button::new("toggle-changed-files-view")
                                .icon(Icon::new(view_icon))
                                .xsmall()
                                .ghost()
                                .accessibility_label(view_label.clone())
                                .tooltip(view_label)
                                .on_click(move |_, _, cx| {
                                    view_entity.update(cx, |app, cx| {
                                        app.set_file_tree_view(view.toggled(), cx);
                                    });
                                }),
                        )
                        .child(
                            Button::new("toggle-all-file-items")
                                .icon(Icon::new(expansion_icon))
                                .xsmall()
                                .ghost()
                                .disabled(busy || total == 0)
                                .accessibility_label(expansion_label.clone())
                                .tooltip(expansion_label)
                                .on_click({
                                    let expansion_entity = tree_entity.clone();
                                    move |_, _, cx| {
                                        expansion_entity.update(cx, |app, cx| {
                                            app.set_all_file_items_expanded(!all_expanded, cx);
                                        });
                                    }
                                }),
                        ),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .when(working_tree_loading, |this| {
                    this.child(file_list_skeleton())
                })
                .when(!working_tree_loading, |this| {
                    this.child(Tree::new(
                        &tree_state.clone(),
                        move |_, entry, _, window, cx| {
                            let item = entry.item();
                            let id = item.id.clone();
                            let is_folder = entry.is_folder();
                            let colors = cx.theme().colors;
                            let effective_depth = entry.depth().saturating_sub(1);
                            let padding = gpui_kit::rems(0.5 * (effective_depth + 1) as f32)
                                .to_pixels(window.rem_size());
                            let disclosure = if is_folder {
                                Icon::new(if entry.is_expanded() {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                })
                                .size_3()
                                .text_color(colors.muted_foreground)
                                .into_any_element()
                            } else {
                                div().size_3().into_any_element()
                            };

                            if let Some(section) = section_from_group_id(&id) {
                                let count = section_counts[section as usize];
                                let label = match section {
                                    ChangeSection::Unstaged => {
                                        crate::t!("files.unstaged").to_string()
                                    }
                                    ChangeSection::Staged => crate::t!("files.staged").to_string(),
                                };
                                let mut actions =
                                    div().flex_shrink_0().flex().items_center().gap_1();
                                if count > 0 {
                                    let (action_label, action_icon) = match section {
                                        ChangeSection::Unstaged => (
                                            crate::t!("files.stage_all").to_string(),
                                            IconName::Plus,
                                        ),
                                        ChangeSection::Staged => (
                                            crate::t!("files.unstage_all").to_string(),
                                            IconName::Minus,
                                        ),
                                    };
                                    let operation_entity = tree_entity.clone();
                                    actions =
                                        actions.child(
                                            Button::new(match section {
                                                ChangeSection::Unstaged => "stage-all-changes",
                                                ChangeSection::Staged => "unstage-all-changes",
                                            })
                                            .icon(Icon::new(action_icon))
                                            .label(action_label.clone())
                                            .xsmall()
                                            .ghost()
                                            .disabled(busy)
                                            .loading(busy)
                                            .accessibility_label(action_label.clone())
                                            .tooltip(action_label)
                                            .on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                operation_entity.update(
                                                    cx,
                                                    |app, cx| match section {
                                                        ChangeSection::Unstaged => {
                                                            app.stage_all(cx)
                                                        }
                                                        ChangeSection::Staged => {
                                                            app.unstage_all(cx)
                                                        }
                                                    },
                                                );
                                            }),
                                        );
                                }
                                return ListItem::new(id)
                                    .accessibility_label(format!("{label} ({count})"))
                                    .h_6()
                                    .pl(padding)
                                    .pr_2()
                                    .child(
                                        div()
                                            .w_full()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .text_xs()
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .child(disclosure)
                                            .child(div().flex_1().min_w_0().truncate().child(label))
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .text_color(colors.muted_foreground)
                                                    .child(format!("({count})")),
                                            )
                                            .child(actions),
                                    );
                            }

                            let file_path = path_from_item_id(&id).filter(|_| !is_folder);
                            let section = section_from_path_id(&id);
                            let icon_color = if is_folder {
                                colors.muted_foreground
                            } else {
                                colors.foreground
                            };
                            let type_icon = if is_folder {
                                Icon::new(if entry.is_expanded() {
                                    IconName::FolderOpen
                                } else {
                                    IconName::FolderClosed
                                })
                                .size_4()
                                .text_color(icon_color)
                                .into_any_element()
                            } else {
                                Icon::new(IconName::File)
                                    .size_4()
                                    .text_color(icon_color)
                                    .into_any_element()
                            };
                            let row_group = format!("file-row:{id}");
                            let mut contents = div()
                                .group(row_group.clone())
                                .flex()
                                .flex_row()
                                .w_full()
                                .min_w_0()
                                .items_center()
                                .gap_1()
                                .child(disclosure)
                                .child(type_icon)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .text_color(icon_color)
                                        .child(item.label.clone()),
                                );
                            if let Some(path) = &file_path {
                                let section = section.expect("file row has a change section");
                                let unstage = section == ChangeSection::Staged;
                                let action_label = if unstage {
                                    crate::t!(
                                        "files.unstage_file",
                                        path = path.display().to_string()
                                    )
                                    .to_string()
                                } else {
                                    crate::t!("files.stage_file", path = path.display().to_string())
                                        .to_string()
                                };
                                let operation_entity = tree_entity.clone();
                                let operation_path = path.clone();
                                contents = contents.child(
                                    div().flex_shrink_0().child(
                                        Button::new(file_action_id(&id))
                                            .icon(Icon::new(if unstage {
                                                IconName::Minus
                                            } else {
                                                IconName::Plus
                                            }))
                                            .xsmall()
                                            .ghost()
                                            .opacity(0.)
                                            .group_hover(row_group, |this| this.opacity(1.))
                                            .focus_visible(|this| this.opacity(1.))
                                            .disabled(busy)
                                            .loading(busy)
                                            .accessibility_label(action_label.clone())
                                            .tooltip(action_label)
                                            .on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                operation_entity.update(cx, |app, cx| {
                                                    app.stage_path(
                                                        operation_path.clone(),
                                                        unstage,
                                                        cx,
                                                    );
                                                });
                                            }),
                                    ),
                                );
                            }
                            if let Some(path) = &file_path {
                                let status = ChangeStatus::for_section(
                                    section.unwrap_or(ChangeSection::Unstaged),
                                );
                                let mut trailing = div()
                                    .w_10()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(status_color(status, colors))
                                    .child(status.label());
                                if viewed.contains(path.as_path()) {
                                    trailing = trailing.child(
                                        Icon::new(IconName::Check)
                                            .size_3()
                                            .text_color(colors.success),
                                    );
                                }
                                contents = contents.child(trailing);
                            } else if let Some(count) = folder_counts.get(&id).copied() {
                                contents = contents.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(count.to_string()),
                                );
                            }
                            let accessibility = if file_path.is_some() {
                                crate::t!("files.open_file").to_string()
                            } else {
                                item.label.to_string()
                            };
                            ListItem::new(id.clone())
                                .accessibility_label(accessibility)
                                .h_6()
                                .pl(padding)
                                .pr_2()
                                .when(file_path.is_some(), |item| {
                                    let selection_entity = tree_entity.clone();
                                    let selection_tree = tree_state.clone();
                                    let selection_id = id.clone();
                                    let selection_path =
                                        file_path.clone().expect("file row has a path");
                                    let selection_staged = section == Some(ChangeSection::Staged);
                                    item.on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        selection_tree.update(cx, |tree, cx| {
                                            if let Some(index) = tree.index_of(&selection_id) {
                                                tree.set_selected_index(Some(index), cx);
                                            }
                                        });
                                        selection_entity.update(cx, |app, cx| {
                                            app.select_path(
                                                selection_path.clone(),
                                                selection_staged,
                                                cx,
                                            );
                                        });
                                    })
                                })
                                .child(contents)
                        },
                    ))
                })
                .size_full(),
        )
}

/// Placeholder rows for the changed-file list while status is still walking
/// the checkout. They stand in for the two sections the list will have.
fn file_list_skeleton() -> impl IntoElement {
    div()
        .debug_selector(|| "file-tree-loading".into())
        .size_full()
        .flex()
        .flex_col()
        .gap_1()
        .p_2()
        .child(
            div()
                .h_6()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Skeleton::new()
                        .w(px(10.0))
                        .h(px(10.0))
                        .rounded_sm()
                        .secondary(),
                )
                .child(Skeleton::new().w(px(72.0)).h(px(9.0)).rounded_sm()),
        )
        .children((0..12).map(|row| {
            let width = 0.40 + ((row * 5) % 5) as f32 * 0.08;
            div().h_6().pl(px(20.0)).pr_2().flex().items_center().child(
                Skeleton::new()
                    .w(relative(width))
                    .h(px(9.0))
                    .rounded_sm()
                    .secondary(),
            )
        }))
}

#[cfg(test)]
mod tests;

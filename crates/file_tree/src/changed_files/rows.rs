use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use githunk_core::ignore_patterns_for_path;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::tree::{TreeEntry, TreeState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, Window, div};

use crate::icon_plugin::render_tree_item_icon;
use crate::tree_builder::{ChangeSection, ChangeStatus, file_action_id, path_from_item_id};

use super::{
    FileTreeOpenWithMenuCallback, FileTreePathCallback, FileTreePathFlagCallback,
    FileTreeStringCallback, FileTreeSubmoduleConflictCallback, FileTreeWindowPathCallback,
    prepend_submodule_conflict_menu_items, status_color,
};

#[derive(Clone)]
pub(super) struct ChangeRowCallbacks {
    pub(super) busy: bool,
    pub(super) tree_state: Entity<TreeState>,
    pub(super) conflicted_paths: Rc<HashSet<PathBuf>>,
    pub(super) on_stage_path: FileTreePathFlagCallback,
    pub(super) on_stage_dir: FileTreePathFlagCallback,
    pub(super) on_select_path: FileTreePathFlagCallback,
}

pub(super) fn render_change_item_row(
    entry: &TreeEntry,
    effective_depth: usize,
    section: ChangeSection,
    ctx: &ChangeRowCallbacks,
    window: &Window,
    cx: &App,
) -> ListItem {
    let item = entry.item();
    let id = item.id.clone();
    let is_folder = entry.is_folder();
    let colors = cx.theme().colors;
    let padding = gpui_kit::rems(0.5 * (effective_depth + 1) as f32).to_pixels(window.rem_size());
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

    let item_path = path_from_item_id(&id);
    let file_path = item_path.clone().filter(|_| !is_folder);
    let folder_path = item_path.filter(|_| is_folder);
    let icon_color = if is_folder {
        colors.muted_foreground
    } else {
        colors.foreground
    };
    let is_dark = cx.theme().is_dark();
    let icon_path = if is_folder {
        folder_path.as_deref()
    } else {
        file_path.as_deref()
    };
    let type_icon = render_tree_item_icon(
        icon_path,
        is_folder,
        entry.is_expanded(),
        colors,
        is_dark,
        cx,
    );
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
                .text_color(icon_color)
                .child(item.label.clone()),
        );

    if let Some(path) = &file_path {
        let unstage = section == ChangeSection::Staged;
        let path_display = path.display().to_string();
        let action_label = if unstage {
            rust_i18n::t!("files.unstage_file", path = path_display).to_string()
        } else {
            rust_i18n::t!("files.stage_file", path = path_display).to_string()
        };
        let on_stage_path = ctx.on_stage_path.clone();
        let stage_path = path.clone();
        contents = contents.child(
            div()
                .flex_shrink_0()
                .opacity(0.0)
                .group_hover(row_group, |style| style.opacity(1.0))
                .child(
                    Button::new(file_action_id(&id))
                        .icon(Icon::new(if unstage {
                            IconName::Minus
                        } else {
                            IconName::Plus
                        }))
                        .small()
                        .ghost()
                        .disabled(ctx.busy)
                        .accessibility_label(action_label.clone())
                        .tooltip(action_label)
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            on_stage_path(stage_path.clone(), unstage, cx);
                        }),
                ),
        );
        let status =
            ChangeStatus::for_section(section, ctx.conflicted_paths.contains(path.as_path()));
        let trailing = div()
            .w_12()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_end()
            .gap_1()
            .text_color(status_color(status, colors))
            .child(status.label());
        contents = contents.child(trailing);
    } else if let Some(dir_path) = &folder_path {
        let unstage = section == ChangeSection::Staged;
        let path_display = dir_path.display().to_string();
        let action_label = if unstage {
            rust_i18n::t!("files.unstage_dir", path = path_display).to_string()
        } else {
            rust_i18n::t!("files.stage_dir", path = path_display).to_string()
        };
        let on_stage_dir = ctx.on_stage_dir.clone();
        let stage_dir = dir_path.clone();
        contents = contents.child(
            div()
                .flex_shrink_0()
                .opacity(0.0)
                .group_hover(row_group, |style| style.opacity(1.0))
                .child(
                    Button::new(file_action_id(&id))
                        .icon(Icon::new(if unstage {
                            IconName::Minus
                        } else {
                            IconName::Plus
                        }))
                        .small()
                        .ghost()
                        .disabled(ctx.busy)
                        .accessibility_label(action_label.clone())
                        .tooltip(action_label)
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            on_stage_dir(stage_dir.clone(), unstage, cx);
                        }),
                ),
        );
    }

    let accessibility = if file_path.is_some() {
        rust_i18n::t!("files.open_file").to_string()
    } else {
        item.label.to_string()
    };
    ListItem::new(id.clone())
        .accessibility_label(accessibility)
        .pl(padding)
        .pr_2()
        .when(file_path.is_some(), |item| {
            let on_select_path = ctx.on_select_path.clone();
            let selection_tree = ctx.tree_state.clone();
            let selection_id = id.clone();
            let selection_path = file_path.clone().expect("file row has a path");
            let selection_staged = section == ChangeSection::Staged;
            item.on_click(move |_, _, cx| {
                cx.stop_propagation();
                selection_tree.update(cx, |tree, cx| {
                    if let Some(index) = tree.index_of(&selection_id) {
                        tree.set_selected_index(Some(index), cx);
                    }
                });
                on_select_path(selection_path.clone(), selection_staged, cx);
            })
        })
        .child(contents)
}

#[derive(Clone)]
pub(super) struct ChangeMenuCallbacks {
    pub(super) conflicted_paths: Rc<HashSet<PathBuf>>,
    pub(super) conflicted_submodules: Rc<HashSet<PathBuf>>,
    pub(super) on_stage_path: FileTreePathFlagCallback,
    pub(super) on_stage_dir: FileTreePathFlagCallback,
    pub(super) on_stash_dir: FileTreePathCallback,
    pub(super) on_discard_path: FileTreeWindowPathCallback,
    pub(super) on_stash_path: FileTreePathCallback,
    pub(super) on_ignore_pattern: FileTreeStringCallback,
    pub(super) on_append_open_with: FileTreeOpenWithMenuCallback,
    pub(super) on_copy_path: FileTreePathCallback,
    pub(super) on_create_patch: FileTreePathFlagCallback,
    pub(super) on_delete_path: FileTreeWindowPathCallback,
    pub(super) on_resolve_submodule_conflict: FileTreeSubmoduleConflictCallback,
}

pub(super) fn build_change_item_context_menu(
    entry: &TreeEntry,
    section: ChangeSection,
    menu: PopupMenu,
    ctx: &ChangeMenuCallbacks,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let Some(menu_path) = path_from_item_id(&entry.item().id) else {
        return menu;
    };
    let selection_staged = section == ChangeSection::Staged;
    if entry.is_folder() {
        let stage_dir_label = if selection_staged {
            rust_i18n::t!("diff.unstage").to_string()
        } else {
            rust_i18n::t!("diff.stage").to_string()
        };
        let dir_has_conflict = ctx
            .conflicted_paths
            .iter()
            .any(|p| p.starts_with(&menu_path));
        let dir_pat = format!("{}/", menu_path.to_string_lossy().trim_end_matches('/'));
        let menu = menu
            .item(PopupMenuItem::new(stage_dir_label).on_click({
                let on_stage_dir = ctx.on_stage_dir.clone();
                let path = menu_path.clone();
                move |_, _, cx| on_stage_dir(path.clone(), selection_staged, cx)
            }))
            .item(
                PopupMenuItem::new(rust_i18n::t!("files.stash_dir").to_string())
                    .disabled(dir_has_conflict)
                    .on_click({
                        let on_stash_dir = ctx.on_stash_dir.clone();
                        let path = menu_path.clone();
                        move |_, _, cx| on_stash_dir(path.clone(), cx)
                    }),
            )
            .separator()
            .item(
                PopupMenuItem::new(rust_i18n::t!("files.ignore_dir", dir = &dir_pat).to_string())
                    .on_click({
                        let on_ignore = ctx.on_ignore_pattern.clone();
                        move |_, _, cx| on_ignore(dir_pat.clone(), cx)
                    }),
            )
            .separator();
        let menu = (ctx.on_append_open_with)(menu, menu_path.clone(), window, cx);
        return menu.separator().item(
            PopupMenuItem::new(rust_i18n::t!("files.copy_path").to_string()).on_click({
                let on_copy = ctx.on_copy_path.clone();
                let path = menu_path.clone();
                move |_, _, cx| on_copy(path.clone(), cx)
            }),
        );
    }

    let (exact_pat, ext_pat, dir_pat) = ignore_patterns_for_path(&menu_path);
    let file_name = menu_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&exact_pat)
        .to_owned();
    let stage_label = if selection_staged {
        rust_i18n::t!("diff.unstage").to_string()
    } else {
        rust_i18n::t!("diff.stage").to_string()
    };
    let menu = if !selection_staged && ctx.conflicted_submodules.contains(menu_path.as_path()) {
        prepend_submodule_conflict_menu_items(menu, &menu_path, &ctx.on_resolve_submodule_conflict)
    } else {
        menu
    };
    let menu = menu
        .item(PopupMenuItem::new(stage_label).on_click({
            let on_stage = ctx.on_stage_path.clone();
            let path = menu_path.clone();
            move |_, _, cx| on_stage(path.clone(), selection_staged, cx)
        }))
        .item(
            PopupMenuItem::new(rust_i18n::t!("files.discard_changes").to_string()).on_click({
                let on_discard = ctx.on_discard_path.clone();
                let path = menu_path.clone();
                move |_, window, cx| on_discard(path.clone(), window, cx)
            }),
        )
        .submenu(rust_i18n::t!("files.ignore").to_string(), window, cx, {
            let on_ignore_sub = ctx.on_ignore_pattern.clone();
            move |sub: PopupMenu, _, _| {
                let mut sub = sub.item(
                    PopupMenuItem::new(
                        rust_i18n::t!("files.ignore_file", name = &file_name).to_string(),
                    )
                    .on_click({
                        let on_ignore = on_ignore_sub.clone();
                        let pat = exact_pat.clone();
                        move |_, _, cx| on_ignore(pat.clone(), cx)
                    }),
                );
                if let Some(ext) = ext_pat.clone() {
                    sub = sub.item(
                        PopupMenuItem::new(
                            rust_i18n::t!("files.ignore_ext", ext = &ext).to_string(),
                        )
                        .on_click({
                            let on_ignore = on_ignore_sub.clone();
                            move |_, _, cx| on_ignore(ext.clone(), cx)
                        }),
                    );
                }
                if let Some(dir) = dir_pat.clone() {
                    sub = sub.item(
                        PopupMenuItem::new(
                            rust_i18n::t!("files.ignore_dir", dir = &dir).to_string(),
                        )
                        .on_click({
                            let on_ignore = on_ignore_sub.clone();
                            move |_, _, cx| on_ignore(dir.clone(), cx)
                        }),
                    );
                }
                sub
            }
        })
        .item(
            PopupMenuItem::new(rust_i18n::t!("files.stash_file").to_string()).on_click({
                let on_stash = ctx.on_stash_path.clone();
                let path = menu_path.clone();
                move |_, _, cx| on_stash(path.clone(), cx)
            }),
        )
        .separator();
    let menu = (ctx.on_append_open_with)(menu, menu_path.clone(), window, cx);
    menu.separator()
        .item(
            PopupMenuItem::new(rust_i18n::t!("files.copy_path").to_string()).on_click({
                let on_copy = ctx.on_copy_path.clone();
                let path = menu_path.clone();
                move |_, _, cx| on_copy(path.clone(), cx)
            }),
        )
        .item(
            PopupMenuItem::new(rust_i18n::t!("files.create_patch").to_string()).on_click({
                let on_patch = ctx.on_create_patch.clone();
                let path = menu_path.clone();
                move |_, _, cx| on_patch(path.clone(), selection_staged, cx)
            }),
        )
        .separator()
        .item(
            PopupMenuItem::new(rust_i18n::t!("files.delete_file").to_string()).on_click({
                let on_delete = ctx.on_delete_path.clone();
                let path = menu_path.clone();
                move |_, window, cx| on_delete(path.clone(), window, cx)
            }),
        )
}

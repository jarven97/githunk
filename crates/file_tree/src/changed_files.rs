use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use githunk_git_core::{FileChange, SubmoduleConflictResolution, ignore_patterns_for_path};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tree::{Tree, TreeState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Sizable, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, SharedString, Window, div, px, relative};

use crate::language_icons::file_icon_for_path;
use crate::tree_builder::{
    ChangeSection, ChangeStatus, ChangedFilesIndex, FileTreeView, file_action_id,
    path_from_item_id, section_from_empty_id, section_from_group_id, section_from_path_id,
};

pub type FileTreeActionCallback = Rc<dyn Fn(&mut App)>;
pub type FileTreeWindowActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type FileTreeViewCallback = Rc<dyn Fn(FileTreeView, &mut App)>;
pub type FileTreeBoolCallback = Rc<dyn Fn(bool, &mut App)>;
pub type FileTreePathCallback = Rc<dyn Fn(PathBuf, &mut App)>;
pub type FileTreeWindowPathCallback = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;
pub type FileTreePathFlagCallback = Rc<dyn Fn(PathBuf, bool, &mut App)>;
pub type FileTreeStringCallback = Rc<dyn Fn(String, &mut App)>;
pub type FileTreeSubmoduleConflictCallback =
    Rc<dyn Fn(PathBuf, SubmoduleConflictResolution, &mut App)>;

pub struct FileTreeProps<'a> {
    pub changes: &'a [FileChange],
    pub submodules: &'a [String],
    pub in_conflict: bool,
    pub index: Arc<ChangedFilesIndex>,
    pub reviewed_paths: Arc<HashSet<PathBuf>>,
    pub reviewed_count: usize,
    pub busy: bool,
    pub staging_all: bool,
    pub unstaging_all: bool,
    pub discarding_all: bool,
    pub working_tree_loading: bool,
    pub tree: Entity<TreeState>,
    pub view: FileTreeView,
    pub expanded_tree_items: &'a HashSet<SharedString>,
}

pub struct FileTreeCallbacks {
    pub on_refresh: FileTreeActionCallback,
    pub on_set_view: FileTreeViewCallback,
    pub on_set_all_expanded: FileTreeBoolCallback,
    pub on_stage_all: FileTreeActionCallback,
    pub on_unstage_all: FileTreeActionCallback,
    pub on_discard_all: FileTreeWindowActionCallback,
    pub on_stage_path: FileTreePathFlagCallback,
    pub on_stage_dir: FileTreePathFlagCallback,
    pub on_select_path: FileTreePathFlagCallback,
    pub on_discard_path: FileTreeWindowPathCallback,
    pub on_stash_path: FileTreePathCallback,
    pub on_stash_dir: FileTreePathCallback,
    pub on_ignore_pattern: FileTreeStringCallback,
    pub on_open_default: FileTreePathCallback,
    pub on_show_in_finder: FileTreePathCallback,
    pub on_copy_path: FileTreePathCallback,
    pub on_create_patch: FileTreePathFlagCallback,
    pub on_delete_path: FileTreeWindowPathCallback,
    pub on_resolve_submodule_conflict: FileTreeSubmoduleConflictCallback,
}

pub fn render_changed_files(
    props: FileTreeProps<'_>,
    callbacks: FileTreeCallbacks,
    cx: &App,
) -> impl IntoElement {
    let total = props.changes.len();
    let busy = props.busy;
    let staging_all = props.staging_all;
    let unstaging_all = props.unstaging_all;
    let discarding_all = props.discarding_all;
    let working_tree_loading = props.working_tree_loading;
    let view = props.view;
    let in_conflict = props.in_conflict;
    let (conflicted_paths, conflicted_submodules) = conflict_sets(props.changes, props.submodules);
    let viewed = Arc::clone(&props.reviewed_paths);
    let index = Arc::clone(&props.index);
    let section_counts = [index.unstaged_count, index.staged_count];

    let colors = cx.theme().colors;
    let tree_state = props.tree;
    let all_expanded = index.all_expanded;
    let (view_icon, view_label) = match view {
        FileTreeView::Tree => (
            AssetIconName::FolderTree,
            rust_i18n::t!("files.list_view").to_string(),
        ),
        FileTreeView::List => (
            AssetIconName::List,
            rust_i18n::t!("files.tree_view").to_string(),
        ),
    };
    let (expansion_icon, expansion_label) = if all_expanded {
        (
            AssetIconName::ChevronsUp,
            rust_i18n::t!("files.collapse_all").to_string(),
        )
    } else {
        (
            AssetIconName::ChevronsDown,
            rust_i18n::t!("files.expand_all").to_string(),
        )
    };
    let on_refresh = callbacks.on_refresh;
    let on_set_view = callbacks.on_set_view;
    let on_set_all_expanded = callbacks.on_set_all_expanded;
    let on_stage_all = callbacks.on_stage_all;
    let on_unstage_all = callbacks.on_unstage_all;
    let on_discard_all = callbacks.on_discard_all;
    let on_stage_path = callbacks.on_stage_path;
    let on_stage_dir = callbacks.on_stage_dir;
    let on_select_path = callbacks.on_select_path;
    let on_discard_path = callbacks.on_discard_path;
    let on_stash_path = callbacks.on_stash_path;
    let on_stash_dir = callbacks.on_stash_dir;
    let on_ignore_pattern = callbacks.on_ignore_pattern;
    let on_open_default = callbacks.on_open_default;
    let on_show_in_finder = callbacks.on_show_in_finder;
    let on_copy_path = callbacks.on_copy_path;
    let on_create_patch = callbacks.on_create_patch;
    let on_delete_path = callbacks.on_delete_path;

    let _ = on_refresh;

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
                            .h(px(12.0))
                            .rounded_sm()
                            .secondary(),
                    )
                } else {
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(rust_i18n::t!("files.changed_count", count = total).to_string())
                })
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_0p5()
                        .child(
                            Button::new("toggle-changed-files-view")
                                .icon(Icon::new(view_icon))
                                .small()
                                .ghost()
                                .accessibility_label(view_label.clone())
                                .tooltip(view_label)
                                .on_click(move |_, _, cx| on_set_view(view.toggled(), cx)),
                        )
                        .child(
                            Button::new("toggle-all-file-items")
                                .icon(Icon::new(expansion_icon))
                                .small()
                                .ghost()
                                .disabled(busy || total == 0)
                                .accessibility_label(expansion_label.clone())
                                .tooltip(expansion_label)
                                .on_click(move |_, _, cx| on_set_all_expanded(!all_expanded, cx)),
                        )
                        .child(
                            Button::new("discard-all-changes")
                                .icon(Icon::new(AssetIconName::Trash))
                                .small()
                                .ghost()
                                .loading(discarding_all)
                                .disabled(busy || total == 0)
                                .accessibility_label(rust_i18n::t!("files.discard_all").to_string())
                                .tooltip(rust_i18n::t!("files.discard_all").to_string())
                                .on_click(move |_, window, cx| on_discard_all(window, cx)),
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
                    let on_stage_all_menu = on_stage_all.clone();
                    let on_unstage_all_menu = on_unstage_all.clone();
                    let on_stage_menu = on_stage_path.clone();
                    let on_stage_dir_row = on_stage_dir.clone();
                    let on_stage_dir_menu = on_stage_dir.clone();
                    let on_stash_dir_menu = on_stash_dir.clone();
                    let on_resolve_submodule_menu = callbacks.on_resolve_submodule_conflict.clone();
                    let row_conflicted_paths = Rc::clone(&conflicted_paths);
                    let menu_conflicted_paths = Rc::clone(&conflicted_paths);
                    let menu_conflicted_submodules = Rc::clone(&conflicted_submodules);
                    this.child(
                        Tree::new(&tree_state.clone(), move |_, entry, _, window, cx| {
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
                                let label = section_title(section, in_conflict);
                                let mut actions =
                                    div().flex_shrink_0().flex().items_center().gap_1();
                                if count > 0 {
                                    let (action_id, action_label, action_icon, action_loading) =
                                        match section {
                                            ChangeSection::Unstaged => (
                                                "stage-all-changes",
                                                rust_i18n::t!("files.stage_all").to_string(),
                                                IconName::Plus,
                                                staging_all,
                                            ),
                                            ChangeSection::Staged => (
                                                "unstage-all-changes",
                                                rust_i18n::t!("files.unstage_all").to_string(),
                                                IconName::Minus,
                                                unstaging_all,
                                            ),
                                        };
                                    let on_stage_all = on_stage_all.clone();
                                    let on_unstage_all = on_unstage_all.clone();
                                    actions = actions.child(
                                        Button::new(action_id)
                                            .icon(Icon::new(action_icon))
                                            .small()
                                            .ghost()
                                            .loading(action_loading)
                                            .disabled(busy)
                                            .accessibility_label(action_label.clone())
                                            .tooltip(action_label)
                                            .on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                match section {
                                                    ChangeSection::Unstaged => on_stage_all(cx),
                                                    ChangeSection::Staged => on_unstage_all(cx),
                                                }
                                            }),
                                    );
                                }
                                return ListItem::new(id)
                                    .accessibility_label(format!("{label} ({count})"))
                                    .h_8()
                                    .px_2()
                                    .bg(colors.muted.opacity(0.42))
                                    .border_y_1()
                                    .border_color(colors.sidebar_border)
                                    .child(
                                        div()
                                            .w_full()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .child(disclosure)
                                            .child(div().flex_1().min_w_0().truncate().child(label))
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_xs()
                                                    .bg(colors.background.opacity(0.65))
                                                    .text_xs()
                                                    .text_color(colors.muted_foreground)
                                                    .child(count.to_string()),
                                            )
                                            .child(actions),
                                    );
                            }

                            if let Some(section) = section_from_empty_id(&id) {
                                let empty_label = section_empty_title(section, in_conflict);
                                return ListItem::new(id)
                                    .disabled(true)
                                    .h_10()
                                    .pl(padding)
                                    .pr_2()
                                    .child(
                                        div()
                                            .w_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_xs()
                                            .text_color(colors.muted_foreground.opacity(0.8))
                                            .child(empty_label),
                                    );
                            }

                            let item_path = path_from_item_id(&id);
                            let file_path = item_path.clone().filter(|_| !is_folder);
                            let folder_path = item_path.filter(|_| is_folder);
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
                            } else if let Some(path) = &file_path {
                                let spec = file_icon_for_path(path);
                                Icon::new(spec.icon)
                                    .size_4()
                                    .text_color(spec.accent.color(colors))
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
                                        .text_color(icon_color)
                                        .child(item.label.clone()),
                                );
                            if let Some(path) = &file_path {
                                let section = section.expect("file row has a change section");
                                let unstage = section == ChangeSection::Staged;
                                let path_display = path.display().to_string();
                                let action_label = if unstage {
                                    rust_i18n::t!("files.unstage_file", path = path_display)
                                        .to_string()
                                } else {
                                    rust_i18n::t!("files.stage_file", path = path_display)
                                        .to_string()
                                };
                                let on_stage_path = on_stage_path.clone();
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
                                                .disabled(busy)
                                                .accessibility_label(action_label.clone())
                                                .tooltip(action_label)
                                                .on_click(move |_, _, cx| {
                                                    cx.stop_propagation();
                                                    on_stage_path(stage_path.clone(), unstage, cx);
                                                }),
                                        ),
                                );
                            } else if let Some(dir_path) = &folder_path
                                && let Some(section) = section
                            {
                                let unstage = section == ChangeSection::Staged;
                                let path_display = dir_path.display().to_string();
                                let action_label = if unstage {
                                    rust_i18n::t!("files.unstage_dir", path = path_display)
                                        .to_string()
                                } else {
                                    rust_i18n::t!("files.stage_dir", path = path_display)
                                        .to_string()
                                };
                                let on_stage_dir = on_stage_dir_row.clone();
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
                                                .disabled(busy)
                                                .accessibility_label(action_label.clone())
                                                .tooltip(action_label)
                                                .on_click(move |_, _, cx| {
                                                    cx.stop_propagation();
                                                    on_stage_dir(stage_dir.clone(), unstage, cx);
                                                }),
                                        ),
                                );
                            }
                            if let Some(path) = &file_path {
                                let status = ChangeStatus::for_section(
                                    section.unwrap_or(ChangeSection::Unstaged),
                                    row_conflicted_paths.contains(path.as_path()),
                                );
                                let mut trailing = div()
                                    .w_12()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .gap_1()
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
                                    let on_select_path = on_select_path.clone();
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
                                        on_select_path(
                                            selection_path.clone(),
                                            selection_staged,
                                            cx,
                                        );
                                    })
                                })
                                .child(contents)
                        })
                        .context_menu({
                            let on_discard_menu = on_discard_path.clone();
                            let on_stash_menu = on_stash_path.clone();
                            let on_ignore_menu = on_ignore_pattern.clone();
                            let on_open_menu = on_open_default.clone();
                            let on_finder_menu = on_show_in_finder.clone();
                            let on_copy_menu = on_copy_path.clone();
                            let on_patch_menu = on_create_patch.clone();
                            let on_delete_menu = on_delete_path.clone();
                            move |_, entry, menu, window, cx| {
                                let id = &entry.item().id;
                                if let Some(section) = section_from_group_id(id) {
                                    let count = section_counts[section as usize];
                                    if count == 0 {
                                        return menu;
                                    }
                                    return match section {
                                        ChangeSection::Unstaged => {
                                            menu.item(
                                                PopupMenuItem::new(
                                                    rust_i18n::t!("files.stage_all").to_string(),
                                                )
                                                .on_click({
                                                    let on_stage_all = on_stage_all_menu.clone();
                                                    move |_, _, cx| on_stage_all(cx)
                                                }),
                                            )
                                        }
                                        ChangeSection::Staged => {
                                            menu.item(
                                                PopupMenuItem::new(
                                                    rust_i18n::t!("files.unstage_all").to_string(),
                                                )
                                                .on_click({
                                                    let on_unstage_all =
                                                        on_unstage_all_menu.clone();
                                                    move |_, _, cx| on_unstage_all(cx)
                                                }),
                                            )
                                        }
                                    };
                                }
                                let Some(menu_path) = path_from_item_id(id) else {
                                    return menu;
                                };
                                if entry.is_folder() {
                                    let selection_staged =
                                        section_from_path_id(id) == Some(ChangeSection::Staged);
                                    let stage_dir_label = if selection_staged {
                                        rust_i18n::t!("diff.unstage").to_string()
                                    } else {
                                        rust_i18n::t!("diff.stage").to_string()
                                    };
                                    let dir_has_conflict = menu_conflicted_paths
                                        .iter()
                                        .any(|p| p.starts_with(&menu_path));
                                    let dir_pat = format!(
                                        "{}/",
                                        menu_path.to_string_lossy().trim_end_matches('/')
                                    );
                                    return menu
                                        .item(PopupMenuItem::new(stage_dir_label).on_click({
                                            let on_stage_dir = on_stage_dir_menu.clone();
                                            let path = menu_path.clone();
                                            move |_, _, cx| {
                                                on_stage_dir(path.clone(), selection_staged, cx)
                                            }
                                        }))
                                        .item(
                                            PopupMenuItem::new(
                                                rust_i18n::t!("files.stash_dir").to_string(),
                                            )
                                            .disabled(dir_has_conflict)
                                            .on_click(
                                                {
                                                    let on_stash_dir = on_stash_dir_menu.clone();
                                                    let path = menu_path.clone();
                                                    move |_, _, cx| on_stash_dir(path.clone(), cx)
                                                },
                                            ),
                                        )
                                        .separator()
                                        .item(
                                            PopupMenuItem::new(
                                                rust_i18n::t!("files.ignore_dir", dir = &dir_pat)
                                                    .to_string(),
                                            )
                                            .on_click(
                                                {
                                                    let on_ignore = on_ignore_menu.clone();
                                                    move |_, _, cx| on_ignore(dir_pat.clone(), cx)
                                                },
                                            ),
                                        )
                                        .separator()
                                        .item(
                                            PopupMenuItem::new(
                                                rust_i18n::t!("files.open_default").to_string(),
                                            )
                                            .on_click(
                                                {
                                                    let on_open = on_open_menu.clone();
                                                    let path = menu_path.clone();
                                                    move |_, _, cx| on_open(path.clone(), cx)
                                                },
                                            ),
                                        )
                                        .item(
                                            PopupMenuItem::new(
                                                rust_i18n::t!("files.show_in_finder").to_string(),
                                            )
                                            .on_click(
                                                {
                                                    let on_finder = on_finder_menu.clone();
                                                    let path = menu_path.clone();
                                                    move |_, _, cx| on_finder(path.clone(), cx)
                                                },
                                            ),
                                        )
                                        .separator()
                                        .item(
                                            PopupMenuItem::new(
                                                rust_i18n::t!("files.copy_path").to_string(),
                                            )
                                            .on_click(
                                                {
                                                    let on_copy = on_copy_menu.clone();
                                                    let path = menu_path.clone();
                                                    move |_, _, cx| on_copy(path.clone(), cx)
                                                },
                                            ),
                                        );
                                }
                                let selection_staged =
                                    section_from_path_id(id) == Some(ChangeSection::Staged);
                                let (exact_pat, ext_pat, dir_pat) =
                                    ignore_patterns_for_path(&menu_path);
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
                                let menu = if !selection_staged
                                    && menu_conflicted_submodules.contains(menu_path.as_path())
                                {
                                    prepend_submodule_conflict_menu_items(
                                        menu,
                                        &menu_path,
                                        &on_resolve_submodule_menu,
                                    )
                                } else {
                                    menu
                                };
                                menu.item(PopupMenuItem::new(stage_label).on_click({
                                    let on_stage = on_stage_menu.clone();
                                    let path = menu_path.clone();
                                    move |_, _, cx| on_stage(path.clone(), selection_staged, cx)
                                }))
                                .item(
                                    PopupMenuItem::new(
                                        rust_i18n::t!("files.discard_changes").to_string(),
                                    )
                                    .on_click({
                                        let on_discard = on_discard_menu.clone();
                                        let path = menu_path.clone();
                                        move |_, window, cx| on_discard(path.clone(), window, cx)
                                    }),
                                )
                                .submenu(rust_i18n::t!("files.ignore").to_string(), window, cx, {
                                    let on_ignore_sub = on_ignore_menu.clone();
                                    move |sub: PopupMenu, _, _| {
                                        let mut sub =
                                            sub.item(
                                                PopupMenuItem::new(
                                                    rust_i18n::t!(
                                                        "files.ignore_file",
                                                        name = &file_name
                                                    )
                                                    .to_string(),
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
                                                    rust_i18n::t!("files.ignore_ext", ext = &ext)
                                                        .to_string(),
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
                                                    rust_i18n::t!("files.ignore_dir", dir = &dir)
                                                        .to_string(),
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
                                    PopupMenuItem::new(
                                        rust_i18n::t!("files.stash_file").to_string(),
                                    )
                                    .on_click({
                                        let on_stash = on_stash_menu.clone();
                                        let path = menu_path.clone();
                                        move |_, _, cx| on_stash(path.clone(), cx)
                                    }),
                                )
                                .separator()
                                .item(
                                    PopupMenuItem::new(
                                        rust_i18n::t!("files.open_default").to_string(),
                                    )
                                    .on_click({
                                        let on_open = on_open_menu.clone();
                                        let path = menu_path.clone();
                                        move |_, _, cx| on_open(path.clone(), cx)
                                    }),
                                )
                                .item(
                                    PopupMenuItem::new(
                                        rust_i18n::t!("files.show_in_finder").to_string(),
                                    )
                                    .on_click({
                                        let on_finder = on_finder_menu.clone();
                                        let path = menu_path.clone();
                                        move |_, _, cx| on_finder(path.clone(), cx)
                                    }),
                                )
                                .separator()
                                .item(
                                    PopupMenuItem::new(
                                        rust_i18n::t!("files.copy_path").to_string(),
                                    )
                                    .on_click({
                                        let on_copy = on_copy_menu.clone();
                                        let path = menu_path.clone();
                                        move |_, _, cx| on_copy(path.clone(), cx)
                                    }),
                                )
                                .item(
                                    PopupMenuItem::new(
                                        rust_i18n::t!("files.create_patch").to_string(),
                                    )
                                    .on_click({
                                        let on_patch = on_patch_menu.clone();
                                        let path = menu_path.clone();
                                        move |_, _, cx| on_patch(path.clone(), selection_staged, cx)
                                    }),
                                )
                                .separator()
                                .item(
                                    PopupMenuItem::new(
                                        rust_i18n::t!("files.delete_file").to_string(),
                                    )
                                    .on_click({
                                        let on_delete = on_delete_menu.clone();
                                        let path = menu_path.clone();
                                        move |_, window, cx| on_delete(path.clone(), window, cx)
                                    }),
                                )
                            }
                        })
                        .size_full(),
                    )
                }),
        )
}

fn status_color(status: ChangeStatus, colors: ThemeColor) -> gpui_kit::Hsla {
    match status {
        ChangeStatus::Staged => colors.success,
        ChangeStatus::Unstaged => colors.warning,
        ChangeStatus::Conflicted => colors.danger,
    }
}

fn section_title(section: ChangeSection, in_conflict: bool) -> String {
    match (section, in_conflict) {
        (ChangeSection::Unstaged, true) => rust_i18n::t!("files.conflicted").to_string(),
        (ChangeSection::Staged, true) => rust_i18n::t!("files.resolved").to_string(),
        (ChangeSection::Unstaged, false) => rust_i18n::t!("files.unstaged").to_string(),
        (ChangeSection::Staged, false) => rust_i18n::t!("files.staged").to_string(),
    }
}

fn section_empty_title(section: ChangeSection, in_conflict: bool) -> String {
    match (section, in_conflict) {
        (ChangeSection::Unstaged, true) => rust_i18n::t!("files.empty_conflicted").to_string(),
        (ChangeSection::Staged, true) => rust_i18n::t!("files.empty_resolved").to_string(),
        (ChangeSection::Unstaged, false) => rust_i18n::t!("files.empty_unstaged").to_string(),
        (ChangeSection::Staged, false) => rust_i18n::t!("files.empty_staged").to_string(),
    }
}

fn conflict_sets(
    changes: &[FileChange],
    submodules: &[String],
) -> (Rc<HashSet<PathBuf>>, Rc<HashSet<PathBuf>>) {
    let mut conflicted_paths = HashSet::new();
    let mut conflicted_submodules = HashSet::new();
    let submodule_set: HashSet<&Path> = submodules.iter().map(Path::new).collect();
    for change in changes {
        if change.is_conflict() {
            conflicted_paths.insert(change.path.clone());
            if submodule_set.contains(change.path.as_path()) {
                conflicted_submodules.insert(change.path.clone());
            }
        }
    }
    (Rc::new(conflicted_paths), Rc::new(conflicted_submodules))
}

fn prepend_submodule_conflict_menu_items(
    menu: PopupMenu,
    path: &Path,
    on_resolve: &FileTreeSubmoduleConflictCallback,
) -> PopupMenu {
    menu.item(
        PopupMenuItem::new(rust_i18n::t!("conflict.accept_current").to_string()).on_click({
            let on_resolve = on_resolve.clone();
            let path = path.to_path_buf();
            move |_, _, cx| on_resolve(path.clone(), SubmoduleConflictResolution::Current, cx)
        }),
    )
    .item(
        PopupMenuItem::new(rust_i18n::t!("conflict.accept_incoming").to_string()).on_click({
            let on_resolve = on_resolve.clone();
            let path = path.to_path_buf();
            move |_, _, cx| on_resolve(path.clone(), SubmoduleConflictResolution::Incoming, cx)
        }),
    )
    .item(
        PopupMenuItem::new(rust_i18n::t!("conflict.submodule_use_worktree").to_string()).on_click(
            {
                let on_resolve = on_resolve.clone();
                let path = path.to_path_buf();
                move |_, _, cx| {
                    on_resolve(path.clone(), SubmoduleConflictResolution::WorkingTree, cx)
                }
            },
        ),
    )
    .separator()
}

pub fn render_changed_files_toolbar(
    props: &FileTreeProps<'_>,
    callbacks: &FileTreeCallbacks,
    cx: &App,
) -> gpui_kit::AnyElement {
    let total = props.changes.len();
    let busy = props.busy;
    let working_tree_loading = props.working_tree_loading;
    let view = props.view;
    let colors = cx.theme().colors;
    let all_expanded = props.index.all_expanded;
    let (view_icon, view_label) = match view {
        FileTreeView::Tree => (
            AssetIconName::FolderTree,
            rust_i18n::t!("files.list_view").to_string(),
        ),
        FileTreeView::List => (
            AssetIconName::List,
            rust_i18n::t!("files.tree_view").to_string(),
        ),
    };
    let (expansion_icon, expansion_label) = if all_expanded {
        (
            AssetIconName::ChevronsUp,
            rust_i18n::t!("files.collapse_all").to_string(),
        )
    } else {
        (
            AssetIconName::ChevronsDown,
            rust_i18n::t!("files.expand_all").to_string(),
        )
    };
    let on_set_view = callbacks.on_set_view.clone();
    let on_set_all_expanded = callbacks.on_set_all_expanded.clone();
    let on_discard_all = callbacks.on_discard_all.clone();

    div()
        .h_9()
        .flex_shrink_0()
        .px_3()
        .flex()
        .items_center()
        .gap_2()
        .bg(colors.sidebar)
        .text_color(colors.sidebar_foreground)
        .border_b_1()
        .border_color(colors.sidebar_border)
        .child(if working_tree_loading {
            div().flex_1().min_w_0().child(
                Skeleton::new()
                    .w(px(96.0))
                    .h(px(12.0))
                    .rounded_sm()
                    .secondary(),
            )
        } else {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .child(rust_i18n::t!("files.changed_count", count = total).to_string())
        })
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_0p5()
                .child(
                    Button::new("toggle-changed-files-view")
                        .icon(Icon::new(view_icon))
                        .small()
                        .ghost()
                        .accessibility_label(view_label.clone())
                        .tooltip(view_label)
                        .on_click(move |_, _, cx| on_set_view(view.toggled(), cx)),
                )
                .child(
                    Button::new("toggle-all-file-items")
                        .icon(Icon::new(expansion_icon))
                        .small()
                        .ghost()
                        .disabled(busy || total == 0)
                        .accessibility_label(expansion_label.clone())
                        .tooltip(expansion_label)
                        .on_click(move |_, _, cx| on_set_all_expanded(!all_expanded, cx)),
                )
                .child(
                    Button::new("discard-all-changes")
                        .icon(Icon::new(AssetIconName::Trash))
                        .small()
                        .ghost()
                        .loading(props.discarding_all)
                        .disabled(busy || total == 0)
                        .accessibility_label(rust_i18n::t!("files.discard_all").to_string())
                        .tooltip(rust_i18n::t!("files.discard_all").to_string())
                        .on_click(move |_, window, cx| on_discard_all(window, cx)),
                ),
        )
        .into_any_element()
}

pub fn render_change_section_header(
    section: ChangeSection,
    expanded: bool,
    on_toggle_expanded: FileTreeActionCallback,
    props: &FileTreeProps<'_>,
    callbacks: &FileTreeCallbacks,
    cx: &App,
) -> gpui_kit::AnyElement {
    let colors = cx.theme().colors;
    let busy = props.busy;
    let count = props.index.section_count(section);
    let in_conflict = props.in_conflict;

    let label = section_title(section, in_conflict);
    let mut actions = div().flex_shrink_0().flex().items_center().gap_1();
    if count > 0 {
        let (action_id, action_label, action_icon, action_loading) = match section {
            ChangeSection::Unstaged => (
                "stage-all-changes",
                rust_i18n::t!("files.stage_all").to_string(),
                IconName::Plus,
                props.staging_all,
            ),
            ChangeSection::Staged => (
                "unstage-all-changes",
                rust_i18n::t!("files.unstage_all").to_string(),
                IconName::Minus,
                props.unstaging_all,
            ),
        };
        let on_stage_all = callbacks.on_stage_all.clone();
        let on_unstage_all = callbacks.on_unstage_all.clone();
        actions = actions.child(
            Button::new(action_id)
                .icon(Icon::new(action_icon))
                .small()
                .ghost()
                .loading(action_loading)
                .disabled(busy)
                .accessibility_label(action_label.clone())
                .tooltip(action_label)
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    match section {
                        ChangeSection::Unstaged => on_stage_all(cx),
                        ChangeSection::Staged => on_unstage_all(cx),
                    }
                }),
        );
    }

    div()
        .id(SharedString::from(format!(
            "section-pane-header:{}",
            section.id()
        )))
        .debug_selector(move || format!("section-pane-header-{}", section.id()))
        .h_9()
        .w_full()
        .flex_shrink_0()
        .px_2()
        .bg(colors.sidebar)
        .cursor_pointer()
        .hover(|s| s.bg(colors.list_hover.opacity(0.45)))
        .on_click(move |_, _, cx| on_toggle_expanded(cx))
        .flex()
        .items_center()
        .gap_1p5()
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .child(
            Icon::new(if expanded {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .size_3p5()
            .flex_shrink_0()
            .text_color(colors.muted_foreground),
        )
        .child(div().flex_1().min_w_0().truncate().child(label))
        .child(
            div()
                .flex_shrink_0()
                .px_1p5()
                .py_0p5()
                .rounded_xs()
                .bg(colors.background.opacity(0.65))
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(count.to_string()),
        )
        .child(actions)
        .into_any_element()
}

pub fn render_change_section_body(
    section: ChangeSection,
    props: &FileTreeProps<'_>,
    tree_state: Entity<TreeState>,
    callbacks: &FileTreeCallbacks,
    cx: &App,
) -> gpui_kit::AnyElement {
    let colors = cx.theme().colors;
    let busy = props.busy;
    let working_tree_loading = props.working_tree_loading;
    let viewed = Arc::clone(&props.reviewed_paths);
    let count = props.index.section_count(section);
    let in_conflict = props.in_conflict;
    let (conflicted_paths, conflicted_submodules) = conflict_sets(props.changes, props.submodules);

    if working_tree_loading {
        file_list_skeleton().into_any_element()
    } else if count == 0 {
        let empty_label = section_empty_title(section, in_conflict);
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .px_3()
            .text_xs()
            .text_color(colors.muted_foreground.opacity(0.8))
            .child(empty_label)
            .into_any_element()
    } else {
        let on_stage_path = callbacks.on_stage_path.clone();
        let on_stage_dir = callbacks.on_stage_dir.clone();
        let on_stage_dir_menu = on_stage_dir.clone();
        let on_stash_dir_menu = callbacks.on_stash_dir.clone();
        let on_select_path = callbacks.on_select_path.clone();
        let on_stage_menu = on_stage_path.clone();
        let on_discard_menu = callbacks.on_discard_path.clone();
        let on_stash_menu = callbacks.on_stash_path.clone();
        let on_ignore_menu = callbacks.on_ignore_pattern.clone();
        let on_open_menu = callbacks.on_open_default.clone();
        let on_finder_menu = callbacks.on_show_in_finder.clone();
        let on_copy_menu = callbacks.on_copy_path.clone();
        let on_patch_menu = callbacks.on_create_patch.clone();
        let on_delete_menu = callbacks.on_delete_path.clone();
        let on_resolve_submodule_menu = callbacks.on_resolve_submodule_conflict.clone();
        let row_conflicted_paths = Rc::clone(&conflicted_paths);
        let menu_conflicted_paths = Rc::clone(&conflicted_paths);
        let menu_conflicted_submodules = Rc::clone(&conflicted_submodules);
        let tree_for_click = tree_state.clone();

        Tree::new(&tree_state, move |_, entry, _, window, cx| {
            let item = entry.item();
            let id = item.id.clone();
            let is_folder = entry.is_folder();
            let colors = cx.theme().colors;
            let padding =
                gpui_kit::rems(0.5 * (entry.depth() + 1) as f32).to_pixels(window.rem_size());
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
            let type_icon = if is_folder {
                Icon::new(if entry.is_expanded() {
                    IconName::FolderOpen
                } else {
                    IconName::FolderClosed
                })
                .size_4()
                .text_color(icon_color)
                .into_any_element()
            } else if let Some(path) = &file_path {
                let spec = file_icon_for_path(path);
                Icon::new(spec.icon)
                    .size_4()
                    .text_color(spec.accent.color(colors))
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
                let on_stage_path = on_stage_path.clone();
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
                                .disabled(busy)
                                .accessibility_label(action_label.clone())
                                .tooltip(action_label)
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    on_stage_path(stage_path.clone(), unstage, cx);
                                }),
                        ),
                );
                let status = ChangeStatus::for_section(
                    section,
                    row_conflicted_paths.contains(path.as_path()),
                );
                let mut trailing = div()
                    .w_12()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_1()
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
            } else if let Some(dir_path) = &folder_path {
                let unstage = section == ChangeSection::Staged;
                let path_display = dir_path.display().to_string();
                let action_label = if unstage {
                    rust_i18n::t!("files.unstage_dir", path = path_display).to_string()
                } else {
                    rust_i18n::t!("files.stage_dir", path = path_display).to_string()
                };
                let on_stage_dir = on_stage_dir.clone();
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
                                .disabled(busy)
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
                    let on_select_path = on_select_path.clone();
                    let selection_tree = tree_for_click.clone();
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
        })
        .context_menu(move |_, entry, menu, window, cx| {
            let id = &entry.item().id;
            let Some(menu_path) = path_from_item_id(id) else {
                return menu;
            };
            if entry.is_folder() {
                let selection_staged = section == ChangeSection::Staged;
                let stage_dir_label = if selection_staged {
                    rust_i18n::t!("diff.unstage").to_string()
                } else {
                    rust_i18n::t!("diff.stage").to_string()
                };
                let dir_has_conflict = menu_conflicted_paths
                    .iter()
                    .any(|p| p.starts_with(&menu_path));
                let dir_pat = format!("{}/", menu_path.to_string_lossy().trim_end_matches('/'));
                return menu
                    .item(PopupMenuItem::new(stage_dir_label).on_click({
                        let on_stage_dir = on_stage_dir_menu.clone();
                        let path = menu_path.clone();
                        move |_, _, cx| on_stage_dir(path.clone(), selection_staged, cx)
                    }))
                    .item(
                        PopupMenuItem::new(rust_i18n::t!("files.stash_dir").to_string())
                            .disabled(dir_has_conflict)
                            .on_click({
                                let on_stash_dir = on_stash_dir_menu.clone();
                                let path = menu_path.clone();
                                move |_, _, cx| on_stash_dir(path.clone(), cx)
                            }),
                    )
                    .separator()
                    .item(
                        PopupMenuItem::new(
                            rust_i18n::t!("files.ignore_dir", dir = &dir_pat).to_string(),
                        )
                        .on_click({
                            let on_ignore = on_ignore_menu.clone();
                            move |_, _, cx| on_ignore(dir_pat.clone(), cx)
                        }),
                    )
                    .separator()
                    .item(
                        PopupMenuItem::new(rust_i18n::t!("files.open_default").to_string())
                            .on_click({
                                let on_open = on_open_menu.clone();
                                let path = menu_path.clone();
                                move |_, _, cx| on_open(path.clone(), cx)
                            }),
                    )
                    .item(
                        PopupMenuItem::new(rust_i18n::t!("files.show_in_finder").to_string())
                            .on_click({
                                let on_finder = on_finder_menu.clone();
                                let path = menu_path.clone();
                                move |_, _, cx| on_finder(path.clone(), cx)
                            }),
                    )
                    .separator()
                    .item(
                        PopupMenuItem::new(rust_i18n::t!("files.copy_path").to_string()).on_click(
                            {
                                let on_copy = on_copy_menu.clone();
                                let path = menu_path.clone();
                                move |_, _, cx| on_copy(path.clone(), cx)
                            },
                        ),
                    );
            }
            let selection_staged = section == ChangeSection::Staged;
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
            let menu = if !selection_staged
                && menu_conflicted_submodules.contains(menu_path.as_path())
            {
                prepend_submodule_conflict_menu_items(menu, &menu_path, &on_resolve_submodule_menu)
            } else {
                menu
            };
            menu.item(PopupMenuItem::new(stage_label).on_click({
                let on_stage = on_stage_menu.clone();
                let path = menu_path.clone();
                move |_, _, cx| on_stage(path.clone(), selection_staged, cx)
            }))
            .item(
                PopupMenuItem::new(rust_i18n::t!("files.discard_changes").to_string()).on_click({
                    let on_discard = on_discard_menu.clone();
                    let path = menu_path.clone();
                    move |_, window, cx| on_discard(path.clone(), window, cx)
                }),
            )
            .submenu(rust_i18n::t!("files.ignore").to_string(), window, cx, {
                let on_ignore_sub = on_ignore_menu.clone();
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
                    let on_stash = on_stash_menu.clone();
                    let path = menu_path.clone();
                    move |_, _, cx| on_stash(path.clone(), cx)
                }),
            )
            .separator()
            .item(
                PopupMenuItem::new(rust_i18n::t!("files.open_default").to_string()).on_click({
                    let on_open = on_open_menu.clone();
                    let path = menu_path.clone();
                    move |_, _, cx| on_open(path.clone(), cx)
                }),
            )
            .item(
                PopupMenuItem::new(rust_i18n::t!("files.show_in_finder").to_string()).on_click({
                    let on_finder = on_finder_menu.clone();
                    let path = menu_path.clone();
                    move |_, _, cx| on_finder(path.clone(), cx)
                }),
            )
            .separator()
            .item(
                PopupMenuItem::new(rust_i18n::t!("files.copy_path").to_string()).on_click({
                    let on_copy = on_copy_menu.clone();
                    let path = menu_path.clone();
                    move |_, _, cx| on_copy(path.clone(), cx)
                }),
            )
            .item(
                PopupMenuItem::new(rust_i18n::t!("files.create_patch").to_string()).on_click({
                    let on_patch = on_patch_menu.clone();
                    let path = menu_path.clone();
                    move |_, _, cx| on_patch(path.clone(), selection_staged, cx)
                }),
            )
            .separator()
            .item(
                PopupMenuItem::new(rust_i18n::t!("files.delete_file").to_string()).on_click({
                    let on_delete = on_delete_menu.clone();
                    let path = menu_path.clone();
                    move |_, window, cx| on_delete(path.clone(), window, cx)
                }),
            )
        })
        .size_full()
        .into_any_element()
    }
}

pub fn render_change_section_pane(
    section: ChangeSection,
    expanded: bool,
    on_toggle_expanded: FileTreeActionCallback,
    props: &FileTreeProps<'_>,
    tree_state: Entity<TreeState>,
    callbacks: &FileTreeCallbacks,
    cx: &App,
) -> (gpui_kit::AnyElement, gpui_kit::AnyElement) {
    let header =
        render_change_section_header(section, expanded, on_toggle_expanded, props, callbacks, cx);
    let body = render_change_section_body(section, props, tree_state, callbacks, cx);
    (header, body)
}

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
                .h_8()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Skeleton::new()
                        .w(px(12.0))
                        .h(px(12.0))
                        .rounded_sm()
                        .secondary(),
                )
                .child(Skeleton::new().w(px(72.0)).h(px(12.0)).rounded_sm()),
        )
        .children((0..12).map(|row| {
            let width = 0.40 + ((row * 5) % 5) as f32 * 0.08;
            div().h_8().pl(px(20.0)).pr_2().flex().items_center().child(
                Skeleton::new()
                    .w(relative(width))
                    .h(px(12.0))
                    .rounded_sm()
                    .secondary(),
            )
        }))
}

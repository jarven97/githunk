use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use githunk_git_core::{FileChange, ignore_patterns_for_path};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tree::{Tree, TreeState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Sizable, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, SharedString, div, px, relative};

use crate::language_icons::file_icon_for_path;
use crate::tree_builder::{
    ChangeSection, ChangeStatus, FileTreeView, all_file_items_expanded, file_action_id,
    path_from_item_id, section_from_empty_id, section_from_group_id, section_from_path_id,
};

pub type FileTreeActionCallback = Rc<dyn Fn(&mut App)>;
pub type FileTreeViewCallback = Rc<dyn Fn(FileTreeView, &mut App)>;
pub type FileTreeBoolCallback = Rc<dyn Fn(bool, &mut App)>;
pub type FileTreePathCallback = Rc<dyn Fn(PathBuf, &mut App)>;
pub type FileTreePathFlagCallback = Rc<dyn Fn(PathBuf, bool, &mut App)>;
pub type FileTreeStringCallback = Rc<dyn Fn(String, &mut App)>;

pub struct FileTreeLabels {
    pub changed_count: String,
    pub reviewed: String,
    pub refresh: String,
    pub list_view: String,
    pub tree_view: String,
    pub expand_all: String,
    pub collapse_all: String,
    pub discard_all: String,
    pub unstaged: String,
    pub staged: String,
    pub empty_unstaged: String,
    pub empty_staged: String,
    pub stage_all: String,
    pub unstage_all: String,
    pub open_file: String,
    pub stage: String,
    pub unstage: String,
    pub discard_changes: String,
    pub ignore: String,
    pub ignore_file: Rc<dyn Fn(&str) -> String>,
    pub ignore_ext: Rc<dyn Fn(&str) -> String>,
    pub ignore_dir: Rc<dyn Fn(&str) -> String>,
    pub stash_file: String,
    pub open_default: String,
    pub show_in_finder: String,
    pub copy_path: String,
    pub create_patch: String,
    pub delete_file: String,
    pub stage_file: Rc<dyn Fn(&str) -> String>,
    pub unstage_file: Rc<dyn Fn(&str) -> String>,
}

pub struct FileTreeProps<'a> {
    pub changes: &'a [FileChange],
    pub reviewed_paths: &'a HashSet<PathBuf>,
    pub reviewed_count: usize,
    pub busy: bool,
    pub working_tree_loading: bool,
    pub tree: Entity<TreeState>,
    pub view: FileTreeView,
    pub expanded_tree_items: &'a HashSet<SharedString>,
    pub labels: FileTreeLabels,
}

pub struct FileTreeCallbacks {
    pub on_refresh: FileTreeActionCallback,
    pub on_set_view: FileTreeViewCallback,
    pub on_set_all_expanded: FileTreeBoolCallback,
    pub on_stage_all: FileTreeActionCallback,
    pub on_unstage_all: FileTreeActionCallback,
    pub on_discard_all: FileTreeActionCallback,
    pub on_stage_path: FileTreePathFlagCallback,
    pub on_select_path: FileTreePathFlagCallback,
    pub on_discard_path: FileTreePathCallback,
    pub on_stash_path: FileTreePathCallback,
    pub on_ignore_pattern: FileTreeStringCallback,
    pub on_open_default: FileTreePathCallback,
    pub on_show_in_finder: FileTreePathCallback,
    pub on_copy_path: FileTreePathCallback,
    pub on_create_patch: FileTreePathFlagCallback,
    pub on_delete_path: FileTreePathCallback,
}

pub fn render_changed_files(
    props: FileTreeProps<'_>,
    callbacks: FileTreeCallbacks,
    cx: &App,
) -> impl IntoElement {
    let total = props.changes.len();
    let busy = props.busy;
    let working_tree_loading = props.working_tree_loading;
    let view = props.view;
    let viewed = props.reviewed_paths.clone();
    let mut folder_counts: HashMap<SharedString, usize> = HashMap::new();
    let mut section_counts = [0; 2];

    for change in props.changes {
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
        }
    }

    let colors = cx.theme().colors;
    let tree_state = props.tree;
    let all_expanded = all_file_items_expanded(props.changes, props.expanded_tree_items);
    let labels = Rc::new(props.labels);
    let (view_icon, view_label) = match view {
        FileTreeView::Tree => (AssetIconName::FolderTree, labels.list_view.clone()),
        FileTreeView::List => (AssetIconName::List, labels.tree_view.clone()),
    };
    let (expansion_icon, expansion_label) = if all_expanded {
        (AssetIconName::ChevronsUp, labels.collapse_all.clone())
    } else {
        (AssetIconName::ChevronsDown, labels.expand_all.clone())
    };
    let on_refresh = callbacks.on_refresh;
    let on_set_view = callbacks.on_set_view;
    let on_set_all_expanded = callbacks.on_set_all_expanded;
    let on_stage_all = callbacks.on_stage_all;
    let on_unstage_all = callbacks.on_unstage_all;
    let on_discard_all = callbacks.on_discard_all;
    let on_stage_path = callbacks.on_stage_path;
    let on_select_path = callbacks.on_select_path;
    let on_discard_path = callbacks.on_discard_path;
    let on_stash_path = callbacks.on_stash_path;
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
                        .child(labels.changed_count.clone())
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
                                .disabled(busy || total == 0)
                                .accessibility_label(labels.discard_all.clone())
                                .tooltip(labels.discard_all.clone())
                                .on_click(move |_, _, cx| on_discard_all(cx)),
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
                                let (label, accent) = match section {
                                    ChangeSection::Unstaged => {
                                        (labels.unstaged.clone(), colors.warning)
                                    }
                                    ChangeSection::Staged => {
                                        (labels.staged.clone(), colors.success)
                                    }
                                };
                                let mut actions =
                                    div().flex_shrink_0().flex().items_center().gap_1();
                                if count > 0 {
                                    let (action_id, action_label, action_icon) = match section {
                                        ChangeSection::Unstaged => (
                                            "stage-all-changes",
                                            labels.stage_all.clone(),
                                            IconName::Plus,
                                        ),
                                        ChangeSection::Staged => (
                                            "unstage-all-changes",
                                            labels.unstage_all.clone(),
                                            IconName::Minus,
                                        ),
                                    };
                                    let on_stage_all = on_stage_all.clone();
                                    let on_unstage_all = on_unstage_all.clone();
                                    actions = actions.child(
                                        Button::new(action_id)
                                            .icon(Icon::new(action_icon))
                                            .small()
                                            .ghost()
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
                                            .child(
                                                div()
                                                    .size_1p5()
                                                    .flex_shrink_0()
                                                    .rounded_full()
                                                    .bg(accent),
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
                                            .child(actions),
                                    );
                            }

                            if let Some(section) = section_from_empty_id(&id) {
                                let empty_label = match section {
                                    ChangeSection::Unstaged => labels.empty_unstaged.clone(),
                                    ChangeSection::Staged => labels.empty_staged.clone(),
                                };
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
                                    (labels.unstage_file)(&path_display)
                                } else {
                                    (labels.stage_file)(&path_display)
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
                            }
                            if let Some(path) = &file_path {
                                let status = ChangeStatus::for_section(
                                    section.unwrap_or(ChangeSection::Unstaged),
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
                            } else if let Some(count) = folder_counts.get(&id).copied() {
                                contents = contents.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_color(colors.muted_foreground)
                                        .child(count.to_string()),
                                );
                            }
                            let accessibility = if file_path.is_some() {
                                labels.open_file.clone()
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
                                .child(if let Some(menu_path) = file_path {
                                    let selection_staged = section == Some(ChangeSection::Staged);
                                    let on_stage_menu = on_stage_path.clone();
                                    let on_discard_menu = on_discard_path.clone();
                                    let on_stash_menu = on_stash_path.clone();
                                    let on_ignore_menu = on_ignore_pattern.clone();
                                    let on_open_menu = on_open_default.clone();
                                    let on_finder_menu = on_show_in_finder.clone();
                                    let on_copy_menu = on_copy_path.clone();
                                    let on_patch_menu = on_create_patch.clone();
                                    let on_delete_menu = on_delete_path.clone();
                                    let menu_labels = labels.clone();
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .child(contents)
                                        .context_menu(move |menu, window, cx| {
                                            let (exact_pat, ext_pat, dir_pat) =
                                                ignore_patterns_for_path(&menu_path);
                                            let file_name = menu_path
                                                .file_name()
                                                .and_then(|n| n.to_str())
                                                .unwrap_or(&exact_pat)
                                                .to_owned();
                                            let stage_label = if selection_staged {
                                                menu_labels.unstage.clone()
                                            } else {
                                                menu_labels.stage.clone()
                                            };
                                            let sub_labels = menu_labels.clone();
                                            menu.item(PopupMenuItem::new(stage_label).on_click({
                                                let on_stage = on_stage_menu.clone();
                                                let path = menu_path.clone();
                                                move |_, _, cx| {
                                                    on_stage(path.clone(), selection_staged, cx)
                                                }
                                            }))
                                            .item(
                                                PopupMenuItem::new(
                                                    menu_labels.discard_changes.clone(),
                                                )
                                                .on_click({
                                                    let on_discard = on_discard_menu.clone();
                                                    let path = menu_path.clone();
                                                    move |_, _, cx| on_discard(path.clone(), cx)
                                                }),
                                            )
                                            .submenu(menu_labels.ignore.clone(), window, cx, {
                                                let on_ignore_sub = on_ignore_menu.clone();
                                                move |sub: PopupMenu, _, _| {
                                                    let mut sub = sub.item(
                                                        PopupMenuItem::new((sub_labels
                                                            .ignore_file)(
                                                            &file_name
                                                        ))
                                                        .on_click({
                                                            let on_ignore = on_ignore_sub.clone();
                                                            let pat = exact_pat.clone();
                                                            move |_, _, cx| {
                                                                on_ignore(pat.clone(), cx)
                                                            }
                                                        }),
                                                    );
                                                    if let Some(ext) = ext_pat.clone() {
                                                        sub = sub.item(
                                                            PopupMenuItem::new((sub_labels
                                                                .ignore_ext)(
                                                                &ext
                                                            ))
                                                            .on_click({
                                                                let on_ignore =
                                                                    on_ignore_sub.clone();
                                                                move |_, _, cx| {
                                                                    on_ignore(ext.clone(), cx)
                                                                }
                                                            }),
                                                        );
                                                    }
                                                    if let Some(dir) = dir_pat.clone() {
                                                        sub = sub.item(
                                                            PopupMenuItem::new((sub_labels
                                                                .ignore_dir)(
                                                                &dir
                                                            ))
                                                            .on_click({
                                                                let on_ignore =
                                                                    on_ignore_sub.clone();
                                                                move |_, _, cx| {
                                                                    on_ignore(dir.clone(), cx)
                                                                }
                                                            }),
                                                        );
                                                    }
                                                    sub
                                                }
                                            })
                                            .item(
                                                PopupMenuItem::new(menu_labels.stash_file.clone())
                                                    .on_click({
                                                        let on_stash = on_stash_menu.clone();
                                                        let path = menu_path.clone();
                                                        move |_, _, cx| on_stash(path.clone(), cx)
                                                    }),
                                            )
                                            .separator()
                                            .item(
                                                PopupMenuItem::new(
                                                    menu_labels.open_default.clone(),
                                                )
                                                .on_click({
                                                    let on_open = on_open_menu.clone();
                                                    let path = menu_path.clone();
                                                    move |_, _, cx| on_open(path.clone(), cx)
                                                }),
                                            )
                                            .item(
                                                PopupMenuItem::new(
                                                    menu_labels.show_in_finder.clone(),
                                                )
                                                .on_click({
                                                    let on_finder = on_finder_menu.clone();
                                                    let path = menu_path.clone();
                                                    move |_, _, cx| on_finder(path.clone(), cx)
                                                }),
                                            )
                                            .separator()
                                            .item(
                                                PopupMenuItem::new(menu_labels.copy_path.clone())
                                                    .on_click({
                                                        let on_copy = on_copy_menu.clone();
                                                        let path = menu_path.clone();
                                                        move |_, _, cx| on_copy(path.clone(), cx)
                                                    }),
                                            )
                                            .item(
                                                PopupMenuItem::new(
                                                    menu_labels.create_patch.clone(),
                                                )
                                                .on_click({
                                                    let on_patch = on_patch_menu.clone();
                                                    let path = menu_path.clone();
                                                    move |_, _, cx| {
                                                        on_patch(path.clone(), selection_staged, cx)
                                                    }
                                                }),
                                            )
                                            .separator()
                                            .item(
                                                PopupMenuItem::new(menu_labels.delete_file.clone())
                                                    .on_click({
                                                        let on_delete = on_delete_menu.clone();
                                                        let path = menu_path.clone();
                                                        move |_, _, cx| on_delete(path.clone(), cx)
                                                    }),
                                            )
                                        })
                                        .into_any_element()
                                } else {
                                    contents.into_any_element()
                                })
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
    }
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

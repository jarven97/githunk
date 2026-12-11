use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::tree::{Tree, TreeState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, SharedString, div, px};

use crate::language_icons::file_icon_for_path;
use crate::tree_builder::{FileTreeView, file_path_from_tree_id, repo_items_all_expanded};

pub type RepoFilesActionCallback = Rc<dyn Fn(&mut App)>;
pub type RepoFilesViewCallback = Rc<dyn Fn(FileTreeView, &mut App)>;
pub type RepoFilesBoolCallback = Rc<dyn Fn(bool, &mut App)>;
pub type RepoFilesPathCallback = Rc<dyn Fn(PathBuf, &mut App)>;

pub struct RepoFilesLabels {
    pub title: String,
    pub search_placeholder: String,
    pub empty_message: String,
    pub refresh: String,
    pub list_view: String,
    pub tree_view: String,
    pub expand_all: String,
    pub collapse_all: String,
    pub open_default: String,
    pub show_in_finder: String,
    pub copy_path: String,
}

pub struct RepoFilesProps<'a> {
    pub files: &'a [PathBuf],
    pub tree: Entity<TreeState>,
    pub search_input: Entity<InputState>,
    pub view: FileTreeView,
    pub expanded_items: &'a HashSet<SharedString>,
    pub busy: bool,
    pub labels: RepoFilesLabels,
}

pub struct RepoFilesCallbacks {
    pub on_refresh: RepoFilesActionCallback,
    pub on_set_view: RepoFilesViewCallback,
    pub on_set_all_expanded: RepoFilesBoolCallback,
    pub on_select_file: RepoFilesPathCallback,
    pub on_open_default: RepoFilesPathCallback,
    pub on_show_in_finder: RepoFilesPathCallback,
    pub on_copy_path: RepoFilesPathCallback,
}

pub fn render_repo_files(
    props: RepoFilesProps<'_>,
    callbacks: RepoFilesCallbacks,
    cx: &App,
) -> impl IntoElement {
    let colors = cx.theme().colors;
    let total = props.files.len();
    let view = props.view;
    let all_expanded = repo_items_all_expanded(props.files, props.expanded_items);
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
    let on_select_file = callbacks.on_select_file;
    let on_open_default = callbacks.on_open_default;
    let on_show_in_finder = callbacks.on_show_in_finder;
    let on_copy_path = callbacks.on_copy_path;
    let tree_state = props.tree;

    div()
        .debug_selector(|| "repo-file-tree-panel".into())
        .size_full()
        .min_h_0()
        .min_w_0()
        .bg(colors.sidebar)
        .text_color(colors.sidebar_foreground)
        .border_r_1()
        .border_color(colors.border)
        .flex()
        .flex_col()
        .child(
            div()
                .h_9()
                .flex_shrink_0()
                .px_3()
                .flex()
                .items_center()
                .gap_1()
                .border_b_1()
                .border_color(colors.sidebar_border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(labels.title.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(total.to_string()),
                )
                .child(
                    Button::new("repo-files-view-toggle")
                        .icon(Icon::new(view_icon))
                        .xsmall()
                        .ghost()
                        .tooltip(view_label.clone())
                        .accessibility_label(view_label)
                        .on_click(move |_, _, cx| on_set_view(view.toggled(), cx)),
                )
                .child(
                    Button::new("repo-files-expand-toggle")
                        .icon(Icon::new(expansion_icon))
                        .xsmall()
                        .ghost()
                        .disabled(total == 0)
                        .tooltip(expansion_label.clone())
                        .accessibility_label(expansion_label)
                        .on_click(move |_, _, cx| on_set_all_expanded(!all_expanded, cx)),
                )
                .child(
                    Button::new("repo-files-refresh")
                        .icon(Icon::new(AssetIconName::RefreshCw))
                        .xsmall()
                        .ghost()
                        .disabled(props.busy)
                        .tooltip(labels.refresh.clone())
                        .accessibility_label(labels.refresh.clone())
                        .on_click(move |_, _, cx| on_refresh(cx)),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .px_2()
                .py_1p5()
                .border_b_1()
                .border_color(colors.sidebar_border)
                .child(
                    Input::new(&props.search_input)
                        .small()
                        .cleanable(true)
                        .prefix(
                            Icon::new(IconName::Search)
                                .size_3p5()
                                .text_color(colors.muted_foreground),
                        )
                        .aria_label(labels.search_placeholder.clone())
                        .w_full(),
                ),
        )
        .child(if total == 0 {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .px_3()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(labels.empty_message.clone())
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(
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
                        let file_path = file_path_from_tree_id(&id).filter(|_| !is_folder);
                        let type_icon = if is_folder {
                            Icon::new(if entry.is_expanded() {
                                IconName::FolderOpen
                            } else {
                                IconName::FolderClosed
                            })
                            .size_4()
                            .text_color(colors.muted_foreground)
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
                                .text_color(colors.muted_foreground)
                                .into_any_element()
                        };

                        let mut contents = div()
                            .flex()
                            .flex_row()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap_1p5()
                            .child(disclosure)
                            .child(type_icon)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .text_color(colors.foreground)
                                    .child(item.label.clone()),
                            );
                        if let Some(path) = &file_path {
                            let spec = file_icon_for_path(path);
                            if let Some(badge) = spec.badge {
                                contents = contents.child(
                                    div()
                                        .flex_shrink_0()
                                        .px_1()
                                        .rounded_sm()
                                        .text_color(spec.accent.color(colors))
                                        .text_size(px(10.0))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .child(badge),
                                );
                            }
                        }

                        ListItem::new(id.clone())
                            .accessibility_label(item.label.to_string())
                            .h_6()
                            .pl(padding)
                            .pr_2()
                            .when(file_path.is_some(), |row| {
                                let on_select = on_select_file.clone();
                                let tree = tree_state.clone();
                                let selection_id = id.clone();
                                let path = file_path.clone().expect("file row has a path");
                                row.on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    tree.update(cx, |tree, cx| {
                                        if let Some(index) = tree.index_of(&selection_id) {
                                            tree.set_selected_index(Some(index), cx);
                                        }
                                    });
                                    on_select(path.clone(), cx);
                                })
                            })
                            .child(if let Some(menu_path) = file_path {
                                let on_open = on_open_default.clone();
                                let on_finder = on_show_in_finder.clone();
                                let on_copy = on_copy_path.clone();
                                let menu_labels = labels.clone();
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .child(contents)
                                    .context_menu(move |menu, _, _| {
                                        menu.item(
                                            PopupMenuItem::new(menu_labels.open_default.clone())
                                                .on_click({
                                                    let on_open = on_open.clone();
                                                    let path = menu_path.clone();
                                                    move |_, _, cx| on_open(path.clone(), cx)
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new(menu_labels.show_in_finder.clone())
                                                .on_click({
                                                    let on_finder = on_finder.clone();
                                                    let path = menu_path.clone();
                                                    move |_, _, cx| on_finder(path.clone(), cx)
                                                }),
                                        )
                                        .separator()
                                        .item(
                                            PopupMenuItem::new(menu_labels.copy_path.clone())
                                                .on_click({
                                                    let on_copy = on_copy.clone();
                                                    let path = menu_path.clone();
                                                    move |_, _, cx| on_copy(path.clone(), cx)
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
                .into_any_element()
        })
}

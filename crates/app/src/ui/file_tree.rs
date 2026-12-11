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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum FileTreeView {
    #[default]
    Tree,
    List,
}

impl FileTreeView {
    pub(crate) fn toggled(self) -> Self {
        match self {
            Self::Tree => Self::List,
            Self::List => Self::Tree,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChangeSection {
    Unstaged,
    Staged,
}

impl ChangeSection {
    const ALL: [Self; 2] = [Self::Unstaged, Self::Staged];

    fn id(self) -> &'static str {
        match self {
            Self::Unstaged => "unstaged",
            Self::Staged => "staged",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Unstaged => "Unstaged Files",
            Self::Staged => "Staged Files",
        }
    }

    fn group_id(self) -> SharedString {
        format!("group:{}", self.id()).into()
    }

    fn contains(self, change: &FileChange) -> bool {
        match self {
            Self::Unstaged => change.unstaged.is_some(),
            Self::Staged => change.staged.is_some(),
        }
    }

    #[cfg(test)]
    fn count(self, changes: &[FileChange]) -> usize {
        changes
            .iter()
            .filter(|change| self.contains(change))
            .count()
    }
}

#[derive(Default)]
struct TreeNode {
    children: BTreeMap<String, TreeNode>,
    file: Option<PathBuf>,
}

pub(crate) fn selected_file_id_for_section(path: &Path, staged: bool) -> SharedString {
    selected_item_id_for_section(path, staged, false)
}

pub(crate) fn selected_item_id_for_section(
    path: &Path,
    staged: bool,
    is_folder: bool,
) -> SharedString {
    let section = if staged {
        ChangeSection::Staged
    } else {
        ChangeSection::Unstaged
    };
    let kind = if is_folder { "dir" } else { "file" };
    format!("{kind}:{}:{}", section.id(), path.display()).into()
}

pub(crate) fn selected_tree_item_id(path: &Path, is_folder: bool) -> SharedString {
    let kind = if is_folder { "dir" } else { "file" };
    format!("{kind}:{}", path.display()).into()
}

pub(crate) fn file_action_id(id: &str) -> SharedString {
    format!("{id}:stage").into()
}

pub(crate) fn selection_from_item_id(id: &str) -> Option<(PathBuf, bool)> {
    for section in ChangeSection::ALL {
        for kind in ["file", "dir"] {
            let prefix = format!("{kind}:{}:", section.id());
            if let Some(path) = id.strip_prefix(&prefix)
                && !path.is_empty()
            {
                return Some((PathBuf::from(path), section == ChangeSection::Staged));
            }
        }
    }
    None
}

pub(crate) fn file_selection_from_item_id(id: &str) -> Option<(PathBuf, bool)> {
    if !id.starts_with("file:") {
        return None;
    }
    selection_from_item_id(id)
}

pub(crate) fn path_from_item_id(id: &str) -> Option<PathBuf> {
    selection_from_item_id(id).map(|(path, _)| path)
}

pub(crate) fn path_from_file_tree_id(id: &str) -> Option<PathBuf> {
    id.strip_prefix("file:")
        .or_else(|| id.strip_prefix("dir:"))
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

pub(crate) fn file_path_from_tree_id(id: &str) -> Option<PathBuf> {
    id.strip_prefix("file:")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

pub(crate) fn change_expansion_ids(changes: &[FileChange]) -> HashSet<SharedString> {
    let mut ids = ChangeSection::ALL
        .into_iter()
        .map(ChangeSection::group_id)
        .collect::<HashSet<_>>();
    for section in ChangeSection::ALL {
        for change in changes.iter().filter(|change| section.contains(change)) {
            for parent in change.path.ancestors().skip(1) {
                if !parent.as_os_str().is_empty() {
                    ids.insert(format!("dir:{}:{}", section.id(), parent.display()).into());
                }
            }
        }
    }
    ids
}

fn all_file_items_expanded(changes: &[FileChange], expanded: &HashSet<SharedString>) -> bool {
    change_expansion_ids(changes)
        .iter()
        .all(|id| expanded.contains(id))
}

pub fn build_items(changes: &[FileChange], expanded: &HashSet<SharedString>) -> Vec<TreeItem> {
    build_tree_items(changes, expanded, "")
}

pub(crate) fn build_commit_items(
    files: &[FileChange],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
) -> Vec<TreeItem> {
    match view {
        FileTreeView::Tree => build_items(files, expanded),
        FileTreeView::List => {
            let mut files = files.iter().collect::<Vec<_>>();
            files.sort_by(|left, right| compare_paths(&left.path, &right.path));
            files
                .into_iter()
                .map(|file| {
                    TreeItem::new(
                        format!("file:{}", file.path.display()),
                        file.path.to_string_lossy().into_owned(),
                    )
                })
                .collect()
        }
    }
}

pub(crate) fn commit_expansion_ids(files: &[FileChange]) -> HashSet<SharedString> {
    files
        .iter()
        .flat_map(|file| file.path.ancestors().skip(1))
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(|parent| SharedString::from(format!("dir:{}", parent.display())))
        .collect()
}

pub(crate) fn commit_items_all_expanded(
    files: &[FileChange],
    expanded: &HashSet<SharedString>,
) -> bool {
    commit_expansion_ids(files)
        .iter()
        .all(|id| expanded.contains(id))
}

pub(crate) fn build_change_items(
    changes: &[FileChange],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
) -> Vec<TreeItem> {
    ChangeSection::ALL
        .into_iter()
        .map(|section| {
            let mut section_changes = changes
                .iter()
                .filter(|change| section.contains(change))
                .cloned()
                .collect::<Vec<_>>();
            section_changes.sort_by(|left, right| compare_paths(&left.path, &right.path));
            let group_id = section.group_id();
            let mut children = Vec::new();
            match view {
                FileTreeView::Tree => children.extend(build_tree_items(
                    &section_changes,
                    expanded,
                    &format!("{}:", section.id()),
                )),
                FileTreeView::List => children.extend(section_changes.iter().map(|change| {
                    TreeItem::new(
                        format!("file:{}:{}", section.id(), change.path.display()),
                        change.path.to_string_lossy().into_owned(),
                    )
                })),
            }
            TreeItem::new(group_id.clone(), section.label())
                .children(children)
                .expanded(expanded.contains(&group_id))
        })
        .collect()
}

fn build_tree_items(
    changes: &[FileChange],
    expanded: &HashSet<SharedString>,
    namespace: &str,
) -> Vec<TreeItem> {
    let mut root = TreeNode::default();
    for change in changes {
        let mut node = &mut root;
        let components: Vec<_> = change
            .path
            .components()
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .collect();
        for (index, component) in components.iter().enumerate() {
            node = node.children.entry(component.clone()).or_default();
            if index + 1 == components.len() {
                node.file = Some(change.path.clone());
            }
        }
    }
    sorted_children(root.children)
        .into_iter()
        .map(|(name, node)| build_item(name, node, Path::new(""), expanded, namespace))
        .collect()
}

fn sorted_children(children: BTreeMap<String, TreeNode>) -> Vec<(String, TreeNode)> {
    let mut children: Vec<_> = children.into_iter().collect();
    children.sort_by(|(left_name, left), (right_name, right)| {
        right
            .file
            .is_none()
            .cmp(&left.file.is_none())
            .then_with(|| compare_file_names(left_name, right_name))
    });
    children
}

fn build_item(
    name: String,
    node: TreeNode,
    parent: &Path,
    expanded: &HashSet<SharedString>,
    namespace: &str,
) -> TreeItem {
    let is_folder = node.file.is_none();
    let path = parent.join(&name);
    let id = if is_folder {
        format!("dir:{namespace}{}", path.display())
    } else {
        format!("file:{namespace}{}", path.display())
    };
    let label = if is_folder {
        name.clone()
    } else {
        node.file
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or(name)
    };
    let id = SharedString::from(id);
    let mut item = TreeItem::new(id.clone(), label);
    if is_folder {
        item = item.children(
            sorted_children(node.children)
                .into_iter()
                .map(|(name, child)| build_item(name, child, &path, expanded, namespace)),
        );
        item = item.expanded(expanded.contains(&id));
    }
    item
}

pub fn render(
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
    let working_tree_loading = tab.read(cx).working_tree_loading;
    let view = app.file_tree_view;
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
    let state = app.file_tree.clone();
    let tree_state = state.clone();
    let app_entity: Entity<GitHunk> = cx.entity();
    let view_entity = app_entity.clone();
    let tree_entity = app_entity.clone();
    let all_expanded = all_file_items_expanded(tab.read(cx).changes(), &app.expanded_tree_items);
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

fn section_from_group_id(id: &str) -> Option<ChangeSection> {
    ChangeSection::ALL
        .into_iter()
        .find(|section| id == format!("group:{}", section.id()))
}

fn section_from_path_id(id: &str) -> Option<ChangeSection> {
    ChangeSection::ALL.into_iter().find(|section| {
        ["file", "dir"]
            .iter()
            .any(|kind| id.starts_with(&format!("{kind}:{}:", section.id())))
    })
}

#[derive(Clone, Copy)]
enum ChangeStatus {
    Staged,
    Unstaged,
}

impl ChangeStatus {
    fn for_section(section: ChangeSection) -> Self {
        match section {
            ChangeSection::Staged => Self::Staged,
            ChangeSection::Unstaged => Self::Unstaged,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Staged => "S",
            Self::Unstaged => "U",
        }
    }
}

fn status_color(status: ChangeStatus, colors: ThemeColor) -> gpui_kit::Hsla {
    match status {
        ChangeStatus::Staged => colors.success,
        ChangeStatus::Unstaged => colors.info,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use git_core::ChangeKind;

    fn change(path: &str) -> FileChange {
        FileChange {
            path: PathBuf::from(path),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Modified),
        }
    }

    #[test]
    fn builds_nested_tree_with_stable_full_path_ids() {
        let expanded = HashSet::from([SharedString::from("dir:src")]);
        let items = build_items(&[change("src/lib.rs"), change("src/ui/a.rs")], &expanded);

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label, "src");
        assert!(items[0].is_expanded());
        assert!(
            items[0]
                .ancestors(&SharedString::from("dir:src/ui"))
                .is_some()
        );
        assert!(
            items[0]
                .ancestors(&SharedString::from("file:src/lib.rs"))
                .is_some()
        );
        assert!(
            items[0]
                .ancestors(&SharedString::from("file:src/ui"))
                .is_none()
        );
    }

    #[test]
    fn sibling_folders_sort_before_files_with_stable_name_order() {
        let changes = [
            change("root.txt"),
            change("zeta/last.rs"),
            change("alpha/z.rs"),
            change("alpha/a.rs"),
            change("middle.rs"),
        ];
        let items = build_items(&changes, &HashSet::new());
        let reversed = build_items(
            &changes.into_iter().rev().collect::<Vec<_>>(),
            &HashSet::new(),
        );

        assert_eq!(
            items
                .iter()
                .map(|item| item.id.as_ref())
                .collect::<Vec<_>>(),
            ["dir:alpha", "dir:zeta", "file:middle.rs", "file:root.txt"]
        );
        assert_eq!(
            items[0]
                .children
                .iter()
                .map(|item| item.id.as_ref())
                .collect::<Vec<_>>(),
            ["file:alpha/a.rs", "file:alpha/z.rs"]
        );
        assert_eq!(
            items.iter().map(|item| item.id.clone()).collect::<Vec<_>>(),
            reversed
                .iter()
                .map(|item| item.id.clone())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn maps_staged_unstaged_both_and_untracked_statuses() {
        let cases = [
            (Some(ChangeKind::Modified), None, false, true),
            (None, Some(ChangeKind::Modified), true, false),
            (
                Some(ChangeKind::Added),
                Some(ChangeKind::Modified),
                true,
                true,
            ),
            (None, Some(ChangeKind::Untracked), true, false),
            (None, None, false, false),
        ];

        for (staged, unstaged, in_unstaged, in_staged) in cases {
            let change = FileChange {
                path: PathBuf::from("file.rs"),
                old_path: None,
                staged,
                unstaged,
            };
            assert_eq!(ChangeSection::Unstaged.contains(&change), in_unstaged);
            assert_eq!(ChangeSection::Staged.contains(&change), in_staged);
            if in_unstaged {
                assert_eq!(
                    ChangeStatus::for_section(ChangeSection::Unstaged).label(),
                    "U"
                );
            }
            if in_staged {
                assert_eq!(
                    ChangeStatus::for_section(ChangeSection::Staged).label(),
                    "S"
                );
            }
        }
    }

    #[test]
    fn same_named_nested_folders_use_distinct_full_path_ids() {
        let expanded = HashSet::from([
            SharedString::from("dir:client"),
            SharedString::from("dir:client/nested"),
            SharedString::from("dir:client/nested/shared"),
            SharedString::from("dir:client/shared"),
        ]);
        let items = build_items(
            &[
                change("client/shared/a.rs"),
                change("client/nested/shared/b.rs"),
                change("server/shared/c.rs"),
            ],
            &expanded,
        );

        assert_eq!(items.len(), 2);
        let client = &items[0];
        assert_eq!(client.id, "dir:client");
        assert!(client.is_expanded());
        assert_eq!(
            client
                .children
                .iter()
                .map(|item| item.id.as_ref())
                .collect::<Vec<_>>(),
            ["dir:client/nested", "dir:client/shared"]
        );
        let nested_shared = &client.children[0].children[0];
        assert_eq!(nested_shared.id, "dir:client/nested/shared");
        assert!(nested_shared.is_expanded());
        assert_eq!(
            nested_shared.children[0].id,
            "file:client/nested/shared/b.rs"
        );
        assert_eq!(client.children[1].children[0].id, "file:client/shared/a.rs");
        assert!(
            client
                .ancestors(&SharedString::from("file:client/nested/shared/b.rs"))
                .is_some()
        );
        assert!(
            client
                .ancestors(&SharedString::from("file:server/shared/c.rs"))
                .is_none()
        );
        assert!(
            items[1]
                .ancestors(&SharedString::from("file:server/shared/c.rs"))
                .is_some()
        );
    }

    #[test]
    fn keeps_same_named_folders_in_different_directories_distinct() {
        let items = build_items(
            &[change("client/index.ts"), change("server/index.ts")],
            &HashSet::new(),
        );

        assert_eq!(items.len(), 2);
        assert!(
            items[0]
                .ancestors(&SharedString::from("dir:client"))
                .is_some()
        );
        assert!(
            items[1]
                .ancestors(&SharedString::from("dir:server"))
                .is_some()
        );
        assert!(
            items[0]
                .ancestors(&SharedString::from("file:client/index.ts"))
                .is_some()
        );
        assert!(
            items[1]
                .ancestors(&SharedString::from("file:server/index.ts"))
                .is_some()
        );
    }

    fn staged_change(path: &str) -> FileChange {
        FileChange {
            path: PathBuf::from(path),
            old_path: None,
            staged: Some(ChangeKind::Added),
            unstaged: None,
        }
    }

    fn expanded_groups() -> HashSet<SharedString> {
        HashSet::from([
            ChangeSection::Unstaged.group_id(),
            ChangeSection::Staged.group_id(),
        ])
    }

    #[test]
    fn partitions_changes_and_duplicates_partially_staged_paths() {
        let mut both = change("src/both.rs");
        both.staged = Some(ChangeKind::Modified);
        let clean = FileChange {
            path: PathBuf::from("clean.rs"),
            old_path: None,
            staged: None,
            unstaged: None,
        };
        let items = build_change_items(
            &[
                both,
                change("src/worktree.rs"),
                staged_change("src/index.rs"),
                clean,
            ],
            &expanded_groups(),
            FileTreeView::Tree,
        );

        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "group:unstaged");
        assert_eq!(items[1].id, "group:staged");
        assert_eq!(items[0].children[0].id, "dir:unstaged:src");
        assert_eq!(items[1].children[0].id, "dir:staged:src");
        for file in ["file:unstaged:src/both.rs", "file:unstaged:src/worktree.rs"] {
            assert!(items[0].ancestors(&SharedString::from(file)).is_some());
        }
        for file in ["file:staged:src/both.rs", "file:staged:src/index.rs"] {
            assert!(items[1].ancestors(&SharedString::from(file)).is_some());
        }
        assert!(items.iter().all(|item| item.is_expanded()));
        assert!(items.iter().all(|item| item.is_folder()));
        assert!(
            items
                .iter()
                .flat_map(|item| &item.children)
                .all(|item| item.id != "file:unstaged:clean.rs")
        );
    }

    #[test]
    fn empty_sections_have_no_action_rows() {
        let items = build_change_items(&[], &expanded_groups(), FileTreeView::Tree);

        assert_eq!(items.len(), 2);
        assert!(items.iter().all(|item| item.children.is_empty()));
        assert!(items.iter().all(|item| !item.is_disabled()));
    }

    #[test]
    fn list_view_uses_full_relative_paths_without_directory_rows() {
        let items = build_change_items(
            &[change("src/nested/lib.rs"), change("README.md")],
            &expanded_groups(),
            FileTreeView::List,
        );
        let files = &items[0].children;

        assert_eq!(
            files
                .iter()
                .map(|item| (item.id.as_str(), item.label.as_str()))
                .collect::<Vec<_>>(),
            [
                ("file:unstaged:README.md", "README.md"),
                ("file:unstaged:src/nested/lib.rs", "src/nested/lib.rs"),
            ]
        );
        assert!(files.iter().all(|item| !item.is_folder()));
        assert!(items[1].children.is_empty());
    }

    #[test]
    fn tree_view_preserves_section_scoped_directory_hierarchy() {
        let expanded = change_expansion_ids(&[change("src/nested/lib.rs"), change("src/main.rs")]);
        let items = build_change_items(
            &[change("src/nested/lib.rs"), change("src/main.rs")],
            &expanded,
            FileTreeView::Tree,
        );
        let source = &items[0].children[0];

        assert_eq!(source.id, "dir:unstaged:src");
        assert!(source.is_expanded());
        assert_eq!(source.children[0].id, "dir:unstaged:src/nested");
        assert_eq!(source.children[0].children[0].label, "lib.rs");
        assert_eq!(source.children[1].id, "file:unstaged:src/main.rs");
        assert!(
            items[1]
                .ancestors(&SharedString::from("dir:staged:src"))
                .is_none()
        );
    }

    #[test]
    fn expansion_ids_include_groups_and_all_section_directories() {
        let mut both = change("client/src/lib.rs");
        both.staged = Some(ChangeKind::Modified);
        let ids = change_expansion_ids(&[both, change("README.md")]);
        let expected = [
            "group:unstaged",
            "group:staged",
            "dir:unstaged:client",
            "dir:unstaged:client/src",
            "dir:staged:client",
            "dir:staged:client/src",
        ];

        for id in expected {
            assert!(ids.contains(&SharedString::from(id)), "missing {id}");
        }
        assert_eq!(ids.len(), expected.len());
        assert!(!ids.iter().any(|id| id.starts_with("file:")));
        assert!(!ids.iter().any(|id| id.starts_with("actions:")));
    }

    #[test]
    fn grouped_file_ids_round_trip_without_accepting_unscoped_ids() {
        for section in ChangeSection::ALL {
            let id = format!("file:{}:src/lib.rs", section.id());
            assert_eq!(path_from_item_id(&id), Some(PathBuf::from("src/lib.rs")));
            assert_eq!(
                selection_from_item_id(&id),
                Some((
                    PathBuf::from("src/lib.rs"),
                    section == ChangeSection::Staged
                ))
            );
        }
        assert_eq!(path_from_item_id("file:src/lib.rs"), None);
        assert_eq!(path_from_item_id("group:unstaged"), None);
        assert_eq!(path_from_item_id("file:staged:"), None);
        assert_eq!(
            file_selection_from_item_id("file:staged:src/lib.rs"),
            Some((PathBuf::from("src/lib.rs"), true))
        );
        assert_eq!(
            file_selection_from_item_id("file:unstaged:src/lib.rs"),
            Some((PathBuf::from("src/lib.rs"), false))
        );
        assert_eq!(file_selection_from_item_id("dir:staged:src"), None);
        assert_eq!(file_selection_from_item_id("dir:unstaged:src"), None);
        assert_eq!(file_selection_from_item_id("group:staged"), None);
        assert_eq!(file_selection_from_item_id("file:src/lib.rs"), None);
        for section in ChangeSection::ALL {
            let id = format!("dir:{}:src/nested", section.id());
            assert_eq!(path_from_item_id(&id), Some(PathBuf::from("src/nested")));
            assert_eq!(
                selection_from_item_id(&id),
                Some((
                    PathBuf::from("src/nested"),
                    section == ChangeSection::Staged
                ))
            );
            assert_eq!(
                selected_item_id_for_section(
                    Path::new("src/nested"),
                    section == ChangeSection::Staged,
                    true
                ),
                id
            );
        }
        assert_eq!(
            path_from_file_tree_id("dir:src/nested"),
            Some(PathBuf::from("src/nested"))
        );
        assert_eq!(
            path_from_file_tree_id("file:src/lib.rs"),
            Some(PathBuf::from("src/lib.rs"))
        );
        assert_eq!(path_from_file_tree_id("group:src"), None);
        assert_eq!(
            file_path_from_tree_id("file:src/lib.rs"),
            Some(PathBuf::from("src/lib.rs"))
        );
        assert_eq!(file_path_from_tree_id("dir:src/nested"), None);
        assert_eq!(file_path_from_tree_id("group:src"), None);
        assert_eq!(file_path_from_tree_id("file:"), None);
        assert_eq!(
            file_action_id("file:unstaged:src/lib.rs"),
            "file:unstaged:src/lib.rs:stage"
        );
        assert_eq!(
            file_action_id("file:staged:src/lib.rs"),
            "file:staged:src/lib.rs:stage"
        );

        let staged = staged_change("src/lib.rs");
        let unstaged = change("src/lib.rs");
        assert_eq!(
            selected_file_id_for_section(&staged.path, true),
            "file:staged:src/lib.rs"
        );
        assert_eq!(
            selected_file_id_for_section(&unstaged.path, false),
            "file:unstaged:src/lib.rs"
        );
    }

    #[test]
    fn section_counts_and_group_collapse_state_are_explicit() {
        let mut both = change("both.rs");
        both.staged = Some(ChangeKind::Modified);
        let changes = [both, staged_change("staged.rs")];
        assert_eq!(ChangeSection::Unstaged.count(&changes), 1);
        assert_eq!(ChangeSection::Staged.count(&changes), 2);

        let expanded = expanded_groups();
        let collapsed = HashSet::from([ChangeSection::Staged.group_id()]);
        let open = build_change_items(&changes, &expanded, FileTreeView::Tree);
        let closed = build_change_items(&changes, &collapsed, FileTreeView::Tree);
        assert!(open[0].is_expanded());
        assert!(!closed[0].is_expanded());
        assert!(closed[1].is_expanded());
    }

    #[test]
    fn view_modes_toggle_between_tree_and_list() {
        assert_eq!(FileTreeView::default(), FileTreeView::Tree);
        assert_eq!(FileTreeView::Tree.toggled(), FileTreeView::List);
        assert_eq!(FileTreeView::List.toggled(), FileTreeView::Tree);
    }

    #[test]
    fn all_file_items_expanded_tracks_both_sections_and_directories() {
        let mut both = change("src/nested/lib.rs");
        both.staged = Some(ChangeKind::Modified);
        let changes = [both];
        let mut expanded = HashSet::new();

        assert!(!all_file_items_expanded(&changes, &expanded));

        expanded.extend(change_expansion_ids(&changes));
        assert!(all_file_items_expanded(&changes, &expanded));

        expanded.remove(&SharedString::from("dir:staged:src/nested"));
        assert!(!all_file_items_expanded(&changes, &expanded));
    }

    #[test]
    fn expansion_ids_keep_empty_section_group_without_directories() {
        let ids = change_expansion_ids(&[change("src/lib.rs")]);

        assert!(ids.contains(&ChangeSection::Unstaged.group_id()));
        assert!(ids.contains(&ChangeSection::Staged.group_id()));
        assert!(ids.contains(&SharedString::from("dir:unstaged:src")));
        assert!(!ids.contains(&SharedString::from("dir:staged:src")));
    }

    #[test]
    fn commit_items_use_tree_ids_or_flat_full_paths_per_view() {
        let files = [change("src/nested/lib.rs"), change("README.md")];
        let tree = build_commit_items(&files, &HashSet::new(), FileTreeView::Tree);

        assert_eq!(tree.len(), 2);
        assert_eq!(tree[0].id, "dir:src");
        assert!(!tree[0].is_expanded());
        assert!(
            tree[0]
                .ancestors(&SharedString::from("file:src/nested/lib.rs"))
                .is_some()
        );

        let list = build_commit_items(&files, &HashSet::new(), FileTreeView::List);
        assert_eq!(
            list.iter()
                .map(|item| (item.id.as_ref(), item.label.as_ref()))
                .collect::<Vec<_>>(),
            [
                ("file:README.md", "README.md"),
                ("file:src/nested/lib.rs", "src/nested/lib.rs"),
            ]
        );
        assert!(list.iter().all(|item| !item.is_folder()));
        assert!(list.iter().all(|item| item.children.is_empty()));
    }

    #[test]
    fn commit_expansion_ids_include_only_ancestor_directories() {
        let ids = commit_expansion_ids(&[change("client/src/nested/lib.rs"), change("README.md")]);

        assert_eq!(
            ids,
            HashSet::from([
                SharedString::from("dir:client"),
                SharedString::from("dir:client/src"),
                SharedString::from("dir:client/src/nested"),
            ])
        );
        assert!(!ids.iter().any(|id| id.starts_with("file:")));
    }

    #[test]
    fn commit_items_all_expanded_tracks_every_ancestor_directory() {
        let files = [change("src/nested/lib.rs"), change("README.md")];
        let mut expanded = HashSet::new();

        assert!(!commit_items_all_expanded(&files, &expanded));

        expanded.extend(commit_expansion_ids(&files));
        assert!(commit_items_all_expanded(&files, &expanded));

        expanded.remove(&SharedString::from("dir:src/nested"));
        assert!(!commit_items_all_expanded(&files, &expanded));
    }
}

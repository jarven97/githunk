//! Tree data builders and item ID helpers shared across changed-files,
//! commit-files, and repository-explorer file trees.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use githunk_git_core::FileChange;
use gpui_kit::SharedString;
use gpui_kit::component::tree::TreeItem;

use crate::file_order::{compare_file_names, compare_paths};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FileTreeView {
    #[default]
    Tree,
    List,
}

impl FileTreeView {
    pub fn toggled(self) -> Self {
        match self {
            Self::Tree => Self::List,
            Self::List => Self::Tree,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeSection {
    Unstaged,
    Staged,
}

impl ChangeSection {
    pub const ALL: [Self; 2] = [Self::Unstaged, Self::Staged];

    pub fn id(self) -> &'static str {
        match self {
            Self::Unstaged => "unstaged",
            Self::Staged => "staged",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Unstaged => "Unstaged Files",
            Self::Staged => "Staged Files",
        }
    }

    pub fn group_id(self) -> SharedString {
        format!("group:{}", self.id()).into()
    }

    pub fn contains(self, change: &FileChange) -> bool {
        match self {
            Self::Unstaged => change.unstaged.is_some(),
            Self::Staged => change.staged.is_some(),
        }
    }
}

#[derive(Default)]
struct TreeNode {
    children: BTreeMap<String, TreeNode>,
    file: Option<PathBuf>,
}

pub fn selected_file_id_for_section(path: &Path, staged: bool) -> SharedString {
    selected_item_id_for_section(path, staged, false)
}

pub fn selected_item_id_for_section(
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

pub fn selected_tree_item_id(path: &Path, is_folder: bool) -> SharedString {
    let kind = if is_folder { "dir" } else { "file" };
    format!("{kind}:{}", path.display()).into()
}

pub fn file_action_id(id: &str) -> SharedString {
    format!("{id}:stage").into()
}

pub fn selection_from_item_id(id: &str) -> Option<(PathBuf, bool)> {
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

pub fn file_selection_from_item_id(id: &str) -> Option<(PathBuf, bool)> {
    if !id.starts_with("file:") {
        return None;
    }
    selection_from_item_id(id)
}

pub fn path_from_item_id(id: &str) -> Option<PathBuf> {
    selection_from_item_id(id).map(|(path, _)| path)
}

pub fn path_from_file_tree_id(id: &str) -> Option<PathBuf> {
    id.strip_prefix("file:")
        .or_else(|| id.strip_prefix("dir:"))
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

pub fn file_path_from_tree_id(id: &str) -> Option<PathBuf> {
    id.strip_prefix("file:")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

pub fn change_expansion_ids(changes: &[FileChange]) -> HashSet<SharedString> {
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

pub fn all_file_items_expanded(
    changes: &[FileChange],
    expanded: &HashSet<SharedString>,
) -> bool {
    change_expansion_ids(changes)
        .iter()
        .all(|id| expanded.contains(id))
}

pub fn build_commit_items(
    files: &[FileChange],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
) -> Vec<TreeItem> {
    match view {
        FileTreeView::Tree => build_tree_items_for_paths(
            files.iter().map(|f| f.path.as_path()),
            expanded,
            "",
        ),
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

pub fn commit_expansion_ids(files: &[FileChange]) -> HashSet<SharedString> {
    files
        .iter()
        .flat_map(|file| file.path.ancestors().skip(1))
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(|parent| SharedString::from(format!("dir:{}", parent.display())))
        .collect()
}

pub fn commit_items_all_expanded(
    files: &[FileChange],
    expanded: &HashSet<SharedString>,
) -> bool {
    commit_expansion_ids(files)
        .iter()
        .all(|id| expanded.contains(id))
}

pub fn build_repo_file_items(
    paths: &[PathBuf],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
    search_query: &str,
) -> Vec<TreeItem> {
    let query = search_query.trim().to_ascii_lowercase();
    let filtered = paths
        .iter()
        .filter(|path| {
            query.is_empty()
                || path
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .contains(&query)
        })
        .map(PathBuf::as_path);

    match view {
        FileTreeView::Tree => build_tree_items_for_paths(filtered, expanded, ""),
        FileTreeView::List => {
            let mut list = filtered.collect::<Vec<_>>();
            list.sort_by(|left, right| compare_paths(left, right));
            list.into_iter()
                .map(|path| {
                    TreeItem::new(
                        format!("file:{}", path.display()),
                        path.to_string_lossy().into_owned(),
                    )
                })
                .collect()
        }
    }
}

pub fn repo_file_expansion_ids(paths: &[PathBuf]) -> HashSet<SharedString> {
    paths
        .iter()
        .flat_map(|path| path.ancestors().skip(1))
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(|parent| SharedString::from(format!("dir:{}", parent.display())))
        .collect()
}

pub fn repo_items_all_expanded(paths: &[PathBuf], expanded: &HashSet<SharedString>) -> bool {
    let ids = repo_file_expansion_ids(paths);
    !ids.is_empty() && ids.iter().all(|id| expanded.contains(id))
}

pub fn build_change_items(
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
                FileTreeView::Tree => children.extend(build_tree_items_for_paths(
                    section_changes.iter().map(|c| c.path.as_path()),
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

fn build_tree_items_for_paths<'a>(
    paths: impl IntoIterator<Item = &'a Path>,
    expanded: &HashSet<SharedString>,
    namespace: &str,
) -> Vec<TreeItem> {
    let mut root = TreeNode::default();
    for path in paths {
        let mut node = &mut root;
        let components: Vec<_> = path
            .components()
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .collect();
        for (index, component) in components.iter().enumerate() {
            node = node.children.entry(component.clone()).or_default();
            if index + 1 == components.len() {
                node.file = Some(path.to_path_buf());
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

pub(crate) fn section_from_group_id(id: &str) -> Option<ChangeSection> {
    ChangeSection::ALL
        .into_iter()
        .find(|section| id == format!("group:{}", section.id()))
}

pub(crate) fn section_from_path_id(id: &str) -> Option<ChangeSection> {
    ChangeSection::ALL.into_iter().find(|section| {
        ["file", "dir"]
            .iter()
            .any(|kind| id.starts_with(&format!("{kind}:{}:", section.id())))
    })
}

#[derive(Clone, Copy)]
pub(crate) enum ChangeStatus {
    Staged,
    Unstaged,
}

impl ChangeStatus {
    pub(crate) fn for_section(section: ChangeSection) -> Self {
        match section {
            ChangeSection::Staged => Self::Staged,
            ChangeSection::Unstaged => Self::Unstaged,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Staged => "S",
            Self::Unstaged => "U",
        }
    }
}

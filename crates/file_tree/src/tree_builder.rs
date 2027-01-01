//! Pure UI tree/list data builders and path ID helpers.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use gpui_kit::SharedString;
use gpui_kit::component::tree::TreeItem;

use crate::file_order::{compare_file_names, compare_paths};
use crate::search::{
    CompiledFileTreeQuery, FileTreeSearchOptions, contains_ascii_case_insensitive,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FileTreeView {
    #[default]
    Tree,
    List,
}

impl FileTreeView {
    pub const fn toggled(self) -> Self {
        match self {
            Self::Tree => Self::List,
            Self::List => Self::Tree,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    pub path: PathBuf,
    pub display_label: Option<String>,
}

impl FileEntry {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            display_label: None,
        }
    }

    pub fn with_display_label(mut self, label: impl Into<String>) -> Self {
        self.display_label = Some(label.into());
        self
    }
}

#[derive(Default)]
struct TreeNode<'a> {
    children: BTreeMap<String, TreeNode<'a>>,
    file: Option<&'a Path>,
}

pub fn normalize_tree_path_id(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut s = raw.as_ref();
    while let Some(rest) = s.strip_prefix("./").or_else(|| s.strip_prefix(".\\")) {
        s = rest;
    }
    s = s.trim_end_matches(['/', '\\']);
    if s.contains('\\') {
        s.replace('\\', "/")
    } else {
        s.to_owned()
    }
}

pub fn selected_tree_item_id(path: &Path, is_folder: bool) -> SharedString {
    let kind = if is_folder { "dir" } else { "file" };
    format!("{kind}:{}", normalize_tree_path_id(path)).into()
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

pub fn folder_path_from_tree_id(id: &str) -> Option<PathBuf> {
    id.strip_prefix("dir:")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

pub struct PreparedTreeNode {
    pub id: SharedString,
    pub label: String,
    pub expanded: bool,
    pub children: Vec<PreparedTreeNode>,
}

impl PreparedTreeNode {
    pub fn into_tree_item(self) -> TreeItem {
        if self.children.is_empty() {
            TreeItem::new(self.id, self.label)
        } else {
            let children = self
                .children
                .into_iter()
                .map(Self::into_tree_item)
                .collect::<Vec<_>>();
            TreeItem::new(self.id, self.label)
                .children(children)
                .expanded(self.expanded)
        }
    }
}

pub fn prepared_nodes_to_tree_items(nodes: Vec<PreparedTreeNode>) -> Vec<TreeItem> {
    nodes
        .into_iter()
        .map(PreparedTreeNode::into_tree_item)
        .collect()
}

pub struct PreparedRepoTree {
    pub nodes: Vec<PreparedTreeNode>,
    pub all_expanded: bool,
}

impl PreparedRepoTree {
    pub fn into_tree_items(self) -> Vec<TreeItem> {
        prepared_nodes_to_tree_items(self.nodes)
    }
}

struct IterativeTreeFrame<'a, T> {
    id: SharedString,
    label: String,
    expanded: bool,
    prev_rel_len: usize,
    remaining_children: std::vec::IntoIter<(String, TreeNode<'a>)>,
    built_children: Vec<T>,
}

/// Iteratively converts a [`TreeNode`] subtree into `T` using an explicit heap
/// stack so deeply nested repositories cannot overflow the call stack (especially on `wasm32`).
#[allow(clippy::too_many_arguments)]
fn build_tree_iterative<'a, T>(
    root_name: String,
    root_node: TreeNode<'a>,
    rel_buf: &mut String,
    id_buf: &mut String,
    expanded: &HashSet<SharedString>,
    namespace: &str,
    make_leaf: fn(SharedString, String) -> T,
    make_folder: fn(SharedString, String, bool, Vec<T>) -> T,
) -> T {
    let push_path = |rel_buf: &mut String, id_buf: &mut String, name: &str, is_folder: bool| {
        let prev_len = rel_buf.len();
        if prev_len > 0 {
            rel_buf.push('/');
        }
        rel_buf.push_str(name);
        id_buf.clear();
        id_buf.push_str(if is_folder { "dir:" } else { "file:" });
        id_buf.push_str(namespace);
        id_buf.push_str(rel_buf);
        (prev_len, SharedString::from(id_buf.as_str()))
    };

    let root_is_folder = root_node.file.is_none() || !root_node.children.is_empty();
    let (root_prev_len, root_id) = push_path(rel_buf, id_buf, &root_name, root_is_folder);
    if !root_is_folder {
        let label = root_node
            .file
            .and_then(|path| path.file_name())
            .map(|file_name| file_name.to_string_lossy().into_owned())
            .unwrap_or(root_name);
        rel_buf.truncate(root_prev_len);
        return make_leaf(root_id, label);
    }

    let root_expanded = expanded.contains(&root_id);
    let root_children = sorted_children(root_node.children);
    let mut stack = vec![IterativeTreeFrame {
        id: root_id,
        label: root_name,
        expanded: root_expanded,
        prev_rel_len: root_prev_len,
        built_children: Vec::with_capacity(root_children.len()),
        remaining_children: root_children.into_iter(),
    }];

    loop {
        let next_child = stack
            .last_mut()
            .and_then(|frame| frame.remaining_children.next());
        if let Some((child_name, child_node)) = next_child {
            let is_folder = child_node.file.is_none() || !child_node.children.is_empty();
            let (prev_len, id) = push_path(rel_buf, id_buf, &child_name, is_folder);
            if is_folder {
                let is_expanded = expanded.contains(&id);
                let sorted = sorted_children(child_node.children);
                stack.push(IterativeTreeFrame {
                    id,
                    label: child_name,
                    expanded: is_expanded,
                    prev_rel_len: prev_len,
                    built_children: Vec::with_capacity(sorted.len()),
                    remaining_children: sorted.into_iter(),
                });
            } else {
                let label = child_node
                    .file
                    .and_then(|path| path.file_name())
                    .map(|file_name| file_name.to_string_lossy().into_owned())
                    .unwrap_or(child_name);
                rel_buf.truncate(prev_len);
                if let Some(parent) = stack.last_mut() {
                    parent.built_children.push(make_leaf(id, label));
                }
            }
        } else {
            let Some(frame) = stack.pop() else {
                unreachable!("iterative tree stack always contains at least the root frame");
            };
            rel_buf.truncate(frame.prev_rel_len);
            let built = make_folder(frame.id, frame.label, frame.expanded, frame.built_children);
            if let Some(parent) = stack.last_mut() {
                parent.built_children.push(built);
            } else {
                return built;
            }
        }
    }
}

fn insert_paths_into_tree<'a>(paths: impl IntoIterator<Item = &'a Path>) -> TreeNode<'a> {
    let mut root = TreeNode::default();
    for path in paths {
        let normalized = normalize_tree_path_id(path);
        let mut node = &mut root;
        let mut segments = normalized
            .split('/')
            .filter(|seg| !seg.is_empty())
            .peekable();
        while let Some(name) = segments.next() {
            node = node.children.entry(name.to_owned()).or_default();
            if segments.peek().is_none() {
                node.file = Some(path);
            }
        }
    }
    root
}

fn sorted_children(children: BTreeMap<String, TreeNode<'_>>) -> Vec<(String, TreeNode<'_>)> {
    let mut children: Vec<_> = children.into_iter().collect();
    children.sort_by(|(left_name, left), (right_name, right)| {
        let left_is_folder = left.file.is_none() || !left.children.is_empty();
        let right_is_folder = right.file.is_none() || !right.children.is_empty();
        right_is_folder
            .cmp(&left_is_folder)
            .then_with(|| compare_file_names(left_name, right_name))
    });
    children
}

pub fn prepare_tree_nodes_for_paths<'a>(
    paths: impl IntoIterator<Item = &'a Path>,
    expanded: &HashSet<SharedString>,
    namespace: &str,
) -> Vec<PreparedTreeNode> {
    let root = insert_paths_into_tree(paths);
    let mut rel_buf = String::with_capacity(64);
    let mut id_buf = String::with_capacity(80);
    sorted_children(root.children)
        .into_iter()
        .map(|(name, node)| {
            build_tree_iterative(
                name,
                node,
                &mut rel_buf,
                &mut id_buf,
                expanded,
                namespace,
                |id, label| PreparedTreeNode {
                    id,
                    label,
                    expanded: false,
                    children: Vec::new(),
                },
                |id, label, expanded, children| PreparedTreeNode {
                    id,
                    label,
                    expanded,
                    children,
                },
            )
        })
        .collect()
}

pub fn prepare_file_entry_nodes(
    entries: &[FileEntry],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
    namespace: &str,
) -> Vec<PreparedTreeNode> {
    match view {
        FileTreeView::Tree => prepare_tree_nodes_for_paths(
            entries.iter().map(|e| e.path.as_path()),
            expanded,
            namespace,
        ),
        FileTreeView::List => {
            let mut sorted: Vec<&FileEntry> = entries.iter().collect();
            sorted.sort_by(|left, right| compare_paths(&left.path, &right.path));
            sorted
                .into_iter()
                .map(|entry| {
                    let normalized = normalize_tree_path_id(&entry.path);
                    let label = entry
                        .display_label
                        .clone()
                        .unwrap_or_else(|| normalized.clone());
                    PreparedTreeNode {
                        id: SharedString::from(format!("file:{namespace}{normalized}")),
                        label,
                        expanded: false,
                        children: Vec::new(),
                    }
                })
                .collect()
        }
    }
}

pub fn build_tree_items_for_paths<'a>(
    paths: impl IntoIterator<Item = &'a Path>,
    expanded: &HashSet<SharedString>,
    namespace: &str,
) -> Vec<TreeItem> {
    prepared_nodes_to_tree_items(prepare_tree_nodes_for_paths(paths, expanded, namespace))
}

pub fn build_file_entry_items(
    entries: &[FileEntry],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
    namespace: &str,
) -> Vec<TreeItem> {
    prepared_nodes_to_tree_items(prepare_file_entry_nodes(entries, expanded, view, namespace))
}

/// Returns the display-order index permutation for `paths` matching either
/// [`FileTreeView::Tree`] (folders before files, depth-first via
/// `sorted_children`) or [`FileTreeView::List`] (`compare_paths`).
pub fn order_indices_for_file_tree_view(paths: &[&Path], view: FileTreeView) -> Vec<usize> {
    if paths.len() <= 1 {
        return (0..paths.len()).collect();
    }
    match view {
        FileTreeView::List => {
            let mut indices: Vec<usize> = (0..paths.len()).collect();
            indices.sort_by(|&a, &b| compare_paths(paths[a], paths[b]));
            indices
        }
        FileTreeView::Tree => {
            let mut by_norm: BTreeMap<String, Vec<usize>> = BTreeMap::new();
            for (ix, path) in paths.iter().enumerate() {
                by_norm
                    .entry(normalize_tree_path_id(path))
                    .or_default()
                    .push(ix);
            }
            let root = insert_paths_into_tree(paths.iter().copied());
            let mut order = Vec::with_capacity(paths.len());
            let mut stack: Vec<(String, std::vec::IntoIter<(String, TreeNode<'_>)>)> =
                vec![(String::new(), sorted_children(root.children).into_iter())];
            while let Some((prefix, iter)) = stack.last_mut() {
                let Some((name, node)) = iter.next() else {
                    stack.pop();
                    continue;
                };
                let full = if prefix.is_empty() {
                    name
                } else {
                    format!("{prefix}/{name}")
                };
                let is_folder = node.file.is_none() || !node.children.is_empty();
                if !is_folder && let Some(indices) = by_norm.remove(&full) {
                    order.extend(indices);
                }
                if !node.children.is_empty() {
                    stack.push((full, sorted_children(node.children).into_iter()));
                }
            }
            for (_, indices) in by_norm {
                order.extend(indices);
            }
            order
        }
    }
}

pub fn file_expansion_ids<'a>(
    paths: impl IntoIterator<Item = &'a Path>,
    namespace: &str,
) -> HashSet<SharedString> {
    paths
        .into_iter()
        .flat_map(|path| path.ancestors().skip(1))
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(|parent| {
            SharedString::from(format!("dir:{namespace}{}", normalize_tree_path_id(parent)))
        })
        .collect()
}

pub fn paths_all_expanded<'a>(
    paths: impl IntoIterator<Item = &'a Path>,
    expanded: &HashSet<SharedString>,
    namespace: &str,
) -> bool {
    if expanded.is_empty() {
        return false;
    }
    let mut has_any_folder = false;
    let mut buf = String::with_capacity(64);
    for path in paths {
        for parent in path.ancestors().skip(1) {
            if !parent.as_os_str().is_empty() {
                has_any_folder = true;
                buf.clear();
                buf.push_str("dir:");
                buf.push_str(namespace);
                buf.push_str(&normalize_tree_path_id(parent));
                if !expanded.contains(buf.as_str()) {
                    return false;
                }
            }
        }
    }
    has_any_folder
}

/// Builds a `Send`-safe intermediate representation of a path tree so
/// filtering, tree construction, and sorting can execute on a background thread.
pub fn prepare_path_tree(
    paths: &[PathBuf],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
    search_query: &str,
    options: FileTreeSearchOptions,
) -> Result<PreparedRepoTree, String> {
    let query = search_query.trim();
    let compiled = if !query.is_empty() && !options.is_default() {
        CompiledFileTreeQuery::compile(query, options)?
    } else {
        None
    };
    let filtered = paths
        .iter()
        .filter(|path| {
            if query.is_empty() {
                return true;
            }
            let path_str = path.to_string_lossy();
            if let Some(compiled) = &compiled {
                compiled.matches(path_str.as_ref())
            } else {
                contains_ascii_case_insensitive(path_str.as_ref(), query)
            }
        })
        .map(PathBuf::as_path);

    let nodes = match view {
        FileTreeView::Tree => {
            let root = insert_paths_into_tree(filtered);
            let mut rel_buf = String::with_capacity(64);
            let mut id_buf = String::with_capacity(80);
            sorted_children(root.children)
                .into_iter()
                .map(|(name, node)| {
                    build_tree_iterative(
                        name,
                        node,
                        &mut rel_buf,
                        &mut id_buf,
                        expanded,
                        "",
                        |id, label| PreparedTreeNode {
                            id,
                            label,
                            expanded: false,
                            children: Vec::new(),
                        },
                        |id, label, expanded, children| PreparedTreeNode {
                            id,
                            label,
                            expanded,
                            children,
                        },
                    )
                })
                .collect()
        }
        FileTreeView::List => {
            let mut list = filtered.collect::<Vec<_>>();
            list.sort_by(|left, right| compare_paths(left, right));
            list.into_iter()
                .map(|path| {
                    let normalized = normalize_tree_path_id(path);
                    PreparedTreeNode {
                        id: SharedString::from(format!("file:{normalized}")),
                        label: normalized,
                        expanded: false,
                        children: Vec::new(),
                    }
                })
                .collect()
        }
    };
    let all_expanded = repo_items_all_expanded(paths, expanded);
    Ok(PreparedRepoTree {
        nodes,
        all_expanded,
    })
}

pub fn build_path_tree_items(
    paths: &[PathBuf],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
    search_query: &str,
    options: FileTreeSearchOptions,
) -> Result<Vec<TreeItem>, String> {
    let query = search_query.trim();
    let compiled = if !query.is_empty() && !options.is_default() {
        CompiledFileTreeQuery::compile(query, options)?
    } else {
        None
    };
    let filtered = paths
        .iter()
        .filter(|path| {
            if query.is_empty() {
                return true;
            }
            let path_str = path.to_string_lossy();
            if let Some(compiled) = &compiled {
                compiled.matches(path_str.as_ref())
            } else {
                contains_ascii_case_insensitive(path_str.as_ref(), query)
            }
        })
        .map(PathBuf::as_path);

    let items = match view {
        FileTreeView::Tree => build_tree_items_for_paths(filtered, expanded, ""),
        FileTreeView::List => {
            let mut list = filtered.collect::<Vec<_>>();
            list.sort_by(|left, right| compare_paths(left, right));
            list.into_iter()
                .map(|path| {
                    TreeItem::new(
                        format!("file:{}", normalize_tree_path_id(path)),
                        path.to_string_lossy().into_owned(),
                    )
                })
                .collect()
        }
    };
    Ok(items)
}

pub fn prepare_repo_file_tree(
    paths: &[PathBuf],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
    search_query: &str,
) -> PreparedRepoTree {
    prepare_path_tree(
        paths,
        expanded,
        view,
        search_query,
        FileTreeSearchOptions::default(),
    )
    .unwrap_or(PreparedRepoTree {
        nodes: Vec::new(),
        all_expanded: false,
    })
}

pub fn build_repo_file_items(
    paths: &[PathBuf],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
    search_query: &str,
) -> Vec<TreeItem> {
    build_path_tree_items(
        paths,
        expanded,
        view,
        search_query,
        FileTreeSearchOptions::default(),
    )
    .unwrap_or_default()
}

pub fn repo_file_expansion_ids(paths: &[PathBuf]) -> HashSet<SharedString> {
    file_expansion_ids(paths.iter().map(PathBuf::as_path), "")
}

pub fn repo_items_all_expanded(paths: &[PathBuf], expanded: &HashSet<SharedString>) -> bool {
    paths_all_expanded(paths.iter().map(PathBuf::as_path), expanded, "")
}

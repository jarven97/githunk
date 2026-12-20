//! Tree data builders and item ID helpers shared across changed-files,
//! commit-files, and repository-explorer file trees.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use githunk_git_types::FileChange;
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
struct TreeNode<'a> {
    children: BTreeMap<String, TreeNode<'a>>,
    file: Option<&'a Path>,
}

fn normalize_tree_path_id(path: &Path) -> String {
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

pub fn selected_file_id_for_section(path: &Path, staged: bool) -> SharedString {
    selected_item_id_for_section(path, staged, false)
}

pub fn selected_item_id_for_section(path: &Path, staged: bool, is_folder: bool) -> SharedString {
    let section = if staged {
        ChangeSection::Staged
    } else {
        ChangeSection::Unstaged
    };
    let kind = if is_folder { "dir" } else { "file" };
    format!("{kind}:{}:{}", section.id(), normalize_tree_path_id(path)).into()
}

pub fn selected_tree_item_id(path: &Path, is_folder: bool) -> SharedString {
    let kind = if is_folder { "dir" } else { "file" };
    format!("{kind}:{}", normalize_tree_path_id(path)).into()
}

pub fn file_action_id(id: &str) -> SharedString {
    format!("{id}:stage").into()
}

pub fn selection_from_item_id(id: &str) -> Option<(PathBuf, bool)> {
    if let Some(path) = id
        .strip_prefix("file:unstaged:")
        .or_else(|| id.strip_prefix("dir:unstaged:"))
        && !path.is_empty()
    {
        return Some((PathBuf::from(path), false));
    }
    if let Some(path) = id
        .strip_prefix("file:staged:")
        .or_else(|| id.strip_prefix("dir:staged:"))
        && !path.is_empty()
    {
        return Some((PathBuf::from(path), true));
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

pub fn folder_path_from_tree_id(id: &str) -> Option<PathBuf> {
    id.strip_prefix("dir:")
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
                    ids.insert(
                        format!("dir:{}:{}", section.id(), normalize_tree_path_id(parent)).into(),
                    );
                }
            }
        }
    }
    ids
}

pub fn all_file_items_expanded(changes: &[FileChange], expanded: &HashSet<SharedString>) -> bool {
    if expanded.is_empty() {
        return false;
    }
    let mut buf = String::with_capacity(64);
    for section in ChangeSection::ALL {
        buf.clear();
        buf.push_str("group:");
        buf.push_str(section.id());
        if !expanded.contains(buf.as_str()) {
            return false;
        }
        for change in changes.iter().filter(|change| section.contains(change)) {
            for parent in change.path.ancestors().skip(1) {
                if !parent.as_os_str().is_empty() {
                    buf.clear();
                    buf.push_str("dir:");
                    buf.push_str(section.id());
                    buf.push(':');
                    buf.push_str(&normalize_tree_path_id(parent));
                    if !expanded.contains(buf.as_str()) {
                        return false;
                    }
                }
            }
        }
    }
    true
}

fn change_list_label(change: &FileChange, include_rename: bool) -> String {
    let new_path = normalize_tree_path_id(&change.path);
    if include_rename
        && let Some(old_path) = change.old_path.as_deref()
        && old_path != change.path.as_path()
    {
        return format!("{} → {new_path}", normalize_tree_path_id(old_path));
    }
    new_path
}

pub fn build_commit_items(
    files: &[FileChange],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
) -> Vec<TreeItem> {
    match view {
        FileTreeView::Tree => {
            build_tree_items_for_paths(files.iter().map(|f| f.path.as_path()), expanded, "")
        }
        FileTreeView::List => {
            let mut files = files.iter().collect::<Vec<_>>();
            files.sort_by(|left, right| compare_paths(&left.path, &right.path));
            files
                .into_iter()
                .map(|file| {
                    TreeItem::new(
                        format!("file:{}", normalize_tree_path_id(&file.path)),
                        change_list_label(file, true),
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
        .map(|parent| SharedString::from(format!("dir:{}", normalize_tree_path_id(parent))))
        .collect()
}

pub fn commit_items_all_expanded(files: &[FileChange], expanded: &HashSet<SharedString>) -> bool {
    if expanded.is_empty() {
        return !files
            .iter()
            .any(|f| f.path.parent().is_some_and(|p| !p.as_os_str().is_empty()));
    }
    let mut buf = String::with_capacity(64);
    for file in files {
        for parent in file.path.ancestors().skip(1) {
            if !parent.as_os_str().is_empty() {
                buf.clear();
                buf.push_str("dir:");
                buf.push_str(&normalize_tree_path_id(parent));
                if !expanded.contains(buf.as_str()) {
                    return false;
                }
            }
        }
    }
    true
}

#[inline]
fn contains_ascii_case_insensitive(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.len() > h.len() {
        return false;
    }
    h.windows(n.len())
        .any(|window| window.eq_ignore_ascii_case(n))
}

pub struct PreparedTreeNode {
    id: SharedString,
    label: String,
    expanded: bool,
    children: Vec<PreparedTreeNode>,
}

impl PreparedTreeNode {
    fn into_tree_item(self) -> TreeItem {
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

pub struct PreparedRepoTree {
    nodes: Vec<PreparedTreeNode>,
    pub all_expanded: bool,
}

impl PreparedRepoTree {
    pub fn into_tree_items(self) -> Vec<TreeItem> {
        self.nodes
            .into_iter()
            .map(PreparedTreeNode::into_tree_item)
            .collect()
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

/// Iteratively converts a [`TreeNode`] subtree into a target tree node type `T`
/// using an explicit heap stack so deeply nested repositories cannot overflow
/// the call stack (especially on `wasm32`).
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

fn build_prepared_node(
    name: String,
    node: TreeNode<'_>,
    rel_buf: &mut String,
    id_buf: &mut String,
    expanded: &HashSet<SharedString>,
    namespace: &str,
) -> PreparedTreeNode {
    build_tree_iterative(
        name,
        node,
        rel_buf,
        id_buf,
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
}

/// Builds a `Send`-safe intermediate representation of the repository file tree
/// so filtering, tree construction, and sorting can execute on a background
/// worker thread before converting into GPUI `TreeItem`s on the main thread.
pub fn prepare_repo_file_tree(
    paths: &[PathBuf],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
    search_query: &str,
) -> PreparedRepoTree {
    prepare_repo_file_tree_with_options(
        paths,
        expanded,
        view,
        search_query,
        githunk_git_types::SearchOptions::default(),
    )
    .unwrap_or(PreparedRepoTree {
        nodes: Vec::new(),
        all_expanded: false,
    })
}

/// Variant of [`prepare_repo_file_tree`] supporting VS Code-style case-sensitive,
/// whole-word, and regular-expression matching.
pub fn prepare_repo_file_tree_with_options(
    paths: &[PathBuf],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
    search_query: &str,
    options: githunk_git_types::SearchOptions,
) -> Result<PreparedRepoTree, String> {
    let query = search_query.trim();
    let compiled = if !query.is_empty() && !options.is_default() {
        githunk_git_types::CompiledSearchQuery::compile(query, options)?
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
                    build_prepared_node(name, node, &mut rel_buf, &mut id_buf, expanded, "")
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

pub fn build_repo_file_items(
    paths: &[PathBuf],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
    search_query: &str,
) -> Vec<TreeItem> {
    build_repo_file_items_with_options(
        paths,
        expanded,
        view,
        search_query,
        githunk_git_types::SearchOptions::default(),
    )
    .unwrap_or_default()
}

pub fn build_repo_file_items_with_options(
    paths: &[PathBuf],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
    search_query: &str,
    options: githunk_git_types::SearchOptions,
) -> Result<Vec<TreeItem>, String> {
    let query = search_query.trim();
    let compiled = if !query.is_empty() && !options.is_default() {
        githunk_git_types::CompiledSearchQuery::compile(query, options)?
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
                        format!("file:{}", path.display()),
                        path.to_string_lossy().into_owned(),
                    )
                })
                .collect()
        }
    };
    Ok(items)
}

pub fn repo_file_expansion_ids(paths: &[PathBuf]) -> HashSet<SharedString> {
    paths
        .iter()
        .flat_map(|path| path.ancestors().skip(1))
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(|parent| SharedString::from(format!("dir:{}", normalize_tree_path_id(parent))))
        .collect()
}

pub fn repo_items_all_expanded(paths: &[PathBuf], expanded: &HashSet<SharedString>) -> bool {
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
                buf.push_str(&normalize_tree_path_id(parent));
                if !expanded.contains(buf.as_str()) {
                    return false;
                }
            }
        }
    }
    has_any_folder
}

pub fn build_change_items(
    changes: &[FileChange],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
) -> Vec<TreeItem> {
    ChangeSection::ALL
        .into_iter()
        .map(|section| {
            let group_id = section.group_id();
            let mut children = build_section_change_items(changes, expanded, view, section);
            if children.is_empty() {
                children.push(TreeItem::new(format!("empty:{}", section.id()), ""));
            }
            TreeItem::new(group_id.clone(), section.label())
                .children(children)
                .expanded(expanded.contains(&group_id))
        })
        .collect()
}

#[derive(Clone, Debug, Default)]
pub struct ChangedFilesIndex {
    pub unstaged_count: usize,
    pub staged_count: usize,
    pub unstaged_folder_counts: HashMap<SharedString, usize>,
    pub staged_folder_counts: HashMap<SharedString, usize>,
    pub all_expanded: bool,
}

impl ChangedFilesIndex {
    pub fn build(
        changes: &[FileChange],
        expanded: &HashSet<SharedString>,
        view: FileTreeView,
    ) -> Self {
        let mut unstaged_count = 0usize;
        let mut staged_count = 0usize;
        let mut unstaged_folder_counts: HashMap<SharedString, usize> = HashMap::new();
        let mut staged_folder_counts: HashMap<SharedString, usize> = HashMap::new();
        let mut id_buf = String::with_capacity(80);

        for change in changes {
            if change.unstaged.is_some() {
                unstaged_count += 1;
                if view == FileTreeView::Tree {
                    for parent in change.path.ancestors().skip(1) {
                        if !parent.as_os_str().is_empty() {
                            id_buf.clear();
                            id_buf.push_str("dir:unstaged:");
                            id_buf.push_str(&normalize_tree_path_id(parent));
                            if let Some(count) = unstaged_folder_counts.get_mut(id_buf.as_str()) {
                                *count += 1;
                            } else {
                                unstaged_folder_counts
                                    .insert(SharedString::from(id_buf.as_str()), 1);
                            }
                        }
                    }
                }
            }
            if change.staged.is_some() {
                staged_count += 1;
                if view == FileTreeView::Tree {
                    for parent in change.path.ancestors().skip(1) {
                        if !parent.as_os_str().is_empty() {
                            id_buf.clear();
                            id_buf.push_str("dir:staged:");
                            id_buf.push_str(&normalize_tree_path_id(parent));
                            if let Some(count) = staged_folder_counts.get_mut(id_buf.as_str()) {
                                *count += 1;
                            } else {
                                staged_folder_counts.insert(SharedString::from(id_buf.as_str()), 1);
                            }
                        }
                    }
                }
            }
        }

        let all_expanded = if view == FileTreeView::Tree {
            expanded.contains("group:unstaged")
                && expanded.contains("group:staged")
                && unstaged_folder_counts
                    .keys()
                    .all(|id| expanded.contains(id))
                && staged_folder_counts.keys().all(|id| expanded.contains(id))
        } else {
            all_file_items_expanded(changes, expanded)
        };

        Self {
            unstaged_count,
            staged_count,
            unstaged_folder_counts,
            staged_folder_counts,
            all_expanded,
        }
    }

    pub fn section_count(&self, section: ChangeSection) -> usize {
        match section {
            ChangeSection::Unstaged => self.unstaged_count,
            ChangeSection::Staged => self.staged_count,
        }
    }

    pub fn folder_counts(&self, section: ChangeSection) -> &HashMap<SharedString, usize> {
        match section {
            ChangeSection::Unstaged => &self.unstaged_folder_counts,
            ChangeSection::Staged => &self.staged_folder_counts,
        }
    }
}

pub fn build_section_change_items(
    changes: &[FileChange],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
    section: ChangeSection,
) -> Vec<TreeItem> {
    match view {
        FileTreeView::Tree => {
            let namespace = match section {
                ChangeSection::Unstaged => "unstaged:",
                ChangeSection::Staged => "staged:",
            };
            build_tree_items_for_paths(
                changes
                    .iter()
                    .filter(|change| section.contains(change))
                    .map(|c| c.path.as_path()),
                expanded,
                namespace,
            )
        }
        FileTreeView::List => {
            let mut section_changes = changes
                .iter()
                .filter(|change| section.contains(change))
                .collect::<Vec<_>>();
            section_changes.sort_by(|left, right| compare_paths(&left.path, &right.path));
            let prefix = match section {
                ChangeSection::Unstaged => "file:unstaged:",
                ChangeSection::Staged => "file:staged:",
            };
            let include_rename = section == ChangeSection::Staged;
            section_changes
                .into_iter()
                .map(|change| {
                    TreeItem::new(
                        format!("{prefix}{}", normalize_tree_path_id(&change.path)),
                        change_list_label(change, include_rename),
                    )
                })
                .collect()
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
            if node.children.contains_key(name) {
                node = node.children.get_mut(name).expect("checked key");
            } else {
                node = node.children.entry(name.to_owned()).or_default();
            }
            if segments.peek().is_none() {
                node.file = Some(path);
            }
        }
    }
    root
}

fn build_tree_items_for_paths<'a>(
    paths: impl IntoIterator<Item = &'a Path>,
    expanded: &HashSet<SharedString>,
    namespace: &str,
) -> Vec<TreeItem> {
    let root = insert_paths_into_tree(paths);
    let mut rel_buf = String::with_capacity(64);
    let mut id_buf = String::with_capacity(80);
    sorted_children(root.children)
        .into_iter()
        .map(|(name, node)| build_item(name, node, &mut rel_buf, &mut id_buf, expanded, namespace))
        .collect()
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

fn build_item(
    name: String,
    node: TreeNode<'_>,
    rel_buf: &mut String,
    id_buf: &mut String,
    expanded: &HashSet<SharedString>,
    namespace: &str,
) -> TreeItem {
    build_tree_iterative(
        name,
        node,
        rel_buf,
        id_buf,
        expanded,
        namespace,
        TreeItem::new,
        |id, label, is_expanded, children| {
            TreeItem::new(id, label)
                .children(children)
                .expanded(is_expanded)
        },
    )
}

pub(crate) fn section_from_group_id(id: &str) -> Option<ChangeSection> {
    match id {
        "group:unstaged" => Some(ChangeSection::Unstaged),
        "group:staged" => Some(ChangeSection::Staged),
        _ => None,
    }
}

pub(crate) fn section_from_empty_id(id: &str) -> Option<ChangeSection> {
    match id {
        "empty:unstaged" => Some(ChangeSection::Unstaged),
        "empty:staged" => Some(ChangeSection::Staged),
        _ => None,
    }
}

pub(crate) fn section_from_path_id(id: &str) -> Option<ChangeSection> {
    if id.starts_with("file:unstaged:") || id.starts_with("dir:unstaged:") {
        Some(ChangeSection::Unstaged)
    } else if id.starts_with("file:staged:") || id.starts_with("dir:staged:") {
        Some(ChangeSection::Staged)
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChangeStatus {
    Staged,
    Unstaged,
    Conflicted,
}

impl ChangeStatus {
    pub(crate) fn for_section(section: ChangeSection, is_conflicted: bool) -> Self {
        match section {
            ChangeSection::Staged => Self::Staged,
            ChangeSection::Unstaged if is_conflicted => Self::Conflicted,
            ChangeSection::Unstaged => Self::Unstaged,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Staged => "S",
            Self::Unstaged => "U",
            Self::Conflicted => "!",
        }
    }
}

#[cfg(test)]
mod status_tests {
    use std::collections::HashSet;
    use std::path::PathBuf;

    use super::{
        ChangeSection, ChangeStatus, FileTreeView, prepare_repo_file_tree,
        selected_item_id_for_section,
    };

    #[test]
    fn change_status_marks_conflicted_unstaged_entries_with_bang() {
        assert_eq!(
            ChangeStatus::for_section(ChangeSection::Unstaged, true).label(),
            "!"
        );
        assert_eq!(
            ChangeStatus::for_section(ChangeSection::Unstaged, false).label(),
            "U"
        );
        assert_eq!(
            ChangeStatus::for_section(ChangeSection::Staged, true).label(),
            "S"
        );
    }

    #[test]
    fn normalizes_separators_and_preserves_colliding_folder_children() {
        assert_eq!(
            selected_item_id_for_section(
                PathBuf::from("src\\nested\\main.rs").as_path(),
                false,
                false,
            ),
            "file:unstaged:src/nested/main.rs"
        );
        let paths = vec![PathBuf::from("sub"), PathBuf::from("sub\\child.rs")];
        let prepared = prepare_repo_file_tree(&paths, &HashSet::new(), FileTreeView::Tree, "");
        assert_eq!(prepared.nodes.len(), 1);
        assert_eq!(prepared.nodes[0].id, "dir:sub");
        assert_eq!(prepared.nodes[0].children.len(), 1);
        assert_eq!(prepared.nodes[0].children[0].id, "file:sub/child.rs");
    }

    #[test]
    fn list_view_formats_renamed_files_while_keeping_new_path_ids() {
        use githunk_git_types::{ChangeKind, FileChange};

        let renamed = FileChange {
            path: PathBuf::from("src/new_name.rs"),
            old_path: Some(PathBuf::from("src/old_name.rs")),
            staged: Some(ChangeKind::Modified),
            unstaged: Some(ChangeKind::Modified),
        };
        let commit_items = super::build_commit_items(
            std::slice::from_ref(&renamed),
            &HashSet::new(),
            FileTreeView::List,
        );
        assert_eq!(commit_items.len(), 1);
        assert_eq!(commit_items[0].id, "file:src/new_name.rs");
        assert_eq!(commit_items[0].label, "src/old_name.rs → src/new_name.rs");

        let staged_items = super::build_section_change_items(
            std::slice::from_ref(&renamed),
            &HashSet::new(),
            FileTreeView::List,
            ChangeSection::Staged,
        );
        assert_eq!(staged_items.len(), 1);
        assert_eq!(staged_items[0].id, "file:staged:src/new_name.rs");
        assert_eq!(staged_items[0].label, "src/old_name.rs → src/new_name.rs");

        let unstaged_items = super::build_section_change_items(
            std::slice::from_ref(&renamed),
            &HashSet::new(),
            FileTreeView::List,
            ChangeSection::Unstaged,
        );
        assert_eq!(unstaged_items.len(), 1);
        assert_eq!(unstaged_items[0].id, "file:unstaged:src/new_name.rs");
        assert_eq!(unstaged_items[0].label, "src/new_name.rs");
    }

    #[test]
    fn deeply_nested_file_tree_builds_iteratively_without_stack_overflow() {
        let mut deep = PathBuf::new();
        for i in 0..500 {
            deep.push(format!("d{i}"));
        }
        deep.push("leaf.rs");
        let paths = vec![deep];
        let items = super::build_repo_file_items(&paths, &HashSet::new(), FileTreeView::Tree, "");
        assert_eq!(items.len(), 1);
        let mut cursor = &items[0];
        for i in 0..500 {
            assert_eq!(cursor.label, format!("d{i}"));
            assert_eq!(cursor.children.len(), 1);
            cursor = &cursor.children[0];
        }
        assert_eq!(cursor.label, "leaf.rs");
        assert!(cursor.children.is_empty());
    }
}

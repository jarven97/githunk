//! Git-specific file tree builders (staged/unstaged sections, commit files,
//! conflict mode) built on top of the pure UI `githunk-file-tree` crate.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use githunk_core::{FileChange, SearchOptions};
pub use githunk_file_tree::prepared_nodes_to_tree_items;
use githunk_file_tree::{
    FileEntry, FileTreeView, PreparedRepoTree, PreparedTreeNode, build_file_entry_items,
    build_path_tree_items, file_expansion_ids, normalize_tree_path_id, paths_all_expanded,
    prepare_file_entry_nodes, prepare_path_tree, prepare_tree_nodes_for_paths,
};
use gpui_kit::SharedString;
use gpui_kit::component::tree::TreeItem;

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

    pub fn contains_in_mode(self, change: &FileChange, in_conflict: bool) -> bool {
        if !in_conflict {
            return self.contains(change);
        }
        match self {
            Self::Unstaged => {
                change.is_conflict() || (change.unstaged.is_some() && change.staged.is_none())
            }
            Self::Staged => change.staged.is_some(),
        }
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

pub fn change_expansion_ids(changes: &[FileChange]) -> HashSet<SharedString> {
    let mut ids = ChangeSection::ALL
        .into_iter()
        .map(ChangeSection::group_id)
        .collect::<HashSet<_>>();
    for section in ChangeSection::ALL {
        let namespace = format!("{}:", section.id());
        ids.extend(file_expansion_ids(
            changes
                .iter()
                .filter(|change| section.contains(change))
                .map(|c| c.path.as_path()),
            &namespace,
        ));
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

fn change_entry(change: &FileChange, include_rename: bool) -> FileEntry {
    let mut entry = FileEntry::new(change.path.clone());
    if include_rename
        && let Some(old_path) = change.old_path.as_deref()
        && old_path != change.path.as_path()
    {
        let label = format!(
            "{} → {}",
            normalize_tree_path_id(old_path),
            normalize_tree_path_id(&change.path)
        );
        entry = entry.with_display_label(label);
    }
    entry
}

pub fn prepare_commit_nodes(
    files: &[FileChange],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
) -> Vec<PreparedTreeNode> {
    let entries: Vec<FileEntry> = files.iter().map(|file| change_entry(file, true)).collect();
    prepare_file_entry_nodes(&entries, expanded, view, "")
}

pub fn build_commit_items(
    files: &[FileChange],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
) -> Vec<TreeItem> {
    let entries: Vec<FileEntry> = files.iter().map(|file| change_entry(file, true)).collect();
    build_file_entry_items(&entries, expanded, view, "")
}

pub fn commit_expansion_ids(files: &[FileChange]) -> HashSet<SharedString> {
    file_expansion_ids(files.iter().map(|f| f.path.as_path()), "")
}

pub fn commit_items_all_expanded(files: &[FileChange], expanded: &HashSet<SharedString>) -> bool {
    if expanded.is_empty() {
        return !files
            .iter()
            .any(|f| f.path.parent().is_some_and(|p| !p.as_os_str().is_empty()));
    }
    paths_all_expanded(files.iter().map(|f| f.path.as_path()), expanded, "")
}

pub fn prepare_repo_file_tree_with_options(
    paths: &[PathBuf],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
    search_query: &str,
    options: SearchOptions,
) -> Result<PreparedRepoTree, String> {
    prepare_path_tree(paths, expanded, view, search_query, options)
}

pub fn build_repo_file_items_with_options(
    paths: &[PathBuf],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
    search_query: &str,
    options: SearchOptions,
) -> Result<Vec<TreeItem>, String> {
    build_path_tree_items(paths, expanded, view, search_query, options)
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
        Self::build_in_mode(changes, expanded, view, false)
    }

    pub fn build_in_mode(
        changes: &[FileChange],
        expanded: &HashSet<SharedString>,
        view: FileTreeView,
        in_conflict: bool,
    ) -> Self {
        let mut unstaged_count = 0usize;
        let mut staged_count = 0usize;
        let mut unstaged_folder_counts: HashMap<SharedString, usize> = HashMap::new();
        let mut staged_folder_counts: HashMap<SharedString, usize> = HashMap::new();
        let mut id_buf = String::with_capacity(80);

        for change in changes {
            if ChangeSection::Unstaged.contains_in_mode(change, in_conflict) {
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
            if ChangeSection::Staged.contains_in_mode(change, in_conflict) {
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
    build_section_change_items_in_mode(changes, expanded, view, section, false)
}

pub fn prepare_section_change_nodes_in_mode(
    changes: &[FileChange],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
    section: ChangeSection,
    in_conflict: bool,
) -> Vec<PreparedTreeNode> {
    let namespace = match section {
        ChangeSection::Unstaged => "unstaged:",
        ChangeSection::Staged => "staged:",
    };
    match view {
        FileTreeView::Tree => prepare_tree_nodes_for_paths(
            changes
                .iter()
                .filter(|change| section.contains_in_mode(change, in_conflict))
                .map(|c| c.path.as_path()),
            expanded,
            namespace,
        ),
        FileTreeView::List => {
            let include_rename = section == ChangeSection::Staged;
            let entries: Vec<FileEntry> = changes
                .iter()
                .filter(|change| section.contains_in_mode(change, in_conflict))
                .map(|change| change_entry(change, include_rename))
                .collect();
            prepare_file_entry_nodes(&entries, expanded, FileTreeView::List, namespace)
        }
    }
}

pub fn build_section_change_items_in_mode(
    changes: &[FileChange],
    expanded: &HashSet<SharedString>,
    view: FileTreeView,
    section: ChangeSection,
    in_conflict: bool,
) -> Vec<TreeItem> {
    prepared_nodes_to_tree_items(prepare_section_change_nodes_in_mode(
        changes,
        expanded,
        view,
        section,
        in_conflict,
    ))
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
mod tests {
    use super::*;
    use githunk_core::ChangeKind;

    #[test]
    fn builds_change_and_commit_trees_with_expected_ids() {
        let changes = vec![
            FileChange {
                path: PathBuf::from("src/app.ts"),
                old_path: None,
                staged: Some(ChangeKind::Modified),
                unstaged: Some(ChangeKind::Modified),
            },
            FileChange {
                path: PathBuf::from("README.md"),
                old_path: None,
                staged: None,
                unstaged: Some(ChangeKind::Added),
            },
        ];
        let expanded = change_expansion_ids(&changes);
        assert!(all_file_items_expanded(&changes, &expanded));

        let items = build_change_items(&changes, &expanded, FileTreeView::Tree);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id.as_ref(), "group:unstaged");
        assert_eq!(items[1].id.as_ref(), "group:staged");

        let commit_items = build_commit_items(&changes, &HashSet::new(), FileTreeView::List);
        assert_eq!(commit_items.len(), 2);
        assert_eq!(
            githunk_file_tree::file_path_from_tree_id(commit_items[0].id.as_ref()),
            Some(PathBuf::from("README.md"))
        );
    }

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
    fn list_view_formats_renamed_files_while_keeping_new_path_ids() {
        let renamed = FileChange {
            path: PathBuf::from("src/new_name.rs"),
            old_path: Some(PathBuf::from("src/old_name.rs")),
            staged: Some(ChangeKind::Modified),
            unstaged: Some(ChangeKind::Modified),
        };
        let commit_items = build_commit_items(
            std::slice::from_ref(&renamed),
            &HashSet::new(),
            FileTreeView::List,
        );
        assert_eq!(commit_items.len(), 1);
        assert_eq!(commit_items[0].id, "file:src/new_name.rs");
        assert_eq!(commit_items[0].label, "src/old_name.rs → src/new_name.rs");

        let staged_items = build_section_change_items(
            std::slice::from_ref(&renamed),
            &HashSet::new(),
            FileTreeView::List,
            ChangeSection::Staged,
        );
        assert_eq!(staged_items[0].id, "file:staged:src/new_name.rs");
        assert_eq!(staged_items[0].label, "src/old_name.rs → src/new_name.rs");

        let unstaged_items = build_section_change_items(
            std::slice::from_ref(&renamed),
            &HashSet::new(),
            FileTreeView::List,
            ChangeSection::Unstaged,
        );
        assert_eq!(unstaged_items[0].id, "file:unstaged:src/new_name.rs");
        assert_eq!(unstaged_items[0].label, "src/new_name.rs");
    }

    #[test]
    fn conflict_mode_excludes_staged_non_conflicted_submodule_from_conflicted_section() {
        let changes = vec![
            FileChange {
                path: PathBuf::from("main/src/components/item/ItemBatchOperatorBar/index.vue"),
                old_path: None,
                staged: None,
                unstaged: Some(ChangeKind::Conflict),
            },
            FileChange {
                path: PathBuf::from("earth-web"),
                old_path: None,
                staged: Some(ChangeKind::Modified),
                unstaged: Some(ChangeKind::Modified),
            },
            FileChange {
                path: PathBuf::from("auto_merged.ts"),
                old_path: None,
                staged: Some(ChangeKind::Modified),
                unstaged: None,
            },
            FileChange {
                path: PathBuf::from("local_only.txt"),
                old_path: None,
                staged: None,
                unstaged: Some(ChangeKind::Modified),
            },
        ];

        let conflict_index =
            ChangedFilesIndex::build_in_mode(&changes, &HashSet::new(), FileTreeView::List, true);
        assert_eq!(conflict_index.unstaged_count, 2);
        assert_eq!(conflict_index.staged_count, 2);

        let conflicted_ids: Vec<_> = build_section_change_items_in_mode(
            &changes,
            &HashSet::new(),
            FileTreeView::List,
            ChangeSection::Unstaged,
            true,
        )
        .into_iter()
        .map(|i| i.id)
        .collect();
        assert_eq!(
            conflicted_ids,
            vec![
                SharedString::from("file:unstaged:local_only.txt"),
                SharedString::from(
                    "file:unstaged:main/src/components/item/ItemBatchOperatorBar/index.vue"
                ),
            ]
        );
    }
}

use std::collections::HashSet;
use std::path::PathBuf;

use super::{
    ChangeSection, ChangeStatus, FileTreeView, prepare_repo_file_tree, selected_item_id_for_section,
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
    use githunk_core::{ChangeKind, FileChange};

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

#[test]
fn conflict_mode_excludes_staged_non_conflicted_submodule_from_conflicted_section() {
    use githunk_core::{ChangeKind, FileChange};

    let changes = vec![
        // `UU main/src/components/item/ItemBatchOperatorBar/index.vue`
        FileChange {
            path: PathBuf::from("main/src/components/item/ItemBatchOperatorBar/index.vue"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Conflict),
        },
        // `MM earth-web`: gitlink auto-merged in index, worktree HEAD still stale
        FileChange {
            path: PathBuf::from("earth-web"),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: Some(ChangeKind::Modified),
        },
        // `M  auto_merged.ts`
        FileChange {
            path: PathBuf::from("auto_merged.ts"),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        },
        // ` M local_only.txt`: purely unstaged non-conflict file stays visible
        FileChange {
            path: PathBuf::from("local_only.txt"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Modified),
        },
    ];

    let conflict_index = super::ChangedFilesIndex::build_in_mode(
        &changes,
        &HashSet::new(),
        FileTreeView::List,
        true,
    );
    assert_eq!(conflict_index.unstaged_count, 2);
    assert_eq!(conflict_index.staged_count, 2);

    let conflicted_items = super::build_section_change_items_in_mode(
        &changes,
        &HashSet::new(),
        FileTreeView::List,
        ChangeSection::Unstaged,
        true,
    );
    let conflicted_ids: Vec<&str> = conflicted_items
        .iter()
        .map(|item| item.id.as_ref())
        .collect();
    assert_eq!(
        conflicted_ids,
        vec![
            "file:unstaged:local_only.txt",
            "file:unstaged:main/src/components/item/ItemBatchOperatorBar/index.vue",
        ]
    );

    let staged_items = super::build_section_change_items_in_mode(
        &changes,
        &HashSet::new(),
        FileTreeView::List,
        ChangeSection::Staged,
        true,
    );
    let staged_ids: Vec<&str> = staged_items.iter().map(|item| item.id.as_ref()).collect();
    assert_eq!(
        staged_ids,
        vec!["file:staged:auto_merged.ts", "file:staged:earth-web"]
    );

    // Outside conflict mode, `MM earth-web` still appears in both sections.
    let normal_index = super::ChangedFilesIndex::build_in_mode(
        &changes,
        &HashSet::new(),
        FileTreeView::List,
        false,
    );
    assert_eq!(normal_index.unstaged_count, 3);
    assert_eq!(normal_index.staged_count, 2);
}

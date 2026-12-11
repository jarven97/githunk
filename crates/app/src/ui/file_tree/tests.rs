use super::*;
use githunk_git_core::ChangeKind;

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

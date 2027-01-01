rust_i18n::i18n!("locales", fallback = "en");
pub(crate) use rust_i18n::t;

pub fn set_locale(locale: &str) {
    rust_i18n::set_locale(locale);
}

pub use githunk_util::order as file_order;
pub mod generic_tree;
#[cfg(all(test, not(target_family = "wasm")))]
mod generic_tree_tests;
pub mod language_icons;
pub mod search;
pub mod tree_builder;

pub use file_order::{compare_file_names, compare_paths};
pub use generic_tree::{
    FileIconRenderFn, FileTreeExpandCallback, FileTreeLabels, FileTreeRowMeta,
    FileTreeSelectCallback, FileTreeTone, FileTreeViewToggleCallback, GenericFileTreeCallbacks,
    GenericFileTreeProps, render_generic_file_tree,
};
pub use language_icons::{FileIconAccent, FileIconSpec, file_icon_for_path};
pub use search::{CompiledFileTreeQuery, FileTreeSearchOptions, contains_ascii_case_insensitive};
pub use tree_builder::{
    FileEntry, FileTreeView, PreparedRepoTree, PreparedTreeNode, build_file_entry_items,
    build_path_tree_items, build_repo_file_items, build_tree_items_for_paths, file_expansion_ids,
    file_path_from_tree_id, folder_path_from_tree_id, normalize_tree_path_id,
    order_indices_for_file_tree_view, path_from_file_tree_id, paths_all_expanded,
    prepare_file_entry_nodes, prepare_path_tree, prepare_repo_file_tree,
    prepare_tree_nodes_for_paths, prepared_nodes_to_tree_items, repo_file_expansion_ids,
    repo_items_all_expanded, selected_tree_item_id,
};

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn builds_repo_file_tree_with_folders_before_files_and_search_filter() {
        let files = vec![
            PathBuf::from("src/main.rs"),
            PathBuf::from("src/lib.rs"),
            PathBuf::from("README.md"),
            PathBuf::from("Cargo.toml"),
        ];
        let expanded = repo_file_expansion_ids(&files);
        let items = build_repo_file_items(&files, &expanded, FileTreeView::Tree, "");
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].id.as_ref(), "dir:src");
        assert_eq!(items[1].id.as_ref(), "file:Cargo.toml");
        assert_eq!(items[2].id.as_ref(), "file:README.md");

        let filtered = build_repo_file_items(&files, &expanded, FileTreeView::List, "main");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].id.as_ref(), "file:src/main.rs");
    }

    #[test]
    fn ascii_case_insensitive_search_and_expansion_checks_work_on_nested_trees() {
        let files = vec![
            PathBuf::from("crates/App/Main.rs"),
            PathBuf::from("crates/App/Sub/Widget.tsx"),
            PathBuf::from("docs/Guide.MD"),
        ];
        let mut expanded = repo_file_expansion_ids(&files);
        assert!(repo_items_all_expanded(&files, &expanded));

        assert!(expanded.remove("dir:crates/App/Sub"));
        assert!(!repo_items_all_expanded(&files, &expanded));

        let filtered = build_repo_file_items(&files, &expanded, FileTreeView::Tree, "wIdGeT");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].id.as_ref(), "dir:crates");

        let all = build_repo_file_items(&files, &expanded, FileTreeView::List, "");
        assert_eq!(all.len(), 3);
    }

    #[test]
    fn path_tree_search_supports_case_whole_word_and_regex() {
        let files = vec![
            PathBuf::from("src/Main.rs"),
            PathBuf::from("src/main_helper.rs"),
            PathBuf::from("src/lib.rs"),
        ];
        let expanded = repo_file_expansion_ids(&files);

        let cs = build_path_tree_items(
            &files,
            &expanded,
            FileTreeView::List,
            "Main",
            FileTreeSearchOptions {
                case_sensitive: true,
                whole_word: false,
                regex: false,
            },
        )
        .unwrap();
        assert_eq!(cs.len(), 1);
        assert_eq!(cs[0].id.as_ref(), "file:src/Main.rs");

        let ww = build_path_tree_items(
            &files,
            &expanded,
            FileTreeView::List,
            "main",
            FileTreeSearchOptions {
                case_sensitive: false,
                whole_word: true,
                regex: false,
            },
        )
        .unwrap();
        assert_eq!(ww.len(), 1);
        assert_eq!(ww[0].id.as_ref(), "file:src/Main.rs");

        let re = build_path_tree_items(
            &files,
            &expanded,
            FileTreeView::List,
            r"(Main|lib)\.rs$",
            FileTreeSearchOptions {
                case_sensitive: true,
                whole_word: false,
                regex: true,
            },
        )
        .unwrap();
        assert_eq!(re.len(), 2);

        let bad = build_path_tree_items(
            &files,
            &expanded,
            FileTreeView::List,
            "[bad",
            FileTreeSearchOptions {
                case_sensitive: false,
                whole_word: false,
                regex: true,
            },
        );
        assert!(bad.is_err());
    }

    #[test]
    fn normalizes_separators_and_preserves_colliding_folder_children() {
        let paths = vec![PathBuf::from("sub"), PathBuf::from("sub\\child.rs")];
        let prepared = prepare_repo_file_tree(&paths, &HashSet::new(), FileTreeView::Tree, "");
        assert_eq!(prepared.nodes.len(), 1);
        assert_eq!(prepared.nodes[0].id, "dir:sub");
        assert_eq!(prepared.nodes[0].children.len(), 1);
        assert_eq!(prepared.nodes[0].children[0].id, "file:sub/child.rs");
    }

    #[test]
    fn file_entry_list_view_uses_display_label_and_deep_tree_is_iterative() {
        let entries =
            vec![FileEntry::new("src/new.rs").with_display_label("src/old.rs → src/new.rs")];
        let list = build_file_entry_items(&entries, &HashSet::new(), FileTreeView::List, "");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "file:src/new.rs");
        assert_eq!(list[0].label, "src/old.rs → src/new.rs");

        let mut deep = PathBuf::new();
        for i in 0..500 {
            deep.push(format!("d{i}"));
        }
        deep.push("leaf.rs");
        let items = build_repo_file_items(&[deep], &HashSet::new(), FileTreeView::Tree, "");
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
    fn order_indices_for_file_tree_view_matches_tree_and_list_order() {
        let paths = [
            PathBuf::from("README.md"),
            PathBuf::from("src/main.rs"),
            PathBuf::from("Cargo.toml"),
            PathBuf::from("alpha/mod.rs"),
        ];
        let refs: Vec<&std::path::Path> = paths.iter().map(|p| p.as_path()).collect();

        let tree_order: Vec<&str> = order_indices_for_file_tree_view(&refs, FileTreeView::Tree)
            .into_iter()
            .map(|i| refs[i].to_str().unwrap())
            .collect();
        assert_eq!(
            tree_order,
            vec!["alpha/mod.rs", "src/main.rs", "Cargo.toml", "README.md"]
        );

        let list_order: Vec<&str> = order_indices_for_file_tree_view(&refs, FileTreeView::List)
            .into_iter()
            .map(|i| refs[i].to_str().unwrap())
            .collect();
        assert_eq!(
            list_order,
            vec!["alpha/mod.rs", "Cargo.toml", "README.md", "src/main.rs"]
        );
    }
}

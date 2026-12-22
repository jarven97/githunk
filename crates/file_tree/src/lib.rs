pub mod changed_files;
pub mod file_order;
pub mod icon_plugin;
pub mod language_icons;
pub mod repo_files;
pub mod tree_builder;

rust_i18n::i18n!("locales", fallback = "en");

pub fn set_locale(locale: &str) {
    rust_i18n::set_locale(locale);
}

pub use changed_files::{
    FileTreeActionCallback, FileTreeBoolCallback, FileTreeCallbacks, FileTreePathCallback,
    FileTreePathFlagCallback, FileTreeProps, FileTreeStringCallback, FileTreeViewCallback,
    FileTreeWindowActionCallback, FileTreeWindowPathCallback, render_change_section_body,
    render_change_section_header, render_change_section_pane, render_changed_files,
    render_changed_files_toolbar,
};
pub use file_order::{compare_file_names, compare_paths};
pub use icon_plugin::{
    BuiltinFileIconProvider, BuiltinIconPackPlugin, FileIconRegistryGlobal, ThemePlugin,
    render_tree_item_icon, set_global_file_icon_registry,
};
pub use language_icons::{FileIconAccent, FileIconSpec, file_icon_for_path};
pub use repo_files::{
    ChangeStatusMaps, RepoFilesActionCallback, RepoFilesBoolCallback, RepoFilesCallbacks,
    RepoFilesPathCallback, RepoFilesProps, RepoFilesSearchOptionsCallback, RepoFilesViewCallback,
    build_change_status_maps, render_repo_files,
};
pub use tree_builder::{
    ChangeSection, ChangedFilesIndex, FileTreeView, PreparedRepoTree, all_file_items_expanded,
    build_change_items, build_commit_items, build_repo_file_items,
    build_repo_file_items_with_options, build_section_change_items,
    build_section_change_items_in_mode, change_expansion_ids, commit_expansion_ids,
    commit_items_all_expanded, file_action_id, file_path_from_tree_id, file_selection_from_item_id,
    path_from_file_tree_id, path_from_item_id, prepare_repo_file_tree,
    prepare_repo_file_tree_with_options, repo_file_expansion_ids, repo_items_all_expanded,
    selected_file_id_for_section, selected_item_id_for_section, selected_tree_item_id,
    selection_from_item_id,
};

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::PathBuf;

    use githunk_core::{ChangeKind, FileChange};

    use super::*;

    struct LocaleTestGuard(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

    impl Drop for LocaleTestGuard {
        fn drop(&mut self) {
            rust_i18n::set_locale("en");
        }
    }

    fn lock_locale_for_test() -> LocaleTestGuard {
        static LOCALE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        LocaleTestGuard(LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner()))
    }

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
            file_path_from_tree_id(commit_items[0].id.as_ref()),
            Some(PathBuf::from("README.md"))
        );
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

        // Removing one nested folder causes short-circuit to return false.
        assert!(expanded.remove("dir:crates/App/Sub"));
        assert!(!repo_items_all_expanded(&files, &expanded));

        // Mixed-case ASCII search matches without lowercasing allocations.
        let filtered = build_repo_file_items(&files, &expanded, FileTreeView::Tree, "wIdGeT");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].id.as_ref(), "dir:crates");

        // Empty query returns all top-level entries.
        let all = build_repo_file_items(&files, &expanded, FileTreeView::List, "");
        assert_eq!(all.len(), 3);

        // Commit expansion check also detects missing nested folders.
        let changes = vec![FileChange {
            path: PathBuf::from("a/b/c/file.rs"),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        }];
        let mut commit_expanded = commit_expansion_ids(&changes);
        assert!(commit_items_all_expanded(&changes, &commit_expanded));
        assert!(commit_expanded.remove("dir:a/b"));
        assert!(!commit_items_all_expanded(&changes, &commit_expanded));
    }

    #[test]
    fn repo_file_tree_search_supports_case_whole_word_and_regex() {
        let files = vec![
            PathBuf::from("src/Main.rs"),
            PathBuf::from("src/main_helper.rs"),
            PathBuf::from("src/lib.rs"),
        ];
        let expanded = repo_file_expansion_ids(&files);

        let cs = build_repo_file_items_with_options(
            &files,
            &expanded,
            FileTreeView::List,
            "Main",
            githunk_core::SearchOptions {
                case_sensitive: true,
                whole_word: false,
                regex: false,
            },
        )
        .unwrap();
        assert_eq!(cs.len(), 1);
        assert_eq!(cs[0].id.as_ref(), "file:src/Main.rs");

        let ww = build_repo_file_items_with_options(
            &files,
            &expanded,
            FileTreeView::List,
            "main",
            githunk_core::SearchOptions {
                case_sensitive: false,
                whole_word: true,
                regex: false,
            },
        )
        .unwrap();
        assert_eq!(ww.len(), 1);
        assert_eq!(ww[0].id.as_ref(), "file:src/Main.rs");

        let re = build_repo_file_items_with_options(
            &files,
            &expanded,
            FileTreeView::List,
            r"(Main|lib)\.rs$",
            githunk_core::SearchOptions {
                case_sensitive: true,
                whole_word: false,
                regex: true,
            },
        )
        .unwrap();
        assert_eq!(re.len(), 2);

        let bad = build_repo_file_items_with_options(
            &files,
            &expanded,
            FileTreeView::List,
            "[bad",
            githunk_core::SearchOptions {
                case_sensitive: false,
                whole_word: false,
                regex: true,
            },
        );
        assert!(bad.is_err());
    }

    #[test]
    fn file_tree_locales_have_identical_keys_and_switch_locale() {
        let keys = |source: &str| {
            source
                .lines()
                .filter_map(|line| {
                    let line = line.trim();
                    if line.is_empty() || line.starts_with('#') || line.starts_with("_version:") {
                        return None;
                    }
                    line.split_once(':').map(|(key, _)| key.to_string())
                })
                .collect::<std::collections::BTreeSet<_>>()
        };
        assert_eq!(
            keys(include_str!("../locales/en.yml")),
            keys(include_str!("../locales/zh-CN.yml"))
        );
        let _locale_guard = lock_locale_for_test();
        set_locale("zh-CN");
        assert_eq!(rust_i18n::t!("files.stage_all"), "全部暂存");
        set_locale("en");
        assert_eq!(rust_i18n::t!("files.stage_all"), "Stage all");
    }
}

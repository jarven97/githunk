use super::*;
use githunk_git_core::{RepoContext, RepoSnapshot, StashInfo, WorktreeInfo};

fn key(tab: &RepoTab) -> SidebarKey {
    SidebarKey {
        tab_id: tab.id,
        worktree: tab.active_worktree.clone(),
        revision: tab.sidebar_revision(),
        active_group: SidebarGroup::Local,
        collapsed_groups: GROUPS.map(|group| tab.is_sidebar_group_collapsed(group)),
        sidebar_collapsed: tab.is_sidebar_collapsed(),
        rem_size: px(16.),
        theme: ThemeMode::Dark,
        locale: crate::i18n::current(),
        grouping_separator: "/".to_owned(),
        collapsed_folders: tab.collapsed_sidebar_folders().clone(),
        search_queries: GROUPS.map(|group| tab.sidebar_search_query(group).to_owned()),
        search_options: tab.sidebar_search_options(),
        history_visibility: tab.history_visibility().clone(),
    }
}

fn repo_dir() -> PathBuf {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-tmp/sidebar-repository");
    std::fs::create_dir_all(path.join("vendor/lib")).expect("create sidebar fixture");
    path
}

fn tab() -> RepoTab {
    let repo = repo_dir();
    let mut tab = RepoTab::new(7, repo.clone());
    tab.apply_snapshot(RepoSnapshot {
        context: RepoContext {
            work_dir: repo.clone(),
            git_dir: repo.join(".git"),
            common_dir: repo.join(".git"),
            parent_stack: Vec::new(),
        },
        branch: "main".into(),
        head: None,
        merge_head: None,
        cherry_pick_head: None,
        revert_head: None,
        rebase_in_progress: false,
        bisect_in_progress: false,
        branches: vec!["main".into(), "feature".into()],
        remote_branches: vec!["origin/main".into()],
        tags: vec!["v1".into(), "v2".into()],
        branch_tips: Vec::new(),
        tag_tips: Vec::new(),
        branch_upstreams: Vec::new(),
        remotes: Vec::new(),
        remote_url: None,
        refs_fingerprint: 1,
        sidebar_fingerprint: 1,
        remote_and_tag_refs_stamp: None,
        stashes: vec![StashInfo {
            oid: [1; 20],
            reference: "stash@{0}".into(),
            subject: "Saved work".into(),
        }],
        worktrees: vec![WorktreeInfo {
            path: repo,
            branch: Some("main".into()),
            is_current: true,
            is_main: true,
            uncommitted_changes: 0,
            ahead: 0,
            behind: 0,
        }],
        submodules: vec!["vendor/lib".into()],
        changes: Vec::new(),
    });
    tab
}

#[test]
fn collapsing_a_group_reuses_cached_entries_and_keeps_all_headers() {
    let tab = tab();
    let mut cache = SidebarCache::new();
    cache.sync(&tab, &key(&tab), [true; 6]);
    assert_eq!(
        cache
            .groups
            .iter()
            .map(|group| group.entries.len())
            .sum::<usize>(),
        9
    );
    assert_eq!(cache.groups[SidebarGroup::Tags.index()].entries.len(), 2);
    let tags = cache.groups[SidebarGroup::Tags.index()].entries.as_ptr();
    let locals = cache.groups[SidebarGroup::Local.index()].entries.as_ptr();

    let mut tab = tab;
    tab.toggle_sidebar_group(SidebarGroup::Tags);
    let key = key(&tab);
    cache.sync(&tab, &key, [true; 6]);

    assert_eq!(
        cache.groups[SidebarGroup::Tags.index()].entries.as_ptr(),
        tags
    );
    assert_eq!(
        cache.groups[SidebarGroup::Local.index()].entries.as_ptr(),
        locals
    );
    assert_eq!(GROUPS.len(), 6);
    assert_eq!(
        GROUPS,
        [
            SidebarGroup::Local,
            SidebarGroup::Remote,
            SidebarGroup::Stashes,
            SidebarGroup::Tags,
            SidebarGroup::Worktrees,
            SidebarGroup::Submodules,
        ]
    );
    for (expected_index, group) in GROUPS.into_iter().enumerate() {
        assert_eq!(group.index(), expected_index);
    }
    assert_eq!(cache.groups[SidebarGroup::Tags.index()].entries.len(), 2);
}

#[test]
fn collapsing_a_group_does_not_collapse_the_sidebar() {
    let mut tab = tab();
    tab.toggle_sidebar();
    tab.toggle_sidebar_group(SidebarGroup::Local);

    assert!(tab.is_sidebar_collapsed());
    assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Local));
    assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Remote));
}

#[test]
fn sidebar_cache_refreshes_when_non_ref_data_changes() {
    let mut tab = tab();
    let mut cache = SidebarCache::new();
    cache.sync(&tab, &key(&tab), [true; 6]);
    let stashes = cache.groups[SidebarGroup::Stashes.index()].entries.clone();

    tab.apply_snapshot(tab.snapshot.clone().expect("test snapshot"));
    cache.sync(&tab, &key(&tab), [true; 6]);
    assert!(Rc::ptr_eq(
        &cache.groups[SidebarGroup::Stashes.index()].entries,
        &stashes
    ));

    let mut snapshot = tab.snapshot.clone().expect("test snapshot");
    snapshot.stashes[0].subject = "Updated stash".into();
    snapshot.sidebar_fingerprint += 1;
    tab.apply_snapshot(snapshot);
    cache.sync(&tab, &key(&tab), [true; 6]);
    assert_eq!(
        cache.groups[SidebarGroup::Stashes.index()].entries[0].label,
        "Updated stash"
    );
}

#[test]
fn submodule_paths_stay_inside_the_repository() {
    let repo = repo_dir();
    let outside = repo.with_file_name("sidebar-outside");
    std::fs::create_dir_all(&outside).expect("create outside fixture");

    assert_eq!(
        submodule_path(&repo, Path::new("vendor/lib")),
        std::fs::canonicalize(repo.join("vendor/lib")).ok()
    );
    assert_eq!(submodule_path(&repo, Path::new("")), None);
    assert_eq!(submodule_path(&repo, Path::new("../sidebar-outside")), None);
    assert_eq!(submodule_path(&repo, &outside), None);
}

#[cfg(unix)]
#[test]
fn submodule_paths_reject_symlinks_outside_the_repository() {
    use std::os::unix::fs::symlink;

    let repo = repo_dir();
    let outside = repo.with_file_name("sidebar-outside");
    std::fs::create_dir_all(&outside).expect("create outside fixture");
    let link = repo.join("escape");
    if link.exists() {
        std::fs::remove_file(&link).expect("remove old symlink fixture");
    }
    symlink(&outside, &link).expect("create symlink fixture");

    assert_eq!(submodule_path(&repo, Path::new("escape")), None);
}

#[test]
fn rail_ids_are_stable_and_do_not_conflict_with_inline_ids() {
    let entry = entry_id(7, SidebarGroup::Local, "main");
    let header = header_id(7, SidebarGroup::Tags);
    assert_eq!(SidebarScope::Inline.id(entry.clone()), entry);
    assert_ne!(SidebarScope::Rail.id(entry.clone()), entry);
    assert_eq!(
        SidebarScope::Rail.id(entry.clone()),
        SidebarScope::Rail.id(entry.clone())
    );
    assert_ne!(SidebarScope::Rail.id(header), SidebarScope::Rail.id(entry));
}

#[test]
fn only_leaf_entries_have_context_menu_targets() {
    let mut tab = tab();
    let mut snapshot = tab.snapshot.clone().expect("test snapshot");
    snapshot.branches = vec!["main".into(), "feature/one".into(), "feature/two".into()];
    tab.apply_snapshot(snapshot);
    let groups = group_caches(&tab, &key(&tab));
    let folders: Vec<_> = groups
        .iter()
        .flat_map(|group| group.entries.iter())
        .filter(|entry| entry.folder.is_some())
        .collect();

    assert!(!folders.is_empty());
    for folder in folders {
        if folder.remote_host.is_some() {
            assert!(matches!(folder.target, Some(SidebarTarget::Remote(_))));
        } else {
            assert!(folder.target.is_none());
        }
        assert!(matches!(folder.action, EntryAction::ToggleFolder(_)));
    }
    for leaf in groups
        .iter()
        .flat_map(|group| group.entries.iter())
        .filter(|entry| entry.folder.is_none() && entry.remote_host.is_none())
    {
        assert!(leaf.target.is_some());
        assert!(matches!(
            leaf.action,
            EntryAction::Inert | EntryAction::Select | EntryAction::OpenSubmodule { .. }
        ));
    }
}

#[test]
fn branch_and_tag_rows_select_on_click_and_checkout_on_double_click() {
    let tab = tab();
    let groups = group_caches(&tab, &key(&tab));

    for group in [
        SidebarGroup::Local,
        SidebarGroup::Remote,
        SidebarGroup::Tags,
    ] {
        let leaves: Vec<&SidebarEntry> = groups[group.index()]
            .entries
            .iter()
            .filter(|entry| entry.folder.is_none() && entry.remote_host.is_none())
            .collect();
        assert!(!leaves.is_empty());
        for leaf in leaves {
            // A single click jumps to the commit; the double click still
            // checks the branch or tag out.
            assert!(matches!(leaf.action, EntryAction::Select));
            match (leaf.group, leaf.target.as_ref(), leaf.checkout_action()) {
                (
                    SidebarGroup::Local,
                    Some(SidebarTarget::Branch(name)),
                    Some(SidebarGitAction::CheckoutBranch(branch)),
                ) => assert_eq!(&branch, name),
                (
                    SidebarGroup::Remote,
                    Some(SidebarTarget::Branch(name)),
                    Some(SidebarGitAction::CheckoutRemoteBranch(branch)),
                ) => assert_eq!(&branch, name),
                (
                    SidebarGroup::Tags,
                    Some(SidebarTarget::Tag(tag)),
                    Some(SidebarGitAction::CheckoutTag(name)),
                ) => assert_eq!(&name, tag),
                _ => panic!("branch and tag rows must derive a checkout action"),
            }
        }
    }

    let local = &groups[SidebarGroup::Local.index()].entries;
    let main = local
        .iter()
        .find(|entry| entry.label == "main")
        .expect("current branch row");
    assert!(main.active, "current branch stays highlighted");
    assert!(
        !local
            .iter()
            .any(|entry| entry.label == "feature" && entry.active)
    );

    let remote = &groups[SidebarGroup::Remote.index()].entries;
    let remote_leaf = remote
        .iter()
        .find(|entry| entry.label == "main")
        .expect("remote branch row");
    assert_eq!(
        remote_leaf.checkout_action(),
        Some(SidebarGitAction::CheckoutRemoteBranch("origin/main".into()))
    );

    let tags = &groups[SidebarGroup::Tags.index()].entries;
    assert_eq!(
        tags[0].checkout_action(),
        Some(SidebarGitAction::CheckoutTag("v1".into()))
    );
}

#[test]
fn non_branch_rows_keep_their_click_actions() {
    let tab = tab();
    let groups = group_caches(&tab, &key(&tab));

    let stash = &groups[SidebarGroup::Stashes.index()].entries[0];
    assert!(matches!(stash.action, EntryAction::Select));
    assert!(stash.checkout_action().is_none());

    let worktree = &groups[SidebarGroup::Worktrees.index()].entries[0];
    assert!(matches!(worktree.action, EntryAction::Inert));
    assert!(worktree.checkout_action().is_none());
    assert!(worktree.switch_worktree_action().is_some());

    let submodule = &groups[SidebarGroup::Submodules.index()].entries[0];
    assert!(matches!(
        submodule.action,
        EntryAction::OpenSubmodule { .. }
    ));
    assert!(submodule.checkout_action().is_none());

    let remote_folder = groups[SidebarGroup::Remote.index()]
        .entries
        .iter()
        .find(|entry| entry.folder.is_some())
        .expect("remote folder row");
    assert!(matches!(remote_folder.action, EntryAction::ToggleFolder(_)));
    assert!(remote_folder.checkout_action().is_none());
}

#[test]
fn menu_scope_rejects_other_tabs_and_worktrees() {
    assert!(sidebar_scope_matches(
        7,
        Path::new("/repo"),
        7,
        Path::new("/repo")
    ));
    assert!(!sidebar_scope_matches(
        8,
        Path::new("/repo"),
        7,
        Path::new("/repo")
    ));
    assert!(!sidebar_scope_matches(
        7,
        Path::new("/other"),
        7,
        Path::new("/repo")
    ));
}

#[test]
fn destructive_git_actions_require_confirmation() {
    assert!(SidebarGitAction::DeleteTag("v1".into()).is_dangerous());
    assert!(
        SidebarGitAction::Stash {
            reference: "stash@{0}".into(),
            action: SidebarStashAction::Drop,
        }
        .is_dangerous()
    );
    assert!(SidebarGitAction::RemoveWorktree(PathBuf::from("/repo")).is_dangerous());
    assert!(SidebarGitAction::RemoveSubmodule(PathBuf::from("vendor/lib")).is_dangerous());
    assert!(SidebarGitAction::DiscardSubmoduleChanges(PathBuf::from("vendor/lib")).is_dangerous());
    assert!(!SidebarGitAction::InitSubmodule(PathBuf::from("vendor/lib")).is_dangerous());
    assert!(!SidebarGitAction::UpdateSubmodule(PathBuf::from("vendor/lib")).is_dangerous());
    assert!(
        !SidebarGitAction::CommitSubmodule {
            path: PathBuf::from("vendor/lib"),
            message: super::menu::default_submodule_commit_message(Path::new("vendor/lib")),
        }
        .is_dangerous()
    );
    assert_eq!(
        super::menu::default_submodule_commit_message(Path::new("vendor/lib")),
        "update submodule vendor/lib"
    );
    assert!(!SidebarGitAction::CheckoutBranch("main".into()).is_dangerous());
    assert!(
        !SidebarGitAction::Stash {
            reference: "stash@{0}".into(),
            action: SidebarStashAction::Apply,
        }
        .is_dangerous()
    );
}

#[test]
fn rail_flyout_selection_closes_the_flyout_without_changing_the_rail() {
    gpui_kit::run_test_once(
        0,
        Box::new(|dispatcher| {
            let mut cx = gpui_kit::TestAppContext::build(
                dispatcher.clone(),
                Some("sidebar-rail-flyout-selection"),
            );
            let _entity_refcounts = cx.app.borrow().ref_counts_drop_handle();
            let view = cx.new(SidebarView::new);
            let entry = entry_id(7, SidebarGroup::Local, "main");
            cx.update(|cx| {
                view.update(cx, |view, cx| {
                    view.rail_group = Some(SidebarGroup::Tags);
                    view.select_entry(entry.clone(), true, cx);
                    assert_eq!(view.rail_group, None);
                    assert_eq!(view.cache.selected_id, Some(entry.clone()));
                    assert!(view.key.is_none());

                    view.rail_group = Some(SidebarGroup::Tags);
                    view.select_entry(entry.clone(), false, cx);
                    assert_eq!(view.rail_group, Some(SidebarGroup::Tags));
                    assert_eq!(view.cache.selected_id, Some(entry));
                    assert!(view.key.is_none());
                });
            });
            cx.run_until_parked();
            cx.update(|cx| {
                cx.background_executor().forbid_parking();
                cx.quit();
            });
            cx.run_until_parked();
            drop(cx);
            dispatcher.drain_tasks();
        }),
    );
}

#[test]
fn entry_ids_are_stable_across_refreshes_and_unique_across_groups_and_tabs() {
    let mut tab = tab();
    let first = group_caches(&tab, &key(&tab));
    tab.apply_snapshot(tab.snapshot.clone().expect("test snapshot"));
    let refreshed = group_caches(&tab, &key(&tab));
    assert_eq!(first[0].entries[0].id, refreshed[0].entries[0].id);

    let other_tab = RepoTab::new(8, PathBuf::from("/repo"));
    let other = group_caches(&tab, &key(&other_tab));
    assert_ne!(first[0].entries[0].id, other[0].entries[0].id);
    assert_ne!(first[0].entries[0].id, first[3].entries[0].id);
}

#[test]
fn tree_indentation_aligns_sibling_icons_and_indents_nested_leaves() {
    assert_eq!(entry_left_padding_rems(0, false), 1.75);
    for depth in 0..=4 {
        assert_eq!(
            entry_left_padding_rems(depth, true) + TREE_DISCLOSURE_SLOT,
            entry_left_padding_rems(depth, false)
        );
        assert!(
            entry_left_padding_rems(depth + 1, false)
                > entry_left_padding_rems(depth, true) + TREE_DISCLOSURE_SLOT
        );
    }
}

#[test]
fn sidebar_cache_search_filters_counts_and_preserves_ancestor_folders() {
    let mut tab = tab();
    tab.apply_snapshot(RepoSnapshot {
        branches: vec![
            "main".into(),
            "feature/login".into(),
            "sprint1-dev-featWorkspaceSettings".into(),
        ],
        tags: vec!["v1.0.0".into(), "release-batch".into()],
        ..tab.snapshot.clone().unwrap()
    });
    tab.set_sidebar_search_query(SidebarGroup::Local, "settings".into());
    tab.set_sidebar_search_query(SidebarGroup::Submodules, "vendor".into());
    let mut cache = SidebarCache::new();
    let search_key = SidebarKey {
        grouping_separator: "-".into(),
        ..key(&tab)
    };
    cache.sync(&tab, &search_key, [true; 6]);

    let local = &cache.groups[SidebarGroup::Local.index()];
    assert_eq!(local.filtered_leaf_count, 1);
    assert_eq!(local.visible_indices.len(), 3);
    assert_eq!(local.entries[local.visible_indices[0]].label, "sprint1");
    assert_eq!(local.entries[local.visible_indices[1]].label, "dev");
    assert_eq!(
        local.entries[local.visible_indices[2]].label,
        "featWorkspaceSettings"
    );

    // Other groups keep their own independent search state.
    let tags = &cache.groups[SidebarGroup::Tags.index()];
    assert_eq!(tags.filtered_leaf_count, 2);
    let submodules = &cache.groups[SidebarGroup::Submodules.index()];
    assert_eq!(submodules.filtered_leaf_count, 1);
    let sub_idx = submodules.visible_indices[0];
    assert_eq!(submodules.entries[sub_idx].label, "vendor/lib");
    assert_eq!(
        submodules.entries[sub_idx].submodule_meta,
        Some(SubmoduleEntryMeta {
            initialized: false,
            dirty: false,
            conflicted: false,
        })
    );

    let ranges = sidebar_highlight_ranges(
        "featWorkspaceSettings",
        Some("sprint1-dev-featWorkspaceSettings"),
        false,
        "dev settings",
    );
    assert_eq!(ranges, vec![13..21]);
}

#[test]
fn remote_host_rows_are_excluded_from_leaf_counts_and_reflect_visibility() {
    let mut tab = tab();
    let mut snapshot = tab.snapshot.clone().expect("test snapshot");
    snapshot.remotes = vec![
        githunk_git_core::RemoteInfo {
            name: "empty".into(),
            fetch_url: "https://example.invalid/empty.git".into(),
            push_url: None,
        },
        githunk_git_core::RemoteInfo {
            name: "origin".into(),
            fetch_url: "https://example.invalid/origin.git".into(),
            push_url: None,
        },
    ];
    tab.apply_snapshot(snapshot);
    tab.toggle_solo(VisibilityTarget::Remote("origin".into()));
    let initial_key = key(&tab);
    let groups = group_caches(&tab, &initial_key);
    let remote_group = &groups[SidebarGroup::Remote.index()];
    assert_eq!(remote_group.leaf_count, 1);
    assert_eq!(remote_group.entries.len(), 3);
    assert_eq!(
        entry_visibility_state(&remote_group.entries[1], &initial_key.history_visibility),
        EntryVisibilityState::Soloed
    );

    tab.toggle_hide(VisibilityTarget::Remote("origin".into()));
    let key_after = key(&tab);
    assert_eq!(
        entry_visibility_state(&remote_group.entries[1], &key_after.history_visibility),
        EntryVisibilityState::Hidden
    );
    assert_eq!(
        entry_visibility_state(&remote_group.entries[2], &key_after.history_visibility),
        EntryVisibilityState::Hidden
    );
}

#[test]
fn stashes_and_worktrees_omit_trailing_path_or_ref_suffixes_and_capture_worktree_status() {
    let mut tab = tab();
    let mut snapshot = tab.snapshot.clone().expect("test snapshot");
    let linked_path = snapshot.context.work_dir.with_file_name("linked-feature");
    snapshot.worktrees = vec![
        WorktreeInfo {
            path: snapshot.context.work_dir.clone(),
            branch: Some("main".into()),
            is_current: true,
            is_main: true,
            uncommitted_changes: 3,
            ahead: 2,
            behind: 1,
        },
        WorktreeInfo {
            path: linked_path,
            branch: Some("feature/wt".into()),
            is_current: false,
            is_main: false,
            uncommitted_changes: 5,
            ahead: 0,
            behind: 4,
        },
    ];
    tab.apply_snapshot(snapshot);

    let groups = group_caches(&tab, &key(&tab));
    let stash = &groups[SidebarGroup::Stashes.index()].entries[0];
    assert!(stash.suffix.is_none());

    let worktrees = &groups[SidebarGroup::Worktrees.index()].entries;
    assert_eq!(worktrees.len(), 2);
    assert!(worktrees[0].suffix.is_none());
    assert!(worktrees[1].suffix.is_none());
    assert_eq!(
        worktrees[0].worktree_meta,
        Some(WorktreeEntryMeta {
            is_main: true,
            uncommitted_changes: 3,
            ahead: 2,
            behind: 1,
        })
    );
    assert_eq!(
        worktrees[1].worktree_meta,
        Some(WorktreeEntryMeta {
            is_main: false,
            uncommitted_changes: 5,
            ahead: 0,
            behind: 4,
        })
    );
}

#[test]
fn resolves_remote_branch_checkout_to_tracking_local_or_new_local_branch() {
    let mut tab = tab();
    let mut snapshot = tab.snapshot.clone().expect("test snapshot");
    snapshot.remotes = vec![githunk_git_core::RemoteInfo {
        name: "origin".into(),
        fetch_url: "https://example.invalid/repo.git".into(),
        push_url: None,
    }];
    snapshot.branches = vec!["main".into(), "custom-local".into()];
    snapshot.branch_upstreams = vec![("custom-local".into(), "origin/upstream-ref".into())];
    snapshot.remote_branches = vec![
        "origin/main".into(),
        "origin/upstream-ref".into(),
        "origin/sprint2-dev-fixDialogTooltip".into(),
    ];
    tab.apply_snapshot(snapshot);
    let snapshot = tab.snapshot.as_ref().unwrap();

    assert_eq!(
        resolve_remote_branch_checkout(snapshot, "origin/main"),
        Some(("main".into(), false))
    );
    assert_eq!(
        resolve_remote_branch_checkout(snapshot, "origin/upstream-ref"),
        Some(("custom-local".into(), false))
    );
    assert_eq!(
        resolve_remote_branch_checkout(snapshot, "origin/sprint2-dev-fixDialogTooltip"),
        Some(("sprint2-dev-fixDialogTooltip".into(), true))
    );
}

#[test]
fn lazy_sidebar_cache_only_materializes_needed_groups_and_releases_collapsed_groups() {
    let tab = tab();
    let mut cache = SidebarCache::new();
    let initial_key = key(&tab);
    let branches_only = needed_groups_for(&initial_key, false, false, None);
    cache.sync(&tab, &initial_key, branches_only);

    assert!(cache.groups[SidebarGroup::Local.index()].materialized);
    assert!(cache.groups[SidebarGroup::Remote.index()].materialized);
    for inactive in [
        SidebarGroup::Tags,
        SidebarGroup::Stashes,
        SidebarGroup::Worktrees,
        SidebarGroup::Submodules,
    ] {
        let group = &cache.groups[inactive.index()];
        assert!(!group.materialized);
        assert!(group.entries.is_empty());
        assert!(group.visible_indices.is_empty());
    }
    assert_eq!(cache.groups[SidebarGroup::Tags.index()].leaf_count, 2);
    assert_eq!(cache.groups[SidebarGroup::Stashes.index()].leaf_count, 1);

    let tags_key = SidebarKey {
        active_group: SidebarGroup::Tags,
        ..initial_key.clone()
    };
    let tags_only = needed_groups_for(&tags_key, false, false, None);
    cache.sync(&tab, &tags_key, tags_only);
    assert!(cache.groups[SidebarGroup::Tags.index()].materialized);
    assert_eq!(cache.groups[SidebarGroup::Tags.index()].entries.len(), 2);
    assert!(!cache.groups[SidebarGroup::Local.index()].materialized);
    assert!(cache.groups[SidebarGroup::Local.index()].entries.is_empty());
    assert_eq!(cache.groups[SidebarGroup::Local.index()].leaf_count, 2);

    // Collapsing Remote within Branches releases its entries while keeping its count.
    let collapsed_remote = needed_groups_for(&initial_key, false, true, None);
    cache.sync(&tab, &initial_key, collapsed_remote);
    assert!(cache.groups[SidebarGroup::Local.index()].materialized);
    assert!(!cache.groups[SidebarGroup::Remote.index()].materialized);
    assert!(
        cache.groups[SidebarGroup::Remote.index()]
            .entries
            .is_empty()
    );
    assert_eq!(cache.groups[SidebarGroup::Remote.index()].leaf_count, 1);
}

#[test]
fn sidebar_cache_reuses_entries_rc_and_filters_via_indices_without_cloning() {
    let mut tab = tab();
    let mut cache = SidebarCache::new();
    let k1 = key(&tab);
    cache.sync(&tab, &k1, needed_groups_for(&k1, false, false, None));
    let before_rc = cache.groups[SidebarGroup::Local.index()].entries.clone();
    assert_eq!(
        cache.groups[SidebarGroup::Local.index()]
            .visible_indices
            .len(),
        2
    );

    tab.set_sidebar_search_query(SidebarGroup::Local, "main".into());
    let k2 = key(&tab);
    cache.sync(&tab, &k2, needed_groups_for(&k2, false, false, None));
    assert!(Rc::ptr_eq(
        &before_rc,
        &cache.groups[SidebarGroup::Local.index()].entries
    ));
    let local = &cache.groups[SidebarGroup::Local.index()];
    assert_eq!(local.visible_indices.len(), 1);
    assert_eq!(local.entries[local.visible_indices[0]].label, "main");

    // Case-sensitive miss and regex hit via SearchOptions
    tab.set_sidebar_search_query(SidebarGroup::Local, "MAIN".into());
    tab.set_sidebar_search_options(githunk_git_core::SearchOptions {
        case_sensitive: true,
        whole_word: false,
        regex: false,
    });
    let k3 = key(&tab);
    cache.sync(&tab, &k3, needed_groups_for(&k3, false, false, None));
    assert!(
        cache.groups[SidebarGroup::Local.index()]
            .visible_indices
            .is_empty()
    );

    tab.set_sidebar_search_query(SidebarGroup::Local, "^main$".into());
    tab.set_sidebar_search_options(githunk_git_core::SearchOptions {
        case_sensitive: true,
        whole_word: false,
        regex: true,
    });
    let k4 = key(&tab);
    cache.sync(&tab, &k4, needed_groups_for(&k4, false, false, None));
    assert_eq!(
        cache.groups[SidebarGroup::Local.index()]
            .visible_indices
            .len(),
        1
    );
}

#[test]
fn sidebar_entry_hover_tooltip_falls_back_to_full_label_for_popover_and_truncated_rows() {
    use super::render::entry_hover_tooltip;

    // Non-compact flyout popover row without explicit tooltip still exposes the full label.
    assert_eq!(
        entry_hover_tooltip(
            false,
            false,
            None,
            "feature/very-long-branch-name-that-truncates".into(),
        ),
        Some("feature/very-long-branch-name-that-truncates".into())
    );
    // Explicit richer tooltip (e.g. ahead/behind or worktree path) takes precedence.
    assert_eq!(
        entry_hover_tooltip(
            false,
            false,
            Some("/Users/dev/worktrees/feature-x".into()),
            "feature-x".into(),
        ),
        Some("/Users/dev/worktrees/feature-x".into())
    );
    // Empty label yields None rather than an empty tooltip bubble.
    assert_eq!(entry_hover_tooltip(false, true, None, "".into()), None);
}

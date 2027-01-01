use super::*;
use githunk_core::RepoContext;

fn sample_snapshot(path: &Path) -> RepoSnapshot {
    RepoSnapshot {
        context: RepoContext {
            work_dir: path.to_path_buf(),
            git_dir: path.join(".git"),
            common_dir: path.join(".git"),
            parent_stack: Vec::new(),
        },
        branch: "main".to_owned(),
        head: Some([1; 20]),
        merge_head: None,
        cherry_pick_head: None,
        revert_head: None,
        rebase_in_progress: false,
        bisect_in_progress: false,
        branches: vec![Arc::from("main")],
        remote_branches: vec![Arc::from("origin/main")],
        tags: Vec::new(),
        branch_tips: vec![(Arc::from("main"), [1; 20])],
        branch_tip_times: Vec::new(),
        tag_tips: Vec::new(),
        branch_upstreams: vec![(Arc::from("main"), Arc::from("origin/main"))],
        remotes: Vec::new(),
        remote_url: None,
        refs_fingerprint: 1,
        sidebar_fingerprint: 1,
        remote_and_tag_refs_stamp: None,
        stashes: Vec::new(),
        worktrees: Vec::new(),
        submodules: Vec::new(),
        initialized_submodules: Vec::new(),
        changes: Vec::new(),
    }
}

#[test]
fn apply_snapshot_clears_refs_loading_while_merge_working_tree_preserves_it() {
    let path = PathBuf::from("/tmp/githunk-repo-tab-test");
    let mut tab = RepoTab::new(1, path.clone());
    tab.apply_head_only_snapshot(sample_snapshot(&path));
    assert!(tab.is_local_refs_loading());
    assert!(tab.is_remote_refs_loading());

    // Merging only the working-tree half during staged startup must keep
    // ref loading flags active until the concurrent ref scans complete.
    tab.merge_working_tree_snapshot(sample_snapshot(&path));
    assert!(tab.is_local_refs_loading());
    assert!(tab.is_remote_refs_loading());

    // Applying a full snapshot (e.g. after push/refresh) must clear both
    // ref loading flags so the sidebar never gets stuck on skeletons.
    tab.apply_snapshot(sample_snapshot(&path));
    assert!(!tab.is_local_refs_loading());
    assert!(!tab.is_remote_refs_loading());
}

#[test]
fn apply_refs_only_snapshot_preserves_worktree_comparison_when_worktree_unchanged() {
    let path = PathBuf::from("/tmp/githunk-repo-tab-refs-only");
    let mut tab = RepoTab::new(1, path.clone());
    let mut base = sample_snapshot(&path);
    base.changes.push(FileChange {
        path: PathBuf::from("notes.txt"),
        old_path: None,
        staged: None,
        unstaged: Some(githunk_core::ChangeKind::Modified),
    });
    tab.apply_snapshot(base.clone());

    let target = Comparison::WorkingTree { oid: [1; 20] };
    tab.compare_commit_with_working_tree([1; 20]);
    tab.apply_comparison_files(target, base.changes.clone());
    tab.select_comparison_path(PathBuf::from("notes.txt"));
    tab.apply_comparison_diff(
        target,
        Arc::new(githunk_core::FileDiff {
            path: PathBuf::from("notes.txt"),
            old_path: None,
            rows: Arc::new(Vec::new()),
            patch: Arc::new("@@ -1 +1 @@\n-old\n+new\n".to_owned()),
            full_patch: Arc::new("@@ -1 +1 @@\n-old\n+new\n".to_owned()),
            added: 1,
            removed: 1,
            fingerprint: 42,
            submodule: None,
            image: None,
            binary: None,
            markdown_preview: None,
            markdown_before: None,
            conflict_stages: None,
            encoding: githunk_core::TextEncoding::Utf8,
            raw_before: None,
            raw_after: None,
        }),
    );
    assert!(tab.comparison_files(target).is_some());
    assert!(tab.comparison_diff().is_some());

    // Remote ref update (e.g. background `git fetch --all`) with unchanged HEAD
    // and working-tree changes must keep the active comparison files & diff intact.
    let mut fetched = base.clone();
    fetched.remote_branches.push(Arc::from("origin/feature"));
    fetched.refs_fingerprint = 2;
    tab.apply_refs_only_snapshot(fetched);
    assert!(tab.comparison_files(target).is_some());
    assert!(tab.comparison_diff().is_some());

    // Once HEAD actually moves, even a refs-only snapshot must invalidate the
    // stale worktree comparison diff.
    let mut moved_head = base;
    moved_head.head = Some([2; 20]);
    moved_head.refs_fingerprint = 3;
    tab.apply_refs_only_snapshot(moved_head);
    assert!(tab.comparison_files(target).is_none());
    assert!(tab.comparison_diff().is_none());
}

#[test]
fn remote_history_pagination_grows_linearly_and_never_shrinks_back() {
    let path = PathBuf::from("/tmp/githunk-repo-tab-remote-page");
    let mut tab = RepoTab::new(1, path.clone());
    tab.apply_snapshot(sample_snapshot(&path));
    tab.configure_history_pagination(Some(100));
    assert_eq!(tab.history_target_limit(), Some(100));

    assert!(tab.request_more_history());
    assert_eq!(tab.history_target_limit(), Some(200));

    assert!(tab.request_more_history());
    assert_eq!(tab.history_target_limit(), Some(300));
    assert!(!tab.is_history_window_shrinkable(0));
}

#[test]
fn diff_and_operation_generations_reject_stale_completions() {
    let path = PathBuf::from("/tmp/githunk-repo-tab-gen");
    let mut tab = RepoTab::new(1, path.clone());
    tab.apply_snapshot(sample_snapshot(&path));

    let target_a = ActiveDiff::WorkingTree {
        path: PathBuf::from("a.rs"),
    };
    let target_b = ActiveDiff::WorkingTree {
        path: PathBuf::from("b.rs"),
    };

    tab.set_active_diff(target_a.clone());
    let g1 = tab.begin_diff_load(target_a.clone()).expect("g1");
    assert!(tab.accepts_diff_result(target_a.clone(), g1));

    tab.set_active_diff(target_b.clone());
    let g2 = tab.begin_diff_load(target_b.clone()).expect("g2");
    assert!(!tab.accepts_diff_result(target_a, g1));
    assert!(tab.accepts_diff_result(target_b, g2));

    let op1 = tab.begin_operation();
    assert!(tab.accepts_operation(op1));
    let op2 = tab.begin_operation();
    assert!(!tab.accepts_operation(op1));
    assert!(tab.accepts_operation(op2));
}

#[test]
fn commit_drafts_remain_isolated_across_worktree_switches() {
    let wt_main = PathBuf::from("/tmp/githunk-wt-main");
    let wt_feat = PathBuf::from("/tmp/githunk-wt-feat");
    let mut tab = RepoTab::new(1, wt_main.clone());
    tab.apply_snapshot(sample_snapshot(&wt_main));
    tab.set_commit_message("main draft".to_owned());

    assert!(tab.begin_context_switch(wt_feat.clone(), Vec::new()));
    assert_eq!(tab.commit_message(), "");
    tab.set_commit_message("feature draft".to_owned());

    assert!(tab.begin_context_switch(wt_main.clone(), Vec::new()));
    assert_eq!(tab.commit_message(), "main draft");
}

#[test]
fn update_file_preview_text_updates_matching_text_and_ignores_mismatches() {
    let wt = PathBuf::from("/tmp/githunk-preview-edit");
    let mut tab = RepoTab::new(1, wt.clone());
    let path = PathBuf::from("src/lib.rs");
    let gen_id = tab.open_file_preview(path.clone());
    assert!(tab.apply_file_preview(
        gen_id,
        githunk_core::RepoFilePreview {
            path: path.clone(),
            size_bytes: 12,
            content: githunk_core::RepoFilePreviewContent::Text {
                text: Arc::new("fn a() {}\n".to_owned()),
                line_count: 1,
                is_markdown: false,
            },
            encoding: githunk_core::TextEncoding::Utf8,
            raw_bytes: None,
        },
    ));

    // Mismatched path is ignored.
    assert!(!tab.update_file_preview_text(Path::new("src/other.rs"), "noop".to_owned()));

    // Matching path updates text, line_count, and size_bytes while preserving is_markdown.
    assert!(tab.update_file_preview_text(&path, "fn a() {}\nfn b() {}\n".to_owned()));
    let preview = tab.file_preview().expect("preview present");
    assert_eq!(preview.size_bytes, "fn a() {}\nfn b() {}\n".len() as u64);
    match &preview.content {
        githunk_core::RepoFilePreviewContent::Text {
            text,
            line_count,
            is_markdown,
        } => {
            assert_eq!(text.as_str(), "fn a() {}\nfn b() {}\n");
            assert_eq!(*line_count, 2);
            assert!(!is_markdown);
        }
        other => panic!("expected text preview, got {other:?}"),
    }

    // Empty text sets line_count to 0 and size_bytes to 0.
    assert!(tab.update_file_preview_text(&path, String::new()));
    let preview = tab.file_preview().expect("preview present");
    assert_eq!(preview.size_bytes, 0);
    match &preview.content {
        githunk_core::RepoFilePreviewContent::Text {
            text, line_count, ..
        } => {
            assert_eq!(text.as_str(), "");
            assert_eq!(*line_count, 0);
        }
        other => panic!("expected text preview, got {other:?}"),
    }
}

#[test]
fn apply_snapshot_worktree_edit_preserves_active_comparison_files_and_diff() {
    let path = PathBuf::from("/tmp/githunk-repo-tab-wt-compare-watch");
    let mut tab = RepoTab::new(1, path.clone());
    let mut base = sample_snapshot(&path);
    base.changes.push(FileChange {
        path: PathBuf::from("notes.txt"),
        old_path: None,
        staged: None,
        unstaged: Some(githunk_core::ChangeKind::Modified),
    });
    tab.apply_snapshot(base.clone());

    let target = Comparison::WorkingTree { oid: [1; 20] };
    tab.compare_commit_with_working_tree([1; 20]);
    tab.apply_comparison_files(target, base.changes.clone());
    tab.select_comparison_path(PathBuf::from("notes.txt"));
    tab.apply_comparison_diff(
        target,
        Arc::new(githunk_core::FileDiff {
            path: PathBuf::from("notes.txt"),
            old_path: None,
            rows: Arc::new(Vec::new()),
            patch: Arc::new("@@ -1 +1 @@\n-old\n+new\n".to_owned()),
            full_patch: Arc::new("@@ -1 +1 @@\n-old\n+new\n".to_owned()),
            added: 1,
            removed: 1,
            fingerprint: 7,
            submodule: None,
            image: None,
            binary: None,
            markdown_preview: None,
            markdown_before: None,
            conflict_stages: None,
            encoding: githunk_core::TextEncoding::Utf8,
            raw_before: None,
            raw_after: None,
        }),
    );

    // Working-tree change while HEAD is unchanged must keep the active
    // comparison files & diff visible so neither the diff nor file list flashes.
    let mut edited = base.clone();
    edited.changes.push(FileChange {
        path: PathBuf::from("extra.txt"),
        old_path: None,
        staged: None,
        unstaged: Some(githunk_core::ChangeKind::Added),
    });
    tab.apply_snapshot(edited);
    assert!(tab.comparison_files(target).is_some());
    assert!(tab.comparison_diff().is_some());
    assert!(
        tab.begin_comparison_files_refresh(target),
        "in-place refresh should still be allowed while cached comparison files stay visible"
    );

    // Moving HEAD must still clear stale worktree comparison data.
    let mut moved_head = base;
    moved_head.head = Some([9; 20]);
    tab.apply_snapshot(moved_head);
    assert!(tab.comparison_files(target).is_none());
    assert!(tab.comparison_diff().is_none());
}

#[test]
fn apply_history_preserves_commit_diff_when_commit_still_exists() {
    let path = PathBuf::from("/tmp/githunk-repo-tab-history-commit-diff");
    let mut tab = RepoTab::new(1, path.clone());
    tab.apply_snapshot(sample_snapshot(&path));

    let make_commit =
        |oid: [u8; 20], parents: &[[u8; 20]], subject: &str| githunk_core::CommitInfo {
            oid,
            parents: parents.iter().copied().collect(),
            author: githunk_core::CompactAuthor::new("Tester", "tester@example.com"),
            authored_at: "2026-12-12T00:00:00Z".into(),
            subject: subject.into(),
            body: Default::default(),
            refs: Default::default(),
        };

    let oid = [1; 20];
    let commit = make_commit(oid, &[], "initial");
    let history = githunk_core::CommitHistory {
        head: Some(oid),
        commits: vec![commit.clone()],
        truncated: false,
        timings: Default::default(),
    };
    let layout = crate::types::layout_history_graph_with_colors(&history, true, false, None, None);
    tab.apply_history(history, layout);
    tab.select_commit(oid);
    tab.apply_commit_files(
        oid,
        vec![FileChange {
            path: PathBuf::from("a.rs"),
            old_path: None,
            staged: None,
            unstaged: Some(githunk_core::ChangeKind::Modified),
        }],
    );
    tab.select_commit_path(PathBuf::from("a.rs"));
    let target = ActiveDiff::Commit {
        oid,
        path: PathBuf::from("a.rs"),
    };
    tab.apply_diff(
        target.clone(),
        githunk_core::FileDiff {
            path: PathBuf::from("a.rs"),
            old_path: None,
            rows: Arc::new(Vec::new()),
            patch: Arc::new("@@ -1 +1 @@\n-a\n+b\n".to_owned()),
            full_patch: Arc::new("@@ -1 +1 @@\n-a\n+b\n".to_owned()),
            added: 1,
            removed: 1,
            fingerprint: 99,
            submodule: None,
            image: None,
            binary: None,
            markdown_preview: None,
            markdown_before: None,
            conflict_stages: None,
            encoding: githunk_core::TextEncoding::Utf8,
            raw_before: None,
            raw_after: None,
        },
    );
    let patch_ptr_before = Arc::as_ptr(&tab.diff().expect("commit diff").patch);

    // Reloading history (e.g. after background auto-fetch updates a remote ref)
    // while `oid` still exists must NOT clear the active immutable commit diff.
    let other_oid = [2; 20];
    let refreshed_history = githunk_core::CommitHistory {
        head: Some(oid),
        commits: vec![make_commit(other_oid, &[oid], "remote update"), commit],
        truncated: false,
        timings: Default::default(),
    };
    let refreshed_layout =
        crate::types::layout_history_graph_with_colors(&refreshed_history, true, false, None, None);
    tab.apply_history(refreshed_history, refreshed_layout);
    assert_eq!(tab.active_diff_target(), Some(target));
    assert_eq!(
        Arc::as_ptr(&tab.diff().expect("commit diff preserved").patch),
        patch_ptr_before
    );

    // If `oid` is actually removed from history, the active diff must still clear.
    let without_oid = githunk_core::CommitHistory {
        head: Some(other_oid),
        commits: vec![make_commit(other_oid, &[], "rewritten")],
        truncated: false,
        timings: Default::default(),
    };
    let without_layout =
        crate::types::layout_history_graph_with_colors(&without_oid, true, false, None, None);
    tab.apply_history(without_oid, without_layout);
    assert!(tab.diff().is_none());
    assert!(tab.active_diff_target().is_none());
}

#[test]
fn normalized_path_components_handles_windows_verbatim_case_and_separators() {
    use super::history::normalized_path_components;

    let parent = normalized_path_components(
        Path::new(r"\\?\C:\Users\runneradmin\AppData\Local\Temp\repo"),
        true,
        false,
    );
    let child = normalized_path_components(
        Path::new(r"c:\Users\RunnerAdmin\AppData\Local\Temp\repo\vendor/sub"),
        true,
        false,
    );
    let sibling = normalized_path_components(
        Path::new(r"C:\Users\runneradmin\AppData\Local\Temp\repo-other"),
        true,
        false,
    );
    assert!(child.starts_with(&parent));
    assert_ne!(child, parent);
    assert!(!sibling.starts_with(&parent));

    let unc_parent =
        normalized_path_components(Path::new(r"\\?\UNC\Server\Share\Repo"), true, false);
    let unc_child =
        normalized_path_components(Path::new(r"\\server\share\repo\vendor/sub"), true, false);
    assert!(unc_child.starts_with(&unc_parent));

    let remote_parent = normalized_path_components(Path::new("/srv/repo"), true, false);
    let remote_child = normalized_path_components(Path::new("/srv/repo/vendor/sub"), true, false);
    assert!(remote_child.starts_with(&remote_parent));

    let mac_parent = normalized_path_components(Path::new("/private/var/tmp/repo"), false, true);
    let mac_child = normalized_path_components(Path::new("/var/tmp/repo/vendor/sub"), false, true);
    assert!(mac_child.starts_with(&mac_parent));
}

#[cfg(unix)]
#[test]
fn clear_solo_under_parent_resolves_symlinked_ancestor_for_nonexistent_submodule_path() {
    let base =
        std::env::temp_dir().join(format!("githunk-solo-symlink-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let real_parent = base.join("real_repo");
    let link_parent = base.join("link_repo");
    std::fs::create_dir_all(&real_parent).expect("create real_repo");
    std::os::unix::fs::symlink(&real_parent, &link_parent).expect("create symlink");

    let canonical_parent =
        githunk_util::path::canonicalize_path(&real_parent).expect("canonicalize real_repo");
    let unmaterialized_sub = link_parent.join("vendor/sub");

    let mut tab = RepoTab::new(1, canonical_parent.clone());
    assert!(tab.begin_context_switch(unmaterialized_sub.clone(), vec![canonical_parent.clone()]));
    assert!(tab.toggle_solo(githunk_core::VisibilityTarget::LocalBranch("main".into())));
    assert_eq!(tab.history_visibility().solo.len(), 1);

    assert!(tab.begin_context_switch(canonical_parent.clone(), Vec::new()));
    assert!(tab.clear_solo_under_parent(&canonical_parent, &[]));

    assert!(tab.begin_context_switch(unmaterialized_sub, vec![canonical_parent]));
    assert!(
        tab.history_visibility().solo.is_empty(),
        "clearing solo under canonical parent must clear cached child submodule under symlinked alias"
    );

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn in_flight_pushes_allow_distinct_targets_and_block_duplicates_and_non_push_ops() {
    let path = PathBuf::from("/tmp/githunk-repo-tab-concurrent-push");
    let mut tab = RepoTab::new(1, path.clone());
    tab.apply_snapshot(sample_snapshot(&path));

    let main_key = RepoTab::push_branch_key("main");
    let feature_key = RepoTab::push_branch_key("feature");
    let tag_key = RepoTab::push_tag_key("origin", "v1.0.0");

    assert_eq!(tab.current_branch_push_key(), main_key);
    assert!(tab.can_push_target(&main_key));
    assert!(tab.can_push_target(&feature_key));
    assert!(tab.can_push_target(&tag_key));

    // Start pushing `main`.
    let main_push = tab
        .begin_push(main_key.clone(), "Pushing...".to_owned())
        .expect("main push starts");
    assert!(tab.is_pushing());
    assert_eq!(tab.in_flight_push_count(), 1);
    assert_eq!(tab.busy.as_deref(), Some("Pushing..."));
    assert!(!tab.can_push_target(&main_key));
    assert!(
        tab.begin_push(main_key.clone(), "Pushing...".to_owned())
            .is_none()
    );

    // Distinct branch & tag remain pushable while `main` is pushing.
    assert!(tab.can_push_target(&feature_key));
    assert!(tab.can_push_target(&tag_key));
    let feature_push = tab
        .begin_push(feature_key.clone(), "Pushing...".to_owned())
        .expect("feature push starts concurrently");
    assert_eq!(tab.in_flight_push_count(), 2);
    assert_eq!(tab.busy.as_deref(), Some("Pushing... (+1)"));
    assert!(!tab.can_push_target(&feature_key));

    // Finishing `main` keeps `busy` and `is_pushing` active until `feature` finishes too.
    assert!(tab.finish_push(main_push));
    assert!(tab.is_pushing());
    assert_eq!(tab.in_flight_push_count(), 1);
    assert_eq!(tab.busy.as_deref(), Some("Pushing..."));
    assert!(tab.can_push_target(&main_key));
    assert!(!tab.can_push_target(&feature_key));

    // Finishing the last push clears busy state completely.
    assert!(tab.finish_push(feature_push));
    assert!(!tab.is_pushing());
    assert_eq!(tab.in_flight_push_count(), 0);
    assert!(tab.busy.is_none());
    assert!(tab.active_toolbar_op.is_none());

    // Non-push busy operations must still block all pushes.
    tab.busy = Some("Pulling...".to_owned());
    tab.active_toolbar_op = Some(ActiveToolbarOperation::Pull);
    assert!(!tab.can_push_target(&main_key));
    assert!(tab.begin_push(main_key, "Pushing...".to_owned()).is_none());
}

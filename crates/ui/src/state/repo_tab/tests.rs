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

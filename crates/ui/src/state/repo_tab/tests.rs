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

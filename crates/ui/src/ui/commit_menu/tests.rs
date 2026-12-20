use super::*;

#[test]
fn commit_menu_capabilities_adapt_to_row_types() {
    // Plain intermediate commit (no branches, 1 parent, not HEAD)
    let plain = CommitRowMenuCapabilities::from_context(&CommitMenuFacts::default(), 1, false);
    assert!(!plain.show_remote_sync);
    assert!(!plain.show_checkout_submenu);
    assert!(!plain.show_worktree_submenu);
    assert!(plain.show_cherry_pick);
    assert!(plain.show_edit_message);
    assert!(plain.show_revert);
    assert!(plain.show_move_up);
    assert!(plain.show_drop_and_move);
    assert!(!plain.show_rename_branch);
    assert!(!plain.show_delete_local_branch);
    assert!(!plain.show_delete_remote_branch);
    assert!(!plain.show_delete_both_branches);

    // Current HEAD tip commit (both unfocused and focused on the branch match)
    let head_facts = CommitMenuFacts {
        current_branch: Some("main".to_owned()),
        ..Default::default()
    };
    let head = CommitRowMenuCapabilities::from_context(&head_facts, 1, true);
    assert!(head.show_remote_sync);
    assert!(!head.show_checkout_submenu);
    assert!(head.show_worktree_submenu);
    assert!(head.show_rename_branch);
    assert!(!head.show_move_up);
    assert!(head.show_drop_and_move);
    assert!(head.show_delete_local_branch);
    let head_focused = CommitMenuFacts {
        focused_branch: Some("main".to_owned()),
        ..head_facts
    };
    assert_eq!(
        CommitRowMenuCapabilities::from_context(&head_focused, 1, true),
        head
    );

    // Local branch tip with matching remote tracking branch (not HEAD)
    let branch_facts = CommitMenuFacts {
        branches: vec!["feat/x".to_owned()],
        remote_branches: vec!["origin/feat/x".to_owned()],
        remote: Some("origin".to_owned()),
        ..Default::default()
    };
    let branch = CommitRowMenuCapabilities::from_context(&branch_facts, 1, false);
    assert!(!branch.show_remote_sync);
    assert!(branch.show_checkout_submenu);
    assert!(branch.show_worktree_submenu);
    assert!(branch.show_rename_branch);
    assert!(branch.show_move_up);
    assert!(branch.show_delete_local_branch);
    assert!(branch.show_delete_remote_branch);
    assert!(branch.show_delete_both_branches);
    let branch_focused = CommitMenuFacts {
        focused_branch: Some("feat/x".to_owned()),
        ..branch_facts
    };
    assert_eq!(
        CommitRowMenuCapabilities::from_context(&branch_focused, 1, false),
        branch
    );

    // Merge commit (2 parents)
    let merge = CommitRowMenuCapabilities::from_context(&CommitMenuFacts::default(), 2, false);
    assert!(!merge.show_cherry_pick);
    assert!(!merge.show_edit_message);
    assert!(!merge.show_revert);
    assert!(!merge.show_move_up);
    assert!(!merge.show_drop_and_move);

    // Root commit (0 parents)
    let root = CommitRowMenuCapabilities::from_context(&CommitMenuFacts::default(), 0, false);
    assert!(!root.show_move_up);
    assert!(!root.show_drop_and_move);
    assert!(root.show_cherry_pick);
}

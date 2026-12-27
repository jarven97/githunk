use super::fixtures::OID_C7;
use super::*;

#[test]
fn demo_repo_supports_stage_unstage_commit_checkout_discard_and_reset() {
    let demo = DemoRepoBackend::new();
    let initial_head = demo.head_hex().unwrap().unwrap();
    assert_eq!(demo.list_changes().unwrap().len(), 5);
    assert_eq!(demo.list_commits(20).unwrap().len(), 8);
    assert!(!demo.list_refs().unwrap().is_empty());
    assert!(!demo.list_stashes().unwrap().is_empty());
    assert!(!demo.list_worktrees().unwrap().is_empty());
    assert!(!demo.list_submodules().unwrap().is_empty());

    let diff = demo
        .file_diff(Path::new("src/main.rs"), true)
        .expect("file diff");
    assert!(diff.old_content.is_some());
    assert!(diff.new_content.is_some());

    // Stage an untracked file and verify it becomes Added in staged.
    demo.stage_file(Path::new("docs/architecture.md")).unwrap();
    let doc = demo
        .list_changes()
        .unwrap()
        .into_iter()
        .find(|c| c.path == Path::new("docs/architecture.md"))
        .unwrap();
    assert_eq!(doc.staged, Some(ChangeKind::Added));
    assert_eq!(doc.unstaged, None);

    // Unstage src/main.rs and verify it moves to unstaged.
    demo.unstage_file(Path::new("src/main.rs")).unwrap();
    let main = demo
        .list_changes()
        .unwrap()
        .into_iter()
        .find(|c| c.path == Path::new("src/main.rs"))
        .unwrap();
    assert_eq!(main.staged, None);
    assert_eq!(main.unstaged, Some(ChangeKind::Modified));

    // Discard unstaged file.
    demo.discard_file(Path::new("scripts/legacy.sh")).unwrap();
    assert!(
        !demo
            .list_changes()
            .unwrap()
            .iter()
            .any(|c| c.path == Path::new("scripts/legacy.sh"))
    );

    // Commit staged changes advances HEAD and prepends commit to history.
    demo.commit("feat: demo commit").unwrap();
    assert_eq!(demo.commit_count(), 1);
    assert_ne!(demo.head_hex().unwrap().unwrap(), initial_head);
    assert_eq!(demo.list_commits(20).unwrap().len(), 9);
    assert_eq!(
        demo.list_commits(1).unwrap()[0].subject,
        "feat: demo commit"
    );

    // Checkout another local branch.
    demo.checkout_ref("feat/web-workbench").unwrap();
    assert_eq!(demo.head_hex().unwrap().as_deref(), Some(OID_C7));

    // Reset restores initial state.
    demo.reset();
    assert_eq!(demo.commit_count(), 0);
    assert_eq!(demo.head_hex().unwrap().unwrap(), initial_head);
    assert_eq!(demo.list_changes().unwrap().len(), 5);
    assert_eq!(demo.list_commits(20).unwrap().len(), 8);
}

#[test]
fn demo_repo_supports_reset_commit_undo_and_redo() {
    let demo = DemoRepoBackend::new();
    let prev_head = demo.head_hex().unwrap().unwrap();

    // Initial state has src/main.rs (staged) and src/diff/renderer.rs (staged + unstaged).
    demo.commit("feat: test undo commit").unwrap();
    let committed_head = demo.head_hex().unwrap().unwrap();
    assert_ne!(committed_head, prev_head);
    assert_eq!(demo.list_commits(20).unwrap().len(), 9);
    assert!(!demo.list_changes().unwrap().iter().any(|c| c.is_staged()));

    // Undo commit via soft reset restores HEAD, commit count, and staged files.
    demo.reset_commit(&prev_head, ResetMode::Soft).unwrap();
    assert_eq!(
        demo.head_hex().unwrap().as_deref(),
        Some(prev_head.as_str())
    );
    assert_eq!(demo.list_commits(20).unwrap().len(), 8);
    let changes_after_undo = demo.list_changes().unwrap();
    let main_file = changes_after_undo
        .iter()
        .find(|c| c.path == Path::new("src/main.rs"))
        .expect("src/main.rs restored");
    assert_eq!(main_file.staged, Some(ChangeKind::Modified));
    let renderer_file = changes_after_undo
        .iter()
        .find(|c| c.path == Path::new("src/diff/renderer.rs"))
        .expect("src/diff/renderer.rs preserved");
    assert_eq!(renderer_file.staged, Some(ChangeKind::Modified));
    assert_eq!(renderer_file.unstaged, Some(ChangeKind::Modified));

    // Redo commit via soft reset restores committed HEAD and clears staged entries.
    demo.reset_commit(&committed_head, ResetMode::Soft).unwrap();
    assert_eq!(
        demo.head_hex().unwrap().as_deref(),
        Some(committed_head.as_str())
    );
    assert_eq!(demo.list_commits(20).unwrap().len(), 9);
    assert!(!demo.list_changes().unwrap().iter().any(|c| c.is_staged()));

    // Mixed reset unstages restored files; Hard reset clears all working tree changes.
    demo.reset_commit(&prev_head, ResetMode::Mixed).unwrap();
    assert!(!demo.list_changes().unwrap().iter().any(|c| c.is_staged()));
    assert!(demo.list_changes().unwrap().iter().any(
        |c| c.path == Path::new("src/main.rs") && c.unstaged == Some(ChangeKind::Modified)
    ));

    demo.reset_commit(&prev_head, ResetMode::Hard).unwrap();
    assert!(demo.list_changes().unwrap().is_empty());

    // Unknown commit returns NotFound.
    assert!(matches!(
        demo.reset_commit("0000000000000000000000000000000000000000", ResetMode::Soft),
        Err(BackendError::NotFound(_))
    ));
}

#[test]
fn demo_repo_handles_missing_diff_unknown_ref_and_empty_commit() {
    let demo = DemoRepoBackend::new();

    let fallback = demo
        .file_diff(Path::new("does/not/exist.rs"), false)
        .expect("demo fallback preview");
    assert_eq!(fallback.path, "does/not/exist.rs");
    assert!(fallback.old_content.is_none());
    assert!(
        fallback
            .new_content
            .as_deref()
            .is_some_and(|s| s.contains("does/not/exist.rs"))
    );
    assert!(demo.checkout_ref("nonexistent/branch").is_err());

    // Unstage everything staged so committing without staged files fails gracefully.
    demo.unstage_file(Path::new("src/main.rs")).unwrap();
    demo.unstage_file(Path::new("src/diff/renderer.rs"))
        .unwrap();
    assert!(demo.commit("should fail with nothing staged").is_err());
}

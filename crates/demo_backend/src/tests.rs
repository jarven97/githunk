use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use githunk_backend::{AsyncRepoReadService, AsyncRepoWriteService, RepoBackend};
use githunk_core::RepoTargetKind;

use super::fixtures::{
    LINKED_WORKTREE_PATH, MAIN_WORKTREE_PATH, OID_C5, OID_C7, SUB_OID_2, SUB_OID_3,
    SUBMODULE_WORK_DIR,
};
use super::*;

fn block_on_ready<F: Future>(fut: F) -> F::Output {
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = std::pin::pin!(fut);
    match Pin::as_mut(&mut fut).poll(&mut cx) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("demo async service future unexpectedly returned Pending"),
    }
}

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

#[test]
fn demo_async_service_supports_worktree_switch_branch_checkout_and_submodule_navigation() {
    let service = DemoAsyncGitService::new();

    // 1. Linked worktree resolves to its own branch, HEAD, and working tree changes.
    let wt_path = PathBuf::from(LINKED_WORKTREE_PATH);
    let wt_target = block_on_ready(service.resolve_repository_target(wt_path.clone())).unwrap();
    assert_eq!(
        wt_target.kind,
        RepoTargetKind::LinkedWorktree {
            main_work_dir: PathBuf::from(MAIN_WORKTREE_PATH),
        }
    );
    assert_eq!(wt_target.active_worktree, wt_path);
    assert_eq!(wt_target.root_work_dir, PathBuf::from(MAIN_WORKTREE_PATH));

    let (wt_snap, _) =
        block_on_ready(service.load_snapshot_with_parents(wt_path.clone(), Vec::new())).unwrap();
    assert_eq!(wt_snap.context.work_dir, wt_path);
    assert_eq!(wt_snap.branch, "feat/web-workbench");
    assert_eq!(
        wt_snap.head.map(|oid| githunk_core::oid_hex(&oid)),
        Some(OID_C7.to_owned())
    );
    assert_eq!(wt_snap.changes.len(), 2);
    assert!(
        wt_snap
            .worktrees
            .iter()
            .any(|wt| wt.path == wt_path && wt.is_current && !wt.is_main)
    );

    // 2. Checking out a local branch on the main worktree updates HEAD and worktree metadata
    // without disturbing the linked worktree.
    let main_ctx =
        block_on_ready(service.open_repo_context(PathBuf::from(MAIN_WORKTREE_PATH))).unwrap();
    block_on_ready(service.checkout_branch(main_ctx.clone(), "fix/ws-auth".to_owned())).unwrap();
    let (main_snap, _) = block_on_ready(
        service.load_snapshot_with_parents(PathBuf::from(MAIN_WORKTREE_PATH), Vec::new()),
    )
    .unwrap();
    assert_eq!(main_snap.branch, "fix/ws-auth");
    assert_eq!(
        main_snap.head.map(|oid| githunk_core::oid_hex(&oid)),
        Some(OID_C5.to_owned())
    );
    let wt_entry_main = main_snap
        .worktrees
        .iter()
        .find(|wt| wt.is_main)
        .expect("main worktree entry");
    assert_eq!(wt_entry_main.branch.as_deref(), Some("fix/ws-auth"));
    let wt_entry_linked = main_snap
        .worktrees
        .iter()
        .find(|wt| !wt.is_main)
        .expect("linked worktree entry");
    assert_eq!(
        wt_entry_linked.branch.as_deref(),
        Some("feat/web-workbench")
    );

    // 3. Entering the submodule preserves parent_stack and loads independent commits & branches.
    let sub_path = PathBuf::from(SUBMODULE_WORK_DIR);
    let parent_stack = vec![PathBuf::from(MAIN_WORKTREE_PATH)];
    let (sub_snap, _) =
        block_on_ready(service.load_snapshot_with_parents(sub_path.clone(), parent_stack.clone()))
            .unwrap();
    assert_eq!(sub_snap.context.work_dir, sub_path);
    assert_eq!(sub_snap.context.parent_stack, parent_stack);
    assert_eq!(sub_snap.branch, "main");
    assert_eq!(
        sub_snap.head.map(|oid| githunk_core::oid_hex(&oid)),
        Some(SUB_OID_3.to_owned())
    );
    assert_eq!(sub_snap.changes.len(), 1);
    assert!(sub_snap.submodules.is_empty());

    let sub_history = block_on_ready(service.load_history_with_visibility(
        sub_snap.context.clone(),
        githunk_core::HistoryVisibility::default(),
    ))
    .unwrap();
    assert_eq!(sub_history.commits.len(), 3);

    // Switching branch inside the submodule stays scoped to the submodule.
    block_on_ready(
        service.checkout_branch(sub_snap.context.clone(), "feat/scrollbar-motion".to_owned()),
    )
    .unwrap();
    let sub_snap_after =
        block_on_ready(service.load_working_tree_snapshot(sub_snap.clone(), false)).unwrap();
    assert_eq!(sub_snap_after.branch, "feat/scrollbar-motion");
    assert_eq!(sub_snap_after.context.parent_stack, parent_stack);
    assert_eq!(
        sub_snap_after.head.map(|oid| githunk_core::oid_hex(&oid)),
        Some(SUB_OID_2.to_owned())
    );
    // Parent main worktree branch remains untouched.
    assert_eq!(
        block_on_ready(service.resolve_head_hex(main_ctx)).unwrap(),
        Some(OID_C5.to_owned())
    );
}

use super::{detect_external_conflict_exit, format_merge_commit_message};

#[test]
fn format_merge_commit_message_skips_comments_and_lists_conflicts() {
    let raw = "# comment\n\nMerge branch 'feature/x' into main\n# Conflicts:\n";
    let conflicts = vec!["src/a.rs".to_owned(), "src/b.rs".to_owned()];
    let msg = format_merge_commit_message(Some(raw), &conflicts, "Merge branch");
    assert!(msg.starts_with("Merge branch 'feature/x' into main"));
    assert!(msg.contains("Conflicts:\nsrc/a.rs\nsrc/b.rs"));
}

#[test]
fn format_merge_commit_message_falls_back_when_missing() {
    assert_eq!(
        format_merge_commit_message(None, &[], "Merge branch"),
        "Merge branch"
    );
    assert_eq!(
        format_merge_commit_message(None, &[], "Cherry-pick commit"),
        "Cherry-pick commit"
    );
    assert_eq!(
        format_merge_commit_message(None, &[], "Revert commit"),
        "Revert commit"
    );
}

#[test]
fn detect_external_conflict_exit_triggers_only_on_external_completion_or_abort() {
    assert!(detect_external_conflict_exit(
        true, true, true, false, false
    ));
    assert!(detect_external_conflict_exit(
        true, false, true, false, false
    ));
    // Still in merge/rebase (e.g. user resolved last file, waiting for Complete Merge).
    assert!(!detect_external_conflict_exit(
        true, true, true, false, true
    ));
    // Local user-initiated refresh (not external).
    assert!(!detect_external_conflict_exit(
        false, true, true, false, false
    ));
    // No prior conflict or merge/rebase operation.
    assert!(!detect_external_conflict_exit(
        true, false, false, false, false
    ));
}

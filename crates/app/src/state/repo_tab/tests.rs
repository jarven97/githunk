use super::*;
use githunk_git_core::{ChangeKind, RepoContext};

fn snapshot(work_dir: &str, file: &str) -> RepoSnapshot {
    RepoSnapshot {
        context: RepoContext {
            work_dir: PathBuf::from(work_dir),
            git_dir: PathBuf::from(format!("{work_dir}/.git")),
            common_dir: PathBuf::from("/repo/.git"),
            parent_stack: Vec::new(),
        },
        branch: "main".into(),
        head: None,
        merge_head: None,
        cherry_pick_head: None,
        revert_head: None,
        rebase_in_progress: false,
        bisect_in_progress: false,
        branches: vec!["main".into()],
        remote_branches: Vec::new(),
        tags: Vec::new(),
        branch_tips: Vec::new(),
        tag_tips: Vec::new(),
        branch_upstreams: Vec::new(),
        remotes: Vec::new(),
        remote_url: None,
        refs_fingerprint: 0,
        sidebar_fingerprint: 0,
        remote_and_tag_refs_stamp: None,
        stashes: Vec::new(),
        worktrees: Vec::new(),
        submodules: Vec::new(),
        changes: vec![FileChange {
            path: PathBuf::from(file),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Modified),
        }],
    }
}

fn diff(content: &str) -> FileDiff {
    diff_at(Path::new("a.rs"), content)
}

fn diff_at(path: &Path, content: &str) -> FileDiff {
    let fingerprint = content.bytes().fold(0_u64, |hash, byte| {
        hash.wrapping_mul(31).wrapping_add(byte as u64)
    });
    FileDiff {
        path: path.to_path_buf(),
        rows: std::sync::Arc::new(vec![githunk_review_model::DiffRow::CodeLine {
            old_line: None,
            new_line: Some(1),
            kind: githunk_review_model::LineKind::Added,
            content: content.into(),
            word_highlights: Default::default(),
        }]),
        patch: std::sync::Arc::new(String::new()),
        full_patch: std::sync::Arc::new(String::new()),
        added: 1,
        removed: 0,
        fingerprint,
        submodule: None,
        image: None,
        markdown_preview: None,
        markdown_before: None,
        conflict_stages: None,
    }
}

#[test]
fn snapshot_does_not_open_an_automatic_first_file_diff() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_snapshot(snapshot("/repo", "a.rs"));
    assert_eq!(tab.center_view(), CenterView::Graph);
    assert!(tab.active_diff().is_none());
    assert!(tab.selected_path().is_none());
    assert!(tab.diff().is_none());

    tab.select("a.rs".into());
    assert_eq!(tab.center_view(), CenterView::Diff);
    tab.show_graph();
    assert_eq!(tab.center_view(), CenterView::Graph);
    assert!(tab.active_diff().is_none());
    assert_eq!(tab.selected_path(), Some(Path::new("a.rs")));
}

#[test]
fn history_load_waits_for_a_snapshot_without_sticking() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    assert!(tab.begin_history_load().is_none());
    assert!(!tab.history_loading());

    tab.apply_snapshot(snapshot("/repo", "a.rs"));
    assert!(tab.begin_history_load().is_some());
    assert!(tab.history_loading());
}

#[test]
fn first_page_keeps_the_history_session_open_until_full_history_arrives() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_snapshot(snapshot("/repo", "a.rs"));
    let generation = tab.begin_history_load().unwrap();

    tab.apply_history_page(
        CommitHistory {
            head: Some([1; 20]),
            commits: vec![githunk_git_core::CommitInfo {
                oid: [1; 20],
                parents: Default::default(),
                author: githunk_git_core::CompactAuthor::new("A", "a@example.invalid"),
                authored_at: "2026-12-12T00:00:00Z".into(),
                subject: "first page".into(),
                body: Default::default(),
                refs: Default::default(),
            }],
            truncated: false,
        },
        GraphLayout::default(),
    );
    assert!(tab.history_loading());
    assert!(tab.accepts_history_result(generation));
    assert_eq!(tab.history().map(|history| history.commits.len()), Some(1));

    tab.apply_history(
        CommitHistory {
            head: Some([1; 20]),
            commits: vec![
                githunk_git_core::CommitInfo {
                    oid: [1; 20],
                    parents: Default::default(),
                    author: githunk_git_core::CompactAuthor::new("A", "a@example.invalid"),
                    authored_at: "2026-12-12T00:00:00Z".into(),
                    subject: "first page".into(),
                    body: Default::default(),
                    refs: Default::default(),
                },
                githunk_git_core::CommitInfo {
                    oid: [2; 20],
                    parents: Default::default(),
                    author: githunk_git_core::CompactAuthor::new("B", "b@example.invalid"),
                    authored_at: "2026-12-12T00:00:00Z".into(),
                    subject: "full history".into(),
                    body: Default::default(),
                    refs: Default::default(),
                },
            ],
            truncated: false,
        },
        GraphLayout::default(),
    );
    assert!(!tab.history_loading());
    assert_eq!(tab.history().map(|history| history.commits.len()), Some(2));
}

#[test]
fn stale_history_result_is_rejected_after_a_snapshot_change() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_snapshot(snapshot("/repo", "a.rs"));
    let first = tab.begin_history_load().unwrap();
    assert!(tab.accepts_history_result(first));

    let mut snapshot = snapshot("/repo", "a.rs");
    snapshot.refs_fingerprint = 1;
    tab.apply_snapshot(snapshot);
    assert!(!tab.accepts_history_result(first));
    let second = tab.begin_history_load().unwrap();
    assert_ne!(first, second);
    assert!(tab.accepts_history_result(second));
}

#[test]
fn reference_changes_invalidate_history_without_a_head_change() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    let mut initial = snapshot("/repo", "a.rs");
    initial.refs_fingerprint = 1;
    tab.apply_snapshot(initial);
    assert!(tab.begin_history_load().is_some());
    tab.finish_history_load();
    tab.apply_history(CommitHistory::default(), GraphLayout::default());
    assert!(!tab.history_needs_load());

    let mut snapshot = snapshot("/repo", "a.rs");
    snapshot.refs_fingerprint = 2;
    tab.apply_snapshot(snapshot);
    assert!(tab.history().is_some());
    assert!(tab.history_needs_load());
}

#[test]
fn refreshes_do_not_discard_operation_results() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    let operation = tab.begin_operation();
    tab.generation += 1;
    assert!(tab.accepts_operation(operation));
    let next = tab.begin_operation();
    assert!(!tab.accepts_operation(operation));
    assert!(tab.accepts_operation(next));
    assert!(tab.begin_worktree_switch(PathBuf::from("/linked")));
    assert!(!tab.accepts_operation(next));

    let operation = tab.begin_operation();
    tab.busy = Some("Staging…".into());
    assert!(tab.finish_operation(operation));
    assert!(tab.busy.is_none());
    assert!(!tab.finish_operation(operation));
}

#[test]
fn changed_content_clears_viewed_state() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_snapshot(snapshot("/repo", "a.rs"));
    tab.select("a.rs".into());
    tab.apply_diff(
        ActiveDiff::Worktree {
            path: "a.rs".into(),
        },
        diff("first"),
    );
    tab.toggle_viewed();
    assert_eq!(tab.reviewed_count(), 1);
    tab.apply_diff(
        ActiveDiff::Worktree {
            path: "a.rs".into(),
        },
        diff("second"),
    );
    assert_eq!(tab.reviewed_count(), 0);
}

#[test]
fn partially_staged_selection_keeps_the_requested_section_and_rejects_stale_results() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    let mut snapshot = snapshot("/repo", "a.rs");
    snapshot.changes[0].staged = Some(ChangeKind::Modified);
    tab.apply_snapshot(snapshot);
    tab.select_staged("a.rs".into());
    assert!(tab.selected_change_is_staged());
    let target = ActiveDiff::Worktree {
        path: "a.rs".into(),
    };
    let staged_request = tab.begin_diff_load(target.clone()).unwrap();

    tab.select("a.rs".into());
    assert!(!tab.selected_change_is_staged());
    let unstaged_request = tab.begin_diff_load(target.clone()).unwrap();
    assert!(!tab.accepts_diff_result(target.clone(), staged_request));
    assert!(tab.accepts_diff_result(target, unstaged_request));
}

#[test]
fn snapshot_updates_follow_the_remaining_change_section() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    let mut initial = snapshot("/repo", "a.rs");
    initial.changes[0].staged = Some(ChangeKind::Modified);
    tab.apply_snapshot(initial);
    tab.select_staged("a.rs".into());

    tab.apply_snapshot(snapshot("/repo", "a.rs"));
    assert!(!tab.selected_change_is_staged());
    assert_eq!(tab.center_view(), CenterView::Diff);
    assert!(tab.selected_change().is_some());
    assert!(tab.diff().is_none());
}

#[test]
fn stale_diff_result_is_ignored() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_snapshot(snapshot("/repo", "a.rs"));
    tab.select("other.rs".into());
    tab.apply_diff(
        ActiveDiff::Worktree {
            path: "a.rs".into(),
        },
        diff("stale"),
    );
    assert!(tab.diff().is_none());
}

#[test]
fn newer_diff_request_invalidates_an_earlier_result_for_the_same_path() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_snapshot(snapshot("/repo", "a.rs"));
    tab.select("a.rs".into());
    let target = ActiveDiff::Worktree {
        path: "a.rs".into(),
    };
    let first = tab.begin_diff_load(target.clone()).unwrap();
    assert!(tab.accepts_diff_result(target.clone(), first));
    tab.select("a.rs".into());
    let second = tab.begin_diff_load(target.clone()).unwrap();
    assert!(!tab.accepts_diff_result(target.clone(), first));
    assert!(tab.accepts_diff_result(target, second));
}

#[test]
fn stale_diff_completion_releases_the_same_target_for_reloading() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_snapshot(snapshot("/repo", "a.rs"));
    tab.select("a.rs".into());
    let target = ActiveDiff::Worktree {
        path: "a.rs".into(),
    };
    let stale = tab.begin_diff_load(target.clone()).unwrap();
    tab.diff_generation += 1;
    assert!(!tab.accepts_diff_result(target.clone(), stale));

    tab.finish_diff_load(&target, stale);
    let current = tab.begin_diff_load(target.clone()).unwrap();
    assert_ne!(stale, current);
    assert!(tab.accepts_diff_result(target, current));
}

#[test]
fn stale_diff_completion_does_not_clear_a_newer_request() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_snapshot(snapshot("/repo", "a.rs"));
    tab.select("a.rs".into());
    let target = ActiveDiff::Worktree {
        path: "a.rs".into(),
    };
    let stale = tab.begin_diff_load(target.clone()).unwrap();
    tab.select("a.rs".into());
    let current = tab.begin_diff_load(target.clone()).unwrap();

    tab.finish_diff_load(&target, stale);
    assert!(tab.accepts_diff_result(target, current));
}

#[test]
fn returning_to_the_same_diff_rejects_the_previous_async_request() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_snapshot(snapshot("/repo", "a.rs"));
    let target = ActiveDiff::Worktree {
        path: "a.rs".into(),
    };
    tab.select("a.rs".into());
    let stale = tab.begin_diff_load(target.clone()).unwrap();
    tab.show_graph();
    assert!(!tab.accepts_diff_result(target.clone(), stale));
    assert!(tab.diff().is_none());

    tab.select("a.rs".into());
    let current = tab.begin_diff_load(target.clone()).unwrap();
    assert!(!tab.accepts_diff_result(target.clone(), stale));
    assert!(tab.accepts_diff_result(target, current));
}

#[test]
fn graph_mode_hides_loaded_diff_and_preserves_file_selection() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_snapshot(snapshot("/repo", "a.rs"));
    tab.select("a.rs".into());
    tab.apply_diff(
        ActiveDiff::Worktree {
            path: "a.rs".into(),
        },
        diff("loaded"),
    );
    tab.show_graph();
    assert!(tab.active_diff().is_none());
    assert!(tab.diff().is_none());
    assert_eq!(tab.selected_change().unwrap().path, Path::new("a.rs"));
}

#[test]
fn switching_worktrees_preserves_independent_review_state() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_snapshot(snapshot("/repo", "main.rs"));
    tab.select("main.rs".into());
    tab.set_commit_message("main draft".into());
    tab.set_no_verify(true);
    tab.set_amend(true);
    tab.toggle_viewed();

    assert!(tab.begin_worktree_switch(PathBuf::from("/repo-linked")));
    assert!(!tab.begin_worktree_switch(PathBuf::from("/repo-linked")));
    tab.apply_snapshot(snapshot("/repo-linked", "feature.rs"));
    assert!(tab.selected_path().is_none());
    assert!(tab.commit_message().is_empty());
    assert!(!tab.no_verify());
    assert!(!tab.amend());
    assert_eq!(tab.reviewed_count(), 0);

    tab.set_commit_message("feature draft".into());
    tab.begin_worktree_switch(PathBuf::from("/repo"));
    tab.apply_snapshot(snapshot("/repo", "main.rs"));
    assert_eq!(tab.selected_path(), Some(Path::new("main.rs")));
    assert_eq!(tab.commit_message(), "main draft");
    assert!(tab.no_verify());
    assert!(tab.amend());
    assert_eq!(tab.reviewed_count(), 1);
}

#[test]
fn restores_a_cached_worktree_snapshot_without_reloading() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_snapshot(snapshot("/repo", "main.rs"));
    tab.select("main.rs".into());
    tab.toggle_viewed();

    assert!(tab.begin_worktree_switch(PathBuf::from("/repo-linked")));
    assert!(tab.snapshot.is_none());
    assert!(tab.loading);
    assert!(tab.begin_worktree_switch(PathBuf::from("/repo")));
    assert!(tab.snapshot.is_some());
    assert!(!tab.loading);
    assert_eq!(tab.selected_path(), Some(Path::new("main.rs")));
    assert_eq!(tab.reviewed_count(), 1);
}

#[test]
fn sidebar_groups_collapse_independently_and_survive_worktree_switches() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    let groups = [
        SidebarGroup::Local,
        SidebarGroup::Remote,
        SidebarGroup::Stashes,
        SidebarGroup::Tags,
        SidebarGroup::Worktrees,
        SidebarGroup::Submodules,
    ];
    for group in groups {
        assert_eq!(
            tab.is_sidebar_group_collapsed(group),
            group.collapsed_by_default(),
        );
    }
    for group in groups {
        tab.toggle_sidebar_group(group);
        for other in groups {
            let expected = if other == group {
                !other.collapsed_by_default()
            } else {
                other.collapsed_by_default()
            };
            assert_eq!(
                tab.is_sidebar_group_collapsed(other),
                expected,
                "sidebar groups must collapse independently",
            );
        }
        tab.toggle_sidebar_group(group);
    }

    tab.toggle_sidebar_group(SidebarGroup::Local);
    tab.toggle_sidebar_group(SidebarGroup::Tags);
    assert!(tab.begin_worktree_switch(PathBuf::from("/repo-linked")));
    tab.apply_snapshot(snapshot("/repo-linked", "feature.rs"));
    assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Local));
    assert!(!tab.is_sidebar_group_collapsed(SidebarGroup::Tags));
    assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Worktrees));
    assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Submodules));

    tab.toggle_sidebar_group(SidebarGroup::Tags);
    assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Local));
    assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Tags));
    assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Worktrees));
}

#[test]
fn file_selection_opens_only_the_matching_authoritative_diff() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    assert_eq!(tab.center_view(), CenterView::Graph);
    tab.apply_snapshot(snapshot("/repo", "a.rs"));
    tab.select("a.rs".into());
    assert_eq!(tab.center_view(), CenterView::Diff);
    tab.apply_diff(
        ActiveDiff::Worktree {
            path: "a.rs".into(),
        },
        diff("worktree"),
    );
    assert!(tab.diff().is_some());

    let oid = [7; 20];
    tab.apply_history(
        githunk_git_core::CommitHistory {
            head: Some(oid),
            commits: vec![githunk_git_core::CommitInfo {
                oid,
                parents: Default::default(),
                author: githunk_git_core::CompactAuthor::new("Ada", "ada@example.com"),
                authored_at: "2026-12-12T00:00:00Z".into(),
                subject: "Change a".into(),
                body: Default::default(),
                refs: Default::default(),
            }],
            truncated: false,
        },
        GraphLayout::default(),
    );
    tab.select_commit(oid);
    assert_eq!(tab.center_view(), CenterView::Graph);
    tab.apply_commit_files(
        oid,
        vec![FileChange {
            path: "a.rs".into(),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        }],
    );
    tab.select_commit_path("a.rs".into());
    assert_eq!(tab.center_view(), CenterView::Diff);
    assert_eq!(tab.diff_commit(), Some(oid));
    assert!(tab.diff().is_none());
    tab.apply_diff(
        ActiveDiff::Commit {
            oid,
            path: "a.rs".into(),
        },
        diff("commit"),
    );
    assert!(tab.diff().is_some());

    tab.select_commit([8; 20]);
    tab.apply_diff(
        ActiveDiff::Commit {
            oid,
            path: "a.rs".into(),
        },
        diff("stale"),
    );
    assert!(tab.diff().is_none());
}

fn search_history() -> CommitHistory {
    CommitHistory {
        head: Some([3; 20]),
        commits: vec![
            githunk_git_core::CommitInfo {
                oid: [1; 20],
                parents: Default::default(),
                author: githunk_git_core::CompactAuthor::new("Ada", "ada@example.com"),
                authored_at: "2026-12-12T00:00:00Z".into(),
                subject: "Review graph layout".into(),
                body: Default::default(),
                refs: Default::default(),
            },
            githunk_git_core::CommitInfo {
                oid: [2; 20],
                parents: Default::default(),
                author: githunk_git_core::CompactAuthor::new("Grace", "grace@example.com"),
                authored_at: "2026-12-12T00:00:00Z".into(),
                subject: "Fix graph scrolling".into(),
                body: Default::default(),
                refs: Default::default(),
            },
            githunk_git_core::CommitInfo {
                oid: [3; 20],
                parents: Default::default(),
                author: githunk_git_core::CompactAuthor::new("Linus", "linus@example.com"),
                authored_at: "2026-12-12T00:00:00Z".into(),
                subject: "Review file tree".into(),
                body: Default::default(),
                refs: Default::default(),
            },
        ],
        truncated: false,
    }
}

#[test]
fn commit_search_navigates_matches_and_clears_without_filtering_history() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_history(search_history(), GraphLayout::default());

    assert_eq!(
        tab.set_commit_search_query("example.com".into()),
        Some([1; 20])
    );
    assert_eq!(tab.commit_search_match_count(), 3);
    assert_eq!(tab.commit_search_match_position(), Some(1));
    assert_eq!(tab.commit_search_match_oid(), Some([1; 20]));

    assert_eq!(tab.step_commit_search(true), Some([2; 20]));
    assert_eq!(tab.commit_search_match_position(), Some(2));
    assert_eq!(tab.step_commit_search(true), Some([3; 20]));
    assert_eq!(tab.step_commit_search(false), Some([2; 20]));
    assert_eq!(tab.step_commit_search(false), Some([1; 20]));
    assert_eq!(tab.step_commit_search(false), Some([3; 20]));

    assert_eq!(tab.set_commit_search_query("grace".into()), Some([2; 20]));
    assert_eq!(tab.commit_search_match_count(), 1);
    assert!(tab.set_commit_search_query("missing".into()).is_none());
    assert_eq!(tab.commit_search_match_position(), None);
    assert_eq!(tab.history().unwrap().commits.len(), 3);

    assert!(tab.set_commit_search_query(String::new()).is_none());
    assert_eq!(tab.commit_search_match_count(), 0);
    assert_eq!(tab.selected_commit(), Some([2; 20]));
}

#[test]
fn commit_search_is_isolated_per_worktree() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_history(search_history(), GraphLayout::default());
    tab.set_commit_search_query("ada".into());

    assert!(tab.begin_worktree_switch(PathBuf::from("/repo-linked")));
    tab.apply_history(search_history(), GraphLayout::default());
    assert_eq!(tab.commit_search_query(), "");
    assert_eq!(tab.commit_search_match_count(), 0);
    tab.set_commit_search_query("linus".into());

    tab.begin_worktree_switch(PathBuf::from("/repo"));
    assert_eq!(tab.commit_search_query(), "ada");
    assert_eq!(tab.commit_search_match_oid(), Some([1; 20]));
    tab.begin_worktree_switch(PathBuf::from("/repo-linked"));
    assert_eq!(tab.commit_search_query(), "linus");
    assert_eq!(tab.commit_search_match_oid(), Some([3; 20]));
}

fn author_filter_history() -> CommitHistory {
    let commits = [
        ([1; 20], "Ada", "ADA@example.com"),
        ([2; 20], "Ada Lovelace", "ada@example.com"),
        ([3; 20], "Ada", "other@example.com"),
        ([4; 20], "Ada", ""),
        ([5; 20], "ada", ""),
    ]
    .into_iter()
    .map(|(oid, name, email)| githunk_git_core::CommitInfo {
        oid,
        parents: Default::default(),
        author: githunk_git_core::CompactAuthor::new(name, email),
        authored_at: "2026-12-12T00:00:00Z".into(),
        subject: format!("Commit {oid:?}").into(),
        body: Default::default(),
        refs: Default::default(),
    })
    .collect();
    CommitHistory {
        head: Some([5; 20]),
        commits,
        truncated: false,
    }
}

#[test]
fn author_filter_uses_email_identity_and_preserves_graph_rows() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_history(author_filter_history(), GraphLayout::default());
    let authors = tab.commit_authors();
    let cached_authors = tab.commit_authors();
    assert!(std::sync::Arc::ptr_eq(&authors, &cached_authors));
    assert_eq!(authors.len(), 3);
    assert_eq!(
        authors
            .iter()
            .map(|author| author.commit_count)
            .sum::<usize>(),
        5
    );
    assert_eq!(
        authors
            .iter()
            .filter(|author| author.email.eq_ignore_ascii_case("ada@example.com"))
            .count(),
        1
    );
    assert_eq!(
        authors
            .iter()
            .filter(|author| author.matches_query("OTHER@EXAMPLE"))
            .count(),
        1
    );

    let ada_email = authors
        .iter()
        .find(|author| author.email.eq_ignore_ascii_case("ada@example.com"))
        .unwrap()
        .identity
        .clone();
    let ada_other = authors
        .iter()
        .find(|author| author.email.eq_ignore_ascii_case("other@example.com"))
        .unwrap()
        .identity
        .clone();
    tab.toggle_commit_author_filter(&ada_email);
    assert!(tab.commit_author_filter_active());
    assert!(tab.commit_matches_author_filter([1; 20]));
    assert!(tab.commit_matches_author_filter([2; 20]));
    assert!(!tab.commit_matches_author_filter([3; 20]));
    assert!(!tab.commit_matches_author_filter([4; 20]));

    tab.toggle_commit_author_filter(&ada_other);
    assert!(tab.commit_matches_author_filter([3; 20]));
    tab.toggle_commit_author_filter(&ada_email);
    assert!(tab.commit_matches_author_filter([3; 20]));
    assert!(!tab.commit_matches_author_filter([1; 20]));
    tab.clear_commit_author_filter();
    assert!(!tab.commit_author_filter_active());
    assert_eq!(tab.history().unwrap().commits.len(), 5);
    assert!(tab.selected_commit().is_none());
}

#[test]
fn author_filter_index_is_built_lazily_before_the_author_list_is_read() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_history(author_filter_history(), GraphLayout::default());
    tab.toggle_commit_author_filter("email:ada@example.com");
    assert!(tab.commit_matches_author_filter([1; 20]));
    assert!(tab.commit_matches_author_filter([2; 20]));
    assert!(!tab.commit_matches_author_filter([3; 20]));
    assert_eq!(tab.commit_authors().len(), 3);
}

#[test]
fn author_filter_survives_reload_prunes_missing_authors_and_is_worktree_local() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    let mut current = snapshot("/repo", "file.txt");
    current.head = Some([5; 20]);
    tab.apply_snapshot(current);
    tab.apply_history(author_filter_history(), GraphLayout::default());
    let ada_other = tab
        .commit_authors()
        .iter()
        .find(|author| author.email == "other@example.com")
        .unwrap()
        .identity
        .clone();
    tab.toggle_commit_author_filter(&ada_other);
    let mut refreshed = snapshot("/repo", "file.txt");
    refreshed.head = Some([5; 20]);
    refreshed.refs_fingerprint = 1;
    tab.apply_snapshot(refreshed);
    assert!(tab.commit_author_filter_active());
    tab.apply_history(author_filter_history(), GraphLayout::default());
    assert!(tab.commit_matches_author_filter([3; 20]));

    tab.begin_worktree_switch(PathBuf::from("/repo-linked"));
    tab.apply_history(search_history(), GraphLayout::default());
    assert!(!tab.commit_author_filter_active());
    tab.begin_worktree_switch(PathBuf::from("/repo"));
    assert!(tab.is_commit_author_selected(&ada_other));

    tab.apply_history(search_history(), GraphLayout::default());
    assert!(!tab.commit_author_filter_active());
    assert!(
        tab.commit_authors()
            .iter()
            .all(|author| { !tab.is_commit_author_selected(&author.identity) })
    );
}

#[test]
fn history_reload_preserves_search_and_drops_a_missing_selected_commit() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_history(search_history(), GraphLayout::default());
    tab.set_commit_search_query("review".into());
    assert_eq!(tab.step_commit_search(true), Some([3; 20]));

    tab.apply_history(
        CommitHistory {
            head: Some([2; 20]),
            commits: search_history().commits[..2].to_vec(),
            truncated: false,
        },
        GraphLayout::default(),
    );
    assert_eq!(tab.commit_search_query(), "review");
    assert_eq!(tab.commit_search_match_count(), 1);
    assert_eq!(tab.commit_search_match_oid(), Some([1; 20]));
    assert!(tab.selected_commit().is_none());
}

#[test]
fn directory_selection_collects_descendants_and_survives_snapshot_refreshes() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    let staged = FileChange {
        path: "src/staged.rs".into(),
        old_path: None,
        staged: Some(ChangeKind::Modified),
        unstaged: None,
    };
    let partial = FileChange {
        path: "src/nested/partial.rs".into(),
        old_path: None,
        staged: Some(ChangeKind::Modified),
        unstaged: Some(ChangeKind::Modified),
    };
    let unstaged = FileChange {
        path: "src/nested/unstaged.rs".into(),
        old_path: None,
        staged: None,
        unstaged: Some(ChangeKind::Added),
    };
    let mut initial = snapshot("/repo", "src/staged.rs");
    initial.changes = vec![staged.clone(), partial.clone(), unstaged.clone()];
    tab.apply_snapshot(initial);

    tab.select("src".into());
    assert_eq!(tab.selected_path(), Some(Path::new("src")));
    assert!(!tab.selected_change_is_staged());
    assert_eq!(tab.selected_changes().len(), 2);
    assert_eq!(
        tab.selected_changes(),
        vec![partial.clone(), unstaged.clone()]
    );

    tab.select_staged("src".into());
    assert!(tab.selected_change_is_staged());
    let selected_staged = tab.selected_changes();
    assert_eq!(selected_staged.len(), 2);
    assert!(selected_staged.contains(&staged));
    assert!(selected_staged.contains(&partial));
    assert!(selected_staged.iter().all(|change| change.staged.is_some()));

    let mut refreshed = snapshot("/repo", "src/staged.rs");
    refreshed.changes = vec![staged, unstaged.clone()];
    tab.apply_snapshot(refreshed);
    assert_eq!(tab.selected_path(), Some(Path::new("src")));
    assert!(tab.selected_change_is_staged());
    assert_eq!(tab.selected_changes().len(), 1);

    let mut unstaged_only = snapshot("/repo", "src/nested/unstaged.rs");
    unstaged_only.changes = vec![unstaged];
    tab.apply_snapshot(unstaged_only);
    assert_eq!(tab.selected_path(), Some(Path::new("src")));
    assert!(!tab.selected_change_is_staged());
    assert_eq!(tab.selected_changes().len(), 1);

    let mut removed = snapshot("/repo", "README.md");
    removed.changes[0].path = "README.md".into();
    tab.apply_snapshot(removed);
    assert!(tab.selected_path().is_none());
    assert!(tab.active_diff().is_none());
}

#[test]
fn commit_and_comparison_directory_selections_follow_remaining_descendants() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    let oid = [9; 20];
    let first = FileChange {
        path: "src/first.rs".into(),
        old_path: None,
        staged: Some(ChangeKind::Modified),
        unstaged: None,
    };
    let second = FileChange {
        path: "src/nested/second.rs".into(),
        old_path: None,
        staged: Some(ChangeKind::Added),
        unstaged: None,
    };
    tab.select_commit_single(oid);
    tab.apply_commit_files(oid, vec![first.clone(), second.clone()]);
    tab.select_commit_path("src".into());
    tab.select_commit_path("sr".into());
    assert_eq!(tab.selected_commit_path(), Some(Path::new("src")));
    assert_eq!(
        tab.commit_changes(oid, Path::new("src")),
        vec![first.clone(), second.clone()]
    );

    tab.apply_commit_files(oid, vec![second.clone()]);
    assert_eq!(tab.selected_commit_path(), Some(Path::new("src")));
    assert_eq!(
        tab.commit_changes(oid, Path::new("src")),
        vec![second.clone()]
    );
    tab.apply_commit_files(oid, vec![first.clone()]);
    assert_eq!(tab.selected_commit_path(), Some(Path::new("src")));
    assert_eq!(
        tab.commit_changes(oid, Path::new("src")),
        vec![first.clone()]
    );

    tab.apply_commit_files(oid, Vec::new());
    assert!(tab.selected_commit_path().is_none());
    assert!(tab.active_diff().is_none());

    tab.apply_history(search_history(), GraphLayout::default());
    tab.toggle_commit_selection([1; 20]);
    let pair = tab.toggle_commit_selection([3; 20]).unwrap();
    tab.apply_comparison_files(pair, vec![first.clone(), second.clone()]);
    tab.select_comparison_path("src".into());
    assert_eq!(tab.comparison_selected_path(), Some(Path::new("src")));
    tab.select_comparison_preview_path();
    assert_eq!(tab.comparison_selected_path(), Some(Path::new("src")));
    assert_eq!(
        tab.comparison_changes(pair, Path::new("src")),
        vec![first.clone(), second.clone()]
    );
    tab.apply_comparison_files(pair, vec![second]);
    assert_eq!(tab.comparison_selected_path(), Some(Path::new("src")));
    tab.apply_comparison_files(pair, vec![first.clone()]);
    assert_eq!(tab.comparison_selected_path(), Some(Path::new("src")));
    assert_eq!(tab.comparison_changes(pair, Path::new("src")), vec![first]);

    tab.apply_comparison_files(pair, Vec::new());
    assert!(tab.comparison_selected_path().is_none());
    assert!(tab.active_diff().is_none());
}

#[test]
fn commit_file_loading_is_deduplicated_and_selection_is_reconciled() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    let oid = [9; 20];
    tab.select_commit(oid);
    assert!(tab.begin_commit_files_load(oid));
    assert!(!tab.begin_commit_files_load(oid));
    assert!(tab.commit_files_loading(oid));

    let files = vec![
        FileChange {
            path: "first.rs".into(),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        },
        FileChange {
            path: "second.rs".into(),
            old_path: None,
            staged: Some(ChangeKind::Added),
            unstaged: None,
        },
    ];
    tab.apply_commit_files(oid, files.clone());
    assert!(!tab.commit_files_loading(oid));
    assert!(tab.selected_commit_path().is_none());
    assert_eq!(tab.commit_files(oid), Some(files.as_slice()));
    assert!(!tab.begin_commit_files_load(oid));

    tab.select_commit_path("first.rs".into());
    tab.select_commit_path("second.rs".into());
    tab.apply_commit_files(oid, vec![files[0].clone()]);
    assert!(tab.selected_commit_path().is_none());
    assert!(tab.commit_changes(oid, Path::new("second.rs")).is_empty());
}

#[test]
fn file_caches_are_bounded_per_worktree() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    for index in 0..=COMMIT_FILES_CACHE_CAPACITY {
        tab.apply_commit_files([index as u8; 20], Vec::new());
    }
    assert!(tab.commit_files([0; 20]).is_none());
    assert!(
        tab.commit_files([COMMIT_FILES_CACHE_CAPACITY as u8; 20])
            .is_some()
    );

    for index in 0..=COMPARISON_FILES_CACHE_CAPACITY {
        tab.apply_comparison_files(
            CommitPair::new([index as u8; 20], [index as u8 + 1; 20]),
            Vec::new(),
        );
    }
    assert!(
        tab.comparison_files(CommitPair::new([0; 20], [1; 20]))
            .is_none()
    );
    assert!(
        tab.comparison_files(CommitPair::new(
            [COMPARISON_FILES_CACHE_CAPACITY as u8; 20],
            [COMPARISON_FILES_CACHE_CAPACITY as u8 + 1; 20],
        ))
        .is_some()
    );
}

#[test]
fn comparison_selection_is_additive_normalized_and_cleared_by_regular_selection() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_history(search_history(), GraphLayout::default());

    assert_eq!(tab.toggle_commit_selection([3; 20]), None);
    assert_eq!(tab.selected_commits(), &[[3; 20]]);
    assert_eq!(
        tab.toggle_commit_selection([1; 20]),
        Some(CommitPair::new([3; 20], [1; 20]))
    );
    assert_eq!(tab.selected_commits(), &[[3; 20], [1; 20]]);
    assert_eq!(tab.center_view(), CenterView::Graph);

    tab.select_commit([2; 20]);
    assert_eq!(tab.comparison_pair(), None);
    assert_eq!(tab.selected_commits(), &[[2; 20]]);
}

#[test]
fn ctrl_click_adds_to_an_existing_single_selection() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_history(search_history(), GraphLayout::default());

    tab.select_commit_single([1; 20]);
    assert!(tab.selected_commits().is_empty());
    assert_eq!(tab.selected_commit(), Some([1; 20]));

    assert_eq!(
        tab.toggle_commit_selection([3; 20]),
        Some(CommitPair::new([3; 20], [1; 20]))
    );
    assert_eq!(tab.selected_commits(), &[[1; 20], [3; 20]]);
    assert_eq!(tab.selected_commit(), Some([3; 20]));

    tab.select_commit_single([1; 20]);
    assert_eq!(tab.toggle_commit_selection([1; 20]), None);
    assert_eq!(tab.selected_commits(), &[[1; 20]]);
    assert_eq!(tab.selected_commit(), Some([1; 20]));
}

#[test]
fn comparison_selection_toggles_and_swap_preserves_the_selected_file() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_history(search_history(), GraphLayout::default());
    tab.toggle_commit_selection([1; 20]);
    assert_eq!(tab.toggle_commit_selection([1; 20]), None);
    assert!(tab.selected_commits().is_empty());

    tab.toggle_commit_selection([3; 20]);
    let pair = tab.toggle_commit_selection([1; 20]).unwrap();
    let files = vec![FileChange {
        path: "src/a.rs".into(),
        old_path: None,
        staged: Some(ChangeKind::Modified),
        unstaged: None,
    }];
    tab.apply_comparison_files(pair, files);
    tab.select_comparison_path("src/a.rs".into());
    tab.swap_comparison();

    assert_eq!(tab.comparison_pair(), Some(pair.reversed()));
    assert_eq!(tab.comparison_selected_path(), Some(Path::new("src/a.rs")));
    assert!(tab.comparison_diff().is_none());
}

#[test]
fn comparison_files_are_cached_and_stale_diff_generations_are_rejected() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_history(search_history(), GraphLayout::default());
    tab.toggle_commit_selection([1; 20]);
    let pair = tab.toggle_commit_selection([3; 20]).unwrap();
    assert!(tab.begin_comparison_files_load(pair));
    assert!(!tab.begin_comparison_files_load(pair));
    assert!(tab.comparison_files_loading(pair));
    tab.apply_comparison_files(
        pair,
        vec![
            FileChange {
                path: "first.rs".into(),
                old_path: None,
                staged: Some(ChangeKind::Modified),
                unstaged: None,
            },
            FileChange {
                path: "second.rs".into(),
                old_path: None,
                staged: Some(ChangeKind::Added),
                unstaged: None,
            },
        ],
    );
    assert!(!tab.begin_comparison_files_load(pair));
    assert!(tab.comparison_selected_path().is_none());
    assert_eq!(tab.center_view(), CenterView::Graph);
    tab.select_comparison_path("first.rs".into());

    let first = tab
        .begin_comparison_diff_load(pair, Path::new("first.rs"))
        .expect("first diff request");
    assert!(tab.accepts_comparison_diff_result(pair, Path::new("first.rs"), first));
    assert!(
        tab.begin_comparison_diff_load(pair, Path::new("first.rs"))
            .is_none()
    );
    tab.select_comparison_path("second.rs".into());
    tab.select_comparison_path("missing.rs".into());
    assert_eq!(tab.comparison_selected_path(), Some(Path::new("second.rs")));
    let second = tab
        .begin_comparison_diff_load(pair, Path::new("second.rs"))
        .expect("second diff request");
    assert!(!tab.accepts_comparison_diff_result(pair, Path::new("first.rs"), first));
    assert!(tab.accepts_comparison_diff_result(pair, Path::new("second.rs"), second));
    tab.apply_comparison_diff(pair, Arc::new(diff_at(Path::new("second.rs"), "second")));
    tab.finish_comparison_diff_load(pair.into(), Path::new("second.rs"), second);
    assert!(tab.comparison_diff().is_some());
    tab.swap_comparison();
    assert!(tab.comparison_diff().is_none());
    assert!(!tab.accepts_comparison_diff_result(pair.reversed(), Path::new("second.rs"), second));
}

#[test]
fn comparison_diff_requires_the_active_comparison_and_never_uses_another_diff() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_history(search_history(), GraphLayout::default());
    tab.toggle_commit_selection([1; 20]);
    let pair = tab.toggle_commit_selection([3; 20]).unwrap();
    tab.apply_comparison_files(
        pair,
        vec![FileChange {
            path: "a.rs".into(),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        }],
    );
    assert!(tab.comparison_selected_path().is_none());
    assert_eq!(tab.center_view(), CenterView::Graph);
    tab.select_comparison_path("a.rs".into());
    tab.apply_comparison_diff(pair, Arc::new(diff("comparison")));
    assert!(tab.comparison_diff().is_some());

    tab.select("a.rs".into());
    tab.apply_diff(
        ActiveDiff::Worktree {
            path: "a.rs".into(),
        },
        diff("worktree"),
    );
    assert!(tab.comparison_diff().is_none());
    assert_eq!(
        tab.diff().unwrap().fingerprint,
        diff("worktree").fingerprint
    );
}

#[test]
fn history_reload_drops_comparisons_with_missing_endpoints() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_history(search_history(), GraphLayout::default());
    tab.toggle_commit_selection([1; 20]);
    let pair = tab.toggle_commit_selection([3; 20]).unwrap();
    tab.apply_comparison_files(pair, Vec::new());

    tab.apply_history(
        CommitHistory {
            head: Some([2; 20]),
            commits: search_history().commits[..2].to_vec(),
            truncated: false,
        },
        GraphLayout::default(),
    );
    assert_eq!(tab.comparison_pair(), None);
    assert_eq!(tab.comparison_selected_path(), None);
}

#[test]
fn history_reload_preserves_comparison_direction_and_invalidates_its_diff() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_history(search_history(), GraphLayout::default());
    tab.toggle_commit_selection([1; 20]);
    let pair = tab.toggle_commit_selection([3; 20]).unwrap();
    tab.apply_comparison_files(
        pair,
        vec![FileChange {
            path: "src/a.rs".into(),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        }],
    );
    tab.select_comparison_path("src/a.rs".into());
    tab.apply_comparison_diff(pair, Arc::new(diff_at(Path::new("src/a.rs"), "original")));
    assert!(tab.comparison_diff().is_some());

    let mut reordered = search_history();
    reordered.commits.reverse();
    tab.apply_history(reordered, GraphLayout::default());

    assert_eq!(tab.comparison_pair(), Some(pair));
    assert_eq!(tab.comparison_selected_path(), Some(Path::new("src/a.rs")));
    assert!(tab.comparison_diff().is_none());
}

#[test]
fn explicit_and_swapped_comparison_directions_survive_history_reload() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    let older = [1; 20];
    let newer = [2; 20];
    let history = CommitHistory {
        head: Some(newer),
        commits: vec![
            githunk_git_core::CommitInfo {
                oid: newer,
                parents: vec![older].into(),
                author: githunk_git_core::CompactAuthor::new("Ada", "ada@example.com"),
                authored_at: "2026-12-07T00:00:00Z".into(),
                subject: "Newer".into(),
                body: Default::default(),
                refs: Default::default(),
            },
            githunk_git_core::CommitInfo {
                oid: older,
                parents: Default::default(),
                author: githunk_git_core::CompactAuthor::new("Ada", "ada@example.com"),
                authored_at: "2026-12-06T00:00:00Z".into(),
                subject: "Older".into(),
                body: Default::default(),
                refs: Default::default(),
            },
        ],
        truncated: false,
    };
    tab.apply_history(history.clone(), GraphLayout::default());

    // Restoring a review recorded with base=newer -> target=older must keep exact order
    // and must not be flipped back by a subsequent history reload.
    tab.compare_commit_pair(newer, older);
    assert_eq!(tab.comparison_pair(), Some(CommitPair::new(newer, older)));
    tab.apply_history(history.clone(), GraphLayout::default());
    assert_eq!(tab.comparison_pair(), Some(CommitPair::new(newer, older)));

    // Swapping direction must likewise survive a history reload.
    tab.swap_comparison();
    assert_eq!(tab.comparison_pair(), Some(CommitPair::new(older, newer)));
    tab.apply_history(history, GraphLayout::default());
    assert_eq!(tab.comparison_pair(), Some(CommitPair::new(older, newer)));
}

#[test]
fn snapshot_cache_evicts_the_least_recently_used_worktree() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_snapshot(snapshot("/repo", "main.rs"));
    for index in 1..=3 {
        let path = format!("/worktree-{index}");
        assert!(tab.begin_worktree_switch(PathBuf::from(&path)));
        tab.apply_snapshot(snapshot(&path, "feature.rs"));
    }
    assert!(
        !tab.snapshot_cache
            .iter()
            .any(|(path, _)| path == Path::new("/repo"))
    );
    assert!(tab.owns_worktree(Path::new("/worktree-1")));
    assert!(tab.owns_worktree(Path::new("/worktree-2")));
    assert!(tab.owns_worktree(Path::new("/worktree-3")));
    assert!(tab.begin_worktree_switch(PathBuf::from("/worktree-4")));
    assert!(!tab.owns_worktree(Path::new("/worktree-1")));
    assert!(tab.owns_worktree(Path::new("/worktree-2")));
    assert!(tab.owns_worktree(Path::new("/worktree-3")));
    assert!(tab.begin_worktree_switch(PathBuf::from("/repo")));
    assert!(tab.snapshot.is_none());
    assert!(tab.loading);
}

#[test]
fn snapshot_refresh_does_not_clear_an_active_operation() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    let operation = tab.begin_operation();
    tab.busy = Some("Staging…".into());
    tab.apply_snapshot(snapshot("/repo", "a.rs"));
    assert_eq!(tab.busy.as_deref(), Some("Staging…"));
    assert!(tab.accepts_operation(operation));
    assert!(tab.finish_operation(operation));
    assert!(tab.busy.is_none());
}

#[test]
fn snapshot_refresh_prunes_removed_selection_and_viewed_files() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.apply_snapshot(snapshot("/repo", "a.rs"));
    tab.select("a.rs".into());
    tab.toggle_viewed();

    let mut refreshed = snapshot("/repo", "b.rs");
    refreshed.changes.push(FileChange {
        path: "c.rs".into(),
        old_path: None,
        staged: None,
        unstaged: Some(ChangeKind::Untracked),
    });
    tab.apply_snapshot(refreshed);
    assert!(tab.selected_path().is_none());
    assert_eq!(tab.reviewed_count(), 0);
    assert!(!tab.is_viewed(Path::new("a.rs")));

    tab.apply_snapshot(RepoSnapshot {
        changes: Vec::new(),
        ..snapshot("/repo", "unused.rs")
    });
    assert!(tab.selected_path().is_none());
    assert!(tab.selected_change().is_none());
}

#[test]
fn commit_requires_staged_changes_a_message_and_no_active_operation() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    let mut unstaged = snapshot("/repo", "a.rs");
    unstaged.changes[0].staged = None;
    tab.apply_snapshot(unstaged);
    tab.set_commit_message("message".into());
    assert!(!tab.can_commit());

    tab.apply_snapshot(snapshot("/repo", "a.rs"));
    tab.snapshot.as_mut().unwrap().changes[0].staged = Some(ChangeKind::Modified);
    tab.set_commit_message(String::new());
    assert!(!tab.can_commit());
    tab.set_commit_message("  \n".into());
    assert!(!tab.can_commit());
    tab.set_commit_message("message".into());
    assert!(tab.can_commit());
    tab.begin_operation();
    tab.busy = Some("Committing…".into());
    assert!(!tab.can_commit());
}

#[test]
fn amend_allows_message_only_commits_and_requires_head() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    let mut unborn = snapshot("/repo", "a.rs");
    unborn.changes.clear();
    tab.apply_snapshot(unborn);
    tab.set_commit_message("message".into());
    assert!(!tab.can_amend());
    assert!(!tab.set_amend(true));
    assert!(!tab.can_commit());

    let mut with_head = snapshot("/repo", "a.rs");
    with_head.head = Some([1; 20]);
    with_head.changes.clear();
    tab.apply_snapshot(with_head);
    assert!(tab.can_amend());
    assert!(!tab.set_amend(true));
    assert!(tab.can_commit());
}

#[test]
fn amend_message_load_preserves_drafts_and_rejects_stale_results() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    let mut with_head = snapshot("/repo", "a.rs");
    with_head.head = Some([1; 20]);
    tab.apply_snapshot(with_head);

    assert!(tab.set_amend(true));
    let generation = tab.begin_amend_message_load().unwrap();
    assert!(tab.apply_amend_message(generation, "HEAD message".into()));
    assert_eq!(tab.commit_message(), "HEAD message");

    tab.set_commit_message("user draft".into());
    assert!(!tab.set_amend(true));
    assert!(tab.begin_amend_message_load().is_none());
    assert_eq!(tab.commit_message(), "user draft");

    tab.set_commit_message(String::new());
    assert!(tab.set_amend(true));
    let stale = tab.begin_amend_message_load().unwrap();
    tab.set_amend(false);
    assert!(!tab.apply_amend_message(stale, "stale HEAD".into()));
    assert!(tab.commit_message().is_empty());

    assert!(tab.set_amend(true));
    let current = tab.begin_amend_message_load().unwrap();
    tab.set_commit_message("typed while loading".into());
    assert!(!tab.apply_amend_message(current, "HEAD message".into()));
    assert_eq!(tab.commit_message(), "typed while loading");
}

#[test]
fn amend_message_load_can_finish_while_the_operation_is_busy() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    let mut with_head = snapshot("/repo", "a.rs");
    with_head.head = Some([1; 20]);
    tab.apply_snapshot(with_head);

    tab.set_amend(true);
    let generation = tab.begin_amend_message_load().unwrap();
    tab.busy = Some("Loading HEAD commit message…".into());

    assert!(tab.apply_amend_message(generation, "HEAD message".into()));
    assert!(tab.finish_operation(generation));
    assert_eq!(tab.commit_message(), "HEAD message");
    assert!(tab.busy.is_none());
}

#[test]
fn clearing_the_commit_draft_also_leaves_amend_mode() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    let mut with_head = snapshot("/repo", "a.rs");
    with_head.head = Some([1; 20]);
    tab.apply_snapshot(with_head);
    tab.set_amend(true);
    tab.set_commit_message("message".into());

    tab.clear_commit_draft();

    assert!(tab.commit_message().is_empty());
    assert!(!tab.amend());
}

#[test]
fn repository_identity_uses_common_dir() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo-linked"));
    tab.apply_snapshot(snapshot("/repo-linked", "a.rs"));
    assert!(tab.owns_repository(Path::new("/repo/.git")));
    assert!(tab.owns_worktree(Path::new("/repo-linked")));
    assert!(!tab.owns_repository(Path::new("/other/.git")));
}

#[test]
fn commit_by_oid_and_index_lookup_matches_history_and_resets_on_reload() {
    let make_commit = |oid: [u8; 20], subject: &str, author: &str| CommitInfo {
        oid,
        parents: Default::default(),
        author: githunk_git_core::CompactAuthor::new(author, format!("{author}@example.com")),
        authored_at: "2026-12-12T00:00:00Z".into(),
        subject: subject.into(),
        body: Default::default(),
        refs: Default::default(),
    };
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    let oid_a = [0x11; 20];
    let oid_b = [0x22; 20];
    let oid_c = [0x33; 20];

    tab.apply_history(
        CommitHistory {
            head: Some(oid_a),
            commits: vec![
                make_commit(oid_a, "first", "Alice"),
                make_commit(oid_b, "second", "Bob"),
            ],
            truncated: false,
        },
        GraphLayout::default(),
    );
    assert_eq!(tab.commit_index_by_oid(oid_a), Some(0));
    assert_eq!(tab.commit_index_by_oid(oid_b), Some(1));
    assert_eq!(tab.commit_index_by_oid(oid_c), None);
    assert_eq!(
        tab.commit_by_oid(oid_b).map(|commit| &*commit.subject),
        Some("second")
    );

    tab.apply_history(
        CommitHistory {
            head: Some(oid_c),
            commits: vec![
                make_commit(oid_c, "third", "Carol"),
                make_commit(oid_a, "first", "Alice"),
            ],
            truncated: false,
        },
        GraphLayout::default(),
    );
    assert_eq!(tab.commit_index_by_oid(oid_c), Some(0));
    assert_eq!(tab.commit_index_by_oid(oid_a), Some(1));
    assert_eq!(tab.commit_index_by_oid(oid_b), None);
    assert_eq!(
        tab.commit_by_oid(oid_c).map(|commit| &*commit.subject),
        Some("third")
    );
}

#[test]
fn compact_oid_index_resolves_colliding_prefixes_misses_and_stays_4_bytes_per_commit() {
    let make_commit = |oid: [u8; 20], subject: &str, author: &str| CommitInfo {
        oid,
        parents: Default::default(),
        author: githunk_git_core::CompactAuthor::new(author, format!("{author}@example.com")),
        authored_at: "2026-12-12T00:00:00Z".into(),
        subject: subject.into(),
        body: Default::default(),
        refs: Default::default(),
    };
    let oid_a = [
        0xaa, 0xbb, 0xcc, 0xdd, 1, 2, 3, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2,
    ];
    let oid_b = [
        0xaa, 0xbb, 0xcc, 0xdd, 1, 2, 3, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1,
    ];
    let oid_c = [0x10; 20];
    let oid_missing = [0xff; 20];
    let commits = vec![
        make_commit(oid_a, "a", "Alice"),
        make_commit(oid_b, "b", "Bob"),
        make_commit(oid_c, "c", "Carol"),
    ];
    let index = CompactOidIndex::build(&commits);
    assert_eq!(index.heap_bytes(), 3 * std::mem::size_of::<u32>());
    assert_eq!(index.get(&commits, oid_a), Some(0));
    assert_eq!(index.get(&commits, oid_b), Some(1));
    assert_eq!(index.get(&commits, oid_c), Some(2));
    assert_eq!(index.get(&commits, oid_missing), None);
}

#[test]
fn active_toolbar_operation_tracks_pull_and_push_and_clears_on_lifecycle_transitions() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    assert!(!tab.is_pulling());
    assert!(!tab.is_pushing());

    let op = tab.begin_operation();
    tab.busy = Some("Pulling…".into());
    tab.active_toolbar_op = Some(ActiveToolbarOperation::Pull);
    assert!(tab.is_pulling());
    assert!(!tab.is_pushing());
    assert!(tab.finish_operation(op));
    assert!(!tab.is_pulling());
    assert!(!tab.is_pushing());

    let _op = tab.begin_operation();
    tab.busy = Some("Pushing…".into());
    tab.active_toolbar_op = Some(ActiveToolbarOperation::Push);
    assert!(tab.is_pushing());
    assert!(tab.begin_worktree_switch(PathBuf::from("/repo-linked")));
    assert!(!tab.is_pushing());

    tab.active_toolbar_op = Some(ActiveToolbarOperation::Pull);
    tab.park();
    assert!(!tab.is_pulling());
}

#[test]
fn diff_auto_collapses_expanded_sidebar_and_restores_on_exit() {
    let mut tab = RepoTab::new(1, "/tmp/repo".into());
    let oid = [3; 20];
    tab.select_commit(oid);
    tab.apply_commit_files(
        oid,
        vec![FileChange {
            path: "a.rs".into(),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        }],
    );

    // 1. Expanded before Diff -> auto-collapses on enter, restores on exit.
    assert!(!tab.is_sidebar_collapsed());
    tab.select_commit_path("a.rs".into());
    assert_eq!(tab.center_view(), CenterView::Diff);
    assert!(tab.is_sidebar_collapsed());

    tab.show_graph();
    assert_eq!(tab.center_view(), CenterView::Graph);
    assert!(!tab.is_sidebar_collapsed());

    // 2. Already collapsed before Diff -> stays collapsed on enter and exit.
    tab.set_sidebar_collapsed(true);
    tab.select_commit_path("a.rs".into());
    assert!(tab.is_sidebar_collapsed());
    tab.show_graph();
    assert!(tab.is_sidebar_collapsed());

    // 3. Expanded before Diff, manually expanded during Diff -> stays expanded on exit.
    tab.set_sidebar_collapsed(false);
    tab.select_commit_path("a.rs".into());
    assert!(tab.is_sidebar_collapsed());
    tab.set_sidebar_collapsed(false);
    assert!(!tab.is_sidebar_collapsed());
    tab.show_graph();
    assert!(!tab.is_sidebar_collapsed());

    // 4. Expanded before Diff, manually expanded then collapsed during Diff -> stays collapsed on exit.
    tab.select_commit_path("a.rs".into());
    assert!(tab.is_sidebar_collapsed());
    tab.set_sidebar_collapsed(false);
    tab.set_sidebar_collapsed(true);
    tab.show_graph();
    assert!(tab.is_sidebar_collapsed());
}

#[test]
fn switching_branch_repoints_history_head_in_place_without_relayout() {
    let mut tab = RepoTab::new(1, PathBuf::from("/tmp/repo"));
    let main_oid = [1u8; 20];
    let feature_oid = [2u8; 20];
    let mut snap = snapshot("/tmp/repo", "a.rs");
    snap.changes.clear();
    snap.branch = "main".to_owned();
    snap.head = Some(main_oid);
    snap.refs_fingerprint = 42;
    tab.apply_snapshot(snap.clone());

    let history = CommitHistory {
        commits: vec![
            CommitInfo {
                oid: feature_oid,
                parents: vec![main_oid].into(),
                author: githunk_git_core::CompactAuthor::new("Dev", "dev@example.com"),
                authored_at: "2026-12-12T10:00:00Z".into(),
                subject: "feature work".into(),
                body: Default::default(),
                refs: vec!["feature".into()].into(),
            },
            CommitInfo {
                oid: main_oid,
                parents: Vec::new().into(),
                author: githunk_git_core::CompactAuthor::new("Dev", "dev@example.com"),
                authored_at: "2026-12-12T09:00:00Z".into(),
                subject: "init".into(),
                body: Default::default(),
                refs: vec!["HEAD -> main".into()].into(),
            },
        ],
        head: Some(main_oid),
        truncated: false,
    };
    let layout = githunk_review_model::layout_graph(
        history
            .commits
            .iter()
            .map(|c| (&c.oid, c.parents.as_slice(), c.refs.as_slice())),
    );
    tab.apply_history(history, layout);
    let initial_layout_ptr = Arc::as_ptr(tab.graph_layout().expect("layout"));

    // Switch HEAD to `feature` with unchanged refs_fingerprint.
    snap.branch = "feature".to_owned();
    snap.head = Some(feature_oid);
    tab.apply_snapshot(snap.clone());

    assert!(
        !tab.history_needs_load(),
        "branch switch with unchanged refs must not trigger a full history reload"
    );
    assert_eq!(
        Arc::as_ptr(tab.graph_layout().expect("layout")),
        initial_layout_ptr,
        "graph layout must stay identical without relayout on branch switch"
    );
    let updated = tab.history().expect("history");
    assert_eq!(updated.head, Some(feature_oid));
    assert_eq!(updated.commits[0].refs, vec!["HEAD -> feature".to_owned()]);
    assert_eq!(updated.commits[1].refs, vec!["main".to_owned()]);

    // Checkout detached HEAD at the same commit (`feature_oid`) -> `HEAD` badge replaces `HEAD -> feature`.
    snap.branch = "HEAD".to_owned();
    snap.head = Some(feature_oid);
    tab.apply_snapshot(snap.clone());
    assert!(!tab.history_needs_load());
    let detached = tab.history().expect("history");
    assert_eq!(
        detached.commits[0].refs,
        vec!["HEAD".to_owned(), "feature".to_owned()]
    );

    // Switch back to `feature` at the same commit -> `HEAD` is removed and `HEAD -> feature` returns.
    snap.branch = "feature".to_owned();
    snap.head = Some(feature_oid);
    tab.apply_snapshot(snap);
    assert!(!tab.history_needs_load());
    let reattached = tab.history().expect("history");
    assert_eq!(
        reattached.commits[0].refs,
        vec!["HEAD -> feature".to_owned()]
    );
}

#[test]
fn can_shrink_history_window_respects_deep_selection_and_viewport() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo"));
    tab.set_initial_history_window(4);
    let commits: Vec<CommitInfo> = (0..10u8)
        .map(|i| CommitInfo {
            oid: [i + 1; 20],
            parents: Default::default(),
            author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
            authored_at: "2026-12-12T09:00:00Z".into(),
            subject: format!("commit {i}").into(),
            body: Default::default(),
            refs: Default::default(),
        })
        .collect();
    let head = commits[0].oid;
    let deep_oid = commits[7].oid;
    tab.apply_history(
        CommitHistory {
            head: Some(head),
            commits,
            truncated: false,
        },
        GraphLayout::default(),
    );
    tab.set_history_target_limit(None);

    // At top with no deep selection, shrink is allowed.
    assert!(tab.can_shrink_history_window(0));
    // Scrolled past margin (window=4, margin=0 => top_row >= 4 blocks shrink).
    assert!(!tab.can_shrink_history_window(4));

    // Selecting a deep commit blocks shrink until selection returns near top.
    tab.select_commit(deep_oid);
    assert!(!tab.can_shrink_history_window(0));
    tab.select_commit(head);
    assert!(tab.can_shrink_history_window(0));

    // Active search or author filter blocks shrink.
    tab.set_commit_search_query("commit".into());
    assert!(!tab.can_shrink_history_window(0));
    tab.set_commit_search_query(String::new());
    assert!(tab.can_shrink_history_window(0));

    assert!(tab.request_shrink_to_initial_window());
    assert_eq!(tab.history_target_limit(), Some(4));
}

#[test]
fn evict_inactive_review_histories_frees_history_and_keeps_drafts() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo-a"));
    tab.apply_snapshot(snapshot("/repo-a", "a.rs"));
    tab.set_commit_message("draft on worktree a".into());
    tab.apply_history(search_history(), GraphLayout::default());
    assert!(tab.history().is_some());

    assert!(tab.begin_worktree_switch(PathBuf::from("/repo-b")));
    tab.apply_snapshot(snapshot("/repo-b", "b.rs"));
    tab.apply_history(search_history(), GraphLayout::default());
    tab.evict_inactive_review_histories();

    // Active worktree B keeps its history; inactive worktree A dropped history but kept draft.
    assert!(tab.history().is_some());
    assert!(tab.has_unsaved_commit_draft());
    let review_a = tab.reviews.get(Path::new("/repo-a")).expect("review a");
    assert!(review_a.history.is_none());
    assert!(review_a.graph_layout.is_none());
    assert_eq!(review_a.commit_message, "draft on worktree a");
}

#[test]
fn begin_context_switch_evicts_heavy_caches_and_oversized_history() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo-a"));
    tab.set_initial_history_window(2);
    tab.apply_snapshot(snapshot("/repo-a", "a.rs"));
    tab.set_repo_files(vec![PathBuf::from("a.rs"), PathBuf::from("b.rs")]);
    tab.apply_history(search_history(), GraphLayout::default());
    assert_eq!(tab.repo_files().len(), 2);

    assert!(tab.begin_worktree_switch(PathBuf::from("/repo-b")));
    let review_a = tab.reviews.get(Path::new("/repo-a")).expect("review a");
    assert!(review_a.repo_files.is_empty());
    assert!(!review_a.repo_files_loaded);
    assert!(review_a.diff.is_none());
    assert!(review_a.commit_files.is_empty());
    assert!(
        review_a.history.is_none(),
        "oversized history (> initial_history_window=2) must be evicted on context switch"
    );
    assert_eq!(review_a.history_target_limit, Some(2));
}

#[test]
fn entering_submodule_preserves_parent_history_for_instant_return() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo-parent"));
    tab.set_initial_history_window(2);
    tab.apply_snapshot(snapshot("/repo-parent", "main.rs"));
    tab.apply_history(search_history(), GraphLayout::default());
    assert!(tab.history().is_some());

    // Enter submodule: parent stays in parent_stack and keeps its history + snapshot.
    assert!(tab.begin_context_switch(
        PathBuf::from("/repo-parent/sub"),
        vec![PathBuf::from("/repo-parent")],
    ));
    tab.evict_inactive_review_histories();

    let parent_review = tab
        .reviews
        .get(Path::new("/repo-parent"))
        .expect("parent review");
    assert!(
        parent_review.history.is_some(),
        "parent repo history must be preserved while inside a submodule"
    );
    assert!(parent_review.graph_layout.is_some());

    // Returning to parent restores snapshot and history without dropping into skeleton state.
    assert!(tab.begin_context_switch(PathBuf::from("/repo-parent"), Vec::new()));
    assert!(tab.snapshot.is_some());
    assert!(!tab.loading);
    assert!(tab.history().is_some());
    assert!(tab.graph_layout().is_some());
}

#[test]
fn commit_keeps_wip_row_placeholder_until_new_history_arrives() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo-wip"));
    let old_head = [0x11; 20];
    let new_head = [0x22; 20];

    let mut dirty = snapshot("/repo-wip", "a.rs");
    dirty.head = Some(old_head);
    tab.apply_snapshot(dirty);

    let history = CommitHistory {
        commits: vec![githunk_git_core::CommitInfo {
            oid: old_head,
            parents: Default::default(),
            author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
            authored_at: "2026-12-12T00:00:00Z".into(),
            subject: "initial".into(),
            body: Default::default(),
            refs: ["HEAD -> main".to_owned()].into_iter().collect(),
        }],
        head: Some(old_head),
        truncated: false,
    };
    let layout = crate::app::layout_history_graph_with_colors(&history, true, true, None, None);
    assert!(layout.wip_row.is_some());
    tab.apply_history(history, layout);
    assert_eq!(tab.graph_wip_display(), (1, None));

    // Commit completes: HEAD advances and working tree is now clean, while the
    // new commit has not been loaded into history yet.
    let mut committed = snapshot("/repo-wip", "a.rs");
    committed.head = Some(new_head);
    committed.changes.clear();
    tab.apply_snapshot(committed);

    assert!(tab.history_needs_load());
    assert!(
        tab.graph_layout().is_some_and(|l| l.wip_row.is_some()),
        "stale graph layout should keep its WIP lane until refreshed history arrives"
    );
    assert_eq!(
        tab.graph_wip_display(),
        (1, None),
        "graph WIP display should hold the placeholder row until new history replaces it"
    );

    // Once refreshed history arrives with the new solid commit, WIP clears cleanly.
    let next_history = CommitHistory {
        commits: vec![
            githunk_git_core::CommitInfo {
                oid: new_head,
                parents: [old_head].into_iter().collect(),
                author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
                authored_at: "2026-12-12T00:01:00Z".into(),
                subject: "second".into(),
                body: Default::default(),
                refs: ["HEAD -> main".to_owned()].into_iter().collect(),
            },
            githunk_git_core::CommitInfo {
                oid: old_head,
                parents: Default::default(),
                author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
                authored_at: "2026-12-12T00:00:00Z".into(),
                subject: "initial".into(),
                body: Default::default(),
                refs: Default::default(),
            },
        ],
        head: Some(new_head),
        truncated: false,
    };
    let next_layout =
        crate::app::layout_history_graph_with_colors(&next_history, true, false, None, None);
    tab.apply_history(next_history, next_layout);
    assert_eq!(tab.graph_wip_display(), (0, None));
    assert!(tab.graph_layout().is_some_and(|l| l.wip_row.is_none()));
}

#[test]
fn discarding_changes_without_head_change_removes_wip_immediately() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo-discard"));
    let head = [0x33; 20];

    let mut dirty = snapshot("/repo-discard", "a.rs");
    dirty.head = Some(head);
    tab.apply_snapshot(dirty);

    let history = CommitHistory {
        commits: vec![githunk_git_core::CommitInfo {
            oid: head,
            parents: Default::default(),
            author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
            authored_at: "2026-12-12T00:00:00Z".into(),
            subject: "initial".into(),
            body: Default::default(),
            refs: ["HEAD -> main".to_owned()].into_iter().collect(),
        }],
        head: Some(head),
        truncated: false,
    };
    let layout = crate::app::layout_history_graph_with_colors(&history, true, true, None, None);
    tab.apply_history(history, layout);

    let mut clean = snapshot("/repo-discard", "a.rs");
    clean.head = Some(head);
    clean.changes.clear();
    tab.apply_snapshot(clean);

    assert_eq!(tab.graph_wip_display(), (0, None));
    assert!(tab.graph_layout().is_some_and(|l| l.wip_row.is_none()));
}

#[test]
fn repointing_head_in_place_allocates_new_history_arc_for_cache_invalidation() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo-switch"));
    let oid = [0x44; 20];

    let mut detached = snapshot("/repo-switch", "a.rs");
    detached.branch = "HEAD".to_owned();
    detached.head = Some(oid);
    detached.changes.clear();
    tab.apply_snapshot(detached);

    let history = CommitHistory {
        commits: vec![githunk_git_core::CommitInfo {
            oid,
            parents: Default::default(),
            author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
            authored_at: "2026-12-12T00:00:00Z".into(),
            subject: "tip".into(),
            body: Default::default(),
            refs: ["HEAD".to_owned(), "feature".to_owned()]
                .into_iter()
                .collect(),
        }],
        head: Some(oid),
        truncated: false,
    };
    tab.apply_history(history, GraphLayout::default());

    let prev_ptr = Arc::as_ptr(tab.history().expect("history loaded"));
    let prev_gen = tab.review().history_generation;

    let mut attached = snapshot("/repo-switch", "a.rs");
    attached.branch = "feature".to_owned();
    attached.head = Some(oid);
    attached.changes.clear();
    tab.apply_snapshot(attached);

    let next_history = tab.history().expect("history still loaded");
    assert_ne!(
        Arc::as_ptr(next_history),
        prev_ptr,
        "in-place HEAD repoint must allocate a fresh Arc so ptr_eq caches invalidate"
    );
    assert!(tab.review().history_generation > prev_gen);
    assert_eq!(
        next_history.commits[0].refs.as_slice(),
        &["HEAD -> feature"]
    );
}

#[test]
fn stash_save_keeps_wip_row_placeholder_until_stash_history_arrives() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo-stash-save"));
    let head = [0x55; 20];
    let stash_oid = [0x66; 20];

    let mut dirty = snapshot("/repo-stash-save", "a.rs");
    dirty.head = Some(head);
    dirty.refs_fingerprint = 10;
    tab.apply_snapshot(dirty);

    let history = CommitHistory {
        commits: vec![githunk_git_core::CommitInfo {
            oid: head,
            parents: Default::default(),
            author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
            authored_at: "2026-12-12T00:00:00Z".into(),
            subject: "initial".into(),
            body: Default::default(),
            refs: ["HEAD -> main".to_owned()].into_iter().collect(),
        }],
        head: Some(head),
        truncated: false,
    };
    let layout = crate::app::layout_history_graph_with_colors(&history, true, true, None, None);
    assert!(layout.wip_row.is_some());
    tab.apply_history(history, layout);
    assert_eq!(tab.graph_wip_display(), (1, None));
    assert_eq!(crate::ui::commit_row_offset_for_tab(&tab), 1);

    // Stash push completes: HEAD is unchanged, working tree is now clean, and a
    // new stash appears while the refreshed history is still loading.
    let mut stashed = snapshot("/repo-stash-save", "a.rs");
    stashed.head = Some(head);
    stashed.refs_fingerprint = 11;
    stashed.changes.clear();
    stashed.stashes = vec![githunk_git_core::StashInfo {
        reference: "stash@{0}".into(),
        oid: stash_oid,
        subject: "WIP on main: initial".into(),
    }];
    tab.apply_snapshot(stashed.clone());

    assert!(tab.history_needs_load());
    assert!(tab.graph_layout().is_some_and(|l| l.wip_row.is_some()));
    assert_eq!(tab.graph_wip_display(), (1, None));
    assert_eq!(crate::ui::commit_row_offset_for_tab(&tab), 1);

    // An intermediate watcher snapshot before history finishes must not drop
    // the WIP placeholder prematurely.
    tab.apply_snapshot(stashed);
    assert_eq!(tab.graph_wip_display(), (1, None));
    assert_eq!(crate::ui::commit_row_offset_for_tab(&tab), 1);

    // Once refreshed history arrives with the stash node, WIP clears cleanly.
    let next_history = CommitHistory {
        commits: vec![
            githunk_git_core::CommitInfo {
                oid: stash_oid,
                parents: [head].into_iter().collect(),
                author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
                authored_at: "2026-12-12T00:01:00Z".into(),
                subject: "WIP on main: initial".into(),
                body: Default::default(),
                refs: ["refs/stash".to_owned()].into_iter().collect(),
            },
            githunk_git_core::CommitInfo {
                oid: head,
                parents: Default::default(),
                author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
                authored_at: "2026-12-12T00:00:00Z".into(),
                subject: "initial".into(),
                body: Default::default(),
                refs: ["HEAD -> main".to_owned()].into_iter().collect(),
            },
        ],
        head: Some(head),
        truncated: false,
    };
    let next_layout =
        crate::app::layout_history_graph_with_colors(&next_history, true, false, None, None);
    tab.apply_history(next_history, next_layout);
    assert_eq!(tab.graph_wip_display(), (0, None));
    assert_eq!(crate::ui::commit_row_offset_for_tab(&tab), 0);
    assert!(tab.graph_layout().is_some_and(|l| l.wip_row.is_none()));
}

#[test]
fn stash_pop_suppresses_wip_row_until_popped_stash_history_arrives() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo-stash-pop"));
    let head = [0x77; 20];
    let stash_oid = [0x88; 20];

    let mut clean_with_stash = snapshot("/repo-stash-pop", "a.rs");
    clean_with_stash.head = Some(head);
    clean_with_stash.refs_fingerprint = 20;
    clean_with_stash.changes.clear();
    clean_with_stash.stashes = vec![githunk_git_core::StashInfo {
        reference: "stash@{0}".into(),
        oid: stash_oid,
        subject: "WIP on main: initial".into(),
    }];
    tab.apply_snapshot(clean_with_stash);

    let history_with_stash = CommitHistory {
        commits: vec![
            githunk_git_core::CommitInfo {
                oid: stash_oid,
                parents: [head].into_iter().collect(),
                author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
                authored_at: "2026-12-12T00:01:00Z".into(),
                subject: "WIP on main: initial".into(),
                body: Default::default(),
                refs: ["refs/stash".to_owned()].into_iter().collect(),
            },
            githunk_git_core::CommitInfo {
                oid: head,
                parents: Default::default(),
                author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
                authored_at: "2026-12-12T00:00:00Z".into(),
                subject: "initial".into(),
                body: Default::default(),
                refs: ["HEAD -> main".to_owned()].into_iter().collect(),
            },
        ],
        head: Some(head),
        truncated: false,
    };
    let layout_with_stash =
        crate::app::layout_history_graph_with_colors(&history_with_stash, true, false, None, None);
    assert!(layout_with_stash.wip_row.is_none());
    tab.apply_history(history_with_stash, layout_with_stash);
    assert_eq!(tab.graph_wip_display(), (0, None));
    assert_eq!(crate::ui::commit_row_offset_for_tab(&tab), 0);

    // Stash pop completes: stash is removed and working tree is now dirty,
    // while the popped stash commit is still in the stale history.
    let mut popped = snapshot("/repo-stash-pop", "a.rs");
    popped.head = Some(head);
    popped.refs_fingerprint = 21;
    tab.apply_snapshot(popped.clone());

    assert!(tab.history_needs_load());
    assert!(
        tab.graph_layout().is_some_and(|l| l.wip_row.is_none()),
        "stale graph layout containing popped stash must not insert WIP row yet"
    );
    assert_eq!(tab.graph_wip_display(), (0, None));
    assert_eq!(crate::ui::commit_row_offset_for_tab(&tab), 0);

    // An intermediate watcher snapshot before history finishes keeps suppression.
    tab.apply_snapshot(popped);
    assert_eq!(tab.graph_wip_display(), (0, None));
    assert_eq!(crate::ui::commit_row_offset_for_tab(&tab), 0);

    // If history load fails, finish_history_load must clear suppression and
    // sync the layout so WIP is never stuck hidden.
    tab.finish_history_load();
    assert_eq!(tab.graph_wip_display(), (1, None));
    assert!(tab.graph_layout().is_some_and(|l| l.wip_row.is_some()));

    // Normal path: when refreshed history arrives without the popped stash,
    // the WIP row appears cleanly in the same frame.
    let next_history = CommitHistory {
        commits: vec![githunk_git_core::CommitInfo {
            oid: head,
            parents: Default::default(),
            author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
            authored_at: "2026-12-12T00:00:00Z".into(),
            subject: "initial".into(),
            body: Default::default(),
            refs: ["HEAD -> main".to_owned()].into_iter().collect(),
        }],
        head: Some(head),
        truncated: false,
    };
    let next_layout =
        crate::app::layout_history_graph_with_colors(&next_history, true, true, None, None);
    tab.apply_history(next_history, next_layout);
    assert_eq!(tab.graph_wip_display(), (1, None));
    assert_eq!(crate::ui::commit_row_offset_for_tab(&tab), 1);
    assert!(tab.graph_layout().is_some_and(|l| l.wip_row.is_some()));
}

#[test]
fn parked_tab_preserves_wip_hint_across_unpark_until_working_tree_lands() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo-park-wip"));
    let head = [0x91; 20];

    let mut dirty = snapshot("/repo-park-wip", "a.rs");
    dirty.head = Some(head);
    tab.apply_snapshot(dirty.clone());
    assert_eq!(tab.graph_wip_display(), (1, None));

    // Park the dirty tab and unpark it with a head-only bootstrap snapshot
    // (which has empty `changes` while `working_tree_loading` is true).
    tab.park();
    tab.begin_unpark();
    let mut head_only = snapshot("/repo-park-wip", "a.rs");
    head_only.head = Some(head);
    head_only.changes.clear();
    tab.apply_head_only_snapshot(head_only);

    assert!(tab.is_working_tree_loading());
    assert_eq!(
        tab.graph_wip_display(),
        (1, None),
        "unparking a previously dirty tab must keep showing the WIP row while working-tree scan runs"
    );

    let history = CommitHistory {
        commits: vec![githunk_git_core::CommitInfo {
            oid: head,
            parents: Default::default(),
            author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
            authored_at: "2026-12-12T00:00:00Z".into(),
            subject: "initial".into(),
            body: Default::default(),
            refs: ["HEAD -> main".to_owned()].into_iter().collect(),
        }],
        head: Some(head),
        truncated: false,
    };
    let layout = crate::app::layout_history_graph_with_colors(&history, true, true, None, None);
    tab.apply_history(history, layout);
    let layout_ptr_before = Arc::as_ptr(tab.graph_layout().expect("layout"));

    // Working-tree scan finishes with the same dirty state: no relayout needed.
    tab.merge_working_tree_snapshot(dirty.clone());
    assert!(!tab.is_working_tree_loading());
    assert_eq!(tab.graph_wip_display(), (1, None));
    assert_eq!(
        Arc::as_ptr(tab.graph_layout().expect("layout")),
        layout_ptr_before,
        "matching working-tree scan after parked hint should not trigger redundant relayout"
    );

    // Park again, unpark, and simulate the working tree having become clean
    // externally while parked: WIP row clears once the scan completes.
    tab.park();
    tab.begin_unpark();
    let mut head_only_clean = snapshot("/repo-park-wip", "a.rs");
    head_only_clean.head = Some(head);
    head_only_clean.changes.clear();
    tab.apply_head_only_snapshot(head_only_clean.clone());
    assert_eq!(tab.graph_wip_display(), (1, None));

    let history2 = CommitHistory {
        commits: vec![githunk_git_core::CommitInfo {
            oid: head,
            parents: Default::default(),
            author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
            authored_at: "2026-12-12T00:00:00Z".into(),
            subject: "initial".into(),
            body: Default::default(),
            refs: ["HEAD -> main".to_owned()].into_iter().collect(),
        }],
        head: Some(head),
        truncated: false,
    };
    let layout2 = crate::app::layout_history_graph_with_colors(&history2, true, true, None, None);
    tab.apply_history(history2, layout2);
    tab.merge_working_tree_snapshot(head_only_clean);
    assert_eq!(tab.graph_wip_display(), (0, None));
    assert!(tab.graph_layout().is_some_and(|l| l.wip_row.is_none()));
}

#[test]
fn initial_history_window_relayouts_wip_synchronously_without_async_gap() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo-window-sync"));
    let count = githunk_git_core::HISTORY_INITIAL_WINDOW;
    let commits: Vec<CommitInfo> = (0..count)
        .map(|i| {
            let mut oid = [0u8; 20];
            oid[..8].copy_from_slice(&(i as u64 + 1).to_le_bytes());
            CommitInfo {
                oid,
                parents: if i + 1 < count {
                    let mut p = [0u8; 20];
                    p[..8].copy_from_slice(&(i as u64 + 2).to_le_bytes());
                    vec![p].into()
                } else {
                    Default::default()
                },
                author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
                authored_at: "2026-12-12T00:00:00Z".into(),
                subject: "c".into(),
                body: Default::default(),
                refs: Default::default(),
            }
        })
        .collect();
    let head = commits[0].oid;
    let mut clean = snapshot("/repo-window-sync", "a.rs");
    clean.head = Some(head);
    clean.changes.clear();
    tab.apply_snapshot(clean);

    let history = CommitHistory {
        head: Some(head),
        commits,
        truncated: true,
    };
    let layout = crate::app::layout_history_graph_with_colors(&history, false, false, None, None);
    tab.apply_history(history, layout);
    assert!(tab.graph_layout().is_some_and(|l| l.wip_row.is_none()));

    // Clean -> dirty at HISTORY_INITIAL_WINDOW (2,500 commits) must relayout
    // synchronously without deferring to an async fallback-lane frame.
    let mut dirty = snapshot("/repo-window-sync", "a.rs");
    dirty.head = Some(head);
    tab.apply_snapshot(dirty);

    assert!(tab.take_pending_wip_relayout().is_none());
    assert_eq!(tab.graph_wip_display(), (1, None));
    assert!(tab.graph_layout().is_some_and(|l| l.wip_row.is_some()));
}

#[test]
fn huge_history_holds_previous_wip_display_until_async_relayout_lands() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo-huge-async"));
    let count = 3_100;
    let commits: Vec<CommitInfo> = (0..count)
        .map(|i| {
            let mut oid = [0u8; 20];
            oid[..8].copy_from_slice(&(i as u64 + 1).to_le_bytes());
            CommitInfo {
                oid,
                parents: if i + 1 < count {
                    let mut p = [0u8; 20];
                    p[..8].copy_from_slice(&(i as u64 + 2).to_le_bytes());
                    vec![p].into()
                } else {
                    Default::default()
                },
                author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
                authored_at: "2026-12-12T00:00:00Z".into(),
                subject: "c".into(),
                body: Default::default(),
                refs: Default::default(),
            }
        })
        .collect();
    let head = commits[0].oid;
    let mut clean = snapshot("/repo-huge-async", "a.rs");
    clean.head = Some(head);
    clean.changes.clear();
    tab.apply_snapshot(clean);

    let history = CommitHistory {
        head: Some(head),
        commits,
        truncated: false,
    };
    let layout = crate::app::layout_history_graph_with_colors(&history, true, false, None, None);
    tab.apply_history(history, layout);

    // Clean -> dirty on >3k commits defers relayout and holds `(0, None)` so
    // the WIP row never flashes on a fallback side lane before the async layout lands.
    let mut dirty = snapshot("/repo-huge-async", "a.rs");
    dirty.head = Some(head);
    tab.apply_snapshot(dirty);
    assert_eq!(tab.graph_wip_display(), (0, None));

    let (expected_history, reserve_wip_lane, merge_head, pinned) = tab
        .take_pending_wip_relayout()
        .expect("async relayout must be scheduled for >3k commits");
    assert!(reserve_wip_lane);
    assert_eq!(tab.graph_wip_display(), (0, None));

    let async_layout = crate::app::layout_history_graph_with_colors(
        &expected_history,
        expected_history.is_complete(),
        reserve_wip_lane,
        merge_head,
        pinned.as_deref(),
    );
    assert!(tab.apply_async_graph_layout(&expected_history, async_layout));
    assert_eq!(tab.graph_wip_display(), (1, None));
    assert!(tab.graph_layout().is_some_and(|l| l.wip_row.is_some()));
}

#[test]
fn reset_soft_or_mixed_suppresses_wip_row_until_refreshed_history_arrives() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo-reset-wip"));
    let parent_oid = [0x10; 20];
    let tip_oid = [0x20; 20];

    let mut clean = snapshot("/repo-reset-wip", "a.rs");
    clean.head = Some(tip_oid);
    clean.refs_fingerprint = 30;
    clean.changes.clear();
    tab.apply_snapshot(clean);

    let history = CommitHistory {
        commits: vec![
            githunk_git_core::CommitInfo {
                oid: tip_oid,
                parents: [parent_oid].into_iter().collect(),
                author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
                authored_at: "2026-12-12T00:01:00Z".into(),
                subject: "second".into(),
                body: Default::default(),
                refs: ["HEAD -> main".to_owned()].into_iter().collect(),
            },
            githunk_git_core::CommitInfo {
                oid: parent_oid,
                parents: Default::default(),
                author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
                authored_at: "2026-12-12T00:00:00Z".into(),
                subject: "initial".into(),
                body: Default::default(),
                refs: Default::default(),
            },
        ],
        head: Some(tip_oid),
        truncated: false,
    };
    let layout = crate::app::layout_history_graph_with_colors(&history, true, false, None, None);
    tab.apply_history(history, layout);
    assert_eq!(tab.graph_wip_display(), (0, None));
    assert_eq!(crate::ui::commit_row_offset_for_tab(&tab), 0);

    // `git reset --soft/--mixed HEAD~1` (or Undo Commit): HEAD moves back to
    // `parent_oid` and working tree becomes dirty while `tip_oid` is still in
    // the stale history.
    let mut after_reset = snapshot("/repo-reset-wip", "a.rs");
    after_reset.head = Some(parent_oid);
    after_reset.refs_fingerprint = 31;
    tab.apply_snapshot(after_reset);

    assert!(tab.history_needs_load());
    assert_eq!(
        tab.graph_wip_display(),
        (0, None),
        "must suppress premature WIP row above the soon-to-be-removed tip commit"
    );
    assert!(tab.graph_layout().is_some_and(|l| l.wip_row.is_none()));

    // Once refreshed history arrives without `tip_oid`, WIP appears atomically.
    let next_history = CommitHistory {
        commits: vec![githunk_git_core::CommitInfo {
            oid: parent_oid,
            parents: Default::default(),
            author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
            authored_at: "2026-12-12T00:00:00Z".into(),
            subject: "initial".into(),
            body: Default::default(),
            refs: ["HEAD -> main".to_owned()].into_iter().collect(),
        }],
        head: Some(parent_oid),
        truncated: false,
    };
    let next_layout =
        crate::app::layout_history_graph_with_colors(&next_history, true, true, None, None);
    tab.apply_history(next_history, next_layout);
    assert_eq!(tab.graph_wip_display(), (1, None));
    assert!(tab.graph_layout().is_some_and(|l| l.wip_row.is_some()));
}

#[test]
fn merge_conflict_with_unseen_merge_head_suppresses_wip_row_until_history_arrives() {
    let head_oid = [0x61; 20];
    let merge_head_oid = [0x62; 20];

    let mut tab = RepoTab::new(1, PathBuf::from("/repo-merge-wip"));
    let mut clean = snapshot("/repo-merge-wip", "conflict.rs");
    clean.head = Some(head_oid);
    clean.refs_fingerprint = 40;
    clean.changes.clear();
    tab.apply_snapshot(clean);

    let initial_history = CommitHistory {
        commits: vec![githunk_git_core::CommitInfo {
            oid: head_oid,
            parents: Default::default(),
            author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
            authored_at: "2026-12-12T00:00:00Z".into(),
            subject: "head".into(),
            body: Default::default(),
            refs: ["HEAD -> main".to_owned()].into_iter().collect(),
        }],
        head: Some(head_oid),
        truncated: false,
    };
    let initial_layout =
        crate::app::layout_history_graph_with_colors(&initial_history, false, false, None, None);
    tab.apply_history(initial_history, initial_layout);
    assert_eq!(tab.graph_wip_display(), (0, None));

    // A pull/merge conflict introduces a new `MERGE_HEAD` not yet in loaded history
    // and invalidates history (`refs_fingerprint` changed).
    let mut conflict = snapshot("/repo-merge-wip", "conflict.rs");
    conflict.head = Some(head_oid);
    conflict.merge_head = Some(merge_head_oid);
    conflict.refs_fingerprint = 41;
    tab.apply_snapshot(conflict);

    assert!(tab.history_needs_load());
    assert_eq!(
        tab.graph_wip_display(),
        (0, None),
        "must suppress WIP row until refreshed history contains MERGE_HEAD"
    );

    // Once refreshed history arrives with `MERGE_HEAD`, WIP appears atomically with both parents.
    let next_history = CommitHistory {
        commits: vec![
            githunk_git_core::CommitInfo {
                oid: merge_head_oid,
                parents: Default::default(),
                author: githunk_git_core::CompactAuthor::new("Bob", "bob@example.com"),
                authored_at: "2026-12-12T01:00:00Z".into(),
                subject: "incoming".into(),
                body: Default::default(),
                refs: ["origin/main".to_owned()].into_iter().collect(),
            },
            githunk_git_core::CommitInfo {
                oid: head_oid,
                parents: Default::default(),
                author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
                authored_at: "2026-12-12T00:00:00Z".into(),
                subject: "head".into(),
                body: Default::default(),
                refs: ["HEAD -> main".to_owned()].into_iter().collect(),
            },
        ],
        head: Some(head_oid),
        truncated: false,
    };
    let next_layout = crate::app::layout_history_graph_with_colors(
        &next_history,
        true,
        true,
        Some(merge_head_oid),
        None,
    );
    tab.apply_history(next_history, next_layout);
    assert_eq!(tab.graph_wip_display(), (1, Some(merge_head_oid)));
    assert!(tab.graph_layout().is_some_and(|l| l.wip_row.is_some()));
}

#[test]
fn stashing_dirty_head_keeps_head_commit_pinned_on_lane_zero() {
    let head_oid = [0x71; 20];
    let merge_oid = [0x72; 20];
    let other_oid = [0x73; 20];
    let base_oid = [0x74; 20];
    let stash_oid = [0x75; 20];

    let commit =
        |oid: [u8; 20], parents: &[[u8; 20]], refs: &[&str]| githunk_git_core::CommitInfo {
            oid,
            parents: parents.iter().copied().collect(),
            author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
            authored_at: "2026-12-12T00:00:00Z".into(),
            subject: "commit".into(),
            body: Default::default(),
            refs: refs.iter().map(|r| (*r).to_owned()).collect(),
        };

    // Before stashing: dirty working tree on HEAD, with other commits and a merge above HEAD.
    let before_history = CommitHistory {
        commits: vec![
            commit(merge_oid, &[other_oid, head_oid], &["main"]),
            commit(other_oid, &[base_oid], &[]),
            commit(head_oid, &[base_oid], &["HEAD -> feature"]),
            commit(base_oid, &[], &[]),
        ],
        head: Some(head_oid),
        truncated: false,
    };
    let before_layout =
        crate::app::layout_history_graph_with_colors(&before_history, true, true, None, None);
    assert_eq!(before_layout.wip_row.as_ref().map(|r| r.lane), Some(0));
    assert_eq!(
        before_layout.rows[2].lane, 0,
        "HEAD should sit on lane 0 while dirty"
    );

    // After stashing: working tree is clean and a new stash sits above HEAD.
    let after_history = CommitHistory {
        commits: vec![
            commit(stash_oid, &[head_oid], &["refs/stash"]),
            commit(merge_oid, &[other_oid, head_oid], &["main"]),
            commit(other_oid, &[base_oid], &[]),
            commit(head_oid, &[base_oid], &["HEAD -> feature"]),
            commit(base_oid, &[], &[]),
        ],
        head: Some(head_oid),
        truncated: false,
    };
    let after_layout =
        crate::app::layout_history_graph_with_colors(&after_history, true, false, None, None);
    assert!(after_layout.wip_row.is_none());
    assert_eq!(
        after_layout.rows[0].lane, 0,
        "newest stash on HEAD should take lane 0 when clean"
    );
    assert_eq!(
        after_layout.rows[3].lane, 0,
        "HEAD must stay pinned on lane 0 after stashing instead of jumping right"
    );
    assert_ne!(
        after_layout.rows[1].lane, 0,
        "other commits above HEAD must stay off lane 0"
    );
}

#[test]
fn park_preserves_diff_solo_selection_and_filters_across_staggered_unpark() {
    use githunk_git_core::{LocalRefsSnapshot, RemoteAndTagRefsSnapshot, VisibilityTarget};

    let mut tab = RepoTab::new(1, PathBuf::from("/repo-park-state"));
    let head = [0x42; 20];
    let mut initial = snapshot("/repo-park-state", "src/lib.rs");
    initial.head = Some(head);
    initial.branches = vec!["main".into(), "feature/solo".into()];
    initial.remote_branches = vec!["origin/main".into()];
    tab.apply_snapshot(initial.clone());

    let history = CommitHistory {
        commits: vec![githunk_git_core::CommitInfo {
            oid: head,
            parents: Default::default(),
            author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
            authored_at: "2026-12-12T00:00:00Z".into(),
            subject: "feat: solo test".into(),
            body: Default::default(),
            refs: ["HEAD -> feature/solo".to_owned()].into_iter().collect(),
        }],
        head: Some(head),
        truncated: false,
    };
    let layout = crate::app::layout_history_graph_with_colors(&history, true, true, None, None);
    tab.apply_history(history.clone(), layout);
    tab.apply_commit_files(
        head,
        vec![FileChange {
            path: PathBuf::from("src/lib.rs"),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        }],
    );

    // Populate lightweight UI state: viewed file, solo/hide visibility, search/author filter, commit diff.
    tab.select_preserving_diff(PathBuf::from("src/lib.rs"), false);
    tab.toggle_viewed();
    tab.toggle_solo(VisibilityTarget::LocalBranch("feature/solo".into()));
    tab.toggle_hide(VisibilityTarget::RemoteBranch("origin/main".into()));
    tab.set_commit_search_query("solo".into());
    tab.toggle_commit_author_filter("email:alice@example.com");
    tab.select_commit(head);
    tab.select_commit_path(PathBuf::from("src/lib.rs"));

    assert_eq!(tab.center_view(), CenterView::Diff);
    assert!(matches!(
        tab.active_diff(),
        Some(ActiveDiff::Commit { oid, path }) if *oid == head && path == Path::new("src/lib.rs")
    ));

    // Park the tab: heavy caches are released, lightweight UI state is preserved.
    tab.park();
    assert!(tab.is_parked());
    assert!(tab.history().is_none());
    assert!(tab.graph_layout().is_none());
    assert!(tab.diff().is_none());
    assert!(tab.commit_files(head).is_none());
    assert_eq!(tab.center_view(), CenterView::Diff);
    assert_eq!(tab.selected_commit(), Some(head));
    assert_eq!(tab.selected_commit_path(), Some(Path::new("src/lib.rs")));
    assert!(matches!(
        tab.active_diff(),
        Some(ActiveDiff::Commit { oid, path }) if *oid == head && path == Path::new("src/lib.rs")
    ));
    assert!(
        tab.history_visibility()
            .is_soloed(&VisibilityTarget::LocalBranch("feature/solo".into()))
    );
    assert!(
        tab.history_visibility()
            .is_hidden(&VisibilityTarget::RemoteBranch("origin/main".into()))
    );
    assert_eq!(tab.commit_search_query(), "solo");
    assert!(tab.is_commit_author_selected("email:alice@example.com"));
    assert!(tab.is_viewed(Path::new("src/lib.rs")));

    // Staggered unpark: head-only -> working tree (before refs arrive!) -> history -> refs.
    tab.begin_unpark();
    let mut head_only = snapshot("/repo-park-state", "src/lib.rs");
    head_only.head = Some(head);
    head_only.branches.clear();
    head_only.remote_branches.clear();
    head_only.remotes.clear();
    head_only.changes.clear();
    tab.apply_head_only_snapshot(head_only);

    // Working-tree snapshot lands while local/remote refs are still loading:
    // must NOT prune solo/hide visibility against the empty refs list.
    tab.merge_working_tree_snapshot(initial.clone());
    assert!(
        tab.history_visibility()
            .is_soloed(&VisibilityTarget::LocalBranch("feature/solo".into())),
        "working-tree merge before refs finish must not prune solo state"
    );
    assert!(
        tab.history_visibility()
            .is_hidden(&VisibilityTarget::RemoteBranch("origin/main".into())),
        "working-tree merge before refs finish must not prune hidden remote branch state"
    );

    // History arrives before commit_files are reloaded: selected_commit_path must survive.
    let layout2 = crate::app::layout_history_graph_with_colors(&history, true, true, None, None);
    tab.apply_history(history, layout2);
    assert_eq!(tab.center_view(), CenterView::Diff);
    assert_eq!(tab.selected_commit(), Some(head));
    assert_eq!(tab.selected_commit_path(), Some(Path::new("src/lib.rs")));

    // Local refs arrive while remote refs are still loading: remote hide must not be pruned yet.
    tab.apply_local_refs(LocalRefsSnapshot {
        branches: vec!["main".into(), "feature/solo".into()],
        branch_tips: vec![("main".into(), head), ("feature/solo".into(), head)],
        branch_upstreams: Vec::new(),
    });
    assert!(
        tab.history_visibility()
            .is_hidden(&VisibilityTarget::RemoteBranch("origin/main".into())),
        "local refs landing before remote refs must not prune hidden remote branch"
    );

    // Remote refs arrive: both local solo and remote hide are valid and preserved.
    tab.apply_remote_and_tag_refs(RemoteAndTagRefsSnapshot {
        remote_branches: vec!["origin/main".into()],
        remote_branch_tips: vec![("origin/main".into(), head)],
        tags: Vec::new(),
        tag_tips: Vec::new(),
    });
    assert!(
        tab.history_visibility()
            .is_soloed(&VisibilityTarget::LocalBranch("feature/solo".into()))
    );
    assert!(
        tab.history_visibility()
            .is_hidden(&VisibilityTarget::RemoteBranch("origin/main".into()))
    );
}

#[test]
fn trim_inactive_keeps_snapshot_bounded_history_and_ui_state_while_evicting_heavy_caches() {
    use githunk_git_core::VisibilityTarget;

    let mut tab = RepoTab::new(1, PathBuf::from("/repo-trim"));
    let head = [0x55; 20];
    let mut snap = snapshot("/repo-trim", "src/main.rs");
    snap.head = Some(head);
    snap.branches = vec!["main".into(), "feat".into()];
    tab.apply_snapshot(snap);

    let make_commit = |i: u8| githunk_git_core::CommitInfo {
        oid: [i; 20],
        parents: Default::default(),
        author: githunk_git_core::CompactAuthor::new("Alice", "alice@example.com"),
        authored_at: "2026-12-12T00:00:00Z".into(),
        subject: format!("commit {i}").into(),
        body: Default::default(),
        refs: Default::default(),
    };

    // Case 1: bounded history (<= initial window) stays warm while reloadable caches are evicted.
    let small_history = CommitHistory {
        commits: vec![make_commit(0x55), make_commit(0x56)],
        head: Some(head),
        truncated: false,
    };
    let layout =
        crate::app::layout_history_graph_with_colors(&small_history, true, true, None, None);
    tab.apply_history(small_history, layout);
    tab.set_repo_files(vec![PathBuf::from("src/main.rs")]);
    tab.apply_commit_files(
        head,
        vec![FileChange {
            path: PathBuf::from("src/main.rs"),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        }],
    );
    tab.toggle_solo(VisibilityTarget::LocalBranch("feat".into()));
    tab.select_commit(head);
    tab.select_commit_path(PathBuf::from("src/main.rs"));

    tab.trim_inactive();

    assert!(tab.snapshot.is_some(), "trim keeps live snapshot warm");
    assert!(
        tab.history().is_some(),
        "bounded history stays warm for instant switch-back"
    );
    assert!(tab.graph_layout().is_some());
    assert!(tab.repo_files().is_empty(), "repo_files cache is evicted");
    assert!(!tab.repo_files_loaded());
    assert!(
        tab.commit_files(head).is_none(),
        "commit_files cache is evicted"
    );
    assert!(tab.diff().is_none(), "diff payload is evicted");
    assert_eq!(tab.center_view(), CenterView::Diff);
    assert!(
        tab.history_visibility()
            .is_soloed(&VisibilityTarget::LocalBranch("feat".into()))
    );

    // Case 2: oversized history (> initial window) is evicted on trim to bound memory.
    tab.set_initial_history_window(2);
    let oversized_history = CommitHistory {
        commits: vec![make_commit(1), make_commit(2), make_commit(3)],
        head: Some([1; 20]),
        truncated: false,
    };
    let layout2 =
        crate::app::layout_history_graph_with_colors(&oversized_history, true, true, None, None);
    tab.apply_history(oversized_history, layout2);
    assert!(tab.history().is_some());

    tab.trim_inactive();
    assert!(tab.snapshot.is_some(), "snapshot remains warm");
    assert!(
        tab.history().is_none(),
        "oversized history above initial window is evicted on trim"
    );
    assert!(tab.graph_layout().is_none());
    assert!(tab.history_needs_load());
}

#[test]
fn staging_or_unstaging_active_file_preserves_previous_diff_until_reload() {
    let mut tab = RepoTab::new(1, PathBuf::from("/repo-stage-no-flash"));
    tab.apply_snapshot(snapshot("/repo-stage-no-flash", "a.rs"));
    tab.select("a.rs".into());
    let target = ActiveDiff::Worktree {
        path: PathBuf::from("a.rs"),
    };
    let initial_diff = diff("unstaged-frame");
    tab.apply_diff(target.clone(), initial_diff.clone());
    assert_eq!(
        tab.diff().map(|d| d.fingerprint),
        Some(initial_diff.fingerprint)
    );

    // File is staged (moves from unstaged -> staged): `apply_snapshot` must keep
    // showing the previous diff frame instead of flashing blank while reloading.
    let mut staged_snap = snapshot("/repo-stage-no-flash", "a.rs");
    staged_snap.changes[0].unstaged = None;
    staged_snap.changes[0].staged = Some(ChangeKind::Modified);
    tab.apply_snapshot(staged_snap);

    assert!(tab.selected_change_is_staged());
    assert_eq!(tab.center_view(), CenterView::Diff);
    assert_eq!(
        tab.diff().map(|d| d.fingerprint),
        Some(initial_diff.fingerprint),
        "staging active file must preserve previous diff until replacement loads"
    );

    // And `begin_diff_load` must accept the new reload request cleanly.
    let reload_gen = tab
        .begin_diff_load(target.clone())
        .expect("replacement diff load must be accepted");
    assert!(tab.accepts_diff_result(target.clone(), reload_gen));

    // Explicit `select_preserving_diff` on the same path must also keep the diff frame.
    tab.select_preserving_diff(PathBuf::from("a.rs"), false);
    assert_eq!(
        tab.diff().map(|d| d.fingerprint),
        Some(initial_diff.fingerprint),
        "select_preserving_diff must not wipe previous diff frame"
    );
    let next_diff = diff("reloaded-frame");
    tab.apply_diff(target, next_diff.clone());
    assert_eq!(
        tab.diff().map(|d| d.fingerprint),
        Some(next_diff.fingerprint)
    );
}

#[test]
fn undo_preconditions_validate_head_and_dirty_worktree() {
    assert_eq!(
        validate_undo_preconditions(Some("abc123"), Some("abc123"), false, true),
        UndoPrecheck::Proceed
    );
    assert_eq!(
        validate_undo_preconditions(Some("abc123"), Some("abc123"), true, true),
        UndoPrecheck::NeedsDirtyConfirmation
    );
    assert_eq!(
        validate_undo_preconditions(Some("abc123"), Some("abc123"), true, false),
        UndoPrecheck::Proceed
    );
    assert_eq!(
        validate_undo_preconditions(Some("abc123"), Some("def456"), false, false),
        UndoPrecheck::HeadMovedExternally
    );
    assert_eq!(
        validate_undo_preconditions(Some("abc123"), None, false, false),
        UndoPrecheck::HeadMovedExternally
    );
}

#[test]
fn undo_banner_tracks_lifecycle_and_invalidation() {
    let mut tab = RepoTab::new(1, PathBuf::from("/tmp/undo-banner-repo"));
    assert!(tab.active_undo_banner().is_none());

    let banner_id = tab.push_undo_entry(RepoUndoEntry {
        label: "Reset to commit".to_owned(),
        expected_post_head: Some("deadbeef".to_owned()),
        action: RepoUndoAction::HeadMove {
            prev_head: "11111111".to_owned(),
            next_head: "deadbeef".to_owned(),
            mode: githunk_git_core::ResetMode::Hard,
        },
    });
    assert!(tab.active_undo_banner().is_some());
    assert_eq!(tab.active_undo_banner().unwrap().id, banner_id);
    assert!(
        tab.peek_undo()
            .unwrap()
            .action
            .requires_clean_worktree_check()
    );

    // Wrong banner id does not dismiss.
    assert!(!tab.dismiss_undo_banner(banner_id + 99));
    assert!(tab.active_undo_banner().is_some());

    // Matching banner id dismisses the banner while keeping the undo stack entry.
    assert!(tab.dismiss_undo_banner(banner_id));
    assert!(tab.active_undo_banner().is_none());
    assert!(tab.can_undo());

    // Pushing a new undo entry activates a fresh banner; pop_undo clears it.
    let second_id = tab.push_undo_entry(RepoUndoEntry {
        label: "Delete branch".to_owned(),
        expected_post_head: Some("deadbeef".to_owned()),
        action: RepoUndoAction::DeleteBranch {
            name: "feat/old".to_owned(),
            oid: "22222222".to_owned(),
        },
    });
    assert_ne!(second_id, banner_id);
    assert!(
        !tab.peek_undo()
            .unwrap()
            .action
            .requires_clean_worktree_check()
    );
    assert!(tab.pop_undo().is_some());
    assert!(tab.active_undo_banner().is_none());
}

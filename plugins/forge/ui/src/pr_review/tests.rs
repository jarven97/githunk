use std::rc::Rc;
use std::sync::{Arc, Mutex};

use githunk_diff::{DiffFileStatus, DiffLineRange, DiffSide};
use githunk_plugin_forge_api::{
    CiState, CreateIssueRequest, CreatePrRequest, ForgeAuthMethod, ForgeCapabilities, ForgeError,
    ForgeFuture, ForgeItemState, ForgeProvider, ForgeRepoRef, ForgeUser, IssueDetail, IssueSummary,
    ListIssueQuery, ListPrQuery, PrChangedFile, PrDiffSide, PrReviewComment, PrReviewData,
    PrReviewThread, PullRequestDetail, PullRequestSummary, ReviewDecision, SubmitReviewRequest,
};
use gpui_kit::TestAppContext;

use super::*;

#[test]
fn build_pr_diff_document_maps_statuses_notices_and_viewed_state() {
    let files = vec![
        PrChangedFile {
            path: "src/lib.rs".into(),
            previous_path: None,
            status: "modified".into(),
            additions: 2,
            deletions: 1,
            patch: Some(
                "@@ -1,2 +1,3 @@\n fn a() {}\n-let x = 1;\n+let x = 2;\n+let y = 3;".into(),
            ),
            blob_sha: Some("sha1".into()),
            viewed: false,
        },
        PrChangedFile {
            path: "src/new_name.rs".into(),
            previous_path: Some("src/old_name.rs".into()),
            status: "renamed".into(),
            additions: 0,
            deletions: 0,
            patch: None,
            blob_sha: Some("sha2".into()),
            viewed: true,
        },
        PrChangedFile {
            path: "assets/logo.png".into(),
            previous_path: None,
            status: "added".into(),
            additions: 0,
            deletions: 0,
            patch: None,
            blob_sha: Some("sha3".into()),
            viewed: false,
        },
    ];
    let doc = build_pr_diff_document(&files);
    assert_eq!(doc.files().len(), 3);
    assert_eq!(doc.files()[0].status, DiffFileStatus::Modified);
    assert_eq!(doc.files()[0].added, 2);
    assert_eq!(doc.files()[0].removed, 1);
    assert_eq!(doc.files()[0].hunks.len(), 1);
    assert!(!doc.files()[0].viewed);

    assert_eq!(doc.files()[1].status, DiffFileStatus::Renamed);
    assert_eq!(doc.files()[1].old_path.as_deref(), Some("src/old_name.rs"));
    assert!(doc.files()[1].viewed);
    assert!(doc.files()[1].collapsed);

    assert_eq!(doc.files()[2].status, DiffFileStatus::Added);
    assert!(doc.files()[2].is_binary);
}

#[derive(Default)]
struct RecordedCalls {
    submitted: Vec<SubmitReviewRequest>,
    replies: Vec<(String, String)>,
    resolved: Vec<(String, bool)>,
    viewed: Vec<(String, String, bool)>,
}

struct MockPrReviewProvider {
    calls: Arc<Mutex<RecordedCalls>>,
}

impl ForgeProvider for MockPrReviewProvider {
    fn id(&self) -> &'static str {
        "github"
    }
    fn display_name(&self) -> &'static str {
        "GitHub"
    }
    fn capabilities(&self) -> ForgeCapabilities {
        ForgeCapabilities::default()
    }
    fn auth_method(&self, _host: &str) -> ForgeAuthMethod {
        ForgeAuthMethod::DeviceFlow
    }
    fn match_remote(&self, _url: &str) -> Option<ForgeRepoRef> {
        None
    }
    fn set_token(&self, _host: &str, _token: Option<String>) {}
    fn has_token(&self, _host: &str) -> bool {
        true
    }
    fn list_pull_requests(
        &self,
        _repo: &ForgeRepoRef,
        _query: ListPrQuery,
    ) -> ForgeFuture<Vec<PullRequestSummary>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn get_pull_request(
        &self,
        _repo: &ForgeRepoRef,
        _number: u64,
    ) -> ForgeFuture<PullRequestDetail> {
        Box::pin(async { Err(ForgeError::Unsupported("stub".into())) })
    }
    fn create_pull_request(
        &self,
        _repo: &ForgeRepoRef,
        _request: CreatePrRequest,
    ) -> ForgeFuture<PullRequestSummary> {
        Box::pin(async { Err(ForgeError::Unsupported("stub".into())) })
    }
    fn submit_review(
        &self,
        _repo: &ForgeRepoRef,
        _number: u64,
        request: SubmitReviewRequest,
    ) -> ForgeFuture<()> {
        self.calls.lock().expect("lock").submitted.push(request);
        Box::pin(async { Ok(()) })
    }
    fn get_pull_request_review_data(
        &self,
        _repo: &ForgeRepoRef,
        _number: u64,
    ) -> ForgeFuture<PrReviewData> {
        Box::pin(async {
            Ok(PrReviewData {
                pr_node_id: Some("PR_node_42".into()),
                files: vec![PrChangedFile {
                    path: "src/app.rs".into(),
                    previous_path: None,
                    status: "modified".into(),
                    additions: 2,
                    deletions: 1,
                    patch: Some("@@ -1,2 +1,3 @@\n line1\n-old2\n+new2\n+new3".into()),
                    blob_sha: Some("b1".into()),
                    viewed: false,
                }],
                threads: vec![
                    PrReviewThread {
                        id: "PRRT_1".into(),
                        path: "src/app.rs".into(),
                        side: PrDiffSide::Right,
                        line: Some(2),
                        start_side: None,
                        start_line: None,
                        original_line: Some(2),
                        diff_hunk: "@@ -1,2 +1,3 @@\n-old2\n+new2".into(),
                        is_resolved: false,
                        is_outdated: false,
                        is_collapsed: false,
                        comments: vec![PrReviewComment {
                            id: "501".into(),
                            node_id: Some("PRRC_1".into()),
                            author: ForgeUser {
                                login: "alice".into(),
                                display_name: None,
                                avatar_url: None,
                            },
                            body: "Try:\n```suggestion\nbetter2\n```".into(),
                            created_at: "2026-12-20T00:00:00Z".into(),
                            updated_at: "2026-12-20T00:00:00Z".into(),
                            is_pending: false,
                            commit_id: None,
                            original_commit_id: None,
                            in_reply_to_id: None,
                        }],
                    },
                    PrReviewThread {
                        id: "PRRT_out".into(),
                        path: "src/app.rs".into(),
                        side: PrDiffSide::Right,
                        line: None,
                        start_side: None,
                        start_line: None,
                        original_line: Some(9),
                        diff_hunk: "@@ -9 +9 @@\n-gone".into(),
                        is_resolved: false,
                        is_outdated: true,
                        is_collapsed: false,
                        comments: Vec::new(),
                    },
                    PrReviewThread {
                        id: "PRRT_res".into(),
                        path: "src/app.rs".into(),
                        side: PrDiffSide::Right,
                        line: Some(3),
                        start_side: None,
                        start_line: None,
                        original_line: Some(3),
                        diff_hunk: String::new(),
                        is_resolved: true,
                        is_outdated: false,
                        is_collapsed: true,
                        comments: Vec::new(),
                    },
                ],
                commits: Vec::new(),
            })
        })
    }
    fn reply_to_review_thread(
        &self,
        _repo: &ForgeRepoRef,
        _number: u64,
        root_comment_id: &str,
        body: &str,
    ) -> ForgeFuture<PrReviewComment> {
        self.calls
            .lock()
            .expect("lock")
            .replies
            .push((root_comment_id.to_owned(), body.to_owned()));
        let root_id = root_comment_id.to_owned();
        let body = body.to_owned();
        Box::pin(async move {
            Ok(PrReviewComment {
                id: "502".into(),
                node_id: None,
                author: ForgeUser {
                    login: "me".into(),
                    display_name: None,
                    avatar_url: None,
                },
                body,
                created_at: "2026-12-20T01:00:00Z".into(),
                updated_at: "2026-12-20T01:00:00Z".into(),
                is_pending: false,
                commit_id: None,
                original_commit_id: None,
                in_reply_to_id: Some(root_id),
            })
        })
    }
    fn set_review_thread_resolved(
        &self,
        _repo: &ForgeRepoRef,
        _number: u64,
        thread_id: &str,
        resolved: bool,
    ) -> ForgeFuture<()> {
        self.calls
            .lock()
            .expect("lock")
            .resolved
            .push((thread_id.to_owned(), resolved));
        Box::pin(async { Ok(()) })
    }
    fn set_pull_request_file_viewed(
        &self,
        _repo: &ForgeRepoRef,
        pr_node_id: &str,
        path: &str,
        viewed: bool,
    ) -> ForgeFuture<()> {
        self.calls.lock().expect("lock").viewed.push((
            pr_node_id.to_owned(),
            path.to_owned(),
            viewed,
        ));
        Box::pin(async { Ok(()) })
    }
    fn list_issues(
        &self,
        _repo: &ForgeRepoRef,
        _query: ListIssueQuery,
    ) -> ForgeFuture<Vec<IssueSummary>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn get_issue(&self, _repo: &ForgeRepoRef, _number: u64) -> ForgeFuture<IssueDetail> {
        Box::pin(async { Err(ForgeError::Unsupported("stub".into())) })
    }
    fn create_issue(
        &self,
        _repo: &ForgeRepoRef,
        _request: CreateIssueRequest,
    ) -> ForgeFuture<IssueSummary> {
        Box::pin(async { Err(ForgeError::Unsupported("stub".into())) })
    }
    fn list_pull_request_commits(
        &self,
        _repo: &ForgeRepoRef,
        _number: u64,
    ) -> ForgeFuture<Vec<githunk_plugin_forge_api::PrCommitSummary>> {
        Box::pin(async {
            Ok(vec![githunk_plugin_forge_api::PrCommitSummary {
                sha: "c111111111111111".into(),
                short_sha: "c111111".into(),
                subject: "feat: first pr commit".into(),
                body: None,
                author: ForgeUser {
                    login: "jarven".into(),
                    display_name: None,
                    avatar_url: None,
                },
                authored_at: "2026-12-20T00:00:00Z".into(),
                html_url: None,
            }])
        })
    }
    fn get_commit_changed_files(
        &self,
        _repo: &ForgeRepoRef,
        sha: &str,
    ) -> ForgeFuture<Vec<PrChangedFile>> {
        let sha = sha.to_owned();
        Box::pin(async move {
            Ok(vec![PrChangedFile {
                path: format!("src/{sha}.rs"),
                previous_path: None,
                status: "added".into(),
                additions: 1,
                deletions: 0,
                patch: Some("@@ -0,0 +1 @@\n+fn commit_only() {}".into()),
                blob_sha: None,
                viewed: false,
            }])
        })
    }
}

#[gpui_kit::test]
fn pr_review_workspace_supports_suggestion_batch_review_reply_resolve_and_viewed(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let calls = Arc::new(Mutex::new(RecordedCalls::default()));
    let provider: Rc<dyn ForgeProvider> = Rc::new(MockPrReviewProvider {
        calls: Arc::clone(&calls),
    });
    let repo = ForgeRepoRef {
        provider_id: "github".into(),
        host: "github.com".into(),
        namespace: "jarven97".into(),
        name: "githunk".into(),
    };
    let pr = PullRequestSummary {
        number: 42,
        title: "Add PR review workspace".into(),
        state: ForgeItemState::Open,
        is_draft: false,
        author: ForgeUser {
            login: "jarven".into(),
            display_name: None,
            avatar_url: None,
        },
        source_branch: "feat/pr-review".into(),
        target_branch: "main".into(),
        url: "https://github.com/jarven97/githunk/pull/42".into(),
        labels: Vec::new(),
        ci_state: CiState::Success,
        comments_count: 1,
        created_at: "2026-12-20T00:00:00Z".into(),
        updated_at: "2026-12-20T00:00:00Z".into(),
    };

    let (view, vcx) = cx.add_window_view(|window, cx| {
        PrReviewWorkspaceView::new(
            provider,
            repo,
            pr,
            Some("deadbeef".into()),
            None,
            true,
            Rc::new(|_, _| {}),
            Rc::new(|_, _, _| {}),
            None,
            None,
            window,
            cx,
        )
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));

    // Verify files & threads loaded.
    vcx.read_entity(&view, |ws, _| {
        assert_eq!(ws.files.len(), 1);
        assert_eq!(ws.threads.len(), 3);
        assert_eq!(ws.viewed_progress(), (0, 1));
    });

    // Open multi-line inline composer (L2..=L3), insert suggestion template, and stage pending comment.
    vcx.update(|window, cx| {
        view.update(cx, |ws, cx| {
            let range = DiffLineRange::new("src/app.rs", DiffSide::Modified, 2, 3);
            ws.begin_inline_comment(range, window, cx);
            ws.insert_suggestion_template(window, cx);
            assert!(ws.commit_pending_comment(cx));
        });
    });

    // Reply, resolve, and toggle file viewed.
    vcx.update(|window, cx| {
        view.update(cx, |ws, cx| {
            ws.open_reply_box("PRRT_1".into(), window, cx);
            ws.reply_inputs["PRRT_1"].update(cx, |ta, cx| {
                ta.set_value("Applied in next commit", window, cx);
            });
            ws.submit_reply("PRRT_1".into(), cx);
            ws.toggle_thread_resolved("PRRT_1".into(), cx);
            ws.toggle_file_viewed("src/app.rs".into(), true, cx);
        });
    });
    vcx.run_until_parked();

    // Submit batch review with Request Changes + pending multi-line comment.
    vcx.update(|window, cx| {
        view.update(cx, |ws, cx| {
            ws.set_decision(ReviewDecision::RequestChanges, cx);
            ws.summary_input.update(cx, |ta, cx| {
                ta.set_value("Please review suggested tweak", window, cx);
            });
            ws.submit_batch_review(cx);
        });
    });
    vcx.run_until_parked();

    let recorded = calls.lock().expect("lock");
    assert_eq!(
        recorded.replies,
        vec![("501".into(), "Applied in next commit".into())]
    );
    assert_eq!(recorded.resolved, vec![("PRRT_1".into(), true)]);
    assert_eq!(
        recorded.viewed,
        vec![("PR_node_42".into(), "src/app.rs".into(), true)]
    );
    assert_eq!(recorded.submitted.len(), 1);
    let req = &recorded.submitted[0];
    assert_eq!(req.decision, ReviewDecision::RequestChanges);
    assert_eq!(req.commit_id.as_deref(), Some("deadbeef"));
    assert_eq!(req.inline_comments.len(), 1);
    let c0 = &req.inline_comments[0];
    assert_eq!(c0.path, "src/app.rs");
    assert_eq!(c0.side, Some(PrDiffSide::Right));
    assert_eq!(c0.start_side, Some(PrDiffSide::Right));
    assert_eq!(c0.start_line, Some(2));
    assert_eq!(c0.line, 3);
    assert!(c0.body.contains("```suggestion"));
    assert!(c0.body.contains("new2"));

    // Verify pure-UI file tree switches cleanly between Tree and List, and multi-file toggles.
    vcx.update(|_, cx| {
        view.update(cx, |ws, cx| {
            assert_eq!(ws.file_tree_view, githunk_file_tree::FileTreeView::Tree);
            ws.set_file_tree_view(githunk_file_tree::FileTreeView::List, cx);
            assert_eq!(ws.file_tree_view, githunk_file_tree::FileTreeView::List);
            assert!(!ws.multi_file);
            ws.toggle_multi_file(cx);
            assert!(ws.multi_file);
            ws.toggle_multi_file(cx);
            assert!(!ws.multi_file);
        });
    });

    // Verify shared githunk-diff search opens, matches, highlights, steps, and closes.
    vcx.update(|window, cx| {
        view.update(cx, |ws, cx| {
            assert!(!ws.diff_search.is_any_open());
            ws.open_or_toggle_search(window, cx);
            assert!(ws.diff_search.is_any_open());
            ws.handle_search_input_change(githunk_diff::DiffSide::Modified, "new".to_owned(), cx);
            let (_, spans, _) =
                ws.build_search_layer(gpui_kit::component::ThemeColor::default(), cx);
            assert!(!ws.diff_search.right.matches.is_empty());
            assert!(!spans.is_empty());
            ws.step_search(githunk_diff::DiffSide::Modified, true, cx);
            ws.open_or_toggle_search(window, cx);
            assert!(!ws.diff_search.is_any_open());
        });
    });
}

#[gpui_kit::test]
fn pr_review_inspector_renders_files_switches_tabs_and_filters_comments(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let calls = Arc::new(Mutex::new(RecordedCalls::default()));
    let provider: Rc<dyn ForgeProvider> = Rc::new(MockPrReviewProvider {
        calls: Arc::clone(&calls),
    });
    let repo = ForgeRepoRef {
        provider_id: "github".into(),
        host: "github.com".into(),
        namespace: "acme".into(),
        name: "app".into(),
    };
    let pr = PullRequestSummary {
        number: 42,
        title: "Inspector integration".into(),
        state: ForgeItemState::Open,
        author: ForgeUser {
            login: "alice".into(),
            display_name: None,
            avatar_url: None,
        },
        source_branch: "feat/inspector".into(),
        target_branch: "main".into(),
        is_draft: false,
        url: "https://github.com/acme/app/pull/42".into(),
        created_at: "2026-01-01T00:00:00Z".into(),
        updated_at: "2026-01-01T00:00:00Z".into(),
        comments_count: 1,
        ci_state: CiState::Success,
        labels: Vec::new(),
    };
    let ws_slot = Rc::new(std::cell::RefCell::new(
        None::<gpui_kit::Entity<PrReviewWorkspaceView>>,
    ));
    let ws_ref = Rc::clone(&ws_slot);
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let ws = cx.new(|cx| {
            PrReviewWorkspaceView::new(
                provider,
                repo,
                pr,
                Some("deadbeef".into()),
                None,
                true,
                Rc::new(|_, _| {}),
                Rc::new(|_, _, _| {}),
                None,
                None,
                window,
                cx,
            )
        });
        *ws_ref.borrow_mut() = Some(ws.clone());
        let inspector = cx.new(|cx| PrReviewInspectorView::new(ws, cx));
        gpui_kit::component::Root::new(inspector, window, cx)
    });
    let cx: &mut gpui_kit::VisualTestContext = cx;
    let ws = ws_slot.borrow().clone().expect("workspace");
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("pr-review-inspector").is_some());
    assert!(
        cx.debug_bounds("pr-review-inspector-commits-header")
            .is_some()
    );
    assert!(
        cx.debug_bounds("pr-review-inspector-commits-body")
            .is_some(),
        "PR Commits section should be expanded by default"
    );
    assert!(
        cx.debug_bounds("pr-review-inspector-files-header")
            .is_some()
    );
    assert!(cx.debug_bounds("pr-review-verdict-header").is_some());

    // Selecting a PR commit filters active files & diff to that commit; selecting again restores all PR files.
    cx.update(|_, cx| {
        ws.update(cx, |v, cx| {
            v.select_commit(Some("c111111111111111".into()), cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(
        ws.read_with(cx, |v, _| v
            .active_files()
            .iter()
            .map(|f| f.path.clone())
            .collect::<Vec<_>>()),
        vec!["src/c111111111111111.rs"]
    );
    cx.update(|_, cx| {
        ws.update(cx, |v, cx| {
            v.select_commit(Some("c111111111111111".into()), cx);
        });
    });
    assert_eq!(
        ws.read_with(cx, |v, _| v
            .active_files()
            .iter()
            .map(|f| f.path.clone())
            .collect::<Vec<_>>()),
        vec!["src/app.rs"]
    );

    // Switch to Finish tab, verify composer renders, then submit review from Inspector state.
    cx.update(|window, cx| {
        ws.update(cx, |v, cx| {
            v.set_inspector_comment_filter(PrCommentFilter::Pending, cx);
            v.focus_finish_tab(cx);
            assert!(v.inspector.finish_tab_active);
            assert!(!v.inspector.verdict_collapsed);
            v.set_decision(ReviewDecision::Approve, cx);
        });
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("pr-review-summary-input").is_some());

    cx.update(|_, cx| {
        ws.update(cx, |v, cx| {
            v.submit_batch_review(cx);
        });
    });
    cx.run_until_parked();
    assert!(!ws.read_with(cx, |v, _| v.inspector.finish_tab_active));
    assert_eq!(calls.lock().expect("lock").submitted.len(), 1);
    assert_eq!(
        calls.lock().expect("lock").submitted[0].decision,
        ReviewDecision::Approve
    );
}

#[gpui_kit::test]
fn stale_generation_completions_are_ignored_in_pr_review_workspace(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let calls = Arc::new(Mutex::new(RecordedCalls::default()));
    let provider: Rc<dyn ForgeProvider> = Rc::new(MockPrReviewProvider {
        calls: Arc::clone(&calls),
    });
    let repo = ForgeRepoRef {
        provider_id: "github".into(),
        host: "github.com".into(),
        namespace: "acme".into(),
        name: "app".into(),
    };
    let pr = PullRequestSummary {
        number: 7,
        title: "Stale generation guard".into(),
        state: ForgeItemState::Open,
        author: ForgeUser {
            login: "alice".into(),
            display_name: None,
            avatar_url: None,
        },
        source_branch: "feat/gen".into(),
        target_branch: "main".into(),
        is_draft: false,
        url: "https://github.com/acme/app/pull/7".into(),
        created_at: "2026-01-01T00:00:00Z".into(),
        updated_at: "2026-01-01T00:00:00Z".into(),
        comments_count: 0,
        ci_state: CiState::Success,
        labels: Vec::new(),
    };
    let ws_slot = Rc::new(std::cell::RefCell::new(
        None::<gpui_kit::Entity<PrReviewWorkspaceView>>,
    ));
    let ws_ref = Rc::clone(&ws_slot);
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let ws = cx.new(|cx| {
            PrReviewWorkspaceView::new(
                provider,
                repo,
                pr,
                Some("deadbeef".into()),
                None,
                true,
                Rc::new(|_, _| {}),
                Rc::new(|_, _, _| {}),
                None,
                None,
                window,
                cx,
            )
        });
        *ws_ref.borrow_mut() = Some(ws.clone());
        gpui_kit::component::Root::new(ws, window, cx)
    });
    let ws = ws_slot.borrow().clone().expect("workspace");
    cx.run_until_parked();

    let (before_review_gen, before_commits_gen) =
        ws.read_with(cx, |v, _| (v.review_data_gen, v.commits_gen));
    assert!(before_review_gen >= 1);
    assert!(before_commits_gen >= 1);

    ws.update(cx, |v, cx| {
        v.files.clear();
        v.commits.clear();
        v.load_review_data(cx);
        v.load_pr_commits(cx);
        // Bump generations to simulate a newer in-flight load superseding the previous one.
        v.review_data_gen = v.review_data_gen.wrapping_add(1);
        v.commits_gen = v.commits_gen.wrapping_add(1);
    });
    cx.run_until_parked();

    ws.read_with(cx, |v, _| {
        assert!(
            v.files.is_empty(),
            "stale review_data_gen completion must not overwrite files"
        );
        assert!(
            v.commits.is_empty(),
            "stale commits_gen completion must not overwrite commits"
        );
    });
}

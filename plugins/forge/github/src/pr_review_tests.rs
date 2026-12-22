use std::collections::VecDeque;
use std::sync::Arc;

use githunk_plugin_forge_api::http::{
    ForgeFuture, ForgeHttpRequest, ForgeHttpResponse, ForgeHttpTransport,
};
use githunk_plugin_forge_api::{
    ForgeError, ForgeProvider, InlineReviewComment, PrDiffSide, ReviewDecision, SubmitReviewRequest,
};
use parking_lot::RwLock;

use crate::GitHubForgeProvider;

struct MockTransport {
    responses: RwLock<VecDeque<ForgeHttpResponse>>,
    recorded: RwLock<Vec<ForgeHttpRequest>>,
}

impl MockTransport {
    fn new(responses: Vec<ForgeHttpResponse>) -> Self {
        Self {
            responses: RwLock::new(responses.into()),
            recorded: RwLock::new(Vec::new()),
        }
    }
}

impl ForgeHttpTransport for MockTransport {
    fn send(&self, request: ForgeHttpRequest) -> ForgeFuture<ForgeHttpResponse> {
        self.recorded.write().push(request);
        let resp = self
            .responses
            .write()
            .pop_front()
            .expect("unexpected extra HTTP call");
        Box::pin(async move { Ok(resp) })
    }
}

#[test]
fn fetches_pr_review_data_via_graphql_and_merges_viewed_state() {
    let files_json = r#"[
        {
            "filename": "src/lib.rs",
            "status": "modified",
            "additions": 3,
            "deletions": 1,
            "sha": "blob1",
            "patch": "@@ -1,2 +1,4 @@\n line1\n-old\n+new\n+more\n line2"
        },
        {
            "filename": "src/old.rs",
            "status": "removed",
            "additions": 0,
            "deletions": 2,
            "sha": "blob2"
        }
    ]"#;
    let gql_json = r#"{
        "data": {
            "repository": {
                "pullRequest": {
                    "id": "PR_node_42",
                    "files": {
                        "nodes": [
                            { "path": "src/lib.rs", "viewerViewedState": "VIEWED" },
                            { "path": "src/old.rs", "viewerViewedState": "UNVIEWED" }
                        ]
                    },
                    "reviewThreads": {
                        "nodes": [
                            {
                                "id": "PRRT_1",
                                "isResolved": false,
                                "isOutdated": false,
                                "isCollapsed": false,
                                "path": "src/lib.rs",
                                "line": 3,
                                "originalLine": 3,
                                "startLine": 2,
                                "diffSide": "RIGHT",
                                "startDiffSide": "RIGHT",
                                "comments": {
                                    "nodes": [{
                                        "databaseId": 5001,
                                        "id": "PRRC_1",
                                        "body": "Consider:\n```suggestion\nlet x = 2;\n```",
                                        "createdAt": "2026-12-20T00:00:00Z",
                                        "updatedAt": "2026-12-20T00:00:00Z",
                                        "diffHunk": "@@ -1,2 +1,4 @@\n-old\n+new",
                                        "author": { "login": "alice", "avatarUrl": "https://avatar" },
                                        "commit": { "oid": "headsha" },
                                        "originalCommit": { "oid": "origsha" }
                                    }]
                                }
                            },
                            {
                                "id": "PRRT_2",
                                "isResolved": true,
                                "isOutdated": true,
                                "isCollapsed": true,
                                "path": "src/lib.rs",
                                "line": null,
                                "originalLine": 9,
                                "startLine": null,
                                "diffSide": "LEFT",
                                "startDiffSide": null,
                                "comments": { "nodes": [] }
                            }
                        ]
                    }
                }
            }
        }
    }"#;

    let transport = Arc::new(MockTransport::new(vec![
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: files_json.into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: gql_json.into(),
        },
    ]));
    let provider =
        GitHubForgeProvider::with_transport(Arc::clone(&transport) as Arc<dyn ForgeHttpTransport>);
    provider.set_token("github.com", Some("ghp_tok".into()));
    let repo = provider
        .match_remote("git@github.com:jarven97/githunk.git")
        .unwrap();

    let data = futures::executor::block_on(provider.get_pull_request_review_data(&repo, 42))
        .expect("review data");
    assert_eq!(data.pr_node_id.as_deref(), Some("PR_node_42"));
    assert_eq!(data.files.len(), 2);
    assert!(data.files[0].viewed);
    assert!(!data.files[1].viewed);

    assert_eq!(data.threads.len(), 2);
    let t0 = &data.threads[0];
    assert_eq!(t0.id, "PRRT_1");
    assert_eq!(t0.side, PrDiffSide::Right);
    assert_eq!(t0.display_line_range(), Some((2, 3)));
    assert_eq!(t0.root_comment_id(), Some("5001"));
    assert!(!t0.is_resolved);
    assert!(!t0.is_outdated);
    assert_eq!(t0.comments[0].author.login, "alice");
    assert_eq!(t0.comments[0].node_id.as_deref(), Some("PRRC_1"));

    let t1 = &data.threads[1];
    assert!(t1.is_resolved);
    assert!(t1.is_outdated);
    assert_eq!(t1.side, PrDiffSide::Left);
    assert_eq!(t1.display_line_range(), Some((9, 9)));
}

#[test]
fn unauthenticated_pr_review_data_falls_back_to_rest_comment_grouping() {
    let files_json = r#"[{ "filename": "a.rs", "status": "modified", "additions": 1, "deletions": 0, "patch": "@@ -1 +1,2 @@\n a\n+b" }]"#;
    let comments_json = r#"[
        {
            "id": 100,
            "user": { "login": "alice" },
            "body": "root comment",
            "path": "a.rs",
            "side": "RIGHT",
            "line": 2,
            "diff_hunk": "@@ -1 +1,2 @@"
        },
        {
            "id": 101,
            "user": { "login": "bob" },
            "body": "reply comment",
            "path": "a.rs",
            "in_reply_to_id": 100
        }
    ]"#;
    let transport = Arc::new(MockTransport::new(vec![
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: files_json.into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: comments_json.into(),
        },
    ]));
    let provider = GitHubForgeProvider::with_transport(transport);
    let repo = provider
        .match_remote("git@github.com:jarven97/githunk.git")
        .unwrap();

    let data = futures::executor::block_on(provider.get_pull_request_review_data(&repo, 7))
        .expect("rest fallback");
    assert!(data.pr_node_id.is_none());
    assert_eq!(data.threads.len(), 1);
    assert_eq!(data.threads[0].id, "rest:100");
    assert_eq!(data.threads[0].comments.len(), 2);
    assert_eq!(data.threads[0].comments[1].author.login, "bob");
}

#[test]
fn submit_review_serializes_multiline_side_and_start_line() {
    let transport = Arc::new(MockTransport::new(vec![ForgeHttpResponse {
        status: 200,
        headers: Vec::new(),
        body: "{}".into(),
    }]));
    let provider =
        GitHubForgeProvider::with_transport(Arc::clone(&transport) as Arc<dyn ForgeHttpTransport>);
    let repo = provider
        .match_remote("git@github.com:jarven97/githunk.git")
        .unwrap();

    let req = SubmitReviewRequest {
        decision: ReviewDecision::RequestChanges,
        body: "Please tighten this block".into(),
        commit_id: Some("abc123".into()),
        inline_comments: vec![InlineReviewComment {
            path: "src/main.rs".into(),
            line: 14,
            side: Some(PrDiffSide::Right),
            start_line: Some(10),
            start_side: Some(PrDiffSide::Right),
            body: "Multi-line note".into(),
        }],
    };
    futures::executor::block_on(provider.submit_review(&repo, 9, req)).expect("submit review");

    let recorded = transport.recorded.read();
    let payload: serde_json::Value =
        serde_json::from_str(recorded[0].body.as_deref().unwrap()).unwrap();
    assert_eq!(payload["event"], "REQUEST_CHANGES");
    assert_eq!(payload["commit_id"], "abc123");
    let c0 = &payload["comments"][0];
    assert_eq!(c0["path"], "src/main.rs");
    assert_eq!(c0["line"], 14);
    assert_eq!(c0["side"], "RIGHT");
    assert_eq!(c0["start_line"], 10);
    assert_eq!(c0["start_side"], "RIGHT");
}

#[test]
fn reply_resolve_and_mark_file_viewed_hit_expected_endpoints() {
    let transport = Arc::new(MockTransport::new(vec![
        ForgeHttpResponse {
            status: 201,
            headers: Vec::new(),
            body: r#"{ "id": 777, "user": { "login": "me" }, "body": "Done!" }"#.into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: r#"{ "data": { "resolveReviewThread": { "thread": { "id": "PRRT_1", "isResolved": true } } } }"#.into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: r#"{ "data": { "unresolveReviewThread": { "thread": { "id": "PRRT_1", "isResolved": false } } } }"#.into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: r#"{ "data": { "markFileAsViewed": { "pullRequest": { "id": "PR_42" } } } }"#.into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: r#"{ "data": { "unmarkFileAsViewed": { "pullRequest": { "id": "PR_42" } } } }"#.into(),
        },
    ]));
    let provider =
        GitHubForgeProvider::with_transport(Arc::clone(&transport) as Arc<dyn ForgeHttpTransport>);
    provider.set_token("github.com", Some("ghp_tok".into()));
    let repo = provider
        .match_remote("git@github.com:jarven97/githunk.git")
        .unwrap();

    let reply =
        futures::executor::block_on(provider.reply_to_review_thread(&repo, 42, "5001", "Done!"))
            .expect("reply");
    assert_eq!(reply.id, "777");
    assert_eq!(reply.body, "Done!");

    futures::executor::block_on(provider.set_review_thread_resolved(&repo, 42, "PRRT_1", true))
        .expect("resolve");
    futures::executor::block_on(provider.set_review_thread_resolved(&repo, 42, "PRRT_1", false))
        .expect("unresolve");

    assert!(matches!(
        futures::executor::block_on(provider.set_review_thread_resolved(&repo, 42, "rest:5", true)),
        Err(ForgeError::Unsupported(_))
    ));

    futures::executor::block_on(provider.set_pull_request_file_viewed(
        &repo,
        "PR_42",
        "src/lib.rs",
        true,
    ))
    .expect("mark viewed");
    futures::executor::block_on(provider.set_pull_request_file_viewed(
        &repo,
        "PR_42",
        "src/lib.rs",
        false,
    ))
    .expect("unmark viewed");

    let recorded = transport.recorded.read();
    assert!(recorded[0].url.ends_with("/pulls/42/comments/5001/replies"));
    assert!(
        recorded[1]
            .body
            .as_deref()
            .unwrap()
            .contains("resolveReviewThread")
    );
    assert!(
        recorded[2]
            .body
            .as_deref()
            .unwrap()
            .contains("unresolveReviewThread")
    );
    assert!(
        recorded[3]
            .body
            .as_deref()
            .unwrap()
            .contains("markFileAsViewed")
    );
    assert!(
        recorded[4]
            .body
            .as_deref()
            .unwrap()
            .contains("unmarkFileAsViewed")
    );
}

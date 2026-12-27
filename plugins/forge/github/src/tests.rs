use super::*;
use githunk_plugin_forge_api::AtomicFileAction;
use githunk_plugin_forge_api::http::ForgeHttpRequest;
use parking_lot::RwLock;
use std::collections::VecDeque;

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
fn matches_github_and_enterprise_hosts() {
    let transport = Arc::new(MockTransport::new(vec![]));
    let provider = GitHubForgeProvider::with_transport(transport);
    provider.add_enterprise_host("ghe.example.test");

    let gh = provider
        .match_remote("git@github.com:jarven97/githunk.git")
        .expect("should match github.com");
    assert_eq!(gh.full_name(), "jarven97/githunk");

    let ghe = provider
        .match_remote("git@ghe.example.test:team/repo.git")
        .expect("should match enterprise host");
    assert_eq!(ghe.host, "ghe.example.test");

    assert!(provider.match_remote("git@gitlab.com:a/b.git").is_none());
}

#[test]
fn lists_prs_and_filters_pr_items_from_issues() {
    let pr_json = r#"[{
            "number": 42,
            "title": "Add forge plugin architecture",
            "state": "open",
            "draft": true,
            "user": { "login": "jarven" },
            "head": { "ref": "feat/forge", "sha": "abc123" },
            "base": { "ref": "main", "sha": "def456" },
            "html_url": "pr-42",
            "labels": [{ "name": "enhancement", "color": "0e8a16" }],
            "comments": 3,
            "created_at": "2026-12-20T00:00:00Z",
            "updated_at": "2026-12-20T01:00:00Z"
        }]"#;
    let issues_json = r#"[
            {
                "number": 42,
                "title": "PR returned in issues endpoint",
                "state": "open",
                "user": { "login": "jarven" },
                "html_url": "pr-42",
                "pull_request": { "url": "pr" }
            },
            {
                "number": 7,
                "title": "Support GitLab subgroups",
                "state": "open",
                "user": { "login": "alice" },
                "labels": [{ "name": "feature" }],
                "assignees": [{ "login": "jarven" }],
                "html_url": "issue-7",
                "comments": 1,
                "created_at": "2026-12-19T00:00:00Z",
                "updated_at": "2026-12-20T00:00:00Z"
            }
        ]"#;

    let transport = Arc::new(MockTransport::new(vec![
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: pr_json.into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: issues_json.into(),
        },
    ]));
    let provider =
        GitHubForgeProvider::with_transport(Arc::clone(&transport) as Arc<dyn ForgeHttpTransport>);
    provider.set_token("github.com", Some("ghp_test_token".into()));
    assert!(provider.has_token("github.com"));

    let repo = provider
        .match_remote("git@github.com:jarven97/githunk.git")
        .unwrap();

    let prs =
        futures::executor::block_on(provider.list_pull_requests(&repo, ListPrQuery::default()))
            .expect("list_pull_requests should succeed");
    assert_eq!(prs.len(), 1);
    assert_eq!(prs[0].number, 42);
    assert!(prs[0].is_draft);
    assert_eq!(prs[0].source_branch, "feat/forge");

    let issues =
        futures::executor::block_on(provider.list_issues(&repo, ListIssueQuery::default()))
            .expect("list_issues should succeed");
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].number, 7);
    assert_eq!(issues[0].author.login, "alice");

    let recorded = transport.recorded.read();
    assert!(
        recorded[0]
            .headers
            .iter()
            .any(|(k, v)| k == "Authorization" && v == "Bearer ghp_test_token")
    );
}

#[test]
fn device_flow_start_and_poll_outcomes() {
    let transport = Arc::new(MockTransport::new(vec![
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: r#"{
                    "device_code": "dev_123",
                    "user_code": "WDJB-MJHT",
                    "verification_uri": "github.com/login/device",
                    "expires_in": 900,
                    "interval": 5
                }"#
            .into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: r#"{ "error": "authorization_pending" }"#.into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: r#"{
                    "access_token": "gho_live_token",
                    "token_type": "bearer",
                    "scope": "repo,read:user"
                }"#
            .into(),
        },
    ]));
    let provider = GitHubForgeProvider::with_transport(transport);
    provider.set_oauth_config(Some(ForgeOAuthConfig {
        client_id: "Ov23liTestClient".into(),
        scopes: vec!["repo".into(), "read:user".into()],
    }));
    assert_eq!(
        provider.auth_method("github.com"),
        ForgeAuthMethod::DeviceFlow
    );

    let challenge = futures::executor::block_on(provider.start_device_flow("github.com"))
        .expect("device flow start");
    assert_eq!(challenge.user_code, "WDJB-MJHT");

    let pending = futures::executor::block_on(
        provider.poll_device_flow("github.com", &challenge.device_code),
    )
    .expect("poll pending");
    assert_eq!(pending, DevicePollOutcome::Pending);

    let authorized = futures::executor::block_on(
        provider.poll_device_flow("github.com", &challenge.device_code),
    )
    .expect("poll authorized");
    match authorized {
        DevicePollOutcome::Authorized(tokens) => {
            assert_eq!(tokens.access_token, "gho_live_token");
            assert_eq!(tokens.scope.as_deref(), Some("repo,read:user"));
        }
        other => panic!("expected Authorized, got {other:?}"),
    }
}

#[test]
fn atomic_commit_and_non_fast_forward_conflict() {
    let transport = Arc::new(MockTransport::new(vec![
        // 1. create blob
        ForgeHttpResponse {
            status: 201,
            headers: Vec::new(),
            body: r#"{"sha":"blob_aaa"}"#.into(),
        },
        // 2. create tree
        ForgeHttpResponse {
            status: 201,
            headers: Vec::new(),
            body: r#"{"sha":"tree_bbb"}"#.into(),
        },
        // 3. create commit
        ForgeHttpResponse {
            status: 201,
            headers: Vec::new(),
            body: r#"{"sha":"commit_ccc","html_url":"commit-url"}"#.into(),
        },
        // 4. patch ref succeeds
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: r#"{"ref":"refs/heads/main"}"#.into(),
        },
        // Second attempt: conflict on ref update
        ForgeHttpResponse {
            status: 201,
            headers: Vec::new(),
            body: r#"{"sha":"tree_ddd"}"#.into(),
        },
        ForgeHttpResponse {
            status: 201,
            headers: Vec::new(),
            body: r#"{"sha":"commit_eee"}"#.into(),
        },
        ForgeHttpResponse {
            status: 422,
            headers: Vec::new(),
            body: r#"{"message":"Update is not a fast forward"}"#.into(),
        },
    ]));
    let provider =
        GitHubForgeProvider::with_transport(Arc::clone(&transport) as Arc<dyn ForgeHttpTransport>);
    let repo = provider
        .match_remote("git@github.com:jarven97/githunk.git")
        .unwrap();

    let res = futures::executor::block_on(provider.commit_files_atomic(
        &repo,
        AtomicCommitRequest {
            branch: "main".into(),
            expected_parent_sha: "parent_000".into(),
            message: "feat: atomic edit".into(),
            actions: vec![
                AtomicFileAction::Update {
                    path: "README.md".into(),
                    content: "hello".into(),
                },
                AtomicFileAction::Delete {
                    path: "old.txt".into(),
                },
            ],
        },
    ))
    .expect("atomic commit should succeed");
    assert_eq!(res.commit_sha, "commit_ccc");
    assert_eq!(res.tree_sha.as_deref(), Some("tree_bbb"));

    let err = futures::executor::block_on(provider.commit_files_atomic(
        &repo,
        AtomicCommitRequest {
            branch: "main".into(),
            expected_parent_sha: "stale_parent".into(),
            message: "delete only".into(),
            actions: vec![AtomicFileAction::Delete {
                path: "gone.txt".into(),
            }],
        },
    ))
    .expect_err("422 should map to Conflict");
    assert!(matches!(err, ForgeError::Conflict(_)));
}

#[test]
fn fetches_authenticated_user_emails_and_orgs() {
    let transport = Arc::new(MockTransport::new(vec![
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: r#"{"login":"jarven97","name":"Jarven","email":"me@personal.dev"}"#.into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: r#"[{"email":"work@acme.io"},{"email":"me@personal.dev"}]"#.into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: r#"[{"login":"AcmeCorp"},{"login":"githunk-org"}]"#.into(),
        },
    ]));
    let provider = GitHubForgeProvider::with_transport(transport);
    provider.set_token("github.com", Some("gho_tok".into()));

    let identity = futures::executor::block_on(provider.get_current_user("github.com"))
        .expect("get_current_user");
    assert_eq!(identity.login, "jarven97");
    assert_eq!(identity.display_name.as_deref(), Some("Jarven"));
    assert_eq!(identity.emails, vec!["me@personal.dev", "work@acme.io"]);
    assert_eq!(identity.orgs, vec!["acmecorp", "githunk-org"]);
}

#[test]
fn enterprise_api_base_url_token_clearing_and_nested_namespace_rejection() {
    let transport = Arc::new(MockTransport::new(vec![]));
    let provider = GitHubForgeProvider::with_transport(transport);
    provider.set_oauth_config(None);

    assert!(GitHubForgeProvider::api_base_url("github.com").ends_with("api.github.com"));
    assert!(
        GitHubForgeProvider::api_base_url("ghe.corp.internal")
            .ends_with("ghe.corp.internal/api/v3")
    );
    assert!(matches!(
        provider.auth_method("github.com"),
        ForgeAuthMethod::PatFallback { .. }
    ));

    // GitHub does not support nested subgroups like GitLab.
    assert!(
        provider
            .match_remote("git@github.com:org/team/repo.git")
            .is_none()
    );

    provider.set_token("GitHub.com", Some("  ghp_abc  ".into()));
    assert!(provider.has_token("github.com"));
    provider.set_token("github.com", Some("   ".into()));
    assert!(!provider.has_token("github.com"));
}

#[test]
fn device_flow_handles_slow_down_denied_and_expired_errors() {
    let transport = Arc::new(MockTransport::new(vec![
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: r#"{ "error": "slow_down", "interval": 10 }"#.into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: r#"{ "error": "access_denied" }"#.into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: r#"{ "error": "expired_token" }"#.into(),
        },
    ]));
    let provider = GitHubForgeProvider::with_transport(transport);
    provider.set_oauth_config(Some(ForgeOAuthConfig {
        client_id: "Ov23liTestClient".into(),
        scopes: vec!["repo".into()],
    }));

    assert_eq!(
        futures::executor::block_on(provider.poll_device_flow("github.com", "dev_1")).unwrap(),
        DevicePollOutcome::SlowDown {
            next_interval_secs: 10
        }
    );
    assert_eq!(
        futures::executor::block_on(provider.poll_device_flow("github.com", "dev_1")).unwrap(),
        DevicePollOutcome::Denied
    );
    assert_eq!(
        futures::executor::block_on(provider.poll_device_flow("github.com", "dev_1")).unwrap(),
        DevicePollOutcome::Expired
    );
}

#[test]
fn maps_http_auth_and_rate_limit_errors_cleanly() {
    let transport = Arc::new(MockTransport::new(vec![
        ForgeHttpResponse {
            status: 401,
            headers: Vec::new(),
            body: r#"{"message":"Bad credentials"}"#.into(),
        },
        ForgeHttpResponse {
            status: 403,
            headers: Vec::new(),
            body: r#"{"message":"API rate limit exceeded"}"#.into(),
        },
        ForgeHttpResponse {
            status: 404,
            headers: Vec::new(),
            body: r#"{"message":"Not Found"}"#.into(),
        },
    ]));
    let provider = GitHubForgeProvider::with_transport(transport);
    let repo = provider
        .match_remote("git@github.com:jarven97/githunk.git")
        .unwrap();

    assert!(matches!(
        futures::executor::block_on(provider.list_pull_requests(&repo, ListPrQuery::default())),
        Err(ForgeError::Unauthenticated(_))
    ));
    assert!(matches!(
        futures::executor::block_on(provider.list_pull_requests(&repo, ListPrQuery::default())),
        Err(ForgeError::RateLimited(_))
    ));
    assert!(matches!(
        futures::executor::block_on(provider.list_pull_requests(&repo, ListPrQuery::default())),
        Err(ForgeError::NotFound(_))
    ));
}

#[test]
fn list_all_commits_returns_unsupported_anonymously_and_paginates_via_graphql_when_authenticated() {
    let transport = Arc::new(MockTransport::new(vec![
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: r#"{
                "data": {
                    "repository": {
                        "refs": {
                            "nodes": [
                                {
                                    "name": "main",
                                    "target": {
                                        "history": {
                                            "pageInfo": { "hasNextPage": true, "endCursor": "cur-main-1" },
                                            "nodes": [
                                                {
                                                    "oid": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                                                    "message": "main head",
                                                    "authoredDate": "2026-12-20T10:00:00Z",
                                                    "author": { "name": "Alice", "email": "a@example.com" },
                                                    "parents": { "nodes": [{ "oid": "cccccccccccccccccccccccccccccccccccccccc" }] }
                                                }
                                            ]
                                        }
                                    }
                                },
                                {
                                    "name": "feat",
                                    "target": {
                                        "history": {
                                            "pageInfo": { "hasNextPage": false, "endCursor": null },
                                            "nodes": [
                                                {
                                                    "oid": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                                                    "message": "feat commit",
                                                    "authoredDate": "2026-12-20T09:00:00Z",
                                                    "author": { "name": "Bob", "email": "b@example.com" },
                                                    "parents": { "nodes": [{ "oid": "cccccccccccccccccccccccccccccccccccccccc" }] }
                                                }
                                            ]
                                        }
                                    }
                                }
                            ]
                        }
                    }
                }
            }"#.into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: r#"{
                "data": {
                    "repository": {
                        "r0": {
                            "name": "main",
                            "target": {
                                "history": {
                                    "pageInfo": { "hasNextPage": false, "endCursor": null },
                                    "nodes": [
                                        {
                                            "oid": "cccccccccccccccccccccccccccccccccccccccc",
                                            "message": "base commit",
                                            "authoredDate": "2026-12-19T08:00:00Z",
                                            "author": { "name": "Alice", "email": "a@example.com" },
                                            "parents": { "nodes": [] }
                                        }
                                    ]
                                }
                            }
                        }
                    }
                }
            }"#.into(),
        },
    ]));
    let provider =
        GitHubForgeProvider::with_transport(Arc::clone(&transport) as Arc<dyn ForgeHttpTransport>);
    let repo = provider
        .match_remote("git@github.com:jarven97/githunk.git")
        .unwrap();

    // Without token: must return Unsupported without sending any HTTP request.
    assert!(matches!(
        futures::executor::block_on(provider.list_all_commits(&repo, None, 100)),
        Err(ForgeError::Unsupported(_))
    ));
    assert!(transport.recorded.read().is_empty());

    // With token: uses GraphQL v4 endpoint and alias pagination.
    provider.set_token("github.com", Some("ghp_test_token".into()));
    let page1 =
        futures::executor::block_on(provider.list_all_commits(&repo, None, 100)).expect("page 1");
    assert_eq!(page1.commits.len(), 2);
    assert!(page1.next_cursor.is_some());

    let page2 = futures::executor::block_on(provider.list_all_commits(
        &repo,
        page1.next_cursor.as_deref(),
        100,
    ))
    .expect("page 2");
    assert_eq!(page2.commits.len(), 1);
    assert_eq!(page2.commits[0].message, "base commit");
    assert!(page2.next_cursor.is_none());

    let requests = transport.recorded.read();
    assert_eq!(requests.len(), 2);
    assert!(requests[0].url.ends_with("/graphql"));
    assert!(requests[1].url.ends_with("/graphql"));
    assert!(requests[1].body.as_deref().unwrap().contains("cur-main-1"));
}

#[test]
fn creates_comments_and_lists_mentionable_users() {
    let comment_json = r#"{
        "id": 99,
        "user": { "login": "alice", "name": "Alice" },
        "body": "LGTM @bob #12",
        "created_at": "2026-12-25T10:00:00Z"
    }"#;
    let users_json = r#"[
        { "login": "alice", "name": "Alice Wang", "avatar_url": "https://a/1" },
        { "login": "bob" }
    ]"#;
    let transport = Arc::new(MockTransport::new(vec![
        ForgeHttpResponse {
            status: 201,
            headers: Vec::new(),
            body: comment_json.into(),
        },
        ForgeHttpResponse {
            status: 201,
            headers: Vec::new(),
            body: comment_json.into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: users_json.into(),
        },
    ]));
    let provider =
        GitHubForgeProvider::with_transport(Arc::clone(&transport) as Arc<dyn ForgeHttpTransport>);
    let repo = provider
        .match_remote("git@github.com:jarven97/githunk.git")
        .unwrap();

    let pr_comment = futures::executor::block_on(provider.create_pull_request_comment(
        &repo,
        42,
        "LGTM @bob #12",
    ))
    .expect("pr comment");
    assert_eq!(pr_comment.id, "99");
    assert_eq!(pr_comment.author.login, "alice");
    assert_eq!(pr_comment.author.display_name.as_deref(), Some("Alice"));

    let issue_comment =
        futures::executor::block_on(provider.create_issue_comment(&repo, 7, "LGTM @bob #12"))
            .expect("issue comment");
    assert_eq!(issue_comment.body, "LGTM @bob #12");

    let users =
        futures::executor::block_on(provider.list_mentionable_users(&repo)).expect("assignees");
    assert_eq!(users.len(), 2);
    assert_eq!(users[0].login, "alice");
    assert_eq!(users[0].display_name.as_deref(), Some("Alice Wang"));
    assert_eq!(users[1].login, "bob");

    let reqs = transport.recorded.read();
    assert_eq!(reqs.len(), 3);
    assert!(
        reqs[0]
            .url
            .ends_with("/repos/jarven97/githunk/issues/42/comments")
    );
    assert!(
        reqs[1]
            .url
            .ends_with("/repos/jarven97/githunk/issues/7/comments")
    );
    assert!(
        reqs[2]
            .url
            .ends_with("/repos/jarven97/githunk/assignees?per_page=100")
    );
}

#[test]
fn pr_commits_commit_files_and_recent_authors() {
    let commits_json = r#"[
        {
            "sha": "abcdef1234567890",
            "commit": {
                "message": "feat: add avatar\n\nDetailed body",
                "author": { "name": "Alice", "date": "2026-12-20T00:00:00Z" }
            },
            "author": { "login": "alice", "avatar_url": "https://avatars.example/alice.png" },
            "html_url": "https://github.com/jarven97/githunk/commit/abcdef1234567890"
        }
    ]"#;
    let commit_detail_json = r#"{
        "files": [
            {
                "filename": "src/lib.rs",
                "status": "modified",
                "additions": 3,
                "deletions": 1,
                "patch": "@@ -1 +1,3 @@\n-old\n+new\n+more\n+end"
            }
        ]
    }"#;
    let recent_authors_json = r#"[
        {
            "sha": "1111111111111111",
            "commit": { "author": { "email": "alice@example.com" } },
            "author": { "login": "alice", "avatar_url": "https://avatars.example/alice.png" }
        },
        {
            "sha": "2222222222222222",
            "commit": { "author": { "email": "unlinked@example.com" } },
            "author": null
        }
    ]"#;
    let transport = Arc::new(MockTransport::new(vec![
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: commits_json.into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: commit_detail_json.into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: recent_authors_json.into(),
        },
    ]));
    let provider =
        GitHubForgeProvider::with_transport(Arc::clone(&transport) as Arc<dyn ForgeHttpTransport>);
    let repo = provider
        .match_remote("git@github.com:jarven97/githunk.git")
        .unwrap();

    let commits = futures::executor::block_on(provider.list_pull_request_commits(&repo, 42))
        .expect("pr commits");
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].short_sha, "abcdef1");
    assert_eq!(commits[0].subject, "feat: add avatar");
    assert_eq!(commits[0].body.as_deref(), Some("Detailed body"));
    assert_eq!(commits[0].author.login, "alice");

    let files =
        futures::executor::block_on(provider.get_commit_changed_files(&repo, "abcdef1234567890"))
            .expect("commit files");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "src/lib.rs");
    assert_eq!(files[0].additions, 3);
    assert_eq!(files[0].deletions, 1);

    let hints = futures::executor::block_on(provider.list_recent_commit_authors(&repo))
        .expect("recent commit authors");
    assert_eq!(hints.len(), 1);
    assert_eq!(hints[0].sha, "1111111111111111");
    assert_eq!(hints[0].email, "alice@example.com");
    assert_eq!(hints[0].user.login, "alice");

    let reqs = transport.recorded.read();
    assert!(
        reqs[0]
            .url
            .ends_with("/repos/jarven97/githunk/pulls/42/commits?per_page=100")
    );
    assert!(
        reqs[1]
            .url
            .ends_with("/repos/jarven97/githunk/commits/abcdef1234567890")
    );
    assert!(
        reqs[2]
            .url
            .ends_with("/repos/jarven97/githunk/commits?per_page=100")
    );
}

#[test]
fn device_flow_token_converts_expires_in_ttl_to_epoch_timestamp() {
    let transport = Arc::new(MockTransport::new(vec![ForgeHttpResponse {
        status: 200,
        headers: Vec::new(),
        body: r#"{"access_token":"gho_test","token_type":"bearer","expires_in":3600}"#.into(),
    }]));
    let provider = GitHubForgeProvider::with_transport(transport);
    provider.set_oauth_config(Some(ForgeOAuthConfig {
        client_id: "Ov23liTestClient".into(),
        scopes: vec!["repo".into()],
    }));
    let now = githunk_plugin_forge_api::current_unix_timestamp();
    let DevicePollOutcome::Authorized(token) =
        futures::executor::block_on(provider.poll_device_flow("github.com", "dev_ttl")).unwrap()
    else {
        panic!("expected Authorized");
    };
    assert!(!token.is_expired(now));
    assert!(token.expires_at_unix.unwrap() >= now + 3599);
}

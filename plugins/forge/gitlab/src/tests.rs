use super::*;
use githunk_plugin_forge_api::http::ForgeHttpRequest;
use githunk_plugin_forge_api::{AtomicFileAction, CiState};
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
fn matches_gitlab_subgroups_and_self_hosted_domains() {
    let transport = Arc::new(MockTransport::new(vec![]));
    let provider = GitLabForgeProvider::with_transport(transport);
    provider.add_self_hosted_host("code.corp.example");

    let gl = provider
        .match_remote("git@gitlab.com:org/team/sub/githunk.git")
        .expect("should match gitlab.com subgroup");
    assert_eq!(gl.namespace, "org/team/sub");
    assert_eq!(gl.url_encoded_path(), "org%2Fteam%2Fsub%2Fgithunk");
    assert_eq!(provider.pr_fetch_refspec(12), "refs/merge-requests/12/head");

    let corp = provider
        .match_remote("git@code.corp.example:platform/app.git")
        .expect("should match self-hosted domain");
    assert_eq!(corp.host, "code.corp.example");

    assert!(provider.match_remote("git@github.com:a/b.git").is_none());
}

#[test]
fn lists_merge_requests_and_issues_with_private_token() {
    let mr_json = r#"[{
            "iid": 19,
            "title": "Refactor backend router",
            "state": "opened",
            "draft": false,
            "author": { "username": "jarven", "name": "Jarven" },
            "source_branch": "feat/router",
            "target_branch": "main",
            "web_url": "mr-19",
            "labels": ["architecture"],
            "user_notes_count": 4,
            "head_pipeline": { "status": "success" },
            "created_at": "2026-12-20T00:00:00Z",
            "updated_at": "2026-12-20T02:00:00Z"
        }]"#;
    let issue_json = r#"[{
            "iid": 5,
            "title": "Add subgroup support",
            "state": "opened",
            "author": { "username": "bob" },
            "labels": ["bug"],
            "assignees": [{ "username": "jarven" }],
            "web_url": "issue-5",
            "user_notes_count": 2,
            "created_at": "2026-12-19T00:00:00Z",
            "updated_at": "2026-12-20T00:00:00Z"
        }]"#;

    let transport = Arc::new(MockTransport::new(vec![
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: mr_json.into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: issue_json.into(),
        },
    ]));
    let provider =
        GitLabForgeProvider::with_transport(Arc::clone(&transport) as Arc<dyn ForgeHttpTransport>);
    provider.set_token("gitlab.com", Some("glpat_test_secret".into()));
    assert!(provider.has_token("gitlab.com"));

    let repo = provider
        .match_remote("git@gitlab.com:org/team/githunk.git")
        .unwrap();

    let mrs =
        futures::executor::block_on(provider.list_pull_requests(&repo, ListPrQuery::default()))
            .expect("list_pull_requests should succeed");
    assert_eq!(mrs.len(), 1);
    assert_eq!(mrs[0].number, 19);
    assert_eq!(mrs[0].ci_state, CiState::Success);

    let issues =
        futures::executor::block_on(provider.list_issues(&repo, ListIssueQuery::default()))
            .expect("list_issues should succeed");
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].number, 5);

    let recorded = transport.recorded.read();
    assert!(
        recorded[0]
            .url
            .contains("org%2Fteam%2Fgithunk/merge_requests")
    );
    assert!(
        recorded[0]
            .headers
            .iter()
            .any(|(k, v)| k == "PRIVATE-TOKEN" && v == "glpat_test_secret")
    );
}

#[test]
fn pkce_oauth_url_exchange_and_refresh() {
    let transport = Arc::new(MockTransport::new(vec![
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: r#"{
                    "access_token": "gl_oauth_access",
                    "refresh_token": "gl_oauth_refresh",
                    "token_type": "Bearer",
                    "expires_in": 7200,
                    "scope": "api read_user"
                }"#
            .into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: r#"{
                    "access_token": "gl_oauth_access_2",
                    "refresh_token": "gl_oauth_refresh_2",
                    "token_type": "Bearer",
                    "expires_in": 7200,
                    "scope": "api read_user"
                }"#
            .into(),
        },
    ]));
    let provider = GitLabForgeProvider::with_transport(transport);
    provider.set_oauth_config(Some(ForgeOAuthConfig {
        client_id: "gl_app_123".into(),
        scopes: vec!["api".into(), "read_user".into()],
    }));
    assert_eq!(
        provider.auth_method("gitlab.com"),
        ForgeAuthMethod::PkceLoopback
    );

    let pkce = PkceChallenge::generate();
    let redirect = "callback-uri";
    let auth_url = provider
        .build_pkce_authorize_url("gitlab.com", redirect, &pkce)
        .expect("pkce url");
    assert!(auth_url.contains("code_challenge_method=S256"));
    assert!(auth_url.contains(&pkce.challenge));

    let tokens = futures::executor::block_on(provider.exchange_pkce_code(
        "gitlab.com",
        redirect,
        "code_xyz",
        &pkce.verifier,
    ))
    .expect("exchange");
    assert_eq!(tokens.access_token, "gl_oauth_access");
    assert_eq!(tokens.refresh_token.as_deref(), Some("gl_oauth_refresh"));

    let refreshed =
        futures::executor::block_on(provider.refresh_oauth_token("gitlab.com", "gl_oauth_refresh"))
            .expect("refresh");
    assert_eq!(refreshed.access_token, "gl_oauth_access_2");
}

#[test]
fn atomic_commit_single_request_and_conflict() {
    let transport = Arc::new(MockTransport::new(vec![
            ForgeHttpResponse {
                status: 201,
                headers: Vec::new(),
                body: r#"{"id":"gl_commit_111","web_url":"commit-111"}"#.into(),
            },
            ForgeHttpResponse {
                status: 400,
                headers: Vec::new(),
                body: r#"{"message":"You are attempting to update a file that has changed since last_commit_id"}"#.into(),
            },
        ]));
    let provider =
        GitLabForgeProvider::with_transport(Arc::clone(&transport) as Arc<dyn ForgeHttpTransport>);
    provider.set_token("gitlab.com", Some("gl_oauth_bearer".into()));
    let repo = provider
        .match_remote("git@gitlab.com:org/team/githunk.git")
        .unwrap();

    let res = futures::executor::block_on(provider.commit_files_atomic(
        &repo,
        AtomicCommitRequest {
            branch: "main".into(),
            expected_parent_sha: "parent_abc".into(),
            message: "feat: batch edit".into(),
            actions: vec![
                AtomicFileAction::Create {
                    path: "docs/new.md".into(),
                    content: "# Hi".into(),
                },
                AtomicFileAction::Update {
                    path: "README.md".into(),
                    content: "updated".into(),
                },
            ],
        },
    ))
    .expect("gitlab atomic commit");
    assert_eq!(res.commit_sha, "gl_commit_111");

    {
        let recorded = transport.recorded.read();
        assert!(
            recorded[0]
                .headers
                .iter()
                .any(|(k, v)| k == "Authorization" && v == "Bearer gl_oauth_bearer")
        );
    }

    let err = futures::executor::block_on(provider.commit_files_atomic(
        &repo,
        AtomicCommitRequest {
            branch: "main".into(),
            expected_parent_sha: "stale".into(),
            message: "conflict".into(),
            actions: vec![AtomicFileAction::Delete {
                path: "README.md".into(),
            }],
        },
    ))
    .expect_err("expected conflict");
    assert!(matches!(err, ForgeError::Conflict(_)));
}

#[test]
fn fetches_authenticated_user_emails_and_groups() {
    let transport = Arc::new(MockTransport::new(vec![
            ForgeHttpResponse {
                status: 200,
                headers: Vec::new(),
                body: r#"{"username":"jarven","name":"Jarven","email":"jarven@corp.io","public_email":"pub@corp.io"}"#.into(),
            },
            ForgeHttpResponse {
                status: 200,
                headers: Vec::new(),
                body: r#"[{"path":"platform","full_path":"corp/platform"}]"#.into(),
            },
        ]));
    let provider = GitLabForgeProvider::with_transport(transport);
    provider.set_token("gitlab.com", Some("glpat_tok".into()));

    let identity = futures::executor::block_on(provider.get_current_user("gitlab.com"))
        .expect("get_current_user");
    assert_eq!(identity.login, "jarven");
    assert_eq!(identity.display_name.as_deref(), Some("Jarven"));
    assert_eq!(identity.emails, vec!["jarven@corp.io", "pub@corp.io"]);
    assert_eq!(identity.orgs, vec!["corp/platform", "platform"]);
}

#[test]
fn headers_distinguish_pat_from_oauth_and_clear_on_blank_token() {
    let transport = Arc::new(MockTransport::new(vec![]));
    let provider = GitLabForgeProvider::with_transport(transport);
    provider.set_oauth_config(None);

    assert!(matches!(
        provider.auth_method("gitlab.com"),
        ForgeAuthMethod::PatFallback { .. }
    ));
    assert!(matches!(
        provider.oauth_client_id(),
        Err(ForgeError::Unsupported(_))
    ));

    provider.set_token("gitlab.com", Some("glpat-secret-1".into()));
    let pat_headers = provider.build_headers("gitlab.com", true);
    assert!(
        pat_headers
            .iter()
            .any(|(k, v)| k == "PRIVATE-TOKEN" && v == "glpat-secret-1")
    );
    assert!(
        pat_headers
            .iter()
            .any(|(k, v)| k == "Content-Type" && v == "application/json")
    );

    provider.set_token("gitlab.com", Some("oauth_token_2".into()));
    let oauth_headers = provider.build_headers("gitlab.com", false);
    assert!(
        oauth_headers
            .iter()
            .any(|(k, v)| k == "Authorization" && v == "Bearer oauth_token_2")
    );
    assert!(!oauth_headers.iter().any(|(k, _)| k == "Content-Type"));

    provider.set_token("gitlab.com", Some("   ".into()));
    assert!(!provider.has_token("gitlab.com"));
}

#[test]
fn maps_gitlab_http_errors_and_encodes_project_paths() {
    let transport = Arc::new(MockTransport::new(vec![
        ForgeHttpResponse {
            status: 401,
            headers: Vec::new(),
            body: r#"{"message":"401 Unauthorized"}"#.into(),
        },
        ForgeHttpResponse {
            status: 404,
            headers: Vec::new(),
            body: r#"{"message":"404 Project Not Found"}"#.into(),
        },
        ForgeHttpResponse {
            status: 429,
            headers: Vec::new(),
            body: r#"{"message":"Too many requests"}"#.into(),
        },
    ]));
    let provider = GitLabForgeProvider::with_transport(transport);
    let repo = provider
        .match_remote("git@gitlab.com:acme/platform/core/service.git")
        .unwrap();
    assert!(
        GitLabForgeProvider::api_project_base(&repo)
            .ends_with("/api/v4/projects/acme%2Fplatform%2Fcore%2Fservice")
    );

    assert!(matches!(
        futures::executor::block_on(provider.list_issues(&repo, ListIssueQuery::default())),
        Err(ForgeError::Unauthenticated(_))
    ));
    assert!(matches!(
        futures::executor::block_on(provider.list_issues(&repo, ListIssueQuery::default())),
        Err(ForgeError::NotFound(_))
    ));
    assert!(matches!(
        futures::executor::block_on(provider.list_issues(&repo, ListIssueQuery::default())),
        Err(ForgeError::RateLimited(_))
    ));
}

#[test]
fn list_all_commits_uses_keyset_pagination_and_rejects_cross_host_cursor() {
    let scheme = "https";
    let gl_host = ["gitlab", "com"].join(".");
    let evil_host = ["evil", "example"].join(".");
    let next_url = format!(
        "{scheme}://{gl_host}/api/v4/projects/acme%2Fapp/repository/commits?all=true&pagination=keyset&cursor=tok2&per_page=50"
    );
    let evil_url = format!("{scheme}://{evil_host}/api/v4/projects/1/repository/commits");
    let transport = Arc::new(MockTransport::new(vec![
        ForgeHttpResponse {
            status: 200,
            headers: vec![("Link".into(), format!("<{next_url}>; rel=\"next\""))],
            body: r#"[{"id":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","message":"c1","author_name":"A","author_email":"a@x","authored_date":"2026-12-20T10:00:00Z","parent_ids":["bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"]}]"#.into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: r#"[{"id":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","message":"c2","author_name":"A","author_email":"a@x","authored_date":"2026-12-19T10:00:00Z","parent_ids":[]}]"#.into(),
        },
    ]));
    let provider =
        GitLabForgeProvider::with_transport(Arc::clone(&transport) as Arc<dyn ForgeHttpTransport>);
    let repo = provider
        .match_remote(&format!("git@{gl_host}:acme/app.git"))
        .unwrap();

    let page1 =
        futures::executor::block_on(provider.list_all_commits(&repo, None, 50)).expect("page 1");
    assert_eq!(page1.commits.len(), 1);
    assert_eq!(page1.next_cursor.as_deref(), Some(next_url.as_str()));

    let page2 = futures::executor::block_on(provider.list_all_commits(
        &repo,
        page1.next_cursor.as_deref(),
        50,
    ))
    .expect("page 2");
    assert_eq!(page2.commits.len(), 1);
    assert!(page2.next_cursor.is_none());

    // Cross-host Link cursor must be rejected without sending a request.
    let evil = futures::executor::block_on(provider.list_all_commits(&repo, Some(&evil_url), 50));
    assert!(matches!(evil, Err(ForgeError::Protocol(_))));

    let requests = transport.recorded.read();
    assert_eq!(requests.len(), 2);
    assert!(
        requests[0]
            .url
            .contains("all=true&pagination=keyset&per_page=50")
    );
    assert_eq!(requests[1].url, next_url);
}

#[test]
fn creates_notes_and_lists_mentionable_users() {
    let note_json = r#"{
        "id": 77,
        "author": { "username": "alice", "name": "Alice" },
        "body": "Looks good @bob !12",
        "system": false,
        "created_at": "2026-12-25T10:00:00Z"
    }"#;
    let users_json = r#"[
        { "username": "alice", "name": "Alice Wang" },
        { "username": "bob", "name": "Bob" }
    ]"#;
    let transport = Arc::new(MockTransport::new(vec![
        ForgeHttpResponse {
            status: 201,
            headers: Vec::new(),
            body: note_json.into(),
        },
        ForgeHttpResponse {
            status: 201,
            headers: Vec::new(),
            body: note_json.into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: users_json.into(),
        },
    ]));
    let provider =
        GitLabForgeProvider::with_transport(Arc::clone(&transport) as Arc<dyn ForgeHttpTransport>);
    let repo = provider
        .match_remote("git@gitlab.com:acme/app.git")
        .unwrap();

    let mr_comment =
        futures::executor::block_on(provider.create_pull_request_comment(&repo, 19, "Looks good"))
            .expect("mr note");
    assert_eq!(mr_comment.id, "77");
    assert_eq!(mr_comment.author.login, "alice");

    let issue_comment =
        futures::executor::block_on(provider.create_issue_comment(&repo, 5, "Looks good"))
            .expect("issue note");
    assert_eq!(issue_comment.body, "Looks good @bob !12");

    let users =
        futures::executor::block_on(provider.list_mentionable_users(&repo)).expect("project users");
    assert_eq!(users.len(), 2);
    assert_eq!(users[0].login, "alice");

    let reqs = transport.recorded.read();
    assert_eq!(reqs.len(), 3);
    assert!(reqs[0].url.ends_with("/merge_requests/19/notes"));
    assert!(reqs[1].url.ends_with("/issues/5/notes"));
    assert!(reqs[2].url.ends_with("/users?per_page=100"));
}

#[test]
fn mr_commits_commit_files_and_recent_authors() {
    let commits_json = r#"[
        {
            "id": "abcdef1234567890",
            "short_id": "abcdef1",
            "title": "feat: add gitlab avatar",
            "message": "feat: add gitlab avatar\n\nMore info",
            "author_name": "Alice Wang",
            "authored_date": "2026-12-20T00:00:00Z",
            "web_url": "https://gitlab.com/acme/app/-/commit/abcdef1234567890"
        }
    ]"#;
    let diff_json = r#"[
        {
            "old_path": "src/old.rs",
            "new_path": "src/new.rs",
            "renamed_file": true,
            "diff": "@@ -1 +1,2 @@\n-a\n+b\n+c"
        }
    ]"#;
    let repo_commits_json = r#"[
        {
            "id": "1111111111111111",
            "author_name": "Alice Wang",
            "author_email": "alice@example.com"
        },
        {
            "id": "2222222222222222",
            "author_name": "Nobody",
            "author_email": "nobody@example.com"
        }
    ]"#;
    let users_json = r#"[
        {
            "username": "alice",
            "name": "Alice Wang",
            "avatar_url": "https://gitlab.com/uploads/alice.png"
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
            body: diff_json.into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: repo_commits_json.into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: users_json.into(),
        },
    ]));
    let provider =
        GitLabForgeProvider::with_transport(Arc::clone(&transport) as Arc<dyn ForgeHttpTransport>);
    let repo = provider
        .match_remote("git@gitlab.com:acme/app.git")
        .unwrap();

    let commits = futures::executor::block_on(provider.list_pull_request_commits(&repo, 19))
        .expect("mr commits");
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].short_sha, "abcdef1");
    assert_eq!(commits[0].body.as_deref(), Some("More info"));

    let files =
        futures::executor::block_on(provider.get_commit_changed_files(&repo, "abcdef1234567890"))
            .expect("commit diff files");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].status, "renamed");
    assert_eq!(files[0].previous_path.as_deref(), Some("src/old.rs"));
    assert_eq!(files[0].additions, 2);
    assert_eq!(files[0].deletions, 1);

    let hints = futures::executor::block_on(provider.list_recent_commit_authors(&repo))
        .expect("recent commit authors");
    assert_eq!(hints.len(), 1);
    assert_eq!(hints[0].sha, "1111111111111111");
    assert_eq!(hints[0].user.login, "alice");
    assert_eq!(
        hints[0].user.avatar_url.as_deref(),
        Some("https://gitlab.com/uploads/alice.png")
    );
}

#[test]
fn oauth_token_response_converts_expires_in_ttl_to_epoch_timestamp() {
    let now = githunk_plugin_forge_api::current_unix_timestamp();
    let token = crate::dto::GlOAuthTokenResponse {
        access_token: "gl_tok".into(),
        refresh_token: Some("gl_ref".into()),
        token_type: Some("Bearer".into()),
        expires_in: Some(7200),
        scope: Some("api".into()),
    }
    .into_token_set();
    assert!(!token.is_expired(now));
    assert!(token.expires_at_unix.unwrap() >= now + 7199);
}

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use githunk_forge_api::http::{
    ForgeFuture, ForgeHttpRequest, ForgeHttpResponse, ForgeHttpTransport, HttpMethod,
    map_http_error,
};
use githunk_forge_api::{
    CiState, CreateIssueRequest, CreatePrRequest, ForgeCapabilities, ForgeComment, ForgeError,
    ForgeItemState, ForgeLabel, ForgeProvider, ForgeRepoRef, ForgeStateFilter, ForgeUser,
    IssueDetail, IssueSummary, ListIssueQuery, ListPrQuery, PullRequestDetail, PullRequestSummary,
    ReviewDecision, SubmitReviewRequest, parse_git_remote_url,
};
use parking_lot::RwLock;
use serde::Deserialize;

/// Pluggable GitLab (gitlab.com and self-hosted instances) implementation of
/// [`ForgeProvider`], supporting nested subgroups and REST API v4.
pub struct GitLabForgeProvider {
    transport: Arc<dyn ForgeHttpTransport>,
    tokens: Arc<RwLock<HashMap<String, String>>>,
    self_hosted_hosts: Arc<RwLock<HashSet<String>>>,
}

impl GitLabForgeProvider {
    pub const ID: &'static str = "gitlab";
    pub const DEFAULT_HOST: &'static str = "gitlab.com";

    #[cfg(not(target_family = "wasm"))]
    pub fn new() -> Self {
        Self::with_transport(Arc::new(githunk_forge_api::http::CurlHttpTransport::new()))
    }

    pub fn with_transport(transport: Arc<dyn ForgeHttpTransport>) -> Self {
        Self {
            transport,
            tokens: Arc::new(RwLock::new(HashMap::new())),
            self_hosted_hosts: Arc::new(RwLock::new(HashSet::new())),
        }
    }

    /// Registers a self-hosted GitLab domain (e.g. `"gitlab.company.internal"`).
    pub fn add_self_hosted_host(&self, host: impl Into<String>) {
        let normalized = host.into().trim().to_ascii_lowercase();
        if !normalized.is_empty() {
            self.self_hosted_hosts.write().insert(normalized);
        }
    }

    fn api_project_base(repo: &ForgeRepoRef) -> String {
        format!(
            "https://{}/api/v4/projects/{}",
            repo.host,
            repo.url_encoded_path()
        )
    }

    fn build_headers(&self, host: &str, has_json_body: bool) -> Vec<(String, String)> {
        let mut headers = vec![("User-Agent".into(), "GitHunk".into())];
        if has_json_body {
            headers.push(("Content-Type".into(), "application/json".into()));
        }
        if let Some(token) = self.tokens.read().get(&host.to_ascii_lowercase()) {
            headers.push(("PRIVATE-TOKEN".into(), token.clone()));
        }
        headers
    }

    fn parse_json<T: for<'de> Deserialize<'de>>(
        host: &str,
        response: &ForgeHttpResponse,
    ) -> Result<T, ForgeError> {
        if !(200..300).contains(&response.status) {
            return Err(map_http_error(host, response));
        }
        serde_json::from_str(&response.body)
            .map_err(|err| ForgeError::Protocol(format!("invalid GitLab JSON response: {err}")))
    }
}

#[cfg(not(target_family = "wasm"))]
impl Default for GitLabForgeProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl ForgeProvider for GitLabForgeProvider {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn display_name(&self) -> &'static str {
        "GitLab"
    }

    fn capabilities(&self) -> ForgeCapabilities {
        ForgeCapabilities {
            supports_pull_requests: true,
            supports_issues: true,
            supports_inline_review: true,
            supports_ci_checks: true,
            supports_self_hosted: true,
        }
    }

    fn match_remote(&self, remote_url: &str) -> Option<ForgeRepoRef> {
        let parsed = parse_git_remote_url(remote_url)?;
        let matched = parsed.host == Self::DEFAULT_HOST
            || parsed.host.contains("gitlab")
            || self.self_hosted_hosts.read().contains(&parsed.host);
        if !matched {
            return None;
        }
        Some(ForgeRepoRef {
            provider_id: Self::ID.to_owned(),
            host: parsed.host,
            namespace: parsed.namespace,
            name: parsed.name,
        })
    }

    fn set_token(&self, host: &str, token: Option<String>) {
        let key = host.trim().to_ascii_lowercase();
        let mut map = self.tokens.write();
        match token.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()) {
            Some(tok) => {
                map.insert(key, tok);
            }
            None => {
                map.remove(&key);
            }
        }
    }

    fn has_token(&self, host: &str) -> bool {
        self.tokens.read().contains_key(&host.trim().to_ascii_lowercase())
    }

    fn list_pull_requests(
        &self,
        repo: &ForgeRepoRef,
        query: ListPrQuery,
    ) -> ForgeFuture<Vec<PullRequestSummary>> {
        let state = match query.state {
            ForgeStateFilter::Open => "opened",
            ForgeStateFilter::Closed => "closed",
            ForgeStateFilter::All => "all",
        };
        let request = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/merge_requests?state={state}&page={}&per_page={}",
                Self::api_project_base(repo),
                query.effective_page(),
                query.effective_per_page()
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(request).await?;
            let items: Vec<GlMergeRequest> = Self::parse_json(&host, &response)?;
            Ok(items.into_iter().map(GlMergeRequest::into_summary).collect())
        })
    }

    fn get_pull_request(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
    ) -> ForgeFuture<PullRequestDetail> {
        let base = Self::api_project_base(repo);
        let mr_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/merge_requests/{number}"),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let notes_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/merge_requests/{number}/notes?per_page=100"),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let mr_resp = transport.send(mr_req).await?;
            let mr: GlMergeRequest = Self::parse_json(&host, &mr_resp)?;
            let notes_resp = transport.send(notes_req).await?;
            let notes: Vec<GlNote> = Self::parse_json(&host, &notes_resp)?;
            let body = mr.description.clone().unwrap_or_default();
            let mergeable = mr
                .detailed_merge_status
                .as_deref()
                .map(|status| status == "mergeable");
            let head_sha = mr.sha.clone();
            Ok(PullRequestDetail {
                summary: mr.into_summary(),
                body,
                mergeable,
                head_sha,
                base_sha: None,
                comments: notes
                    .into_iter()
                    .filter(|n| !n.system)
                    .map(GlNote::into_comment)
                    .collect(),
            })
        })
    }

    fn create_pull_request(
        &self,
        repo: &ForgeRepoRef,
        request: CreatePrRequest,
    ) -> ForgeFuture<PullRequestSummary> {
        let title = if request.draft && !request.title.starts_with("Draft:") {
            format!("Draft: {}", request.title)
        } else {
            request.title
        };
        let payload = serde_json::json!({
            "title": title,
            "description": request.body,
            "source_branch": request.source_branch,
            "target_branch": request.target_branch,
        });
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!("{}/merge_requests", Self::api_project_base(repo)),
            headers: self.build_headers(&repo.host, true),
            body: Some(payload.to_string()),
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let mr: GlMergeRequest = Self::parse_json(&host, &response)?;
            Ok(mr.into_summary())
        })
    }

    fn submit_review(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
        request: SubmitReviewRequest,
    ) -> ForgeFuture<()> {
        let base = Self::api_project_base(repo);
        let headers_json = self.build_headers(&repo.host, true);
        let headers_empty = self.build_headers(&repo.host, false);
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);

        Box::pin(async move {
            if !request.body.trim().is_empty() {
                let note_req = ForgeHttpRequest {
                    method: HttpMethod::Post,
                    url: format!("{base}/merge_requests/{number}/notes"),
                    headers: headers_json.clone(),
                    body: Some(serde_json::json!({ "body": request.body }).to_string()),
                };
                let resp = transport.send(note_req).await?;
                if !(200..300).contains(&resp.status) {
                    return Err(map_http_error(&host, &resp));
                }
            }
            if matches!(request.decision, ReviewDecision::Approve) {
                let approve_req = ForgeHttpRequest {
                    method: HttpMethod::Post,
                    url: format!("{base}/merge_requests/{number}/approve"),
                    headers: headers_empty,
                    body: None,
                };
                let resp = transport.send(approve_req).await?;
                if !(200..300).contains(&resp.status) {
                    return Err(map_http_error(&host, &resp));
                }
            }
            Ok(())
        })
    }

    fn list_issues(
        &self,
        repo: &ForgeRepoRef,
        query: ListIssueQuery,
    ) -> ForgeFuture<Vec<IssueSummary>> {
        let state = match query.state {
            ForgeStateFilter::Open => "opened",
            ForgeStateFilter::Closed => "closed",
            ForgeStateFilter::All => "all",
        };
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/issues?state={state}&page={}&per_page={}",
                Self::api_project_base(repo),
                query.effective_page(),
                query.effective_per_page()
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let items: Vec<GlIssue> = Self::parse_json(&host, &response)?;
            Ok(items.into_iter().map(GlIssue::into_summary).collect())
        })
    }

    fn get_issue(&self, repo: &ForgeRepoRef, number: u64) -> ForgeFuture<IssueDetail> {
        let base = Self::api_project_base(repo);
        let issue_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/issues/{number}"),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let notes_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/issues/{number}/notes?per_page=100"),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let issue_resp = transport.send(issue_req).await?;
            let issue: GlIssue = Self::parse_json(&host, &issue_resp)?;
            let notes_resp = transport.send(notes_req).await?;
            let notes: Vec<GlNote> = Self::parse_json(&host, &notes_resp)?;
            let body = issue.description.clone().unwrap_or_default();
            Ok(IssueDetail {
                summary: issue.into_summary(),
                body,
                comments: notes
                    .into_iter()
                    .filter(|n| !n.system)
                    .map(GlNote::into_comment)
                    .collect(),
            })
        })
    }

    fn create_issue(
        &self,
        repo: &ForgeRepoRef,
        request: CreateIssueRequest,
    ) -> ForgeFuture<IssueSummary> {
        let payload = serde_json::json!({
            "title": request.title,
            "description": request.body,
            "labels": request.labels.join(","),
        });
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!("{}/issues", Self::api_project_base(repo)),
            headers: self.build_headers(&repo.host, true),
            body: Some(payload.to_string()),
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let issue: GlIssue = Self::parse_json(&host, &response)?;
            Ok(issue.into_summary())
        })
    }
}

#[derive(Deserialize)]
struct GlUser {
    username: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    avatar_url: Option<String>,
}

impl From<GlUser> for ForgeUser {
    fn from(u: GlUser) -> Self {
        Self {
            login: u.username,
            display_name: u.name,
            avatar_url: u.avatar_url,
        }
    }
}

#[derive(Deserialize)]
struct GlPipeline {
    status: String,
}

#[derive(Deserialize)]
struct GlMergeRequest {
    iid: u64,
    title: String,
    state: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    detailed_merge_status: Option<String>,
    #[serde(default)]
    sha: Option<String>,
    author: GlUser,
    source_branch: String,
    target_branch: String,
    web_url: String,
    #[serde(default)]
    labels: Vec<String>,
    #[serde(default)]
    user_notes_count: u32,
    #[serde(default)]
    head_pipeline: Option<GlPipeline>,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    updated_at: String,
}

impl GlMergeRequest {
    fn into_summary(self) -> PullRequestSummary {
        let state = match self.state.as_str() {
            "opened" => ForgeItemState::Open,
            "merged" => ForgeItemState::Merged,
            _ => ForgeItemState::Closed,
        };
        let ci_state = match self.head_pipeline.as_ref().map(|p| p.status.as_str()) {
            Some("success") => CiState::Success,
            Some("failed") => CiState::Failure,
            Some("running" | "pending" | "created") => CiState::Pending,
            Some("canceled" | "skipped") => CiState::Neutral,
            _ => CiState::Unknown,
        };
        PullRequestSummary {
            number: self.iid,
            title: self.title,
            state,
            is_draft: self.draft,
            author: self.author.into(),
            source_branch: self.source_branch,
            target_branch: self.target_branch,
            url: self.web_url,
            labels: self
                .labels
                .into_iter()
                .map(|name| ForgeLabel { name, color: None })
                .collect(),
            ci_state,
            comments_count: self.user_notes_count,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Deserialize)]
struct GlIssue {
    iid: u64,
    title: String,
    state: String,
    #[serde(default)]
    description: Option<String>,
    author: GlUser,
    #[serde(default)]
    labels: Vec<String>,
    #[serde(default)]
    assignees: Vec<GlUser>,
    web_url: String,
    #[serde(default)]
    user_notes_count: u32,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    updated_at: String,
}

impl GlIssue {
    fn into_summary(self) -> IssueSummary {
        let state = if self.state == "opened" {
            ForgeItemState::Open
        } else {
            ForgeItemState::Closed
        };
        IssueSummary {
            number: self.iid,
            title: self.title,
            state,
            author: self.author.into(),
            labels: self
                .labels
                .into_iter()
                .map(|name| ForgeLabel { name, color: None })
                .collect(),
            assignees: self.assignees.into_iter().map(Into::into).collect(),
            url: self.web_url,
            comments_count: self.user_notes_count,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Deserialize)]
struct GlNote {
    id: u64,
    author: GlUser,
    body: String,
    #[serde(default)]
    system: bool,
    #[serde(default)]
    created_at: String,
}

impl GlNote {
    fn into_comment(self) -> ForgeComment {
        ForgeComment {
            id: self.id.to_string(),
            author: self.author.into(),
            body: self.body,
            path: None,
            line: None,
            created_at: self.created_at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
                body: mr_json.into(),
            },
            ForgeHttpResponse {
                status: 200,
                body: issue_json.into(),
            },
        ]));
        let provider = GitLabForgeProvider::with_transport(
            Arc::clone(&transport) as Arc<dyn ForgeHttpTransport>,
        );
        provider.set_token("gitlab.com", Some("glpat_test_secret".into()));
        assert!(provider.has_token("gitlab.com"));

        let repo = provider
            .match_remote("git@gitlab.com:org/team/githunk.git")
            .unwrap();

        let mrs = futures::executor::block_on(provider.list_pull_requests(&repo, ListPrQuery::default()))
            .expect("list_pull_requests should succeed");
        assert_eq!(mrs.len(), 1);
        assert_eq!(mrs[0].number, 19);
        assert_eq!(mrs[0].ci_state, CiState::Success);

        let issues = futures::executor::block_on(provider.list_issues(&repo, ListIssueQuery::default()))
            .expect("list_issues should succeed");
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].number, 5);

        let recorded = transport.recorded.read();
        assert!(recorded[0].url.contains("org%2Fteam%2Fgithunk/merge_requests"));
        assert!(recorded[0]
            .headers
            .iter()
            .any(|(k, v)| k == "PRIVATE-TOKEN" && v == "glpat_test_secret"));
    }
}

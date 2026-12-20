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

/// Pluggable GitHub / GitHub Enterprise Server implementation of [`ForgeProvider`].
pub struct GitHubForgeProvider {
    transport: Arc<dyn ForgeHttpTransport>,
    tokens: Arc<RwLock<HashMap<String, String>>>,
    enterprise_hosts: Arc<RwLock<HashSet<String>>>,
}

impl GitHubForgeProvider {
    pub const ID: &'static str = "github";
    pub const DEFAULT_HOST: &'static str = "github.com";

    #[cfg(not(target_family = "wasm"))]
    pub fn new() -> Self {
        Self::with_transport(Arc::new(githunk_forge_api::http::CurlHttpTransport::new()))
    }

    pub fn with_transport(transport: Arc<dyn ForgeHttpTransport>) -> Self {
        Self {
            transport,
            tokens: Arc::new(RwLock::new(HashMap::new())),
            enterprise_hosts: Arc::new(RwLock::new(HashSet::new())),
        }
    }

    /// Registers an additional GitHub Enterprise Server host (e.g. `"git.corp.local"`).
    pub fn add_enterprise_host(&self, host: impl Into<String>) {
        let normalized = host.into().trim().to_ascii_lowercase();
        if !normalized.is_empty() {
            self.enterprise_hosts.write().insert(normalized);
        }
    }

    fn api_base_url(host: &str) -> String {
        if host.eq_ignore_ascii_case(Self::DEFAULT_HOST) {
            format!("https://api.{}", Self::DEFAULT_HOST)
        } else {
            format!("https://{host}/api/v3")
        }
    }

    fn build_headers(&self, host: &str, has_json_body: bool) -> Vec<(String, String)> {
        let mut headers = vec![
            ("Accept".into(), "application/vnd.github+json".into()),
            ("X-GitHub-Api-Version".into(), "2022-11-28".into()),
            ("User-Agent".into(), "GitHunk".into()),
        ];
        if has_json_body {
            headers.push(("Content-Type".into(), "application/json".into()));
        }
        if let Some(token) = self.tokens.read().get(&host.to_ascii_lowercase()) {
            headers.push(("Authorization".into(), format!("Bearer {token}")));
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
            .map_err(|err| ForgeError::Protocol(format!("invalid GitHub JSON response: {err}")))
    }
}

#[cfg(not(target_family = "wasm"))]
impl Default for GitHubForgeProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl ForgeProvider for GitHubForgeProvider {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn display_name(&self) -> &'static str {
        "GitHub"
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
            || self.enterprise_hosts.read().contains(&parsed.host);
        if !matched || parsed.namespace.contains('/') {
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
            ForgeStateFilter::Open => "open",
            ForgeStateFilter::Closed => "closed",
            ForgeStateFilter::All => "all",
        };
        let url = format!(
            "{}/repos/{}/{}/pulls?state={state}&page={}&per_page={}",
            Self::api_base_url(&repo.host),
            repo.namespace,
            repo.name,
            query.effective_page(),
            query.effective_per_page()
        );
        let request = ForgeHttpRequest {
            method: HttpMethod::Get,
            url,
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(request).await?;
            let items: Vec<GhPullRequest> = Self::parse_json(&host, &response)?;
            Ok(items.into_iter().map(GhPullRequest::into_summary).collect())
        })
    }

    fn get_pull_request(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
    ) -> ForgeFuture<PullRequestDetail> {
        let base = Self::api_base_url(&repo.host);
        let pr_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/repos/{}/{}/pulls/{number}", repo.namespace, repo.name),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let comments_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{base}/repos/{}/{}/issues/{number}/comments?per_page=100",
                repo.namespace, repo.name
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let pr_resp = transport.send(pr_req).await?;
            let pr: GhPullRequest = Self::parse_json(&host, &pr_resp)?;
            let comments_resp = transport.send(comments_req).await?;
            let comments: Vec<GhComment> = Self::parse_json(&host, &comments_resp)?;
            let body = pr.body.clone().unwrap_or_default();
            let mergeable = pr.mergeable;
            let head_sha = pr.head.sha.clone();
            let base_sha = pr.base.sha.clone();
            Ok(PullRequestDetail {
                summary: pr.into_summary(),
                body,
                mergeable,
                head_sha,
                base_sha,
                comments: comments.into_iter().map(GhComment::into_comment).collect(),
            })
        })
    }

    fn create_pull_request(
        &self,
        repo: &ForgeRepoRef,
        request: CreatePrRequest,
    ) -> ForgeFuture<PullRequestSummary> {
        let payload = serde_json::json!({
            "title": request.title,
            "body": request.body,
            "head": request.source_branch,
            "base": request.target_branch,
            "draft": request.draft,
        });
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!(
                "{}/repos/{}/{}/pulls",
                Self::api_base_url(&repo.host),
                repo.namespace,
                repo.name
            ),
            headers: self.build_headers(&repo.host, true),
            body: Some(payload.to_string()),
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let pr: GhPullRequest = Self::parse_json(&host, &response)?;
            Ok(pr.into_summary())
        })
    }

    fn submit_review(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
        request: SubmitReviewRequest,
    ) -> ForgeFuture<()> {
        let event = match request.decision {
            ReviewDecision::Comment => "COMMENT",
            ReviewDecision::Approve => "APPROVE",
            ReviewDecision::RequestChanges => "REQUEST_CHANGES",
        };
        let comments: Vec<serde_json::Value> = request
            .inline_comments
            .into_iter()
            .map(|c| {
                serde_json::json!({
                    "path": c.path,
                    "line": c.line,
                    "body": c.body,
                })
            })
            .collect();
        let mut payload = serde_json::json!({
            "body": request.body,
            "event": event,
        });
        if let Some(commit_id) = request.commit_id {
            payload["commit_id"] = serde_json::Value::String(commit_id);
        }
        if !comments.is_empty() {
            payload["comments"] = serde_json::Value::Array(comments);
        }
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!(
                "{}/repos/{}/{}/pulls/{number}/reviews",
                Self::api_base_url(&repo.host),
                repo.namespace,
                repo.name
            ),
            headers: self.build_headers(&repo.host, true),
            body: Some(payload.to_string()),
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            if !(200..300).contains(&response.status) {
                return Err(map_http_error(&host, &response));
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
            ForgeStateFilter::Open => "open",
            ForgeStateFilter::Closed => "closed",
            ForgeStateFilter::All => "all",
        };
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/repos/{}/{}/issues?state={state}&page={}&per_page={}",
                Self::api_base_url(&repo.host),
                repo.namespace,
                repo.name,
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
            let items: Vec<GhIssue> = Self::parse_json(&host, &response)?;
            // GitHub's `/issues` endpoint also returns pull requests; filter them out.
            Ok(items
                .into_iter()
                .filter(|item| item.pull_request.is_none())
                .map(GhIssue::into_summary)
                .collect())
        })
    }

    fn get_issue(&self, repo: &ForgeRepoRef, number: u64) -> ForgeFuture<IssueDetail> {
        let base = Self::api_base_url(&repo.host);
        let issue_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/repos/{}/{}/issues/{number}", repo.namespace, repo.name),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let comments_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{base}/repos/{}/{}/issues/{number}/comments?per_page=100",
                repo.namespace, repo.name
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let issue_resp = transport.send(issue_req).await?;
            let issue: GhIssue = Self::parse_json(&host, &issue_resp)?;
            let comments_resp = transport.send(comments_req).await?;
            let comments: Vec<GhComment> = Self::parse_json(&host, &comments_resp)?;
            let body = issue.body.clone().unwrap_or_default();
            Ok(IssueDetail {
                summary: issue.into_summary(),
                body,
                comments: comments.into_iter().map(GhComment::into_comment).collect(),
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
            "body": request.body,
            "labels": request.labels,
        });
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!(
                "{}/repos/{}/{}/issues",
                Self::api_base_url(&repo.host),
                repo.namespace,
                repo.name
            ),
            headers: self.build_headers(&repo.host, true),
            body: Some(payload.to_string()),
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let issue: GhIssue = Self::parse_json(&host, &response)?;
            Ok(issue.into_summary())
        })
    }
}

#[derive(Deserialize)]
struct GhUser {
    login: String,
    #[serde(default)]
    avatar_url: Option<String>,
}

impl From<GhUser> for ForgeUser {
    fn from(u: GhUser) -> Self {
        Self {
            login: u.login,
            display_name: None,
            avatar_url: u.avatar_url,
        }
    }
}

#[derive(Deserialize)]
struct GhLabel {
    name: String,
    #[serde(default)]
    color: Option<String>,
}

impl From<GhLabel> for ForgeLabel {
    fn from(l: GhLabel) -> Self {
        Self {
            name: l.name,
            color: l.color,
        }
    }
}

#[derive(Deserialize)]
struct GhBranchRef {
    #[serde(rename = "ref")]
    branch: String,
    #[serde(default)]
    sha: Option<String>,
}

#[derive(Deserialize)]
struct GhPullRequest {
    number: u64,
    title: String,
    state: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    merged_at: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    mergeable: Option<bool>,
    user: GhUser,
    head: GhBranchRef,
    base: GhBranchRef,
    html_url: String,
    #[serde(default)]
    labels: Vec<GhLabel>,
    #[serde(default)]
    comments: u32,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    updated_at: String,
}

impl GhPullRequest {
    fn into_summary(self) -> PullRequestSummary {
        let state = if self.merged_at.is_some() {
            ForgeItemState::Merged
        } else if self.state.eq_ignore_ascii_case("open") {
            ForgeItemState::Open
        } else {
            ForgeItemState::Closed
        };
        PullRequestSummary {
            number: self.number,
            title: self.title,
            state,
            is_draft: self.draft,
            author: self.user.into(),
            source_branch: self.head.branch,
            target_branch: self.base.branch,
            url: self.html_url,
            labels: self.labels.into_iter().map(Into::into).collect(),
            ci_state: CiState::Unknown,
            comments_count: self.comments,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Deserialize)]
struct GhIssue {
    number: u64,
    title: String,
    state: String,
    #[serde(default)]
    body: Option<String>,
    user: GhUser,
    #[serde(default)]
    labels: Vec<GhLabel>,
    #[serde(default)]
    assignees: Vec<GhUser>,
    html_url: String,
    #[serde(default)]
    comments: u32,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    pull_request: Option<serde_json::Value>,
}

impl GhIssue {
    fn into_summary(self) -> IssueSummary {
        let state = if self.state.eq_ignore_ascii_case("open") {
            ForgeItemState::Open
        } else {
            ForgeItemState::Closed
        };
        IssueSummary {
            number: self.number,
            title: self.title,
            state,
            author: self.user.into(),
            labels: self.labels.into_iter().map(Into::into).collect(),
            assignees: self.assignees.into_iter().map(Into::into).collect(),
            url: self.html_url,
            comments_count: self.comments,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Deserialize)]
struct GhComment {
    id: u64,
    user: GhUser,
    body: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    line: Option<u32>,
    #[serde(default)]
    created_at: String,
}

impl GhComment {
    fn into_comment(self) -> ForgeComment {
        ForgeComment {
            id: self.id.to_string(),
            author: self.user.into(),
            body: self.body,
            path: self.path,
            line: self.line,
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
                body: pr_json.into(),
            },
            ForgeHttpResponse {
                status: 200,
                body: issues_json.into(),
            },
        ]));
        let provider = GitHubForgeProvider::with_transport(
            Arc::clone(&transport) as Arc<dyn ForgeHttpTransport>,
        );
        provider.set_token("github.com", Some("ghp_test_token".into()));
        assert!(provider.has_token("github.com"));

        let repo = provider
            .match_remote("git@github.com:jarven97/githunk.git")
            .unwrap();

        let prs = futures::executor::block_on(provider.list_pull_requests(&repo, ListPrQuery::default()))
            .expect("list_pull_requests should succeed");
        assert_eq!(prs.len(), 1);
        assert_eq!(prs[0].number, 42);
        assert!(prs[0].is_draft);
        assert_eq!(prs[0].source_branch, "feat/forge");

        let issues = futures::executor::block_on(provider.list_issues(&repo, ListIssueQuery::default()))
            .expect("list_issues should succeed");
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].number, 7);
        assert_eq!(issues[0].author.login, "alice");

        let recorded = transport.recorded.read();
        assert!(recorded[0]
            .headers
            .iter()
            .any(|(k, v)| k == "Authorization" && v == "Bearer ghp_test_token"));
    }
}

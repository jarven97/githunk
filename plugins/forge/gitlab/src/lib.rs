use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use githunk_plugin_forge_api::http::{
    ForgeFuture, ForgeHttpRequest, ForgeHttpResponse, ForgeHttpTransport, HttpMethod,
    map_http_error,
};
use githunk_plugin_forge_api::{
    AtomicCommitRequest, AtomicCommitResult, AtomicFileAction, CiState, CiStatusSummary,
    CreateIssueRequest, CreatePrRequest, ForgeAuthMethod, ForgeBranch, ForgeCapabilities,
    ForgeComment, ForgeCommit, ForgeCompareFile, ForgeError, ForgeItemState, ForgeLabel,
    ForgeOAuthConfig, ForgeProvider, ForgeRepoRef, ForgeRepositorySummary, ForgeStateFilter,
    ForgeTag, ForgeTreeEntry, ForgeTreeEntryKind, ForgeUser, IssueDetail, IssueSummary,
    ListIssueQuery, ListPrQuery, OAuthTokenSet, PkceChallenge, PullRequestDetail,
    PullRequestSummary, ReviewDecision, SubmitReviewRequest, parse_git_remote_url,
    percent_encode_query,
};
use parking_lot::RwLock;
use serde::Deserialize;

const HTTPS_SCHEME: &str = "https";

/// Pluggable GitLab (gitlab.com and self-hosted instances) implementation of
/// [`ForgeProvider`], supporting nested subgroups, PKCE OAuth, and REST API v4.
pub struct GitLabForgeProvider {
    transport: Arc<dyn ForgeHttpTransport>,
    tokens: Arc<RwLock<HashMap<String, String>>>,
    self_hosted_hosts: Arc<RwLock<HashSet<String>>>,
    oauth_config: Arc<RwLock<Option<ForgeOAuthConfig>>>,
}

impl GitLabForgeProvider {
    pub const ID: &'static str = "gitlab";
    pub const DEFAULT_HOST: &'static str = "gitlab.com";
    pub const DEFAULT_SCOPES: &'static str = "api read_user";

    #[cfg(not(target_family = "wasm"))]
    pub fn new() -> Self {
        Self::with_transport(Arc::new(githunk_plugin_forge_api::http::CurlHttpTransport::new()))
    }

    pub fn with_transport(transport: Arc<dyn ForgeHttpTransport>) -> Self {
        let default_oauth = option_env!("GITHUNK_GITLAB_OAUTH_CLIENT_ID")
            .filter(|id| !id.trim().is_empty())
            .map(|id| ForgeOAuthConfig {
                client_id: id.trim().to_owned(),
                scopes: vec!["api".into(), "read_user".into()],
            });
        Self {
            transport,
            tokens: Arc::new(RwLock::new(HashMap::new())),
            self_hosted_hosts: Arc::new(RwLock::new(HashSet::new())),
            oauth_config: Arc::new(RwLock::new(default_oauth)),
        }
    }

    /// Configures the GitLab OAuth Application client ID used for PKCE Loopback flow.
    pub fn set_oauth_config(&self, config: Option<ForgeOAuthConfig>) {
        *self.oauth_config.write() = config;
    }

    /// Registers a self-hosted GitLab domain (e.g. `"gitlab.company.internal"`).
    pub fn add_self_hosted_host(&self, host: impl Into<String>) {
        let normalized = host.into().trim().to_ascii_lowercase();
        if !normalized.is_empty() {
            self.self_hosted_hosts.write().insert(normalized);
        }
    }

    fn web_base_url(host: &str) -> String {
        format!("{HTTPS_SCHEME}://{host}")
    }

    fn api_v4_base(host: &str) -> String {
        format!("{HTTPS_SCHEME}://{host}/api/v4")
    }

    fn api_project_base(repo: &ForgeRepoRef) -> String {
        format!(
            "{}/projects/{}",
            Self::api_v4_base(&repo.host),
            repo.url_encoded_path()
        )
    }

    fn build_headers(&self, host: &str, has_json_body: bool) -> Vec<(String, String)> {
        let mut headers = vec![("User-Agent".into(), "GitHunk".into())];
        if has_json_body {
            headers.push(("Content-Type".into(), "application/json".into()));
        }
        if let Some(token) = self.tokens.read().get(&host.to_ascii_lowercase()) {
            if token.starts_with("glpat-") || token.starts_with("glpat_") {
                headers.push(("PRIVATE-TOKEN".into(), token.clone()));
            } else {
                headers.push(("Authorization".into(), format!("Bearer {token}")));
            }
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

    fn oauth_client_id(&self) -> Result<(String, String), ForgeError> {
        let guard = self.oauth_config.read();
        let Some(cfg) = guard.as_ref() else {
            return Err(ForgeError::Unsupported(
                "GitLab OAuth client_id is not configured; use Personal Access Token or configure OAuth client_id".into(),
            ));
        };
        let scope = if cfg.scopes.is_empty() {
            Self::DEFAULT_SCOPES.to_owned()
        } else {
            cfg.scopes.join(" ")
        };
        Ok((cfg.client_id.clone(), scope))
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

    fn auth_method(&self, host: &str) -> ForgeAuthMethod {
        if self.oauth_config.read().is_some() {
            ForgeAuthMethod::PkceLoopback
        } else {
            ForgeAuthMethod::PatFallback {
                create_token_url: format!(
                    "{}/-/user_settings/personal_access_tokens?name=GitHunk&scopes=api,read_user",
                    Self::web_base_url(host)
                ),
            }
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

    fn register_custom_host(&self, host: &str) {
        self.add_self_hosted_host(host);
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
        self.tokens
            .read()
            .contains_key(&host.trim().to_ascii_lowercase())
    }

    fn get_current_user(&self, host: &str) -> ForgeFuture<githunk_plugin_forge_api::ForgeUserIdentity> {
        let base = Self::api_v4_base(host);
        let headers = self.build_headers(host, false);
        let user_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/user"),
            headers: headers.clone(),
            body: None,
        };
        let groups_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/groups?min_access_level=10&per_page=100"),
            headers,
            body: None,
        };
        let host_owned = host.to_owned();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let user_resp = transport.send(user_req).await?;
            let user: GlAuthenticatedUser = Self::parse_json(&host_owned, &user_resp)?;

            let mut emails = Vec::new();
            if let Some(email) = user.email.filter(|e| !e.trim().is_empty()) {
                emails.push(email.trim().to_ascii_lowercase());
            }
            if let Some(pub_email) = user.public_email.filter(|e| !e.trim().is_empty()) {
                let lower = pub_email.trim().to_ascii_lowercase();
                if !emails.contains(&lower) {
                    emails.push(lower);
                }
            }

            let mut orgs = Vec::new();
            if let Ok(groups_resp) = transport.send(groups_req).await
                && (200..300).contains(&groups_resp.status)
                && let Ok(list) = serde_json::from_str::<Vec<GlGroup>>(&groups_resp.body)
            {
                for g in list {
                    let full = g.full_path.trim().to_ascii_lowercase();
                    if !full.is_empty() && !orgs.contains(&full) {
                        orgs.push(full);
                    }
                    let path = g.path.trim().to_ascii_lowercase();
                    if !path.is_empty() && !orgs.contains(&path) {
                        orgs.push(path);
                    }
                }
            }

            Ok(githunk_plugin_forge_api::ForgeUserIdentity {
                login: user.username,
                display_name: user.name,
                emails,
                orgs,
            })
        })
    }

    fn pr_fetch_refspec(&self, number: u64) -> String {
        format!("refs/merge-requests/{number}/head")
    }

    // ---- OAuth 2.0 PKCE Loopback ----

    fn build_pkce_authorize_url(
        &self,
        host: &str,
        redirect_uri: &str,
        pkce: &PkceChallenge,
    ) -> Result<String, ForgeError> {
        let (client_id, scope) = self.oauth_client_id()?;
        Ok(format!(
            "{}/oauth/authorize?client_id={}&redirect_uri={}&response_type=code&state={}&scope={}&code_challenge={}&code_challenge_method=S256",
            Self::web_base_url(host),
            percent_encode_query(&client_id),
            percent_encode_query(redirect_uri),
            percent_encode_query(&pkce.state),
            percent_encode_query(&scope),
            percent_encode_query(&pkce.challenge)
        ))
    }

    fn exchange_pkce_code(
        &self,
        host: &str,
        redirect_uri: &str,
        code: &str,
        verifier: &str,
    ) -> ForgeFuture<OAuthTokenSet> {
        let (client_id, _) = match self.oauth_client_id() {
            Ok(pair) => pair,
            Err(err) => return Box::pin(async move { Err(err) }),
        };
        let body = format!(
            "client_id={}&code={}&grant_type=authorization_code&redirect_uri={}&code_verifier={}",
            percent_encode_query(&client_id),
            percent_encode_query(code),
            percent_encode_query(redirect_uri),
            percent_encode_query(verifier)
        );
        let request = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!("{}/oauth/token", Self::web_base_url(host)),
            headers: vec![
                ("Accept".into(), "application/json".into()),
                (
                    "Content-Type".into(),
                    "application/x-www-form-urlencoded".into(),
                ),
                ("User-Agent".into(), "GitHunk".into()),
            ],
            body: Some(body),
        };
        let host = host.to_owned();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(request).await?;
            let parsed: GlOAuthTokenResponse = Self::parse_json(&host, &response)?;
            Ok(parsed.into_token_set())
        })
    }

    fn refresh_oauth_token(&self, host: &str, refresh_token: &str) -> ForgeFuture<OAuthTokenSet> {
        let (client_id, _) = match self.oauth_client_id() {
            Ok(pair) => pair,
            Err(err) => return Box::pin(async move { Err(err) }),
        };
        let body = format!(
            "client_id={}&refresh_token={}&grant_type=refresh_token",
            percent_encode_query(&client_id),
            percent_encode_query(refresh_token)
        );
        let request = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!("{}/oauth/token", Self::web_base_url(host)),
            headers: vec![
                ("Accept".into(), "application/json".into()),
                (
                    "Content-Type".into(),
                    "application/x-www-form-urlencoded".into(),
                ),
                ("User-Agent".into(), "GitHunk".into()),
            ],
            body: Some(body),
        };
        let host = host.to_owned();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(request).await?;
            let parsed: GlOAuthTokenResponse = Self::parse_json(&host, &response)?;
            Ok(parsed.into_token_set())
        })
    }

    // ---- MR & Issues ----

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
            let mut full_body = request.body.trim().to_owned();
            if !request.inline_comments.is_empty() {
                if !full_body.is_empty() {
                    full_body.push_str("\n\n");
                }
                for comment in &request.inline_comments {
                    full_body.push_str(&format!(
                        "- `{}:{}`: {}\n",
                        comment.path, comment.line, comment.body
                    ));
                }
            }
            if !full_body.is_empty() {
                let note_req = ForgeHttpRequest {
                    method: HttpMethod::Post,
                    url: format!("{base}/merge_requests/{number}/notes"),
                    headers: headers_json.clone(),
                    body: Some(serde_json::json!({ "body": full_body }).to_string()),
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

    // ---- Account Repositories & CI ----

    fn list_user_repositories(
        &self,
        host: &str,
        page: u32,
        per_page: u32,
    ) -> ForgeFuture<Vec<ForgeRepositorySummary>> {
        let page = page.max(1);
        let per_page = if per_page == 0 { 30 } else { per_page.min(100) };
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/projects?membership=true&order_by=last_activity_at&page={page}&per_page={per_page}",
                Self::api_v4_base(host)
            ),
            headers: self.build_headers(host, false),
            body: None,
        };
        let host_owned = host.to_owned();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let items: Vec<GlProject> = Self::parse_json(&host_owned, &response)?;
            Ok(items
                .into_iter()
                .map(|p| p.into_summary(&host_owned))
                .collect())
        })
    }

    fn get_branch_ci_status(
        &self,
        repo: &ForgeRepoRef,
        git_ref: &str,
    ) -> ForgeFuture<CiStatusSummary> {
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/pipelines?ref={}&per_page=1",
                Self::api_project_base(repo),
                percent_encode_query(git_ref)
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let pipelines: Vec<GlPipelineDetail> = Self::parse_json(&host, &response)?;
            let Some(latest) = pipelines.into_iter().next() else {
                return Ok(CiStatusSummary {
                    state: CiState::Unknown,
                    total_count: 0,
                    passed_count: 0,
                    failed_count: 0,
                    pending_count: 0,
                    target_url: None,
                });
            };
            let (state, passed, failed, pending) = match latest.status.as_str() {
                "success" => (CiState::Success, 1, 0, 0),
                "failed" => (CiState::Failure, 0, 1, 0),
                "running" | "pending" | "created" => (CiState::Pending, 0, 0, 1),
                "canceled" | "skipped" => (CiState::Neutral, 0, 0, 0),
                _ => (CiState::Unknown, 0, 0, 0),
            };
            Ok(CiStatusSummary {
                state,
                total_count: 1,
                passed_count: passed,
                failed_count: failed,
                pending_count: pending,
                target_url: latest.web_url,
            })
        })
    }

    // ---- Clone-less Virtual Workspace / Git Data API ----

    fn list_branches(&self, repo: &ForgeRepoRef) -> ForgeFuture<Vec<ForgeBranch>> {
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{}/repository/branches?per_page=100", Self::api_project_base(repo)),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let items: Vec<GlBranch> = Self::parse_json(&host, &response)?;
            Ok(items
                .into_iter()
                .map(|b| ForgeBranch {
                    name: b.name,
                    commit_sha: b.commit.id,
                    is_protected: b.protected,
                })
                .collect())
        })
    }

    fn list_tags(&self, repo: &ForgeRepoRef) -> ForgeFuture<Vec<ForgeTag>> {
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{}/repository/tags?per_page=100", Self::api_project_base(repo)),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let items: Vec<GlTag> = Self::parse_json(&host, &response)?;
            Ok(items
                .into_iter()
                .map(|t| ForgeTag {
                    name: t.name,
                    commit_sha: t.commit.id,
                })
                .collect())
        })
    }

    fn list_commits(
        &self,
        repo: &ForgeRepoRef,
        git_ref: &str,
        page: u32,
        per_page: u32,
    ) -> ForgeFuture<Vec<ForgeCommit>> {
        let page = page.max(1);
        let per_page = if per_page == 0 { 30 } else { per_page.min(100) };
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/repository/commits?ref_name={}&page={page}&per_page={per_page}",
                Self::api_project_base(repo),
                percent_encode_query(git_ref)
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let items: Vec<GlCommitItem> = Self::parse_json(&host, &response)?;
            Ok(items
                .into_iter()
                .map(|c| ForgeCommit {
                    sha: c.id,
                    message: c.message,
                    author_name: c.author_name,
                    author_email: c.author_email,
                    timestamp: c.authored_date,
                    parents: c.parent_ids,
                })
                .collect())
        })
    }

    fn get_tree(
        &self,
        repo: &ForgeRepoRef,
        tree_sha_or_ref: &str,
    ) -> ForgeFuture<Vec<ForgeTreeEntry>> {
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/repository/tree?ref={}&recursive=true&per_page=100",
                Self::api_project_base(repo),
                percent_encode_query(tree_sha_or_ref)
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let items: Vec<GlTreeItem> = Self::parse_json(&host, &response)?;
            Ok(items
                .into_iter()
                .map(|e| ForgeTreeEntry {
                    path: e.path,
                    kind: match e.kind.as_str() {
                        "tree" => ForgeTreeEntryKind::Tree,
                        "commit" => ForgeTreeEntryKind::Submodule,
                        _ => ForgeTreeEntryKind::Blob,
                    },
                    sha: e.id,
                    size: None,
                    mode: e.mode,
                })
                .collect())
        })
    }

    fn get_blob(&self, repo: &ForgeRepoRef, path: &str, git_ref: &str) -> ForgeFuture<String> {
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/repository/files/{}/raw?ref={}",
                Self::api_project_base(repo),
                percent_encode_query(path),
                percent_encode_query(git_ref)
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            if !(200..300).contains(&response.status) {
                return Err(map_http_error(&host, &response));
            }
            Ok(response.body)
        })
    }

    fn compare_commits(
        &self,
        repo: &ForgeRepoRef,
        base: &str,
        head: &str,
    ) -> ForgeFuture<Vec<ForgeCompareFile>> {
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/repository/compare?from={}&to={}",
                Self::api_project_base(repo),
                percent_encode_query(base),
                percent_encode_query(head)
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let parsed: GlCompareResponse = Self::parse_json(&host, &response)?;
            Ok(parsed
                .diffs
                .into_iter()
                .map(|d| {
                    let status = if d.new_file {
                        "added"
                    } else if d.deleted_file {
                        "removed"
                    } else if d.renamed_file {
                        "renamed"
                    } else {
                        "modified"
                    };
                    ForgeCompareFile {
                        path: d.new_path,
                        previous_path: d.renamed_file.then_some(d.old_path),
                        status: status.to_owned(),
                        additions: 0,
                        deletions: 0,
                        patch: Some(d.diff),
                    }
                })
                .collect())
        })
    }

    fn commit_files_atomic(
        &self,
        repo: &ForgeRepoRef,
        request: AtomicCommitRequest,
    ) -> ForgeFuture<AtomicCommitResult> {
        let actions: Vec<serde_json::Value> = request
            .actions
            .into_iter()
            .map(|action| match action {
                AtomicFileAction::Create { path, content } => serde_json::json!({
                    "action": "create",
                    "file_path": path,
                    "content": content,
                }),
                AtomicFileAction::Update { path, content } => serde_json::json!({
                    "action": "update",
                    "file_path": path,
                    "content": content,
                    "last_commit_id": request.expected_parent_sha,
                }),
                AtomicFileAction::Delete { path } => serde_json::json!({
                    "action": "delete",
                    "file_path": path,
                    "last_commit_id": request.expected_parent_sha,
                }),
            })
            .collect();
        let payload = serde_json::json!({
            "branch": request.branch,
            "commit_message": request.message,
            "actions": actions,
        });
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!("{}/repository/commits", Self::api_project_base(repo)),
            headers: self.build_headers(&repo.host, true),
            body: Some(payload.to_string()),
        };
        let host = repo.host.clone();
        let branch = request.branch;
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            if response.status == 409
                || (response.status == 400
                    && (response.body.contains("last_commit_id")
                        || response.body.contains("changed since")))
            {
                return Err(ForgeError::Conflict(format!(
                    "branch '{branch}' diverged on remote: {}",
                    response.body.trim()
                )));
            }
            let created: GlCommitCreated = Self::parse_json(&host, &response)?;
            Ok(AtomicCommitResult {
                commit_sha: created.id,
                tree_sha: None,
                web_url: created.web_url,
            })
        })
    }
}

#[derive(Deserialize)]
struct GlOAuthTokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    token_type: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    scope: Option<String>,
}

impl GlOAuthTokenResponse {
    fn into_token_set(self) -> OAuthTokenSet {
        OAuthTokenSet {
            access_token: self.access_token,
            refresh_token: self.refresh_token,
            token_type: self.token_type.unwrap_or_else(|| "Bearer".into()),
            scope: self.scope,
            expires_at_unix: self.expires_in.map(|secs| secs as i64),
        }
    }
}

#[derive(Deserialize)]
struct GlAuthenticatedUser {
    username: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    public_email: Option<String>,
}

#[derive(Deserialize)]
struct GlGroup {
    path: String,
    #[serde(default)]
    full_path: String,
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
struct GlPipelineDetail {
    status: String,
    #[serde(default)]
    web_url: Option<String>,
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

#[derive(Deserialize)]
struct GlProject {
    path_with_namespace: String,
    #[serde(default)]
    default_branch: Option<String>,
    #[serde(default)]
    visibility: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    http_url_to_repo: String,
    #[serde(default)]
    ssh_url_to_repo: Option<String>,
    #[serde(default)]
    web_url: String,
    #[serde(default)]
    last_activity_at: String,
}

impl GlProject {
    fn into_summary(self, host: &str) -> ForgeRepositorySummary {
        let (namespace, name) = self
            .path_with_namespace
            .rsplit_once('/')
            .map(|(ns, n)| (ns.to_owned(), n.to_owned()))
            .unwrap_or_else(|| (String::new(), self.path_with_namespace.clone()));
        ForgeRepositorySummary {
            repo: ForgeRepoRef {
                provider_id: GitLabForgeProvider::ID.to_owned(),
                host: host.to_owned(),
                namespace,
                name,
            },
            default_branch: self.default_branch.unwrap_or_else(|| "main".into()),
            private: self.visibility.as_deref() != Some("public"),
            description: self.description,
            clone_url: self.http_url_to_repo,
            ssh_url: self.ssh_url_to_repo,
            web_url: self.web_url,
            updated_at: self.last_activity_at,
        }
    }
}

#[derive(Deserialize)]
struct GlCommitId {
    id: String,
}

#[derive(Deserialize)]
struct GlBranch {
    name: String,
    commit: GlCommitId,
    #[serde(default)]
    protected: bool,
}

#[derive(Deserialize)]
struct GlTag {
    name: String,
    commit: GlCommitId,
}

#[derive(Deserialize)]
struct GlCommitItem {
    id: String,
    message: String,
    author_name: String,
    author_email: String,
    authored_date: String,
    #[serde(default)]
    parent_ids: Vec<String>,
}

#[derive(Deserialize)]
struct GlTreeItem {
    id: String,
    path: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    mode: String,
}

#[derive(Deserialize)]
struct GlDiffItem {
    old_path: String,
    new_path: String,
    #[serde(default)]
    new_file: bool,
    #[serde(default)]
    renamed_file: bool,
    #[serde(default)]
    deleted_file: bool,
    #[serde(default)]
    diff: String,
}

#[derive(Deserialize)]
struct GlCompareResponse {
    #[serde(default)]
    diffs: Vec<GlDiffItem>,
}

#[derive(Deserialize)]
struct GlCommitCreated {
    id: String,
    #[serde(default)]
    web_url: Option<String>,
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
        assert!(recorded[0].url.contains("org%2Fteam%2Fgithunk/merge_requests"));
        assert!(recorded[0]
            .headers
            .iter()
            .any(|(k, v)| k == "PRIVATE-TOKEN" && v == "glpat_test_secret"));
    }

    #[test]
    fn pkce_oauth_url_exchange_and_refresh() {
        let transport = Arc::new(MockTransport::new(vec![
            ForgeHttpResponse {
                status: 200,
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

        let refreshed = futures::executor::block_on(
            provider.refresh_oauth_token("gitlab.com", "gl_oauth_refresh"),
        )
        .expect("refresh");
        assert_eq!(refreshed.access_token, "gl_oauth_access_2");
    }

    #[test]
    fn atomic_commit_single_request_and_conflict() {
        let transport = Arc::new(MockTransport::new(vec![
            ForgeHttpResponse {
                status: 201,
                body: r#"{"id":"gl_commit_111","web_url":"commit-111"}"#.into(),
            },
            ForgeHttpResponse {
                status: 400,
                body: r#"{"message":"You are attempting to update a file that has changed since last_commit_id"}"#.into(),
            },
        ]));
        let provider = GitLabForgeProvider::with_transport(
            Arc::clone(&transport) as Arc<dyn ForgeHttpTransport>,
        );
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
            assert!(recorded[0]
                .headers
                .iter()
                .any(|(k, v)| k == "Authorization" && v == "Bearer gl_oauth_bearer"));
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
                body: r#"{"username":"jarven","name":"Jarven","email":"jarven@corp.io","public_email":"pub@corp.io"}"#.into(),
            },
            ForgeHttpResponse {
                status: 200,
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
}

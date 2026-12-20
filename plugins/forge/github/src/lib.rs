use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use githunk_plugin_forge_api::http::{
    ForgeFuture, ForgeHttpRequest, ForgeHttpResponse, ForgeHttpTransport, HttpMethod,
    map_http_error,
};
use githunk_plugin_forge_api::{
    AtomicCommitRequest, AtomicCommitResult, AtomicFileAction, CiState, CiStatusSummary,
    CreateIssueRequest, CreatePrRequest, DeviceCodeChallenge, DevicePollOutcome, ForgeAuthMethod,
    ForgeBranch, ForgeCapabilities, ForgeComment, ForgeCommit, ForgeCompareFile, ForgeError,
    ForgeItemState, ForgeLabel, ForgeOAuthConfig, ForgeProvider, ForgeRepoRef,
    ForgeRepositorySummary, ForgeStateFilter, ForgeTag, ForgeTreeEntry, ForgeTreeEntryKind,
    ForgeUser, IssueDetail, IssueSummary, ListIssueQuery, ListPrQuery, OAuthTokenSet,
    PullRequestDetail, PullRequestSummary, ReviewDecision, SubmitReviewRequest,
    parse_git_remote_url, percent_encode_query,
};
use parking_lot::RwLock;
use serde::Deserialize;

const HTTPS_SCHEME: &str = "https";

/// Pluggable GitHub / GitHub Enterprise Server implementation of [`ForgeProvider`].
pub struct GitHubForgeProvider {
    transport: Arc<dyn ForgeHttpTransport>,
    tokens: Arc<RwLock<HashMap<String, String>>>,
    enterprise_hosts: Arc<RwLock<HashSet<String>>>,
    oauth_config: Arc<RwLock<Option<ForgeOAuthConfig>>>,
}

impl GitHubForgeProvider {
    pub const ID: &'static str = "github";
    pub const DEFAULT_HOST: &'static str = "github.com";
    pub const DEFAULT_SCOPES: &'static str = "repo read:user";

    #[cfg(not(target_family = "wasm"))]
    pub fn new() -> Self {
        Self::with_transport(Arc::new(githunk_plugin_forge_api::http::CurlHttpTransport::new()))
    }

    pub fn with_transport(transport: Arc<dyn ForgeHttpTransport>) -> Self {
        let default_oauth = option_env!("GITHUNK_GITHUB_OAUTH_CLIENT_ID")
            .filter(|id| !id.trim().is_empty())
            .map(|id| ForgeOAuthConfig {
                client_id: id.trim().to_owned(),
                scopes: vec!["repo".into(), "read:user".into()],
            });
        Self {
            transport,
            tokens: Arc::new(RwLock::new(HashMap::new())),
            enterprise_hosts: Arc::new(RwLock::new(HashSet::new())),
            oauth_config: Arc::new(RwLock::new(default_oauth)),
        }
    }

    /// Configures the GitHub OAuth App / GitHub App client ID used for Device Flow.
    pub fn set_oauth_config(&self, config: Option<ForgeOAuthConfig>) {
        *self.oauth_config.write() = config;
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
            format!("{HTTPS_SCHEME}://api.{}", Self::DEFAULT_HOST)
        } else {
            format!("{HTTPS_SCHEME}://{host}/api/v3")
        }
    }

    fn web_base_url(host: &str) -> String {
        format!("{HTTPS_SCHEME}://{host}")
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

    fn oauth_client_id(&self) -> Result<(String, String), ForgeError> {
        let guard = self.oauth_config.read();
        let Some(cfg) = guard.as_ref() else {
            return Err(ForgeError::Unsupported(
                "GitHub OAuth client_id is not configured; use Personal Access Token or configure OAuth client_id".into(),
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

    fn auth_method(&self, host: &str) -> ForgeAuthMethod {
        if self.oauth_config.read().is_some() {
            ForgeAuthMethod::DeviceFlow
        } else {
            ForgeAuthMethod::PatFallback {
                create_token_url: format!(
                    "{}/settings/tokens/new?description=GitHunk&scopes=repo,read:user",
                    Self::web_base_url(host)
                ),
            }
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

    fn register_custom_host(&self, host: &str) {
        self.add_enterprise_host(host);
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
        let base = Self::api_base_url(host);
        let headers = self.build_headers(host, false);
        let user_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/user"),
            headers: headers.clone(),
            body: None,
        };
        let emails_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/user/emails"),
            headers: headers.clone(),
            body: None,
        };
        let orgs_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/user/orgs?per_page=100"),
            headers,
            body: None,
        };
        let host_owned = host.to_owned();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let user_resp = transport.send(user_req).await?;
            let user: GhAuthenticatedUser = Self::parse_json(&host_owned, &user_resp)?;

            let mut emails = Vec::new();
            if let Some(primary) = user.email.filter(|e| !e.trim().is_empty()) {
                emails.push(primary.trim().to_ascii_lowercase());
            }
            if let Ok(emails_resp) = transport.send(emails_req).await
                && (200..300).contains(&emails_resp.status)
                && let Ok(list) = serde_json::from_str::<Vec<GhUserEmail>>(&emails_resp.body)
            {
                for entry in list {
                    let e = entry.email.trim().to_ascii_lowercase();
                    if !e.is_empty() && !emails.contains(&e) {
                        emails.push(e);
                    }
                }
            }

            let mut orgs = Vec::new();
            if let Ok(orgs_resp) = transport.send(orgs_req).await
                && (200..300).contains(&orgs_resp.status)
                && let Ok(list) = serde_json::from_str::<Vec<GhOrg>>(&orgs_resp.body)
            {
                for org in list {
                    let login = org.login.trim().to_ascii_lowercase();
                    if !login.is_empty() && !orgs.contains(&login) {
                        orgs.push(login);
                    }
                }
            }

            Ok(githunk_plugin_forge_api::ForgeUserIdentity {
                login: user.login,
                display_name: user.name,
                emails,
                orgs,
            })
        })
    }

    fn pr_fetch_refspec(&self, number: u64) -> String {
        format!("refs/pull/{number}/head")
    }

    // ---- OAuth 2.0 Device Flow ----

    fn start_device_flow(&self, host: &str) -> ForgeFuture<DeviceCodeChallenge> {
        let (client_id, scope) = match self.oauth_client_id() {
            Ok(pair) => pair,
            Err(err) => return Box::pin(async move { Err(err) }),
        };
        let body = format!(
            "client_id={}&scope={}",
            percent_encode_query(&client_id),
            percent_encode_query(&scope)
        );
        let request = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!("{}/login/device/code", Self::web_base_url(host)),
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
            let parsed: GhDeviceCodeResponse = Self::parse_json(&host, &response)?;
            Ok(DeviceCodeChallenge {
                device_code: parsed.device_code,
                user_code: parsed.user_code,
                verification_uri: parsed.verification_uri,
                expires_in_secs: parsed.expires_in,
                interval_secs: parsed.interval.max(5),
            })
        })
    }

    fn poll_device_flow(&self, host: &str, device_code: &str) -> ForgeFuture<DevicePollOutcome> {
        let (client_id, _) = match self.oauth_client_id() {
            Ok(pair) => pair,
            Err(err) => return Box::pin(async move { Err(err) }),
        };
        let body = format!(
            "client_id={}&device_code={}&grant_type={}",
            percent_encode_query(&client_id),
            percent_encode_query(device_code),
            percent_encode_query("urn:ietf:params:oauth:grant-type:device_code")
        );
        let request = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!("{}/login/oauth/access_token", Self::web_base_url(host)),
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
            let parsed: GhDevicePollResponse = Self::parse_json(&host, &response)?;
            if let Some(access_token) = parsed.access_token {
                return Ok(DevicePollOutcome::Authorized(OAuthTokenSet {
                    access_token,
                    refresh_token: parsed.refresh_token,
                    token_type: parsed.token_type.unwrap_or_else(|| "bearer".into()),
                    scope: parsed.scope,
                    expires_at_unix: parsed.expires_in.map(|secs| secs as i64),
                }));
            }
            match parsed.error.as_deref() {
                Some("authorization_pending") => Ok(DevicePollOutcome::Pending),
                Some("slow_down") => Ok(DevicePollOutcome::SlowDown {
                    next_interval_secs: parsed.interval.unwrap_or(10),
                }),
                Some("expired_token") => Ok(DevicePollOutcome::Expired),
                Some("access_denied") => Ok(DevicePollOutcome::Denied),
                other => Err(ForgeError::Protocol(format!(
                    "unexpected GitHub device flow response: {:?}",
                    other
                ))),
            }
        })
    }

    // ---- PR & Issues ----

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
                "{}/user/repos?sort=updated&page={page}&per_page={per_page}",
                Self::api_base_url(host)
            ),
            headers: self.build_headers(host, false),
            body: None,
        };
        let host_owned = host.to_owned();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let items: Vec<GhRepo> = Self::parse_json(&host_owned, &response)?;
            Ok(items
                .into_iter()
                .map(|r| r.into_summary(&host_owned))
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
                "{}/repos/{}/{}/commits/{}/check-runs",
                Self::api_base_url(&repo.host),
                repo.namespace,
                repo.name,
                percent_encode_query(git_ref)
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let parsed: GhCheckRunsResponse = Self::parse_json(&host, &response)?;
            let mut passed = 0u32;
            let mut failed = 0u32;
            let mut pending = 0u32;
            let mut target_url = None;
            for run in &parsed.check_runs {
                if target_url.is_none() {
                    target_url = run.html_url.clone();
                }
                if run.status != "completed" {
                    pending += 1;
                } else {
                    match run.conclusion.as_deref() {
                        Some("success" | "neutral" | "skipped") => passed += 1,
                        Some("failure" | "timed_out" | "action_required" | "cancelled") => {
                            failed += 1
                        }
                        _ => pending += 1,
                    }
                }
            }
            let state = if failed > 0 {
                CiState::Failure
            } else if pending > 0 {
                CiState::Pending
            } else if passed > 0 {
                CiState::Success
            } else {
                CiState::Unknown
            };
            Ok(CiStatusSummary {
                state,
                total_count: parsed.total_count,
                passed_count: passed,
                failed_count: failed,
                pending_count: pending,
                target_url,
            })
        })
    }

    // ---- Clone-less Virtual Workspace / Git Data API ----

    fn list_branches(&self, repo: &ForgeRepoRef) -> ForgeFuture<Vec<ForgeBranch>> {
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/repos/{}/{}/branches?per_page=100",
                Self::api_base_url(&repo.host),
                repo.namespace,
                repo.name
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let items: Vec<GhBranch> = Self::parse_json(&host, &response)?;
            Ok(items
                .into_iter()
                .map(|b| ForgeBranch {
                    name: b.name,
                    commit_sha: b.commit.sha,
                    is_protected: b.protected,
                })
                .collect())
        })
    }

    fn list_tags(&self, repo: &ForgeRepoRef) -> ForgeFuture<Vec<ForgeTag>> {
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/repos/{}/{}/tags?per_page=100",
                Self::api_base_url(&repo.host),
                repo.namespace,
                repo.name
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let items: Vec<GhTag> = Self::parse_json(&host, &response)?;
            Ok(items
                .into_iter()
                .map(|t| ForgeTag {
                    name: t.name,
                    commit_sha: t.commit.sha,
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
                "{}/repos/{}/{}/commits?sha={}&page={page}&per_page={per_page}",
                Self::api_base_url(&repo.host),
                repo.namespace,
                repo.name,
                percent_encode_query(git_ref)
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let items: Vec<GhCommitItem> = Self::parse_json(&host, &response)?;
            Ok(items
                .into_iter()
                .map(|c| ForgeCommit {
                    sha: c.sha,
                    message: c.commit.message,
                    author_name: c.commit.author.name,
                    author_email: c.commit.author.email,
                    timestamp: c.commit.author.date,
                    parents: c.parents.into_iter().map(|p| p.sha).collect(),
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
                "{}/repos/{}/{}/git/trees/{}?recursive=1",
                Self::api_base_url(&repo.host),
                repo.namespace,
                repo.name,
                percent_encode_query(tree_sha_or_ref)
            ),
            headers: self.build_headers(&repo.host, false),
            body: None,
        };
        let host = repo.host.clone();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(http_req).await?;
            let parsed: GhTreeResponse = Self::parse_json(&host, &response)?;
            Ok(parsed
                .tree
                .into_iter()
                .map(|e| ForgeTreeEntry {
                    path: e.path,
                    kind: match e.kind.as_str() {
                        "tree" => ForgeTreeEntryKind::Tree,
                        "commit" => ForgeTreeEntryKind::Submodule,
                        _ => ForgeTreeEntryKind::Blob,
                    },
                    sha: e.sha,
                    size: e.size,
                    mode: e.mode,
                })
                .collect())
        })
    }

    fn get_blob(&self, repo: &ForgeRepoRef, path: &str, git_ref: &str) -> ForgeFuture<String> {
        let mut headers = self.build_headers(&repo.host, false);
        for (k, v) in &mut headers {
            if k == "Accept" {
                *v = "application/vnd.github.raw+json".into();
            }
        }
        let encoded_path = path
            .split('/')
            .map(percent_encode_query)
            .collect::<Vec<_>>()
            .join("/");
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!(
                "{}/repos/{}/{}/contents/{encoded_path}?ref={}",
                Self::api_base_url(&repo.host),
                repo.namespace,
                repo.name,
                percent_encode_query(git_ref)
            ),
            headers,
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
                "{}/repos/{}/{}/compare/{}...{}",
                Self::api_base_url(&repo.host),
                repo.namespace,
                repo.name,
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
            let parsed: GhCompareResponse = Self::parse_json(&host, &response)?;
            Ok(parsed
                .files
                .into_iter()
                .map(|f| ForgeCompareFile {
                    path: f.filename,
                    previous_path: f.previous_filename,
                    status: f.status,
                    additions: f.additions,
                    deletions: f.deletions,
                    patch: f.patch,
                })
                .collect())
        })
    }

    fn commit_files_atomic(
        &self,
        repo: &ForgeRepoRef,
        request: AtomicCommitRequest,
    ) -> ForgeFuture<AtomicCommitResult> {
        let base = Self::api_base_url(&repo.host);
        let owner = repo.namespace.clone();
        let name = repo.name.clone();
        let host = repo.host.clone();
        let headers_json = self.build_headers(&repo.host, true);
        let transport = Arc::clone(&self.transport);

        Box::pin(async move {
            let mut tree_entries = Vec::with_capacity(request.actions.len());
            for action in request.actions {
                match action {
                    AtomicFileAction::Create { path, content }
                    | AtomicFileAction::Update { path, content } => {
                        let blob_req = ForgeHttpRequest {
                            method: HttpMethod::Post,
                            url: format!("{base}/repos/{owner}/{name}/git/blobs"),
                            headers: headers_json.clone(),
                            body: Some(
                                serde_json::json!({
                                    "content": content,
                                    "encoding": "utf-8",
                                })
                                .to_string(),
                            ),
                        };
                        let blob_resp = transport.send(blob_req).await?;
                        let blob: GhShaResponse = Self::parse_json(&host, &blob_resp)?;
                        tree_entries.push(serde_json::json!({
                            "path": path,
                            "mode": "100644",
                            "type": "blob",
                            "sha": blob.sha,
                        }));
                    }
                    AtomicFileAction::Delete { path } => {
                        tree_entries.push(serde_json::json!({
                            "path": path,
                            "mode": "100644",
                            "type": "blob",
                            "sha": serde_json::Value::Null,
                        }));
                    }
                }
            }

            let tree_req = ForgeHttpRequest {
                method: HttpMethod::Post,
                url: format!("{base}/repos/{owner}/{name}/git/trees"),
                headers: headers_json.clone(),
                body: Some(
                    serde_json::json!({
                        "base_tree": request.expected_parent_sha,
                        "tree": tree_entries,
                    })
                    .to_string(),
                ),
            };
            let tree_resp = transport.send(tree_req).await?;
            let tree: GhShaResponse = Self::parse_json(&host, &tree_resp)?;

            let commit_req = ForgeHttpRequest {
                method: HttpMethod::Post,
                url: format!("{base}/repos/{owner}/{name}/git/commits"),
                headers: headers_json.clone(),
                body: Some(
                    serde_json::json!({
                        "message": request.message,
                        "tree": tree.sha,
                        "parents": [request.expected_parent_sha],
                    })
                    .to_string(),
                ),
            };
            let commit_resp = transport.send(commit_req).await?;
            let commit: GhCommitCreated = Self::parse_json(&host, &commit_resp)?;

            let ref_req = ForgeHttpRequest {
                method: HttpMethod::Patch,
                url: format!(
                    "{base}/repos/{owner}/{name}/git/refs/heads/{}",
                    percent_encode_query(&request.branch)
                ),
                headers: headers_json,
                body: Some(
                    serde_json::json!({
                        "sha": commit.sha,
                        "force": false,
                    })
                    .to_string(),
                ),
            };
            let ref_resp = transport.send(ref_req).await?;
            if ref_resp.status == 422 || ref_resp.status == 409 {
                return Err(ForgeError::Conflict(format!(
                    "non-fast-forward update rejected on branch '{}': {}",
                    request.branch,
                    ref_resp.body.trim()
                )));
            }
            if !(200..300).contains(&ref_resp.status) {
                return Err(map_http_error(&host, &ref_resp));
            }

            Ok(AtomicCommitResult {
                commit_sha: commit.sha,
                tree_sha: Some(tree.sha),
                web_url: commit.html_url,
            })
        })
    }
}

#[derive(Deserialize)]
struct GhDeviceCodeResponse {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    #[serde(default)]
    interval: u64,
}

#[derive(Deserialize)]
struct GhDevicePollResponse {
    #[serde(default)]
    access_token: Option<String>,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    token_type: Option<String>,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    interval: Option<u64>,
}

#[derive(Deserialize)]
struct GhAuthenticatedUser {
    login: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    email: Option<String>,
}

#[derive(Deserialize)]
struct GhUserEmail {
    email: String,
}

#[derive(Deserialize)]
struct GhOrg {
    login: String,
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

#[derive(Deserialize)]
struct GhRepo {
    name: String,
    owner: GhUser,
    #[serde(default)]
    default_branch: String,
    #[serde(default)]
    private: bool,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    clone_url: String,
    #[serde(default)]
    ssh_url: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    updated_at: String,
}

impl GhRepo {
    fn into_summary(self, host: &str) -> ForgeRepositorySummary {
        ForgeRepositorySummary {
            repo: ForgeRepoRef {
                provider_id: GitHubForgeProvider::ID.to_owned(),
                host: host.to_owned(),
                namespace: self.owner.login,
                name: self.name,
            },
            default_branch: if self.default_branch.is_empty() {
                "main".into()
            } else {
                self.default_branch
            },
            private: self.private,
            description: self.description,
            clone_url: self.clone_url,
            ssh_url: self.ssh_url,
            web_url: self.html_url,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Deserialize)]
struct GhCheckRun {
    status: String,
    #[serde(default)]
    conclusion: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
}

#[derive(Deserialize)]
struct GhCheckRunsResponse {
    total_count: u32,
    #[serde(default)]
    check_runs: Vec<GhCheckRun>,
}

#[derive(Deserialize)]
struct GhShaRef {
    sha: String,
}

#[derive(Deserialize)]
struct GhBranch {
    name: String,
    commit: GhShaRef,
    #[serde(default)]
    protected: bool,
}

#[derive(Deserialize)]
struct GhTag {
    name: String,
    commit: GhShaRef,
}

#[derive(Deserialize)]
struct GhCommitAuthor {
    name: String,
    email: String,
    date: String,
}

#[derive(Deserialize)]
struct GhCommitDetail {
    message: String,
    author: GhCommitAuthor,
}

#[derive(Deserialize)]
struct GhCommitItem {
    sha: String,
    commit: GhCommitDetail,
    #[serde(default)]
    parents: Vec<GhShaRef>,
}

#[derive(Deserialize)]
struct GhTreeItem {
    path: String,
    #[serde(rename = "type")]
    kind: String,
    sha: String,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    mode: String,
}

#[derive(Deserialize)]
struct GhTreeResponse {
    #[serde(default)]
    tree: Vec<GhTreeItem>,
}

#[derive(Deserialize)]
struct GhCompareFile {
    filename: String,
    #[serde(default)]
    previous_filename: Option<String>,
    status: String,
    #[serde(default)]
    additions: u32,
    #[serde(default)]
    deletions: u32,
    #[serde(default)]
    patch: Option<String>,
}

#[derive(Deserialize)]
struct GhCompareResponse {
    #[serde(default)]
    files: Vec<GhCompareFile>,
}

#[derive(Deserialize)]
struct GhShaResponse {
    sha: String,
}

#[derive(Deserialize)]
struct GhCommitCreated {
    sha: String,
    #[serde(default)]
    html_url: Option<String>,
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
        assert!(recorded[0]
            .headers
            .iter()
            .any(|(k, v)| k == "Authorization" && v == "Bearer ghp_test_token"));
    }

    #[test]
    fn device_flow_start_and_poll_outcomes() {
        let transport = Arc::new(MockTransport::new(vec![
            ForgeHttpResponse {
                status: 200,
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
                body: r#"{ "error": "authorization_pending" }"#.into(),
            },
            ForgeHttpResponse {
                status: 200,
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
        assert_eq!(provider.auth_method("github.com"), ForgeAuthMethod::DeviceFlow);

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
                body: r#"{"sha":"blob_aaa"}"#.into(),
            },
            // 2. create tree
            ForgeHttpResponse {
                status: 201,
                body: r#"{"sha":"tree_bbb"}"#.into(),
            },
            // 3. create commit
            ForgeHttpResponse {
                status: 201,
                body: r#"{"sha":"commit_ccc","html_url":"commit-url"}"#.into(),
            },
            // 4. patch ref succeeds
            ForgeHttpResponse {
                status: 200,
                body: r#"{"ref":"refs/heads/main"}"#.into(),
            },
            // Second attempt: conflict on ref update
            ForgeHttpResponse {
                status: 201,
                body: r#"{"sha":"tree_ddd"}"#.into(),
            },
            ForgeHttpResponse {
                status: 201,
                body: r#"{"sha":"commit_eee"}"#.into(),
            },
            ForgeHttpResponse {
                status: 422,
                body: r#"{"message":"Update is not a fast forward"}"#.into(),
            },
        ]));
        let provider = GitHubForgeProvider::with_transport(
            Arc::clone(&transport) as Arc<dyn ForgeHttpTransport>,
        );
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
                body: r#"{"login":"jarven97","name":"Jarven","email":"me@personal.dev"}"#.into(),
            },
            ForgeHttpResponse {
                status: 200,
                body: r#"[{"email":"work@acme.io"},{"email":"me@personal.dev"}]"#.into(),
            },
            ForgeHttpResponse {
                status: 200,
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
}

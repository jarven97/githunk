use std::sync::Arc;

use githunk_plugin_forge_api::http::{ForgeFuture, ForgeHttpResponse, ForgeHttpTransport};
use githunk_plugin_forge_api::{
    AtomicCommitRequest, AtomicCommitResult, CiStatusSummary, CreateIssueRequest, CreatePrRequest,
    DeviceCodeChallenge, DevicePollOutcome, ForgeAllCommitsPage, ForgeAuthMethod, ForgeBranch,
    ForgeCapabilities, ForgeCommit, ForgeCompareFile, ForgeError, ForgeOAuthConfig, ForgeProvider,
    ForgeProviderState, ForgeRepoRef, ForgeRepositorySummary, ForgeTag, ForgeTreeEntry,
    IssueDetail, IssueSummary, ListIssueQuery, ListPrQuery, PullRequestDetail, PullRequestSummary,
    SubmitReviewRequest, parse_forge_json, parse_git_remote_url,
};
use serde::Deserialize;

mod auth;
mod dto;
mod git_data;
mod pr_issue;
mod pr_review;
#[cfg(test)]
mod pr_review_tests;
#[cfg(test)]
mod tests;

const HTTPS_SCHEME: &str = "https";

/// Pluggable GitHub / GitHub Enterprise Server implementation of [`ForgeProvider`].
pub struct GitHubForgeProvider {
    pub(crate) transport: Arc<dyn ForgeHttpTransport>,
    state: ForgeProviderState,
}

impl GitHubForgeProvider {
    pub const ID: &'static str = "github";
    pub const DEFAULT_HOST: &'static str = "github.com";
    pub const DEFAULT_SCOPES: &'static str = "repo read:user";

    #[cfg(not(target_family = "wasm"))]
    pub fn new() -> Self {
        Self::with_transport(Arc::new(
            githunk_plugin_forge_api::http::CurlHttpTransport::new(),
        ))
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
            state: ForgeProviderState::new(default_oauth),
        }
    }

    /// Configures the GitHub OAuth App / GitHub App client ID used for Device Flow.
    pub fn set_oauth_config(&self, config: Option<ForgeOAuthConfig>) {
        self.state.set_oauth_config(config);
    }

    /// Registers an additional GitHub Enterprise Server host (e.g. `"git.corp.local"`).
    pub fn add_enterprise_host(&self, host: impl Into<String>) {
        self.state.add_custom_host(host);
    }

    pub(crate) fn api_base_url(host: &str) -> String {
        if host.eq_ignore_ascii_case(Self::DEFAULT_HOST) {
            format!("{HTTPS_SCHEME}://api.{}", Self::DEFAULT_HOST)
        } else {
            format!("{HTTPS_SCHEME}://{host}/api/v3")
        }
    }

    pub(crate) fn graphql_base_url(host: &str) -> String {
        if host.eq_ignore_ascii_case(Self::DEFAULT_HOST) {
            format!("{HTTPS_SCHEME}://api.{}/graphql", Self::DEFAULT_HOST)
        } else {
            format!("{HTTPS_SCHEME}://{host}/api/graphql")
        }
    }

    pub(crate) fn web_base_url(host: &str) -> String {
        format!("{HTTPS_SCHEME}://{host}")
    }

    pub(crate) fn build_headers(&self, host: &str, has_json_body: bool) -> Vec<(String, String)> {
        let mut headers = vec![
            ("Accept".into(), "application/vnd.github+json".into()),
            ("X-GitHub-Api-Version".into(), "2022-11-28".into()),
            ("User-Agent".into(), "GitHunk".into()),
        ];
        if has_json_body {
            headers.push(("Content-Type".into(), "application/json".into()));
        }
        if let Some(token) = self.state.token(host) {
            headers.push(("Authorization".into(), format!("Bearer {token}")));
        }
        headers
    }

    fn parse_json<T: for<'de> Deserialize<'de>>(
        host: &str,
        response: &ForgeHttpResponse,
    ) -> Result<T, ForgeError> {
        parse_forge_json("GitHub", host, response)
    }

    pub(crate) fn oauth_client_id(&self) -> Result<(String, String), ForgeError> {
        self.state.oauth_client_id("GitHub", Self::DEFAULT_SCOPES)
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

    fn default_host(&self) -> &'static str {
        Self::DEFAULT_HOST
    }

    fn icon_path(&self) -> Option<&'static str> {
        Some("icons/github.svg")
    }

    fn brand_color(&self) -> githunk_plugin_forge_api::ForgeBrandColor {
        githunk_plugin_forge_api::ForgeBrandColor::Purple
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

    fn issues_endpoint_includes_prs(&self) -> bool {
        true
    }

    fn supports_cross_fork_owner_ref(&self) -> bool {
        true
    }

    fn auth_method(&self, host: &str) -> ForgeAuthMethod {
        if self.state.has_oauth_config() {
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
        let matched = parsed.host == Self::DEFAULT_HOST || self.state.has_custom_host(&parsed.host);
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
        self.state.set_token(host, token);
    }

    fn has_token(&self, host: &str) -> bool {
        self.state.has_token(host)
    }

    fn get_current_user(
        &self,
        host: &str,
    ) -> ForgeFuture<githunk_plugin_forge_api::ForgeUserIdentity> {
        self.get_current_user_impl(host)
    }

    fn pr_fetch_refspec(&self, number: u64) -> String {
        format!("refs/pull/{number}/head")
    }

    fn start_device_flow(&self, host: &str) -> ForgeFuture<DeviceCodeChallenge> {
        self.start_device_flow_impl(host)
    }

    fn poll_device_flow(&self, host: &str, device_code: &str) -> ForgeFuture<DevicePollOutcome> {
        self.poll_device_flow_impl(host, device_code)
    }

    fn list_pull_requests(
        &self,
        repo: &ForgeRepoRef,
        query: ListPrQuery,
    ) -> ForgeFuture<Vec<PullRequestSummary>> {
        self.list_pull_requests_impl(repo, query)
    }

    fn get_pull_request(&self, repo: &ForgeRepoRef, number: u64) -> ForgeFuture<PullRequestDetail> {
        self.get_pull_request_impl(repo, number)
    }

    fn create_pull_request(
        &self,
        repo: &ForgeRepoRef,
        request: CreatePrRequest,
    ) -> ForgeFuture<PullRequestSummary> {
        self.create_pull_request_impl(repo, request)
    }

    fn submit_review(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
        request: SubmitReviewRequest,
    ) -> ForgeFuture<()> {
        self.submit_review_impl(repo, number, request)
    }

    fn get_pull_request_review_data(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
    ) -> ForgeFuture<githunk_plugin_forge_api::PrReviewData> {
        self.get_pull_request_review_data_impl(repo, number)
    }

    fn reply_to_review_thread(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
        root_comment_id: &str,
        body: &str,
    ) -> ForgeFuture<githunk_plugin_forge_api::PrReviewComment> {
        self.reply_to_review_thread_impl(repo, number, root_comment_id, body)
    }

    fn set_review_thread_resolved(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
        thread_id: &str,
        resolved: bool,
    ) -> ForgeFuture<()> {
        self.set_review_thread_resolved_impl(repo, number, thread_id, resolved)
    }

    fn set_pull_request_file_viewed(
        &self,
        repo: &ForgeRepoRef,
        pr_node_id: &str,
        path: &str,
        viewed: bool,
    ) -> ForgeFuture<()> {
        self.set_pull_request_file_viewed_impl(repo, pr_node_id, path, viewed)
    }

    fn list_pull_request_commits(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
    ) -> ForgeFuture<Vec<githunk_plugin_forge_api::PrCommitSummary>> {
        self.list_pull_request_commits_impl(repo, number)
    }

    fn get_commit_changed_files(
        &self,
        repo: &ForgeRepoRef,
        sha: &str,
    ) -> ForgeFuture<Vec<githunk_plugin_forge_api::PrChangedFile>> {
        self.get_commit_changed_files_impl(repo, sha)
    }

    fn list_recent_commit_authors(
        &self,
        repo: &ForgeRepoRef,
    ) -> ForgeFuture<Vec<githunk_plugin_forge_api::CommitAuthorHint>> {
        self.list_recent_commit_authors_impl(repo)
    }

    fn list_issues(
        &self,
        repo: &ForgeRepoRef,
        query: ListIssueQuery,
    ) -> ForgeFuture<Vec<IssueSummary>> {
        self.list_issues_impl(repo, query)
    }

    fn get_issue(&self, repo: &ForgeRepoRef, number: u64) -> ForgeFuture<IssueDetail> {
        self.get_issue_impl(repo, number)
    }

    fn create_issue(
        &self,
        repo: &ForgeRepoRef,
        request: CreateIssueRequest,
    ) -> ForgeFuture<IssueSummary> {
        self.create_issue_impl(repo, request)
    }

    fn create_pull_request_comment(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
        body: &str,
    ) -> ForgeFuture<githunk_plugin_forge_api::ForgeComment> {
        self.create_issue_comment_impl(repo, number, body)
    }

    fn create_issue_comment(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
        body: &str,
    ) -> ForgeFuture<githunk_plugin_forge_api::ForgeComment> {
        self.create_issue_comment_impl(repo, number, body)
    }

    fn list_mentionable_users(
        &self,
        repo: &ForgeRepoRef,
    ) -> ForgeFuture<Vec<githunk_plugin_forge_api::ForgeUser>> {
        self.list_mentionable_users_impl(repo)
    }

    fn get_repository(&self, repo: &ForgeRepoRef) -> ForgeFuture<ForgeRepositorySummary> {
        self.get_repository_impl(repo)
    }

    fn list_user_repositories(
        &self,
        host: &str,
        page: u32,
        per_page: u32,
    ) -> ForgeFuture<Vec<ForgeRepositorySummary>> {
        self.list_user_repositories_impl(host, page, per_page)
    }

    fn get_branch_ci_status(
        &self,
        repo: &ForgeRepoRef,
        git_ref: &str,
    ) -> ForgeFuture<CiStatusSummary> {
        self.get_branch_ci_status_impl(repo, git_ref)
    }

    fn list_branches(&self, repo: &ForgeRepoRef) -> ForgeFuture<Vec<ForgeBranch>> {
        self.list_branches_impl(repo)
    }

    fn list_tags(&self, repo: &ForgeRepoRef) -> ForgeFuture<Vec<ForgeTag>> {
        self.list_tags_impl(repo)
    }

    fn list_commits(
        &self,
        repo: &ForgeRepoRef,
        git_ref: &str,
        page: u32,
        per_page: u32,
    ) -> ForgeFuture<Vec<ForgeCommit>> {
        self.list_commits_impl(repo, git_ref, page, per_page)
    }

    fn list_all_commits(
        &self,
        repo: &ForgeRepoRef,
        cursor: Option<&str>,
        per_page: u32,
    ) -> ForgeFuture<ForgeAllCommitsPage> {
        self.list_all_commits_impl(repo, cursor, per_page)
    }

    fn get_tree(
        &self,
        repo: &ForgeRepoRef,
        tree_sha_or_ref: &str,
    ) -> ForgeFuture<Vec<ForgeTreeEntry>> {
        self.get_tree_impl(repo, tree_sha_or_ref)
    }

    fn get_blob(&self, repo: &ForgeRepoRef, path: &str, git_ref: &str) -> ForgeFuture<String> {
        self.get_blob_impl(repo, path, git_ref)
    }

    fn compare_commits(
        &self,
        repo: &ForgeRepoRef,
        base: &str,
        head: &str,
    ) -> ForgeFuture<Vec<ForgeCompareFile>> {
        self.compare_commits_impl(repo, base, head)
    }

    fn commit_files_atomic(
        &self,
        repo: &ForgeRepoRef,
        request: AtomicCommitRequest,
    ) -> ForgeFuture<AtomicCommitResult> {
        self.commit_files_atomic_impl(repo, request)
    }
}

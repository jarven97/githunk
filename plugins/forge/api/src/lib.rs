pub mod accounts;
pub mod auth;
pub mod autolink;
pub mod http;
pub mod http_log;
pub mod pr_review;
pub mod provider_helpers;
pub mod remote_url;
pub mod types;

use std::rc::Rc;

pub use accounts::{
    AccountAuthStatus, AccountMatchReason, ForgeAccountRecord, ForgePluginConfig,
    ForgeUserIdentity, ResolvedForgeAccount, account_matches_owner_or_org,
    parse_git_config_user_email, read_git_user_email, resolve_account_for_repo,
    sort_accounts_for_repo_picker,
};
pub use auth::{
    DeviceCodeChallenge, DevicePollOutcome, ForgeAuthMethod, ForgeOAuthConfig, OAuthTokenSet,
    PkceChallenge, current_unix_timestamp, expires_at_unix_from_ttl, percent_encode_query,
    secret_key_for_account,
};
pub use autolink::{
    AutolinkRule, AutolinkSpan, AutolinkTarget, branch_name_for_issue, find_pr_template_path,
    parse_autolinks,
};
pub use http::{ForgeFuture, ForgeHttpRequest, ForgeHttpResponse, ForgeHttpTransport, HttpMethod};
pub use pr_review::*;
pub use provider_helpers::{ForgeProviderState, paginate_numbered_pages, parse_forge_json};
pub use remote_url::{ParsedGitRemote, parse_git_remote_url};
pub use types::*;

/// Pluggable Git forge backend (e.g. GitHub, GitLab, or self-hosted instances)
/// providing OAuth authentication, Pull/Merge Requests, Issues, CI status, and
/// clone-less Git Data API operations over a unified async contract.
pub trait ForgeProvider: 'static {
    /// Stable unique provider identifier (e.g. `"github"`, `"gitlab"`).
    fn id(&self) -> &'static str;

    /// Human-readable display name (e.g. `"GitHub"`, `"GitLab"`).
    fn display_name(&self) -> &'static str;

    /// Canonical public host name for this provider (e.g. `"github.com"`, `"gitlab.com"`).
    /// Returns `""` for providers without a single public SaaS host.
    fn default_host(&self) -> &'static str {
        ""
    }

    /// Optional SVG icon asset path representing this provider (e.g. `"icons/github.svg"`).
    fn icon_path(&self) -> Option<&'static str> {
        None
    }

    /// Brand accent color hint used for default virtual workspace labels.
    fn brand_color(&self) -> ForgeBrandColor {
        ForgeBrandColor::Purple
    }

    /// Feature flags describing what this forge supports.
    fn capabilities(&self) -> ForgeCapabilities;

    /// Returns `true` when Merge Requests use `!123` reference syntax (GitLab-style)
    /// rather than sharing `#123` with Issues (GitHub-style).
    fn uses_bang_mr_reference(&self) -> bool {
        false
    }

    /// Returns `true` when the provider's issues list endpoint includes pull requests
    /// in its `per_page` window and filters them out client-side (GitHub REST v3).
    fn issues_endpoint_includes_prs(&self) -> bool {
        false
    }

    /// Returns `true` when `compare_commits` supports cross-fork `owner:sha` head
    /// specifiers against the base repository (GitHub-compatible hosts).
    fn supports_cross_fork_owner_ref(&self) -> bool {
        false
    }

    /// Builds the browser URL for an issue reference on `target_repo` (defaults to `repo.full_name()`).
    fn issue_web_url(&self, repo: &ForgeRepoRef, target_repo: &str, number: u64) -> String {
        format!("https://{}/{target_repo}/issues/{number}", repo.host)
    }

    /// Builds the browser URL for a pull/merge request reference on `target_repo`.
    fn pull_request_web_url(&self, repo: &ForgeRepoRef, target_repo: &str, number: u64) -> String {
        format!("https://{}/{target_repo}/pull/{number}", repo.host)
    }

    /// Builds the browser URL for viewing a commit SHA on `repo`.
    fn commit_web_url(&self, repo: &ForgeRepoRef, oid_hex: &str) -> String {
        format!(
            "https://{}/{}/commit/{oid_hex}",
            repo.host,
            repo.full_name()
        )
    }

    /// Builds the browser URL for viewing a branch on `repo`.
    fn branch_web_url(&self, repo: &ForgeRepoRef, branch: &str) -> String {
        format!("https://{}/{}/tree/{branch}", repo.host, repo.full_name())
    }

    /// Builds the browser URL for viewing a tag on `repo`.
    fn tag_web_url(&self, repo: &ForgeRepoRef, tag: &str) -> String {
        format!(
            "https://{}/{}/releases/tag/{tag}",
            repo.host,
            repo.full_name()
        )
    }

    /// Preferred authentication flow for `host`.
    fn auth_method(&self, host: &str) -> ForgeAuthMethod;

    /// Returns `Some(ForgeRepoRef)` if this provider handles `remote_url`.
    fn match_remote(&self, remote_url: &str) -> Option<ForgeRepoRef>;

    /// Registers a self-hosted / enterprise domain so `match_remote` recognizes it.
    fn register_custom_host(&self, _host: &str) {}

    /// Configures or clears the API access token for `host` in memory.
    fn set_token(&self, host: &str, token: Option<String>);

    /// Returns whether an access token is currently configured for `host`.
    fn has_token(&self, host: &str) -> bool;

    /// Fetches the authenticated user's identity (login, emails, orgs/groups) for `host`.
    fn get_current_user(&self, host: &str) -> ForgeFuture<ForgeUserIdentity> {
        let host = host.to_owned();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "get_current_user not supported for {host}"
            )))
        })
    }

    /// Returns the Git refspec used to fetch PR/MR `number` locally.
    fn pr_fetch_refspec(&self, number: u64) -> String {
        format!("refs/pull/{number}/head")
    }

    /// Username paired with an OAuth/PAT token for ephemeral HTTPS Git transport
    /// authentication (`x-access-token` for GitHub, `oauth2` for GitLab).
    fn http_git_username(&self) -> &'static str {
        "x-access-token"
    }

    // ---- OAuth 2.0 Flows ----

    fn start_device_flow(&self, host: &str) -> ForgeFuture<DeviceCodeChallenge> {
        let host = host.to_owned();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "device flow not supported for {host}"
            )))
        })
    }

    fn poll_device_flow(&self, host: &str, _device_code: &str) -> ForgeFuture<DevicePollOutcome> {
        let host = host.to_owned();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "device flow not supported for {host}"
            )))
        })
    }

    fn build_pkce_authorize_url(
        &self,
        _host: &str,
        _redirect_uri: &str,
        _pkce: &PkceChallenge,
    ) -> Result<String, ForgeError> {
        Err(ForgeError::Unsupported("PKCE flow not supported".into()))
    }

    fn exchange_pkce_code(
        &self,
        host: &str,
        _redirect_uri: &str,
        _code: &str,
        _verifier: &str,
    ) -> ForgeFuture<OAuthTokenSet> {
        let host = host.to_owned();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "PKCE token exchange not supported for {host}"
            )))
        })
    }

    fn refresh_oauth_token(&self, host: &str, _refresh_token: &str) -> ForgeFuture<OAuthTokenSet> {
        let host = host.to_owned();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "OAuth token refresh not supported for {host}"
            )))
        })
    }

    // ---- PR / MR & Issues ----

    fn list_pull_requests(
        &self,
        repo: &ForgeRepoRef,
        query: ListPrQuery,
    ) -> ForgeFuture<Vec<PullRequestSummary>>;

    fn get_pull_request(&self, repo: &ForgeRepoRef, number: u64) -> ForgeFuture<PullRequestDetail>;

    fn create_pull_request(
        &self,
        repo: &ForgeRepoRef,
        request: CreatePrRequest,
    ) -> ForgeFuture<PullRequestSummary>;

    fn submit_review(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
        request: SubmitReviewRequest,
    ) -> ForgeFuture<()>;

    fn get_pull_request_review_data(
        &self,
        repo: &ForgeRepoRef,
        _number: u64,
    ) -> ForgeFuture<PrReviewData> {
        let host = repo.host.clone();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "get_pull_request_review_data not supported for {host}"
            )))
        })
    }

    fn reply_to_review_thread(
        &self,
        repo: &ForgeRepoRef,
        _number: u64,
        _root_comment_id: &str,
        _body: &str,
    ) -> ForgeFuture<PrReviewComment> {
        let host = repo.host.clone();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "reply_to_review_thread not supported for {host}"
            )))
        })
    }

    fn set_review_thread_resolved(
        &self,
        repo: &ForgeRepoRef,
        _number: u64,
        _thread_id: &str,
        _resolved: bool,
    ) -> ForgeFuture<()> {
        let host = repo.host.clone();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "set_review_thread_resolved not supported for {host}"
            )))
        })
    }

    fn set_pull_request_file_viewed(
        &self,
        repo: &ForgeRepoRef,
        _pr_node_id: &str,
        _path: &str,
        _viewed: bool,
    ) -> ForgeFuture<()> {
        let host = repo.host.clone();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "set_pull_request_file_viewed not supported for {host}"
            )))
        })
    }

    fn list_pull_request_commits(
        &self,
        _repo: &ForgeRepoRef,
        _number: u64,
    ) -> ForgeFuture<Vec<PrCommitSummary>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn get_commit_changed_files(
        &self,
        repo: &ForgeRepoRef,
        _sha: &str,
    ) -> ForgeFuture<Vec<PrChangedFile>> {
        let host = repo.host.clone();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "get_commit_changed_files not supported for {host}"
            )))
        })
    }

    fn list_recent_commit_authors(
        &self,
        _repo: &ForgeRepoRef,
    ) -> ForgeFuture<Vec<CommitAuthorHint>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn list_issues(
        &self,
        repo: &ForgeRepoRef,
        query: ListIssueQuery,
    ) -> ForgeFuture<Vec<IssueSummary>>;

    fn get_issue(&self, repo: &ForgeRepoRef, number: u64) -> ForgeFuture<IssueDetail>;

    fn create_issue(
        &self,
        repo: &ForgeRepoRef,
        request: CreateIssueRequest,
    ) -> ForgeFuture<IssueSummary>;

    fn create_pull_request_comment(
        &self,
        repo: &ForgeRepoRef,
        _number: u64,
        _body: &str,
    ) -> ForgeFuture<ForgeComment> {
        let host = repo.host.clone();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "create_pull_request_comment not supported for {host}"
            )))
        })
    }

    fn create_issue_comment(
        &self,
        repo: &ForgeRepoRef,
        _number: u64,
        _body: &str,
    ) -> ForgeFuture<ForgeComment> {
        let host = repo.host.clone();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "create_issue_comment not supported for {host}"
            )))
        })
    }

    fn list_mentionable_users(&self, _repo: &ForgeRepoRef) -> ForgeFuture<Vec<ForgeUser>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    // ---- Account Repositories & CI ----

    fn get_repository(&self, repo: &ForgeRepoRef) -> ForgeFuture<ForgeRepositorySummary> {
        let host = repo.host.clone();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "get_repository not supported for {host}"
            )))
        })
    }

    fn list_user_repositories(
        &self,
        host: &str,
        _page: u32,
        _per_page: u32,
    ) -> ForgeFuture<Vec<ForgeRepositorySummary>> {
        let host = host.to_owned();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "list_user_repositories not supported for {host}"
            )))
        })
    }

    fn get_branch_ci_status(
        &self,
        repo: &ForgeRepoRef,
        _git_ref: &str,
    ) -> ForgeFuture<CiStatusSummary> {
        let host = repo.host.clone();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "CI status not supported for {host}"
            )))
        })
    }

    // ---- Clone-less Virtual Workspace / Git Data API ----

    fn list_branches(&self, repo: &ForgeRepoRef) -> ForgeFuture<Vec<ForgeBranch>> {
        let host = repo.host.clone();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "list_branches not supported for {host}"
            )))
        })
    }

    fn list_tags(&self, repo: &ForgeRepoRef) -> ForgeFuture<Vec<ForgeTag>> {
        let host = repo.host.clone();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "list_tags not supported for {host}"
            )))
        })
    }

    fn list_commits(
        &self,
        repo: &ForgeRepoRef,
        _git_ref: &str,
        _page: u32,
        _per_page: u32,
    ) -> ForgeFuture<Vec<ForgeCommit>> {
        let host = repo.host.clone();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "list_commits not supported for {host}"
            )))
        })
    }

    /// Fetches a page of commits across all (or active recent) branches of `repo`.
    ///
    /// Providers with an efficient multi-branch endpoint (such as GitHub GraphQL
    /// v4 when authenticated, or GitLab REST `all=true&pagination=keyset`)
    /// override this method; others return [`ForgeError::Unsupported`] so callers
    /// can fall back to per-branch `list_commits`.
    fn list_all_commits(
        &self,
        repo: &ForgeRepoRef,
        _cursor: Option<&str>,
        _per_page: u32,
    ) -> ForgeFuture<ForgeAllCommitsPage> {
        let host = repo.host.clone();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "list_all_commits not supported for {host}"
            )))
        })
    }

    fn get_tree(
        &self,
        repo: &ForgeRepoRef,
        _tree_sha_or_ref: &str,
    ) -> ForgeFuture<Vec<ForgeTreeEntry>> {
        let host = repo.host.clone();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "get_tree not supported for {host}"
            )))
        })
    }

    fn get_blob(&self, repo: &ForgeRepoRef, _path: &str, _git_ref: &str) -> ForgeFuture<String> {
        let host = repo.host.clone();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "get_blob not supported for {host}"
            )))
        })
    }

    fn compare_commits(
        &self,
        repo: &ForgeRepoRef,
        _base: &str,
        _head: &str,
    ) -> ForgeFuture<Vec<ForgeCompareFile>> {
        let host = repo.host.clone();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "compare_commits not supported for {host}"
            )))
        })
    }

    fn commit_files_atomic(
        &self,
        repo: &ForgeRepoRef,
        _request: AtomicCommitRequest,
    ) -> ForgeFuture<AtomicCommitResult> {
        let host = repo.host.clone();
        Box::pin(async move {
            Err(ForgeError::Unsupported(format!(
                "commit_files_atomic not supported for {host}"
            )))
        })
    }
}

/// A resolved Forge remote entry associating a Git remote name (e.g. `"origin"`,
/// `"upstream"`) with its matched [`ForgeProvider`] and [`ForgeRepoRef`].
#[derive(Clone)]
pub struct ResolvedForgeRemote {
    pub remote_name: String,
    pub provider: Rc<dyn ForgeProvider>,
    pub repo: ForgeRepoRef,
}

/// Registry held by `AppShell` that matches repository remotes against all
/// host-registered [`ForgeProvider`] plugins.
#[derive(Default)]
pub struct ForgeRegistry {
    providers: Vec<Rc<dyn ForgeProvider>>,
}

impl ForgeRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, provider: Rc<dyn ForgeProvider>) {
        if let Some(existing) = self.providers.iter_mut().find(|p| p.id() == provider.id()) {
            *existing = provider;
        } else {
            self.providers.push(provider);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.providers.is_empty()
    }

    pub fn providers(&self) -> &[Rc<dyn ForgeProvider>] {
        &self.providers
    }

    pub fn provider(&self, id: &str) -> Option<Rc<dyn ForgeProvider>> {
        self.providers.iter().find(|p| p.id() == id).cloned()
    }

    /// Matches a single remote URL against registered providers in registration order.
    pub fn resolve_remote(
        &self,
        remote_url: &str,
    ) -> Option<(Rc<dyn ForgeProvider>, ForgeRepoRef)> {
        for provider in &self.providers {
            if let Some(repo_ref) = provider.match_remote(remote_url) {
                return Some((Rc::clone(provider), repo_ref));
            }
        }
        None
    }

    /// Resolves all matching remotes from a repository's remote list.
    /// `"origin"` is placed first when present; remaining remotes keep their input order.
    pub fn resolve_all_remotes<'a, I>(&self, remotes: I) -> Vec<ResolvedForgeRemote>
    where
        I: IntoIterator<Item = (&'a str, &'a str)>,
    {
        let mut origin_entries = Vec::new();
        let mut other_entries = Vec::new();
        let mut seen = std::collections::HashSet::new();

        for (name, url) in remotes {
            if let Some((provider, repo)) = self.resolve_remote(url) {
                let dedup_key = (
                    name.to_owned(),
                    provider.id().to_owned(),
                    repo.host.clone(),
                    repo.full_name(),
                );
                if !seen.insert(dedup_key) {
                    continue;
                }
                let entry = ResolvedForgeRemote {
                    remote_name: name.to_owned(),
                    provider,
                    repo,
                };
                if name == "origin" {
                    origin_entries.push(entry);
                } else {
                    other_entries.push(entry);
                }
            }
        }

        origin_entries.extend(other_entries);
        origin_entries
    }

    /// Resolves the first matching remote from a repository's remote list,
    /// preferring `"origin"` when present.
    pub fn resolve_remotes<'a, I>(
        &self,
        remotes: I,
    ) -> Option<(Rc<dyn ForgeProvider>, ForgeRepoRef)>
    where
        I: IntoIterator<Item = (&'a str, &'a str)>,
    {
        let mut fallback: Option<(Rc<dyn ForgeProvider>, ForgeRepoRef)> = None;
        for (name, url) in remotes {
            if let Some(found) = self.resolve_remote(url) {
                if name == "origin" {
                    return Some(found);
                }
                if fallback.is_none() {
                    fallback = Some(found);
                }
            }
        }
        fallback
    }
}

/// Pure, zero-UI cross-plugin contract trait enabling other plugins (for
/// example an AI Review or Issue Tracker plugin) to query active Forge
/// repository metadata via [`ForgeContextKey`] self-registration/discovery
/// without depending on `githunk-plugin-forge-ui` or `githunk-workbench`.
pub trait ForgeContextProvider: 'static {
    /// Resolves the active repository's remotes to a matched [`ForgeRepoRef`].
    fn resolve_repo_for_remotes(&self, remotes: &[(String, String)]) -> Option<ForgeRepoRef>;

    /// Lists human-readable names of registered Forge providers (e.g. GitHub, GitLab).
    fn provider_names(&self) -> Vec<String>;
}

/// Strongly-typed [`githunk_plugin_core::ServiceKey`] binding
/// [`ForgeContextProvider`] in [`githunk_plugin_core::ServiceRegistry`].
///
/// Downstream plugins (e.g. an AI Review or Issue Tracker plugin) only need to
/// depend on `githunk-plugin-forge-api` and look up `ctx.service::<ForgeContextKey>()`
/// — no dependency on `githunk-plugin-forge-ui` and no manual wiring in `apps/desktop`
/// or `apps/web`.
pub struct ForgeContextKey;

impl githunk_plugin_core::ServiceKey for ForgeContextKey {
    type Service = dyn ForgeContextProvider;
}

#[cfg(test)]
mod service_key_tests {
    use super::*;
    use std::rc::Rc;

    struct StubForgeContext;

    impl ForgeContextProvider for StubForgeContext {
        fn resolve_repo_for_remotes(&self, _remotes: &[(String, String)]) -> Option<ForgeRepoRef> {
            None
        }

        fn provider_names(&self) -> Vec<String> {
            vec!["GitHub".to_owned()]
        }
    }

    #[test]
    fn forge_context_key_roundtrips_via_service_registry_without_forge_ui() {
        let registry = githunk_plugin_core::ServiceRegistry::new();
        assert!(registry.get::<ForgeContextKey>().is_none());

        registry.provide::<ForgeContextKey>(Rc::new(StubForgeContext));
        let found = registry
            .get::<ForgeContextKey>()
            .expect("ForgeContextKey should resolve after self-registration");
        assert_eq!(found.provider_names(), vec!["GitHub".to_owned()]);
    }

    struct PrefixProvider {
        id: &'static str,
        host: &'static str,
    }

    impl ForgeProvider for PrefixProvider {
        fn id(&self) -> &'static str {
            self.id
        }
        fn display_name(&self) -> &'static str {
            self.id
        }
        fn capabilities(&self) -> ForgeCapabilities {
            ForgeCapabilities::default()
        }
        fn auth_method(&self, _host: &str) -> ForgeAuthMethod {
            ForgeAuthMethod::DeviceFlow
        }
        fn match_remote(&self, remote_url: &str) -> Option<ForgeRepoRef> {
            let parsed = parse_git_remote_url(remote_url)?;
            if parsed.host.eq_ignore_ascii_case(self.host) {
                Some(ForgeRepoRef {
                    provider_id: self.id.to_owned(),
                    host: parsed.host.to_ascii_lowercase(),
                    namespace: parsed.namespace,
                    name: parsed.name,
                })
            } else {
                None
            }
        }
        fn set_token(&self, _host: &str, _token: Option<String>) {}
        fn has_token(&self, _host: &str) -> bool {
            false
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
            _request: SubmitReviewRequest,
        ) -> ForgeFuture<()> {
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
    }

    #[test]
    fn resolve_all_remotes_places_origin_first_and_skips_unsupported() {
        let mut registry = ForgeRegistry::new();
        registry.register(Rc::new(PrefixProvider {
            id: "github",
            host: "gh.example",
        }));
        registry.register(Rc::new(PrefixProvider {
            id: "gitlab",
            host: "gl.example",
        }));

        let remotes = vec![
            ("upstream", "git@gh.example:org/main.git"),
            ("origin", "git@gh.example:me/fork.git"),
            ("corp-gl", "git@gl.example:team/app.git"),
            ("mirror-gl", "git@gl.example:backup/app.git"),
            ("other", "git@bitbucket.example:team/other.git"),
        ];

        let resolved = registry.resolve_all_remotes(remotes);
        let names: Vec<&str> = resolved.iter().map(|r| r.remote_name.as_str()).collect();
        assert_eq!(names, vec!["origin", "upstream", "corp-gl", "mirror-gl"]);
        assert_eq!(resolved[0].provider.id(), "github");
        assert_eq!(resolved[2].provider.id(), "gitlab");
    }
}

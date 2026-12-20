pub mod http;
pub mod remote_url;
pub mod types;

use std::rc::Rc;

pub use http::{ForgeFuture, ForgeHttpRequest, ForgeHttpResponse, ForgeHttpTransport, HttpMethod};
pub use remote_url::{ParsedGitRemote, parse_git_remote_url};
pub use types::*;

/// Pluggable Git forge backend (e.g. GitHub, GitLab, or self-hosted instances)
/// providing Pull/Merge Requests and Issues over a unified async contract.
///
/// The open-source core registers no concrete providers by default; hosts wire
/// in desired providers via `AppShell::with_forge_provider(...)`, allowing each
/// forge crate to live in either open-source or closed-source builds with zero
/// changes to `crates/workbench` or `crates/ui`.
pub trait ForgeProvider: 'static {
    /// Stable unique provider identifier (e.g. `"github"`, `"gitlab"`).
    fn id(&self) -> &'static str;

    /// Human-readable display name (e.g. `"GitHub"`, `"GitLab"`).
    fn display_name(&self) -> &'static str;

    /// Feature flags describing what this forge supports.
    fn capabilities(&self) -> ForgeCapabilities;

    /// Returns `Some(ForgeRepoRef)` if this provider handles `remote_url`.
    fn match_remote(&self, remote_url: &str) -> Option<ForgeRepoRef>;

    /// Configures or clears the API access token for `host` in memory.
    fn set_token(&self, host: &str, token: Option<String>);

    /// Returns whether an access token is currently configured for `host`.
    fn has_token(&self, host: &str) -> bool;

    fn list_pull_requests(
        &self,
        repo: &ForgeRepoRef,
        query: ListPrQuery,
    ) -> ForgeFuture<Vec<PullRequestSummary>>;

    fn get_pull_request(
        &self,
        repo: &ForgeRepoRef,
        number: u64,
    ) -> ForgeFuture<PullRequestDetail>;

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
        if let Some(existing) = self
            .providers
            .iter_mut()
            .find(|p| p.id() == provider.id())
        {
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
    pub fn resolve_remote(&self, remote_url: &str) -> Option<(Rc<dyn ForgeProvider>, ForgeRepoRef)> {
        for provider in &self.providers {
            if let Some(repo_ref) = provider.match_remote(remote_url) {
                return Some((Rc::clone(provider), repo_ref));
            }
        }
        None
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

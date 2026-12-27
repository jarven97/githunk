use super::*;
use githunk_plugin_api::PluginSettingsStore;
use githunk_plugin_forge_api::{
    CreateIssueRequest, CreatePrRequest, ForgeAccountRecord, ForgeAuthMethod, ForgeError,
    ForgeItemState, ForgePluginConfig, ForgeRepositorySummary, IssueSummary, ListIssueQuery,
    ListPrQuery, OAuthTokenSet, PullRequestSummary, SubmitReviewRequest,
};
use gpui_kit::AppContext as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

mod account_bindings;
mod auth_sidebar_and_plugin;
mod remote_repo_and_pagination;

pub(crate) struct MemorySecretHost {
    secrets: Mutex<std::collections::HashMap<String, String>>,
}

impl MemorySecretHost {
    pub(crate) fn new() -> Self {
        Self {
            secrets: Mutex::new(std::collections::HashMap::new()),
        }
    }
}

impl githunk_platform::AppHost for MemorySecretHost {
    fn capabilities(&self) -> githunk_platform::HostCapabilities {
        githunk_platform::HostCapabilities::desktop()
    }

    fn get_secret(&self, key: &str) -> Result<Option<String>, githunk_platform::PlatformError> {
        Ok(self.secrets.lock().expect("lock").get(key).cloned())
    }

    fn set_secret(&self, key: &str, value: &str) -> Result<(), githunk_platform::PlatformError> {
        self.secrets
            .lock()
            .expect("lock")
            .insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    fn delete_secret(&self, key: &str) -> Result<(), githunk_platform::PlatformError> {
        self.secrets.lock().expect("lock").remove(key);
        Ok(())
    }
}

pub(crate) struct DummyForgeProvider {
    tokens: Mutex<std::collections::HashMap<String, String>>,
}

impl DummyForgeProvider {
    pub(crate) fn new() -> Self {
        Self {
            tokens: Mutex::new(std::collections::HashMap::new()),
        }
    }
}

impl ForgeProvider for DummyForgeProvider {
    fn id(&self) -> &'static str {
        "dummy"
    }

    fn display_name(&self) -> &'static str {
        "DummyForge"
    }

    fn capabilities(&self) -> githunk_plugin_forge_api::ForgeCapabilities {
        githunk_plugin_forge_api::ForgeCapabilities::default()
    }

    fn auth_method(&self, _host: &str) -> ForgeAuthMethod {
        ForgeAuthMethod::DeviceFlow
    }

    fn match_remote(&self, remote_url: &str) -> Option<ForgeRepoRef> {
        let rest = remote_url
            .strip_prefix("git@dummy.example:")
            .or_else(|| remote_url.strip_prefix("https://dummy.example/"))?;
        let clean = rest.trim_end_matches(".git");
        let (namespace, name) = clean.split_once('/').unwrap_or(("org", clean));
        Some(ForgeRepoRef {
            provider_id: "dummy".into(),
            host: "dummy.example".into(),
            namespace: namespace.to_owned(),
            name: name.to_owned(),
        })
    }

    fn set_token(&self, host: &str, token: Option<String>) {
        let mut guard = self.tokens.lock().expect("lock");
        match token {
            Some(tok) => {
                guard.insert(host.to_owned(), tok);
            }
            None => {
                guard.remove(host);
            }
        }
    }

    fn has_token(&self, host: &str) -> bool {
        self.tokens.lock().expect("lock").contains_key(host)
    }

    fn list_pull_requests(
        &self,
        _repo: &ForgeRepoRef,
        _query: ListPrQuery,
    ) -> githunk_plugin_forge_api::ForgeFuture<Vec<PullRequestSummary>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn get_pull_request(
        &self,
        _repo: &ForgeRepoRef,
        _number: u64,
    ) -> githunk_plugin_forge_api::ForgeFuture<githunk_plugin_forge_api::PullRequestDetail> {
        Box::pin(async {
            Err(githunk_plugin_forge_api::ForgeError::Unsupported(
                "stub".into(),
            ))
        })
    }

    fn create_pull_request(
        &self,
        _repo: &ForgeRepoRef,
        _request: CreatePrRequest,
    ) -> githunk_plugin_forge_api::ForgeFuture<PullRequestSummary> {
        Box::pin(async {
            Err(githunk_plugin_forge_api::ForgeError::Unsupported(
                "stub".into(),
            ))
        })
    }

    fn submit_review(
        &self,
        _repo: &ForgeRepoRef,
        _number: u64,
        _request: SubmitReviewRequest,
    ) -> githunk_plugin_forge_api::ForgeFuture<()> {
        Box::pin(async { Ok(()) })
    }

    fn list_issues(
        &self,
        _repo: &ForgeRepoRef,
        _query: ListIssueQuery,
    ) -> githunk_plugin_forge_api::ForgeFuture<Vec<IssueSummary>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn get_issue(
        &self,
        _repo: &ForgeRepoRef,
        _number: u64,
    ) -> githunk_plugin_forge_api::ForgeFuture<githunk_plugin_forge_api::IssueDetail> {
        Box::pin(async {
            Err(githunk_plugin_forge_api::ForgeError::Unsupported(
                "stub".into(),
            ))
        })
    }

    fn create_issue(
        &self,
        _repo: &ForgeRepoRef,
        _request: CreateIssueRequest,
    ) -> githunk_plugin_forge_api::ForgeFuture<IssueSummary> {
        Box::pin(async {
            Err(githunk_plugin_forge_api::ForgeError::Unsupported(
                "stub".into(),
            ))
        })
    }
}

struct RateLimitedThenAuthedProvider {
    tokens: Mutex<std::collections::HashMap<String, String>>,
}

impl RateLimitedThenAuthedProvider {
    fn new() -> Self {
        Self {
            tokens: Mutex::new(std::collections::HashMap::new()),
        }
    }
}

impl ForgeProvider for RateLimitedThenAuthedProvider {
    fn id(&self) -> &'static str {
        "github"
    }

    fn display_name(&self) -> &'static str {
        "GitHub"
    }

    fn default_host(&self) -> &'static str {
        "github.com"
    }

    fn icon_path(&self) -> Option<&'static str> {
        Some(GITHUB_ICON_PATH)
    }

    fn capabilities(&self) -> githunk_plugin_forge_api::ForgeCapabilities {
        githunk_plugin_forge_api::ForgeCapabilities::default()
    }

    fn auth_method(&self, _host: &str) -> ForgeAuthMethod {
        ForgeAuthMethod::DeviceFlow
    }

    fn match_remote(&self, remote_url: &str) -> Option<ForgeRepoRef> {
        remote_url.strip_prefix("git@github.com:").map(|rest| {
            let clean = rest.trim_end_matches(".git");
            let (ns, name) = clean.split_once('/').unwrap_or(("org", clean));
            ForgeRepoRef {
                provider_id: "github".into(),
                host: "github.com".into(),
                namespace: ns.to_owned(),
                name: name.to_owned(),
            }
        })
    }

    fn set_token(&self, host: &str, token: Option<String>) {
        let mut guard = self.tokens.lock().expect("lock");
        match token {
            Some(tok) => {
                guard.insert(host.to_owned(), tok);
            }
            None => {
                guard.remove(host);
            }
        }
    }

    fn has_token(&self, host: &str) -> bool {
        self.tokens.lock().expect("lock").contains_key(host)
    }

    fn list_pull_requests(
        &self,
        _repo: &ForgeRepoRef,
        _query: ListPrQuery,
    ) -> githunk_plugin_forge_api::ForgeFuture<Vec<PullRequestSummary>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn get_pull_request(
        &self,
        _repo: &ForgeRepoRef,
        _number: u64,
    ) -> githunk_plugin_forge_api::ForgeFuture<githunk_plugin_forge_api::PullRequestDetail> {
        Box::pin(async { Err(ForgeError::Unsupported("stub".into())) })
    }

    fn create_pull_request(
        &self,
        _repo: &ForgeRepoRef,
        _request: CreatePrRequest,
    ) -> githunk_plugin_forge_api::ForgeFuture<PullRequestSummary> {
        Box::pin(async { Err(ForgeError::Unsupported("stub".into())) })
    }

    fn submit_review(
        &self,
        _repo: &ForgeRepoRef,
        _number: u64,
        _request: SubmitReviewRequest,
    ) -> githunk_plugin_forge_api::ForgeFuture<()> {
        Box::pin(async { Ok(()) })
    }

    fn list_issues(
        &self,
        repo: &ForgeRepoRef,
        _query: ListIssueQuery,
    ) -> githunk_plugin_forge_api::ForgeFuture<Vec<IssueSummary>> {
        let authed = self.has_token(&repo.host);
        let url = format!("https://{}/{}/issues/42", repo.host, repo.full_name());
        Box::pin(async move {
            if !authed {
                return Err(ForgeError::RateLimited("API rate limit exceeded".into()));
            }
            Ok(vec![IssueSummary {
                number: 42,
                title: "Fix rate limit UX".into(),
                state: ForgeItemState::Open,
                author: githunk_plugin_forge_api::ForgeUser {
                    login: "octocat".into(),
                    display_name: None,
                    avatar_url: None,
                },
                labels: Vec::new(),
                assignees: Vec::new(),
                comments_count: 0,
                url,
                created_at: "2026-12-20T00:00:00Z".into(),
                updated_at: "2026-12-20T00:00:00Z".into(),
            }])
        })
    }

    fn get_issue(
        &self,
        _repo: &ForgeRepoRef,
        _number: u64,
    ) -> githunk_plugin_forge_api::ForgeFuture<githunk_plugin_forge_api::IssueDetail> {
        Box::pin(async { Err(ForgeError::Unsupported("stub".into())) })
    }

    fn create_issue(
        &self,
        _repo: &ForgeRepoRef,
        _request: CreateIssueRequest,
    ) -> githunk_plugin_forge_api::ForgeFuture<IssueSummary> {
        Box::pin(async { Err(ForgeError::Unsupported("stub".into())) })
    }
}

struct MultiAccountTokenGatedProvider {
    tokens: Mutex<std::collections::HashMap<String, String>>,
}

impl MultiAccountTokenGatedProvider {
    fn new() -> Self {
        Self {
            tokens: Mutex::new(std::collections::HashMap::new()),
        }
    }
}

impl ForgeProvider for MultiAccountTokenGatedProvider {
    fn id(&self) -> &'static str {
        "dummy"
    }

    fn display_name(&self) -> &'static str {
        "DummyForge"
    }

    fn capabilities(&self) -> githunk_plugin_forge_api::ForgeCapabilities {
        githunk_plugin_forge_api::ForgeCapabilities::default()
    }

    fn auth_method(&self, _host: &str) -> ForgeAuthMethod {
        ForgeAuthMethod::DeviceFlow
    }

    fn match_remote(&self, remote_url: &str) -> Option<ForgeRepoRef> {
        remote_url.strip_prefix("git@dummy.example:").map(|rest| {
            let clean = rest.trim_end_matches(".git");
            let (ns, name) = clean.split_once('/').unwrap_or(("org", clean));
            ForgeRepoRef {
                provider_id: "dummy".into(),
                host: "dummy.example".into(),
                namespace: ns.to_owned(),
                name: name.to_owned(),
            }
        })
    }

    fn set_token(&self, host: &str, token: Option<String>) {
        let mut guard = self.tokens.lock().expect("lock");
        match token {
            Some(tok) => {
                guard.insert(host.to_owned(), tok);
            }
            None => {
                guard.remove(host);
            }
        }
    }

    fn has_token(&self, host: &str) -> bool {
        self.tokens.lock().expect("lock").contains_key(host)
    }

    fn list_pull_requests(
        &self,
        _repo: &ForgeRepoRef,
        _query: ListPrQuery,
    ) -> githunk_plugin_forge_api::ForgeFuture<Vec<PullRequestSummary>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn get_pull_request(
        &self,
        _repo: &ForgeRepoRef,
        _number: u64,
    ) -> githunk_plugin_forge_api::ForgeFuture<githunk_plugin_forge_api::PullRequestDetail> {
        Box::pin(async { Err(ForgeError::Unsupported("stub".into())) })
    }

    fn create_pull_request(
        &self,
        _repo: &ForgeRepoRef,
        _request: CreatePrRequest,
    ) -> githunk_plugin_forge_api::ForgeFuture<PullRequestSummary> {
        Box::pin(async { Err(ForgeError::Unsupported("stub".into())) })
    }

    fn submit_review(
        &self,
        _repo: &ForgeRepoRef,
        _number: u64,
        _request: SubmitReviewRequest,
    ) -> githunk_plugin_forge_api::ForgeFuture<()> {
        Box::pin(async { Ok(()) })
    }

    fn list_issues(
        &self,
        repo: &ForgeRepoRef,
        _query: ListIssueQuery,
    ) -> githunk_plugin_forge_api::ForgeFuture<Vec<IssueSummary>> {
        let token = self.tokens.lock().expect("lock").get(&repo.host).cloned();
        Box::pin(async move {
            if token.as_deref() != Some("tok_work_secret") {
                return Err(ForgeError::NotFound(
                    "private repository not accessible with this account".into(),
                ));
            }
            Ok(vec![IssueSummary {
                number: 99,
                title: "Private corp roadmap".into(),
                state: ForgeItemState::Open,
                author: githunk_plugin_forge_api::ForgeUser {
                    login: "work".into(),
                    display_name: None,
                    avatar_url: None,
                },
                labels: Vec::new(),
                assignees: Vec::new(),
                comments_count: 0,
                url: "issue-99".into(),
                created_at: "2026-12-20T00:00:00Z".into(),
                updated_at: "2026-12-20T00:00:00Z".into(),
            }])
        })
    }

    fn get_issue(
        &self,
        _repo: &ForgeRepoRef,
        _number: u64,
    ) -> githunk_plugin_forge_api::ForgeFuture<githunk_plugin_forge_api::IssueDetail> {
        Box::pin(async { Err(ForgeError::Unsupported("stub".into())) })
    }

    fn create_issue(
        &self,
        _repo: &ForgeRepoRef,
        _request: CreateIssueRequest,
    ) -> githunk_plugin_forge_api::ForgeFuture<IssueSummary> {
        Box::pin(async { Err(ForgeError::Unsupported("stub".into())) })
    }
}

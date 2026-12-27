use super::*;
use githunk_backend::BackendRouter;
use githunk_core::RepoOrigin;
use githunk_plugin_api::{ActiveRepoInfo, PluginReadContext, PluginSettingsStore, ServiceRegistry};
use githunk_plugin_forge_api::{
    AutolinkRule, CreateIssueRequest, CreatePrRequest, ForgeAccountRecord, ForgeAuthMethod,
    ForgeCapabilities, ForgeError, ForgeFuture, ForgePluginConfig, ForgeProvider, ForgeRepoRef,
    IssueDetail, IssueSummary, ListIssueQuery, ListPrQuery, PullRequestDetail, PullRequestSummary,
    SubmitReviewRequest, parse_git_remote_url,
};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;

struct CustomHostGitLabProvider {
    hosts: RefCell<Vec<String>>,
}

impl CustomHostGitLabProvider {
    fn new() -> Self {
        Self {
            hosts: RefCell::new(vec!["gitlab.com".to_owned()]),
        }
    }
}

impl ForgeProvider for CustomHostGitLabProvider {
    fn id(&self) -> &'static str {
        "gitlab"
    }

    fn display_name(&self) -> &'static str {
        "GitLab"
    }

    fn uses_bang_mr_reference(&self) -> bool {
        true
    }

    fn issue_web_url(&self, repo: &ForgeRepoRef, target_repo: &str, number: u64) -> String {
        format!("https://{}/{target_repo}/-/issues/{number}", repo.host)
    }

    fn pull_request_web_url(&self, repo: &ForgeRepoRef, target_repo: &str, number: u64) -> String {
        format!(
            "https://{}/{target_repo}/-/merge_requests/{number}",
            repo.host
        )
    }

    fn commit_web_url(&self, repo: &ForgeRepoRef, oid_hex: &str) -> String {
        format!(
            "https://{}/{}/-/commit/{oid_hex}",
            repo.host,
            repo.full_name()
        )
    }

    fn branch_web_url(&self, repo: &ForgeRepoRef, branch: &str) -> String {
        format!(
            "https://{}/{}/-/tree/{branch}",
            repo.host,
            repo.full_name()
        )
    }

    fn tag_web_url(&self, repo: &ForgeRepoRef, tag: &str) -> String {
        format!("https://{}/{}/-/tags/{tag}", repo.host, repo.full_name())
    }

    fn capabilities(&self) -> ForgeCapabilities {
        ForgeCapabilities::default()
    }

    fn auth_method(&self, _host: &str) -> ForgeAuthMethod {
        ForgeAuthMethod::PkceLoopback
    }

    fn register_custom_host(&self, host: &str) {
        let mut hosts = self.hosts.borrow_mut();
        let normalized = host.trim().to_ascii_lowercase();
        if !hosts.iter().any(|h| h == &normalized) {
            hosts.push(normalized);
        }
    }

    fn match_remote(&self, url: &str) -> Option<ForgeRepoRef> {
        let parsed = parse_git_remote_url(url)?;
        self.hosts
            .borrow()
            .iter()
            .any(|h| h.eq_ignore_ascii_case(&parsed.host))
            .then(|| ForgeRepoRef {
                provider_id: "gitlab".to_owned(),
                host: parsed.host,
                namespace: parsed.namespace,
                name: parsed.name,
            })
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
        Box::pin(async { Err(ForgeError::NotFound("none".into())) })
    }

    fn create_pull_request(
        &self,
        _repo: &ForgeRepoRef,
        _req: CreatePrRequest,
    ) -> ForgeFuture<PullRequestSummary> {
        Box::pin(async { Err(ForgeError::NotFound("none".into())) })
    }

    fn list_issues(
        &self,
        _repo: &ForgeRepoRef,
        _query: ListIssueQuery,
    ) -> ForgeFuture<Vec<IssueSummary>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn get_issue(&self, _repo: &ForgeRepoRef, _number: u64) -> ForgeFuture<IssueDetail> {
        Box::pin(async { Err(ForgeError::NotFound("none".into())) })
    }

    fn create_issue(
        &self,
        _repo: &ForgeRepoRef,
        _req: CreateIssueRequest,
    ) -> ForgeFuture<IssueSummary> {
        Box::pin(async { Err(ForgeError::NotFound("none".into())) })
    }

    fn submit_review(
        &self,
        _repo: &ForgeRepoRef,
        _pr_number: u64,
        _req: SubmitReviewRequest,
    ) -> ForgeFuture<()> {
        Box::pin(async { Ok(()) })
    }

    fn pr_fetch_refspec(&self, pr_number: u64) -> String {
        format!("refs/merge-requests/{pr_number}/head")
    }
}

#[test]
fn decorate_text_supports_custom_gitlab_host_and_custom_autolink_rules() {
    let plugin = ForgePlugin::new().with_provider(Rc::new(CustomHostGitLabProvider::new()));
    let store = Rc::new(PluginSettingsStore::default());
    let scope = store.scoped(ForgePlugin::ID);
    let custom_host = "gitlab.corp.local";
    let tracker_host = "tracker.corp.local";
    let mut config = ForgePluginConfig {
        autolink_rules: vec![AutolinkRule {
            name: "Tracker".to_owned(),
            pattern: r"JIRA-\d+".to_owned(),
            url_template: format!("https://{tracker_host}/browse/{{key}}"),
        }],
        ..ForgePluginConfig::default()
    };
    config.upsert_account(ForgeAccountRecord::new("gitlab", custom_host, "alice"));
    crate::accounts::save_forge_config(&scope, &config);

    let host: Arc<dyn githunk_platform::AppHost> = Arc::new(githunk_platform::NoopAppHost);
    let router: Rc<dyn BackendRouter> = Rc::new(githunk_backend::CompositeBackendRouter::new(
        RepoOrigin::Local,
    ));
    let services = Rc::new(ServiceRegistry::new());
    let active_repo = ActiveRepoInfo {
        origin: RepoOrigin::Local,
        worktree_path: PathBuf::from("/tmp/repo"),
        remotes: vec![(
            "origin".to_owned(),
            format!("git@{custom_host}:team/service.git"),
        )],
        head_branch: Some("main".to_owned()),
        repo_context: None,
        worktree_paths: Vec::new(),
    };
    let ctx = PluginReadContext {
        active_repo: Some(active_repo),
        host: &host,
        router: &router,
        services: services.read_view(),
        settings: store.read_view(ForgePlugin::ID),
        menu_context: Default::default(),
    };
    let decs = plugin.decorate_text("Fixes #12 and !34 (JIRA-567)", &ctx);
    assert_eq!(decs.len(), 3);
    assert_eq!(
        decs[0].url.as_deref(),
        Some(format!("https://{custom_host}/team/service/-/issues/12").as_str())
    );
    assert_eq!(
        decs[1].url.as_deref(),
        Some(format!("https://{custom_host}/team/service/-/merge_requests/34").as_str())
    );
    assert_eq!(
        decs[2].url.as_deref(),
        Some(format!("https://{tracker_host}/browse/JIRA-567").as_str())
    );
}

#[test]
fn decorate_text_applies_custom_rules_without_active_forge_repo() {
    let plugin = ForgePlugin::new();
    let store = Rc::new(PluginSettingsStore::default());
    let scope = store.scoped(ForgePlugin::ID);
    let tracker_host = "issues.corp.local";
    let config = ForgePluginConfig {
        autolink_rules: vec![AutolinkRule {
            name: "Issues".to_owned(),
            pattern: r"ENG-\d+".to_owned(),
            url_template: format!("https://{tracker_host}/issue/{{key}}"),
        }],
        ..ForgePluginConfig::default()
    };
    crate::accounts::save_forge_config(&scope, &config);

    let host: Arc<dyn githunk_platform::AppHost> = Arc::new(githunk_platform::NoopAppHost);
    let router: Rc<dyn BackendRouter> = Rc::new(githunk_backend::CompositeBackendRouter::new(
        RepoOrigin::Local,
    ));
    let services = Rc::new(ServiceRegistry::new());
    let ctx = PluginReadContext {
        active_repo: None,
        host: &host,
        router: &router,
        services: services.read_view(),
        settings: store.read_view(ForgePlugin::ID),
        menu_context: Default::default(),
    };
    let decs = plugin.decorate_text("Refs #99 and ENG-101", &ctx);
    assert_eq!(decs.len(), 1);
    assert_eq!(decs[0].label, "ENG-101");
    assert_eq!(
        decs[0].url.as_deref(),
        Some(format!("https://{tracker_host}/issue/ENG-101").as_str())
    );
}

#[test]
fn remote_web_url_service_resolves_custom_gitlab_host_urls() {
    use githunk_plugin_api::RemoteWebUrlProvider;

    let mut registry = ForgeRegistry::new();
    registry.register(Rc::new(CustomHostGitLabProvider::new()));
    let store = Rc::new(PluginSettingsStore::default());
    let scope = store.scoped(ForgePlugin::ID);
    let custom_host = "gitlab.corp.local";
    let mut config = ForgePluginConfig::default();
    config.upsert_account(ForgeAccountRecord::new("gitlab", custom_host, "alice"));
    crate::accounts::save_forge_config(&scope, &config);

    let svc = crate::remote_web_url::ForgeRemoteWebUrlService::new(Rc::new(registry), scope);
    let remote = format!("git@{custom_host}:team/service.git");
    assert_eq!(
        svc.commit_url(&remote, "deadbeef").as_deref(),
        Some("https://gitlab.corp.local/team/service/-/commit/deadbeef")
    );
    assert_eq!(
        svc.branch_url(&remote, "feat/auth").as_deref(),
        Some("https://gitlab.corp.local/team/service/-/tree/feat/auth")
    );
    assert_eq!(
        svc.tag_url(&remote, "v1.2.3").as_deref(),
        Some("https://gitlab.corp.local/team/service/-/tags/v1.2.3")
    );
    assert!(svc.branch_url(&remote, "   ").is_none());
    assert!(svc.commit_url("https://unknown.invalid/a/b.git", "deadbeef").is_none());
}

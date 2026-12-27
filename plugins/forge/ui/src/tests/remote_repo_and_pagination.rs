use super::*;

#[test]
fn origin_tab_icon_and_default_workspace_match_registered_providers() {
    struct StyledStubProvider {
        id: &'static str,
        display_name: &'static str,
        icon_path: &'static str,
        brand_color: githunk_plugin_forge_api::ForgeBrandColor,
    }
    impl ForgeProvider for StyledStubProvider {
        fn id(&self) -> &'static str {
            self.id
        }
        fn display_name(&self) -> &'static str {
            self.display_name
        }
        fn icon_path(&self) -> Option<&'static str> {
            Some(self.icon_path)
        }
        fn brand_color(&self) -> githunk_plugin_forge_api::ForgeBrandColor {
            self.brand_color
        }
        fn capabilities(&self) -> githunk_plugin_forge_api::ForgeCapabilities {
            githunk_plugin_forge_api::ForgeCapabilities::default()
        }
        fn auth_method(&self, _host: &str) -> ForgeAuthMethod {
            ForgeAuthMethod::DeviceFlow
        }
        fn match_remote(&self, _url: &str) -> Option<ForgeRepoRef> {
            None
        }
        fn set_token(&self, _host: &str, _token: Option<String>) {}
        fn has_token(&self, _host: &str) -> bool {
            false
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
        ) -> githunk_plugin_forge_api::ForgeFuture<githunk_plugin_forge_api::PullRequestDetail>
        {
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

    let plugin = ForgePlugin::new()
        .with_provider(Rc::new(StyledStubProvider {
            id: "github",
            display_name: "GitHub",
            icon_path: GITHUB_ICON_PATH,
            brand_color: githunk_plugin_forge_api::ForgeBrandColor::Purple,
        }))
        .with_provider(Rc::new(StyledStubProvider {
            id: "gitlab",
            display_name: "GitLab",
            icon_path: GITLAB_ICON_PATH,
            brand_color: githunk_plugin_forge_api::ForgeBrandColor::Orange,
        }))
        .with_provider(Rc::new(StyledStubProvider {
            id: "gitea",
            display_name: "Gitea",
            icon_path: "icons/gitea.svg",
            brand_color: githunk_plugin_forge_api::ForgeBrandColor::Green,
        }));
    let gh_host = ["github", "com"].join(".");
    let gl_host = ["gitlab", "com"].join(".");
    let gh_origin = githunk_plugin_forge_vfs::forge_virtual_origin(
        &ForgeRepoRef {
            provider_id: "github".into(),
            host: gh_host.clone(),
            namespace: "jarven97".into(),
            name: "githunk".into(),
        },
        None,
    );
    let gl_origin = githunk_plugin_forge_vfs::forge_virtual_origin(
        &ForgeRepoRef {
            provider_id: "gitlab".into(),
            host: gl_host.clone(),
            namespace: "org/team".into(),
            name: "service".into(),
        },
        None,
    );
    let gitea_origin = githunk_plugin_forge_vfs::forge_virtual_origin(
        &ForgeRepoRef {
            provider_id: "gitea".into(),
            host: "git.gitea.local".into(),
            namespace: "team".into(),
            name: "app".into(),
        },
        None,
    );

    assert_eq!(
        plugin.origin_tab_icon(&gh_origin),
        Some((
            GITHUB_ICON_PATH.to_owned(),
            Some(format!("GitHub ({gh_host})"))
        ))
    );
    assert_eq!(
        plugin.origin_tab_icon(&gl_origin),
        Some((
            GITLAB_ICON_PATH.to_owned(),
            Some(format!("GitLab ({gl_host})"))
        ))
    );
    assert_eq!(
        plugin.origin_tab_icon(&gitea_origin),
        Some((
            "icons/gitea.svg".to_owned(),
            Some("Gitea (git.gitea.local)".to_owned())
        ))
    );
    let settings_store = Rc::new(PluginSettingsStore::default());
    let settings_view = settings_store.read_view(ForgePlugin::ID);
    let settings_scope = settings_store.scoped(ForgePlugin::ID);
    assert_eq!(
        plugin.origin_default_workspace(&gh_origin, &settings_view),
        Some(("GitHub".to_owned(), WorkspaceColor::Purple))
    );
    assert_eq!(
        plugin.origin_default_workspace(&gl_origin, &settings_view),
        Some(("GitLab".to_owned(), WorkspaceColor::Orange))
    );
    assert_eq!(
        plugin.origin_default_workspace(&gitea_origin, &settings_view),
        Some(("Gitea".to_owned(), WorkspaceColor::Green))
    );
    assert!(
        plugin
            .origin_tab_icon(&githunk_core::RepoOrigin::Local)
            .is_none()
    );
    assert!(
        plugin
            .origin_default_workspace(&githunk_core::RepoOrigin::Local, &settings_view)
            .is_none()
    );

    // With multiple GitHub accounts, workspace name includes the bound/resolved account login.
    let mut cfg = ForgePluginConfig::default();
    let acc1 = ForgeAccountRecord::make_id("github", &gh_host, "personal");
    let acc2 = ForgeAccountRecord::make_id("github", &gh_host, "work");
    cfg.upsert_account(ForgeAccountRecord {
        id: acc1.clone(),
        provider: "github".into(),
        host: gh_host.clone(),
        login: "personal".into(),
        display_name: None,
        emails: Vec::new(),
        orgs: Vec::new(),
        is_default: true,
        auth_status: Default::default(),
    });
    cfg.upsert_account(ForgeAccountRecord {
        id: acc2.clone(),
        provider: "github".into(),
        host: gh_host.clone(),
        login: "work".into(),
        display_name: None,
        emails: Vec::new(),
        orgs: Vec::new(),
        is_default: false,
        auth_status: Default::default(),
    });
    cfg.bind_repo(format!("github:{gh_host}/jarven97/githunk"), &acc2);
    save_forge_config(&settings_scope, &cfg);
    assert_eq!(
        plugin.origin_default_workspace(&gh_origin, &settings_view),
        Some(("GitHub · @work".to_owned(), WorkspaceColor::Purple))
    );

    // RepoToolbar emits Clone to Local for Forge VFS repos on desktop hosts.
    let host: Arc<dyn githunk_platform::AppHost> = Arc::new(MemorySecretHost::new());
    let router: Rc<dyn githunk_backend::BackendRouter> = Rc::new(
        githunk_backend::CompositeBackendRouter::new(githunk_core::RepoOrigin::Local),
    );
    let services = Rc::new(githunk_plugin_api::ServiceRegistry::new());
    let vfs_plugin = ForgePlugin::new().with_provider(Rc::new(DummyForgeProvider::new()));
    let vfs_ctx = PluginReadContext {
        active_repo: Some(ActiveRepoInfo {
            origin: gh_origin,
            worktree_path: PathBuf::from(format!("/{gh_host}/jarven97/githunk")),
            remotes: Vec::new(),
            head_branch: Some("main".into()),
            repo_context: None,
            worktree_paths: Vec::new(),
        }),
        host: &host,
        router: &router,
        services: services.read_view(),
        settings: settings_store.read_view(ForgePlugin::ID),
        menu_context: Default::default(),
    };
    let toolbar_items = vfs_plugin.ui_items(UiSlot::RepoToolbar, &vfs_ctx);
    assert_eq!(toolbar_items.len(), 1);
    assert_eq!(toolbar_items[0].id, ForgePlugin::CMD_CLONE_TO_LOCAL);
}

#[test]
fn filter_user_repositories_matches_name_url_and_description() {
    let gh_host = ["github", "com"].join(".");
    let repos = vec![
        ForgeRepositorySummary {
            repo: ForgeRepoRef {
                provider_id: "github".into(),
                host: gh_host.clone(),
                namespace: "jarven97".into(),
                name: "githunk".into(),
            },
            private: false,
            default_branch: "main".into(),
            description: Some("Fast Rust Git GUI".into()),
            clone_url: format!("{gh_host}/jarven97/githunk.git"),
            ssh_url: None,
            web_url: format!("{gh_host}/jarven97/githunk"),
            updated_at: "2026-12-20T00:00:00Z".into(),
        },
        ForgeRepositorySummary {
            repo: ForgeRepoRef {
                provider_id: "github".into(),
                host: gh_host.clone(),
                namespace: "acme".into(),
                name: "secret-core".into(),
            },
            private: true,
            default_branch: "main".into(),
            description: Some("Internal billing engine".into()),
            clone_url: format!("{gh_host}/acme/secret-core.git"),
            ssh_url: None,
            web_url: format!("{gh_host}/acme/secret-core"),
            updated_at: "2026-12-20T00:00:00Z".into(),
        },
    ];

    assert_eq!(filter_user_repositories(&repos, "").len(), 2);
    let by_name = filter_user_repositories(&repos, "githunk");
    assert_eq!(by_name.len(), 1);
    assert!(!by_name[0].private);

    let by_desc = filter_user_repositories(&repos, "billing");
    assert_eq!(by_desc.len(), 1);
    assert!(by_desc[0].private);

    let multi_field = filter_user_repositories(&repos, "acme engine");
    assert_eq!(multi_field.len(), 1);
    assert_eq!(multi_field[0].repo.name, "secret-core");
    assert!(filter_user_repositories(&repos, "acme rust").is_empty());
}

#[test]
fn parse_remote_repo_input_supports_slugs_nested_groups_and_urls() {
    let mut registry = ForgeRegistry::new();
    registry.register(Rc::new(DummyForgeProvider::new()));

    // Standard owner/repo slug with custom host override
    let (prov, repo) = parse_remote_repo_input(
        &registry,
        "acme/widget",
        "dummy",
        Some("self.example"),
    )
    .expect("parse slug");
    assert_eq!(prov.id(), "dummy");
    assert_eq!(repo.host, "self.example");
    assert_eq!(repo.namespace, "acme");
    assert_eq!(repo.name, "widget");

    // Nested GitLab-style group/subgroup/repo
    let (_, nested) = parse_remote_repo_input(
        &registry,
        "corp/platform/core-service.git",
        "dummy",
        Some("git.internal.example"),
    )
    .expect("parse nested group");
    assert_eq!(nested.namespace, "corp/platform");
    assert_eq!(nested.name, "core-service");

    // Matched remote URL
    let (_, from_remote) = parse_remote_repo_input(
        &registry,
        "git@dummy.example:repo.git",
        "dummy",
        None,
    )
    .expect("parse ssh remote");
    assert_eq!(from_remote.host, "dummy.example");
    assert_eq!(from_remote.name, "repo");

    // Invalid input rejected
    assert!(parse_remote_repo_input(&registry, "not-a-repo", "dummy", None).is_err());
    assert!(parse_remote_repo_input(&registry, "", "dummy", None).is_err());
}

#[test]
fn origin_display_path_returns_https_url_for_forge_virtual_repos() {
    let plugin = ForgePlugin::new();
    let gh_host = ["github", "com"].join(".");
    let gh_origin = githunk_plugin_forge_vfs::forge_virtual_origin(
        &ForgeRepoRef {
            provider_id: "github".into(),
            host: gh_host.clone(),
            namespace: "jarven97".into(),
            name: "githunk".into(),
        },
        None,
    );
    let scheme = "https";
    assert_eq!(
        plugin.origin_display_path(&gh_origin),
        Some(format!("{scheme}://{gh_host}/jarven97/githunk"))
    );
    assert!(
        plugin
            .origin_display_path(&githunk_core::RepoOrigin::Local)
            .is_none()
    );
}

#[test]
fn merge_paginated_items_by_number_deduplicates_overlapping_pages() {
    let mut items = vec![(10u64, "a"), (9, "b")];
    let added = sidebar::merge_paginated_items_by_number(
        &mut items,
        vec![(9, "b-dup"), (8, "c"), (7, "d")],
        |item| item.0,
    );
    assert_eq!(added, 2);
    assert_eq!(items, vec![(10, "a"), (9, "b"), (8, "c"), (7, "d")]);
}

#[test]
fn parse_remote_repo_url_query_handles_web_subpaths_ssh_and_rejects_non_urls() {
    struct HostProvider {
        id: &'static str,
        name: &'static str,
        host: String,
        allow_nested: bool,
    }

    impl ForgeProvider for HostProvider {
        fn id(&self) -> &'static str {
            self.id
        }
        fn display_name(&self) -> &'static str {
            self.name
        }
        fn capabilities(&self) -> githunk_plugin_forge_api::ForgeCapabilities {
            githunk_plugin_forge_api::ForgeCapabilities::default()
        }
        fn auth_method(&self, _host: &str) -> ForgeAuthMethod {
            ForgeAuthMethod::DeviceFlow
        }
        fn match_remote(&self, url: &str) -> Option<ForgeRepoRef> {
            let parsed = githunk_plugin_forge_api::parse_git_remote_url(url)?;
            if !parsed.host.eq_ignore_ascii_case(&self.host) {
                return None;
            }
            if !self.allow_nested && parsed.namespace.contains('/') {
                return None;
            }
            Some(ForgeRepoRef {
                provider_id: self.id.to_owned(),
                host: parsed.host.to_ascii_lowercase(),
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
        ) -> githunk_plugin_forge_api::ForgeFuture<Vec<PullRequestSummary>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn get_pull_request(
            &self,
            _repo: &ForgeRepoRef,
            _number: u64,
        ) -> githunk_plugin_forge_api::ForgeFuture<githunk_plugin_forge_api::PullRequestDetail>
        {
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

    let gh_host = ["github", "com"].join(".");
    let gl_host = ["gitlab", "com"].join(".");
    let scheme = "https";
    let ssh_scheme = "ssh";

    let mut registry = ForgeRegistry::new();
    registry.register(Rc::new(HostProvider {
        id: "github",
        name: "GitHub",
        host: gh_host.clone(),
        allow_nested: false,
    }));
    registry.register(Rc::new(HostProvider {
        id: "gitlab",
        name: "GitLab",
        host: gl_host.clone(),
        allow_nested: true,
    }));

    let cases = [
        format!("{scheme}://{gh_host}/jarven97/githunk"),
        format!("{scheme}://{gh_host}/jarven97/githunk.git"),
        format!("{scheme}://{gh_host}/jarven97/githunk/tree/main/crates/workbench"),
        format!("{scheme}://{gh_host}/jarven97/githunk/pull/42?w=1#discussion_r1"),
        format!("{scheme}://{gh_host}/jarven97/githunk/issues/7"),
        format!("{gh_host}/jarven97/githunk"),
        format!("git@{gh_host}:jarven97/githunk.git"),
        format!("{ssh_scheme}://git@{gh_host}/jarven97/githunk.git"),
    ];
    for input in &cases {
        let (prov, repo) = parse_remote_repo_url_query(&registry, input)
            .unwrap_or_else(|| panic!("expected URL query to match: {input}"));
        assert_eq!(prov.id(), "github", "input={input}");
        assert_eq!(repo.host, gh_host, "input={input}");
        assert_eq!(repo.full_name(), "jarven97/githunk", "input={input}");
    }

    let gl_mr_url = format!("{scheme}://{gl_host}/org/team/service/-/merge_requests/19");
    let (gl_prov, gl_repo) = parse_remote_repo_url_query(&registry, &gl_mr_url)
        .expect("gitlab nested MR URL");
    assert_eq!(gl_prov.id(), "gitlab");
    assert_eq!(gl_repo.full_name(), "org/team/service");

    let rejected_cases = [
        String::new(),
        "open github".to_owned(),
        "jarven97/githunk".to_owned(),
        format!("{scheme}://unknown.invalid/owner/repo"),
        format!("{scheme}://{gh_host}/only-owner"),
        format!("{scheme}://{gh_host}/jarven97/githunk extra"),
    ];
    for rejected in &rejected_cases {
        assert!(
            parse_remote_repo_url_query(&registry, rejected).is_none(),
            "unexpected match for: {rejected}"
        );
    }
}

#[test]
fn forge_plugin_query_commands_and_sidebar_view_visibility() {
    let _locale_guard = lock_locale_for_test();
    rust_i18n::set_locale("en");

    let plugin = ForgePlugin::new().with_provider(Rc::new(DummyForgeProvider::new()));
    let host: Arc<dyn githunk_platform::AppHost> = Arc::new(MemorySecretHost::new());
    let router: Rc<dyn githunk_backend::BackendRouter> = Rc::new(
        githunk_backend::CompositeBackendRouter::new(githunk_core::RepoOrigin::Local),
    );
    let services = Rc::new(githunk_plugin_api::ServiceRegistry::new());
    let settings_store = Rc::new(PluginSettingsStore::default());
    let scheme = "https";

    let non_forge_ctx = PluginReadContext {
        active_repo: Some(ActiveRepoInfo {
            origin: githunk_core::RepoOrigin::Local,
            worktree_path: PathBuf::from("/tmp/local-only"),
            remotes: vec![(
                "origin".into(),
                format!("{scheme}://not-forge.invalid/foo/bar.git"),
            )],
            head_branch: Some("main".into()),
            repo_context: None,
            worktree_paths: Vec::new(),
        }),
        host: &host,
        router: &router,
        services: services.read_view(),
        settings: settings_store.read_view(ForgePlugin::ID),
        menu_context: Default::default(),
    };

    assert!(!plugin.is_view_visible(ForgePlugin::VIEW_PULL_REQUESTS, &non_forge_ctx));
    assert!(!plugin.is_view_visible(ForgePlugin::VIEW_ISSUES, &non_forge_ctx));

    let forge_ctx = PluginReadContext {
        active_repo: Some(ActiveRepoInfo {
            origin: githunk_core::RepoOrigin::Local,
            worktree_path: PathBuf::from("/tmp/forge-repo"),
            remotes: vec![("origin".into(), "git@dummy.example:repo.git".into())],
            head_branch: Some("main".into()),
            repo_context: None,
            worktree_paths: Vec::new(),
        }),
        host: &host,
        router: &router,
        services: services.read_view(),
        settings: settings_store.read_view(ForgePlugin::ID),
        menu_context: Default::default(),
    };
    assert!(plugin.is_view_visible(ForgePlugin::VIEW_PULL_REQUESTS, &forge_ctx));
    assert!(plugin.is_view_visible(ForgePlugin::VIEW_ISSUES, &forge_ctx));

    let dummy_url = "git@dummy.example:repo.git".to_owned();
    for query in [format!("> {dummy_url}"), dummy_url.clone()] {
        let cmds = plugin.query_commands(&query, &non_forge_ctx);
        assert_eq!(cmds.len(), 1, "query={query}");
        assert_eq!(
            cmds[0].id,
            format!("{}{dummy_url}", ForgePlugin::CMD_OPEN_REMOTE_URL_PREFIX)
        );
        assert!(cmds[0].label.contains("org/repo"));
    }

    assert!(
        plugin
            .query_commands("> pull request", &non_forge_ctx)
            .is_empty()
    );
}

#[gpui_kit::test]
fn forge_plugin_on_event_restores_custom_host_and_token_for_virtual_origin(
    cx: &mut gpui_kit::TestAppContext,
) {
    struct TrackingProvider {
        hosts: Mutex<Vec<String>>,
        tokens: Mutex<std::collections::HashMap<String, String>>,
    }

    impl ForgeProvider for TrackingProvider {
        fn id(&self) -> &'static str {
            "github"
        }
        fn display_name(&self) -> &'static str {
            "GitHub"
        }
        fn capabilities(&self) -> githunk_plugin_forge_api::ForgeCapabilities {
            githunk_plugin_forge_api::ForgeCapabilities::default()
        }
        fn auth_method(&self, _host: &str) -> ForgeAuthMethod {
            ForgeAuthMethod::DeviceFlow
        }
        fn match_remote(&self, _url: &str) -> Option<ForgeRepoRef> {
            None
        }
        fn register_custom_host(&self, host: &str) {
            let mut guard = self.hosts.lock().expect("lock");
            if !guard.iter().any(|h| h == host) {
                guard.push(host.to_owned());
            }
        }
        fn set_token(&self, host: &str, token: Option<String>) {
            let mut guard = self.tokens.lock().expect("lock");
            match token {
                Some(t) => {
                    guard.insert(host.to_owned(), t);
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
        ) -> githunk_plugin_forge_api::ForgeFuture<githunk_plugin_forge_api::PullRequestDetail>
        {
            Box::pin(async { Err(ForgeError::Unsupported("unused".into())) })
        }
        fn submit_review(
            &self,
            _repo: &ForgeRepoRef,
            _pr_number: u64,
            _request: SubmitReviewRequest,
        ) -> githunk_plugin_forge_api::ForgeFuture<()> {
            Box::pin(async { Ok(()) })
        }
        fn create_pull_request(
            &self,
            _repo: &ForgeRepoRef,
            _request: CreatePrRequest,
        ) -> githunk_plugin_forge_api::ForgeFuture<PullRequestSummary> {
            Box::pin(async { Err(ForgeError::Unsupported("unused".into())) })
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
            Box::pin(async { Err(ForgeError::Unsupported("unused".into())) })
        }
        fn create_issue(
            &self,
            _repo: &ForgeRepoRef,
            _request: CreateIssueRequest,
        ) -> githunk_plugin_forge_api::ForgeFuture<IssueSummary> {
            Box::pin(async { Err(ForgeError::Unsupported("unused".into())) })
        }
    }

    let custom_host = "git.corp.example";
    let provider = Rc::new(TrackingProvider {
        hosts: Mutex::new(Vec::new()),
        tokens: Mutex::new(std::collections::HashMap::new()),
    });
    let plugin = ForgePlugin::new().with_provider(Rc::clone(&provider) as Rc<dyn ForgeProvider>);
    let host: Arc<dyn githunk_platform::AppHost> = Arc::new(MemorySecretHost::new());
    let settings_store = Rc::new(PluginSettingsStore::default());
    let settings = settings_store.scoped(ForgePlugin::ID);
    let account_id = ForgeAccountRecord::make_id("github", custom_host, "alice");
    let mut cfg = ForgePluginConfig::default();
    cfg.upsert_account(ForgeAccountRecord {
        id: account_id.clone(),
        provider: "github".into(),
        host: custom_host.into(),
        login: "alice".into(),
        display_name: None,
        emails: Vec::new(),
        orgs: Vec::new(),
        is_default: true,
        auth_status: Default::default(),
    });
    save_forge_config(&settings, &cfg);
    let token_json = serde_json::to_string(&OAuthTokenSet {
        access_token: "secret-tok-123".into(),
        token_type: "bearer".into(),
        scope: None,
        refresh_token: None,
        expires_at_unix: None,
    })
    .expect("serialize token");
    let secret_key =
        githunk_plugin_forge_api::secret_key_for_account("github", custom_host, &account_id);
    host.set_secret(&secret_key, &token_json)
        .expect("store secret");

    assert!(!provider.has_token(custom_host));

    let origin = githunk_plugin_forge_vfs::forge_virtual_origin(
        &ForgeRepoRef {
            provider_id: "github".into(),
            host: custom_host.into(),
            namespace: "acme".into(),
            name: "widget".into(),
        },
        None,
    );
    let router: Rc<dyn githunk_backend::BackendRouter> = Rc::new(
        githunk_backend::CompositeBackendRouter::new(githunk_core::RepoOrigin::Local),
    );
    let services = Rc::new(githunk_plugin_api::ServiceRegistry::new());
    let ctx = PluginContext {
        active_repo: None,
        host,
        router,
        services: services.read_view(),
        settings,
        open_repository: Rc::new(|_, _, _| {}),
        refresh_active_tab: Rc::new(|_| {}),
        notify: Rc::new(|_| {}),
        open_sidebar_view: Rc::new(|_, _, _| {}),
        open_clone_dialog: Rc::new(|_, _, _| {}),
        nav: Rc::new(githunk_plugin_api::NoopShellNavigator),
        menu_context: Default::default(),
        finish_command_palette: None,
    };

    cx.update(|cx| {
        plugin.on_event(
            &WorkbenchEvent::RepoOpened {
                origin,
                worktree_path: PathBuf::from(format!("/{custom_host}/acme/widget")),
            },
            &ctx,
            cx,
        );
    });

    assert!(
        provider
            .hosts
            .lock()
            .expect("lock")
            .iter()
            .any(|h| h == custom_host),
        "custom host must be registered on RepoOpened"
    );
    assert!(
        provider.has_token(custom_host),
        "persisted token must be restored on RepoOpened"
    );
}

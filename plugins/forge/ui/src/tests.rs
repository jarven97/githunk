use super::*;
use githunk_plugin_forge_api::{
    CreateIssueRequest, CreatePrRequest, ForgeAccountRecord, ForgeAuthMethod, ForgeError,
    ForgeItemState, ForgePluginConfig, ForgeRepositorySummary, IssueSummary, ListIssueQuery,
    ListPrQuery, OAuthTokenSet, PullRequestSummary, ReviewDecision, SubmitReviewRequest,
};
use githunk_review_ledger::{ReviewCategory, ReviewComment, ReviewSeverity};
use gpui_kit::AppContext as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

    struct MemorySecretHost {
        secrets: Mutex<std::collections::HashMap<String, String>>,
    }

    impl MemorySecretHost {
        fn new() -> Self {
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

        fn set_secret(
            &self,
            key: &str,
            value: &str,
        ) -> Result<(), githunk_platform::PlatformError> {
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

    struct DummyForgeProvider {
        tokens: Mutex<std::collections::HashMap<String, String>>,
    }

    impl DummyForgeProvider {
        fn new() -> Self {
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
            remote_url
                .strip_prefix("git@dummy.example:")
                .map(|rest| ForgeRepoRef {
                    provider_id: "dummy".into(),
                    host: "dummy.example".into(),
                    namespace: "org".into(),
                    name: rest.trim_end_matches(".git").to_owned(),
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
        ) -> githunk_plugin_forge_api::ForgeFuture<githunk_plugin_forge_api::PullRequestDetail>
        {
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

    #[test]
    fn keychain_token_persist_restore_and_clear_roundtrip() {
        let host = MemorySecretHost::new();
        let provider = DummyForgeProvider::new();
        let token_set = OAuthTokenSet {
            access_token: "tok_secret_123".into(),
            refresh_token: Some("ref_456".into()),
            token_type: "bearer".into(),
            scope: Some("repo".into()),
            expires_at_unix: Some(1_999_999_999),
        };

        assert!(!restore_token_from_host(&host, &provider, "dummy.example"));
        persist_token_set_to_host(&host, &provider, "dummy.example", &token_set)
            .expect("persist token");
        assert!(provider.has_token("dummy.example"));

        let fresh_provider = DummyForgeProvider::new();
        assert!(!fresh_provider.has_token("dummy.example"));
        assert!(restore_token_from_host(
            &host,
            &fresh_provider,
            "dummy.example"
        ));
        assert!(fresh_provider.has_token("dummy.example"));

        clear_token_from_host(&host, &fresh_provider, "dummy.example").expect("clear token");
        assert!(!fresh_provider.has_token("dummy.example"));
        assert!(!restore_token_from_host(
            &host,
            &fresh_provider,
            "dummy.example"
        ));
    }

    #[test]
    fn review_ledger_comments_convert_to_forge_inline_review_submission() {
        let comments = vec![
            ReviewComment {
                id: "1".into(),
                path: "src/lib.rs".into(),
                side: Some("modified".into()),
                start_line: Some(10),
                end_line: Some(14),
                code_excerpt: None,
                severity: ReviewSeverity::Blocker,
                category: ReviewCategory::Bug,
                body: "Avoid unwrap here".into(),
                target_author: None,
                resolved: false,
                created_at: 1,
            },
            ReviewComment {
                id: "2".into(),
                path: "src/lib.rs".into(),
                side: Some("modified".into()),
                start_line: Some(20),
                end_line: Some(20),
                code_excerpt: None,
                severity: ReviewSeverity::Note,
                category: ReviewCategory::General,
                body: "Already fixed".into(),
                target_author: None,
                resolved: true,
                created_at: 2,
            },
        ];

        let req = build_submit_review_request_from_comments(
            "Looks close".into(),
            ReviewDecision::RequestChanges,
            Some("abc1234".into()),
            &comments,
        );
        assert_eq!(req.decision, ReviewDecision::RequestChanges);
        assert_eq!(req.commit_id.as_deref(), Some("abc1234"));
        assert_eq!(req.inline_comments.len(), 1);
        assert_eq!(req.inline_comments[0].path, "src/lib.rs");
        assert_eq!(req.inline_comments[0].line, 14);
        assert!(req.inline_comments[0].body.contains("Avoid unwrap here"));
    }

    #[test]
    fn forge_plugin_emits_commands_ui_items_and_autolink_decorations() {
        let plugin = ForgePlugin::new()
            .with_provider(Rc::new(DummyForgeProvider::new()))
            .with_provider(Rc::new(RateLimitedThenAuthedProvider::new()));
        let host: Arc<dyn githunk_platform::AppHost> = Arc::new(MemorySecretHost::new());
        let router: Rc<dyn githunk_backend::BackendRouter> = Rc::new(
            githunk_backend::CompositeBackendRouter::new(githunk_git_types::RepoOrigin::Local),
        );

        let services = Rc::new(githunk_plugin_api::ServiceRegistry::new());
        let settings = Rc::new(githunk_plugin_api::PluginSettingsStore::default());

        let no_repo_ctx = PluginReadContext {
            active_repo: None,
            host: &host,
            router: &router,
            services: &services,
            settings: &settings,
        };
        assert!(plugin.origin_backend().is_some());

        let cmds_without_repo = plugin.commands(&no_repo_ctx);
        assert_eq!(cmds_without_repo.len(), 4);
        assert_eq!(cmds_without_repo[0].id, ForgePlugin::CMD_AUTH);
        assert_eq!(cmds_without_repo[1].id, ForgePlugin::CMD_OPEN_GITHUB_REPO);
        assert_eq!(cmds_without_repo[1].icon_path.as_deref(), Some(GITHUB_ICON_PATH));
        assert!(!cmds_without_repo[0].disabled);
        assert!(!cmds_without_repo[1].disabled);
        assert!(cmds_without_repo[2].disabled);
        assert!(cmds_without_repo[3].disabled);

        let dropdown_items = plugin.ui_items(UiSlot::HubOpenRepoDropdown, &no_repo_ctx);
        assert_eq!(dropdown_items.len(), 1);
        assert_eq!(dropdown_items[0].id, ForgePlugin::CMD_OPEN_GITHUB_REPO);
        assert_eq!(dropdown_items[0].icon_path.as_deref(), Some(GITHUB_ICON_PATH));

        let hub_items = plugin.ui_items(UiSlot::HubHeader, &no_repo_ctx);
        assert_eq!(hub_items.len(), 1);
        assert_eq!(hub_items[0].id, ForgePlugin::CMD_AUTH);

        let with_repo_ctx = PluginReadContext {
            active_repo: Some(ActiveRepoInfo {
                origin: githunk_git_types::RepoOrigin::Local,
                worktree_path: PathBuf::from("/tmp/repo"),
                remotes: vec![("origin".into(), "git@dummy.example:repo.git".into())],
                head_branch: Some("main".into()),
            }),
            host: &host,
            router: &router,
            services: &services,
            settings: &settings,
        };
        let cmds_with_repo = plugin.commands(&with_repo_ctx);
        assert!(!cmds_with_repo[1].disabled);
        assert!(!cmds_with_repo[2].disabled);
        assert!(!cmds_with_repo[3].disabled);

        let toolbar_items = plugin.ui_items(UiSlot::RepoToolbar, &with_repo_ctx);
        assert!(toolbar_items.is_empty());

        let decs = plugin.decorate_text("Fixes #123 and !45", &with_repo_ctx);
        assert_eq!(decs.len(), 2);
        assert_eq!(decs[0].label, "Fixes #123");
        assert!(
            decs[0]
                .url
                .as_deref()
                .is_some_and(|u| u.ends_with("/issues/123"))
        );
        assert_eq!(decs[1].label, "!45");
        assert!(
            decs[1]
                .url
                .as_deref()
                .is_some_and(|u| u.ends_with("/-/merge_requests/45"))
        );
    }

    #[gpui_kit::test]
    fn forge_plugin_registers_sidebar_views_on_mount(cx: &mut gpui_kit::TestAppContext) {
        let mut host = githunk_plugin_api::PluginHost::new();
        host.register(Rc::new(
            ForgePlugin::new().with_provider(Rc::new(DummyForgeProvider::new())),
        ));
        cx.update(|cx| {
            host.mount_all(cx).expect("mount forge plugin");
        });
        let sidebar_views = host.views_for_slot(ViewSlot::SidebarSection);
        let ids: Vec<&str> = sidebar_views.iter().map(|v| v.id).collect();
        assert_eq!(
            ids,
            vec![ForgePlugin::VIEW_PULL_REQUESTS, ForgePlugin::VIEW_ISSUES]
        );
    }

    #[test]
    fn forge_context_provider_supports_compile_time_injection_and_service_key_degradation() {
        let remotes = vec![("origin".to_owned(), "git@dummy.example:repo.git".to_owned())];

        let services = githunk_plugin_api::ServiceRegistry::new();
        assert!(services.get::<ForgeContextKey>().is_none());

        struct MockAiReviewConsumer {
            forge: Option<Rc<dyn ForgeContextProvider>>,
        }
        impl MockAiReviewConsumer {
            fn target_slug(&self, remotes: &[(String, String)]) -> Option<String> {
                self.forge
                    .as_ref()
                    .and_then(|svc| svc.resolve_repo_for_remotes(remotes))
                    .map(|r| r.full_name())
            }
        }

        let plugin = ForgePlugin::new().with_provider(Rc::new(DummyForgeProvider::new()));
        let injected = MockAiReviewConsumer {
            forge: Some(plugin.context_service()),
        };
        assert_eq!(injected.target_slug(&remotes).as_deref(), Some("org/repo"));

        services.provide::<ForgeContextKey>(plugin.context_service());
        let discovered = services.get::<ForgeContextKey>().unwrap();
        assert_eq!(discovered.provider_names(), vec!["DummyForge".to_owned()]);
        assert_eq!(
            discovered
                .resolve_repo_for_remotes(&remotes)
                .map(|r| r.full_name())
                .as_deref(),
            Some("org/repo")
        );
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

    #[gpui_kit::test]
    fn forge_sidebar_shows_ratelimit_banner_and_refreshes_after_auth(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;

        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        });

        let provider: Rc<dyn ForgeProvider> = Rc::new(RateLimitedThenAuthedProvider::new());
        let mut registry = ForgeRegistry::new();
        registry.register(Rc::clone(&provider));
        let registry = Rc::new(registry);
        let auth_revision = Rc::new(Cell::new(0u64));
        let ssh_aliases = Rc::new(BTreeMap::new());
        let settings = Rc::new(PluginSettingsStore::default());
        let host: Arc<dyn githunk_platform::AppHost> = Arc::new(MemorySecretHost::new());
        let active_repo = Some(ActiveRepoInfo {
            origin: githunk_git_types::RepoOrigin::Local,
            worktree_path: PathBuf::from("/tmp/repo"),
            remotes: vec![("origin".into(), "git@github.com:jarven97/githunk.git".into())],
            head_branch: Some("main".into()),
        });

        let mut built_view = None;
        let registry_for_view = Rc::clone(&registry);
        let auth_rev_for_view = Rc::clone(&auth_revision);
        let ssh_for_view = Rc::clone(&ssh_aliases);
        let selected_remotes = Rc::new(RefCell::new(HashMap::new()));
        let (_root, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                ForgeSidebarPanelView::new(
                    ForgeSidebarMode::Issues,
                    registry_for_view,
                    auth_rev_for_view,
                    ssh_for_view,
                    selected_remotes,
                    window,
                    cx,
                )
            });
            built_view = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let view = built_view.expect("ForgeSidebarPanelView mounted");

        // Initial unauthenticated sync triggers RateLimited -> shows rate-limit banner.
        let repo_initial = active_repo.clone();
        let host_initial = Arc::clone(&host);
        let settings_initial = Rc::clone(&settings);
        cx.update(|window, cx| {
            view.update(cx, |v, cx| {
                v.sync(repo_initial, host_initial, settings_initial, window, cx)
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert!(
            cx.update(|window, _| {
                window
                    .try_find("forge-sidebar-issue-connect-ratelimit")
                    .is_some()
            }),
            "rate-limited unauthenticated sidebar must render the connect banner button"
        );
        assert!(
            cx.update(|window, _| window.try_find("forge-sidebar-issue-open-42").is_none()),
            "no issue row should render before auth"
        );

        // Persist token to Keychain and bump auth_revision -> sidebar auto-refreshes and renders #42.
        persist_token_set_to_host(
            host.as_ref(),
            provider.as_ref(),
            "github.com",
            &OAuthTokenSet {
                access_token: "ghp_test_token".into(),
                refresh_token: None,
                token_type: "bearer".into(),
                scope: Some("repo".into()),
                expires_at_unix: None,
            },
        )
        .expect("persist token");
        auth_revision.set(auth_revision.get().wrapping_add(1));

        cx.update(|window, cx| {
            view.update(cx, |v, cx| v.sync(active_repo, host, settings, window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert!(
            cx.update(|window, _| {
                window
                    .try_find("forge-sidebar-issue-connect-ratelimit")
                    .is_none()
            }),
            "rate-limit banner must disappear after authentication"
        );
        assert!(
            cx.update(|window, _| window.try_find("forge-sidebar-issue-open-42").is_some()),
            "authenticated sidebar must auto-refresh and render Issue #42"
        );
    }

    #[test]
    fn multi_account_per_account_keychain_and_config_roundtrip() {
        let host = MemorySecretHost::new();
        let provider = DummyForgeProvider::new();
        let settings = PluginSettingsStore::default();

        let personal_id = ForgeAccountRecord::make_id("dummy", "dummy.example", "personal");
        let work_id = ForgeAccountRecord::make_id("dummy", "dummy.example", "work");

        persist_account_token_to_host(
            &host,
            &provider,
            "dummy.example",
            &personal_id,
            &OAuthTokenSet {
                access_token: "tok_personal".into(),
                refresh_token: None,
                token_type: "bearer".into(),
                scope: None,
                expires_at_unix: None,
            },
        )
        .expect("persist personal");
        persist_account_token_to_host(
            &host,
            &provider,
            "dummy.example",
            &work_id,
            &OAuthTokenSet {
                access_token: "tok_work".into(),
                refresh_token: None,
                token_type: "bearer".into(),
                scope: None,
                expires_at_unix: None,
            },
        )
        .expect("persist work");

        let mut cfg = ForgePluginConfig::default();
        cfg.upsert_account(ForgeAccountRecord {
            id: personal_id.clone(),
            provider: "dummy".into(),
            host: "dummy.example".into(),
            login: "personal".into(),
            display_name: None,
            emails: vec!["me@personal.dev".into()],
            orgs: Vec::new(),
            ssh_hosts: Vec::new(),
            is_default: true,
        });
        cfg.upsert_account(ForgeAccountRecord {
            id: work_id.clone(),
            provider: "dummy".into(),
            host: "dummy.example".into(),
            login: "work".into(),
            display_name: None,
            emails: vec!["me@acme.io".into()],
            orgs: vec!["acme-corp".into()],
            ssh_hosts: vec!["dummy-work".into()],
            is_default: false,
        });
        save_forge_config(&settings, &cfg);

        let reloaded = load_forge_config(&settings);
        assert_eq!(reloaded.accounts.len(), 2);

        assert!(restore_account_token_from_host(
            &host,
            &provider,
            "dummy.example",
            Some(&personal_id),
            false
        ));
        assert_eq!(
            provider
                .tokens
                .lock()
                .expect("lock")
                .get("dummy.example")
                .map(String::as_str),
            Some("tok_personal")
        );

        assert!(restore_account_token_from_host(
            &host,
            &provider,
            "dummy.example",
            Some(&work_id),
            false
        ));
        assert_eq!(
            provider
                .tokens
                .lock()
                .expect("lock")
                .get("dummy.example")
                .map(String::as_str),
            Some("tok_work")
        );

        clear_account_token_from_host(&host, &provider, "dummy.example", &work_id)
            .expect("clear work");
        assert!(!restore_account_token_from_host(
            &host,
            &provider,
            "dummy.example",
            Some(&work_id),
            false
        ));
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

    #[gpui_kit::test]
    fn forge_sidebar_multi_account_inline_switch_and_404_quick_switch_recovery(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;

        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        });

        let provider: Rc<dyn ForgeProvider> = Rc::new(MultiAccountTokenGatedProvider::new());
        let mut registry = ForgeRegistry::new();
        registry.register(Rc::clone(&provider));
        let registry = Rc::new(registry);
        let auth_revision = Rc::new(Cell::new(0u64));
        let ssh_aliases = Rc::new(BTreeMap::new());
        let settings = Rc::new(PluginSettingsStore::default());
        let host: Arc<dyn githunk_platform::AppHost> = Arc::new(MemorySecretHost::new());

        let personal_id = ForgeAccountRecord::make_id("dummy", "dummy.example", "personal");
        let work_id = ForgeAccountRecord::make_id("dummy", "dummy.example", "work");

        persist_account_token_to_host(
            host.as_ref(),
            provider.as_ref(),
            "dummy.example",
            &personal_id,
            &OAuthTokenSet {
                access_token: "tok_personal".into(),
                refresh_token: None,
                token_type: "bearer".into(),
                scope: None,
                expires_at_unix: None,
            },
        )
        .expect("persist personal");
        persist_account_token_to_host(
            host.as_ref(),
            provider.as_ref(),
            "dummy.example",
            &work_id,
            &OAuthTokenSet {
                access_token: "tok_work_secret".into(),
                refresh_token: None,
                token_type: "bearer".into(),
                scope: None,
                expires_at_unix: None,
            },
        )
        .expect("persist work");

        let mut cfg = ForgePluginConfig::default();
        cfg.upsert_account(ForgeAccountRecord {
            id: personal_id.clone(),
            provider: "dummy".into(),
            host: "dummy.example".into(),
            login: "personal".into(),
            display_name: None,
            emails: Vec::new(),
            orgs: Vec::new(),
            ssh_hosts: Vec::new(),
            is_default: true,
        });
        cfg.upsert_account(ForgeAccountRecord {
            id: work_id.clone(),
            provider: "dummy".into(),
            host: "dummy.example".into(),
            login: "work".into(),
            display_name: None,
            emails: Vec::new(),
            orgs: Vec::new(),
            ssh_hosts: Vec::new(),
            is_default: false,
        });
        save_forge_config(&settings, &cfg);

        // Private repo whose org isn't in `work.orgs` yet -> defaults to `@personal` (default),
        // which hits 404 and offers a 1-click quick-switch button to `@work`.
        let active_repo = Some(ActiveRepoInfo {
            origin: githunk_git_types::RepoOrigin::Local,
            worktree_path: PathBuf::from("/tmp/private-repo"),
            remotes: vec![("origin".into(), "git@dummy.example:secret-org/app.git".into())],
            head_branch: Some("main".into()),
        });

        let mut built_view = None;
        let registry_for_view = Rc::clone(&registry);
        let auth_rev_for_view = Rc::clone(&auth_revision);
        let ssh_for_view = Rc::clone(&ssh_aliases);
        let selected_remotes = Rc::new(RefCell::new(HashMap::new()));
        let (_root, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                ForgeSidebarPanelView::new(
                    ForgeSidebarMode::Issues,
                    registry_for_view,
                    auth_rev_for_view,
                    ssh_for_view,
                    selected_remotes,
                    window,
                    cx,
                )
            });
            built_view = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let view = built_view.expect("ForgeSidebarPanelView mounted");

        let settings_sync = Rc::clone(&settings);
        cx.update(|window, cx| {
            view.update(cx, |v, cx| {
                v.sync(active_repo, host, settings_sync, window, cx)
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        // Inline switcher pills for both accounts AND 404 quick-switch button for `@work` (idx 1) must exist.
        assert!(
            cx.update(|window, _| window.try_find("forge-sidebar-issue-switch-account-0").is_some()),
            "inline switcher pill for @personal must render"
        );
        assert!(
            cx.update(|window, _| window.try_find("forge-sidebar-issue-switch-account-1").is_some()),
            "inline switcher pill for @work must render"
        );
        assert!(
            cx.update(|window, _| window.try_find("forge-sidebar-issue-quick-switch-1").is_some()),
            "404 quick-switch button for @work must render"
        );
        assert!(
            cx.update(|window, _| window.try_find("forge-sidebar-issue-open-99").is_none()),
            "private issue #99 should not load under @personal"
        );

        // Click the 404 quick-switch button -> switches to `@work`, persists Tier-1 binding, and loads #99.
        let quick_switch_bounds = cx
            .update(|window, _| window.try_find("forge-sidebar-issue-quick-switch-1"))
            .expect("quick-switch button bounds");
        cx.simulate_click(
            quick_switch_bounds.bounds().center(),
            gpui_kit::Modifiers::default(),
        );
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert!(
            cx.update(|window, _| window.try_find("forge-sidebar-issue-open-99").is_some()),
            "switching to @work must reload and display private issue #99"
        );
        let persisted = load_forge_config(&settings);
        assert_eq!(
            persisted
                .repo_account_bindings
                .get("dummy:dummy.example/secret-org/app")
                .map(String::as_str),
            Some(work_id.as_str()),
            "switching account must persist Tier-1 repo binding"
        );
    }

    #[test]
    fn forge_commands_are_localized_in_zh_cn_and_en() {
        let plugin = ForgePlugin::new().with_provider(Rc::new(RateLimitedThenAuthedProvider::new()));
        let host: Arc<dyn githunk_platform::AppHost> = Arc::new(MemorySecretHost::new());
        let router: Rc<dyn githunk_backend::BackendRouter> = Rc::new(
            githunk_backend::CompositeBackendRouter::new(githunk_git_types::RepoOrigin::Local),
        );
        let services = Rc::new(githunk_plugin_api::ServiceRegistry::new());
        let settings = Rc::new(githunk_plugin_api::PluginSettingsStore::default());
        let ctx = PluginReadContext {
            active_repo: None,
            host: &host,
            router: &router,
            services: &services,
            settings: &settings,
        };

        rust_i18n::set_locale("zh-CN");
        let zh_cmds = plugin.commands(&ctx);
        assert_eq!(zh_cmds[0].category, "代码托管");
        assert!(zh_cmds[0].label.contains("账号"));
        assert!(zh_cmds[1].label.contains("GitHub"));
        assert!(zh_cmds[2].label.contains("拉取请求"));
        assert!(zh_cmds[3].label.contains("议题"));
        assert_eq!(plugin.display_name(), "代码托管（GitHub / GitLab）");

        rust_i18n::set_locale("en");
        let en_cmds = plugin.commands(&ctx);
        assert_eq!(en_cmds[0].category, "Forge");
        assert!(en_cmds[0].label.contains("GitHub"));
        assert!(en_cmds[1].label.contains("GitHub"));
        assert_eq!(en_cmds[2].label, "Pull Requests / Merge Requests");
        assert_eq!(en_cmds[3].label, "Issues");
    }

    #[test]
    fn origin_tab_icon_and_default_workspace_match_github_and_gitlab() {
        let plugin = ForgePlugin::new();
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

        assert_eq!(
            plugin.origin_tab_icon(&gh_origin),
            Some((GITHUB_ICON_PATH.to_owned(), Some(format!("GitHub ({gh_host})"))))
        );
        assert_eq!(
            plugin.origin_tab_icon(&gl_origin),
            Some((GITLAB_ICON_PATH.to_owned(), Some(format!("GitLab ({gl_host})"))))
        );
        let settings = PluginSettingsStore::default();
        assert_eq!(
            plugin.origin_default_workspace(&gh_origin, &settings),
            Some(("GitHub".to_owned(), WorkspaceColor::Purple))
        );
        assert_eq!(
            plugin.origin_default_workspace(&gl_origin, &settings),
            Some(("GitLab".to_owned(), WorkspaceColor::Orange))
        );
        assert!(plugin.origin_tab_icon(&githunk_git_types::RepoOrigin::Local).is_none());
        assert!(
            plugin
                .origin_default_workspace(&githunk_git_types::RepoOrigin::Local, &settings)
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
            ssh_hosts: Vec::new(),
            is_default: true,
        });
        cfg.upsert_account(ForgeAccountRecord {
            id: acc2.clone(),
            provider: "github".into(),
            host: gh_host.clone(),
            login: "work".into(),
            display_name: None,
            emails: Vec::new(),
            orgs: Vec::new(),
            ssh_hosts: Vec::new(),
            is_default: false,
        });
        cfg.bind_repo(format!("github:{gh_host}/jarven97/githunk"), &acc2);
        save_forge_config(&settings, &cfg);
        assert_eq!(
            plugin.origin_default_workspace(&gh_origin, &settings),
            Some(("GitHub · @work".to_owned(), WorkspaceColor::Purple))
        );

        // RepoToolbar emits Clone to Local for Forge VFS repos on desktop hosts.
        let host: Arc<dyn githunk_platform::AppHost> = Arc::new(MemorySecretHost::new());
        let router: Rc<dyn githunk_backend::BackendRouter> = Rc::new(
            githunk_backend::CompositeBackendRouter::new(githunk_git_types::RepoOrigin::Local),
        );
        let services = Rc::new(githunk_plugin_api::ServiceRegistry::new());
        let vfs_plugin = ForgePlugin::new().with_provider(Rc::new(DummyForgeProvider::new()));
        let vfs_ctx = PluginReadContext {
            active_repo: Some(ActiveRepoInfo {
                origin: gh_origin,
                worktree_path: PathBuf::from(format!("/{gh_host}/jarven97/githunk")),
                remotes: Vec::new(),
                head_branch: Some("main".into()),
            }),
            host: &host,
            router: &router,
            services: &services,
            settings: &settings,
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
    }

    #[test]
    fn parse_remote_repo_input_supports_slugs_nested_groups_and_urls() {
        let mut registry = ForgeRegistry::new();
        registry.register(Rc::new(DummyForgeProvider::new()));
        let ssh_aliases = BTreeMap::new();

        // Standard owner/repo slug with custom host override
        let (prov, repo, alias) = parse_remote_repo_input(
            &registry,
            "acme/widget",
            "dummy",
            Some("self.example"),
            &ssh_aliases,
        )
        .expect("parse slug");
        assert_eq!(prov.id(), "dummy");
        assert_eq!(repo.host, "self.example");
        assert_eq!(repo.namespace, "acme");
        assert_eq!(repo.name, "widget");
        assert!(alias.is_none());

        // Nested GitLab-style group/subgroup/repo
        let (_, nested, _) = parse_remote_repo_input(
            &registry,
            "corp/platform/core-service.git",
            "dummy",
            Some("git.internal.example"),
            &ssh_aliases,
        )
        .expect("parse nested group");
        assert_eq!(nested.namespace, "corp/platform");
        assert_eq!(nested.name, "core-service");

        // Matched remote URL
        let (_, from_remote, _) = parse_remote_repo_input(
            &registry,
            "git@dummy.example:repo.git",
            "dummy",
            None,
            &ssh_aliases,
        )
        .expect("parse ssh remote");
        assert_eq!(from_remote.host, "dummy.example");
        assert_eq!(from_remote.name, "repo");

        // Invalid input rejected
        assert!(parse_remote_repo_input(&registry, "not-a-repo", "dummy", None, &ssh_aliases).is_err());
        assert!(parse_remote_repo_input(&registry, "", "dummy", None, &ssh_aliases).is_err());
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
        assert!(plugin.origin_display_path(&githunk_git_types::RepoOrigin::Local).is_none());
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


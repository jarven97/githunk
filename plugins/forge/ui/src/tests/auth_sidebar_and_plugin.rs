use super::*;
use crate::accounts::repo_binding_key;
use githunk_plugin_forge_api::{AccountAuthStatus, AccountMatchReason, resolve_account_for_repo};

#[test]
fn keychain_token_persist_restore_and_clear_roundtrip() {
    let host = MemorySecretHost::new();
    let provider = DummyForgeProvider::new();
    let account_id = ForgeAccountRecord::make_id("dummy", "dummy.example", "alice");
    let token_set = OAuthTokenSet {
        access_token: "tok_secret_123".into(),
        refresh_token: Some("ref_456".into()),
        token_type: "bearer".into(),
        scope: Some("repo".into()),
        expires_at_unix: Some(1_999_999_999),
    };

    assert!(!restore_account_token_from_host(
        &host,
        &provider,
        "dummy.example",
        Some(&account_id),
    ));
    persist_account_token_to_host(&host, &provider, "dummy.example", &account_id, &token_set)
        .expect("persist token");
    assert!(provider.has_token("dummy.example"));

    let fresh_provider = DummyForgeProvider::new();
    assert!(!fresh_provider.has_token("dummy.example"));
    assert!(restore_account_token_from_host(
        &host,
        &fresh_provider,
        "dummy.example",
        Some(&account_id),
    ));
    assert!(fresh_provider.has_token("dummy.example"));

    clear_account_token_from_host(&host, &fresh_provider, "dummy.example", &account_id)
        .expect("clear token");
    assert!(!fresh_provider.has_token("dummy.example"));
    assert!(!restore_account_token_from_host(
        &host,
        &fresh_provider,
        "dummy.example",
        Some(&account_id),
    ));
}

#[test]
fn forge_plugin_emits_commands_ui_items_and_autolink_decorations() {
    let plugin = ForgePlugin::new()
        .with_provider(Rc::new(DummyForgeProvider::new()))
        .with_provider(Rc::new(RateLimitedThenAuthedProvider::new()));
    let host: Arc<dyn githunk_platform::AppHost> = Arc::new(MemorySecretHost::new());
    let router: Rc<dyn githunk_backend::BackendRouter> = Rc::new(
        githunk_backend::CompositeBackendRouter::new(githunk_core::RepoOrigin::Local),
    );

    let services = Rc::new(githunk_plugin_api::ServiceRegistry::new());
    let settings = Rc::new(githunk_plugin_api::PluginSettingsStore::default());

    let no_repo_ctx = PluginReadContext {
        active_repo: None,
        host: &host,
        router: &router,
        services: services.read_view(),
        settings: settings.read_view(ForgePlugin::ID),
        menu_context: Default::default(),
    };
    assert!(plugin.origin_backend().is_some());

    let cmds_without_repo = plugin.commands(&no_repo_ctx);
    assert_eq!(cmds_without_repo.len(), 5);
    assert_eq!(cmds_without_repo[0].id, ForgePlugin::CMD_AUTH);
    assert_eq!(cmds_without_repo[1].id, "forge.open_dummy_repo");
    assert_eq!(cmds_without_repo[2].id, ForgePlugin::CMD_OPEN_GITHUB_REPO);
    assert_eq!(
        cmds_without_repo[2].icon_path.as_deref(),
        Some(GITHUB_ICON_PATH)
    );
    assert!(!cmds_without_repo[0].disabled);
    assert!(!cmds_without_repo[1].disabled);
    assert!(!cmds_without_repo[2].disabled);
    assert!(cmds_without_repo[3].disabled);
    assert!(cmds_without_repo[4].disabled);

    let dropdown_items = plugin.ui_items(UiSlot::HubOpenRepoDropdown, &no_repo_ctx);
    assert_eq!(dropdown_items.len(), 2);
    assert_eq!(dropdown_items[0].id, "forge.open_dummy_repo");
    assert_eq!(dropdown_items[1].id, ForgePlugin::CMD_OPEN_GITHUB_REPO);
    assert_eq!(
        dropdown_items[1].icon_path.as_deref(),
        Some(GITHUB_ICON_PATH)
    );

    let hub_items = plugin.ui_items(UiSlot::HubHeader, &no_repo_ctx);
    assert_eq!(hub_items.len(), 1);
    assert_eq!(hub_items[0].id, ForgePlugin::CMD_AUTH);

    let with_repo_ctx = PluginReadContext {
        active_repo: Some(ActiveRepoInfo {
            origin: githunk_core::RepoOrigin::Local,
            worktree_path: PathBuf::from("/tmp/repo"),
            remotes: vec![("origin".into(), "git@dummy.example:repo.git".into())],
            head_branch: Some("main".into()),
        }),
        host: &host,
        router: &router,
        services: services.read_view(),
        settings: settings.read_view(ForgePlugin::ID),
        menu_context: Default::default(),
    };
    let cmds_with_repo = plugin.commands(&with_repo_ctx);
    assert!(!cmds_with_repo[1].disabled);
    assert!(!cmds_with_repo[2].disabled);
    assert!(!cmds_with_repo[3].disabled);
    assert!(!cmds_with_repo[4].disabled);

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
            .is_some_and(|u| u.ends_with("/pull/45"))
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
    let settings_store = Rc::new(PluginSettingsStore::default());
    let settings = settings_store.scoped(ForgePlugin::ID);
    let host: Arc<dyn githunk_platform::AppHost> = Arc::new(MemorySecretHost::new());
    let active_repo = Some(ActiveRepoInfo {
        origin: githunk_core::RepoOrigin::Local,
        worktree_path: PathBuf::from("/tmp/repo"),
        remotes: vec![(
            "origin".into(),
            "git@github.com:jarven97/githunk.git".into(),
        )],
        head_branch: Some("main".into()),
    });

    let mut built_view = None;
    let registry_for_view = Rc::clone(&registry);
    let auth_rev_for_view = Rc::clone(&auth_revision);
    let selected_remotes = Rc::new(RefCell::new(HashMap::new()));
    let settings_for_view = settings.clone();
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            ForgeSidebarPanelView::new(
                ForgeSidebarMode::Issues,
                registry_for_view,
                auth_rev_for_view,
                selected_remotes,
                settings_for_view,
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
    cx.update(|window, cx| {
        view.update(cx, |v, cx| v.sync(repo_initial, host_initial, window, cx));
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
        cx.update(|window, _| window
            .try_find("forge-sidebar-issue-issue-card-42")
            .is_none()),
        "no issue row should render before auth"
    );

    // Persist account + token to Keychain and bump auth_revision -> sidebar auto-refreshes and renders #42.
    let account_id = ForgeAccountRecord::make_id("github", "github.com", "octocat");
    let mut cfg = ForgePluginConfig::default();
    cfg.upsert_account(ForgeAccountRecord::new("github", "github.com", "octocat"));
    save_forge_config(&settings, &cfg);
    persist_account_token_to_host(
        host.as_ref(),
        provider.as_ref(),
        "github.com",
        &account_id,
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
        view.update(cx, |v, cx| v.sync(active_repo, host, window, cx));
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
        cx.update(|window, _| window
            .try_find("forge-sidebar-issue-issue-card-42")
            .is_some()),
        "authenticated sidebar must auto-refresh and render Issue #42"
    );
}

#[test]
fn multi_account_per_account_keychain_and_config_roundtrip() {
    let host = MemorySecretHost::new();
    let provider = DummyForgeProvider::new();
    let settings_store = Rc::new(PluginSettingsStore::default());
    let settings = settings_store.scoped(ForgePlugin::ID);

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
        is_default: true,
        auth_status: Default::default(),
    });
    cfg.upsert_account(ForgeAccountRecord {
        id: work_id.clone(),
        provider: "dummy".into(),
        host: "dummy.example".into(),
        login: "work".into(),
        display_name: None,
        emails: vec!["me@acme.io".into()],
        orgs: vec!["acme-corp".into()],
        is_default: false,
        auth_status: Default::default(),
    });
    save_forge_config(&settings, &cfg);

    let reloaded = load_forge_config(&settings);
    assert_eq!(reloaded.accounts.len(), 2);

    assert!(restore_account_token_from_host(
        &host,
        &provider,
        "dummy.example",
        Some(&personal_id),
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

    clear_account_token_from_host(&host, &provider, "dummy.example", &work_id).expect("clear work");
    assert!(!restore_account_token_from_host(
        &host,
        &provider,
        "dummy.example",
        Some(&work_id),
    ));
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
    let settings_store = Rc::new(PluginSettingsStore::default());
    let settings = settings_store.scoped(ForgePlugin::ID);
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
        is_default: true,
        auth_status: Default::default(),
    });
    cfg.upsert_account(ForgeAccountRecord {
        id: work_id.clone(),
        provider: "dummy".into(),
        host: "dummy.example".into(),
        login: "work".into(),
        display_name: None,
        emails: Vec::new(),
        orgs: Vec::new(),
        is_default: false,
        auth_status: Default::default(),
    });
    save_forge_config(&settings, &cfg);

    // Private repo -> defaults to `@personal` (default),
    // which hits 404 and offers a 1-click quick-switch button to `@work`.
    let active_repo = Some(ActiveRepoInfo {
        origin: githunk_core::RepoOrigin::Local,
        worktree_path: PathBuf::from("/tmp/private-repo"),
        remotes: vec![(
            "origin".into(),
            "git@dummy.example:secret-org/app.git".into(),
        )],
        head_branch: Some("main".into()),
    });

    let mut built_view = None;
    let registry_for_view = Rc::clone(&registry);
    let auth_rev_for_view = Rc::clone(&auth_revision);
    let selected_remotes = Rc::new(RefCell::new(HashMap::new()));
    let settings_for_view = settings.clone();
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            ForgeSidebarPanelView::new(
                ForgeSidebarMode::Issues,
                registry_for_view,
                auth_rev_for_view,
                selected_remotes,
                settings_for_view,
                window,
                cx,
            )
        });
        built_view = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    let view = built_view.expect("ForgeSidebarPanelView mounted");

    cx.update(|window, cx| {
        view.update(cx, |v, cx| v.sync(active_repo, host, window, cx));
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    // Header account badge, unified switcher bar, account dropdown trigger, AND 404 quick-switch button must exist.
    let work_quick_switch_id =
        gpui_kit::SharedString::from(format!("forge-sidebar-issue-quick-switch-{work_id}"));
    assert!(
        cx.update(|window, _| {
            window
                .try_find("forge-sidebar-issue-header-account")
                .is_some()
        }),
        "header account badge must render"
    );
    assert!(
        cx.update(|window, _| {
            window
                .try_find("forge-sidebar-issue-unified-switcher-bar")
                .is_some()
        }),
        "unified remote & account switcher bar must render"
    );
    assert!(
        cx.update(|window, _| {
            window
                .try_find("forge-sidebar-issue-account-menu")
                .is_some()
        }),
        "account picker dropdown trigger must render"
    );
    assert!(
        cx.update(|window, _| window.try_find(work_quick_switch_id.clone()).is_some()),
        "404 quick-switch button for @work must render"
    );
    assert!(
        cx.update(|window, _| window
            .try_find("forge-sidebar-issue-issue-card-99")
            .is_none()),
        "private issue #99 should not load under @personal"
    );

    // Click the 404 quick-switch button -> switches to `@work`, persists Tier-1 binding, and loads #99.
    let quick_switch_bounds = cx
        .update(|window, _| window.try_find(work_quick_switch_id.clone()))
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
        cx.update(|window, _| window
            .try_find("forge-sidebar-issue-issue-card-99")
            .is_some()),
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
    let _guard = crate::lock_locale_for_test();
    let plugin = ForgePlugin::new().with_provider(Rc::new(RateLimitedThenAuthedProvider::new()));
    let host: Arc<dyn githunk_platform::AppHost> = Arc::new(MemorySecretHost::new());
    let router: Rc<dyn githunk_backend::BackendRouter> = Rc::new(
        githunk_backend::CompositeBackendRouter::new(githunk_core::RepoOrigin::Local),
    );
    let services = Rc::new(githunk_plugin_api::ServiceRegistry::new());
    let settings = Rc::new(githunk_plugin_api::PluginSettingsStore::default());
    let ctx = PluginReadContext {
        active_repo: None,
        host: &host,
        router: &router,
        services: services.read_view(),
        settings: settings.read_view(ForgePlugin::ID),
        menu_context: Default::default(),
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
fn non_destructive_sign_out_and_token_expired_preserve_bindings() {
    let mut cfg = ForgePluginConfig::default();
    let work_id = ForgeAccountRecord::make_id("dummy", "dummy.example", "work");
    let personal_id = ForgeAccountRecord::make_id("dummy", "dummy.example", "personal");
    cfg.upsert_account(ForgeAccountRecord {
        id: personal_id.clone(),
        provider: "dummy".into(),
        host: "dummy.example".into(),
        login: "personal".into(),
        display_name: None,
        emails: Vec::new(),
        orgs: Vec::new(),
        is_default: true,
        auth_status: AccountAuthStatus::Active,
    });
    cfg.upsert_account(ForgeAccountRecord {
        id: work_id.clone(),
        provider: "dummy".into(),
        host: "dummy.example".into(),
        login: "work".into(),
        display_name: None,
        emails: Vec::new(),
        orgs: Vec::new(),
        is_default: false,
        auth_status: AccountAuthStatus::Active,
    });
    let repo = ForgeRepoRef {
        provider_id: "dummy".into(),
        host: "dummy.example".into(),
        namespace: "secret-org".into(),
        name: "app".into(),
    };
    let key = repo_binding_key(&repo);
    cfg.bind_repo(key.clone(), work_id.clone());

    // Mark token expired -> preserves binding and status is TokenExpired.
    assert!(cfg.mark_account_token_expired(&work_id));
    let resolved = resolve_account_for_repo(&cfg, &repo, &[key.as_str()]).expect("resolved");
    assert_eq!(resolved.account.id, work_id);
    assert_eq!(resolved.reason, AccountMatchReason::ExplicitRepoBinding);
    assert_eq!(resolved.account.auth_status, AccountAuthStatus::TokenExpired);

    // Non-destructive sign out -> preserves binding and status is SignedOut.
    assert!(cfg.sign_out_account(&work_id));
    let signed_out = resolve_account_for_repo(&cfg, &repo, &[key.as_str()]).expect("resolved");
    assert_eq!(signed_out.account.id, work_id);
    assert_eq!(signed_out.account.auth_status, AccountAuthStatus::SignedOut);
    assert_eq!(cfg.bound_account_id(&key), Some(work_id.as_str()));

    // Restoring active after in-place token update preserves is_default and binding.
    assert!(cfg.mark_account_active(&work_id));
    let restored = resolve_account_for_repo(&cfg, &repo, &[key.as_str()]).expect("resolved");
    assert_eq!(restored.account.id, work_id);
    assert_eq!(restored.account.auth_status, AccountAuthStatus::Active);
    assert!(cfg.find_account(&personal_id).unwrap().is_default);
}

#[test]
fn auth_dialog_active_repo_highlight_bind_unbind_and_non_destructive_sign_out() {
    use crate::auth_dialog::accounts_list::{
        apply_bind_repo, apply_sign_out_account, apply_unbind_repo,
        resolve_dialog_active_repo_state,
    };

    let settings_store = Rc::new(PluginSettingsStore::default());
    let settings = settings_store.scoped(ForgePlugin::ID);
    let personal_id = ForgeAccountRecord::make_id("dummy", "dummy.example", "personal");
    let work_id = ForgeAccountRecord::make_id("dummy", "dummy.example", "work");

    let mut cfg = ForgePluginConfig::default();
    cfg.upsert_account(ForgeAccountRecord {
        id: personal_id.clone(),
        provider: "dummy".into(),
        host: "dummy.example".into(),
        login: "personal".into(),
        display_name: None,
        emails: Vec::new(),
        orgs: Vec::new(),
        is_default: true,
        auth_status: AccountAuthStatus::Active,
    });
    cfg.upsert_account(ForgeAccountRecord {
        id: work_id.clone(),
        provider: "dummy".into(),
        host: "dummy.example".into(),
        login: "work".into(),
        display_name: None,
        emails: Vec::new(),
        orgs: Vec::new(),
        is_default: false,
        auth_status: AccountAuthStatus::Active,
    });
    save_forge_config(&settings, &cfg);

    let repo = ForgeRepoRef {
        provider_id: "dummy".into(),
        host: "dummy.example".into(),
        namespace: "acme".into(),
        name: "service".into(),
    };
    let initial = resolve_dialog_active_repo_state(&cfg, &repo);
    assert_eq!(initial.resolved_account_id.as_deref(), Some(personal_id.as_str()));
    assert_eq!(initial.resolved_reason, Some(AccountMatchReason::HostDefault));
    assert!(initial.explicitly_bound_account_id.is_none());

    // Bind current repo to `@work` -> dialog highlights `@work` as ExplicitRepoBinding.
    let bound_cfg = apply_bind_repo(&settings, &initial.binding_key, &work_id);
    let bound_state = resolve_dialog_active_repo_state(&bound_cfg, &repo);
    assert_eq!(bound_state.resolved_account_id.as_deref(), Some(work_id.as_str()));
    assert_eq!(
        bound_state.resolved_reason,
        Some(AccountMatchReason::ExplicitRepoBinding)
    );
    assert_eq!(
        bound_state.explicitly_bound_account_id.as_deref(),
        Some(work_id.as_str())
    );

    // Non-destructive sign-out marks `@work` SignedOut without losing the binding.
    let signed_out_cfg = apply_sign_out_account(&settings, &work_id);
    assert_eq!(
        signed_out_cfg.find_account(&work_id).unwrap().auth_status,
        AccountAuthStatus::SignedOut
    );
    assert_eq!(
        signed_out_cfg.bound_account_id(&initial.binding_key),
        Some(work_id.as_str())
    );

    // Unbind current repo -> falls back to host default (`@personal`).
    let unbound_cfg = apply_unbind_repo(&settings, &initial.binding_key);
    let unbound_state = resolve_dialog_active_repo_state(&unbound_cfg, &repo);
    assert_eq!(
        unbound_state.resolved_account_id.as_deref(),
        Some(personal_id.as_str())
    );
    assert_eq!(
        unbound_state.resolved_reason,
        Some(AccountMatchReason::HostDefault)
    );
    assert!(unbound_state.explicitly_bound_account_id.is_none());
}

#[gpui_kit::test]
fn update_account_token_in_place_preserves_default_and_bindings_and_restores_active(
    cx: &mut gpui_kit::TestAppContext,
) {
    let host: Arc<dyn githunk_platform::AppHost> = Arc::new(MemorySecretHost::new());
    let provider: Rc<dyn ForgeProvider> = Rc::new(DummyForgeProvider::new());
    let settings_store = Rc::new(PluginSettingsStore::default());
    let settings = settings_store.scoped(ForgePlugin::ID);

    let work_id = ForgeAccountRecord::make_id("dummy", "dummy.example", "work");
    let mut cfg = ForgePluginConfig::default();
    cfg.upsert_account(ForgeAccountRecord {
        id: work_id.clone(),
        provider: "dummy".into(),
        host: "dummy.example".into(),
        login: "work".into(),
        display_name: None,
        emails: Vec::new(),
        orgs: Vec::new(),
        is_default: true,
        auth_status: AccountAuthStatus::TokenExpired,
    });
    cfg.bind_repo("dummy:dummy.example/acme/app", work_id.clone());
    save_forge_config(&settings, &cfg);

    let host_clone = Arc::clone(&host);
    let provider_clone = Rc::clone(&provider);
    let settings_clone = settings.clone();
    let work_id_clone = work_id.clone();
    let result_slot: Rc<RefCell<Option<Result<ForgeAccountRecord, String>>>> =
        Rc::new(RefCell::new(None));
    let result_slot_clone = Rc::clone(&result_slot);
    cx.spawn(async move |_| {
        let res = crate::accounts::update_account_token_in_place(
            host_clone,
            provider_clone,
            work_id_clone,
            "dummy.example".into(),
            OAuthTokenSet {
                access_token: "tok_refreshed_999".into(),
                refresh_token: None,
                token_type: "bearer".into(),
                scope: Some("repo".into()),
                expires_at_unix: None,
            },
            settings_clone,
        )
        .await;
        *result_slot_clone.borrow_mut() = Some(res);
    })
    .detach();
    cx.run_until_parked();
    let updated = result_slot
        .borrow_mut()
        .take()
        .expect("in-place update task completed")
        .expect("in-place update");
    assert_eq!(updated.id, work_id);
    assert_eq!(updated.auth_status, AccountAuthStatus::Active);
    assert!(updated.is_default);

    let reloaded = load_forge_config(&settings);
    assert_eq!(
        reloaded.bound_account_id("dummy:dummy.example/acme/app"),
        Some(work_id.as_str())
    );
    assert_eq!(
        crate::accounts::read_account_token_from_host(
            host.as_ref(),
            "dummy",
            "dummy.example",
            &work_id
        )
        .as_deref(),
        Some("tok_refreshed_999")
    );
}

#[gpui_kit::test]
fn forge_sidebar_clear_binding_restores_default_and_expired_status_renders_inline(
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
    let settings_store = Rc::new(PluginSettingsStore::default());
    let settings = settings_store.scoped(ForgePlugin::ID);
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
        is_default: true,
        auth_status: AccountAuthStatus::Active,
    });
    cfg.upsert_account(ForgeAccountRecord {
        id: work_id.clone(),
        provider: "dummy".into(),
        host: "dummy.example".into(),
        login: "work".into(),
        display_name: None,
        emails: Vec::new(),
        orgs: Vec::new(),
        is_default: false,
        auth_status: AccountAuthStatus::TokenExpired,
    });
    cfg.bind_repo("dummy:dummy.example/secret-org/app", work_id.clone());
    save_forge_config(&settings, &cfg);

    let active_repo = Some(ActiveRepoInfo {
        origin: githunk_core::RepoOrigin::Local,
        worktree_path: PathBuf::from("/tmp/private-repo"),
        remotes: vec![("origin".into(), "git@dummy.example:secret-org/app.git".into())],
        head_branch: Some("main".into()),
    });

    let mut built_view = None;
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            ForgeSidebarPanelView::new(
                ForgeSidebarMode::Issues,
                Rc::clone(&registry),
                Rc::clone(&auth_revision),
                Rc::new(RefCell::new(HashMap::new())),
                settings.clone(),
                window,
                cx,
            )
        });
        built_view = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    let view = built_view.expect("view mounted");

    cx.update(|window, cx| {
        view.update(cx, |v, cx| v.sync(active_repo, host, window, cx));
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    // Bound TokenExpired account renders inline header badge & account menu without blocking.
    assert!(cx.update(|window, _| window.try_find("forge-sidebar-issue-header-account").is_some()));
    assert!(cx.update(|window, _| window.try_find("forge-sidebar-issue-account-menu").is_some()));

    // Clear binding -> falls back to `@personal` default and removes persisted binding.
    cx.update(|_, cx| {
        view.update(cx, |v, cx| v.clear_account_binding(cx));
    });
    cx.run_until_parked();
    let updated = load_forge_config(&settings);
    assert!(!updated.repo_account_bindings.contains_key("dummy:dummy.example/secret-org/app"));
}

use super::*;
use crate::accounts::repo_binding_key;
use githunk_plugin_forge_api::{AccountAuthStatus, AccountMatchReason, resolve_account_for_repo};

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
    assert_eq!(
        resolved.account.auth_status,
        AccountAuthStatus::TokenExpired
    );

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
    assert_eq!(
        initial.resolved_account_id.as_deref(),
        Some(personal_id.as_str())
    );
    assert_eq!(
        initial.resolved_reason,
        Some(AccountMatchReason::HostDefault)
    );
    assert!(initial.explicitly_bound_account_id.is_none());

    // Bind current repo to `@work` -> dialog highlights `@work` as ExplicitRepoBinding.
    let bound_cfg = apply_bind_repo(&settings, &initial.binding_key, &work_id);
    let bound_state = resolve_dialog_active_repo_state(&bound_cfg, &repo);
    assert_eq!(
        bound_state.resolved_account_id.as_deref(),
        Some(work_id.as_str())
    );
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
        remotes: vec![(
            "origin".into(),
            "git@dummy.example:secret-org/app.git".into(),
        )],
        head_branch: Some("main".into()),
        repo_context: None,
        worktree_paths: Vec::new(),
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
    assert!(cx.update(|window, _| {
        window
            .try_find("forge-sidebar-issue-header-account")
            .is_some()
    }));
    assert!(cx.update(|window, _| {
        window
            .try_find("forge-sidebar-issue-account-menu")
            .is_some()
    }));

    // Clear binding -> falls back to `@personal` default and removes persisted binding.
    cx.update(|_, cx| {
        view.update(cx, |v, cx| v.clear_account_binding(cx));
    });
    cx.run_until_parked();
    let updated = load_forge_config(&settings);
    assert!(
        !updated
            .repo_account_bindings
            .contains_key("dummy:dummy.example/secret-org/app")
    );
}

use super::*;
use std::sync::Arc;

struct TestHost;

impl githunk_platform::AppHost for TestHost {
    fn capabilities(&self) -> githunk_platform::HostCapabilities {
        githunk_platform::HostCapabilities::desktop()
    }
}

struct LocaleTestGuard(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

impl Drop for LocaleTestGuard {
    fn drop(&mut self) {
        rust_i18n::set_locale("en");
    }
}

fn lock_locale_for_test() -> LocaleTestGuard {
    static LOCALE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LocaleTestGuard(LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner()))
}

#[gpui_kit::test]
fn ssh_plugin_exposes_metadata_commands_and_hub_action(cx: &mut gpui_kit::TestAppContext) {
    let _locale_guard = lock_locale_for_test();
    rust_i18n::set_locale("en");
    let plugin = Rc::new(SshRemotePlugin::new(None));
    assert_eq!(plugin.id(), SshRemotePlugin::ID);
    assert!(!plugin.display_name().trim().is_empty());

    let mut plugin_host = githunk_plugin_api::PluginHost::new();
    plugin_host.register(Rc::clone(&plugin) as Rc<dyn WorkbenchPlugin>);
    let backends = cx.update(|cx| plugin_host.mount_all(cx).expect("mount remote plugin"));
    assert_eq!(backends.len(), 1);
    assert!(backends[0].supports(&githunk_core::RepoOrigin::RemoteWeb {
        endpoint: format!("{}://localhost:7878/ws", "ws"),
    }));

    let host: Arc<dyn githunk_platform::AppHost> = Arc::new(TestHost);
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
        settings: settings.read_view(SshRemotePlugin::ID),
        menu_context: Default::default(),
    };
    let cmds = plugin_host.collect_commands(&ctx);
    assert_eq!(cmds.len(), 1);
    assert_eq!(cmds[0].id, SshRemotePlugin::CMD_CONNECT);
    assert_eq!(cmds[0].category, "Repo");
    assert!(cmds[0].keywords.iter().any(|k| k == "ssh"));
    assert!(cmds[0].keywords.iter().any(|k| k == "wss"));

    rust_i18n::set_locale("zh-CN");
    assert_eq!(plugin.display_name(), "远程 SSH");
    assert_eq!(plugin_host.collect_commands(&ctx)[0].category, "仓库");
    rust_i18n::set_locale("en");

    let hub_items = plugin.ui_items(UiSlot::HubOpenRepoDropdown, &ctx);
    assert_eq!(hub_items.len(), 1);
    assert_eq!(hub_items[0].id, SshRemotePlugin::CMD_CONNECT);

    assert!(services.get::<RemoteSessionKey>().is_none());
    services.provide::<RemoteSessionKey>(plugin.session_service());
    let session_svc = services
        .get::<RemoteSessionKey>()
        .expect("RemoteSessionKey should resolve once registered");
    assert_eq!(
        session_svc.transport_names(),
        vec!["Remote SSH".to_owned(), "HTTPS / WSS".to_owned()]
    );
}

#[gpui_kit::test]
fn empty_remote_plugin_has_no_backend_and_ignores_other_slots(cx: &mut gpui_kit::TestAppContext) {
    let plugin = Rc::new(SshRemotePlugin::empty());
    let mut plugin_host = githunk_plugin_api::PluginHost::new();
    plugin_host.register(Rc::clone(&plugin) as Rc<dyn WorkbenchPlugin>);
    let backends = cx.update(|cx| plugin_host.mount_all(cx).expect("mount empty remote"));
    assert!(backends.is_empty());
    assert!(plugin.session_service().transport_names().is_empty());

    let host: Arc<dyn githunk_platform::AppHost> = Arc::new(TestHost);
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
        settings: settings.read_view(SshRemotePlugin::ID),
        menu_context: Default::default(),
    };
    assert!(plugin.ui_items(UiSlot::RepoToolbar, &ctx).is_empty());
    assert!(plugin.ui_items(UiSlot::HubHeader, &ctx).is_empty());
}

#[gpui_kit::test]
fn remote_plugin_mounts_and_provides_session_service(cx: &mut gpui_kit::TestAppContext) {
    let mut host = githunk_plugin_api::PluginHost::new();
    host.register(Rc::new(SshRemotePlugin::new(None)));
    cx.update(|cx| {
        host.mount_all(cx).expect("mount remote plugin");
    });
    assert!(host.services().has::<RemoteSessionKey>());
    let svc = host.services().get::<RemoteSessionKey>().unwrap();
    assert!(!svc.transport_names().is_empty());
}

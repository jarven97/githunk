use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_api::{NoopShellNavigator, PluginContext, PluginSettingsStore, ServiceRegistry};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext as _, Modifiers, TestAppContext, VisualTestContext, div, prelude::*};

use crate::connect_dialog::open_connect_dialog;

struct EmptyHost;

impl gpui_kit::Render for EmptyHost {
    fn render(
        &mut self,
        _window: &mut gpui_kit::Window,
        _cx: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        div().size_full()
    }
}

struct TestHost;

impl githunk_platform::AppHost for TestHost {
    fn capabilities(&self) -> githunk_platform::HostCapabilities {
        githunk_platform::HostCapabilities::desktop()
    }
}

fn make_plugin_context(opened_count: Rc<Cell<usize>>) -> PluginContext {
    let host: Arc<dyn githunk_platform::AppHost> = Arc::new(TestHost);
    let router: Rc<dyn githunk_backend::BackendRouter> = Rc::new(
        githunk_backend::CompositeBackendRouter::new(githunk_core::RepoOrigin::Local),
    );
    let services = Rc::new(ServiceRegistry::new());
    let settings = Rc::new(PluginSettingsStore::default());
    PluginContext {
        active_repo: None,
        host,
        router,
        services: services.read_view(),
        settings: settings.scoped(crate::SshRemotePlugin::ID),
        open_repository: Rc::new(move |_, _, _| opened_count.set(opened_count.get() + 1)),
        refresh_active_tab: Rc::new(|_| {}),
        notify: Rc::new(|_| {}),
        open_sidebar_view: Rc::new(|_, _, _| {}),
        open_clone_dialog: Rc::new(|_, _, _| {}),
        nav: Rc::new(NoopShellNavigator),
        menu_context: Default::default(),
        finish_command_palette: None,
    }
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

#[gpui_kit::test]
async fn connect_dialog_switches_modes_and_validates_empty_inputs(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let opened = Rc::new(Cell::new(0usize));
    let ctx = make_plugin_context(Rc::clone(&opened));

    let (_root, cx) = cx.add_window_view(|window, cx| {
        let inner = cx.new(|_| EmptyHost);
        Root::new(inner, window, cx)
    });
    let cx: &mut VisualTestContext = cx;

    cx.update(|window, cx| {
        open_connect_dialog(ctx, None, window, cx);
    });
    pump(cx);

    assert!(
        cx.update(|window, _| window.try_find("remote-mode-ssh").is_some()),
        "SSH mode button should render"
    );
    assert!(
        cx.update(|window, _| window.try_find("remote-mode-wss").is_some()),
        "WebSocket mode button should render"
    );
    assert!(
        cx.update(|window, _| window.try_find("remote-ssh-connect").is_some()),
        "connect submit button should render"
    );
    assert!(
        cx.update(|window, _| window.try_find("remote-ssh-advanced-toggle").is_some()),
        "SSH advanced toggle should render in SSH mode"
    );

    // Submitting with empty SSH host/path must keep dialog open and not call open_repository.
    let connect_btn = cx
        .update(|window, _| window.try_find("remote-ssh-connect"))
        .expect("connect button bounds");
    cx.simulate_click(connect_btn.bounds().center(), Modifiers::default());
    pump(cx);
    assert_eq!(opened.get(), 0);
    assert!(
        cx.update(|window, _| window.try_find("remote-ssh-connect").is_some()),
        "dialog should stay open on empty SSH validation error"
    );

    // Switch to WebSocket mode -> SSH advanced toggle disappears.
    let wss_btn = cx
        .update(|window, _| window.try_find("remote-mode-wss"))
        .expect("wss mode button bounds");
    cx.simulate_click(wss_btn.bounds().center(), Modifiers::default());
    pump(cx);
    assert!(
        cx.update(|window, _| window.try_find("remote-ssh-advanced-toggle").is_none()),
        "SSH advanced toggle should hide in WebSocket mode"
    );

    // Submitting with empty WS URL/path keeps dialog open and does not open repository.
    let connect_btn = cx
        .update(|window, _| window.try_find("remote-ssh-connect"))
        .expect("connect button bounds in WS mode");
    cx.simulate_click(connect_btn.bounds().center(), Modifiers::default());
    pump(cx);
    assert_eq!(opened.get(), 0);
    assert!(
        cx.update(|window, _| window.try_find("remote-ssh-connect").is_some()),
        "dialog should stay open on empty WS validation error"
    );

    // Switch back to SSH mode -> SSH advanced toggle reappears.
    let ssh_btn = cx
        .update(|window, _| window.try_find("remote-mode-ssh"))
        .expect("ssh mode button bounds");
    cx.simulate_click(ssh_btn.bounds().center(), Modifiers::default());
    pump(cx);
    assert!(
        cx.update(|window, _| window.try_find("remote-ssh-advanced-toggle").is_some()),
        "SSH advanced toggle should reappear when switching back to SSH mode"
    );
}

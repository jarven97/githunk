use std::cell::RefCell;
use std::rc::Rc;

use githunk_plugin_api::{
    ActivePluginRegistrar, PluginError, PluginManifest, PluginRegistrar, ServiceKey, WindowOverlay,
    WindowOverlayActiveCallback, WindowOverlayHostKey, WorkbenchPlugin,
};
use gpui_kit::component::Theme;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EntityId, IntoElement, MouseButton, Pixels,
    Point, Render, Subscription, Window, div,
};

use super::*;

struct FakeOverlayView;

impl Render for FakeOverlayView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

struct FakeWindowOverlay(Entity<FakeOverlayView>);

impl WindowOverlay for FakeWindowOverlay {
    fn overlay_id(&self) -> EntityId {
        self.0.entity_id()
    }

    fn is_active_in_main_window(&self, _cx: &App) -> bool {
        true
    }

    fn observe_active_state(
        &self,
        on_change: WindowOverlayActiveCallback,
        cx: &mut App,
    ) -> Subscription {
        cx.observe(&self.0, move |_, cx| {
            on_change(true, cx);
        })
    }

    fn handle_mouse_move(
        &self,
        _position: Point<Pixels>,
        _pressed_button: Option<MouseButton>,
        _window: &Window,
        _cx: &mut App,
    ) {
    }

    fn handle_mouse_up(&self, _position: Point<Pixels>, _window: &Window, _cx: &mut App) {}

    fn render_layers(&self, _: &mut Window, _: &mut App) -> Vec<AnyElement> {
        vec![self.0.clone().into_any_element()]
    }
}

struct FakeOverlayRuntime {
    view: Entity<FakeOverlayView>,
}

struct FakeOverlayRuntimeKey;

impl ServiceKey for FakeOverlayRuntimeKey {
    type Service = FakeOverlayRuntime;
}

struct FakeOverlayPlugin {
    overlay_host: RefCell<Option<Rc<dyn githunk_plugin_api::WindowOverlayHost>>>,
}

impl FakeOverlayPlugin {
    const ID: &'static str = "fake-overlay-test";

    fn new() -> Self {
        Self {
            overlay_host: RefCell::new(None),
        }
    }
}

impl WorkbenchPlugin for FakeOverlayPlugin {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn display_name(&self) -> String {
        "Fake Overlay".to_owned()
    }

    fn manifest(&self) -> PluginManifest {
        PluginManifest::simple(Self::ID, "Fake Overlay").with_toggleable(true)
    }

    fn on_mount(
        &self,
        _registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        Ok(())
    }

    fn on_activate(
        &self,
        registrar: &mut ActivePluginRegistrar<'_>,
        cx: &mut App,
    ) -> Result<(), PluginError> {
        let view = cx.new(|_| FakeOverlayView);
        registrar.provide_service::<FakeOverlayRuntimeKey>(Rc::new(FakeOverlayRuntime {
            view: view.clone(),
        }));
        if let Some(host) = registrar.services().get::<WindowOverlayHostKey>() {
            host.attach_overlay(Rc::new(FakeWindowOverlay(view)), cx);
            *self.overlay_host.borrow_mut() = Some(host);
        }
        Ok(())
    }

    fn on_deactivate(&self, cx: &mut App) {
        if let Some(host) = self.overlay_host.borrow_mut().take() {
            host.detach_overlay(cx);
        }
    }
}

#[gpui_kit::test]
fn desktop_dynamically_attaches_and_detaches_plugin_overlay_on_toggle(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });

    let mut app_slot = None;
    let (drop_target, cx) = cx.add_window_view(|window, cx| {
        let mut settings = crate::settings::AppSettings::default();
        settings
            .disabled_plugins
            .insert(FakeOverlayPlugin::ID.to_owned());
        let app = cx.new(|cx| {
            let mut app = crate::platform_host::new_desktop_app(
                StartupConfig {
                    settings,
                    workspaces: crate::workspaces::WorkspaceStore::default(),
                    keymap: crate::keymap::KeymapStore::default(),
                },
                window,
                cx,
            )
            .with_plugin(Rc::new(FakeOverlayPlugin::new()));
            app.mount_plugins(cx);
            app
        });
        assert!(
            app.read(cx)
                .plugins
                .services()
                .get::<FakeOverlayRuntimeKey>()
                .is_none(),
            "disabled plugin must not publish its runtime service on startup"
        );
        app_slot = Some(app.clone());
        crate::drag_drop::DropTarget::new(app, |_, _| {})
    });
    let app = app_slot.expect("GitHunk created with FakeOverlayPlugin disabled");

    // Register the generic overlay host service just like main.rs does.
    cx.update(|_, cx| {
        let host = crate::drag_drop::overlay_host(&drop_target);
        app.read(cx)
            .plugins
            .services()
            .provide_protected::<crate::drag_drop::DesktopWindowOverlayHostKey>(host);
    });

    // Rendering with no overlay attached must not panic.
    cx.update(|window, cx| window.render_frame(cx));
    cx.update(|_, cx| {
        assert!(drop_target.read(cx).overlay_id().is_none());
    });

    // Re-enabling the plugin at runtime activates its service and attaches
    // its overlay through the generic WindowOverlayHost service.
    app.update(cx, |app, cx| {
        app.set_plugin_enabled(FakeOverlayPlugin::ID, true, cx);
    });
    cx.update(|_, cx| {
        let runtime = app
            .read(cx)
            .plugins
            .services()
            .get::<FakeOverlayRuntimeKey>()
            .expect("re-enabled plugin must register its runtime service");
        assert_eq!(
            drop_target.read(cx).overlay_id(),
            Some(runtime.view.entity_id())
        );
    });
    cx.update(|window, cx| window.render_frame(cx));

    // Disabling the plugin again removes the service and detaches DropTarget.
    app.update(cx, |app, cx| {
        app.set_plugin_enabled(FakeOverlayPlugin::ID, false, cx);
    });
    cx.update(|_, cx| {
        assert!(
            app.read(cx)
                .plugins
                .services()
                .get::<FakeOverlayRuntimeKey>()
                .is_none()
        );
        assert!(drop_target.read(cx).overlay_id().is_none());
        assert!(!drop_target.read(cx).is_caching_content());
    });
    cx.update(|window, cx| window.render_frame(cx));
}

#[gpui_kit::test]
fn desktop_persists_plugin_settings_to_disk(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });

    let (app, cx) = cx.add_window_view(|window, cx| {
        let mut app = crate::platform_host::new_desktop_app(
            StartupConfig {
                settings: crate::settings::AppSettings::default(),
                workspaces: crate::workspaces::WorkspaceStore::default(),
                keymap: crate::keymap::KeymapStore::default(),
            },
            window,
            cx,
        )
        .with_plugin(Rc::new(FakeOverlayPlugin::new()));
        app.mount_plugins(cx);
        app
    });

    let path = std::env::temp_dir().join(format!(
        "githunk-desktop-plugin-settings-{}-{}.json",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    app.update(cx, |app, cx| {
        app.settings_form.settings_path = Some(path.clone());
        app.set_plugin_setting(
            FakeOverlayPlugin::ID,
            "mode",
            serde_json::Value::String("floating".to_owned()),
            cx,
        );
    });
    cx.update(|window, cx| window.render_frame(cx));

    assert_eq!(
        crate::settings::AppSettings::load(&path)
            .plugins
            .get(FakeOverlayPlugin::ID)
            .and_then(|v| v.get("mode"))
            .and_then(|v| v.as_str()),
        Some("floating")
    );

    fs::remove_file(path).expect("remove desktop plugin settings fixture");
}

#[cfg(any(feature = "plugin-github", feature = "plugin-gitlab"))]
#[gpui_kit::test]
fn desktop_hub_navigation_rail_shows_forge_accounts_entry(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (app, cx) = cx.add_window_view(new_test_desktop_app);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.open_hub(cx));
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let nav_views: Vec<(&'static str, i32)> = cx.update(|_, cx| {
        app.read(cx)
            .visible_plugin_views_for_slot(githunk_plugin_api::ViewSlot::NavigationPage, cx)
            .into_iter()
            .map(|v| (v.id, v.order))
            .collect()
    });
    assert!(
        nav_views
            .iter()
            .any(|(id, _)| *id == githunk_plugin_forge_ui::ForgePlugin::VIEW_ACCOUNTS),
        "desktop Hub must expose Forge Accounts in NavigationPage slot, got {nav_views:?}"
    );
    let btn = cx
        .update(|window, _| window.try_find("hub-nav:forge.accounts"))
        .expect("hub-nav:forge.accounts button must be rendered in Hub navigation rail");
    let bounds = btn.bounds();
    let vp = cx.update(|window, _| window.viewport_size());
    assert!(
        bounds.size.width > gpui_kit::px(0.0)
            && bounds.size.height > gpui_kit::px(0.0)
            && bounds.bottom() <= vp.height,
        "hub-nav:forge.accounts must have visible in-viewport bounds, got {bounds:?} in {vp:?}"
    );
}

#[gpui_kit::test]
fn desktop_push_rejected_does_not_open_log_panel_with_log_panel_plugin(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::component::WindowExt as _;

    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });

    let repo = test_repo();
    let nonce = NEXT_REPO.fetch_add(1, Ordering::Relaxed);
    let base_dir = repo.path.parent().expect("repo parent dir").to_path_buf();
    let remote_dir = base_dir.join(format!(
        "githunk-desktop-push-rej-remote-{}-{nonce}.git",
        std::process::id()
    ));
    let peer_dir = base_dir.join(format!(
        "githunk-desktop-push-rej-peer-{}-{nonce}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&remote_dir);
    let _ = fs::remove_dir_all(&peer_dir);

    run_git(&base_dir, &["init", "--bare", remote_dir.to_str().unwrap()]);
    run_git(
        &repo.path,
        &["remote", "add", "origin", remote_dir.to_str().unwrap()],
    );
    run_git(&repo.path, &["push", "-u", "origin", "main"]);

    // Advance origin/main from a peer clone so local push is rejected (non-fast-forward).
    run_git(
        &base_dir,
        &[
            "clone",
            "-b",
            "main",
            remote_dir.to_str().unwrap(),
            peer_dir.to_str().unwrap(),
        ],
    );
    run_git(&peer_dir, &["config", "user.name", "Peer User"]);
    run_git(&peer_dir, &["config", "user.email", "peer@example.invalid"]);
    fs::write(peer_dir.join("remote.txt"), "remote\n").expect("write remote file");
    run_git(&peer_dir, &["add", "remote.txt"]);
    run_git(&peer_dir, &["commit", "-m", "remote commit"]);
    run_git(&peer_dir, &["push", "origin", "main"]);

    // Create a diverging local commit.
    fs::write(repo.path.join("local.txt"), "local\n").expect("write local file");
    run_git(&repo.path, &["add", "local.txt"]);
    run_git(&repo.path, &["commit", "-m", "local commit"]);

    let mut built = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let app = cx.new(|cx| new_test_desktop_app(window, cx));
        built = Some(app.clone());
        gpui_kit::base::Root::new(app, window, cx)
    });
    let app = built.expect("desktop app entity");
    let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    };

    app.update(cx, |app, cx| {
        app.open_repository(repo.path.clone(), cx);
    });
    for _ in 0..10 {
        draw_frames(cx);
        let ready = cx.update(|_, cx| {
            app.read(cx)
                .active_tab()
                .is_some_and(|tab| tab.read(cx).snapshot.is_some())
        });
        if ready {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    app.update(cx, |app, cx| app.run_push_action(cx));
    for _ in 0..15 {
        draw_frames(cx);
        if cx.debug_bounds("push-rejected-dialog").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    // Drain any deferred panel-open callbacks triggered by plugins (e.g. LogPanelPlugin).
    draw_frames(cx);

    assert!(
        cx.debug_bounds("push-rejected-dialog").is_some(),
        "non-fast-forward push should open the push-rejected dialog"
    );
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "push-rejected dialog should be active"
    );
    let log_panel_open = cx.update(|_, cx| app.read(cx).bottom_panel.log_panel_open);
    assert!(
        !log_panel_open,
        "push-rejected dialog must NOT open the bottom log panel even with LogPanelPlugin mounted"
    );
    assert_eq!(
        cx.debug_bounds("log-panel"),
        None,
        "log-panel must not be rendered when push-rejected dialog handles the failure"
    );

    let _ = fs::remove_dir_all(&remote_dir);
    let _ = fs::remove_dir_all(&peer_dir);
}

#[cfg(feature = "plugin-pet")]
use super::*;

#[test]
fn default_window_size_scales_comfortably_across_displays() {
    assert_eq!(
        crate::default_window_size(None),
        gpui_kit::size(gpui_kit::px(1800.), gpui_kit::px(1080.)),
    );
    assert_eq!(
        crate::default_window_size(Some(gpui_kit::size(
            gpui_kit::px(1512.),
            gpui_kit::px(944.),
        ))),
        gpui_kit::size(gpui_kit::px(1512.), gpui_kit::px(944.)),
    );
    assert_eq!(
        crate::default_window_size(Some(gpui_kit::size(
            gpui_kit::px(1728.),
            gpui_kit::px(1079.),
        ))),
        gpui_kit::size(gpui_kit::px(1728.), gpui_kit::px(1060.)),
    );
    assert_eq!(
        crate::default_window_size(Some(gpui_kit::size(
            gpui_kit::px(1920.),
            gpui_kit::px(1040.),
        ))),
        gpui_kit::size(gpui_kit::px(1766.), gpui_kit::px(1040.)),
    );
    assert_eq!(
        crate::default_window_size(Some(gpui_kit::size(
            gpui_kit::px(2560.),
            gpui_kit::px(1415.),
        ))),
        gpui_kit::size(gpui_kit::px(2048.), gpui_kit::px(1240.)),
    );
}

#[test]
fn resolve_initial_window_bounds_clamps_across_monitors_and_unplugged_displays() {
    let min_size = gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.));
    let primary = gpui_kit::Bounds::new(
        gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(25.)),
        gpui_kit::size(gpui_kit::px(1512.), gpui_kit::px(944.)),
    );
    let left_secondary = gpui_kit::Bounds::new(
        gpui_kit::point(gpui_kit::px(-1920.), gpui_kit::px(0.)),
        gpui_kit::size(gpui_kit::px(1920.), gpui_kit::px(1080.)),
    );

    // 1. Saved window on negative-X secondary display stays on that display and clamps overflow.
    let saved_secondary = crate::settings::SavedWindowBounds {
        x: -1800.0,
        y: -40.0,
        width: 1400.0,
        height: 900.0,
        maximized: false,
    };
    let resolved = crate::resolve_initial_window_bounds(
        Some(saved_secondary),
        &[primary, left_secondary],
        Some(primary),
        min_size,
    )
    .expect("clamped secondary window");
    assert_eq!(
        resolved,
        gpui_kit::WindowBounds::Windowed(gpui_kit::Bounds::new(
            gpui_kit::point(gpui_kit::px(-1800.), gpui_kit::px(0.)),
            gpui_kit::size(gpui_kit::px(1400.), gpui_kit::px(900.)),
        ))
    );

    // 2. Unplugging the secondary display falls back to centering on the primary display
    //    and clamps an oversized 4K window to the laptop screen size.
    let saved_4k_unplugged = crate::settings::SavedWindowBounds {
        x: 2600.0,
        y: 120.0,
        width: 2400.0,
        height: 1400.0,
        maximized: true,
    };
    let resolved_fallback = crate::resolve_initial_window_bounds(
        Some(saved_4k_unplugged),
        &[primary],
        Some(primary),
        min_size,
    )
    .expect("fallback primary window");
    assert_eq!(
        resolved_fallback,
        gpui_kit::WindowBounds::Maximized(gpui_kit::Bounds::new(
            gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(25.)),
            gpui_kit::size(gpui_kit::px(1512.), gpui_kit::px(944.)),
        ))
    );
}

#[cfg(feature = "plugin-pet")]
#[gpui_kit::test]
fn settings_desktop_pet_persists_habitat_and_fallback_spinner(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let mut app_slot = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let app = cx.new(|cx| new_test_desktop_app(window, cx));
        let (pet_controller, pet_overlay) = {
            let app_ref = app.read(cx);
            let pet = app_ref
                .plugins
                .services()
                .get::<githunk_pet::PetRuntimeServiceKey>()
                .expect("PetPlugin must be mounted on desktop");
            (pet.controller.clone(), pet.roam_overlay.clone())
        };
        app_slot = Some(app.clone());
        let overlay: std::rc::Rc<dyn crate::drag_drop::DesktopWindowOverlay> =
            std::rc::Rc::new(crate::pet_window::PetWindowOverlay::new(
                pet_controller,
                pet_overlay,
                None,
            ));
        crate::drag_drop::DropTarget::new_with_overlay(app, overlay, |_, _| {}, cx)
    });
    let app = app_slot.expect("GitHunk mounted inside DropTarget");
    let path = std::env::temp_dir().join(format!(
        "githunk-desktop-pet-{}-{}.json",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    app.update(cx, |app, cx| {
        app.settings_form.settings_path = Some(path.clone());
        app.open_repository(repo.path.clone(), cx);
        app.open_plugin_settings_page(githunk_pet::PetPlugin::ID, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    // Switch species to Dog and verify preview stage + persistence.
    app.update(cx, |app, cx| {
        app.set_plugin_setting(
            githunk_pet::PetPlugin::ID,
            "species",
            serde_json::Value::String("dog".to_owned()),
            cx,
        );
    });
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.debug_bounds("settings-pet-preview-stage").is_some());
    assert!(cx.debug_bounds("status-bar-pet-slot").is_some());
    assert_eq!(
        crate::settings::AppSettings::load(&path)
            .plugins
            .get("pet")
            .and_then(|v| v.get("species"))
            .and_then(|v| v.as_str()),
        Some("dog")
    );

    // Undock to FreeRoam: status bar slot hides and whole-app overlay mounts.
    app.update(cx, |app, cx| {
        app.set_plugin_setting(
            githunk_pet::PetPlugin::ID,
            "habitat",
            serde_json::Value::String("free_roam".to_owned()),
            cx,
        );
    });
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.debug_bounds("status-bar-pet-slot").is_none());
    assert!(cx.debug_bounds("pet-roam-hit-box").is_some());
    assert_eq!(
        crate::settings::AppSettings::load(&path)
            .plugins
            .get("pet")
            .and_then(|v| v.get("habitat"))
            .and_then(|v| v.as_str()),
        Some("free_roam")
    );

    // Disable pet: when busy, status bar falls back to minimal busy indicator.
    app.update(cx, |app, cx| {
        app.set_plugin_setting(
            githunk_pet::PetPlugin::ID,
            "species",
            serde_json::Value::String("none".to_owned()),
            cx,
        );
        let index = app
            .app_tab_index(AppTabId::Repository(1))
            .expect("repository tab index");
        app.activate_app_tab(index, cx);
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.busy = Some("Pulling…".to_owned());
            cx.notify();
        });
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.debug_bounds("status-bar-pet-slot").is_none());
    assert!(cx.debug_bounds("pet-roam-hit-box").is_none());
    assert!(
        cx.debug_bounds("status-bar-pet-busy-fallback").is_some(),
        "minimal status-bar busy indicator must show when pet is None and busy"
    );

    fs::remove_file(path).expect("remove desktop pet settings fixture");
}

#[cfg(feature = "plugin-pet")]
#[gpui_kit::test]
fn floating_pet_controller_ticks_do_not_invalidate_main_window(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::{IntoElement, ParentElement, Render, Styled, Window, div};

    struct ShellView {
        renders: std::rc::Rc<std::cell::Cell<usize>>,
        status_bar: Entity<githunk_pet::PetStatusBarView>,
    }

    impl Render for ShellView {
        fn render(&mut self, _: &mut Window, _: &mut gpui_kit::Context<Self>) -> impl IntoElement {
            self.renders.set(self.renders.get() + 1);
            div().size_full().child(self.status_bar.clone())
        }
    }

    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });

    let renders = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let mut parts = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let settings = githunk_pet::PetSettings {
            habitat: githunk_pet::PetHabitatMode::FreeRoam,
            ..Default::default()
        };
        let controller = cx.new(|_| {
            githunk_pet::PetController::new(settings, githunk_pet::PetGrowthSnapshot::default())
        });
        let status_bar = cx.new(|cx| githunk_pet::PetStatusBarView::new(controller.clone(), cx));
        let overlay = cx.new(|cx| githunk_pet::PetRoamOverlayView::new(controller.clone(), cx));
        let menu_host = cx.new(|_| crate::pet_window::PetContextMenuHost::new(controller.clone()));
        let shell = cx.new(|_| ShellView {
            renders: renders.clone(),
            status_bar,
        });
        let root_handle = window
            .window_handle()
            .downcast::<gpui_kit::base::Root>()
            .expect("test window root is gpui_kit::base::Root");
        parts = Some((
            root_handle,
            controller.clone(),
            overlay.clone(),
            menu_host.clone(),
        ));
        let drop_target = cx.new(|cx| {
            let window_overlay: std::rc::Rc<dyn crate::drag_drop::DesktopWindowOverlay> =
                std::rc::Rc::new(crate::pet_window::PetWindowOverlay::new(
                    controller,
                    overlay,
                    Some(menu_host),
                ));
            crate::drag_drop::DropTarget::new_with_overlay(shell, window_overlay, |_, _| {}, cx)
        });
        gpui_kit::base::Root::new(drop_target, window, cx)
    });
    let (root_handle, controller, overlay, menu_host) =
        parts.expect("floating pet test parts created");

    overlay.update(cx, |overlay, cx| {
        overlay.set_floating_window_active(true, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    let renders_before = renders.get();

    for step in 1..=10 {
        controller.update(cx, |ctrl, cx| {
            ctrl.runtime.pos_norm = (0.2 + step as f32 * 0.05, 0.5);
            ctrl.runtime.anim_tick = ctrl.runtime.anim_tick.wrapping_add(1);
            cx.notify();
        });
        cx.run_until_parked();
    }

    assert_eq!(
        renders.get(),
        renders_before,
        "floating pet controller ticks must not invalidate or redraw the main window"
    );

    // Installing PetFloatingWindowManager and toggling a Root dialog must not
    // trigger a Root entity double-lease panic.
    let _manager = cx.update(|_, cx| {
        crate::pet_window::PetFloatingWindowManager::install(
            root_handle,
            controller,
            overlay,
            menu_host,
            cx,
        )
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.open_dialog(cx, |dialog, _, _| dialog.title("Test"));
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.close_dialog(cx);
    });
    cx.run_until_parked();
}

#[cfg(feature = "plugin-pet")]
#[gpui_kit::test]
fn desktop_starts_without_pet_plugin_and_dynamically_attaches_on_toggle(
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
            .insert(githunk_pet::PetPlugin::ID.to_owned());
        let app = cx.new(|cx| {
            let mut app = crate::platform_host::new_desktop_app(
                StartupConfig {
                    settings,
                    workspaces: crate::workspaces::WorkspaceStore::default(),
                    keymap: crate::keymap::KeymapStore::default(),
                },
                window,
                cx,
            );
            app.mount_plugins(cx);
            app
        });
        assert!(
            app.read(cx)
                .plugins
                .services()
                .get::<githunk_pet::PetRuntimeServiceKey>()
                .is_none(),
            "disabled PetPlugin must not publish PetRuntimeService on startup"
        );
        app_slot = Some(app.clone());
        crate::drag_drop::DropTarget::new(app, |_, _| {})
    });
    let app = app_slot.expect("GitHunk created with PetPlugin disabled");

    // Rendering with no pet attached must not panic.
    cx.update(|window, cx| window.render_frame(cx));
    cx.update(|_, cx| {
        assert!(drop_target.read(cx).overlay_id().is_none());
    });

    // Re-enabling PetPlugin at runtime activates its service and lets DropTarget attach it.
    app.update(cx, |app, cx| {
        app.set_plugin_enabled(githunk_pet::PetPlugin::ID, true, cx);
    });
    cx.update(|_, cx| {
        let pet = app
            .read(cx)
            .plugins
            .services()
            .get::<githunk_pet::PetRuntimeServiceKey>()
            .expect("re-enabled PetPlugin must register PetRuntimeService");
        let controller = pet.controller.clone();
        let overlay = pet.roam_overlay.clone();
        let menu_host = cx.new(|_| crate::pet_window::PetContextMenuHost::new(controller.clone()));
        let window_overlay: std::rc::Rc<dyn crate::drag_drop::DesktopWindowOverlay> =
            std::rc::Rc::new(crate::pet_window::PetWindowOverlay::new(
                controller.clone(),
                overlay,
                Some(menu_host),
            ));
        drop_target.update(cx, |dt, cx| {
            dt.attach_overlay(window_overlay, cx);
        });
        assert_eq!(
            drop_target.read(cx).overlay_id(),
            Some(controller.entity_id())
        );
    });
    cx.update(|window, cx| window.render_frame(cx));

    // Disabling PetPlugin again removes the service and cleanly detaches DropTarget.
    app.update(cx, |app, cx| {
        app.set_plugin_enabled(githunk_pet::PetPlugin::ID, false, cx);
    });
    cx.update(|_, cx| {
        assert!(
            app.read(cx)
                .plugins
                .services()
                .get::<githunk_pet::PetRuntimeServiceKey>()
                .is_none()
        );
        drop_target.update(cx, |dt, cx| dt.detach_overlay(cx));
        assert!(drop_target.read(cx).overlay_id().is_none());
        assert!(!drop_target.read(cx).is_caching_content());
    });
    cx.update(|window, cx| window.render_frame(cx));
}

use std::cell::Cell;

use super::*;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::{Fill, IntoElement, Render, TestAppContext, div};

struct EmptyView;

impl Render for EmptyView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

fn make_test_controller(cx: &mut App) -> Entity<githunk_pet::PetController> {
    let settings = githunk_pet::PetSettings {
        species: githunk_pet::PetSpecies::Cat,
        habitat: githunk_pet::PetHabitatMode::FreeRoam,
        ..Default::default()
    };
    cx.new(|_| githunk_pet::PetController::new(settings, githunk_pet::PetGrowthSnapshot::default()))
}

#[test]
fn floating_pet_root_overrides_theme_background_with_transparent_black() {
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let root_bg = cx.add_window(|window, cx| {
        let controller = make_test_controller(cx);
        let view = cx.new(|cx| {
            githunk_pet::PetFloatingWindowView::new(
                controller,
                Rc::new(|_, _| {}),
                Rc::new(|_, _, _| None),
                cx,
            )
        });
        let mut root = PetFloatingWindowManager::build_pet_root(view, window, cx);
        let bg = root.style().background.clone();
        assert_eq!(bg, Some(Fill::Color(transparent_black().into())));
        root
    });
    let _ = root_bg;
}

#[test]
fn floating_pet_hides_while_any_main_window_popup_menu_is_open() {
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let main_window = cx.add_window(|window, cx| {
        let empty = cx.new(|_| EmptyView);
        gpui_kit::base::Root::new(empty, window, cx)
    });
    let (controller, overlay, host, manager) = cx.update(|cx| {
        let controller = make_test_controller(cx);
        let overlay = cx.new(|cx| githunk_pet::PetRoamOverlayView::new(controller.clone(), cx));
        let host = cx.new(|_| PetContextMenuHost::new(controller.clone()));
        let manager = PetFloatingWindowManager::install(
            main_window,
            controller.clone(),
            overlay.clone(),
            host.clone(),
            cx,
        );
        (controller, overlay, host, manager)
    });
    cx.run_until_parked();

    // Initially no menu is open: floating window is allowed to show.
    cx.update(|cx| {
        assert!(!manager.read(cx).has_active_popup_menu(cx));
        assert!(manager.update(cx, |this, cx| this.should_show_floating_window(cx)));
    });

    // Opening an arbitrary PopupMenu in the main window (e.g. a commit/file
    // right-click context menu) must immediately suppress the floating window
    // so the child window cannot occlude the menu.
    let menu = cx
        .update_window(main_window.into(), |_, window, cx| {
            PopupMenu::build(window, cx, |menu, _, _| {
                menu.item(PopupMenuItem::new("Copy"))
            })
        })
        .expect("build popup menu");
    cx.run_until_parked();

    cx.update(|cx| {
        assert!(manager.read(cx).has_active_popup_menu(cx));
        assert!(!manager.update(cx, |this, cx| this.should_show_floating_window(cx)));
        assert!(manager.read(cx).desired_ignores_mouse(true, cx));
    });

    // Dismissing the menu restores the floating window.
    cx.update(|cx| {
        menu.update(cx, |_, cx| cx.emit(DismissEvent));
    });
    cx.run_until_parked();

    cx.update(|cx| {
        assert!(!manager.read(cx).has_active_popup_menu(cx));
        assert!(manager.update(cx, |this, cx| this.should_show_floating_window(cx)));
    });

    // Opening the pet's own context menu via PetContextMenuHost also hides
    // the floating window until dismissed.
    cx.update_window(main_window.into(), |_, window, cx| {
        host.update(cx, |host, cx| {
            host.open_at(point(px(100.0), px(100.0)), Anchor::TopLeft, window, cx);
        });
    })
    .expect("open pet context menu");
    cx.run_until_parked();

    cx.update(|cx| {
        assert!(host.read(cx).is_open());
        assert!(manager.read(cx).has_active_popup_menu(cx));
        assert!(!manager.update(cx, |this, cx| this.should_show_floating_window(cx)));
    });
    let _ = (controller, overlay);
}

#[test]
fn dismissing_popup_menu_with_retained_submenus_restores_floating_pet() {
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let main_window = cx.add_window(|window, cx| {
        let empty = cx.new(|_| EmptyView);
        gpui_kit::base::Root::new(empty, window, cx)
    });
    let (_controller, overlay, _host, manager) = cx.update(|cx| {
        let controller = make_test_controller(cx);
        let overlay = cx.new(|cx| githunk_pet::PetRoamOverlayView::new(controller.clone(), cx));
        let host = cx.new(|_| PetContextMenuHost::new(controller.clone()));
        let manager = PetFloatingWindowManager::install(
            main_window,
            controller.clone(),
            overlay.clone(),
            host.clone(),
            cx,
        );
        (controller, overlay, host, manager)
    });
    cx.run_until_parked();

    // Build a PopupMenu with nested submenus and keep the parent handle
    // alive after DismissEvent (matching gpui_component::menu::ContextMenu,
    // which retains `menu_view` after setting `open = false`).
    let retained_menu = cx
        .update_window(main_window.into(), |_, window, cx| {
            PopupMenu::build(window, cx, |menu, window, cx| {
                menu.item(PopupMenuItem::new("Action"))
                    .submenu("Scenes", window, cx, |sub, _, _| {
                        sub.item(PopupMenuItem::new("Beach"))
                    })
                    .submenu("Weather", window, cx, |sub, _, _| {
                        sub.item(PopupMenuItem::new("Snowy"))
                    })
            })
        })
        .expect("build popup menu with submenus");
    cx.run_until_parked();

    cx.update(|cx| {
        assert!(manager.read(cx).has_active_popup_menu(cx));
        assert!(!manager.update(cx, |this, cx| this.should_show_floating_window(cx)));
    });

    // Dismiss only the parent menu while keeping `retained_menu` (and its
    // unopened submenus) alive in memory.
    cx.update(|cx| {
        retained_menu.update(cx, |_, cx| cx.emit(DismissEvent));
    });
    cx.run_until_parked();

    cx.update(|cx| {
        assert!(
            !manager.read(cx).has_active_popup_menu(cx),
            "retained unopened submenus must not keep floating pet suppressed"
        );
        assert!(manager.update(cx, |this, cx| this.should_show_floating_window(cx)));
        // In headless test windows where native floating window cannot be
        // shown, the in-window overlay must remain active as fallback.
        assert!(!overlay.read(cx).is_floating_window_active());
    });
    drop(retained_menu);
}

#[test]
fn sync_live_pet_window_keeps_overlay_visible_when_native_show_fails() {
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let main_window = cx.add_window(|window, cx| {
        let empty = cx.new(|_| EmptyView);
        gpui_kit::base::Root::new(empty, window, cx)
    });
    let fake_pet_window = cx.add_window(|window, cx| {
        let empty = cx.new(|_| EmptyView);
        gpui_kit::base::Root::new(empty, window, cx)
    });
    let (controller, overlay, _host, manager) = cx.update(|cx| {
        let controller = make_test_controller(cx);
        let overlay = cx.new(|cx| githunk_pet::PetRoamOverlayView::new(controller.clone(), cx));
        let host = cx.new(|_| PetContextMenuHost::new(controller.clone()));
        let manager = PetFloatingWindowManager::install(
            main_window,
            controller.clone(),
            overlay.clone(),
            host.clone(),
            cx,
        );
        (controller, overlay, host, manager)
    });
    cx.run_until_parked();

    // Simulate a live pet window handle whose native `apply` reports
    // `visibility_result = Some(false)` (headless test window / transiently
    // hidden AppKit window).
    cx.update(|cx| {
        manager.update(cx, |this, cx| {
            this.pet_window = Some(fake_pet_window);
            this.last_visible = false;
            this.last_frame = None;
            this.schedule_sync(cx);
        });
    });
    cx.run_until_parked();

    cx.update(|cx| {
        assert!(!manager.read(cx).last_visible);
        assert!(
            !overlay.read(cx).is_floating_window_active(),
            "overlay must stay active when native floating window is not confirmed visible"
        );
        let _ = controller.read(cx);
    });
}

#[test]
fn floating_pet_sync_applies_native_ops_outside_active_app_borrow() {
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let main_window = cx.add_window(|window, cx| {
        let empty = cx.new(|_| EmptyView);
        gpui_kit::base::Root::new(empty, window, cx)
    });
    let fake_pet_window = cx.add_window(|window, cx| {
        let empty = cx.new(|_| EmptyView);
        gpui_kit::base::Root::new(empty, window, cx)
    });
    let (controller, overlay, _host, manager) = cx.update(|cx| {
        let controller = make_test_controller(cx);
        let overlay = cx.new(|cx| githunk_pet::PetRoamOverlayView::new(controller.clone(), cx));
        let host = cx.new(|_| PetContextMenuHost::new(controller.clone()));
        let manager = PetFloatingWindowManager::install(
            main_window,
            controller.clone(),
            overlay.clone(),
            host.clone(),
            cx,
        );
        (controller, overlay, host, manager)
    });
    cx.run_until_parked();

    let native_apply_count = Rc::new(Cell::new(0usize));
    let hook_counter = native_apply_count.clone();
    cx.update(|cx| {
        manager.update(cx, |this, _| {
            this.pet_window = Some(fake_pet_window);
            this.last_frame = None;
            this.last_visible = false;
            // Simulate a synchronous AppKit delegate callback (e.g.
            // `windowDidMove:` -> `handle.update`) inside native `apply`:
            // calling `cx.update` here panics with `RefCell already borrowed`
            // if `App` is still borrowed when native window ops execute.
            this.test_apply_hook = Some(Rc::new(move |cx| {
                cx.update(|_| {
                    hook_counter.set(hook_counter.get() + 1);
                });
            }));
        });
        controller.update(cx, |_, cx| cx.notify());
    });
    cx.read(|cx| {
        assert!(
            manager.read(cx).sync_scheduled,
            "sync must stay queued until the foreground executor polls"
        );
        assert_eq!(native_apply_count.get(), 0);
    });

    cx.run_until_parked();
    cx.update(|cx| {
        assert!(!manager.read(cx).sync_scheduled);
        assert_eq!(
            native_apply_count.get(),
            1,
            "native window ops must run once with App completely unborrowed"
        );
        let _ = overlay.read(cx);
    });
}

#[test]
fn floating_pet_hands_off_to_overlay_during_dialog_and_restores_on_close() {
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let main_window = cx.add_window(|window, cx| {
        let empty = cx.new(|_| EmptyView);
        gpui_kit::base::Root::new(empty, window, cx)
    });
    let fake_pet_window = cx.add_window(|window, cx| {
        let empty = cx.new(|_| EmptyView);
        gpui_kit::base::Root::new(empty, window, cx)
    });
    let (controller, overlay, _host, manager) = cx.update(|cx| {
        let controller = make_test_controller(cx);
        let overlay = cx.new(|cx| githunk_pet::PetRoamOverlayView::new(controller.clone(), cx));
        let host = cx.new(|_| PetContextMenuHost::new(controller.clone()));
        let manager = PetFloatingWindowManager::install(
            main_window,
            controller.clone(),
            overlay.clone(),
            host.clone(),
            cx,
        );
        (controller, overlay, host, manager)
    });
    cx.run_until_parked();

    // Simulate an active floating window suppressing the in-window overlay.
    cx.update(|cx| {
        overlay.update(cx, |ov, cx| ov.set_floating_window_active(true, cx));
        manager.update(cx, |this, _| {
            this.pet_window = Some(fake_pet_window);
            this.last_visible = true;
        });
        assert!(manager.update(cx, |this, cx| this.should_show_floating_window(cx)));
        assert!(overlay.read(cx).is_floating_window_active());
    });

    // Opening a modal dialog (e.g. Ctrl+Shift+P command palette) must hide
    // the floating window AND hand off rendering to the in-window overlay
    // so the pet remains visible behind the modal instead of vanishing.
    cx.update_window(main_window.into(), |_, window, cx| {
        window.open_dialog(cx, |dialog, _, _| dialog);
    })
    .expect("open dialog");
    cx.update(|cx| {
        controller.update(cx, |ctrl, _| ctrl.modal_open = true);
        manager.update(cx, |this, cx| this.schedule_sync(cx));
    });
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(!manager.update(cx, |this, cx| this.should_show_floating_window(cx)));
        assert!(
            !overlay.read(cx).is_floating_window_active(),
            "pet must hand off to in-window overlay while dialog/command palette is open"
        );
    });

    // Closing the dialog and resetting modal_open restores floating window eligibility.
    cx.update_window(main_window.into(), |_, window, cx| {
        window.close_dialog(cx);
    })
    .expect("close dialog");
    cx.update(|cx| {
        controller.update(cx, |ctrl, _| ctrl.modal_open = false);
        assert!(manager.update(cx, |this, cx| this.should_show_floating_window(cx)));
    });
}

#[test]
fn stationary_pet_animation_ticks_skip_redundant_floating_window_sync() {
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let main_window = cx.add_window(|window, cx| {
        let empty = cx.new(|_| EmptyView);
        gpui_kit::base::Root::new(empty, window, cx)
    });
    let fake_pet_window = cx.add_window(|window, cx| {
        let empty = cx.new(|_| EmptyView);
        gpui_kit::base::Root::new(empty, window, cx)
    });
    let (controller, overlay, _host, manager) = cx.update(|cx| {
        let controller = make_test_controller(cx);
        let overlay = cx.new(|cx| githunk_pet::PetRoamOverlayView::new(controller.clone(), cx));
        let host = cx.new(|_| PetContextMenuHost::new(controller.clone()));
        let manager = PetFloatingWindowManager::install(
            main_window,
            controller.clone(),
            overlay.clone(),
            host.clone(),
            cx,
        );
        (controller, overlay, host, manager)
    });
    cx.run_until_parked();

    cx.update(|cx| {
        let key = PetFloatingWindowManager::frame_key(&manager.read(cx).current_geometry(cx));
        let ignores_mouse = manager.read(cx).desired_ignores_mouse(true, cx);
        manager.update(cx, |this, _| {
            this.pet_window = Some(fake_pet_window);
            this.last_visible = true;
            this.last_frame = Some(key);
            this.last_ignores_mouse = Some(ignores_mouse);
        });
    });

    // Stationary animations (e.g. Eating / Trick) notify the controller
    // at 60fps without moving the pet; manager must skip scheduling syncs.
    cx.update(|cx| {
        controller.update(cx, |ctrl, cx| ctrl.feed_treat(cx));
    });
    cx.read(|cx| {
        assert!(
            !manager.read(cx).sync_scheduled,
            "stationary feed_treat tick must not schedule redundant native window sync"
        );
    });

    cx.update(|cx| {
        controller.update(cx, |ctrl, cx| ctrl.do_trick(cx));
    });
    cx.read(|cx| {
        assert!(
            !manager.read(cx).sync_scheduled,
            "stationary do_trick tick must not schedule redundant native window sync"
        );
    });

    // Moving the pet to a new pixel coordinate DOES schedule a sync.
    cx.update(|cx| {
        controller.update(cx, |ctrl, cx| {
            ctrl.runtime.pos_norm = (0.15, 0.25);
            cx.notify();
        });
    });
    cx.read(|cx| {
        assert!(
            manager.read(cx).sync_scheduled,
            "position change must schedule a floating window frame sync"
        );
        let _ = overlay.read(cx);
    });
}

#[test]
fn pet_window_activation_keeps_controller_active_and_restores_main_focus() {
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let main_window = cx.add_window(|window, cx| {
        let empty = cx.new(|_| EmptyView);
        gpui_kit::base::Root::new(empty, window, cx)
    });
    let (controller, overlay, _host, manager) = cx.update(|cx| {
        let controller = make_test_controller(cx);
        let overlay = cx.new(|cx| githunk_pet::PetRoamOverlayView::new(controller.clone(), cx));
        let host = cx.new(|_| PetContextMenuHost::new(controller.clone()));
        let manager = PetFloatingWindowManager::install(
            main_window,
            controller.clone(),
            overlay.clone(),
            host.clone(),
            cx,
        );
        (controller, overlay, host, manager)
    });
    cx.run_until_parked();

    // Simulate clicking the floating pet window: main window loses activation
    // and the floating pet window activates instead.
    cx.update(|cx| {
        manager.update(cx, |this, cx| {
            this.on_main_window_activation_changed(false, cx);
            this.on_pet_window_activation_changed(true, cx);
        });
        assert!(
            controller.read(cx).is_window_active(),
            "controller must stay active while floating pet window handles clicks"
        );
        assert!(
            manager.read(cx).restore_focus_scheduled,
            "activating the floating pet window must schedule restoring focus to main window"
        );
    });

    cx.run_until_parked();
    cx.update(|cx| {
        assert!(!manager.read(cx).restore_focus_scheduled);
        let _ = overlay.read(cx);
    });
}

#[test]
fn hiding_floating_pet_window_skips_offscreen_refresh() {
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let main_window = cx.add_window(|window, cx| {
        let empty = cx.new(|_| EmptyView);
        gpui_kit::base::Root::new(empty, window, cx)
    });
    let fake_pet_window = cx.add_window(|window, cx| {
        let empty = cx.new(|_| EmptyView);
        gpui_kit::base::Root::new(empty, window, cx)
    });
    let (controller, overlay, _host, manager) = cx.update(|cx| {
        let controller = make_test_controller(cx);
        let overlay = cx.new(|cx| githunk_pet::PetRoamOverlayView::new(controller.clone(), cx));
        let host = cx.new(|_| PetContextMenuHost::new(controller.clone()));
        let manager = PetFloatingWindowManager::install(
            main_window,
            controller.clone(),
            overlay.clone(),
            host.clone(),
            cx,
        );
        (controller, overlay, host, manager)
    });
    cx.run_until_parked();

    cx.update(|cx| {
        let floating_view = cx.new(|cx| {
            githunk_pet::PetFloatingWindowView::new(
                controller.clone(),
                Rc::new(|_, _| {}),
                Rc::new(|_, _, _| None),
                cx,
            )
        });
        floating_view.update(cx, |v, cx| v.set_floating_window_visible(true, cx));
        manager.update(cx, |this, _| {
            this.pet_window = Some(fake_pet_window);
            this.pet_floating_view = Some(floating_view.clone());
            this.last_visible = true;
            this.last_ignores_mouse = Some(false);
        });
        controller.update(cx, |ctrl, _| ctrl.modal_open = true);
        let pending = manager
            .update(cx, |this, cx| this.prepare_sync_live_pet_window(cx))
            .expect("hiding a visible floating pet window should produce a sync op");
        assert!(
            !pending.refresh_after_apply,
            "hiding the floating pet window must not schedule an offscreen Metal refresh"
        );
        assert!(!manager.read(cx).last_visible);
        assert!(
            !floating_view.read(cx).is_floating_window_visible(),
            "hiding the floating pet window must silence PetFloatingWindowView immediately"
        );
        let _ = overlay.read(cx);
    });
}

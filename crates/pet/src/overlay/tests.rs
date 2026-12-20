use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::{AppContext, TestAppContext};

use super::{PetFloatingWindowView, PetRoamOverlayView};
use crate::controller::PetController;
use crate::model::{PetGrowthSnapshot, PetHabitatMode, PetSettings, PetSpecies};

#[test]
fn roam_overlay_reports_main_window_activity_accurately() {
    let cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });

    let (controller, overlay) = cx.update(|cx| {
        let settings = PetSettings {
            species: PetSpecies::Cat,
            habitat: PetHabitatMode::FreeRoam,
            ..Default::default()
        };
        let controller = cx.new(|_| PetController::new(settings, PetGrowthSnapshot::default()));
        controller.update(cx, |ctrl, cx| ctrl.set_window_visible(true, cx));
        let overlay = cx.new(|cx| PetRoamOverlayView::new(controller.clone(), cx));
        (controller, overlay)
    });
    cx.run_until_parked();

    // FreeRoam without floating window renders inside the main window.
    cx.read(|cx| assert!(overlay.read(cx).is_active_in_main_window()));

    // Offloading to the independent floating window makes the main-window overlay idle.
    cx.update(|cx| {
        overlay.update(cx, |ov, cx| ov.set_floating_window_active(true, cx));
    });
    cx.run_until_parked();
    cx.read(|cx| assert!(!overlay.read(cx).is_active_in_main_window()));

    // Throwing a toy wakes the main-window overlay unless handled externally.
    cx.update(|cx| {
        controller.update(cx, |ctrl, cx| ctrl.throw_toy(cx));
    });
    cx.run_until_parked();
    cx.read(|cx| assert!(overlay.read(cx).is_active_in_main_window()));

    cx.update(|cx| {
        overlay.update(cx, |ov, cx| ov.set_external_handles_toy(true, cx));
    });
    cx.run_until_parked();
    cx.read(|cx| assert!(!overlay.read(cx).is_active_in_main_window()));

    // Disabling the pet keeps the overlay inactive even without a floating window.
    cx.update(|cx| {
        overlay.update(cx, |ov, cx| {
            ov.set_external_handles_toy(false, cx);
            ov.set_floating_window_active(false, cx);
        });
        controller.update(cx, |ctrl, cx| {
            ctrl.settings.species = PetSpecies::None;
            cx.notify();
        });
    });
    cx.run_until_parked();
    cx.read(|cx| assert!(!overlay.read(cx).is_active_in_main_window()));
}

#[test]
fn floating_window_view_ignores_controller_ticks_while_hidden() {
    let cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let notifications = Rc::new(Cell::new(0usize));
    let notifications_obs = Rc::clone(&notifications);

    let (controller, view, _sub) = cx.update(|cx| {
        let settings = PetSettings {
            species: PetSpecies::Cat,
            habitat: PetHabitatMode::FreeRoam,
            ..Default::default()
        };
        let controller = cx.new(|_| PetController::new(settings, PetGrowthSnapshot::default()));
        controller.update(cx, |ctrl, cx| ctrl.set_window_visible(true, cx));
        let view = cx.new(|cx| {
            let mut v = PetFloatingWindowView::new(
                controller.clone(),
                Rc::new(|_, _| {}),
                Rc::new(|_, _, _| None),
                cx,
            );
            v.set_floating_window_visible(false, cx);
            v
        });
        let sub = cx.observe(&view, move |_, _| {
            notifications_obs.set(notifications_obs.get() + 1);
        });
        (controller, view, sub)
    });
    cx.run_until_parked();

    // Hidden (matching `WindowOptions { show: false }`); 60fps ticks
    // must not notify or dirty the offscreen floating window.
    cx.read(|cx| assert!(!view.read(cx).is_floating_window_visible()));
    for _ in 0..3 {
        cx.update(|cx| {
            controller.update(cx, |_, cx| cx.notify());
        });
        cx.run_until_parked();
    }
    assert_eq!(
        notifications.get(),
        0,
        "hidden PetFloatingWindowView must not notify on controller ticks"
    );

    // Once confirmed visible, showing triggers a repaint and ticks notify.
    cx.update(|cx| {
        view.update(cx, |v, cx| v.set_floating_window_visible(true, cx));
    });
    cx.run_until_parked();
    assert_eq!(notifications.get(), 1);

    cx.update(|cx| {
        controller.update(cx, |_, cx| cx.notify());
    });
    cx.run_until_parked();
    assert_eq!(notifications.get(), 2);

    // Hiding (`orderOut:`) must NOT notify/schedule an offscreen draw,
    // and subsequent ticks must stay silent.
    cx.update(|cx| {
        view.update(cx, |v, cx| v.set_floating_window_visible(false, cx));
    });
    cx.run_until_parked();
    assert_eq!(
        notifications.get(),
        2,
        "hiding PetFloatingWindowView must not schedule an offscreen repaint"
    );

    for _ in 0..3 {
        cx.update(|cx| {
            controller.update(cx, |_, cx| cx.notify());
        });
        cx.run_until_parked();
    }
    assert_eq!(
        notifications.get(),
        2,
        "ticks after hiding PetFloatingWindowView must not notify"
    );
}

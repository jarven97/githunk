//! Bridges `githunk-pet` into `apps/desktop`'s generic [`DesktopWindowOverlay`]
//! slot and manages the native floating pet window across runtime plugin toggles.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, AppContext as _, Entity, EntityId, IntoElement as _, MouseButton, Pixels,
    Point, Subscription, Window, WindowHandle,
};

use super::{PetContextMenuHost, PetFloatingWindowManager};
use crate::drag_drop::{DesktopWindowOverlay, DropTarget, OverlayActiveCallback};

/// Implements [`DesktopWindowOverlay`] for the in-window FreeRoam pet overlay
/// and its main-window context menu host.
pub(crate) struct PetWindowOverlay {
    controller: Entity<githunk_pet::PetController>,
    roam_overlay: Entity<githunk_pet::PetRoamOverlayView>,
    context_menu_host: Option<Entity<PetContextMenuHost>>,
}

impl PetWindowOverlay {
    pub(crate) fn new(
        controller: Entity<githunk_pet::PetController>,
        roam_overlay: Entity<githunk_pet::PetRoamOverlayView>,
        context_menu_host: Option<Entity<PetContextMenuHost>>,
    ) -> Self {
        Self {
            controller,
            roam_overlay,
            context_menu_host,
        }
    }
}

impl DesktopWindowOverlay for PetWindowOverlay {
    fn overlay_id(&self) -> EntityId {
        self.controller.entity_id()
    }

    fn is_active_in_main_window(&self, cx: &App) -> bool {
        self.roam_overlay.read(cx).is_active_in_main_window()
    }

    fn observe_active_state(
        &self,
        on_change: OverlayActiveCallback,
        cx: &mut App,
    ) -> Subscription {
        cx.observe(&self.roam_overlay, move |overlay, cx| {
            on_change(overlay.read(cx).is_active_in_main_window(), cx);
        })
    }

    fn handle_mouse_move(
        &self,
        position: Point<Pixels>,
        pressed_button: Option<MouseButton>,
        window: &Window,
        cx: &mut App,
    ) {
        githunk_pet::PetController::dispatch_host_mouse_move(
            &self.controller,
            position,
            pressed_button,
            true,
            window,
            cx,
        );
    }

    fn handle_mouse_up(&self, position: Point<Pixels>, window: &Window, cx: &mut App) {
        githunk_pet::PetController::dispatch_host_mouse_up(&self.controller, position, window, cx);
    }

    fn render_layers(&self, _window: &mut Window, _cx: &mut App) -> Vec<AnyElement> {
        let mut layers = Vec::with_capacity(2);
        layers.push(self.roam_overlay.clone().into_any_element());
        if let Some(menu_host) = self.context_menu_host.clone() {
            layers.push(menu_host.into_any_element());
        }
        layers
    }
}

/// Captures the pet entities created during main-window construction before the
/// `WindowHandle<Root>` is resolved.
pub(crate) struct InitialPetParts {
    controller: Entity<githunk_pet::PetController>,
    roam_overlay: Entity<githunk_pet::PetRoamOverlayView>,
    context_menu_host: Entity<PetContextMenuHost>,
}

/// Builds the initial [`DesktopWindowOverlay`] for `app` if `PetPlugin` is
/// active on startup.
pub(crate) fn create_initial_overlay(
    app: &Entity<crate::GitHunk>,
    cx: &mut App,
) -> Option<(Rc<dyn DesktopWindowOverlay>, InitialPetParts)> {
    let pet = app
        .read(cx)
        .plugins
        .services()
        .get::<githunk_pet::PetRuntimeServiceKey>()?;
    let controller = pet.controller.clone();
    let roam_overlay = pet.roam_overlay.clone();
    let context_menu_host = cx.new(|_| PetContextMenuHost::new(controller.clone()));
    let overlay: Rc<dyn DesktopWindowOverlay> = Rc::new(PetWindowOverlay::new(
        controller.clone(),
        roam_overlay.clone(),
        Some(context_menu_host.clone()),
    ));
    Some((
        overlay,
        InitialPetParts {
            controller,
            roam_overlay,
            context_menu_host,
        },
    ))
}

/// Owns the floating pet window manager and observes `AppShell` so enabling or
/// disabling `PetPlugin` at runtime cleanly attaches/detaches both the
/// [`DropTarget`] overlay and the native floating pet window.
pub(crate) struct DesktopPetHost {
    manager: Rc<RefCell<Option<Entity<PetFloatingWindowManager>>>>,
    _lifecycle_sub: Subscription,
}

impl DesktopPetHost {
    pub(crate) fn install(
        main_window: WindowHandle<gpui_kit::base::Root>,
        app: &Entity<crate::GitHunk>,
        drop_target: &Entity<DropTarget<crate::GitHunk>>,
        initial_parts: Option<InitialPetParts>,
        cx: &mut App,
    ) -> Self {
        let initial_manager = initial_parts.map(|parts| {
            PetFloatingWindowManager::install(
                main_window,
                parts.controller,
                parts.roam_overlay,
                parts.context_menu_host,
                cx,
            )
        });
        let manager = Rc::new(RefCell::new(initial_manager));
        let manager_for_obs = Rc::clone(&manager);
        let drop_target_weak = drop_target.downgrade();
        let lifecycle_sub = cx.observe(app, move |app, cx| {
            let Some(drop_target) = drop_target_weak.upgrade() else {
                return;
            };
            let next_pet = app
                .read(cx)
                .plugins
                .services()
                .get::<githunk_pet::PetRuntimeServiceKey>()
                .map(|pet| (pet.controller.clone(), pet.roam_overlay.clone()));
            let next_id = next_pet.as_ref().map(|(ctrl, _)| ctrl.entity_id());
            if drop_target.read(cx).overlay_id() == next_id {
                return;
            }
            let old_manager = manager_for_obs.borrow_mut().take();
            if let Some(mgr) = old_manager {
                mgr.update(cx, |mgr, cx| mgr.close_and_detach(cx));
            }
            match next_pet {
                Some((controller, roam_overlay)) => {
                    let context_menu_host = cx.new(|_| PetContextMenuHost::new(controller.clone()));
                    let overlay: Rc<dyn DesktopWindowOverlay> = Rc::new(PetWindowOverlay::new(
                        controller.clone(),
                        roam_overlay.clone(),
                        Some(context_menu_host.clone()),
                    ));
                    drop_target.update(cx, |dt, cx| dt.attach_overlay(overlay, cx));
                    let new_manager = PetFloatingWindowManager::install(
                        main_window,
                        controller,
                        roam_overlay,
                        context_menu_host,
                        cx,
                    );
                    *manager_for_obs.borrow_mut() = Some(new_manager);
                }
                None => {
                    drop_target.update(cx, |dt, cx| dt.detach_overlay(cx));
                }
            }
        });
        Self {
            manager,
            _lifecycle_sub: lifecycle_sub,
        }
    }

    pub(crate) fn close_and_detach(self, cx: &mut App) {
        let old_manager = self.manager.borrow_mut().take();
        if let Some(mgr) = old_manager {
            mgr.update(cx, |mgr, cx| mgr.close_and_detach(cx));
        }
    }
}

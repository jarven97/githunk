//! Bridges `PetRoamOverlayView` and `PetContextMenuHost` into the host shell's
//! generic [`WindowOverlay`] slot.

use githunk_plugin_api::{WindowOverlay, WindowOverlayActiveCallback};
use gpui_kit::{
    AnyElement, App, Entity, EntityId, IntoElement as _, MouseButton, Pixels, Point, Subscription,
    Window,
};

use crate::{PetContextMenuHost, PetController, PetRoamOverlayView};

/// Implements [`WindowOverlay`] for the in-window FreeRoam pet overlay and its
/// main-window context menu host.
pub struct PetWindowOverlay {
    controller: Entity<PetController>,
    roam_overlay: Entity<PetRoamOverlayView>,
    context_menu_host: Option<Entity<PetContextMenuHost>>,
}

impl PetWindowOverlay {
    pub fn new(
        controller: Entity<PetController>,
        roam_overlay: Entity<PetRoamOverlayView>,
        context_menu_host: Option<Entity<PetContextMenuHost>>,
    ) -> Self {
        Self {
            controller,
            roam_overlay,
            context_menu_host,
        }
    }
}

impl WindowOverlay for PetWindowOverlay {
    fn overlay_id(&self) -> EntityId {
        self.controller.entity_id()
    }

    fn is_active_in_main_window(&self, cx: &App) -> bool {
        self.roam_overlay.read(cx).is_active_in_main_window()
    }

    fn observe_active_state(
        &self,
        on_change: WindowOverlayActiveCallback,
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
        PetController::dispatch_host_mouse_move(
            &self.controller,
            position,
            pressed_button,
            true,
            window,
            cx,
        );
    }

    fn handle_mouse_up(&self, position: Point<Pixels>, window: &Window, cx: &mut App) {
        PetController::dispatch_host_mouse_up(&self.controller, position, window, cx);
    }

    fn render_layers(&self, _window: &mut Window, _cx: &mut App) -> Vec<AnyElement> {
        let mut layers = Vec::with_capacity(2);
        layers.push(self.roam_overlay.clone().into_any_element());
        if let Some(menu_host) = self.context_menu_host.clone() {
            layers.push(menu_host.into_any_element());
        }
        layers
    }

    fn set_embedded_bounds(&self, origin: (f32, f32), size: (f32, f32), cx: &App) {
        self.controller.read(cx).set_embedded_bounds(origin, size);
    }
}

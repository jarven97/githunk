//! Generic window-level sibling overlay contract exposed by host shells
//! (such as Desktop's `DropTarget`) via [`crate::ServiceRegistry`].

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, EntityId, MouseButton, Pixels, Point, Subscription, Window, WindowHandle,
};

use crate::ServiceKey;

/// Callback invoked when a [`WindowOverlay`] transitions between actively
/// animating in the main window and being idle or detached.
pub type WindowOverlayActiveCallback = Box<dyn Fn(bool, &mut App)>;

/// Generic contract for a window-level sibling overlay hosted alongside the
/// main workbench view without coupling the host window to any specific plugin.
pub trait WindowOverlay: 'static {
    fn overlay_id(&self) -> EntityId;
    fn is_active_in_main_window(&self, cx: &App) -> bool;
    fn observe_active_state(
        &self,
        on_change: WindowOverlayActiveCallback,
        cx: &mut App,
    ) -> Subscription;
    fn handle_mouse_move(
        &self,
        position: Point<Pixels>,
        pressed_button: Option<MouseButton>,
        window: &Window,
        cx: &mut App,
    );
    fn handle_mouse_up(&self, position: Point<Pixels>, window: &Window, cx: &mut App);
    fn render_layers(&self, window: &mut Window, cx: &mut App) -> Vec<AnyElement>;
}

/// Host capability registered on [`crate::ServiceRegistry`] allowing plugins or
/// platform adapters to attach, inspect, and detach a [`WindowOverlay`] on the
/// active host window.
pub trait WindowOverlayHost: 'static {
    /// Returns the host window's `Root` handle once the native window is ready.
    fn main_window(&self) -> Option<WindowHandle<gpui_kit::base::Root>>;
    fn overlay_id(&self, cx: &App) -> Option<EntityId>;
    fn attach_overlay(&self, overlay: Rc<dyn WindowOverlay>, cx: &mut App);
    fn detach_overlay(&self, cx: &mut App);
}

/// Service registry key exposing the host window's [`WindowOverlayHost`].
pub struct WindowOverlayHostKey;

impl ServiceKey for WindowOverlayHostKey {
    type Service = dyn WindowOverlayHost;
}

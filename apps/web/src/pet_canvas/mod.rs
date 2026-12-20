//! Independent lightweight Canvas 2D + CSS `translate3d` host for FreeRoam
//! desktop pets on the Web platform.
//!
//! Keeping FreeRoam pet animations on a dedicated small `<canvas>` bypasses
//! full-window GPUI WebGPU scene replays on every pet animation tick, while
//! reusing 100% of `crates/pet` rigging, physics, and vector geometry via
//! [`githunk_pet::PetDrawTarget`].

#[cfg(target_family = "wasm")]
mod wasm_host;
#[cfg(target_family = "wasm")]
pub(crate) use wasm_host::{WebPetCanvasHost, apply_dom_command};
#[cfg(test)]
mod tests;

use gpui_kit::base::POPUP_PRIORITY;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{
    Anchor, Context, DismissEvent, Entity, Focusable, Hsla, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, Render, Rgba, Styled, Subscription, Window, anchored, deferred,
    div, px,
};

#[cfg(target_family = "wasm")]
use std::cell::{Cell, RefCell};
#[cfg(target_family = "wasm")]
use std::rc::Rc;

#[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
pub(crate) fn hsla_to_css(color: Hsla) -> String {
    let rgba: Rgba = color.into();
    let r = (rgba.r.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (rgba.g.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (rgba.b.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("rgba({r},{g},{b},{:.4})", rgba.a.clamp(0.0, 1.0))
}

/// Computes Canvas 2D `createLinearGradient(x0, y0, x1, y1)` endpoints matching
/// CSS / GPUI `linear_gradient(angle_deg, ...)` orientation over a bounding box.
#[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
pub(crate) fn canvas_gradient_endpoints(
    angle_deg: f32,
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
) -> (f64, f64, f64, f64) {
    let cx = (min_x + max_x) * 0.5;
    let cy = (min_y + max_y) * 0.5;
    let hw = ((max_x - min_x) * 0.5).max(0.5);
    let hh = ((max_y - min_y) * 0.5).max(0.5);
    let rad = angle_deg.to_radians();
    let dx = rad.sin();
    let dy = -rad.cos();
    let half_len = (hw * dx.abs() + hh * dy.abs()).max(0.5);
    (
        f64::from(cx - dx * half_len),
        f64::from(cy - dy * half_len),
        f64::from(cx + dx * half_len),
        f64::from(cy + dy * half_len),
    )
}

/// Computes `(dom_layer_visible, handoff_to_overlay)` for the Web pet host.
///
/// While a context menu or modal is open over a visible FreeRoam pet, the DOM
/// `<canvas>` (`z-index: 5`) hides so it never covers GPUI popups, and hands
/// rendering off to the in-window `PetRoamOverlayView` (priority 2 <
/// `POPUP_PRIORITY`) so the pet stays visible behind the menu/modal.
#[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
pub(crate) fn web_pet_layer_visibility(
    window_visible: bool,
    species_visible: bool,
    is_free_roam: bool,
    modal_open: bool,
    menu_open: bool,
) -> (bool, bool) {
    let pet_active_in_roam = window_visible && species_visible && is_free_roam;
    let dom_layer_visible = pet_active_in_roam && !modal_open && !menu_open;
    let handoff_to_overlay = pet_active_in_roam && !dom_layer_visible;
    (dom_layer_visible, handoff_to_overlay)
}

/// Main-window GPUI overlay hosting the right-click `PopupMenu` when the user
/// right-clicks the independent DOM Canvas 2D pet.
pub(crate) struct WebPetContextMenuHost {
    controller: Entity<githunk_pet::PetController>,
    active_menu: Option<(Point<Pixels>, Anchor, Entity<PopupMenu>)>,
    _dismiss_sub: Option<Subscription>,
}

impl WebPetContextMenuHost {
    pub(crate) fn new(controller: Entity<githunk_pet::PetController>) -> Self {
        Self {
            controller,
            active_menu: None,
            _dismiss_sub: None,
        }
    }

    #[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
    pub(crate) fn is_open(&self) -> bool {
        self.active_menu.is_some()
    }

    #[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
    pub(crate) fn open_at(
        &mut self,
        position: Point<Pixels>,
        anchor: Anchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let controller_weak = self.controller.downgrade();
        let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
            githunk_pet::build_pet_context_menu(menu, controller_weak.clone(), window, cx)
        });
        if menu.read(cx).is_empty() {
            return;
        }
        menu.focus_handle(cx).focus(window, cx);
        let sub = cx.subscribe(&menu, |this, _, _: &DismissEvent, cx| {
            this.active_menu = None;
            this._dismiss_sub = None;
            cx.notify();
        });
        self.active_menu = Some((position, anchor, menu));
        self._dismiss_sub = Some(sub);
        cx.notify();
    }
}

impl Render for WebPetContextMenuHost {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Some((position, anchor, menu)) = self.active_menu.clone() else {
            return div().hidden().into_any_element();
        };
        deferred(
            anchored().child(
                div()
                    .w(window.bounds().size.width)
                    .h(window.bounds().size.height)
                    .on_scroll(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        anchored()
                            .position(position)
                            .snap_to_window_with_margin(px(8.))
                            .anchor(anchor)
                            .child(menu),
                    ),
            ),
        )
        .with_priority(POPUP_PRIORITY)
        .into_any_element()
    }
}

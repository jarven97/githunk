//! Independent lightweight Canvas 2D + CSS `translate3d` host for FreeRoam
//! desktop pets on the Web platform.
//!
//! Keeping FreeRoam pet animations on a dedicated small `<canvas>` bypasses
//! full-window GPUI WebGPU scene replays on every pet animation tick, while
//! reusing 100% of `crates/pet` rigging, physics, and vector geometry via
//! [`crate::PetDrawTarget`].

#[cfg(target_family = "wasm")]
mod wasm_host;
#[cfg(target_family = "wasm")]
pub(crate) use wasm_host::WebPetCanvasRuntime;
#[cfg(test)]
mod tests;

use gpui_kit::{Hsla, Rgba};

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

#[cfg(target_family = "wasm")]
pub(crate) type WebPetContextMenuHost = crate::PetContextMenuHost;

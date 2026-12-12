use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Bounds, Corners, Hsla, canvas, div, fill, point, px, size};

use crate::model::PetSpecies;
use crate::painter::{PetRenderParams, paint_pet_scene};

pub type PetSpriteParams = PetRenderParams;

/// Renders a minimal 12px rotating dot indicator used in the StatusBar slot
/// when the user hides the pet (`PetSpecies::None`) while Git operations are busy.
#[inline(never)]
pub fn render_minimal_busy_indicator(frame_tick: u32, color: Hsla) -> AnyElement {
    canvas(
        move |_, _, _| {},
        move |bounds, _, window, _| {
            let cx = f32::from(bounds.left()) + f32::from(bounds.size.width) * 0.5;
            let cy = f32::from(bounds.top()) + f32::from(bounds.size.height) * 0.5;
            let radius =
                (f32::from(bounds.size.width).min(f32::from(bounds.size.height)) * 0.36).max(2.5);
            let dot_r = (radius * 0.32).max(1.2);
            let active_idx = (frame_tick / 3) % 6;
            for i in 0..6u32 {
                let angle = (i as f32) * std::f32::consts::TAU / 6.0;
                let dx = cx + angle.cos() * radius;
                let dy = cy + angle.sin() * radius;
                let dist = (i + 6 - active_idx) % 6;
                let alpha = match dist {
                    0 => 0.95,
                    5 => 0.65,
                    4 => 0.42,
                    _ => 0.18,
                };
                let b = Bounds::new(
                    point(px(dx - dot_r), px(dy - dot_r)),
                    size(px(dot_r * 2.0), px(dot_r * 2.0)),
                );
                window.paint_quad(
                    fill(b, color.opacity(alpha)).corner_radii(Corners::all(px(dot_r))),
                );
            }
        },
    )
    .size_full()
    .into_any_element()
}

/// Renders the 2D skeletal vector puppet with spring physics, accessories, scenes, and weather.
#[inline(never)]
pub fn render_pet_canvas(params: PetSpriteParams) -> AnyElement {
    if params.species == PetSpecies::None {
        return div().size_full().into_any_element();
    }

    let render_params = Box::new(params);

    canvas(
        move |_, _, _| {},
        move |bounds, _, window, _| {
            paint_pet_scene(&render_params, bounds, window);
        },
    )
    .size_full()
    .into_any_element()
}

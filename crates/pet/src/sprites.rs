use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Bounds, Corners, Hsla, canvas, div, fill, point, px, size};

use crate::model::{
    PetAccessory, PetMood, PetRepoAlertState, PetScene, PetSpecies, PetStage, PetWeather,
};
use crate::painter::{PetRenderParams, paint_pet_scene};
use crate::physics::PetPhysicsState;
use crate::runtime::{PetFacing, PetMicroAction, PetMotion, PetToy};

#[derive(Clone, Debug)]
pub struct PetSpriteParams {
    pub species: PetSpecies,
    pub stage: PetStage,
    pub mood: PetMood,
    pub motion: PetMotion,
    pub micro_action: PetMicroAction,
    pub facing: PetFacing,
    pub accessory: Option<PetAccessory>,
    pub weather: PetWeather,
    pub scene: PetScene,
    pub lightning_flash: bool,
    pub thunder_cowering: bool,
    pub show_weather_fx: bool,
    pub is_dark_theme: bool,
    pub physics: PetPhysicsState,
    pub elapsed_secs: f32,
    pub frame_tick: u32,
    pub opacity: f32,
    pub toy: Option<PetToy>,
    pub toy_rel_offset: Option<(f32, f32)>,
    pub treat_progress: Option<f32>,
    pub trick_progress: f32,
    pub alert_state: PetRepoAlertState,
    pub show_lgtm_stamp: bool,
    pub show_rainbow: bool,
    pub reduced_motion: bool,
}

impl Default for PetSpriteParams {
    fn default() -> Self {
        Self {
            species: PetSpecies::Cat,
            stage: PetStage::Baby,
            mood: PetMood::Chill,
            motion: PetMotion::Idle,
            micro_action: PetMicroAction::None,
            facing: PetFacing::Right,
            accessory: None,
            weather: PetWeather::Sunny,
            scene: PetScene::None,
            lightning_flash: false,
            thunder_cowering: false,
            show_weather_fx: false,
            is_dark_theme: false,
            physics: PetPhysicsState::new(),
            elapsed_secs: 0.0,
            frame_tick: 0,
            opacity: 1.0,
            toy: None,
            toy_rel_offset: None,
            treat_progress: None,
            trick_progress: 0.0,
            alert_state: PetRepoAlertState::Normal,
            show_lgtm_stamp: false,
            show_rainbow: false,
            reduced_motion: false,
        }
    }
}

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

    let render_params = Box::new(PetRenderParams {
        species: params.species,
        stage: params.stage,
        mood: params.mood,
        motion: params.motion,
        micro_action: params.micro_action,
        facing: params.facing,
        accessory: params.accessory,
        weather: params.weather,
        scene: params.scene,
        lightning_flash: params.lightning_flash,
        thunder_cowering: params.thunder_cowering,
        show_weather_fx: params.show_weather_fx,
        is_dark_theme: params.is_dark_theme,
        physics: params.physics,
        elapsed_secs: params.elapsed_secs,
        frame_tick: params.frame_tick,
        opacity: params.opacity,
        toy: params.toy,
        toy_rel_offset: params.toy_rel_offset,
        treat_progress: params.treat_progress,
        trick_progress: params.trick_progress,
        alert_state: params.alert_state,
        show_lgtm_stamp: params.show_lgtm_stamp,
        show_rainbow: params.show_rainbow,
        reduced_motion: params.reduced_motion,
    });

    canvas(
        move |_, _, _| {},
        move |bounds, _, window, _| {
            paint_pet_scene(&render_params, bounds, window);
        },
    )
    .size_full()
    .into_any_element()
}

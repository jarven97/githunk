mod views;
pub use views::*;
#[cfg(test)]
mod tests;

use std::rc::Rc;
use web_time::Instant;

use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{App, Context, Pixels, Point, WeakEntity, Window};

use crate::controller::PetController;
use crate::model::{
    PetFocusStatus, PetGrowthSnapshot, PetHabitatMode, PetRepoAlertState, PetRoutineActivity,
    PetScene, PetWeatherMode,
};
use crate::runtime::{PetRuntimeState, ROAM_PET_BASE_H_PX, ROAM_PET_BASE_W_PX};
use crate::sprites::PetSpriteParams;

pub const FLOATING_PET_WINDOW_BASE_W_PX: f32 = 320.0;
pub const FLOATING_PET_WINDOW_BASE_H_PX: f32 = 164.0;
pub const FLOATING_PET_LOCAL_TOP_BASE_PX: f32 = 48.0;

pub type PetOverlayActionFn = Rc<dyn Fn(&mut Window, &mut App)>;
pub type PetFloatingContextMenuFn = Rc<dyn Fn(Point<Pixels>, &mut App)>;
pub type PetFloatingToMainPosFn =
    Rc<dyn Fn(Point<Pixels>, &Window, &mut App) -> Option<(f32, f32)>>;

/// Geometry of the independent floating pet window relative to the main window's
/// content area (top-left origin, logical pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PetFloatingGeometry {
    pub win_origin_x: f32,
    pub win_origin_y: f32,
    pub win_w: f32,
    pub win_h: f32,
    pub pet_local_x: f32,
    pub pet_local_y: f32,
    pub pet_main_x: f32,
    pub pet_main_y: f32,
    pub pet_w: f32,
    pub pet_h: f32,
}

pub fn compute_pet_floating_geometry(
    runtime: &PetRuntimeState,
    main_win_size: (f32, f32),
    rem_scale: f32,
) -> PetFloatingGeometry {
    let scale = rem_scale.clamp(0.5, 4.0);
    let pet_w = (ROAM_PET_BASE_W_PX * scale).round().max(1.0);
    let pet_h = (ROAM_PET_BASE_H_PX * scale).round().max(1.0);
    let win_w = (FLOATING_PET_WINDOW_BASE_W_PX * scale).round().max(pet_w);
    let win_h = (FLOATING_PET_WINDOW_BASE_H_PX * scale).round().max(pet_h);

    let (pet_main_x, pet_main_y) = runtime.clamped_pixel_pos(main_win_size, (pet_w, pet_h));
    let desired_local_y = (FLOATING_PET_LOCAL_TOP_BASE_PX * scale).round();
    let raw_origin_x = if runtime.dragging {
        (pet_main_x + pet_w * 0.5 - win_w * 0.5).round()
    } else {
        ((pet_main_x + pet_w * 0.5 - win_w * 0.5) / 2.0).round() * 2.0
    };
    let raw_origin_y = if runtime.dragging {
        (pet_main_y - desired_local_y).round()
    } else {
        ((pet_main_y - desired_local_y) / 2.0).round() * 2.0
    };
    let max_origin_x = (main_win_size.0 - win_w).max(0.0);
    let max_origin_y = (main_win_size.1 - win_h).max(0.0);
    let win_origin_x = if main_win_size.0 >= win_w {
        raw_origin_x.clamp(0.0, max_origin_x)
    } else {
        raw_origin_x
    };
    let win_origin_y = if main_win_size.1 >= win_h {
        raw_origin_y.clamp(0.0, max_origin_y)
    } else {
        raw_origin_y
    };
    let pet_local_x = pet_main_x - win_origin_x;
    let pet_local_y = pet_main_y - win_origin_y;

    PetFloatingGeometry {
        win_origin_x,
        win_origin_y,
        win_w,
        win_h,
        pet_local_x,
        pet_local_y,
        pet_main_x,
        pet_main_y,
        pet_w,
        pet_h,
    }
}

/// Captures a complete, timestamp-evaluated frame snapshot for external
/// Canvas 2D / floating renderers without requiring callers to depend on `web_time`.
pub struct PetRoamFrameSnapshot {
    pub params: PetSpriteParams,
    pub active_toy: Option<crate::runtime::PetToy>,
    pub bubble_text: Option<String>,
    pub bubble_actionable: bool,
    pub tooltip_text: Option<String>,
}

pub fn capture_roam_frame(
    ctrl: &PetController,
    is_dark: bool,
    include_tooltip: bool,
) -> PetRoamFrameSnapshot {
    let now = Instant::now();
    let settings = &ctrl.settings;
    let growth = &ctrl.growth;
    let runtime = &ctrl.runtime;
    let bubble_text = runtime.active_speech_bubble(now).map(str::to_owned);
    let bubble_actionable = runtime.active_bubble_action(now).is_some();
    let tooltip_text = (include_tooltip && !runtime.dragging && bubble_text.is_none()).then(|| {
        let species_name = settings.species.label();
        let nickname = settings.display_nickname(species_name.as_ref());
        let mood_text = growth.mood.label();
        format_pet_tooltip(nickname, &mood_text, growth, runtime)
    });
    let active_toy = runtime.active_toy.filter(|t| now < t.expires_at);
    let params = PetSpriteParams {
        species: settings.species,
        stage: growth.stage,
        mood: growth.mood,
        motion: runtime.motion,
        micro_action: runtime.micro_action,
        facing: runtime.facing,
        accessory: settings.accessory,
        weather: runtime.weather,
        scene: runtime.active_scene,
        routine: runtime.active_routine,
        lightning_flash: runtime.is_lightning_flashing(now),
        thunder_cowering: runtime.is_thunder_cowering(now),
        show_weather_fx: !settings.quiet_mode && !settings.reduced_motion,
        is_dark_theme: is_dark,
        physics: runtime.physics.clone(),
        elapsed_secs: runtime.elapsed_secs,
        frame_tick: runtime.anim_tick,
        opacity: 1.0,
        toy: None,
        toy_rel_offset: None,
        treat_progress: runtime.active_treat.map(|t| t.progress),
        trick_progress: runtime.trick_progress,
        alert_state: runtime.workspace.alert_state,
        show_lgtm_stamp: runtime.show_lgtm_stamp(now),
        show_rainbow: runtime.is_rainbow_active(now)
            && !settings.quiet_mode
            && !settings.reduced_motion,
        reduced_motion: settings.reduced_motion,
    };
    PetRoamFrameSnapshot {
        params,
        active_toy,
        bubble_text,
        bubble_actionable,
        tooltip_text,
    }
}

pub fn format_pet_tooltip(
    nickname: &str,
    mood_text: &str,
    growth: &PetGrowthSnapshot,
    runtime: &PetRuntimeState,
) -> String {
    if let Some(busy_msg) = runtime.busy_label.as_deref() {
        return format!("{nickname} · {busy_msg}");
    }
    let alert_part = match runtime.workspace.alert_state {
        PetRepoAlertState::Normal => None,
        PetRepoAlertState::Conflict => Some(format!(
            "{}: {}",
            rust_i18n::t!("pet.alert.conflict_prefix"),
            runtime.workspace.conflict_count
        )),
        PetRepoAlertState::Rebasing => Some(rust_i18n::t!("pet.alert.rebasing").into_owned()),
        PetRepoAlertState::Bisecting => Some(rust_i18n::t!("pet.alert.bisecting").into_owned()),
    };
    let today_commits_label = rust_i18n::t!("pet.today_commits_label");
    let base = if let Some(alert) = alert_part {
        format!(
            "{nickname} · {alert} · {mood_text} · {today_commits_label}: {}",
            growth.today_commits
        )
    } else {
        format!(
            "{nickname} · {mood_text} · {today_commits_label}: {}",
            growth.today_commits
        )
    };
    let base = if let Some(routine) = runtime.active_routine {
        format!("{base} \u{00B7} {}", routine.status_label())
    } else {
        base
    };
    if runtime.focus.is_active() {
        let prefix = match runtime.focus.status {
            PetFocusStatus::Paused => rust_i18n::t!("pet.focus.paused_prefix"),
            _ => rust_i18n::t!("pet.focus.running_prefix"),
        };
        format!("{base} · {prefix} {}", runtime.focus.formatted_remaining())
    } else {
        base
    }
}

/// Builds the full FreeRoam pet context menu bound to `controller`.
///
/// Shared between the in-window overlay fallback and the main-window context
/// menu host used when the pet lives in an independent floating window.
pub fn build_pet_context_menu(
    menu: PopupMenu,
    controller: WeakEntity<PetController>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(ctrl_entity) = controller.upgrade() else {
        return menu;
    };
    let (
        cursor_chase_active,
        focus_active,
        focus_paused,
        allow_wander,
        quiet_mode,
        weather_mode,
        active_scene,
        active_routine,
    ) = {
        let ctrl = ctrl_entity.read(cx);
        (
            ctrl.runtime.cursor_chase,
            ctrl.runtime.focus.is_active(),
            ctrl.runtime.focus.status == PetFocusStatus::Paused,
            ctrl.settings.allow_wander,
            ctrl.settings.quiet_mode,
            ctrl.settings.weather_mode,
            ctrl.runtime.active_scene,
            ctrl.runtime.active_routine,
        )
    };
    let label_feed_treat = crate::tr("pet.action.feed_treat");
    let label_do_trick = crate::tr("pet.action.do_trick");
    let label_random_outfit = crate::tr("pet.action.random_outfit");
    let label_perimeter_lap = crate::tr("pet.action.perimeter_lap");
    let label_throw_toy = crate::tr("pet.action.throw_toy");
    let label_chase_cursor = crate::tr("pet.action.chase_cursor");
    let label_menu_focus = crate::tr("pet.menu.focus");
    let label_focus_25 = crate::tr("pet.action.focus_25");
    let label_focus_50 = crate::tr("pet.action.focus_50");
    let label_focus_pause = if focus_paused {
        crate::tr("pet.action.focus_resume")
    } else {
        crate::tr("pet.action.focus_pause")
    };
    let label_focus_stop = crate::tr("pet.action.focus_stop");
    let label_menu_routine = crate::tr("pet.menu.routine");
    let label_menu_scenes = crate::tr("pet.menu.scenes");
    let label_menu_weather = crate::tr("pet.menu.weather");
    let label_scene_stroll = crate::tr("pet.scene.stroll");
    let label_scene_beach = crate::tr("pet.scene_short.beach");
    let label_scene_night = crate::tr("pet.scene_short.night_sleep");
    let label_scene_mischief = crate::tr("pet.scene_short.mischief");
    let label_weather_auto = crate::tr("pet.weather_short.auto");
    let label_weather_sunny = crate::tr("pet.weather_short.sunny");
    let label_weather_rainy = crate::tr("pet.weather_short.rainy");
    let label_weather_thunder = crate::tr("pet.weather_short.thunder");
    let label_weather_snowy = crate::tr("pet.weather_short.snowy");
    let label_dock = crate::tr("pet.action.dock");
    let label_toggle_wander = crate::tr("pet.action.toggle_wander");
    let label_quiet_mode = crate::tr("pet.action.quiet_mode");
    let label_open_card = crate::tr("pet.action.open_card");
    let label_open_settings = crate::tr("pet.action.open_settings");

    let c_feed = controller.clone();
    let c_trick = controller.clone();
    let c_outfit = controller.clone();
    let c_lap = controller.clone();
    let c_toy = controller.clone();
    let c_chase = controller.clone();
    let c_focus = controller.clone();
    let c_routine = controller.clone();
    let c_scenes = controller.clone();
    let c_weather = controller.clone();
    let c_dock = controller.clone();
    let c_wander = controller.clone();
    let c_quiet = controller.clone();
    let c_card = controller.clone();
    let c_settings = controller;

    menu.item(
        PopupMenuItem::new(label_feed_treat).on_click(move |_, _, cx| {
            c_feed.update(cx, |this, cx| this.feed_treat(cx)).ok();
        }),
    )
    .item(
        PopupMenuItem::new(label_do_trick).on_click(move |_, _, cx| {
            c_trick.update(cx, |this, cx| this.do_trick(cx)).ok();
        }),
    )
    .item(
        PopupMenuItem::new(label_random_outfit).on_click(move |_, _, cx| {
            c_outfit
                .update(cx, |this, cx| {
                    this.randomize_outfit(cx);
                })
                .ok();
        }),
    )
    .item(
        PopupMenuItem::new(label_perimeter_lap).on_click(move |_, _, cx| {
            c_lap
                .update(cx, |this, cx| this.trigger_perimeter_lap(cx))
                .ok();
        }),
    )
    .item(
        PopupMenuItem::new(label_throw_toy).on_click(move |_, _, cx| {
            c_toy.update(cx, |this, cx| this.throw_toy(cx)).ok();
        }),
    )
    .item(
        PopupMenuItem::new(label_chase_cursor)
            .checked(cursor_chase_active)
            .on_click(move |_, _, cx| {
                c_chase
                    .update(cx, |this, cx| this.toggle_cursor_chase(cx))
                    .ok();
            }),
    )
    .submenu(label_menu_focus, window, cx, move |sub, _, _| {
        let c_f25 = c_focus.clone();
        let c_f50 = c_focus.clone();
        let c_fpause = c_focus.clone();
        let c_fstop = c_focus.clone();
        let sub = sub
            .item(
                PopupMenuItem::new(label_focus_25.clone()).on_click(move |_, _, cx| {
                    c_f25
                        .update(cx, |this, cx| this.start_focus_session(25, cx))
                        .ok();
                }),
            )
            .item(
                PopupMenuItem::new(label_focus_50.clone()).on_click(move |_, _, cx| {
                    c_f50
                        .update(cx, |this, cx| this.start_focus_session(50, cx))
                        .ok();
                }),
            );
        if focus_active {
            sub.separator()
                .item(
                    PopupMenuItem::new(label_focus_pause.clone()).on_click(move |_, _, cx| {
                        c_fpause
                            .update(cx, |this, cx| this.toggle_focus_pause(cx))
                            .ok();
                    }),
                )
                .item(
                    PopupMenuItem::new(label_focus_stop.clone()).on_click(move |_, _, cx| {
                        c_fstop
                            .update(cx, |this, cx| this.stop_focus_session(cx))
                            .ok();
                    }),
                )
        } else {
            sub
        }
    })
    .separator()
    .submenu(label_menu_routine, window, cx, move |mut sub, _, _| {
        for activity in PetRoutineActivity::ALL {
            let c_act = c_routine.clone();
            sub = sub.item(
                PopupMenuItem::new(activity.label())
                    .checked(active_routine == Some(activity))
                    .on_click(move |_, _, cx| {
                        c_act
                            .update(cx, |this, cx| this.trigger_routine_preview(activity, cx))
                            .ok();
                    }),
            );
        }
        sub
    })
    .submenu(label_menu_scenes, window, cx, move |sub, _, _| {
        let c_stroll = c_scenes.clone();
        let c_beach = c_scenes.clone();
        let c_night = c_scenes.clone();
        let c_mischief = c_scenes.clone();
        sub.item(
            PopupMenuItem::new(label_scene_stroll.clone()).on_click(move |_, _, cx| {
                c_stroll
                    .update(cx, |this, cx| this.trigger_stroll_now(cx))
                    .ok();
            }),
        )
        .separator()
        .item(
            PopupMenuItem::new(label_scene_beach.clone())
                .checked(active_scene == PetScene::BeachSunbathe)
                .on_click(move |_, _, cx| {
                    c_beach
                        .update(cx, |this, cx| {
                            this.trigger_scene(PetScene::BeachSunbathe, cx)
                        })
                        .ok();
                }),
        )
        .item(
            PopupMenuItem::new(label_scene_night.clone())
                .checked(active_scene == PetScene::NightSleep)
                .on_click(move |_, _, cx| {
                    c_night
                        .update(cx, |this, cx| this.trigger_scene(PetScene::NightSleep, cx))
                        .ok();
                }),
        )
        .item(
            PopupMenuItem::new(label_scene_mischief.clone())
                .checked(active_scene == PetScene::Mischief)
                .on_click(move |_, _, cx| {
                    c_mischief
                        .update(cx, |this, cx| this.trigger_scene(PetScene::Mischief, cx))
                        .ok();
                }),
        )
    })
    .submenu(label_menu_weather, window, cx, move |sub, _, _| {
        let c_auto = c_weather.clone();
        let c_sun = c_weather.clone();
        let c_rain = c_weather.clone();
        let c_thunder = c_weather.clone();
        let c_snow = c_weather.clone();
        sub.item(
            PopupMenuItem::new(label_weather_auto.clone())
                .checked(weather_mode == PetWeatherMode::Auto)
                .on_click(move |_, _, cx| {
                    c_auto
                        .update(cx, |this, cx| {
                            this.set_weather_mode(PetWeatherMode::Auto, cx)
                        })
                        .ok();
                }),
        )
        .item(
            PopupMenuItem::new(label_weather_sunny.clone())
                .checked(weather_mode == PetWeatherMode::Sunny)
                .on_click(move |_, _, cx| {
                    c_sun
                        .update(cx, |this, cx| {
                            this.set_weather_mode(PetWeatherMode::Sunny, cx)
                        })
                        .ok();
                }),
        )
        .item(
            PopupMenuItem::new(label_weather_rainy.clone())
                .checked(weather_mode == PetWeatherMode::Rainy)
                .on_click(move |_, _, cx| {
                    c_rain
                        .update(cx, |this, cx| {
                            this.set_weather_mode(PetWeatherMode::Rainy, cx)
                        })
                        .ok();
                }),
        )
        .item(
            PopupMenuItem::new(label_weather_thunder.clone())
                .checked(weather_mode == PetWeatherMode::Thunder)
                .on_click(move |_, _, cx| {
                    c_thunder
                        .update(cx, |this, cx| {
                            this.set_weather_mode(PetWeatherMode::Thunder, cx)
                        })
                        .ok();
                }),
        )
        .item(
            PopupMenuItem::new(label_weather_snowy.clone())
                .checked(weather_mode == PetWeatherMode::Snowy)
                .on_click(move |_, _, cx| {
                    c_snow
                        .update(cx, |this, cx| {
                            this.set_weather_mode(PetWeatherMode::Snowy, cx)
                        })
                        .ok();
                }),
        )
    })
    .separator()
    .item(PopupMenuItem::new(label_dock).on_click(move |_, _, cx| {
        c_dock
            .update(cx, |this, cx| this.set_habitat(PetHabitatMode::Docked, cx))
            .ok();
    }))
    .item(
        PopupMenuItem::new(label_toggle_wander)
            .checked(allow_wander)
            .on_click(move |_, _, cx| {
                c_wander
                    .update(cx, |this, cx| this.toggle_allow_wander(cx))
                    .ok();
            }),
    )
    .item(
        PopupMenuItem::new(label_quiet_mode)
            .checked(quiet_mode)
            .on_click(move |_, _, cx| {
                c_quiet
                    .update(cx, |this, cx| this.toggle_quiet_mode(cx))
                    .ok();
            }),
    )
    .separator()
    .item(
        PopupMenuItem::new(label_open_card).on_click(move |_, _, cx| {
            c_card.update(cx, |this, cx| this.open_growth_card(cx)).ok();
        }),
    )
    .item(
        PopupMenuItem::new(label_open_settings).on_click(move |_, _, cx| {
            c_settings
                .update(cx, |this, cx| this.open_settings(cx))
                .ok();
        }),
    )
}

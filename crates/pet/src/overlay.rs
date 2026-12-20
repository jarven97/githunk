use std::cell::Cell;
use std::rc::Rc;
use web_time::Instant;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, DispatchPhase, Entity, MouseButton, MouseDownEvent, MouseExitEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent, Subscription,
    WeakEntity, Window, canvas, deferred, div, point, px,
};

use crate::controller::PetController;
use crate::model::{
    PetFocusStatus, PetGrowthSnapshot, PetHabitatMode, PetRepoAlertState, PetRoutineActivity,
    PetScene, PetSettings, PetSpecies, PetWeatherMode,
};
use crate::painter::fx::paint_standalone_toy;
use crate::runtime::{
    BubbleHorizontalAlign, PetRuntimeState, ROAM_PET_BASE_H_PX, ROAM_PET_BASE_W_PX,
    bubble_horizontal_align, detect_touch_zone,
};
use crate::sprites::{PetSpriteParams, render_pet_canvas};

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

/// Independent roaming overlay view mounted inside the main window.
///
/// When `floating_window_active` is `true`, the pet sprite and speech bubble are
/// rendered inside an independent transparent floating window so pet animation
/// causes zero main-window redraws; this overlay only wakes up for full-window
/// effects (thrown toy).
pub struct PetRoamOverlayView {
    controller: Entity<PetController>,
    floating_window_active: bool,
    external_handles_toy: bool,
    was_visible: bool,
    _subscription: Subscription,
}

impl PetRoamOverlayView {
    pub fn new(controller: Entity<PetController>, cx: &mut Context<Self>) -> Self {
        let initial_visible = {
            let c = controller.read(cx);
            Self::compute_visible(c, false, false)
        };
        let subscription = cx.observe(&controller, |this, ctrl, cx| {
            let visible = Self::compute_visible(
                ctrl.read(cx),
                this.floating_window_active,
                this.external_handles_toy,
            );
            if visible || this.was_visible {
                this.was_visible = visible;
                cx.notify();
            }
        });
        Self {
            controller,
            floating_window_active: false,
            external_handles_toy: false,
            was_visible: initial_visible,
            _subscription: subscription,
        }
    }

    pub fn set_floating_window_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.floating_window_active == active {
            return;
        }
        self.floating_window_active = active;
        self.sync_visibility(cx);
    }

    pub fn set_external_handles_toy(&mut self, handles_toy: bool, cx: &mut Context<Self>) {
        if self.external_handles_toy == handles_toy {
            return;
        }
        self.external_handles_toy = handles_toy;
        self.sync_visibility(cx);
    }

    fn compute_visible(
        ctrl: &PetController,
        floating_window_active: bool,
        external_handles_toy: bool,
    ) -> bool {
        if ctrl.is_window_visible()
            && ctrl.settings.species.is_visible()
            && ctrl.runtime.habitat == PetHabitatMode::FreeRoam
        {
            if floating_window_active {
                !external_handles_toy && Self::has_main_window_fx(&ctrl.runtime)
            } else {
                true
            }
        } else {
            false
        }
    }

    fn sync_visibility(&mut self, cx: &mut Context<Self>) {
        let visible = Self::compute_visible(
            self.controller.read(cx),
            self.floating_window_active,
            self.external_handles_toy,
        );
        if visible || self.was_visible {
            self.was_visible = visible;
            cx.notify();
        }
    }

    pub fn is_floating_window_active(&self) -> bool {
        self.floating_window_active
    }

    /// Returns `true` when this overlay is actively rendering pet visuals or
    /// toy effects inside the main window (as opposed to being disabled,
    /// docked, or offloaded to the independent floating window).
    pub fn is_active_in_main_window(&self) -> bool {
        self.was_visible
    }

    fn has_main_window_fx(runtime: &PetRuntimeState) -> bool {
        runtime.active_toy.is_some()
    }
}

impl Render for PetRoamOverlayView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Reading the controller during a draw makes every controller tick redraw the
        // main window, which is exactly what the floating pet window exists to avoid.
        if !self.was_visible {
            return div().hidden().into_any_element();
        }
        let ctrl = self.controller.read(cx);
        if self.floating_window_active {
            if self.external_handles_toy {
                return div().hidden().into_any_element();
            }
            let on_toy_click: PetOverlayActionFn = Rc::new({
                let c = self.controller.downgrade();
                move |_, cx| {
                    c.update(cx, |this, cx| {
                        this.rally_toy(cx);
                    })
                    .ok();
                }
            });
            return render_pet_main_window_fx_only(
                &ctrl.settings,
                &ctrl.runtime,
                on_toy_click,
                window,
                cx,
            )
            .unwrap_or_else(|| div().hidden().into_any_element());
        }

        render_pet_roam_overlay_for_controller(ctrl, self.controller.downgrade(), window, cx)
            .unwrap_or_else(|| div().hidden().into_any_element())
    }
}

/// View mounted inside the small, transparent, independent floating pet window.
///
/// Only renders the pet sprite, speech bubble, and hover tooltip so the main
/// application window never has to replay its scene or re-rasterize for pet
/// animation.
pub struct PetFloatingWindowView {
    controller: Entity<PetController>,
    on_context_menu: PetFloatingContextMenuFn,
    to_main_pos: PetFloatingToMainPosFn,
    last_geom: Rc<Cell<PetFloatingGeometry>>,
    floating_window_visible: bool,
    was_rendered_visible: bool,
    _subscription: Subscription,
}

impl PetFloatingWindowView {
    pub fn new(
        controller: Entity<PetController>,
        on_context_menu: PetFloatingContextMenuFn,
        to_main_pos: PetFloatingToMainPosFn,
        cx: &mut Context<Self>,
    ) -> Self {
        let (initial_geom, initial_visible) = {
            let c = controller.read(cx);
            (
                compute_pet_floating_geometry(&c.runtime, c.window_size_px, c.rem_scale),
                c.is_window_visible()
                    && c.settings.species != PetSpecies::None
                    && c.runtime.habitat == PetHabitatMode::FreeRoam,
            )
        };
        let subscription = cx.observe(&controller, |this, controller, cx| {
            let should_render = this.should_render_pet(controller.read(cx));
            if should_render || this.was_rendered_visible {
                this.was_rendered_visible = should_render;
                cx.notify();
            }
        });
        Self {
            controller,
            on_context_menu,
            to_main_pos,
            last_geom: Rc::new(Cell::new(initial_geom)),
            floating_window_visible: true,
            was_rendered_visible: initial_visible,
            _subscription: subscription,
        }
    }

    pub fn set_floating_window_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.floating_window_visible == visible {
            return;
        }
        self.floating_window_visible = visible;
        if visible {
            let should_render = self.should_render_pet(self.controller.read(cx));
            self.was_rendered_visible = should_render;
            if should_render {
                cx.notify();
            }
        } else {
            // Do not call `cx.notify()` when hiding (`orderOut:`): scheduling
            // a draw on an offscreen `CAMetalLayer` can stall the main thread
            // inside `-[CAMetalLayer nextDrawable]`.
            self.was_rendered_visible = false;
        }
    }

    pub fn is_floating_window_visible(&self) -> bool {
        self.floating_window_visible
    }

    fn should_render_pet(&self, ctrl: &PetController) -> bool {
        self.floating_window_visible
            && ctrl.is_window_visible()
            && ctrl.settings.species != PetSpecies::None
            && ctrl.runtime.habitat == PetHabitatMode::FreeRoam
    }

    pub fn should_show_tooltip(ctrl: &PetController) -> bool {
        ctrl.floating_pointer_over() && !ctrl.runtime.dragging
    }
}

fn resolve_floating_main_pos(
    pos: Point<Pixels>,
    to_main_pos: &PetFloatingToMainPosFn,
    geom: &Cell<PetFloatingGeometry>,
    window: &Window,
    cx: &mut App,
) -> (f32, f32) {
    if let Some(mapped) = to_main_pos(pos, window, cx) {
        return mapped;
    }
    let g = geom.get();
    (
        g.win_origin_x + f32::from(pos.x),
        g.win_origin_y + f32::from(pos.y),
    )
}

impl Render for PetFloatingWindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.floating_window_visible {
            return div().size_full().into_any_element();
        }
        let ctrl = self.controller.read(cx);
        if ctrl.settings.species == PetSpecies::None
            || ctrl.runtime.habitat != PetHabitatMode::FreeRoam
        {
            return div().size_full().into_any_element();
        }

        let theme = cx.theme();
        let colors = theme.colors;
        let is_dark = theme.is_dark();
        let rem_scale = ctrl.rem_scale.max(0.5);
        let main_win_size = ctrl.window_size_px;
        let geom = compute_pet_floating_geometry(&ctrl.runtime, main_win_size, rem_scale);
        self.last_geom.set(geom);

        let show_tooltip = Self::should_show_tooltip(ctrl);
        let tooltip_text = show_tooltip.then(|| {
            let species_name = ctrl.settings.species.label();
            let nickname = ctrl.settings.display_nickname(species_name.as_ref());
            let mood_text = ctrl.growth.mood.label();
            format_pet_tooltip(nickname, &mood_text, &ctrl.growth, &ctrl.runtime)
        });

        let now = Instant::now();
        let bubble_text = ctrl.runtime.active_speech_bubble(now).map(str::to_owned);
        let has_bubble_action = ctrl.runtime.active_bubble_action(now).is_some();
        let bubble_align = bubble_horizontal_align(geom.pet_main_x, main_win_size.0);

        let sprite = render_pet_canvas(PetSpriteParams {
            species: ctrl.settings.species,
            stage: ctrl.growth.stage,
            mood: ctrl.growth.mood,
            motion: ctrl.runtime.motion,
            micro_action: ctrl.runtime.micro_action,
            facing: ctrl.runtime.facing,
            accessory: ctrl.settings.accessory,
            weather: ctrl.runtime.weather,
            scene: ctrl.runtime.active_scene,
            routine: ctrl.runtime.active_routine,
            lightning_flash: ctrl.runtime.is_lightning_flashing(now),
            thunder_cowering: ctrl.runtime.is_thunder_cowering(now),
            show_weather_fx: !ctrl.settings.quiet_mode && !ctrl.settings.reduced_motion,
            is_dark_theme: is_dark,
            physics: ctrl.runtime.physics.clone(),
            elapsed_secs: ctrl.runtime.elapsed_secs,
            frame_tick: ctrl.runtime.anim_tick,
            opacity: 1.0,
            toy: None,
            toy_rel_offset: None,
            treat_progress: ctrl.runtime.active_treat.map(|t| t.progress),
            trick_progress: ctrl.runtime.trick_progress,
            alert_state: ctrl.runtime.workspace.alert_state,
            show_lgtm_stamp: ctrl.runtime.show_lgtm_stamp(now),
            show_rainbow: ctrl.runtime.is_rainbow_active(now)
                && !ctrl.settings.quiet_mode
                && !ctrl.settings.reduced_motion,
            reduced_motion: ctrl.settings.reduced_motion,
        });

        let controller_weak = self.controller.downgrade();
        let on_bubble_ctrl = controller_weak.clone();
        let last_geom = self.last_geom.clone();
        let on_context_menu = self.on_context_menu.clone();
        let to_main_pos = self.to_main_pos.clone();

        let pet_hit_box = div()
            .id("pet-floating-hit-box")
            .debug_selector(|| "pet-roam-hit-box".into())
            .absolute()
            .left(px(geom.pet_local_x))
            .top(px(geom.pet_local_y))
            .w(px(geom.pet_w))
            .h(px(geom.pet_h))
            .when_some(tooltip_text, |el, tip| {
                el.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .on_mouse_down(MouseButton::Left, {
                let c = controller_weak.clone();
                let geom_cell = last_geom.clone();
                let to_main_pos = to_main_pos.clone();
                move |event: &MouseDownEvent, window, cx| {
                    let g = geom_cell.get();
                    let mx = f32::from(event.position.x);
                    let my = f32::from(event.position.y);
                    let main_pos = resolve_floating_main_pos(
                        event.position,
                        &to_main_pos,
                        &geom_cell,
                        window,
                        cx,
                    );
                    let rel_x = ((mx - g.pet_local_x) / g.pet_w.max(1.0)).clamp(0.0, 1.0);
                    let rel_y = ((my - g.pet_local_y) / g.pet_h.max(1.0)).clamp(0.0, 1.0);
                    let click_count = event.click_count;
                    c.update(cx, |this, cx| {
                        let zone = detect_touch_zone(rel_x, rel_y, this.runtime.facing);
                        this.handle_roam_mouse_down_with_meta(main_pos, click_count, zone, cx);
                    })
                    .ok();
                }
            })
            .on_mouse_down(MouseButton::Right, {
                let geom_cell = last_geom.clone();
                let to_main_pos = to_main_pos.clone();
                move |event: &MouseDownEvent, window, cx| {
                    let (main_x, main_y) = resolve_floating_main_pos(
                        event.position,
                        &to_main_pos,
                        &geom_cell,
                        window,
                        cx,
                    );
                    let main_pos = point(px(main_x), px(main_y));
                    cx.stop_propagation();
                    on_context_menu(main_pos, cx);
                }
            })
            .on_scroll({
                let c = controller_weak.clone();
                move |event: &ScrollEvent, _, cx| {
                    let delta_y = match event.delta {
                        ScrollDelta::Lines(delta) => delta.y,
                        ScrollDelta::Pixels(delta) => f32::from(delta.y) / 24.0,
                    };
                    c.update(cx, |this, cx| {
                        this.handle_scroll_tickle(delta_y, cx);
                    })
                    .ok();
                    cx.stop_propagation();
                }
            })
            .child(div().w_full().h_full().child(sprite));

        let _ = window;
        div()
            .size_full()
            .relative()
            .child(
                canvas(
                    move |_, _, _| {},
                    move |_, _, window, _| {
                        window.on_mouse_event({
                            let c = controller_weak.clone();
                            let geom_cell = last_geom.clone();
                            let to_main_pos = to_main_pos.clone();
                            move |event: &MouseMoveEvent, phase, window, cx| {
                                if phase != DispatchPhase::Bubble {
                                    return;
                                }
                                let main_cursor = resolve_floating_main_pos(
                                    event.position,
                                    &to_main_pos,
                                    &geom_cell,
                                    window,
                                    cx,
                                );
                                c.update(cx, |this, cx| {
                                    let win_size = this.window_size_px;
                                    this.handle_window_mouse_move(main_cursor, win_size, cx);
                                    this.update_floating_pointer(main_cursor, cx);
                                })
                                .ok();
                            }
                        });
                        window.on_mouse_event({
                            let c = controller_weak.clone();
                            let geom_cell = last_geom.clone();
                            let to_main_pos = to_main_pos.clone();
                            move |event: &MouseUpEvent, phase, window, cx| {
                                if phase != DispatchPhase::Bubble
                                    || event.button != MouseButton::Left
                                {
                                    return;
                                }
                                let main_cursor = resolve_floating_main_pos(
                                    event.position,
                                    &to_main_pos,
                                    &geom_cell,
                                    window,
                                    cx,
                                );
                                c.update(cx, |this, cx| {
                                    if this.runtime.is_pointer_tracking() {
                                        let win_size = this.window_size_px;
                                        this.handle_window_mouse_up(main_cursor, win_size, cx);
                                    }
                                    this.update_floating_pointer(main_cursor, cx);
                                })
                                .ok();
                            }
                        });
                        window.on_mouse_event({
                            let c = controller_weak;
                            move |_: &MouseExitEvent, phase, _, cx| {
                                if phase != DispatchPhase::Bubble {
                                    return;
                                }
                                c.update(cx, |this, cx| {
                                    this.clear_floating_pointer(cx);
                                })
                                .ok();
                            }
                        });
                    },
                )
                .size_full()
                .absolute()
                .inset_0(),
            )
            .child(pet_hit_box)
            .when_some(bubble_text, |root, msg| {
                let place_below = geom.pet_main_y < 72.0;
                root.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .px_2()
                        .when(!place_below, |b| {
                            b.bottom(px(geom.win_h - geom.pet_local_y + 4.0))
                        })
                        .when(place_below, |b| {
                            b.top(px(geom.pet_local_y + geom.pet_h + 4.0))
                        })
                        .flex()
                        .when(bubble_align == BubbleHorizontalAlign::Left, |b| {
                            b.justify_start()
                        })
                        .when(bubble_align == BubbleHorizontalAlign::Right, |b| {
                            b.justify_end()
                        })
                        .when(bubble_align == BubbleHorizontalAlign::Center, |b| {
                            b.justify_center()
                        })
                        .child(
                            div()
                                .id("pet-roam-speech-bubble")
                                .max_w_full()
                                .truncate()
                                .px_2()
                                .py_0p5()
                                .rounded_md()
                                .border_1()
                                .border_color(colors.border)
                                .bg(colors.popover)
                                .text_xs()
                                .text_color(colors.popover_foreground)
                                .shadow_sm()
                                .when(has_bubble_action, |el| {
                                    let c = on_bubble_ctrl.clone();
                                    el.cursor_pointer().on_mouse_down(
                                        MouseButton::Left,
                                        move |_, _, cx| {
                                            cx.stop_propagation();
                                            c.update(cx, |this, cx| {
                                                this.activate_bubble_action(cx);
                                            })
                                            .ok();
                                        },
                                    )
                                })
                                .child(msg),
                        ),
                )
            })
            .into_any_element()
    }
}

#[allow(clippy::too_many_arguments)]
fn build_roam_toy_element(
    settings: &PetSettings,
    runtime: &PetRuntimeState,
    win_size: (f32, f32),
    rem_scale: f32,
    pet_size: (f32, f32),
    is_dark: bool,
    now: Instant,
    on_toy_click: PetOverlayActionFn,
) -> Option<AnyElement> {
    let toy = runtime.active_toy.filter(|toy| now < toy.expires_at)?;
    let (pet_w, _pet_h) = pet_size;
    let (min_x, max_x, min_y, max_y) = PetRuntimeState::safe_area_px(win_size, pet_size);
    let span_x = (max_x - min_x).max(1.0);
    let span_y = (max_y - min_y).max(1.0);
    let interp_x = toy.origin_norm.0 + (toy.pos_norm.0 - toy.origin_norm.0) * toy.arc_progress;
    let interp_y = toy.origin_norm.1 + (toy.pos_norm.1 - toy.origin_norm.1) * toy.arc_progress;
    let arc_lift = if toy.arc_progress < 1.0 {
        -(toy.arc_progress * std::f32::consts::PI).sin() * 44.0 * rem_scale
    } else {
        0.0
    };
    let toy_size = (22.0 * rem_scale).round();
    let toy_left = min_x + interp_x * span_x + pet_w * 0.5 - toy_size * 0.5;
    let toy_top = min_y + interp_y * span_y + pet_size.1 * 0.72 - toy_size * 0.5 + arc_lift;
    let species = settings.species;
    Some(
        div()
            .id("pet-roam-toy")
            .absolute()
            .left(px(toy_left))
            .top(px(toy_top))
            .w(px(toy_size))
            .h(px(toy_size))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_toy_click(window, cx);
            })
            .child(
                canvas(
                    move |_, _, _| {},
                    move |bounds, _, window, _| {
                        paint_standalone_toy(species, toy.spin, is_dark, bounds, window);
                    },
                )
                .size_full(),
            )
            .into_any_element(),
    )
}

fn render_pet_main_window_fx_only(
    settings: &PetSettings,
    runtime: &PetRuntimeState,
    on_toy_click: PetOverlayActionFn,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    if settings.species == PetSpecies::None || runtime.habitat != PetHabitatMode::FreeRoam {
        return None;
    }

    let is_dark = cx.theme().is_dark();
    let rem_scale = f32::from(window.rem_size()) / 16.0;
    let pet_w = (ROAM_PET_BASE_W_PX * rem_scale).round();
    let pet_h = (ROAM_PET_BASE_H_PX * rem_scale).round();
    let viewport = window.viewport_size();
    let win_size = (f32::from(viewport.width), f32::from(viewport.height));
    let now = Instant::now();

    let toy_el = build_roam_toy_element(
        settings,
        runtime,
        win_size,
        rem_scale,
        (pet_w, pet_h),
        is_dark,
        now,
        on_toy_click,
    )?;
    let layer = div().absolute().inset_0().child(toy_el);
    Some(deferred(layer).with_priority(2).into_any_element())
}

fn render_pet_roam_overlay_for_controller(
    ctrl: &PetController,
    controller_weak: WeakEntity<PetController>,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    let settings = &ctrl.settings;
    let growth = &ctrl.growth;
    let runtime = &ctrl.runtime;
    if settings.species == PetSpecies::None || runtime.habitat != PetHabitatMode::FreeRoam {
        return None;
    }

    let theme = cx.theme();
    let colors = theme.colors;
    let is_dark = theme.is_dark();
    let rem_scale = f32::from(window.rem_size()) / 16.0;
    let pet_w = (ROAM_PET_BASE_W_PX * rem_scale).round();
    let pet_h = (ROAM_PET_BASE_H_PX * rem_scale).round();

    let win_size = ctrl.effective_window_size(window);
    let (left_px, top_px) = runtime.clamped_pixel_pos(win_size, (pet_w, pet_h));

    let tooltip_text = (!runtime.dragging).then(|| {
        let species_name = settings.species.label();
        let nickname = settings.display_nickname(species_name.as_ref());
        let mood_text = growth.mood.label();
        format_pet_tooltip(nickname, &mood_text, growth, runtime)
    });

    let now = Instant::now();
    let bubble_text = runtime.active_speech_bubble(now).map(str::to_owned);
    let has_bubble_action = runtime.active_bubble_action(now).is_some();
    let bubble_align = bubble_horizontal_align(left_px, win_size.0);

    let sprite = render_pet_canvas(PetSpriteParams {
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
    });

    let toy_element = runtime
        .active_toy
        .is_some()
        .then(|| {
            let c_toy = controller_weak.clone();
            let on_toy_click: PetOverlayActionFn = Rc::new(move |_, cx| {
                c_toy.update(cx, |this, cx| this.rally_toy(cx)).ok();
            });
            build_roam_toy_element(
                settings,
                runtime,
                win_size,
                rem_scale,
                (pet_w, pet_h),
                is_dark,
                now,
                on_toy_click,
            )
        })
        .flatten();

    let c_down = controller_weak.clone();
    let c_scroll = controller_weak.clone();
    let c_menu = controller_weak.clone();
    let c_bubble = controller_weak;

    let pet_hit_box = div()
        .id("pet-roam-hit-box")
        .debug_selector(|| "pet-roam-hit-box".into())
        .absolute()
        .left(px(left_px))
        .top(px(top_px))
        .w(px(pet_w))
        .h(px(pet_h))
        .when_some(tooltip_text, |el, tip| {
            el.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        })
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            let rem_scale = f32::from(window.rem_size()) / 16.0;
            let raw_pos = event.position;
            let click_count = event.click_count;
            c_down
                .update(cx, |this, cx| {
                    let win_size = this.effective_window_size(window);
                    let (mx, my) = this.to_local_cursor(raw_pos);
                    let pet_size = (
                        (ROAM_PET_BASE_W_PX * rem_scale).round().max(1.0),
                        (ROAM_PET_BASE_H_PX * rem_scale).round().max(1.0),
                    );
                    let (left_px, top_px) = this.runtime.clamped_pixel_pos(win_size, pet_size);
                    let rel_x = ((mx - left_px) / pet_size.0).clamp(0.0, 1.0);
                    let rel_y = ((my - top_px) / pet_size.1).clamp(0.0, 1.0);
                    let zone = detect_touch_zone(rel_x, rel_y, this.runtime.facing);
                    this.handle_roam_mouse_down_with_meta((mx, my), click_count, zone, cx);
                })
                .ok();
        })
        .on_scroll(move |event: &ScrollEvent, _, cx| {
            let delta_y = match event.delta {
                ScrollDelta::Lines(delta) => delta.y,
                ScrollDelta::Pixels(delta) => f32::from(delta.y) / 24.0,
            };
            c_scroll
                .update(cx, |this, cx| {
                    this.handle_scroll_tickle(delta_y, cx);
                })
                .ok();
            cx.stop_propagation();
        })
        .context_menu(move |menu, window, cx| {
            build_pet_context_menu(menu, c_menu.clone(), window, cx)
        })
        .occlude(true)
        .child(div().w_full().h_full().child(sprite))
        .when_some(bubble_text, |el, msg| {
            let place_below = top_px < 72.0;
            el.child(
                div()
                    .id("pet-roam-speech-bubble")
                    .absolute()
                    .when(!place_below, |b| b.bottom(px(pet_h + 4.0)))
                    .when(place_below, |b| b.top(px(pet_h + 4.0)))
                    .when(bubble_align == BubbleHorizontalAlign::Left, |b| b.left_0())
                    .when(bubble_align == BubbleHorizontalAlign::Right, |b| {
                        b.right_0()
                    })
                    .when(bubble_align == BubbleHorizontalAlign::Center, |b| {
                        b.left(px(-28.0))
                    })
                    .px_2()
                    .py_0p5()
                    .rounded_md()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.popover)
                    .text_xs()
                    .text_color(colors.popover_foreground)
                    .whitespace_nowrap()
                    .shadow_sm()
                    .when(has_bubble_action, |el| {
                        let c_bubble = c_bubble.clone();
                        el.cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                cx.stop_propagation();
                                c_bubble
                                    .update(cx, |this, cx| {
                                        this.activate_bubble_action(cx);
                                    })
                                    .ok();
                            })
                    })
                    .child(msg),
            )
        });

    if let Some(toy_el) = toy_element {
        let layer = div().absolute().inset_0().child(toy_el).child(pet_hit_box);
        Some(deferred(layer).with_priority(2).into_any_element())
    } else {
        Some(deferred(pet_hit_box).with_priority(2).into_any_element())
    }
}

#[cfg(test)]
mod tests {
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
}

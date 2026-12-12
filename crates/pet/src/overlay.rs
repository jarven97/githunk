use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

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
    PetCompanionLabels, PetFocusStatus, PetGrowthSnapshot, PetHabitatMode, PetInteractionLabels,
    PetLabels, PetRepoAlertState, PetScene, PetSettings, PetSpecies, PetWeatherMode,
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

pub type PetOverlayMouseDownFn = Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;
pub type PetOverlayActionFn = Rc<dyn Fn(&mut Window, &mut App)>;
pub type PetOverlayScrollFn = Rc<dyn Fn(f32, &mut Window, &mut App)>;
pub type PetOverlayWeatherFn = Rc<dyn Fn(PetWeatherMode, &mut Window, &mut App)>;
pub type PetOverlaySceneFn = Rc<dyn Fn(PetScene, &mut Window, &mut App)>;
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
    let raw_origin_x = (pet_main_x + pet_w * 0.5 - win_w * 0.5).round();
    let raw_origin_y = (pet_main_y - desired_local_y).round();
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

fn format_pet_tooltip(
    nickname: &str,
    level: u8,
    mood_text: &str,
    labels: &PetLabels,
    clabels: &PetCompanionLabels,
    growth: &PetGrowthSnapshot,
    runtime: &PetRuntimeState,
) -> String {
    if let Some(busy_msg) = runtime.busy_label.as_deref() {
        return format!("{nickname} · Lv.{level} · {busy_msg}");
    }
    let alert_part = match runtime.workspace.alert_state {
        PetRepoAlertState::Normal => None,
        PetRepoAlertState::Conflict => Some(format!(
            "{}: {}",
            clabels.alert_conflict_prefix, runtime.workspace.conflict_count
        )),
        PetRepoAlertState::Rebasing => Some(clabels.alert_rebasing.to_string()),
        PetRepoAlertState::Bisecting => Some(clabels.alert_bisecting.to_string()),
    };
    let base = if let Some(alert) = alert_part {
        format!(
            "{nickname} · Lv.{level} · {alert} · {mood_text} · {}: {}",
            labels.today_commits_label, growth.today_commits
        )
    } else {
        format!(
            "{nickname} · Lv.{level} · {mood_text} · {}: {}",
            labels.today_commits_label, growth.today_commits
        )
    };
    if runtime.focus.is_active() {
        let prefix = match runtime.focus.status {
            PetFocusStatus::Paused => &clabels.focus_paused_prefix,
            _ => &clabels.focus_running_prefix,
        };
        format!("{base} · {prefix} {}", runtime.focus.formatted_remaining())
    } else {
        base
    }
}

pub struct PetRoamOverlayCallbacks {
    pub on_mouse_down: PetOverlayMouseDownFn,
    pub on_scroll_tickle: PetOverlayScrollFn,
    pub on_feed_treat: PetOverlayActionFn,
    pub on_do_trick: PetOverlayActionFn,
    pub on_toggle_cursor_chase: PetOverlayActionFn,
    pub on_start_focus_25: PetOverlayActionFn,
    pub on_start_focus_50: PetOverlayActionFn,
    pub on_toggle_focus_pause: PetOverlayActionFn,
    pub on_stop_focus: PetOverlayActionFn,
    pub on_dock: PetOverlayActionFn,
    pub on_toggle_wander: PetOverlayActionFn,
    pub on_toggle_quiet_mode: PetOverlayActionFn,
    pub on_set_weather: PetOverlayWeatherFn,
    pub on_trigger_scene: PetOverlaySceneFn,
    pub on_stroll_now: PetOverlayActionFn,
    pub on_throw_toy: PetOverlayActionFn,
    pub on_toy_click: PetOverlayActionFn,
    pub on_open_card: PetOverlayActionFn,
    pub on_open_settings: PetOverlayActionFn,
    pub on_bubble_click: PetOverlayActionFn,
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
        label_feed_treat,
        label_do_trick,
        label_throw_toy,
        label_chase_cursor,
        cursor_chase_active,
        label_menu_focus,
        label_focus_25,
        label_focus_50,
        label_focus_pause,
        label_focus_stop,
        focus_active,
        label_menu_scenes,
        label_menu_weather,
        label_scene_stroll,
        label_scene_beach,
        label_scene_night,
        label_scene_mischief,
        label_weather_auto,
        label_weather_sunny,
        label_weather_rainy,
        label_weather_thunder,
        label_weather_snowy,
        label_dock,
        label_toggle_wander,
        label_quiet_mode,
        label_open_card,
        label_open_settings,
        allow_wander,
        quiet_mode,
        weather_mode,
        active_scene,
    ) = {
        let ctrl = ctrl_entity.read(cx);
        let focus_pause_label = if ctrl.runtime.focus.status == PetFocusStatus::Paused {
            ctrl.companion_labels.action_focus_resume.clone()
        } else {
            ctrl.companion_labels.action_focus_pause.clone()
        };
        (
            ctrl.interaction_labels.action_feed_treat.clone(),
            ctrl.interaction_labels.action_do_trick.clone(),
            ctrl.labels.action_throw_toy.clone(),
            ctrl.interaction_labels.action_chase_cursor.clone(),
            ctrl.runtime.cursor_chase,
            ctrl.companion_labels.menu_focus.clone(),
            ctrl.companion_labels.action_focus_25.clone(),
            ctrl.companion_labels.action_focus_50.clone(),
            focus_pause_label,
            ctrl.companion_labels.action_focus_stop.clone(),
            ctrl.runtime.focus.is_active(),
            ctrl.labels.menu_scenes.clone(),
            ctrl.labels.menu_weather.clone(),
            ctrl.labels.scene_stroll.clone(),
            ctrl.labels.scene_short_beach.clone(),
            ctrl.labels.scene_short_night_sleep.clone(),
            ctrl.labels.scene_short_mischief.clone(),
            ctrl.labels.weather_short_auto.clone(),
            ctrl.labels.weather_short_sunny.clone(),
            ctrl.labels.weather_short_rainy.clone(),
            ctrl.labels.weather_short_thunder.clone(),
            ctrl.labels.weather_short_snowy.clone(),
            ctrl.labels.action_dock.clone(),
            ctrl.labels.action_toggle_wander.clone(),
            ctrl.companion_labels.action_quiet_mode.clone(),
            ctrl.labels.action_open_card.clone(),
            ctrl.labels.action_open_settings.clone(),
            ctrl.settings.allow_wander,
            ctrl.settings.quiet_mode,
            ctrl.settings.weather_mode,
            ctrl.runtime.active_scene,
        )
    };

    let c_feed = controller.clone();
    let c_trick = controller.clone();
    let c_toy = controller.clone();
    let c_chase = controller.clone();
    let c_focus = controller.clone();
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
    was_visible: bool,
    _subscription: Subscription,
}

impl PetRoamOverlayView {
    pub fn new(controller: Entity<PetController>, cx: &mut Context<Self>) -> Self {
        let initial_visible = {
            let c = controller.read(cx);
            c.settings.species.is_visible() && c.runtime.habitat == PetHabitatMode::FreeRoam
        };
        let subscription = cx.observe(&controller, |this, ctrl, cx| {
            let visible = {
                let c = ctrl.read(cx);
                if c.settings.species.is_visible() && c.runtime.habitat == PetHabitatMode::FreeRoam
                {
                    if this.floating_window_active {
                        Self::has_main_window_fx(&c.runtime)
                    } else {
                        true
                    }
                } else {
                    false
                }
            };
            if visible || this.was_visible {
                this.was_visible = visible;
                cx.notify();
            }
        });
        Self {
            controller,
            floating_window_active: false,
            was_visible: initial_visible,
            _subscription: subscription,
        }
    }

    pub fn set_floating_window_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.floating_window_active == active {
            return;
        }
        self.floating_window_active = active;
        let visible = {
            let c = self.controller.read(cx);
            if c.settings.species.is_visible() && c.runtime.habitat == PetHabitatMode::FreeRoam {
                if active {
                    Self::has_main_window_fx(&c.runtime)
                } else {
                    true
                }
            } else {
                false
            }
        };
        if visible || self.was_visible {
            self.was_visible = visible;
            cx.notify();
        }
    }

    pub fn is_floating_window_active(&self) -> bool {
        self.floating_window_active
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

        let controller_weak = self.controller.downgrade();

        let callbacks = PetRoamOverlayCallbacks {
            on_mouse_down: Rc::new({
                let c = controller_weak.clone();
                move |event, window, cx| {
                    let viewport = window.viewport_size();
                    let win_size = (f32::from(viewport.width), f32::from(viewport.height));
                    let rem_scale = f32::from(window.rem_size()) / 16.0;
                    let mx = f32::from(event.position.x);
                    let my = f32::from(event.position.y);
                    let click_count = event.click_count;
                    c.update(cx, |this, cx| {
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
                }
            }),
            on_scroll_tickle: Rc::new({
                let c = controller_weak.clone();
                move |delta_y, _, cx| {
                    c.update(cx, |this, cx| {
                        this.handle_scroll_tickle(delta_y, cx);
                    })
                    .ok();
                }
            }),
            on_feed_treat: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| {
                        this.feed_treat(cx);
                    })
                    .ok();
                }
            }),
            on_do_trick: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| {
                        this.do_trick(cx);
                    })
                    .ok();
                }
            }),
            on_toggle_cursor_chase: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| {
                        this.toggle_cursor_chase(cx);
                    })
                    .ok();
                }
            }),
            on_start_focus_25: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| {
                        this.start_focus_session(25, cx);
                    })
                    .ok();
                }
            }),
            on_start_focus_50: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| {
                        this.start_focus_session(50, cx);
                    })
                    .ok();
                }
            }),
            on_toggle_focus_pause: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| {
                        this.toggle_focus_pause(cx);
                    })
                    .ok();
                }
            }),
            on_stop_focus: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| {
                        this.stop_focus_session(cx);
                    })
                    .ok();
                }
            }),
            on_dock: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| {
                        this.set_habitat(PetHabitatMode::Docked, cx);
                    })
                    .ok();
                }
            }),
            on_toggle_wander: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| {
                        this.toggle_allow_wander(cx);
                    })
                    .ok();
                }
            }),
            on_toggle_quiet_mode: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| {
                        this.toggle_quiet_mode(cx);
                    })
                    .ok();
                }
            }),
            on_set_weather: Rc::new({
                let c = controller_weak.clone();
                move |mode, _, cx| {
                    c.update(cx, |this, cx| {
                        this.set_weather_mode(mode, cx);
                    })
                    .ok();
                }
            }),
            on_trigger_scene: Rc::new({
                let c = controller_weak.clone();
                move |scene, _, cx| {
                    c.update(cx, |this, cx| {
                        this.trigger_scene(scene, cx);
                    })
                    .ok();
                }
            }),
            on_stroll_now: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| {
                        this.trigger_stroll_now(cx);
                    })
                    .ok();
                }
            }),
            on_throw_toy: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| {
                        this.throw_toy(cx);
                    })
                    .ok();
                }
            }),
            on_toy_click: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| {
                        this.rally_toy(cx);
                    })
                    .ok();
                }
            }),
            on_open_card: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| {
                        this.open_growth_card(cx);
                    })
                    .ok();
                }
            }),
            on_open_settings: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| {
                        this.open_settings(cx);
                    })
                    .ok();
                }
            }),
            on_bubble_click: Rc::new({
                let c = controller_weak;
                move |_, cx| {
                    c.update(cx, |this, cx| {
                        this.activate_bubble_action(cx);
                    })
                    .ok();
                }
            }),
        };

        render_pet_roam_overlay_with_toy(
            &ctrl.settings,
            &ctrl.growth,
            &ctrl.runtime,
            &ctrl.labels,
            &ctrl.interaction_labels,
            &ctrl.companion_labels,
            None,
            callbacks,
            window,
            cx,
        )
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
    _subscription: Subscription,
}

impl PetFloatingWindowView {
    pub fn new(
        controller: Entity<PetController>,
        on_context_menu: PetFloatingContextMenuFn,
        to_main_pos: PetFloatingToMainPosFn,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_geom = {
            let c = controller.read(cx);
            compute_pet_floating_geometry(&c.runtime, c.window_size_px, c.rem_scale)
        };
        let subscription = cx.observe(&controller, |_, _, cx| {
            cx.notify();
        });
        Self {
            controller,
            on_context_menu,
            to_main_pos,
            last_geom: Rc::new(Cell::new(initial_geom)),
            _subscription: subscription,
        }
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

        let species_name = ctrl.labels.species_name(ctrl.settings.species);
        let nickname = ctrl
            .settings
            .display_nickname(species_name.as_ref())
            .to_string();
        let mood_text = ctrl.labels.mood_name(ctrl.growth.mood);
        let tooltip_text = format_pet_tooltip(
            &nickname,
            ctrl.growth.level,
            &mood_text,
            &ctrl.labels,
            &ctrl.companion_labels,
            &ctrl.growth,
            &ctrl.runtime,
        );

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
        let show_tooltip = Self::should_show_tooltip(ctrl);

        let pet_hit_box = div()
            .id("pet-floating-hit-box")
            .debug_selector(|| "pet-roam-hit-box".into())
            .absolute()
            .left(px(geom.pet_local_x))
            .top(px(geom.pet_local_y))
            .w(px(geom.pet_w))
            .h(px(geom.pet_h))
            .when(show_tooltip, |el| {
                el.tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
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

#[allow(clippy::too_many_arguments)]
pub fn render_pet_roam_overlay(
    settings: &PetSettings,
    growth: &PetGrowthSnapshot,
    runtime: &PetRuntimeState,
    labels: &PetLabels,
    ilabels: &PetInteractionLabels,
    callbacks: PetRoamOverlayCallbacks,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    let clabels = PetCompanionLabels::default();
    render_pet_roam_overlay_with_toy(
        settings, growth, runtime, labels, ilabels, &clabels, None, callbacks, window, cx,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_pet_roam_overlay_with_toy(
    settings: &PetSettings,
    growth: &PetGrowthSnapshot,
    runtime: &PetRuntimeState,
    labels: &PetLabels,
    ilabels: &PetInteractionLabels,
    clabels: &PetCompanionLabels,
    toy_rel_offset: Option<(f32, f32)>,
    callbacks: PetRoamOverlayCallbacks,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    if settings.species == PetSpecies::None || runtime.habitat != PetHabitatMode::FreeRoam {
        return None;
    }

    let theme = cx.theme();
    let colors = theme.colors;
    let is_dark = theme.is_dark();
    let rem_scale = f32::from(window.rem_size()) / 16.0;
    let pet_w = (ROAM_PET_BASE_W_PX * rem_scale).round();
    let pet_h = (ROAM_PET_BASE_H_PX * rem_scale).round();

    let viewport = window.viewport_size();
    let win_size = (f32::from(viewport.width), f32::from(viewport.height));
    let (left_px, top_px) = runtime.clamped_pixel_pos(win_size, (pet_w, pet_h));

    let species_name = labels.species_name(settings.species);
    let nickname = settings.display_nickname(species_name.as_ref()).to_string();
    let mood_text = labels.mood_name(growth.mood);
    let tooltip_text = format_pet_tooltip(
        &nickname,
        growth.level,
        &mood_text,
        labels,
        clabels,
        growth,
        runtime,
    );

    let now = Instant::now();
    let bubble_text = runtime.active_speech_bubble(now).map(str::to_owned);
    let has_bubble_action = runtime.active_bubble_action(now).is_some();
    let bubble_align = bubble_horizontal_align(left_px, win_size.0);

    let on_mouse_down = callbacks.on_mouse_down;
    let on_scroll_tickle = callbacks.on_scroll_tickle;
    let on_feed_treat = callbacks.on_feed_treat;
    let on_do_trick = callbacks.on_do_trick;
    let on_toggle_cursor_chase = callbacks.on_toggle_cursor_chase;
    let on_start_focus_25 = callbacks.on_start_focus_25;
    let on_start_focus_50 = callbacks.on_start_focus_50;
    let on_toggle_focus_pause = callbacks.on_toggle_focus_pause;
    let on_stop_focus = callbacks.on_stop_focus;
    let on_dock = callbacks.on_dock;
    let on_toggle_wander = callbacks.on_toggle_wander;
    let on_toggle_quiet_mode = callbacks.on_toggle_quiet_mode;
    let on_set_weather = callbacks.on_set_weather;
    let on_trigger_scene = callbacks.on_trigger_scene;
    let on_stroll_now = callbacks.on_stroll_now;
    let on_throw_toy = callbacks.on_throw_toy;
    let on_toy_click = callbacks.on_toy_click;
    let on_open_card = callbacks.on_open_card;
    let on_open_settings = callbacks.on_open_settings;
    let on_bubble_click = callbacks.on_bubble_click;

    let label_feed_treat = ilabels.action_feed_treat.clone();
    let label_do_trick = ilabels.action_do_trick.clone();
    let label_chase_cursor = ilabels.action_chase_cursor.clone();
    let cursor_chase_active = runtime.cursor_chase;
    let label_menu_focus = clabels.menu_focus.clone();
    let label_focus_25 = clabels.action_focus_25.clone();
    let label_focus_50 = clabels.action_focus_50.clone();
    let label_focus_pause = if runtime.focus.status == PetFocusStatus::Paused {
        clabels.action_focus_resume.clone()
    } else {
        clabels.action_focus_pause.clone()
    };
    let label_focus_stop = clabels.action_focus_stop.clone();
    let focus_active = runtime.focus.is_active();
    let label_dock = labels.action_dock.clone();
    let label_toggle_wander = labels.action_toggle_wander.clone();
    let label_quiet_mode = clabels.action_quiet_mode.clone();
    let quiet_mode = settings.quiet_mode;
    let label_open_card = labels.action_open_card.clone();
    let label_open_settings = labels.action_open_settings.clone();
    let label_throw_toy = labels.action_throw_toy.clone();
    let label_menu_scenes = labels.menu_scenes.clone();
    let label_menu_weather = labels.menu_weather.clone();
    let label_weather_auto = labels.weather_short_auto.clone();
    let label_weather_sunny = labels.weather_short_sunny.clone();
    let label_weather_rainy = labels.weather_short_rainy.clone();
    let label_weather_thunder = labels.weather_short_thunder.clone();
    let label_weather_snowy = labels.weather_short_snowy.clone();
    let label_scene_beach = labels.scene_short_beach.clone();
    let label_scene_night = labels.scene_short_night_sleep.clone();
    let label_scene_mischief = labels.scene_short_mischief.clone();
    let label_scene_stroll = labels.scene_stroll.clone();
    let allow_wander = settings.allow_wander;
    let weather_mode = settings.weather_mode;
    let active_scene = runtime.active_scene;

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
        lightning_flash: runtime.is_lightning_flashing(now),
        thunder_cowering: runtime.is_thunder_cowering(now),
        show_weather_fx: !settings.quiet_mode && !settings.reduced_motion,
        is_dark_theme: is_dark,
        physics: runtime.physics.clone(),
        elapsed_secs: runtime.elapsed_secs,
        frame_tick: runtime.anim_tick,
        opacity: 1.0,
        toy: None,
        toy_rel_offset,
        treat_progress: runtime.active_treat.map(|t| t.progress),
        trick_progress: runtime.trick_progress,
        alert_state: runtime.workspace.alert_state,
        show_lgtm_stamp: runtime.show_lgtm_stamp(now),
        show_rainbow: runtime.is_rainbow_active(now)
            && !settings.quiet_mode
            && !settings.reduced_motion,
        reduced_motion: settings.reduced_motion,
    });

    let toy_element = build_roam_toy_element(
        settings,
        runtime,
        win_size,
        rem_scale,
        (pet_w, pet_h),
        is_dark,
        now,
        on_toy_click,
    );

    let pet_hit_box = div()
        .id("pet-roam-hit-box")
        .debug_selector(|| "pet-roam-hit-box".into())
        .absolute()
        .left(px(left_px))
        .top(px(top_px))
        .w(px(pet_w))
        .h(px(pet_h))
        .when(!runtime.dragging, |el| {
            el.tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
        })
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            on_mouse_down(event, window, cx);
        })
        .on_scroll(move |event: &ScrollEvent, window, cx| {
            let delta_y = match event.delta {
                ScrollDelta::Lines(delta) => delta.y,
                ScrollDelta::Pixels(delta) => f32::from(delta.y) / 24.0,
            };
            on_scroll_tickle(delta_y, window, cx);
            cx.stop_propagation();
        })
        .context_menu(move |menu, window, cx| {
            let on_feed_treat = on_feed_treat.clone();
            let on_do_trick = on_do_trick.clone();
            let on_toggle_cursor_chase = on_toggle_cursor_chase.clone();
            let on_start_focus_25 = on_start_focus_25.clone();
            let on_start_focus_50 = on_start_focus_50.clone();
            let on_toggle_focus_pause = on_toggle_focus_pause.clone();
            let on_stop_focus = on_stop_focus.clone();
            let on_dock = on_dock.clone();
            let on_toggle_wander = on_toggle_wander.clone();
            let on_toggle_quiet_mode = on_toggle_quiet_mode.clone();
            let on_set_weather = on_set_weather.clone();
            let on_trigger_scene = on_trigger_scene.clone();
            let on_stroll_now = on_stroll_now.clone();
            let on_throw_toy = on_throw_toy.clone();
            let on_open_card = on_open_card.clone();
            let on_open_settings = on_open_settings.clone();

            let l_f25 = label_focus_25.clone();
            let l_f50 = label_focus_50.clone();
            let l_fpause = label_focus_pause.clone();
            let l_fstop = label_focus_stop.clone();

            let l_stroll = label_scene_stroll.clone();
            let l_beach = label_scene_beach.clone();
            let l_night = label_scene_night.clone();
            let l_mischief = label_scene_mischief.clone();

            let l_w_auto = label_weather_auto.clone();
            let l_w_sun = label_weather_sunny.clone();
            let l_w_rain = label_weather_rainy.clone();
            let l_w_thunder = label_weather_thunder.clone();
            let l_w_snow = label_weather_snowy.clone();

            menu.item(PopupMenuItem::new(label_feed_treat.clone()).on_click(
                move |_, window, cx| {
                    on_feed_treat(window, cx);
                },
            ))
            .item(
                PopupMenuItem::new(label_do_trick.clone()).on_click(move |_, window, cx| {
                    on_do_trick(window, cx);
                }),
            )
            .item(
                PopupMenuItem::new(label_throw_toy.clone()).on_click(move |_, window, cx| {
                    on_throw_toy(window, cx);
                }),
            )
            .item(
                PopupMenuItem::new(label_chase_cursor.clone())
                    .checked(cursor_chase_active)
                    .on_click(move |_, window, cx| {
                        on_toggle_cursor_chase(window, cx);
                    }),
            )
            .submenu(label_menu_focus.clone(), window, cx, move |sub, _, _| {
                let f25 = on_start_focus_25.clone();
                let f50 = on_start_focus_50.clone();
                let fpause = on_toggle_focus_pause.clone();
                let fstop = on_stop_focus.clone();
                let sub = sub
                    .item(
                        PopupMenuItem::new(l_f25.clone()).on_click(move |_, window, cx| {
                            f25(window, cx);
                        }),
                    )
                    .item(
                        PopupMenuItem::new(l_f50.clone()).on_click(move |_, window, cx| {
                            f50(window, cx);
                        }),
                    );
                if focus_active {
                    sub.separator()
                        .item(PopupMenuItem::new(l_fpause.clone()).on_click(
                            move |_, window, cx| {
                                fpause(window, cx);
                            },
                        ))
                        .item(
                            PopupMenuItem::new(l_fstop.clone()).on_click(move |_, window, cx| {
                                fstop(window, cx);
                            }),
                        )
                } else {
                    sub
                }
            })
            .separator()
            .submenu(label_menu_scenes.clone(), window, cx, move |sub, _, _| {
                let on_stroll_now = on_stroll_now.clone();
                let s_beach = on_trigger_scene.clone();
                let s_night = on_trigger_scene.clone();
                let s_mischief = on_trigger_scene.clone();
                sub.item(
                    PopupMenuItem::new(l_stroll.clone()).on_click(move |_, window, cx| {
                        on_stroll_now(window, cx);
                    }),
                )
                .separator()
                .item(
                    PopupMenuItem::new(l_beach.clone())
                        .checked(active_scene == PetScene::BeachSunbathe)
                        .on_click(move |_, window, cx| {
                            s_beach(PetScene::BeachSunbathe, window, cx);
                        }),
                )
                .item(
                    PopupMenuItem::new(l_night.clone())
                        .checked(active_scene == PetScene::NightSleep)
                        .on_click(move |_, window, cx| {
                            s_night(PetScene::NightSleep, window, cx);
                        }),
                )
                .item(
                    PopupMenuItem::new(l_mischief.clone())
                        .checked(active_scene == PetScene::Mischief)
                        .on_click(move |_, window, cx| {
                            s_mischief(PetScene::Mischief, window, cx);
                        }),
                )
            })
            .submenu(label_menu_weather.clone(), window, cx, move |sub, _, _| {
                let w_auto = on_set_weather.clone();
                let w_sun = on_set_weather.clone();
                let w_rain = on_set_weather.clone();
                let w_thunder = on_set_weather.clone();
                let w_snow = on_set_weather.clone();
                sub.item(
                    PopupMenuItem::new(l_w_auto.clone())
                        .checked(weather_mode == PetWeatherMode::Auto)
                        .on_click(move |_, window, cx| {
                            w_auto(PetWeatherMode::Auto, window, cx);
                        }),
                )
                .item(
                    PopupMenuItem::new(l_w_sun.clone())
                        .checked(weather_mode == PetWeatherMode::Sunny)
                        .on_click(move |_, window, cx| {
                            w_sun(PetWeatherMode::Sunny, window, cx);
                        }),
                )
                .item(
                    PopupMenuItem::new(l_w_rain.clone())
                        .checked(weather_mode == PetWeatherMode::Rainy)
                        .on_click(move |_, window, cx| {
                            w_rain(PetWeatherMode::Rainy, window, cx);
                        }),
                )
                .item(
                    PopupMenuItem::new(l_w_thunder.clone())
                        .checked(weather_mode == PetWeatherMode::Thunder)
                        .on_click(move |_, window, cx| {
                            w_thunder(PetWeatherMode::Thunder, window, cx);
                        }),
                )
                .item(
                    PopupMenuItem::new(l_w_snow.clone())
                        .checked(weather_mode == PetWeatherMode::Snowy)
                        .on_click(move |_, window, cx| {
                            w_snow(PetWeatherMode::Snowy, window, cx);
                        }),
                )
            })
            .separator()
            .item(
                PopupMenuItem::new(label_dock.clone()).on_click(move |_, window, cx| {
                    on_dock(window, cx);
                }),
            )
            .item(
                PopupMenuItem::new(label_toggle_wander.clone())
                    .checked(allow_wander)
                    .on_click(move |_, window, cx| {
                        on_toggle_wander(window, cx);
                    }),
            )
            .item(
                PopupMenuItem::new(label_quiet_mode.clone())
                    .checked(quiet_mode)
                    .on_click(move |_, window, cx| {
                        on_toggle_quiet_mode(window, cx);
                    }),
            )
            .separator()
            .item(
                PopupMenuItem::new(label_open_card.clone()).on_click(move |_, window, cx| {
                    on_open_card(window, cx);
                }),
            )
            .item(
                PopupMenuItem::new(label_open_settings.clone()).on_click(move |_, window, cx| {
                    on_open_settings(window, cx);
                }),
            )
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
                        let on_bubble_click = on_bubble_click.clone();
                        el.cursor_pointer().on_mouse_down(
                            MouseButton::Left,
                            move |_, window, cx| {
                                cx.stop_propagation();
                                on_bubble_click(window, cx);
                            },
                        )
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

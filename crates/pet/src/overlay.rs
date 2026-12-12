use std::rc::Rc;
use std::time::Instant;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, MouseButton, MouseDownEvent, ScrollDelta, ScrollEvent,
    Subscription, Window, canvas, deferred, div, px,
};

use crate::controller::PetController;
use crate::model::{
    PetGrowthSnapshot, PetHabitatMode, PetInteractionLabels, PetLabels, PetScene, PetSettings,
    PetSpecies, PetWeatherMode,
};
use crate::painter::fx::{paint_laser_dot, paint_standalone_toy};
use crate::runtime::{
    BubbleHorizontalAlign, PetRuntimeState, ROAM_PET_BASE_H_PX, ROAM_PET_BASE_W_PX,
    bubble_horizontal_align, detect_touch_zone,
};
use crate::sprites::{PetSpriteParams, render_pet_canvas};

pub type PetOverlayMouseDownFn = Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;
pub type PetOverlayActionFn = Rc<dyn Fn(&mut Window, &mut App)>;
pub type PetOverlayScrollFn = Rc<dyn Fn(f32, &mut Window, &mut App)>;
pub type PetOverlayWeatherFn = Rc<dyn Fn(PetWeatherMode, &mut Window, &mut App)>;
pub type PetOverlaySceneFn = Rc<dyn Fn(PetScene, &mut Window, &mut App)>;

pub struct PetRoamOverlayCallbacks {
    pub on_mouse_down: PetOverlayMouseDownFn,
    pub on_scroll_tickle: PetOverlayScrollFn,
    pub on_feed_treat: PetOverlayActionFn,
    pub on_do_trick: PetOverlayActionFn,
    pub on_toggle_cursor_chase: PetOverlayActionFn,
    pub on_dock: PetOverlayActionFn,
    pub on_toggle_wander: PetOverlayActionFn,
    pub on_set_weather: PetOverlayWeatherFn,
    pub on_trigger_scene: PetOverlaySceneFn,
    pub on_stroll_now: PetOverlayActionFn,
    pub on_throw_toy: PetOverlayActionFn,
    pub on_open_card: PetOverlayActionFn,
    pub on_open_settings: PetOverlayActionFn,
}

/// Independent roaming overlay view observing `PetController`, keeping 60fps
/// animation isolated from the main application shell.
pub struct PetRoamOverlayView {
    controller: Entity<PetController>,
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
                c.settings.species.is_visible() && c.runtime.habitat == PetHabitatMode::FreeRoam
            };
            if visible || this.was_visible {
                this.was_visible = visible;
                cx.notify();
            }
        });
        Self {
            controller,
            was_visible: initial_visible,
            _subscription: subscription,
        }
    }
}

impl Render for PetRoamOverlayView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ctrl = self.controller.read(cx);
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
                let c = controller_weak;
                move |_, cx| {
                    c.update(cx, |this, cx| {
                        this.open_settings(cx);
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
            None,
            callbacks,
            window,
            cx,
        )
        .unwrap_or_else(|| div().hidden().into_any_element())
    }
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
    render_pet_roam_overlay_with_toy(
        settings, growth, runtime, labels, ilabels, None, callbacks, window, cx,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_pet_roam_overlay_with_toy(
    settings: &PetSettings,
    growth: &PetGrowthSnapshot,
    runtime: &PetRuntimeState,
    labels: &PetLabels,
    ilabels: &PetInteractionLabels,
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
    let tooltip_text = if let Some(busy_msg) = runtime.busy_label.as_deref() {
        format!("{nickname} · Lv.{} · {busy_msg}", growth.level)
    } else {
        format!(
            "{nickname} · Lv.{} · {mood_text} · {}: {}",
            growth.level, labels.today_commits_label, growth.today_commits
        )
    };

    let now = Instant::now();
    let bubble_text = runtime.active_speech_bubble(now).map(str::to_owned);
    let bubble_align = bubble_horizontal_align(left_px, win_size.0);

    let on_mouse_down = callbacks.on_mouse_down;
    let on_scroll_tickle = callbacks.on_scroll_tickle;
    let on_feed_treat = callbacks.on_feed_treat;
    let on_do_trick = callbacks.on_do_trick;
    let on_toggle_cursor_chase = callbacks.on_toggle_cursor_chase;
    let on_dock = callbacks.on_dock;
    let on_toggle_wander = callbacks.on_toggle_wander;
    let on_set_weather = callbacks.on_set_weather;
    let on_trigger_scene = callbacks.on_trigger_scene;
    let on_stroll_now = callbacks.on_stroll_now;
    let on_throw_toy = callbacks.on_throw_toy;
    let on_open_card = callbacks.on_open_card;
    let on_open_settings = callbacks.on_open_settings;

    let label_feed_treat = ilabels.action_feed_treat.clone();
    let label_do_trick = ilabels.action_do_trick.clone();
    let label_chase_cursor = ilabels.action_chase_cursor.clone();
    let cursor_chase_active = runtime.cursor_chase;
    let label_dock = labels.action_dock.clone();
    let label_toggle_wander = labels.action_toggle_wander.clone();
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
        show_weather_fx: true,
        is_dark_theme: is_dark,
        physics: runtime.physics.clone(),
        elapsed_secs: runtime.elapsed_secs,
        frame_tick: runtime.anim_tick,
        opacity: 1.0,
        toy: None,
        toy_rel_offset,
        treat_progress: runtime.active_treat.map(|t| t.progress),
        trick_progress: runtime.trick_progress,
    });

    let toy_element = runtime
        .active_toy
        .filter(|toy| now < toy.expires_at)
        .map(|toy| {
            let (min_x, max_x, min_y, max_y) =
                PetRuntimeState::safe_area_px(win_size, (pet_w, pet_h));
            let span_x = (max_x - min_x).max(1.0);
            let span_y = (max_y - min_y).max(1.0);
            let interp_x =
                toy.origin_norm.0 + (toy.pos_norm.0 - toy.origin_norm.0) * toy.arc_progress;
            let interp_y =
                toy.origin_norm.1 + (toy.pos_norm.1 - toy.origin_norm.1) * toy.arc_progress;
            let arc_lift = if toy.arc_progress < 1.0 {
                -(toy.arc_progress * std::f32::consts::PI).sin() * 44.0 * rem_scale
            } else {
                0.0
            };
            let toy_size = (22.0 * rem_scale).round();
            let toy_left = min_x + interp_x * span_x + pet_w * 0.5 - toy_size * 0.5;
            let toy_top = min_y + interp_y * span_y + pet_h * 0.72 - toy_size * 0.5 + arc_lift;
            let species = settings.species;
            div()
                .id("pet-roam-toy")
                .absolute()
                .left(px(toy_left))
                .top(px(toy_top))
                .w(px(toy_size))
                .h(px(toy_size))
                .child(
                    canvas(
                        move |_, _, _| {},
                        move |bounds, _, window, _| {
                            paint_standalone_toy(species, toy.spin, is_dark, bounds, window);
                        },
                    )
                    .size_full(),
                )
        });

    let pet_hit_box = div()
        .id("pet-roam-hit-box")
        .debug_selector(|| "pet-roam-hit-box".into())
        .absolute()
        .left(px(left_px))
        .top(px(top_px))
        .w(px(pet_w))
        .h(px(pet_h))
        .when(runtime.dragging, |el| el.cursor_grabbing())
        .when(!runtime.dragging, |el| el.cursor_grab())
        .tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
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
            let on_dock = on_dock.clone();
            let on_toggle_wander = on_toggle_wander.clone();
            let on_set_weather = on_set_weather.clone();
            let on_trigger_scene = on_trigger_scene.clone();
            let on_stroll_now = on_stroll_now.clone();
            let on_throw_toy = on_throw_toy.clone();
            let on_open_card = on_open_card.clone();
            let on_open_settings = on_open_settings.clone();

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
                    .child(msg),
            )
        });

    let laser_element = if runtime.cursor_chase
        && let Some((lx, ly)) = runtime.laser_dot_px
    {
        let dot_size = (14.0 * rem_scale).round();
        let elapsed = runtime.elapsed_secs;
        Some(
            div()
                .absolute()
                .left(px(lx - dot_size * 0.5))
                .top(px(ly - dot_size * 0.5))
                .w(px(dot_size))
                .h(px(dot_size))
                .child(
                    canvas(
                        move |_, _, _| {},
                        move |bounds, _, window, _| {
                            paint_laser_dot(bounds, elapsed, window);
                        },
                    )
                    .size_full(),
                ),
        )
    } else {
        None
    };

    if toy_element.is_some() || laser_element.is_some() {
        let mut layer = div().absolute().inset_0();
        if let Some(toy_el) = toy_element {
            layer = layer.child(toy_el);
        }
        if let Some(laser_el) = laser_element {
            layer = layer.child(laser_el);
        }
        layer = layer.child(pet_hit_box);
        Some(deferred(layer).with_priority(2).into_any_element())
    } else {
        Some(deferred(pet_hit_box).with_priority(2).into_any_element())
    }
}

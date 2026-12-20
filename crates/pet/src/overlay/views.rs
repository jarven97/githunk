use crate::controller::PetController;
use crate::model::{PetHabitatMode, PetSettings, PetSpecies};
use crate::painter::fx::paint_standalone_toy;
use crate::runtime::{
    BubbleHorizontalAlign, PetRuntimeState, ROAM_PET_BASE_H_PX, ROAM_PET_BASE_W_PX,
    bubble_horizontal_align, detect_touch_zone,
};
use crate::sprites::{PetSpriteParams, render_pet_canvas};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, DispatchPhase, Entity, MouseButton, MouseDownEvent, MouseExitEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent, Subscription,
    WeakEntity, Window, canvas, deferred, div, point, px,
};
use std::cell::Cell;
use std::rc::Rc;
use web_time::Instant;

use super::*;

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

pub(super) fn resolve_floating_main_pos(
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
pub(super) fn build_roam_toy_element(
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

pub(super) fn render_pet_main_window_fx_only(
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

pub(super) fn render_pet_roam_overlay_for_controller(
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

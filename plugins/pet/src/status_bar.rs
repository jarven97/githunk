use web_time::Instant;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, MouseButton, ScrollDelta, ScrollEvent, Subscription,
    WeakEntity, Window, div, px, relative,
};

use crate::controller::PetController;
use crate::model::{PetFocusStatus, PetHabitatMode, PetRoutineActivity, PetSpecies};
use crate::overlay::format_pet_tooltip;
use crate::sprites::{PetSpriteParams, render_minimal_busy_indicator, render_pet_canvas};

/// Builds the StatusBar pet context menu lazily when the user right-clicks.
pub fn build_status_bar_pet_context_menu(
    menu: PopupMenu,
    controller: WeakEntity<PetController>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(ctrl_entity) = controller.upgrade() else {
        return menu;
    };
    let (focus_active, focus_paused, quiet_mode, active_routine) = {
        let ctrl = ctrl_entity.read(cx);
        (
            ctrl.runtime.focus.is_active(),
            ctrl.runtime.focus.status == PetFocusStatus::Paused,
            ctrl.settings.quiet_mode,
            ctrl.runtime.active_routine,
        )
    };
    let label_feed_treat = crate::tr("pet.action.feed_treat");
    let label_do_trick = crate::tr("pet.action.do_trick");
    let label_random_outfit = crate::tr("pet.action.random_outfit");
    let label_perimeter_lap = crate::tr("pet.action.perimeter_lap");
    let label_throw_toy = crate::tr("pet.action.throw_toy");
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
    let label_undock = crate::tr("pet.action.undock");
    let label_quiet_mode = crate::tr("pet.action.quiet_mode");
    let label_open_card = crate::tr("pet.action.open_card");
    let label_open_settings = crate::tr("pet.action.open_settings");
    let label_hide = crate::tr("pet.action.hide");

    let c_feed = controller.clone();
    let c_trick = controller.clone();
    let c_outfit = controller.clone();
    let c_lap = controller.clone();
    let c_toy = controller.clone();
    let c_focus = controller.clone();
    let c_routine = controller.clone();
    let c_undock = controller.clone();
    let c_quiet = controller.clone();
    let c_card = controller.clone();
    let c_settings = controller.clone();
    let c_hide = controller;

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
    .separator()
    .item(PopupMenuItem::new(label_undock).on_click(move |_, _, cx| {
        c_undock
            .update(cx, |this, cx| {
                this.set_habitat(PetHabitatMode::FreeRoam, cx)
            })
            .ok();
    }))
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
    .separator()
    .item(PopupMenuItem::new(label_hide).on_click(move |_, _, cx| {
        c_hide.update(cx, |this, cx| this.hide_pet(cx)).ok();
    }))
}

/// Independent StatusBar pet view observing `PetController`, so high-frequency pet
/// animations only re-render this small slot rather than the full main window.
pub struct PetStatusBarView {
    controller: Entity<PetController>,
    was_visible: bool,
    _subscription: Subscription,
}

impl PetStatusBarView {
    pub fn new(controller: Entity<PetController>, cx: &mut Context<Self>) -> Self {
        let slot_visible = |c: &PetController| {
            c.is_window_visible()
                && if c.settings.species == PetSpecies::None {
                    c.runtime.is_busy
                } else {
                    c.runtime.habitat == PetHabitatMode::Docked || c.runtime.dragging
                }
        };
        let initial_visible = slot_visible(controller.read(cx));
        let subscription = cx.observe(&controller, move |this, ctrl, cx| {
            let visible = slot_visible(ctrl.read(cx));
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

impl Render for PetStatusBarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Reading the controller during a draw makes every controller tick redraw the
        // main window, so a hidden slot must not touch it.
        if !self.was_visible {
            return div().hidden().into_any_element();
        }
        let ctrl = self.controller.read(cx);
        let controller_weak = self.controller.downgrade();
        let on_hover_ctrl = controller_weak.clone();

        render_status_bar_pet_slot_for_controller(ctrl, controller_weak, window, cx)
            .map(|slot| {
                div()
                    .id("status-bar-pet-hover-wrap")
                    .on_hover(move |hovered, _, cx| {
                        on_hover_ctrl
                            .update(cx, |this, cx| {
                                this.handle_hover_change(*hovered, cx);
                            })
                            .ok();
                    })
                    .child(slot)
                    .into_any_element()
            })
            .unwrap_or_else(|| div().hidden().into_any_element())
    }
}

fn render_status_bar_pet_slot_for_controller(
    ctrl: &PetController,
    controller_weak: WeakEntity<PetController>,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    let settings = &ctrl.settings;
    let growth = &ctrl.growth;
    let runtime = &ctrl.runtime;

    let theme = cx.theme();
    let colors = theme.colors;
    let is_dark = theme.is_dark();
    let rem_scale = f32::from(window.rem_size()) / 16.0;

    if settings.species == PetSpecies::None {
        if !runtime.is_busy {
            return None;
        }
        let tip = runtime
            .busy_label
            .clone()
            .unwrap_or_else(|| rust_i18n::t!("pet.busy_fallback_tooltip").to_string());
        let indicator_px = px((14.0 * rem_scale).round());
        return Some(
            div()
                .id("status-bar-pet-busy-fallback")
                .debug_selector(|| "status-bar-pet-busy-fallback".into())
                .w(indicator_px)
                .h(indicator_px)
                .flex()
                .items_center()
                .justify_center()
                .hoverable_tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .child(
                    div()
                        .w(px((12.0 * rem_scale).round()))
                        .h(px((12.0 * rem_scale).round()))
                        .child(render_minimal_busy_indicator(
                            runtime.anim_tick,
                            colors.muted_foreground,
                        )),
                )
                .into_any_element(),
        );
    }

    if runtime.habitat == PetHabitatMode::FreeRoam {
        if !runtime.dragging {
            return None;
        }
        let highlight = runtime.hovering_dock_zone;
        let hint_text = crate::tr("pet.dock_hint");
        return Some(
            div()
                .id("status-bar-pet-dock-target")
                .debug_selector(|| "status-bar-pet-dock-target".into())
                .h(px((20.0 * rem_scale).round()))
                .px_2()
                .rounded_sm()
                .border_1()
                .border_dashed()
                .border_color(if highlight {
                    colors.primary
                } else {
                    colors.border
                })
                .bg(if highlight {
                    colors.primary.opacity(0.14)
                } else {
                    colors.secondary.opacity(0.35)
                })
                .flex()
                .items_center()
                .gap_1()
                .text_xs()
                .text_color(if highlight {
                    colors.primary
                } else {
                    colors.muted_foreground
                })
                .child(hint_text)
                .into_any_element(),
        );
    }

    let species_name = settings.species.label();
    let nickname = settings.display_nickname(species_name.as_ref());
    let mood_text = growth.mood.label();
    let tooltip_text = format_pet_tooltip(nickname, &mood_text, growth, runtime);

    let now = Instant::now();
    let bubble_text = runtime.active_speech_bubble(now).map(str::to_owned);

    let wide_track = settings.allow_wander || runtime.is_busy || runtime.dock_target_norm.is_some();
    let slot_w_px = if wide_track {
        (92.0 * rem_scale).round()
    } else {
        (28.0 * rem_scale).round()
    };
    let sprite_w_px = (24.0 * rem_scale).round();
    let travel_px = (slot_w_px - sprite_w_px - 4.0 * rem_scale).max(0.0);
    let offset_px = if wide_track {
        (2.0 * rem_scale + travel_px * runtime.dock_offset_norm.clamp(0.0, 1.0)).round()
    } else {
        0.0
    };
    let slot_w = px(slot_w_px);
    let slot_h = px((22.0 * rem_scale).round());
    let sprite_w = px(sprite_w_px);
    let sprite_h = px((22.0 * rem_scale).round());

    let c_down = controller_weak.clone();
    let c_scroll = controller_weak.clone();
    let c_menu = controller_weak.clone();
    let c_bubble = controller_weak;

    let sprite = render_pet_canvas(PetSpriteParams {
        species: settings.species,
        stage: growth.stage,
        mood: growth.mood,
        motion: runtime.motion,
        micro_action: runtime.micro_action,
        facing: runtime.facing,
        accessory: settings.accessory,
        routine: runtime.active_routine,
        is_dark_theme: is_dark,
        physics: runtime.physics.clone(),
        elapsed_secs: runtime.elapsed_secs,
        frame_tick: runtime.anim_tick,
        treat_progress: runtime.active_treat.map(|t| t.progress),
        trick_progress: runtime.trick_progress,
        alert_state: runtime.workspace.alert_state,
        show_lgtm_stamp: runtime.show_lgtm_stamp(now),
        ..PetSpriteParams::default()
    });

    Some(
        div()
            .id("status-bar-pet-slot")
            .debug_selector(|| "status-bar-pet-slot".into())
            .relative()
            .w(slot_w)
            .h(slot_h)
            .rounded_sm()
            .hover(|s| s.bg(colors.secondary.opacity(0.5)))
            .flex()
            .items_center()
            .when(!wide_track, |el| el.justify_center())
            .when(wide_track, |el| el.justify_start())
            .hoverable_tooltip(move |window, cx| {
                Tooltip::new(tooltip_text.clone()).build(window, cx)
            })
            .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                let raw_pos = event.position;
                let click_count = event.click_count;
                c_down
                    .update(cx, |this, cx| {
                        let pos = this.to_local_cursor(raw_pos);
                        this.handle_docked_mouse_down_with_clicks(pos, click_count, cx);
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
                build_status_bar_pet_context_menu(menu, c_menu.clone(), window, cx)
            })
            .occlude(true)
            .child(
                div()
                    .ml(px(offset_px))
                    .w(sprite_w)
                    .h(sprite_h)
                    .child(sprite),
            )
            .when(runtime.focus.is_active(), |el| {
                let bar_col = if runtime.focus.status == PetFocusStatus::Paused {
                    colors.muted_foreground
                } else {
                    colors.primary
                };
                el.child(
                    div()
                        .id("status-bar-pet-focus-progress")
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(px(2.0))
                        .bg(colors.border.opacity(0.6))
                        .child(
                            div()
                                .h_full()
                                .w(relative(runtime.focus.progress_ratio()))
                                .bg(bar_col),
                        ),
                )
            })
            .when_some(bubble_text, |el, msg| {
                let has_bubble_action = runtime.active_bubble_action(now).is_some();
                el.child(
                    div()
                        .id("status-bar-pet-bubble")
                        .absolute()
                        .bottom(px((24.0 * rem_scale).round()))
                        .right_0()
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
            })
            .into_any_element(),
    )
}

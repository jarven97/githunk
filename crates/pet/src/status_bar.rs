use std::rc::Rc;
use std::time::Instant;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, MouseButton, MouseDownEvent, ScrollDelta, ScrollEvent,
    Subscription, Window, div, px, relative,
};

use crate::controller::PetController;
use crate::model::{
    PetCompanionLabels, PetFocusStatus, PetGrowthSnapshot, PetHabitatMode, PetInteractionLabels,
    PetLabels, PetRepoAlertState, PetSettings, PetSpecies,
};
use crate::runtime::{PetFacing, PetRuntimeState};
use crate::sprites::{PetSpriteParams, render_minimal_busy_indicator, render_pet_canvas};

pub type StatusBarMouseDownFn = Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;
pub type StatusBarActionFn = Rc<dyn Fn(&mut Window, &mut App)>;
pub type StatusBarScrollFn = Rc<dyn Fn(f32, &mut Window, &mut App)>;

pub struct StatusBarPetCallbacks {
    pub on_mouse_down: StatusBarMouseDownFn,
    pub on_scroll_tickle: StatusBarScrollFn,
    pub on_feed_treat: StatusBarActionFn,
    pub on_do_trick: StatusBarActionFn,
    pub on_undock: StatusBarActionFn,
    pub on_throw_toy: StatusBarActionFn,
    pub on_start_focus_25: StatusBarActionFn,
    pub on_start_focus_50: StatusBarActionFn,
    pub on_toggle_focus_pause: StatusBarActionFn,
    pub on_stop_focus: StatusBarActionFn,
    pub on_toggle_quiet_mode: StatusBarActionFn,
    pub on_open_card: StatusBarActionFn,
    pub on_open_settings: StatusBarActionFn,
    pub on_hide: StatusBarActionFn,
    pub on_bubble_click: StatusBarActionFn,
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
            if c.settings.species == PetSpecies::None {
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

        let callbacks = StatusBarPetCallbacks {
            on_mouse_down: Rc::new({
                let c = controller_weak.clone();
                move |event, _, cx| {
                    let pos = (f32::from(event.position.x), f32::from(event.position.y));
                    let click_count = event.click_count;
                    c.update(cx, |this, cx| {
                        this.handle_docked_mouse_down_with_clicks(pos, click_count, cx);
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
            on_undock: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| {
                        this.set_habitat(PetHabitatMode::FreeRoam, cx);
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
            on_toggle_quiet_mode: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| {
                        this.toggle_quiet_mode(cx);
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
            on_hide: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| {
                        this.hide_pet(cx);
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

        let on_hover_ctrl = self.controller.downgrade();
        render_status_bar_pet_slot(
            &ctrl.settings,
            &ctrl.growth,
            &ctrl.runtime,
            &ctrl.labels,
            &ctrl.interaction_labels,
            &ctrl.companion_labels,
            callbacks,
            window,
            cx,
        )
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

#[allow(clippy::too_many_arguments)]
pub fn render_status_bar_pet_slot(
    settings: &PetSettings,
    growth: &PetGrowthSnapshot,
    runtime: &PetRuntimeState,
    labels: &PetLabels,
    ilabels: &PetInteractionLabels,
    clabels: &PetCompanionLabels,
    callbacks: StatusBarPetCallbacks,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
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
            .unwrap_or_else(|| labels.busy_fallback_tooltip.to_string());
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
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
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
        let hint_text = labels.dock_hint.clone();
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

    let species_name = labels.species_name(settings.species);
    let nickname = settings.display_nickname(species_name.as_ref()).to_string();
    let mood_text = labels.mood_name(growth.mood);
    let alert_suffix = match runtime.workspace.alert_state {
        PetRepoAlertState::Normal => None,
        PetRepoAlertState::Conflict => Some(format!(
            "{}: {}",
            clabels.alert_conflict_prefix, runtime.workspace.conflict_count
        )),
        PetRepoAlertState::Rebasing => Some(clabels.alert_rebasing.to_string()),
        PetRepoAlertState::Bisecting => Some(clabels.alert_bisecting.to_string()),
    };
    let focus_part = if runtime.focus.is_active() {
        let prefix = match runtime.focus.status {
            PetFocusStatus::Paused => &clabels.focus_paused_prefix,
            _ => &clabels.focus_running_prefix,
        };
        Some(format!(
            "{} {}",
            prefix,
            runtime.focus.formatted_remaining()
        ))
    } else {
        None
    };
    let base_tooltip = if let Some(busy_msg) = runtime.busy_label.as_deref() {
        format!("{nickname} · Lv.{} · {busy_msg}", growth.level)
    } else if let Some(alert) = alert_suffix {
        format!(
            "{nickname} · Lv.{} · {alert} · {mood_text} · {}: {}",
            growth.level, labels.today_commits_label, growth.today_commits
        )
    } else {
        format!(
            "{nickname} · Lv.{} · {mood_text} · {}: {}",
            growth.level, labels.today_commits_label, growth.today_commits
        )
    };
    let tooltip_text = if let Some(focus) = focus_part {
        format!("{base_tooltip} · {focus}")
    } else {
        base_tooltip
    };

    let now = Instant::now();
    let bubble_text = runtime.active_speech_bubble(now).map(str::to_owned);

    let slot_w = px((28.0 * rem_scale).round());
    let slot_h = px((22.0 * rem_scale).round());
    let sprite_w = px((24.0 * rem_scale).round());
    let sprite_h = px((22.0 * rem_scale).round());

    let on_mouse_down = callbacks.on_mouse_down;
    let on_scroll_tickle = callbacks.on_scroll_tickle;
    let on_feed_treat = callbacks.on_feed_treat;
    let on_do_trick = callbacks.on_do_trick;
    let on_undock = callbacks.on_undock;
    let on_throw_toy = callbacks.on_throw_toy;
    let on_start_focus_25 = callbacks.on_start_focus_25;
    let on_start_focus_50 = callbacks.on_start_focus_50;
    let on_toggle_focus_pause = callbacks.on_toggle_focus_pause;
    let on_stop_focus = callbacks.on_stop_focus;
    let on_toggle_quiet_mode = callbacks.on_toggle_quiet_mode;
    let on_open_card = callbacks.on_open_card;
    let on_open_settings = callbacks.on_open_settings;
    let on_hide = callbacks.on_hide;
    let on_bubble_click = callbacks.on_bubble_click;

    let label_feed_treat = ilabels.action_feed_treat.clone();
    let label_do_trick = ilabels.action_do_trick.clone();
    let label_undock = labels.action_undock.clone();
    let label_throw_toy = labels.action_throw_toy.clone();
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
    let label_quiet_mode = clabels.action_quiet_mode.clone();
    let quiet_mode = settings.quiet_mode;
    let label_open_card = labels.action_open_card.clone();
    let label_open_settings = labels.action_open_settings.clone();
    let label_hide = labels.action_hide.clone();

    let sprite = render_pet_canvas(PetSpriteParams {
        species: settings.species,
        stage: growth.stage,
        mood: growth.mood,
        motion: runtime.motion,
        micro_action: runtime.micro_action,
        facing: PetFacing::Right,
        accessory: settings.accessory,
        is_dark_theme: is_dark,
        physics: runtime.physics.clone(),
        elapsed_secs: runtime.elapsed_secs,
        frame_tick: runtime.anim_tick,
        treat_progress: runtime.active_treat.map(|t| t.progress),
        trick_progress: runtime.trick_progress,
        alert_state: runtime.workspace.alert_state,
        show_lgtm_stamp: runtime.show_lgtm_stamp(now),
        reduced_motion: settings.reduced_motion,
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
            .justify_center()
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
                let on_undock = on_undock.clone();
                let on_throw_toy = on_throw_toy.clone();
                let on_start_focus_25 = on_start_focus_25.clone();
                let on_start_focus_50 = on_start_focus_50.clone();
                let on_toggle_focus_pause = on_toggle_focus_pause.clone();
                let on_stop_focus = on_stop_focus.clone();
                let on_toggle_quiet_mode = on_toggle_quiet_mode.clone();
                let on_open_card = on_open_card.clone();
                let on_open_settings = on_open_settings.clone();
                let on_hide = on_hide.clone();
                let l_f25 = label_focus_25.clone();
                let l_f50 = label_focus_50.clone();
                let l_fpause = label_focus_pause.clone();
                let l_fstop = label_focus_stop.clone();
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
                            .item(PopupMenuItem::new(l_fstop.clone()).on_click(
                                move |_, window, cx| {
                                    fstop(window, cx);
                                },
                            ))
                    } else {
                        sub
                    }
                })
                .separator()
                .item(
                    PopupMenuItem::new(label_undock.clone()).on_click(move |_, window, cx| {
                        on_undock(window, cx);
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
                .item(PopupMenuItem::new(label_open_settings.clone()).on_click(
                    move |_, window, cx| {
                        on_open_settings(window, cx);
                    },
                ))
                .separator()
                .item(
                    PopupMenuItem::new(label_hide.clone()).on_click(move |_, window, cx| {
                        on_hide(window, cx);
                    }),
                )
            })
            .occlude(true)
            .child(div().w(sprite_w).h(sprite_h).child(sprite))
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
            })
            .into_any_element(),
    )
}

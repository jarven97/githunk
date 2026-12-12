use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Selectable as _, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, Context, Entity, FontWeight, MouseButton, Pixels, ScrollDelta,
    ScrollEvent, SharedString, Subscription, Window, div, px, relative,
};

use crate::controller::PetController;
use crate::growth::compute_achievement_progress;
use crate::model::{
    PetAccessory, PetAchievement, PetAchievementProgress, PetCompanionLabels, PetFocusState,
    PetFocusStatus, PetGrowthSnapshot, PetHabitatMode, PetInteractionLabels, PetLabels, PetMood,
    PetPreviewPose, PetSettings, PetSpecies, PetTouchZone, PetWeather,
};
use crate::physics::PetPhysicsState;
use crate::runtime::{
    ACTIVE_TICK_INTERVAL, EATING_DURATION, PetFacing, PetMicroAction, PetMotion, TRICK_DURATION,
    detect_touch_zone,
};
use crate::sprites::{PetSpriteParams, render_pet_canvas};

pub type PetCardActionFn = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct PetGrowthCardCallbacks {
    pub on_pet_click: PetCardActionFn,
    pub on_feed_treat: PetCardActionFn,
    pub on_do_trick: PetCardActionFn,
    pub on_toggle_habitat: PetCardActionFn,
    pub on_open_settings: PetCardActionFn,
}

/// Independent Activity-page Pet Growth Card view observing `PetController`.
pub struct PetGrowthCardView {
    controller: Entity<PetController>,
    atlas_open: bool,
    visible: bool,
    dirty_while_hidden: bool,
    cached_today: Option<(Instant, String)>,
    _subscription: Subscription,
}

impl PetGrowthCardView {
    pub fn new(controller: Entity<PetController>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&controller, |this, _, cx| {
            if this.visible {
                cx.notify();
            } else {
                this.dirty_while_hidden = true;
            }
        });
        Self {
            controller,
            atlas_open: false,
            visible: true,
            dirty_while_hidden: false,
            cached_today: None,
            _subscription: subscription,
        }
    }

    /// Suppresses observer-driven re-renders while the parent Activity view is
    /// hidden, flushing a single coalesced `cx.notify()` once it becomes
    /// visible again if any controller updates arrived in the meantime.
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        if visible && self.dirty_while_hidden {
            self.dirty_while_hidden = false;
            cx.notify();
        }
    }

    fn today_str(&mut self, now: Instant) -> &str {
        let stale = self
            .cached_today
            .as_ref()
            .is_none_or(|(at, _)| now.saturating_duration_since(*at) >= Duration::from_secs(30));
        if stale {
            let formatted = chrono::Local::now().format("%Y-%m-%d").to_string();
            self.cached_today = Some((now, formatted));
        }
        self.cached_today
            .as_ref()
            .map(|(_, s)| s.as_str())
            .unwrap_or("")
    }
}

impl Render for PetGrowthCardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let today_str = self.today_str(now).to_owned();
        let ctrl = self.controller.read(cx);
        let controller_weak = self.controller.downgrade();
        let view_weak = cx.weak_entity();
        let focus_status = ctrl.runtime.focus.status;
        let achievements = if self.atlas_open {
            compute_achievement_progress(&ctrl.activity_summary, &ctrl.settings, &ctrl.growth)
        } else {
            Vec::new()
        };
        let show_rainbow = ctrl.runtime.is_rainbow_active(now)
            && !ctrl.settings.quiet_mode
            && !ctrl.settings.reduced_motion;


        let callbacks = PetGrowthCardCallbacks {
            on_pet_click: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| this.handle_click(cx)).ok();
                }
            }),
            on_feed_treat: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| this.feed_treat(cx)).ok();
                }
            }),
            on_do_trick: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| this.do_trick(cx)).ok();
                }
            }),
            on_toggle_habitat: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| this.toggle_habitat(cx)).ok();
                }
            }),
            on_open_settings: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| this.open_settings(cx)).ok();
                }
            }),
        };

        let on_focus_action: PetCardActionFn = Rc::new({
            let c = controller_weak;
            move |_, cx| {
                c.update(cx, |this, cx| match focus_status {
                    PetFocusStatus::Idle => this.start_focus_session(25, cx),
                    PetFocusStatus::Running | PetFocusStatus::Paused => this.stop_focus_session(cx),
                    PetFocusStatus::Completed => this.start_focus_break(cx),
                })
                .ok();
            }
        });

        let on_toggle_atlas: PetCardActionFn = Rc::new(move |_, cx| {
            view_weak
                .update(cx, |this, cx| {
                    this.atlas_open = !this.atlas_open;
                    cx.notify();
                })
                .ok();
        });

        render_pet_growth_card_v3(
            &ctrl.settings,
            &ctrl.growth,
            &ctrl.runtime.focus,
            &today_str,
            &achievements,
            self.atlas_open,
            show_rainbow,
            ctrl.runtime.motion,
            ctrl.runtime.micro_action,
            &ctrl.runtime.physics,
            ctrl.runtime.elapsed_secs,
            ctrl.runtime.anim_tick,
            ctrl.runtime.active_treat.map(|t| t.progress),
            ctrl.runtime.trick_progress,
            &ctrl.labels,
            &ctrl.interaction_labels,
            &ctrl.companion_labels,
            callbacks,
            on_focus_action,
            on_toggle_atlas,
            window,
            cx,
        )
        .unwrap_or_else(|| div().into_any_element())
    }
}

/// Interactive Settings-page preview stage with local 60fps physics (hover look-at,
/// head-rub purring, click squish, and pose switcher) isolated from the main shell.
pub struct PetPreviewStageView {
    controller: Entity<PetController>,
    selected_pose: PetPreviewPose,
    physics: PetPhysicsState,
    elapsed_secs: f32,
    frame_tick: u32,
    combo_count: u8,
    last_click_at: Option<Instant>,
    transient_until: Option<Instant>,
    transient_motion: Option<PetMotion>,
    treat_started_at: Option<Instant>,
    treat_progress: Option<f32>,
    trick_started_at: Option<Instant>,
    trick_progress: f32,
    stage_bounds: Option<Bounds<Pixels>>,
    ticker_running: bool,
    last_tick_at: Option<Instant>,
    last_render_at: Option<Instant>,
    _subscription: Subscription,
}

impl PetPreviewStageView {
    pub fn new(controller: Entity<PetController>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&controller, |this, _, cx| {
            if this.is_recently_rendered() {
                this.ensure_ticker(cx);
                cx.notify();
            }
        });
        Self {
            controller,
            selected_pose: PetPreviewPose::Idle,
            physics: PetPhysicsState::new(),
            elapsed_secs: 0.0,
            frame_tick: 0,
            combo_count: 0,
            last_click_at: None,
            transient_until: None,
            transient_motion: None,
            treat_started_at: None,
            treat_progress: None,
            trick_started_at: None,
            trick_progress: 0.0,
            stage_bounds: None,
            ticker_running: false,
            last_tick_at: None,
            last_render_at: None,
            _subscription: subscription,
        }
    }

    fn is_recently_rendered(&self) -> bool {
        self.last_render_at
            .is_some_and(|t| t.elapsed() <= Duration::from_millis(500))
    }

    fn needs_animation_tick(&self, now: Instant) -> bool {
        (self.transient_motion.is_some() && self.transient_until.is_some_and(|u| now < u))
            || self.selected_pose != PetPreviewPose::Idle
            || self.physics.is_animating_actively()
    }

    pub fn ensure_ticker(&mut self, cx: &mut Context<Self>) {
        if cfg!(test) || self.ticker_running || !self.is_recently_rendered() {
            return;
        }
        if !self.controller.read(cx).settings.species.is_visible() {
            return;
        }
        if !self.needs_animation_tick(Instant::now()) {
            return;
        }
        self.ticker_running = true;
        self.last_tick_at = Some(Instant::now());
        cx.spawn(async move |view, cx| {
            let mut next_deadline = Instant::now();
            loop {
                let now_before_sleep = Instant::now();
                if now_before_sleep >= next_deadline + ACTIVE_TICK_INTERVAL {
                    next_deadline = now_before_sleep + ACTIVE_TICK_INTERVAL;
                } else {
                    next_deadline += ACTIVE_TICK_INTERVAL;
                }
                let wait = next_deadline.saturating_duration_since(now_before_sleep);
                if !wait.is_zero() {
                    cx.background_executor().timer(wait).await;
                }
                let keep_going = view
                    .update(cx, |this, cx| {
                        if !this.controller.read(cx).settings.species.is_visible()
                            || !this.is_recently_rendered()
                        {
                            this.ticker_running = false;
                            this.last_tick_at = None;
                            return false;
                        }
                        let now = Instant::now();
                        let dt = this
                            .last_tick_at
                            .map(|prev| now.saturating_duration_since(prev).as_secs_f32())
                            .unwrap_or(ACTIVE_TICK_INTERVAL.as_secs_f32())
                            .clamp(0.004, 0.05);
                        this.last_tick_at = Some(now);
                        this.elapsed_secs += dt;
                        this.frame_tick = this.frame_tick.wrapping_add(1);
                        if this.transient_until.is_some_and(|u| now >= u) {
                            this.transient_until = None;
                            this.transient_motion = None;
                            this.treat_started_at = None;
                            this.treat_progress = None;
                            this.trick_started_at = None;
                            this.trick_progress = 0.0;
                        }
                        if let Some(started) = this.treat_started_at {
                            let elapsed = now.saturating_duration_since(started).as_secs_f32();
                            this.treat_progress =
                                Some((elapsed / EATING_DURATION.as_secs_f32()).clamp(0.0, 1.0));
                        }
                        if let Some(started) = this.trick_started_at {
                            let elapsed = now.saturating_duration_since(started).as_secs_f32();
                            this.trick_progress =
                                (elapsed / TRICK_DURATION.as_secs_f32()).clamp(0.0, 1.0);
                        }
                        let motion = this.effective_motion(now);
                        let sleeping = motion == PetMotion::Sleep;
                        let tail_speed = match motion {
                            PetMotion::Sleep | PetMotion::TummyFull => 1.1,
                            PetMotion::Celebrate
                            | PetMotion::ComboDelight
                            | PetMotion::Petted
                            | PetMotion::Rubbing
                            | PetMotion::Trick
                            | PetMotion::BellyTickle => 11.5,
                            PetMotion::Busy | PetMotion::Eating => 10.5,
                            _ => 3.2,
                        };
                        let (tilt, nod, ear_l, ear_r) = match motion {
                            PetMotion::Petted | PetMotion::Rubbing | PetMotion::BellyTickle => {
                                (0.08, 0.10, -0.32, -0.32)
                            }
                            PetMotion::Celebrate | PetMotion::ComboDelight | PetMotion::Trick => {
                                (0.0, -0.06, 0.16, 0.16)
                            }
                            PetMotion::Eating => (0.04, 0.14, 0.08, 0.08),
                            PetMotion::TailPoke => (-0.20, -0.08, -0.35, -0.35),
                            _ => (
                                this.physics.look_x * 0.14,
                                this.physics.look_y * 0.08,
                                0.0,
                                0.0,
                            ),
                        };
                        this.physics
                            .step_physics(dt, false, sleeping, tail_speed, tilt, nod, ear_l, ear_r);
                        cx.notify();
                        if !this.needs_animation_tick(now) {
                            this.ticker_running = false;
                            this.last_tick_at = None;
                            return false;
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    fn effective_motion(&self, now: Instant) -> PetMotion {
        if let Some(m) = self.transient_motion
            && self.transient_until.is_some_and(|u| now < u)
        {
            return m;
        }
        if self.physics.is_rubbing_active() {
            return PetMotion::Rubbing;
        }
        match self.selected_pose {
            PetPreviewPose::Idle => PetMotion::Idle,
            PetPreviewPose::Busy => PetMotion::Busy,
            PetPreviewPose::Celebrate => PetMotion::Celebrate,
            PetPreviewPose::Sleep => PetMotion::Sleep,
            PetPreviewPose::Rainy => PetMotion::Idle,
        }
    }

    fn handle_stage_mouse_down(
        &mut self,
        click_count: usize,
        pos_px: (f32, f32),
        cx: &mut Context<Self>,
    ) {
        if click_count >= 2 {
            self.trigger_local_trick(cx);
            return;
        }
        let zone = self
            .stage_bounds
            .map(|b| {
                let rel_x = ((pos_px.0 - f32::from(b.left())) / f32::from(b.size.width).max(1.0))
                    .clamp(0.0, 1.0);
                let rel_y = ((pos_px.1 - f32::from(b.top())) / f32::from(b.size.height).max(1.0))
                    .clamp(0.0, 1.0);
                detect_touch_zone(rel_x, rel_y, PetFacing::Right)
            })
            .unwrap_or(PetTouchZone::Head);
        let now = Instant::now();
        match zone {
            PetTouchZone::Head => {
                let in_window = self.last_click_at.is_some_and(|prev| {
                    now.saturating_duration_since(prev) <= Duration::from_millis(2_000)
                });
                self.combo_count = if in_window {
                    self.combo_count.saturating_add(1)
                } else {
                    1
                };
                self.last_click_at = Some(now);
                self.physics.trigger_pet_squish();
                if self.combo_count >= 3 {
                    self.transient_motion = Some(PetMotion::ComboDelight);
                    self.transient_until = Some(now + Duration::from_millis(1_500));
                    self.physics.trigger_jump(1.1);
                } else {
                    self.transient_motion = Some(PetMotion::Petted);
                    self.transient_until = Some(now + Duration::from_millis(1_100));
                }
            }
            PetTouchZone::Belly => {
                self.treat_started_at = None;
                self.treat_progress = None;
                self.trick_started_at = None;
                self.transient_motion = Some(PetMotion::BellyTickle);
                self.transient_until = Some(now + Duration::from_millis(1_200));
                self.physics.trigger_belly_wiggle();
            }
            PetTouchZone::Tail => {
                self.treat_started_at = None;
                self.treat_progress = None;
                self.trick_started_at = None;
                self.transient_motion = Some(PetMotion::TailPoke);
                self.transient_until = Some(now + Duration::from_millis(1_100));
                self.physics.trigger_tail_startle();
            }
        }
        self.ensure_ticker(cx);
        cx.notify();
    }

    fn trigger_local_feed(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        self.trick_started_at = None;
        self.trick_progress = 0.0;
        self.treat_started_at = Some(now);
        self.treat_progress = Some(0.0);
        self.transient_motion = Some(PetMotion::Eating);
        self.transient_until = Some(now + EATING_DURATION);
        self.physics.trigger_munch_nod();
        self.controller.update(cx, |ctrl, cx| ctrl.feed_treat(cx));
        self.ensure_ticker(cx);
        cx.notify();
    }

    fn trigger_local_trick(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        self.treat_started_at = None;
        self.treat_progress = None;
        self.trick_started_at = Some(now);
        self.trick_progress = 0.0;
        self.transient_motion = Some(PetMotion::Trick);
        self.transient_until = Some(now + TRICK_DURATION);
        self.physics.trigger_trick_spin();
        self.controller.update(cx, |ctrl, cx| ctrl.do_trick(cx));
        self.ensure_ticker(cx);
        cx.notify();
    }
}

impl Render for PetPreviewStageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.last_render_at = Some(Instant::now());
        self.ensure_ticker(cx);
        let ctrl = self.controller.read(cx);
        let settings = &ctrl.settings;
        let growth = &ctrl.growth;
        let labels = &ctrl.labels;
        let ilabels = &ctrl.interaction_labels;

        let theme = cx.theme();
        let colors = theme.colors;
        let is_dark = theme.is_dark();
        let rem_scale = f32::from(window.rem_size()) / 16.0;

        if settings.species == PetSpecies::None {
            return render_pet_preview_card(settings, growth, self.frame_tick, labels, window, cx);
        }

        let now = Instant::now();
        let motion = self.effective_motion(now);
        let weather = if self.selected_pose == PetPreviewPose::Rainy {
            PetWeather::Rainy
        } else {
            PetWeather::Sunny
        };

        let species_name = labels.species_name(settings.species);
        let nickname = settings.display_nickname(species_name.as_ref()).to_string();
        let stage_name = labels.stage_name(growth.stage);

        let puppet = render_pet_canvas(PetSpriteParams {
            species: settings.species,
            stage: growth.stage,
            mood: growth.mood,
            motion,
            micro_action: PetMicroAction::None,
            facing: PetFacing::Right,
            accessory: settings.accessory,
            weather,
            show_weather_fx: self.selected_pose == PetPreviewPose::Rainy,
            is_dark_theme: is_dark,
            physics: self.physics.clone(),
            elapsed_secs: self.elapsed_secs,
            frame_tick: self.frame_tick,
            opacity: 1.0,
            treat_progress: self.treat_progress,
            trick_progress: self.trick_progress,
            ..PetSpriteParams::default()
        });

        let view_weak = cx.weak_entity();
        let stage_box = div()
            .id("settings-pet-interactive-stage")
            .debug_selector(|| "settings-pet-interactive-stage".into())
            .w(px((84.0 * rem_scale).round()))
            .h(px((84.0 * rem_scale).round()))
            .flex_shrink_0()
            .rounded_lg()
            .border_1()
            .border_color(colors.border)
            .bg(colors.background)
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .on_prepaint({
                let view = view_weak.clone();
                move |bounds, _, cx| {
                    view.update(cx, |this, _| {
                        this.stage_bounds = Some(bounds);
                    })
                    .ok();
                }
            })
            .on_mouse_down(MouseButton::Left, {
                let view = view_weak.clone();
                move |event, _, cx| {
                    let pos = (f32::from(event.position.x), f32::from(event.position.y));
                    let click_count = event.click_count;
                    view.update(cx, |this, cx| {
                        this.handle_stage_mouse_down(click_count, pos, cx)
                    })
                    .ok();
                }
            })
            .on_scroll({
                let view = view_weak.clone();
                move |event: &ScrollEvent, _, cx| {
                    let delta_y = match event.delta {
                        ScrollDelta::Lines(delta) => delta.y,
                        ScrollDelta::Pixels(delta) => f32::from(delta.y) / 24.0,
                    };
                    view.update(cx, |this, cx| {
                        this.physics.trigger_scroll_hop(delta_y >= 0.0);
                        this.ensure_ticker(cx);
                        cx.notify();
                    })
                    .ok();
                    cx.stop_propagation();
                }
            })
            .on_mouse_move({
                let view = view_weak.clone();
                move |event, _, cx| {
                    view.update(cx, |this, cx| {
                        let Some(b) = this.stage_bounds else {
                            return;
                        };
                        let center = (
                            f32::from(b.left()) + f32::from(b.size.width) * 0.5,
                            f32::from(b.top()) + f32::from(b.size.height) * 0.5,
                        );
                        let sz = (f32::from(b.size.width), f32::from(b.size.height));
                        let cursor = (f32::from(event.position.x), f32::from(event.position.y));
                        let sleeping = this.selected_pose == PetPreviewPose::Sleep;
                        if this
                            .physics
                            .update_cursor_attention(Some(cursor), center, sz, sleeping)
                            || this.physics.is_animating_actively()
                        {
                            this.ensure_ticker(cx);
                            cx.notify();
                        }
                    })
                    .ok();
                }
            })
            .on_hover(move |hovered, _, cx| {
                if !*hovered {
                    view_weak
                        .update(cx, |this, cx| {
                            this.physics.update_cursor_attention(
                                None,
                                (0.0, 0.0),
                                (1.0, 1.0),
                                false,
                            );
                            this.ensure_ticker(cx);
                            cx.notify();
                        })
                        .ok();
                }
            })
            .child(
                div()
                    .w(px((74.0 * rem_scale).round()))
                    .h(px((74.0 * rem_scale).round()))
                    .child(puppet),
            );

        let pose_btn = |pose: PetPreviewPose, label: SharedString| {
            let selected = self.selected_pose == pose;
            let id = format!("settings-pet-pose-{pose:?}").to_lowercase();
            Button::new(id)
                .xsmall()
                .when(selected, |b| b.secondary())
                .when(!selected, |b| b.ghost())
                .selected(selected)
                .toggled(selected)
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected_pose = pose;
                    this.transient_motion = None;
                    this.transient_until = None;
                    if pose == PetPreviewPose::Celebrate {
                        this.physics.trigger_jump(1.2);
                    }
                    cx.notify();
                }))
        };

        h_flex()
            .id("settings-pet-preview-stage")
            .debug_selector(|| "settings-pet-preview-stage".into())
            .px_4()
            .py_3()
            .gap_4()
            .items_center()
            .justify_between()
            .rounded_md()
            .border_1()
            .border_color(colors.border)
            .bg(colors.secondary.opacity(0.35))
            .child(
                h_flex().items_center().gap_4().child(stage_box).child(
                    v_flex()
                        .gap_1p5()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(colors.foreground)
                                        .child(format!(
                                            "{nickname} · Lv.{} {stage_name}",
                                            growth.level
                                        )),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(format!("{} XP", growth.total_xp)),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(labels.preview_hint.clone()),
                        )
                        .child(
                            h_flex()
                                .flex_wrap()
                                .gap_1()
                                .child(pose_btn(PetPreviewPose::Idle, labels.preview_idle.clone()))
                                .child(pose_btn(PetPreviewPose::Busy, labels.preview_busy.clone()))
                                .child(pose_btn(
                                    PetPreviewPose::Celebrate,
                                    labels.preview_celebrate.clone(),
                                ))
                                .child(pose_btn(
                                    PetPreviewPose::Sleep,
                                    labels.preview_sleep.clone(),
                                ))
                                .child(pose_btn(PetPreviewPose::Rainy, labels.preview_rain.clone()))
                                .child(
                                    Button::new("settings-pet-feed-btn")
                                        .xsmall()
                                        .ghost()
                                        .label(ilabels.action_feed_treat.clone())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.trigger_local_feed(cx);
                                        })),
                                )
                                .child(
                                    Button::new("settings-pet-trick-btn")
                                        .xsmall()
                                        .ghost()
                                        .label(ilabels.action_do_trick.clone())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.trigger_local_trick(cx);
                                        })),
                                ),
                        ),
                ),
            )
            .into_any_element()
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_pet_growth_card(
    settings: &PetSettings,
    growth: &PetGrowthSnapshot,
    motion: PetMotion,
    frame_tick: u32,
    labels: &PetLabels,
    callbacks: PetGrowthCardCallbacks,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    let ilabels = PetInteractionLabels::default();
    render_pet_growth_card_with_physics(
        settings,
        growth,
        motion,
        PetMicroAction::None,
        &PetPhysicsState::default(),
        frame_tick as f32 * 0.016,
        frame_tick,
        None,
        0.0,
        labels,
        &ilabels,
        callbacks,
        window,
        cx,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_pet_growth_card_with_physics(
    settings: &PetSettings,
    growth: &PetGrowthSnapshot,
    motion: PetMotion,
    micro_action: PetMicroAction,
    physics: &PetPhysicsState,
    elapsed_secs: f32,
    frame_tick: u32,
    treat_progress: Option<f32>,
    trick_progress: f32,
    labels: &PetLabels,
    ilabels: &PetInteractionLabels,
    callbacks: PetGrowthCardCallbacks,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    if settings.species == PetSpecies::None {
        return None;
    }

    let theme = cx.theme();
    let colors = theme.colors;
    let is_dark = theme.is_dark();
    let rem_scale = f32::from(window.rem_size()) / 16.0;
    let species_name = labels.species_name(settings.species);
    let nickname = settings.display_nickname(species_name.as_ref()).to_string();
    let stage_name = labels.stage_name(growth.stage);
    let mood_name = labels.mood_name(growth.mood);
    let progress_ratio = growth.stage_progress_ratio();

    let xp_summary = if let Some(next_xp) = growth.next_stage_xp {
        format!("{} / {} XP", growth.total_xp, next_xp)
    } else {
        format!("{} XP · {}", growth.total_xp, labels.max_stage_label)
    };

    let footer_text = if let Some(remaining) = growth.xp_to_next_stage() {
        format!(
            "{} {}d · {} {} · {} {}",
            labels.streak_label,
            growth.current_streak,
            labels.today_commits_label,
            growth.today_commits,
            remaining,
            labels.xp_to_next_label,
        )
    } else {
        format!(
            "{} {}d · {} {} · {}",
            labels.streak_label,
            growth.current_streak,
            labels.today_commits_label,
            growth.today_commits,
            labels.max_stage_label,
        )
    };

    let habitat_label = match settings.habitat {
        PetHabitatMode::Docked => labels.action_undock.clone(),
        PetHabitatMode::FreeRoam => labels.action_dock.clone(),
    };

    let sprite = render_pet_canvas(PetSpriteParams {
        species: settings.species,
        stage: growth.stage,
        mood: growth.mood,
        motion,
        micro_action,
        facing: PetFacing::Right,
        accessory: settings.accessory,
        is_dark_theme: is_dark,
        physics: physics.clone(),
        elapsed_secs,
        frame_tick,
        treat_progress,
        trick_progress,
        ..PetSpriteParams::default()
    });

    let mood_tag = match growth.mood {
        PetMood::OnFire => Tag::primary().small().child(mood_name),
        PetMood::Chill => Tag::secondary().small().child(mood_name),
        PetMood::Sleepy | PetMood::Hibernate => Tag::secondary().outline().small().child(mood_name),
    };

    let on_pet_click = callbacks.on_pet_click;
    let on_feed_treat = callbacks.on_feed_treat;
    let on_do_trick = callbacks.on_do_trick;
    let on_toggle_habitat = callbacks.on_toggle_habitat;
    let on_open_settings = callbacks.on_open_settings;

    Some(
        h_flex()
            .id("activity-pet-growth-card")
            .debug_selector(|| "activity-pet-growth-card".into())
            .w_full()
            .px_4()
            .py_3()
            .gap_4()
            .items_center()
            .rounded_lg()
            .border_1()
            .border_color(colors.border)
            .bg(colors.background)
            .child(
                div()
                    .id("activity-pet-avatar-btn")
                    .w(px((64.0 * rem_scale).round()))
                    .h(px((60.0 * rem_scale).round()))
                    .flex_shrink_0()
                    .rounded_md()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.secondary.opacity(0.45))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_click(move |_, window, cx| {
                        on_pet_click(window, cx);
                    })
                    .child(
                        div()
                            .w(px((54.0 * rem_scale).round()))
                            .h(px((54.0 * rem_scale).round()))
                            .child(sprite),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(colors.foreground)
                                    .child(format!(
                                        "{nickname} · Lv.{} {stage_name}",
                                        growth.level
                                    )),
                            )
                            .child(mood_tag),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .max_w(px(260.0))
                                    .h(px(6.0))
                                    .rounded_full()
                                    .bg(colors.secondary)
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(progress_ratio.clamp(0.0, 1.0)))
                                            .rounded_full()
                                            .bg(colors.primary),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .child(xp_summary),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(footer_text),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("activity-pet-feed-btn")
                            .debug_selector(|| "activity-pet-feed-btn".into())
                            .label(ilabels.action_feed_treat.clone())
                            .small()
                            .ghost()
                            .on_click(move |_, window, cx| {
                                on_feed_treat(window, cx);
                            }),
                    )
                    .child(
                        Button::new("activity-pet-trick-btn")
                            .debug_selector(|| "activity-pet-trick-btn".into())
                            .label(ilabels.action_do_trick.clone())
                            .small()
                            .ghost()
                            .on_click(move |_, window, cx| {
                                on_do_trick(window, cx);
                            }),
                    )
                    .child(
                        Button::new("activity-pet-toggle-habitat")
                            .debug_selector(|| "activity-pet-toggle-habitat".into())
                            .label(habitat_label)
                            .small()
                            .secondary()
                            .on_click(move |_, window, cx| {
                                on_toggle_habitat(window, cx);
                            }),
                    )
                    .child(
                        Button::new("activity-pet-open-settings")
                            .debug_selector(|| "activity-pet-open-settings".into())
                            .label(labels.action_open_settings.clone())
                            .small()
                            .ghost()
                            .on_click(move |_, window, cx| {
                                on_open_settings(window, cx);
                            }),
                    ),
            )
            .into_any_element(),
    )
}

fn achievement_reward_label(achievement: PetAchievement, labels: &PetLabels) -> Option<String> {
    match achievement {
        PetAchievement::FirstCommit | PetAchievement::ReviewMentor => None,
        PetAchievement::EarlyBird => {
            Some(labels.accessory_name(PetAccessory::CoffeeCup).to_string())
        }
        PetAchievement::NightOwl => Some(labels.accessory_name(PetAccessory::StarHat).to_string()),
        PetAchievement::Streak7 => Some(labels.accessory_name(PetAccessory::Scarf).to_string()),
        PetAchievement::Streak30 => Some(format!(
            "{} + {}",
            labels.accessory_name(PetAccessory::Cape),
            labels.species_name(PetSpecies::Fox),
        )),
        PetAchievement::MultiRepo => Some(format!(
            "{} + {}",
            labels.accessory_name(PetAccessory::Goggles),
            labels.species_name(PetSpecies::Dino),
        )),
        PetAchievement::CodeCleaner => Some(labels.accessory_name(PetAccessory::Halo).to_string()),
        PetAchievement::LegendRank => Some(format!(
            "{} + {}",
            labels.accessory_name(PetAccessory::Crown),
            labels.species_name(PetSpecies::Shiba),
        )),
        PetAchievement::FocusCompanion => {
            Some(labels.accessory_name(PetAccessory::Glasses).to_string())
        }
        PetAchievement::BondSynced => Some(labels.accessory_name(PetAccessory::Bowtie).to_string()),
        PetAchievement::ConflictSolver => {
            Some(labels.accessory_name(PetAccessory::HardHat).to_string())
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_pet_growth_card_v3(
    settings: &PetSettings,
    growth: &PetGrowthSnapshot,
    focus: &PetFocusState,
    today_str: &str,
    achievements: &[PetAchievementProgress],
    atlas_open: bool,
    show_rainbow: bool,
    motion: PetMotion,
    micro_action: PetMicroAction,
    physics: &PetPhysicsState,
    elapsed_secs: f32,
    frame_tick: u32,
    treat_progress: Option<f32>,
    trick_progress: f32,
    labels: &PetLabels,
    ilabels: &PetInteractionLabels,
    clabels: &PetCompanionLabels,
    callbacks: PetGrowthCardCallbacks,
    on_focus_action: PetCardActionFn,
    on_toggle_atlas: PetCardActionFn,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    if settings.species == PetSpecies::None {
        return None;
    }

    let theme = cx.theme();
    let colors = theme.colors;
    let is_dark = theme.is_dark();
    let rem_scale = f32::from(window.rem_size()) / 16.0;
    let species_name = labels.species_name(settings.species);
    let nickname = settings.display_nickname(species_name.as_ref()).to_string();
    let stage_name = labels.stage_name(growth.stage);
    let mood_name = labels.mood_name(growth.mood);
    let progress_ratio = growth.stage_progress_ratio();

    let xp_summary = if let Some(next_xp) = growth.next_stage_xp {
        format!("{} / {} XP", growth.total_xp, next_xp)
    } else {
        format!("{} XP · {}", growth.total_xp, labels.max_stage_label)
    };

    let bond_tier = settings.bond.tier();
    let bond_tier_name = clabels.bond_tier_name(bond_tier);
    let bond_ratio = bond_tier.progress_ratio(settings.bond.total_points);
    let bond_summary = if let Some(next_pts) = bond_tier.next_tier_points() {
        format!(
            "{bond_tier_name} · {} / {}",
            settings.bond.total_points, next_pts
        )
    } else {
        format!("{bond_tier_name} · {}", settings.bond.total_points)
    };

    let (j_commits, j_reviewed, j_focus) = if settings.journal.date == today_str {
        (
            settings.journal.commits,
            settings.journal.files_reviewed,
            settings.journal.focus_minutes,
        )
    } else {
        (0, 0, 0)
    };
    let journal_line = format!(
        "{}: {} · {}: {} · {}: {}m",
        clabels.journal_commits,
        j_commits,
        clabels.journal_reviewed,
        j_reviewed,
        clabels.journal_focus_mins,
        j_focus,
    );

    let footer_text = if let Some(remaining) = growth.xp_to_next_stage() {
        format!(
            "{} {}d · {} {} · {} {}",
            labels.streak_label,
            growth.current_streak,
            labels.today_commits_label,
            growth.today_commits,
            remaining,
            labels.xp_to_next_label,
        )
    } else {
        format!(
            "{} {}d · {} {} · {}",
            labels.streak_label,
            growth.current_streak,
            labels.today_commits_label,
            growth.today_commits,
            labels.max_stage_label,
        )
    };

    let habitat_label = match settings.habitat {
        PetHabitatMode::Docked => labels.action_undock.clone(),
        PetHabitatMode::FreeRoam => labels.action_dock.clone(),
    };

    let focus_label: SharedString = match focus.status {
        PetFocusStatus::Idle => clabels.action_focus_25.clone(),
        PetFocusStatus::Running => format!(
            "{} {} · {}",
            clabels.focus_running_prefix,
            focus.formatted_remaining(),
            clabels.action_focus_stop,
        )
        .into(),
        PetFocusStatus::Paused => format!(
            "{} {} · {}",
            clabels.focus_paused_prefix,
            focus.formatted_remaining(),
            clabels.action_focus_stop,
        )
        .into(),
        PetFocusStatus::Completed => clabels.focus_break_btn.clone(),
    };

    let sprite = render_pet_canvas(PetSpriteParams {
        species: settings.species,
        stage: growth.stage,
        mood: growth.mood,
        motion,
        micro_action,
        facing: PetFacing::Right,
        accessory: settings.accessory,
        show_rainbow,
        is_dark_theme: is_dark,
        physics: physics.clone(),
        elapsed_secs,
        frame_tick,
        treat_progress,
        trick_progress,
        ..PetSpriteParams::default()
    });

    let mood_tag = match growth.mood {
        PetMood::OnFire => Tag::primary().small().child(mood_name),
        PetMood::Chill => Tag::secondary().small().child(mood_name),
        PetMood::Sleepy | PetMood::Hibernate => Tag::secondary().outline().small().child(mood_name),
    };

    let on_pet_click = callbacks.on_pet_click;
    let on_feed_treat = callbacks.on_feed_treat;
    let on_do_trick = callbacks.on_do_trick;
    let on_toggle_habitat = callbacks.on_toggle_habitat;
    let on_open_settings = callbacks.on_open_settings;

    let focus_btn = match focus.status {
        PetFocusStatus::Idle => Button::new("activity-pet-focus-btn")
            .debug_selector(|| "activity-pet-focus-btn".into())
            .label(focus_label)
            .small()
            .ghost(),
        PetFocusStatus::Running | PetFocusStatus::Paused => Button::new("activity-pet-focus-btn")
            .debug_selector(|| "activity-pet-focus-btn".into())
            .label(focus_label)
            .small()
            .secondary(),
        PetFocusStatus::Completed => Button::new("activity-pet-focus-btn")
            .debug_selector(|| "activity-pet-focus-btn".into())
            .label(focus_label)
            .small()
            .primary(),
    }
    .on_click(move |_, window, cx| {
        on_focus_action(window, cx);
    });

    let unlocked_count = achievements.iter().filter(|a| a.unlocked).count();
    let total_count = achievements.len();

    Some(
        v_flex()
            .id("activity-pet-growth-card")
            .debug_selector(|| "activity-pet-growth-card".into())
            .w_full()
            .px_4()
            .py_3()
            .gap_3()
            .rounded_lg()
            .border_1()
            .border_color(colors.border)
            .bg(colors.background)
            .child(
                h_flex()
                    .w_full()
                    .gap_4()
                    .items_center()
                    .child(
                        div()
                            .id("activity-pet-avatar-btn")
                            .w(px((64.0 * rem_scale).round()))
                            .h(px((60.0 * rem_scale).round()))
                            .flex_shrink_0()
                            .rounded_md()
                            .border_1()
                            .border_color(colors.border)
                            .bg(colors.secondary.opacity(0.45))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(move |_, window, cx| {
                                on_pet_click(window, cx);
                            })
                            .child(
                                div()
                                    .w(px((54.0 * rem_scale).round()))
                                    .h(px((54.0 * rem_scale).round()))
                                    .child(sprite),
                            ),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(colors.foreground)
                                            .child(format!(
                                                "{nickname} · Lv.{} {stage_name}",
                                                growth.level
                                            )),
                                    )
                                    .child(mood_tag)
                                    .child(Tag::secondary().small().child(bond_tier_name)),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .max_w(px(260.0))
                                            .h(px(6.0))
                                            .rounded_full()
                                            .bg(colors.secondary)
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(relative(progress_ratio.clamp(0.0, 1.0)))
                                                    .rounded_full()
                                                    .bg(colors.primary),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(colors.muted_foreground)
                                            .child(xp_summary),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .max_w(px(260.0))
                                            .h(px(4.0))
                                            .rounded_full()
                                            .bg(colors.secondary)
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(relative(bond_ratio.clamp(0.0, 1.0)))
                                                    .rounded_full()
                                                    .bg(colors.primary.opacity(0.72)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(colors.muted_foreground)
                                            .child(bond_summary),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .child(footer_text),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .child(journal_line),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Button::new("activity-pet-feed-btn")
                                    .debug_selector(|| "activity-pet-feed-btn".into())
                                    .label(ilabels.action_feed_treat.clone())
                                    .small()
                                    .ghost()
                                    .on_click(move |_, window, cx| {
                                        on_feed_treat(window, cx);
                                    }),
                            )
                            .child(
                                Button::new("activity-pet-trick-btn")
                                    .debug_selector(|| "activity-pet-trick-btn".into())
                                    .label(ilabels.action_do_trick.clone())
                                    .small()
                                    .ghost()
                                    .on_click(move |_, window, cx| {
                                        on_do_trick(window, cx);
                                    }),
                            )
                            .child(focus_btn)
                            .child(
                                Button::new("activity-pet-atlas-btn")
                                    .debug_selector(|| "activity-pet-atlas-btn".into())
                                    .label(clabels.action_open_atlas.clone())
                                    .small()
                                    .when(atlas_open, |b| b.secondary())
                                    .when(!atlas_open, |b| b.ghost())
                                    .selected(atlas_open)
                                    .toggled(atlas_open)
                                    .on_click(move |_, window, cx| {
                                        on_toggle_atlas(window, cx);
                                    }),
                            )
                            .child(
                                Button::new("activity-pet-toggle-habitat")
                                    .debug_selector(|| "activity-pet-toggle-habitat".into())
                                    .label(habitat_label)
                                    .small()
                                    .secondary()
                                    .on_click(move |_, window, cx| {
                                        on_toggle_habitat(window, cx);
                                    }),
                            )
                            .child(
                                Button::new("activity-pet-open-settings")
                                    .debug_selector(|| "activity-pet-open-settings".into())
                                    .label(labels.action_open_settings.clone())
                                    .small()
                                    .ghost()
                                    .on_click(move |_, window, cx| {
                                        on_open_settings(window, cx);
                                    }),
                            ),
                    ),
            )
            .when(atlas_open, |this| {
                this.child(
                    v_flex()
                        .id("activity-pet-atlas-panel")
                        .debug_selector(|| "activity-pet-atlas-panel".into())
                        .w_full()
                        .pt_3()
                        .gap_2()
                        .border_t_1()
                        .border_color(colors.border)
                        .child(
                            h_flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(colors.foreground)
                                        .child(clabels.atlas_title.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(format!("{unlocked_count} / {total_count}")),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_wrap()
                                .gap_2()
                                .children(achievements.iter().map(|item| {
                                    let ratio = (item.current as f32 / item.target.max(1) as f32)
                                        .clamp(0.0, 1.0);
                                    let status_tag = if item.unlocked {
                                        Tag::primary().small().child(clabels.atlas_unlocked.clone())
                                    } else {
                                        Tag::secondary()
                                            .outline()
                                            .small()
                                            .child(clabels.atlas_locked.clone())
                                    };
                                    let reward = achievement_reward_label(item.achievement, labels);
                                    v_flex()
                                        .w(px((196.0 * rem_scale).round()))
                                        .px_2p5()
                                        .py_2()
                                        .gap_1()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(if item.unlocked {
                                            colors.primary.opacity(0.45)
                                        } else {
                                            colors.border
                                        })
                                        .bg(if item.unlocked {
                                            colors.secondary.opacity(0.45)
                                        } else {
                                            colors.secondary.opacity(0.2)
                                        })
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .justify_between()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_xs()
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(colors.foreground)
                                                        .child(
                                                            clabels
                                                                .achievement_name(item.achievement),
                                                        ),
                                                )
                                                .child(status_tag),
                                        )
                                        .child(
                                            div()
                                                .w_full()
                                                .h(px(4.0))
                                                .rounded_full()
                                                .bg(colors.secondary)
                                                .overflow_hidden()
                                                .child(
                                                    div()
                                                        .h_full()
                                                        .w(relative(ratio))
                                                        .rounded_full()
                                                        .bg(if item.unlocked {
                                                            colors.primary
                                                        } else {
                                                            colors.muted_foreground.opacity(0.55)
                                                        }),
                                                ),
                                        )
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .justify_between()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(colors.muted_foreground)
                                                        .child(format!(
                                                            "{} / {}",
                                                            item.current, item.target
                                                        )),
                                                )
                                                .when_some(reward, |row, reward_text| {
                                                    row.child(
                                                        div()
                                                            .truncate()
                                                            .text_xs()
                                                            .text_color(colors.muted_foreground)
                                                            .child(reward_text),
                                                    )
                                                }),
                                        )
                                })),
                        ),
                )
            })
            .into_any_element(),
    )
}

/// Fallback static preview helper (primarily when `species == None` or in tests).
pub fn render_pet_preview_card(
    settings: &PetSettings,
    growth: &PetGrowthSnapshot,
    frame_tick: u32,
    labels: &PetLabels,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let colors = theme.colors;
    let is_dark = theme.is_dark();
    let rem_scale = f32::from(window.rem_size()) / 16.0;

    if settings.species == PetSpecies::None {
        return h_flex()
            .id("settings-pet-preview-off")
            .debug_selector(|| "settings-pet-preview-off".into())
            .h(px((52.0 * rem_scale).round()))
            .px_4()
            .items_center()
            .gap_3()
            .rounded_md()
            .border_1()
            .border_color(colors.border)
            .bg(colors.secondary.opacity(0.35))
            .child(
                div()
                    .w(px((14.0 * rem_scale).round()))
                    .h(px((14.0 * rem_scale).round()))
                    .child(crate::sprites::render_minimal_busy_indicator(
                        frame_tick,
                        colors.muted_foreground,
                    )),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(labels.species_none.clone()),
            )
            .into_any_element();
    }

    let species_name = labels.species_name(settings.species);
    let nickname = settings.display_nickname(species_name.as_ref()).to_string();
    let stage_name = labels.stage_name(growth.stage);

    let elapsed = frame_tick as f32 * 0.033;
    let idle_sprite = render_pet_canvas(PetSpriteParams {
        species: settings.species,
        stage: growth.stage,
        mood: growth.mood,
        motion: PetMotion::Idle,
        facing: PetFacing::Right,
        accessory: settings.accessory,
        is_dark_theme: is_dark,
        elapsed_secs: elapsed,
        frame_tick,
        ..PetSpriteParams::default()
    });
    let busy_sprite = render_pet_canvas(PetSpriteParams {
        species: settings.species,
        stage: growth.stage,
        mood: growth.mood,
        motion: PetMotion::Busy,
        facing: PetFacing::Right,
        accessory: settings.accessory,
        is_dark_theme: is_dark,
        elapsed_secs: elapsed,
        frame_tick: frame_tick.wrapping_mul(2),
        ..PetSpriteParams::default()
    });
    let celebrate_sprite = render_pet_canvas(PetSpriteParams {
        species: settings.species,
        stage: growth.stage,
        mood: growth.mood,
        motion: PetMotion::Celebrate,
        facing: PetFacing::Right,
        accessory: settings.accessory,
        is_dark_theme: is_dark,
        elapsed_secs: elapsed,
        frame_tick,
        ..PetSpriteParams::default()
    });

    h_flex()
        .id("settings-pet-preview-stage")
        .debug_selector(|| "settings-pet-preview-stage".into())
        .px_4()
        .py_3()
        .gap_4()
        .items_center()
        .justify_between()
        .rounded_md()
        .border_1()
        .border_color(colors.border)
        .bg(colors.secondary.opacity(0.35))
        .child(
            h_flex()
                .items_center()
                .gap_4()
                .child(
                    div()
                        .w(px((52.0 * rem_scale).round()))
                        .h(px((52.0 * rem_scale).round()))
                        .child(idle_sprite),
                )
                .child(
                    div()
                        .w(px((52.0 * rem_scale).round()))
                        .h(px((52.0 * rem_scale).round()))
                        .child(busy_sprite),
                )
                .child(
                    div()
                        .w(px((52.0 * rem_scale).round()))
                        .h(px((52.0 * rem_scale).round()))
                        .child(celebrate_sprite),
                ),
        )
        .child(
            v_flex()
                .items_end()
                .gap_0p5()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.foreground)
                        .child(format!("{nickname} · Lv.{} {stage_name}", growth.level)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(format!("{} XP", growth.total_xp)),
                ),
        )
        .into_any_element()
}

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Selectable as _, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, Context, Entity, FontWeight, MouseButton, Pixels, SharedString,
    Subscription, Window, div, px, relative,
};

use crate::controller::PetController;
use crate::model::{
    PetGrowthSnapshot, PetHabitatMode, PetLabels, PetMood, PetPreviewPose, PetSettings, PetSpecies,
    PetWeather,
};
use crate::physics::PetPhysicsState;
use crate::runtime::{PetFacing, PetMicroAction, PetMotion};
use crate::sprites::{PetSpriteParams, render_pet_canvas};

pub type PetCardActionFn = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct PetGrowthCardCallbacks {
    pub on_pet_click: PetCardActionFn,
    pub on_toggle_habitat: PetCardActionFn,
    pub on_open_settings: PetCardActionFn,
}

/// Independent Activity-page Pet Growth Card view observing `PetController`.
pub struct PetGrowthCardView {
    controller: Entity<PetController>,
    _subscription: Subscription,
}

impl PetGrowthCardView {
    pub fn new(controller: Entity<PetController>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&controller, |_, _, cx| cx.notify());
        Self {
            controller,
            _subscription: subscription,
        }
    }
}

impl Render for PetGrowthCardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ctrl = self.controller.read(cx);
        let controller_weak = self.controller.downgrade();

        let callbacks = PetGrowthCardCallbacks {
            on_pet_click: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| this.handle_click(cx)).ok();
                }
            }),
            on_toggle_habitat: Rc::new({
                let c = controller_weak.clone();
                move |_, cx| {
                    c.update(cx, |this, cx| this.toggle_habitat(cx)).ok();
                }
            }),
            on_open_settings: Rc::new({
                let c = controller_weak;
                move |_, cx| {
                    c.update(cx, |this, cx| this.open_settings(cx)).ok();
                }
            }),
        };

        render_pet_growth_card_with_physics(
            &ctrl.settings,
            &ctrl.growth,
            ctrl.runtime.motion,
            ctrl.runtime.micro_action,
            &ctrl.runtime.physics,
            ctrl.runtime.elapsed_secs,
            ctrl.runtime.anim_tick,
            &ctrl.labels,
            callbacks,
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
    stage_bounds: Option<Bounds<Pixels>>,
    ticker_running: bool,
    last_tick_at: Option<Instant>,
    last_render_at: Instant,
    _subscription: Subscription,
}

impl PetPreviewStageView {
    pub fn new(controller: Entity<PetController>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&controller, |this, _, cx| {
            this.ensure_ticker(cx);
            cx.notify();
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
            stage_bounds: None,
            ticker_running: false,
            last_tick_at: None,
            last_render_at: Instant::now(),
            _subscription: subscription,
        }
    }

    pub fn ensure_ticker(&mut self, cx: &mut Context<Self>) {
        if cfg!(test) || self.ticker_running {
            return;
        }
        if !self.controller.read(cx).settings.species.is_visible() {
            return;
        }
        self.ticker_running = true;
        self.last_tick_at = Some(Instant::now());
        cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let keep_going = view
                    .update(cx, |this, cx| {
                        if !this.controller.read(cx).settings.species.is_visible() {
                            this.ticker_running = false;
                            this.last_tick_at = None;
                            return false;
                        }
                        let now = Instant::now();
                        if now.saturating_duration_since(this.last_render_at)
                            > Duration::from_millis(300)
                        {
                            this.ticker_running = false;
                            this.last_tick_at = None;
                            return false;
                        }
                        let dt = this
                            .last_tick_at
                            .map(|prev| now.saturating_duration_since(prev).as_secs_f32())
                            .unwrap_or(0.016)
                            .clamp(0.004, 0.05);
                        this.last_tick_at = Some(now);
                        this.elapsed_secs += dt;
                        this.frame_tick = this.frame_tick.wrapping_add(1);
                        if this.transient_until.is_some_and(|u| now >= u) {
                            this.transient_until = None;
                            this.transient_motion = None;
                        }
                        let motion = this.effective_motion(now);
                        let sleeping = motion == PetMotion::Sleep;
                        let tail_speed = match motion {
                            PetMotion::Sleep => 1.1,
                            PetMotion::Celebrate
                            | PetMotion::ComboDelight
                            | PetMotion::Petted
                            | PetMotion::Rubbing => 11.5,
                            PetMotion::Busy => 10.5,
                            _ => 3.2,
                        };
                        let (tilt, nod, ear_l, ear_r) = match motion {
                            PetMotion::Petted | PetMotion::Rubbing => (0.08, 0.10, -0.32, -0.32),
                            PetMotion::Celebrate | PetMotion::ComboDelight => {
                                (0.0, -0.06, 0.16, 0.16)
                            }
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

    fn handle_stage_click(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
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
        self.ensure_ticker(cx);
        cx.notify();
    }
}

impl Render for PetPreviewStageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.last_render_at = Instant::now();
        self.ensure_ticker(cx);
        let ctrl = self.controller.read(cx);
        let settings = &ctrl.settings;
        let growth = &ctrl.growth;
        let labels = &ctrl.labels;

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
                move |_, _, cx| {
                    view.update(cx, |this, cx| this.handle_stage_click(cx)).ok();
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
                        {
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
                                .child(pose_btn(
                                    PetPreviewPose::Rainy,
                                    labels.preview_rain.clone(),
                                )),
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
    render_pet_growth_card_with_physics(
        settings,
        growth,
        motion,
        PetMicroAction::None,
        &PetPhysicsState::default(),
        frame_tick as f32 * 0.016,
        frame_tick,
        labels,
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
    labels: &PetLabels,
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
        ..PetSpriteParams::default()
    });

    let mood_tag = match growth.mood {
        PetMood::OnFire => Tag::primary().small().child(mood_name),
        PetMood::Chill => Tag::secondary().small().child(mood_name),
        PetMood::Sleepy | PetMood::Hibernate => Tag::secondary().outline().small().child(mood_name),
    };

    let on_pet_click = callbacks.on_pet_click;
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

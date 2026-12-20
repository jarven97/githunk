mod actions;

pub type EmbeddedBoundsHandle = std::rc::Rc<std::cell::Cell<Option<(f32, f32, f32, f32)>>>;

use web_time::{Duration, Instant};

use chrono::{Datelike, Local, Timelike};
use gpui_kit::{Context, EventEmitter, Task};

use crate::growth::compute_pet_growth;
use crate::model::{
    PetActivitySummary, PetFocusStatus, PetGrowthSnapshot, PetHabitatMode, PetSettings,
    PetWorkspaceContext,
};
use crate::overlay::compute_pet_floating_geometry;
use crate::runtime::{PetRuntimeState, SPEECH_BUBBLE_DURATION, is_weekend_weekday};

#[derive(Clone, Debug)]
pub enum PetControllerEvent {
    SettingsChanged(PetSettings),
    OpenGrowthCard,
    OpenSettings,
    OpenTerminal,
    /// The pointer entered or left the pet while it lives in a floating window.
    FloatingPointerOverChanged(bool),
}

const GREETING_CHECK_INTERVAL: Duration = Duration::from_secs(30);

/// Self-ticking Entity owning the pet's runtime physics & animation loop.
/// Only lightweight pet views observe this entity, so 60fps pet animation
/// never triggers a full main-window re-render.
pub struct PetController {
    pub settings: PetSettings,
    pub activity_summary: PetActivitySummary,
    pub growth: PetGrowthSnapshot,
    pub runtime: PetRuntimeState,
    pub window_size_px: (f32, f32),
    pub rem_scale: f32,
    pub cursor_px: Option<(f32, f32)>,
    pub modal_open: bool,
    ticker_task: Option<Task<()>>,
    ticker_interval: Option<Duration>,
    last_tick_at: Option<Instant>,
    last_roam_sync_at: Option<Instant>,
    last_greeting_check_at: Option<Instant>,
    floating_pointer_px: Option<(f32, f32)>,
    floating_pointer_over: bool,
    last_rub_bond_at: Option<Instant>,
    window_visible: bool,
    window_active: bool,
    card_revision: u64,
    embedded_bounds: EmbeddedBoundsHandle,
}

impl EventEmitter<PetControllerEvent> for PetController {}

impl PetController {
    pub fn new(settings: PetSettings, growth: PetGrowthSnapshot) -> Self {
        let mut runtime = PetRuntimeState::from_settings(&settings);
        let local_now = Local::now();
        runtime.sync_clock(
            local_now.hour(),
            local_now.minute(),
            is_weekend_weekday(local_now.weekday()),
        );
        Self {
            settings,
            activity_summary: PetActivitySummary::default(),
            growth,
            runtime,
            window_size_px: (1280.0, 800.0),
            rem_scale: 1.0,
            cursor_px: None,
            modal_open: false,
            ticker_task: None,
            ticker_interval: None,
            last_tick_at: None,
            last_roam_sync_at: None,
            last_greeting_check_at: None,
            floating_pointer_px: None,
            floating_pointer_over: false,
            last_rub_bond_at: None,
            window_visible: true,
            window_active: true,
            card_revision: 0,
            embedded_bounds: std::rc::Rc::new(std::cell::Cell::new(None)),
        }
    }

    pub fn set_embedded_bounds(&self, origin: (f32, f32), size: (f32, f32)) {
        if size.0 > 0.0 && size.1 > 0.0 {
            self.embedded_bounds
                .set(Some((origin.0, origin.1, size.0, size.1)));
        }
    }

    pub fn to_local_cursor(&self, pos: gpui_kit::Point<gpui_kit::Pixels>) -> (f32, f32) {
        let x = f32::from(pos.x);
        let y = f32::from(pos.y);
        if let Some((ox, oy, _, _)) = self.embedded_bounds.get() {
            (x - ox, y - oy)
        } else {
            (x, y)
        }
    }

    pub fn embedded_bounds_handle(&self) -> EmbeddedBoundsHandle {
        std::rc::Rc::clone(&self.embedded_bounds)
    }

    pub fn effective_window_size_from_bounds(
        embedded_bounds: Option<(f32, f32, f32, f32)>,
        window: &gpui_kit::Window,
    ) -> (f32, f32) {
        if let Some((_, _, w, h)) = embedded_bounds
            && w > 0.0
            && h > 0.0
        {
            return (w, h);
        }
        let viewport = window.viewport_size();
        (f32::from(viewport.width), f32::from(viewport.height))
    }

    pub fn effective_window_size(&self, window: &gpui_kit::Window) -> (f32, f32) {
        Self::effective_window_size_from_bounds(self.embedded_bounds.get(), window)
    }

    pub fn card_revision(&self) -> u64 {
        self.card_revision
    }

    fn bump_card_revision(&mut self) {
        self.card_revision = self.card_revision.wrapping_add(1);
    }

    fn maybe_check_time_greeting(&mut self, now: Instant) -> bool {
        if !self.window_visible
            || !self.window_active
            || self.modal_open
            || !self.settings.species.is_visible()
            || self.settings.quiet_mode
            || self.runtime.is_busy
            || self.runtime.dragging
            || self.growth.mood.is_sleep_state()
        {
            return false;
        }
        if self
            .last_greeting_check_at
            .is_some_and(|prev| now.saturating_duration_since(prev) < GREETING_CHECK_INTERVAL)
        {
            return false;
        }
        self.last_greeting_check_at = Some(now);
        let local_now = Local::now();
        let date_str = local_now.date_naive().format("%Y-%m-%d").to_string();
        self.runtime.maybe_trigger_routine_greeting(
            &date_str,
            local_now.hour(),
            local_now.minute(),
            is_weekend_weekday(local_now.weekday()),
            self.settings.daily_routine_enabled,
            self.growth.mood,
            now,
        )
    }

    pub fn is_window_visible(&self) -> bool {
        self.window_visible
    }

    pub fn is_window_active(&self) -> bool {
        self.window_active
    }

    pub fn effective_tick_interval(&self) -> Option<Duration> {
        if !self.window_visible {
            return None;
        }
        if !self.window_active {
            // Freeze ambient pet animations (weather, wander, scenes) to 0% CPU
            // while the app is unfocused; keep active ticks for direct interactions,
            // physics settling, speech bubble expiry, or 1s ticks for a running focus timer.
            if let Some(interval) = self.runtime.unfocused_interaction_tick_interval() {
                return Some(interval);
            }
            if self.runtime.speech_bubble.is_some() {
                return Some(Duration::from_millis(250));
            }
            if self.runtime.focus.status == PetFocusStatus::Running {
                return Some(crate::runtime::IDLE_TICK_INTERVAL);
            }
            return None;
        }
        self.runtime.desired_tick_interval(self.settings.species)
    }

    pub fn set_window_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.window_visible == visible {
            return;
        }
        self.window_visible = visible;
        if !visible {
            self.ticker_task = None;
            self.ticker_interval = None;
            self.last_tick_at = None;
            if !self.runtime.is_pointer_tracking() {
                self.cursor_px = None;
                self.runtime.physics.clear_cursor_attention();
                self.clear_floating_pointer(cx);
            }
            return;
        }
        self.last_tick_at = Some(Instant::now());
        self.ensure_ticker(cx);
        cx.notify();
    }

    pub fn set_window_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.window_active == active {
            return;
        }
        self.window_active = active;
        if !active {
            if !self.runtime.is_pointer_tracking() {
                self.cursor_px = None;
                self.runtime.physics.clear_cursor_attention();
                self.clear_floating_pointer(cx);
            }
            self.ensure_ticker(cx);
            return;
        }
        self.last_tick_at = Some(Instant::now());
        self.ensure_ticker(cx);
        cx.notify();
    }

    pub fn floating_pointer_over(&self) -> bool {
        self.floating_pointer_over
    }

    pub fn floating_pointer_px(&self) -> Option<(f32, f32)> {
        self.floating_pointer_px
    }

    /// Records the pointer position in main-window coordinates so the floating
    /// pet window only captures the mouse while the pointer is over the pet.
    pub fn update_floating_pointer(&mut self, cursor_main: (f32, f32), cx: &mut Context<Self>) {
        self.floating_pointer_px = Some(cursor_main);
        if !self.floating_pointer_over && !self.runtime.is_pointer_tracking() {
            let scale = self.rem_scale.clamp(0.5, 4.0);
            let pet_w = (crate::runtime::ROAM_PET_BASE_W_PX * scale)
                .round()
                .max(1.0);
            let pet_h = (crate::runtime::ROAM_PET_BASE_H_PX * scale)
                .round()
                .max(1.0);
            let win_w = (crate::overlay::FLOATING_PET_WINDOW_BASE_W_PX * scale)
                .round()
                .max(pet_w);
            let win_h = (crate::overlay::FLOATING_PET_WINDOW_BASE_H_PX * scale)
                .round()
                .max(pet_h);
            let (pet_main_x, pet_main_y) = self
                .runtime
                .clamped_pixel_pos(self.window_size_px, (pet_w, pet_h));
            let (x, y) = cursor_main;
            if x < pet_main_x - win_w
                || x > pet_main_x + pet_w + win_w
                || y < pet_main_y - win_h
                || y > pet_main_y + pet_h + win_h
            {
                return;
            }
        }
        self.refresh_floating_pointer_over(cx);
    }

    pub fn clear_floating_pointer(&mut self, cx: &mut Context<Self>) {
        self.floating_pointer_px = None;
        self.refresh_floating_pointer_over(cx);
    }

    /// Re-evaluates hover after the pet moved under a stationary pointer.
    pub fn refresh_floating_pointer_over(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let over = self.runtime.is_pointer_tracking()
            || self.floating_pointer_px.is_some_and(|(x, y)| {
                let g = compute_pet_floating_geometry(
                    &self.runtime,
                    self.window_size_px,
                    self.rem_scale,
                );
                let over_pet = x >= g.pet_main_x
                    && x < g.pet_main_x + g.pet_w
                    && y >= g.pet_main_y
                    && y < g.pet_main_y + g.pet_h;
                let over_bubble = self.runtime.active_bubble_action(now).is_some()
                    && x >= g.win_origin_x
                    && x < g.win_origin_x + g.win_w
                    && if g.pet_main_y < 72.0 {
                        y >= g.pet_main_y + g.pet_h && y < g.win_origin_y + g.win_h
                    } else {
                        y >= g.win_origin_y && y < g.pet_main_y
                    };
                over_pet || over_bubble
            });
        if over != self.floating_pointer_over {
            self.floating_pointer_over = over;
            cx.emit(PetControllerEvent::FloatingPointerOverChanged(over));
            if !self.runtime.is_pointer_tracking() {
                self.handle_hover_change(over, cx);
            }
        }
    }

    pub fn sync_viewport(
        &mut self,
        window_size_px: (f32, f32),
        rem_scale: f32,
        cx: &mut Context<Self>,
    ) {
        let size_changed = (self.window_size_px.0 - window_size_px.0).abs() > 0.5
            || (self.window_size_px.1 - window_size_px.1).abs() > 0.5;
        let rem_changed = (self.rem_scale - rem_scale).abs() > 0.001;
        if !size_changed && !rem_changed {
            return;
        }
        self.window_size_px = window_size_px;
        self.rem_scale = rem_scale;
        if self.settings.species.is_visible() && self.runtime.habitat == PetHabitatMode::FreeRoam {
            self.refresh_floating_pointer_over(cx);
            cx.notify();
        }
    }

    pub fn sync_settings(&mut self, next: PetSettings, cx: &mut Context<Self>) {
        let now = Instant::now();
        let habitat_changed = self.settings.habitat != next.habitat;
        let weather_changed = self.settings.weather_mode != next.weather_mode;
        let species_changed = self.settings.species != next.species;
        let changed = self.settings != next;
        self.settings = next.clone();
        self.runtime.reduced_motion = next.reduced_motion;
        self.runtime.quiet_mode = next.quiet_mode;
        self.runtime.daily_routine_enabled = next.daily_routine_enabled;
        if !next.daily_routine_enabled
            && !self.runtime.routine_manual
            && self.runtime.active_routine.is_some()
        {
            self.runtime.clear_routine();
            self.runtime.motion = self.runtime.resolve_motion(self.growth.mood, now);
        }
        self.runtime.bond_tier = next.bond.tier();

        if habitat_changed {
            self.runtime
                .set_habitat(next.habitat, self.growth.mood, now);
        }
        if weather_changed {
            self.runtime.sync_weather_mode(next.weather_mode, now);
        }
        if !next.allow_wander {
            self.runtime.target_norm = None;
            self.runtime.next_wander_at = None;
        }
        if next.species.is_visible() {
            self.ensure_ticker(cx);
        }
        if changed || species_changed || habitat_changed || weather_changed {
            self.bump_card_revision();
            cx.notify();
        }
    }

    pub fn set_growth(&mut self, growth: PetGrowthSnapshot, cx: &mut Context<Self>) {
        if self.growth == growth {
            return;
        }
        self.growth = growth;
        let now = Instant::now();
        self.runtime.motion = self.runtime.resolve_motion(self.growth.mood, now);
        self.bump_card_revision();
        cx.notify();
    }

    pub fn refresh_locale(&mut self, cx: &mut Context<Self>) {
        self.bump_card_revision();
        cx.notify();
    }

    pub fn set_activity_summary(&mut self, summary: PetActivitySummary, cx: &mut Context<Self>) {
        if self.activity_summary == summary {
            return;
        }
        self.activity_summary = summary;
        self.bump_card_revision();
        cx.notify();
    }

    pub fn sync_workspace_context(
        &mut self,
        workspace: PetWorkspaceContext,
        cx: &mut Context<Self>,
    ) {
        let now = Instant::now();
        if self
            .runtime
            .sync_workspace_context(workspace, &self.settings, self.growth.mood, now)
        {
            if self.effective_tick_interval().is_some() {
                self.ensure_ticker(cx);
            }
            cx.notify();
        }
    }

    pub fn notify_typing_pulse(&mut self, cx: &mut Context<Self>) {
        if !self.settings.species.is_visible() {
            return;
        }
        let now = Instant::now();
        if self
            .runtime
            .notify_typing_pulse(&self.settings, self.growth.mood, now)
        {
            self.ensure_ticker(cx);
            cx.notify();
        }
    }

    pub fn trigger_commit_with_summary(&mut self, summary: &str, cx: &mut Context<Self>) {
        if !self.settings.species.is_visible() {
            return;
        }
        let now = Instant::now();
        self.runtime
            .trigger_commit_with_summary(summary, self.growth.mood, now);
        self.ensure_ticker(cx);
        cx.notify();
    }

    /// Synchronizes window geometry, modal flag, and busy status using dirty checks
    /// so calling this during parent render never causes redundant notifications.
    pub fn sync_window_and_busy(
        &mut self,
        window_size_px: (f32, f32),
        rem_scale: f32,
        is_busy: bool,
        busy_label: Option<String>,
        modal_open: bool,
        cx: &mut Context<Self>,
    ) {
        let now = Instant::now();
        let prev_motion = self.runtime.motion;
        let prev_busy = self.runtime.is_busy;
        let expected_label = if is_busy { busy_label.as_deref() } else { None };
        let label_changed = self.runtime.busy_label.as_deref() != expected_label;
        let prev_window_size = self.window_size_px;
        let prev_rem_scale = self.rem_scale;
        let prev_modal_open = self.modal_open;
        let mut cursor_chase_cancelled = false;

        self.window_size_px = window_size_px;
        self.rem_scale = rem_scale;
        self.modal_open = modal_open;
        if modal_open && self.runtime.cursor_chase {
            self.runtime.cursor_chase = false;
            self.runtime.cursor_chase_until = None;
            self.runtime.cursor_chase_moving = false;
            cursor_chase_cancelled = true;
        }
        self.runtime
            .sync_busy(is_busy, busy_label, self.growth.mood, now);
        self.runtime
            .sync_weather_mode(self.settings.weather_mode, now);

        let greeted = self.maybe_check_time_greeting(now);

        if self.effective_tick_interval().is_some() {
            self.ensure_ticker(cx);
        }

        let roam_visible =
            self.settings.species.is_visible() && self.runtime.habitat == PetHabitatMode::FreeRoam;
        let window_size_changed = ((prev_window_size.0 - window_size_px.0).abs() > 0.5
            || (prev_window_size.1 - window_size_px.1).abs() > 0.5)
            && roam_visible;
        let rem_scale_changed = (prev_rem_scale - rem_scale).abs() > 0.001 && roam_visible;

        if prev_motion != self.runtime.motion
            || prev_busy != self.runtime.is_busy
            || label_changed
            || prev_modal_open != self.modal_open
            || cursor_chase_cancelled
            || greeted
            || window_size_changed
            || rem_scale_changed
        {
            cx.notify();
        }
    }

    pub fn ensure_ticker(&mut self, cx: &mut Context<Self>) {
        if cfg!(test) {
            return;
        }
        let Some(desired) = self.effective_tick_interval() else {
            self.ticker_task = None;
            self.ticker_interval = None;
            self.last_tick_at = None;
            return;
        };
        // If already ticking at least as fast as desired, keep the current loop.
        // If currently sleeping on a slower interval (e.g. 1000ms idle sleep) and
        // an interaction now needs 33ms active ticks, cancel the slow sleep right
        // away so animations start immediately without a 1-second stutter.
        if self.ticker_task.is_some()
            && self
                .ticker_interval
                .is_some_and(|current| current <= desired)
        {
            return;
        }
        self.ticker_interval = Some(desired);
        self.last_tick_at = Some(Instant::now());
        self.ticker_task = Some(cx.spawn(async move |ctrl, cx| {
            let mut next_deadline = Instant::now();
            let mut prev_interval: Option<Duration> = None;
            loop {
                let next_sleep = ctrl
                    .update(cx, |this, _| {
                        let next = this.effective_tick_interval();
                        this.ticker_interval = next;
                        next
                    })
                    .ok()
                    .flatten();
                let Some(sleep_dur) = next_sleep else {
                    let _ = ctrl.update(cx, |this, _| {
                        this.ticker_task = None;
                        this.ticker_interval = None;
                        this.last_tick_at = None;
                    });
                    break;
                };
                let now_before_sleep = Instant::now();
                if prev_interval != Some(sleep_dur) || now_before_sleep >= next_deadline + sleep_dur
                {
                    next_deadline = now_before_sleep + sleep_dur;
                } else {
                    next_deadline += sleep_dur;
                }
                prev_interval = Some(sleep_dur);
                let wait = next_deadline.saturating_duration_since(now_before_sleep);
                if !wait.is_zero() {
                    cx.background_executor().timer(wait).await;
                }
                let keep_going = ctrl
                    .update(cx, |this, cx| {
                        if this.effective_tick_interval().is_none() {
                            this.ticker_task = None;
                            this.ticker_interval = None;
                            this.last_tick_at = None;
                            return false;
                        }
                        let now = Instant::now();
                        let dt = this
                            .last_tick_at
                            .map(|prev| now.saturating_duration_since(prev).as_secs_f32())
                            .unwrap_or(sleep_dur.as_secs_f32());
                        this.last_tick_at = Some(now);
                        let prev_motion = this.runtime.motion;
                        let prev_micro = this.runtime.micro_action;
                        let prev_weather = this.runtime.weather;
                        let prev_scene = this.runtime.active_scene;
                        let prev_routine = this.runtime.active_routine;
                        let prev_had_bubble = this.runtime.speech_bubble.is_some();
                        let prev_had_toy = this.runtime.active_toy.is_some();
                        let prev_had_treat = this.runtime.active_treat.is_some();
                        let prev_had_rainbow = this.runtime.rainbow_until.is_some();
                        let prev_focus_secs = this.runtime.focus.remaining_secs.ceil() as u32;
                        let prev_focus_status = this.runtime.focus.status;
                        let prev_animating = this.runtime.is_visually_animating();

                        let pos_changed = this.runtime.step(
                            dt,
                            this.window_size_px,
                            this.rem_scale,
                            &this.settings,
                            this.growth.mood,
                            this.cursor_px,
                            this.modal_open,
                            now,
                        );
                        this.maybe_check_time_greeting(now);
                        let mut focus_completed = false;
                        if let Some(mins) = this.runtime.pending_focus_completed_minutes.take() {
                            focus_completed = true;
                            let today = Local::now().date_naive();
                            let today_str = today.format("%Y-%m-%d").to_string();
                            this.settings.journal.record_focus_minutes(mins, &today_str);
                            this.settings.bond.record_focus_completed();
                            this.settings.bond.add_points(15, &today_str);
                            this.growth =
                                compute_pet_growth(&this.activity_summary, &this.settings, today);
                            this.settings.merge_unlocks(&this.growth);
                            this.bump_card_revision();
                            if !this.settings.quiet_mode {
                                this.runtime.set_speech_bubble(
                                    crate::tr("pet.focus.done_bubble").to_string(),
                                    SPEECH_BUBBLE_DURATION,
                                    None,
                                    now,
                                );
                            }
                            cx.emit(PetControllerEvent::SettingsChanged(this.settings.clone()));
                        }
                        if pos_changed {
                            this.settings.roam_pos = this.runtime.pos_norm;
                            let due_sync = this.last_roam_sync_at.is_none_or(|prev| {
                                now.saturating_duration_since(prev) >= Duration::from_secs(2)
                            });
                            if due_sync {
                                this.last_roam_sync_at = Some(now);
                                cx.emit(PetControllerEvent::SettingsChanged(this.settings.clone()));
                            }
                        }

                        let now_animating = this.runtime.is_visually_animating();
                        let now_focus_secs = this.runtime.focus.remaining_secs.ceil() as u32;
                        let should_notify = pos_changed
                            || focus_completed
                            || now_focus_secs != prev_focus_secs
                            || this.runtime.focus.status != prev_focus_status
                            || prev_animating
                            || now_animating
                            || prev_motion != this.runtime.motion
                            || prev_micro != this.runtime.micro_action
                            || prev_weather != this.runtime.weather
                            || prev_scene != this.runtime.active_scene
                            || prev_routine != this.runtime.active_routine
                            || prev_had_bubble != this.runtime.speech_bubble.is_some()
                            || prev_had_toy != this.runtime.active_toy.is_some()
                            || prev_had_treat != this.runtime.active_treat.is_some()
                            || prev_had_rainbow != this.runtime.rainbow_until.is_some();
                        if should_notify {
                            cx.notify();
                        }
                        if this.effective_tick_interval().is_none() {
                            this.ticker_task = None;
                            this.ticker_interval = None;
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
        }));
    }
}

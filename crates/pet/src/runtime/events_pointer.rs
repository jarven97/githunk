use crate::model::{
    PetFocusStatus, PetGitEvent, PetHabitatMode, PetMood, PetRepoAlertState, PetReviewVerdict,
    PetSettings, PetSpecies, PetWanderZone, PetWeather, PetWeatherMode, PetWorkspaceContext,
};
use web_time::{Duration, Instant};

use super::*;

impl PetRuntimeState {
    pub fn trigger_git_event(
        &mut self,
        event: PetGitEvent,
        message: Option<String>,
        mood: PetMood,
        now: Instant,
    ) {
        self.micro_action = PetMicroAction::None;
        match event {
            PetGitEvent::CommitSuccess
            | PetGitEvent::PushSuccess
            | PetGitEvent::MergeSuccess
            | PetGitEvent::StashSaved
            | PetGitEvent::TagCreated => {
                self.clear_scene();
                let dur = if event == PetGitEvent::TagCreated {
                    Duration::from_millis(2_000)
                } else {
                    CELEBRATE_DURATION
                };
                self.transient_motion = Some((PetMotion::Celebrate, now + dur));
                self.physics.trigger_jump(
                    if event == PetGitEvent::PushSuccess || event == PetGitEvent::TagCreated {
                        1.55
                    } else {
                        1.25
                    },
                );
            }
            PetGitEvent::PullUpdated | PetGitEvent::BranchSwitched => {
                self.clear_scene();
                self.transient_motion = Some((PetMotion::Petted, now + Duration::from_millis(950)));
                self.physics.trigger_jump(0.85);
                self.physics.trigger_ear_twitch(true);
                self.physics.trigger_ear_twitch(false);
            }
            PetGitEvent::MergeConflict | PetGitEvent::OperationFailed => {
                self.transient_motion = Some((PetMotion::Stumble, now + STUMBLE_DURATION));
                self.physics.trigger_startle();
            }
            PetGitEvent::LevelUpOrUnlock => {
                self.clear_scene();
                self.transient_motion = Some((PetMotion::LevelUp, now + LEVEL_UP_DURATION));
                self.physics.trigger_jump(1.75);
            }
            PetGitEvent::ConflictResolved
            | PetGitEvent::RebaseSuccess
            | PetGitEvent::ReviewAllViewed => {
                self.clear_scene();
                self.transient_motion =
                    Some((PetMotion::Celebrate, now + Duration::from_millis(1_800)));
                self.physics.trigger_jump(1.45);
            }
            PetGitEvent::CherryPickSuccess
            | PetGitEvent::RevertSuccess
            | PetGitEvent::BisectFound => {
                self.clear_scene();
                self.transient_motion = Some((PetMotion::Celebrate, now + CELEBRATE_DURATION));
                self.physics.trigger_jump(1.30);
            }
            PetGitEvent::ReviewSubmitted(verdict) => {
                self.clear_scene();
                match verdict {
                    PetReviewVerdict::Approved => {
                        self.transient_motion =
                            Some((PetMotion::Celebrate, now + CELEBRATE_DURATION));
                        self.lgtm_stamp_until = Some(now + LGTM_STAMP_DURATION);
                        self.physics.trigger_jump(1.25);
                    }
                    PetReviewVerdict::ChangesRequested | PetReviewVerdict::Commented => {
                        self.transient_motion =
                            Some((PetMotion::Petted, now + Duration::from_millis(1_100)));
                        self.physics.trigger_ear_twitch(true);
                    }
                }
            }
            PetGitEvent::BisectMarked
            | PetGitEvent::StashPopped
            | PetGitEvent::WorktreeSwitched
            | PetGitEvent::SubmoduleEntered
            | PetGitEvent::RepoOpened
            | PetGitEvent::OperationAborted => {
                self.clear_scene();
                self.transient_motion =
                    Some((PetMotion::Petted, now + Duration::from_millis(1_050)));
                self.physics.trigger_jump(0.75);
                self.physics.trigger_ear_twitch(false);
            }
            PetGitEvent::HardResetCompleted => {
                self.clear_scene();
                self.transient_motion = Some((PetMotion::Stumble, now + STUMBLE_DURATION));
                self.physics.trigger_startle();
            }
            PetGitEvent::TerminalCommandFinished => {
                self.clear_scene();
                self.transient_motion = Some((PetMotion::Alert, now + ALERT_DURATION));
                self.physics.trigger_jump(0.95);
                self.physics.trigger_ear_twitch(true);
                self.physics.trigger_ear_twitch(false);
            }
        }
        if self.weather_mode == PetWeatherMode::Auto {
            match event {
                PetGitEvent::PushSuccess | PetGitEvent::ReviewAllViewed => {
                    self.recent_positive_until = Some(now + Duration::from_secs(180));
                    self.consecutive_failures = 0;
                    if matches!(self.weather, PetWeather::Rainy | PetWeather::Thunder) {
                        self.weather = PetWeather::Sunny;
                        self.auto_weather_override = false;
                    }
                    if !self.quiet_mode && !self.reduced_motion && self.next_f32() < 0.20 {
                        self.rainbow_until = Some(now + RAINBOW_DURATION);
                    }
                }
                PetGitEvent::MergeConflict => {
                    self.consecutive_failures = self.consecutive_failures.saturating_add(1);
                    self.weather = PetWeather::Rainy;
                    self.auto_weather_override = true;
                }
                PetGitEvent::OperationFailed => {
                    self.consecutive_failures = self.consecutive_failures.saturating_add(1);
                    if self.consecutive_failures >= 2 {
                        self.weather = PetWeather::Rainy;
                        self.auto_weather_override = true;
                    }
                }
                PetGitEvent::ConflictResolved => {
                    self.consecutive_failures = 0;
                    self.recent_positive_until = Some(now + Duration::from_secs(180));
                    if self.auto_weather_override || self.weather == PetWeather::Rainy {
                        self.weather = PetWeather::Sunny;
                        self.auto_weather_override = false;
                        self.trigger_rainbow(RAINBOW_DURATION, now);
                    }
                }
                PetGitEvent::CommitSuccess
                | PetGitEvent::MergeSuccess
                | PetGitEvent::RebaseSuccess => {
                    self.consecutive_failures = 0;
                    if self.auto_weather_override {
                        self.weather = PetWeather::Sunny;
                        self.auto_weather_override = false;
                    }
                }
                _ => {}
            }
        }
        if let Some(msg) = message
            && !self.quiet_mode
        {
            let action = (event == PetGitEvent::TerminalCommandFinished)
                .then_some(PetBubbleAction::OpenTerminal);
            self.set_speech_bubble(msg, SPEECH_BUBBLE_DURATION, action, now);
        }
        self.motion = self.resolve_motion(mood, now);
    }

    pub fn conventional_commit_message(summary: &str, fallback: &str) -> String {
        let lower = summary.trim_start().to_ascii_lowercase();
        let has_prefix = |kind: &str| {
            lower
                .strip_prefix(kind)
                .is_some_and(|rest| rest.starts_with(':') || rest.starts_with('('))
        };
        if has_prefix("feat") {
            rust_i18n::t!("pet.commit.feat").into_owned()
        } else if has_prefix("fix") {
            rust_i18n::t!("pet.commit.fix").into_owned()
        } else if has_prefix("refactor") {
            rust_i18n::t!("pet.commit.refactor").into_owned()
        } else if has_prefix("docs") {
            rust_i18n::t!("pet.commit.docs").into_owned()
        } else if has_prefix("chore") {
            rust_i18n::t!("pet.commit.chore").into_owned()
        } else {
            fallback.to_owned()
        }
    }

    pub fn trigger_commit_with_summary(&mut self, summary: &str, mood: PetMood, now: Instant) {
        let fallback = rust_i18n::t!("pet.event.commit");
        let msg = Self::conventional_commit_message(summary, fallback.as_ref());
        self.trigger_git_event(PetGitEvent::CommitSuccess, Some(msg), mood, now);
    }

    pub fn notify_typing_pulse(
        &mut self,
        settings: &PetSettings,
        mood: PetMood,
        now: Instant,
    ) -> bool {
        if !settings.typing_accompaniment || self.is_busy || self.dragging || mood.is_sleep_state()
        {
            return false;
        }
        if self
            .last_typing_pulse_at
            .is_some_and(|prev| now.saturating_duration_since(prev) < TYPING_THROTTLE)
        {
            return false;
        }
        self.last_typing_pulse_at = Some(now);
        self.typing_until = Some(now + TYPING_DURATION);
        self.micro_action = PetMicroAction::None;
        self.physics.head_nod.impulse(1.8);
        self.motion = self.resolve_motion(mood, now);
        true
    }

    pub fn sync_workspace_context(
        &mut self,
        next: PetWorkspaceContext,
        settings: &PetSettings,
        mood: PetMood,
        now: Instant,
    ) -> bool {
        let prev = std::mem::replace(&mut self.workspace, next.clone());
        if prev == next {
            return false;
        }
        if settings.workspace_awareness && !self.quiet_mode && !self.is_busy {
            let same_repo = !prev.repo_name.is_empty() && prev.repo_name == next.repo_name;
            if same_repo
                && prev.dirty_count > 0
                && next.dirty_count == 0
                && next.alert_state == PetRepoAlertState::Normal
                && self.active_speech_bubble(now).is_none()
            {
                self.set_speech_bubble(
                    rust_i18n::t!("pet.workspace_clean").into_owned(),
                    SPEECH_BUBBLE_DURATION,
                    None,
                    now,
                );
            } else if next.dirty_count >= DIRTY_REMIND_THRESHOLD
                && next.alert_state == PetRepoAlertState::Normal
                && !mood.is_sleep_state()
                && self.active_speech_bubble(now).is_none()
            {
                let cooldown_ok = self.last_dirty_remind.as_ref().is_none_or(|(repo, at)| {
                    repo != &next.repo_name
                        || now.saturating_duration_since(*at) >= DIRTY_REMIND_COOLDOWN
                });
                if cooldown_ok {
                    self.last_dirty_remind = Some((next.repo_name, now));
                    self.set_speech_bubble(
                        rust_i18n::t!("pet.dirty_backlog_reminder").into_owned(),
                        SPEECH_BUBBLE_DURATION,
                        None,
                        now,
                    );
                }
            }
        }
        self.motion = self.resolve_motion(mood, now);
        true
    }

    pub fn show_lgtm_stamp(&self, now: Instant) -> bool {
        self.lgtm_stamp_until.is_some_and(|until| now < until)
    }

    pub fn set_habitat(&mut self, habitat: PetHabitatMode, mood: PetMood, now: Instant) {
        self.habitat = habitat;
        self.dragging = false;
        self.pressed_in_dock = false;
        self.drag_origin_px = None;
        self.drag_moved_past_threshold = false;
        self.hovering_dock_zone = false;
        self.target_norm = None;
        self.dock_target_norm = None;
        self.perimeter_lap = None;
        self.edge_perch = None;
        self.active_toy = None;
        self.cursor_chase = false;
        self.cursor_chase_until = None;
        self.cursor_chase_moving = false;
        self.toss_vx_px = 0.0;
        self.micro_action = PetMicroAction::None;
        self.physics.clear_drag_tracking();
        if habitat == PetHabitatMode::FreeRoam {
            self.schedule_next_wander(mood, now);
            self.schedule_next_micro(mood, now);
        } else {
            self.next_wander_at = None;
            self.clear_scene();
            self.facing = PetFacing::Right;
        }
        self.motion = self.resolve_motion(mood, now);
    }

    pub fn begin_docked_press(&mut self, origin_px: (f32, f32)) {
        self.pressed_in_dock = true;
        self.dragging = false;
        self.edge_perch = None;
        self.drag_origin_px = Some(origin_px);
        self.drag_moved_past_threshold = false;
        self.hovering_dock_zone = false;
        self.toss_vx_px = 0.0;
        self.last_drag_sample = Some((origin_px.0, Instant::now()));
        self.last_drag_vx_px = 0.0;
    }

    pub fn begin_roam_press(&mut self, origin_px: (f32, f32)) {
        self.pressed_in_dock = false;
        self.dragging = false;
        self.edge_perch = None;
        self.drag_origin_px = Some(origin_px);
        self.drag_moved_past_threshold = false;
        self.target_norm = None;
        self.perimeter_lap = None;
        self.active_toy = None;
        self.cursor_chase = false;
        self.cursor_chase_until = None;
        self.cursor_chase_moving = false;
        self.toss_vx_px = 0.0;
        self.last_drag_sample = Some((origin_px.0, Instant::now()));
        self.last_drag_vx_px = 0.0;
        self.micro_action = PetMicroAction::None;
    }

    pub fn is_pointer_tracking(&self) -> bool {
        self.pressed_in_dock || self.dragging || self.drag_origin_px.is_some()
    }

    /// Updates drag state on mouse move. Returns `true` if state changed and should repaint.
    pub fn update_pointer_move(
        &mut self,
        cursor_px: (f32, f32),
        window_size_px: (f32, f32),
        mood: PetMood,
        now: Instant,
    ) -> bool {
        let Some(origin) = self.drag_origin_px else {
            return false;
        };
        let dx = cursor_px.0 - origin.0;
        let dy = cursor_px.1 - origin.1;
        let dist = (dx * dx + dy * dy).sqrt();

        if self.pressed_in_dock && !self.dragging {
            if dist < DOCK_DRAG_OUT_THRESHOLD_PX {
                return false;
            }
            self.habitat = PetHabitatMode::FreeRoam;
            self.pressed_in_dock = false;
            self.dragging = true;
            self.drag_moved_past_threshold = true;
            self.target_norm = None;
            self.active_toy = None;
            self.clear_scene();
        } else if !self.dragging {
            if dist < 4.0 {
                return false;
            }
            self.dragging = true;
            self.drag_moved_past_threshold = true;
            self.target_norm = None;
            self.active_toy = None;
            self.clear_scene();
        }

        if self.dragging {
            let mut sample_dt = 0.016f32;
            if let Some((prev_x, prev_at)) = self.last_drag_sample {
                let dt_s = now.saturating_duration_since(prev_at).as_secs_f32();
                if dt_s >= 0.002 {
                    sample_dt = dt_s.min(0.1);
                    let raw_vx = ((cursor_px.0 - prev_x) / dt_s).clamp(-900.0, 900.0);
                    self.last_drag_vx_px = self.last_drag_vx_px * 0.45 + raw_vx * 0.55;
                    self.last_drag_sample = Some((cursor_px.0, now));
                }
            } else {
                self.last_drag_sample = Some((cursor_px.0, now));
            }
            self.physics.record_drag_cursor_x(cursor_px.0, sample_dt);
            let new_norm = Self::pixel_to_norm(cursor_px, window_size_px);
            if (new_norm.0 - self.pos_norm.0).abs() > 0.002 {
                self.facing = if new_norm.0 < self.pos_norm.0 {
                    PetFacing::Left
                } else {
                    PetFacing::Right
                };
            }
            self.pos_norm = new_norm;
            let dist_from_bottom = (window_size_px.1 - cursor_px.1).max(0.0);
            self.hovering_dock_zone = dist_from_bottom < DOCK_SNAP_BOTTOM_PX;
            self.motion = self.resolve_motion(mood, now);
            return true;
        }

        false
    }

    /// Updates cursor look-at and head-rubbing when not dragging.
    /// Returns `true` if head-rubbing just triggered (so caller may attach a sweet bubble).
    pub fn update_roam_cursor_attention(
        &mut self,
        cursor_px: Option<(f32, f32)>,
        window_size_px: (f32, f32),
        rem_scale: f32,
        mood: PetMood,
        now: Instant,
    ) -> bool {
        if self.habitat != PetHabitatMode::FreeRoam || self.dragging {
            return false;
        }
        let pet_size = (
            ROAM_PET_BASE_W_PX * rem_scale,
            ROAM_PET_BASE_H_PX * rem_scale,
        );
        let (left, top) = self.clamped_pixel_pos(window_size_px, pet_size);
        let center = (left + pet_size.0 * 0.5, top + pet_size.1 * 0.5);
        let sleeping = matches!(
            self.motion,
            PetMotion::Sleep | PetMotion::NightSleep | PetMotion::BeachSunbathe
        );
        let activated = self
            .physics
            .update_cursor_attention(cursor_px, center, pet_size, sleeping);
        self.motion = self.resolve_motion(mood, now);
        activated
    }

    pub fn finish_pointer_up(
        &mut self,
        cursor_px: (f32, f32),
        window_size_px: (f32, f32),
        mood: PetMood,
        now: Instant,
    ) -> PetPointerReleaseOutcome {
        if !self.is_pointer_tracking() {
            return PetPointerReleaseOutcome::None;
        }
        let was_dragging = self.dragging;
        let moved = self.drag_moved_past_threshold;
        self.dragging = false;
        self.pressed_in_dock = false;
        self.drag_origin_px = None;
        self.drag_moved_past_threshold = false;
        self.physics.clear_drag_tracking();

        if !was_dragging && !moved {
            self.hovering_dock_zone = false;
            self.motion = self.resolve_motion(mood, now);
            return PetPointerReleaseOutcome::Clicked;
        }

        let dist_from_bottom = (window_size_px.1 - cursor_px.1).max(0.0);
        let snap_to_dock = self.hovering_dock_zone || dist_from_bottom < DOCK_SNAP_BOTTOM_PX;
        self.hovering_dock_zone = false;

        let release_vx = self.last_drag_vx_px;
        self.last_drag_sample = None;
        self.last_drag_vx_px = 0.0;
        if snap_to_dock {
            self.habitat = PetHabitatMode::Docked;
            self.target_norm = None;
            self.edge_perch = None;
            self.next_wander_at = None;
            self.active_toy = None;
            self.toss_vx_px = 0.0;
            self.clear_scene();
            self.facing = PetFacing::Right;
            self.physics.trigger_drop_bounce();
            self.motion = self.resolve_motion(mood, now);
            PetPointerReleaseOutcome::DockedInStatusBar
        } else {
            self.habitat = PetHabitatMode::FreeRoam;
            self.pos_norm = Self::pixel_to_norm(cursor_px, window_size_px);
            self.target_norm = None;
            let pet_size = (ROAM_PET_BASE_W_PX, ROAM_PET_BASE_H_PX);
            let (min_x, max_x, _, _) = Self::safe_area_px(window_size_px, pet_size);
            let target_left = (cursor_px.0 - pet_size.0 * 0.5).clamp(min_x, max_x);
            if target_left - min_x <= 8.0 {
                self.pos_norm.0 = 0.0;
                self.edge_perch = Some(PetFacing::Right);
                self.facing = PetFacing::Right;
                self.toss_vx_px = 0.0;
            } else if max_x - target_left <= 8.0 {
                self.pos_norm.0 = 1.0;
                self.edge_perch = Some(PetFacing::Left);
                self.facing = PetFacing::Left;
                self.toss_vx_px = 0.0;
            } else {
                self.edge_perch = None;
                if release_vx.abs() >= 140.0 {
                    self.toss_vx_px = (release_vx * 0.55).clamp(-420.0, 420.0);
                } else {
                    self.toss_vx_px = 0.0;
                }
            }
            self.physics.trigger_drop_bounce();
            self.schedule_next_wander(mood, now);
            self.schedule_next_micro(mood, now);
            self.motion = self.resolve_motion(mood, now);
            PetPointerReleaseOutcome::DroppedInWindow(self.pos_norm)
        }
    }

    pub fn cancel_drag(&mut self, mood: PetMood, now: Instant) {
        self.dragging = false;
        self.pressed_in_dock = false;
        self.drag_origin_px = None;
        self.drag_moved_past_threshold = false;
        self.hovering_dock_zone = false;
        self.physics.clear_drag_tracking();
        self.motion = self.resolve_motion(mood, now);
    }

    pub fn set_speech_bubble(
        &mut self,
        message: String,
        duration: Duration,
        action: Option<PetBubbleAction>,
        now: Instant,
    ) {
        self.speech_bubble = Some((message, now + duration));
        self.pending_bubble_action = action;
    }

    pub fn clear_speech_bubble(&mut self) {
        self.speech_bubble = None;
        self.pending_bubble_action = None;
    }

    pub fn active_speech_bubble(&self, now: Instant) -> Option<&str> {
        self.speech_bubble
            .as_ref()
            .and_then(|(text, until)| (now < *until).then_some(text.as_str()))
    }

    pub fn active_bubble_action(&self, now: Instant) -> Option<PetBubbleAction> {
        self.active_speech_bubble(now)
            .and(self.pending_bubble_action)
    }

    pub fn has_active_interaction_animation(&self) -> bool {
        self.unfocused_interaction_tick_interval().is_some()
    }

    pub fn unfocused_interaction_tick_interval(&self) -> Option<Duration> {
        if self.is_busy
            || self.dragging
            || self.transient_motion.is_some()
            || self.active_toy.is_some()
            || self.active_treat.is_some()
            || self.physics.is_animating_actively()
            || self.toss_vx_px.abs() > 8.0
        {
            return Some(ACTIVE_TICK_INTERVAL);
        }
        if self.micro_action != PetMicroAction::None
            || self.target_norm.is_some()
            || self.dock_target_norm.is_some()
            || self.perimeter_lap.is_some()
        {
            return Some(CALM_ANIM_TICK_INTERVAL);
        }
        None
    }

    pub fn is_visually_animating(&self) -> bool {
        let ambient_fx_allowed = !self.quiet_mode && !self.reduced_motion;
        self.is_busy
            || self.dragging
            || self.physics.is_animating_actively()
            || self.active_toy.is_some()
            || self.active_treat.is_some()
            || self.typing_until.is_some()
            || self.lgtm_stamp_until.is_some()
            || (ambient_fx_allowed && self.rainbow_until.is_some())
            || (self.cursor_chase && self.cursor_chase_moving)
            || self.toss_vx_px.abs() > 8.0
            || self.micro_action != PetMicroAction::None
            || (ambient_fx_allowed && matches!(self.motion, PetMotion::Routine(_)))
            || !matches!(
                self.motion,
                PetMotion::Idle
                    | PetMotion::Sleep
                    | PetMotion::EdgePerch
                    | PetMotion::Focusing
                    | PetMotion::Routine(_)
            )
            || (ambient_fx_allowed
                && self.habitat == PetHabitatMode::FreeRoam
                && self.motion != PetMotion::Focusing
                && self.weather != PetWeather::Sunny)
    }

    pub fn desired_tick_interval(&self, species: PetSpecies) -> Option<Duration> {
        if species == PetSpecies::None {
            return self.is_busy.then_some(ACTIVE_TICK_INTERVAL);
        }
        if self.physics.is_animating_actively()
            || self.active_toy.is_some()
            || self.active_treat.is_some()
            || self.typing_until.is_some()
            || self.lgtm_stamp_until.is_some()
            || self.toss_vx_px.abs() > 8.0
        {
            return Some(ACTIVE_TICK_INTERVAL);
        }
        match self.motion {
            PetMotion::Busy
            | PetMotion::PickedUp
            | PetMotion::Celebrate
            | PetMotion::Stumble
            | PetMotion::Petted
            | PetMotion::Rubbing
            | PetMotion::ComboDelight
            | PetMotion::ToyChase
            | PetMotion::LevelUp
            | PetMotion::Eating
            | PetMotion::TummyFull
            | PetMotion::Trick
            | PetMotion::BellyTickle
            | PetMotion::TailPoke
            | PetMotion::Typing
            | PetMotion::Alert => Some(ACTIVE_TICK_INTERVAL),
            PetMotion::Walk | PetMotion::Mischief => Some(CALM_ANIM_TICK_INTERVAL),
            PetMotion::BeachSunbathe | PetMotion::NightSleep => Some(AMBIENT_FX_TICK_INTERVAL),
            PetMotion::Routine(_) => {
                if self.reduced_motion || self.quiet_mode {
                    Some(IDLE_TICK_INTERVAL)
                } else {
                    Some(AMBIENT_FX_TICK_INTERVAL)
                }
            }
            PetMotion::Focusing => Some(IDLE_TICK_INTERVAL),
            PetMotion::Idle | PetMotion::Sleep | PetMotion::EdgePerch => {
                if (self.cursor_chase && self.cursor_chase_moving)
                    || self.micro_action != PetMicroAction::None
                {
                    return Some(CALM_ANIM_TICK_INTERVAL);
                }
                if self.focus.status == PetFocusStatus::Running {
                    return Some(IDLE_TICK_INTERVAL);
                }
                if self.cursor_chase
                    || (self.habitat == PetHabitatMode::FreeRoam
                        && !self.quiet_mode
                        && !self.reduced_motion
                        && (self.weather != PetWeather::Sunny || self.rainbow_until.is_some()))
                {
                    Some(AMBIENT_FX_TICK_INTERVAL)
                } else if self.speech_bubble.is_some() {
                    Some(Duration::from_millis(250))
                } else if self.habitat == PetHabitatMode::FreeRoam {
                    Some(IDLE_TICK_INTERVAL)
                } else {
                    None
                }
            }
        }
    }

    pub fn safe_area_px(
        window_size_px: (f32, f32),
        pet_size_px: (f32, f32),
    ) -> (f32, f32, f32, f32) {
        let min_x = SAFE_MARGIN_X_PX;
        let max_x = (window_size_px.0 - SAFE_MARGIN_X_PX - pet_size_px.0).max(min_x);
        let min_y = TITLEBAR_SAFE_TOP_PX;
        let max_y = (window_size_px.1 - STATUSBAR_SAFE_BOTTOM_PX - pet_size_px.1).max(min_y);
        (min_x, max_x, min_y, max_y)
    }

    pub fn clamped_pixel_pos(
        &self,
        window_size_px: (f32, f32),
        pet_size_px: (f32, f32),
    ) -> (f32, f32) {
        let (min_x, max_x, min_y, max_y) = Self::safe_area_px(window_size_px, pet_size_px);
        let nx = self.pos_norm.0.clamp(0.0, 1.0);
        let ny = self.pos_norm.1.clamp(0.0, 1.0);
        (min_x + nx * (max_x - min_x), min_y + ny * (max_y - min_y))
    }

    pub fn pixel_to_norm(cursor_px: (f32, f32), window_size_px: (f32, f32)) -> (f32, f32) {
        let pet_size = (ROAM_PET_BASE_W_PX, ROAM_PET_BASE_H_PX);
        let (min_x, max_x, min_y, max_y) = Self::safe_area_px(window_size_px, pet_size);
        let target_left = (cursor_px.0 - pet_size.0 * 0.5).clamp(min_x, max_x);
        let target_top = (cursor_px.1 - pet_size.1 * 0.5).clamp(min_y, max_y);
        let nx = if max_x > min_x {
            (target_left - min_x) / (max_x - min_x)
        } else {
            0.5
        };
        let ny = if max_y > min_y {
            (target_top - min_y) / (max_y - min_y)
        } else {
            0.5
        };
        (nx.clamp(0.0, 1.0), ny.clamp(0.0, 1.0))
    }

    pub fn schedule_next_wander(&mut self, mood: PetMood, now: Instant) {
        let (min_s, max_s) = match mood {
            PetMood::OnFire => (22.0f32, 42.0f32),
            PetMood::Chill => (35.0f32, 65.0f32),
            PetMood::Sleepy | PetMood::Hibernate => {
                self.next_wander_at = None;
                return;
            }
        };
        let delay = min_s + self.next_f32() * (max_s - min_s);
        self.next_wander_at = Some(now + Duration::from_secs_f32(delay));
    }

    pub(super) fn schedule_next_micro(&mut self, mood: PetMood, now: Instant) {
        if mood.is_sleep_state() {
            self.next_micro_at = None;
            return;
        }
        let delay = 20.0 + self.next_f32() * 20.0;
        self.next_micro_at = Some(now + Duration::from_secs_f32(delay));
    }

    pub(super) fn pick_micro_action(&mut self) -> (PetMicroAction, Duration) {
        let r = self.next_f32();
        if r < 0.24 {
            (PetMicroAction::Stretch, Duration::from_millis(2_800))
        } else if r < 0.48 {
            (PetMicroAction::LickPaw, Duration::from_millis(2_600))
        } else if r < 0.68 {
            (PetMicroAction::Yawn, Duration::from_millis(2_200))
        } else if r < 0.85 {
            (PetMicroAction::LookAround, Duration::from_millis(2_600))
        } else {
            self.physics.trigger_ear_twitch(true);
            (PetMicroAction::EarTwitch, Duration::from_millis(1_400))
        }
    }

    pub fn pick_wander_target(
        &mut self,
        window_size_px: (f32, f32),
        rem_scale: f32,
        wander_zone: PetWanderZone,
        cursor_px: Option<(f32, f32)>,
    ) -> Option<(f32, f32)> {
        let pet_size = (
            ROAM_PET_BASE_W_PX * rem_scale,
            ROAM_PET_BASE_H_PX * rem_scale,
        );
        let (min_x, max_x, min_y, max_y) = Self::safe_area_px(window_size_px, pet_size);
        let span_x = (max_x - min_x).max(1.0);
        let span_y = (max_y - min_y).max(1.0);
        let cur_px = self.clamped_pixel_pos(window_size_px, pet_size);
        let min_step = (140.0 * rem_scale).min(span_x.hypot(span_y) * 0.35);
        let max_step = 360.0 * rem_scale;

        for _ in 0..24 {
            let (cand_nx, cand_ny) = match wander_zone {
                PetWanderZone::EdgesPreferred => {
                    if self.next_f32() < 0.82 {
                        let floor_ny = 0.94 + self.next_f32() * 0.06;
                        (0.06 + self.next_f32() * 0.88, floor_ny)
                    } else if self.next_f32() < 0.5 {
                        (0.02 + self.next_f32() * 0.10, 0.72 + self.next_f32() * 0.26)
                    } else {
                        (0.86 + self.next_f32() * 0.12, 0.72 + self.next_f32() * 0.26)
                    }
                }
                PetWanderZone::FullWindow => (self.next_f32(), self.next_f32()),
            };

            let raw_px = (min_x + cand_nx * span_x, min_y + cand_ny * span_y);
            let dx = raw_px.0 - cur_px.0;
            let dy = raw_px.1 - cur_px.1;
            let dist = dx.hypot(dy);
            if dist < min_step.max(12.0) {
                continue;
            }
            let (final_px_x, final_px_y) = if dist > max_step {
                let ratio = max_step / dist;
                (
                    (cur_px.0 + dx * ratio).clamp(min_x, max_x),
                    (cur_px.1 + dy * ratio).clamp(min_y, max_y),
                )
            } else {
                raw_px
            };

            if let Some(cursor) = cursor_px {
                let center_x = final_px_x + pet_size.0 * 0.5;
                let center_y = final_px_y + pet_size.1 * 0.5;
                if (center_x - cursor.0).hypot(center_y - cursor.1) < CURSOR_AVOID_RADIUS_PX {
                    continue;
                }
            }

            let final_nx = ((final_px_x - min_x) / span_x).clamp(0.0, 1.0);
            let final_ny = ((final_px_y - min_y) / span_y).clamp(0.0, 1.0);
            return Some((final_nx, final_ny));
        }

        None
    }
}

use crate::model::{
    PetDaypart, PetFocusStatus, PetHabitatMode, PetMood, PetRepoAlertState, PetScene,
    PetWanderZone, PetWeather, PetWeatherMode,
};
use web_time::{Duration, Instant};

use super::*;

impl PetRuntimeState {
    pub fn maybe_trigger_time_greeting(
        &mut self,
        date_str: &str,
        hour: u32,
        minute: u32,
        mood: PetMood,
        now: Instant,
    ) -> bool {
        if self.quiet_mode
            || self.is_busy
            || self.dragging
            || mood.is_sleep_state()
            || self.active_scene == PetScene::NightSleep
            || self.active_speech_bubble(now).is_some()
        {
            return false;
        }
        let Some(slot) = detect_greeting_slot(hour, minute) else {
            return false;
        };
        if self
            .last_greeting_slot
            .as_ref()
            .is_some_and(|(d, s)| d == date_str && *s == slot)
        {
            return false;
        }
        self.last_greeting_slot = Some((date_str.to_owned(), slot));
        let msg = match slot {
            PetGreetingSlot::Morning => rust_i18n::t!("pet.greeting.morning").into_owned(),
            PetGreetingSlot::Afternoon => rust_i18n::t!("pet.greeting.afternoon").into_owned(),
            PetGreetingSlot::LateNight => rust_i18n::t!("pet.greeting.late_night").into_owned(),
        };
        self.set_speech_bubble(msg, SPEECH_BUBBLE_DURATION, None, now);
        true
    }

    /// Daypart- and weekend-aware greeting check. Falls back to legacy 3-slot greeting when
    /// `daily_routine_enabled` is false.
    #[allow(clippy::too_many_arguments)]
    pub fn maybe_trigger_routine_greeting(
        &mut self,
        date_str: &str,
        hour: u32,
        minute: u32,
        is_weekend: bool,
        daily_routine_enabled: bool,
        mood: PetMood,
        now: Instant,
    ) -> bool {
        self.sync_clock(hour, minute, is_weekend);
        self.daily_routine_enabled = daily_routine_enabled;
        if !daily_routine_enabled {
            return self.maybe_trigger_time_greeting(date_str, hour, minute, mood, now);
        }
        if self.quiet_mode
            || self.is_busy
            || self.dragging
            || mood.is_sleep_state()
            || self.active_scene == PetScene::NightSleep
            || self.active_speech_bubble(now).is_some()
        {
            return false;
        }
        let daypart = self.current_daypart;
        if self
            .last_daypart_greeted
            .as_ref()
            .is_some_and(|(d, p)| d == date_str && *p == daypart)
        {
            return false;
        }
        self.last_daypart_greeted = Some((date_str.to_owned(), daypart));
        let key = if is_weekend {
            match daypart {
                PetDaypart::EarlyMorning | PetDaypart::MorningWork => {
                    "pet.greeting.weekend_morning"
                }
                PetDaypart::MiddayBreak
                | PetDaypart::AfternoonTea
                | PetDaypart::EveningWindDown => "pet.greeting.weekend_afternoon",
                PetDaypart::NightCompanion | PetDaypart::LateNight => "pet.greeting.weekend_night",
            }
        } else {
            match daypart {
                PetDaypart::EarlyMorning => "pet.greeting.early_morning",
                PetDaypart::MorningWork => "pet.greeting.morning_work",
                PetDaypart::MiddayBreak => "pet.greeting.midday_break",
                PetDaypart::AfternoonTea => "pet.greeting.afternoon_tea",
                PetDaypart::EveningWindDown => "pet.greeting.evening_wind_down",
                PetDaypart::NightCompanion => "pet.greeting.night_companion",
                PetDaypart::LateNight => "pet.greeting.late_night",
            }
        };
        let msg = rust_i18n::t!(key).into_owned();
        self.set_speech_bubble(msg, SPEECH_BUBBLE_DURATION, None, now);
        true
    }

    /// Resolves effective motion strictly following priority:
    /// PickedUp > Busy > LevelUp > Celebrate/Stumble > ComboDelight > Petted
    ///   > Rubbing > ToyChase > ActiveScene > Walk > Sleep > Idle.
    pub fn resolve_motion(&self, mood: PetMood, now: Instant) -> PetMotion {
        if self.dragging {
            return PetMotion::PickedUp;
        }
        if self.is_busy {
            return PetMotion::Busy;
        }
        if let Some((transient, until)) = self.transient_motion
            && now < until
        {
            return transient;
        }
        if self.physics.is_rubbing_active() {
            return PetMotion::Rubbing;
        }
        if self.typing_until.is_some_and(|until| now < until) {
            return PetMotion::Typing;
        }
        if self.habitat == PetHabitatMode::FreeRoam
            && let Some(toy) = self.active_toy
            && now < toy.expires_at
        {
            return if toy.caught {
                PetMotion::Celebrate
            } else {
                PetMotion::ToyChase
            };
        }
        if self.focus.status == PetFocusStatus::Running {
            return PetMotion::Focusing;
        }
        if self.active_scene != PetScene::None && self.scene_until.is_none_or(|until| now < until) {
            return match self.active_scene {
                PetScene::BeachSunbathe => PetMotion::BeachSunbathe,
                PetScene::NightSleep => PetMotion::NightSleep,
                PetScene::Mischief => PetMotion::Mischief,
                PetScene::None => PetMotion::Idle,
            };
        }
        if let Some(routine) = self.active_routine
            && self.routine_until.is_none_or(|until| now < until)
        {
            return PetMotion::Routine(routine);
        }
        if self.perimeter_lap.is_some() {
            return PetMotion::Walk;
        }
        if self.habitat == PetHabitatMode::Docked && self.dock_target_norm.is_some() {
            return PetMotion::Walk;
        }
        if self.habitat == PetHabitatMode::FreeRoam
            && (self.target_norm.is_some() || (self.cursor_chase && self.cursor_chase_moving))
        {
            return PetMotion::Walk;
        }
        if self.habitat == PetHabitatMode::FreeRoam && self.edge_perch.is_some() {
            return PetMotion::EdgePerch;
        }
        if mood.is_sleep_state() {
            return PetMotion::Sleep;
        }
        PetMotion::Idle
    }

    pub fn sync_busy(
        &mut self,
        is_busy: bool,
        busy_label: Option<String>,
        mood: PetMood,
        now: Instant,
    ) {
        self.is_busy = is_busy;
        self.busy_label = if is_busy { busy_label } else { None };
        if is_busy {
            self.target_norm = None;
            self.typing_until = None;
            self.cursor_chase = false;
            self.cursor_chase_until = None;
            self.cursor_chase_moving = false;
            self.toss_vx_px = 0.0;
            self.clear_scene();
            self.clear_routine();
            self.micro_action = PetMicroAction::None;
        }
        self.motion = self.resolve_motion(mood, now);
    }

    pub fn sync_weather_mode(&mut self, mode: PetWeatherMode, now: Instant) {
        self.weather_mode = mode;
        match mode.fixed_weather() {
            Some(fixed) => {
                self.weather = fixed;
                self.auto_weather_override = false;
                self.next_weather_at = None;
                if fixed == PetWeather::Thunder && self.next_lightning_at.is_none() {
                    self.schedule_next_lightning(now);
                } else if fixed != PetWeather::Thunder {
                    self.next_lightning_at = None;
                    self.lightning_flash_until = None;
                    self.thunder_cower_until = None;
                }
            }
            None => {
                if self.next_weather_at.is_none() {
                    self.schedule_next_weather(now);
                }
            }
        }
    }

    pub(super) fn schedule_next_weather(&mut self, now: Instant) {
        let secs = 480.0 + self.next_f32() * 420.0;
        self.next_weather_at = Some(now + Duration::from_secs_f32(secs));
    }

    pub(super) fn schedule_next_lightning(&mut self, now: Instant) {
        let secs = 10.0 + self.next_f32() * 14.0;
        self.next_lightning_at = Some(now + Duration::from_secs_f32(secs));
    }

    pub fn pick_weighted_auto_weather(
        &mut self,
        month: u32,
        mood: PetMood,
        now: Instant,
    ) -> PetWeather {
        let mut w_sunny = 0.65f32;
        let mut w_rainy = 0.16f32;
        let mut w_snowy = 0.12f32;
        let w_thunder = 0.07f32;

        if matches!(month, 12 | 1 | 2) {
            w_snowy += 0.15;
        }
        if mood == PetMood::OnFire || self.recent_positive_until.is_some_and(|u| now < u) {
            w_sunny += 0.35;
        }
        if self.workspace.alert_state == PetRepoAlertState::Conflict
            || self.consecutive_failures >= 2
        {
            w_rainy += 0.40;
        }

        let total = w_sunny + w_rainy + w_snowy + w_thunder;
        let r = self.next_f32() * total;
        if r < w_sunny {
            PetWeather::Sunny
        } else if r < w_sunny + w_rainy {
            PetWeather::Rainy
        } else if r < w_sunny + w_rainy + w_snowy {
            PetWeather::Snowy
        } else {
            PetWeather::Thunder
        }
    }

    pub fn clear_scene(&mut self) {
        self.active_scene = PetScene::None;
        self.scene_until = None;
    }

    pub fn trigger_scene(
        &mut self,
        scene: PetScene,
        duration: Duration,
        bubble: Option<String>,
        mood: PetMood,
        now: Instant,
    ) {
        self.target_norm = None;
        self.clear_routine();
        self.micro_action = PetMicroAction::None;
        self.active_scene = scene;
        self.scene_until = if scene == PetScene::None {
            None
        } else {
            Some(now + duration)
        };
        if scene == PetScene::BeachSunbathe {
            self.weather = PetWeather::Sunny;
        }
        if let Some(msg) = bubble {
            self.set_speech_bubble(msg, SPEECH_BUBBLE_DURATION, None, now);
        }
        self.motion = self.resolve_motion(mood, now);
    }

    pub fn trigger_stroll_now(
        &mut self,
        window_size_px: (f32, f32),
        rem_scale: f32,
        wander_zone: PetWanderZone,
        cursor_px: Option<(f32, f32)>,
        mood: PetMood,
        now: Instant,
    ) {
        self.clear_scene();
        self.edge_perch = None;
        self.micro_action = PetMicroAction::None;
        if self.habitat != PetHabitatMode::FreeRoam {
            self.habitat = PetHabitatMode::FreeRoam;
        }
        if let Some(target) =
            self.pick_wander_target(window_size_px, rem_scale, wander_zone, cursor_px)
        {
            self.begin_walk_to(target, window_size_px, rem_scale);
        }
        self.motion = self.resolve_motion(mood, now);
    }

    /// Tosses a toy into the safe roam area for the pet to chase and pounce on.
    pub fn throw_toy(
        &mut self,
        window_size_px: (f32, f32),
        rem_scale: f32,
        mood: PetMood,
        now: Instant,
    ) {
        self.clear_scene();
        self.edge_perch = None;
        self.micro_action = PetMicroAction::None;
        if self.habitat != PetHabitatMode::FreeRoam {
            self.habitat = PetHabitatMode::FreeRoam;
        }
        let pet_size = (
            ROAM_PET_BASE_W_PX * rem_scale,
            ROAM_PET_BASE_H_PX * rem_scale,
        );
        let (min_x, max_x, min_y, max_y) = Self::safe_area_px(window_size_px, pet_size);
        let span_x = (max_x - min_x).max(1.0);
        let span_y = (max_y - min_y).max(1.0);
        let cur_px = self.clamped_pixel_pos(window_size_px, pet_size);

        let dir = if self.pos_norm.0 > 0.52 { -1.0 } else { 1.0 };
        let dist = (150.0 + self.next_f32() * 140.0) * rem_scale;
        let tgt_px_x = (cur_px.0 + dir * dist).clamp(min_x, max_x);
        let tgt_px_y = (min_y + (0.86 + self.next_f32() * 0.14) * span_y).clamp(min_y, max_y);
        let target_norm = (
            ((tgt_px_x - min_x) / span_x).clamp(0.0, 1.0),
            ((tgt_px_y - min_y) / span_y).clamp(0.0, 1.0),
        );

        self.facing = if target_norm.0 < self.pos_norm.0 {
            PetFacing::Left
        } else {
            PetFacing::Right
        };
        self.active_toy = Some(PetToy {
            origin_norm: self.pos_norm,
            pos_norm: target_norm,
            arc_progress: 0.0,
            caught: false,
            spin: 0.0,
            rally_count: 0,
            expires_at: now + TOY_PLAY_DURATION + Duration::from_secs(2),
        });
        self.target_norm = None;
        self.physics
            .trigger_ear_twitch(self.facing == PetFacing::Left);
        self.motion = self.resolve_motion(mood, now);
    }

    /// Bounces an active toy back across the play area, rewarding consecutive clicks.
    pub fn rally_toy(
        &mut self,
        window_size_px: (f32, f32),
        rem_scale: f32,
        rally_msg: String,
        combo_msg: String,
        mood: PetMood,
        now: Instant,
    ) -> Option<u8> {
        let mut toy = self.active_toy.filter(|t| now < t.expires_at)?;
        self.clear_scene();
        self.edge_perch = None;
        self.micro_action = PetMicroAction::None;

        let pet_size = (
            ROAM_PET_BASE_W_PX * rem_scale,
            ROAM_PET_BASE_H_PX * rem_scale,
        );
        let (min_x, max_x, min_y, max_y) = Self::safe_area_px(window_size_px, pet_size);
        let span_x = (max_x - min_x).max(1.0);
        let span_y = (max_y - min_y).max(1.0);
        let cur_toy_px = (
            min_x + toy.pos_norm.0 * span_x,
            min_y + toy.pos_norm.1 * span_y,
        );
        let dir = if toy.pos_norm.0 > 0.5 { -1.0 } else { 1.0 };
        let dist = (150.0 + self.next_f32() * 140.0) * rem_scale;
        let next_x = (cur_toy_px.0 + dir * dist).clamp(min_x, max_x);
        let next_y = (min_y + (0.70 + self.next_f32() * 0.25) * span_y).clamp(min_y, max_y);
        let next_target = (
            ((next_x - min_x) / span_x).clamp(0.0, 1.0),
            ((next_y - min_y) / span_y).clamp(0.0, 1.0),
        );

        toy.origin_norm = toy.pos_norm;
        toy.pos_norm = next_target;
        toy.arc_progress = 0.0;
        toy.caught = false;
        toy.rally_count = toy.rally_count.saturating_add(1);
        toy.expires_at = now + TOY_PLAY_DURATION + Duration::from_secs(2);
        let count = toy.rally_count;
        self.active_toy = Some(toy);

        self.facing = if next_target.0 < self.pos_norm.0 {
            PetFacing::Left
        } else {
            PetFacing::Right
        };
        self.physics.trigger_jump(0.95);
        if count >= 3 {
            self.transient_motion = Some((PetMotion::ComboDelight, now + COMBO_DELIGHT_DURATION));
            if !self.quiet_mode {
                self.set_speech_bubble(combo_msg, SPEECH_BUBBLE_DURATION, None, now);
            }
        } else if !self.quiet_mode {
            self.set_speech_bubble(rally_msg, SPEECH_BUBBLE_DURATION, None, now);
        }
        self.motion = self.resolve_motion(mood, now);
        Some(count)
    }

    pub(super) fn begin_walk_to(
        &mut self,
        target: (f32, f32),
        window_size_px: (f32, f32),
        rem_scale: f32,
    ) {
        self.edge_perch = None;
        let pet_size = (
            ROAM_PET_BASE_W_PX * rem_scale,
            ROAM_PET_BASE_H_PX * rem_scale,
        );
        let (min_x, max_x, min_y, max_y) = Self::safe_area_px(window_size_px, pet_size);
        let span_x = (max_x - min_x).max(1.0);
        let span_y = (max_y - min_y).max(1.0);
        let cur_px = self.clamped_pixel_pos(window_size_px, pet_size);
        let tgt_px = (min_x + target.0 * span_x, min_y + target.1 * span_y);
        self.walk_total_dist_px = (tgt_px.0 - cur_px.0).hypot(tgt_px.1 - cur_px.1).max(1.0);
        self.walk_traveled_px = 0.0;
        self.walk_prepare_secs = 0.14;
        if (tgt_px.0 - cur_px.0).abs() > 2.0 {
            self.facing = if tgt_px.0 < cur_px.0 {
                PetFacing::Left
            } else {
                PetFacing::Right
            };
        }
        self.target_norm = Some(target);
    }
}

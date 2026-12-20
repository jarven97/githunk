use crate::model::{
    PetBondTier, PetDaypart, PetFocusStatus, PetHabitatMode, PetMood, PetRoutineActivity, PetScene,
    PetSettings, PetWeather, PetWeatherMode,
};
use chrono::{Datelike, Local, Timelike};
use web_time::{Duration, Instant};

use super::*;

impl PetRuntimeState {
    fn is_late_night_now() -> bool {
        let hour = Local::now().hour();
        !(6..22).contains(&hour)
    }

    /// Advances animation phase, spring physics, toy chasing, micro-actions, weather, and strolls.
    /// Returns `true` if `pos_norm` changed and should be persisted.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        dt_secs: f32,
        window_size_px: (f32, f32),
        rem_scale: f32,
        settings: &PetSettings,
        mood: PetMood,
        cursor_px: Option<(f32, f32)>,
        modal_open: bool,
        now: Instant,
    ) -> bool {
        let dt = dt_secs.clamp(0.005, 0.25);
        self.anim_tick = self.anim_tick.wrapping_add(1);
        self.elapsed_secs += dt;

        if let Some((_, until)) = self.transient_motion
            && now >= until
        {
            self.transient_motion = None;
        }
        if self.typing_until.is_some_and(|until| now >= until) {
            self.typing_until = None;
        }
        if self.lgtm_stamp_until.is_some_and(|until| now >= until) {
            self.lgtm_stamp_until = None;
        }
        if let Some((_, until)) = self.speech_bubble
            && now >= until
        {
            self.clear_speech_bubble();
        }
        self.daily_routine_enabled = settings.daily_routine_enabled;
        if !settings.daily_routine_enabled && !self.routine_manual && self.active_routine.is_some()
        {
            self.clear_routine();
        }
        if let Some(until) = self.scene_until
            && now >= until
        {
            self.clear_scene();
            self.schedule_next_wander(mood, now);
        }
        if let Some(until) = self.routine_until
            && now >= until
        {
            self.clear_routine();
            self.schedule_next_wander(mood, now);
        }
        if let Some(until) = self.micro_until
            && now >= until
        {
            self.micro_action = PetMicroAction::None;
            self.micro_until = None;
            self.schedule_next_micro(mood, now);
        }
        if self.thunder_cower_until.is_some_and(|u| now >= u) {
            self.thunder_cower_until = None;
        }
        if self.rainbow_until.is_some_and(|u| now >= u) {
            self.rainbow_until = None;
        }
        if self.recent_positive_until.is_some_and(|u| now >= u) {
            self.recent_positive_until = None;
        }

        if self.focus.tick(dt) {
            let mins = (self.focus.total_secs / 60).max(1);
            self.pending_focus_completed_minutes = Some(mins);
            self.clear_scene();
            self.transient_motion = Some((PetMotion::Celebrate, now + CELEBRATE_DURATION));
            self.physics.trigger_jump(1.35);
        }

        // Sync & advance weather simulation
        self.sync_weather_mode(settings.weather_mode, now);
        if settings.weather_mode == PetWeatherMode::Auto
            && let Some(due) = self.next_weather_at
            && now >= due
        {
            self.weather = self.pick_weighted_auto_weather(Local::now().month(), mood, now);
            self.auto_weather_override = false;
            self.schedule_next_weather(now);
            if self.weather == PetWeather::Thunder {
                self.schedule_next_lightning(now);
            } else {
                self.next_lightning_at = None;
                self.lightning_flash_until = None;
                self.thunder_cower_until = None;
            }
        }

        // Thunder 3-stage reaction: flash -> startled jump -> brief ear-cover cower
        if self.weather == PetWeather::Thunder
            && self.habitat == PetHabitatMode::FreeRoam
            && !self.quiet_mode
            && !self.reduced_motion
        {
            if let Some(due) = self.next_lightning_at
                && now >= due
            {
                self.lightning_flash_until = Some(now + LIGHTNING_FLASH_DURATION);
                self.schedule_next_lightning(now);
                if !self.dragging && !self.is_busy && self.active_scene != PetScene::NightSleep {
                    self.transient_motion =
                        Some((PetMotion::Stumble, now + Duration::from_millis(700)));
                    self.thunder_cower_until = Some(now + Duration::from_millis(1_800));
                    self.physics.trigger_startle();
                }
            }
        } else {
            self.lightning_flash_until = None;
            self.thunder_cower_until = None;
        }

        let mut pos_changed = false;

        // Active treat drop + eating progress (wall-clock anchored for jitter-free curves)
        if let Some(mut treat) = self.active_treat {
            if now >= treat.expires_at {
                self.active_treat = None;
                self.physics.trigger_pet_squish();
                self.physics.trigger_jump(0.55);
            } else {
                let total = EATING_DURATION.as_secs_f32().max(0.01);
                let remaining = treat
                    .expires_at
                    .saturating_duration_since(now)
                    .as_secs_f32();
                treat.progress = (1.0 - remaining / total).clamp(0.0, 1.0);
                // Single gentle catch-bounce when the treat lands in the paws
                if treat.next_munch_stage == 0 && treat.progress >= 0.22 {
                    treat.next_munch_stage = 1;
                    self.physics.trigger_munch_nod();
                }
                self.active_treat = Some(treat);
            }
        }

        // Advance species trick progress from wall-clock remaining duration so the
        // curve always spans 0.0..=1.0 smoothly without dt drift or early cutoff.
        if let Some((PetMotion::Trick, until)) = self.transient_motion
            && now < until
        {
            let total = TRICK_DURATION.as_secs_f32().max(0.01);
            let remaining = until.saturating_duration_since(now).as_secs_f32();
            self.trick_progress = (1.0 - remaining / total).clamp(0.0, 1.0);
        } else {
            self.trick_progress = 0.0;
        }

        // Toss horizontal glide momentum with exponential damping and safe-area clamping
        if !self.dragging && self.toss_vx_px.abs() > 8.0 && self.habitat == PetHabitatMode::FreeRoam
        {
            let pet_size = (
                ROAM_PET_BASE_W_PX * rem_scale,
                ROAM_PET_BASE_H_PX * rem_scale,
            );
            let (min_x, max_x, _min_y, _max_y) = Self::safe_area_px(window_size_px, pet_size);
            let span_x = (max_x - min_x).max(1.0);
            let cur_px = self.clamped_pixel_pos(window_size_px, pet_size);
            let raw_next_x = cur_px.0 + self.toss_vx_px * dt;
            if (self.toss_vx_px).abs() > 12.0 {
                self.facing = if self.toss_vx_px < 0.0 {
                    PetFacing::Left
                } else {
                    PetFacing::Right
                };
            }
            let clamped_x = raw_next_x.clamp(min_x, max_x);
            self.pos_norm.0 = ((clamped_x - min_x) / span_x).clamp(0.0, 1.0);
            if (clamped_x - raw_next_x).abs() > 0.5 {
                self.toss_vx_px = 0.0;
                self.physics.trigger_drop_bounce();
            } else {
                self.toss_vx_px *= (-5.5 * dt).exp();
                if self.toss_vx_px.abs() <= 8.0 {
                    self.toss_vx_px = 0.0;
                }
            }
            pos_changed = true;
        }

        // Cursor-chase mode
        if self.cursor_chase {
            let expired = self.cursor_chase_until.is_some_and(|until| now >= until);
            if modal_open
                || self.is_busy
                || self.dragging
                || self.habitat != PetHabitatMode::FreeRoam
                || expired
            {
                self.cursor_chase = false;
                self.cursor_chase_until = None;
                self.cursor_chase_moving = false;
            } else if let Some(cursor) = cursor_px {
                let pet_size = (
                    ROAM_PET_BASE_W_PX * rem_scale,
                    ROAM_PET_BASE_H_PX * rem_scale,
                );
                let (min_x, max_x, min_y, max_y) = Self::safe_area_px(window_size_px, pet_size);
                let span_x = (max_x - min_x).max(1.0);
                let span_y = (max_y - min_y).max(1.0);
                let cur_px = self.clamped_pixel_pos(window_size_px, pet_size);
                let center_x = cur_px.0 + pet_size.0 * 0.5;
                let center_y = cur_px.1 + pet_size.1 * 0.5;
                let dx = cursor.0 - center_x;
                let dy = cursor.1 - center_y;
                let dist = dx.hypot(dy);
                if dx.abs() > 2.0 {
                    self.facing = if dx < 0.0 {
                        PetFacing::Left
                    } else {
                        PetFacing::Right
                    };
                }
                let stop_radius = 48.0 * rem_scale;
                let resume_radius = if self.cursor_chase_moving {
                    stop_radius
                } else {
                    stop_radius + 8.0 * rem_scale
                };
                if dist > resume_radius && self.transient_motion.is_none() {
                    let sprint_px = 210.0 * rem_scale * dt;
                    let remaining = (dist - stop_radius).max(0.0);
                    let step_len = sprint_px.min(remaining);
                    let ratio = step_len / dist.max(1.0);
                    let next_x = (cur_px.0 + dx * ratio).clamp(min_x, max_x);
                    let next_y = (cur_px.1 + dy * ratio).clamp(min_y, max_y);
                    let moved_px = (next_x - cur_px.0).hypot(next_y - cur_px.1);
                    if moved_px > 0.5 {
                        self.pos_norm = (
                            ((next_x - min_x) / span_x).clamp(0.0, 1.0),
                            ((next_y - min_y) / span_y).clamp(0.0, 1.0),
                        );
                        // If this step reached the stop radius, stop running immediately
                        // so floating-point round-trip or edge clamping never leaves the
                        // pet running in place.
                        self.cursor_chase_moving = (remaining - step_len) > 0.5;
                        pos_changed = true;
                    } else {
                        self.cursor_chase_moving = false;
                    }
                } else {
                    self.cursor_chase_moving = false;
                }
            } else {
                self.cursor_chase_moving = false;
            }
        } else {
            self.cursor_chase_moving = false;
        }

        // Toy arc + chase behavior
        if let Some(mut toy) = self.active_toy {
            if now >= toy.expires_at {
                self.active_toy = None;
            } else {
                if toy.arc_progress < 1.0 {
                    toy.arc_progress = (toy.arc_progress + dt * 2.2).min(1.0);
                    toy.spin += dt * 10.0;
                }
                if !toy.caught
                    && self.habitat == PetHabitatMode::FreeRoam
                    && !self.dragging
                    && !self.is_busy
                {
                    let pet_size = (
                        ROAM_PET_BASE_W_PX * rem_scale,
                        ROAM_PET_BASE_H_PX * rem_scale,
                    );
                    let (min_x, max_x, min_y, max_y) = Self::safe_area_px(window_size_px, pet_size);
                    let span_x = (max_x - min_x).max(1.0);
                    let span_y = (max_y - min_y).max(1.0);
                    let cur_px = self.clamped_pixel_pos(window_size_px, pet_size);
                    let tgt_px = (
                        min_x + toy.pos_norm.0 * span_x,
                        min_y + toy.pos_norm.1 * span_y,
                    );
                    let dx = tgt_px.0 - cur_px.0;
                    let dy = tgt_px.1 - cur_px.1;
                    let dist = dx.hypot(dy);
                    if dx.abs() > 1.0 {
                        self.facing = if dx < 0.0 {
                            PetFacing::Left
                        } else {
                            PetFacing::Right
                        };
                    }
                    let chase_step = 118.0 * rem_scale * dt;
                    if dist <= chase_step.max(6.0) && toy.arc_progress >= 0.75 {
                        self.pos_norm = toy.pos_norm;
                        toy.caught = true;
                        toy.expires_at = now + Duration::from_millis(1_400);
                        self.physics.trigger_jump(1.35);
                        pos_changed = true;
                    } else {
                        let ratio = chase_step / dist.max(1.0);
                        let next_x = (cur_px.0 + dx * ratio).clamp(min_x, max_x);
                        let next_y = (cur_px.1 + dy * ratio).clamp(min_y, max_y);
                        self.pos_norm = (
                            ((next_x - min_x) / span_x).clamp(0.0, 1.0),
                            ((next_y - min_y) / span_y).clamp(0.0, 1.0),
                        );
                        pos_changed = true;
                    }
                }
                if self.active_toy.is_some() {
                    self.active_toy = Some(toy);
                }
            }
        }

        // Active movement while busy (Git ops) so the pet patrols instead of running in place.
        if self.is_busy && !self.dragging && !settings.reduced_motion {
            if self.habitat == PetHabitatMode::Docked {
                let speed_norm = 0.72 * dt;
                let next = self.dock_offset_norm + self.busy_patrol_dir * speed_norm;
                if next >= 0.92 {
                    self.dock_offset_norm = 0.92;
                    self.busy_patrol_dir = -1.0;
                } else if next <= 0.08 {
                    self.dock_offset_norm = 0.08;
                    self.busy_patrol_dir = 1.0;
                } else {
                    self.dock_offset_norm = next;
                }
                self.facing = if self.busy_patrol_dir < 0.0 {
                    PetFacing::Left
                } else {
                    PetFacing::Right
                };
            } else {
                let pet_size = (
                    ROAM_PET_BASE_W_PX * rem_scale,
                    ROAM_PET_BASE_H_PX * rem_scale,
                );
                let (min_x, max_x, min_y, max_y) = Self::safe_area_px(window_size_px, pet_size);
                let span_x = (max_x - min_x).max(1.0);
                let span_y = (max_y - min_y).max(1.0);
                let cur_px = self.clamped_pixel_pos(window_size_px, pet_size);
                let target = self.target_norm.unwrap_or_else(|| {
                    let next_x = if self.pos_norm.0 > 0.5 {
                        0.12 + self.next_f32() * 0.25
                    } else {
                        0.63 + self.next_f32() * 0.25
                    };
                    let next_y =
                        (self.pos_norm.1 + (self.next_f32() - 0.5) * 0.22).clamp(0.1, 0.95);
                    let t = (next_x, next_y);
                    self.target_norm = Some(t);
                    t
                });
                let tgt_px = (min_x + target.0 * span_x, min_y + target.1 * span_y);
                let dx = tgt_px.0 - cur_px.0;
                let dy = tgt_px.1 - cur_px.1;
                let dist = dx.hypot(dy);
                let step_px = 96.0 * rem_scale * dt;
                if dx.abs() > 1.0 {
                    self.facing = if dx < 0.0 {
                        PetFacing::Left
                    } else {
                        PetFacing::Right
                    };
                }
                if dist <= step_px.max(4.0) {
                    self.pos_norm = target;
                    self.target_norm = None;
                    pos_changed = true;
                } else {
                    let ratio = step_px / dist;
                    let next_x = (cur_px.0 + dx * ratio).clamp(min_x, max_x);
                    let next_y = (cur_px.1 + dy * ratio).clamp(min_y, max_y);
                    self.pos_norm = (
                        ((next_x - min_x) / span_x).clamp(0.0, 1.0),
                        ((next_y - min_y) / span_y).clamp(0.0, 1.0),
                    );
                    pos_changed = true;
                }
            }
        }

        // Perimeter lap around the app window edges (can start from Docked and return to Docked).
        if !self.dragging
            && !self.is_busy
            && let Some(mut lap) = self.perimeter_lap.take()
        {
            let pet_size = (
                ROAM_PET_BASE_W_PX * rem_scale,
                ROAM_PET_BASE_H_PX * rem_scale,
            );
            let (min_x, max_x, min_y, max_y) = Self::safe_area_px(window_size_px, pet_size);
            let span_x = (max_x - min_x).max(1.0);
            let span_y = (max_y - min_y).max(1.0);
            let cur_px = self.clamped_pixel_pos(window_size_px, pet_size);
            let step_px = 150.0 * rem_scale * dt;
            if let Some(&target) = lap.waypoints.get(lap.current_ix) {
                let tgt_px = (min_x + target.0 * span_x, min_y + target.1 * span_y);
                let dx = tgt_px.0 - cur_px.0;
                let dy = tgt_px.1 - cur_px.1;
                let dist = dx.hypot(dy);
                if dx.abs() > 1.0 {
                    self.facing = if dx < 0.0 {
                        PetFacing::Left
                    } else {
                        PetFacing::Right
                    };
                }
                if dist <= step_px.max(4.0) {
                    self.pos_norm = target;
                    lap.current_ix += 1;
                    pos_changed = true;
                } else {
                    let ratio = step_px / dist;
                    let next_x = (cur_px.0 + dx * ratio).clamp(min_x, max_x);
                    let next_y = (cur_px.1 + dy * ratio).clamp(min_y, max_y);
                    self.pos_norm = (
                        ((next_x - min_x) / span_x).clamp(0.0, 1.0),
                        ((next_y - min_y) / span_y).clamp(0.0, 1.0),
                    );
                    pos_changed = true;
                }
            }
            if lap.current_ix >= lap.waypoints.len() {
                self.physics.trigger_drop_bounce();
                self.set_speech_bubble(
                    rust_i18n::t!("pet.click.lap_done").into_owned(),
                    SPEECH_BUBBLE_DURATION,
                    None,
                    now,
                );
                if lap.return_to_docked {
                    self.habitat = PetHabitatMode::Docked;
                    let delay = 25.0 + self.next_f32() * 25.0;
                    self.dock_next_wander_at = Some(now + Duration::from_secs_f32(delay));
                } else {
                    self.schedule_next_wander(mood, now);
                }
            } else {
                self.perimeter_lap = Some(lap);
            }
        }

        // Docked status bar wandering & occasional perimeter lap.
        if self.habitat == PetHabitatMode::Docked
            && !self.dragging
            && !self.is_busy
            && self.transient_motion.is_none()
            && self.active_scene == PetScene::None
            && self.perimeter_lap.is_none()
            && !self.physics.is_rubbing_active()
        {
            if !settings.allow_wander
                || self.quiet_mode
                || self.focus.status == PetFocusStatus::Running
                || mood.is_sleep_state()
            {
                self.dock_target_norm = None;
                self.dock_next_wander_at = None;
            } else if let Some(target) = self.dock_target_norm {
                let delta = target - self.dock_offset_norm;
                let step_norm = 0.55 * dt;
                if delta.abs() > 0.005 {
                    self.facing = if delta < 0.0 {
                        PetFacing::Left
                    } else {
                        PetFacing::Right
                    };
                }
                if delta.abs() <= step_norm.max(0.01) {
                    self.dock_offset_norm = target.clamp(0.05, 0.95);
                    self.dock_target_norm = None;
                    let delay = 25.0 + self.next_f32() * 25.0;
                    self.dock_next_wander_at = Some(now + Duration::from_secs_f32(delay));
                } else {
                    self.dock_offset_norm =
                        (self.dock_offset_norm + delta.signum() * step_norm).clamp(0.05, 0.95);
                }
            } else if !modal_open {
                match self.dock_next_wander_at {
                    None => {
                        let delay = 25.0 + self.next_f32() * 25.0;
                        self.dock_next_wander_at = Some(now + Duration::from_secs_f32(delay));
                    }
                    Some(due) if now >= due => {
                        let roll = self.next_f32();
                        if !settings.reduced_motion && roll < 0.08 {
                            self.trigger_perimeter_lap(mood, now);
                        } else {
                            let mut candidate = 0.08 + self.next_f32() * 0.84;
                            if (candidate - self.dock_offset_norm).abs() < 0.25 {
                                candidate = if self.dock_offset_norm > 0.5 {
                                    0.1
                                } else {
                                    0.9
                                };
                            }
                            self.dock_target_norm = Some(candidate);
                            self.facing = if candidate < self.dock_offset_norm {
                                PetFacing::Left
                            } else {
                                PetFacing::Right
                            };
                        }
                    }
                    _ => {}
                }
            }
        }

        if self.habitat == PetHabitatMode::FreeRoam
            && !self.dragging
            && !self.is_busy
            && self.perimeter_lap.is_none()
            && self.transient_motion.is_none()
            && self.active_scene == PetScene::None
            && self.active_routine.is_none()
            && self.active_toy.is_none()
            && !self.cursor_chase
            && self.toss_vx_px.abs() <= 8.0
            && !self.physics.is_rubbing_active()
        {
            if !settings.allow_wander
                || self.quiet_mode
                || self.focus.status == PetFocusStatus::Running
                || mood.is_sleep_state()
            {
                self.target_norm = None;
                self.next_wander_at = None;
            } else if let Some(target) = self.target_norm {
                if self.walk_prepare_secs > 0.0 {
                    self.walk_prepare_secs = (self.walk_prepare_secs - dt).max(0.0);
                } else {
                    let pet_size = (
                        ROAM_PET_BASE_W_PX * rem_scale,
                        ROAM_PET_BASE_H_PX * rem_scale,
                    );
                    let (min_x, max_x, min_y, max_y) = Self::safe_area_px(window_size_px, pet_size);
                    let span_x = (max_x - min_x).max(1.0);
                    let span_y = (max_y - min_y).max(1.0);
                    let cur_px = self.clamped_pixel_pos(window_size_px, pet_size);
                    let tgt_px = (min_x + target.0 * span_x, min_y + target.1 * span_y);
                    let dx = tgt_px.0 - cur_px.0;
                    let dy = tgt_px.1 - cur_px.1;
                    let dist = dx.hypot(dy);

                    let progress =
                        (self.walk_traveled_px / self.walk_total_dist_px.max(1.0)).clamp(0.0, 1.0);
                    let ease_in = (progress / 0.18).clamp(0.32, 1.0);
                    let ease_out = ((1.0 - progress) / 0.22).clamp(0.28, 1.0);
                    let speed_scale = ease_in.min(ease_out);
                    let base_speed = match (mood, self.weather) {
                        (PetMood::OnFire, _) => 68.0,
                        (_, PetWeather::Rainy | PetWeather::Thunder) => 62.0,
                        (_, PetWeather::Snowy) => 44.0,
                        _ => 54.0,
                    };
                    let step_px = base_speed * speed_scale * rem_scale * dt;

                    if dx.abs() > 1.0 {
                        self.facing = if dx < 0.0 {
                            PetFacing::Left
                        } else {
                            PetFacing::Right
                        };
                    }

                    if dist <= step_px.max(2.0) {
                        self.pos_norm = target;
                        self.target_norm = None;
                        self.walk_traveled_px = self.walk_total_dist_px;
                        self.physics.trigger_drop_bounce();
                        self.schedule_next_wander(mood, now);
                        pos_changed = true;
                    } else {
                        let ratio = step_px / dist;
                        let next_x = (cur_px.0 + dx * ratio).clamp(min_x, max_x);
                        let next_y = (cur_px.1 + dy * ratio).clamp(min_y, max_y);
                        self.walk_traveled_px += step_px;
                        self.pos_norm = (
                            ((next_x - min_x) / span_x).clamp(0.0, 1.0),
                            ((next_y - min_y) / span_y).clamp(0.0, 1.0),
                        );
                        pos_changed = true;
                    }
                }
            } else if !modal_open {
                match self.next_wander_at {
                    None => self.schedule_next_wander(mood, now),
                    Some(due) if now >= due => {
                        self.micro_action = PetMicroAction::None;
                        self.micro_until = None;
                        let roll = self.next_f32();
                        if settings.daily_routine_enabled && roll < 0.48 {
                            let activity = self
                                .pick_routine_for_daypart(self.current_daypart, self.is_weekend);
                            let dur = Duration::from_secs_f32(18.0 + self.next_f32() * 14.0);
                            self.active_routine = Some(activity);
                            self.routine_until = Some(now + dur);
                            self.routine_manual = false;
                        } else if (if settings.daily_routine_enabled {
                            self.current_daypart == PetDaypart::LateNight
                        } else {
                            Self::is_late_night_now()
                        }) && roll < 0.62
                        {
                            let dur = Duration::from_secs_f32(30.0 + self.next_f32() * 25.0);
                            self.trigger_scene(PetScene::NightSleep, dur, None, mood, now);
                        } else if self.weather == PetWeather::Sunny && roll < 0.68 {
                            let dur = Duration::from_secs_f32(22.0 + self.next_f32() * 18.0);
                            self.trigger_scene(PetScene::BeachSunbathe, dur, None, mood, now);
                        } else if roll < 0.78 {
                            let dur = Duration::from_secs_f32(10.0 + self.next_f32() * 8.0);
                            self.trigger_scene(PetScene::Mischief, dur, None, mood, now);
                        } else if let Some(target) = self.pick_wander_target(
                            window_size_px,
                            rem_scale,
                            settings.wander_zone,
                            cursor_px,
                        ) {
                            self.begin_walk_to(target, window_size_px, rem_scale);
                        } else {
                            self.schedule_next_wander(mood, now);
                        }
                    }
                    Some(_) => {
                        // Trigger spontaneous idle micro-action while waiting
                        if self.micro_action == PetMicroAction::None {
                            match self.next_micro_at {
                                None => self.schedule_next_micro(mood, now),
                                Some(micro_due) if now >= micro_due => {
                                    let (action, dur) = self.pick_micro_action();
                                    self.micro_action = action;
                                    self.micro_until = Some(now + dur);
                                }
                                Some(_) => {}
                            }
                        }
                    }
                }
            }
        }

        let resolved = self.resolve_motion(mood, now);
        self.motion = resolved;

        // Advance continuous spring physics matching resolved motion
        let sleeping = matches!(
            resolved,
            PetMotion::Sleep
                | PetMotion::NightSleep
                | PetMotion::BeachSunbathe
                | PetMotion::Routine(
                    PetRoutineActivity::MiddayNap | PetRoutineActivity::LateNightDoze
                )
        );
        let bonded_near = self.bond_tier >= PetBondTier::Synced && self.physics.cursor_near;
        let tail_speed = match resolved {
            PetMotion::Sleep
            | PetMotion::NightSleep
            | PetMotion::TummyFull
            | PetMotion::Routine(
                PetRoutineActivity::MiddayNap | PetRoutineActivity::LateNightDoze,
            ) => 1.5,
            PetMotion::Celebrate
            | PetMotion::LevelUp
            | PetMotion::ComboDelight
            | PetMotion::Petted
            | PetMotion::Rubbing
            | PetMotion::Trick
            | PetMotion::BellyTickle => 11.5,
            PetMotion::Busy | PetMotion::ToyChase | PetMotion::Eating | PetMotion::Typing => 10.0,
            PetMotion::Walk
            | PetMotion::Alert
            | PetMotion::Routine(
                PetRoutineActivity::FocusedPatrol | PetRoutineActivity::SunsetStroll,
            ) => 7.5,
            PetMotion::Routine(PetRoutineActivity::WeekendLounge) => 6.2,
            PetMotion::Routine(_) => 3.4,
            PetMotion::Focusing | PetMotion::EdgePerch => 2.2,
            _ if bonded_near => 7.2,
            _ if self.hovering_pet || self.physics.cursor_near => 5.8,
            _ => 2.8,
        };
        let (target_tilt, target_nod, target_ear_l, target_ear_r) = match resolved {
            PetMotion::Rubbing | PetMotion::Petted | PetMotion::BellyTickle => {
                (0.08, 0.10, -0.34, -0.34)
            }
            PetMotion::ComboDelight
            | PetMotion::Celebrate
            | PetMotion::LevelUp
            | PetMotion::Trick => (0.0, -0.06, 0.16, 0.16),
            PetMotion::Eating => (0.04, 0.14, 0.08, 0.08),
            PetMotion::TummyFull => (-0.06, 0.10, -0.22, -0.22),
            PetMotion::TailPoke => (-0.20, -0.08, -0.35, -0.35),
            PetMotion::PickedUp => (0.0, 0.12, -0.28, -0.28),
            PetMotion::Stumble => (-0.12, -0.06, 0.24, -0.18),
            PetMotion::Mischief => (-0.15, 0.05, 0.10, -0.12),
            PetMotion::Typing => (0.04, 0.12, 0.06, 0.06),
            PetMotion::Alert => (-0.08, -0.08, 0.34, 0.34),
            PetMotion::Focusing => (0.04, 0.08, -0.10, -0.10),
            PetMotion::EdgePerch => (0.14, 0.04, 0.12, 0.12),
            _ if self.is_thunder_cowering(now) => (0.0, 0.14, -0.45, -0.45),
            _ if self.micro_action == PetMicroAction::LookAround => {
                let s = (self.elapsed_secs * 3.0).sin();
                (s * 0.16, 0.0, s * 0.08, -s * 0.08)
            }
            _ if bonded_near => (
                self.physics.look_x * 0.14 + 0.06,
                (self.physics.look_y * 0.08).max(0.02),
                0.0,
                0.0,
            ),
            _ => (
                self.physics.look_x * 0.14,
                self.physics.look_y * 0.08,
                0.0,
                0.0,
            ),
        };

        self.physics.step_physics(
            dt,
            self.dragging,
            sleeping,
            tail_speed,
            target_tilt,
            target_nod,
            target_ear_l,
            target_ear_r,
        );

        pos_changed
    }
}

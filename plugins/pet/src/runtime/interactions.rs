use crate::model::{
    PetDaypart, PetHabitatMode, PetMood, PetScene, PetSpecies, PetTouchZone, PetWanderZone,
};
use web_time::{Duration, Instant};

use super::*;

impl PetRuntimeState {
    pub fn trigger_celebrate(&mut self, message: Option<String>, mood: PetMood, now: Instant) {
        self.clear_scene();
        self.micro_action = PetMicroAction::None;
        self.transient_motion = Some((PetMotion::Celebrate, now + CELEBRATE_DURATION));
        self.physics.trigger_jump(1.35);
        if let Some(msg) = message {
            self.set_speech_bubble(msg, SPEECH_BUBBLE_DURATION, None, now);
        }
        self.motion = self.resolve_motion(mood, now);
    }

    pub fn trigger_stumble(&mut self, message: Option<String>, mood: PetMood, now: Instant) {
        self.micro_action = PetMicroAction::None;
        self.transient_motion = Some((PetMotion::Stumble, now + STUMBLE_DURATION));
        self.physics.trigger_startle();
        if let Some(msg) = message {
            self.set_speech_bubble(msg, SPEECH_BUBBLE_DURATION, None, now);
        }
        self.motion = self.resolve_motion(mood, now);
    }

    pub fn trigger_petted(&mut self, message: String, mood: PetMood, now: Instant) {
        self.micro_action = PetMicroAction::None;
        let in_combo_window = self
            .last_petted_at
            .is_some_and(|prev| now.saturating_duration_since(prev) <= PET_COMBO_WINDOW);
        if in_combo_window {
            self.pet_combo_count = self.pet_combo_count.saturating_add(1);
        } else {
            self.pet_combo_count = 1;
        }
        self.last_petted_at = Some(now);
        self.physics.trigger_pet_squish();

        let keep_higher_transient = self.transient_motion.is_some_and(|(m, until)| {
            now < until
                && matches!(
                    m,
                    PetMotion::Celebrate | PetMotion::Stumble | PetMotion::LevelUp
                )
        });
        if !keep_higher_transient {
            if self.pet_combo_count >= 3 {
                self.transient_motion =
                    Some((PetMotion::ComboDelight, now + COMBO_DELIGHT_DURATION));
                self.physics.trigger_jump(1.1);
            } else {
                self.transient_motion = Some((PetMotion::Petted, now + PETTED_DURATION));
            }
        }
        self.set_speech_bubble(message, SPEECH_BUBBLE_DURATION, None, now);
        self.motion = self.resolve_motion(mood, now);
    }

    pub fn trigger_feed_treat(&mut self, species: PetSpecies, mood: PetMood, now: Instant) {
        self.clear_scene();
        self.micro_action = PetMicroAction::None;
        self.target_norm = None;
        self.active_toy = None;
        self.toss_vx_px = 0.0;

        let in_window = self
            .last_fed_at
            .is_some_and(|prev| now.saturating_duration_since(prev) <= FEED_COMBO_WINDOW);
        if in_window {
            self.feed_combo_count = self.feed_combo_count.saturating_add(1);
        } else {
            self.feed_combo_count = 1;
        }
        self.last_fed_at = Some(now);
        self.session_interactions = self.session_interactions.saturating_add(1);

        if self.feed_combo_count >= 3 {
            self.feed_combo_count = 0;
            self.active_treat = None;
            self.transient_motion = Some((PetMotion::TummyFull, now + TUMMY_FULL_DURATION));
            self.physics.trigger_belly_wiggle();
            self.set_speech_bubble(
                rust_i18n::t!("pet.feed.full").into_owned(),
                SPEECH_BUBBLE_DURATION,
                None,
                now,
            );
        } else {
            self.active_treat = Some(PetTreat {
                progress: 0.0,
                expires_at: now + EATING_DURATION,
                next_munch_stage: 0,
            });
            self.transient_motion = Some((PetMotion::Eating, now + EATING_DURATION));
            self.physics.trigger_munch_nod();
            self.set_speech_bubble(species.feed_message(), SPEECH_BUBBLE_DURATION, None, now);
        }
        self.motion = self.resolve_motion(mood, now);
    }

    pub fn trigger_trick(&mut self, species: PetSpecies, mood: PetMood, now: Instant) {
        self.clear_scene();
        self.micro_action = PetMicroAction::None;
        self.target_norm = None;
        self.toss_vx_px = 0.0;
        self.session_interactions = self.session_interactions.saturating_add(1);
        self.trick_progress = 0.0;
        self.transient_motion = Some((PetMotion::Trick, now + TRICK_DURATION));
        self.physics.trigger_trick_spin();
        self.set_speech_bubble(species.trick_message(), SPEECH_BUBBLE_DURATION, None, now);
        self.motion = self.resolve_motion(mood, now);
    }

    pub fn trigger_zone_touch(
        &mut self,
        zone: PetTouchZone,
        head_message: String,
        mood: PetMood,
        now: Instant,
    ) {
        self.session_interactions = self.session_interactions.saturating_add(1);
        match zone {
            PetTouchZone::Head => {
                self.trigger_petted(head_message, mood, now);
            }
            PetTouchZone::Belly => {
                self.clear_scene();
                self.micro_action = PetMicroAction::None;
                self.transient_motion = Some((PetMotion::BellyTickle, now + BELLY_TICKLE_DURATION));
                self.physics.trigger_belly_wiggle();
                self.set_speech_bubble(
                    rust_i18n::t!("pet.touch.belly_tickle").into_owned(),
                    SPEECH_BUBBLE_DURATION,
                    None,
                    now,
                );
                self.motion = self.resolve_motion(mood, now);
            }
            PetTouchZone::Tail => {
                self.clear_scene();
                self.micro_action = PetMicroAction::None;
                self.facing = match self.facing {
                    PetFacing::Left => PetFacing::Right,
                    PetFacing::Right => PetFacing::Left,
                };
                self.transient_motion = Some((PetMotion::TailPoke, now + TAIL_POKE_DURATION));
                self.physics.trigger_tail_startle();
                self.set_speech_bubble(
                    rust_i18n::t!("pet.touch.tail_poke").into_owned(),
                    SPEECH_BUBBLE_DURATION,
                    None,
                    now,
                );
                self.motion = self.resolve_motion(mood, now);
            }
        }
    }

    pub fn pick_contextual_click_quip(&mut self, fallback: &str) -> String {
        if self.daily_routine_enabled {
            let use_contextual = (self.next_u64() & 1) == 0;
            if use_contextual {
                let keys: [&str; 2] = if self.is_weekend && (self.next_u64() & 1) == 0 {
                    ["pet.click.routine.weekend_1", "pet.click.routine.weekend_2"]
                } else {
                    match self.current_daypart {
                        PetDaypart::EarlyMorning => [
                            "pet.click.routine.early_morning_1",
                            "pet.click.routine.early_morning_2",
                        ],
                        PetDaypart::MorningWork => [
                            "pet.click.routine.morning_work_1",
                            "pet.click.routine.morning_work_2",
                        ],
                        PetDaypart::MiddayBreak => [
                            "pet.click.routine.midday_break_1",
                            "pet.click.routine.midday_break_2",
                        ],
                        PetDaypart::AfternoonTea => [
                            "pet.click.routine.afternoon_tea_1",
                            "pet.click.routine.afternoon_tea_2",
                        ],
                        PetDaypart::EveningWindDown => [
                            "pet.click.routine.evening_wind_down_1",
                            "pet.click.routine.evening_wind_down_2",
                        ],
                        PetDaypart::NightCompanion => [
                            "pet.click.routine.night_companion_1",
                            "pet.click.routine.night_companion_2",
                        ],
                        PetDaypart::LateNight => [
                            "pet.click.routine.late_night_1",
                            "pet.click.routine.late_night_2",
                        ],
                    }
                };
                let idx = (self.next_u64() as usize) % keys.len();
                let msg = rust_i18n::t!(keys[idx]).into_owned();
                if !msg.is_empty() {
                    return msg;
                }
            }
        }
        const KEYS: [&str; 6] = [
            "pet.click.quip_1",
            "pet.click.quip_2",
            "pet.click.quip_3",
            "pet.click.quip_4",
            "pet.click.quip_5",
            "pet.click.quip_6",
        ];
        let len = KEYS.len();
        let mut idx = (self.next_u64() as usize) % len;
        if len > 1 && self.last_click_quip_ix == Some(idx) {
            idx = (idx + 1) % len;
        }
        self.last_click_quip_ix = Some(idx);
        let msg = rust_i18n::t!(KEYS[idx]).into_owned();
        if msg.is_empty() {
            fallback.to_owned()
        } else {
            msg
        }
    }

    /// Dispatches a lively, non-repeating random interaction when the user clicks the pet.
    /// Preserves rapid-click combo escalation, intuitive first-touch belly/tail responses,
    /// and keeps docked pets docked while offering extra roam actions in FreeRoam mode.
    #[allow(clippy::too_many_arguments)]
    pub fn trigger_random_click_interaction(
        &mut self,
        zone: PetTouchZone,
        species: PetSpecies,
        head_fallback_msg: String,
        window_size_px: (f32, f32),
        rem_scale: f32,
        wander_zone: PetWanderZone,
        cursor_px: Option<(f32, f32)>,
        mood: PetMood,
        now: Instant,
    ) -> PetClickOutcome {
        self.session_interactions = self.session_interactions.saturating_add(1);
        let in_combo_window = self
            .last_petted_at
            .is_some_and(|prev| now.saturating_duration_since(prev) <= PET_COMBO_WINDOW);
        if in_combo_window {
            self.pet_combo_count = self.pet_combo_count.saturating_add(1);
        } else {
            self.pet_combo_count = 1;
        }
        self.last_petted_at = Some(now);

        if self.pet_combo_count >= 3 {
            self.pet_combo_count = 0;
            self.clear_scene();
            self.micro_action = PetMicroAction::None;
            self.transient_motion = Some((PetMotion::ComboDelight, now + COMBO_DELIGHT_DURATION));
            self.physics.trigger_pet_squish();
            self.physics.trigger_jump(1.15);
            self.trigger_rainbow(Duration::from_secs(6), now);
            self.set_speech_bubble(
                rust_i18n::t!("pet.combo_delight").into_owned(),
                SPEECH_BUBBLE_DURATION,
                None,
                now,
            );
            self.motion = self.resolve_motion(mood, now);
            self.last_click_outcome = Some(PetClickOutcome::ComboDelight);
            return PetClickOutcome::ComboDelight;
        }

        let is_roam = self.habitat == PetHabitatMode::FreeRoam;
        let outcome = match zone {
            PetTouchZone::Belly
                if self.last_click_outcome != Some(PetClickOutcome::BellyTickle) =>
            {
                PetClickOutcome::BellyTickle
            }
            PetTouchZone::Tail if self.last_click_outcome != Some(PetClickOutcome::TailPoke) => {
                PetClickOutcome::TailPoke
            }
            _ => {
                let mut pool: Vec<PetClickOutcome> = match zone {
                    PetTouchZone::Head => {
                        let mut p = vec![
                            PetClickOutcome::PettedQuip,
                            PetClickOutcome::CelebrateJump,
                            PetClickOutcome::SpontaneousTrick,
                            PetClickOutcome::SurpriseSnack,
                            PetClickOutcome::RainbowSurprise,
                            PetClickOutcome::PlayfulMicroAction,
                            PetClickOutcome::MischiefPose,
                            PetClickOutcome::OutfitChange,
                            PetClickOutcome::DanceSpin,
                        ];
                        if is_roam {
                            p.push(PetClickOutcome::ToyToss);
                            p.push(PetClickOutcome::QuickStroll);
                            p.push(PetClickOutcome::PerimeterLap);
                        } else {
                            p.push(PetClickOutcome::StatusBarDash);
                        }
                        p
                    }
                    PetTouchZone::Belly => {
                        let mut p = vec![
                            PetClickOutcome::BellyTickle,
                            PetClickOutcome::CelebrateJump,
                            PetClickOutcome::SurpriseSnack,
                            PetClickOutcome::PlayfulMicroAction,
                            PetClickOutcome::RainbowSurprise,
                            PetClickOutcome::OutfitChange,
                            PetClickOutcome::DanceSpin,
                        ];
                        if is_roam {
                            p.push(PetClickOutcome::ToyToss);
                        } else {
                            p.push(PetClickOutcome::StatusBarDash);
                        }
                        p
                    }
                    PetTouchZone::Tail => {
                        let mut p = vec![
                            PetClickOutcome::TailPoke,
                            PetClickOutcome::MischiefPose,
                            PetClickOutcome::SpontaneousTrick,
                            PetClickOutcome::PlayfulMicroAction,
                            PetClickOutcome::OutfitChange,
                            PetClickOutcome::DanceSpin,
                        ];
                        if is_roam {
                            p.push(PetClickOutcome::QuickStroll);
                            p.push(PetClickOutcome::PerimeterLap);
                        } else {
                            p.push(PetClickOutcome::StatusBarDash);
                        }
                        p
                    }
                };
                if let Some(prev) = self.last_click_outcome
                    && pool.len() > 1
                {
                    pool.retain(|&candidate| candidate != prev);
                }
                let idx = (self.next_u64() as usize) % pool.len();
                pool[idx]
            }
        };

        match outcome {
            PetClickOutcome::ComboDelight => unreachable!(),
            PetClickOutcome::PettedQuip => {
                self.clear_scene();
                self.micro_action = PetMicroAction::None;
                self.physics.trigger_pet_squish();
                self.transient_motion = Some((PetMotion::Petted, now + PETTED_DURATION));
                let msg = self.pick_contextual_click_quip(&head_fallback_msg);
                self.set_speech_bubble(msg, SPEECH_BUBBLE_DURATION, None, now);
                self.motion = self.resolve_motion(mood, now);
            }
            PetClickOutcome::CelebrateJump => {
                self.trigger_celebrate(
                    Some(rust_i18n::t!("pet.click.celebrate").into_owned()),
                    mood,
                    now,
                );
            }
            PetClickOutcome::SpontaneousTrick => {
                self.trigger_trick(species, mood, now);
            }
            PetClickOutcome::SurpriseSnack => {
                self.trigger_feed_treat(species, mood, now);
            }
            PetClickOutcome::RainbowSurprise => {
                self.clear_scene();
                self.micro_action = PetMicroAction::None;
                self.transient_motion = Some((PetMotion::Celebrate, now + CELEBRATE_DURATION));
                self.physics.trigger_jump(1.15);
                self.trigger_rainbow(Duration::from_secs(6), now);
                self.set_speech_bubble(
                    rust_i18n::t!("pet.click.rainbow").into_owned(),
                    SPEECH_BUBBLE_DURATION,
                    None,
                    now,
                );
                self.motion = self.resolve_motion(mood, now);
            }
            PetClickOutcome::PlayfulMicroAction => {
                self.clear_scene();
                self.transient_motion = None;
                self.physics.trigger_pet_squish();
                let (action, msg) = match (self.next_u64() % 4) as u8 {
                    0 => (
                        PetMicroAction::Stretch,
                        rust_i18n::t!("pet.click.micro_stretch").into_owned(),
                    ),
                    1 => (
                        PetMicroAction::LickPaw,
                        rust_i18n::t!("pet.click.micro_paw").into_owned(),
                    ),
                    2 => (
                        PetMicroAction::Yawn,
                        rust_i18n::t!("pet.click.micro_yawn").into_owned(),
                    ),
                    _ => (
                        PetMicroAction::LookAround,
                        rust_i18n::t!("pet.click.micro_look").into_owned(),
                    ),
                };
                self.micro_action = action;
                self.micro_until = Some(now + Duration::from_millis(2_400));
                self.set_speech_bubble(msg, SPEECH_BUBBLE_DURATION, None, now);
                self.motion = self.resolve_motion(mood, now);
            }
            PetClickOutcome::MischiefPose => {
                self.trigger_scene(
                    PetScene::Mischief,
                    Duration::from_secs(5),
                    Some(rust_i18n::t!("pet.click.mischief").into_owned()),
                    mood,
                    now,
                );
                self.physics.trigger_pet_squish();
                self.physics.trigger_ear_twitch(true);
            }
            PetClickOutcome::BellyTickle => {
                self.clear_scene();
                self.micro_action = PetMicroAction::None;
                self.transient_motion = Some((PetMotion::BellyTickle, now + BELLY_TICKLE_DURATION));
                self.physics.trigger_belly_wiggle();
                self.set_speech_bubble(
                    rust_i18n::t!("pet.touch.belly_tickle").into_owned(),
                    SPEECH_BUBBLE_DURATION,
                    None,
                    now,
                );
                self.motion = self.resolve_motion(mood, now);
            }
            PetClickOutcome::TailPoke => {
                self.clear_scene();
                self.micro_action = PetMicroAction::None;
                self.facing = match self.facing {
                    PetFacing::Left => PetFacing::Right,
                    PetFacing::Right => PetFacing::Left,
                };
                self.transient_motion = Some((PetMotion::TailPoke, now + TAIL_POKE_DURATION));
                self.physics.trigger_tail_startle();
                self.set_speech_bubble(
                    rust_i18n::t!("pet.touch.tail_poke").into_owned(),
                    SPEECH_BUBBLE_DURATION,
                    None,
                    now,
                );
                self.motion = self.resolve_motion(mood, now);
            }
            PetClickOutcome::ToyToss => {
                self.throw_toy(window_size_px, rem_scale, mood, now);
                self.set_speech_bubble(
                    rust_i18n::t!("pet.toy_play").into_owned(),
                    SPEECH_BUBBLE_DURATION,
                    None,
                    now,
                );
            }
            PetClickOutcome::QuickStroll => {
                self.physics.trigger_pet_squish();
                self.trigger_stroll_now(
                    window_size_px,
                    rem_scale,
                    wander_zone,
                    cursor_px,
                    mood,
                    now,
                );
                self.set_speech_bubble(
                    rust_i18n::t!("pet.click.stroll").into_owned(),
                    SPEECH_BUBBLE_DURATION,
                    None,
                    now,
                );
            }
            PetClickOutcome::OutfitChange => {
                self.trigger_outfit_change(None, mood, now);
            }
            PetClickOutcome::StatusBarDash => {
                self.trigger_status_bar_dash(mood, now);
            }
            PetClickOutcome::PerimeterLap => {
                self.trigger_perimeter_lap(mood, now);
            }
            PetClickOutcome::DanceSpin => {
                self.clear_scene();
                self.micro_action = PetMicroAction::None;
                self.physics.trigger_jump(1.1);
                self.physics.trigger_belly_wiggle();
                self.rainbow_until = Some(now + Duration::from_secs(3));
                self.transient_motion = Some((PetMotion::Celebrate, now + CELEBRATE_DURATION));
                self.set_speech_bubble(
                    rust_i18n::t!("pet.click.dance_spin").into_owned(),
                    SPEECH_BUBBLE_DURATION,
                    None,
                    now,
                );
                self.motion = self.resolve_motion(mood, now);
            }
        }
        self.last_click_outcome = Some(outcome);
        outcome
    }

    /// Launches a brisk dash across the status bar track when docked.
    pub fn trigger_status_bar_dash(&mut self, mood: PetMood, now: Instant) {
        self.clear_scene();
        self.micro_action = PetMicroAction::None;
        self.physics.trigger_pet_squish();
        let target = if self.dock_offset_norm > 0.5 {
            0.08
        } else {
            0.92
        };
        self.dock_target_norm = Some(target);
        self.facing = if target < self.dock_offset_norm {
            PetFacing::Left
        } else {
            PetFacing::Right
        };
        self.set_speech_bubble(
            rust_i18n::t!("pet.click.status_dash").into_owned(),
            SPEECH_BUBBLE_DURATION,
            None,
            now,
        );
        self.motion = self.resolve_motion(mood, now);
    }

    /// Launches a full lap around the app window perimeter, returning to Docked if started there.
    pub fn trigger_perimeter_lap(&mut self, mood: PetMood, now: Instant) {
        self.clear_scene();
        self.micro_action = PetMicroAction::None;
        self.active_toy = None;
        self.cursor_chase = false;
        self.cursor_chase_moving = false;
        self.target_norm = None;
        self.dock_target_norm = None;
        self.edge_perch = None;
        let return_to_docked = self.habitat == PetHabitatMode::Docked;
        if return_to_docked {
            self.habitat = PetHabitatMode::FreeRoam;
            self.pos_norm = (0.94, 0.98);
        }
        let clockwise = (self.next_u64() & 1) == 0;
        let waypoints = if clockwise {
            vec![(0.04, 0.98), (0.04, 0.04), (0.96, 0.04), (0.96, 0.98)]
        } else {
            vec![(0.96, 0.04), (0.04, 0.04), (0.04, 0.98), (0.94, 0.98)]
        };
        self.perimeter_lap = Some(PetPerimeterLapState {
            waypoints,
            current_ix: 0,
            return_to_docked,
        });
        self.physics.trigger_jump(0.85);
        self.set_speech_bubble(
            rust_i18n::t!("pet.click.perimeter_lap").into_owned(),
            SPEECH_BUBBLE_DURATION,
            None,
            now,
        );
        self.motion = self.resolve_motion(mood, now);
    }

    pub fn trigger_outfit_change(
        &mut self,
        outfit_label: Option<&str>,
        mood: PetMood,
        now: Instant,
    ) {
        self.clear_scene();
        self.micro_action = PetMicroAction::None;
        self.physics.trigger_jump(1.0);
        self.transient_motion = Some((PetMotion::Celebrate, now + CELEBRATE_DURATION));
        let msg = match outfit_label {
            Some(name) => rust_i18n::t!("pet.outfit.changed", name = name).into_owned(),
            None => rust_i18n::t!("pet.outfit.cleared").into_owned(),
        };
        self.set_speech_bubble(msg, SPEECH_BUBBLE_DURATION, None, now);
        self.motion = self.resolve_motion(mood, now);
    }

    pub fn set_cursor_chase(&mut self, enabled: bool, mood: PetMood, now: Instant) {
        self.cursor_chase = enabled;
        self.cursor_chase_moving = false;
        self.cursor_chase_until = enabled.then(|| now + CURSOR_CHASE_MAX_DURATION);
        if enabled {
            self.clear_scene();
            self.edge_perch = None;
            self.micro_action = PetMicroAction::None;
            self.target_norm = None;
            self.dock_target_norm = None;
            self.perimeter_lap = None;
            self.active_toy = None;
            self.toss_vx_px = 0.0;
            self.physics.trigger_ear_twitch(true);
            self.physics.trigger_ear_twitch(false);
            self.set_speech_bubble(
                rust_i18n::t!("pet.chase.start").into_owned(),
                SPEECH_BUBBLE_DURATION,
                None,
                now,
            );
        } else {
            self.set_speech_bubble(
                rust_i18n::t!("pet.chase.stop").into_owned(),
                SPEECH_BUBBLE_DURATION,
                None,
                now,
            );
        }
        self.motion = self.resolve_motion(mood, now);
    }

    pub fn trigger_scroll_tickle(&mut self, delta_y: f32, mood: PetMood, now: Instant) {
        if self
            .last_scroll_at
            .is_some_and(|prev| now.saturating_duration_since(prev) < Duration::from_millis(90))
        {
            return;
        }
        self.last_scroll_at = Some(now);
        self.clear_scene();
        self.micro_action = PetMicroAction::None;
        self.session_interactions = self.session_interactions.saturating_add(1);
        self.physics.trigger_scroll_hop(delta_y >= 0.0);
        self.motion = self.resolve_motion(mood, now);
    }
}

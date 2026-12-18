use web_time::{Duration, Instant};

use chrono::{Datelike, Local, Timelike, Weekday};

use crate::model::{
    PetBondTier, PetDaypart, PetFocusState, PetFocusStatus, PetGitEvent, PetHabitatMode, PetMood,
    PetRepoAlertState, PetReviewVerdict, PetRoutineActivity, PetScene, PetSettings, PetSpecies,
    PetTouchZone, PetWanderZone, PetWeather, PetWeatherMode, PetWorkspaceContext, default_roam_pos,
};
use crate::physics::PetPhysicsState;

pub const DOCK_DRAG_OUT_THRESHOLD_PX: f32 = 16.0;
pub const DOCK_SNAP_BOTTOM_PX: f32 = 36.0;
pub const CURSOR_AVOID_RADIUS_PX: f32 = 80.0;
pub const SAFE_MARGIN_X_PX: f32 = 12.0;
pub const TITLEBAR_SAFE_TOP_PX: f32 = 44.0;
pub const STATUSBAR_SAFE_BOTTOM_PX: f32 = 30.0;
pub const ROAM_PET_BASE_W_PX: f32 = 68.0;
pub const ROAM_PET_BASE_H_PX: f32 = 68.0;

pub const CELEBRATE_DURATION: Duration = Duration::from_millis(1_500);
pub const LEVEL_UP_DURATION: Duration = Duration::from_millis(2_500);
pub const STUMBLE_DURATION: Duration = Duration::from_millis(1_200);
pub const PETTED_DURATION: Duration = Duration::from_millis(1_150);
pub const COMBO_DELIGHT_DURATION: Duration = Duration::from_millis(1_700);
pub const PET_COMBO_WINDOW: Duration = Duration::from_millis(2_200);
pub const SPEECH_BUBBLE_DURATION: Duration = Duration::from_millis(2_600);
pub const LIGHTNING_FLASH_DURATION: Duration = Duration::from_millis(280);
pub const TOY_PLAY_DURATION: Duration = Duration::from_millis(3_400);
pub const EATING_DURATION: Duration = Duration::from_millis(2_400);
pub const TUMMY_FULL_DURATION: Duration = Duration::from_millis(2_200);
pub const TRICK_DURATION: Duration = Duration::from_millis(1_800);
pub const BELLY_TICKLE_DURATION: Duration = Duration::from_millis(1_200);
pub const TAIL_POKE_DURATION: Duration = Duration::from_millis(1_100);
pub const CURSOR_CHASE_MAX_DURATION: Duration = Duration::from_secs(30);
pub const FEED_COMBO_WINDOW: Duration = Duration::from_secs(25);
pub const TYPING_DURATION: Duration = Duration::from_millis(1_500);
pub const TYPING_THROTTLE: Duration = Duration::from_millis(250);
pub const ALERT_DURATION: Duration = Duration::from_millis(1_800);
pub const LGTM_STAMP_DURATION: Duration = Duration::from_millis(2_400);
pub const RAINBOW_DURATION: Duration = Duration::from_secs(12);
pub const DIRTY_REMIND_COOLDOWN: Duration = Duration::from_secs(30 * 60);
pub const DIRTY_REMIND_THRESHOLD: usize = 15;

pub const ACTIVE_TICK_INTERVAL: Duration = Duration::from_millis(16);
pub const CALM_ANIM_TICK_INTERVAL: Duration = Duration::from_millis(33);
pub const AMBIENT_FX_TICK_INTERVAL: Duration = Duration::from_millis(66);
pub const IDLE_TICK_INTERVAL: Duration = Duration::from_millis(1_000);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PetFacing {
    Left,
    #[default]
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PetBubbleAction {
    OpenTerminal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PetGreetingSlot {
    Morning,
    Afternoon,
    LateNight,
}

pub fn detect_greeting_slot(hour: u32, minute: u32) -> Option<PetGreetingSlot> {
    let mins = hour * 60 + minute;
    if (6 * 60..=9 * 60 + 30).contains(&mins) {
        Some(PetGreetingSlot::Morning)
    } else if (13 * 60 + 30..=14 * 60 + 30).contains(&mins) {
        Some(PetGreetingSlot::Afternoon)
    } else if mins >= 23 * 60 + 30 || mins <= 3 * 60 {
        Some(PetGreetingSlot::LateNight)
    } else {
        None
    }
}

/// Maps local `(hour, minute)` into one of the seven daily routine windows.
pub fn detect_daypart(hour: u32, _minute: u32) -> PetDaypart {
    match hour % 24 {
        6..=8 => PetDaypart::EarlyMorning,
        9..=11 => PetDaypart::MorningWork,
        12..=13 => PetDaypart::MiddayBreak,
        14..=17 => PetDaypart::AfternoonTea,
        18..=20 => PetDaypart::EveningWindDown,
        21..=22 => PetDaypart::NightCompanion,
        _ => PetDaypart::LateNight,
    }
}

/// Returns `true` on Saturday or Sunday for weekend easter eggs.
pub fn is_weekend_weekday(weekday: Weekday) -> bool {
    matches!(weekday, Weekday::Sat | Weekday::Sun)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PetMotion {
    #[default]
    Idle,
    Sleep,
    Walk,
    Busy,
    PickedUp,
    Celebrate,
    Stumble,
    Petted,
    Rubbing,
    ComboDelight,
    ToyChase,
    LevelUp,
    BeachSunbathe,
    NightSleep,
    Mischief,
    Routine(PetRoutineActivity),
    Eating,
    TummyFull,
    Trick,
    BellyTickle,
    TailPoke,
    Typing,
    Focusing,
    EdgePerch,
    Alert,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PetTreat {
    pub progress: f32,
    pub expires_at: Instant,
    next_munch_stage: u8,
}

pub fn detect_touch_zone(rel_x: f32, rel_y: f32, facing: PetFacing) -> PetTouchZone {
    let rx = rel_x.clamp(0.0, 1.0);
    let ry = rel_y.clamp(0.0, 1.0);
    if ry < 0.44 {
        return PetTouchZone::Head;
    }
    let front_x = match facing {
        PetFacing::Right => rx,
        PetFacing::Left => 1.0 - rx,
    };
    if front_x < 0.30 {
        PetTouchZone::Tail
    } else {
        PetTouchZone::Belly
    }
}

/// Spontaneous idle micro-behaviors so the pet feels alive even when parked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PetMicroAction {
    #[default]
    None,
    Stretch,
    LickPaw,
    Yawn,
    LookAround,
    EarTwitch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BubbleHorizontalAlign {
    Left,
    Center,
    Right,
}

pub fn bubble_horizontal_align(left_px: f32, window_w_px: f32) -> BubbleHorizontalAlign {
    let ratio = if window_w_px > 1.0 {
        left_px / window_w_px
    } else {
        0.5
    };
    if ratio > 0.65 {
        BubbleHorizontalAlign::Right
    } else if ratio < 0.25 {
        BubbleHorizontalAlign::Left
    } else {
        BubbleHorizontalAlign::Center
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PetToy {
    pub origin_norm: (f32, f32),
    pub pos_norm: (f32, f32),
    pub arc_progress: f32,
    pub caught: bool,
    pub spin: f32,
    pub rally_count: u8,
    pub expires_at: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PetPointerReleaseOutcome {
    Clicked,
    DockedInStatusBar,
    DroppedInWindow((f32, f32)),
    None,
}

/// Distinct playful reactions triggered when clicking the pet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PetClickOutcome {
    ComboDelight,
    PettedQuip,
    CelebrateJump,
    SpontaneousTrick,
    SurpriseSnack,
    RainbowSurprise,
    PlayfulMicroAction,
    MischiefPose,
    BellyTickle,
    TailPoke,
    ToyToss,
    QuickStroll,
    OutfitChange,
    StatusBarDash,
    PerimeterLap,
    DanceSpin,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PetPerimeterLapState {
    pub waypoints: Vec<(f32, f32)>,
    pub current_ix: usize,
    pub return_to_docked: bool,
}

#[derive(Clone, Debug)]
pub struct PetRuntimeState {
    pub habitat: PetHabitatMode,
    pub motion: PetMotion,
    pub facing: PetFacing,
    pub pos_norm: (f32, f32),
    pub target_norm: Option<(f32, f32)>,
    walk_total_dist_px: f32,
    walk_traveled_px: f32,
    walk_prepare_secs: f32,
    pub dragging: bool,
    pub pressed_in_dock: bool,
    pub drag_origin_px: Option<(f32, f32)>,
    pub drag_moved_past_threshold: bool,
    pub hovering_dock_zone: bool,
    pub hovering_pet: bool,
    pub is_busy: bool,
    pub busy_label: Option<String>,
    pub transient_motion: Option<(PetMotion, Instant)>,
    pub next_wander_at: Option<Instant>,
    pub speech_bubble: Option<(String, Instant)>,
    pub pending_bubble_action: Option<PetBubbleAction>,
    pub weather: PetWeather,
    weather_mode: PetWeatherMode,
    pub next_weather_at: Option<Instant>,
    pub lightning_flash_until: Option<Instant>,
    next_lightning_at: Option<Instant>,
    pub thunder_cower_until: Option<Instant>,
    pub rainbow_until: Option<Instant>,
    pub recent_positive_until: Option<Instant>,
    pub consecutive_failures: u8,
    auto_weather_override: bool,
    last_greeting_slot: Option<(String, PetGreetingSlot)>,
    last_daypart_greeted: Option<(String, PetDaypart)>,
    pub current_daypart: PetDaypart,
    pub is_weekend: bool,
    pub daily_routine_enabled: bool,
    pub active_routine: Option<PetRoutineActivity>,
    pub routine_until: Option<Instant>,
    pub routine_manual: bool,
    pub active_scene: PetScene,
    pub scene_until: Option<Instant>,
    pub micro_action: PetMicroAction,
    pub micro_until: Option<Instant>,
    pub next_micro_at: Option<Instant>,
    pub pet_combo_count: u8,
    pub last_petted_at: Option<Instant>,
    pub active_toy: Option<PetToy>,
    pub active_treat: Option<PetTreat>,
    pub feed_combo_count: u8,
    pub last_fed_at: Option<Instant>,
    pub cursor_chase: bool,
    pub cursor_chase_until: Option<Instant>,
    pub cursor_chase_moving: bool,
    pub toss_vx_px: f32,
    last_drag_sample: Option<(f32, Instant)>,
    last_drag_vx_px: f32,
    pub trick_progress: f32,
    pub session_interactions: u32,
    pub pending_click_zone: Option<PetTouchZone>,
    pub last_click_outcome: Option<PetClickOutcome>,
    last_click_quip_ix: Option<usize>,
    last_scroll_at: Option<Instant>,
    pub workspace: PetWorkspaceContext,
    pub typing_until: Option<Instant>,
    last_typing_pulse_at: Option<Instant>,
    last_dirty_remind: Option<(String, Instant)>,
    pub lgtm_stamp_until: Option<Instant>,
    pub focus: PetFocusState,
    pub pending_focus_completed_minutes: Option<u32>,
    pub edge_perch: Option<PetFacing>,
    pub bond_tier: PetBondTier,
    pub reduced_motion: bool,
    pub quiet_mode: bool,
    pub dock_offset_norm: f32,
    pub dock_target_norm: Option<f32>,
    dock_next_wander_at: Option<Instant>,
    pub perimeter_lap: Option<PetPerimeterLapState>,
    busy_patrol_dir: f32,
    pub physics: PetPhysicsState,
    pub anim_tick: u32,
    pub elapsed_secs: f32,
    rng_state: u64,
}

impl Default for PetRuntimeState {
    fn default() -> Self {
        Self::new(PetHabitatMode::Docked, default_roam_pos())
    }
}

impl PetRuntimeState {
    pub fn new(habitat: PetHabitatMode, pos_norm: (f32, f32)) -> Self {
        Self {
            habitat,
            motion: PetMotion::Idle,
            facing: PetFacing::Right,
            pos_norm: (pos_norm.0.clamp(0.0, 1.0), pos_norm.1.clamp(0.0, 1.0)),
            target_norm: None,
            walk_total_dist_px: 0.0,
            walk_traveled_px: 0.0,
            walk_prepare_secs: 0.0,
            dragging: false,
            pressed_in_dock: false,
            drag_origin_px: None,
            drag_moved_past_threshold: false,
            hovering_dock_zone: false,
            hovering_pet: false,
            is_busy: false,
            busy_label: None,
            transient_motion: None,
            next_wander_at: None,
            speech_bubble: None,
            pending_bubble_action: None,
            weather: PetWeather::Sunny,
            weather_mode: PetWeatherMode::Auto,
            next_weather_at: None,
            lightning_flash_until: None,
            next_lightning_at: None,
            thunder_cower_until: None,
            rainbow_until: None,
            recent_positive_until: None,
            consecutive_failures: 0,
            auto_weather_override: false,
            last_greeting_slot: None,
            last_daypart_greeted: None,
            current_daypart: PetDaypart::MorningWork,
            is_weekend: false,
            daily_routine_enabled: true,
            active_routine: None,
            routine_until: None,
            routine_manual: false,
            active_scene: PetScene::None,
            scene_until: None,
            micro_action: PetMicroAction::None,
            micro_until: None,
            next_micro_at: None,
            pet_combo_count: 0,
            last_petted_at: None,
            active_toy: None,
            active_treat: None,
            feed_combo_count: 0,
            last_fed_at: None,
            cursor_chase: false,
            cursor_chase_until: None,
            cursor_chase_moving: false,
            toss_vx_px: 0.0,
            last_drag_sample: None,
            last_drag_vx_px: 0.0,
            trick_progress: 0.0,
            session_interactions: 0,
            pending_click_zone: None,
            last_click_outcome: None,
            last_click_quip_ix: None,
            last_scroll_at: None,
            workspace: PetWorkspaceContext::default(),
            typing_until: None,
            last_typing_pulse_at: None,
            last_dirty_remind: None,
            lgtm_stamp_until: None,
            focus: PetFocusState::default(),
            pending_focus_completed_minutes: None,
            edge_perch: None,
            bond_tier: PetBondTier::Acquaintance,
            reduced_motion: false,
            quiet_mode: false,
            dock_offset_norm: 0.5,
            dock_target_norm: None,
            dock_next_wander_at: None,
            perimeter_lap: None,
            busy_patrol_dir: 1.0,
            physics: PetPhysicsState::new(),
            anim_tick: 0,
            elapsed_secs: 0.0,
            rng_state: 0x9E37_79B9_7F4A_7C15,
        }
    }

    pub fn from_settings(settings: &PetSettings) -> Self {
        let mut state = Self::new(settings.habitat, settings.roam_pos);
        state.weather_mode = settings.weather_mode;
        if let Some(fixed) = settings.weather_mode.fixed_weather() {
            state.weather = fixed;
        }
        state.reduced_motion = settings.reduced_motion;
        state.quiet_mode = settings.quiet_mode;
        state.daily_routine_enabled = settings.daily_routine_enabled;
        state.bond_tier = settings.bond.tier();
        state
    }

    pub fn sync_clock(&mut self, hour: u32, minute: u32, is_weekend: bool) {
        self.current_daypart = detect_daypart(hour, minute);
        self.is_weekend = is_weekend;
    }

    pub fn clear_routine(&mut self) {
        self.active_routine = None;
        self.routine_until = None;
        self.routine_manual = false;
    }

    /// Manually triggers or toggles a daily routine activity preview (including the weekend easter egg).
    /// Returns `true` if the activity is now active, or `false` if it was toggled off.
    pub fn trigger_routine_preview(
        &mut self,
        activity: PetRoutineActivity,
        mood: PetMood,
        now: Instant,
    ) -> bool {
        if self.active_routine == Some(activity) && self.routine_manual {
            self.clear_routine();
            self.motion = self.resolve_motion(mood, now);
            return false;
        }
        self.clear_scene();
        self.micro_action = PetMicroAction::None;
        self.micro_until = None;
        self.target_norm = None;
        self.dock_target_norm = None;
        self.perimeter_lap = None;
        self.active_toy = None;
        self.cursor_chase = false;
        self.cursor_chase_until = None;
        self.cursor_chase_moving = false;
        self.active_routine = Some(activity);
        self.routine_until = Some(now + activity.preview_duration());
        self.routine_manual = true;
        self.physics.trigger_pet_squish();
        self.set_speech_bubble(
            activity.bubble_message(),
            SPEECH_BUBBLE_DURATION,
            None,
            now,
        );
        self.motion = self.resolve_motion(mood, now);
        true
    }

    pub fn pick_routine_for_daypart(
        &mut self,
        daypart: PetDaypart,
        is_weekend: bool,
    ) -> PetRoutineActivity {
        if is_weekend {
            let weekend_chance = if daypart == PetDaypart::LateNight {
                0.20
            } else {
                0.45
            };
            if self.next_f32() < weekend_chance {
                return PetRoutineActivity::WeekendLounge;
            }
        }
        match daypart {
            PetDaypart::EarlyMorning => {
                if (self.next_u64() & 1) == 0 {
                    PetRoutineActivity::MorningStretch
                } else {
                    PetRoutineActivity::MorningCoffee
                }
            }
            PetDaypart::MorningWork => {
                if (self.next_u64() & 1) == 0 {
                    PetRoutineActivity::MorningCoffee
                } else {
                    PetRoutineActivity::FocusedPatrol
                }
            }
            PetDaypart::MiddayBreak => {
                if (self.next_u64() & 1) == 0 {
                    PetRoutineActivity::LunchSnack
                } else {
                    PetRoutineActivity::MiddayNap
                }
            }
            PetDaypart::AfternoonTea => PetRoutineActivity::AfternoonTea,
            PetDaypart::EveningWindDown => PetRoutineActivity::SunsetStroll,
            PetDaypart::NightCompanion => PetRoutineActivity::NightLamp,
            PetDaypart::LateNight => PetRoutineActivity::LateNightDoze,
        }
    }

    pub fn set_rng_seed(&mut self, seed: u64) {
        let s = if seed == 0 { 1 } else { seed };
        self.rng_state = s;
        self.physics.set_rng_seed(s ^ 0x517C_C1B7_2722_0A95);
    }

    pub fn next_rand_u64(&mut self) -> u64 {
        self.next_u64()
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        x
    }

    fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u64 << 24) as f32)
    }

    pub fn is_lightning_flashing(&self, now: Instant) -> bool {
        self.lightning_flash_until.is_some_and(|until| now < until)
    }

    pub fn is_thunder_cowering(&self, now: Instant) -> bool {
        self.thunder_cower_until.is_some_and(|until| now < until)
    }

    pub fn is_rainbow_active(&self, now: Instant) -> bool {
        self.rainbow_until.is_some_and(|until| now < until)
    }

    pub fn trigger_rainbow(&mut self, duration: Duration, now: Instant) {
        if !self.quiet_mode && !self.reduced_motion {
            self.rainbow_until = Some(now + duration);
        }
    }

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
                PetDaypart::NightCompanion | PetDaypart::LateNight => {
                    "pet.greeting.weekend_night"
                }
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

    fn schedule_next_weather(&mut self, now: Instant) {
        let secs = 480.0 + self.next_f32() * 420.0;
        self.next_weather_at = Some(now + Duration::from_secs_f32(secs));
    }

    fn schedule_next_lightning(&mut self, now: Instant) {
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

    fn begin_walk_to(&mut self, target: (f32, f32), window_size_px: (f32, f32), rem_scale: f32) {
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

    fn schedule_next_micro(&mut self, mood: PetMood, now: Instant) {
        if mood.is_sleep_state() {
            self.next_micro_at = None;
            return;
        }
        let delay = 20.0 + self.next_f32() * 20.0;
        self.next_micro_at = Some(now + Duration::from_secs_f32(delay));
    }

    fn pick_micro_action(&mut self) -> (PetMicroAction, Duration) {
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
        if !settings.daily_routine_enabled && !self.routine_manual && self.active_routine.is_some() {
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
                PetRoutineActivity::MiddayNap | PetRoutineActivity::LateNightDoze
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
                PetRoutineActivity::FocusedPatrol | PetRoutineActivity::SunsetStroll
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

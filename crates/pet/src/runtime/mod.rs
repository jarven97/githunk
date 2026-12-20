mod events_pointer;
mod interactions;
mod step;
mod weather_scene;

use web_time::{Duration, Instant};

use chrono::Weekday;

use crate::model::{
    PetBondTier, PetDaypart, PetFocusState, PetHabitatMode, PetMood, PetRoutineActivity, PetScene,
    PetSettings, PetTouchZone, PetWeather, PetWeatherMode, PetWorkspaceContext, default_roam_pos,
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
        self.set_speech_bubble(activity.bubble_message(), SPEECH_BUBBLE_DURATION, None, now);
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
}

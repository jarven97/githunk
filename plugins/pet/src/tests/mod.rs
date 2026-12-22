use web_time::{Duration, Instant};

use chrono::NaiveDate;

use crate::painter::Affine2D;
use crate::{
    ACTIVE_TICK_INTERVAL, AMBIENT_FX_TICK_INTERVAL, BubbleHorizontalAlign, CALM_ANIM_TICK_INTERVAL,
    CURSOR_AVOID_RADIUS_PX, CURSOR_LOOK_RADIUS_PX, IDLE_TICK_INTERVAL, PetAccessory,
    PetAchievement, PetActivityDay, PetActivitySummary, PetBondState, PetBondTier, PetBubbleAction,
    PetDailyJournal, PetFacing, PetFocusState, PetFocusStatus, PetGitEvent, PetGrowthCardView,
    PetHabitatMode, PetMicroAction, PetMood, PetMotion, PetPhysicsState, PetPointerReleaseOutcome,
    PetRepoAlertState, PetReviewVerdict, PetRuntimeState, PetSettings, PetSpecies, PetStage,
    PetTouchZone, PetWanderZone, PetWorkspaceContext, Spring1D, bubble_horizontal_align,
    compute_achievement_progress, compute_pet_growth, detect_touch_zone, evaluate_rig,
};

mod daily_routine;
mod focus_weather_and_card;
mod growth_mood_and_rig;
mod interactions_and_floating_window;
mod unfocused_ticks_and_roaming;

fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).expect("valid test date")
}

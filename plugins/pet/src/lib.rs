pub mod card;
pub mod context_menu_host;
pub mod controller;
pub mod growth;
pub mod model;
pub mod overlay;
pub mod painter;
mod pet_window;
mod pet_window_platform;
pub mod physics;
pub mod plugin;
pub mod rig;
pub mod runtime;
pub mod sprites;
pub mod status_bar;
mod web_canvas;

pub use pet_window::{PetFloatingWindowManager, PetWindowOverlay};
pub use plugin::{
    PetHabitatSetting, PetPlugin, PetQuietModeSetting, PetRuntimeService, PetRuntimeServiceKey,
    PetToggleHabitatCommand, PetToggleQuietCommand, PetToggleVisibleCommand,
};

#[cfg(test)]
mod tests;

rust_i18n::i18n!("locales", fallback = "en");

#[inline]
pub fn locale() -> impl std::ops::Deref<Target = str> {
    rust_i18n::locale()
}

#[inline]
pub fn set_locale(locale: &str) {
    rust_i18n::set_locale(locale)
}

#[inline]
pub fn tr(key: &str) -> gpui_kit::SharedString {
    rust_i18n::t!(key).to_string().into()
}

pub use card::{
    PetGrowthCardCallbacks, PetGrowthCardView, PetPreviewStageView, render_pet_growth_card,
    render_pet_growth_card_with_physics, render_pet_preview_card,
};
pub use context_menu_host::PetContextMenuHost;
pub use controller::{PetController, PetControllerEvent, PetPointerMovePlan};
pub use growth::{compute_achievement_progress, compute_pet_growth};
pub use model::{
    PetAccessory, PetAchievement, PetAchievementProgress, PetActivityDay, PetActivityScope,
    PetActivitySummary, PetBondState, PetBondTier, PetDailyJournal, PetDaypart, PetFocusState,
    PetFocusStatus, PetGitEvent, PetGrowthSnapshot, PetHabitatMode, PetMood, PetPreviewPose,
    PetRepoAlertState, PetReviewVerdict, PetRoutineActivity, PetScene, PetSettings, PetSpecies,
    PetStage, PetTouchZone, PetWanderZone, PetWeather, PetWeatherMode, PetWorkspaceContext,
    default_roam_pos,
};
pub use overlay::{
    FLOATING_PET_LOCAL_TOP_BASE_PX, FLOATING_PET_WINDOW_BASE_H_PX, FLOATING_PET_WINDOW_BASE_W_PX,
    PetFloatingContextMenuFn, PetFloatingGeometry, PetFloatingToMainPosFn, PetFloatingWindowView,
    PetRoamFrameSnapshot, PetRoamOverlayView, build_pet_context_menu, capture_roam_frame,
    compute_pet_floating_geometry, format_pet_tooltip,
};
pub use painter::fx::paint_standalone_toy_to;
pub use painter::{PetDrawTarget, PetFill, PetPathSegment, PetRenderParams, paint_pet_scene_to};
pub use physics::{CURSOR_LOOK_RADIUS_PX, PetPhysicsState, Spring1D};
pub use rig::{EvaluatedRig, EyeStyle, MouthStyle, evaluate_rig};
pub use runtime::{
    ACTIVE_TICK_INTERVAL, AMBIENT_FX_TICK_INTERVAL, BubbleHorizontalAlign, CALM_ANIM_TICK_INTERVAL,
    CURSOR_AVOID_RADIUS_PX, DOCK_DRAG_OUT_THRESHOLD_PX, DOCK_SNAP_BOTTOM_PX, IDLE_TICK_INTERVAL,
    PET_COMBO_WINDOW, PetBubbleAction, PetClickOutcome, PetFacing, PetGreetingSlot, PetMicroAction,
    PetMotion, PetPointerReleaseOutcome, PetRuntimeState, PetToy, PetTreat, RAINBOW_DURATION,
    ROAM_PET_BASE_H_PX, ROAM_PET_BASE_W_PX, bubble_horizontal_align, detect_daypart,
    detect_greeting_slot, detect_touch_zone, is_weekend_weekday,
};
pub use sprites::{PetSpriteParams, render_minimal_busy_indicator, render_pet_canvas};
pub use status_bar::{PetStatusBarView, build_status_bar_pet_context_menu};

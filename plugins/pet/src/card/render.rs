use crate::model::{
    PetAccessory, PetAchievement, PetAchievementProgress, PetFocusState, PetFocusStatus,
    PetGrowthSnapshot, PetHabitatMode, PetMood, PetSettings, PetSpecies,
};
use crate::physics::PetPhysicsState;
use crate::runtime::{PetFacing, PetMicroAction, PetMotion};
use crate::sprites::{PetSpriteParams, render_pet_canvas};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Selectable as _, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, FontWeight, SharedString, Window, div, px, relative};

use super::*;

#[allow(clippy::too_many_arguments)]
pub fn render_pet_growth_card(
    settings: &PetSettings,
    growth: &PetGrowthSnapshot,
    motion: PetMotion,
    frame_tick: u32,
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
        None,
        0.0,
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
    treat_progress: Option<f32>,
    trick_progress: f32,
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
    let species_name = settings.species.label();
    let nickname = settings.display_nickname(species_name.as_ref()).to_string();
    let mood_name = growth.mood.label();

    let footer_text = format!(
        "{} {}d · {} {}",
        rust_i18n::t!("pet.streak_label"),
        growth.current_streak,
        rust_i18n::t!("pet.today_commits_label"),
        growth.today_commits,
    );

    let habitat_label = match settings.habitat {
        PetHabitatMode::Docked => crate::tr("pet.action.undock"),
        PetHabitatMode::FreeRoam => crate::tr("pet.action.dock"),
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
        treat_progress,
        trick_progress,
        ..PetSpriteParams::default()
    });

    let mood_tag = match growth.mood {
        PetMood::OnFire => Tag::primary().small().child(mood_name),
        PetMood::Chill => Tag::secondary().small().child(mood_name),
        PetMood::Sleepy | PetMood::Hibernate => Tag::secondary().outline().small().child(mood_name),
    };

    let on_pet_click = callbacks.on_pet_click;
    let on_feed_treat = callbacks.on_feed_treat;
    let on_do_trick = callbacks.on_do_trick;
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
                                    .child(nickname),
                            )
                            .child(mood_tag),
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
                        Button::new("activity-pet-feed-btn")
                            .debug_selector(|| "activity-pet-feed-btn".into())
                            .label(crate::tr("pet.action.feed_treat"))
                            .small()
                            .ghost()
                            .on_click(move |_, window, cx| {
                                on_feed_treat(window, cx);
                            }),
                    )
                    .child(
                        Button::new("activity-pet-trick-btn")
                            .debug_selector(|| "activity-pet-trick-btn".into())
                            .label(crate::tr("pet.action.do_trick"))
                            .small()
                            .ghost()
                            .on_click(move |_, window, cx| {
                                on_do_trick(window, cx);
                            }),
                    )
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
                            .label(crate::tr("pet.action.open_settings"))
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

pub(super) fn achievement_reward_label(achievement: PetAchievement) -> Option<String> {
    match achievement {
        PetAchievement::FirstCommit | PetAchievement::ReviewMentor => None,
        PetAchievement::EarlyBird => Some(PetAccessory::CoffeeCup.label().to_string()),
        PetAchievement::NightOwl => Some(PetAccessory::StarHat.label().to_string()),
        PetAchievement::Streak7 => Some(PetAccessory::Scarf.label().to_string()),
        PetAchievement::Streak30 => Some(format!(
            "{} + {}",
            PetAccessory::Cape.label(),
            PetSpecies::Fox.label(),
        )),
        PetAchievement::MultiRepo => Some(format!(
            "{} + {}",
            PetAccessory::Goggles.label(),
            PetSpecies::Dino.label(),
        )),
        PetAchievement::CodeCleaner => Some(PetAccessory::Halo.label().to_string()),
        PetAchievement::LegendRank => Some(format!(
            "{} + {}",
            PetAccessory::Crown.label(),
            PetSpecies::Shiba.label(),
        )),
        PetAchievement::FocusCompanion => Some(PetAccessory::Glasses.label().to_string()),
        PetAchievement::BondSynced => Some(PetAccessory::Bowtie.label().to_string()),
        PetAchievement::ConflictSolver => Some(PetAccessory::HardHat.label().to_string()),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_pet_growth_card_v3(
    settings: &PetSettings,
    growth: &PetGrowthSnapshot,
    focus: &PetFocusState,
    today_str: &str,
    achievements: &[PetAchievementProgress],
    atlas_open: bool,
    show_rainbow: bool,
    motion: PetMotion,
    micro_action: PetMicroAction,
    physics: &PetPhysicsState,
    elapsed_secs: f32,
    frame_tick: u32,
    treat_progress: Option<f32>,
    trick_progress: f32,
    callbacks: PetGrowthCardCallbacks,
    on_focus_action: PetCardActionFn,
    on_toggle_atlas: PetCardActionFn,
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
    let species_name = settings.species.label();
    let nickname = settings.display_nickname(species_name.as_ref()).to_string();
    let mood_name = growth.mood.label();

    let bond_tier = settings.bond.tier();
    let bond_tier_name = bond_tier.label();
    let bond_ratio = bond_tier.progress_ratio(settings.bond.total_points);
    let bond_summary = if let Some(next_pts) = bond_tier.next_tier_points() {
        format!(
            "{bond_tier_name} · {} / {}",
            settings.bond.total_points, next_pts
        )
    } else {
        format!("{bond_tier_name} · {}", settings.bond.total_points)
    };

    let (j_commits, j_reviewed, j_focus) = if settings.journal.date == today_str {
        (
            settings.journal.commits,
            settings.journal.files_reviewed,
            settings.journal.focus_minutes,
        )
    } else {
        (0, 0, 0)
    };
    let journal_line = format!(
        "{}: {} · {}: {} · {}: {}m",
        rust_i18n::t!("pet.journal.commits"),
        j_commits,
        rust_i18n::t!("pet.journal.reviewed"),
        j_reviewed,
        rust_i18n::t!("pet.journal.focus_mins"),
        j_focus,
    );

    let footer_text = format!(
        "{} {}d · {} {}",
        rust_i18n::t!("pet.streak_label"),
        growth.current_streak,
        rust_i18n::t!("pet.today_commits_label"),
        growth.today_commits,
    );

    let habitat_label = match settings.habitat {
        PetHabitatMode::Docked => crate::tr("pet.action.undock"),
        PetHabitatMode::FreeRoam => crate::tr("pet.action.dock"),
    };

    let focus_label: SharedString = match focus.status {
        PetFocusStatus::Idle => crate::tr("pet.action.focus_25"),
        PetFocusStatus::Running => format!(
            "{} {} · {}",
            rust_i18n::t!("pet.focus.running_prefix"),
            focus.formatted_remaining(),
            rust_i18n::t!("pet.action.focus_stop"),
        )
        .into(),
        PetFocusStatus::Paused => format!(
            "{} {} · {}",
            rust_i18n::t!("pet.focus.paused_prefix"),
            focus.formatted_remaining(),
            rust_i18n::t!("pet.action.focus_stop"),
        )
        .into(),
        PetFocusStatus::Completed => crate::tr("pet.focus.break_btn"),
    };

    let sprite = render_pet_canvas(PetSpriteParams {
        species: settings.species,
        stage: growth.stage,
        mood: growth.mood,
        motion,
        micro_action,
        facing: PetFacing::Right,
        accessory: settings.accessory,
        show_rainbow,
        is_dark_theme: is_dark,
        physics: physics.clone(),
        elapsed_secs,
        frame_tick,
        treat_progress,
        trick_progress,
        ..PetSpriteParams::default()
    });

    let mood_tag = match growth.mood {
        PetMood::OnFire => Tag::primary().small().child(mood_name),
        PetMood::Chill => Tag::secondary().small().child(mood_name),
        PetMood::Sleepy | PetMood::Hibernate => Tag::secondary().outline().small().child(mood_name),
    };

    let on_pet_click = callbacks.on_pet_click;
    let on_feed_treat = callbacks.on_feed_treat;
    let on_do_trick = callbacks.on_do_trick;
    let on_toggle_habitat = callbacks.on_toggle_habitat;
    let on_open_settings = callbacks.on_open_settings;

    let focus_btn = match focus.status {
        PetFocusStatus::Idle => Button::new("activity-pet-focus-btn")
            .debug_selector(|| "activity-pet-focus-btn".into())
            .label(focus_label)
            .small()
            .ghost(),
        PetFocusStatus::Running | PetFocusStatus::Paused => Button::new("activity-pet-focus-btn")
            .debug_selector(|| "activity-pet-focus-btn".into())
            .label(focus_label)
            .small()
            .secondary(),
        PetFocusStatus::Completed => Button::new("activity-pet-focus-btn")
            .debug_selector(|| "activity-pet-focus-btn".into())
            .label(focus_label)
            .small()
            .primary(),
    }
    .on_click(move |_, window, cx| {
        on_focus_action(window, cx);
    });

    let unlocked_count = achievements.iter().filter(|a| a.unlocked).count();
    let total_count = achievements.len();

    Some(
        v_flex()
            .id("activity-pet-growth-card")
            .debug_selector(|| "activity-pet-growth-card".into())
            .w_full()
            .px_4()
            .py_3()
            .gap_3()
            .rounded_lg()
            .border_1()
            .border_color(colors.border)
            .bg(colors.background)
            .child(
                h_flex()
                    .w_full()
                    .gap_4()
                    .items_center()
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
                                    .flex_wrap()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(colors.foreground)
                                            .child(nickname),
                                    )
                                    .child(mood_tag)
                                    .child(Tag::secondary().small().child(bond_tier_name)),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .max_w(px(260.0))
                                            .h(px(4.0))
                                            .rounded_full()
                                            .bg(colors.secondary)
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(relative(bond_ratio.clamp(0.0, 1.0)))
                                                    .rounded_full()
                                                    .bg(colors.primary.opacity(0.72)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(colors.muted_foreground)
                                            .child(bond_summary),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .child(footer_text),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .child(journal_line),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Button::new("activity-pet-feed-btn")
                                    .debug_selector(|| "activity-pet-feed-btn".into())
                                    .label(crate::tr("pet.action.feed_treat"))
                                    .small()
                                    .ghost()
                                    .on_click(move |_, window, cx| {
                                        on_feed_treat(window, cx);
                                    }),
                            )
                            .child(
                                Button::new("activity-pet-trick-btn")
                                    .debug_selector(|| "activity-pet-trick-btn".into())
                                    .label(crate::tr("pet.action.do_trick"))
                                    .small()
                                    .ghost()
                                    .on_click(move |_, window, cx| {
                                        on_do_trick(window, cx);
                                    }),
                            )
                            .child(focus_btn)
                            .child(
                                Button::new("activity-pet-atlas-btn")
                                    .debug_selector(|| "activity-pet-atlas-btn".into())
                                    .label(crate::tr("pet.action.open_atlas"))
                                    .small()
                                    .when(atlas_open, |b| b.secondary())
                                    .when(!atlas_open, |b| b.ghost())
                                    .selected(atlas_open)
                                    .toggled(atlas_open)
                                    .on_click(move |_, window, cx| {
                                        on_toggle_atlas(window, cx);
                                    }),
                            )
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
                                    .label(crate::tr("pet.action.open_settings"))
                                    .small()
                                    .ghost()
                                    .on_click(move |_, window, cx| {
                                        on_open_settings(window, cx);
                                    }),
                            ),
                    ),
            )
            .when(atlas_open, |this| {
                this.child(
                    v_flex()
                        .id("activity-pet-atlas-panel")
                        .debug_selector(|| "activity-pet-atlas-panel".into())
                        .w_full()
                        .pt_3()
                        .gap_2()
                        .border_t_1()
                        .border_color(colors.border)
                        .child(
                            h_flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(colors.foreground)
                                        .child(crate::tr("pet.atlas.title")),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(format!("{unlocked_count} / {total_count}")),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_wrap()
                                .gap_2()
                                .children(achievements.iter().map(|item| {
                                    let ratio = (item.current as f32 / item.target.max(1) as f32)
                                        .clamp(0.0, 1.0);
                                    let status_tag = if item.unlocked {
                                        Tag::primary()
                                            .small()
                                            .child(crate::tr("pet.atlas.unlocked"))
                                    } else {
                                        Tag::secondary()
                                            .outline()
                                            .small()
                                            .child(crate::tr("pet.atlas.locked"))
                                    };
                                    let reward = achievement_reward_label(item.achievement);
                                    v_flex()
                                        .w(px((196.0 * rem_scale).round()))
                                        .px_2p5()
                                        .py_2()
                                        .gap_1()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(if item.unlocked {
                                            colors.primary.opacity(0.45)
                                        } else {
                                            colors.border
                                        })
                                        .bg(if item.unlocked {
                                            colors.secondary.opacity(0.45)
                                        } else {
                                            colors.secondary.opacity(0.2)
                                        })
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .justify_between()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_xs()
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(colors.foreground)
                                                        .child(item.achievement.label()),
                                                )
                                                .child(status_tag),
                                        )
                                        .child(
                                            div()
                                                .w_full()
                                                .h(px(4.0))
                                                .rounded_full()
                                                .bg(colors.secondary)
                                                .overflow_hidden()
                                                .child(
                                                    div()
                                                        .h_full()
                                                        .w(relative(ratio))
                                                        .rounded_full()
                                                        .bg(if item.unlocked {
                                                            colors.primary
                                                        } else {
                                                            colors.muted_foreground.opacity(0.55)
                                                        }),
                                                ),
                                        )
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .justify_between()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(colors.muted_foreground)
                                                        .child(format!(
                                                            "{} / {}",
                                                            item.current, item.target
                                                        )),
                                                )
                                                .when_some(reward, |row, reward_text| {
                                                    row.child(
                                                        div()
                                                            .truncate()
                                                            .text_xs()
                                                            .text_color(colors.muted_foreground)
                                                            .child(reward_text),
                                                    )
                                                }),
                                        )
                                })),
                        ),
                )
            })
            .into_any_element(),
    )
}

/// Fallback static preview helper (primarily when `species == None` or in tests).
pub fn render_pet_preview_card(
    settings: &PetSettings,
    growth: &PetGrowthSnapshot,
    frame_tick: u32,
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
                    .child(PetSpecies::None.label()),
            )
            .into_any_element();
    }

    let species_name = settings.species.label();
    let nickname = settings.display_nickname(species_name.as_ref()).to_string();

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
            v_flex().items_end().gap_0p5().child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.foreground)
                    .child(nickname),
            ),
        )
        .into_any_element()
}

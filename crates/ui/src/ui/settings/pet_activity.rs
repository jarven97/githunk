use super::*;

use crate::settings::{
    ActivityBranchScopePreference, ActivityDateBasisPreference, ActivityWeekStartPreference,
    PetActivityScope, PetHabitatMode, PetSettings, PetSpecies, PetWanderZone,
};
use githunk_activity::format_bytes_human;
use githunk_pet::{PetFacing, PetGrowthSnapshot, PetMotion, PetSpriteParams};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::setting::{SettingGroup, SettingItem, SettingPage};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Selectable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Entity, div, px};

pub(super) fn build_pet_and_activity_pages(
    props: &mut SettingsProps<'_>,
    callbacks: &mut SettingsCallbacks,
    pet_settings: PetSettings,
    pet_growth: PetGrowthSnapshot,
    pet_nickname_input: Option<Entity<InputState>>,
    pet_preview_stage: Option<Entity<githunk_pet::PetPreviewStageView>>,
) -> (SettingPage, SettingPage) {
    // ── Page 2: Desktop Pet ──
    let pet_visible = pet_settings.species.is_visible();
    let pet_companion_group = {
        let pet_settings = pet_settings.clone();
        let pet_growth = pet_growth.clone();
        let pet_nickname_input = pet_nickname_input.clone();
        let pet_preview_stage = pet_preview_stage.clone();
        let on_set_species = callbacks.on_set_pet_species.clone();
        SettingGroup::new()
            .title(crate::t!("settings.pet.group_companion").to_string())
            .description(crate::t!("settings.pet.description").to_string())
            .item(
                SettingItem::render(move |_, _window, cx| {
                    let colors = &cx.theme().colors;
                    let species_button = |species: PetSpecies| {
                        let selected = pet_settings.species == species;
                        let cb = on_set_species.clone();
                        let id = format!("settings-pet-species-{species:?}").to_lowercase();
                        let label = species.label().to_string();
                        Button::new(id)
                            .when(selected, |button| button.secondary())
                            .when(!selected, |button| button.ghost())
                            .selected(selected)
                            .toggled(selected)
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .when(species != PetSpecies::None, |row| {
                                        row.child(
                                            div().w(px(20.0)).h(px(20.0)).flex_shrink_0().child(
                                                githunk_pet::render_pet_canvas(PetSpriteParams {
                                                    species,
                                                    stage: pet_growth.stage,
                                                    mood: pet_growth.mood,
                                                    motion: PetMotion::Idle,
                                                    facing: PetFacing::Right,
                                                    accessory: None,
                                                    frame_tick: 0,
                                                    opacity: 1.0,
                                                    ..PetSpriteParams::default()
                                                }),
                                            ),
                                        )
                                    })
                                    .child(label),
                            )
                            .on_click(move |_, _, cx| cb(species, cx))
                    };

                    v_flex()
                        .id("settings-desktop-pet")
                        .w_full()
                        .gap_3()
                        .child(
                            h_flex()
                                .id("settings-pet-species-options")
                                .flex_wrap()
                                .gap_2()
                                .children([
                                    species_button(PetSpecies::Cat),
                                    species_button(PetSpecies::Dog),
                                    species_button(PetSpecies::Fox),
                                    species_button(PetSpecies::Shiba),
                                    species_button(PetSpecies::Dino),
                                    species_button(PetSpecies::None),
                                ]),
                        )
                        .when_some(pet_preview_stage.clone(), |col, preview| col.child(preview))
                        .when(pet_visible, |col| {
                            col.when_some(pet_nickname_input.clone(), |col, input_state| {
                                col.child(setting_row(
                                    "settings-pet-nickname-row",
                                    crate::t!("settings.pet.nickname").to_string(),
                                    None,
                                    Input::new(&input_state)
                                        .id("settings-pet-nickname-input")
                                        .aria_label(crate::t!("settings.pet.nickname").to_string())
                                        .w(px(240.0)),
                                    colors,
                                ))
                            })
                        })
                })
                .keywords([
                    crate::t!("settings.pet.title").to_string(),
                    "pet".to_owned(),
                    "companion".to_owned(),
                    "cat".to_owned(),
                    "dog".to_owned(),
                    "fox".to_owned(),
                    "shiba".to_owned(),
                    "dino".to_owned(),
                    "宠物".to_owned(),
                    "桌面宠物".to_owned(),
                    "小猫".to_owned(),
                    "小狗".to_owned(),
                    "小狐狸".to_owned(),
                    "柴犬".to_owned(),
                    "小恐龙".to_owned(),
                ]),
            )
    };

    let pet_behavior_group = pet_visible.then(|| {
        let pet_settings = pet_settings.clone();
        let on_set_habitat = callbacks.on_set_pet_habitat.clone();
        let on_set_allow_wander = callbacks.on_set_pet_allow_wander.clone();
        let on_set_wander_zone = callbacks.on_set_pet_wander_zone.clone();
        SettingGroup::new()
            .title(crate::t!("settings.pet.group_behavior").to_string())
            .item(
                SettingItem::render(move |_, _, cx| {
                    let colors = &cx.theme().colors;
                    let habitat_button = |id: &'static str, label: String, mode: PetHabitatMode| {
                        let selected = pet_settings.habitat == mode;
                        let cb = on_set_habitat.clone();
                        Button::new(id)
                            .small()
                            .label(label)
                            .when(selected, |button| button.secondary())
                            .when(!selected, |button| button.ghost())
                            .selected(selected)
                            .toggled(selected)
                            .on_click(move |_, _, cx| cb(mode, cx))
                    };
                    let zone_button = |id: &'static str, label: String, zone: PetWanderZone| {
                        let selected = pet_settings.wander_zone == zone;
                        let cb = on_set_wander_zone.clone();
                        Button::new(id)
                            .small()
                            .label(label)
                            .when(selected, |button| button.secondary())
                            .when(!selected, |button| button.ghost())
                            .selected(selected)
                            .toggled(selected)
                            .on_click(move |_, _, cx| cb(zone, cx))
                    };
                    let on_set_allow_wander = on_set_allow_wander.clone();

                    v_flex()
                        .id("settings-pet-behavior")
                        .w_full()
                        .gap_3()
                        .child(setting_row(
                            "settings-pet-habitat-row",
                            crate::t!("settings.pet.habitat").to_string(),
                            None,
                            h_flex().gap_1p5().children([
                                habitat_button(
                                    "settings-pet-habitat-docked",
                                    crate::t!("settings.pet.habitat_docked").to_string(),
                                    PetHabitatMode::Docked,
                                ),
                                habitat_button(
                                    "settings-pet-habitat-roam",
                                    crate::t!("settings.pet.habitat_roam").to_string(),
                                    PetHabitatMode::FreeRoam,
                                ),
                            ]),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-pet-allow-wander-row",
                            crate::t!("settings.pet.allow_wander").to_string(),
                            Some(crate::t!("settings.pet.allow_wander_desc").to_string()),
                            Switch::new("settings-pet-allow-wander")
                                .checked(pet_settings.allow_wander)
                                .on_click(move |next, _, cx| on_set_allow_wander(*next, cx)),
                            colors,
                        ))
                        .when(pet_settings.allow_wander, |col| {
                            col.child(setting_row(
                                "settings-pet-wander-zone-row",
                                crate::t!("settings.pet.wander_zone").to_string(),
                                None,
                                h_flex().gap_1p5().children([
                                    zone_button(
                                        "settings-pet-zone-edges",
                                        crate::t!("settings.pet.wander_zone_edges").to_string(),
                                        PetWanderZone::EdgesPreferred,
                                    ),
                                    zone_button(
                                        "settings-pet-zone-full",
                                        crate::t!("settings.pet.wander_zone_full").to_string(),
                                        PetWanderZone::FullWindow,
                                    ),
                                ]),
                                colors,
                            ))
                        })
                })
                .keywords([
                    crate::t!("settings.pet.habitat").to_string(),
                    crate::t!("settings.pet.allow_wander").to_string(),
                    "roam".to_owned(),
                    "wander".to_owned(),
                    "docked".to_owned(),
                    "漫游".to_owned(),
                    "栖息".to_owned(),
                ]),
            )
    });

    let pet_interactions_group = pet_visible.then(|| {
        let pet_settings = pet_settings.clone();
        let on_set_activity_scope = callbacks.on_set_pet_activity_scope.clone();
        let on_set_weekend_freeze = callbacks.on_set_pet_weekend_freeze.clone();
        let on_set_typing_accompaniment = callbacks.on_set_pet_typing_accompaniment.clone();
        let on_set_workspace_awareness = callbacks.on_set_pet_workspace_awareness.clone();
        let on_set_daily_routine = callbacks.on_set_pet_daily_routine.clone();
        let on_set_quiet_mode = callbacks.on_set_pet_quiet_mode.clone();
        SettingGroup::new()
            .title(crate::t!("settings.pet.group_interactions").to_string())
            .pb_12()
            .item(
                SettingItem::render(move |_, _, cx| {
                    let colors = &cx.theme().colors;
                    let scope_button =
                        |id: &'static str, label: String, scope: PetActivityScope| {
                            let selected = pet_settings.activity_scope == scope;
                            let cb = on_set_activity_scope.clone();
                            Button::new(id)
                                .small()
                                .label(label)
                                .when(selected, |button| button.secondary())
                                .when(!selected, |button| button.ghost())
                                .selected(selected)
                                .toggled(selected)
                                .on_click(move |_, _, cx| cb(scope, cx))
                        };
                    let on_set_weekend_freeze = on_set_weekend_freeze.clone();
                    let on_set_typing_accompaniment = on_set_typing_accompaniment.clone();
                    let on_set_workspace_awareness = on_set_workspace_awareness.clone();
                    let on_set_daily_routine = on_set_daily_routine.clone();
                    let on_set_quiet_mode = on_set_quiet_mode.clone();

                    v_flex()
                        .id("settings-pet-interactions")
                        .w_full()
                        .gap_3()
                        .child(setting_row(
                            "settings-pet-activity-scope-row",
                            crate::t!("settings.pet.activity_scope").to_string(),
                            None,
                            h_flex().gap_1p5().children([
                                scope_button(
                                    "settings-pet-scope-all",
                                    crate::t!("settings.pet.activity_scope_all").to_string(),
                                    PetActivityScope::AllRepositories,
                                ),
                                scope_button(
                                    "settings-pet-scope-current",
                                    crate::t!("settings.pet.activity_scope_current").to_string(),
                                    PetActivityScope::CurrentRepository,
                                ),
                            ]),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-pet-weekend-freeze-row",
                            crate::t!("settings.pet.weekend_freeze").to_string(),
                            Some(crate::t!("settings.pet.weekend_freeze_desc").to_string()),
                            Switch::new("settings-pet-weekend-freeze")
                                .checked(pet_settings.weekend_streak_freeze)
                                .on_click(move |next, _, cx| on_set_weekend_freeze(*next, cx)),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-pet-typing-accompaniment-row",
                            crate::t!("settings.pet.typing_accompaniment").to_string(),
                            None,
                            Switch::new("settings-pet-typing-accompaniment")
                                .checked(pet_settings.typing_accompaniment)
                                .on_click(move |next, _, cx| {
                                    on_set_typing_accompaniment(*next, cx)
                                }),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-pet-workspace-awareness-row",
                            crate::t!("settings.pet.workspace_awareness").to_string(),
                            None,
                            Switch::new("settings-pet-workspace-awareness")
                                .checked(pet_settings.workspace_awareness)
                                .on_click(move |next, _, cx| on_set_workspace_awareness(*next, cx)),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-pet-daily-routine-row",
                            crate::t!("settings.pet.daily_routine").to_string(),
                            None,
                            Switch::new("settings-pet-daily-routine")
                                .checked(pet_settings.daily_routine_enabled)
                                .on_click(move |next, _, cx| on_set_daily_routine(*next, cx)),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-pet-quiet-mode-row",
                            crate::t!("settings.pet.quiet_mode").to_string(),
                            Some(crate::t!("settings.pet.quiet_mode_desc").to_string()),
                            Switch::new("settings-pet-quiet-mode")
                                .checked(pet_settings.quiet_mode)
                                .on_click(move |next, _, cx| on_set_quiet_mode(*next, cx)),
                            colors,
                        ))
                })
                .keywords([
                    crate::t!("settings.pet.daily_routine").to_string(),
                    crate::t!("settings.pet.quiet_mode").to_string(),
                    "routine".to_owned(),
                    "streak".to_owned(),
                    "quiet".to_owned(),
                    "silent".to_owned(),
                    "作息".to_owned(),
                    "安静".to_owned(),
                ]),
            )
    });

    let mut pet_page = SettingPage::new(crate::t!("settings.pet.title").to_string())
        .icon(Icon::new(AssetIconName::House))
        .default_open(true)
        .resettable(false)
        .group(pet_companion_group);
    if let Some(group) = pet_behavior_group {
        pet_page = pet_page.group(group);
    }
    if let Some(group) = pet_interactions_group {
        pet_page = pet_page.group(group);
    }
    pet_page = super::plugin_sections::append_plugin_groups(
        pet_page,
        githunk_plugin_api::SettingsPlacement::Pet,
        props,
        callbacks,
    );

    // ── Page 3: Activity ──
    let act = props.activity_settings.clone();
    let activity_defaults_group = {
        let on_scope = callbacks.on_set_activity_branch_scope.clone();
        let on_merges = callbacks.on_set_activity_include_merges.clone();
        let on_mailmap = callbacks.on_set_activity_use_mailmap.clone();
        let on_week = callbacks.on_set_activity_week_start.clone();
        let on_basis = callbacks.on_set_activity_date_basis.clone();
        let on_threshold = callbacks.on_set_activity_threshold.clone();
        SettingGroup::new()
            .title(crate::t!("settings.activity.defaults_title").to_string())
            .item(
                SettingItem::render(move |_, _, cx| {
                    let colors = &cx.theme().colors;
                    let scope_button =
                        |id: &'static str, label: String, pref: ActivityBranchScopePreference| {
                            let selected = act.branch_scope == pref;
                            let cb = on_scope.clone();
                            Button::new(id)
                                .small()
                                .label(label)
                                .when(selected, |b| b.secondary())
                                .when(!selected, |b| b.ghost())
                                .selected(selected)
                                .toggled(selected)
                                .on_click(move |_, _, cx| cb(pref, cx))
                        };
                    let week_button =
                        |id: &'static str, label: String, pref: ActivityWeekStartPreference| {
                            let selected = act.week_start == pref;
                            let cb = on_week.clone();
                            Button::new(id)
                                .small()
                                .label(label)
                                .when(selected, |b| b.secondary())
                                .when(!selected, |b| b.ghost())
                                .selected(selected)
                                .toggled(selected)
                                .on_click(move |_, _, cx| cb(pref, cx))
                        };
                    let basis_button =
                        |id: &'static str, label: String, pref: ActivityDateBasisPreference| {
                            let selected = act.date_basis == pref;
                            let cb = on_basis.clone();
                            Button::new(id)
                                .small()
                                .label(label)
                                .when(selected, |b| b.secondary())
                                .when(!selected, |b| b.ghost())
                                .selected(selected)
                                .toggled(selected)
                                .on_click(move |_, _, cx| cb(pref, cx))
                        };
                    let threshold_button = |id: &'static str, value: u64| {
                        let selected = act.large_commit_threshold == value;
                        let cb = on_threshold.clone();
                        Button::new(id)
                            .small()
                            .label(
                                crate::t!("settings.activity.threshold_lines", count = value)
                                    .to_string(),
                            )
                            .when(selected, |b| b.secondary())
                            .when(!selected, |b| b.ghost())
                            .selected(selected)
                            .toggled(selected)
                            .on_click(move |_, _, cx| cb(value, cx))
                    };
                    let on_merges = on_merges.clone();
                    let on_mailmap = on_mailmap.clone();

                    v_flex()
                        .id("settings-activity-panel")
                        .w_full()
                        .gap_3()
                        .child(setting_row(
                            "settings-activity-scope-row",
                            crate::t!("activity.branch_scope").to_string(),
                            None,
                            h_flex().flex_wrap().gap_1p5().children([
                                scope_button(
                                    "settings-activity-scope-local",
                                    crate::t!("activity.scope_local_and_head").to_string(),
                                    ActivityBranchScopePreference::LocalBranchesAndHead,
                                ),
                                scope_button(
                                    "settings-activity-scope-head",
                                    crate::t!("activity.scope_head_only").to_string(),
                                    ActivityBranchScopePreference::HeadOnly,
                                ),
                                scope_button(
                                    "settings-activity-scope-all",
                                    crate::t!("activity.scope_all_refs").to_string(),
                                    ActivityBranchScopePreference::AllRefs,
                                ),
                            ]),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-activity-merges-row",
                            crate::t!("activity.include_merges").to_string(),
                            None,
                            Switch::new("settings-activity-merges")
                                .checked(act.include_merges)
                                .on_click(move |next, _, cx| on_merges(*next, cx)),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-activity-mailmap-row",
                            crate::t!("activity.use_mailmap").to_string(),
                            None,
                            Switch::new("settings-activity-mailmap")
                                .checked(act.use_mailmap)
                                .on_click(move |next, _, cx| on_mailmap(*next, cx)),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-activity-week-row",
                            crate::t!("activity.week_start").to_string(),
                            None,
                            h_flex().gap_1p5().children([
                                week_button(
                                    "settings-activity-week-sun",
                                    crate::t!("activity.week_sunday").to_string(),
                                    ActivityWeekStartPreference::Sunday,
                                ),
                                week_button(
                                    "settings-activity-week-mon",
                                    crate::t!("activity.week_monday").to_string(),
                                    ActivityWeekStartPreference::Monday,
                                ),
                            ]),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-activity-basis-row",
                            crate::t!("activity.date_basis").to_string(),
                            None,
                            h_flex().gap_1p5().children([
                                basis_button(
                                    "settings-activity-basis-author",
                                    crate::t!("activity.date_author").to_string(),
                                    ActivityDateBasisPreference::AuthorDate,
                                ),
                                basis_button(
                                    "settings-activity-basis-committer",
                                    crate::t!("activity.date_committer").to_string(),
                                    ActivityDateBasisPreference::CommitterDate,
                                ),
                            ]),
                            colors,
                        ))
                        .child(setting_row(
                            "settings-activity-threshold-row",
                            crate::t!("settings.activity.large_commit_threshold").to_string(),
                            None,
                            h_flex().gap_1p5().children([
                                threshold_button("settings-threshold-300", 300),
                                threshold_button("settings-threshold-500", 500),
                                threshold_button("settings-threshold-1000", 1000),
                            ]),
                            colors,
                        ))
                })
                .keywords([
                    crate::t!("settings.activity.defaults_title").to_string(),
                    "activity".to_owned(),
                    "merges".to_owned(),
                    "mailmap".to_owned(),
                    "week".to_owned(),
                    "threshold".to_owned(),
                    "活跃度".to_owned(),
                    "合并".to_owned(),
                    "大提交".to_owned(),
                ]),
            )
    };

    let activity_aliases_group = props
        .author_alias_groups
        .take()
        .zip(callbacks.author_aliases.take())
        .map(|(groups, cbs)| {
            let on_add = cbs.on_add_group;
            let on_remove = cbs.on_remove_group;
            SettingGroup::new()
                .title(crate::t!("settings.activity.aliases_title").to_string())
                .description(crate::t!("settings.activity.aliases_description").to_string())
                .item(
                    SettingItem::render(move |_, _, cx| {
                        let colors = cx.theme().colors;
                        let has_groups = !groups.is_empty();
                        v_flex()
                            .id("settings-activity-aliases")
                            .gap_3()
                            .when(has_groups, |col| {
                                col.child(v_flex().gap_3().children(groups.iter().map(|row| {
                                    author_alias_group_row(row, colors, on_remove.clone())
                                })))
                            })
                            .when(!has_groups, |col| {
                                col.child(
                                    div().text_sm().text_color(colors.muted_foreground).child(
                                        crate::t!("settings.activity.aliases_empty").to_string(),
                                    ),
                                )
                            })
                            .child(
                                h_flex().child(
                                    Button::new("settings-alias-add")
                                        .label(crate::t!("settings.activity.alias_add").to_string())
                                        .on_click({
                                            let on_add = on_add.clone();
                                            move |_, window, cx| on_add(window, cx)
                                        }),
                                ),
                            )
                    })
                    .keywords([
                        crate::t!("settings.activity.aliases_title").to_string(),
                        "alias".to_owned(),
                        "author".to_owned(),
                        "email".to_owned(),
                        "作者".to_owned(),
                        "别名".to_owned(),
                        "邮箱".to_owned(),
                    ]),
                )
        });

    let activity_cache_group = props
        .activity_cache
        .take()
        .zip(callbacks.on_clear_activity_cache.take())
        .map(|(cache, on_clear_cache)| {
            SettingGroup::new()
                .title(crate::t!("settings.activity.cache_title").to_string())
                .pb_12()
                .item(
                    SettingItem::render(move |_, _, cx| {
                        let colors = cx.theme().colors;
                        h_flex()
                            .id("settings-activity-cache")
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div().text_xs().text_color(colors.muted_foreground).child(
                                    crate::t!(
                                        "settings.activity.cache_summary",
                                        repos = cache.files,
                                        commits = cache.commits,
                                        size = format_bytes_human(cache.total_bytes)
                                    )
                                    .to_string(),
                                ),
                            )
                            .child(
                                Button::new("settings-activity-clear-cache")
                                    .small()
                                    .label(crate::t!("settings.activity.cache_clear").to_string())
                                    .disabled(cache.files == 0)
                                    .on_click({
                                        let on_clear_cache = on_clear_cache.clone();
                                        move |_, _, cx| on_clear_cache(cx)
                                    }),
                            )
                    })
                    .keywords([
                        crate::t!("settings.activity.cache_title").to_string(),
                        "cache".to_owned(),
                        "clear".to_owned(),
                        "缓存".to_owned(),
                        "清理".to_owned(),
                    ]),
                )
        });

    let mut activity_page = SettingPage::new(crate::t!("settings.activity.title").to_string())
        .icon(Icon::new(AssetIconName::Activity))
        .default_open(true)
        .resettable(false)
        .group(activity_defaults_group);
    if let Some(group) = activity_aliases_group {
        activity_page = activity_page.group(group);
    }
    if let Some(group) = activity_cache_group {
        activity_page = activity_page.group(group);
    }
    activity_page = super::plugin_sections::append_plugin_groups(
        activity_page,
        githunk_plugin_api::SettingsPlacement::Activity,
        props,
        callbacks,
    );

    (pet_page, activity_page)
}

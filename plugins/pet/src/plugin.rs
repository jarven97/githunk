//! Microkernel [`WorkbenchPlugin`] implementation for the standalone Desktop
//! Pet plugin.

use std::cell::RefCell;
use std::rc::Rc;

use chrono::{Local, NaiveDate};
use githunk_plugin_api::{
    ActivationPolicy, ActivePluginRegistrar, ActivitySummarySnapshot, CommandMarker, CommandSpec,
    GitOperationKind, LocalizedText, PluginContext, PluginError, PluginManifest,
    PluginReadContext, PluginRegistrar,
    PluginSettingsStore, ServiceKey, SettingFieldKind, SettingFieldSpec, SettingKey, SettingOption,
    SettingsPlacement, SettingsSectionSpec, ShellNavigatorKey, ViewContribution, ViewSlot,
    WorkbenchEvent, WorkbenchPlugin, WorkspaceAlertState,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Selectable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, Subscription, div, px};

use crate::{
    PetActivityDay, PetActivityScope, PetActivitySummary, PetController, PetControllerEvent,
    PetFacing, PetGitEvent, PetGrowthCardView, PetGrowthSnapshot, PetHabitatMode, PetMotion,
    PetPreviewStageView, PetRepoAlertState, PetRoamOverlayView, PetSettings, PetSpecies,
    PetSpriteParams, PetStatusBarView, PetWanderZone, PetWorkspaceContext, compute_pet_growth,
    render_pet_canvas,
};

pub struct PetToggleVisibleCommand;
impl CommandMarker for PetToggleVisibleCommand {
    const ID: &'static str = "pet.toggle_visible";
}

pub struct PetToggleQuietCommand;
impl CommandMarker for PetToggleQuietCommand {
    const ID: &'static str = "pet.toggle_quiet";
}

pub struct PetToggleHabitatCommand;
impl CommandMarker for PetToggleHabitatCommand {
    const ID: &'static str = "pet.toggle_habitat";
}

pub struct PetWakeCommand;
impl CommandMarker for PetWakeCommand {
    const ID: &'static str = "pet.wake";
}

pub struct PetFeedTreatCommand;
impl CommandMarker for PetFeedTreatCommand {
    const ID: &'static str = "pet.feed_treat";
}

pub struct PetDoTrickCommand;
impl CommandMarker for PetDoTrickCommand {
    const ID: &'static str = "pet.do_trick";
}

pub struct PetRandomOutfitCommand;
impl CommandMarker for PetRandomOutfitCommand {
    const ID: &'static str = "pet.random_outfit";
}

pub struct PetPerimeterLapCommand;
impl CommandMarker for PetPerimeterLapCommand {
    const ID: &'static str = "pet.perimeter_lap";
}

pub struct PetThrowToyCommand;
impl CommandMarker for PetThrowToyCommand {
    const ID: &'static str = "pet.throw_toy";
}

pub struct PetToggleCursorChaseCommand;
impl CommandMarker for PetToggleCursorChaseCommand {
    const ID: &'static str = "pet.toggle_cursor_chase";
}

pub struct PetToggleFocus25Command;
impl CommandMarker for PetToggleFocus25Command {
    const ID: &'static str = "pet.toggle_focus_25";
}

pub struct PetOpenCardCommand;
impl CommandMarker for PetOpenCardCommand {
    const ID: &'static str = "pet.open_card";
}

pub struct PetQuietModeSetting;
impl SettingKey for PetQuietModeSetting {
    const PLUGIN_ID: &'static str = PetPlugin::ID;
    const KEY: &'static str = "quiet_mode";
    type Value = bool;
}

pub struct PetHabitatSetting;
impl SettingKey for PetHabitatSetting {
    const PLUGIN_ID: &'static str = PetPlugin::ID;
    const KEY: &'static str = "habitat";
    type Value = String;
}

/// Runtime GPUI entities owned by [`PetPlugin`] and exposed through
/// [`githunk_plugin_api::ServiceRegistry`] so platform shells (Desktop floating
/// window and Web DOM canvas host) can attach to the pet without coupling
/// `githunk-workbench` to `githunk-pet`.
pub struct PetRuntimeService {
    pub controller: Entity<PetController>,
    pub roam_overlay: Entity<PetRoamOverlayView>,
    pub status_bar: Entity<PetStatusBarView>,
    pub growth_card: Entity<PetGrowthCardView>,
    pub preview_stage: Entity<PetPreviewStageView>,
}

/// [`ServiceKey`] for retrieving [`PetRuntimeService`].
pub struct PetRuntimeServiceKey;
impl ServiceKey for PetRuntimeServiceKey {
    type Service = PetRuntimeService;
}

struct MountedPetState {
    runtime: Rc<PetRuntimeService>,
    settings: PetSettings,
    growth: PetGrowthSnapshot,
    activity_summary: PetActivitySummary,
    _controller_subscription: Subscription,
}

/// Standalone [`WorkbenchPlugin`] owning Desktop Pet's controller, views,
/// settings page, commands, and Git/workbench event reactions.
#[derive(Default)]
pub struct PetPlugin {
    observed_events: RefCell<Vec<String>>,
    mounted: RefCell<Option<MountedPetState>>,
}

impl PetPlugin {
    pub const ID: &'static str = "pet";

    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the list of Git/workbench event names observed via `EventBus`.
    pub fn observed_events(&self) -> Vec<String> {
        self.observed_events.borrow().clone()
    }
}

fn species_to_str(species: PetSpecies) -> &'static str {
    match species {
        PetSpecies::Cat => "cat",
        PetSpecies::Dog => "dog",
        PetSpecies::Fox => "fox",
        PetSpecies::Shiba => "shiba",
        PetSpecies::Dino => "dino",
        PetSpecies::None => "none",
    }
}

fn species_from_str(value: &str) -> Option<PetSpecies> {
    match value {
        "cat" => Some(PetSpecies::Cat),
        "dog" => Some(PetSpecies::Dog),
        "fox" => Some(PetSpecies::Fox),
        "shiba" => Some(PetSpecies::Shiba),
        "dino" => Some(PetSpecies::Dino),
        "none" => Some(PetSpecies::None),
        _ => None,
    }
}

fn habitat_to_str(habitat: PetHabitatMode) -> &'static str {
    match habitat {
        PetHabitatMode::Docked => "docked",
        PetHabitatMode::FreeRoam => "free_roam",
    }
}

fn habitat_from_str(value: &str) -> Option<PetHabitatMode> {
    match value {
        "docked" => Some(PetHabitatMode::Docked),
        "free_roam" => Some(PetHabitatMode::FreeRoam),
        _ => None,
    }
}

fn wander_zone_to_str(zone: PetWanderZone) -> &'static str {
    match zone {
        PetWanderZone::EdgesPreferred => "edges_preferred",
        PetWanderZone::FullWindow => "full_window",
    }
}

fn wander_zone_from_str(value: &str) -> Option<PetWanderZone> {
    match value {
        "edges_preferred" => Some(PetWanderZone::EdgesPreferred),
        "full_window" => Some(PetWanderZone::FullWindow),
        _ => None,
    }
}

fn activity_scope_to_str(scope: PetActivityScope) -> &'static str {
    match scope {
        PetActivityScope::AllRepositories => "all_repositories",
        PetActivityScope::CurrentRepository => "current_repository",
    }
}

fn activity_scope_from_str(value: &str) -> Option<PetActivityScope> {
    match value {
        "all_repositories" => Some(PetActivityScope::AllRepositories),
        "current_repository" => Some(PetActivityScope::CurrentRepository),
        _ => None,
    }
}

/// Loads [`PetSettings`] from [`PluginSettingsStore`], combining the persisted
/// internal `"state"` blob with top-level declarative setting keys.
pub fn load_pet_settings(store: &PluginSettingsStore) -> PetSettings {
    let mut settings = store
        .get(PetPlugin::ID, "state")
        .and_then(|val| serde_json::from_value::<PetSettings>(val).ok())
        .unwrap_or_default();
    if let Some(species) = store
        .get(PetPlugin::ID, "species")
        .and_then(|v| v.as_str().and_then(species_from_str))
    {
        settings.species = species;
    }
    if let Some(nickname) = store
        .get(PetPlugin::ID, "nickname")
        .and_then(|v| v.as_str().map(str::to_owned))
    {
        settings.nickname = PetSettings::sanitized_nickname(&nickname);
    }
    if let Some(habitat) = store
        .get(PetPlugin::ID, "habitat")
        .and_then(|v| v.as_str().and_then(habitat_from_str))
    {
        settings.habitat = habitat;
    }
    if let Some(v) = store
        .get(PetPlugin::ID, "allow_wander")
        .and_then(|v| v.as_bool())
    {
        settings.allow_wander = v;
    }
    if let Some(zone) = store
        .get(PetPlugin::ID, "wander_zone")
        .and_then(|v| v.as_str().and_then(wander_zone_from_str))
    {
        settings.wander_zone = zone;
    }
    if let Some(scope) = store
        .get(PetPlugin::ID, "activity_scope")
        .and_then(|v| v.as_str().and_then(activity_scope_from_str))
    {
        settings.activity_scope = scope;
    }
    if let Some(v) = store
        .get(PetPlugin::ID, "weekend_streak_freeze")
        .and_then(|v| v.as_bool())
    {
        settings.weekend_streak_freeze = v;
    }
    if let Some(v) = store
        .get(PetPlugin::ID, "typing_accompaniment")
        .and_then(|v| v.as_bool())
    {
        settings.typing_accompaniment = v;
    }
    if let Some(v) = store
        .get(PetPlugin::ID, "workspace_awareness")
        .and_then(|v| v.as_bool())
    {
        settings.workspace_awareness = v;
    }
    if let Some(v) = store
        .get(PetPlugin::ID, "daily_routine_enabled")
        .and_then(|v| v.as_bool())
    {
        settings.daily_routine_enabled = v;
    }
    if let Some(v) = store
        .get(PetPlugin::ID, "quiet_mode")
        .and_then(|v| v.as_bool())
    {
        settings.quiet_mode = v;
    }
    settings
}

/// Persists [`PetSettings`] back into [`PluginSettingsStore`] under both
/// declarative field keys and the internal `"state"` blob.
pub fn save_pet_settings(store: &PluginSettingsStore, settings: &PetSettings) {
    if let Ok(state_val) = serde_json::to_value(settings) {
        store.set(PetPlugin::ID, "state", state_val);
    }
    store.set(
        PetPlugin::ID,
        "species",
        serde_json::Value::String(species_to_str(settings.species).to_owned()),
    );
    store.set(
        PetPlugin::ID,
        "nickname",
        serde_json::Value::String(settings.nickname.clone()),
    );
    store.set(
        PetPlugin::ID,
        "habitat",
        serde_json::Value::String(habitat_to_str(settings.habitat).to_owned()),
    );
    store.set(
        PetPlugin::ID,
        "allow_wander",
        serde_json::Value::Bool(settings.allow_wander),
    );
    store.set(
        PetPlugin::ID,
        "wander_zone",
        serde_json::Value::String(wander_zone_to_str(settings.wander_zone).to_owned()),
    );
    store.set(
        PetPlugin::ID,
        "activity_scope",
        serde_json::Value::String(activity_scope_to_str(settings.activity_scope).to_owned()),
    );
    store.set(
        PetPlugin::ID,
        "weekend_streak_freeze",
        serde_json::Value::Bool(settings.weekend_streak_freeze),
    );
    store.set(
        PetPlugin::ID,
        "typing_accompaniment",
        serde_json::Value::Bool(settings.typing_accompaniment),
    );
    store.set(
        PetPlugin::ID,
        "workspace_awareness",
        serde_json::Value::Bool(settings.workspace_awareness),
    );
    store.set(
        PetPlugin::ID,
        "daily_routine_enabled",
        serde_json::Value::Bool(settings.daily_routine_enabled),
    );
    store.set(
        PetPlugin::ID,
        "quiet_mode",
        serde_json::Value::Bool(settings.quiet_mode),
    );
}

fn convert_activity_summary(snapshot: &ActivitySummarySnapshot) -> PetActivitySummary {
    let days = snapshot
        .days
        .iter()
        .filter_map(|d| {
            NaiveDate::from_ymd_opt(d.year, d.month, d.day).map(|date| PetActivityDay {
                date,
                commits: d.commits,
                insertions: d.insertions,
                deletions: d.deletions,
            })
        })
        .collect();
    PetActivitySummary {
        days,
        early_bird_commits: snapshot.early_bird_commits,
        night_owl_commits: snapshot.night_owl_commits,
        max_weekly_repos: snapshot.max_weekly_repos,
    }
}

fn pet_settings_placement() -> SettingsPlacement {
    SettingsPlacement::Page {
        id: PetPlugin::ID.to_owned(),
        title: LocalizedText::bilingual("Desktop Pet", "桌面宠物"),
        description: Some(LocalizedText::bilingual(
            "Choose a companion that reacts to your Git workflow.",
            "选择一只陪伴你完成 Git 工作流的桌面小宠。",
        )),
        icon: Some(IconName::House),
    }
}

fn register_pet_settings_sections(registrar: &mut PluginRegistrar<'_>) {
    let placement = pet_settings_placement();
    registrar.register_settings_section(SettingsSectionSpec {
        plugin_id: PetPlugin::ID,
        placement: placement.clone(),
        order: 0,
        title: LocalizedText::bilingual("Companion", "伙伴"),
        description: None,
        fields: vec![SettingFieldSpec {
            key: "nickname".to_owned(),
            label: LocalizedText::bilingual("Nickname", "昵称"),
            description: None,
            kind: SettingFieldKind::String {
                default: String::new(),
                placeholder: Some(LocalizedText::bilingual(
                    "Give your pet a name",
                    "给小宠起个名字",
                )),
            },
        }],
    });
    registrar.register_settings_section(SettingsSectionSpec {
        plugin_id: PetPlugin::ID,
        placement: placement.clone(),
        order: 1,
        title: LocalizedText::bilingual("Behavior", "行为"),
        description: None,
        fields: vec![
            SettingFieldSpec {
                key: "habitat".to_owned(),
                label: LocalizedText::bilingual("Habitat", "栖息模式"),
                description: None,
                kind: SettingFieldKind::Select {
                    default: "docked".to_owned(),
                    options: vec![
                        SettingOption {
                            value: "docked".to_owned(),
                            label: LocalizedText::bilingual("Status bar", "停靠状态栏"),
                        },
                        SettingOption {
                            value: "free_roam".to_owned(),
                            label: LocalizedText::bilingual("Free roam", "自由漫游"),
                        },
                    ],
                },
            },
            SettingFieldSpec {
                key: "allow_wander".to_owned(),
                label: LocalizedText::bilingual("Allow wandering", "允许自由走动"),
                description: Some(LocalizedText::bilingual(
                    "Let the pet stroll across the window while in free-roam mode.",
                    "在自由漫游模式下允许小宠在窗口内四处走动。",
                )),
                kind: SettingFieldKind::Bool { default: true },
            },
            SettingFieldSpec {
                key: "wander_zone".to_owned(),
                label: LocalizedText::bilingual("Wander zone", "活动范围"),
                description: None,
                kind: SettingFieldKind::Select {
                    default: "edges_preferred".to_owned(),
                    options: vec![
                        SettingOption {
                            value: "edges_preferred".to_owned(),
                            label: LocalizedText::bilingual("Prefer edges", "优先边缘"),
                        },
                        SettingOption {
                            value: "full_window".to_owned(),
                            label: LocalizedText::bilingual("Full window", "整个窗口"),
                        },
                    ],
                },
            },
        ],
    });
    registrar.register_settings_section(SettingsSectionSpec {
        plugin_id: PetPlugin::ID,
        placement,
        order: 2,
        title: LocalizedText::bilingual("Interactions", "互动与反馈"),
        description: None,
        fields: vec![
            SettingFieldSpec {
                key: "activity_scope".to_owned(),
                label: LocalizedText::bilingual("Growth activity scope", "成长活跃度范围"),
                description: None,
                kind: SettingFieldKind::Select {
                    default: "all_repositories".to_owned(),
                    options: vec![
                        SettingOption {
                            value: "all_repositories".to_owned(),
                            label: LocalizedText::bilingual("All repositories", "所有仓库"),
                        },
                        SettingOption {
                            value: "current_repository".to_owned(),
                            label: LocalizedText::bilingual("Current repository", "当前仓库"),
                        },
                    ],
                },
            },
            SettingFieldSpec {
                key: "weekend_streak_freeze".to_owned(),
                label: LocalizedText::bilingual("Weekend streak freeze", "周末连击保护"),
                description: Some(LocalizedText::bilingual(
                    "Keep your commit streak alive over weekends.",
                    "周末未提交时保留连续提交记录。",
                )),
                kind: SettingFieldKind::Bool { default: true },
            },
            SettingFieldSpec {
                key: "typing_accompaniment".to_owned(),
                label: LocalizedText::bilingual("Typing accompaniment", "输入陪伴"),
                description: None,
                kind: SettingFieldKind::Bool { default: true },
            },
            SettingFieldSpec {
                key: "workspace_awareness".to_owned(),
                label: LocalizedText::bilingual("Workspace awareness", "工作区感知"),
                description: None,
                kind: SettingFieldKind::Bool { default: true },
            },
            SettingFieldSpec {
                key: "daily_routine_enabled".to_owned(),
                label: LocalizedText::bilingual("Daily routine", "每日作息"),
                description: None,
                kind: SettingFieldKind::Bool { default: true },
            },
            SettingFieldSpec {
                key: "quiet_mode".to_owned(),
                label: LocalizedText::bilingual("Quiet mode", "安静模式"),
                description: Some(LocalizedText::bilingual(
                    "Mute speech bubbles and proactive alerts.",
                    "静默气泡提示与主动提醒。",
                )),
                kind: SettingFieldKind::Bool { default: false },
            },
        ],
    });
}

impl WorkbenchPlugin for PetPlugin {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn display_name(&self) -> String {
        "Desktop Pet".to_owned()
    }

    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: Self::ID,
            display_name: "Desktop Pet",
            version: env!("CARGO_PKG_VERSION"),
            dependencies: &[],
            activation: ActivationPolicy::Startup,
            toggleable: true,
        }
    }

    fn should_activate(&self, settings: &PluginSettingsStore) -> bool {
        load_pet_settings(settings).species.is_visible()
    }

    fn on_mount(
        &self,
        registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        let store_for_header = Rc::clone(registrar.settings());
        let services_for_header = Rc::clone(registrar.services());
        registrar.register_view(ViewContribution {
            id: "pet.settings_header",
            plugin_id: Self::ID,
            slot: ViewSlot::SettingsPageHeader {
                page_id: PetPlugin::ID,
            },
            title: "Pet Preview".to_owned(),
            icon: IconName::House,
            order: 0,
            render: Rc::new(move |ctx, _, cx| {
                let runtime = ctx.service::<PetRuntimeServiceKey>();
                let (current_species, stage, mood, preview_stage) = if let Some(rt) = runtime {
                    let c = rt.controller.read(cx);
                    (
                        c.settings.species,
                        c.growth.stage,
                        c.growth.mood,
                        Some(rt.preview_stage.clone()),
                    )
                } else {
                    let saved = load_pet_settings(&store_for_header);
                    let growth =
                        compute_pet_growth(&PetActivitySummary::default(), &saved, Local::now().date_naive());
                    (saved.species, growth.stage, growth.mood, None)
                };
                let species_button = |species: PetSpecies| {
                    let selected = current_species == species;
                    let id = format!("settings-pet-species-{species:?}").to_lowercase();
                    let label = species.label().to_string();
                    let store = Rc::clone(&store_for_header);
                    let services = Rc::clone(&services_for_header);
                    Button::new(id)
                        .when(selected, |b| b.secondary())
                        .when(!selected, |b| b.ghost())
                        .selected(selected)
                        .toggled(selected)
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .when(species != PetSpecies::None, |row| {
                                    row.child(
                                        div().w(px(20.0)).h(px(20.0)).flex_shrink_0().child(
                                            render_pet_canvas(PetSpriteParams {
                                                species,
                                                stage,
                                                mood,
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
                        .on_click(move |_, _, cx| {
                            let mut next = load_pet_settings(&store);
                            let was_none = next.species == PetSpecies::None;
                            if next.species == species {
                                return;
                            }
                            next.species = species;
                            save_pet_settings(&store, &next);
                            let nav = services.get::<ShellNavigatorKey>();
                            if species == PetSpecies::None {
                                if let Some(nav) = nav.as_ref() {
                                    nav.0.persist_plugin_settings(cx);
                                    nav.0.set_plugin_enabled(PetPlugin::ID, false, cx);
                                }
                            } else if was_none {
                                if let Some(nav) = nav.as_ref() {
                                    nav.0.persist_plugin_settings(cx);
                                    nav.0.set_plugin_enabled(PetPlugin::ID, true, cx);
                                    nav.0.refresh_activity_summary(cx);
                                }
                            } else {
                                if let Some(rt) = services.get::<PetRuntimeServiceKey>() {
                                    rt.controller.update(cx, |c, cx| c.sync_settings(next, cx));
                                }
                                if let Some(nav) = nav.as_ref() {
                                    nav.0.persist_plugin_settings(cx);
                                }
                            }
                        })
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
                    .when_some(preview_stage, |col, stage_view| col.child(stage_view))
                    .into_any_element()
            }),
        });

        register_pet_settings_sections(registrar);
        Ok(())
    }

    fn on_activate(
        &self,
        registrar: &mut ActivePluginRegistrar<'_>,
        cx: &mut App,
    ) -> Result<(), PluginError> {
        let settings_store = Rc::clone(registrar.settings());
        let services = Rc::clone(registrar.services());
        let mut initial_settings = load_pet_settings(&settings_store);
        if !initial_settings.species.is_visible() {
            // Re-enabled via the Plugins manager switch -> wake default species.
            initial_settings.species = PetSpecies::Cat;
        }
        save_pet_settings(&settings_store, &initial_settings);
        let initial_growth = compute_pet_growth(
            &PetActivitySummary::default(),
            &initial_settings,
            Local::now().date_naive(),
        );
        let controller =
            cx.new(|_| PetController::new(initial_settings.clone(), initial_growth.clone()));
        let status_bar = cx.new(|cx| PetStatusBarView::new(controller.clone(), cx));
        let roam_overlay = cx.new(|cx| PetRoamOverlayView::new(controller.clone(), cx));
        let growth_card = cx.new(|cx| PetGrowthCardView::new(controller.clone(), cx));
        let preview_stage = cx.new(|cx| PetPreviewStageView::new(controller.clone(), cx));

        let runtime = Rc::new(PetRuntimeService {
            controller: controller.clone(),
            roam_overlay,
            status_bar: status_bar.clone(),
            growth_card: growth_card.clone(),
            preview_stage,
        });
        registrar.provide_service::<PetRuntimeServiceKey>(Rc::clone(&runtime));

        let store_for_sub = Rc::clone(&settings_store);
        let services_for_sub = Rc::clone(&services);
        let controller_sub = cx.subscribe(&controller, move |ctrl, event: &PetControllerEvent, cx| {
            let nav = services_for_sub.get::<ShellNavigatorKey>();
            match event {
                PetControllerEvent::SettingsChanged(next) => {
                    save_pet_settings(&store_for_sub, next);
                    let growth = compute_pet_growth(
                        &ctrl.read(cx).activity_summary,
                        next,
                        Local::now().date_naive(),
                    );
                    ctrl.update(cx, |c, cx| c.set_growth(growth, cx));
                    if let Some(nav) = nav.as_ref() {
                        nav.0.persist_plugin_settings(cx);
                    }
                }
                PetControllerEvent::OpenGrowthCard => {
                    if let Some(nav) = nav.as_ref() {
                        nav.0.open_activity(cx);
                    }
                }
                PetControllerEvent::OpenSettings => {
                    if let Some(nav) = nav.as_ref() {
                        nav.0.open_settings_page(PetPlugin::ID, cx);
                    }
                }
                PetControllerEvent::OpenTerminal => {
                    if let Some(nav) = nav.as_ref() {
                        nav.0.open_terminal(cx);
                    }
                }
                PetControllerEvent::FloatingPointerOverChanged(_) => {}
            }
        });

        *self.mounted.borrow_mut() = Some(MountedPetState {
            runtime: Rc::clone(&runtime),
            settings: initial_settings,
            growth: initial_growth,
            activity_summary: PetActivitySummary::default(),
            _controller_subscription: controller_sub,
        });

        // 1. Status bar widget
        let sb = status_bar.clone();
        registrar.register_view(ViewContribution {
            id: "pet.status_bar",
            plugin_id: Self::ID,
            slot: ViewSlot::StatusBarWidget,
            title: "Desktop Pet".to_owned(),
            icon: IconName::House,
            order: 0,
            render: Rc::new(move |_, _, _| sb.clone().into_any_element()),
        });

        // 2. Activity growth card
        let gc = growth_card.clone();
        registrar.register_view(ViewContribution {
            id: "pet.growth_card",
            plugin_id: Self::ID,
            slot: ViewSlot::ActivityExtraCard,
            title: "Pet Growth Card".to_owned(),
            icon: IconName::Sparkles,
            order: 0,
            render: Rc::new(move |_, _, _| gc.clone().into_any_element()),
        });

        if let Some(nav) = services.get::<ShellNavigatorKey>() {
            nav.0.refresh_activity_summary(cx);
        }

        Ok(())
    }

    fn on_deactivate(&self, _cx: &mut App) {
        self.mounted.borrow_mut().take();
    }

    fn set_locale(&self, locale: &str) {
        crate::set_locale(locale);
    }

    fn on_event(&self, event: &WorkbenchEvent, ctx: &PluginContext, cx: &mut App) {
        let tag = match event {
            WorkbenchEvent::Committed { .. } => Some("committed"),
            WorkbenchEvent::Pushed { .. } => Some("pushed"),
            WorkbenchEvent::Pulled { .. } => Some("pulled"),
            WorkbenchEvent::ConflictStateChanged { has_conflicts, .. } => Some(if *has_conflicts {
                "conflict"
            } else {
                "conflict_resolved"
            }),
            _ => None,
        };
        if let Some(name) = tag {
            self.observed_events.borrow_mut().push(name.to_owned());
        }

        let mut mounted_guard = self.mounted.borrow_mut();
        let Some(mounted) = mounted_guard.as_mut() else {
            return;
        };
        let controller = mounted.runtime.controller.clone();
        match event {
            WorkbenchEvent::RepoOpened { .. } => {
                controller.update(cx, |ctrl, cx| {
                    ctrl.trigger_git_event(PetGitEvent::RepoOpened, cx);
                });
            }
            WorkbenchEvent::Committed { summary, .. } => {
                let today_str = Local::now().date_naive().format("%Y-%m-%d").to_string();
                let mut next = load_pet_settings(&ctx.settings);
                next.journal.record_commit(&today_str);
                save_pet_settings(&ctx.settings, &next);
                mounted.settings = next.clone();
                let first_line = summary.lines().next().unwrap_or("").to_owned();
                controller.update(cx, |ctrl, cx| {
                    ctrl.sync_settings(next, cx);
                    ctrl.trigger_commit_with_summary(&first_line, cx);
                });
                ctx.nav.persist_plugin_settings(cx);
            }
            WorkbenchEvent::Pushed { .. } => {
                controller.update(cx, |ctrl, cx| {
                    ctrl.trigger_git_event(PetGitEvent::PushSuccess, cx);
                });
            }
            WorkbenchEvent::Pulled { .. } => {
                controller.update(cx, |ctrl, cx| {
                    ctrl.trigger_git_event(PetGitEvent::PullUpdated, cx);
                });
            }
            WorkbenchEvent::ConflictStateChanged { has_conflicts, .. } => {
                let ev = if *has_conflicts {
                    PetGitEvent::MergeConflict
                } else {
                    PetGitEvent::ConflictResolved
                };
                controller.update(cx, |ctrl, cx| {
                    ctrl.trigger_git_event(ev, cx);
                });
            }
            WorkbenchEvent::ReviewSubmitted { verdict, .. } => {
                let pet_verdict = match verdict {
                    githunk_plugin_api::ReviewVerdictKind::Approved => {
                        crate::PetReviewVerdict::Approved
                    }
                    githunk_plugin_api::ReviewVerdictKind::ChangesRequested => {
                        crate::PetReviewVerdict::ChangesRequested
                    }
                    githunk_plugin_api::ReviewVerdictKind::Commented => {
                        crate::PetReviewVerdict::Commented
                    }
                };
                controller.update(cx, |ctrl, cx| {
                    ctrl.trigger_git_event(PetGitEvent::ReviewSubmitted(pet_verdict), cx);
                });
            }
            WorkbenchEvent::GitOperationCompleted { kind } => match kind {
                GitOperationKind::FileReviewed => {
                    let today_str = Local::now().date_naive().format("%Y-%m-%d").to_string();
                    let mut next = load_pet_settings(&ctx.settings);
                    next.journal.record_file_reviewed(&today_str);
                    save_pet_settings(&ctx.settings, &next);
                    mounted.settings = next.clone();
                    controller.update(cx, |ctrl, cx| ctrl.sync_settings(next, cx));
                    ctx.nav.persist_plugin_settings(cx);
                }
                other => {
                    let git_ev = match other {
                        GitOperationKind::RepoOpened => PetGitEvent::RepoOpened,
                        GitOperationKind::PushSuccess => PetGitEvent::PushSuccess,
                        GitOperationKind::PullUpdated => PetGitEvent::PullUpdated,
                        GitOperationKind::BranchSwitched => PetGitEvent::BranchSwitched,
                        GitOperationKind::WorktreeSwitched => PetGitEvent::WorktreeSwitched,
                        GitOperationKind::SubmoduleEntered => PetGitEvent::SubmoduleEntered,
                        GitOperationKind::StashSaved => PetGitEvent::StashSaved,
                        GitOperationKind::StashPopped => PetGitEvent::StashPopped,
                        GitOperationKind::TagCreated => PetGitEvent::TagCreated,
                        GitOperationKind::HardResetCompleted => PetGitEvent::HardResetCompleted,
                        GitOperationKind::MergeSuccess => PetGitEvent::MergeSuccess,
                        GitOperationKind::MergeConflict => PetGitEvent::MergeConflict,
                        GitOperationKind::ConflictResolved => PetGitEvent::ConflictResolved,
                        GitOperationKind::RebaseSuccess => PetGitEvent::RebaseSuccess,
                        GitOperationKind::CherryPickSuccess => PetGitEvent::CherryPickSuccess,
                        GitOperationKind::RevertSuccess => PetGitEvent::RevertSuccess,
                        GitOperationKind::BisectMarked => PetGitEvent::BisectMarked,
                        GitOperationKind::BisectFound => PetGitEvent::BisectFound,
                        GitOperationKind::OperationAborted => PetGitEvent::OperationAborted,
                        GitOperationKind::OperationFailed => PetGitEvent::OperationFailed,
                        GitOperationKind::TerminalCommandFinished => {
                            PetGitEvent::TerminalCommandFinished
                        }
                        GitOperationKind::FileReviewed => unreachable!(),
                    };
                    controller.update(cx, |ctrl, cx| {
                        ctrl.trigger_git_event(git_ev, cx);
                    });
                }
            },
            WorkbenchEvent::TypingPulse => {
                controller.update(cx, |ctrl, cx| {
                    ctrl.notify_typing_pulse(cx);
                });
            }
            WorkbenchEvent::ActivitySummaryUpdated { summary } => {
                let pet_summary = convert_activity_summary(summary);
                if mounted.activity_summary == pet_summary {
                    return;
                }
                mounted.activity_summary = pet_summary.clone();
                let prev_total = mounted.growth.total_commits;
                let mut settings = load_pet_settings(&ctx.settings);
                let snapshot =
                    compute_pet_growth(&pet_summary, &settings, Local::now().date_naive());
                let unlocked_new = settings.merge_unlocks(&snapshot);
                mounted.growth = snapshot.clone();
                if unlocked_new {
                    save_pet_settings(&ctx.settings, &settings);
                    mounted.settings = settings.clone();
                    ctx.nav.persist_plugin_settings(cx);
                }
                controller.update(cx, |ctrl, cx| {
                    ctrl.set_activity_summary(pet_summary, cx);
                    if unlocked_new {
                        ctrl.sync_settings(settings, cx);
                    }
                    ctrl.set_growth(snapshot, cx);
                    if prev_total > 0 && unlocked_new {
                        ctrl.trigger_git_event(PetGitEvent::LevelUpOrUnlock, cx);
                    }
                });
            }
            WorkbenchEvent::WorkspaceRuntimeSync {
                window_width_bits,
                window_height_bits,
                rem_scale_bits,
                is_busy,
                busy_label,
                modal_open,
                repo_name,
                alert_state,
                conflict_count,
                dirty_count,
                review_viewed,
                review_total,
            } => {
                let win_size = (
                    f32::from_bits(*window_width_bits),
                    f32::from_bits(*window_height_bits),
                );
                let rem_scale = f32::from_bits(*rem_scale_bits);
                let pet_alert = match alert_state {
                    WorkspaceAlertState::Normal => PetRepoAlertState::Normal,
                    WorkspaceAlertState::Conflict => PetRepoAlertState::Conflict,
                    WorkspaceAlertState::Rebasing => PetRepoAlertState::Rebasing,
                    WorkspaceAlertState::Bisecting => PetRepoAlertState::Bisecting,
                };
                let workspace = PetWorkspaceContext {
                    repo_name: repo_name.clone().unwrap_or_default(),
                    alert_state: pet_alert,
                    conflict_count: *conflict_count,
                    dirty_count: *dirty_count,
                    review_viewed: *review_viewed,
                    review_total: *review_total,
                };
                let label = busy_label.clone();
                let is_busy = *is_busy;
                let modal_open = *modal_open;
                cx.defer(move |cx| {
                    controller.update(cx, |ctrl, cx| {
                        ctrl.sync_window_and_busy(
                            win_size, rem_scale, is_busy, label, modal_open, cx,
                        );
                        ctrl.sync_workspace_context(workspace, cx);
                    });
                });
            }
            WorkbenchEvent::PluginSettingChanged { plugin_id, .. }
                if plugin_id == PetPlugin::ID =>
            {
                let next = load_pet_settings(&ctx.settings);
                let was_none = mounted.settings.species == PetSpecies::None;
                let scope_changed = mounted.settings.activity_scope != next.activity_scope;
                let freeze_changed =
                    mounted.settings.weekend_streak_freeze != next.weekend_streak_freeze;
                save_pet_settings(&ctx.settings, &next);
                mounted.settings = next.clone();
                controller.update(cx, |ctrl, cx| {
                    ctrl.sync_settings(next.clone(), cx);
                });
                if freeze_changed {
                    let snapshot = compute_pet_growth(
                        &mounted.activity_summary,
                        &next,
                        Local::now().date_naive(),
                    );
                    mounted.growth = snapshot.clone();
                    controller.update(cx, |ctrl, cx| ctrl.set_growth(snapshot, cx));
                }
                if (was_none && next.species != PetSpecies::None) || scope_changed {
                    ctx.nav.refresh_activity_summary(cx);
                }
            }
            _ => {}
        }
    }

    fn commands(&self, ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        let settings = load_pet_settings(ctx.settings);
        let category = crate::tr("pet.card.title").to_string();
        if !settings.species.is_visible() {
            return vec![
                CommandSpec::for_marker::<PetWakeCommand>(
                    category,
                    LocalizedText::bilingual("Wake up desktop pet", "唤出桌面宠物")
                        .resolve(&crate::locale()),
                    IconName::Sparkles,
                )
                .with_keywords(vec![
                    "pet".into(),
                    "wake".into(),
                    "show".into(),
                    "cat".into(),
                    "宠物".into(),
                    "桌面宠物".into(),
                    "唤出".into(),
                ]),
            ];
        }
        let toggle_habitat_label = match settings.habitat {
            PetHabitatMode::FreeRoam => crate::tr("pet.action.dock").to_string(),
            PetHabitatMode::Docked => crate::tr("pet.action.undock").to_string(),
        };
        vec![
            CommandSpec::for_marker::<PetFeedTreatCommand>(
                category.clone(),
                crate::tr("pet.action.feed_treat").to_string(),
                IconName::Activity,
            )
            .with_keywords(vec![
                "pet".into(),
                "feed".into(),
                "treat".into(),
                "snack".into(),
                "宠物".into(),
                "喂食".into(),
                "零食".into(),
            ]),
            CommandSpec::for_marker::<PetDoTrickCommand>(
                category.clone(),
                crate::tr("pet.action.do_trick").to_string(),
                IconName::Activity,
            )
            .with_keywords(vec![
                "pet".into(),
                "trick".into(),
                "play".into(),
                "宠物".into(),
                "才艺".into(),
                "表演".into(),
            ]),
            CommandSpec::for_marker::<PetRandomOutfitCommand>(
                category.clone(),
                crate::tr("pet.action.random_outfit").to_string(),
                IconName::Activity,
            )
            .with_keywords(vec![
                "pet".into(),
                "outfit".into(),
                "accessory".into(),
                "dress".into(),
                "random".into(),
                "宠物".into(),
                "换装".into(),
                "装扮".into(),
            ]),
            CommandSpec::for_marker::<PetPerimeterLapCommand>(
                category.clone(),
                crate::tr("pet.action.perimeter_lap").to_string(),
                IconName::Activity,
            )
            .with_keywords(vec![
                "pet".into(),
                "lap".into(),
                "run".into(),
                "zoomies".into(),
                "宠物".into(),
                "跑一圈".into(),
            ]),
            CommandSpec::for_marker::<PetThrowToyCommand>(
                category.clone(),
                crate::tr("pet.action.throw_toy").to_string(),
                IconName::Activity,
            )
            .with_keywords(vec![
                "pet".into(),
                "toy".into(),
                "throw".into(),
                "ball".into(),
                "宠物".into(),
                "玩具".into(),
                "丢球".into(),
            ]),
            CommandSpec::for_marker::<PetToggleCursorChaseCommand>(
                category.clone(),
                crate::tr("pet.action.chase_cursor").to_string(),
                IconName::Eye,
            )
            .with_keywords(vec![
                "pet".into(),
                "cursor".into(),
                "chase".into(),
                "mouse".into(),
                "宠物".into(),
                "追鼠标".into(),
            ]),
            CommandSpec::for_marker::<PetToggleHabitatCommand>(
                category.clone(),
                toggle_habitat_label,
                IconName::House,
            )
            .with_keywords(vec![
                "pet".into(),
                "dock".into(),
                "roam".into(),
                "float".into(),
                "宠物".into(),
                "漫游".into(),
                "状态栏".into(),
            ]),
            CommandSpec::for_marker::<PetToggleQuietCommand>(
                category.clone(),
                crate::tr("pet.action.quiet_mode").to_string(),
                IconName::BellOff,
            )
            .with_keywords(vec![
                "pet".into(),
                "quiet".into(),
                "mute".into(),
                "宠物".into(),
                "安静模式".into(),
                "静音".into(),
            ]),
            CommandSpec::for_marker::<PetToggleFocus25Command>(
                category.clone(),
                LocalizedText::bilingual("Toggle 25-min focus timer", "开启/停止 25 分钟专注计时")
                    .resolve(&crate::locale()),
                IconName::Activity,
            )
            .with_keywords(vec![
                "pet".into(),
                "focus".into(),
                "pomodoro".into(),
                "timer".into(),
                "宠物".into(),
                "专注".into(),
                "番茄钟".into(),
            ]),
            CommandSpec::for_marker::<PetOpenCardCommand>(
                category,
                crate::tr("pet.action.open_card").to_string(),
                IconName::Activity,
            )
            .with_keywords(vec![
                "pet".into(),
                "card".into(),
                "growth".into(),
                "atlas".into(),
                "宠物".into(),
                "成长".into(),
                "图鉴".into(),
            ]),
        ]
    }

    fn execute_command(
        &self,
        command_id: &str,
        ctx: PluginContext,
        _window: &mut gpui_kit::Window,
        cx: &mut App,
    ) -> bool {
        if command_id == PetWakeCommand::ID {
            let mut next = load_pet_settings(&ctx.settings);
            next.species = PetSpecies::Cat;
            save_pet_settings(&ctx.settings, &next);
            ctx.nav.persist_plugin_settings(cx);
            ctx.nav.set_plugin_enabled(PetPlugin::ID, true, cx);
            ctx.nav.refresh_activity_summary(cx);
            return true;
        }
        if command_id == PetToggleVisibleCommand::ID {
            let mut next = load_pet_settings(&ctx.settings);
            let was_none = !next.species.is_visible();
            next.species = if was_none {
                PetSpecies::Cat
            } else {
                PetSpecies::None
            };
            save_pet_settings(&ctx.settings, &next);
            ctx.nav.persist_plugin_settings(cx);
            ctx.nav.set_plugin_enabled(PetPlugin::ID, was_none, cx);
            if was_none {
                ctx.nav.refresh_activity_summary(cx);
            }
            return true;
        }
        let mut mounted_guard = self.mounted.borrow_mut();
        let Some(mounted) = mounted_guard.as_mut() else {
            return false;
        };
        let controller = mounted.runtime.controller.clone();
        match command_id {
            id if id == PetFeedTreatCommand::ID => {
                controller.update(cx, |ctrl, cx| ctrl.feed_treat(cx));
                true
            }
            id if id == PetDoTrickCommand::ID => {
                controller.update(cx, |ctrl, cx| ctrl.do_trick(cx));
                true
            }
            id if id == PetRandomOutfitCommand::ID => {
                controller.update(cx, |ctrl, cx| ctrl.randomize_outfit(cx));
                true
            }
            id if id == PetPerimeterLapCommand::ID => {
                controller.update(cx, |ctrl, cx| ctrl.trigger_perimeter_lap(cx));
                true
            }
            id if id == PetThrowToyCommand::ID => {
                controller.update(cx, |ctrl, cx| ctrl.throw_toy(cx));
                true
            }
            id if id == PetToggleCursorChaseCommand::ID => {
                controller.update(cx, |ctrl, cx| ctrl.toggle_cursor_chase(cx));
                true
            }
            id if id == PetToggleHabitatCommand::ID => {
                let mut next = load_pet_settings(&ctx.settings);
                next.habitat = match next.habitat {
                    PetHabitatMode::Docked => PetHabitatMode::FreeRoam,
                    PetHabitatMode::FreeRoam => PetHabitatMode::Docked,
                };
                save_pet_settings(&ctx.settings, &next);
                mounted.settings = next.clone();
                controller.update(cx, |ctrl, cx| ctrl.sync_settings(next, cx));
                ctx.nav.persist_plugin_settings(cx);
                true
            }
            id if id == PetToggleQuietCommand::ID => {
                let mut next = load_pet_settings(&ctx.settings);
                next.quiet_mode = !next.quiet_mode;
                save_pet_settings(&ctx.settings, &next);
                mounted.settings = next.clone();
                controller.update(cx, |ctrl, cx| ctrl.sync_settings(next, cx));
                ctx.nav.persist_plugin_settings(cx);
                true
            }
            id if id == PetToggleFocus25Command::ID => {
                controller.update(cx, |ctrl, cx| {
                    if ctrl.runtime.focus.is_active() {
                        ctrl.stop_focus_session(cx);
                    } else {
                        ctrl.start_focus_session(25, cx);
                    }
                });
                true
            }
            id if id == PetOpenCardCommand::ID => {
                ctx.nav.open_activity(cx);
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pet_plugin_exposes_manifest_and_settings_roundtrip() {
        let plugin = PetPlugin::new();
        assert_eq!(plugin.id(), PetPlugin::ID);
        assert_eq!(plugin.manifest().activation, ActivationPolicy::Startup);

        let store = PluginSettingsStore::default();
        let mut settings = PetSettings::default();
        settings.species = PetSpecies::Fox;
        settings.nickname = "Mochi".to_owned();
        settings.habitat = PetHabitatMode::FreeRoam;
        settings.quiet_mode = true;
        save_pet_settings(&store, &settings);

        let loaded = load_pet_settings(&store);
        assert_eq!(loaded.species, PetSpecies::Fox);
        assert_eq!(loaded.nickname, "Mochi");
        assert_eq!(loaded.habitat, PetHabitatMode::FreeRoam);
        assert!(loaded.quiet_mode);
    }

    #[gpui_kit::test]
    fn pet_plugin_skips_activation_when_species_none_and_cleans_up_on_deactivate(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut host = githunk_plugin_api::PluginHost::new();
        let store = Rc::clone(host.settings_store());
        let mut initial = PetSettings::default();
        initial.species = PetSpecies::None;
        save_pet_settings(&store, &initial);

        host.register(Rc::new(PetPlugin::new()));
        cx.update(|cx| {
            host.mount_all(cx).unwrap();
        });
        assert_eq!(
            host.status(PetPlugin::ID),
            Some(&githunk_plugin_api::PluginStatus::Disabled)
        );
        assert!(!host.services().has::<PetRuntimeServiceKey>());
        assert!(host.views_for_slot(ViewSlot::StatusBarWidget).is_empty());
        assert_eq!(host.settings_page_header_views().len(), 1);

        cx.update(|cx| {
            assert!(host.activate_plugin(PetPlugin::ID, cx).unwrap());
        });
        assert_eq!(
            host.status(PetPlugin::ID),
            Some(&githunk_plugin_api::PluginStatus::Active)
        );
        assert!(host.services().has::<PetRuntimeServiceKey>());
        assert_eq!(host.views_for_slot(ViewSlot::StatusBarWidget).len(), 1);
        assert_eq!(host.views_for_slot(ViewSlot::ActivityExtraCard).len(), 1);

        cx.update(|cx| {
            assert!(host.deactivate_plugin(PetPlugin::ID, cx));
        });
        assert_eq!(
            host.status(PetPlugin::ID),
            Some(&githunk_plugin_api::PluginStatus::Disabled)
        );
        assert!(!host.services().has::<PetRuntimeServiceKey>());
        assert!(host.views_for_slot(ViewSlot::StatusBarWidget).is_empty());
        assert!(host.views_for_slot(ViewSlot::ActivityExtraCard).is_empty());
        assert_eq!(host.settings_page_header_views().len(), 1);
    }
}

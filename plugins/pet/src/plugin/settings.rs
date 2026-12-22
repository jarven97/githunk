use super::*;

pub(super) fn species_to_str(species: PetSpecies) -> &'static str {
    match species {
        PetSpecies::Cat => "cat",
        PetSpecies::Dog => "dog",
        PetSpecies::Fox => "fox",
        PetSpecies::Shiba => "shiba",
        PetSpecies::Dino => "dino",
        PetSpecies::None => "none",
    }
}

pub(super) fn species_from_str(value: &str) -> Option<PetSpecies> {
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

pub(super) fn habitat_to_str(habitat: PetHabitatMode) -> &'static str {
    match habitat {
        PetHabitatMode::Docked => "docked",
        PetHabitatMode::FreeRoam => "free_roam",
    }
}

pub(super) fn habitat_from_str(value: &str) -> Option<PetHabitatMode> {
    match value {
        "docked" => Some(PetHabitatMode::Docked),
        "free_roam" => Some(PetHabitatMode::FreeRoam),
        _ => None,
    }
}

pub(super) fn wander_zone_to_str(zone: PetWanderZone) -> &'static str {
    match zone {
        PetWanderZone::EdgesPreferred => "edges_preferred",
        PetWanderZone::FullWindow => "full_window",
    }
}

pub(super) fn wander_zone_from_str(value: &str) -> Option<PetWanderZone> {
    match value {
        "edges_preferred" => Some(PetWanderZone::EdgesPreferred),
        "full_window" => Some(PetWanderZone::FullWindow),
        _ => None,
    }
}

pub(super) fn activity_scope_to_str(scope: PetActivityScope) -> &'static str {
    match scope {
        PetActivityScope::AllRepositories => "all_repositories",
        PetActivityScope::CurrentRepository => "current_repository",
    }
}

pub(super) fn activity_scope_from_str(value: &str) -> Option<PetActivityScope> {
    match value {
        "all_repositories" => Some(PetActivityScope::AllRepositories),
        "current_repository" => Some(PetActivityScope::CurrentRepository),
        _ => None,
    }
}

/// Loads [`PetSettings`] from a pet-scoped settings view/scope, combining the
/// persisted internal `"state"` blob with top-level declarative setting keys.
pub fn load_pet_settings(store: &impl PluginSettingsRead) -> PetSettings {
    let mut settings = store
        .get("state")
        .and_then(|val| serde_json::from_value::<PetSettings>(val).ok())
        .unwrap_or_default();
    if let Some(species) = store
        .get("species")
        .and_then(|v| v.as_str().and_then(species_from_str))
    {
        settings.species = species;
    }
    if let Some(nickname) = store
        .get("nickname")
        .and_then(|v| v.as_str().map(str::to_owned))
    {
        settings.nickname = PetSettings::sanitized_nickname(&nickname);
    }
    if let Some(habitat) = store
        .get("habitat")
        .and_then(|v| v.as_str().and_then(habitat_from_str))
    {
        settings.habitat = habitat;
    }
    if let Some(v) = store.get("allow_wander").and_then(|v| v.as_bool()) {
        settings.allow_wander = v;
    }
    if let Some(zone) = store
        .get("wander_zone")
        .and_then(|v| v.as_str().and_then(wander_zone_from_str))
    {
        settings.wander_zone = zone;
    }
    if let Some(scope) = store
        .get("activity_scope")
        .and_then(|v| v.as_str().and_then(activity_scope_from_str))
    {
        settings.activity_scope = scope;
    }
    if let Some(v) = store.get("weekend_streak_freeze").and_then(|v| v.as_bool()) {
        settings.weekend_streak_freeze = v;
    }
    if let Some(v) = store.get("typing_accompaniment").and_then(|v| v.as_bool()) {
        settings.typing_accompaniment = v;
    }
    if let Some(v) = store.get("workspace_awareness").and_then(|v| v.as_bool()) {
        settings.workspace_awareness = v;
    }
    if let Some(v) = store.get("daily_routine_enabled").and_then(|v| v.as_bool()) {
        settings.daily_routine_enabled = v;
    }
    if let Some(v) = store.get("quiet_mode").and_then(|v| v.as_bool()) {
        settings.quiet_mode = v;
    }
    settings
}

/// Persists [`PetSettings`] back into a pet-scoped [`PluginSettingsScope`]
/// under both declarative field keys and the internal `"state"` blob.
pub fn save_pet_settings(store: &PluginSettingsScope, settings: &PetSettings) {
    if let Ok(state_val) = serde_json::to_value(settings) {
        store.set("state", state_val);
    }
    store.set(
        "species",
        serde_json::Value::String(species_to_str(settings.species).to_owned()),
    );
    store.set(
        "nickname",
        serde_json::Value::String(settings.nickname.clone()),
    );
    store.set(
        "habitat",
        serde_json::Value::String(habitat_to_str(settings.habitat).to_owned()),
    );
    store.set(
        "allow_wander",
        serde_json::Value::Bool(settings.allow_wander),
    );
    store.set(
        "wander_zone",
        serde_json::Value::String(wander_zone_to_str(settings.wander_zone).to_owned()),
    );
    store.set(
        "activity_scope",
        serde_json::Value::String(activity_scope_to_str(settings.activity_scope).to_owned()),
    );
    store.set(
        "weekend_streak_freeze",
        serde_json::Value::Bool(settings.weekend_streak_freeze),
    );
    store.set(
        "typing_accompaniment",
        serde_json::Value::Bool(settings.typing_accompaniment),
    );
    store.set(
        "workspace_awareness",
        serde_json::Value::Bool(settings.workspace_awareness),
    );
    store.set(
        "daily_routine_enabled",
        serde_json::Value::Bool(settings.daily_routine_enabled),
    );
    store.set("quiet_mode", serde_json::Value::Bool(settings.quiet_mode));
}

pub(super) fn convert_activity_summary(snapshot: &ActivitySummarySnapshot) -> PetActivitySummary {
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

pub(super) fn pet_settings_placement() -> SettingsPlacement {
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

pub(super) fn register_pet_settings_sections(registrar: &mut PluginRegistrar<'_>) {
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

use super::*;
use githunk_pet::PetAccessory;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

fn patterns(rules: &BranchGroupingRules) -> Vec<&str> {
    rules
        .rules()
        .iter()
        .map(|rule| rule.pattern.as_str())
        .collect()
}

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Self {
        static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);
        let id = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock is after the Unix epoch")
            .as_nanos();

        let path = std::env::temp_dir().join(format!(
            "githunk-settings-{}-{timestamp}-{id}",
            std::process::id()
        ));
        fs::create_dir(&path).expect("create test directory");
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0)
            && error.kind() != ErrorKind::NotFound
        {
            log::warn!(
                "Could not remove test directory {}: {error}",
                self.0.display()
            );
        }
    }
}

#[test]
fn default_path_uses_the_platform_settings_location() {
    #[cfg(target_os = "macos")]
    let expected = std::env::var_os("HOME")
        .map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("dev.GitHunk.GitHunk")
        })
        .unwrap_or_else(std::env::temp_dir)
        .join(FILE_NAME);
    #[cfg(target_os = "windows")]
    let expected = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("GitHunk")
        .join(FILE_NAME);
    #[cfg(all(unix, not(target_os = "macos")))]
    let expected = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".githunk"))
        .unwrap_or_else(std::env::temp_dir)
        .join(FILE_NAME);

    assert_eq!(default_path(), expected);
}

#[test]
fn defaults_and_preference_strings_are_stable() {
    let settings = AppSettings::default();
    assert_eq!(settings.version, 1);
    assert_eq!(settings.theme, ThemePreference::System);
    assert_eq!(settings.language, LanguagePreference::Auto);
    assert_eq!(patterns(&settings.branch_grouping_separator), ["/"]);

    for (preference, value) in [
        (ThemePreference::System, "system"),
        (ThemePreference::Light, "light"),
        (ThemePreference::Dark, "dark"),
    ] {
        assert_eq!(preference.as_str(), value);
        assert_eq!(ThemePreference::from_str(value), preference);
    }

    for (preference, value) in [
        (LanguagePreference::Auto, "auto"),
        (LanguagePreference::SimplifiedChinese, "zh-CN"),
        (LanguagePreference::English, "en"),
    ] {
        assert_eq!(preference.as_str(), value);
        assert_eq!(LanguagePreference::from_str(value), preference);
    }

    assert_eq!(
        ThemePreference::from_str("unknown"),
        ThemePreference::System
    );
    assert_eq!(
        LanguagePreference::from_str("unknown"),
        LanguagePreference::Auto
    );
}

#[test]
fn three_theme_and_language_preferences_round_trip() {
    let directory = TestDirectory::new();
    let path = directory.path("settings.json");

    for _ in 0..3 {
        for theme in [
            ThemePreference::System,
            ThemePreference::Light,
            ThemePreference::Dark,
        ] {
            for language in [
                LanguagePreference::Auto,
                LanguagePreference::SimplifiedChinese,
                LanguagePreference::English,
            ] {
                let settings = AppSettings {
                    version: 1,
                    theme,
                    language,
                    branch_grouping_separator: BranchGroupingRules::literal(
                        if language == LanguagePreference::English {
                            "::"
                        } else {
                            ""
                        },
                    ),
                    custom_commands: Vec::new(),
                    diff_mode: DiffMode::Split,
                    diff_split_ratio: None,
                    diff_full_context: false,
                    diff_inline_mode: DiffInlineMode::Words,
                    diff_markdown_preview: false,
                    conflict_view_mode: ConflictViewMode::default(),
                    conflict_show_base: false,
                    pull_action: PullAction::default(),
                    open_in_app: None,
                    dock: DockSettings::default(),
                    commit_graph_column_widths: None,
                    commit_graph_column_order: None,
                    commit_graph_hidden_columns: Vec::new(),
                    activity: ActivitySettings::default(),
                    command_palette_mru: Vec::new(),
                    log_retention_days: None,
                    highlight_commit_chain: false,
                    auto_refresh_interval_secs: default_auto_refresh_interval_secs(),
                    tab_bar_display_mode: TabBarDisplayMode::default(),
                    pet: PetSettings::default(),
                    ui_zoom: UI_ZOOM_DEFAULT,
                    code_diff_font_size: CODE_DIFF_FONT_SIZE_DEFAULT,
                    window_bounds: None,
                };
                save(&path, &settings).expect("save settings");
                assert_eq!(AppSettings::load(&path), settings);

                let json: serde_json::Value =
                    serde_json::from_slice(&fs::read(&path).expect("read settings"))
                        .expect("parse saved settings");
                assert_eq!(json["theme"], theme.as_str());
                assert_eq!(json["language"], language.as_str());
                assert_eq!(
                    json["branch_grouping_rules"],
                    serde_json::to_value(settings.branch_grouping_separator.rules())
                        .expect("serialize grouping rules")
                );
                assert!(json.get("branch_grouping_separator").is_none());
            }
        }
    }
}

#[test]
fn missing_and_unknown_fields_are_compatible() {
    let directory = TestDirectory::new();
    let path = directory.path("settings.json");

    fs::write(&path, br#"{"theme":"dark","future_field":true}"#).expect("write settings");
    let settings = AppSettings::load(&path);
    assert_eq!(settings.version, 1);
    assert_eq!(settings.theme, ThemePreference::Dark);
    assert_eq!(settings.language, LanguagePreference::Auto);
    assert_eq!(patterns(&settings.branch_grouping_separator), ["/"]);

    fs::write(&path, br#"{"language":"en"}"#).expect("write settings");
    let settings = AppSettings::load(&path);
    assert_eq!(settings.version, 1);
    assert_eq!(settings.theme, ThemePreference::System);
    assert_eq!(settings.language, LanguagePreference::English);

    fs::write(&path, b"{}").expect("write settings");
    assert_eq!(AppSettings::load(&path), AppSettings::default());
}

#[test]
fn corrupt_json_falls_back_to_defaults() {
    let directory = TestDirectory::new();
    let path = directory.path("settings.json");
    fs::write(&path, b"{not valid json").expect("write settings");

    assert_eq!(AppSettings::load(&path), AppSettings::default());
}

#[test]
fn unknown_preferences_fall_back_independently() {
    let directory = TestDirectory::new();
    let path = directory.path("settings.json");

    fs::write(&path, br#"{"version":1,"theme":"sepia","language":"en"}"#).expect("write settings");
    let settings = AppSettings::load(&path);
    assert_eq!(settings.theme, ThemePreference::System);
    assert_eq!(settings.language, LanguagePreference::English);

    fs::write(&path, br#"{"version":1,"theme":"dark","language":"fr"}"#).expect("write settings");
    let settings = AppSettings::load(&path);
    assert_eq!(settings.theme, ThemePreference::Dark);
    assert_eq!(settings.language, LanguagePreference::Auto);
    assert_eq!(patterns(&settings.branch_grouping_separator), ["/"]);

    fs::write(&path, br#"{"theme":null,"language":42}"#).expect("write settings");
    assert_eq!(AppSettings::load(&path), AppSettings::default());
}

#[test]
fn save_creates_parent_directories_and_leaves_no_temporary_files() {
    let directory = TestDirectory::new();
    let path = directory.path("nested/config/settings.json");
    let settings = AppSettings {
        version: 1,
        theme: ThemePreference::Dark,
        language: LanguagePreference::SimplifiedChinese,
        branch_grouping_separator: BranchGroupingRules::literal("::"),
        custom_commands: Vec::new(),
        diff_mode: DiffMode::Unified,
        diff_split_ratio: None,
        diff_full_context: false,
        diff_inline_mode: DiffInlineMode::Words,
        diff_markdown_preview: false,
        conflict_view_mode: ConflictViewMode::default(),
        conflict_show_base: false,
        pull_action: PullAction::default(),
        open_in_app: None,
        dock: DockSettings::default(),
        commit_graph_column_widths: None,
        commit_graph_column_order: None,
        commit_graph_hidden_columns: Vec::new(),
        activity: ActivitySettings::default(),
        command_palette_mru: Vec::new(),
        log_retention_days: None,
        highlight_commit_chain: false,
        auto_refresh_interval_secs: default_auto_refresh_interval_secs(),
        tab_bar_display_mode: TabBarDisplayMode::default(),
        pet: PetSettings::default(),
        ui_zoom: UI_ZOOM_DEFAULT,
        code_diff_font_size: CODE_DIFF_FONT_SIZE_DEFAULT,
        window_bounds: None,
    };

    save(&path, &settings).expect("save settings");
    save(&path, &AppSettings::default()).expect("replace settings");

    assert_eq!(AppSettings::load(&path), AppSettings::default());
    let entries: Vec<_> = fs::read_dir(path.parent().expect("settings parent"))
        .expect("read settings directory")
        .map(|entry| entry.expect("read directory entry").file_name())
        .collect();
    assert_eq!(entries, vec![std::ffi::OsString::from(FILE_NAME)]);
}

#[test]
fn failed_save_cleans_up_its_temporary_file() {
    let directory = TestDirectory::new();
    let path = directory.path("settings.json");
    fs::create_dir(&path).expect("create destination directory");

    assert!(save(&path, &AppSettings::default()).is_err());
    let entries: Vec<_> = fs::read_dir(&directory.0)
        .expect("read test directory")
        .map(|entry| entry.expect("read directory entry").file_name())
        .collect();
    assert_eq!(entries, vec![std::ffi::OsString::from(FILE_NAME)]);
}

#[test]
fn grouping_rules_round_trip() {
    let directory = TestDirectory::new();
    let path = directory.path("settings.json");
    fs::write(
        &path,
        br#"{"branch_grouping_rules":[{"id":"first","pattern":"/"},{"id":"second","pattern":"::"}]}"#,
    )
    .expect("write settings");
    let mut settings = AppSettings::load(&path);
    assert_eq!(patterns(&settings.branch_grouping_separator), ["/", "::"]);

    let id = settings.branch_grouping_separator.add_rule();
    assert!(
        settings
            .branch_grouping_separator
            .set_pattern(&id, "[-_.]+".to_owned())
    );
    save(&path, &settings).expect("save settings");
    let loaded = AppSettings::load(&path);
    assert_eq!(loaded, settings);
    assert_eq!(
        patterns(&loaded.branch_grouping_separator),
        ["/", "::", "[-_.]+"]
    );

    let json: serde_json::Value = serde_json::from_slice(&fs::read(&path).expect("read settings"))
        .expect("parse saved settings");
    assert!(json.get("branch_grouping_rules").is_some());
    assert!(json.get("branch_grouping_separator").is_none());
}

#[test]
fn grouping_rule_edits_validate_and_invalidate_the_cache_key() {
    let mut rules = BranchGroupingRules::from_rules(vec![
        BranchGroupingRule {
            id: "first".to_owned(),
            pattern: "/".to_owned(),
        },
        BranchGroupingRule {
            id: "second".to_owned(),
            pattern: String::new(),
        },
    ]);
    let initial_key = rules.cache_key().to_owned();
    assert_eq!(rules.error("first"), None);
    assert_eq!(rules.error("second"), None);

    assert!(!rules.set_pattern("first", "/".to_owned()));
    assert!(!rules.set_pattern("missing", "::".to_owned()));
    assert_eq!(rules.cache_key(), initial_key);

    assert!(rules.set_pattern("first", "::".to_owned()));
    let edited_key = rules.cache_key().to_owned();
    assert_ne!(edited_key, initial_key);
    assert!(edited_key.starts_with(GROUPING_CACHE_PREFIX));

    assert!(rules.set_pattern("first", "[".to_owned()));
    assert!(rules.error("first").is_some());
    assert_eq!(rules.error("second"), None);
    let invalid_key = rules.cache_key().to_owned();
    assert_ne!(invalid_key, edited_key);

    let added_id = rules.add_rule();
    assert_eq!(rules.rules().len(), 3);
    let added_key = rules.cache_key().to_owned();
    assert_ne!(added_key, invalid_key);
    assert!(rules.remove_rule(&added_id));
    assert!(!rules.remove_rule(&added_id));
    assert_eq!(rules.rules().len(), 2);
    assert_ne!(rules.cache_key(), added_key);
    assert_ne!(rules.cache_key(), initial_key);
}

#[test]
fn diff_mode_round_trips_and_unknown_values_fall_back() {
    let directory = TestDirectory::new();
    let path = directory.path("settings.json");

    let mut settings = AppSettings::default();
    assert_eq!(settings.diff_mode, DiffMode::Unified);
    save(&path, &settings).expect("save default settings");
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&path).expect("read settings"))
        .expect("parse saved settings");
    assert_eq!(json["diff_mode"], "unified");

    settings.diff_mode = DiffMode::Split;
    save(&path, &settings).expect("save split mode");
    assert_eq!(AppSettings::load(&path).diff_mode, DiffMode::Split);

    fs::write(&path, br#"{"theme":"dark","diff_mode":"sideways"}"#).expect("write settings");
    let loaded = AppSettings::load(&path);
    assert_eq!(loaded.diff_mode, DiffMode::Unified);
    assert_eq!(loaded.theme, ThemePreference::Dark);
}

#[test]
fn custom_commands_round_trip_and_legacy_json_are_compatible() {
    let directory = TestDirectory::new();
    let path = directory.path("settings.json");
    fs::write(&path, br#"{"theme":"dark"}"#).expect("write legacy settings");
    assert!(AppSettings::load(&path).custom_commands.is_empty());

    let expected = AppSettings {
        version: SETTINGS_VERSION,
        theme: ThemePreference::Light,
        language: LanguagePreference::English,
        branch_grouping_separator: BranchGroupingRules::default(),
        custom_commands: vec![
            CustomCommand {
                id: "first".into(),
                name: "Open file".into(),
                program: "/usr/bin/true".into(),
                args: "\"{file}\" {short_commit}".into(),
                confirm_before_run: false,
            },
            CustomCommand {
                id: "second".into(),
                name: "Log commit".into(),
                program: "/usr/bin/echo".into(),
                args: "{commit} {{literal}}".into(),
                confirm_before_run: true,
            },
        ],
        diff_mode: DiffMode::Split,
        diff_split_ratio: None,
        diff_full_context: false,
        diff_inline_mode: DiffInlineMode::Words,
        diff_markdown_preview: false,
        conflict_view_mode: ConflictViewMode::default(),
        conflict_show_base: false,
        pull_action: PullAction::default(),
        open_in_app: None,
        dock: DockSettings::default(),
        commit_graph_column_widths: None,
        commit_graph_column_order: None,
        commit_graph_hidden_columns: Vec::new(),
        activity: ActivitySettings::default(),
        command_palette_mru: Vec::new(),
        log_retention_days: None,
        highlight_commit_chain: false,
        auto_refresh_interval_secs: default_auto_refresh_interval_secs(),
        tab_bar_display_mode: TabBarDisplayMode::default(),
        pet: PetSettings::default(),
        ui_zoom: UI_ZOOM_DEFAULT,
        code_diff_font_size: CODE_DIFF_FONT_SIZE_DEFAULT,
        window_bounds: None,
    };
    save(&path, &expected).expect("save custom commands");
    let loaded = AppSettings::load(&path);
    assert_eq!(loaded, expected);
    assert_eq!(
        loaded
            .custom_commands
            .iter()
            .map(|command| command.id.as_str())
            .collect::<Vec<_>>(),
        ["first", "second"]
    );
}

#[test]
fn dock_settings_round_trip_and_sanitize_invalid_values() {
    let directory = TestDirectory::new();
    let path = directory.path("settings.json");

    let settings = AppSettings {
        dock: DockSettings {
            left_width: Some(312.5),
            left_collapsed: true,
            sidebar_panel: SidebarPanel::FileTree,
            right_width: Some(340.0),
            right_collapsed: true,
            bottom_height: Some(680.0),
            bottom_open: false,
            bottom_minimized: false,
            bottom_tab: BottomPanelTab::Terminal,
            commit_box_height: Some(220.0),
            commit_box_collapsed: false,
            file_tree_expanded_items: Some(vec![
                "group:unstaged".to_owned(),
                "dir:unstaged:src".to_owned(),
            ]),
        },
        ..AppSettings::default()
    };
    save(&path, &settings).expect("save dock settings");
    assert_eq!(AppSettings::load(&path), settings);

    let json: serde_json::Value = serde_json::from_slice(&fs::read(&path).expect("read settings"))
        .expect("parse saved settings");
    assert!(json["dock"].get("bottom_open").is_none());
    assert!(json["dock"].get("bottom_minimized").is_none());
    assert!(json["dock"].get("commit_box_collapsed").is_none());

    let raw = r#"{"dock":{"left_width":-10,"right_width":0,"bottom_height":520.5,"bottom_open":true,"bottom_tab":"unknown","commit_box_height":-5}}"#;
    fs::write(&path, raw.as_bytes()).expect("write dock settings");
    let loaded = AppSettings::load(&path);
    assert_eq!(loaded.dock.left_width, None);
    assert_eq!(loaded.dock.right_width, None);
    assert_eq!(loaded.dock.bottom_height, Some(520.5));
    assert!(loaded.dock.bottom_open);
    assert_eq!(loaded.dock.bottom_tab, BottomPanelTab::RepoLog);
    assert_eq!(loaded.dock.commit_box_height, None);
}

#[test]
fn commit_graph_column_widths_round_trip_and_sanitize_invalid_values() {
    let directory = TestDirectory::new();
    let path = directory.path("settings.json");

    let widths = [210.0, 280.0, 0.0, 88.0, 112.0, 64.0];
    let settings = AppSettings {
        commit_graph_column_widths: Some(widths),
        ..AppSettings::default()
    };
    save(&path, &settings).expect("save column widths");
    assert_eq!(
        AppSettings::load(&path).commit_graph_column_widths,
        Some(widths)
    );

    fs::write(
        &path,
        br#"{"commit_graph_column_widths":[176,0,0,80,100,52]}"#,
    )
    .expect("write invalid column widths");
    assert_eq!(AppSettings::load(&path).commit_graph_column_widths, None);
}

#[test]
fn commit_graph_column_order_and_hidden_columns_round_trip_and_sanitize() {
    use crate::CommitGraphColumn;

    let directory = TestDirectory::new();
    let path = directory.path("settings.json");

    let order = [
        CommitGraphColumn::Graph,
        CommitGraphColumn::Ref,
        CommitGraphColumn::Description,
        CommitGraphColumn::Author,
        CommitGraphColumn::Date,
        CommitGraphColumn::Commit,
    ];
    let hidden = vec![CommitGraphColumn::Date, CommitGraphColumn::Commit];
    let settings = AppSettings {
        commit_graph_column_order: Some(order),
        commit_graph_hidden_columns: hidden.clone(),
        ..AppSettings::default()
    };
    save(&path, &settings).expect("save column layout");
    let loaded = AppSettings::load(&path);
    assert_eq!(loaded.commit_graph_column_order, Some(order));
    assert_eq!(loaded.commit_graph_hidden_columns, hidden);

    fs::write(
        &path,
        br#"{"commit_graph_column_order":["commit","unknown","commit","ref"],"commit_graph_hidden_columns":["description","author","author","invalid"]}"#,
    )
    .expect("write partial column layout");
    let sanitized = AppSettings::load(&path);
    assert_eq!(
        sanitized.commit_graph_column_order,
        Some([
            CommitGraphColumn::Commit,
            CommitGraphColumn::Ref,
            CommitGraphColumn::Graph,
            CommitGraphColumn::Description,
            CommitGraphColumn::Date,
            CommitGraphColumn::Author,
        ])
    );
    assert_eq!(
        sanitized.commit_graph_hidden_columns,
        vec![CommitGraphColumn::Author]
    );
}

#[test]
fn pull_action_round_trips_and_unknown_values_fall_back() {
    let directory = TestDirectory::new();
    let path = directory.path("settings.json");

    assert_eq!(
        AppSettings::default().pull_action,
        PullAction::FastForwardIfPossible
    );
    for action in PullAction::ALL {
        let settings = AppSettings {
            pull_action: action,
            ..AppSettings::default()
        };
        save(&path, &settings).expect("save pull action");
        assert_eq!(AppSettings::load(&path).pull_action, action);
    }

    fs::write(&path, br#"{"pull_action":"unknown_mode"}"#).expect("write unknown pull action");
    assert_eq!(
        AppSettings::load(&path).pull_action,
        PullAction::FastForwardIfPossible
    );
}

#[test]
fn activity_settings_deserialize_with_defaults_and_round_trip() {
    let directory = TestDirectory::new();
    let path = directory.path("settings.json");

    // Existing JSON without `"activity"` must preserve defaults.
    fs::write(&path, br#"{"theme":"dark","language":"zh-CN"}"#).expect("write legacy settings");
    let legacy = AppSettings::load(&path);
    assert_eq!(
        legacy.activity.branch_scope,
        ActivityBranchScopePreference::LocalBranchesAndHead
    );
    assert!(!legacy.activity.include_merges);
    assert!(legacy.activity.use_mailmap);
    assert_eq!(legacy.activity.large_commit_threshold, 500);
    assert!(legacy.activity.author_alias_groups.is_empty());
    assert_eq!(legacy.activity.sidebar_width, None);
    assert!(!legacy.activity.sidebar_collapsed);

    let expected = AppSettings {
        activity: ActivitySettings {
            branch_scope: ActivityBranchScopePreference::AllRefs,
            include_merges: true,
            week_start: ActivityWeekStartPreference::Monday,
            date_basis: ActivityDateBasisPreference::CommitterDate,
            use_mailmap: false,
            large_commit_threshold: 1000,
            author_alias_groups: vec![AuthorAliasGroup {
                id: "g1".to_owned(),
                display_name: "Jarven".to_owned(),
                emails: vec![
                    "work@example.com".to_owned(),
                    "personal@example.com".to_owned(),
                ],
            }],
            report_column_widths: Some([220.0, 90.0, 128.0, 72.0, 80.0, 84.0, 96.0, 112.0, 92.0]),
            sidebar_width: Some(280.0),
            sidebar_collapsed: true,
        },
        ..AppSettings::default()
    };
    save(&path, &expected).expect("save activity settings");
    let loaded = AppSettings::load(&path);
    assert_eq!(loaded, expected);
}

#[test]
fn log_retention_days_round_trips_and_sanitizes_zero() {
    let directory = TestDirectory::new();
    let path = directory.path("settings.json");

    let expected = AppSettings {
        log_retention_days: Some(30),
        ..AppSettings::default()
    };
    save(&path, &expected).expect("save log retention");
    assert_eq!(AppSettings::load(&path).log_retention_days, Some(30));

    fs::write(&path, r#"{"version":1,"log_retention_days":0}"#).expect("write zero retention");
    assert_eq!(AppSettings::load(&path).log_retention_days, None);
}

#[test]
fn auto_refresh_interval_secs_round_trips_and_sanitizes_zero() {
    let directory = TestDirectory::new();
    let path = directory.path("settings.json");

    assert_eq!(
        AppSettings::default().auto_refresh_interval_secs,
        Some(DEFAULT_AUTO_REFRESH_INTERVAL_SECS)
    );

    let disabled = AppSettings {
        auto_refresh_interval_secs: None,
        ..AppSettings::default()
    };
    save(&path, &disabled).expect("save disabled auto refresh");
    assert_eq!(AppSettings::load(&path).auto_refresh_interval_secs, None);

    let custom = AppSettings {
        auto_refresh_interval_secs: Some(300),
        ..AppSettings::default()
    };
    save(&path, &custom).expect("save 300s auto refresh");
    assert_eq!(
        AppSettings::load(&path).auto_refresh_interval_secs,
        Some(300)
    );

    fs::write(&path, r#"{"version":1,"auto_refresh_interval_secs":0}"#)
        .expect("write zero auto refresh");
    assert_eq!(AppSettings::load(&path).auto_refresh_interval_secs, None);
}

#[test]
fn diff_inline_mode_persists_all_three_modes_and_migrates_legacy_bool() {
    let directory = TestDirectory::new();
    let path = directory.path("settings.json");

    for mode in [
        DiffInlineMode::Words,
        DiffInlineMode::Characters,
        DiffInlineMode::WholeLines,
    ] {
        let expected = AppSettings {
            diff_inline_mode: mode,
            ..AppSettings::default()
        };
        save(&path, &expected).expect("save diff_inline_mode");
        assert_eq!(AppSettings::load(&path).diff_inline_mode, mode);
    }

    assert_eq!(
        DiffInlineMode::Words.to_inline_unit(),
        Some(gpui_kit::component::diff::DiffInlineUnit::Word)
    );
    assert_eq!(
        DiffInlineMode::Characters.to_inline_unit(),
        Some(gpui_kit::component::diff::DiffInlineUnit::Character)
    );
    assert_eq!(DiffInlineMode::WholeLines.to_inline_unit(), None);

    fs::write(&path, r#"{"version":1,"diff_char_inline":true}"#).expect("write legacy bool");
    assert_eq!(
        AppSettings::load(&path).diff_inline_mode,
        DiffInlineMode::Characters
    );
}

#[test]
fn ui_zoom_steps_sanitization_and_round_trip() {
    let directory = TestDirectory::new();
    let path = directory.path("settings.json");

    assert_eq!(sanitize_ui_zoom(f32::NAN), UI_ZOOM_DEFAULT);
    assert_eq!(sanitize_ui_zoom(f32::INFINITY), UI_ZOOM_DEFAULT);
    assert_eq!(sanitize_ui_zoom(0.1), UI_ZOOM_MIN);
    assert_eq!(sanitize_ui_zoom(5.0), UI_ZOOM_MAX);
    assert_eq!(ui_zoom_percent(1.25), 125);
    assert!(is_default_ui_zoom(&1.0));
    assert!(!is_default_ui_zoom(&1.1));

    assert_eq!(ui_zoom_step_in(1.0), 1.1);
    assert_eq!(ui_zoom_step_in(1.1), 1.25);
    assert_eq!(ui_zoom_step_in(UI_ZOOM_MAX), UI_ZOOM_MAX);
    assert_eq!(ui_zoom_step_out(1.0), 0.9);
    assert_eq!(ui_zoom_step_out(0.9), 0.8);
    assert_eq!(ui_zoom_step_out(UI_ZOOM_MIN), UI_ZOOM_MIN);

    let settings = AppSettings {
        ui_zoom: 1.25,
        ..AppSettings::default()
    };
    save(&path, &settings).expect("save ui_zoom");
    assert_eq!(AppSettings::load(&path).ui_zoom, 1.25);

    fs::write(&path, r#"{"version":1,"ui_zoom":9.5}"#).expect("write out-of-range ui_zoom");
    assert_eq!(AppSettings::load(&path).ui_zoom, UI_ZOOM_MAX);
}

#[test]
fn code_diff_font_size_sanitization_steps_and_round_trip() {
    let directory = TestDirectory::new();
    let path = directory.path("settings.json");

    assert_eq!(
        sanitize_code_diff_font_size(f32::NAN),
        CODE_DIFF_FONT_SIZE_DEFAULT
    );
    assert_eq!(
        sanitize_code_diff_font_size(f32::INFINITY),
        CODE_DIFF_FONT_SIZE_DEFAULT
    );
    assert_eq!(sanitize_code_diff_font_size(4.0), CODE_DIFF_FONT_SIZE_MIN);
    assert_eq!(sanitize_code_diff_font_size(40.0), CODE_DIFF_FONT_SIZE_MAX);
    assert_eq!(sanitize_code_diff_font_size(15.6), 16.0);
    assert!(is_default_code_diff_font_size(&CODE_DIFF_FONT_SIZE_DEFAULT));
    assert!(!is_default_code_diff_font_size(&16.0));

    assert_eq!(code_diff_font_size_step_in(14.0), 15.0);
    assert_eq!(
        code_diff_font_size_step_in(CODE_DIFF_FONT_SIZE_MAX),
        CODE_DIFF_FONT_SIZE_MAX
    );
    assert_eq!(code_diff_font_size_step_out(14.0), 13.0);
    assert_eq!(
        code_diff_font_size_step_out(CODE_DIFF_FONT_SIZE_MIN),
        CODE_DIFF_FONT_SIZE_MIN
    );

    let settings = AppSettings {
        code_diff_font_size: 18.0,
        ..AppSettings::default()
    };
    save(&path, &settings).expect("save code_diff_font_size");
    assert_eq!(AppSettings::load(&path).code_diff_font_size, 18.0);

    fs::write(&path, r#"{"version":1,"code_diff_font_size":99.0}"#)
        .expect("write out-of-range code_diff_font_size");
    assert_eq!(
        AppSettings::load(&path).code_diff_font_size,
        CODE_DIFF_FONT_SIZE_MAX
    );
}

#[test]
fn pet_settings_round_trip() {
    let directory = TestDirectory::new();
    let path = directory.path("settings.json");

    let mut expected = AppSettings::default();
    expected.pet.species = PetSpecies::Dog;
    expected.pet.nickname = "Biscuit".to_owned();
    expected.pet.habitat = PetHabitatMode::FreeRoam;
    expected.pet.roam_pos = (0.42, 0.73);
    expected.pet.allow_wander = false;
    expected.pet.wander_zone = PetWanderZone::FullWindow;
    expected.pet.activity_scope = PetActivityScope::CurrentRepository;
    expected.pet.weekend_streak_freeze = false;
    expected.pet.unlocked_accessories = vec![PetAccessory::Scarf];
    expected.pet.accessory = Some(PetAccessory::Scarf);
    save(&path, &expected).expect("save pet settings");
    assert_eq!(AppSettings::load(&path), expected);
}

#[test]
fn saved_window_bounds_round_trips_and_rejects_invalid_geometry() {
    let directory = TestDirectory::new();
    let path = directory.path("settings.json");
    let expected = AppSettings {
        window_bounds: Some(SavedWindowBounds {
            x: -1400.0,
            y: 80.0,
            width: 1440.0,
            height: 900.0,
            maximized: false,
        }),
        ..AppSettings::default()
    };
    save(&path, &expected).expect("save window_bounds");
    assert_eq!(
        AppSettings::load(&path).window_bounds,
        expected.window_bounds
    );

    fs::write(
        &path,
        r#"{"version":1,"window_bounds":{"x":0,"y":0,"width":50,"height":50}}"#,
    )
    .expect("write too-small window_bounds");
    assert_eq!(AppSettings::load(&path).window_bounds, None);
}

#[test]
fn highlight_commit_chain_defaults_off_and_round_trips() {
    let dir = TestDirectory::new();
    let path = dir.0.join("settings.json");

    let defaults = AppSettings::default();
    assert!(!defaults.highlight_commit_chain);

    let mut enabled = AppSettings::default();
    enabled.highlight_commit_chain = true;
    save(&path, &enabled).expect("save settings");

    let loaded = AppSettings::load(&path);
    assert!(loaded.highlight_commit_chain);
}

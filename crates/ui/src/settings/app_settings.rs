use crate::BottomPanelTab;
use githunk_diff::DiffMode;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
#[cfg(not(target_family = "wasm"))]
use std::fs;
use std::io;
#[cfg(not(target_family = "wasm"))]
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::*;

pub const DEFAULT_DIFF_SPLIT_RATIO: f32 = 0.5;
pub const DIFF_SPLIT_RATIO_MIN: f32 = 0.15;
pub const DIFF_SPLIT_RATIO_MAX: f32 = 0.85;

pub const UI_ZOOM_MIN: f32 = 0.75;
pub const UI_ZOOM_MAX: f32 = 2.0;
pub const UI_ZOOM_DEFAULT: f32 = 1.0;
pub const UI_ZOOM_STEPS: &[f32] = &[0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];

pub fn default_ui_zoom() -> f32 {
    UI_ZOOM_DEFAULT
}

pub fn sanitize_ui_zoom(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(UI_ZOOM_MIN, UI_ZOOM_MAX)
    } else {
        UI_ZOOM_DEFAULT
    }
}

pub fn ui_zoom_step_in(current: f32) -> f32 {
    let current = sanitize_ui_zoom(current);
    UI_ZOOM_STEPS
        .iter()
        .copied()
        .find(|&step| step > current + 0.005)
        .unwrap_or(UI_ZOOM_MAX)
}

pub fn ui_zoom_step_out(current: f32) -> f32 {
    let current = sanitize_ui_zoom(current);
    UI_ZOOM_STEPS
        .iter()
        .rev()
        .copied()
        .find(|&step| step < current - 0.005)
        .unwrap_or(UI_ZOOM_MIN)
}

pub fn ui_zoom_percent(scale: f32) -> u32 {
    (sanitize_ui_zoom(scale) * 100.0).round() as u32
}

pub(super) fn is_default_ui_zoom(value: &f32) -> bool {
    (*value - UI_ZOOM_DEFAULT).abs() < 0.001
}

pub const CODE_DIFF_FONT_SIZE_MIN: f32 = 10.0;
pub const CODE_DIFF_FONT_SIZE_MAX: f32 = 24.0;
pub const CODE_DIFF_FONT_SIZE_DEFAULT: f32 = 14.0;
pub const CODE_DIFF_FONT_SIZE_STEP: f32 = 1.0;

pub fn default_code_diff_font_size() -> f32 {
    CODE_DIFF_FONT_SIZE_DEFAULT
}

pub fn sanitize_code_diff_font_size(value: f32) -> f32 {
    if value.is_finite() {
        value
            .round()
            .clamp(CODE_DIFF_FONT_SIZE_MIN, CODE_DIFF_FONT_SIZE_MAX)
    } else {
        CODE_DIFF_FONT_SIZE_DEFAULT
    }
}

pub fn code_diff_font_size_step_in(current: f32) -> f32 {
    sanitize_code_diff_font_size(sanitize_code_diff_font_size(current) + CODE_DIFF_FONT_SIZE_STEP)
}

pub fn code_diff_font_size_step_out(current: f32) -> f32 {
    sanitize_code_diff_font_size(sanitize_code_diff_font_size(current) - CODE_DIFF_FONT_SIZE_STEP)
}

pub fn is_default_code_diff_font_size(value: &f32) -> bool {
    (*value - CODE_DIFF_FONT_SIZE_DEFAULT).abs() < 0.001
}

pub const CODE_FONT_FAMILY_DEFAULT: &str = crate::fonts::DEFAULT_CODE_FONT_FAMILY;

pub fn default_code_font_family() -> String {
    CODE_FONT_FAMILY_DEFAULT.to_owned()
}

pub fn sanitize_code_font_family(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        CODE_FONT_FAMILY_DEFAULT.to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub fn is_default_code_font_family(value: &str) -> bool {
    value.trim() == CODE_FONT_FAMILY_DEFAULT
}

pub use githunk_diff::ConflictViewMode;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiffInlineMode {
    #[default]
    Words,
    Characters,
    WholeLines,
}

impl DiffInlineMode {
    pub fn from_wire(value: Option<&str>) -> Self {
        match value {
            Some("words") => Self::Words,
            Some("characters") => Self::Characters,
            Some("whole-lines") => Self::WholeLines,
            _ => Self::Words,
        }
    }

    pub fn to_inline_unit(self) -> Option<githunk_diff::DiffInlineUnit> {
        match self {
            Self::Words => Some(githunk_diff::DiffInlineUnit::Word),
            Self::Characters => Some(githunk_diff::DiffInlineUnit::Character),
            Self::WholeLines => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabBarDisplayMode {
    #[default]
    WorkspaceGroups,
    Flat,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BranchViewMode {
    #[default]
    Tree,
    List,
}

impl BranchViewMode {
    pub const fn toggled(self) -> Self {
        match self {
            Self::Tree => Self::List,
            Self::List => Self::Tree,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BranchSortOrder {
    #[default]
    NameAsc,
    NameDesc,
    RecentFirst,
    OldestFirst,
}

impl BranchSortOrder {
    pub const ALL: [Self; 4] = [
        Self::NameAsc,
        Self::NameDesc,
        Self::RecentFirst,
        Self::OldestFirst,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedWindowBounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub maximized: bool,
}

impl SavedWindowBounds {
    pub fn sanitized(self) -> Option<Self> {
        if !self.x.is_finite()
            || !self.y.is_finite()
            || !self.width.is_finite()
            || !self.height.is_finite()
        {
            return None;
        }
        if self.width < 200.0 || self.height < 200.0 {
            return None;
        }
        Some(Self {
            x: self.x.round(),
            y: self.y.round(),
            width: self.width.round(),
            height: self.height.round(),
            maximized: self.maximized,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AppSettings {
    #[serde(default = "settings_version")]
    pub version: u8,
    #[serde(default, deserialize_with = "deserialize_theme")]
    pub theme: ThemePreference,
    #[serde(default, deserialize_with = "deserialize_language")]
    pub language: LanguagePreference,
    #[serde(
        rename = "branch_grouping_rules",
        serialize_with = "serialize_branch_grouping_rules"
    )]
    pub branch_grouping_separator: BranchGroupingRules,
    /// How the diff viewer lays out its two sides. Saved so the choice outlives
    /// the window and the file the reader happened to toggle it on.
    #[serde(default, serialize_with = "serialize_diff_mode")]
    pub diff_mode: DiffMode,
    #[serde(default)]
    pub conflict_view_mode: ConflictViewMode,
    #[serde(default)]
    pub conflict_show_base: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_split_ratio: Option<f32>,
    #[serde(default)]
    pub diff_full_context: bool,
    #[serde(default)]
    pub diff_multi_file: bool,
    #[serde(default)]
    pub diff_inline_mode: DiffInlineMode,
    #[serde(default)]
    pub diff_markdown_preview: bool,
    #[serde(default)]
    pub pull_action: PullAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_in_app: Option<String>,
    #[serde(default)]
    pub dock: DockSettings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_graph_column_widths: Option<[f32; 6]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_graph_column_order: Option<[crate::CommitGraphColumn; 6]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commit_graph_hidden_columns: Vec<crate::CommitGraphColumn>,
    #[serde(default)]
    pub highlight_commit_chain: bool,
    #[serde(default = "default_true")]
    pub inline_blame_enabled: bool,
    #[serde(default = "default_true")]
    pub graph_show_author_avatars: bool,
    #[serde(default)]
    pub launch_at_login: bool,
    #[serde(default)]
    pub silent_start: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub global_hotkey: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub command_palette_mru: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_retention_days: Option<u32>,
    #[serde(default = "default_auto_refresh_interval_secs")]
    pub auto_refresh_interval_secs: Option<u32>,
    #[serde(default)]
    pub tab_bar_display_mode: TabBarDisplayMode,
    #[serde(default)]
    pub branch_view_mode: BranchViewMode,
    #[serde(default)]
    pub branch_sort_order: BranchSortOrder,
    #[serde(
        default = "default_ui_zoom",
        skip_serializing_if = "is_default_ui_zoom"
    )]
    pub ui_zoom: f32,
    #[serde(
        default = "default_code_diff_font_size",
        skip_serializing_if = "is_default_code_diff_font_size"
    )]
    pub code_diff_font_size: f32,
    #[serde(
        default = "default_code_font_family",
        skip_serializing_if = "is_default_code_font_family"
    )]
    pub code_font_family: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_bounds: Option<SavedWindowBounds>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_icon_theme: Option<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub disabled_plugins: std::collections::BTreeSet<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub plugins: std::collections::BTreeMap<String, serde_json::Value>,
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
pub(super) struct AppSettingsWire {
    #[serde(default = "settings_version")]
    version: u8,
    #[serde(default, deserialize_with = "deserialize_theme")]
    theme: ThemePreference,
    #[serde(default, deserialize_with = "deserialize_language")]
    language: LanguagePreference,
    branch_grouping_rules: Option<Vec<BranchGroupingRule>>,
    #[serde(default)]
    diff_mode: Option<String>,
    #[serde(default)]
    conflict_view_mode: Option<String>,
    #[serde(default)]
    conflict_show_base: bool,
    #[serde(default)]
    diff_split_ratio: Option<f32>,
    #[serde(default)]
    diff_full_context: bool,
    #[serde(default)]
    diff_inline_mode: Option<String>,
    #[serde(default)]
    diff_markdown_preview: bool,
    #[serde(default)]
    diff_multi_file: bool,
    #[serde(default)]
    pull_action: Option<String>,
    #[serde(default)]
    open_in_app: Option<String>,
    #[serde(default)]
    dock: DockSettings,
    #[serde(default)]
    commit_graph_column_widths: Option<[f32; 6]>,
    #[serde(default)]
    commit_graph_column_order: Option<Vec<String>>,
    #[serde(default)]
    commit_graph_hidden_columns: Vec<String>,
    #[serde(default)]
    highlight_commit_chain: bool,
    #[serde(default = "default_true")]
    inline_blame_enabled: bool,
    #[serde(default = "default_true")]
    graph_show_author_avatars: bool,
    #[serde(default)]
    launch_at_login: bool,
    #[serde(default)]
    silent_start: bool,
    #[serde(default)]
    global_hotkey: Option<String>,
    #[serde(default)]
    command_palette_mru: Vec<String>,
    #[serde(default)]
    log_retention_days: Option<u32>,
    #[serde(default = "default_auto_refresh_interval_secs")]
    auto_refresh_interval_secs: Option<u32>,
    #[serde(default)]
    tab_bar_display_mode: TabBarDisplayMode,
    #[serde(default)]
    branch_view_mode: BranchViewMode,
    #[serde(default)]
    branch_sort_order: BranchSortOrder,
    #[serde(default = "default_ui_zoom")]
    ui_zoom: f32,
    #[serde(default = "default_code_diff_font_size")]
    code_diff_font_size: f32,
    #[serde(default = "default_code_font_family")]
    code_font_family: String,
    #[serde(default)]
    window_bounds: Option<SavedWindowBounds>,
    #[serde(default)]
    file_icon_theme: Option<String>,
    #[serde(default)]
    disabled_plugins: std::collections::BTreeSet<String>,
    #[serde(default)]
    plugins: std::collections::BTreeMap<String, serde_json::Value>,
}

impl<'de> Deserialize<'de> for AppSettings {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let wire = AppSettingsWire::deserialize(deserializer)?;
        let branch_grouping_separator = wire
            .branch_grouping_rules
            .map(BranchGroupingRules::from_rules)
            .unwrap_or_default();
        let plugins = wire.plugins;
        Ok(Self {
            version: wire.version,
            theme: wire.theme,
            language: wire.language,
            branch_grouping_separator,
            diff_mode: diff_mode_from_wire(wire.diff_mode.as_deref()),
            conflict_view_mode: ConflictViewMode::from_wire(wire.conflict_view_mode.as_deref()),
            conflict_show_base: wire.conflict_show_base,
            diff_split_ratio: sanitize_diff_split_ratio(wire.diff_split_ratio),
            diff_full_context: wire.diff_full_context,
            diff_inline_mode: DiffInlineMode::from_wire(wire.diff_inline_mode.as_deref()),
            diff_markdown_preview: wire.diff_markdown_preview,
            diff_multi_file: wire.diff_multi_file,
            pull_action: wire
                .pull_action
                .as_deref()
                .map(PullAction::from_str)
                .unwrap_or_default(),
            open_in_app: wire.open_in_app.filter(|id| !id.trim().is_empty()),
            dock: wire.dock.sanitized(),
            commit_graph_column_widths: sanitize_column_widths(wire.commit_graph_column_widths),
            commit_graph_column_order: sanitize_column_order(wire.commit_graph_column_order),
            commit_graph_hidden_columns: sanitize_hidden_columns(wire.commit_graph_hidden_columns),
            highlight_commit_chain: wire.highlight_commit_chain,
            inline_blame_enabled: wire.inline_blame_enabled,
            graph_show_author_avatars: wire.graph_show_author_avatars,
            launch_at_login: wire.launch_at_login,
            silent_start: wire.silent_start,
            global_hotkey: wire
                .global_hotkey
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty()),
            command_palette_mru: wire
                .command_palette_mru
                .into_iter()
                .filter(|key| !key.trim().is_empty())
                .take(12)
                .collect(),
            log_retention_days: wire.log_retention_days.filter(|&days| days > 0),
            auto_refresh_interval_secs: wire.auto_refresh_interval_secs.filter(|&secs| secs > 0),
            tab_bar_display_mode: wire.tab_bar_display_mode,
            branch_view_mode: wire.branch_view_mode,
            branch_sort_order: wire.branch_sort_order,
            ui_zoom: sanitize_ui_zoom(wire.ui_zoom),
            code_diff_font_size: sanitize_code_diff_font_size(wire.code_diff_font_size),
            code_font_family: sanitize_code_font_family(&wire.code_font_family),
            window_bounds: wire.window_bounds.and_then(SavedWindowBounds::sanitized),
            file_icon_theme: wire
                .file_icon_theme
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty()),
            disabled_plugins: wire.disabled_plugins,
            plugins,
        })
    }
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            theme: ThemePreference::System,
            language: LanguagePreference::Auto,
            branch_grouping_separator: BranchGroupingRules::default(),
            diff_mode: DiffMode::Unified,
            conflict_view_mode: ConflictViewMode::Inline,
            conflict_show_base: false,
            diff_split_ratio: None,
            diff_full_context: false,
            diff_inline_mode: DiffInlineMode::default(),
            diff_markdown_preview: false,
            diff_multi_file: false,
            pull_action: PullAction::default(),
            open_in_app: None,
            dock: DockSettings::default(),
            commit_graph_column_widths: None,
            commit_graph_column_order: None,
            commit_graph_hidden_columns: Vec::new(),
            highlight_commit_chain: false,
            inline_blame_enabled: true,
            graph_show_author_avatars: true,
            launch_at_login: false,
            silent_start: false,
            global_hotkey: None,
            command_palette_mru: Vec::new(),
            log_retention_days: None,
            auto_refresh_interval_secs: default_auto_refresh_interval_secs(),
            tab_bar_display_mode: TabBarDisplayMode::default(),
            branch_view_mode: BranchViewMode::default(),
            branch_sort_order: BranchSortOrder::default(),
            ui_zoom: UI_ZOOM_DEFAULT,
            code_diff_font_size: CODE_DIFF_FONT_SIZE_DEFAULT,
            code_font_family: default_code_font_family(),
            window_bounds: None,
            file_icon_theme: None,
            disabled_plugins: std::collections::BTreeSet::new(),
            plugins: std::collections::BTreeMap::new(),
        }
    }
}

impl AppSettings {
    pub fn load(path: &Path) -> Self {
        #[cfg(target_family = "wasm")]
        {
            let _ = path;
            Self::default()
        }
        #[cfg(not(target_family = "wasm"))]
        {
            let text = match fs::read_to_string(path) {
                Ok(text) => text,
                Err(error) => {
                    if error.kind() != ErrorKind::NotFound {
                        log::warn!("Could not read {}: {error}", path.display());
                    }

                    return Self::default();
                }
            };

            match serde_json::from_str::<Self>(&text) {
                Ok(mut settings) => {
                    settings.version = SETTINGS_VERSION;
                    settings
                }
                Err(error) => {
                    log::warn!("Could not parse {}: {error}", path.display());
                    Self::default()
                }
            }
        }
    }
}

pub fn save(path: &Path, settings: &AppSettings) -> io::Result<()> {
    save_json(path, settings)
}

pub fn save_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let bytes = serde_json::to_vec(value)?;
    githunk_platform::write_atomic_bytes(path, &bytes)
}

pub fn default_path() -> PathBuf {
    githunk_platform::default_app_data_dir().join(FILE_NAME)
}

pub const DEFAULT_AUTO_REFRESH_INTERVAL_SECS: u32 = 300;

pub(super) fn default_auto_refresh_interval_secs() -> Option<u32> {
    Some(DEFAULT_AUTO_REFRESH_INTERVAL_SECS)
}

pub(super) fn settings_version() -> u8 {
    SETTINGS_VERSION
}

pub(super) fn deserialize_theme<'de, D>(deserializer: D) -> Result<ThemePreference, D::Error>
where
    D: Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value
        .as_str()
        .map(ThemePreference::from_str)
        .unwrap_or_else(|| {
            log::warn!("Unknown theme preference {value}; using system");
            ThemePreference::System
        }))
}

pub(super) fn deserialize_language<'de, D>(deserializer: D) -> Result<LanguagePreference, D::Error>
where
    D: Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value
        .as_str()
        .map(LanguagePreference::from_str)
        .unwrap_or_else(|| {
            log::warn!("Unknown language preference {value}; using auto");
            LanguagePreference::Auto
        }))
}

pub(super) fn serialize_diff_mode<S>(mode: &DiffMode, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    serializer.serialize_str(match mode {
        DiffMode::Split => "split",
        _ => "unified",
    })
}

pub(super) fn diff_mode_from_wire(value: Option<&str>) -> DiffMode {
    match value {
        Some("split") => DiffMode::Split,
        Some("unified") | None => DiffMode::Unified,
        Some(unknown) => {
            log::warn!("Unknown diff mode {unknown}; using unified");
            DiffMode::Unified
        }
    }
}

pub(super) fn sanitize_positive_f32(value: Option<f32>) -> Option<f32> {
    value.filter(|v| v.is_finite() && *v > 0.0)
}

pub(super) fn sanitize_diff_split_ratio(value: Option<f32>) -> Option<f32> {
    value
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(DIFF_SPLIT_RATIO_MIN, DIFF_SPLIT_RATIO_MAX))
}

pub(super) fn sanitize_column_widths(widths: Option<[f32; 6]>) -> Option<[f32; 6]> {
    let mut widths = widths?;
    let valid = widths.iter().enumerate().all(|(index, width)| {
        width.is_finite()
            && if index == crate::CommitGraphColumn::Description.index() {
                *width >= 0.0
            } else {
                *width > 0.0
            }
    });
    if !valid {
        return None;
    }
    widths[crate::CommitGraphColumn::Description.index()] = 0.0;
    Some(widths)
}

pub(super) fn sanitize_column_order(
    order: Option<Vec<String>>,
) -> Option<[crate::CommitGraphColumn; 6]> {
    let raw = order?;
    if raw.is_empty() {
        return None;
    }
    let mut result = Vec::with_capacity(6);
    for entry in raw {
        if let Some(column) = crate::CommitGraphColumn::from_wire(&entry)
            && !result.contains(&column)
        {
            result.push(column);
        }
    }
    if result.is_empty() {
        return None;
    }
    for column in crate::CommitGraphColumn::DEFAULT_ORDER {
        if !result.contains(&column) {
            result.push(column);
        }
    }
    let array: [crate::CommitGraphColumn; 6] = result.try_into().ok()?;
    (array != crate::CommitGraphColumn::DEFAULT_ORDER).then_some(array)
}

pub(super) fn sanitize_hidden_columns(hidden: Vec<String>) -> Vec<crate::CommitGraphColumn> {
    let mut result = Vec::new();
    for entry in hidden {
        if let Some(column) = crate::CommitGraphColumn::from_wire(&entry)
            && column != crate::CommitGraphColumn::Description
            && !result.contains(&column)
        {
            result.push(column);
        }
    }
    result
}

pub(super) fn serialize_bottom_panel_tab<S>(
    tab: &BottomPanelTab,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    serializer.serialize_str(tab.id())
}

pub(super) fn deserialize_bottom_panel_tab<'de, D>(
    deserializer: D,
) -> Result<BottomPanelTab, D::Error>
where
    D: Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(match value.as_str().map(str::trim) {
        Some(other) if !other.is_empty() => BottomPanelTab::from_owned(other.to_owned()),
        _ => {
            log::warn!("Unknown bottom panel tab {value}; using default");
            BottomPanelTab::default()
        }
    })
}

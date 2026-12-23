mod app_settings;
pub use app_settings::*;
#[cfg(test)]
mod tests;

use std::ops::Deref;
use std::sync::atomic::{AtomicU64, Ordering};

use githunk_core::{
    ActivityBranchScope, ActivityDateBasis, ActivityPreferences, ActivityWeekStart,
    AuthorAliasGroupConfig,
};
use githunk_plugin_api::{
    ACTIVITY_REPORT_COLUMN_COUNT as REPORT_COLUMN_COUNT,
    ACTIVITY_REPORT_COLUMN_MAX_WIDTHS as REPORT_COLUMN_MAX_WIDTHS,
    ACTIVITY_REPORT_COLUMN_MIN_WIDTHS as REPORT_COLUMN_MIN_WIDTHS,
};
use regex::Regex;
use serde::{Deserialize, Serialize, Serializer};

use crate::BottomPanelTab;

const FILE_NAME: &str = "settings.json";
const SETTINGS_VERSION: u8 = 1;
pub const GROUPING_CACHE_PREFIX: &str = "githunk-branch-grouping-v1:";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub enum ThemePreference {
    #[default]
    #[serde(rename = "system")]
    System,
    #[serde(rename = "light")]
    Light,
    #[serde(rename = "dark")]
    Dark,
    #[serde(rename = "ayu-light")]
    AyuLight,
    #[serde(rename = "ayu-dark")]
    AyuDark,
    #[serde(rename = "catppuccin-latte")]
    CatppuccinLatte,
    #[serde(rename = "catppuccin-frappe")]
    CatppuccinFrappe,
    #[serde(rename = "catppuccin-macchiato")]
    CatppuccinMacchiato,
    #[serde(rename = "catppuccin-mocha")]
    CatppuccinMocha,
    #[serde(rename = "dracula")]
    Dracula,
    #[serde(rename = "everforest-light")]
    EverforestLight,
    #[serde(rename = "everforest-dark")]
    EverforestDark,
    #[serde(rename = "gruvbox-light")]
    GruvboxLight,
    #[serde(rename = "gruvbox-dark")]
    GruvboxDark,
    #[serde(rename = "harbor-light")]
    HarborLight,
    #[serde(rename = "harbor-dark")]
    HarborDark,
    #[serde(rename = "heisenberg")]
    Heisenberg,
    #[serde(rename = "macos-classic-light")]
    MacOSClassicLight,
    #[serde(rename = "macos-classic-dark")]
    MacOSClassicDark,
    #[serde(rename = "matrix")]
    Matrix,
    #[serde(rename = "mellifluous-light")]
    MellifluousLight,
    #[serde(rename = "mellifluous-dark")]
    MellifluousDark,
    #[serde(rename = "nord-light")]
    NordLight,
    #[serde(rename = "nord-dark")]
    NordDark,
    #[serde(rename = "one-light")]
    OneLight,
    #[serde(rename = "one-dark")]
    OneDark,
    #[serde(rename = "rose-pine-dawn")]
    RosePineDawn,
    #[serde(rename = "rose-pine")]
    RosePine,
    #[serde(rename = "solarized-light")]
    SolarizedLight,
    #[serde(rename = "solarized-dark")]
    SolarizedDark,
    #[serde(rename = "tokyo-night-light")]
    TokyoNightLight,
    #[serde(rename = "tokyo-night")]
    TokyoNight,
    #[serde(rename = "tokyo-night-storm")]
    TokyoNightStorm,
    #[serde(rename = "twilight")]
    Twilight,
}

impl ThemePreference {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
            Self::AyuLight => "ayu-light",
            Self::AyuDark => "ayu-dark",
            Self::CatppuccinLatte => "catppuccin-latte",
            Self::CatppuccinFrappe => "catppuccin-frappe",
            Self::CatppuccinMacchiato => "catppuccin-macchiato",
            Self::CatppuccinMocha => "catppuccin-mocha",
            Self::Dracula => "dracula",
            Self::EverforestLight => "everforest-light",
            Self::EverforestDark => "everforest-dark",
            Self::GruvboxLight => "gruvbox-light",
            Self::GruvboxDark => "gruvbox-dark",
            Self::HarborLight => "harbor-light",
            Self::HarborDark => "harbor-dark",
            Self::Heisenberg => "heisenberg",
            Self::MacOSClassicLight => "macos-classic-light",
            Self::MacOSClassicDark => "macos-classic-dark",
            Self::Matrix => "matrix",
            Self::MellifluousLight => "mellifluous-light",
            Self::MellifluousDark => "mellifluous-dark",
            Self::NordLight => "nord-light",
            Self::NordDark => "nord-dark",
            Self::OneLight => "one-light",
            Self::OneDark => "one-dark",
            Self::RosePineDawn => "rose-pine-dawn",
            Self::RosePine => "rose-pine",
            Self::SolarizedLight => "solarized-light",
            Self::SolarizedDark => "solarized-dark",
            Self::TokyoNightLight => "tokyo-night-light",
            Self::TokyoNight => "tokyo-night",
            Self::TokyoNightStorm => "tokyo-night-storm",
            Self::Twilight => "twilight",
        }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn from_str(value: &str) -> Self {
        match value {
            "light" => Self::Light,
            "dark" => Self::Dark,
            "ayu-light" => Self::AyuLight,
            "ayu-dark" => Self::AyuDark,
            "catppuccin-latte" => Self::CatppuccinLatte,
            "catppuccin-frappe" => Self::CatppuccinFrappe,
            "catppuccin-macchiato" => Self::CatppuccinMacchiato,
            "catppuccin-mocha" => Self::CatppuccinMocha,
            "dracula" => Self::Dracula,
            "everforest-light" => Self::EverforestLight,
            "everforest-dark" => Self::EverforestDark,
            "gruvbox-light" => Self::GruvboxLight,
            "gruvbox-dark" => Self::GruvboxDark,
            "harbor-light" => Self::HarborLight,
            "harbor-dark" => Self::HarborDark,
            "heisenberg" => Self::Heisenberg,
            "macos-classic-light" => Self::MacOSClassicLight,
            "macos-classic-dark" => Self::MacOSClassicDark,
            "matrix" => Self::Matrix,
            "mellifluous-light" => Self::MellifluousLight,
            "mellifluous-dark" => Self::MellifluousDark,
            "nord-light" => Self::NordLight,
            "nord-dark" => Self::NordDark,
            "one-light" => Self::OneLight,
            "one-dark" => Self::OneDark,
            "rose-pine-dawn" => Self::RosePineDawn,
            "rose-pine" => Self::RosePine,
            "solarized-light" => Self::SolarizedLight,
            "solarized-dark" => Self::SolarizedDark,
            "tokyo-night-light" => Self::TokyoNightLight,
            "tokyo-night" => Self::TokyoNight,
            "tokyo-night-storm" => Self::TokyoNightStorm,
            "twilight" => Self::Twilight,
            _ => Self::System,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub enum LanguagePreference {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "zh-CN")]
    SimplifiedChinese,
    #[serde(rename = "en")]
    English,
}

impl LanguagePreference {
    #[cfg(test)]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::SimplifiedChinese => "zh-CN",
            Self::English => "en",
        }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn from_str(value: &str) -> Self {
        match value {
            "zh-CN" => Self::SimplifiedChinese,
            "en" => Self::English,
            _ => Self::Auto,
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BranchGroupingRule {
    pub id: String,
    pub pattern: String,
}

impl BranchGroupingRule {
    fn empty() -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let nanos = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        Self {
            id: format!("{nanos}-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed)),
            pattern: String::new(),
        }
    }

    fn literal(separator: &str) -> Self {
        Self {
            id: "default".to_owned(),
            pattern: regex::escape(separator),
        }
    }
}

#[derive(Clone, Debug)]
pub struct BranchGroupingRules {
    rules: Vec<BranchGroupingRule>,
    errors: Vec<Option<String>>,
    revision: u64,
    cache_key: String,
}

impl BranchGroupingRules {
    pub fn from_rules(rules: Vec<BranchGroupingRule>) -> Self {
        let mut settings = Self {
            rules,
            errors: Vec::new(),
            revision: 0,
            cache_key: String::new(),
        };
        settings.invalidate();
        settings
    }

    pub fn literal(separator: &str) -> Self {
        Self::from_rules(vec![BranchGroupingRule::literal(separator)])
    }

    pub fn rules(&self) -> &[BranchGroupingRule] {
        &self.rules
    }

    pub fn error(&self, id: &str) -> Option<&str> {
        let index = self.rules.iter().position(|rule| rule.id == id)?;
        self.errors.get(index)?.as_deref()
    }

    pub fn set_pattern(&mut self, id: &str, pattern: String) -> bool {
        let Some(rule) = self.rules.iter_mut().find(|rule| rule.id == id) else {
            return false;
        };
        if rule.pattern == pattern {
            return false;
        }
        rule.pattern = pattern;
        self.invalidate();
        true
    }

    pub fn add_rule(&mut self) -> String {
        let rule = BranchGroupingRule::empty();
        let id = rule.id.clone();
        self.rules.push(rule);
        self.invalidate();
        id
    }

    pub fn remove_rule(&mut self, id: &str) -> bool {
        let Some(index) = self.rules.iter().position(|rule| rule.id == id) else {
            return false;
        };
        self.rules.remove(index);
        self.invalidate();
        true
    }

    pub fn cache_key(&self) -> &str {
        &self.cache_key
    }

    fn invalidate(&mut self) {
        self.revision += 1;
        self.errors = self
            .rules
            .iter()
            .map(|rule| {
                if rule.pattern.is_empty() {
                    None
                } else {
                    Regex::new(&rule.pattern)
                        .err()
                        .map(|error| error.to_string())
                }
            })
            .collect();
        let rules = serde_json::to_string(&self.rules).expect("branch grouping rules serialize");
        self.cache_key = format!("{GROUPING_CACHE_PREFIX}{}:{rules}", self.revision);
    }
}

impl PartialEq for BranchGroupingRules {
    fn eq(&self, other: &Self) -> bool {
        self.rules == other.rules
    }
}

impl Eq for BranchGroupingRules {}

impl Default for BranchGroupingRules {
    fn default() -> Self {
        Self::literal("/")
    }
}

// Preserve the sidebar's string seam while carrying a settings-revision-owned cache key.
impl Deref for BranchGroupingRules {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        self.cache_key()
    }
}

fn serialize_branch_grouping_rules<S>(
    rules: &BranchGroupingRules,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    rules.rules().serialize(serializer)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SidebarPanel {
    #[default]
    Local,
    Stashes,
    Tags,
    Worktrees,
    Submodules,
    FileTree,
}

impl SidebarPanel {
    pub const ALL: [Self; 6] = [
        Self::Local,
        Self::Stashes,
        Self::Tags,
        Self::Worktrees,
        Self::Submodules,
        Self::FileTree,
    ];

    pub const fn sidebar_group(self) -> Option<crate::state::repo_tab::SidebarGroup> {
        use crate::state::repo_tab::SidebarGroup;
        match self {
            Self::Local => Some(SidebarGroup::Local),
            Self::Stashes => Some(SidebarGroup::Stashes),
            Self::Tags => Some(SidebarGroup::Tags),
            Self::Worktrees => Some(SidebarGroup::Worktrees),
            Self::Submodules => Some(SidebarGroup::Submodules),
            Self::FileTree => None,
        }
    }

    pub const fn activity_bar_id(self) -> &'static str {
        match self {
            Self::Local => "activity-bar-local",
            Self::Stashes => "activity-bar-stashes",
            Self::Tags => "activity-bar-tags",
            Self::Worktrees => "activity-bar-worktrees",
            Self::Submodules => "activity-bar-submodules",
            Self::FileTree => "activity-bar-file-tree",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DockSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_width: Option<f32>,
    #[serde(default)]
    pub left_collapsed: bool,
    #[serde(default)]
    pub sidebar_panel: SidebarPanel,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right_width: Option<f32>,
    #[serde(default)]
    pub right_collapsed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom_height: Option<f32>,
    #[serde(
        default,
        serialize_with = "serialize_bottom_panel_tab",
        deserialize_with = "deserialize_bottom_panel_tab"
    )]
    pub bottom_tab: BottomPanelTab,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_box_height: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_tree_expanded_items: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub activity_bar_order: Vec<String>,
}

impl DockSettings {
    fn sanitized(mut self) -> Self {
        self.left_width = sanitize_positive_f32(self.left_width);
        self.right_width = sanitize_positive_f32(self.right_width);
        self.bottom_height = sanitize_positive_f32(self.bottom_height);
        self.commit_box_height = sanitize_positive_f32(self.commit_box_height);
        let mut deduped = Vec::with_capacity(self.activity_bar_order.len());
        for id in self.activity_bar_order {
            let trimmed = id.trim();
            if !trimmed.is_empty() && !deduped.iter().any(|existing| existing == trimmed) {
                deduped.push(trimmed.to_owned());
            }
        }
        self.activity_bar_order = deduped;
        self
    }
}

/// Merges persisted left activity-bar item IDs with currently available IDs.
///
/// Saved IDs that still exist keep their saved order; newly added IDs (such as
/// newly mounted plugins) are appended in their default order.
pub fn merge_activity_bar_order(saved: &[String], available: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(available.len());
    for id in saved {
        if available.iter().any(|cand| cand == id) && !out.iter().any(|existing| existing == id) {
            out.push(id.clone());
        }
    }
    for id in available {
        if !out.iter().any(|existing| existing == id) {
            out.push(id.clone());
        }
    }
    out
}

/// Reorders `current` by moving `dragged_id` directly before or after
/// `target_id`. Returns `current` unchanged if either ID is missing or equal.
pub fn reorder_activity_bar_ids(
    current: &[String],
    dragged_id: &str,
    target_id: &str,
    insert_after: bool,
) -> Vec<String> {
    if dragged_id == target_id {
        return current.to_vec();
    }
    let Some(from_idx) = current.iter().position(|id| id == dragged_id) else {
        return current.to_vec();
    };
    if !current.iter().any(|id| id == target_id) {
        return current.to_vec();
    }
    let mut next = current.to_vec();
    let item = next.remove(from_idx);
    let Some(target_idx) = next.iter().position(|id| id == target_id) else {
        return current.to_vec();
    };
    let insert_idx = if insert_after {
        target_idx + 1
    } else {
        target_idx
    };
    next.insert(insert_idx, item);
    next
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum PullAction {
    #[serde(rename = "fetch_all")]
    FetchAll,
    #[default]
    #[serde(rename = "ff")]
    FastForwardIfPossible,
    #[serde(rename = "ff_only")]
    FastForwardOnly,
    #[serde(rename = "rebase")]
    Rebase,
}

impl PullAction {
    pub const ALL: [Self; 4] = [
        Self::FetchAll,
        Self::FastForwardIfPossible,
        Self::FastForwardOnly,
        Self::Rebase,
    ];

    #[allow(clippy::should_implement_trait)]
    pub fn from_str(value: &str) -> Self {
        match value {
            "fetch_all" => Self::FetchAll,
            "ff" => Self::FastForwardIfPossible,
            "ff_only" => Self::FastForwardOnly,
            "rebase" => Self::Rebase,
            _ => Self::FastForwardIfPossible,
        }
    }

    pub fn to_pull_mode(self) -> githunk_core::PullMode {
        match self {
            Self::FetchAll => githunk_core::PullMode::FetchAll,
            Self::FastForwardIfPossible => githunk_core::PullMode::FastForwardIfPossible,
            Self::FastForwardOnly => githunk_core::PullMode::FastForwardOnly,
            Self::Rebase => githunk_core::PullMode::Rebase,
        }
    }

    pub fn log_label(self) -> &'static str {
        match self {
            Self::FetchAll => "fetch-all",
            Self::FastForwardIfPossible => "pull-ff",
            Self::FastForwardOnly => "pull-ff-only",
            Self::Rebase => "pull-rebase",
        }
    }

    pub fn toolbar_label(self) -> String {
        match self {
            Self::FetchAll => crate::t!("toolbar.fetch").to_string(),
            Self::FastForwardIfPossible | Self::FastForwardOnly | Self::Rebase => {
                crate::t!("toolbar.pull").to_string()
            }
        }
    }

    pub fn menu_label(self) -> String {
        match self {
            Self::FetchAll => crate::t!("toolbar.pull_fetch_all").to_string(),
            Self::FastForwardIfPossible => crate::t!("toolbar.pull_ff").to_string(),
            Self::FastForwardOnly => crate::t!("toolbar.pull_ff_only").to_string(),
            Self::Rebase => crate::t!("toolbar.pull_rebase").to_string(),
        }
    }

    pub fn busy_message(self) -> String {
        match self {
            Self::FetchAll => crate::t!("commit.fetching").to_string(),
            Self::FastForwardIfPossible | Self::FastForwardOnly | Self::Rebase => {
                crate::t!("commit.pulling").to_string()
            }
        }
    }

    pub fn success_message(self) -> String {
        match self {
            Self::FetchAll => crate::t!("commit.fetch_complete").to_string(),
            Self::FastForwardIfPossible | Self::FastForwardOnly | Self::Rebase => {
                crate::t!("commit.pull_complete").to_string()
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AuthorAliasGroup {
    pub id: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub emails: Vec<String>,
}

impl AuthorAliasGroup {
    pub fn empty() -> Self {
        static NEXT_ALIAS_ID: AtomicU64 = AtomicU64::new(0);
        let nanos = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        Self {
            id: format!(
                "alias-{nanos}-{}",
                NEXT_ALIAS_ID.fetch_add(1, Ordering::Relaxed)
            ),
            display_name: String::new(),
            emails: Vec::new(),
        }
    }

    pub fn new(display_name: String, emails: Vec<String>) -> Self {
        let mut group = Self::empty();
        group.display_name = display_name;
        group.emails = emails;
        group
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityBranchScopePreference {
    #[default]
    LocalBranchesAndHead,
    HeadOnly,
    AllRefs,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityWeekStartPreference {
    #[default]
    Sunday,
    Monday,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityDateBasisPreference {
    #[default]
    AuthorDate,
    CommitterDate,
}

fn default_true() -> bool {
    true
}

fn default_large_commit_threshold() -> u64 {
    500
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActivitySettings {
    #[serde(default)]
    pub branch_scope: ActivityBranchScopePreference,
    #[serde(default)]
    pub include_merges: bool,
    #[serde(default)]
    pub week_start: ActivityWeekStartPreference,
    #[serde(default)]
    pub date_basis: ActivityDateBasisPreference,
    #[serde(default = "default_true")]
    pub use_mailmap: bool,
    #[serde(default = "default_large_commit_threshold")]
    pub large_commit_threshold: u64,
    #[serde(default)]
    pub author_alias_groups: Vec<AuthorAliasGroup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_column_widths: Option<[f32; REPORT_COLUMN_COUNT]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_width: Option<f32>,
    #[serde(default)]
    pub sidebar_collapsed: bool,
}

impl Default for ActivitySettings {
    fn default() -> Self {
        Self {
            branch_scope: ActivityBranchScopePreference::LocalBranchesAndHead,
            include_merges: false,
            week_start: ActivityWeekStartPreference::Sunday,
            date_basis: ActivityDateBasisPreference::AuthorDate,
            use_mailmap: true,
            large_commit_threshold: default_large_commit_threshold(),
            author_alias_groups: Vec::new(),
            report_column_widths: None,
            sidebar_width: None,
            sidebar_collapsed: false,
        }
    }
}

fn sanitize_report_column_widths(
    widths: Option<[f32; REPORT_COLUMN_COUNT]>,
) -> Option<[f32; REPORT_COLUMN_COUNT]> {
    let mut widths = widths?;
    if !widths.iter().all(|w| w.is_finite() && *w > 0.0) {
        return None;
    }
    for (idx, w) in widths.iter_mut().enumerate() {
        *w = w.clamp(REPORT_COLUMN_MIN_WIDTHS[idx], REPORT_COLUMN_MAX_WIDTHS[idx]);
    }
    Some(widths)
}

impl ActivitySettings {
    fn sanitized(mut self) -> Self {
        self.large_commit_threshold = self.large_commit_threshold.max(1);
        self.report_column_widths = sanitize_report_column_widths(self.report_column_widths);
        self.sidebar_width = sanitize_positive_f32(self.sidebar_width);
        for group in &mut self.author_alias_groups {
            let mut normalized = Vec::with_capacity(group.emails.len());
            for email in &group.emails {
                let lower = email.trim().to_lowercase();
                if !lower.is_empty() && !normalized.contains(&lower) {
                    normalized.push(lower);
                }
            }
            group.emails = normalized;
        }
        self
    }

    pub fn to_activity_preferences(&self) -> ActivityPreferences {
        ActivityPreferences {
            branch_scope: match self.branch_scope {
                ActivityBranchScopePreference::LocalBranchesAndHead => {
                    ActivityBranchScope::LocalBranchesAndHead
                }
                ActivityBranchScopePreference::HeadOnly => ActivityBranchScope::HeadOnly,
                ActivityBranchScopePreference::AllRefs => ActivityBranchScope::AllRefs,
            },
            include_merges: self.include_merges,
            week_start: match self.week_start {
                ActivityWeekStartPreference::Sunday => ActivityWeekStart::Sunday,
                ActivityWeekStartPreference::Monday => ActivityWeekStart::Monday,
            },
            date_basis: match self.date_basis {
                ActivityDateBasisPreference::AuthorDate => ActivityDateBasis::AuthorDate,
                ActivityDateBasisPreference::CommitterDate => ActivityDateBasis::CommitterDate,
            },
            use_mailmap: self.use_mailmap,
            large_commit_threshold: self.large_commit_threshold.max(1),
            author_alias_groups: self
                .author_alias_groups
                .iter()
                .map(|group| AuthorAliasGroupConfig {
                    id: group.id.clone(),
                    display_name: group.display_name.clone(),
                    emails: group.emails.clone(),
                })
                .collect(),
            report_column_widths: self.report_column_widths,
            sidebar_width: self.sidebar_width,
            sidebar_collapsed: self.sidebar_collapsed,
        }
    }

    pub fn apply_activity_preferences(&mut self, prefs: &ActivityPreferences) {
        self.branch_scope = match prefs.branch_scope {
            ActivityBranchScope::HeadOnly => ActivityBranchScopePreference::HeadOnly,
            ActivityBranchScope::AllRefs => ActivityBranchScopePreference::AllRefs,
            ActivityBranchScope::LocalBranchesAndHead | ActivityBranchScope::SingleRef(_) => {
                ActivityBranchScopePreference::LocalBranchesAndHead
            }
        };
        self.include_merges = prefs.include_merges;
        self.week_start = match prefs.week_start {
            ActivityWeekStart::Sunday => ActivityWeekStartPreference::Sunday,
            ActivityWeekStart::Monday => ActivityWeekStartPreference::Monday,
        };
        self.date_basis = match prefs.date_basis {
            ActivityDateBasis::AuthorDate => ActivityDateBasisPreference::AuthorDate,
            ActivityDateBasis::CommitterDate => ActivityDateBasisPreference::CommitterDate,
        };
        self.use_mailmap = prefs.use_mailmap;
        self.large_commit_threshold = prefs.large_commit_threshold.max(1);
        self.report_column_widths = sanitize_report_column_widths(prefs.report_column_widths);
        self.sidebar_width = sanitize_positive_f32(prefs.sidebar_width);
        self.sidebar_collapsed = prefs.sidebar_collapsed;
    }
}

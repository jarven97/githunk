use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use githunk_activity::{
    ActivityDateBasis, ActivityPreferences, ActivityWeekStart, AuthorAliasGroupConfig,
    REPORT_COLUMN_COUNT, REPORT_COLUMN_MAX_WIDTHS, REPORT_COLUMN_MIN_WIDTHS,
};
use githunk_git_core::ActivityBranchScope;
use gpui_kit::component::diff::DiffMode;
use regex::Regex;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::BottomPanelTab;

const FILE_NAME: &str = "settings.json";
const SETTINGS_VERSION: u8 = 1;
pub(crate) const GROUPING_CACHE_PREFIX: &str = "githunk-branch-grouping-v1:";
static NEXT_FILE_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) enum ThemePreference {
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
    pub(crate) fn as_str(&self) -> &'static str {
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

    pub(crate) fn from_str(value: &str) -> Self {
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
pub(crate) enum LanguagePreference {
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
    pub(crate) fn as_str(&self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::SimplifiedChinese => "zh-CN",
            Self::English => "en",
        }
    }

    pub(crate) fn from_str(value: &str) -> Self {
        match value {
            "zh-CN" => Self::SimplifiedChinese,
            "en" => Self::English,
            _ => Self::Auto,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct BranchGroupingRule {
    pub(crate) id: String,
    pub(crate) pattern: String,
}

impl BranchGroupingRule {
    fn empty() -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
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
pub(crate) struct BranchGroupingRules {
    rules: Vec<BranchGroupingRule>,
    errors: Vec<Option<String>>,
    revision: u64,
    cache_key: String,
}

impl BranchGroupingRules {
    pub(crate) fn from_rules(rules: Vec<BranchGroupingRule>) -> Self {
        let mut settings = Self {
            rules,
            errors: Vec::new(),
            revision: 0,
            cache_key: String::new(),
        };
        settings.invalidate();
        settings
    }

    pub(crate) fn literal(separator: &str) -> Self {
        Self::from_rules(vec![BranchGroupingRule::literal(separator)])
    }

    pub(crate) fn rules(&self) -> &[BranchGroupingRule] {
        &self.rules
    }

    pub(crate) fn error(&self, id: &str) -> Option<&str> {
        let index = self.rules.iter().position(|rule| rule.id == id)?;
        self.errors.get(index)?.as_deref()
    }

    pub(crate) fn set_pattern(&mut self, id: &str, pattern: String) -> bool {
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

    pub(crate) fn add_rule(&mut self) -> String {
        let rule = BranchGroupingRule::empty();
        let id = rule.id.clone();
        self.rules.push(rule);
        self.invalidate();
        id
    }

    pub(crate) fn remove_rule(&mut self, id: &str) -> bool {
        let Some(index) = self.rules.iter().position(|rule| rule.id == id) else {
            return false;
        };
        self.rules.remove(index);
        self.invalidate();
        true
    }

    pub(crate) fn cache_key(&self) -> &str {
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
pub(crate) enum SidebarPanel {
    #[default]
    #[serde(alias = "remote", alias = "branches")]
    Local,
    Stashes,
    Tags,
    Worktrees,
    Submodules,
    FileTree,
}

impl SidebarPanel {
    pub(crate) const ALL: [Self; 6] = [
        Self::Local,
        Self::Stashes,
        Self::Tags,
        Self::Worktrees,
        Self::Submodules,
        Self::FileTree,
    ];

    pub(crate) const fn sidebar_group(self) -> Option<crate::state::repo_tab::SidebarGroup> {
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

    pub(crate) const fn activity_bar_id(self) -> &'static str {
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
pub(crate) struct DockSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) left_width: Option<f32>,
    #[serde(default)]
    pub(crate) left_collapsed: bool,
    #[serde(default)]
    pub(crate) sidebar_panel: SidebarPanel,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) right_width: Option<f32>,
    #[serde(default)]
    pub(crate) right_collapsed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) bottom_height: Option<f32>,
    #[serde(default, skip_serializing)]
    pub(crate) bottom_open: bool,
    #[serde(default, skip_serializing)]
    pub(crate) bottom_minimized: bool,
    #[serde(
        default,
        serialize_with = "serialize_bottom_panel_tab",
        deserialize_with = "deserialize_bottom_panel_tab"
    )]
    pub(crate) bottom_tab: BottomPanelTab,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) commit_box_height: Option<f32>,
    #[serde(default, skip_serializing)]
    pub(crate) commit_box_collapsed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) file_tree_expanded_items: Option<Vec<String>>,
}

impl DockSettings {
    fn sanitized(mut self) -> Self {
        self.left_width = sanitize_positive_f32(self.left_width);
        self.right_width = sanitize_positive_f32(self.right_width);
        self.bottom_height = sanitize_positive_f32(self.bottom_height);
        self.commit_box_height = sanitize_positive_f32(self.commit_box_height);
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) enum PullAction {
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
    pub(crate) const ALL: [Self; 4] = [
        Self::FetchAll,
        Self::FastForwardIfPossible,
        Self::FastForwardOnly,
        Self::Rebase,
    ];

    pub(crate) fn from_str(value: &str) -> Self {
        match value {
            "fetch_all" => Self::FetchAll,
            "ff" => Self::FastForwardIfPossible,
            "ff_only" => Self::FastForwardOnly,
            "rebase" => Self::Rebase,
            _ => Self::FastForwardIfPossible,
        }
    }

    pub(crate) fn to_pull_mode(self) -> githunk_git_core::PullMode {
        match self {
            Self::FetchAll => githunk_git_core::PullMode::FetchAll,
            Self::FastForwardIfPossible => githunk_git_core::PullMode::FastForwardIfPossible,
            Self::FastForwardOnly => githunk_git_core::PullMode::FastForwardOnly,
            Self::Rebase => githunk_git_core::PullMode::Rebase,
        }
    }

    pub(crate) fn log_label(self) -> &'static str {
        match self {
            Self::FetchAll => "fetch-all",
            Self::FastForwardIfPossible => "pull-ff",
            Self::FastForwardOnly => "pull-ff-only",
            Self::Rebase => "pull-rebase",
        }
    }

    pub(crate) fn toolbar_label(self) -> String {
        match self {
            Self::FetchAll => crate::t!("toolbar.fetch").to_string(),
            Self::FastForwardIfPossible | Self::FastForwardOnly | Self::Rebase => {
                crate::t!("toolbar.pull").to_string()
            }
        }
    }

    pub(crate) fn menu_label(self) -> String {
        match self {
            Self::FetchAll => crate::t!("toolbar.pull_fetch_all").to_string(),
            Self::FastForwardIfPossible => crate::t!("toolbar.pull_ff").to_string(),
            Self::FastForwardOnly => crate::t!("toolbar.pull_ff_only").to_string(),
            Self::Rebase => crate::t!("toolbar.pull_rebase").to_string(),
        }
    }

    pub(crate) fn busy_message(self) -> String {
        match self {
            Self::FetchAll => crate::t!("commit.fetching").to_string(),
            Self::FastForwardIfPossible | Self::FastForwardOnly | Self::Rebase => {
                crate::t!("commit.pulling").to_string()
            }
        }
    }

    pub(crate) fn success_message(self) -> String {
        match self {
            Self::FetchAll => crate::t!("commit.fetch_complete").to_string(),
            Self::FastForwardIfPossible | Self::FastForwardOnly | Self::Rebase => {
                crate::t!("commit.pull_complete").to_string()
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AuthorAliasGroup {
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) display_name: String,
    #[serde(default)]
    pub(crate) emails: Vec<String>,
}

impl AuthorAliasGroup {
    pub(crate) fn empty() -> Self {
        static NEXT_ALIAS_ID: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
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

    pub(crate) fn new(display_name: String, emails: Vec<String>) -> Self {
        let mut group = Self::empty();
        group.display_name = display_name;
        group.emails = emails;
        group
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ActivityBranchScopePreference {
    #[default]
    LocalBranchesAndHead,
    HeadOnly,
    AllRefs,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ActivityWeekStartPreference {
    #[default]
    Sunday,
    Monday,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ActivityDateBasisPreference {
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
pub(crate) struct ActivitySettings {
    #[serde(default)]
    pub(crate) branch_scope: ActivityBranchScopePreference,
    #[serde(default)]
    pub(crate) include_merges: bool,
    #[serde(default)]
    pub(crate) week_start: ActivityWeekStartPreference,
    #[serde(default)]
    pub(crate) date_basis: ActivityDateBasisPreference,
    #[serde(default = "default_true")]
    pub(crate) use_mailmap: bool,
    #[serde(default = "default_large_commit_threshold")]
    pub(crate) large_commit_threshold: u64,
    #[serde(default)]
    pub(crate) author_alias_groups: Vec<AuthorAliasGroup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) report_column_widths: Option<[f32; REPORT_COLUMN_COUNT]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) sidebar_width: Option<f32>,
    #[serde(default)]
    pub(crate) sidebar_collapsed: bool,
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

    pub(crate) fn to_activity_preferences(&self) -> ActivityPreferences {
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

    pub(crate) fn apply_activity_preferences(&mut self, prefs: &ActivityPreferences) {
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

pub(crate) const DEFAULT_DIFF_SPLIT_RATIO: f32 = 0.5;
pub(crate) const DIFF_SPLIT_RATIO_MIN: f32 = 0.15;
pub(crate) const DIFF_SPLIT_RATIO_MAX: f32 = 0.85;

pub(crate) const UI_ZOOM_MIN: f32 = 0.75;
pub(crate) const UI_ZOOM_MAX: f32 = 2.0;
pub(crate) const UI_ZOOM_DEFAULT: f32 = 1.0;
pub(crate) const UI_ZOOM_STEPS: &[f32] = &[0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];

pub(crate) fn default_ui_zoom() -> f32 {
    UI_ZOOM_DEFAULT
}

pub(crate) fn sanitize_ui_zoom(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(UI_ZOOM_MIN, UI_ZOOM_MAX)
    } else {
        UI_ZOOM_DEFAULT
    }
}

pub(crate) fn ui_zoom_step_in(current: f32) -> f32 {
    let current = sanitize_ui_zoom(current);
    UI_ZOOM_STEPS
        .iter()
        .copied()
        .find(|&step| step > current + 0.005)
        .unwrap_or(UI_ZOOM_MAX)
}

pub(crate) fn ui_zoom_step_out(current: f32) -> f32 {
    let current = sanitize_ui_zoom(current);
    UI_ZOOM_STEPS
        .iter()
        .rev()
        .copied()
        .find(|&step| step < current - 0.005)
        .unwrap_or(UI_ZOOM_MIN)
}

pub(crate) fn ui_zoom_percent(scale: f32) -> u32 {
    (sanitize_ui_zoom(scale) * 100.0).round() as u32
}

fn is_default_ui_zoom(value: &f32) -> bool {
    (*value - UI_ZOOM_DEFAULT).abs() < 0.001
}

pub(crate) const CODE_DIFF_FONT_SIZE_MIN: f32 = 10.0;
pub(crate) const CODE_DIFF_FONT_SIZE_MAX: f32 = 24.0;
pub(crate) const CODE_DIFF_FONT_SIZE_DEFAULT: f32 = 14.0;
pub(crate) const CODE_DIFF_FONT_SIZE_STEP: f32 = 1.0;

pub(crate) fn default_code_diff_font_size() -> f32 {
    CODE_DIFF_FONT_SIZE_DEFAULT
}

pub(crate) fn sanitize_code_diff_font_size(value: f32) -> f32 {
    if value.is_finite() {
        value
            .round()
            .clamp(CODE_DIFF_FONT_SIZE_MIN, CODE_DIFF_FONT_SIZE_MAX)
    } else {
        CODE_DIFF_FONT_SIZE_DEFAULT
    }
}

pub(crate) fn code_diff_font_size_step_in(current: f32) -> f32 {
    sanitize_code_diff_font_size(sanitize_code_diff_font_size(current) + CODE_DIFF_FONT_SIZE_STEP)
}

pub(crate) fn code_diff_font_size_step_out(current: f32) -> f32 {
    sanitize_code_diff_font_size(sanitize_code_diff_font_size(current) - CODE_DIFF_FONT_SIZE_STEP)
}

pub(crate) fn is_default_code_diff_font_size(value: &f32) -> bool {
    (*value - CODE_DIFF_FONT_SIZE_DEFAULT).abs() < 0.001
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) enum ConflictViewMode {
    #[default]
    #[serde(rename = "inline")]
    Inline,
    #[serde(rename = "two_plus_one")]
    TwoPlusOne,
    #[serde(rename = "three_column")]
    ThreeColumn,
}

impl ConflictViewMode {
    pub(crate) fn from_wire(value: Option<&str>) -> Self {
        match value {
            Some("two_plus_one") => Self::TwoPlusOne,
            Some("three_column") => Self::ThreeColumn,
            _ => Self::Inline,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum DiffInlineMode {
    #[default]
    Words,
    Characters,
    WholeLines,
}

impl DiffInlineMode {
    pub(crate) fn from_wire(value: Option<&str>, legacy_char_inline: bool) -> Self {
        match value {
            Some("words" | "word") => Self::Words,
            Some("characters" | "character" | "char") => Self::Characters,
            Some("whole-lines" | "whole_lines" | "lines" | "none") => Self::WholeLines,
            _ if legacy_char_inline => Self::Characters,
            _ => Self::Words,
        }
    }

    pub(crate) fn to_inline_unit(self) -> Option<gpui_kit::component::diff::DiffInlineUnit> {
        match self {
            Self::Words => Some(gpui_kit::component::diff::DiffInlineUnit::Word),
            Self::Characters => Some(gpui_kit::component::diff::DiffInlineUnit::Character),
            Self::WholeLines => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TabBarDisplayMode {
    #[default]
    WorkspaceGroups,
    Flat,
}

pub(crate) use githunk_pet::{
    PetActivityScope, PetHabitatMode, PetSettings, PetSpecies, PetWanderZone,
};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedWindowBounds {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
    #[serde(default)]
    pub(crate) maximized: bool,
}

impl SavedWindowBounds {
    pub(crate) fn sanitized(self) -> Option<Self> {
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
pub(crate) struct AppSettings {
    #[serde(default = "settings_version")]
    pub(crate) version: u8,
    #[serde(default, deserialize_with = "deserialize_theme")]
    pub(crate) theme: ThemePreference,
    #[serde(default, deserialize_with = "deserialize_language")]
    pub(crate) language: LanguagePreference,
    #[serde(
        rename = "branch_grouping_rules",
        serialize_with = "serialize_branch_grouping_rules"
    )]
    pub(crate) branch_grouping_separator: BranchGroupingRules,
    /// How the diff viewer lays out its two sides. Saved so the choice outlives
    /// the window and the file the reader happened to toggle it on.
    #[serde(default, serialize_with = "serialize_diff_mode")]
    pub(crate) diff_mode: DiffMode,
    #[serde(default)]
    pub(crate) conflict_view_mode: ConflictViewMode,
    #[serde(default)]
    pub(crate) conflict_show_base: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) diff_split_ratio: Option<f32>,
    #[serde(default)]
    pub(crate) diff_full_context: bool,
    #[serde(default)]
    pub(crate) diff_inline_mode: DiffInlineMode,
    #[serde(default)]
    pub(crate) diff_markdown_preview: bool,
    #[serde(default)]
    pub(crate) pull_action: PullAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) open_in_app: Option<String>,
    #[serde(default)]
    pub(crate) dock: DockSettings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) commit_graph_column_widths: Option<[f32; 6]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) commit_graph_column_order: Option<[crate::CommitGraphColumn; 6]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) commit_graph_hidden_columns: Vec<crate::CommitGraphColumn>,
    #[serde(default)]
    pub(crate) highlight_commit_chain: bool,
    #[serde(default)]
    pub(crate) launch_at_login: bool,
    #[serde(default)]
    pub(crate) silent_start: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) global_hotkey: Option<String>,
    #[serde(default)]
    pub(crate) activity: ActivitySettings,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) command_palette_mru: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) log_retention_days: Option<u32>,
    #[serde(default = "default_auto_refresh_interval_secs")]
    pub(crate) auto_refresh_interval_secs: Option<u32>,
    #[serde(default)]
    pub(crate) tab_bar_display_mode: TabBarDisplayMode,
    #[serde(default)]
    pub(crate) pet: PetSettings,
    #[serde(
        default = "default_ui_zoom",
        skip_serializing_if = "is_default_ui_zoom"
    )]
    pub(crate) ui_zoom: f32,
    #[serde(
        default = "default_code_diff_font_size",
        skip_serializing_if = "is_default_code_diff_font_size"
    )]
    pub(crate) code_diff_font_size: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) window_bounds: Option<SavedWindowBounds>,
}

#[derive(Deserialize)]
struct AppSettingsWire {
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
    diff_char_inline: bool,
    #[serde(default)]
    diff_markdown_preview: bool,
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
    #[serde(default)]
    launch_at_login: bool,
    #[serde(default)]
    silent_start: bool,
    #[serde(default)]
    global_hotkey: Option<String>,
    #[serde(default)]
    activity: ActivitySettings,
    #[serde(default)]
    command_palette_mru: Vec<String>,
    #[serde(default)]
    log_retention_days: Option<u32>,
    #[serde(default = "default_auto_refresh_interval_secs")]
    auto_refresh_interval_secs: Option<u32>,
    #[serde(default)]
    tab_bar_display_mode: TabBarDisplayMode,
    #[serde(default)]
    pet: PetSettings,
    #[serde(default = "default_ui_zoom")]
    ui_zoom: f32,
    #[serde(default = "default_code_diff_font_size")]
    code_diff_font_size: f32,
    #[serde(default)]
    window_bounds: Option<SavedWindowBounds>,
}

impl<'de> Deserialize<'de> for AppSettings {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let wire = AppSettingsWire::deserialize(deserializer)?;
        let mut pet = wire.pet;
        pet.sanitize();
        let branch_grouping_separator = wire
            .branch_grouping_rules
            .map(BranchGroupingRules::from_rules)
            .unwrap_or_default();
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
            diff_inline_mode: DiffInlineMode::from_wire(
                wire.diff_inline_mode.as_deref(),
                wire.diff_char_inline,
            ),
            diff_markdown_preview: wire.diff_markdown_preview,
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
            launch_at_login: wire.launch_at_login,
            silent_start: wire.silent_start,
            global_hotkey: wire
                .global_hotkey
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty()),
            activity: wire.activity.sanitized(),
            command_palette_mru: wire
                .command_palette_mru
                .into_iter()
                .filter(|key| !key.trim().is_empty())
                .take(12)
                .collect(),
            log_retention_days: wire.log_retention_days.filter(|&days| days > 0),
            auto_refresh_interval_secs: wire.auto_refresh_interval_secs.filter(|&secs| secs > 0),
            tab_bar_display_mode: wire.tab_bar_display_mode,
            pet,
            ui_zoom: sanitize_ui_zoom(wire.ui_zoom),
            code_diff_font_size: sanitize_code_diff_font_size(wire.code_diff_font_size),
            window_bounds: wire.window_bounds.and_then(SavedWindowBounds::sanitized),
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
            pull_action: PullAction::default(),
            open_in_app: None,
            dock: DockSettings::default(),
            commit_graph_column_widths: None,
            commit_graph_column_order: None,
            commit_graph_hidden_columns: Vec::new(),
            highlight_commit_chain: false,
            launch_at_login: false,
            silent_start: false,
            global_hotkey: None,
            activity: ActivitySettings::default(),
            command_palette_mru: Vec::new(),
            log_retention_days: None,
            auto_refresh_interval_secs: default_auto_refresh_interval_secs(),
            tab_bar_display_mode: TabBarDisplayMode::default(),
            pet: PetSettings::default(),
            ui_zoom: UI_ZOOM_DEFAULT,
            code_diff_font_size: CODE_DIFF_FONT_SIZE_DEFAULT,
            window_bounds: None,
        }
    }
}

impl AppSettings {
    pub(crate) fn load(path: &Path) -> Self {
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

pub(crate) fn save(path: &Path, settings: &AppSettings) -> io::Result<()> {
    save_json(path, settings)
}

pub(crate) fn save_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "Path has no file name"))?;

    fs::create_dir_all(parent)?;
    let (temporary_path, mut file) = create_unique_file(parent, file_name, "tmp")?;
    let temporary = TemporaryFile::new(temporary_path);

    file.write_all(&serde_json::to_vec(value)?)?;
    file.sync_all()?;
    drop(file);

    replace_file(&temporary.path, path)?;
    Ok(())
}

pub(crate) fn default_path() -> PathBuf {
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("dev.GitHunk.GitHunk")
        })
        .unwrap_or_else(std::env::temp_dir);
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("GitHunk");
    #[cfg(all(unix, not(target_os = "macos")))]
    let base = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".githunk"))
        .unwrap_or_else(std::env::temp_dir);
    base.join(FILE_NAME)
}

pub(crate) const DEFAULT_AUTO_REFRESH_INTERVAL_SECS: u32 = 300;

fn default_auto_refresh_interval_secs() -> Option<u32> {
    Some(DEFAULT_AUTO_REFRESH_INTERVAL_SECS)
}

fn settings_version() -> u8 {
    SETTINGS_VERSION
}

fn deserialize_theme<'de, D>(deserializer: D) -> Result<ThemePreference, D::Error>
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

fn deserialize_language<'de, D>(deserializer: D) -> Result<LanguagePreference, D::Error>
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

fn serialize_diff_mode<S>(mode: &DiffMode, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    serializer.serialize_str(match mode {
        DiffMode::Split => "split",
        _ => "unified",
    })
}

fn diff_mode_from_wire(value: Option<&str>) -> DiffMode {
    match value {
        Some("split") => DiffMode::Split,
        Some("unified") | None => DiffMode::Unified,
        Some(unknown) => {
            log::warn!("Unknown diff mode {unknown}; using unified");
            DiffMode::Unified
        }
    }
}

fn sanitize_positive_f32(value: Option<f32>) -> Option<f32> {
    value.filter(|v| v.is_finite() && *v > 0.0)
}

fn sanitize_diff_split_ratio(value: Option<f32>) -> Option<f32> {
    value
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(DIFF_SPLIT_RATIO_MIN, DIFF_SPLIT_RATIO_MAX))
}

fn sanitize_column_widths(widths: Option<[f32; 6]>) -> Option<[f32; 6]> {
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

fn sanitize_column_order(order: Option<Vec<String>>) -> Option<[crate::CommitGraphColumn; 6]> {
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

fn sanitize_hidden_columns(hidden: Vec<String>) -> Vec<crate::CommitGraphColumn> {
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

fn serialize_bottom_panel_tab<S>(tab: &BottomPanelTab, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    serializer.serialize_str(match tab {
        BottomPanelTab::Terminal => "terminal",
        BottomPanelTab::RepoLog => "repo_log",
        BottomPanelTab::Reflog => "reflog",
        BottomPanelTab::AppLog => "app_log",
    })
}

fn deserialize_bottom_panel_tab<'de, D>(deserializer: D) -> Result<BottomPanelTab, D::Error>
where
    D: Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(match value.as_str() {
        Some("terminal") => BottomPanelTab::Terminal,
        Some("reflog") => BottomPanelTab::Reflog,
        Some("app_log") => BottomPanelTab::AppLog,
        Some("repo_log") => BottomPanelTab::RepoLog,
        _ => {
            log::warn!("Unknown bottom panel tab {value}; using repo_log");
            BottomPanelTab::RepoLog
        }
    })
}

fn create_unique_file(
    parent: &Path,
    file_name: &std::ffi::OsStr,
    extension: &str,
) -> io::Result<(PathBuf, File)> {
    loop {
        let id = NEXT_FILE_ID.fetch_add(1, Ordering::Relaxed);
        let mut name = file_name.to_os_string();
        name.push(format!(".{}.{id}.{extension}", std::process::id()));
        let path = parent.join(name);

        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}

fn replace_file(temporary: &Path, path: &Path) -> io::Result<()> {
    #[cfg(not(target_os = "windows"))]
    {
        fs::rename(temporary, path)
    }

    #[cfg(target_os = "windows")]
    {
        match fs::rename(temporary, path) {
            Ok(()) => Ok(()),
            Err(error) if path.exists() => replace_existing_on_windows(temporary, path, error),
            Err(error) => Err(error),
        }
    }
}

#[cfg(target_os = "windows")]
fn replace_existing_on_windows(
    temporary: &Path,
    path: &Path,
    original_error: io::Error,
) -> io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "Settings path has no file name"))?;
    let (backup_path, file) = create_unique_file(parent, file_name, "bak")?;
    drop(file);
    let mut backup = TemporaryFile::new(backup_path);

    fs::copy(path, &backup.path)?;
    fs::remove_file(path)?;

    if let Err(error) = fs::rename(temporary, path) {
        if let Err(restore_error) = fs::rename(&backup.path, path) {
            backup.remove_on_drop = false;
            log::warn!(
                "Could not replace {} or restore its backup at {}: {restore_error}",
                path.display(),
                backup.path.display()
            );
        }

        return Err(error);
    }

    log::warn!(
        "Could not rename over {} directly: {original_error}; replaced it using a backup",
        path.display()
    );
    Ok(())
}

struct TemporaryFile {
    path: PathBuf,
    remove_on_drop: bool,
}

impl TemporaryFile {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            remove_on_drop: true,
        }
    }
}

impl Drop for TemporaryFile {
    fn drop(&mut self) {
        if !self.remove_on_drop {
            return;
        }

        match fs::remove_file(&self.path) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => log::warn!(
                "Could not remove temporary file {}: {error}",
                self.path.display()
            ),
        }
    }
}

#[cfg(test)]
mod tests;

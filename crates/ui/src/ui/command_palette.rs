use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::diff::DiffMode;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, Entity, Focusable, FontWeight, HighlightStyle, ScrollStrategy, SharedString,
    StyledText, Subscription, UniformListScrollHandle, Window, div, px, rems,
};

use crate::settings::{PullAction, ThemePreference};
use crate::state::repo_tab::{CenterView, RepoTab};
use crate::{BottomPanelTab, SettingsSection};

pub const COMMAND_PALETTE_MRU_LIMIT: usize = 12;
const RECENTLY_USED_DISPLAY_LIMIT: usize = 5;
const PALETTE_ROW_HEIGHT_PX: f32 = 30.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandPaletteAction {
    FetchAll,
    PullDefault,
    PullRebase,
    Push,
    Refresh,
    StageAll,
    UnstageAll,
    Commit,
    Stash,
    PopStash,
    Undo,
    Redo,
    SoloCurrentBranch,
    SoloCurrentBranchWithRemote,
    SoloBranch(String),
    ClearHistoryVisibility,
    SwitchBranch(String),
    SwitchWorktree { tab_id: u64, path: PathBuf },
    EnterSubmodule { tab_id: u64, path: PathBuf },
    ReturnToParentRepo { tab_id: u64, path: PathBuf },
    CloseCurrentTab,
    CloseOtherTabs,
    CloseTabsToRight,
    CloseAllTabs,
    OpenRepository,
    OpenRepoSource(String),
    OpenForgeAuth,
    OpenForgePullRequests,
    OpenForgeIssues,
    PluginCommand(String),
    CloneRepository,
    InitRepository,
    OpenWorkspace,
    CreateWorkspace,
    SearchCommits,
    SearchSidebar,
    FocusBranchSearch,
    JumpToHead,
    OpenDiffSearch,
    CloseDiffSearch,
    DiffNextHunk,
    DiffPrevHunk,
    DiffStageHunk,
    DiffUnstageHunk,
    DiffDiscardHunk,
    ToggleTabBarDisplayMode,
    ResetCommitGraphColumns,
    OpenActivity,
    OpenSettings,
    OpenSettingsSection(SettingsSection),
    InstallCli,
    UninstallCli,
    OpenHub,
    OpenInExternalApp(String),
    SetSidebarCollapsed(bool),
    SetInspectorCollapsed(bool),
    SetLogPanelOpen(bool),
    OpenTerminal,
    NewTerminal,
    CloseTerminal,
    ToggleDiffMode,
    ShowCommitGraph,
    OpenWorkspaceFile(PathBuf),
    OpenRecentRepository(PathBuf),
    SetTheme(ThemePreference),
    PetWake,
    PetFeedTreat,
    PetDoTrick,
    PetRandomOutfit,
    PetPerimeterLap,
    PetThrowToy,
    PetToggleCursorChase,
    PetToggleHabitat,
    PetToggleFocus25,
    PetToggleQuietMode,
    PetOpenGrowthCard,
}

impl CommandPaletteAction {
    pub fn mru_key(&self) -> String {
        match self {
            Self::FetchAll => "git.fetch_all".into(),
            Self::PullDefault => "git.pull_default".into(),
            Self::PullRebase => "git.pull_rebase".into(),
            Self::Push => "git.push".into(),
            Self::Refresh => "git.refresh".into(),
            Self::StageAll => "git.stage_all".into(),
            Self::UnstageAll => "git.unstage_all".into(),
            Self::Commit => "git.commit".into(),
            Self::Stash => "git.stash".into(),
            Self::PopStash => "git.pop_stash".into(),
            Self::Undo => "git.undo".into(),
            Self::Redo => "git.redo".into(),
            Self::SoloCurrentBranch => "git.solo_current".into(),
            Self::SoloCurrentBranchWithRemote => "git.solo_current_remote".into(),
            Self::SoloBranch(branch) => format!("solo_branch:{branch}"),
            Self::ClearHistoryVisibility => "git.clear_visibility".into(),
            Self::SwitchBranch(branch) => format!("branch:{branch}"),
            Self::SwitchWorktree { path, .. } => format!("worktree:{}", path.display()),
            Self::EnterSubmodule { path, .. } => format!("submodule:{}", path.display()),
            Self::ReturnToParentRepo { .. } => "repo.return_to_parent".into(),
            Self::CloseCurrentTab => "tab.close_current".into(),
            Self::CloseOtherTabs => "tab.close_others".into(),
            Self::CloseTabsToRight => "tab.close_right".into(),
            Self::CloseAllTabs => "tab.close_all".into(),
            Self::OpenRepository => "repo.open".into(),
            Self::OpenRepoSource(id) => format!("repo.source:{id}"),
            Self::OpenForgeAuth => "forge.auth".into(),
            Self::OpenForgePullRequests => "forge.pull_requests".into(),
            Self::OpenForgeIssues => "forge.issues".into(),
            Self::PluginCommand(id) => format!("plugin:{id}"),
            Self::CloneRepository => "repo.clone".into(),
            Self::InitRepository => "repo.init".into(),
            Self::OpenWorkspace => "repo.open_workspace".into(),
            Self::CreateWorkspace => "repo.create_workspace".into(),
            Self::SearchCommits => "view.search_commits".into(),
            Self::SearchSidebar => "view.search_sidebar".into(),
            Self::FocusBranchSearch => "view.search_branches".into(),
            Self::JumpToHead => "view.jump_to_head".into(),
            Self::OpenDiffSearch => "view.open_diff_search".into(),
            Self::CloseDiffSearch => "view.close_diff_search".into(),
            Self::DiffNextHunk => "diff.next_hunk".into(),
            Self::DiffPrevHunk => "diff.prev_hunk".into(),
            Self::DiffStageHunk => "diff.stage_hunk".into(),
            Self::DiffUnstageHunk => "diff.unstage_hunk".into(),
            Self::DiffDiscardHunk => "diff.discard_hunk".into(),
            Self::ToggleTabBarDisplayMode => "view.toggle_tab_bar_mode".into(),
            Self::ResetCommitGraphColumns => "view.reset_graph_columns".into(),
            Self::OpenActivity => "view.open_activity".into(),
            Self::OpenSettings => "settings.open".into(),
            Self::OpenSettingsSection(SettingsSection::General) => "settings.general".into(),
            Self::OpenSettingsSection(SettingsSection::Activity) => "settings.activity".into(),
            Self::InstallCli => "cli.install".into(),
            Self::UninstallCli => "cli.uninstall".into(),
            Self::OpenHub => "view.open_hub".into(),
            Self::OpenInExternalApp(app_id) => format!("repo.open_in:{app_id}"),
            Self::SetSidebarCollapsed(_) => "view.sidebar".into(),
            Self::SetInspectorCollapsed(_) => "view.inspector".into(),
            Self::SetLogPanelOpen(_) => "view.log_panel".into(),
            Self::OpenTerminal => "terminal.open".into(),
            Self::NewTerminal => "terminal.new".into(),
            Self::CloseTerminal => "terminal.close".into(),
            Self::ToggleDiffMode => "view.toggle_diff_mode".into(),
            Self::ShowCommitGraph => "view.show_graph".into(),
            Self::OpenWorkspaceFile(path) => format!("file:{}", path.display()),
            Self::OpenRecentRepository(path) => format!("recent_repo:{}", path.display()),
            Self::SetTheme(theme) => format!("theme:{}", theme.as_str()),
            Self::PetWake => "pet.wake".into(),
            Self::PetFeedTreat => "pet.feed_treat".into(),
            Self::PetDoTrick => "pet.do_trick".into(),
            Self::PetRandomOutfit => "pet.random_outfit".into(),
            Self::PetPerimeterLap => "pet.perimeter_lap".into(),
            Self::PetThrowToy => "pet.throw_toy".into(),
            Self::PetToggleCursorChase => "pet.toggle_cursor_chase".into(),
            Self::PetToggleHabitat => "pet.toggle_habitat".into(),
            Self::PetToggleFocus25 => "pet.toggle_focus_25".into(),
            Self::PetToggleQuietMode => "pet.toggle_quiet_mode".into(),
            Self::PetOpenGrowthCard => "pet.open_growth_card".into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct CommandPaletteWorktree {
    pub label: String,
    pub branch: Option<String>,
    pub path: PathBuf,
    pub is_current: bool,
    pub is_main: bool,
}

#[derive(Clone, Debug)]
pub struct CommandPaletteSubmodule {
    pub name: String,
    pub path: PathBuf,
}

#[derive(Clone, Debug)]
pub struct CommandPaletteExternalApp {
    pub id: String,
    pub label: String,
    pub is_default: bool,
}

#[derive(Clone, Debug)]
pub struct CommandPaletteRepoSnapshot {
    pub tab_id: u64,
    pub busy: bool,
    pub current_branch: String,
    pub branches: Vec<String>,
    pub worktrees: Vec<CommandPaletteWorktree>,
    pub submodules: Vec<CommandPaletteSubmodule>,
    pub parent_repo_name: Option<String>,
    pub parent_repo_path: Option<PathBuf>,
    pub unstaged_count: usize,
    pub staged_count: usize,
    pub stash_count: usize,
    pub can_commit: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub has_head: bool,
    pub has_visibility_filter: bool,
    pub sidebar_collapsed: bool,
    pub center_view: CenterView,
    pub diff_search_open: bool,
    pub active_worktree: PathBuf,
    pub workspace_files: Arc<[PathBuf]>,
}

#[derive(Clone, Debug, Default)]
pub struct CommandPalettePetSnapshot {
    pub species: githunk_pet::PetSpecies,
    pub habitat: githunk_pet::PetHabitatMode,
    pub quiet_mode: bool,
    pub cursor_chase: bool,
    pub focus_running: bool,
}

#[derive(Clone, Debug)]
pub struct CommandPaletteRepoSource {
    pub id: String,
    pub label: String,
    pub keywords: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct CommandPaletteForgeSnapshot {
    pub provider_names: Vec<String>,
    pub active_target_label: Option<String>,
    pub active_provider_name: Option<String>,
}

#[derive(Clone, Debug)]
pub struct PluginCommandItem {
    pub id: String,
    pub category: String,
    pub label: String,
    pub detail: Option<String>,
    pub icon: AssetIconName,
    pub keywords: Vec<String>,
    pub disabled: bool,
}

#[derive(Clone, Debug)]
pub struct CommandPaletteSnapshot {
    pub repo: Option<CommandPaletteRepoSnapshot>,
    pub tab_count: usize,
    pub active_tab_index: Option<usize>,
    pub repo_sources: Vec<CommandPaletteRepoSource>,
    pub forge: Option<CommandPaletteForgeSnapshot>,
    pub plugin_commands: Vec<PluginCommandItem>,
    pub default_pull: PullAction,
    pub external_apps: Vec<CommandPaletteExternalApp>,
    pub inspector_collapsed: bool,
    pub log_panel_open: bool,
    pub bottom_panel_tab: BottomPanelTab,
    pub terminal_session_count: usize,
    pub diff_mode: DiffMode,
    pub recent_repositories: Vec<PathBuf>,
    pub recent_workspace_groups: Vec<(String, Vec<PathBuf>)>,
    pub current_theme: ThemePreference,
    pub pet: CommandPalettePetSnapshot,
    pub mru_keys: Vec<String>,
    pub shortcuts: HashMap<String, SharedString>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteQueryMode {
    CommandsOnly,
    FilesOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaletteEntryKind {
    Command,
    WorkspaceFile,
    Branch,
    Worktree,
    Submodule,
    RecentRepository,
}

#[derive(Clone, Debug)]
struct PaletteEntrySearchIndex {
    label_lower: String,
    category_lower: String,
    full_lower: String,
    detail_lower: Option<String>,
    keyword_lowers: Vec<String>,
}

impl PaletteEntrySearchIndex {
    fn new(category: &str, label: &str, detail: Option<&str>, keywords: &[&str]) -> Self {
        let label_lower = label.to_lowercase();
        let category_lower = category.to_lowercase();
        let full_lower = format!("{category_lower}: {label_lower}");
        let detail_lower = detail.map(str::to_lowercase);
        let keyword_lowers = keywords.iter().map(|kw| kw.to_lowercase()).collect();
        Self {
            label_lower,
            category_lower,
            full_lower,
            detail_lower,
            keyword_lowers,
        }
    }
}

#[derive(Clone, Debug)]
struct PaletteEntry {
    mru_key: String,
    kind: PaletteEntryKind,
    category: SharedString,
    label: SharedString,
    detail: Option<SharedString>,
    shortcut: Option<SharedString>,
    icon: AssetIconName,
    search: Option<Arc<PaletteEntrySearchIndex>>,
    checked: bool,
    disabled: bool,
    priority_bonus: i32,
    action: CommandPaletteAction,
}

#[derive(Clone, Debug)]
struct PaletteGroup {
    label: SharedString,
    items: Vec<PaletteEntry>,
}

#[derive(Clone, Debug)]
struct FilteredEntry {
    entry: PaletteEntry,
    label_highlights: Vec<Range<usize>>,
}

#[derive(Clone, Debug)]
struct FilteredGroup {
    label: Option<SharedString>,
    items: Vec<FilteredEntry>,
}

#[derive(Clone, Debug)]
enum PaletteRow {
    Heading {
        label: SharedString,
        separator_above: bool,
    },
    Item(FilteredEntry),
}

#[derive(Clone, Debug)]
pub struct FilteredCommandPalette {
    mode: PaletteQueryMode,
    groups: Vec<FilteredGroup>,
    rows: Vec<PaletteRow>,
    matched_count: usize,
}

impl FilteredCommandPalette {
    fn from_groups(mode: PaletteQueryMode, groups: Vec<FilteredGroup>) -> Self {
        let mut rows = Vec::new();
        let mut matched_count = 0usize;
        for (ix, group) in groups.iter().enumerate() {
            if let Some(label) = &group.label {
                rows.push(PaletteRow::Heading {
                    label: label.clone(),
                    separator_above: ix > 0,
                });
            }
            matched_count += group.items.len();
            for item in &group.items {
                rows.push(PaletteRow::Item(item.clone()));
            }
        }
        Self {
            mode,
            groups,
            rows,
            matched_count,
        }
    }

    pub fn mode(&self) -> PaletteQueryMode {
        self.mode
    }

    pub fn matched_count(&self) -> usize {
        self.matched_count
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn first_enabled_row(&self) -> Option<usize> {
        self.rows.iter().position(|row| match row {
            PaletteRow::Item(item) => !item.entry.disabled,
            PaletteRow::Heading { .. } => false,
        })
    }

    pub fn next_enabled_row(&self, current: Option<usize>, delta: isize) -> Option<usize> {
        let len = self.rows.len();
        if len == 0 {
            return None;
        }
        let step_forward = delta >= 0;
        let start = match current {
            Some(ix) if ix < len => {
                if step_forward {
                    (ix + 1) % len
                } else {
                    (ix + len - 1) % len
                }
            }
            _ => {
                if step_forward {
                    0
                } else {
                    len - 1
                }
            }
        };
        for offset in 0..len {
            let ix = if step_forward {
                (start + offset) % len
            } else {
                (start + len - (offset % len)) % len
            };
            if let PaletteRow::Item(item) = &self.rows[ix]
                && !item.entry.disabled
            {
                return Some(ix);
            }
        }
        None
    }

    pub fn action_at_row(&self, row: usize) -> Option<CommandPaletteAction> {
        match self.rows.get(row) {
            Some(PaletteRow::Item(item)) if !item.entry.disabled => Some(item.entry.action.clone()),
            _ => None,
        }
    }

    pub fn action_at(&self, index: IndexPath) -> Option<CommandPaletteAction> {
        self.groups
            .get(index.section)
            .and_then(|group| group.items.get(index.row))
            .filter(|item| !item.entry.disabled)
            .map(|item| item.entry.action.clone())
    }

    pub fn all_actions(&self) -> Vec<(CommandPaletteAction, bool)> {
        self.groups
            .iter()
            .flat_map(|group| {
                group
                    .items
                    .iter()
                    .map(|item| (item.entry.action.clone(), item.entry.disabled))
            })
            .collect()
    }

    pub fn group_labels(&self) -> Vec<Option<String>> {
        self.groups
            .iter()
            .map(|group| group.label.as_ref().map(|label| label.to_string()))
            .collect()
    }
}

const BRANCH_STATIC_KEYWORDS: &[&str] = &["branch", "checkout", "switch", "open", "分支", "切换"];
const SOLO_BRANCH_INTENT_KEYWORDS: &[&str] =
    &["solo", "filter", "isolate", "only", "聚焦", "仅显示"];
const SOLO_BRANCH_STATIC_KEYWORDS: &[&str] = &[
    "solo",
    "filter",
    "isolate",
    "only",
    "branch",
    "聚焦",
    "仅显示",
    "分支",
];
const FILE_STATIC_KEYWORDS: &[&str] = &["file", "open", "workspace", "文件", "打开"];

struct LazyBranchCatalog {
    group_label: SharedString,
    category: SharedString,
    category_lower: String,
    current_branch: String,
    repo_busy: bool,
    branches: Vec<String>,
}

impl LazyBranchCatalog {
    fn make_entry(&self, branch: &str) -> PaletteEntry {
        let is_current = branch == self.current_branch;
        let action = CommandPaletteAction::SwitchBranch(branch.to_owned());
        PaletteEntry {
            mru_key: action.mru_key(),
            kind: PaletteEntryKind::Branch,
            category: self.category.clone(),
            label: crate::t!("command_palette.action.switch_branch", branch = branch)
                .to_string()
                .into(),
            detail: None,
            shortcut: None,
            icon: AssetIconName::GitBranch,
            search: None,
            checked: is_current,
            disabled: self.repo_busy || is_current,
            priority_bonus: 0,
            action,
        }
    }

    fn make_solo_entry(&self, branch: &str) -> PaletteEntry {
        let action = CommandPaletteAction::SoloBranch(branch.to_owned());
        PaletteEntry {
            mru_key: action.mru_key(),
            kind: PaletteEntryKind::Branch,
            category: self.category.clone(),
            label: crate::t!("command_palette.action.solo_branch", branch = branch)
                .to_string()
                .into(),
            detail: None,
            shortcut: None,
            icon: AssetIconName::Eye,
            search: None,
            checked: false,
            disabled: self.repo_busy,
            priority_bonus: 0,
            action,
        }
    }

    fn has_solo_intent(tokens: &[String]) -> bool {
        tokens.iter().any(|token| {
            SOLO_BRANCH_INTENT_KEYWORDS
                .iter()
                .any(|kw| *kw == token || kw.starts_with(token.as_str()))
        })
    }

    fn score_solo_branch(&self, branch: &str, tokens: &[String]) -> Option<i32> {
        let mut total_score = 0i32;
        for token in tokens {
            let mut best = 0i32;
            if branch.eq_ignore_ascii_case(token) {
                best = 220;
            } else if let Some(range) = find_case_insensitive_substring(branch, token) {
                let is_prefix = range.start == 0;
                let is_word_boundary = is_prefix
                    || branch[..range.start]
                        .chars()
                        .next_back()
                        .is_some_and(is_word_separator);
                best = if is_prefix {
                    160
                } else if is_word_boundary {
                    125
                } else {
                    95
                };
            } else if let Some(fuzzy_score) = fuzzy_match_score(branch, token) {
                best = fuzzy_score;
            }

            if self.category_lower == *token {
                best = best.max(92);
            } else if self.category_lower.starts_with(token.as_str()) {
                best = best.max(78);
            }

            for &kw in SOLO_BRANCH_STATIC_KEYWORDS {
                let kw_score = if kw == token {
                    85
                } else if kw.starts_with(token.as_str()) {
                    70
                } else if kw.contains(token.as_str()) {
                    55
                } else {
                    0
                };
                best = best.max(kw_score);
            }

            if best == 0 {
                return None;
            }
            total_score += best;
        }
        Some(total_score)
    }

    fn score_branch(&self, branch: &str, tokens: &[String]) -> Option<i32> {
        let mut total_score = 0i32;
        for token in tokens {
            let mut best = 0i32;
            if branch.eq_ignore_ascii_case(token) {
                best = 220;
            } else if let Some(range) = find_case_insensitive_substring(branch, token) {
                let is_prefix = range.start == 0;
                let is_word_boundary = is_prefix
                    || branch[..range.start]
                        .chars()
                        .next_back()
                        .is_some_and(is_word_separator);
                best = if is_prefix {
                    160
                } else if is_word_boundary {
                    125
                } else {
                    95
                };
            } else if let Some(fuzzy_score) = fuzzy_match_score(branch, token) {
                best = fuzzy_score;
            }

            if self.category_lower == *token {
                best = best.max(92);
            } else if self.category_lower.starts_with(token.as_str()) {
                best = best.max(78);
            }

            for &kw in BRANCH_STATIC_KEYWORDS {
                let kw_score = if kw == token {
                    85
                } else if kw.starts_with(token.as_str()) {
                    70
                } else if kw.contains(token.as_str()) {
                    55
                } else {
                    0
                };
                best = best.max(kw_score);
            }

            if best == 0 {
                return None;
            }
            total_score += best;
        }
        Some(total_score)
    }

    fn highlights_for_label(label: &str, tokens: &[String]) -> Vec<Range<usize>> {
        let mut highlights = Vec::new();
        for token in tokens {
            if let Some(range) = find_case_insensitive_substring(label, token) {
                highlights.push(range);
            } else if let Some((_, ranges)) = fuzzy_match_with_ranges(label, token) {
                highlights.extend(ranges);
            }
        }
        merge_ranges(highlights)
    }
}

struct IndexedWorkspaceFile {
    path: PathBuf,
    rel: String,
    file_name_start: usize,
    is_ascii: bool,
}

impl IndexedWorkspaceFile {
    fn from_path(path: PathBuf) -> Self {
        let raw = path.to_string_lossy();
        let rel = if raw.contains('\\') {
            raw.replace('\\', "/")
        } else {
            raw.into_owned()
        };
        let file_name_start = rel.rfind('/').map_or(0, |pos| pos + 1);
        let is_ascii = rel.is_ascii();
        Self {
            path,
            rel,
            file_name_start,
            is_ascii,
        }
    }

    #[inline]
    fn file_name(&self) -> &str {
        &self.rel[self.file_name_start..]
    }
}

struct LazyFileCatalog {
    group_label: SharedString,
    category: SharedString,
    category_lower: String,
    files: Arc<[PathBuf]>,
    indexed: Vec<IndexedWorkspaceFile>,
}

impl LazyFileCatalog {
    fn index_files(files: &Arc<[PathBuf]>) -> Vec<IndexedWorkspaceFile> {
        files
            .iter()
            .map(|p| IndexedWorkspaceFile::from_path(p.clone()))
            .collect()
    }

    fn make_entry(&self, file: &IndexedWorkspaceFile) -> PaletteEntry {
        let file_name = file.file_name().to_owned();
        let parent =
            (file.file_name_start > 1).then(|| file.rel[..file.file_name_start - 1].to_owned());
        let action = CommandPaletteAction::OpenWorkspaceFile(file.path.clone());
        PaletteEntry {
            mru_key: action.mru_key(),
            kind: PaletteEntryKind::WorkspaceFile,
            category: self.category.clone(),
            label: file_name.into(),
            detail: parent.map(Into::into),
            shortcut: None,
            icon: AssetIconName::FileCode,
            search: None,
            checked: false,
            disabled: false,
            priority_bonus: 0,
            action,
        }
    }

    fn score_file(&self, file: &IndexedWorkspaceFile, tokens: &[String]) -> Option<i32> {
        let rel = file.rel.as_str();
        let file_name = file.file_name();
        let mut total_score = 0i32;
        for token in tokens {
            let mut best = 0i32;
            if file.is_ascii && !token.is_ascii() {
                if self.category_lower == *token {
                    best = 70;
                } else if FILE_STATIC_KEYWORDS.iter().any(|kw| *kw == token) {
                    best = 60;
                }
                if best == 0 {
                    return None;
                }
                total_score += best;
                continue;
            }
            if file_name.eq_ignore_ascii_case(token) {
                best = 240;
            } else if let Some(range) = find_case_insensitive_substring(file_name, token) {
                let is_prefix = range.start == 0;
                let is_word_boundary = is_prefix
                    || file_name[..range.start]
                        .chars()
                        .next_back()
                        .is_some_and(is_word_separator);
                best = if is_prefix {
                    185
                } else if is_word_boundary {
                    150
                } else {
                    120
                };
            } else if let Some(fuzzy_score) = fuzzy_match_score(file_name, token) {
                best = fuzzy_score + 20;
            }

            if best < 120 {
                if rel.len() == token.len() && rel.eq_ignore_ascii_case(token) {
                    best = best.max(220);
                } else if let Some(range) = find_case_insensitive_substring(rel, token) {
                    let is_boundary = range.start == 0
                        || rel[..range.start]
                            .chars()
                            .next_back()
                            .is_some_and(is_word_separator);
                    best = best.max(if is_boundary { 115 } else { 95 });
                } else if let Some(fuzzy_score) = fuzzy_match_score(rel, token) {
                    best = best.max(fuzzy_score);
                }
            }

            if best == 0 {
                if self.category_lower == *token {
                    best = 70;
                } else if FILE_STATIC_KEYWORDS.iter().any(|kw| *kw == token) {
                    best = 60;
                }
            }

            if best == 0 {
                return None;
            }
            total_score += best;
        }
        Some(total_score)
    }
}

pub struct CommandPaletteCatalog {
    groups: Vec<PaletteGroup>,
    branches: Option<LazyBranchCatalog>,
    files: Option<LazyFileCatalog>,
    mru_ranks: HashMap<String, usize>,
    branch_mru_ranks: HashMap<String, usize>,
    file_mru_ranks: HashMap<String, usize>,
}

impl CommandPaletteCatalog {
    pub fn set_workspace_files(&mut self, files: Arc<[PathBuf]>) {
        if files.is_empty() {
            self.files = None;
            return;
        }
        let indexed = LazyFileCatalog::index_files(&files);
        if let Some(catalog) = &mut self.files {
            catalog.files = files;
            catalog.indexed = indexed;
        } else {
            let cat_file: SharedString = crate::t!("command_palette.category.file")
                .to_string()
                .into();
            self.files = Some(LazyFileCatalog {
                group_label: crate::t!("command_palette.group.files").to_string().into(),
                category_lower: cat_file.to_lowercase(),
                category: cat_file,
                files,
                indexed,
            });
        }
    }

    pub fn build(snapshot: &CommandPaletteSnapshot) -> Self {
        let mut groups = Vec::new();
        let mut lazy_branches: Option<LazyBranchCatalog> = None;
        let mut lazy_files: Option<LazyFileCatalog> = None;
        let mut mru_ranks = HashMap::with_capacity(snapshot.mru_keys.len());
        let mut branch_mru_ranks = HashMap::new();
        let mut file_mru_ranks = HashMap::new();
        for (ix, key) in snapshot.mru_keys.iter().enumerate() {
            mru_ranks.insert(key.clone(), ix);
            if let Some(branch) = key.strip_prefix("branch:") {
                branch_mru_ranks.entry(branch.to_owned()).or_insert(ix);
            } else if let Some(file) = key.strip_prefix("file:") {
                let normalized = if file.contains('\\') {
                    file.replace('\\', "/")
                } else {
                    file.to_owned()
                };
                file_mru_ranks.entry(normalized).or_insert(ix);
            }
        }

        let cat_git: SharedString = crate::t!("command_palette.category.git").to_string().into();
        let cat_branch: SharedString = crate::t!("command_palette.category.branch")
            .to_string()
            .into();
        let cat_worktree: SharedString = crate::t!("command_palette.category.worktree")
            .to_string()
            .into();
        let cat_tab: SharedString = crate::t!("command_palette.category.tab").to_string().into();
        let cat_repo: SharedString = crate::t!("command_palette.category.repo")
            .to_string()
            .into();
        let cat_view: SharedString = crate::t!("command_palette.category.view")
            .to_string()
            .into();
        let cat_terminal: SharedString = crate::t!("command_palette.category.terminal")
            .to_string()
            .into();
        let cat_settings: SharedString = crate::t!("command_palette.category.settings")
            .to_string()
            .into();
        let cat_pet: SharedString = crate::t!("command_palette.category.pet").to_string().into();

        // 1. Open & Navigation (Repo, Workspace, External Apps, Pages, Search)
        let mut nav_items = vec![
            entry(
                PaletteEntryKind::Command,
                cat_repo.clone(),
                crate::t!("hub.open").to_string(),
                None,
                snapshot.shortcuts.get("repo.open").cloned(),
                AssetIconName::FolderOpen,
                &["open", "repo", "repository", "folder", "打开", "仓库"],
                false,
                false,
                CommandPaletteAction::OpenRepository,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_repo.clone(),
                crate::t!("hub.clone").to_string(),
                None,
                None,
                AssetIconName::Download,
                &["clone", "repo", "repository", "git", "url", "克隆", "仓库"],
                false,
                false,
                CommandPaletteAction::CloneRepository,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_repo.clone(),
                crate::t!("hub.init").to_string(),
                None,
                None,
                AssetIconName::FolderPlus,
                &[
                    "init",
                    "initialize",
                    "create",
                    "new",
                    "repo",
                    "repository",
                    "初始化",
                    "新建",
                    "仓库",
                ],
                false,
                false,
                CommandPaletteAction::InitRepository,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_repo.clone(),
                crate::t!("hub.open_workspace").to_string(),
                None,
                None,
                AssetIconName::FolderTree,
                &["open", "workspace", "folder", "multi", "打开", "工作区"],
                false,
                false,
                CommandPaletteAction::OpenWorkspace,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_repo.clone(),
                crate::t!("command_palette.action.create_workspace").to_string(),
                None,
                None,
                AssetIconName::FolderPlus,
                &["create", "new", "workspace", "新建", "创建", "工作区"],
                false,
                false,
                CommandPaletteAction::CreateWorkspace,
            ),
        ];

        for source in &snapshot.repo_sources {
            let kws: Vec<&str> = source.keywords.iter().map(String::as_str).collect();
            nav_items.push(entry(
                PaletteEntryKind::Command,
                cat_repo.clone(),
                source.label.clone(),
                None,
                None,
                AssetIconName::Globe,
                &kws,
                false,
                false,
                CommandPaletteAction::OpenRepoSource(source.id.clone()),
            ));
        }

        if let Some(forge) = &snapshot.forge {
            let cat_forge: SharedString = "Forge".into();
            let has_target = forge.active_target_label.is_some();
            let detail_auth = if forge.provider_names.is_empty() {
                None
            } else {
                Some(forge.provider_names.join(" / "))
            };
            let target_detail = forge.active_target_label.clone();
            nav_items.push(entry(
                PaletteEntryKind::Command,
                cat_forge.clone(),
                "Connect Forge Account (GitHub / GitLab)".into(),
                detail_auth,
                None,
                AssetIconName::Globe,
                &[
                    "forge", "github", "gitlab", "oauth", "login", "auth", "token", "授权",
                    "登录", "账号",
                ],
                false,
                false,
                CommandPaletteAction::OpenForgeAuth,
            ));
            nav_items.push(entry(
                PaletteEntryKind::Command,
                cat_forge.clone(),
                "Pull Requests / Merge Requests".into(),
                target_detail.clone(),
                None,
                AssetIconName::GitBranch,
                &[
                    "forge", "github", "gitlab", "pr", "mr", "pull", "merge", "request",
                    "review", "拉取请求", "合并请求",
                ],
                false,
                !has_target,
                CommandPaletteAction::OpenForgePullRequests,
            ));
            nav_items.push(entry(
                PaletteEntryKind::Command,
                cat_forge,
                "Issues".into(),
                target_detail,
                None,
                AssetIconName::Search,
                &[
                    "forge", "github", "gitlab", "issue", "issues", "bug", "ticket",
                    "问题", "议题",
                ],
                false,
                !has_target,
                CommandPaletteAction::OpenForgeIssues,
            ));
        }

        for cmd in &snapshot.plugin_commands {
            let kws: Vec<&str> = cmd.keywords.iter().map(String::as_str).collect();
            nav_items.push(entry(
                PaletteEntryKind::Command,
                SharedString::from(cmd.category.clone()),
                cmd.label.clone(),
                cmd.detail.clone(),
                None,
                cmd.icon,
                &kws,
                false,
                cmd.disabled,
                CommandPaletteAction::PluginCommand(cmd.id.clone()),
            ));
        }

        let has_repo = snapshot.repo.is_some();
        for app in &snapshot.external_apps {
            let mut kws: Vec<&str> = vec![
                "open",
                "external",
                "editor",
                "app",
                "打开",
                "外部应用",
                app.id.as_str(),
                app.label.as_str(),
            ];
            if app.id == "finder" {
                kws.push("reveal");
                kws.push("访达");
            } else if app.id == "terminal" {
                kws.push("shell");
                kws.push("终端");
            }
            let action = CommandPaletteAction::OpenInExternalApp(app.id.clone());
            let label: SharedString = crate::t!("open_in.tooltip", app = &app.label)
                .to_string()
                .into();
            let search = Arc::new(PaletteEntrySearchIndex::new(
                cat_repo.as_ref(),
                label.as_ref(),
                None,
                &kws,
            ));
            nav_items.push(PaletteEntry {
                mru_key: action.mru_key(),
                kind: PaletteEntryKind::Command,
                category: cat_repo.clone(),
                label,
                detail: None,
                shortcut: None,
                icon: AssetIconName::FolderOpen,
                search: Some(search),
                checked: false,
                disabled: !has_repo,
                priority_bonus: if app.is_default { 8 } else { 0 },
                action,
            });
        }

        nav_items.extend([
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("graph.search_commits").to_string(),
                None,
                snapshot.shortcuts.get("search.commits").cloned(),
                AssetIconName::Search,
                &[
                    "open", "search", "find", "commit", "graph", "打开", "搜索", "提交",
                ],
                false,
                !has_repo,
                CommandPaletteAction::SearchCommits,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("command_palette.action.search_sidebar").to_string(),
                None,
                None,
                AssetIconName::Search,
                &[
                    "open",
                    "search",
                    "filter",
                    "sidebar",
                    "branch",
                    "tag",
                    "打开",
                    "侧边栏",
                    "搜索",
                ],
                false,
                !has_repo,
                CommandPaletteAction::SearchSidebar,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("command_palette.action.focus_branch_search").to_string(),
                None,
                snapshot.shortcuts.get("search.branches").cloned(),
                AssetIconName::GitBranch,
                &[
                    "search", "find", "filter", "branch", "branches", "搜索", "分支",
                ],
                false,
                !has_repo,
                CommandPaletteAction::FocusBranchSearch,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("command_palette.action.jump_to_head").to_string(),
                None,
                None,
                AssetIconName::ArrowUpFromLine,
                &[
                    "jump",
                    "go",
                    "head",
                    "current",
                    "commit",
                    "graph",
                    "跳转",
                    "当前提交",
                ],
                false,
                !snapshot.repo.as_ref().is_some_and(|repo| repo.has_head),
                CommandPaletteAction::JumpToHead,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("hub.activity").to_string(),
                None,
                snapshot.shortcuts.get("view.activity").cloned(),
                AssetIconName::Activity,
                &[
                    "open",
                    "activity",
                    "stats",
                    "review",
                    "report",
                    "打开",
                    "活跃度",
                    "统计",
                    "报表",
                ],
                false,
                false,
                CommandPaletteAction::OpenActivity,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_settings.clone(),
                crate::t!("settings.title").to_string(),
                None,
                None,
                AssetIconName::Settings,
                &[
                    "open",
                    "settings",
                    "preferences",
                    "config",
                    "打开",
                    "设置",
                    "偏好",
                ],
                false,
                false,
                CommandPaletteAction::OpenSettings,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_settings.clone(),
                crate::t!("command_palette.action.open_settings_general").to_string(),
                None,
                None,
                AssetIconName::Settings,
                &[
                    "open",
                    "settings",
                    "general",
                    "language",
                    "theme",
                    "打开",
                    "通用设置",
                ],
                false,
                false,
                CommandPaletteAction::OpenSettingsSection(SettingsSection::General),
            ),
            entry(
                PaletteEntryKind::Command,
                cat_settings.clone(),
                crate::t!("command_palette.action.open_settings_activity").to_string(),
                None,
                None,
                AssetIconName::Activity,
                &[
                    "open",
                    "settings",
                    "activity",
                    "alias",
                    "打开",
                    "活跃度设置",
                ],
                false,
                false,
                CommandPaletteAction::OpenSettingsSection(SettingsSection::Activity),
            ),
            entry(
                PaletteEntryKind::Command,
                cat_settings.clone(),
                crate::t!("command_palette.action.install_cli").to_string(),
                None,
                None,
                AssetIconName::Terminal,
                &[
                    "install",
                    "cli",
                    "shell",
                    "command",
                    "path",
                    "githunk",
                    "安装",
                    "命令行",
                ],
                false,
                false,
                CommandPaletteAction::InstallCli,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_settings.clone(),
                crate::t!("command_palette.action.uninstall_cli").to_string(),
                None,
                None,
                AssetIconName::Terminal,
                &[
                    "uninstall",
                    "remove",
                    "cli",
                    "shell",
                    "command",
                    "path",
                    "githunk",
                    "卸载",
                    "命令行",
                ],
                false,
                false,
                CommandPaletteAction::UninstallCli,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("hub.tab").to_string(),
                None,
                None,
                AssetIconName::House,
                &["open", "hub", "home", "recent", "打开", "欢迎"],
                false,
                false,
                CommandPaletteAction::OpenHub,
            ),
        ]);
        groups.push(PaletteGroup {
            label: crate::t!("command_palette.group.navigation")
                .to_string()
                .into(),
            items: nav_items,
        });

        // 2. Tabs (Close Current / Close Others / Close Right / Close All)
        let tab_count = snapshot.tab_count;
        let active_idx = snapshot.active_tab_index;
        let has_other_tabs = tab_count > 1;
        let has_right_tabs = active_idx.is_some_and(|idx| idx + 1 < tab_count);
        let can_close_current = active_idx.is_some();

        let tab_items = vec![
            entry(
                PaletteEntryKind::Command,
                cat_tab.clone(),
                crate::t!("command_palette.action.close_current_tab").to_string(),
                None,
                None,
                AssetIconName::Close,
                &["close", "tab", "current", "关闭", "当前", "标签页"],
                false,
                !can_close_current,
                CommandPaletteAction::CloseCurrentTab,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_tab.clone(),
                crate::t!("command_palette.action.close_other_tabs").to_string(),
                None,
                None,
                AssetIconName::Close,
                &["close", "other", "tabs", "关闭", "其他", "标签页"],
                false,
                !has_other_tabs,
                CommandPaletteAction::CloseOtherTabs,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_tab.clone(),
                crate::t!("command_palette.action.close_tabs_right").to_string(),
                None,
                None,
                AssetIconName::Close,
                &["close", "right", "tabs", "关闭", "右侧", "标签页"],
                false,
                !has_right_tabs,
                CommandPaletteAction::CloseTabsToRight,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_tab.clone(),
                crate::t!("command_palette.action.close_all_tabs").to_string(),
                None,
                None,
                AssetIconName::Close,
                &["close", "all", "tabs", "关闭", "全部", "标签页"],
                false,
                tab_count == 0,
                CommandPaletteAction::CloseAllTabs,
            ),
        ];

        groups.push(PaletteGroup {
            label: crate::t!("command_palette.group.tabs").to_string().into(),
            items: tab_items,
        });

        // 3. View, Panels & Terminal (State-aware Open/Close + Diff Controls)
        let mut view_items = Vec::new();
        let sidebar_collapsed = snapshot
            .repo
            .as_ref()
            .is_some_and(|repo| repo.sidebar_collapsed);
        view_items.push(if sidebar_collapsed {
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("command_palette.action.open_sidebar").to_string(),
                None,
                None,
                AssetIconName::PanelLeftOpen,
                &[
                    "open",
                    "show",
                    "expand",
                    "toggle",
                    "sidebar",
                    "left",
                    "panel",
                    "打开",
                    "展开",
                    "侧边栏",
                ],
                false,
                !has_repo,
                CommandPaletteAction::SetSidebarCollapsed(false),
            )
        } else {
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("command_palette.action.close_sidebar").to_string(),
                None,
                None,
                AssetIconName::PanelLeftClose,
                &[
                    "close",
                    "hide",
                    "collapse",
                    "toggle",
                    "sidebar",
                    "left",
                    "panel",
                    "关闭",
                    "收起",
                    "折叠",
                    "侧边栏",
                ],
                false,
                !has_repo,
                CommandPaletteAction::SetSidebarCollapsed(true),
            )
        });

        view_items.push(if snapshot.inspector_collapsed {
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("command_palette.action.open_inspector").to_string(),
                None,
                None,
                AssetIconName::PanelRightOpen,
                &[
                    "open",
                    "show",
                    "expand",
                    "toggle",
                    "inspector",
                    "right",
                    "panel",
                    "打开",
                    "展开",
                    "检查器",
                ],
                false,
                !has_repo,
                CommandPaletteAction::SetInspectorCollapsed(false),
            )
        } else {
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("command_palette.action.close_inspector").to_string(),
                None,
                None,
                AssetIconName::PanelRightClose,
                &[
                    "close",
                    "hide",
                    "collapse",
                    "toggle",
                    "inspector",
                    "right",
                    "panel",
                    "关闭",
                    "收起",
                    "折叠",
                    "检查器",
                ],
                false,
                !has_repo,
                CommandPaletteAction::SetInspectorCollapsed(true),
            )
        });

        view_items.push(if snapshot.log_panel_open {
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("command_palette.action.close_log_panel").to_string(),
                None,
                None,
                AssetIconName::PanelBottomClose,
                &[
                    "close",
                    "hide",
                    "toggle",
                    "bottom",
                    "log",
                    "panel",
                    "console",
                    "关闭",
                    "收起",
                    "控制台",
                    "底部面板",
                    "日志",
                ],
                false,
                false,
                CommandPaletteAction::SetLogPanelOpen(false),
            )
        } else {
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("command_palette.action.open_log_panel").to_string(),
                None,
                None,
                AssetIconName::PanelBottomOpen,
                &[
                    "open",
                    "show",
                    "toggle",
                    "bottom",
                    "log",
                    "panel",
                    "console",
                    "打开",
                    "控制台",
                    "底部面板",
                    "日志",
                ],
                false,
                false,
                CommandPaletteAction::SetLogPanelOpen(true),
            )
        });

        let terminal_open =
            snapshot.log_panel_open && snapshot.bottom_panel_tab == BottomPanelTab::Terminal;
        let can_close_terminal = snapshot.terminal_session_count > 1 || terminal_open;
        view_items.extend([
            entry(
                PaletteEntryKind::Command,
                cat_terminal.clone(),
                crate::t!("command_palette.action.open_terminal").to_string(),
                None,
                None,
                AssetIconName::Terminal,
                &["open", "show", "terminal", "shell", "打开", "终端"],
                false,
                false,
                CommandPaletteAction::OpenTerminal,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_terminal.clone(),
                crate::t!("terminal.new").to_string(),
                None,
                None,
                AssetIconName::Plus,
                &["open", "new", "create", "terminal", "shell", "新建", "终端"],
                false,
                false,
                CommandPaletteAction::NewTerminal,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_terminal.clone(),
                crate::t!("command_palette.action.close_terminal").to_string(),
                None,
                None,
                AssetIconName::Close,
                &["close", "kill", "terminal", "shell", "关闭", "终端"],
                false,
                !can_close_terminal,
                CommandPaletteAction::CloseTerminal,
            ),
        ]);

        let next_mode_label = match snapshot.diff_mode {
            DiffMode::Split => crate::t!("command_palette.action.diff_unified").to_string(),
            _ => crate::t!("command_palette.action.diff_split").to_string(),
        };
        let in_diff_or_preview = snapshot
            .repo
            .as_ref()
            .is_some_and(|repo| repo.center_view != CenterView::Graph);
        let in_diff_view = snapshot
            .repo
            .as_ref()
            .is_some_and(|repo| repo.center_view == CenterView::Diff);
        let diff_search_open = snapshot
            .repo
            .as_ref()
            .is_some_and(|repo| repo.diff_search_open);

        view_items.extend([
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                next_mode_label,
                None,
                None,
                AssetIconName::Eye,
                &[
                    "diff", "split", "unified", "mode", "toggle", "差异", "并排", "统一",
                ],
                false,
                !has_repo,
                CommandPaletteAction::ToggleDiffMode,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("command_palette.action.show_graph").to_string(),
                None,
                snapshot.shortcuts.get("diff.close").cloned(),
                AssetIconName::GitBranch,
                &[
                    "close",
                    "diff",
                    "preview",
                    "graph",
                    "history",
                    "关闭",
                    "差异",
                    "预览",
                    "提交图",
                    "历史",
                ],
                false,
                !in_diff_or_preview,
                CommandPaletteAction::ShowCommitGraph,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("command_palette.action.open_diff_search").to_string(),
                None,
                None,
                AssetIconName::Search,
                &["open", "find", "search", "diff", "打开", "差异", "搜索"],
                false,
                !in_diff_view,
                CommandPaletteAction::OpenDiffSearch,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("command_palette.action.close_diff_search").to_string(),
                None,
                None,
                AssetIconName::Close,
                &["close", "find", "search", "diff", "关闭", "差异", "搜索"],
                false,
                !diff_search_open,
                CommandPaletteAction::CloseDiffSearch,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("command_palette.action.diff_next_hunk").to_string(),
                None,
                snapshot.shortcuts.get("diff.next_hunk").cloned(),
                AssetIconName::ChevronDown,
                &["diff", "hunk", "next", "jump", "差异", "下一个", "变更块"],
                false,
                !in_diff_view,
                CommandPaletteAction::DiffNextHunk,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("command_palette.action.diff_prev_hunk").to_string(),
                None,
                snapshot.shortcuts.get("diff.prev_hunk").cloned(),
                AssetIconName::ChevronUp,
                &[
                    "diff",
                    "hunk",
                    "previous",
                    "prev",
                    "jump",
                    "差异",
                    "上一个",
                    "变更块",
                ],
                false,
                !in_diff_view,
                CommandPaletteAction::DiffPrevHunk,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("command_palette.action.diff_stage_hunk").to_string(),
                None,
                snapshot.shortcuts.get("diff.stage_hunk").cloned(),
                AssetIconName::Plus,
                &["diff", "hunk", "stage", "暂存", "变更块"],
                false,
                !in_diff_view,
                CommandPaletteAction::DiffStageHunk,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("command_palette.action.diff_unstage_hunk").to_string(),
                None,
                snapshot.shortcuts.get("diff.unstage_hunk").cloned(),
                AssetIconName::Minus,
                &["diff", "hunk", "unstage", "取消暂存", "变更块"],
                false,
                !in_diff_view,
                CommandPaletteAction::DiffUnstageHunk,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("command_palette.action.diff_discard_hunk").to_string(),
                None,
                snapshot.shortcuts.get("diff.discard_hunk").cloned(),
                AssetIconName::Trash,
                &["diff", "hunk", "discard", "revert", "丢弃", "变更块"],
                false,
                !in_diff_view,
                CommandPaletteAction::DiffDiscardHunk,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("command_palette.action.toggle_tab_bar_mode").to_string(),
                None,
                None,
                AssetIconName::PanelLeftOpen,
                &[
                    "tab",
                    "tabs",
                    "bar",
                    "vertical",
                    "horizontal",
                    "layout",
                    "toggle",
                    "标签栏",
                    "侧边",
                    "顶部",
                    "切换",
                ],
                false,
                false,
                CommandPaletteAction::ToggleTabBarDisplayMode,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_view.clone(),
                crate::t!("command_palette.action.reset_graph_columns").to_string(),
                None,
                None,
                AssetIconName::RefreshCw,
                &[
                    "reset",
                    "columns",
                    "graph",
                    "layout",
                    "default",
                    "重置",
                    "列宽",
                    "提交图",
                ],
                false,
                !has_repo,
                CommandPaletteAction::ResetCommitGraphColumns,
            ),
        ]);
        groups.push(PaletteGroup {
            label: crate::t!("command_palette.group.view").to_string().into(),
            items: view_items,
        });

        // 4. Git Operations
        if let Some(repo) = &snapshot.repo {
            let busy = repo.busy;
            let has_changes = repo.unstaged_count + repo.staged_count > 0;
            let mut git_items = vec![entry(
                PaletteEntryKind::Command,
                cat_git.clone(),
                crate::t!("toolbar.pull_fetch_all").to_string(),
                None,
                None,
                AssetIconName::CloudDownload,
                &["git", "fetch", "remote", "sync", "拉取", "获取"],
                false,
                busy,
                CommandPaletteAction::FetchAll,
            )];
            if snapshot.default_pull != PullAction::FetchAll {
                git_items.push(entry(
                    PaletteEntryKind::Command,
                    cat_git.clone(),
                    snapshot.default_pull.menu_label(),
                    None,
                    None,
                    AssetIconName::ArrowDownToLine,
                    &["git", "pull", "remote", "sync", "拉取"],
                    false,
                    busy,
                    CommandPaletteAction::PullDefault,
                ));
            }
            if snapshot.default_pull != PullAction::Rebase {
                git_items.push(entry(
                    PaletteEntryKind::Command,
                    cat_git.clone(),
                    crate::t!("toolbar.pull_rebase").to_string(),
                    None,
                    None,
                    AssetIconName::ArrowDownToLine,
                    &["git", "pull", "rebase", "变基", "拉取"],
                    false,
                    busy,
                    CommandPaletteAction::PullRebase,
                ));
            }
            git_items.extend([
                entry(
                    PaletteEntryKind::Command,
                    cat_git.clone(),
                    crate::t!("toolbar.push").to_string(),
                    None,
                    None,
                    AssetIconName::ArrowUpFromLine,
                    &["git", "push", "remote", "推送"],
                    false,
                    busy,
                    CommandPaletteAction::Push,
                ),
                entry(
                    PaletteEntryKind::Command,
                    cat_git.clone(),
                    crate::t!("command_palette.action.refresh").to_string(),
                    None,
                    snapshot.shortcuts.get("git.refresh").cloned(),
                    AssetIconName::RefreshCw,
                    &["git", "refresh", "reload", "fetch", "刷新"],
                    false,
                    busy,
                    CommandPaletteAction::Refresh,
                ),
                entry(
                    PaletteEntryKind::Command,
                    cat_git.clone(),
                    crate::t!("files.stage_all").to_string(),
                    None,
                    None,
                    AssetIconName::Check,
                    &["git", "stage", "add", "all", "暂存", "全部暂存"],
                    false,
                    busy || repo.unstaged_count == 0,
                    CommandPaletteAction::StageAll,
                ),
                entry(
                    PaletteEntryKind::Command,
                    cat_git.clone(),
                    crate::t!("files.unstage_all").to_string(),
                    None,
                    None,
                    AssetIconName::CornerDownLeft,
                    &["git", "unstage", "reset", "all", "取消暂存"],
                    false,
                    busy || repo.staged_count == 0,
                    CommandPaletteAction::UnstageAll,
                ),
                entry(
                    PaletteEntryKind::Command,
                    cat_git.clone(),
                    crate::t!("command_palette.action.commit").to_string(),
                    None,
                    snapshot.shortcuts.get("git.commit").cloned(),
                    AssetIconName::Check,
                    &["git", "commit", "提交"],
                    false,
                    busy || !repo.can_commit,
                    CommandPaletteAction::Commit,
                ),
                entry(
                    PaletteEntryKind::Command,
                    cat_git.clone(),
                    crate::t!("command_palette.action.stash").to_string(),
                    None,
                    None,
                    AssetIconName::Archive,
                    &["git", "stash", "save", "储藏", "暂存"],
                    false,
                    busy || !has_changes,
                    CommandPaletteAction::Stash,
                ),
                entry(
                    PaletteEntryKind::Command,
                    cat_git.clone(),
                    crate::t!("command_palette.action.pop_stash").to_string(),
                    None,
                    None,
                    AssetIconName::ArchiveRestore,
                    &["git", "stash", "pop", "apply", "恢复"],
                    false,
                    busy || repo.stash_count == 0,
                    CommandPaletteAction::PopStash,
                ),
                entry(
                    PaletteEntryKind::Command,
                    cat_git.clone(),
                    crate::t!("command_palette.action.undo").to_string(),
                    None,
                    snapshot.shortcuts.get("git.undo").cloned(),
                    AssetIconName::CornerDownLeft,
                    &["git", "undo", "revert", "撤销"],
                    false,
                    busy || !repo.can_undo,
                    CommandPaletteAction::Undo,
                ),
                entry(
                    PaletteEntryKind::Command,
                    cat_git.clone(),
                    crate::t!("command_palette.action.redo").to_string(),
                    None,
                    snapshot.shortcuts.get("git.redo").cloned(),
                    AssetIconName::RefreshCw,
                    &["git", "redo", "重做"],
                    false,
                    busy || !repo.can_redo,
                    CommandPaletteAction::Redo,
                ),
                entry(
                    PaletteEntryKind::Command,
                    cat_git.clone(),
                    crate::t!("command_palette.action.solo_current_branch").to_string(),
                    None,
                    None,
                    AssetIconName::Eye,
                    &[
                        "git",
                        "solo",
                        "current",
                        "branch",
                        "filter",
                        "isolate",
                        "only",
                        "聚焦",
                        "当前分支",
                        "仅显示",
                    ],
                    false,
                    busy || repo.current_branch.is_empty(),
                    CommandPaletteAction::SoloCurrentBranch,
                ),
                entry(
                    PaletteEntryKind::Command,
                    cat_git.clone(),
                    crate::t!("command_palette.action.solo_current_branch_remote").to_string(),
                    None,
                    None,
                    AssetIconName::Eye,
                    &[
                        "git",
                        "solo",
                        "current",
                        "branch",
                        "remote",
                        "upstream",
                        "filter",
                        "聚焦",
                        "当前分支",
                        "远程",
                    ],
                    false,
                    busy || repo.current_branch.is_empty(),
                    CommandPaletteAction::SoloCurrentBranchWithRemote,
                ),
                entry(
                    PaletteEntryKind::Command,
                    cat_git.clone(),
                    crate::t!("command_palette.action.clear_visibility").to_string(),
                    None,
                    None,
                    AssetIconName::Close,
                    &[
                        "git",
                        "solo",
                        "hide",
                        "clear",
                        "reset",
                        "all",
                        "show",
                        "visibility",
                        "filter",
                        "清除",
                        "取消聚焦",
                        "显示全部",
                    ],
                    false,
                    busy || !repo.has_visibility_filter,
                    CommandPaletteAction::ClearHistoryVisibility,
                ),
            ]);
            groups.push(PaletteGroup {
                label: crate::t!("command_palette.group.git").to_string().into(),
                items: git_items,
            });

            if !repo.branches.is_empty() {
                lazy_branches = Some(LazyBranchCatalog {
                    group_label: crate::t!("command_palette.group.branches")
                        .to_string()
                        .into(),
                    category_lower: cat_branch.to_lowercase(),
                    category: cat_branch.clone(),
                    current_branch: repo.current_branch.clone(),
                    repo_busy: busy,
                    branches: repo.branches.clone(),
                });
            }

            if !repo.workspace_files.is_empty() {
                let cat_file: SharedString = crate::t!("command_palette.category.file")
                    .to_string()
                    .into();
                let indexed = LazyFileCatalog::index_files(&repo.workspace_files);
                lazy_files = Some(LazyFileCatalog {
                    group_label: crate::t!("command_palette.group.files").to_string().into(),
                    category_lower: cat_file.to_lowercase(),
                    category: cat_file,
                    files: Arc::clone(&repo.workspace_files),
                    indexed,
                });
            }

            if repo.worktrees.len() > 1 {
                let worktree_items = repo
                    .worktrees
                    .iter()
                    .map(|wt| {
                        let detail = wt
                            .branch
                            .as_deref()
                            .filter(|b| !b.is_empty())
                            .map(|b| SharedString::from(b.to_string()));
                        let path_display = wt.path.display().to_string();
                        let mut kws: Vec<&str> = vec![
                            "worktree",
                            "switch",
                            "open",
                            "工作树",
                            wt.label.as_str(),
                            path_display.as_str(),
                        ];
                        if let Some(branch) = &wt.branch {
                            kws.push(branch.as_str());
                        }
                        let action = CommandPaletteAction::SwitchWorktree {
                            tab_id: repo.tab_id,
                            path: wt.path.clone(),
                        };
                        let label: SharedString = wt.label.clone().into();
                        let search = Arc::new(PaletteEntrySearchIndex::new(
                            cat_worktree.as_ref(),
                            label.as_ref(),
                            detail.as_deref(),
                            &kws,
                        ));
                        PaletteEntry {
                            mru_key: action.mru_key(),
                            kind: PaletteEntryKind::Worktree,
                            category: cat_worktree.clone(),
                            label,
                            detail,
                            shortcut: None,
                            icon: if wt.is_main {
                                AssetIconName::House
                            } else {
                                AssetIconName::FolderGit2
                            },
                            search: Some(search),
                            checked: wt.is_current,
                            disabled: wt.is_current,
                            priority_bonus: 0,
                            action,
                        }
                    })
                    .collect();
                groups.push(PaletteGroup {
                    label: crate::t!("command_palette.group.worktrees")
                        .to_string()
                        .into(),
                    items: worktree_items,
                });
            }

            if !repo.submodules.is_empty() || repo.parent_repo_path.is_some() {
                let cat_submodule: SharedString = crate::t!("command_palette.category.submodule")
                    .to_string()
                    .into();
                let mut submodule_items = Vec::new();
                if let Some(parent_path) = &repo.parent_repo_path {
                    let label: SharedString = match &repo.parent_repo_name {
                        Some(name) => crate::t!(
                            "command_palette.action.return_to_parent_named",
                            name = name.as_str()
                        )
                        .to_string()
                        .into(),
                        None => crate::t!("command_palette.action.return_to_parent")
                            .to_string()
                            .into(),
                    };
                    let detail = Some(SharedString::from(parent_path.display().to_string()));
                    let path_display = parent_path.display().to_string();
                    let kws: Vec<&str> = vec![
                        "parent",
                        "submodule",
                        "back",
                        "return",
                        "上级",
                        "父仓库",
                        "子模块",
                        path_display.as_str(),
                    ];
                    let action = CommandPaletteAction::ReturnToParentRepo {
                        tab_id: repo.tab_id,
                        path: parent_path.clone(),
                    };
                    let search = Arc::new(PaletteEntrySearchIndex::new(
                        cat_submodule.as_ref(),
                        label.as_ref(),
                        detail.as_deref(),
                        &kws,
                    ));
                    submodule_items.push(PaletteEntry {
                        mru_key: action.mru_key(),
                        kind: PaletteEntryKind::Submodule,
                        category: cat_submodule.clone(),
                        label,
                        detail,
                        shortcut: None,
                        icon: AssetIconName::CornerUpLeft,
                        search: Some(search),
                        checked: false,
                        disabled: false,
                        priority_bonus: 5,
                        action,
                    });
                }
                for sub in &repo.submodules {
                    let path_display = sub.path.display().to_string();
                    let detail = Some(SharedString::from(path_display.clone()));
                    let kws: Vec<&str> = vec![
                        "submodule",
                        "enter",
                        "open",
                        "子模块",
                        sub.name.as_str(),
                        path_display.as_str(),
                    ];
                    let action = CommandPaletteAction::EnterSubmodule {
                        tab_id: repo.tab_id,
                        path: sub.path.clone(),
                    };
                    let label: SharedString = sub.name.clone().into();
                    let search = Arc::new(PaletteEntrySearchIndex::new(
                        cat_submodule.as_ref(),
                        label.as_ref(),
                        detail.as_deref(),
                        &kws,
                    ));
                    submodule_items.push(PaletteEntry {
                        mru_key: action.mru_key(),
                        kind: PaletteEntryKind::Submodule,
                        category: cat_submodule.clone(),
                        label,
                        detail,
                        shortcut: None,
                        icon: AssetIconName::FolderGit2,
                        search: Some(search),
                        checked: false,
                        disabled: false,
                        priority_bonus: 0,
                        action,
                    });
                }
                groups.push(PaletteGroup {
                    label: crate::t!("command_palette.group.submodules")
                        .to_string()
                        .into(),
                    items: submodule_items,
                });
            }
        }

        // 5. Recent Repositories
        let active_worktree = snapshot.repo.as_ref().map(|repo| &repo.active_worktree);
        let build_recent_entry = |path: &PathBuf, ws_label: Option<&str>| -> PaletteEntry {
            let path_display = path.display().to_string();
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path_display.clone());
            let is_active = active_worktree.is_some_and(|active| active == path);
            let action = CommandPaletteAction::OpenRecentRepository(path.clone());
            let mut kws: Vec<&str> = vec![
                "open",
                "recent",
                "repo",
                "repository",
                "打开",
                "最近仓库",
                name.as_str(),
                path_display.as_str(),
            ];
            if let Some(ws) = ws_label {
                kws.push(ws);
            }
            let detail = shorten_path_for_display(path);
            let search = Arc::new(PaletteEntrySearchIndex::new(
                cat_repo.as_ref(),
                name.as_str(),
                Some(detail.as_str()),
                &kws,
            ));
            PaletteEntry {
                mru_key: action.mru_key(),
                kind: PaletteEntryKind::RecentRepository,
                category: cat_repo.clone(),
                label: name.into(),
                detail: Some(detail.into()),
                shortcut: None,
                icon: AssetIconName::FolderGit2,
                search: Some(search),
                checked: is_active,
                disabled: false,
                priority_bonus: 0,
                action,
            }
        };
        if !snapshot.recent_workspace_groups.is_empty() {
            for (ws_name, paths) in &snapshot.recent_workspace_groups {
                let items: Vec<PaletteEntry> = paths
                    .iter()
                    .map(|path| build_recent_entry(path, Some(ws_name.as_str())))
                    .collect();
                if !items.is_empty() {
                    groups.push(PaletteGroup {
                        label: SharedString::from(ws_name.clone()),
                        items,
                    });
                }
            }
        } else {
            let recent_items: Vec<PaletteEntry> = snapshot
                .recent_repositories
                .iter()
                .take(10)
                .map(|path| build_recent_entry(path, None))
                .collect();
            if !recent_items.is_empty() {
                groups.push(PaletteGroup {
                    label: crate::t!("hub.recent").to_string().into(),
                    items: recent_items,
                });
            }
        }

        // 6. Desktop pet
        let pet_items = if !snapshot.pet.species.is_visible() {
            vec![entry(
                PaletteEntryKind::Command,
                cat_pet.clone(),
                crate::t!("command_palette.action.pet_wake").to_string(),
                None,
                None,
                AssetIconName::Activity,
                &["pet", "wake", "show", "cat", "宠物", "桌面宠物", "唤出"],
                false,
                false,
                CommandPaletteAction::PetWake,
            )]
        } else {
            let toggle_habitat_label = match snapshot.pet.habitat {
                githunk_pet::PetHabitatMode::FreeRoam => {
                    githunk_pet::tr("pet.action.dock").to_string()
                }
                githunk_pet::PetHabitatMode::Docked => {
                    githunk_pet::tr("pet.action.undock").to_string()
                }
            };
            vec![
                entry(
                    PaletteEntryKind::Command,
                    cat_pet.clone(),
                    githunk_pet::tr("pet.action.feed_treat").to_string(),
                    None,
                    None,
                    AssetIconName::Activity,
                    &["pet", "feed", "treat", "snack", "宠物", "喂食", "零食"],
                    false,
                    false,
                    CommandPaletteAction::PetFeedTreat,
                ),
                entry(
                    PaletteEntryKind::Command,
                    cat_pet.clone(),
                    githunk_pet::tr("pet.action.do_trick").to_string(),
                    None,
                    None,
                    AssetIconName::Activity,
                    &["pet", "trick", "play", "宠物", "才艺", "表演"],
                    false,
                    false,
                    CommandPaletteAction::PetDoTrick,
                ),
                entry(
                    PaletteEntryKind::Command,
                    cat_pet.clone(),
                    githunk_pet::tr("pet.action.random_outfit").to_string(),
                    None,
                    None,
                    AssetIconName::Activity,
                    &[
                        "pet",
                        "outfit",
                        "accessory",
                        "dress",
                        "random",
                        "宠物",
                        "换装",
                        "装扮",
                    ],
                    false,
                    false,
                    CommandPaletteAction::PetRandomOutfit,
                ),
                entry(
                    PaletteEntryKind::Command,
                    cat_pet.clone(),
                    githunk_pet::tr("pet.action.perimeter_lap").to_string(),
                    None,
                    None,
                    AssetIconName::Activity,
                    &[
                        "pet",
                        "lap",
                        "run",
                        "zoomies",
                        "around",
                        "宠物",
                        "跑一圈",
                        "绕圈",
                    ],
                    false,
                    false,
                    CommandPaletteAction::PetPerimeterLap,
                ),
                entry(
                    PaletteEntryKind::Command,
                    cat_pet.clone(),
                    githunk_pet::tr("pet.action.throw_toy").to_string(),
                    None,
                    None,
                    AssetIconName::Activity,
                    &["pet", "toy", "throw", "ball", "宠物", "玩具", "丢球"],
                    false,
                    false,
                    CommandPaletteAction::PetThrowToy,
                ),
                entry(
                    PaletteEntryKind::Command,
                    cat_pet.clone(),
                    githunk_pet::tr("pet.action.chase_cursor").to_string(),
                    None,
                    None,
                    AssetIconName::Eye,
                    &["pet", "cursor", "chase", "mouse", "宠物", "追鼠标"],
                    snapshot.pet.cursor_chase,
                    false,
                    CommandPaletteAction::PetToggleCursorChase,
                ),
                entry(
                    PaletteEntryKind::Command,
                    cat_pet.clone(),
                    toggle_habitat_label,
                    None,
                    None,
                    AssetIconName::House,
                    &["pet", "dock", "roam", "float", "宠物", "漫游", "状态栏"],
                    false,
                    false,
                    CommandPaletteAction::PetToggleHabitat,
                ),
                entry(
                    PaletteEntryKind::Command,
                    cat_pet.clone(),
                    githunk_pet::tr("pet.action.quiet_mode").to_string(),
                    None,
                    None,
                    AssetIconName::Eye,
                    &[
                        "pet",
                        "quiet",
                        "mute",
                        "focus",
                        "宠物",
                        "安静模式",
                        "免打扰",
                    ],
                    snapshot.pet.quiet_mode,
                    false,
                    CommandPaletteAction::PetToggleQuietMode,
                ),
                entry(
                    PaletteEntryKind::Command,
                    cat_pet.clone(),
                    crate::t!("command_palette.action.pet_toggle_focus").to_string(),
                    None,
                    None,
                    AssetIconName::Activity,
                    &[
                        "pet",
                        "focus",
                        "pomodoro",
                        "timer",
                        "宠物",
                        "专注",
                        "番茄钟",
                    ],
                    snapshot.pet.focus_running,
                    false,
                    CommandPaletteAction::PetToggleFocus25,
                ),
                entry(
                    PaletteEntryKind::Command,
                    cat_pet.clone(),
                    githunk_pet::tr("pet.action.open_card").to_string(),
                    None,
                    None,
                    AssetIconName::Activity,
                    &["pet", "card", "growth", "atlas", "宠物", "成长", "图鉴"],
                    false,
                    false,
                    CommandPaletteAction::PetOpenGrowthCard,
                ),
            ]
        };
        groups.push(PaletteGroup {
            label: crate::t!("command_palette.group.pet").to_string().into(),
            items: pet_items,
        });

        // 7. Themes / Appearance
        let theme_items = [
            (
                ThemePreference::System,
                crate::t!("settings.theme.system").to_string(),
                &[
                    "theme",
                    "system",
                    "auto",
                    "appearance",
                    "外观",
                    "主题",
                    "跟随系统",
                ][..],
            ),
            (
                ThemePreference::Light,
                crate::t!("settings.theme.light").to_string(),
                &["theme", "light", "appearance", "外观", "主题", "浅色"][..],
            ),
            (
                ThemePreference::Dark,
                crate::t!("settings.theme.dark").to_string(),
                &["theme", "dark", "appearance", "外观", "主题", "深色"][..],
            ),
        ]
        .into_iter()
        .map(|(pref, label, kws)| {
            entry(
                PaletteEntryKind::Command,
                cat_settings.clone(),
                crate::t!("command_palette.action.theme", name = label).to_string(),
                None,
                None,
                AssetIconName::Eye,
                kws,
                snapshot.current_theme == pref,
                false,
                CommandPaletteAction::SetTheme(pref),
            )
        })
        .collect();
        groups.push(PaletteGroup {
            label: crate::t!("settings.appearance").to_string().into(),
            items: theme_items,
        });

        Self {
            groups,
            branches: lazy_branches,
            files: lazy_files,
            mru_ranks,
            branch_mru_ranks,
            file_mru_ranks,
        }
    }

    pub fn filter(&self, raw_query: &str) -> FilteredCommandPalette {
        let (mode, term) = parse_query(raw_query);
        let tokens: Vec<String> = term
            .split_whitespace()
            .map(|token| token.to_lowercase())
            .filter(|token| !token.is_empty())
            .collect();

        if tokens.is_empty() {
            return self.build_unfiltered(mode);
        }

        let mut enabled_matches: Vec<(i32, usize, FilteredEntry)> = Vec::new();
        let mut disabled_matches: Vec<(i32, usize, FilteredEntry)> = Vec::new();
        let mut order = 0usize;

        for group in &self.groups {
            for entry in &group.items {
                if !mode_allows(mode, entry.kind) {
                    continue;
                }
                order += 1;
                if let Some((mut score, highlights)) = score_entry(entry, &tokens) {
                    if let Some(&rank) = self.mru_ranks.get(&entry.mru_key) {
                        score += (COMMAND_PALETTE_MRU_LIMIT.saturating_sub(rank) as i32) * 3;
                    }
                    score += entry.priority_bonus;
                    let item = FilteredEntry {
                        entry: entry.clone(),
                        label_highlights: highlights,
                    };
                    if entry.disabled {
                        disabled_matches.push((score, order, item));
                    } else {
                        enabled_matches.push((score, order, item));
                    }
                }
            }
        }

        if mode_allows(mode, PaletteEntryKind::Branch)
            && let Some(branch_catalog) = &self.branches
        {
            let mut branch_enabled: Vec<(i32, usize, &str)> = Vec::new();
            let mut branch_disabled: Vec<(i32, usize, &str)> = Vec::new();
            for branch in &branch_catalog.branches {
                order += 1;
                if let Some(mut score) = branch_catalog.score_branch(branch, &tokens) {
                    if let Some(&rank) = self.branch_mru_ranks.get(branch.as_str()) {
                        score += (COMMAND_PALETTE_MRU_LIMIT.saturating_sub(rank) as i32) * 3;
                    }
                    let is_disabled =
                        branch_catalog.repo_busy || branch == &branch_catalog.current_branch;
                    if is_disabled {
                        branch_disabled.push((score, order, branch.as_str()));
                    } else {
                        branch_enabled.push((score, order, branch.as_str()));
                    }
                }
            }
            branch_enabled.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            for (score, ord, branch) in branch_enabled {
                let entry = branch_catalog.make_entry(branch);
                let highlights =
                    LazyBranchCatalog::highlights_for_label(entry.label.as_ref(), &tokens);
                enabled_matches.push((
                    score,
                    ord,
                    FilteredEntry {
                        entry,
                        label_highlights: highlights,
                    },
                ));
            }
            branch_disabled.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            for (score, ord, branch) in branch_disabled {
                let entry = branch_catalog.make_entry(branch);
                let highlights =
                    LazyBranchCatalog::highlights_for_label(entry.label.as_ref(), &tokens);
                disabled_matches.push((
                    score,
                    ord,
                    FilteredEntry {
                        entry,
                        label_highlights: highlights,
                    },
                ));
            }
            if LazyBranchCatalog::has_solo_intent(&tokens) {
                let mut solo_matches: Vec<(i32, usize, &str)> = Vec::new();
                for branch in &branch_catalog.branches {
                    order += 1;
                    if let Some(score) = branch_catalog.score_solo_branch(branch, &tokens) {
                        solo_matches.push((score, order, branch.as_str()));
                    }
                }
                solo_matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
                for (score, ord, branch) in solo_matches {
                    let entry = branch_catalog.make_solo_entry(branch);
                    let highlights =
                        LazyBranchCatalog::highlights_for_label(entry.label.as_ref(), &tokens);
                    let item = FilteredEntry {
                        entry,
                        label_highlights: highlights,
                    };
                    if branch_catalog.repo_busy {
                        disabled_matches.push((score, ord, item));
                    } else {
                        enabled_matches.push((score, ord, item));
                    }
                }
            }
        }

        if mode_allows(mode, PaletteEntryKind::WorkspaceFile)
            && let Some(file_catalog) = &self.files
        {
            let mut file_matches: Vec<(i32, usize, &IndexedWorkspaceFile)> = Vec::new();
            for file in &file_catalog.indexed {
                order += 1;
                if let Some(mut score) = file_catalog.score_file(file, &tokens) {
                    if !self.file_mru_ranks.is_empty()
                        && let Some(&rank) = self.file_mru_ranks.get(file.rel.as_str())
                    {
                        score += (COMMAND_PALETTE_MRU_LIMIT.saturating_sub(rank) as i32) * 3;
                    }
                    file_matches.push((score, order, file));
                }
            }
            file_matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            for (score, ord, file) in file_matches {
                let entry = file_catalog.make_entry(file);
                let highlights =
                    LazyBranchCatalog::highlights_for_label(entry.label.as_ref(), &tokens);
                enabled_matches.push((
                    score,
                    ord,
                    FilteredEntry {
                        entry,
                        label_highlights: highlights,
                    },
                ));
            }
        }

        enabled_matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        disabled_matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

        let mut groups = Vec::new();
        if !enabled_matches.is_empty() {
            groups.push(FilteredGroup {
                label: None,
                items: enabled_matches
                    .into_iter()
                    .map(|(_, _, item)| item)
                    .collect(),
            });
        }
        if !disabled_matches.is_empty() {
            groups.push(FilteredGroup {
                label: Some(
                    crate::t!("command_palette.group.unavailable")
                        .to_string()
                        .into(),
                ),
                items: disabled_matches
                    .into_iter()
                    .map(|(_, _, item)| item)
                    .collect(),
            });
        }

        FilteredCommandPalette::from_groups(mode, groups)
    }

    fn build_unfiltered(&self, mode: PaletteQueryMode) -> FilteredCommandPalette {
        let mut groups = Vec::new();
        let mut recent_keys_used = HashSet::new();

        if !self.mru_ranks.is_empty() {
            let mut recent_candidates: Vec<(usize, PaletteEntry)> = Vec::new();
            for group in &self.groups {
                for entry in &group.items {
                    if entry.disabled || !mode_allows(mode, entry.kind) {
                        continue;
                    }
                    if let Some(&rank) = self.mru_ranks.get(&entry.mru_key) {
                        recent_candidates.push((rank, entry.clone()));
                    }
                }
            }
            if mode_allows(mode, PaletteEntryKind::Branch)
                && let Some(branch_catalog) = &self.branches
                && !branch_catalog.repo_busy
            {
                for (key, &rank) in &self.mru_ranks {
                    if let Some(branch_name) = key.strip_prefix("branch:")
                        && branch_name != branch_catalog.current_branch
                        && branch_catalog.branches.iter().any(|b| b == branch_name)
                    {
                        recent_candidates.push((rank, branch_catalog.make_entry(branch_name)));
                    }
                }
            }
            if mode_allows(mode, PaletteEntryKind::WorkspaceFile)
                && let Some(file_catalog) = &self.files
            {
                for (rel_path, &rank) in &self.file_mru_ranks {
                    if let Some(file) = file_catalog.indexed.iter().find(|f| f.rel == *rel_path) {
                        recent_candidates.push((rank, file_catalog.make_entry(file)));
                    }
                }
            }
            recent_candidates.sort_by_key(|(rank, _)| *rank);
            let recent_items: Vec<FilteredEntry> = recent_candidates
                .into_iter()
                .filter(|(_, entry)| recent_keys_used.insert(entry.mru_key.clone()))
                .take(RECENTLY_USED_DISPLAY_LIMIT)
                .map(|(_, entry)| FilteredEntry {
                    entry,
                    label_highlights: Vec::new(),
                })
                .collect();
            if !recent_items.is_empty() {
                groups.push(FilteredGroup {
                    label: Some(crate::t!("command_palette.group.recent").to_string().into()),
                    items: recent_items,
                });
            }
        }

        let mut disabled_items = Vec::new();
        for group in &self.groups {
            let mut enabled_items = Vec::new();
            for entry in &group.items {
                if !mode_allows(mode, entry.kind) {
                    continue;
                }
                if entry.disabled {
                    disabled_items.push(FilteredEntry {
                        entry: entry.clone(),
                        label_highlights: Vec::new(),
                    });
                } else if !recent_keys_used.contains(&entry.mru_key) {
                    enabled_items.push(FilteredEntry {
                        entry: entry.clone(),
                        label_highlights: Vec::new(),
                    });
                }
            }
            if !enabled_items.is_empty() {
                groups.push(FilteredGroup {
                    label: Some(group.label.clone()),
                    items: enabled_items,
                });
            }
        }

        if mode_allows(mode, PaletteEntryKind::Branch)
            && let Some(branch_catalog) = &self.branches
        {
            let mut enabled_items = Vec::new();
            for branch in &branch_catalog.branches {
                let is_current = branch == &branch_catalog.current_branch;
                let is_disabled = branch_catalog.repo_busy || is_current;
                if is_disabled {
                    disabled_items.push(FilteredEntry {
                        entry: branch_catalog.make_entry(branch),
                        label_highlights: Vec::new(),
                    });
                } else {
                    let mru_key = format!("branch:{branch}");
                    if !recent_keys_used.contains(&mru_key) {
                        enabled_items.push(FilteredEntry {
                            entry: branch_catalog.make_entry(branch),
                            label_highlights: Vec::new(),
                        });
                    }
                }
            }
            if !enabled_items.is_empty() {
                groups.push(FilteredGroup {
                    label: Some(branch_catalog.group_label.clone()),
                    items: enabled_items,
                });
            }
        }

        if mode_allows(mode, PaletteEntryKind::WorkspaceFile)
            && let Some(file_catalog) = &self.files
        {
            let mut file_items = Vec::new();
            for file in &file_catalog.indexed {
                if !self.file_mru_ranks.contains_key(file.rel.as_str())
                    || !recent_keys_used.contains(&format!("file:{}", file.rel))
                {
                    file_items.push(FilteredEntry {
                        entry: file_catalog.make_entry(file),
                        label_highlights: Vec::new(),
                    });
                }
            }
            if !file_items.is_empty() {
                groups.push(FilteredGroup {
                    label: Some(file_catalog.group_label.clone()),
                    items: file_items,
                });
            }
        }

        if !disabled_items.is_empty() {
            groups.push(FilteredGroup {
                label: Some(
                    crate::t!("command_palette.group.unavailable")
                        .to_string()
                        .into(),
                ),
                items: disabled_items,
            });
        }

        FilteredCommandPalette::from_groups(mode, groups)
    }
}

#[allow(clippy::too_many_arguments)]
fn entry(
    kind: PaletteEntryKind,
    category: SharedString,
    label: String,
    detail: Option<String>,
    shortcut: Option<SharedString>,
    icon: AssetIconName,
    kws: &[&str],
    checked: bool,
    disabled: bool,
    action: CommandPaletteAction,
) -> PaletteEntry {
    let search = Arc::new(PaletteEntrySearchIndex::new(
        category.as_ref(),
        label.as_str(),
        detail.as_deref(),
        kws,
    ));
    PaletteEntry {
        mru_key: action.mru_key(),
        kind,
        category,
        label: label.into(),
        detail: detail.map(Into::into),
        shortcut,
        icon,
        search: Some(search),
        checked,
        disabled,
        priority_bonus: 0,
        action,
    }
}

fn shorten_path_for_display(path: &std::path::Path) -> String {
    let full = path.display().to_string();
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home).display().to_string();
        if let Some(stripped) = full.strip_prefix(&home) {
            return format!("~{stripped}");
        }
    }
    full
}

fn parse_query(raw: &str) -> (PaletteQueryMode, &str) {
    let trimmed = raw.trim_start();
    if let Some(rest) = trimmed.strip_prefix('>') {
        (PaletteQueryMode::CommandsOnly, rest.trim())
    } else {
        (PaletteQueryMode::FilesOnly, trimmed.trim())
    }
}

fn mode_allows(mode: PaletteQueryMode, kind: PaletteEntryKind) -> bool {
    match mode {
        PaletteQueryMode::CommandsOnly => kind != PaletteEntryKind::WorkspaceFile,
        PaletteQueryMode::FilesOnly => kind == PaletteEntryKind::WorkspaceFile,
    }
}

fn score_entry(entry: &PaletteEntry, tokens: &[String]) -> Option<(i32, Vec<Range<usize>>)> {
    let label_str = entry.label.as_ref();
    let fallback_search;
    let search = match entry.search.as_deref() {
        Some(search) => search,
        None => {
            fallback_search = PaletteEntrySearchIndex::new(
                entry.category.as_ref(),
                label_str,
                entry.detail.as_deref(),
                &[],
            );
            &fallback_search
        }
    };

    let mut total_score = 0i32;
    let mut highlights = Vec::new();

    for token in tokens {
        let mut best_token_score = 0i32;
        let mut token_highlights: Vec<Range<usize>> = Vec::new();

        if search.label_lower == *token {
            best_token_score = 220;
            token_highlights.push(0..label_str.len());
        } else if let Some(range) = find_case_insensitive_substring(label_str, token) {
            let is_prefix = range.start == 0;
            let is_word_boundary = is_prefix
                || label_str[..range.start]
                    .chars()
                    .next_back()
                    .is_some_and(is_word_separator);
            best_token_score = if is_prefix {
                160
            } else if is_word_boundary {
                125
            } else {
                95
            };
            token_highlights = vec![range];
        } else if let Some((fuzzy_score, ranges)) = fuzzy_match_with_ranges(label_str, token) {
            best_token_score = fuzzy_score;
            token_highlights = ranges;
        }

        if search.category_lower == *token {
            best_token_score = best_token_score.max(92);
        } else if search.category_lower.starts_with(token.as_str()) {
            best_token_score = best_token_score.max(78);
        } else if search.full_lower.contains(token.as_str()) {
            best_token_score = best_token_score.max(88);
        }

        for kw in &search.keyword_lowers {
            let kw_score = if kw == token {
                85
            } else if kw.starts_with(token.as_str()) {
                70
            } else if kw.contains(token.as_str()) {
                55
            } else if let Some(fuzzy_score) = fuzzy_match_score(kw, token) {
                (fuzzy_score - 15).max(15)
            } else {
                0
            };
            best_token_score = best_token_score.max(kw_score);
        }

        if let Some(detail) = &search.detail_lower {
            if detail.contains(token.as_str()) {
                best_token_score = best_token_score.max(48);
            } else if let Some(fuzzy_score) = fuzzy_match_score(detail, token) {
                best_token_score = best_token_score.max((fuzzy_score - 20).max(12));
            }
        }

        if best_token_score == 0 {
            return None;
        }
        total_score += best_token_score;
        highlights.extend(token_highlights);
    }

    Some((total_score, merge_ranges(highlights)))
}

fn is_word_separator(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '/' | '-' | '_' | ':' | '.' | '(' | ')' | '：')
}

fn find_case_insensitive_substring(haystack: &str, needle_lower: &str) -> Option<Range<usize>> {
    if needle_lower.is_empty() {
        return None;
    }
    if haystack.is_ascii() {
        if !needle_lower.is_ascii() {
            return None;
        }
        let hay = haystack.as_bytes();
        let needle = needle_lower.as_bytes();
        if needle.len() > hay.len() {
            return None;
        }
        return hay
            .windows(needle.len())
            .position(|window| window.eq_ignore_ascii_case(needle))
            .map(|start| start..start + needle.len());
    }
    let needle_chars: Vec<char> = needle_lower.chars().collect();
    let hay_chars: Vec<(usize, char)> = haystack
        .char_indices()
        .map(|(idx, ch)| (idx, ch.to_lowercase().next().unwrap_or(ch)))
        .collect();
    if needle_chars.len() > hay_chars.len() {
        return None;
    }
    for start in 0..=(hay_chars.len() - needle_chars.len()) {
        if hay_chars[start..start + needle_chars.len()]
            .iter()
            .zip(&needle_chars)
            .all(|((_, h), n)| h == n)
        {
            let byte_start = hay_chars[start].0;
            let last_idx = start + needle_chars.len() - 1;
            let byte_end = hay_chars[last_idx].0
                + haystack[hay_chars[last_idx].0..]
                    .chars()
                    .next()
                    .map_or(0, char::len_utf8);
            return Some(byte_start..byte_end);
        }
    }
    None
}

fn fuzzy_match_score(haystack: &str, needle_lower: &str) -> Option<i32> {
    fuzzy_match_with_ranges(haystack, needle_lower).map(|(score, _)| score)
}

fn fuzzy_match_with_ranges(haystack: &str, needle_lower: &str) -> Option<(i32, Vec<Range<usize>>)> {
    if needle_lower.chars().count() < 2 {
        return None;
    }
    let (raw_score, ranges) =
        githunk_git_types::fuzzy_match_score_and_ranges(haystack, needle_lower)?;
    let normalized_score = (20 + raw_score / 4).clamp(18, 75);
    Some((normalized_score, ranges))
}

fn merge_ranges(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    if ranges.len() <= 1 {
        return ranges;
    }
    ranges.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        if let Some(last) = merged.last_mut()
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
            continue;
        }
        merged.push(range);
    }
    merged
}

pub type CommandPaletteExecuteCallback = Rc<dyn Fn(CommandPaletteAction, &mut Window, &mut App)>;
pub type CommandPaletteSwitchModeCallback = Rc<dyn Fn(bool, &mut Window, &mut App)>;
pub type CommandPaletteCloseCallback = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct CommandPaletteView {
    input: Entity<InputState>,
    scroll_handle: UniformListScrollHandle,
    catalog: CommandPaletteCatalog,
    last_query: SharedString,
    filtered: Arc<FilteredCommandPalette>,
    selected_row: Option<usize>,
    on_execute: CommandPaletteExecuteCallback,
    on_switch_mode: CommandPaletteSwitchModeCallback,
    on_close: CommandPaletteCloseCallback,
    dialog_id: Rc<Cell<Option<gpui_kit::component::dialog::DialogId>>>,
    presentation: crate::host::CommandPalettePresentation,
    _input_subscription: Subscription,
    _tab_observer: Option<Subscription>,
}

impl CommandPaletteView {
    #[allow(clippy::too_many_arguments)]
    fn new(
        snapshot: CommandPaletteSnapshot,
        active_tab: Option<Entity<RepoTab>>,
        initial_query: &str,
        on_execute: CommandPaletteExecuteCallback,
        on_switch_mode: CommandPaletteSwitchModeCallback,
        on_close: CommandPaletteCloseCallback,
        dialog_id: Rc<Cell<Option<gpui_kit::component::dialog::DialogId>>>,
        presentation: crate::host::CommandPalettePresentation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(crate::t!("command_palette.placeholder").to_string())
        });
        if !initial_query.is_empty() {
            let initial = initial_query.to_owned();
            input.update(cx, |input, cx| {
                input.set_value(initial, window, cx);
            });
        }
        let catalog = CommandPaletteCatalog::build(&snapshot);
        let filtered = Arc::new(catalog.filter(initial_query));
        let selected_row = filtered.first_enabled_row();
        let _input_subscription = cx.subscribe_in(
            &input,
            window,
            |this, input, event, window, cx| match event {
                InputEvent::Change => {
                    let query = input.read(cx).value().to_string();
                    this.sync_query(&query, cx);
                }
                InputEvent::PressEnter { .. } => {
                    this.execute_selected(window, cx);
                }
                _ => {}
            },
        );
        let _tab_observer = active_tab.map(|tab| {
            cx.observe(&tab, |this, tab, cx| {
                let files = tab.read(cx).repo_files_arc();
                let current_len = this.catalog.files.as_ref().map_or(0, |f| f.files.len());
                if files.len() != current_len {
                    this.catalog.set_workspace_files(files);
                    this.filtered = Arc::new(this.catalog.filter(this.last_query.as_ref()));
                    this.selected_row = this.filtered.first_enabled_row();
                    cx.notify();
                }
            })
        });
        Self {
            input,
            scroll_handle: UniformListScrollHandle::new(),
            catalog,
            last_query: initial_query.to_owned().into(),
            filtered,
            selected_row,
            on_execute,
            on_switch_mode,
            on_close,
            dialog_id,
            presentation,
            _input_subscription,
            _tab_observer,
        }
    }

    pub fn focus_input(&self, window: &mut Window, cx: &mut App) {
        self.input.focus_handle(cx).focus(window, cx);
    }

    pub fn set_query(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            input.set_value(query.to_owned(), window, cx);
        });
        self.input.focus_handle(cx).focus(window, cx);
        self.sync_query(query, cx);
    }

    fn sync_query(&mut self, query: &str, cx: &mut Context<Self>) {
        if self.last_query.as_ref() != query {
            self.last_query = query.to_string().into();
            self.filtered = Arc::new(self.catalog.filter(query));
            self.selected_row = self.filtered.first_enabled_row();
            if let Some(row) = self.selected_row {
                self.scroll_handle
                    .scroll_to_item(row, ScrollStrategy::Nearest);
            }
            cx.notify();
        }
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(next) = self.filtered.next_enabled_row(self.selected_row, delta) {
            self.selected_row = Some(next);
            self.scroll_handle
                .scroll_to_item(next, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn execute_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let row = self
            .selected_row
            .or_else(|| self.filtered.first_enabled_row());
        if let Some(row) = row {
            self.execute_row(row, window, cx);
        }
    }

    fn close_dialog(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog_id) = self.dialog_id.get() {
            window.close_dialog_by_id(dialog_id, cx);
        }
        (self.on_close)(window, cx);
    }

    fn execute_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(action) = self.filtered.action_at_row(row) {
            self.close_dialog(window, cx);
            (self.on_execute)(action, window, cx);
        }
    }

    pub fn handle_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let trimmed = self.last_query.trim();
        if !trimmed.is_empty() && trimmed != ">" {
            self.set_query("", window, cx);
        } else {
            self.close_dialog(window, cx);
        }
    }
}

impl Render for CommandPaletteView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        let view_weak = cx.weak_entity();
        let mode = self.filtered.mode();
        let mode_badge: SharedString = match mode {
            PaletteQueryMode::CommandsOnly => crate::t!("command_palette.mode.commands")
                .to_string()
                .into(),
            PaletteQueryMode::FilesOnly => {
                crate::t!("command_palette.mode.files").to_string().into()
            }
        };
        let count = self.filtered.matched_count();
        let row_count = self.filtered.row_count();
        let filtered_for_list = Arc::clone(&self.filtered);
        let selected_row = self.selected_row;
        let view_for_click = view_weak.clone();

        let body = if row_count == 0 {
            div()
                .py_6()
                .w_full()
                .text_center()
                .text_sm()
                .text_color(colors.muted_foreground)
                .child(crate::t!("command_palette.empty").to_string())
                .into_any_element()
        } else {
            div()
                .h(rems(24.0))
                .min_h(px(80.0))
                .flex_shrink(1.0)
                .w_full()
                .relative()
                .overflow_hidden()
                .child(
                    gpui_kit::uniform_list(
                        "command-palette-list",
                        row_count,
                        move |range, _, cx| {
                            let colors = cx.theme().colors;
                            let muted = colors.muted_foreground;
                            range
                                .map(|ix| match &filtered_for_list.rows[ix] {
                                    PaletteRow::Heading {
                                        label,
                                        separator_above,
                                    } => div()
                                        .id(SharedString::from(format!("palette-heading:{label}")))
                                        .h(px(PALETTE_ROW_HEIGHT_PX))
                                        .w_full()
                                        .px_3()
                                        .flex()
                                        .items_center()
                                        .when(*separator_above, |this| {
                                            this.border_t_1().border_color(colors.border)
                                        })
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(muted)
                                        .child(label.clone())
                                        .into_any_element(),
                                    PaletteRow::Item(filtered) => {
                                        let entry = &filtered.entry;
                                        let is_selected = selected_row == Some(ix);
                                        let highlights = &filtered.label_highlights;
                                        let styled_label = if highlights.is_empty() {
                                            StyledText::new(entry.label.clone())
                                        } else {
                                            let style = HighlightStyle {
                                                font_weight: Some(FontWeight::SEMIBOLD),
                                                color: Some(colors.foreground),
                                                ..HighlightStyle::default()
                                            };
                                            StyledText::new(entry.label.clone()).with_highlights(
                                                highlights
                                                    .iter()
                                                    .cloned()
                                                    .map(|r| (r, style))
                                                    .collect::<Vec<_>>(),
                                            )
                                        };
                                        let click_view = view_for_click.clone();
                                        let item_id = SharedString::from(format!(
                                            "palette-item:{}:{}:{}",
                                            entry.category, entry.mru_key, entry.label
                                        ));
                                        div()
                                            .id(item_id)
                                            .h(px(PALETTE_ROW_HEIGHT_PX))
                                            .w_full()
                                            .px_3()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .text_sm()
                                            .when(is_selected && !entry.disabled, |this| {
                                                this.bg(colors.accent)
                                                    .text_color(colors.accent_foreground)
                                            })
                                            .when(!entry.disabled, |this| {
                                                this.cursor_pointer()
                                                    .hover(|s| s.bg(colors.list_hover.opacity(0.6)))
                                            })
                                            .when(entry.disabled, |this| this.opacity(0.55))
                                            .on_click(move |_, window, cx| {
                                                click_view
                                                    .update(cx, |view, cx| {
                                                        view.execute_row(ix, window, cx);
                                                    })
                                                    .ok();
                                            })
                                            .child(
                                                Icon::new(entry.icon)
                                                    .size_4()
                                                    .flex_shrink_0()
                                                    .text_color(muted),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .gap_1p5()
                                                    .child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .text_xs()
                                                            .text_color(muted)
                                                            .child(format!("{}:", entry.category)),
                                                    )
                                                    .child(
                                                        div()
                                                            .min_w_0()
                                                            .truncate()
                                                            .when(entry.disabled, |this| {
                                                                this.text_color(muted)
                                                            })
                                                            .child(styled_label),
                                                    )
                                                    .when_some(
                                                        entry.detail.clone(),
                                                        |this, detail| {
                                                            this.child(
                                                                div()
                                                                    .min_w_0()
                                                                    .truncate()
                                                                    .text_xs()
                                                                    .text_color(muted)
                                                                    .child(detail),
                                                            )
                                                        },
                                                    ),
                                            )
                                            .when_some(entry.shortcut.clone(), |this, shortcut| {
                                                this.child(
                                                    gpui_kit::component::kbd::Kbd::label(shortcut)
                                                        .outline(),
                                                )
                                            })
                                            .when(
                                                entry.checked && entry.shortcut.is_none(),
                                                |this| {
                                                    this.child(
                                                        Icon::new(AssetIconName::Check)
                                                            .xsmall()
                                                            .flex_shrink_0()
                                                            .text_color(muted),
                                                    )
                                                },
                                            )
                                            .into_any_element()
                                    }
                                })
                                .collect()
                        },
                    )
                    .size_full()
                    .track_scroll(&self.scroll_handle),
                )
                .vertical_scrollbar(&self.scroll_handle)
                .into_any_element()
        };

        let on_switch_mode_cmd = self.on_switch_mode.clone();
        let on_switch_mode_file = self.on_switch_mode.clone();

        div()
            .id("command-palette-dialog")
            .debug_selector(|| "command-palette-dialog".into())
            .test_support()
            .w_full()
            .max_h_full()
            .min_h_0()
            .flex()
            .flex_col()
            .on_action(move |_: &crate::actions::OpenCommandPalette, window, cx| {
                on_switch_mode_cmd(true, window, cx);
            })
            .on_action(move |_: &crate::actions::OpenFilePalette, window, cx| {
                on_switch_mode_file(false, window, cx);
            })
            .when(
                self.presentation == crate::host::CommandPalettePresentation::InlineOverlay,
                |el| {
                    el.on_action(cx.listener(|this, _: &crate::actions::CloseDiff, window, cx| {
                        this.handle_escape(window, cx);
                    }))
                },
            )
            .capture_key_down(
                cx.listener(|this, event: &gpui_kit::KeyDownEvent, window, cx| {
                    match event.keystroke.key.as_str() {
                        "up" => {
                            this.move_selection(-1, cx);
                            cx.stop_propagation();
                        }
                        "down" => {
                            this.move_selection(1, cx);
                            cx.stop_propagation();
                        }
                        "enter" => {
                            this.execute_selected(window, cx);
                            cx.stop_propagation();
                        }
                        "escape" => {
                            this.handle_escape(window, cx);
                            cx.stop_propagation();
                        }
                        _ => {}
                    }
                }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(colors.border)
                    .child(
                        Icon::new(AssetIconName::Search)
                            .size_4()
                            .flex_shrink_0()
                            .text_color(colors.muted_foreground),
                    )
                    .child(
                        Input::new(&self.input)
                            .id("command-palette-input")
                            .appearance(false)
                            .w_full(),
                    ),
            )
            .child(body)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_1p5()
                    .border_t_1()
                    .border_color(colors.border)
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .px_1p5()
                                    .py(px(1.0))
                                    .rounded_xs()
                                    .bg(colors.secondary)
                                    .text_color(colors.foreground)
                                    .child(mode_badge),
                            )
                            .child(crate::t!("command_palette.count", count = count).to_string()),
                    )
                    .child(crate::t!("command_palette.hints").to_string()),
            )
    }
}

#[allow(clippy::too_many_arguments)]
pub fn open_command_palette(
    snapshot: CommandPaletteSnapshot,
    active_tab: Option<Entity<RepoTab>>,
    initial_query: &str,
    on_execute: CommandPaletteExecuteCallback,
    on_switch_mode: CommandPaletteSwitchModeCallback,
    on_close: CommandPaletteCloseCallback,
    window: &mut Window,
    cx: &mut App,
) -> (
    gpui_kit::component::dialog::DialogId,
    Entity<CommandPaletteView>,
) {
    let dialog_id = Rc::new(Cell::new(None));
    let on_close_for_view = on_close.clone();
    let view = cx.new(|cx| {
        CommandPaletteView::new(
            snapshot,
            active_tab,
            initial_query,
            on_execute,
            on_switch_mode,
            on_close_for_view,
            dialog_id.clone(),
            crate::host::CommandPalettePresentation::WindowDialog,
            window,
            cx,
        )
    });
    let input_for_focus = view.read(cx).input.clone();
    let initial_focus = Rc::new(Cell::new(true));
    let view_for_dialog = view.clone();

    let opened_id = window.open_dialog(cx, move |dialog, window, cx| {
        if initial_focus.replace(false) {
            input_for_focus.focus_handle(cx).focus(window, cx);
        }
        let on_close = on_close.clone();

        dialog
            .p_0()
            .close_button(false)
            .w(rems(40.0).to_pixels(window.rem_size()))
            .overlay_closable(true)
            .keyboard(false)
            .on_close(move |_, window, cx| on_close(window, cx))
            .child(view_for_dialog.clone())
    });
    dialog_id.set(Some(opened_id));

    (opened_id, view)
}

/// Creates a [`CommandPaletteView`] intended to be mounted directly inside
/// `AppShell`'s own element tree (`CommandPalettePresentation::InlineOverlay`)
/// so it inherits the app's isolated theme/locale scope and fits within custom
/// or virtual window bounds.
#[allow(clippy::too_many_arguments)]
pub fn create_inline_command_palette(
    snapshot: CommandPaletteSnapshot,
    active_tab: Option<Entity<RepoTab>>,
    initial_query: &str,
    on_execute: CommandPaletteExecuteCallback,
    on_switch_mode: CommandPaletteSwitchModeCallback,
    on_close: CommandPaletteCloseCallback,
    window: &mut Window,
    cx: &mut App,
) -> Entity<CommandPaletteView> {
    let dialog_id = Rc::new(Cell::new(None));
    cx.new(|cx| {
        CommandPaletteView::new(
            snapshot,
            active_tab,
            initial_query,
            on_execute,
            on_switch_mode,
            on_close,
            dialog_id,
            crate::host::CommandPalettePresentation::InlineOverlay,
            window,
            cx,
        )
    })
}

mod build_git;
mod build_nav;
mod filter;
use filter::*;
mod view;
pub use view::*;

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::SharedString;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::diff::DiffMode;

use crate::settings::{PullAction, ThemePreference};
use crate::state::repo_tab::CenterView;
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
            Self::OpenSettingsSection(SettingsSection::Repository) => "settings.repository".into(),
            Self::OpenSettingsSection(SettingsSection::Pet) => "settings.pet".into(),
            Self::OpenSettingsSection(SettingsSection::Activity) => "settings.activity".into(),
            Self::OpenSettingsSection(SettingsSection::Shortcuts) => "settings.shortcuts".into(),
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
pub struct PluginCommandItem {
    pub id: String,
    pub category: String,
    pub label: String,
    pub detail: Option<String>,
    pub icon: AssetIconName,
    pub icon_path: Option<String>,
    pub keywords: Vec<String>,
    pub disabled: bool,
}

#[derive(Clone, Debug)]
pub struct CommandPaletteSnapshot {
    pub repo: Option<CommandPaletteRepoSnapshot>,
    pub tab_count: usize,
    pub active_tab_index: Option<usize>,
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
    icon_path: Option<SharedString>,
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
#[allow(clippy::large_enum_variant)]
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
            icon_path: None,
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
            icon_path: None,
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
            icon_path: None,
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

        let cats = CatalogCategories {
            git: cat_git,
            branch: cat_branch,
            worktree: cat_worktree,
            tab: cat_tab,
            repo: cat_repo,
            view: cat_view,
            terminal: cat_terminal,
            settings: cat_settings,
            pet: cat_pet,
        };

        build_nav::push_nav_tab_view_groups(
            snapshot,
            &cats,
            &mut groups,
            &mut lazy_files,
            &file_mru_ranks,
        );
        build_git::push_git_recent_pet_theme_groups(
            snapshot,
            &cats,
            &mut groups,
            &mut lazy_branches,
            &mut lazy_files,
            &branch_mru_ranks,
        );

        Self {
            groups,
            branches: lazy_branches,
            files: lazy_files,
            mru_ranks,
            branch_mru_ranks,
            file_mru_ranks,
        }
    }
}

pub(super) struct CatalogCategories {
    pub(super) git: SharedString,
    pub(super) branch: SharedString,
    pub(super) worktree: SharedString,
    pub(super) tab: SharedString,
    pub(super) repo: SharedString,
    pub(super) view: SharedString,
    pub(super) terminal: SharedString,
    pub(super) settings: SharedString,
    pub(super) pet: SharedString,
}

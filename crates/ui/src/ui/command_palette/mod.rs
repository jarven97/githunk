mod build_git;
mod build_nav;
mod sources;
use sources::{LazyBranchCatalog, LazyBranchSource, LazyFileCatalog, LazyFileSource};

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

pub use githunk_command_palette::{
    PALETTE_MRU_LIMIT as COMMAND_PALETTE_MRU_LIMIT, PaletteCatalog, PaletteEntry,
    PaletteEntryScope, PaletteEntrySearchIndex, PaletteGroup, PaletteLazySource,
    PalettePresentation, PaletteQueryMode, find_case_insensitive_substring, fuzzy_match_score,
    fuzzy_match_with_ranges, highlights_for_label, is_word_separator, merge_ranges,
};
use githunk_diff::DiffMode;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::{App, Entity, SharedString, Window};

use crate::SettingsSection;
use crate::settings::{PullAction, ThemePreference};
use crate::state::repo_tab::{CenterView, RepoTab};

pub type CommandPaletteView = githunk_command_palette::CommandPaletteView<CommandPaletteAction>;
pub type FilteredCommandPalette =
    githunk_command_palette::FilteredCommandPalette<CommandPaletteAction>;
pub type CommandPaletteExecuteCallback = Rc<dyn Fn(CommandPaletteAction, &mut Window, &mut App)>;
pub type CommandPaletteSwitchModeCallback = Rc<dyn Fn(bool, &mut Window, &mut App)>;
pub type CommandPaletteCloseCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type CommandPaletteQueryProvider = Rc<dyn Fn(&str, &App) -> Vec<PluginCommandItem>>;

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
    SwitchWorktree {
        tab_id: u64,
        path: PathBuf,
    },
    EnterSubmodule {
        tab_id: u64,
        path: PathBuf,
    },
    ReturnToParentRepo {
        tab_id: u64,
        path: PathBuf,
    },
    CloseCurrentTab,
    CloseOtherTabs,
    CloseTabsToRight,
    CloseAllTabs,
    OpenRepository,
    PluginCommand {
        id: String,
        mru_key: Option<String>,
    },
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
    SetTabBarPlacement(crate::settings::TabBarPlacement),
    SetStandaloneTabBarSide(crate::settings::StandaloneTabBarSide),
    SwapSidebars,
    ToggleNavSidebarHoverOpen,
    ResetCommitGraphColumns,
    OpenSettings,
    OpenSettingsSection(SettingsSection),
    InstallCli,
    UninstallCli,
    OpenHub,
    OpenInExternalApp(String),
    SetSidebarCollapsed(bool),
    SetInspectorCollapsed(bool),
    ToggleDiffMode,
    ShowCommitGraph,
    OpenCompareWindow,
    PopOutDiff,
    DockBackDiff,
    OpenWorkspaceFile(PathBuf),
    OpenRecentRepository {
        origin: githunk_core::RepoOrigin,
        path: PathBuf,
    },
    SetTheme(ThemePreference),
}

impl CommandPaletteAction {
    pub fn plugin_command(id: impl Into<String>) -> Self {
        Self::PluginCommand {
            id: id.into(),
            mru_key: None,
        }
    }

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
            Self::PluginCommand { id, mru_key } => {
                mru_key.clone().unwrap_or_else(|| format!("plugin:{id}"))
            }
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
            Self::SetTabBarPlacement(placement) => match placement {
                crate::settings::TabBarPlacement::Top => "view.tab_bar_top".into(),
                crate::settings::TabBarPlacement::SidebarStandalone => {
                    "view.tab_bar_standalone".into()
                }
                crate::settings::TabBarPlacement::SidebarEmbedded => "view.tab_bar_embedded".into(),
            },
            Self::SetStandaloneTabBarSide(side) => match side {
                crate::settings::StandaloneTabBarSide::Left => "view.standalone_side_left".into(),
                crate::settings::StandaloneTabBarSide::Right => "view.standalone_side_right".into(),
            },
            Self::SwapSidebars => "view.swap_sidebars".into(),
            Self::ToggleNavSidebarHoverOpen => "view.toggle_nav_sidebar_hover_open".into(),
            Self::ResetCommitGraphColumns => "view.reset_graph_columns".into(),
            Self::OpenSettings => "settings.open".into(),
            Self::OpenSettingsSection(SettingsSection::General) => "settings.general".into(),
            Self::OpenSettingsSection(SettingsSection::Repository) => "settings.repository".into(),
            Self::OpenSettingsSection(SettingsSection::Shortcuts) => "settings.shortcuts".into(),
            Self::InstallCli => "cli.install".into(),
            Self::UninstallCli => "cli.uninstall".into(),
            Self::OpenHub => "view.open_hub".into(),
            Self::OpenInExternalApp(app_id) => format!("repo.open_in:{app_id}"),
            Self::SetSidebarCollapsed(_) => "view.sidebar".into(),
            Self::SetInspectorCollapsed(_) => "view.inspector".into(),
            Self::ToggleDiffMode => "view.toggle_diff_mode".into(),
            Self::ShowCommitGraph => "view.show_graph".into(),
            Self::OpenCompareWindow => "compare.open".into(),
            Self::PopOutDiff => "diff.pop_out".into(),
            Self::DockBackDiff => "diff.dock_back".into(),
            Self::OpenWorkspaceFile(path) => format!("file:{}", path.display()),
            Self::OpenRecentRepository { origin, path } => {
                if origin.is_local() {
                    format!("recent_repo:{}", path.display())
                } else {
                    format!("recent_repo:{}:{}", origin.connection_key(), path.display())
                }
            }
            Self::SetTheme(theme) => format!("theme:{}", theme.as_str()),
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
    pub origin: githunk_core::RepoOrigin,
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
    pub shortcut: Option<SharedString>,
    pub mru_key: Option<String>,
    pub async_keep_open: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandPaletteRecentRepository {
    pub origin: githunk_core::RepoOrigin,
    pub path: PathBuf,
    pub display_name: Option<String>,
    pub display_path: Option<String>,
    pub icon_path: Option<String>,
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
    pub tab_bar_placement: crate::settings::TabBarPlacement,
    pub standalone_tab_bar_side: crate::settings::StandaloneTabBarSide,
    pub sidebar_placement: crate::settings::SidebarPlacement,
    pub nav_sidebar_hover_open: bool,
    pub diff_mode: DiffMode,
    pub detached_diff_open: bool,
    pub recent_repositories: Vec<CommandPaletteRecentRepository>,
    pub recent_workspace_groups: Vec<(String, Vec<CommandPaletteRecentRepository>)>,
    pub current_theme: ThemePreference,
    pub mru_keys: Vec<String>,
    pub shortcuts: HashMap<String, SharedString>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PaletteEntryKind {
    Command,
    Worktree,
    Submodule,
    RecentRepository,
}

impl PaletteEntryKind {
    pub(super) fn scope(self) -> PaletteEntryScope {
        let _ = self;
        PaletteEntryScope::Command
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn entry(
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
) -> PaletteEntry<CommandPaletteAction> {
    let search = Arc::new(PaletteEntrySearchIndex::new(
        category.as_ref(),
        label.as_str(),
        detail.as_deref(),
        kws,
    ));
    PaletteEntry::new(
        action.mru_key(),
        kind.scope(),
        category,
        label,
        icon,
        action,
    )
    .with_optional_detail(detail.map(Into::into))
    .with_shortcut(shortcut)
    .with_search_index(search)
    .checked(checked)
    .disabled(disabled)
}

pub(super) fn shorten_path_for_display(path: &std::path::Path) -> String {
    let clean = githunk_util::path::strip_windows_verbatim_prefix(path);
    if let Some(home) = githunk_util::path::home_dir_from_env()
        && let Some(stripped) = githunk_util::path::strip_path_prefix_posix_lexical(&clean, &home)
    {
        return if stripped.is_empty() {
            "~".to_owned()
        } else {
            format!("~/{stripped}")
        };
    }
    clean.display().to_string()
}

pub struct CommandPaletteCatalog {
    inner: PaletteCatalog<CommandPaletteAction>,
    files_slot: Rc<RefCell<Option<LazyFileCatalog>>>,
}

impl CommandPaletteCatalog {
    pub fn set_workspace_files(&mut self, files: Arc<[PathBuf]>) {
        let mut slot = self.files_slot.borrow_mut();
        if files.is_empty() {
            *slot = None;
            return;
        }
        let indexed = LazyFileCatalog::index_files(&files);
        if let Some(catalog) = slot.as_mut() {
            catalog.files = files;
            catalog.indexed = indexed;
        } else {
            let cat_file: SharedString = crate::t!("command_palette.category.file")
                .to_string()
                .into();
            *slot = Some(LazyFileCatalog {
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

        let cats = CatalogCategories {
            git: crate::t!("command_palette.category.git").to_string().into(),
            branch: crate::t!("command_palette.category.branch")
                .to_string()
                .into(),
            worktree: crate::t!("command_palette.category.worktree")
                .to_string()
                .into(),
            tab: crate::t!("command_palette.category.tab").to_string().into(),
            repo: crate::t!("command_palette.category.repo")
                .to_string()
                .into(),
            view: crate::t!("command_palette.category.view")
                .to_string()
                .into(),
            settings: crate::t!("command_palette.category.settings")
                .to_string()
                .into(),
        };

        build_nav::push_nav_tab_view_groups(
            snapshot,
            &cats,
            &mut groups,
            &mut lazy_files,
            &file_mru_ranks,
        );
        build_git::push_git_recent_and_appearance_groups(
            snapshot,
            &cats,
            &mut groups,
            &mut lazy_branches,
            &mut lazy_files,
            &branch_mru_ranks,
        );

        let files_slot = Rc::new(RefCell::new(lazy_files));
        let mut inner = PaletteCatalog::with_mru_ranks(groups, mru_ranks);
        if let Some(catalog) = lazy_branches {
            inner.push_lazy_source(Box::new(LazyBranchSource {
                catalog,
                branch_mru_ranks,
            }));
        }
        inner.push_lazy_source(Box::new(LazyFileSource {
            slot: Rc::clone(&files_slot),
            file_mru_ranks,
        }));
        Self { inner, files_slot }
    }

    pub fn filter(&self, raw_query: &str) -> FilteredCommandPalette {
        self.inner.filter(raw_query)
    }

    pub fn filter_with_dynamic(
        &self,
        raw_query: &str,
        dynamic_commands: &[PluginCommandItem],
    ) -> FilteredCommandPalette {
        let dynamic_entries: Vec<PaletteEntry<CommandPaletteAction>> = dynamic_commands
            .iter()
            .map(plugin_command_to_palette_entry)
            .collect();
        self.inner.filter_with_dynamic(raw_query, &dynamic_entries)
    }
}

fn plugin_command_to_palette_entry(cmd: &PluginCommandItem) -> PaletteEntry<CommandPaletteAction> {
    let action = CommandPaletteAction::PluginCommand {
        id: cmd.id.clone(),
        mru_key: cmd.mru_key.clone(),
    };
    PaletteEntry::new(
        action.mru_key(),
        PaletteEntryScope::Command,
        cmd.category.clone(),
        cmd.label.clone(),
        cmd.icon,
        action,
    )
    .with_optional_detail(cmd.detail.clone().map(Into::into))
    .with_shortcut(cmd.shortcut.clone())
    .with_icon_path(cmd.icon_path.clone().map(Into::into))
    .disabled(cmd.disabled)
    .async_keep_open(cmd.async_keep_open)
    .with_priority_bonus(10_000)
}

pub(super) struct CatalogCategories {
    pub(super) git: SharedString,
    pub(super) branch: SharedString,
    pub(super) worktree: SharedString,
    pub(super) tab: SharedString,
    pub(super) repo: SharedString,
    pub(super) view: SharedString,
    pub(super) settings: SharedString,
}

fn build_root_decorator(
    on_switch_mode: CommandPaletteSwitchModeCallback,
    inline_overlay: bool,
) -> githunk_command_palette::PaletteRootDecorator<CommandPaletteAction> {
    use gpui_kit::InteractiveElement as _;
    use gpui_kit::prelude::FluentBuilder as _;
    Rc::new(move |root, view_weak| {
        let on_switch_cmd = on_switch_mode.clone();
        let on_switch_file = on_switch_mode.clone();
        root.on_action(move |_: &crate::actions::OpenCommandPalette, window, cx| {
            on_switch_cmd(true, window, cx);
        })
        .on_action(move |_: &crate::actions::OpenFilePalette, window, cx| {
            on_switch_file(false, window, cx);
        })
        .when(inline_overlay, move |el| {
            let weak = view_weak.clone();
            el.on_action(move |_: &crate::actions::CloseDiff, window, cx| {
                weak.update(cx, |view, cx| view.handle_escape(window, cx))
                    .ok();
            })
        })
    })
}

fn wrap_dynamic_provider(
    query_provider: Option<CommandPaletteQueryProvider>,
) -> Option<githunk_command_palette::PaletteDynamicProvider<CommandPaletteAction>> {
    query_provider.map(|provider| {
        Rc::new(move |query: &str, cx: &App| {
            provider(query, cx)
                .iter()
                .map(plugin_command_to_palette_entry)
                .collect()
        }) as githunk_command_palette::PaletteDynamicProvider<CommandPaletteAction>
    })
}

fn attach_tab_observer(
    view: &Entity<CommandPaletteView>,
    active_tab: Option<Entity<RepoTab>>,
    files_slot: Rc<RefCell<Option<LazyFileCatalog>>>,
    cx: &mut App,
) {
    let Some(tab) = active_tab else {
        return;
    };
    view.update(cx, |palette, cx| {
        let sub = cx.observe(&tab, move |this, tab, cx| {
            let files = tab.read(cx).repo_files_arc();
            let current_len = files_slot.borrow().as_ref().map_or(0, |f| f.files.len());
            if files.len() != current_len {
                {
                    let mut slot = files_slot.borrow_mut();
                    if files.is_empty() {
                        *slot = None;
                    } else {
                        let indexed = LazyFileCatalog::index_files(&files);
                        if let Some(catalog) = slot.as_mut() {
                            catalog.files = files;
                            catalog.indexed = indexed;
                        } else {
                            let cat_file: SharedString = crate::t!("command_palette.category.file")
                                .to_string()
                                .into();
                            *slot = Some(LazyFileCatalog {
                                group_label: crate::t!("command_palette.group.files")
                                    .to_string()
                                    .into(),
                                category_lower: cat_file.to_lowercase(),
                                category: cat_file,
                                files,
                                indexed,
                            });
                        }
                    }
                }
                this.update_catalog(|_| {}, cx);
            }
        });
        palette.add_subscription(sub);
    });
}

#[allow(clippy::too_many_arguments)]
pub fn open_command_palette(
    snapshot: CommandPaletteSnapshot,
    active_tab: Option<Entity<RepoTab>>,
    initial_query: &str,
    on_execute: CommandPaletteExecuteCallback,
    on_switch_mode: CommandPaletteSwitchModeCallback,
    on_close: CommandPaletteCloseCallback,
    query_provider: Option<CommandPaletteQueryProvider>,
    window: &mut Window,
    cx: &mut App,
) -> (
    gpui_kit::component::dialog::DialogId,
    Entity<CommandPaletteView>,
) {
    let catalog = CommandPaletteCatalog::build(&snapshot);
    let files_slot = Rc::clone(&catalog.files_slot);
    let (dialog_id, view) = githunk_command_palette::open_command_palette(
        catalog.inner,
        initial_query,
        on_execute,
        on_close,
        wrap_dynamic_provider(query_provider),
        Some(build_root_decorator(on_switch_mode, false)),
        window,
        cx,
    );
    attach_tab_observer(&view, active_tab, files_slot, cx);
    (dialog_id, view)
}

#[allow(clippy::too_many_arguments)]
pub fn create_inline_command_palette(
    snapshot: CommandPaletteSnapshot,
    active_tab: Option<Entity<RepoTab>>,
    initial_query: &str,
    on_execute: CommandPaletteExecuteCallback,
    on_switch_mode: CommandPaletteSwitchModeCallback,
    on_close: CommandPaletteCloseCallback,
    query_provider: Option<CommandPaletteQueryProvider>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<CommandPaletteView> {
    let catalog = CommandPaletteCatalog::build(&snapshot);
    let files_slot = Rc::clone(&catalog.files_slot);
    let view = githunk_command_palette::create_inline_command_palette(
        catalog.inner,
        initial_query,
        on_execute,
        on_close,
        wrap_dynamic_provider(query_provider),
        Some(build_root_decorator(on_switch_mode, true)),
        window,
        cx,
    );
    attach_tab_observer(&view, active_tab, files_slot, cx);
    view
}

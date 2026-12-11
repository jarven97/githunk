macro_rules! t {
    ($($tokens:tt)*) => {
        rust_i18n::t!($($tokens)*)
    };
}
pub(crate) use t;

mod app_log;
mod custom_commands;
mod drag_drop;
mod events;
mod file_order;
mod i18n;
mod recent_repositories;
mod settings;
mod shell_environment;
mod state;
mod tray;
mod ui;
mod update_view;
mod updater;

use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc::Receiver};
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::InteractiveElementExt;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::breadcrumb::BreadcrumbItem;
use gpui_kit::component::button::{
    Button, ButtonCustomVariant, ButtonVariant, ButtonVariants as _, DropdownButton,
};
use gpui_kit::component::combobox::{Combobox, ComboboxEvent, ComboboxState};
use gpui_kit::component::diff::{DiffFile, DiffMode, DiffState};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::resizable::{resizable_panel, v_resizable};
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::toolbar::Toolbar;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::tree::{TreeEvent, TreeState};
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, IndexPath, Selectable, Sizable, TitleBar,
};
use gpui_kit::prelude::*;
use gpui_kit::*;
use lru::LruCache;

use git_core::{
    CliError, CommitPatchKind, FileChange, FileDiff, GitCli, HISTORY_FIRST_PAGE_SIZE, RepoSnapshot,
    ResetMode, Rewrite, VisibilityTarget, WatchEvent, add_remote, add_worktree, apply_patch,
    capture_login_shell_environment, checkout_branch, checkout_commit, checkout_remote_branch,
    cherry_pick_commit, commit, commit_branch_name, commit_url_from_remote, create_branch,
    create_tag, delete_branch, delete_remote_branch, edit_remote, fetch_remote,
    head_commit_message, load_commit_file_diff, load_commit_files, load_commit_pair_file_diff,
    load_commit_pair_files, load_commit_patch, load_file_diff, load_history_page_at_head,
    load_history_page_with_visibility, load_history_with_visibility, load_snapshot_fast,
    load_snapshot_with_parents, load_staged_file_diff, load_working_tree_snapshot, pull, push,
    remove_remote, rename_branch, reset_commit, revert_commit, rewrite, set_upstream,
    spawn_watcher, stage_file, unstage_file,
};

rust_i18n::i18n!("locales", fallback = "en");

use custom_commands::{CommandPlaceholders, CustomCommand};
use recent_repositories::RecentRepositories;
use review_model::layout_graph_with_head_and_colors;
use settings::{AppSettings, LanguagePreference, ThemePreference};
use state::repo_tab::{ActiveDiff, CenterView, CommitAuthor, Comparison, RepoTab, SidebarGroup};

gpui_kit::actions!(
    githunk,
    [
        OpenRepository,
        Refresh,
        CommitActive,
        FocusCommitSearch,
        NextCommitSearchMatch,
        PreviousCommitSearchMatch,
        ClearCommitSearch,
        ClearSidebarSearch,
        CloseDiff,
    ]
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CommitGraphColumn {
    Ref,
    Graph,
    Description,
    Date,
    Author,
    Commit,
}

impl CommitGraphColumn {
    pub(crate) fn index(self) -> usize {
        self as usize
    }

    pub(crate) fn min_width(self) -> f32 {
        match self {
            Self::Ref => 96.0,
            Self::Graph => 132.0,
            Self::Description => 120.0,
            Self::Date => 64.0,
            Self::Author => 80.0,
            Self::Commit => 48.0,
        }
    }

    pub(crate) fn max_width(self) -> f32 {
        match self {
            Self::Ref => 320.0,
            Self::Graph => f32::INFINITY,
            Self::Description => 1200.0,
            Self::Date => 160.0,
            Self::Author => 240.0,
            Self::Commit => 120.0,
        }
    }
}

type CommitFileTreeRevision = (
    u64,
    u64,
    Option<[u8; 20]>,
    Option<Comparison>,
    usize,
    u64,
    ui::FileTreeView,
);
type FileTreeRevision = (u64, u64, PathBuf, u64, ui::FileTreeView);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum AppTabId {
    Repository(u64),
    Welcome,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BottomPanelTab {
    Terminal,
    RepoLog,
    AppLog,
}

#[derive(Clone, Debug)]
pub(crate) enum CommitHistoryAction {
    Checkout,
    CheckoutBranch(String),
    CreateBranch(String),
    DeleteBranch(String),
    DeleteRemoteBranch {
        remote: String,
        branch: String,
    },
    DeleteBranchEverywhere {
        remote: String,
        branch: String,
    },
    RenameBranch {
        from: String,
        to: String,
    },
    CreateTag {
        name: String,
        message: Option<String>,
    },
    CherryPick,
    Reset(ResetMode),
    Revert,
    Pull,
    Push,
    SetUpstream {
        tracking: String,
        branch: String,
    },
    AddWorktree {
        path: PathBuf,
        branch: Option<String>,
        start: String,
    },
    ApplyPatch(Vec<u8>),
    EditMessage(String),
    DropCommit,
    MoveDown,
}

impl CommitHistoryAction {
    /// Actions that name a branch, a path or a remote instead of identifying a
    /// commit, so they stay usable when that commit is outside the loaded page.
    fn needs_commit(&self) -> bool {
        matches!(
            self,
            Self::Checkout
                | Self::CheckoutBranch(_)
                | Self::CreateBranch(_)
                | Self::CreateTag { .. }
                | Self::CherryPick
                | Self::Reset(_)
                | Self::Revert
                | Self::EditMessage(_)
                | Self::DropCommit
                | Self::MoveDown
        )
    }

    fn busy_message(&self) -> String {
        match self {
            Self::Checkout | Self::CheckoutBranch(_) => t!("commit_menu.checking_out").to_string(),
            Self::CreateBranch(_) => t!("commit_menu.creating_branch").to_string(),
            Self::DeleteBranch(_) => t!("commit_menu.deleting_branch").to_string(),
            Self::DeleteRemoteBranch { .. } | Self::DeleteBranchEverywhere { .. } => {
                t!("commit_menu.deleting_remote_branch").to_string()
            }
            Self::RenameBranch { .. } => t!("commit_menu.renaming_branch").to_string(),
            Self::CreateTag { .. } => t!("commit_menu.creating_tag").to_string(),
            Self::CherryPick => t!("commit_menu.cherry_picking").to_string(),
            Self::Reset(_) => t!("commit_menu.resetting").to_string(),
            Self::Revert => t!("commit_menu.reverting").to_string(),
            Self::Pull => t!("commit.pulling").to_string(),
            Self::Push => t!("commit.pushing").to_string(),
            Self::SetUpstream { .. } => t!("commit_menu.setting_upstream").to_string(),
            Self::AddWorktree { .. } => t!("commit_menu.creating_worktree").to_string(),
            Self::ApplyPatch(_) => t!("commit_menu.applying_patch").to_string(),
            Self::EditMessage(_) => t!("commit_menu.editing_message").to_string(),
            Self::DropCommit => t!("commit_menu.dropping_commit").to_string(),
            Self::MoveDown => t!("commit_menu.moving_commit").to_string(),
        }
    }

    fn success_message(&self) -> String {
        match self {
            Self::Checkout => t!("commit_menu.checked_out").to_string(),
            Self::CheckoutBranch(name) => {
                t!("commit_menu.branch_checked_out", name = name).to_string()
            }
            Self::CreateBranch(name) => t!("commit_menu.branch_created", name = name).to_string(),
            Self::DeleteBranch(name) => t!("commit_menu.branch_deleted", name = name).to_string(),
            Self::DeleteRemoteBranch { remote, branch } => t!(
                "commit_menu.remote_branch_deleted",
                name = format!("{remote}/{branch}")
            )
            .to_string(),
            Self::DeleteBranchEverywhere { remote, branch } => t!(
                "commit_menu.branch_deleted_everywhere",
                name = branch,
                remote = format!("{remote}/{branch}")
            )
            .to_string(),
            Self::RenameBranch { from, to } => {
                t!("commit_menu.branch_renamed", from = from, to = to).to_string()
            }
            Self::CreateTag { name, .. } => t!("commit_menu.tag_created", name = name).to_string(),
            Self::CherryPick => t!("commit_menu.cherry_picked").to_string(),
            Self::Reset(_) => t!("commit_menu.reset_complete").to_string(),
            Self::Revert => t!("commit_menu.reverted").to_string(),
            Self::Pull => t!("commit.pull_complete").to_string(),
            Self::Push => t!("commit.push_complete").to_string(),
            Self::SetUpstream { tracking, .. } => {
                t!("commit_menu.upstream_set", name = tracking).to_string()
            }
            Self::AddWorktree { path, .. } => t!(
                "commit_menu.worktree_created",
                path = path.display().to_string()
            )
            .to_string(),
            Self::ApplyPatch(_) => t!("commit_menu.patch_applied").to_string(),
            Self::EditMessage(_) => t!("commit_menu.message_edited").to_string(),
            Self::DropCommit => t!("commit_menu.commit_dropped").to_string(),
            Self::MoveDown => t!("commit_menu.commit_moved").to_string(),
        }
    }
}

impl AppTabId {
    const fn key(self) -> u64 {
        match self {
            Self::Repository(id) => id,
            Self::Welcome => u64::MAX,
            Self::Settings => u64::MAX - 1,
        }
    }
}

#[derive(Clone)]
struct AppTab {
    id: AppTabId,
    repository: Option<Entity<RepoTab>>,
}

struct DraggedAppTabLabel(String);

impl Render for DraggedAppTabLabel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .rounded_sm()
            .bg(cx.theme().colors.accent)
            .text_color(cx.theme().colors.accent_foreground)
            .child(self.0.clone())
    }
}

#[derive(Clone)]
struct BranchSwitcherItem {
    name: String,
}

impl SearchableListItem for BranchSwitcherItem {
    type Value = String;

    fn title(&self) -> SharedString {
        self.name.clone().into()
    }

    fn value(&self) -> &String {
        &self.name
    }
}

type BranchSwitcherComboboxState = ComboboxState<SearchableVec<BranchSwitcherItem>>;

fn branch_switcher_items(branches: &[String]) -> Vec<BranchSwitcherItem> {
    branches
        .iter()
        .cloned()
        .map(|name| BranchSwitcherItem { name })
        .collect()
}

fn repository_tab_label(repository: &RepoTab, duplicate_names: &HashSet<String>) -> String {
    let name = repository.repo_name();
    if !duplicate_names.contains(&name) {
        return name;
    }
    let path = repository.navigation_root();
    path.parent().and_then(Path::file_name).map_or_else(
        || path.display().to_string(),
        |parent| {
            let parent = parent.to_string_lossy();
            format!("{name} ({parent})")
        },
    )
}

impl AppTab {
    fn welcome() -> Self {
        Self {
            id: AppTabId::Welcome,
            repository: None,
        }
    }

    fn settings() -> Self {
        Self {
            id: AppTabId::Settings,
            repository: None,
        }
    }

    fn repository(id: u64, repository: Entity<RepoTab>) -> Self {
        Self {
            id: AppTabId::Repository(id),
            repository: Some(repository),
        }
    }
}

pub(crate) struct CustomCommandInput {
    id: String,
    name: Entity<InputState>,
    program: Entity<InputState>,
    args: Entity<InputState>,
}

impl CustomCommandInput {
    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    pub(crate) fn name(&self) -> &Entity<InputState> {
        &self.name
    }

    pub(crate) fn program(&self) -> &Entity<InputState> {
        &self.program
    }

    pub(crate) fn args(&self) -> &Entity<InputState> {
        &self.args
    }
}

pub(crate) struct BranchGroupingRuleInput {
    id: String,
    pattern: Entity<InputState>,
}

impl BranchGroupingRuleInput {
    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    pub(crate) fn pattern(&self) -> &Entity<InputState> {
        &self.pattern
    }
}

pub struct GitHunk {
    tabs: Vec<AppTab>,
    active_tab: Option<usize>,
    next_tab_id: u64,
    last_active_repository: Option<PathBuf>,
    tool_return_tabs: HashMap<AppTabId, AppTabId>,
    open_error: Option<String>,
    cli: GitCli,
    commit_input: Entity<TextareaState>,
    commit_input_scope: Option<(u64, PathBuf)>,
    commit_search_input: Entity<InputState>,
    commit_search_open: bool,
    commit_search_input_scope: Option<(u64, PathBuf)>,
    commit_search_reveal_generation: u64,
    /// A commit picked from the sidebar that the graph could not center yet
    /// (its row was not in the loaded history): retried once the history
    /// finishes loading.
    pending_reveal: Option<(u64, [u8; 20])>,
    sidebar_search_input: Entity<InputState>,
    sidebar_search_input_scope: Option<(u64, PathBuf)>,
    commit_author_filter_comboboxes: HashMap<(u64, PathBuf), Entity<ui::AuthorFilterComboboxState>>,
    commit_author_filter_subscriptions: HashMap<(u64, PathBuf), Subscription>,
    commit_author_filter_authors: HashMap<(u64, PathBuf), Arc<Vec<CommitAuthor>>>,
    branch_switcher_comboboxes: HashMap<(u64, PathBuf), Entity<BranchSwitcherComboboxState>>,
    branch_switcher_subscriptions: HashMap<(u64, PathBuf), Subscription>,
    branch_switcher_branches: HashMap<(u64, PathBuf), Vec<String>>,
    commit_graph_row_height: f32,
    /// Width of one lane in the graph column, published by the graph's render
    /// pass so a reveal can tell whether a commit's node is off to the side.
    commit_graph_lane_step: f32,
    tab_bar_scroll: ScrollHandle,
    commit_graph_scroll: ScrollHandle,
    commit_graph_offset_y: f32,
    commit_graph_horizontal_scroll: ScrollHandle,
    commit_graph_view: Entity<ui::CommitGraphBodyView>,
    commit_graph_column_widths: [f32; 6],
    commit_graph_resize_origin: Option<(f32, CommitGraphColumn, [f32; 6])>,
    _commit_subscription: Subscription,
    _commit_search_subscription: Subscription,
    _sidebar_search_subscription: Subscription,
    file_tree: Entity<TreeState>,
    commit_file_tree: Entity<TreeState>,
    comparison_file_tree: Entity<TreeState>,
    diff_states: LruCache<(u64, PathBuf, ActiveDiff), Entity<DiffState>>,
    diff_mode: DiffMode,
    empty_diff_state: Entity<DiffState>,
    comparison_diff_states: LruCache<(u64, PathBuf, PathBuf, Comparison), Entity<DiffState>>,
    comparison_diffs: LruCache<(u64, PathBuf, PathBuf, Comparison), Arc<FileDiff>>,
    comparison_file_requests: HashSet<(u64, PathBuf, Comparison)>,
    file_tree_view: ui::FileTreeView,
    commit_file_tree_view: ui::FileTreeView,
    file_tree_revision: Option<FileTreeRevision>,
    commit_file_tree_revision: Option<CommitFileTreeRevision>,
    tree_expansion_generation: u64,
    expanded_tree_items: HashSet<SharedString>,
    _tree_subscription: Subscription,
    _tree_observer: Subscription,
    _commit_tree_subscription: Subscription,
    _commit_tree_observer: Subscription,
    _comparison_tree_subscription: Subscription,
    _comparison_tree_observer: Subscription,
    sidebar_view: Entity<ui::sidebar::SidebarView>,
    workspace_dock: ui::WorkspaceDock,
    sidebar_expanded_width: Pixels,
    focus_handle: FocusHandle,
    _appearance_subscription: Subscription,
    branch_grouping_rule_inputs: Vec<BranchGroupingRuleInput>,
    branch_grouping_rule_subscriptions: Vec<(String, Subscription)>,
    settings: AppSettings,
    settings_path: Option<PathBuf>,
    custom_command_inputs: Vec<CustomCommandInput>,
    custom_command_subscriptions: Vec<(String, Subscription)>,
    _watcher: Option<Box<dyn git_core::RepositoryWatcher>>,
    watch_receiver: Option<Receiver<WatchEvent>>,
    watched_worktree: Option<PathBuf>,
    watch_generation: u64,
    watch_suppress_until: Option<Instant>,
    recent_repositories: RecentRepositories,
    recent_repositories_path: Option<PathBuf>,
    shell_environment_path: Option<PathBuf>,
    /// Tabs brought back from the previous session whose repository has not
    /// been read yet. Their snapshot is loaded the first time they are shown.
    restored_tabs: HashSet<u64>,
    pending_repositories: HashSet<PathBuf>,
    /// Refs-only snapshots whose working tree has not been read yet, keyed by
    /// tab. They wait here until the tab's first history page is on screen, so
    /// the graph paints before the status walk starts competing for the disk.
    deferred_working_tree: HashMap<u64, RepoSnapshot>,
    log_panel_open: bool,
    bottom_panel_tab: BottomPanelTab,
    log_panel_errors_only: bool,
    log_panel_scroll: ScrollHandle,
    log_panel_last_revision: u64,
    app_log_errors_only: bool,
    app_log_scroll: ScrollHandle,
    app_log_last_revision: u64,
    terminal_sessions: HashMap<(u64, PathBuf), Entity<ui::TerminalView>>,
    fallback_terminal_session: Option<Entity<ui::TerminalView>>,
    inspector_collapsed: bool,
}

const DIFF_STATE_CACHE_CAPACITY: usize = 32;
const COMPARISON_DIFF_CACHE_CAPACITY: usize = 8;
const SIDEBAR_DEFAULT_WIDTH: f32 = 17.;
const SIDEBAR_RAIL_WIDTH: f32 = 2.25;
/// The divider only snaps to the rail once it is essentially on top of it, so
/// narrow-but-usable widths stay expanded.
const SIDEBAR_COLLAPSE_SLACK: f32 = 0.5;
const SIDEBAR_MIN_EXPANDED_WIDTH: f32 = 6.25;
const SIDEBAR_MAX_WIDTH: f32 = 24.;
const SIDEBAR_COLLAPSE_THRESHOLD: f32 = SIDEBAR_RAIL_WIDTH + SIDEBAR_COLLAPSE_SLACK;

fn bounded_cache<K: std::hash::Hash + Eq, V>(capacity: usize) -> LruCache<K, V> {
    LruCache::new(NonZeroUsize::new(capacity).expect("nonzero cache capacity"))
}

fn retain_cached<K: std::hash::Hash + Eq + Clone, V>(
    cache: &mut LruCache<K, V>,
    mut keep: impl FnMut(&K) -> bool,
) {
    let stale = cache
        .iter()
        .filter(|(key, _)| !keep(key))
        .map(|(key, _)| (*key).clone())
        .collect::<Vec<_>>();
    for key in stale {
        cache.pop(&key);
    }
}

#[derive(Clone, Copy, Default)]
struct CurrentThemePreference(ThemePreference);

impl Global for CurrentThemePreference {}

fn apply_theme(preference: ThemePreference, window: Option<&mut Window>, cx: &mut App) {
    cx.set_global(CurrentThemePreference(preference));
    cx.set_window_appearance(match preference {
        ThemePreference::System => None,
        ThemePreference::Light => Some(WindowAppearance::Light),
        ThemePreference::Dark => Some(WindowAppearance::Dark),
    });
    match preference {
        ThemePreference::System => gpui_kit::component::Theme::sync_system_appearance(window, cx),
        ThemePreference::Light => {
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Light, window, cx)
        }
        ThemePreference::Dark => {
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, window, cx)
        }
    }
}

fn stage_all_changes(
    cli: &GitCli,
    context: &git_core::RepoContext,
) -> Result<(), git_core::CliError> {
    cli.run(
        &context.work_dir,
        &["--literal-pathspecs", "add", "--all", "--"],
    )
}

fn custom_command_result_is_stale(
    tab: &RepoTab,
    worktree: &Path,
    generation: u64,
    operation_generation: u64,
) -> bool {
    tab.active_worktree != worktree
        || tab.generation != generation
        || !tab.accepts_operation(operation_generation)
}

fn unstage_all_changes(
    cli: &GitCli,
    context: &git_core::RepoContext,
) -> Result<(), git_core::CliError> {
    let has_head = cli
        .output_unchecked(&context.work_dir, &["rev-parse", "--verify", "HEAD"], None)?
        .status
        .success();
    if has_head {
        cli.run(
            &context.work_dir,
            &["--literal-pathspecs", "reset", "--quiet", "HEAD", "--"],
        )
    } else {
        cli.run(
            &context.work_dir,
            &[
                "--literal-pathspecs",
                "rm",
                "-r",
                "--cached",
                "--quiet",
                "--",
                ".",
            ],
        )
    }
}

#[cfg(test)]
fn layout_history_graph(
    history: &git_core::CommitHistory,
    complete: bool,
    reserve_wip_lane: bool,
) -> review_model::GraphLayout {
    layout_history_graph_with_colors(history, complete, reserve_wip_lane, None)
}

fn layout_history_graph_with_colors(
    history: &git_core::CommitHistory,
    complete: bool,
    reserve_wip_lane: bool,
    pinned_colors: Option<&std::collections::HashMap<[u8; 20], usize>>,
) -> review_model::GraphLayout {
    let commits = history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    });
    layout_graph_with_head_and_colors(
        commits,
        history.head,
        !complete,
        reserve_wip_lane,
        pinned_colors,
    )
}

impl GitHunk {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.bind_keys([
            KeyBinding::new("cmd-o", OpenRepository, Some("GitHunk")),
            KeyBinding::new("cmd-r", Refresh, Some("GitHunk")),
            KeyBinding::new("cmd-enter", CommitActive, Some("GitHunk")),
            KeyBinding::new("enter", NextCommitSearchMatch, Some("CommitSearch")),
            KeyBinding::new(
                "shift-enter",
                PreviousCommitSearchMatch,
                Some("CommitSearch"),
            ),
            KeyBinding::new("escape", ClearCommitSearch, Some("CommitSearch")),
            KeyBinding::new("escape", ClearSidebarSearch, Some("SidebarSearch")),
            KeyBinding::new("escape", CloseDiff, Some("GitHunk")),
        ]);
        #[cfg(target_os = "macos")]
        cx.bind_keys([KeyBinding::new("cmd-f", FocusCommitSearch, Some("GitHunk"))]);
        #[cfg(not(target_os = "macos"))]
        cx.bind_keys([KeyBinding::new(
            "ctrl-f",
            FocusCommitSearch,
            Some("GitHunk"),
        )]);

        let settings = if cfg!(test) {
            AppSettings::default()
        } else {
            AppSettings::load(&settings::default_path())
        };
        let mut branch_grouping_rule_inputs = Vec::new();
        let mut branch_grouping_rule_subscriptions = Vec::new();
        for rule in settings.branch_grouping_separator.rules() {
            let (input, subscription) = Self::new_branch_grouping_rule_input(
                rule.id.clone(),
                rule.pattern.clone(),
                window,
                cx,
            );
            branch_grouping_rule_inputs.push(input);
            branch_grouping_rule_subscriptions.push(subscription);
        }
        let commit_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t!("commit.message_label").to_string())
                .soft_wrap(true)
        });
        let subscription = cx.subscribe(&commit_input, |app, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                let message = input.read(cx).value().to_string();
                if let Some(tab) = app.active_tab() {
                    let (id, active_worktree) = {
                        let tab = tab.read(cx);
                        (tab.id, tab.active_worktree.clone())
                    };
                    if app.commit_input_scope == Some((id, active_worktree.clone()))
                        && let Some(tab) = app.repository_tabs().find(|tab| tab.read(cx).id == id)
                    {
                        tab.update(cx, |tab, cx| {
                            if tab.active_worktree == active_worktree {
                                tab.set_commit_message(message);
                                cx.notify();
                            }
                        });
                    }
                }
            }
        });
        let commit_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("graph.search_commits").to_string())
        });
        let commit_search_subscription =
            cx.subscribe(&commit_search_input, |app, input, event, cx| {
                if let InputEvent::Change = event {
                    let query = input.read(cx).value().to_string();
                    app.set_commit_search_query(query, cx);
                }
            });
        let sidebar_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("sidebar.search_placeholder").to_string())
        });
        let sidebar_search_subscription =
            cx.subscribe(&sidebar_search_input, |app, input, event, cx| {
                if let InputEvent::Change = event {
                    let query = input.read(cx).value().to_string();
                    app.set_sidebar_search_query(query, cx);
                }
            });
        let file_tree = cx.new(|cx| TreeState::new(cx));
        let tree_subscription = cx.subscribe(&file_tree, |app, _, event, cx| {
            match event {
                TreeEvent::Expanded(id) => {
                    app.expanded_tree_items.insert(id.clone());
                    app.tree_expansion_generation += 1;
                }
                TreeEvent::Collapsed(id) => {
                    app.expanded_tree_items.remove(id);
                    app.tree_expansion_generation += 1;
                }
            }
            cx.notify();
        });
        let tree_observer = cx.observe(&file_tree, |app, tree, cx| {
            let Some(id) = tree.read(cx).selected_item().map(|item| item.id.clone()) else {
                return;
            };
            let Some((path, staged)) = ui::file_selection_from_item_id(&id) else {
                return;
            };
            let already_selected = app.active_tab().is_some_and(|tab| {
                let tab = tab.read(cx);
                tab.selected_path() == Some(path.as_path())
                    && tab.selected_change_is_staged() == staged
            });
            if !already_selected {
                app.select_path(path, staged, cx);
            }
        });
        let commit_file_tree = cx.new(|cx| TreeState::new(cx));
        let commit_tree_subscription = cx.subscribe(&commit_file_tree, |app, _, event, cx| {
            match event {
                TreeEvent::Expanded(id) => {
                    app.expanded_tree_items.insert(id.clone());
                    app.tree_expansion_generation += 1;
                }
                TreeEvent::Collapsed(id) => {
                    app.expanded_tree_items.remove(id);
                    app.tree_expansion_generation += 1;
                }
            }
            cx.notify();
        });
        let commit_tree_observer = cx.observe(&commit_file_tree, |app, tree, cx| {
            let Some(id) = tree.read(cx).selected_item().map(|item| item.id.clone()) else {
                return;
            };
            let Some(path) = ui::file_path_from_tree_id(&id) else {
                return;
            };
            let already_selected = app.active_tab().is_some_and(|tab| {
                let tab = tab.read(cx);
                tab.selected_commit_path() == Some(path.as_path())
            });
            if !already_selected {
                app.select_commit_path(path, cx);
            }
        });
        let comparison_file_tree = cx.new(|cx| TreeState::new(cx));
        let comparison_tree_subscription =
            cx.subscribe(&comparison_file_tree, |app, _, event, cx| {
                match event {
                    TreeEvent::Expanded(id) => {
                        app.expanded_tree_items.insert(id.clone());
                        app.tree_expansion_generation += 1;
                    }
                    TreeEvent::Collapsed(id) => {
                        app.expanded_tree_items.remove(id);
                        app.tree_expansion_generation += 1;
                    }
                }
                cx.notify();
            });
        let comparison_tree_observer = cx.observe(&comparison_file_tree, |app, tree, cx| {
            let Some(id) = tree.read(cx).selected_item().map(|item| item.id.clone()) else {
                return;
            };
            let Some(path) = ui::file_path_from_tree_id(&id) else {
                return;
            };
            let already_selected = app.active_tab().is_some_and(|tab| {
                let tab = tab.read(cx);
                tab.comparison_target().is_some()
                    && tab.comparison_selected_path() == Some(path.as_path())
            });
            if !already_selected {
                app.select_comparison_path(path, cx);
            }
        });
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        let appearance_subscription = window.observe_window_appearance(|window, cx| {
            if cx
                .try_global::<CurrentThemePreference>()
                .is_some_and(|preference| preference.0 == ThemePreference::System)
            {
                gpui_kit::component::Theme::sync_system_appearance(Some(window), cx);
            }
        });
        let sidebar_view = cx.new(|_| ui::sidebar::SidebarView::new());
        let sidebar_expanded_width = rems(SIDEBAR_DEFAULT_WIDTH).to_pixels(window.rem_size());
        let workspace_dock =
            ui::WorkspaceDock::new(sidebar_view.clone(), sidebar_expanded_width, window, cx);
        let mut custom_command_inputs = Vec::new();
        let mut custom_command_subscriptions = Vec::new();
        for command in &settings.custom_commands {
            let (input, subscriptions) = Self::new_custom_command_input(command, window, cx);
            custom_command_inputs.push(input);
            custom_command_subscriptions.extend(subscriptions);
        }
        let commit_graph_scroll = ScrollHandle::new();
        let commit_graph_horizontal_scroll = ScrollHandle::new();
        let commit_graph_view = cx.new(|_| {
            ui::CommitGraphBodyView::new(
                commit_graph_scroll.clone(),
                commit_graph_horizontal_scroll.clone(),
            )
        });
        Self {
            tabs: Vec::new(),
            active_tab: None,
            next_tab_id: 1,
            last_active_repository: None,
            tool_return_tabs: HashMap::new(),
            open_error: None,
            cli: GitCli::default(),
            commit_input,
            commit_input_scope: None,
            commit_search_input,
            commit_search_open: false,
            commit_search_input_scope: None,
            commit_search_reveal_generation: 0,
            pending_reveal: None,
            sidebar_search_input,
            sidebar_search_input_scope: None,
            commit_author_filter_comboboxes: HashMap::new(),
            commit_author_filter_subscriptions: HashMap::new(),
            commit_author_filter_authors: HashMap::new(),
            branch_switcher_comboboxes: HashMap::new(),
            branch_switcher_subscriptions: HashMap::new(),
            branch_switcher_branches: HashMap::new(),
            commit_graph_row_height: 36.0,
            commit_graph_lane_step: 0.0,
            tab_bar_scroll: ScrollHandle::new(),
            commit_graph_scroll,
            commit_graph_offset_y: 0.0,
            commit_graph_horizontal_scroll,
            commit_graph_view,
            commit_graph_column_widths: ui::DEFAULT_COMMIT_GRAPH_COLUMN_WIDTHS,
            commit_graph_resize_origin: None,
            _commit_subscription: subscription,
            _commit_search_subscription: commit_search_subscription,
            _sidebar_search_subscription: sidebar_search_subscription,
            file_tree,
            commit_file_tree,
            comparison_file_tree,
            diff_states: bounded_cache(DIFF_STATE_CACHE_CAPACITY),
            diff_mode: settings.diff_mode,
            empty_diff_state: cx
                .new(|cx| DiffState::new(Vec::new(), cx).with_mode(settings.diff_mode)),
            comparison_diff_states: bounded_cache(COMPARISON_DIFF_CACHE_CAPACITY),
            comparison_diffs: bounded_cache(COMPARISON_DIFF_CACHE_CAPACITY),
            comparison_file_requests: HashSet::new(),
            file_tree_view: ui::FileTreeView::default(),
            commit_file_tree_view: ui::FileTreeView::default(),
            file_tree_revision: None,
            commit_file_tree_revision: None,
            tree_expansion_generation: 0,
            expanded_tree_items: ui::change_expansion_ids(&[]),
            _tree_subscription: tree_subscription,
            _tree_observer: tree_observer,
            _commit_tree_subscription: commit_tree_subscription,
            _commit_tree_observer: commit_tree_observer,
            _comparison_tree_subscription: comparison_tree_subscription,
            _comparison_tree_observer: comparison_tree_observer,
            sidebar_view,
            workspace_dock,
            sidebar_expanded_width,
            focus_handle,
            _appearance_subscription: appearance_subscription,
            branch_grouping_rule_inputs,
            branch_grouping_rule_subscriptions,
            settings,
            settings_path: (!cfg!(test)).then(settings::default_path),
            custom_command_inputs,
            custom_command_subscriptions,
            _watcher: None,
            watch_receiver: None,
            watched_worktree: None,
            watch_generation: 0,
            watch_suppress_until: None,
            recent_repositories: if cfg!(test) {
                RecentRepositories::default()
            } else {
                RecentRepositories::load(&recent_repositories::default_path())
            },
            recent_repositories_path: (!cfg!(test)).then(recent_repositories::default_path),
            shell_environment_path: (!cfg!(test)).then(shell_environment::default_path),
            restored_tabs: HashSet::new(),
            pending_repositories: HashSet::new(),
            deferred_working_tree: HashMap::new(),
            log_panel_open: false,
            bottom_panel_tab: BottomPanelTab::RepoLog,
            log_panel_errors_only: false,
            log_panel_scroll: ScrollHandle::new(),
            log_panel_last_revision: 0,
            app_log_errors_only: false,
            app_log_scroll: ScrollHandle::new(),
            app_log_last_revision: 0,
            terminal_sessions: HashMap::new(),
            fallback_terminal_session: None,
            inspector_collapsed: false,
        }
    }

    fn set_branch_grouping_rule_pattern(
        &mut self,
        id: String,
        pattern: String,
        cx: &mut Context<Self>,
    ) {
        if !self
            .settings
            .branch_grouping_separator
            .set_pattern(&id, pattern)
        {
            return;
        }
        self.save_settings();
        cx.notify();
    }

    fn add_branch_grouping_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.settings.branch_grouping_separator.add_rule();
        let (input, subscription) =
            Self::new_branch_grouping_rule_input(id.clone(), String::new(), window, cx);
        self.branch_grouping_rule_inputs.push(input);
        self.branch_grouping_rule_subscriptions.push(subscription);
        self.save_settings();
        cx.notify();
    }

    fn remove_branch_grouping_rule(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.settings.branch_grouping_separator.remove_rule(id) {
            return;
        }
        self.branch_grouping_rule_inputs
            .retain(|rule| rule.id() != id);
        self.branch_grouping_rule_subscriptions
            .retain(|(rule_id, _)| rule_id != id);
        self.save_settings();
        cx.notify();
    }

    fn set_theme(&mut self, theme: ThemePreference, cx: &mut Context<Self>) {
        self.settings.theme = theme;
        apply_theme(theme, None, cx);
        self.save_settings();
        cx.notify();
    }

    fn set_language(
        &mut self,
        language: LanguagePreference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.language = language;
        i18n::apply(language);
        tray::refresh(cx);
        self.commit_input.update(cx, |input, cx| {
            input.set_placeholder(t!("commit.message_label").to_string(), window, cx);
        });
        self.commit_search_input.update(cx, |input, cx| {
            input.set_placeholder(t!("graph.search_commits").to_string(), window, cx);
        });
        self.sidebar_search_input.update(cx, |input, cx| {
            input.set_placeholder(t!("sidebar.search_placeholder").to_string(), window, cx);
        });
        for rule in &self.branch_grouping_rule_inputs {
            rule.pattern().update(cx, |input, cx| {
                input.set_placeholder(
                    t!("settings.branch_grouping.placeholder").to_string(),
                    window,
                    cx,
                );
            });
        }
        self.save_settings();
        cx.notify();
    }

    fn save_settings(&self) {
        if let Some(path) = &self.settings_path
            && let Err(error) = settings::save(path, &self.settings)
        {
            log::warn!("Could not save {}: {error}", path.display());
        }
    }

    fn new_branch_grouping_rule_input(
        id: String,
        pattern: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (BranchGroupingRuleInput, (String, Subscription)) {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("settings.branch_grouping.placeholder").to_string())
                .default_value(pattern)
        });
        let subscription_id = id.clone();
        let callback_id = id.clone();
        let subscription = cx.subscribe(&input, move |app, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                app.set_branch_grouping_rule_pattern(
                    callback_id.clone(),
                    input.read(cx).value().to_string(),
                    cx,
                );
            }
        });
        (
            BranchGroupingRuleInput { id, pattern: input },
            (subscription_id, subscription),
        )
    }

    fn new_custom_command_input(
        command: &CustomCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (CustomCommandInput, Vec<(String, Subscription)>) {
        let name = cx.new(|cx| {
            let mut input = InputState::new(window, cx)
                .placeholder(t!("custom_command.name_placeholder").to_string());
            input.set_value(command.name.clone(), window, cx);
            input
        });
        let program = cx.new(|cx| {
            let mut input = InputState::new(window, cx)
                .placeholder(t!("custom_command.program_placeholder").to_string());
            input.set_value(command.program.clone(), window, cx);
            input
        });
        let args = cx.new(|cx| {
            let mut input = InputState::new(window, cx)
                .placeholder(t!("custom_command.args_placeholder").to_string());
            input.set_value(command.args.clone(), window, cx);
            input
        });
        let subscribe = |input: &Entity<InputState>, cx: &mut Context<Self>| {
            cx.subscribe(input, |app, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    app.sync_custom_commands(cx);
                }
            })
        };
        let subscriptions = [&name, &program, &args]
            .into_iter()
            .map(|input| (command.id.clone(), subscribe(input, cx)))
            .collect();
        (
            CustomCommandInput {
                id: command.id.clone(),
                name,
                program,
                args,
            },
            subscriptions,
        )
    }

    fn sync_custom_commands(&mut self, cx: &mut Context<Self>) {
        let commands = self
            .custom_command_inputs
            .iter()
            .map(|row| CustomCommand {
                id: row.id.clone(),
                name: row.name.read(cx).value().to_string(),
                program: row.program.read(cx).value().to_string(),
                args: row.args.read(cx).value().to_string(),
            })
            .collect();
        self.settings.custom_commands = commands;
        self.save_settings();
        cx.notify();
    }

    fn add_custom_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (input, subscriptions) =
            Self::new_custom_command_input(&CustomCommand::empty(), window, cx);
        self.custom_command_inputs.push(input);
        self.custom_command_subscriptions.extend(subscriptions);
        self.sync_custom_commands(cx);
    }

    fn remove_custom_command(&mut self, id: &str, cx: &mut Context<Self>) {
        self.custom_command_inputs.retain(|row| row.id != id);
        self.custom_command_subscriptions
            .retain(|(row_id, _)| row_id != id);
        self.sync_custom_commands(cx);
    }

    fn custom_menu_commands(&self) -> Vec<CustomCommand> {
        self.settings
            .custom_commands
            .iter()
            .filter(|command| !command.name.trim().is_empty() && !command.program.trim().is_empty())
            .cloned()
            .collect()
    }

    fn active_app_tab(&self) -> Option<&AppTab> {
        self.active_tab.and_then(|index| self.tabs.get(index))
    }

    fn active_tab(&self) -> Option<Entity<RepoTab>> {
        self.active_app_tab().and_then(|tab| tab.repository.clone())
    }

    fn repository_tabs(&self) -> impl Iterator<Item = Entity<RepoTab>> + '_ {
        self.tabs.iter().filter_map(|tab| tab.repository.clone())
    }

    fn repository_tab(&self, id: u64, cx: &App) -> Option<Entity<RepoTab>> {
        self.repository_tabs().find(|tab| tab.read(cx).id == id)
    }

    pub(crate) fn set_sidebar_collapsed(
        &mut self,
        collapsed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self
            .active_tab()
            .filter(|tab| tab.read(cx).is_sidebar_collapsed() != collapsed)
        {
            tab.update(cx, |tab, cx| {
                tab.set_sidebar_collapsed(collapsed);
                cx.notify();
            });
        }
        self.workspace_dock
            .set_sidebar_width(collapsed, self.sidebar_expanded_width, window, cx);
        cx.notify();
    }

    pub(crate) fn commit_sidebar_live_width(
        &mut self,
        width: Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(width) = width else {
            return;
        };
        let rem_size = window.rem_size();
        let collapsed = width < rems(SIDEBAR_COLLAPSE_THRESHOLD).to_pixels(rem_size);
        if !collapsed {
            self.sidebar_expanded_width = width.clamp(
                rems(SIDEBAR_MIN_EXPANDED_WIDTH).to_pixels(rem_size),
                rems(SIDEBAR_MAX_WIDTH).to_pixels(rem_size),
            );
        }
        self.set_sidebar_collapsed(collapsed, window, cx);
    }

    pub(crate) fn set_log_panel_open(
        &mut self,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if open && self.active_tab().is_none() && self.bottom_panel_tab == BottomPanelTab::RepoLog {
            self.bottom_panel_tab = BottomPanelTab::AppLog;
        }
        if self.log_panel_open != open {
            self.log_panel_open = open;
        }
        self.workspace_dock.set_bottom_open(open, window, cx);
        if open && self.bottom_panel_tab == BottomPanelTab::Terminal {
            let terminal = self.active_terminal_view(cx);
            window.focus(&terminal.read(cx).focus_handle(cx), cx);
        }
        cx.notify();
    }

    pub(crate) fn set_bottom_panel_tab(
        &mut self,
        tab: BottomPanelTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.bottom_panel_tab != tab {
            self.bottom_panel_tab = tab;
            app_log::info("ui", "switch-bottom-panel-tab", format!("{tab:?}"));
        }
        if tab == BottomPanelTab::Terminal {
            let terminal = self.active_terminal_view(cx);
            window.focus(&terminal.read(cx).focus_handle(cx), cx);
        }
        cx.notify();
    }

    pub(crate) fn active_terminal_view(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Entity<ui::TerminalView> {
        if let Some(tab) = self.active_tab() {
            let (tab_id, worktree) = {
                let tab = tab.read(cx);
                (tab.id, tab.active_worktree.clone())
            };
            return self
                .terminal_sessions
                .entry((tab_id, worktree.clone()))
                .or_insert_with(|| cx.new(|cx| ui::TerminalView::new(worktree, cx)))
                .clone();
        }
        if let Some(existing) = &self.fallback_terminal_session {
            return existing.clone();
        }
        let default_dir = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .filter(|dir| dir.is_dir())
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(std::env::temp_dir);
        let entity = cx.new(|cx| ui::TerminalView::new(default_dir, cx));
        self.fallback_terminal_session = Some(entity.clone());
        entity
    }

    pub(crate) fn set_inspector_collapsed(
        &mut self,
        collapsed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.inspector_collapsed != collapsed {
            self.inspector_collapsed = collapsed;
        }
        self.workspace_dock
            .set_inspector_collapsed(collapsed, window, cx);
        cx.notify();
    }

    fn dismiss_active_status(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let changed = tab.update(cx, |tab, cx| {
            let had_error = tab.error.take().is_some();
            let had_notice = tab.notice.take().is_some();
            let had_status = had_error || had_notice;
            if had_status {
                cx.notify();
            }
            had_status
        });
        if changed {
            cx.notify();
        }
    }

    pub(crate) fn render_workspace_center(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let center_view = self
            .active_tab()
            .map(|tab| tab.read(cx).center_view())
            .unwrap_or(CenterView::Graph);
        match center_view {
            CenterView::Graph => ui::render_commit_graph(self, cx, window).into_any_element(),
            CenterView::Diff => ui::render_diff(self, cx).into_any_element(),
        }
    }

    pub(crate) fn render_workspace_inspector(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_diff = self
            .active_tab()
            .and_then(|tab| tab.read(cx).active_diff_target());
        match active_diff {
            None if self
                .active_tab()
                .is_some_and(|tab| tab.read(cx).selected_commit().is_some()) =>
            {
                ui::render_commit_detail(self, cx, window).into_any_element()
            }
            Some(ActiveDiff::Worktree { .. }) | None => v_resizable("review-inspector")
                .child(resizable_panel().child(ui::render_file_tree(self, cx, window)))
                .child(
                    resizable_panel()
                        .size(rems(11.).to_pixels(window.rem_size()))
                        .size_range(
                            rems(9.).to_pixels(window.rem_size())
                                ..rems(32.).to_pixels(window.rem_size()),
                        )
                        .child(ui::render_commit_box(self, cx)),
                )
                .into_any_element(),
            Some(ActiveDiff::Commit { .. } | ActiveDiff::Comparison { .. }) => {
                ui::render_commit_detail(self, cx, window).into_any_element()
            }
        }
    }

    pub(crate) fn render_workspace_log_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        ui::render_log_panel(self, window, cx).into_any_element()
    }

    fn app_tab_index(&self, id: AppTabId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    fn move_app_tab(&mut self, dragged: AppTabId, target: AppTabId, cx: &mut Context<Self>) {
        let (Some(from), Some(to)) = (self.app_tab_index(dragged), self.app_tab_index(target))
        else {
            return;
        };
        if from == to {
            return;
        }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active_tab = self.active_tab.map(|active| {
            if active == from {
                to
            } else if from < to && active > from && active <= to {
                active - 1
            } else if from > to && active >= to && active < from {
                active + 1
            } else {
                active
            }
        });
        if let Some(active) = self.active_tab {
            self.tab_bar_scroll.scroll_to_item(active);
        }
        self.sync_recent_repositories(cx);
        cx.notify();
    }

    fn update_tab(
        &mut self,
        id: u64,
        update: impl FnOnce(&mut RepoTab, &mut Context<RepoTab>),
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.repository_tab(id, cx) {
            tab.update(cx, update);
        }
    }

    pub(crate) fn set_commit_author_filter_for_scope(
        &mut self,
        scope: &(u64, PathBuf),
        identities: &[String],
        cx: &mut Context<Self>,
    ) {
        if !ui::author_filter_scope_is_active(self, cx, scope) {
            return;
        }
        let Some(tab) = self.repository_tabs().find(|tab| {
            let tab = tab.read(cx);
            tab.id == scope.0 && tab.active_worktree == scope.1
        }) else {
            return;
        };
        tab.update(cx, |tab, _| tab.set_commit_author_filter(identities));
        cx.notify();
    }

    fn open_repositories(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        for path in paths {
            self.open_repository(path, cx);
        }
    }

    fn open_repository(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        self.open_error = None;
        let nested = self.repository_tabs().find(|tab| {
            let tab = tab.read(cx);
            tab.snapshot.is_some() && path != tab.path && path.starts_with(&tab.path)
        });
        if let Some(tab) = nested {
            let id = tab.read(cx).id;
            self.enter_submodule(id, path, cx);
            return;
        }
        let existing = self
            .repository_tabs()
            .find(|tab| tab.read(cx).owns_worktree(&path));
        if let Some(tab) = existing {
            let id = tab.read(cx).id;
            let still_loading = {
                let state = tab.read(cx);
                state.loading && state.snapshot.is_none()
            };
            if let Some(index) = self.app_tab_index(AppTabId::Repository(id)) {
                self.activate_app_tab(index, cx);
            }
            if !still_loading {
                self.switch_worktree(id, path, cx);
            }
            return;
        }
        if self.pending_repositories.contains(&path) {
            return;
        }

        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let placeholder = cx.new(|_| RepoTab::new(id, path.clone()));
        self.tabs.push(AppTab::repository(id, placeholder));
        self.activate_app_tab(self.tabs.len() - 1, cx);
        app_log::info("repo", "open-repository", path.display().to_string());
        cx.notify();

        self.start_repository_load(id, path, true, cx);
    }

    fn start_repository_load(
        &mut self,
        id: u64,
        path: PathBuf,
        report_error: bool,
        cx: &mut Context<Self>,
    ) {
        if self.repository_tab(id, cx).is_none() || !self.pending_repositories.insert(path.clone())
        {
            return;
        }
        let started = Instant::now();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let fast_path = path.clone();
            let fast = cx
                .background_executor()
                .spawn(async move { load_snapshot_fast(&fast_path) })
                .await;
            app.update(cx, |app, cx| match fast {
                Ok(snapshot) => {
                    app_log::timed(
                        "repo",
                        "snapshot-fast",
                        format!(
                            "{} (branches={}, remotes={}, tags={})",
                            snapshot.context.work_dir.display(),
                            snapshot.branches.len(),
                            snapshot.remote_branches.len(),
                            snapshot.tags.len()
                        ),
                        started,
                    );
                    app.paint_repository_tab(id, &path, snapshot, cx);
                }
                Err(error) => {
                    app_log::timed_level(
                        app_log::AppLogLevel::Error,
                        "repo",
                        "snapshot-fast",
                        format!("{}: {error}", path.display()),
                        started,
                    );
                    app.pending_repositories.remove(&path);
                    let error = error.to_string();
                    app.fail_repository_load(id, &path, &error, report_error, cx);
                }
            });
        })
        .detach();
    }

    /// Puts a tab on screen from the refs alone and starts its history.
    ///
    /// The refs-only snapshot is also parked for the working-tree half, so that
    /// read can start from it later without opening the repository and walking
    /// its refs a second time. It is parked before the history request is made:
    /// a history page that came back before the snapshot was recorded would
    /// otherwise leave the tab waiting for a working tree that never starts.
    fn paint_repository_tab(
        &mut self,
        id: u64,
        path: &Path,
        snapshot: RepoSnapshot,
        cx: &mut Context<Self>,
    ) {
        let existing = self.repository_tabs().find(|tab| {
            let tab = tab.read(cx);
            tab.id != id && tab.owns_repository(&snapshot.context.common_dir)
        });
        if let Some(existing) = existing {
            let existing_id = existing.read(cx).id;
            if let Some(placeholder_index) = self.app_tab_index(AppTabId::Repository(id)) {
                self.close_tab(placeholder_index, cx);
            }
            if let Some(index) = self.app_tab_index(AppTabId::Repository(existing_id)) {
                self.activate_app_tab(index, cx);
            }
            self.switch_worktree(existing_id, snapshot.context.work_dir, cx);
            self.pending_repositories.remove(path);
            return;
        }
        let Some(tab) = self.repository_tab(id, cx) else {
            self.pending_repositories.remove(path);
            return;
        };
        let carry = snapshot.clone();
        tab.update(cx, |tab, cx| {
            tab.apply_fast_snapshot(snapshot);
            cx.notify();
        });
        self.watch_active(cx);
        self.deferred_working_tree.insert(id, carry.clone());
        // The graph is what the first paint shows; its page is requested before
        // the working tree is allowed to start. When history is already loaded
        // (switching back to a tab) there is nothing to wait for, so the scan
        // starts right away.
        if !self.load_history(tab, cx) {
            self.deferred_working_tree.remove(&id);
            self.start_working_tree_load(id, carry, cx);
        }
        self.sync_recent_repositories(cx);
        cx.notify();
    }

    /// Reads the working-tree half of a tab that is already showing its graph.
    fn start_working_tree_load(&mut self, id: u64, snapshot: RepoSnapshot, cx: &mut Context<Self>) {
        if self.repository_tab(id, cx).is_none() {
            self.pending_repositories.remove(&snapshot.context.work_dir);
            return;
        }
        let started = Instant::now();
        let path = snapshot.context.work_dir.clone();
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let full_path = path.clone();
            let full = cx
                .background_executor()
                .spawn(async move { load_working_tree_snapshot(snapshot, &cli) })
                .await;
            app.update(cx, |app, cx| {
                app.pending_repositories.remove(&full_path);
                match full {
                    Ok(snapshot) => {
                        app_log::timed(
                            "repo",
                            "working-tree-scan",
                            format!(
                                "{} (changes={}, stashes={}, worktrees={}, submodules={})",
                                snapshot.context.work_dir.display(),
                                snapshot.changes.len(),
                                snapshot.stashes.len(),
                                snapshot.worktrees.len(),
                                snapshot.submodules.len()
                            ),
                            started,
                        );
                        app.apply_working_tree_snapshot(id, snapshot, cx);
                    }
                    // The tab is already on screen with its graph; a working
                    // tree that cannot be read only costs it the change list.
                    Err(error) => {
                        app_log::timed_level(
                            app_log::AppLogLevel::Warn,
                            "repo",
                            "working-tree-scan",
                            format!("{}: {error}", full_path.display()),
                            started,
                        );
                        log::warn!(
                            "Could not read the working tree of {}: {error}",
                            full_path.display()
                        );
                        app.finish_working_tree_load(id, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Starts a deferred working-tree scan once the graph of that tab is up.
    fn after_history_first_page(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(snapshot) = self.deferred_working_tree.remove(&id) else {
            return;
        };
        // The tab may have been switched to another worktree while its first
        // history page was in flight; reading that old checkout now would put
        // the wrong change list on screen.
        let still_current = self
            .repository_tab(id, cx)
            .is_some_and(|tab| tab.read(cx).active_worktree == snapshot.context.work_dir);
        if !still_current {
            self.pending_repositories.remove(&snapshot.context.work_dir);
            return;
        }
        self.start_working_tree_load(id, snapshot, cx);
    }

    /// Fills in the working-tree half of a tab that is already on screen.
    fn apply_working_tree_snapshot(
        &mut self,
        id: u64,
        snapshot: RepoSnapshot,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.repository_tab(id, cx) else {
            return;
        };
        // Reading a large checkout takes long enough that the tab can be
        // switched to another worktree in the meantime; that result describes
        // the checkout that is no longer shown.
        if tab.read(cx).active_worktree != snapshot.context.work_dir {
            return;
        }
        tab.update(cx, |tab, cx| {
            tab.apply_snapshot(snapshot);
            cx.notify();
        });
        self.file_tree_revision = None;
        self.commit_file_tree_revision = None;
        self.sync_file_tree(cx);
        self.sync_commit_file_tree(cx);
        self.load_active_diff(tab.clone(), cx);
        self.sync_recent_repositories(cx);
        cx.notify();
    }

    /// Releases the sidebar skeleton of a tab whose working tree failed to load.
    fn finish_working_tree_load(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(tab) = self.repository_tab(id, cx) {
            tab.update(cx, |tab, cx| {
                tab.finish_working_tree_load();
                cx.notify();
            });
        }
        cx.notify();
    }

    /// Drops the placeholder of a repository that could not be read.
    fn fail_repository_load(
        &mut self,
        id: u64,
        path: &Path,
        error: &str,
        report_error: bool,
        cx: &mut Context<Self>,
    ) {
        log::warn!("Could not load repository {}: {error}", path.display());
        let missing = matches!(
            std::fs::metadata(path),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound
        );
        // Closing the placeholder clears the last active repository. A load
        // that failed only for the snapshot — a directory that is still there
        // but not a repository, say — keeps it as the recorded choice, so the
        // next start still offers it.
        let last_active = self.last_active_repository.clone();
        if let Some(index) = self.app_tab_index(AppTabId::Repository(id)) {
            self.close_tab(index, cx);
        }
        if !missing && self.last_active_repository.is_none() {
            self.last_active_repository = last_active;
        }
        if missing {
            self.recent_repositories.remove(path);
            self.save_recent_repositories();
        }
        if report_error {
            self.open_error = Some(format!("{}: {error}", path.display()));
        }
        if self.repository_tabs().next().is_none()
            && self.active_app_tab().map(|tab| tab.id) != Some(AppTabId::Settings)
        {
            self.show_initial_welcome(cx);
        }
        cx.notify();
    }

    fn dismiss_restore_welcome(&mut self) {
        if let Some(index) = self.app_tab_index(AppTabId::Welcome) {
            self.tabs.remove(index);
            self.tool_return_tabs.remove(&AppTabId::Welcome);
            if self.active_tab.is_some_and(|active| active > index) {
                self.active_tab = self.active_tab.map(|active| active - 1);
            } else if self.active_tab == Some(index) {
                self.active_tab = None;
            }
        }
    }

    fn has_recent_repositories(&self) -> bool {
        !self.recent_repositories.is_empty()
    }

    /// Brings the previous session back: every recorded tab reappears at once,
    /// but only the tab that was active gets its repository read. The other
    /// tabs load when they are first shown, so a session with four open
    /// repositories pays for one snapshot instead of four.
    fn restore_repositories(&mut self, cx: &mut Context<Self>) {
        let paths = self.recent_repositories.tab_paths();
        if paths.is_empty() {
            self.show_initial_welcome(cx);
            return;
        }
        let active_path = self.recent_repositories.active_path();
        let should_activate = self.tabs.is_empty()
            || (self.tabs.len() == 1
                && self.active_app_tab().map(|tab| tab.id) == Some(AppTabId::Welcome));
        self.last_active_repository = active_path.clone();
        if should_activate {
            self.dismiss_restore_welcome();
        }

        let mut active_index = None;
        let mut first_index = None;
        let mut missing_paths = Vec::new();
        for path in paths {
            // A recorded tab whose directory is gone would only come back as a
            // strip entry that fails the moment it is clicked.
            if !path.exists() {
                missing_paths.push(path);
                continue;
            }
            if self
                .repository_tabs()
                .any(|tab| tab.read(cx).owns_worktree(&path))
            {
                continue;
            }
            let id = self.next_tab_id;
            self.next_tab_id += 1;
            let tab = cx.new(|_| RepoTab::new(id, path.clone()));
            self.tabs.push(AppTab::repository(id, tab));
            let index = self.tabs.len() - 1;
            first_index.get_or_insert(index);
            if active_index.is_none() && active_path.as_ref() == Some(&path) {
                active_index = Some(index);
            }
            self.restored_tabs.insert(id);
        }

        if !missing_paths.is_empty() {
            for path in &missing_paths {
                self.recent_repositories.remove(path);
                if self.last_active_repository.as_deref() == Some(path.as_path()) {
                    self.last_active_repository = None;
                }
            }
            self.save_recent_repositories();
        }

        if let (true, Some(index)) = (should_activate, active_index.or(first_index)) {
            // Selecting the restored tab is what reads its repository.
            self.activate_app_tab(index, cx);
        } else if self.tabs.is_empty() {
            self.show_initial_welcome(cx);
        } else {
            self.sync_recent_repositories(cx);
            cx.notify();
        }
    }

    fn sync_recent_repositories(&mut self, cx: &Context<Self>) {
        let paths = self
            .repository_tabs()
            .map(|tab| tab.read(cx).navigation_root())
            .collect::<Vec<_>>();
        for path in &paths {
            self.recent_repositories.record(path);
        }
        if !paths.is_empty() {
            self.recent_repositories.set_tab_order(&paths);
        }
        if let Some(active) = self.last_active_repository.take()
            && self.recent_repositories.contains(&active)
        {
            self.recent_repositories.set_active(&active);
            self.last_active_repository = Some(active);
        }
        self.save_recent_repositories();
    }

    fn save_recent_repositories(&self) {
        let Some(path) = &self.recent_repositories_path else {
            return;
        };
        if let Err(error) = recent_repositories::save(path, &self.recent_repositories) {
            log::warn!(
                "Could not save recent repositories in {}: {error}",
                path.display()
            );
        }
    }

    fn show_initial_welcome(&mut self, cx: &mut Context<Self>) {
        if let Some(index) = self.app_tab_index(AppTabId::Welcome) {
            self.activate_app_tab(index, cx);
        } else {
            self.tabs.push(AppTab::welcome());
            self.activate_app_tab(self.tabs.len() - 1, cx);
        }
    }

    fn open_welcome(&mut self, cx: &mut Context<Self>) {
        self.open_error = None;
        self.open_tool_tab(AppTabId::Welcome, cx);
    }

    fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.open_tool_tab(AppTabId::Settings, cx);
    }

    fn open_tool_tab(&mut self, id: AppTabId, cx: &mut Context<Self>) {
        if let Some(index) = self.app_tab_index(id) {
            if let Some(active) = self.active_app_tab().map(|tab| tab.id) {
                self.set_tool_return_tab(id, active);
            }
            self.activate_app_tab(index, cx);
            return;
        }
        if let Some(active) = self.active_app_tab().map(|tab| tab.id) {
            self.set_tool_return_tab(id, active);
        }
        self.tabs.push(match id {
            AppTabId::Welcome => AppTab::welcome(),
            AppTabId::Settings => AppTab::settings(),
            AppTabId::Repository(_) => return,
        });
        self.activate_app_tab(self.tabs.len() - 1, cx);
    }

    fn set_tool_return_tab(&mut self, id: AppTabId, active: AppTabId) {
        if id == active {
            return;
        }
        if self.tool_return_tabs.get(&active) == Some(&id) {
            self.tool_return_tabs.remove(&active);
        }
        self.tool_return_tabs.insert(id, active);
    }

    fn activate_app_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        self.active_tab = Some(index);
        self.pending_reveal = None;
        self.tab_bar_scroll.scroll_to_item(index);
        match self.tabs[index].id {
            AppTabId::Repository(_) => {
                if let Some(tab) = self.active_tab() {
                    let path = tab.read(cx).active_worktree.display().to_string();
                    app_log::info("app", "switch-tab", path);
                }
            }
            AppTabId::Welcome => app_log::info("app", "switch-tab", "welcome"),
            AppTabId::Settings => app_log::info("app", "switch-tab", "settings"),
        }
        self.commit_graph_offset_y = 0.0;
        self.commit_graph_scroll
            .set_offset(gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(0.0)));
        // A tab restored from the previous session has no snapshot yet: read
        // its repository now that it is on screen.
        let pending_load = self.active_tab().and_then(|tab| {
            let tab = tab.read(cx);
            (tab.snapshot.is_none() && self.restored_tabs.contains(&tab.id))
                .then(|| (tab.id, tab.active_worktree.clone()))
        });
        if let Some((id, path)) = pending_load {
            self.restored_tabs.remove(&id);
            self.start_repository_load(id, path, false, cx);
        }
        self.watch_active(cx);
        if let Some(tab) = self.active_tab() {
            let path = tab.read(cx).active_worktree.clone();
            self.last_active_repository = Some(path);
            self.sync_file_tree(cx);
            self.sync_commit_file_tree(cx);
            self.load_active_diff(tab.clone(), cx);
            if let Some(target) = tab.read(cx).comparison_target() {
                self.load_comparison_files(tab.clone(), target, cx);
            } else if let Some(oid) = tab.read(cx).selected_commit() {
                self.load_commit_files(tab.clone(), oid, cx);
            }
            if tab.read(cx).history_needs_load() {
                self.load_history(tab, cx);
            }
        }
        self.sync_recent_repositories(cx);
        cx.notify();
    }

    fn close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        let was_active = self.active_tab == Some(index);
        let closed = self.tabs.remove(index);
        let return_tab = self.tool_return_tabs.get(&closed.id).copied();
        if let Some(ref repository) = closed.repository {
            let (tab_id, closed_path) = {
                let tab = repository.read(cx);
                (tab.id, tab.active_worktree.clone())
            };
            app_log::info("repo", "close-tab", closed_path.display().to_string());
            // A tab that is closed before its working-tree scan started would
            // otherwise keep its path in `pending_repositories` forever, and
            // reopening that repository would be ignored as "already loading".
            if let Some(snapshot) = self.deferred_working_tree.remove(&tab_id) {
                self.pending_repositories.remove(&snapshot.context.work_dir);
            }
            let open_tab_ids = self
                .repository_tabs()
                .map(|tab| tab.read(cx).id)
                .collect::<HashSet<_>>();
            retain_cached(&mut self.diff_states, |(id, _, _)| {
                open_tab_ids.contains(id)
            });
            retain_cached(&mut self.comparison_diff_states, |(id, _, _, _)| {
                open_tab_ids.contains(id)
            });
            retain_cached(&mut self.comparison_diffs, |(id, _, _, _)| {
                open_tab_ids.contains(id)
            });
            self.comparison_file_requests
                .retain(|key| open_tab_ids.contains(&key.0));
            self.commit_author_filter_comboboxes
                .retain(|key, _| open_tab_ids.contains(&key.0));
            self.commit_author_filter_subscriptions
                .retain(|key, _| open_tab_ids.contains(&key.0));
            self.commit_author_filter_authors
                .retain(|key, _| open_tab_ids.contains(&key.0));
            self.branch_switcher_comboboxes
                .retain(|key, _| open_tab_ids.contains(&key.0));
            self.branch_switcher_subscriptions
                .retain(|key, _| open_tab_ids.contains(&key.0));
            self.branch_switcher_branches
                .retain(|key, _| open_tab_ids.contains(&key.0));
            self.terminal_sessions
                .retain(|(id, _), _| open_tab_ids.contains(id));
            if self
                .last_active_repository
                .as_ref()
                .is_some_and(|path| repository.read(cx).owns_worktree(path))
            {
                self.last_active_repository = None;
            }
            log::debug!("Closed repository tab {tab_id}");
        }
        self.tool_return_tabs
            .retain(|_, return_tab| self.tabs.iter().any(|tab| tab.id == *return_tab));
        if was_active {
            if closed.repository.is_some() && self.repository_tabs().next().is_none() {
                self.show_initial_welcome(cx);
            } else if let Some(return_tab) = return_tab.and_then(|id| self.app_tab_index(id)) {
                self.activate_app_tab(return_tab, cx);
            } else if self.tabs.is_empty() {
                self.show_initial_welcome(cx);
            } else {
                let next = index.min(self.tabs.len() - 1);
                self.activate_app_tab(next, cx);
            }
        } else if let Some(active) = self.active_tab {
            self.active_tab = Some(active.saturating_sub(usize::from(active > index)));
        }
        self.sync_file_tree(cx);
        self.sync_commit_file_tree(cx);
        self.sync_recent_repositories(cx);
        cx.notify();
    }

    fn switch_worktree(&mut self, tab_id: u64, path: PathBuf, cx: &mut Context<Self>) {
        self.switch_view(tab_id, path, Vec::new(), cx);
    }

    fn enter_submodule(&mut self, tab_id: u64, path: PathBuf, cx: &mut Context<Self>) {
        let Some(tab) = self.repository_tab(tab_id, cx) else {
            return;
        };
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        let chain = tab.update(cx, |tab, _| {
            if tab.active_worktree == path {
                return None;
            }
            let mut chain = tab.parent_stack.clone();
            chain.push(tab.active_worktree.clone());
            Some(chain)
        });
        let Some(chain) = chain else {
            return;
        };
        self.switch_view(tab_id, path, chain, cx);
    }

    fn switch_view(
        &mut self,
        tab_id: u64,
        path: PathBuf,
        parent_stack: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.repository_tab(tab_id, cx) else {
            return;
        };
        if !tab.update(cx, |tab, _| {
            tab.begin_context_switch(path.clone(), parent_stack.clone())
        }) {
            return;
        }
        let action = if parent_stack.is_empty() {
            "switch-worktree"
        } else {
            "enter-submodule"
        };
        app_log::info("repo", action, path.display().to_string());
        if let Some(index) = self.app_tab_index(AppTabId::Repository(tab_id)) {
            self.activate_app_tab(index, cx);
        }
        self.refresh_tab_inner(tab, cx, false, false);
        cx.notify();
    }

    fn refresh_tab(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        self.refresh_tab_inner(tab, cx, true, false);
    }

    /// Reloads a tab after a Git command failed. The command may still have
    /// changed the repository (a rebase that stopped on a conflict, a
    /// cherry-pick waiting to be resolved), so the snapshot has to be re-read
    /// even though the action did not succeed — and the message that explains
    /// the failure must survive that reload.
    fn refresh_tab_after_failure(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        self.refresh_tab_inner(tab, cx, true, true);
    }

    fn refresh_tab_inner(
        &mut self,
        tab: Entity<RepoTab>,
        cx: &mut Context<Self>,
        invalidate_generation: bool,
        keep_messages: bool,
    ) {
        let (id, path, parent_stack, generation) = tab.update(cx, |tab, _| {
            if invalidate_generation {
                tab.generation += 1;
            }
            (
                tab.id,
                tab.active_worktree.clone(),
                tab.parent_stack.clone(),
                tab.generation,
            )
        });
        tab.update(cx, |tab, cx| {
            tab.loading = tab.snapshot.is_none();
            if !keep_messages {
                tab.error = None;
            }
            if invalidate_generation {
                tab.clear_commit_files_loading();
            }
            cx.notify();
        });
        cx.notify();
        let started = Instant::now();
        let refresh_path = path.clone();
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { load_snapshot_with_parents(&path, parent_stack, &cli) })
                .await;
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut applied = false;
                current.update(cx, |tab, cx| {
                    if tab.generation != generation {
                        cx.notify();
                        return;
                    }
                    applied = true;
                    match result {
                        Ok(snapshot) => {
                            app_log::timed(
                                "repo",
                                "refresh-snapshot",
                                format!(
                                    "{} (branch={}, changes={})",
                                    refresh_path.display(),
                                    snapshot.branch,
                                    snapshot.changes.len()
                                ),
                                started,
                            );
                            tab.apply_snapshot(snapshot);
                        }
                        Err(error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "repo",
                                "refresh-snapshot",
                                format!("{}: {error}", refresh_path.display()),
                                started,
                            );
                            tab.loading = false;
                            tab.error = Some(error.to_string());
                        }
                    }
                    cx.notify();
                });
                if applied {
                    app.watch_active(cx);
                    app.sync_file_tree(cx);
                    app.sync_commit_file_tree(cx);
                    app.load_active_diff(current.clone(), cx);
                    if current.read(cx).history_needs_load() {
                        app.load_history(current, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_active_diff(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        match tab.read(cx).active_diff_target() {
            Some(ActiveDiff::Worktree { .. }) => self.load_diff(tab, cx),
            Some(ActiveDiff::Commit { .. }) => self.load_commit_diff(tab, cx),
            Some(ActiveDiff::Comparison { comparison, .. }) => {
                self.load_comparison_files(tab.clone(), comparison, cx);
                self.load_comparison_diff(tab, cx);
            }
            None => {}
        }
    }

    fn load_diff(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        let Some((id, context, target, changes, staged, generation, worktree, diff_generation)) =
            tab.update(cx, |tab, _| {
                let target = match tab.active_diff_target()? {
                    ActiveDiff::Worktree { path } => ActiveDiff::Worktree { path },
                    _ => return None,
                };
                let changes = tab.selected_changes();
                if changes.is_empty() {
                    return None;
                }
                let staged = tab.selected_change_is_staged();
                let context = tab.snapshot.as_ref()?.context.clone();
                let diff_generation = tab.begin_diff_load(target.clone())?;
                Some((
                    tab.id,
                    context,
                    target,
                    changes,
                    staged,
                    tab.generation,
                    tab.active_worktree.clone(),
                    diff_generation,
                ))
            })
        else {
            return;
        };
        let started = Instant::now();
        let diff_kind = match &target {
            ActiveDiff::Worktree { path } => format!("worktree:{}", path.display()),
            ActiveDiff::Commit { oid, path } => {
                format!("commit:{} path={}", git_core::oid_hex(oid), path.display())
            }
            ActiveDiff::Comparison { .. } => "comparison".to_string(),
        };
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn({
                    let target = target.clone();
                    async move { load_worktree_changes_diff(&context, &target, &changes, staged) }
                })
                .await;
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                app.finish_diff_load_timed(
                    current,
                    target,
                    generation,
                    worktree,
                    diff_generation,
                    result,
                    Some((diff_kind, started)),
                    cx,
                );
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_diff_load_timed(
        &mut self,
        current: Entity<RepoTab>,
        target: ActiveDiff,
        generation: u64,
        worktree: PathBuf,
        diff_generation: u64,
        result: Result<(FileDiff, Vec<DiffFile>), String>,
        timing: Option<(String, Instant)>,
        cx: &mut Context<Self>,
    ) {
        let accepted = current.read(cx).generation == generation
            && current.read(cx).active_worktree == worktree
            && current
                .read(cx)
                .accepts_diff_result(target.clone(), diff_generation);
        current.update(cx, |tab, _| tab.finish_diff_load(&target, diff_generation));
        if !accepted {
            return;
        }
        match result {
            Ok((diff, files)) => {
                if let Some((diff_kind, started)) = timing {
                    app_log::timed(
                        "diff",
                        "load-diff",
                        format!("{diff_kind} (files={})", files.len()),
                        started,
                    );
                }
                let mode = self.diff_mode;
                let state = self.diff_state_for_target(&current, &target, cx);
                state.update(cx, |state, cx| {
                    state.set_files(files, cx);
                    if state.mode() != mode {
                        state.set_mode(mode, cx);
                    }
                });
                current.update(cx, |tab, cx| {
                    tab.apply_diff(target, diff);
                    cx.notify();
                });
            }
            Err(error) => {
                if let Some((diff_kind, started)) = timing {
                    app_log::timed_level(
                        app_log::AppLogLevel::Error,
                        "diff",
                        "load-diff",
                        format!("{diff_kind}: {error}"),
                        started,
                    );
                }
                current.update(cx, |tab, cx| {
                    tab.clear_diff();
                    tab.error = Some(error);
                    cx.notify();
                });
            }
        }
    }

    fn show_graph(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab() {
            tab.update(cx, |tab, cx| {
                tab.show_graph();
                cx.notify();
            });
            self.sync_file_tree(cx);
            self.sync_commit_file_tree(cx);
        }
        cx.notify();
    }

    fn select_commit(&mut self, oid: [u8; 20], cx: &mut Context<Self>) {
        // Any selection made from the graph replaces a sidebar jump that was
        // still waiting for its row to be loaded.
        self.pending_reveal = None;
        if let Some(tab) = self.active_tab() {
            tab.update(cx, |tab, cx| {
                tab.select_commit_single(oid);
                cx.notify();
            });
            self.load_commit_files(tab, oid, cx);
            self.sync_commit_file_tree(cx);
        }
        cx.notify();
    }

    /// Selects a commit picked in the sidebar and puts its row in the middle of
    /// the graph.
    ///
    /// Branches, tags and stashes are rows in the sidebar but commits in the
    /// graph, so clicking one moves the graph to that commit instead of only
    /// highlighting the sidebar row. When the commit is not in the loaded page
    /// yet (an old tag clicked while the history is still loading) the jump is
    /// remembered and retried as soon as the history lands.
    fn reveal_sidebar_commit(&mut self, tab_id: u64, oid: [u8; 20], cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let (current_id, center_view, has_history) = {
            let tab = tab.read(cx);
            (tab.id, tab.center_view(), tab.history().is_some())
        };
        if current_id != tab_id {
            return;
        }
        if center_view == CenterView::Diff {
            self.show_graph(cx);
        }
        self.select_commit(oid, cx);
        if !self.reveal_commit_row(oid, cx) {
            self.pending_reveal = Some((tab_id, oid));
            if center_view == CenterView::Diff && has_history {
                cx.spawn(async move |app, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(16))
                        .await;
                    app.update(cx, |app, cx| app.apply_pending_reveal(cx)).ok();
                })
                .detach();
            }
        }
    }

    /// Brings a commit on screen, moving the graph only on the axes that need
    /// it.
    ///
    /// Centering a row that the reader can already see makes the list jump for
    /// no gain, so a sidebar click on a commit near the current scroll position
    /// leaves the graph where it is and only changes the selection. The same
    /// goes for the lanes: a commit far to the right is off screen even when
    /// its row is in view, so the graph scrolls sideways until its node shows.
    fn reveal_commit_row(&mut self, oid: [u8; 20], cx: &mut Context<Self>) -> bool {
        let Some((index, total_rows, visual_index)) = self.commit_row_position(oid, cx) else {
            return false;
        };
        let viewport_height = f32::from(self.commit_graph_scroll.bounds().size.height);
        if viewport_height <= 0.0 {
            return false;
        }
        let row_height = self.commit_graph_row_height;
        let top = visual_index as f32 * row_height;
        let mut moved = false;
        if top < self.commit_graph_offset_y - 0.5
            || top + row_height > self.commit_graph_offset_y + viewport_height + 0.5
        {
            self.scroll_row_to_middle(visual_index, total_rows, viewport_height);
            moved = true;
        }
        moved |= self.reveal_commit_lane(index, cx);
        if moved {
            cx.notify();
        }
        true
    }

    /// Where `oid` sits in the graph: its index in the history, the number of
    /// painted rows, and its row in the painted order (the working-tree row, if
    /// any, comes first).
    fn commit_row_position(
        &self,
        oid: [u8; 20],
        cx: &gpui_kit::App,
    ) -> Option<(usize, usize, usize)> {
        let tab = self.active_tab()?;
        let tab = tab.read(cx);
        let index = tab.commit_index_by_oid(oid)?;
        let total_commits = tab
            .history()
            .map(|history| history.commits.len())
            .unwrap_or(0);
        let wip_offset = ui::commit_row_offset_for_tab(tab);
        Some((index, total_commits + wip_offset, index + wip_offset))
    }

    /// Scrolls the graph sideways when the node of row `index` is outside the
    /// graph column.
    fn reveal_commit_lane(&mut self, index: usize, cx: &gpui_kit::App) -> bool {
        let Some((lane, lane_count)) = self.active_tab().and_then(|tab| {
            let tab = tab.read(cx);
            let layout = tab.graph_layout()?;
            Some((layout.rows.get(index)?.lane, layout.lane_count))
        }) else {
            return false;
        };
        ui::reveal_commit_lane(self, lane, lane_count)
    }

    /// Scrolls the row of `oid` to the vertical middle of the graph view,
    /// revealing its lane at the same time.
    ///
    /// Returns whether the commit is in the loaded history; the viewport is
    /// `0` before the graph has been laid out once, in which case there is
    /// nothing to center yet.
    fn center_commit_row(&mut self, oid: [u8; 20], cx: &mut Context<Self>) -> bool {
        let Some((index, total_rows, visual_index)) = self.commit_row_position(oid, cx) else {
            return false;
        };
        let viewport_height = f32::from(self.commit_graph_scroll.bounds().size.height);
        if viewport_height <= 0.0 {
            return false;
        }
        self.scroll_row_to_middle(visual_index, total_rows, viewport_height);
        self.reveal_commit_lane(index, cx);
        cx.notify();
        true
    }

    /// Puts a row in the vertical middle of the graph, clamped to the ends.
    fn scroll_row_to_middle(
        &mut self,
        visual_index: usize,
        total_rows: usize,
        viewport_height: f32,
    ) {
        let content_height = self.commit_graph_row_height * total_rows as f32;
        let max_offset = (content_height - viewport_height).max(0.0);
        let target = (visual_index as f32 * self.commit_graph_row_height
            - (viewport_height - self.commit_graph_row_height) * 0.5)
            .clamp(0.0, max_offset);
        self.commit_graph_offset_y = target;
        self.commit_graph_scroll
            .set_offset(point(px(0.0), px(-target)));
    }

    /// Finishes a sidebar jump whose commit was not in the history yet.
    fn apply_pending_reveal(&mut self, cx: &mut Context<Self>) {
        let Some((tab_id, oid)) = self.pending_reveal else {
            return;
        };
        let active_matches = self
            .active_tab()
            .is_some_and(|tab| tab.read(cx).id == tab_id);
        if !active_matches || self.reveal_commit_row(oid, cx) {
            self.pending_reveal = None;
        }
    }

    fn select_working_tree(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab() {
            tab.update(cx, |tab, cx| {
                tab.clear_commit_selection();
                cx.notify();
            });
            self.sync_file_tree(cx);
            self.load_active_diff(tab, cx);
        }
        cx.notify();
    }

    fn toggle_log_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_log_panel_open(!self.log_panel_open, window, cx);
    }

    fn active_tab_log_directories(&self, cx: &Context<Self>) -> Vec<PathBuf> {
        let Some(tab) = self.active_tab() else {
            return Vec::new();
        };
        let tab = tab.read(cx);
        let mut directories = Vec::new();
        let mut push_unique = |path: PathBuf| {
            if !directories.contains(&path) {
                directories.push(path);
            }
        };
        push_unique(tab.active_worktree.clone());
        push_unique(tab.path.clone());
        if let Some(snapshot) = &tab.snapshot {
            push_unique(snapshot.context.work_dir.clone());
            for worktree in &snapshot.worktrees {
                push_unique(worktree.path.clone());
            }
        }
        directories
    }

    pub(crate) fn commit_context_menu(
        &mut self,
        tab: &Entity<RepoTab>,
        commit: git_core::CommitInfo,
        menu: PopupMenu,
        cx: &mut Context<Self>,
    ) -> PopupMenu {
        let tab = tab.clone();
        let tab_state = tab.read(cx);
        let id = tab_state.id;
        let worktree = tab_state.active_worktree.clone();
        let generation = tab_state.generation;
        let remote = tab_state
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.remote_url.clone());
        let scope = (id, worktree.clone(), generation);
        let full_oid = git_core::oid_hex(&commit.oid);
        let branch = commit_branch_name(&commit).map(str::to_owned);
        let remote_url = remote.and_then(|remote| commit_url_from_remote(&remote, &commit.oid));
        let app = cx.weak_entity();
        // The items below are appended to the commit menu itself, so they must
        // not constrain its width or height, and they form one GitKraken-style
        // group instead of several.
        let mut menu = menu;

        let branch_item = match branch {
            Some(branch) => {
                let app = app.clone();
                let tab = tab.clone();
                let value = branch.clone();
                let scope = scope.clone();
                PopupMenuItem::new(t!("commit_menu.copy_branch").to_string())
                    .icon(AssetIconName::GitBranch)
                    .on_click(move |_, _, cx| {
                        let scope = scope.clone();
                        app.update(cx, |app, cx| {
                            app.copy_commit_text(
                                &tab,
                                scope,
                                value.clone(),
                                t!("commit_menu.branch_copied").to_string(),
                                cx,
                            )
                        })
                        .ok();
                    })
            }
            None => PopupMenuItem::new(t!("commit_menu.copy_branch_unavailable").to_string())
                .icon(AssetIconName::GitBranch)
                .disabled(true),
        };
        menu = menu.item(branch_item);

        for (label, value, icon, notice) in [
            (
                t!("commit_menu.copy_sha").to_string(),
                full_oid.clone(),
                AssetIconName::Copy,
                t!("commit_menu.sha_copied").to_string(),
            ),
            (
                t!("commit_menu.copy_short_sha").to_string(),
                commit.short_oid(),
                AssetIconName::Hash,
                t!("commit_menu.short_sha_copied").to_string(),
            ),
        ] {
            let app = app.clone();
            let tab = tab.clone();
            let scope = scope.clone();
            menu = menu.item(
                PopupMenuItem::new(label)
                    .icon(icon)
                    .on_click(move |_, _, cx| {
                        let scope = scope.clone();
                        app.update(cx, |app, cx| {
                            app.copy_commit_text(&tab, scope, value.clone(), notice.clone(), cx)
                        })
                        .ok();
                    }),
            );
        }

        let link_item = match remote_url {
            Some(url) => {
                let app = app.clone();
                let tab = tab.clone();
                let scope = scope.clone();
                PopupMenuItem::new(t!("commit_menu.copy_remote_link").to_string())
                    .icon(AssetIconName::Link)
                    .on_click(move |_, _, cx| {
                        let scope = scope.clone();
                        app.update(cx, |app, cx| {
                            app.copy_commit_text(
                                &tab,
                                scope,
                                url.clone(),
                                t!("commit_menu.link_copied").to_string(),
                                cx,
                            )
                        })
                        .ok();
                    })
            }
            None => PopupMenuItem::new(t!("commit_menu.copy_remote_link_unavailable").to_string())
                .icon(AssetIconName::Link)
                .disabled(true),
        };
        menu = menu.item(link_item);

        for (kind, label, icon, notice) in [
            (
                CommitPatchKind::FormatPatch,
                t!("commit_menu.create_patch_from_commit").to_string(),
                AssetIconName::FileDiff,
                t!("commit_menu.format_patch_copied").to_string(),
            ),
            (
                CommitPatchKind::ParentDiff,
                t!("commit_menu.create_patch").to_string(),
                AssetIconName::FileCode,
                t!("commit_menu.patch_copied").to_string(),
            ),
        ] {
            let app = app.clone();
            let tab = tab.clone();
            let scope = scope.clone();
            menu = menu.item(
                PopupMenuItem::new(label)
                    .icon(icon)
                    .on_click(move |_, _, cx| {
                        let scope = scope.clone();
                        app.update(cx, |app, cx| {
                            app.copy_commit_patch(&tab, commit.oid, kind, scope, notice.clone(), cx)
                        })
                        .ok();
                    }),
            );
        }

        let app = app.clone();
        let scope = scope.clone();
        menu.item(
            PopupMenuItem::new(t!("commit_menu.compare_worktree").to_string())
                .icon(AssetIconName::GitCompareArrows)
                .on_click(move |_, _, cx| {
                    let scope = scope.clone();
                    app.update(cx, |app, cx| {
                        app.compare_commit_with_worktree(&tab, commit.oid, scope, cx)
                    })
                    .ok();
                }),
        )
    }

    fn copy_commit_text(
        &mut self,
        tab: &Entity<RepoTab>,
        scope: (u64, PathBuf, u64),
        value: String,
        notice: String,
        cx: &mut Context<Self>,
    ) {
        let current = self
            .active_tab()
            .is_some_and(|active| active.read(cx).id == scope.0);
        tab.update(cx, |tab, cx| {
            if !current || tab.active_worktree != scope.1 || tab.generation != scope.2 {
                return;
            }
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(value));
            tab.error = None;
            tab.notice = Some(notice);
            cx.notify();
        });
    }

    fn copy_commit_patch(
        &mut self,
        tab: &Entity<RepoTab>,
        oid: [u8; 20],
        kind: CommitPatchKind,
        scope: (u64, PathBuf, u64),
        notice: String,
        cx: &mut Context<Self>,
    ) {
        let Some(context) = tab
            .read(cx)
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.context.clone())
        else {
            return;
        };
        let cli = self.cli.clone();
        let tab = tab.clone();
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { load_commit_patch(&context, &cli, oid, kind) })
                .await;
            app.update(cx, |app, cx| {
                let current = app
                    .active_tab()
                    .is_some_and(|active| active.read(cx).id == scope.0);
                tab.update(cx, |tab, cx| {
                    if !current || tab.active_worktree != scope.1 || tab.generation != scope.2 {
                        return;
                    }
                    match result {
                        Ok(patch) => {
                            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(patch));
                            tab.error = None;
                            tab.notice = Some(notice);
                        }
                        Err(error) => {
                            tab.notice = None;
                            tab.error = Some(error.to_string());
                        }
                    }
                    cx.notify();
                });
            })
            .ok();
        })
        .detach();
    }

    fn compare_commit_with_worktree(
        &mut self,
        tab: &Entity<RepoTab>,
        oid: [u8; 20],
        scope: (u64, PathBuf, u64),
        cx: &mut Context<Self>,
    ) {
        let current = self
            .active_tab()
            .is_some_and(|active| active.read(cx).id == scope.0);
        tab.update(cx, |tab, cx| {
            if !current || tab.active_worktree != scope.1 || tab.generation != scope.2 {
                return;
            }
            tab.select_commit_single(oid);
            tab.compare_commit_with_worktree(oid);
            tab.error = None;
            tab.notice = None;
            cx.notify();
        });
        let target = Comparison::Worktree { oid };
        self.sync_commit_file_tree(cx);
        self.load_comparison_files(tab.clone(), target, cx);
        self.load_comparison_diff(tab.clone(), cx);
        cx.notify();
    }

    fn toggle_commit_selection(&mut self, oid: [u8; 20], cx: &mut Context<Self>) {
        self.select_commit_for_comparison(oid, cx);
    }

    fn select_commit_for_comparison(&mut self, oid: [u8; 20], cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let pair = tab.update(cx, |tab, cx| {
            let pair = tab.toggle_commit_selection(oid);
            cx.notify();
            pair
        });
        self.sync_commit_file_tree(cx);
        if let Some(pair) = pair {
            self.load_comparison_files(tab.clone(), pair.into(), cx);
            self.load_comparison_diff(tab, cx);
        } else if let Some(oid) = tab.read(cx).selected_commit() {
            self.load_commit_files(tab, oid, cx);
        }
        cx.notify();
    }

    fn swap_comparison(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let pair = tab.update(cx, |tab, cx| {
            tab.swap_comparison();
            cx.notify();
            tab.comparison_pair()
        });
        self.sync_commit_file_tree(cx);
        if let Some(target) = pair.map(Comparison::from) {
            self.load_comparison_files(tab.clone(), target, cx);
            self.load_comparison_diff(tab, cx);
        }
        cx.notify();
    }

    fn select_comparison_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        tab.update(cx, |tab, cx| {
            tab.select_comparison_path(path);
            tab.error = None;
            cx.notify();
        });
        self.sync_commit_file_tree(cx);
        self.load_comparison_diff(tab, cx);
        cx.notify();
    }

    fn load_comparison_files(
        &mut self,
        tab: Entity<RepoTab>,
        target: Comparison,
        cx: &mut Context<Self>,
    ) {
        let current = tab.read(cx);
        let request_key = current
            .snapshot
            .as_ref()
            .map(|snapshot| (current.id, snapshot.context.work_dir.clone(), target));
        if request_key
            .as_ref()
            .is_some_and(|key| self.comparison_file_requests.contains(key))
        {
            return;
        }
        let Some((id, context, generation, worktree)) = tab.update(cx, |tab, _| {
            let context = tab.snapshot.as_ref()?.context.clone();
            if !tab.begin_comparison_files_load(target) {
                return None;
            }
            Some((tab.id, context, tab.generation, tab.active_worktree.clone()))
        }) else {
            return;
        };
        let request_key = (id, worktree.clone(), target);
        self.comparison_file_requests.insert(request_key.clone());
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    match target {
                        Comparison::Commits(pair) => load_commit_pair_files(&context, &cli, pair),
                        Comparison::Worktree { oid } => {
                            git_core::commit_worktree_files(&context, &cli, oid)
                        }
                    }
                })
                .await;
            app.update(cx, |app, cx| {
                app.comparison_file_requests.remove(&request_key);
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                if matches!(target, Comparison::Worktree { .. }) && result.is_ok() {
                    retain_cached(&mut app.comparison_diff_states, |key| {
                        key.0 != id || key.1 != worktree || key.3 != target
                    });
                    retain_cached(&mut app.comparison_diffs, |key| {
                        key.0 != id || key.1 != worktree || key.3 != target
                    });
                }
                app.finish_comparison_files_load(current, worktree, target, generation, result, cx);
            });
        })
        .detach();
    }

    fn finish_comparison_files_load(
        &mut self,
        current: Entity<RepoTab>,
        worktree: PathBuf,
        target: Comparison,
        generation: u64,
        result: Result<Vec<git_core::FileChange>, git_core::HistoryError>,
        cx: &mut Context<Self>,
    ) {
        let accepted = current.update(cx, |tab, cx| {
            tab.finish_comparison_files_load(&worktree, target);
            let accepted = tab.generation == generation && tab.active_worktree == worktree;
            if accepted {
                match result {
                    Ok(files) => tab.apply_comparison_files(target, files),
                    Err(error) => tab.error = Some(error.to_string()),
                }
                cx.notify();
            }
            accepted
        });
        self.sync_commit_file_tree(cx);
        if current.read(cx).comparison_target() == Some(target) {
            if !accepted {
                self.load_comparison_files(current.clone(), target, cx);
            }
            self.load_comparison_diff(current, cx);
        }
    }

    fn load_comparison_diff(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        let Some((id, context, target, path, changes, generation, worktree)) =
            tab.update(cx, |tab, _| {
                tab.select_comparison_preview_path();
                let context = tab.snapshot.as_ref()?.context.clone();
                let target = tab.comparison_target()?;
                let path = tab.comparison_selected_path()?.to_path_buf();
                let changes = tab.comparison_changes(target, &path);
                if changes.is_empty() {
                    return None;
                }
                Some((
                    tab.id,
                    context,
                    target,
                    path,
                    changes,
                    tab.generation,
                    tab.active_worktree.clone(),
                ))
            })
        else {
            return;
        };
        self.sync_commit_file_tree(cx);
        let diff_key = (id, worktree.clone(), path.clone(), target);
        if let (Some(state), Some(diff)) = (
            self.comparison_diff_states.get_mut(&diff_key),
            self.comparison_diffs.get_mut(&diff_key),
        ) && !state.read(cx).files().is_empty()
        {
            let state = state.clone();
            tab.update(cx, |tab, cx| {
                tab.apply_comparison_diff(target, diff.clone());
                cx.notify();
            });
            let mode = self.diff_mode;
            if state.read(cx).mode() != mode {
                state.update(cx, |state, cx| state.set_mode(mode, cx));
                cx.notify();
            }
            return;
        }
        let Some(diff_generation) =
            tab.update(cx, |tab, _| tab.begin_comparison_diff_load(target, &path))
        else {
            return;
        };
        let started = Instant::now();
        let diff_kind = format!("comparison path={}", path.display());
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn({
                    let changes = changes.clone();
                    let path = path.clone();
                    async move { load_comparison_changes_diff(&context, target, &path, &changes) }
                })
                .await;
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let accepted = current.read(cx).generation == generation
                    && current.read(cx).active_worktree == worktree
                    && current.read(cx).accepts_comparison_diff_result(
                        target,
                        &path,
                        diff_generation,
                    );
                current.update(cx, |tab, _| {
                    tab.finish_comparison_diff_load(target, &path, diff_generation);
                });
                if !accepted {
                    return;
                }
                current.update(cx, |tab, cx| {
                    match result {
                        Ok((diff, files)) => {
                            app_log::timed(
                                "diff",
                                "load-comparison-diff",
                                format!("{diff_kind} (files={})", files.len()),
                                started,
                            );
                            let diff = Arc::new(diff);
                            let mode = app.diff_mode;
                            let state = if let Some(state) =
                                app.comparison_diff_states.get_mut(&diff_key)
                            {
                                state.clone()
                            } else {
                                let state =
                                    cx.new(|cx| DiffState::new(Vec::new(), cx).with_mode(mode));
                                app.comparison_diff_states
                                    .put(diff_key.clone(), state.clone());
                                state
                            };
                            state.update(cx, |state, cx| {
                                state.set_files(files, cx);
                                if state.mode() != mode {
                                    state.set_mode(mode, cx);
                                }
                            });
                            app.comparison_diffs.put(diff_key, diff.clone());
                            tab.apply_comparison_diff(target, diff);
                        }
                        Err(error) => {
                            tab.error = Some(error);
                            tab.clear_comparison_diff();
                        }
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn select_commit_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        tab.update(cx, |tab, cx| {
            tab.select_commit_path(path);
            tab.error = None;
            cx.notify();
        });
        self.load_commit_diff(tab, cx);
        cx.notify();
    }

    fn load_commit_diff(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        let Some((id, context, target, changes, oid, generation, worktree, diff_generation)) = tab
            .update(cx, |tab, _| {
                let commit_oid = tab.diff_commit()?;
                let target = match tab.active_diff_target()? {
                    ActiveDiff::Commit { oid, path } => ActiveDiff::Commit { oid, path },
                    _ => return None,
                };
                let ActiveDiff::Commit { oid: _, path } = &target else {
                    return None;
                };
                let context = tab.snapshot.as_ref()?.context.clone();
                let changes = tab.commit_changes(commit_oid, path);
                if changes.is_empty() {
                    return None;
                }
                let diff_generation = tab.begin_diff_load(target.clone())?;
                Some((
                    tab.id,
                    context,
                    target,
                    changes,
                    commit_oid,
                    tab.generation,
                    tab.active_worktree.clone(),
                    diff_generation,
                ))
            })
        else {
            return;
        };
        let started = Instant::now();
        let diff_kind = format!(
            "commit:{} path={}",
            git_core::oid_hex(&oid),
            target.path().display()
        );
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn({
                    let changes = changes.clone();
                    let target = target.clone();
                    async move { load_commit_changes_diff(&context, &oid, &target, &changes) }
                })
                .await;
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                app.finish_diff_load_timed(
                    current,
                    target,
                    generation,
                    worktree,
                    diff_generation,
                    result,
                    Some((diff_kind, started)),
                    cx,
                );
            });
        })
        .detach();
    }

    fn load_commit_files(&mut self, tab: Entity<RepoTab>, oid: [u8; 20], cx: &mut Context<Self>) {
        let Some((id, context, generation, worktree)) = tab.update(cx, |tab, _| {
            let context = tab.snapshot.as_ref()?.context.clone();
            if !tab.begin_commit_files_load(oid) {
                return None;
            }
            Some((tab.id, context, tab.generation, tab.active_worktree.clone()))
        }) else {
            return;
        };
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { load_commit_files(&context, &cli, oid) })
                .await;
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                current.update(cx, |tab, cx| {
                    if tab.generation == generation && tab.active_worktree == worktree {
                        match result {
                            Ok(files) => tab.apply_commit_files(oid, files),
                            Err(error) => {
                                tab.finish_commit_files_load(oid);
                                tab.error = Some(error.to_string());
                            }
                        }
                        cx.notify();
                    }
                });
                app.sync_commit_file_tree(cx);
            });
        })
        .detach();
    }

    fn update_visibility(
        &mut self,
        tab: &Entity<RepoTab>,
        cx: &mut Context<Self>,
        mutate: impl FnOnce(&mut RepoTab) -> bool,
    ) {
        let (changed, summary) = tab.update(cx, |tab, cx| {
            if !mutate(tab) {
                return (false, String::new());
            }
            tab.error = None;
            let vis = tab.history_visibility();
            let summary = if vis.is_empty() {
                "clear".to_string()
            } else {
                format!("solo={}, hide={}", vis.solo.len(), vis.hidden.len())
            };
            cx.notify();
            (true, summary)
        });
        if changed {
            app_log::info("history", "visibility", summary);
            self.load_history(tab.clone(), cx);
        }
    }

    /// Toggles narrowing the graph to a branch or remote host.
    pub(crate) fn toggle_solo(
        &mut self,
        tab: &Entity<RepoTab>,
        target: VisibilityTarget,
        cx: &mut Context<Self>,
    ) {
        self.update_visibility(tab, cx, move |tab| tab.toggle_solo(target));
    }

    /// Adds multiple solo targets together (for example, a branch and its linked remote).
    pub(crate) fn add_solo_targets(
        &mut self,
        tab: &Entity<RepoTab>,
        targets: Vec<VisibilityTarget>,
        cx: &mut Context<Self>,
    ) {
        self.update_visibility(tab, cx, move |tab| tab.add_solo_targets(targets));
    }

    /// Toggles excluding a branch or remote host from the graph.
    pub(crate) fn toggle_hide(
        &mut self,
        tab: &Entity<RepoTab>,
        target: VisibilityTarget,
        cx: &mut Context<Self>,
    ) {
        self.update_visibility(tab, cx, move |tab| tab.toggle_hide(target));
    }

    /// Restores the whole repository graph without Solo or Hide filters.
    pub(crate) fn clear_history_visibility(
        &mut self,
        tab: &Entity<RepoTab>,
        cx: &mut Context<Self>,
    ) {
        self.update_visibility(tab, cx, RepoTab::clear_history_visibility);
    }

    /// Leaves a rewrite that stopped on a conflict, putting the branch back.
    pub(crate) fn abort_rebase(&mut self, tab: &Entity<RepoTab>, cx: &mut Context<Self>) {
        self.run_toolbar_git_operation(
            tab.clone(),
            t!("commit_menu.aborting_rebase").to_string(),
            vec!["rebase".into(), "--abort".into()],
            Some(t!("commit_menu.rebase_aborted").to_string()),
            cx,
        );
    }

    /// Starts loading the commit history of a tab.
    ///
    /// Returns whether a load was started. `false` means the tab already has
    /// its history, in which case the caller can start the working-tree scan
    /// immediately instead of waiting for [`Self::after_history_first_page`].
    fn load_history(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) -> bool {
        let Some((
            id,
            context,
            head,
            generation,
            worktree,
            history_generation,
            visibility,
            has_changes,
            has_existing_history,
            pinned_colors,
        )) = tab.update(cx, |tab, _| {
            let snapshot = tab.snapshot.as_ref()?;
            let context = snapshot.context.clone();
            let head = snapshot.head;
            let has_existing_history = tab.history().is_some();
            let history_generation = tab.begin_history_load()?;
            let visibility = tab.history_visibility().clone();
            let base_colors = tab.base_commit_colors();
            let pinned_colors =
                (!visibility.is_empty() && !base_colors.is_empty()).then_some(base_colors);
            Some((
                tab.id,
                context,
                head,
                tab.generation,
                tab.active_worktree.clone(),
                history_generation,
                visibility,
                !tab.changes().is_empty(),
                has_existing_history,
                pinned_colors,
            ))
        })
        else {
            return false;
        };
        let cli = self.cli.clone();
        let app = cx.entity();
        let page_pinned_colors = pinned_colors.clone();
        let history_path = context.work_dir.clone();
        let filter_desc = if visibility.is_empty() {
            "all".to_string()
        } else {
            format!(
                "solo={}, hide={}",
                visibility.solo.len(),
                visibility.hidden.len()
            )
        };
        cx.spawn(async move |_, cx| {
            // Skip the truncated 200-commit first page when previous history is
            // already visible on screen, avoiding a shrink-then-expand flash.
            if !has_existing_history {
                let page_started = Instant::now();
                // First paint: a small page using git's default order. `--topo-order`
                // must walk the entire graph before emitting even one commit, which
                // dominates open time on large repositories.
                let page = cx
                    .background_executor()
                    .spawn({
                        let context = context.clone();
                        let cli = cli.clone();
                        let visibility = visibility.clone();
                        async move {
                            // The snapshot already knows `HEAD`; asking git for it
                            // again costs a whole subprocess on the first paint.
                            let history = match head {
                                Some(head) => load_history_page_at_head(
                                    &context,
                                    &cli,
                                    head,
                                    HISTORY_FIRST_PAGE_SIZE,
                                    &visibility,
                                )?,
                                None => load_history_page_with_visibility(
                                    &context,
                                    &cli,
                                    HISTORY_FIRST_PAGE_SIZE,
                                    &visibility,
                                )?,
                            };
                            let layout_started = Instant::now();
                            let layout = layout_history_graph_with_colors(
                                &history,
                                history.is_complete(),
                                has_changes,
                                page_pinned_colors.as_deref(),
                            );
                            let layout_ms = layout_started.elapsed().as_millis();
                            let authors = Arc::new(state::repo_tab::compute_commit_authors(&history));
                            Ok::<_, git_core::HistoryError>((history, layout, authors, layout_ms))
                        }
                    })
                    .await;
                // A short page (where git did not hit the page limit) means `git log -n`
                // ran out of commits: the page is already the complete history, so the
                // second full walk would only repeat the same work.
                let page_is_complete = matches!(
                    &page,
                    Ok((history, _, _, _)) if history.is_complete()
                );
                let applied = app.update(cx, |app, cx| {
                    // The graph's first page has arrived (or failed) and `git log`
                    // is no longer reading the disk, so the working-tree scan can
                    // start without slowing it down. The sidebar's change list
                    // fills in behind the graph that is already on screen.
                    app.after_history_first_page(id, cx);
                    let Some(current) = app.repository_tab(id, cx) else {
                        return false;
                    };
                    let applied = current.update(cx, |tab, cx| {
                        if tab.generation != generation
                            || tab.active_worktree != worktree
                            || !tab.accepts_history_result(history_generation)
                        {
                            return false;
                        }
                        match page {
                            Ok((history, layout, authors, layout_ms)) if page_is_complete => {
                                app_log::timed(
                                    "history",
                                    "history-first-page",
                                    format!(
                                        "{} (complete=true, commits={}, lanes={}, layout={}ms, filter={})",
                                        history_path.display(),
                                        history.commits.len(),
                                        layout.lane_count,
                                        layout_ms,
                                        filter_desc
                                    ),
                                    page_started,
                                );
                                tab.apply_history_with_authors(history, layout, authors);
                                if tab.changes().is_empty() == has_changes {
                                    tab.sync_graph_layout_wip_reservation();
                                }
                            }
                            Ok((history, layout, authors, layout_ms)) => {
                                app_log::timed(
                                    "history",
                                    "history-first-page",
                                    format!(
                                        "{} (complete=false, commits={}, lanes={}, layout={}ms, filter={})",
                                        history_path.display(),
                                        history.commits.len(),
                                        layout.lane_count,
                                        layout_ms,
                                        filter_desc
                                    ),
                                    page_started,
                                );
                                tab.apply_history_page_with_authors(history, layout, authors);
                                if tab.changes().is_empty() == has_changes {
                                    tab.sync_graph_layout_wip_reservation();
                                }
                            }
                            Err(error) => {
                                app_log::timed_level(
                                    app_log::AppLogLevel::Error,
                                    "history",
                                    "history-first-page",
                                    format!("{}: {error}", history_path.display()),
                                    page_started,
                                );
                                tab.finish_history_load();
                                tab.error = Some(error.to_string());
                            }
                        }
                        cx.notify();
                        true
                    });
                    if applied {
                        app.after_history_applied(current, cx);
                    }
                    applied
                });
                if !applied || page_is_complete {
                    return;
                }
            }

            let full_started = Instant::now();
            // Then load the complete history in the background. The session
            // stays open until this result arrives, so stale results from a
            // switched tab are still rejected. Both loads share the same
            // ordering, so the full history keeps the visible page as its
            // prefix and the graph does not re-lay out underneath the user.
            let result = cx
                .background_executor()
                .spawn(async move {
                    let history = load_history_with_visibility(&context, &cli, &visibility)?;
                    let layout_started = Instant::now();
                    let layout = layout_history_graph_with_colors(
                        &history,
                        true,
                        has_changes,
                        pinned_colors.as_deref(),
                    );
                    let layout_ms = layout_started.elapsed().as_millis();
                    let authors = Arc::new(state::repo_tab::compute_commit_authors(&history));
                    Ok::<_, git_core::HistoryError>((history, layout, authors, layout_ms))
                })
                .await;
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let applied = current.update(cx, |tab, cx| {
                    if tab.generation != generation
                        || tab.active_worktree != worktree
                        || !tab.accepts_history_result(history_generation)
                    {
                        return false;
                    }
                    match result {
                        Ok((history, layout, authors, layout_ms)) => {
                            app_log::timed(
                                "history",
                                "history-full",
                                format!(
                                    "{} (commits={}, lanes={}, layout={}ms, filter={})",
                                    history_path.display(),
                                    history.commits.len(),
                                    layout.lane_count,
                                    layout_ms,
                                    filter_desc
                                ),
                                full_started,
                            );
                            tab.apply_history_with_authors(history, layout, authors);
                            if tab.changes().is_empty() == has_changes {
                                tab.sync_graph_layout_wip_reservation();
                            }
                        }
                        Err(error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "history",
                                "history-full",
                                format!("{}: {error}", history_path.display()),
                                full_started,
                            );
                            tab.finish_history_load();
                            tab.error = Some(error.to_string());
                        }
                    }
                    cx.notify();
                    true
                });
                if applied {
                    app.after_history_applied(current, cx);
                }
            });
        })
        .detach();
        true
    }

    /// Reload whatever the detail pane shows once a history result has been
    /// applied, so the diff or file list matches the refreshed commits.
    fn after_history_applied(&mut self, current: Entity<RepoTab>, cx: &mut Context<Self>) {
        // A commit picked in the sidebar may only have become addressable now
        // that the page (or the full history) holding it has arrived.
        self.apply_pending_reveal(cx);
        let (center_view, comparison_target, selected_commit) = {
            let tab = current.read(cx);
            (
                tab.center_view(),
                tab.comparison_target(),
                tab.selected_commit(),
            )
        };
        if center_view == CenterView::Diff {
            self.load_active_diff(current, cx);
        } else if let Some(target) = comparison_target {
            self.load_comparison_files(current.clone(), target, cx);
            self.sync_commit_file_tree(cx);
            self.load_comparison_diff(current, cx);
        } else if let Some(oid) = selected_commit {
            self.load_commit_files(current, oid, cx);
        }
        cx.notify();
    }

    fn suppress_watcher_after_internal_op(&mut self) {
        self.watch_suppress_until = Some(Instant::now() + Duration::from_millis(750));
    }

    fn watch_active(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_tab().and_then(|tab| {
            tab.read(cx)
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.context.work_dir.clone())
        }) else {
            self.watch_generation += 1;
            self._watcher = None;
            self.watch_receiver = None;
            self.watched_worktree = None;
            return;
        };
        if self.watched_worktree.as_ref() == Some(&path) && self._watcher.is_some() {
            return;
        }
        self.watch_generation += 1;
        let generation = self.watch_generation;
        self._watcher = None;
        self.watch_receiver = None;
        self.watched_worktree = Some(path.clone());
        let (watcher, receiver) = spawn_watcher(vec![path]);
        self._watcher = Some(watcher);
        self.watch_receiver = Some(receiver);
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let (running, changed, retry_watcher) = app.update(cx, |app_cx, cx| {
                    if app_cx.watch_generation != generation {
                        return (false, false, false);
                    }
                    let mut changed_event = false;
                    let mut failed_error = None;
                    if let Some(receiver) = app_cx.watch_receiver.as_ref() {
                        while let Ok(event) = receiver.try_recv() {
                            match event {
                                WatchEvent::Changed => changed_event = true,
                                WatchEvent::Failed(error) => {
                                    failed_error = Some(error);
                                    break;
                                }
                            }
                        }
                    }
                    if let Some(error) = failed_error {
                        let message = t!("commit.file_watcher", error = error).to_string();
                        if let Some(tab) = app_cx.active_tab() {
                            tab.update(cx, |tab, _| tab.notice = Some(message));
                        }
                        app_cx._watcher = None;
                        app_cx.watch_receiver = None;
                        app_cx.watched_worktree = None;
                        (true, false, true)
                    } else if changed_event {
                        let suppressed = app_cx
                            .watch_suppress_until
                            .is_some_and(|until| Instant::now() < until);
                        if !suppressed {
                            app_cx.watch_suppress_until = None;
                        }
                        (true, !suppressed, false)
                    } else {
                        (true, false, false)
                    }
                });
                if !running {
                    break;
                }
                if changed {
                    let keep_watching = app.update(cx, |app, cx| {
                        if let Some(tab) = app.active_tab() {
                            let path = tab.read(cx).active_worktree.display().to_string();
                            app_log::info("watcher", "repo-changed", path);
                            app.refresh_tab(tab, cx);
                            true
                        } else {
                            false
                        }
                    });
                    if !keep_watching {
                        break;
                    }
                }
                if retry_watcher {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    app.update(cx, |app, cx| {
                        if app.watch_generation == generation {
                            app.watch_active(cx);
                        }
                    });
                }
            }
        })
        .detach();
    }

    fn sync_file_tree(&mut self, cx: &mut Context<Self>) {
        let Some((id, generation, worktree, changes, selected)) = self.active_tab().map(|tab| {
            let tab = tab.read(cx);
            let selected = tab.selected_path().map(|path| {
                let is_folder = !tab.changes().iter().any(|change| change.path == path);
                if is_folder {
                    ui::selected_item_id_for_section(path, tab.selected_change_is_staged(), true)
                } else {
                    ui::selected_file_id_for_section(path, tab.selected_change_is_staged())
                }
            });
            (
                tab.id,
                tab.generation,
                tab.active_worktree.clone(),
                tab.changes(),
                selected,
            )
        }) else {
            self.file_tree_revision = None;
            self.file_tree.update(cx, |tree, cx| {
                tree.set_items(Vec::<gpui_kit::component::tree::TreeItem>::new(), cx);
            });
            return;
        };
        let revision = (
            id,
            generation,
            worktree,
            self.tree_expansion_generation,
            self.file_tree_view,
        );
        let changed = self.file_tree_revision.as_ref() != Some(&revision);
        let items = changed.then(|| {
            ui::build_change_items(changes, &self.expanded_tree_items, self.file_tree_view)
        });
        self.file_tree.update(cx, |tree, cx| {
            if let Some(items) = items {
                tree.set_items(items, cx);
            }
            if let Some(id) = selected {
                tree.reveal_item(&id, ScrollStrategy::Nearest, cx);
                let index = tree.index_of(&id);
                tree.set_selected_index(index, cx);
            } else {
                tree.set_selected_index(None, cx);
            }
        });
        self.file_tree_revision = Some(revision);
    }

    fn set_file_tree_view(&mut self, view: ui::FileTreeView, cx: &mut Context<Self>) {
        if self.file_tree_view == view {
            return;
        }

        self.file_tree_view = view;
        self.sync_file_tree(cx);
        cx.notify();
    }

    fn set_all_file_items_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        let ids = self
            .active_tab()
            .map(|tab| ui::change_expansion_ids(tab.read(cx).changes()))
            .unwrap_or_default();
        for id in ids {
            if expanded {
                self.expanded_tree_items.insert(id);
            } else {
                self.expanded_tree_items.remove(&id);
            }
        }
        self.tree_expansion_generation += 1;
        self.sync_file_tree(cx);
        cx.notify();
    }

    fn set_commit_file_tree_view(&mut self, view: ui::FileTreeView, cx: &mut Context<Self>) {
        if self.commit_file_tree_view == view {
            return;
        }

        self.commit_file_tree_view = view;
        self.sync_commit_file_tree(cx);
        cx.notify();
    }

    fn set_all_commit_file_items_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        let ids = self
            .active_tab()
            .map(|tab| {
                let tab = tab.read(cx);
                let files = match tab.comparison_target() {
                    Some(target) => tab.comparison_files(target).unwrap_or_default(),
                    None => tab
                        .selected_commit()
                        .and_then(|oid| tab.commit_files(oid))
                        .unwrap_or_default(),
                };
                ui::commit_expansion_ids(files)
            })
            .unwrap_or_default();
        for id in ids {
            if expanded {
                self.expanded_tree_items.insert(id);
            } else {
                self.expanded_tree_items.remove(&id);
            }
        }
        self.tree_expansion_generation += 1;
        self.sync_commit_file_tree(cx);
        cx.notify();
    }

    fn sync_commit_file_tree(&mut self, cx: &mut Context<Self>) {
        let Some((id, generation, oid, target, files_len, selected)) =
            self.active_tab().map(|tab| {
                let tab = tab.read(cx);
                let target = tab.comparison_target();
                let oid = target.is_none().then(|| tab.selected_commit()).flatten();
                let files = match target {
                    Some(target) => tab.comparison_files(target).unwrap_or_default(),
                    None => oid
                        .and_then(|oid| tab.commit_files(oid))
                        .unwrap_or_default(),
                };
                let files_len = files.len();
                let selected = if target.is_some() {
                    tab.comparison_selected_path()
                } else {
                    tab.selected_commit_path()
                }
                .map(|path| {
                    let is_folder = !files.iter().any(|file| file.path == path);
                    ui::selected_tree_item_id(path, is_folder)
                });
                (tab.id, tab.generation, oid, target, files_len, selected)
            })
        else {
            self.commit_file_tree_revision = None;
            self.commit_file_tree.update(cx, |tree, cx| {
                tree.set_items(Vec::<gpui_kit::component::tree::TreeItem>::new(), cx);
            });
            self.comparison_file_tree.update(cx, |tree, cx| {
                tree.set_items(Vec::<gpui_kit::component::tree::TreeItem>::new(), cx);
            });
            return;
        };
        let revision = (
            id,
            generation,
            oid,
            target,
            files_len,
            self.tree_expansion_generation,
            self.commit_file_tree_view,
        );
        let changed = self.commit_file_tree_revision.as_ref() != Some(&revision);
        let items = changed.then(|| {
            self.active_tab().map_or_else(Vec::new, |tab| {
                let tab = tab.read(cx);
                let files = match target {
                    Some(target) => tab.comparison_files(target).unwrap_or_default(),
                    None => oid
                        .and_then(|oid| tab.commit_files(oid))
                        .unwrap_or_default(),
                };
                ui::build_commit_items(files, &self.expanded_tree_items, self.commit_file_tree_view)
            })
        });
        if target.is_some() {
            self.comparison_file_tree.update(cx, |tree, cx| {
                if let Some(items) = items {
                    tree.set_items(items, cx);
                }
                if let Some(id) = selected {
                    tree.reveal_item(&id, ScrollStrategy::Nearest, cx);
                    let index = tree.index_of(&id);
                    tree.set_selected_index(index, cx);
                } else {
                    tree.set_selected_index(None, cx);
                }
            });
        } else {
            self.commit_file_tree.update(cx, |tree, cx| {
                if let Some(items) = items {
                    tree.set_items(items, cx);
                }
                if let Some(id) = selected {
                    tree.reveal_item(&id, ScrollStrategy::Nearest, cx);
                    let index = tree.index_of(&id);
                    tree.set_selected_index(index, cx);
                } else {
                    tree.set_selected_index(None, cx);
                }
            });
        }
        self.commit_file_tree_revision = Some(revision);
    }

    fn select_path(&mut self, path: PathBuf, staged: bool, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab() {
            tab.update(cx, |tab, cx| {
                if staged {
                    tab.select_staged(path);
                } else {
                    tab.select(path);
                }
                tab.error = None;
                cx.notify();
            });
            self.sync_file_tree(cx);
            self.load_diff(tab, cx);
        }
        cx.notify();
    }

    fn toggle_viewed(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab() {
            tab.update(cx, |tab, cx| {
                tab.toggle_viewed();
                cx.notify();
            });
        }
    }

    fn stage_selected(&mut self, cx: &mut Context<Self>) {
        let Some((path, unstage)) = self.active_tab().and_then(|tab| {
            let tab = tab.read(cx);
            tab.selected_change()
                .map(|change| (change.path.clone(), tab.selected_change_is_staged()))
        }) else {
            return;
        };
        self.stage_path(path, unstage, cx);
    }

    fn stage_path(&mut self, path: PathBuf, unstage: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some()
                || !tab.changes().iter().any(|change| {
                    change.path == path
                        && ((!unstage && change.unstaged.is_some())
                            || (unstage && change.staged.is_some()))
                })
            {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(if unstage {
                t!("commit.unstaging").to_string()
            } else {
                t!("commit.staging").to_string()
            });
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let started = Instant::now();
        let action_path = path.clone();
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if unstage {
                        unstage_file(&cli, &context, &path)
                    } else {
                        stage_file(&cli, &context, &path)
                    }
                })
                .await;
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let succeeded = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return false;
                    }
                    let op = if unstage {
                        "unstage-file"
                    } else {
                        "stage-file"
                    };
                    match result {
                        Ok(()) => {
                            app_log::timed("git", op, action_path.display().to_string(), started);
                            tab.finish_operation(operation_generation)
                        }
                        Err(error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                op,
                                format!("{}: {error}", action_path.display()),
                                started,
                            );
                            if !tab.finish_operation(operation_generation) {
                                return false;
                            }
                            tab.error = Some(error.to_string());
                            cx.notify();
                            false
                        }
                    }
                });
                if succeeded {
                    app.suppress_watcher_after_internal_op();
                    app.refresh_tab(current, cx);
                }
            });
        })
        .detach();
    }

    fn stage_all(&mut self, cx: &mut Context<Self>) {
        self.set_all_staged(true, cx);
    }

    fn unstage_all(&mut self, cx: &mut Context<Self>) {
        self.set_all_staged(false, cx);
    }

    fn set_all_staged(&mut self, staged: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some()
                || !tab.changes().iter().any(|change| {
                    if staged {
                        change.staged.is_none() && change.unstaged.is_some()
                    } else {
                        change.staged.is_some()
                    }
                })
            {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(if staged {
                t!("commit.staging").to_string()
            } else {
                t!("commit.unstaging").to_string()
            });
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let started = Instant::now();
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if staged {
                        stage_all_changes(&cli, &context)
                    } else {
                        unstage_all_changes(&cli, &context)
                    }
                })
                .await;
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let succeeded = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return false;
                    }
                    let op = if staged { "stage-all" } else { "unstage-all" };
                    match result {
                        Ok(()) => {
                            app_log::timed("git", op, worktree.display().to_string(), started);
                            tab.finish_operation(operation_generation)
                        }
                        Err(error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                op,
                                format!("{}: {error}", worktree.display()),
                                started,
                            );
                            if !tab.finish_operation(operation_generation) {
                                return false;
                            }
                            tab.error = Some(error.to_string());
                            cx.notify();
                            false
                        }
                    }
                });
                if succeeded {
                    app.suppress_watcher_after_internal_op();
                    app.refresh_tab(current, cx);
                }
            });
        })
        .detach();
    }

    fn set_amend(&mut self, id: u64, amend: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.repository_tab(id, cx) else {
            return;
        };
        let Some((context, worktree, generation)) = tab.update(cx, |tab, cx| {
            let should_load = tab.set_amend(amend);
            if !amend {
                return None;
            }
            if !tab.can_amend() {
                tab.error = Some(t!("commit.amend_no_head").to_string());
                cx.notify();
                return None;
            }
            if !should_load {
                tab.notice = Some(t!("commit.amend_draft_kept").to_string());
                cx.notify();
                return None;
            }
            let generation = tab.begin_amend_message_load()?;
            let context = tab.snapshot.as_ref()?.context.clone();
            tab.busy = Some(t!("commit.loading_head_message").to_string());
            tab.error = None;
            tab.notice = None;
            cx.notify();
            Some((context, tab.active_worktree.clone(), generation))
        }) else {
            return;
        };
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { head_commit_message(&cli, &context) })
                .await;
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree || !tab.accepts_operation(generation) {
                        return;
                    }
                    match result {
                        Ok(Some(message)) => {
                            tab.apply_amend_message(generation, message);
                        }
                        Ok(None) => {
                            tab.error = Some(t!("commit.amend_no_head").to_string());
                        }
                        Err(error) => tab.error = Some(error.to_string()),
                    }
                    tab.finish_operation(generation);
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn commit_active(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((id, context, message, no_verify, amend, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() || !tab.can_commit() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.commit_message().to_string(),
                tab.no_verify(),
                tab.amend(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(if amend {
                t!("commit.amending").to_string()
            } else {
                t!("commit.committing").to_string()
            });
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let started = Instant::now();
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { commit(&cli, &context, &message, no_verify, amend) })
                .await;
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let succeeded = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return false;
                    }
                    let op = if amend { "amend-commit" } else { "commit" };
                    match result {
                        Ok(()) => {
                            app_log::timed("git", op, worktree.display().to_string(), started);
                            if !tab.finish_operation(operation_generation) {
                                return false;
                            }
                            tab.clear_commit_draft();
                            tab.notice = Some(if amend {
                                t!("commit.amended").to_string()
                            } else {
                                t!("commit.created").to_string()
                            });
                            cx.notify();
                            true
                        }
                        Err(error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                op,
                                format!("{}: {error}", worktree.display()),
                                started,
                            );
                            if !tab.finish_operation(operation_generation) {
                                return false;
                            }
                            tab.error = Some(error.to_string());
                            cx.notify();
                            false
                        }
                    }
                });
                if succeeded {
                    app.suppress_watcher_after_internal_op();
                    app.refresh_tab(current, cx);
                }
            });
        })
        .detach();
    }

    fn open_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.entity();
        let paths = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t!("common.open_repository").to_string().into()),
        });
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(mut paths))) = paths.await
                && let Some(path) = paths.pop()
            {
                app.update(cx, |app, cx| app.open_repository(path, cx));
            }
        })
        .detach();
        let _ = window;
    }

    /// Starts the session: brings back the repositories from the last run (or
    /// the welcome page when there are none) and refreshes the login shell
    /// environment behind it.
    fn start_session(&mut self, cx: &mut Context<Self>) {
        let shell = std::env::var_os("SHELL")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/bin/sh"));
        // Reading the login shell costs a whole shell startup. A cached copy
        // makes the difference between showing the loading tab right away and
        // keeping the window empty until the shell answers.
        let cached = self
            .shell_environment_path
            .as_ref()
            .and_then(|path| shell_environment::load(path, &shell));
        let reused = cached.is_some();
        if let Some(environment) = cached {
            self.cli = GitCli::with_environment(environment);
        }

        let started = Instant::now();
        let app = cx.entity();
        let cache_path = self.shell_environment_path.clone();
        cx.spawn(async move |_, cx| {
            let environment = cx
                .background_executor()
                .spawn({
                    let shell = shell.clone();
                    async move { capture_login_shell_environment(&shell) }
                })
                .await;
            match environment {
                Ok(environment) => {
                    app_log::timed(
                        "env",
                        "shell-env-capture",
                        format!("{} (cached_before={reused})", shell.display()),
                        started,
                    );
                    if let Some(path) = cache_path.as_deref()
                        && let Err(error) = shell_environment::save(path, &shell, &environment)
                    {
                        log::warn!(
                            "Could not cache the login shell environment in {}: {error}",
                            path.display()
                        );
                    }
                    app.update(cx, |app, cx| {
                        app.cli = GitCli::with_environment(environment);
                        cx.notify();
                    });
                }
                Err(error) => {
                    app_log::timed_level(
                        app_log::AppLogLevel::Warn,
                        "env",
                        "shell-env-capture",
                        format!("{}: {error}", shell.display()),
                        started,
                    );
                    log::warn!("Could not capture login shell environment: {error}");
                }
            }
            // Without a cache the repositories had to wait for the environment,
            // because git itself is found through it.
            if !reused {
                app.update(cx, |app, cx| app.finish_startup(cx));
            }
        })
        .detach();

        if reused {
            self.finish_startup(cx);
        }
    }

    fn finish_startup(&mut self, cx: &mut Context<Self>) {
        if self.has_recent_repositories() {
            self.restore_repositories(cx);
        } else {
            self.show_initial_welcome(cx);
        }
    }

    fn sync_commit_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (scope, message) = self
            .active_tab()
            .map(|tab| {
                let tab = tab.read(cx);
                (
                    Some((tab.id, tab.active_worktree.clone())),
                    tab.commit_message().to_string(),
                )
            })
            .unwrap_or_default();
        if self.commit_input_scope != scope
            || self.commit_input.read(cx).value().as_ref() != message.as_str()
        {
            self.commit_input_scope = scope;
            self.commit_input.update(cx, |input, cx| {
                input.set_value(message, window, cx);
            });
        }
    }

    fn sync_commit_search_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (scope, query) = self
            .active_tab()
            .map(|tab| {
                let tab = tab.read(cx);
                (
                    Some((tab.id, tab.active_worktree.clone())),
                    tab.commit_search_query().to_string(),
                )
            })
            .unwrap_or_default();
        if self.commit_search_input_scope != scope
            || self.commit_search_input.read(cx).value().as_ref() != query.as_str()
        {
            self.commit_search_input_scope = scope;
            self.commit_search_input.update(cx, |input, cx| {
                input.set_value(query, window, cx);
            });
        }
    }

    fn set_commit_search_query(&mut self, query: String, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let scope = {
            let tab = tab.read(cx);
            (tab.id, tab.active_worktree.clone())
        };
        if self.commit_search_input_scope.as_ref() != Some(&scope) {
            return;
        }
        let oid = tab.update(cx, |tab, _| tab.set_commit_search_query(query));
        self.activate_commit_search_match(tab, oid, cx);
    }

    fn step_commit_search(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let oid = tab.update(cx, |tab, _| tab.step_commit_search(forward));
        self.activate_commit_search_match(tab, oid, cx);
    }

    fn activate_commit_search_match(
        &mut self,
        tab: Entity<RepoTab>,
        oid: Option<[u8; 20]>,
        cx: &mut Context<Self>,
    ) {
        if let Some(oid) = oid {
            self.load_commit_files(tab.clone(), oid, cx);
            self.sync_commit_file_tree(cx);
            self.queue_commit_search_reveal(tab, oid, cx);
        }
        cx.notify();
    }

    fn queue_commit_search_reveal(
        &mut self,
        tab: Entity<RepoTab>,
        oid: [u8; 20],
        cx: &mut Context<Self>,
    ) {
        let scope = {
            let tab = tab.read(cx);
            (tab.id, tab.active_worktree.clone())
        };
        self.commit_search_reveal_generation += 1;
        let generation = self.commit_search_reveal_generation;
        let app = cx.weak_entity();
        cx.defer(move |cx| {
            app.update(cx, |app, cx| {
                let current_scope = app.active_tab().map(|tab| {
                    let tab = tab.read(cx);
                    (tab.id, tab.active_worktree.clone())
                });
                if app.commit_search_reveal_generation != generation
                    || current_scope.as_ref() != Some(&scope)
                {
                    return;
                }
                app.reveal_commit_search_match(oid, cx);
            })
            .ok();
        });
    }

    fn reveal_commit_search_match(&mut self, oid: [u8; 20], cx: &mut Context<Self>) {
        self.center_commit_row(oid, cx);
    }

    fn focus_commit_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_tab().is_none() {
            return;
        }
        if self
            .active_tab()
            .is_some_and(|tab| tab.read(cx).center_view() == CenterView::Diff)
        {
            self.show_graph(cx);
        }
        self.commit_search_open = true;
        cx.notify();
        let input = self.commit_search_input.clone();
        cx.defer_in(window, move |_, window, cx| {
            input.update(cx, |input, cx| input.focus(window, cx));
        });
    }

    fn clear_commit_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_search_open = false;
        self.commit_search_input.update(cx, |input, cx| {
            input.set_value(String::new(), window, cx);
        });
        self.set_commit_search_query(String::new(), cx);
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn sync_sidebar_search_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (scope, query) = self
            .active_tab()
            .map(|tab| {
                let tab = tab.read(cx);
                (
                    Some((tab.id, tab.active_worktree.clone())),
                    tab.sidebar_search_query().to_string(),
                )
            })
            .unwrap_or_default();
        if self.sidebar_search_input_scope != scope
            || self.sidebar_search_input.read(cx).value().as_ref() != query.as_str()
        {
            self.sidebar_search_input_scope = scope;
            self.sidebar_search_input.update(cx, |input, cx| {
                input.set_value(query, window, cx);
            });
        }
    }

    fn set_sidebar_search_query(&mut self, query: String, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let scope = {
            let tab = tab.read(cx);
            (tab.id, tab.active_worktree.clone())
        };
        if self.sidebar_search_input_scope.as_ref() != Some(&scope) {
            return;
        }
        tab.update(cx, |tab, _| tab.set_sidebar_search_query(query));
        cx.notify();
    }

    fn clear_sidebar_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar_search_input.update(cx, |input, cx| {
            input.set_value(String::new(), window, cx);
        });
        self.set_sidebar_search_query(String::new(), cx);
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn diff_state(&mut self, tab: &Entity<RepoTab>, cx: &mut Context<Self>) -> Entity<DiffState> {
        match tab.read(cx).active_diff_target() {
            Some(target) => self.diff_state_for_target(tab, &target, cx),
            None => self.empty_diff_state.clone(),
        }
    }

    fn diff_state_for_target(
        &mut self,
        tab: &Entity<RepoTab>,
        target: &ActiveDiff,
        cx: &mut Context<Self>,
    ) -> Entity<DiffState> {
        let (id, worktree) = {
            let tab = tab.read(cx);
            (tab.id, tab.active_worktree.clone())
        };
        let key = (id, worktree, target.clone());
        if let Some(state) = self.diff_states.get_mut(&key) {
            return state.clone();
        }
        let mode = self.diff_mode;
        let state = cx.new(|cx| DiffState::new(Vec::new(), cx).with_mode(mode));
        self.diff_states.put(key, state.clone());
        state
    }

    fn comparison_diff_state(
        &mut self,
        tab: &Entity<RepoTab>,
        target: Comparison,
        path: &std::path::Path,
        cx: &mut Context<Self>,
    ) -> Entity<DiffState> {
        let (id, worktree) = {
            let tab = tab.read(cx);
            (tab.id, tab.active_worktree.clone())
        };
        let key = (id, worktree, path.to_path_buf(), target);
        if let Some(state) = self.comparison_diff_states.get_mut(&key) {
            return state.clone();
        }
        let mode = self.diff_mode;
        let state = cx.new(|cx| DiffState::new(Vec::new(), cx).with_mode(mode));
        self.comparison_diff_states.put(key, state.clone());
        state
    }

    fn set_diff_mode(&mut self, state: &Entity<DiffState>, mode: DiffMode, cx: &mut Context<Self>) {
        if self.diff_mode == mode {
            return;
        }
        self.diff_mode = mode;
        state.update(cx, |state, cx| state.set_mode(mode, cx));
        // Files that were read before the toggle keep their own state, so the
        // cached ones are switched too; otherwise going back to an earlier file
        // would show the layout the reader just turned off.
        let cached = self
            .diff_states
            .iter()
            .map(|(_, state)| state.clone())
            .chain(
                self.comparison_diff_states
                    .iter()
                    .map(|(_, state)| state.clone()),
            )
            .collect::<Vec<_>>();
        for state in cached {
            state.update(cx, |state, cx| state.set_mode(mode, cx));
        }
        self.settings.diff_mode = mode;
        self.save_settings();
        cx.notify();
    }

    pub(crate) fn commit_action_is_current(
        &self,
        tab_id: u64,
        worktree: &Path,
        oid: [u8; 20],
        cx: &gpui_kit::App,
    ) -> bool {
        self.repository_tab(tab_id, cx).is_some_and(|tab| {
            let tab = tab.read(cx);
            tab.active_worktree.as_path() == worktree
                && tab
                    .history()
                    .is_some_and(|history| history.commits.iter().any(|commit| commit.oid == oid))
        })
    }

    pub(crate) fn run_custom_command(
        &mut self,
        tab: Entity<RepoTab>,
        command: CustomCommand,
        oid: [u8; 20],
        cx: &mut Context<Self>,
    ) -> bool {
        let (id, worktree) = {
            let current = tab.read(cx);
            if current.busy.is_some() {
                return false;
            }
            (current.id, current.active_worktree.clone())
        };
        if !self
            .active_tab()
            .is_some_and(|active| active.read(cx).id == id)
            || !self.commit_action_is_current(id, &worktree, oid, cx)
        {
            return false;
        }

        let placeholders = tab.update(cx, |tab, _| {
            let snapshot = tab.snapshot.as_ref()?;
            let commit = git_core::oid_hex(&oid);
            let repo = snapshot
                .context
                .common_dir
                .parent()
                .unwrap_or(&snapshot.context.work_dir);
            let file = (tab.selected_commit() == Some(oid))
                .then(|| tab.selected_commit_path())
                .flatten()
                .map(|path| path.to_string_lossy().into_owned());
            Some(CommandPlaceholders::new(
                commit,
                repo.to_string_lossy().into_owned(),
                tab.active_worktree.to_string_lossy().into_owned(),
                snapshot.branch.clone(),
                file,
            ))
        });
        let Some(placeholders) = placeholders else {
            return false;
        };
        let args = match custom_commands::parse_command(&command, &placeholders) {
            Ok(args) => args,
            Err(error) => {
                tab.update(cx, |tab, cx| {
                    tab.error = Some(error.message());
                    cx.notify();
                });
                return false;
            }
        };
        let name = command.name.clone();
        let program = command.program;
        let (generation, operation_generation) = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("custom_command.running", name = name).to_string());
            tab.error = None;
            tab.notice = None;
            tab.generation += 1;
            cx.notify();
            (tab.generation, tab.begin_operation())
        });
        cx.notify();
        let cli = self.cli.clone();
        let app = cx.entity();
        let command_worktree = worktree.clone();
        let background_worktree = command_worktree.clone();
        let result_name = name.clone();
        let started = Instant::now();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { cli.run_program(&background_worktree, &program, &args) })
                .await;
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let succeeded = current.update(cx, |tab, cx| {
                    if custom_command_result_is_stale(
                        tab,
                        &command_worktree,
                        generation,
                        operation_generation,
                    ) || !tab.finish_operation(operation_generation)
                    {
                        return false;
                    }
                    match result {
                        Ok(()) => {
                            app_log::timed(
                                "command",
                                format!("custom-command:{result_name}"),
                                command_worktree.display().to_string(),
                                started,
                            );
                            tab.notice = Some(
                                t!("custom_command.completed", name = result_name).to_string(),
                            );
                            cx.notify();
                            true
                        }
                        Err(error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "command",
                                format!("custom-command:{result_name}"),
                                error.to_string(),
                                started,
                            );
                            tab.error = Some(
                                t!(
                                    "custom_command.error.failed",
                                    name = result_name,
                                    error = error
                                )
                                .to_string(),
                            );
                            cx.notify();
                            false
                        }
                    }
                });
                if succeeded {
                    app.suppress_watcher_after_internal_op();
                    app.refresh_tab(current, cx);
                }
                cx.notify();
            });
        })
        .detach();
        true
    }

    pub(crate) fn run_commit_operation(
        &mut self,
        tab: Entity<RepoTab>,
        oid: [u8; 20],
        action: CommitHistoryAction,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((id, context, worktree, generation)) = tab.update(cx, |tab, cx| {
            // Deleting a branch is about the branch, not the commit being on
            // screen: a branch whose tip sits past the loaded page of history
            // is still a branch the sidebar row can name.
            let needs_commit = action.needs_commit();
            let commit_loaded = tab
                .history()
                .is_some_and(|history| history.commits.iter().any(|commit| commit.oid == oid));
            if tab.busy.is_some() || (needs_commit && !commit_loaded) {
                return None;
            }
            let context = tab.snapshot.as_ref()?.context.clone();
            let worktree = tab.active_worktree.clone();
            tab.busy = Some(action.busy_message());
            tab.error = None;
            tab.notice = None;
            tab.generation += 1;
            let generation = tab.generation;
            cx.notify();
            Some((tab.id, context, worktree, generation))
        }) else {
            return false;
        };
        let operation_generation = tab.update(cx, |tab, _| tab.begin_operation());
        git_core::oplog::repo_action(
            &worktree,
            "commit-op",
            &format!("{action:?} oid={}", git_core::oid_hex(&oid)),
        );
        let started = Instant::now();
        let log_action = format!("{action:?}");
        let log_oid = git_core::oid_hex(&oid);
        let success_message = action.success_message();
        let cli = self.cli.clone();
        let operation_worktree = worktree.clone();
        let operation_oid = git_core::oid_hex(&oid);
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let context = context;
                    let oid = operation_oid;
                    match action {
                        CommitHistoryAction::Checkout => checkout_commit(&cli, &context, &oid),
                        CommitHistoryAction::CheckoutBranch(branch) => {
                            checkout_branch(&cli, &context, &branch)
                        }
                        CommitHistoryAction::CreateBranch(name) => {
                            create_branch(&cli, &context, &name, &oid)
                        }
                        CommitHistoryAction::DeleteBranch(name) => {
                            delete_branch(&cli, &context, &name)
                        }
                        CommitHistoryAction::DeleteRemoteBranch { remote, branch } => {
                            delete_remote_branch(&cli, &context, &remote, &branch)
                        }
                        CommitHistoryAction::DeleteBranchEverywhere { remote, branch } => {
                            delete_remote_branch(&cli, &context, &remote, &branch)
                                .and_then(|()| delete_branch(&cli, &context, &branch))
                        }
                        CommitHistoryAction::RenameBranch { from, to } => {
                            rename_branch(&cli, &context, &from, &to)
                        }
                        CommitHistoryAction::CreateTag { name, message } => {
                            create_tag(&cli, &context, &name, &oid, message.as_deref())
                        }
                        CommitHistoryAction::CherryPick => cherry_pick_commit(&cli, &context, &oid),
                        CommitHistoryAction::Reset(mode) => {
                            reset_commit(&cli, &context, &oid, mode)
                        }
                        CommitHistoryAction::Revert => revert_commit(&cli, &context, &oid),
                        CommitHistoryAction::Pull => pull(&cli, &context),
                        CommitHistoryAction::Push => push(&cli, &context),
                        CommitHistoryAction::SetUpstream { tracking, branch } => {
                            set_upstream(&cli, &context, &tracking, &branch)
                        }
                        CommitHistoryAction::AddWorktree {
                            path,
                            branch,
                            start,
                        } => add_worktree(&cli, &context, &path, branch.as_deref(), &start),
                        CommitHistoryAction::ApplyPatch(patch) => {
                            apply_patch(&cli, &context, &patch)
                        }
                        CommitHistoryAction::EditMessage(message) => {
                            rewrite(&cli, &context, &oid, Rewrite::Message, Some(&message)).map_err(
                                |error| match error {
                                    git_core::RewriteError::Cli(error) => error,
                                    _ => CliError::Spawn {
                                        program: "git rebase".into(),
                                        source: std::io::Error::other(error.to_string()),
                                    },
                                },
                            )
                        }
                        CommitHistoryAction::DropCommit => {
                            rewrite(&cli, &context, &oid, Rewrite::Drop, None).map_err(|error| {
                                match error {
                                    git_core::RewriteError::Cli(error) => error,
                                    _ => CliError::Spawn {
                                        program: "git rebase".into(),
                                        source: std::io::Error::other(error.to_string()),
                                    },
                                }
                            })
                        }
                        CommitHistoryAction::MoveDown => {
                            rewrite(&cli, &context, &oid, Rewrite::MoveDown, None).map_err(
                                |error| match error {
                                    git_core::RewriteError::Cli(error) => error,
                                    _ => CliError::Spawn {
                                        program: "git rebase".into(),
                                        source: std::io::Error::other(error.to_string()),
                                    },
                                },
                            )
                        }
                    }
                })
                .await;
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut failed = false;
                let succeeded = current.update(cx, |tab, cx| {
                    if tab.active_worktree != operation_worktree
                        || tab.generation != generation
                        || !tab.accepts_operation(operation_generation)
                        || !tab.finish_operation(operation_generation)
                    {
                        return false;
                    }
                    match result {
                        Ok(()) => {
                            app_log::timed(
                                "git",
                                "commit-op",
                                format!("{log_action} oid={log_oid}"),
                                started,
                            );
                            tab.notice = Some(success_message);
                            cx.notify();
                            true
                        }
                        Err(error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                "commit-op",
                                format!("{log_action} oid={log_oid}: {error}"),
                                started,
                            );
                            tab.error = Some(error.to_string());
                            failed = true;
                            cx.notify();
                            false
                        }
                    }
                });
                if succeeded {
                    app.suppress_watcher_after_internal_op();
                    app.refresh_tab(current, cx);
                } else if failed {
                    app.refresh_tab_after_failure(current, cx);
                }
                cx.notify();
            });
        })
        .detach();
        true
    }

    fn run_toolbar_git_operation(
        &mut self,
        tab: Entity<RepoTab>,
        operation: String,
        args: Vec<String>,
        success: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.run_toolbar_git_operation_inner(tab, operation, args, success, false, cx);
    }

    fn run_toolbar_git_operation_inner(
        &mut self,
        tab: Entity<RepoTab>,
        operation: String,
        args: Vec<String>,
        success: Option<String>,
        clear_commit_draft: bool,
        cx: &mut Context<Self>,
    ) {
        let Some((id, worktree, generation)) = tab.update(cx, |tab, cx| {
            if tab.busy.is_some() {
                return None;
            }
            let worktree = tab.active_worktree.clone();
            tab.busy = Some(operation);
            tab.error = None;
            tab.notice = None;
            tab.generation += 1;
            cx.notify();
            Some((tab.id, worktree, tab.begin_operation()))
        }) else {
            return;
        };
        cx.notify();
        let started = Instant::now();
        let cli = self.cli.clone();
        let operation_worktree = worktree.clone();
        let log_args = args.join(" ");
        let log_command = format!("git {log_args}");
        git_core::oplog::repo_action(&worktree, "git-op", &log_command);
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let worktree = operation_worktree;
                    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
                    cli.output(&worktree, &args, None).map(|_| ())
                })
                .await;
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut failed = false;
                let succeeded = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree || !tab.accepts_operation(generation) {
                        return false;
                    }
                    if !tab.finish_operation(generation) {
                        return false;
                    }
                    match result {
                        Ok(()) => {
                            app_log::timed("git", "git-op", &log_command, started);
                            if clear_commit_draft {
                                tab.clear_commit_draft();
                            }
                            tab.notice = success;
                            cx.notify();
                            true
                        }
                        Err(error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                "git-op",
                                format!("{log_command}: {error}"),
                                started,
                            );
                            tab.error = Some(error.to_string());
                            failed = true;
                            cx.notify();
                            false
                        }
                    }
                });
                if succeeded {
                    app.suppress_watcher_after_internal_op();
                    app.refresh_tab(current, cx);
                } else if failed {
                    app.refresh_tab_after_failure(current, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn switch_branch(&mut self, branch: String, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        if tab
            .read(cx)
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.branch.as_str())
            == Some(branch.as_str())
        {
            return;
        }
        self.run_toolbar_git_operation(
            tab,
            t!("commit.switching_branch").to_string(),
            vec!["switch".into(), "--".into(), branch],
            Some(t!("commit.branch_switched").to_string()),
            cx,
        );
    }

    pub(crate) fn checkout_local_branch_ref(&mut self, branch: String, cx: &mut Context<Self>) {
        self.switch_branch(branch, cx);
    }

    pub(crate) fn checkout_remote_branch_ref(
        &mut self,
        remote_branch: String,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        self.checkout_remote_branch_for_tab(tab, remote_branch, cx);
    }

    fn checkout_remote_branch_for_tab(
        &mut self,
        tab: Entity<RepoTab>,
        remote_branch: String,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((id, worktree, context, local_branch, create_tracking, generation)) =
            tab.update(cx, |tab, cx| {
                if tab.busy.is_some() {
                    return None;
                }
                let snapshot = tab.snapshot.as_ref()?;
                let (local_branch, create_tracking) =
                    ui::sidebar::resolve_remote_branch_checkout(snapshot, &remote_branch)?;
                if !create_tracking && snapshot.branch == local_branch {
                    return None;
                }
                let context = snapshot.context.clone();
                let worktree = tab.active_worktree.clone();
                tab.busy = Some(t!("commit.switching_branch").to_string());
                tab.error = None;
                tab.notice = None;
                tab.generation += 1;
                cx.notify();
                Some((
                    tab.id,
                    worktree,
                    context,
                    local_branch,
                    create_tracking,
                    tab.begin_operation(),
                ))
            })
        else {
            return false;
        };
        let cli = self.cli.clone();
        git_core::oplog::repo_action(
            &worktree,
            "git-op",
            &format!("checkout remote {remote_branch} -> {local_branch}"),
        );
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    checkout_remote_branch(
                        &cli,
                        &context,
                        &remote_branch,
                        &local_branch,
                        create_tracking,
                    )
                })
                .await;
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let succeeded = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree || !tab.accepts_operation(generation) {
                        return false;
                    }
                    if !tab.finish_operation(generation) {
                        return false;
                    }
                    match result {
                        Ok(()) => {
                            tab.notice = Some(t!("commit.branch_switched").to_string());
                            cx.notify();
                            true
                        }
                        Err(error) => {
                            tab.error = Some(error.to_string());
                            cx.notify();
                            false
                        }
                    }
                });
                if succeeded {
                    app.suppress_watcher_after_internal_op();
                    app.refresh_tab(current, cx);
                }
                cx.notify();
            });
        })
        .detach();
        true
    }

    fn sidebar_action_is_current(
        &self,
        tab: &Entity<RepoTab>,
        worktree: &Path,
        cx: &gpui_kit::App,
    ) -> bool {
        self.active_tab().is_some_and(|active| {
            let active = active.read(cx);
            active.id == tab.read(cx).id && active.active_worktree == worktree
        })
    }

    fn sidebar_action_can_run(tab: &RepoTab, action: &ui::sidebar::SidebarGitAction) -> bool {
        if tab.busy.is_some() {
            return false;
        }
        use ui::sidebar::SidebarGitAction;
        let current = tab
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.branch.as_str());
        match action {
            SidebarGitAction::CheckoutBranch(branch) => current != Some(branch.as_str()),
            SidebarGitAction::CheckoutRemoteBranch(remote_branch) => {
                tab.snapshot.as_ref().is_some_and(|snapshot| {
                    ui::sidebar::resolve_remote_branch_checkout(snapshot, remote_branch)
                        .is_some_and(|(local, create_tracking)| {
                            create_tracking || snapshot.branch != local
                        })
                })
            }
            SidebarGitAction::RemoveWorktree(path) => tab.active_worktree != *path,
            _ => true,
        }
    }

    pub(crate) fn run_sidebar_git_action(
        &mut self,
        tab: Entity<RepoTab>,
        action: ui::sidebar::SidebarGitAction,
        worktree: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if action.is_dangerous() {
            let (title, description, confirm) = action.confirmation();
            let app = cx.weak_entity();
            let confirm_action = action.clone();
            let confirm_tab = tab.clone();
            let confirm_worktree = worktree.clone();
            window.open_alert_dialog(cx, move |alert, _window, cx| {
                let app = app.clone();
                let action = confirm_action.clone();
                let tab = confirm_tab.clone();
                let worktree = confirm_worktree.clone();
                alert
                    .title(title.clone())
                    .description(description.clone())
                    .icon(
                        Icon::new(AssetIconName::TriangleAlert)
                            .text_color(cx.theme().colors.danger),
                    )
                    .confirm()
                    .ok_text(confirm.clone())
                    .cancel_text(t!("common.cancel").to_string())
                    .ok_variant(ButtonVariant::Danger)
                    .on_ok(move |_, window, cx| {
                        app.update(cx, |app, cx| {
                            app.execute_sidebar_git_action(
                                tab.clone(),
                                action.clone(),
                                worktree.clone(),
                                window,
                                cx,
                            )
                        })
                        .unwrap_or(false)
                    })
            });
            return;
        }
        self.execute_sidebar_git_action(tab, action, worktree, window, cx);
    }

    fn execute_sidebar_git_action(
        &mut self,
        tab: Entity<RepoTab>,
        action: ui::sidebar::SidebarGitAction,
        worktree: PathBuf,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.sidebar_action_is_current(&tab, &worktree, cx)
            || !Self::sidebar_action_can_run(tab.read(cx), &action)
        {
            return false;
        }
        if let ui::sidebar::SidebarGitAction::CheckoutRemoteBranch(remote_branch) = action {
            return self.checkout_remote_branch_for_tab(tab, remote_branch, cx);
        }
        let args = action.command_args();
        self.run_toolbar_git_operation(
            tab,
            action.busy_message(),
            args,
            Some(action.success_message()),
            cx,
        );
        true
    }

    pub(crate) fn fetch_remote(
        &mut self,
        tab: Entity<RepoTab>,
        name: String,
        cx: &mut Context<Self>,
    ) {
        let log_detail = format!("git fetch --prune {name}");
        let op_name = name.clone();
        self.run_remote_operation(
            tab,
            t!("sidebar_menu.fetching_remote", name = &name).to_string(),
            t!("sidebar_menu.remote_fetched", name = &name).to_string(),
            log_detail,
            move |cli, context| fetch_remote(cli, context, &op_name),
            |_| {},
            cx,
        );
    }

    pub(crate) fn add_remote(
        &mut self,
        tab: Entity<RepoTab>,
        name: String,
        fetch_url: String,
        push_url: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let log_detail = format!("git remote add {name} {fetch_url}");
        let op_name = name.clone();
        self.run_remote_operation(
            tab,
            t!("sidebar_menu.adding_remote", name = &name).to_string(),
            t!("sidebar_menu.remote_added", name = &name).to_string(),
            log_detail,
            move |cli, context| add_remote(cli, context, &op_name, &fetch_url, push_url.as_deref()),
            |tab| tab.expand_sidebar_group(SidebarGroup::Remote),
            cx,
        );
    }

    pub(crate) fn edit_remote(
        &mut self,
        tab: Entity<RepoTab>,
        current_name: String,
        new_name: String,
        fetch_url: String,
        push_url: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let log_detail = format!("git remote edit {current_name} -> {new_name}");
        let old_name = current_name.clone();
        let renamed_to = new_name.clone();
        self.run_remote_operation(
            tab,
            t!("sidebar_menu.editing_remote", name = &current_name).to_string(),
            t!("sidebar_menu.remote_updated", name = &new_name).to_string(),
            log_detail,
            move |cli, context| {
                edit_remote(
                    cli,
                    context,
                    &current_name,
                    &new_name,
                    &fetch_url,
                    push_url.as_deref(),
                )
            },
            move |tab| tab.rename_remote_visibility(&old_name, &renamed_to),
            cx,
        );
    }

    pub(crate) fn remove_remote(
        &mut self,
        tab: Entity<RepoTab>,
        name: String,
        cx: &mut Context<Self>,
    ) {
        let log_detail = format!("git remote remove {name}");
        let op_name = name.clone();
        self.run_remote_operation(
            tab,
            t!("sidebar_menu.removing_remote", name = &name).to_string(),
            t!("sidebar_menu.remote_removed", name = &name).to_string(),
            log_detail,
            move |cli, context| remove_remote(cli, context, &op_name),
            |_| {},
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn run_remote_operation(
        &mut self,
        tab: Entity<RepoTab>,
        busy_message: String,
        success_message: String,
        log_detail: String,
        operation: impl FnOnce(&GitCli, &git_core::RepoContext) -> Result<(), CliError> + Send + 'static,
        on_success: impl FnOnce(&mut RepoTab) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some((id, context, worktree, generation)) = tab.update(cx, |tab, cx| {
            let context = tab.snapshot.as_ref()?.context.clone();
            if tab.busy.is_some() {
                return None;
            }
            let worktree = tab.active_worktree.clone();
            tab.busy = Some(busy_message);
            tab.error = None;
            tab.notice = None;
            tab.generation += 1;
            cx.notify();
            Some((tab.id, context, worktree, tab.begin_operation()))
        }) else {
            return;
        };
        let started = Instant::now();
        let cli = self.cli.clone();
        git_core::oplog::repo_action(&worktree, "remote-op", &log_detail);
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { operation(&cli, &context) })
                .await;
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut on_success = Some(on_success);
                let succeeded = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree || !tab.accepts_operation(generation) {
                        return false;
                    }
                    if !tab.finish_operation(generation) {
                        return false;
                    }
                    match result {
                        Ok(()) => {
                            app_log::timed("git", "remote-op", &log_detail, started);
                            if let Some(callback) = on_success.take() {
                                callback(tab);
                            }
                            tab.notice = Some(success_message);
                            cx.notify();
                            true
                        }
                        Err(error) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                "remote-op",
                                format!("{log_detail}: {error}"),
                                started,
                            );
                            tab.error = Some(error.to_string());
                            cx.notify();
                            false
                        }
                    }
                });
                if succeeded {
                    app.suppress_watcher_after_internal_op();
                    app.refresh_tab(current, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn stash_changes(&mut self, pop: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        if pop {
            if tab
                .read(cx)
                .snapshot
                .as_ref()
                .is_none_or(|snapshot| snapshot.stashes.is_empty())
            {
                tab.update(cx, |tab, cx| {
                    tab.notice = Some(t!("commit.no_stash").to_string());
                    cx.notify();
                });
                return;
            }
            self.run_toolbar_git_operation(
                tab,
                t!("commit.popping_stash").to_string(),
                vec!["stash".into(), "pop".into()],
                Some(t!("commit.stash_popped").to_string()),
                cx,
            );
        } else {
            let (has_changes, draft) = {
                let state = tab.read(cx);
                (
                    !state.changes().is_empty(),
                    state.commit_message().trim().to_owned(),
                )
            };
            if !has_changes {
                tab.update(cx, |tab, cx| {
                    tab.notice = Some(t!("commit.no_changes_to_stash").to_string());
                    cx.notify();
                });
                return;
            }
            let (args, clear_commit_draft) = if draft.is_empty() {
                (vec!["stash".into(), "push".into()], false)
            } else {
                (
                    vec!["stash".into(), "push".into(), "-m".into(), draft],
                    true,
                )
            };
            self.run_toolbar_git_operation_inner(
                tab,
                t!("commit.stashing_changes").to_string(),
                args,
                Some(t!("commit.changes_stashed").to_string()),
                clear_commit_draft,
                cx,
            );
        }
    }

    fn branch_switcher_state(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        tab: &Entity<RepoTab>,
    ) -> Entity<BranchSwitcherComboboxState> {
        let (scope, branches, current) = {
            let tab = tab.read(cx);
            let branches = tab
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.branches.clone())
                .unwrap_or_default();
            let current = tab
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.branch.clone())
                .unwrap_or_default();
            ((tab.id, tab.active_worktree.clone()), branches, current)
        };
        let desired = if branches.contains(&current) {
            vec![current]
        } else {
            Vec::new()
        };
        if let Some(state) = self.branch_switcher_comboboxes.get(&scope) {
            let items_stale = self
                .branch_switcher_branches
                .get(&scope)
                .is_none_or(|cached| cached != &branches);
            if items_stale {
                state.update(cx, |state, state_cx| {
                    state.set_items(
                        SearchableVec::new(branch_switcher_items(&branches)),
                        window,
                        state_cx,
                    )
                });
                self.branch_switcher_branches
                    .insert(scope.clone(), branches.clone());
            }
            if state.read(cx).selected_values() != desired {
                state.update(cx, |state, state_cx| {
                    state.set_selected_values(&desired, window, state_cx)
                });
            }
            return state.clone();
        }

        let indices = desired
            .first()
            .and_then(|branch| {
                branches
                    .iter()
                    .position(|candidate| candidate == branch)
                    .map(|index| IndexPath::default().row(index))
            })
            .into_iter()
            .collect::<Vec<_>>();
        let state = cx.new(|state_cx| {
            ComboboxState::new(
                SearchableVec::new(branch_switcher_items(&branches)),
                indices,
                window,
                state_cx,
            )
            .multiple(false)
            .searchable(true)
        });
        let subscription_scope = scope.clone();
        let subscription = cx.subscribe(
            &state,
            move |app, _, event: &ComboboxEvent<SearchableVec<BranchSwitcherItem>>, cx| {
                if let ComboboxEvent::Change(values) = event
                    && let Some(branch) = values.first()
                {
                    let is_active = app.active_tab().is_some_and(|tab| {
                        let tab = tab.read(cx);
                        (tab.id, tab.active_worktree.clone()) == subscription_scope
                    });
                    if is_active {
                        app.switch_branch(branch.clone(), cx);
                    }
                }
            },
        );
        self.branch_switcher_comboboxes
            .insert(scope.clone(), state.clone());
        self.branch_switcher_subscriptions
            .insert(scope.clone(), subscription);
        self.branch_switcher_branches.insert(scope, branches);
        state
    }

    fn render_branch_switcher(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let colors = cx.theme().colors;
        let tab_ref = tab.read(cx);
        let tab_id = tab_ref.id;
        let snapshot = tab_ref.snapshot.as_ref();
        let branch = snapshot.map_or_else(
            || t!("common.loading").to_string(),
            |snapshot| snapshot.branch.clone(),
        );
        let current_worktree =
            snapshot.and_then(|snapshot| snapshot.worktrees.iter().find(|wt| wt.is_current));
        let is_linked_worktree = current_worktree.map_or_else(
            || {
                snapshot.is_some_and(|snapshot| {
                    snapshot.context.git_dir != snapshot.context.common_dir
                        && snapshot.context.parent_stack.is_empty()
                })
            },
            |wt| !wt.is_main,
        );
        let worktree_label = tab_ref.worktree_label();
        let worktree_tooltip = if is_linked_worktree {
            t!("worktree.breadcrumb_linked", name = worktree_label).to_string()
        } else {
            t!("worktree.breadcrumb_main").to_string()
        };
        let worktree_icon = if is_linked_worktree {
            AssetIconName::FolderGit2
        } else {
            AssetIconName::House
        };
        let worktree_icon_color = if is_linked_worktree {
            colors.primary
        } else {
            colors.muted_foreground
        };
        let worktree_selector = if is_linked_worktree {
            "branch-breadcrumb-worktree-linked"
        } else {
            "branch-breadcrumb-worktree-main"
        };
        let state = self.branch_switcher_state(window, cx, &tab);
        let trigger_id = format!("branch-label:{tab_id}");
        div()
            .id("branch-breadcrumb")
            .debug_selector(|| "branch-breadcrumb".into())
            .max_w(rems(16.).to_pixels(window.rem_size()))
            .child(
                Combobox::new(&state)
                    .small()
                    .appearance(false)
                    .menu_width(px(320.))
                    .menu_max_h(px(360.))
                    .search_placeholder(t!("navigation.search_branch").to_string())
                    .render_trigger(move |_, _, _| {
                        Button::new(trigger_id.clone())
                            .small()
                            .ghost()
                            .dropdown_caret(true)
                            .tooltip(worktree_tooltip.clone())
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .debug_selector(move || worktree_selector.into())
                                    .child(
                                        Icon::new(worktree_icon)
                                            .size_3p5()
                                            .text_color(worktree_icon_color),
                                    ),
                            )
                            .child(div().min_w_0().truncate().child(branch.clone()))
                            .on_click(|_, _, _| {})
                            .into_any_element()
                    }),
            )
            .into_any_element()
    }

    fn render_toolbar_breadcrumb(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let colors = cx.theme().colors;
        let tab = tab.read(cx);
        let tab_id = tab.id;
        let chain = tab.snapshot.as_ref().map_or_else(
            || vec![tab.path.clone()],
            |snapshot| {
                if snapshot.context.parent_stack.is_empty() {
                    vec![snapshot.context.work_dir.clone()]
                } else {
                    let mut chain = snapshot.context.parent_stack.clone();
                    chain.push(snapshot.context.work_dir.clone());
                    chain
                }
            },
        );
        let repo_name = tab
            .snapshot
            .as_ref()
            .map(|snapshot| {
                if let Some(root) = snapshot.context.parent_stack.first() {
                    root.clone()
                } else if let Some(parent) = snapshot.context.common_dir.parent() {
                    parent.to_path_buf()
                } else {
                    snapshot.context.work_dir.clone()
                }
            })
            .unwrap_or_else(|| tab.path.clone())
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| tab.repo_name());
        let separator = || {
            div()
                .flex_shrink_0()
                .child(
                    Icon::new(gpui_kit::component::IconName::ChevronRight)
                        .size_3p5()
                        .text_color(colors.muted_foreground),
                )
                .into_any_element()
        };
        let root_chip = if chain.len() > 1 {
            let app = cx.weak_entity();
            let target = chain[0].clone();
            Button::new(("repo-crumb", tab_id))
                .label(repo_name)
                .small()
                .ghost()
                .on_click(move |_, _, cx| {
                    app.update(cx, |app, cx| {
                        app.switch_view(tab_id, target.clone(), Vec::new(), cx)
                    })
                    .ok();
                })
                .into_any_element()
        } else {
            BreadcrumbItem::new(repo_name)
                .text_color(colors.muted_foreground)
                .into_any_element()
        };
        let mut breadcrumb = div()
            .flex_shrink_0()
            .min_w_0()
            .flex()
            .items_center()
            .gap_1p5()
            .text_sm()
            .child(
                div()
                    .id("repo-breadcrumb")
                    .debug_selector(|| "repo-breadcrumb".into())
                    .flex_shrink_0()
                    .child(root_chip),
            );
        for (index, path) in chain.iter().enumerate().skip(1) {
            let label = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let is_last = index + 1 == chain.len();
            let crumb_id =
                gpui_kit::ElementId::Name(format!("submodule-crumb:{}", path.display()).into());
            let mut chip = div().id(crumb_id).flex_shrink_0();
            if is_last {
                chip = chip
                    .debug_selector(|| "submodule-breadcrumb".into())
                    .max_w(rems(10.).to_pixels(window.rem_size()))
                    .overflow_hidden()
                    .child(BreadcrumbItem::new(label).text_color(colors.muted_foreground));
            } else {
                let app = cx.weak_entity();
                let target = path.clone();
                let ancestors = chain[..index].to_vec();
                chip = chip.child(
                    Button::new(gpui_kit::ElementId::Name(
                        format!("submodule-crumb-button:{}", path.display()).into(),
                    ))
                    .label(label)
                    .small()
                    .ghost()
                    .on_click(move |_, _, cx| {
                        app.update(cx, |app, cx| {
                            app.switch_view(tab_id, target.clone(), ancestors.clone(), cx)
                        })
                        .ok();
                    }),
                );
            }
            breadcrumb = breadcrumb.child(separator()).child(chip);
        }
        breadcrumb
            .child(separator())
            .child(self.render_branch_switcher(window, cx))
            .into_any_element()
    }
}

fn load_worktree_changes_diff(
    context: &git_core::RepoContext,
    target: &ActiveDiff,
    changes: &[FileChange],
    staged: bool,
) -> Result<(FileDiff, Vec<DiffFile>), String> {
    let mut diffs = Vec::with_capacity(changes.len());
    for change in changes {
        let diff = if staged {
            load_staged_file_diff(context, change)
        } else {
            load_file_diff(context, change)
        }
        .map_err(|error| error.to_string())?;
        diffs.push(diff);
    }
    combine_change_diffs(target, diffs)
}

fn load_commit_changes_diff(
    context: &git_core::RepoContext,
    oid: &[u8; 20],
    target: &ActiveDiff,
    changes: &[FileChange],
) -> Result<(FileDiff, Vec<DiffFile>), String> {
    let mut diffs = Vec::with_capacity(changes.len());
    for change in changes {
        diffs.push(load_commit_file_diff(context, oid, change).map_err(|error| error.to_string())?);
    }
    combine_change_diffs(target, diffs)
}

fn load_comparison_changes_diff(
    context: &git_core::RepoContext,
    target: Comparison,
    path: &Path,
    changes: &[FileChange],
) -> Result<(FileDiff, Vec<DiffFile>), String> {
    let mut diffs = Vec::with_capacity(changes.len());
    for change in changes {
        let diff = match target {
            Comparison::Commits(pair) => load_commit_pair_file_diff(context, pair, change),
            Comparison::Worktree { oid } => {
                git_core::load_commit_worktree_file_diff(context, &oid, change)
            }
        }
        .map_err(|error| error.to_string())?;
        diffs.push(diff);
    }
    combine_change_diffs(
        &ActiveDiff::Comparison {
            comparison: target,
            path: path.to_path_buf(),
        },
        diffs,
    )
}

fn combine_change_diffs(
    target: &ActiveDiff,
    diffs: Vec<FileDiff>,
) -> Result<(FileDiff, Vec<DiffFile>), String> {
    let mut patch = String::new();
    let mut rows = Vec::new();
    let mut added = 0;
    let mut removed = 0;
    let mut fingerprint = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hasher::write(
        &mut fingerprint,
        target.path().as_os_str().as_encoded_bytes(),
    );
    for diff in diffs {
        std::hash::Hasher::write(&mut fingerprint, diff.path.as_os_str().as_encoded_bytes());
        std::hash::Hasher::write(&mut fingerprint, &[0]);
        std::hash::Hasher::write(&mut fingerprint, diff.patch.as_bytes());
        if !patch.is_empty() && !patch.ends_with('\n') {
            patch.push('\n');
        }
        patch.push_str(&diff.patch);
        rows.extend(diff.rows.iter().cloned());
        added += diff.added;
        removed += diff.removed;
    }
    let files = DiffFile::parse(&patch)
        .map_err(|error| t!("commit.cannot_parse_diff", error = error).to_string())?;
    Ok((
        FileDiff {
            path: target.path().to_path_buf(),
            rows: Arc::new(rows),
            patch,
            added,
            removed,
            fingerprint: std::hash::Hasher::finish(&fingerprint),
        },
        files,
    ))
}

impl Render for GitHunk {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_commit_input(window, cx);
        self.sync_commit_search_input(window, cx);
        self.sync_sidebar_search_input(window, cx);
        ui::sidebar::sync(&self.sidebar_view, self, cx);
        let colors = cx.theme().colors;
        let busy = self
            .active_tab()
            .is_some_and(|tab| tab.read(cx).busy.is_some());
        let active = self.active_app_tab().map(|tab| tab.id);
        let repository_names = self
            .tabs
            .iter()
            .filter_map(|tab| {
                tab.repository
                    .as_ref()
                    .map(|repository| repository.read(cx).repo_name())
            })
            .collect::<Vec<_>>();
        let duplicate_repository_names = repository_names
            .iter()
            .filter(|name| {
                repository_names
                    .iter()
                    .filter(|candidate| *candidate == *name)
                    .count()
                    > 1
            })
            .cloned()
            .collect::<HashSet<_>>();
        let tab_names: Vec<_> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                let name = tab.repository.as_ref().map_or_else(
                    || match tab.id {
                        AppTabId::Welcome => t!("welcome.tab").to_string(),
                        AppTabId::Settings => t!("settings.title").to_string(),
                        AppTabId::Repository(_) => unreachable!(),
                    },
                    |repository| {
                        repository_tab_label(repository.read(cx), &duplicate_repository_names)
                    },
                );
                let path = tab.repository.as_ref().map(|repository| {
                    let repository = repository.read(cx);
                    repository
                        .snapshot
                        .as_ref()
                        .map(|snapshot| snapshot.context.work_dir.clone())
                        .unwrap_or_else(|| repository.active_worktree.clone())
                });
                (index, tab.id, name, path)
            })
            .collect();
        let hover_background = if cx.theme().mode.is_dark() {
            colors.accent.opacity(0.5)
        } else {
            colors.accent
        };
        let tab_button_variant = ButtonCustomVariant::new(cx)
            .hover(cx.theme().transparent)
            .active(cx.theme().transparent);
        let tab_bar_scroll = self.tab_bar_scroll.clone();
        let tab_bar_app = cx.weak_entity();
        let tab_bar = div()
            .debug_selector(|| "app-tab-bar".into())
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .child(
                div()
                    .id("app-tabs-viewport")
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .overflow_x_scroll()
                    .lock_scroll_axis()
                    .track_scroll(&self.tab_bar_scroll)
                    .on_scroll(move |event, window, cx| {
                        let gpui_kit::ScrollDelta::Lines(lines) = event.delta else {
                            return;
                        };
                        if lines.x != 0.0 || lines.y == 0.0 {
                            return;
                        }
                        let delta = lines.y * window.line_height();
                        let content =
                            gpui_kit::base::ScrollbarHandle::content_size(&tab_bar_scroll);
                        let viewport =
                            gpui_kit::base::ScrollbarHandle::viewport_bounds(&tab_bar_scroll);
                        let max_offset =
                            (content.width - viewport.size.width).max(gpui_kit::px(0.0));
                        let current = tab_bar_scroll
                            .offset()
                            .x
                            .clamp(-max_offset, gpui_kit::px(0.0));
                        let next = (current + delta).clamp(-max_offset, gpui_kit::px(0.0));
                        if next != current {
                            tab_bar_scroll.set_offset(gpui_kit::point(next, gpui_kit::px(0.0)));
                            tab_bar_app.update(cx, |_, cx| cx.notify()).ok();
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    })
                    .children(tab_names.into_iter().map(|(index, id, name, path)| {
                        let selected = active == Some(id);
                        let key = id.key();
                        let element_kind = match id {
                            AppTabId::Repository(_) => "repo-tab",
                            _ => "tool-tab",
                        };
                        let container_kind = match id {
                            AppTabId::Repository(_) => "repo-tab-container",
                            _ => "tool-tab-container",
                        };
                        let hover_group = gpui_kit::SharedString::from(format!("app-tab-{key}"));
                        let drag_label = name.clone();
                        div()
                            .id((container_kind, key))
                            .group(hover_group.clone())
                            .relative()
                            .flex()
                            .flex_row()
                            .flex_shrink_0()
                            .max_w(rems(15.).to_pixels(window.rem_size()))
                            .h_7()
                            .items_center()
                            .rounded_sm()
                            .when(selected, |tab| tab.bg(colors.accent))
                            .when(!selected, |tab| {
                                tab.group_hover(hover_group, |tab| tab.bg(hover_background))
                            })
                            .on_drag(id, move |_, _, _, cx| {
                                cx.new(|_| DraggedAppTabLabel(drag_label.clone()))
                            })
                            .on_drop(cx.listener(move |app, dragged: &AppTabId, _, cx| {
                                app.move_app_tab(*dragged, id, cx);
                            }))
                            .child(
                                Button::new((element_kind, key))
                                    .label(name.clone())
                                    .small()
                                    .custom(tab_button_variant)
                                    .flex_1()
                                    .min_w_0()
                                    .when_some(path, |button, path| {
                                        button
                                            .tooltip(path.display().to_string())
                                            .accessibility_label(format!(
                                                "{name}: {}",
                                                path.display()
                                            ))
                                    })
                                    .when(selected, |tab| tab.text_color(colors.accent_foreground))
                                    .when(!selected, |tab| tab.text_color(colors.muted_foreground))
                                    .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| {
                                        app.activate_app_tab(index, cx);
                                    })),
                            )
                            .child(
                                Button::new(("close-app-tab", key))
                                    .icon(Icon::new(AssetIconName::X))
                                    .small()
                                    .custom(tab_button_variant)
                                    .w_6()
                                    .h_6()
                                    .p_0()
                                    .flex_shrink_0()
                                    .accessibility_label(
                                        t!("titlebar.close_tab", name = name).to_string(),
                                    )
                                    .when(selected, |tab| tab.text_color(colors.accent_foreground))
                                    .when(!selected, |tab| tab.text_color(colors.muted_foreground))
                                    .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| {
                                        app.close_tab(index, cx);
                                    })),
                            )
                    })),
            );
        let titlebar_actions = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .pl_2()
            .when(!cfg!(target_os = "windows"), |actions| actions.pr_2())
            .when(cfg!(target_os = "windows"), |actions| {
                actions.pr(rems(10.5).to_pixels(window.rem_size()))
            })
            .child(
                Button::new("titlebar-add-repository")
                    .icon(Icon::new(AssetIconName::Plus))
                    .small()
                    .ghost()
                    .w_6()
                    .h_6()
                    .p_0()
                    .tooltip(t!("welcome.open").to_string())
                    .accessibility_label(t!("welcome.open").to_string())
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.open_welcome(cx))),
            )
            .child(div().h_3p5().w_px().flex_shrink_0().bg(colors.border))
            .child(
                Button::new("titlebar-settings")
                    .icon(Icon::new(AssetIconName::Settings))
                    .small()
                    .ghost()
                    .w_6()
                    .h_6()
                    .p_0()
                    .tooltip(t!("settings.title").to_string())
                    .accessibility_label(t!("settings.title").to_string())
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.open_settings(cx))),
            );

        let titlebar = div()
            .debug_selector(|| "app-titlebar".into())
            .flex_shrink_0()
            .child(TitleBar::new().child(tab_bar).child(titlebar_actions));
        let toolbar = Toolbar::new("app-toolbar")
            .size_full()
            .min_h_0()
            .h_full()
            .p_0()
            .px_2()
            .gap_1()
            .when(self.active_tab().is_some(), |toolbar| {
                toolbar.content(
                    div()
                        .max_w(rems(40.).to_pixels(window.rem_size()))
                        .min_w_0()
                        .overflow_hidden()
                        .child(self.render_toolbar_breadcrumb(window, cx)),
                )
            })
            .content(div().flex_1().min_w_2())
            .content(div().h_4().w_px().flex_shrink_0().bg(colors.border))
            .child(
                Button::new("pull")
                    .label(t!("toolbar.pull").to_string())
                    .tooltip(t!("toolbar.pull_tooltip").to_string())
                    .disabled(busy || self.active_tab().is_none())
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                        if let Some(tab) = app.active_tab() {
                            app.run_toolbar_git_operation(
                                tab,
                                t!("commit.pulling").to_string(),
                                vec!["pull".into(), "--ff-only".into()],
                                Some(t!("commit.pull_complete").to_string()),
                                cx,
                            );
                        }
                    })),
            )
            .child(
                Button::new("push")
                    .label(t!("toolbar.push").to_string())
                    .tooltip(t!("toolbar.push_tooltip").to_string())
                    .disabled(busy || self.active_tab().is_none())
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                        if let Some(tab) = app.active_tab() {
                            app.run_toolbar_git_operation(
                                tab,
                                t!("commit.pushing").to_string(),
                                vec!["push".into()],
                                Some(t!("commit.push_complete").to_string()),
                                cx,
                            );
                        }
                    })),
            )
            .child(
                DropdownButton::new("toolbar-branch")
                    .button(
                        Button::new("branch")
                            .label(t!("toolbar.branch").to_string())
                            .small(),
                    )
                    .menu_accessibility_label(t!("navigation.switch_branch").to_string())
                    .dropdown_menu({
                        let app = cx.weak_entity();
                        move |menu, _, menu_cx| {
                            let mut menu = menu;
                            if let Some(tab) = app
                                .update(menu_cx, |app, _| app.active_tab())
                                .ok()
                                .flatten()
                            {
                                let snapshot = tab.read(menu_cx).snapshot.clone();
                                if let Some(snapshot) = snapshot {
                                    for branch in snapshot.branches {
                                        let app = app.clone();
                                        let current = branch == snapshot.branch;
                                        let label = branch.clone();
                                        menu = menu.item(
                                            PopupMenuItem::new(branch).checked(current).on_click(
                                                move |_, _, cx| {
                                                    app.update(cx, |app, cx| {
                                                        app.switch_branch(label.clone(), cx)
                                                    })
                                                    .ok();
                                                },
                                            ),
                                        );
                                    }
                                }
                            }
                            menu
                        }
                    })
                    .disabled(busy || self.active_tab().is_none()),
            )
            .child(
                Button::new("stash")
                    .label(t!("toolbar.stash").to_string())
                    .tooltip(t!("toolbar.stash_tooltip").to_string())
                    .disabled(busy || self.active_tab().is_none())
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                        app.stash_changes(false, cx);
                    })),
            )
            .child(
                Button::new("pop")
                    .label(t!("toolbar.pop").to_string())
                    .tooltip(t!("toolbar.pop_tooltip").to_string())
                    .disabled(busy || self.active_tab().is_none())
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                        app.stash_changes(true, cx);
                    })),
            )
            .child(
                Button::new("header-refresh")
                    .icon(Icon::new(AssetIconName::RefreshCw))
                    .tooltip(t!("common.refresh").to_string())
                    .accessibility_label(t!("common.refresh").to_string())
                    .disabled(busy)
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                        if let Some(tab) = app.active_tab() {
                            app.refresh_tab(tab, cx);
                        }
                    })),
            )
            .content(div().h_4().w_px().bg(colors.border))
            .child(
                Button::new("open")
                    .label(t!("toolbar.open").to_string())
                    .on_click(
                        cx.listener(|app, _: &ClickEvent, window, cx| app.open_picker(window, cx)),
                    ),
            );

        let status = self.active_tab().and_then(|tab| {
            let tab = tab.read(cx);
            tab.error
                .clone()
                .map(|error| (error, colors.danger))
                .or_else(|| tab.notice.clone().map(|notice| (notice, colors.success)))
        });
        let has_repository_tab = self.active_tab().is_some();

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.background)
            .text_color(colors.foreground)
            .track_focus(&self.focus_handle)
            .key_context("GitHunk")
            .on_action(
                cx.listener(|app, _: &OpenRepository, window, cx| app.open_picker(window, cx)),
            )
            .on_action(cx.listener(|app, _: &Refresh, _, cx| {
                if let Some(tab) = app.active_tab() {
                    app.refresh_tab(tab, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &CommitActive, _, cx| app.commit_active(cx)))
            .on_action(cx.listener(|app, _: &CloseDiff, _, cx| {
                let dismissed = app
                    .sidebar_view
                    .update(cx, |view, cx| view.dismiss_context_menu(cx));
                if dismissed {
                    return;
                }
                if app
                    .active_tab()
                    .is_some_and(|tab| tab.read(cx).center_view() == CenterView::Diff)
                {
                    app.show_graph(cx);
                }
            }))
            .on_action(cx.listener(|app, _: &FocusCommitSearch, window, cx| {
                app.focus_commit_search(window, cx)
            }))
            .child(titlebar)
            .when(has_repository_tab, move |this| {
                this.child(
                    div()
                        .debug_selector(|| "app-command-toolbar".into())
                        .h_8()
                        .flex_shrink_0()
                        .bg(colors.sidebar)
                        .child(toolbar),
                )
            })
            .child(if !has_repository_tab {
                let page = match self.active_app_tab().map(|tab| tab.id) {
                    Some(AppTabId::Settings) => {
                        ui::render_settings(self, cx, window).into_any_element()
                    }
                    _ => ui::render_welcome(self, cx, window).into_any_element(),
                };
                if self.log_panel_open {
                    let bottom_panel = self.render_workspace_log_panel(window, cx);
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(div().flex_1().min_h_0().flex().flex_col().child(page))
                        .child(
                            div()
                                .h(rems(ui::LOG_PANEL_DEFAULT_HEIGHT))
                                .flex_shrink_0()
                                .child(bottom_panel),
                        )
                        .into_any_element()
                } else {
                    page
                }
            } else {
                self.workspace_dock.clone().render(self, window, cx)
            })
            .child(
                div()
                    .debug_selector(|| "app-status-bar".into())
                    .h_7()
                    .flex_shrink_0()
                    .px_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .text_xs()
                    .border_t_1()
                    .border_color(colors.border)
                    .bg(colors.sidebar)
                    .child(div().when(has_repository_tab, |left| {
                        let collapsed = self
                            .active_tab()
                            .is_some_and(|tab| tab.read(cx).is_sidebar_collapsed());
                        let label = if collapsed {
                            t!("sidebar.expand").to_string()
                        } else {
                            t!("sidebar.collapse").to_string()
                        };
                        left.debug_selector(|| "status-bar-sidebar-toggle".into())
                            .child(
                                Button::new("status-bar-sidebar-toggle")
                                    .icon(
                                        Icon::new(if collapsed {
                                            AssetIconName::PanelLeftOpen
                                        } else {
                                            AssetIconName::PanelLeftClose
                                        })
                                        .size_3p5(),
                                    )
                                    .xsmall()
                                    .when(collapsed, |button| button.ghost())
                                    .when(!collapsed, |button| button.secondary())
                                    .selected(!collapsed)
                                    .toggled(!collapsed)
                                    .tooltip(label.clone())
                                    .accessibility_label(label)
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        let collapsed = app
                                            .active_tab()
                                            .is_some_and(|tab| tab.read(cx).is_sidebar_collapsed());
                                        app.set_sidebar_collapsed(!collapsed, window, cx);
                                    })),
                            )
                    }))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when_some(status, |right, (message, color)| {
                                let full_message = message.clone();
                                right
                                    .child(
                                        div()
                                            .id("status-bar-status-message")
                                            .debug_selector(|| "status-bar-status-message".into())
                                            .min_w_0()
                                            .truncate()
                                            .text_color(color)
                                            .tooltip(move |window, cx| {
                                                Tooltip::new(full_message.clone()).build(window, cx)
                                            })
                                            .child(message),
                                    )
                                    .child(
                                        div()
                                            .debug_selector(|| "status-bar-dismiss-status".into())
                                            .child(
                                                Button::new("status-bar-dismiss-status")
                                                    .icon(Icon::new(AssetIconName::X).size_3())
                                                    .xsmall()
                                                    .ghost()
                                                    .tooltip(t!("common.dismiss").to_string())
                                                    .accessibility_label(
                                                        t!("common.dismiss").to_string(),
                                                    )
                                                    .on_click(cx.listener(|app, _, _, cx| {
                                                        app.dismiss_active_status(cx)
                                                    })),
                                            ),
                                    )
                            })
                            .child({
                                let open = self.log_panel_open;
                                div()
                                    .debug_selector(|| "status-bar-log-toggle".into())
                                    .child(
                                        Button::new("status-bar-log-toggle")
                                            .icon(Icon::new(AssetIconName::Terminal).size_3p5())
                                            .xsmall()
                                            .when(open, |button| button.secondary())
                                            .when(!open, |button| button.ghost())
                                            .selected(open)
                                            .toggled(open)
                                            .tooltip(t!("log_panel.tooltip").to_string())
                                            .accessibility_label(
                                                t!("log_panel.tooltip").to_string(),
                                            )
                                            .on_click(cx.listener(|app, _, window, cx| {
                                                app.toggle_log_panel(window, cx)
                                            })),
                                    )
                            })
                            .when(has_repository_tab, |right| {
                                right.child(
                                    div()
                                        .debug_selector(|| "status-bar-inspector-toggle".into())
                                        .child({
                                            let collapsed = self.inspector_collapsed;
                                            let label = if collapsed {
                                                t!("inspector.expand").to_string()
                                            } else {
                                                t!("inspector.collapse").to_string()
                                            };
                                            Button::new("status-bar-inspector-toggle")
                                                .icon(
                                                    Icon::new(if collapsed {
                                                        AssetIconName::PanelRightOpen
                                                    } else {
                                                        AssetIconName::PanelRightClose
                                                    })
                                                    .size_3p5(),
                                                )
                                                .xsmall()
                                                .when(collapsed, |button| button.ghost())
                                                .when(!collapsed, |button| button.secondary())
                                                .selected(!collapsed)
                                                .toggled(!collapsed)
                                                .tooltip(label.clone())
                                                .accessibility_label(label)
                                                .on_click(cx.listener(|app, _, window, cx| {
                                                    let collapsed = app.inspector_collapsed;
                                                    app.set_inspector_collapsed(
                                                        !collapsed, window, cx,
                                                    );
                                                }))
                                        }),
                                )
                            }),
                    ),
            )
    }
}

#[cfg(target_os = "macos")]
fn register_system_fonts(cx: &mut App) {
    use std::borrow::Cow;

    use gpui_kit::component::Theme;

    let fonts = [
        "/System/Library/Fonts/Helvetica.ttc",
        "/System/Library/Fonts/Menlo.ttc",
    ]
    .into_iter()
    .filter_map(|path| std::fs::read(path).ok().map(Cow::Owned))
    .collect::<Vec<_>>();
    cx.text_system()
        .add_fonts(fonts)
        .expect("failed to register macOS system fonts");
    Theme::update(cx, |theme| {
        theme.font_family = "Helvetica".into();
        theme.mono_font_family = "Menlo".into();
    });
}

fn default_window_size(visible: Option<gpui_kit::Size<Pixels>>) -> gpui_kit::Size<Pixels> {
    match visible {
        None => size(px(1800.), px(1080.)),
        Some(display) => {
            let max_width = f32::from(display.width);
            let max_height = f32::from(display.height);
            let width = (max_width * 0.92)
                .clamp(1760.0, 2048.0)
                .min(max_width)
                .round();
            let height = (max_height * 0.92)
                .clamp(1060.0, 1240.0)
                .min(max_height)
                .round();
            size(px(width), px(height))
        }
    }
}

fn main() {
    let app_started = Instant::now();
    let (events, receiver) = events::install();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            let _events = events;
            gpui_kit::init(cx);
            #[cfg(target_os = "macos")]
            cx.set_activation_policy(gpui_kit::ActivationPolicy::Regular);
            let startup_settings = AppSettings::load(&settings::default_path());
            i18n::apply(startup_settings.language);
            if let Some(directory) = settings::default_path().parent() {
                let _ = git_core::oplog::enable(directory.join("logs"));
            }
            app_log::install_logger();
            #[cfg(target_os = "macos")]
            register_system_fonts(cx);
            apply_theme(startup_settings.theme, None, cx);
            events::set_action_handler(cx, |action, cx| match action {
                events::AppAction::OpenRepository => cx.dispatch_action(&OpenRepository),
                events::AppAction::Refresh => cx.dispatch_action(&Refresh),
            });
            events::listen(receiver, cx);
            tray::init(cx);
            updater::init(cx, updater::default_check_path());
            let initial_size = default_window_size(
                cx.primary_display()
                    .map(|display| display.visible_bounds().size),
            );
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    initial_size,
                    cx,
                ))),
                window_min_size: Some(size(px(960.), px(640.))),
                ..TitleBar::window_options()
            };
            let mut app_view = None;
            cx.open_window(options, |window, cx| {
                let app = cx.new(|cx| GitHunk::new(window, cx));
                let app_for_drop = app.downgrade();
                let drop_target = drag_drop::install(app.clone(), window, cx, move |paths, cx| {
                    if let Some(app) = app_for_drop.upgrade() {
                        app.update(cx, |app, cx| app.open_repositories(paths.to_vec(), cx));
                    }
                });
                app_view = Some(app);
                let root = cx.new(|cx| gpui_kit::base::Root::new(drop_target, window, cx));
                window.activate_window();
                root
            })
            .expect("failed to open GitHunk window");
            updater::schedule_automatic_check(cx);
            let app = app_view.expect("GitHunk window content was created");
            app_log::timed(
                "app",
                "startup",
                format!(
                    "locale={}, theme={:?}",
                    i18n::current(),
                    startup_settings.theme
                ),
                app_started,
            );
            app.update(cx, |app, cx| app.start_session(cx));
        });
}

#[cfg(test)]
mod tests {
    use review_model::layout_graph;
    use std::collections::HashSet;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use gpui_kit::component::Theme;
    use gpui_kit::component::diff::DiffMode;
    use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
    use gpui_kit::{AppContext, Entity, Focusable, InputEvent, VisualContext};
    use review_model::DiffRow;

    use super::{
        ActiveDiff, AppTab, AppTabId, CommitGraphColumn, GitHunk, RecentRepositories, RepoTab,
        combine_change_diffs, custom_command_result_is_stale, layout_history_graph, rems,
        repository_tab_label, stage_all_changes, unstage_all_changes,
    };
    use crate::custom_commands::CustomCommand;
    use crate::state::repo_tab::CenterView;
    use crate::state::repo_tab::Comparison;
    use crate::state::repo_tab::SidebarGroup;
    use git_core::{
        CommitHistory, FileChange, FileDiff, GitCli, RepoSnapshot, ShellEnvironment,
        load_commit_files, load_history, load_history_page, load_snapshot,
    };

    static NEXT_REPO: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn duplicate_repository_names_include_the_parent_directory() {
        let first = RepoTab::new(1, PathBuf::from("/repos/one/shared"));
        let second = RepoTab::new(2, PathBuf::from("/repos/two/shared"));
        let unique = RepoTab::new(3, PathBuf::from("/repos/one/unique"));
        let duplicates = HashSet::from(["shared".to_string()]);

        assert_eq!(repository_tab_label(&first, &duplicates), "shared (one)");
        assert_eq!(repository_tab_label(&second, &duplicates), "shared (two)");
        assert_eq!(repository_tab_label(&unique, &duplicates), "unique");
    }

    #[test]
    fn directory_diffs_combine_patches_files_and_statistics() {
        let first = FileDiff {
            path: "src/one.rs".into(),
            rows: Arc::new(Vec::new()),
            patch: concat!(
                "diff --git a/src/one.rs b/src/one.rs\n",
                "--- a/src/one.rs\n",
                "+++ b/src/one.rs\n",
                "@@ -1 +1 @@\n",
                "-one\n",
                "+first\n"
            )
            .into(),
            added: 1,
            removed: 1,
            fingerprint: 11,
        };
        let second = FileDiff {
            path: "src/nested/two.rs".into(),
            rows: Arc::new(Vec::new()),
            patch: concat!(
                "diff --git a/src/nested/two.rs b/src/nested/two.rs\n",
                "--- a/src/nested/two.rs\n",
                "+++ b/src/nested/two.rs\n",
                "@@ -0,0 +1,2 @@\n",
                "+two\n",
                "+three\n"
            )
            .into(),
            added: 2,
            removed: 0,
            fingerprint: 22,
        };
        let target = ActiveDiff::Worktree { path: "src".into() };
        let diffs = vec![first, second];
        let (combined, files) =
            combine_change_diffs(&target, diffs.clone()).expect("combine valid file patches");
        assert_eq!(combined.path, Path::new("src"));
        assert_eq!(combined.added, 3);
        assert_eq!(combined.removed, 1);
        assert_eq!(files.len(), 2);
        assert_eq!(
            combined.patch.matches("diff --git").count(),
            2,
            "file patches remain separate"
        );

        let (repeated, _) =
            combine_change_diffs(&target, diffs.clone()).expect("repeat the same combination");
        assert_eq!(combined.fingerprint, repeated.fingerprint);

        let other_target = ActiveDiff::Worktree {
            path: "other".into(),
        };
        let (other, _) =
            combine_change_diffs(&other_target, diffs).expect("combine patch for another target");
        assert_ne!(combined.fingerprint, other.fingerprint);
    }

    struct TestRepo {
        path: PathBuf,
        snapshot: RepoSnapshot,
        history: CommitHistory,
        graph: review_model::GraphLayout,
        commit_files: Vec<FileChange>,
        extra_paths: Vec<PathBuf>,
    }

    impl Drop for TestRepo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
            for path in &self.extra_paths {
                let _ = fs::remove_dir_all(path);
            }
        }
    }

    fn test_repo() -> TestRepo {
        let nonce = NEXT_REPO.fetch_add(1, Ordering::Relaxed);
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock is after the Unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "githunk-ui-{}-{timestamp}-{nonce}",
            std::process::id()
        ));
        fs::create_dir(&path).expect("create test repository");
        let cli = GitCli::default();
        cli.run(&path, &["init", "-b", "main"])
            .expect("initialize test repository");
        fs::write(path.join("notes.txt"), "one\n").expect("write notes");
        fs::write(path.join("README.md"), "readme\n").expect("write readme");
        cli.run(&path, &["add", "."]).expect("stage initial files");
        cli.output(
            &path,
            &[
                "-c",
                "user.name=GitHunk Tests",
                "-c",
                "user.email=githunk@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                "Initial commit",
            ],
            None,
        )
        .expect("create initial commit");
        fs::write(path.join("notes.txt"), "one\ntwo\n").expect("modify notes");
        fs::write(path.join("README.md"), "readme\nupdated\n").expect("modify readme");

        let snapshot = load_snapshot(&path, &cli).expect("load test snapshot");
        let context = snapshot.context.clone();
        let history = load_history(&context, &cli).expect("load test history");
        let graph = layout_graph(history.commits.iter().map(|commit| {
            (
                &commit.oid,
                commit.parents.as_slice(),
                commit.refs.as_slice(),
            )
        }));
        let oid = history.head.expect("test repository has a commit");
        let commit_files = load_commit_files(&context, &cli, oid).expect("load commit files");
        TestRepo {
            path,
            snapshot,
            history,
            graph,
            commit_files,
            extra_paths: Vec::new(),
        }
    }

    fn test_repo_with_parent() -> TestRepo {
        let mut repo = test_repo();
        let cli = GitCli::default();
        fs::write(repo.path.join("notes.txt"), "one\ntwo\nthree\n")
            .expect("write second commit content");
        cli.run(&repo.path, &["add", "notes.txt"])
            .expect("stage second commit");
        cli.output(
            &repo.path,
            &[
                "-c",
                "user.name=GitHunk Tests",
                "-c",
                "user.email=githunk@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                "Second commit",
            ],
            None,
        )
        .expect("create second commit");
        repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload test snapshot");
        let context = repo.snapshot.context.clone();
        repo.history = load_history(&context, &cli).expect("reload test history");
        repo.graph = layout_graph(repo.history.commits.iter().map(|commit| {
            (
                &commit.oid,
                commit.parents.as_slice(),
                commit.refs.as_slice(),
            )
        }));
        let oid = repo.history.head.expect("test repository has HEAD");
        repo.commit_files = load_commit_files(&context, &cli, oid).expect("reload commit files");
        repo
    }

    /// Third commit on top of [`test_repo_with_parent`], touching a file of its
    /// own so dropping or reordering the middle commit applies cleanly.
    fn test_repo_with_three_commits() -> TestRepo {
        let mut repo = test_repo_with_parent();
        let cli = GitCli::default();
        fs::write(repo.path.join("extra.txt"), "extra\n").expect("write third commit content");
        cli.run(&repo.path, &["add", "extra.txt"])
            .expect("stage third commit");
        cli.output(
            &repo.path,
            &[
                "-c",
                "user.name=GitHunk Tests",
                "-c",
                "user.email=githunk@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                "Third commit",
            ],
            None,
        )
        .expect("create third commit");
        reload_test_repo(&mut repo);
        repo
    }

    /// [`test_repo_with_parent`] plus a local bare `origin`, so remote
    /// operations run against a real repository without a network.
    fn test_repo_with_remote() -> TestRepo {
        let mut repo = test_repo_with_parent();
        let cli = GitCli::default();
        let remote = repo.path.with_extension("remote.git");
        let _ = fs::remove_dir_all(&remote);
        cli.run(
            &repo.path,
            &[
                "init",
                "--bare",
                remote.to_str().expect("utf-8 remote path"),
            ],
        )
        .expect("create bare remote");
        cli.run(
            &repo.path,
            &[
                "remote",
                "add",
                "origin",
                remote.to_str().expect("utf-8 remote path"),
            ],
        )
        .expect("add the remote");
        cli.run(&repo.path, &["push", "-u", "origin", "main"])
            .expect("publish main");
        repo.extra_paths.push(remote);
        reload_test_repo(&mut repo);
        repo
    }

    fn remote_of(repo: &TestRepo) -> &std::path::Path {
        repo.extra_paths.last().expect("the test repo has a remote")
    }

    /// Three commits that all edit the same lines, so rewriting the middle one
    /// stops on a conflict exactly like a real repository would.
    fn test_repo_with_conflicting_commits() -> TestRepo {
        let mut repo = test_repo_with_parent();
        let cli = GitCli::default();
        fs::write(repo.path.join("notes.txt"), "one\ntwo\nthree\nfour\n")
            .expect("write third commit content");
        cli.run(&repo.path, &["add", "notes.txt"])
            .expect("stage third commit");
        cli.output(
            &repo.path,
            &[
                "-c",
                "user.name=GitHunk Tests",
                "-c",
                "user.email=githunk@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                "Third commit",
            ],
            None,
        )
        .expect("create third commit");
        reload_test_repo(&mut repo);
        repo
    }

    fn reload_test_repo(repo: &mut TestRepo) {
        let cli = GitCli::default();
        repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload test snapshot");
        let context = repo.snapshot.context.clone();
        repo.history = load_history(&context, &cli).expect("reload test history");
        repo.graph = layout_graph(repo.history.commits.iter().map(|commit| {
            (
                &commit.oid,
                commit.parents.as_slice(),
                commit.refs.as_slice(),
            )
        }));
        let oid = repo.history.head.expect("test repository has HEAD");
        repo.commit_files = load_commit_files(&context, &cli, oid).expect("reload commit files");
    }

    fn test_repo_with_directory_history() -> TestRepo {
        let mut repo = test_repo_with_parent();
        let cli = GitCli::default();
        fs::create_dir_all(repo.path.join("src/nested")).expect("create nested source directory");
        fs::write(repo.path.join("src/one.rs"), "one\n").expect("write first source file");
        fs::write(repo.path.join("src/nested/two.rs"), "two\n").expect("write second source file");
        cli.run(&repo.path, &["add", "."])
            .expect("stage source directory");
        cli.output(
            &repo.path,
            &[
                "-c",
                "user.name=GitHunk Tests",
                "-c",
                "user.email=githunk@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                "Add source directory",
            ],
            None,
        )
        .expect("create source directory commit");
        repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload source snapshot");
        let context = repo.snapshot.context.clone();
        repo.history = load_history(&context, &cli).expect("reload source history");
        repo.graph = layout_graph(repo.history.commits.iter().map(|commit| {
            (
                &commit.oid,
                commit.parents.as_slice(),
                commit.refs.as_slice(),
            )
        }));
        let oid = repo.history.head.expect("source repository has HEAD");
        repo.commit_files = load_commit_files(&context, &cli, oid).expect("reload source files");
        repo
    }

    fn unborn_repo() -> PathBuf {
        let nonce = NEXT_REPO.fetch_add(1, Ordering::Relaxed);
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock is after the Unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "githunk-unborn-ui-{}-{timestamp}-{nonce}",
            std::process::id()
        ));
        fs::create_dir(&path).expect("create unborn test repository");
        let cli = GitCli::default();
        cli.run(&path, &["init", "-q", "-b", "main"])
            .expect("initialize unborn test repository");
        fs::write(path.join("first.txt"), "first\n").expect("write first file");
        cli.run(&path, &["add", "first.txt"])
            .expect("stage first file");
        path
    }

    fn sidebar_repo() -> TestRepo {
        let mut repo = test_repo();
        let cli = GitCli::default();
        cli.run(&repo.path, &["branch", "feature/review"])
            .expect("create sidebar local branch");
        cli.run(&repo.path, &["tag", "v1.0.0"])
            .expect("create sidebar tag");
        cli.run(
            &repo.path,
            &["update-ref", "refs/remotes/origin/main", "HEAD"],
        )
        .expect("create sidebar remote branch");
        cli.run(
            &repo.path,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/main",
            ],
        )
        .expect("create sidebar symbolic remote HEAD");
        cli.run(&repo.path, &["stash", "push", "-m", "WIP sidebar refs"])
            .expect("create sidebar stash");
        repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload sidebar snapshot");
        repo
    }

    fn many_branch_repo() -> TestRepo {
        let mut repo = test_repo();
        let cli = GitCli::default();
        for index in 0..40 {
            cli.run(
                &repo.path,
                &["branch", &format!("feature/branch-{index:02}")],
            )
            .expect("create many local branches");
        }
        repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload many-branch snapshot");
        repo
    }

    fn submodule_repo() -> TestRepo {
        let mut repo = test_repo();
        let cli = GitCli::default();
        let nonce = NEXT_REPO.fetch_add(1, Ordering::Relaxed);
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock is after the Unix epoch")
            .as_nanos();
        let module = std::env::temp_dir().join(format!(
            "githunk-ui-module-{}-{timestamp}-{nonce}",
            std::process::id()
        ));
        fs::create_dir(&module).expect("create module repository");
        cli.run(&module, &["init", "-b", "main"])
            .expect("initialize module repository");
        fs::write(module.join("module.txt"), "module\n").expect("write module file");
        cli.run(&module, &["add", "."]).expect("stage module file");
        cli.output(
            &module,
            &[
                "-c",
                "user.name=GitHunk Tests",
                "-c",
                "user.email=githunk@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                "Module commit",
            ],
            None,
        )
        .expect("create module commit");
        let module_path = module.to_string_lossy().into_owned();
        cli.run(
            &repo.path,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                module_path.as_str(),
                "vendor/lib",
            ],
        )
        .expect("add submodule");
        repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload submodule snapshot");
        repo.extra_paths.push(module);
        repo
    }

    fn search_repo() -> TestRepo {
        let mut repo = test_repo();
        let cli = GitCli::default();
        let commits = [
            ("notes.txt", "one\ntwo\nthree\n", "Add graph search"),
            (
                "notes.txt",
                "one\ntwo\nthree\nfour\n",
                "Improve graph lanes",
            ),
            ("README.md", "readme\ngraph colors\n", "Review graph colors"),
        ];
        for (path, content, message) in commits {
            fs::write(repo.path.join(path), content).expect("write search fixture");
            cli.run(&repo.path, &["add", "."])
                .expect("stage search fixture");
            cli.output(
                &repo.path,
                &[
                    "-c",
                    "user.name=GitHunk Tests",
                    "-c",
                    "user.email=githunk@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-m",
                    message,
                ],
                None,
            )
            .expect("create search fixture commit");
        }
        for index in 0..12 {
            fs::write(
                repo.path.join("notes.txt"),
                format!("one\ntwo\nrow-{index}\n"),
            )
            .expect("write search fixture row");
            cli.run(&repo.path, &["add", "."])
                .expect("stage search fixture row");
            cli.output(
                &repo.path,
                &[
                    "-c",
                    "user.name=GitHunk Tests",
                    "-c",
                    "user.email=githunk@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-m",
                    &format!("Refine commit row {index}"),
                ],
                None,
            )
            .expect("create search fixture row commit");
        }
        repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload search snapshot");
        let context = repo.snapshot.context.clone();
        repo.history = load_history(&context, &cli).expect("reload search history");
        repo.graph = layout_graph(repo.history.commits.iter().map(|commit| {
            (
                &commit.oid,
                commit.parents.as_slice(),
                commit.refs.as_slice(),
            )
        }));
        let oid = repo.history.head.expect("search repository has a commit");
        repo.commit_files = load_commit_files(&context, &cli, oid).expect("load search files");
        repo
    }

    /// A repository with enough history for a sidebar jump to scroll, plus an
    /// old branch, an old annotated tag and a stash to jump to.
    fn sidebar_jump_repo() -> TestRepo {
        let mut repo = test_repo();
        let cli = GitCli::default();
        for (key, value) in [
            ("user.name", "GitHunk Tests"),
            ("user.email", "githunk@example.invalid"),
            ("commit.gpgsign", "false"),
        ] {
            cli.run(&repo.path, &["config", key, value])
                .expect("configure jump fixture");
        }
        // `test_repo` leaves the worktree dirty; stashing it gives the sidebar
        // a stash row to jump to.
        cli.run(&repo.path, &["stash", "push", "-m", "jump stash"])
            .expect("stash the dirty fixture");
        for index in 0..30 {
            fs::write(
                repo.path.join("notes.txt"),
                format!("one\ntwo\njump-{index}\n"),
            )
            .expect("write jump fixture row");
            cli.run(&repo.path, &["add", "."])
                .expect("stage jump fixture row");
            cli.output(
                &repo.path,
                &["commit", "-m", &format!("Jump commit {index}")],
                None,
            )
            .expect("create jump fixture commit");
        }
        cli.run(&repo.path, &["branch", "old-line", "HEAD~27"])
            .expect("branch at an old commit");
        cli.run(
            &repo.path,
            &["tag", "-a", "v-early", "-m", "early release", "HEAD~26"],
        )
        .expect("tag an old commit");
        repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload jump snapshot");
        let context = repo.snapshot.context.clone();
        repo.history = load_history(&context, &cli).expect("reload jump history");
        repo.graph = layout_graph(repo.history.commits.iter().map(|commit| {
            (
                &commit.oid,
                commit.parents.as_slice(),
                commit.refs.as_slice(),
            )
        }));
        let oid = repo.history.head.expect("jump repository has a commit");
        repo.commit_files = load_commit_files(&context, &cli, oid).expect("load jump files");
        repo
    }

    fn author_filter_repo() -> TestRepo {
        let mut repo = test_repo();
        let cli = GitCli::default();
        fs::create_dir_all(repo.path.join("src")).expect("create author fixture directory");
        for (name, email, message) in [
            ("Alice", "alice@example.invalid", "Alice review"),
            ("Bob", "bob@example.invalid", "Bob review"),
        ] {
            fs::write(
                repo.path.join("src/lib.rs"),
                format!("pub const AUTHOR: &str = \"{name}\";\n"),
            )
            .expect("write author fixture source");
            fs::write(repo.path.join("notes.txt"), format!("{message}\n"))
                .expect("write author fixture");
            cli.run(&repo.path, &["add", "."])
                .expect("stage author fixture");
            cli.output(
                &repo.path,
                &[
                    "-c",
                    &format!("user.name={name}"),
                    "-c",
                    &format!("user.email={email}"),
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-m",
                    message,
                ],
                None,
            )
            .expect("create author fixture commit");
        }
        repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload author snapshot");
        let context = repo.snapshot.context.clone();
        repo.history = load_history(&context, &cli).expect("reload author history");
        repo.graph = layout_graph(repo.history.commits.iter().map(|commit| {
            (
                &commit.oid,
                commit.parents.as_slice(),
                commit.refs.as_slice(),
            )
        }));
        repo.commit_files.clear();
        repo
    }

    fn replace_search_input(cx: &mut gpui_kit::VisualTestContext, query: &str) {
        #[cfg(target_os = "macos")]
        cx.simulate_keystrokes("cmd-a backspace");
        #[cfg(not(target_os = "macos"))]
        cx.simulate_keystrokes("ctrl-a backspace");
        cx.simulate_input(query);
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn focus_commit_search_shortcut(cx: &mut gpui_kit::VisualTestContext) {
        #[cfg(target_os = "macos")]
        cx.simulate_keystrokes("cmd-f");
        #[cfg(not(target_os = "macos"))]
        cx.simulate_keystrokes("ctrl-f");
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn mount_repo<'a>(
        cx: &'a mut gpui_kit::TestAppContext,
        repo: &TestRepo,
    ) -> (Entity<GitHunk>, &'a mut gpui_kit::VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        });
        let path = repo.path.clone();
        let snapshot = repo.snapshot.clone();
        let history = repo.history.clone();
        let graph = repo.graph.clone();
        let commit_files = repo.commit_files.clone();
        let oid = history.head;
        let (app, cx) = cx.add_window_view(move |window, cx| {
            let mut app = GitHunk::new(window, cx);
            let tab = cx.new(|_| RepoTab::new(1, path));
            tab.update(cx, |tab, cx| {
                tab.apply_snapshot(snapshot);
                tab.apply_history(history, graph);
                if let Some(oid) = oid {
                    tab.apply_commit_files(oid, commit_files);
                }
                cx.notify();
            });
            app.tabs.push(AppTab::repository(1, tab.clone()));
            app.active_tab = Some(0);
            app.sync_file_tree(cx);
            app.sync_commit_file_tree(cx);
            app
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        (app, cx)
    }

    fn mount_repo_with_root<'a>(
        cx: &'a mut gpui_kit::TestAppContext,
        repo: &TestRepo,
    ) -> (Entity<GitHunk>, &'a mut gpui_kit::VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        });
        let path = repo.path.clone();
        let snapshot = repo.snapshot.clone();
        let history = repo.history.clone();
        let graph = repo.graph.clone();
        let commit_files = repo.commit_files.clone();
        let oid = history.head;
        let mut built = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let app = cx.new(|cx| GitHunk::new(window, cx));
            let tab = cx.new(|_| RepoTab::new(1, path));
            tab.update(cx, |tab, cx| {
                tab.apply_snapshot(snapshot);
                tab.apply_history(history, graph);
                if let Some(oid) = oid {
                    tab.apply_commit_files(oid, commit_files);
                }
                cx.notify();
            });
            app.update(cx, |app, cx| {
                app.tabs.push(AppTab::repository(1, tab.clone()));
                app.active_tab = Some(0);
                app.sync_file_tree(cx);
                app.sync_commit_file_tree(cx);
            });
            built = Some(app.clone());
            gpui_kit::base::Root::new(app, window, cx)
        });
        let app = built.expect("window builder creates the app entity");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        (app, cx)
    }

    fn run_startup_repository_load(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo();
        let repo_path = fs::canonicalize(&repo.path).expect("canonical startup repository");
        cx.update(|cx| {
            gpui_kit::init(cx);
            Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        });
        let (app, cx) = cx.add_window_view(GitHunk::new);
        let record_path = std::env::temp_dir().join(format!(
            "githunk-startup-recent-{}-{}.json",
            std::process::id(),
            NEXT_REPO.fetch_add(1, Ordering::Relaxed)
        ));
        app.update(cx, |app, cx| {
            app.recent_repositories_path = Some(record_path.clone());
            app.open_repository(repo.path.clone(), cx);
        });
        // The load paints the tab from the refs and only then reads the
        // working tree, so it takes two rounds of the executor to settle.
        cx.run_until_parked();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.tabs.len(), 1);
            let tab = app.active_tab().expect("startup repository tab");
            let tab = tab.read(cx);
            assert!(tab.snapshot.is_some());
            assert!(
                tab.history()
                    .is_some_and(|history| !history.commits.is_empty())
            );
            // The fixture is smaller than the first page, so the page already
            // is the complete history and the load session must be closed
            // without a second full walk.
            assert!(!tab.history_loading());
        });
        let saved = RecentRepositories::load(&record_path);
        assert!(saved.paths().contains(&repo_path));
        fs::remove_file(record_path).expect("remove startup recent repository record");
    }

    fn run_recent_repository_restore(cx: &mut gpui_kit::TestAppContext) {
        let first = test_repo();
        let second = test_repo();
        let first_path = fs::canonicalize(&first.path).expect("canonical first repository");
        let second_path = fs::canonicalize(&second.path).expect("canonical second repository");
        let missing = std::env::temp_dir().join(format!(
            "githunk-missing-repo-{}-{}",
            std::process::id(),
            NEXT_REPO.fetch_add(1, Ordering::Relaxed)
        ));
        let record_path = std::env::temp_dir().join(format!(
            "githunk-restore-recent-{}-{}.json",
            std::process::id(),
            NEXT_REPO.fetch_add(1, Ordering::Relaxed)
        ));
        let mut record = RecentRepositories::default();
        record.record(&first_path);
        record.record(&second_path);
        record.record(&missing);
        record.set_active(&first_path);
        crate::recent_repositories::save(&record_path, &record)
            .expect("save recent repository fixture");

        cx.update(|cx| {
            gpui_kit::init(cx);
            Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        });
        let (app, cx) = cx.add_window_view(GitHunk::new);
        app.update(cx, |app, cx| {
            app.recent_repositories_path = Some(record_path.clone());
            app.recent_repositories = RecentRepositories::load(&record_path);
            app.restore_repositories(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));

        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.repository_tabs().count(), 2);
            let active = app.active_tab().expect("restored active repository");
            assert_eq!(active.read(cx).active_worktree, first_path);
        });
        let saved = RecentRepositories::load(&record_path);
        assert!(!saved.paths().contains(&missing));
        assert!(saved.paths().contains(&first_path));
        assert!(saved.paths().contains(&second_path));
        assert_eq!(saved.paths().last(), Some(&first_path));
        fs::remove_file(record_path).expect("remove restored repository record");
    }

    fn width(cx: &mut gpui_kit::VisualTestContext, selector: &'static str) -> f32 {
        f32::from(
            cx.debug_bounds(selector)
                .expect("workspace column is laid out")
                .size
                .width,
        )
    }

    fn with_app<R>(
        cx: &mut gpui_kit::VisualTestContext,
        read: impl FnOnce(&gpui_kit::App) -> R,
    ) -> R {
        cx.update(|_, cx| read(cx))
    }

    fn sidebar_header(tab_id: u64, group: &str) -> gpui_kit::ElementId {
        gpui_kit::ElementId::NamedInteger(format!("sidebar-header-{group}").into(), tab_id)
    }

    fn rail_sidebar_id(id: gpui_kit::ElementId) -> gpui_kit::ElementId {
        match id {
            gpui_kit::ElementId::Name(name) => {
                gpui_kit::ElementId::Name(format!("sidebar-rail:{name}").into())
            }
            gpui_kit::ElementId::NamedInteger(name, value) => {
                gpui_kit::ElementId::Name(format!("sidebar-rail:{name}:{value}").into())
            }
            id => gpui_kit::ElementId::Name(format!("sidebar-rail:{id:?}").into()),
        }
    }

    fn element_exists(cx: &mut gpui_kit::VisualTestContext, id: gpui_kit::ElementId) -> bool {
        cx.update(|window, _| window.try_find(id).is_some())
    }

    fn drag(
        cx: &mut gpui_kit::VisualTestContext,
        from: gpui_kit::Point<gpui_kit::Pixels>,
        delta: gpui_kit::Pixels,
    ) {
        let to = gpui_kit::point(from.x + delta, from.y);
        cx.update(|window, cx| window.drag(from, to, cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn run_sidebar_collapse_and_expand(cx: &mut gpui_kit::TestAppContext) {
        let repo = sidebar_repo();
        let (app, cx) = mount_repo(cx, &repo);
        let sidebar_before = width(cx, "workspace-sidebar");
        let tab_id = with_app(cx, |cx| {
            app.read(cx).active_tab().expect("sidebar tab").read(cx).id
        });
        let expanded_header =
            cx.update(|window, _| window.find(sidebar_header(tab_id, "Tags")).bounds());
        let header_inset_before = expanded_header.origin.x;
        let header_height_before = expanded_header.size.height;
        let center_before = width(cx, "workspace-center");

        cx.update(|window, cx| {
            window.click("status-bar-sidebar-toggle", cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let rem_size = cx.update(|window, _| window.rem_size());
        let rail_width = f32::from(rems(crate::SIDEBAR_RAIL_WIDTH).to_pixels(rem_size));
        assert_eq!(width(cx, "workspace-sidebar"), rail_width);
        let collapsed_header =
            cx.update(|window, _| window.find(sidebar_header(tab_id, "Tags")).bounds());
        assert_eq!(collapsed_header.origin.x, header_inset_before);
        assert_eq!(collapsed_header.size.height, header_height_before);
        assert!(
            (width(cx, "workspace-center") - center_before - sidebar_before + rail_width).abs()
                < 1.0
        );
        for group in [
            "Tags",
            "Stashes",
            "Remote",
            "Local",
            "Worktrees",
            "Submodules",
        ] {
            assert!(element_exists(cx, sidebar_header(tab_id, group)));
        }
        with_app(cx, |cx| {
            assert!(
                app.read(cx)
                    .active_tab()
                    .expect("sidebar tab")
                    .read(cx)
                    .is_sidebar_collapsed()
            );
        });

        let tags_entry = rail_sidebar_id(gpui_kit::ElementId::Name(
            format!("sidebar-entry-{tab_id}-Tags-v1.0.0").into(),
        ));

        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Tags"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let flyout = cx
            .debug_bounds("workspace-sidebar-group-flyout")
            .expect("group flyout is laid out");
        assert!(flyout.size.width > gpui_kit::px(0.));
        assert!(flyout.size.height > gpui_kit::px(0.));
        let toolbar = cx
            .debug_bounds("app-command-toolbar")
            .expect("command toolbar is laid out");
        let statusbar = cx
            .debug_bounds("app-status-bar")
            .expect("status bar is laid out");
        assert!(
            flyout.top() >= toolbar.bottom(),
            "flyout top {:?} must not rise above the workspace top {:?}",
            flyout.top(),
            toolbar.bottom()
        );
        assert!(
            flyout.bottom() <= statusbar.top(),
            "flyout bottom {:?} must not sink below the status bar top {:?}",
            flyout.bottom(),
            statusbar.top()
        );
        assert_eq!(width(cx, "workspace-sidebar"), rail_width);
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().expect("sidebar tab").read(cx);
            assert!(tab.is_sidebar_collapsed());
            assert_eq!(
                tab.is_sidebar_group_collapsed(SidebarGroup::Tags),
                SidebarGroup::Tags.collapsed_by_default(),
            );
        });
        cx.update(|window, _| {
            let entry = window.find(tags_entry.clone());
            assert!(entry.visible(), "the tags flyout shows its entries");
        });

        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Tags"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("workspace-sidebar-group-flyout").is_none());

        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Stashes"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("workspace-sidebar-group-flyout").is_some());
        assert_eq!(width(cx, "workspace-sidebar"), rail_width);
        assert!(!element_exists(cx, tags_entry));
        let stash_ref = with_app(cx, |cx| {
            app.read(cx)
                .active_tab()
                .expect("sidebar tab")
                .read(cx)
                .snapshot
                .as_ref()
                .expect("sidebar snapshot")
                .stashes[0]
                .reference
                .clone()
        });
        let stash_entry = rail_sidebar_id(gpui_kit::ElementId::Name(
            format!("sidebar-entry-{tab_id}-Stashes-{stash_ref}").into(),
        ));
        cx.update(|window, _| {
            assert!(window.find(stash_entry).visible());
        });
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().expect("sidebar tab").read(cx);
            assert!(tab.is_sidebar_collapsed());
            assert_eq!(
                tab.is_sidebar_group_collapsed(SidebarGroup::Tags),
                SidebarGroup::Tags.collapsed_by_default(),
            );
            assert_eq!(
                tab.is_sidebar_group_collapsed(SidebarGroup::Stashes),
                SidebarGroup::Stashes.collapsed_by_default(),
            );
        });

        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Tags"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("workspace-sidebar-group-flyout").is_some());
        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Tags"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("workspace-sidebar-group-flyout").is_none());
        assert_eq!(width(cx, "workspace-sidebar"), rail_width);

        // The topmost group's flyout must be snapped below the command toolbar
        // even though its anchor sits near the top of the rail.
        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Local"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let top_flyout = cx
            .debug_bounds("workspace-sidebar-group-flyout")
            .expect("top group flyout is laid out");
        let toolbar = cx
            .debug_bounds("app-command-toolbar")
            .expect("command toolbar is laid out");
        let statusbar = cx
            .debug_bounds("app-status-bar")
            .expect("status bar is laid out");
        assert!(
            top_flyout.top() >= toolbar.bottom(),
            "top group flyout {:?} must stay below toolbar {:?}",
            top_flyout,
            toolbar
        );
        assert!(
            top_flyout.bottom() <= statusbar.top(),
            "top group flyout {:?} must stay above status bar {:?}",
            top_flyout,
            statusbar
        );
        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Local"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        // A lower group's flyout must be lifted above the status bar even
        // though its anchor sits near the bottom of the rail.
        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Worktrees"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let bottom_flyout = cx
            .debug_bounds("workspace-sidebar-group-flyout")
            .expect("bottom group flyout is laid out");
        let toolbar = cx
            .debug_bounds("app-command-toolbar")
            .expect("command toolbar is laid out");
        let statusbar = cx
            .debug_bounds("app-status-bar")
            .expect("status bar is laid out");
        assert!(
            bottom_flyout.top() >= toolbar.bottom(),
            "bottom group flyout {:?} must stay below toolbar {:?}",
            bottom_flyout,
            toolbar
        );
        assert!(
            bottom_flyout.bottom() <= statusbar.top(),
            "bottom group flyout {:?} must stay above status bar {:?}",
            bottom_flyout,
            statusbar
        );

        cx.update(|window, cx| window.click("status-bar-sidebar-toggle", cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("workspace-sidebar-popover").is_none());
        assert!(cx.debug_bounds("workspace-sidebar-overlay").is_none());
        assert!(cx.debug_bounds("workspace-sidebar-collapsed").is_none());
        assert_eq!(width(cx, "workspace-sidebar"), sidebar_before);
        assert_eq!(width(cx, "workspace-center"), center_before);
        assert!(element_exists(cx, "status-bar-sidebar-toggle".into()));
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().expect("sidebar tab").read(cx);
            assert!(!tab.is_sidebar_collapsed());
            for group in [
                SidebarGroup::Local,
                SidebarGroup::Remote,
                SidebarGroup::Stashes,
                SidebarGroup::Tags,
                SidebarGroup::Worktrees,
                SidebarGroup::Submodules,
            ] {
                assert_eq!(
                    tab.is_sidebar_group_collapsed(group),
                    group.collapsed_by_default(),
                );
            }
        });

        cx.update(|window, cx| {
            window.click("status-bar-sidebar-toggle", cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert_eq!(width(cx, "workspace-sidebar"), rail_width);
        assert!(cx.debug_bounds("workspace-sidebar-collapsed").is_some());
        assert!(element_exists(cx, "status-bar-sidebar-toggle".into()));
        with_app(cx, |cx| {
            assert!(
                app.read(cx)
                    .active_tab()
                    .expect("sidebar tab")
                    .read(cx)
                    .is_sidebar_collapsed()
            );
        });
    }

    #[test]
    fn sidebar_collapses_to_a_rail_and_expands_without_losing_state() {
        with_test_context(
            "sidebar_collapses_to_a_rail_and_expands_without_losing_state",
            run_sidebar_collapse_and_expand,
        );
    }

    fn run_rail_flyout_grows_with_the_workspace(cx: &mut gpui_kit::TestAppContext) {
        let repo = many_branch_repo();
        let (app, cx) = mount_repo(cx, &repo);
        let tab_id = with_app(cx, |cx| {
            app.read(cx).active_tab().expect("sidebar tab").read(cx).id
        });
        cx.update(|window, cx| {
            window.click("status-bar-sidebar-toggle", cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Local"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let flyout = cx
            .debug_bounds("workspace-sidebar-group-flyout")
            .expect("group flyout is laid out");
        let rem_size = cx.update(|window, _| window.rem_size());
        let row_height = rems(crate::ui::sidebar::ROW_HEIGHT).to_pixels(rem_size);
        assert!(
            flyout.size.height > row_height * 12.,
            "a 40-branch group must outgrow the old 12-row cap, got {:?}",
            flyout.size.height
        );
        let toolbar = cx
            .debug_bounds("app-command-toolbar")
            .expect("command toolbar is laid out");
        let statusbar = cx
            .debug_bounds("app-status-bar")
            .expect("status bar is laid out");
        assert!(
            flyout.top() >= toolbar.bottom(),
            "flyout top {:?} must stay below the toolbar bottom {:?}",
            flyout.top(),
            toolbar.bottom()
        );
        assert!(
            flyout.bottom() <= statusbar.top(),
            "flyout bottom {:?} must stay above the status bar top {:?}",
            flyout.bottom(),
            statusbar.top()
        );
        // `workspace-sidebar-group-flyout` is the body inside the popover
        // surface, so its bounds sit 0.75rem inside the visible edge.
        let surface_padding = rems(0.75).to_pixels(rem_size);
        assert!(
            (flyout.top() - surface_padding - toolbar.bottom()).abs() < gpui_kit::px(1.),
            "flyout surface top {:?} should meet the toolbar bottom {:?}",
            flyout.top() - surface_padding,
            toolbar.bottom()
        );
        assert!(
            (statusbar.top() - flyout.bottom() - surface_padding).abs() < gpui_kit::px(1.),
            "flyout surface bottom {:?} should meet the status bar top {:?}",
            flyout.bottom() + surface_padding,
            statusbar.top()
        );
    }

    #[test]
    fn rail_flyout_grows_with_the_workspace() {
        with_test_context(
            "rail_flyout_grows_with_the_workspace",
            run_rail_flyout_grows_with_the_workspace,
        );
    }

    fn run_sidebar_drag_collapses_to_the_rail(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo();
        let (app, cx) = mount_repo(cx, &repo);
        let rem_size = cx.update(|window, _| window.rem_size());
        let rail_width = f32::from(rems(crate::SIDEBAR_RAIL_WIDTH).to_pixels(rem_size));
        let dragged_width =
            f32::from(rems(crate::SIDEBAR_COLLAPSE_THRESHOLD - 0.25).to_pixels(rem_size));
        let sidebar = cx
            .debug_bounds("workspace-sidebar")
            .expect("sidebar laid out");

        let seam = gpui_kit::point(sidebar.right() - gpui_kit::px(1.), sidebar.center().y);
        drag(
            cx,
            seam,
            gpui_kit::px(dragged_width) - seam.x + sidebar.left(),
        );
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert_eq!(width(cx, "workspace-sidebar"), rail_width);
        assert!(cx.debug_bounds("workspace-sidebar-collapsed").is_some());
        assert!(element_exists(cx, "status-bar-sidebar-toggle".into()));
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().expect("sidebar tab").read(cx);
            assert!(tab.is_sidebar_collapsed());
        });
    }

    #[test]
    fn sidebar_drag_collapses_to_the_rail() {
        with_test_context(
            "sidebar_drag_collapses_to_the_rail",
            run_sidebar_drag_collapses_to_the_rail,
        );
    }

    fn run_sidebar_drag_expands_from_the_rail(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo();
        let (app, cx) = mount_repo(cx, &repo);
        let rem_size = cx.update(|window, _| window.rem_size());
        cx.update(|window, cx| {
            window.click("status-bar-sidebar-toggle", cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let rail_width = f32::from(rems(crate::SIDEBAR_RAIL_WIDTH).to_pixels(rem_size));
        assert_eq!(width(cx, "workspace-sidebar"), rail_width);
        let rail = cx.debug_bounds("workspace-sidebar").expect("rail laid out");

        let dragged_width = f32::from(rems(3.).to_pixels(rem_size));
        let rail_seam = gpui_kit::point(rail.right() - gpui_kit::px(1.), rail.center().y);
        drag(cx, rail_seam, gpui_kit::px(dragged_width + 1.0));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        // The rail plus the drag lands below the minimum expanded width, so
        // expanding snaps to that minimum and remembers it.
        let expanded_width = f32::from(rems(crate::SIDEBAR_MIN_EXPANDED_WIDTH).to_pixels(rem_size));
        assert!((width(cx, "workspace-sidebar") - expanded_width).abs() < 1.0);
        assert!(cx.debug_bounds("workspace-sidebar-collapsed").is_none());
        assert!(element_exists(cx, "status-bar-sidebar-toggle".into()));
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(f32::from(app.sidebar_expanded_width), expanded_width);
            let tab = app.active_tab().expect("sidebar tab").read(cx);
            assert!(!tab.is_sidebar_collapsed());
        });

        cx.update(|window, cx| {
            window.click("status-bar-sidebar-toggle", cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert_eq!(width(cx, "workspace-sidebar"), rail_width);
        cx.update(|window, cx| window.click("status-bar-sidebar-toggle", cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!((width(cx, "workspace-sidebar") - expanded_width).abs() < 1.0);
    }

    #[test]
    fn sidebar_drag_expands_from_the_rail() {
        with_test_context(
            "sidebar_drag_expands_from_the_rail",
            run_sidebar_drag_expands_from_the_rail,
        );
    }

    fn run_sidebar_rail_appears_while_dragging(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo();
        let (app, cx) = mount_repo(cx, &repo);
        let rem_size = cx.update(|window, _| window.rem_size());
        let dragged_width = f32::from(rems(2.5).to_pixels(rem_size));
        let sidebar = cx
            .debug_bounds("workspace-sidebar")
            .expect("sidebar laid out");
        let origin = gpui_kit::point(sidebar.right() - gpui_kit::px(1.), sidebar.center().y);
        let released = gpui_kit::point(sidebar.left() + gpui_kit::px(dragged_width), origin.y);
        cx.update(|window, cx| {
            let modifiers = window.modifiers();
            window.render_frame(cx);
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: origin,
                    pressed_button: None,
                    modifiers,
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            window.dispatch_event(
                gpui_kit::MouseDownEvent {
                    position: origin,
                    modifiers,
                    button: gpui_kit::MouseButton::Left,
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            // The move that starts the drag is consumed by drag initiation, so
            // a second move reaches the resize listener while the button is held.
            for _ in 0..2 {
                window.dispatch_event(
                    gpui_kit::MouseMoveEvent {
                        position: released,
                        pressed_button: Some(gpui_kit::MouseButton::Left),
                        modifiers,
                    }
                    .to_platform_input(),
                    cx,
                );
                window.render_frame(cx);
            }
        });
        // The drag is live: the rail replaces the sidebar before release,
        // while the tab still reports the committed expanded state.
        let during = width(cx, "workspace-sidebar");
        assert!((during - dragged_width).abs() < 1.0);
        assert!(cx.debug_bounds("workspace-sidebar-collapsed").is_some());
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().expect("sidebar tab").read(cx);
            assert!(!tab.is_sidebar_collapsed());
        });

        cx.simulate_mouse_up(
            released,
            gpui_kit::MouseButton::Left,
            gpui_kit::Modifiers::default(),
        );
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let rail_width = f32::from(rems(crate::SIDEBAR_RAIL_WIDTH).to_pixels(rem_size));
        assert_eq!(width(cx, "workspace-sidebar"), rail_width);
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().expect("sidebar tab").read(cx);
            assert!(tab.is_sidebar_collapsed());
        });
    }

    #[test]
    fn sidebar_rail_appears_while_dragging() {
        with_test_context(
            "sidebar_rail_appears_while_dragging",
            run_sidebar_rail_appears_while_dragging,
        );
    }

    fn run_sidebar_intermediate_drag_stays_expanded(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo();
        let (app, cx) = mount_repo(cx, &repo);
        let rem_size = cx.update(|window, _| window.rem_size());
        let dragged_width = f32::from(rems(9.).to_pixels(rem_size));
        let sidebar = cx
            .debug_bounds("workspace-sidebar")
            .expect("sidebar laid out");

        let seam = gpui_kit::point(sidebar.right() - gpui_kit::px(1.), sidebar.center().y);
        drag(
            cx,
            seam,
            gpui_kit::px(dragged_width) - seam.x + sidebar.left(),
        );
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert!((width(cx, "workspace-sidebar") - dragged_width).abs() < 1.0);
        assert!(cx.debug_bounds("workspace-sidebar-collapsed").is_none());
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().expect("sidebar tab").read(cx);
            assert!(!tab.is_sidebar_collapsed());
        });
    }

    #[test]
    fn sidebar_intermediate_drag_stays_expanded() {
        with_test_context(
            "sidebar_intermediate_drag_stays_expanded",
            run_sidebar_intermediate_drag_stays_expanded,
        );
    }

    fn run_three_column_dragging_only_resizes_the_adjacent_column(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let repo = test_repo();
        let (_, cx) = mount_repo(cx, &repo);
        let sidebar_before = width(cx, "workspace-sidebar");
        let center_before = width(cx, "workspace-center");
        let inspector_before = width(cx, "workspace-inspector");
        let sidebar = cx.debug_bounds("workspace-sidebar").unwrap();
        let sidebar_seam = gpui_kit::point(sidebar.right() - gpui_kit::px(1.), sidebar.center().y);
        drag(cx, sidebar_seam, gpui_kit::px(41.0));
        assert!((width(cx, "workspace-sidebar") - sidebar_before - 40.0).abs() < 1.0);
        assert!((width(cx, "workspace-center") - center_before + 40.0).abs() < 1.0);
        assert!((width(cx, "workspace-inspector") - inspector_before).abs() < 1.0);

        let sidebar_after_left_drag = width(cx, "workspace-sidebar");
        let center_after_left_drag = width(cx, "workspace-center");
        let inspector = cx.debug_bounds("workspace-inspector").unwrap();
        drag(cx, inspector.left_center(), gpui_kit::px(-30.0));
        assert!((width(cx, "workspace-sidebar") - sidebar_after_left_drag).abs() < 1.0);
        assert!(
            (width(cx, "workspace-center") - center_after_left_drag + 30.0).abs() < 1.0,
            "center before={center_after_left_drag}, after={}, inspector before={inspector_before}, after={}",
            width(cx, "workspace-center"),
            width(cx, "workspace-inspector")
        );
        let inspector_after_right_drag = width(cx, "workspace-inspector");
        assert!(
            (inspector_after_right_drag - inspector_before - 30.0).abs() < 1.0,
            "inspector before={inspector_before}, after={inspector_after_right_drag}"
        );

        let sidebar = cx.debug_bounds("workspace-sidebar").unwrap();
        let sidebar_seam = gpui_kit::point(sidebar.right() - gpui_kit::px(1.), sidebar.center().y);
        let rem_size = cx.update(|window, _| window.rem_size());
        let sidebar_max = f32::from(rems(24.).to_pixels(rem_size));
        drag(cx, sidebar_seam, gpui_kit::px(1000.0));
        let sidebar_at_max = width(cx, "workspace-sidebar");
        let inspector_at_max = width(cx, "workspace-inspector");
        assert_eq!(sidebar_at_max, sidebar_max);
        assert_eq!(inspector_at_max, inspector_after_right_drag);

        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1420.), gpui_kit::px(840.)));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(width(cx, "workspace-sidebar"), sidebar_at_max);
        assert_eq!(width(cx, "workspace-inspector"), inspector_at_max);
    }

    fn active_graph_wip_offset(cx: &mut gpui_kit::VisualTestContext) -> usize {
        usize::from(cx.debug_bounds("commit-history-wip-row").is_some())
    }

    fn click_graph_visual_row(
        cx: &mut gpui_kit::VisualTestContext,
        visual_row: usize,
        modifiers: gpui_kit::Modifiers,
    ) {
        let bounds = cx
            .debug_bounds("commit-history-scroll")
            .expect("graph viewport is laid out");
        let row_height = f32::from(rems(2.25).to_pixels(cx.update(|window, _| window.rem_size())));
        let position = bounds.origin
            + gpui_kit::point(
                gpui_kit::px(f32::from(bounds.size.width) / 2.0),
                gpui_kit::px(row_height * (visual_row as f32 + 0.5)),
            );
        cx.update(|window, cx| {
            let previous = window.modifiers();
            window.change_modifiers(modifiers, cx);
            window.pointer_down(position, gpui_kit::MouseButton::Left, cx);
            window.pointer_up(position, gpui_kit::MouseButton::Left, cx);
            window.change_modifiers(previous, cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    }

    fn click_graph_row(
        cx: &mut gpui_kit::VisualTestContext,
        row: usize,
        modifiers: gpui_kit::Modifiers,
    ) {
        let visual_row = row + active_graph_wip_offset(cx);
        click_graph_visual_row(cx, visual_row, modifiers);
    }

    fn run_commit_graph_header_and_rows_are_contiguous(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo();
        let (_, cx) = mount_repo(cx, &repo);
        let header = cx
            .debug_bounds("commit-graph-column-header")
            .expect("graph header is laid out");
        let body = cx
            .debug_bounds("commit-graph-body")
            .expect("graph body is laid out");
        let viewport = cx
            .debug_bounds("commit-history-scroll")
            .expect("graph viewport is laid out");
        let indicator = cx
            .debug_bounds("commit-graph-horizontal-scroll")
            .expect("horizontal scroll indicator is laid out");

        assert_eq!(body.top(), header.bottom());
        assert_eq!(viewport.top(), body.top());
        assert_eq!(indicator.bottom(), body.bottom());
    }

    #[test]
    fn commit_graph_header_and_rows_are_contiguous() {
        with_test_context(
            "commit_graph_header_and_rows_are_contiguous",
            run_commit_graph_header_and_rows_are_contiguous,
        );
    }

    fn right_click_graph_row(cx: &mut gpui_kit::VisualTestContext, row: usize) {
        let visual_row = row + active_graph_wip_offset(cx);
        let bounds = cx
            .debug_bounds("commit-history-scroll")
            .expect("graph viewport is laid out");
        let row_height = f32::from(rems(2.25).to_pixels(cx.update(|window, _| window.rem_size())));
        let position = bounds.origin
            + gpui_kit::point(
                gpui_kit::px(f32::from(bounds.size.width) / 2.0),
                gpui_kit::px(row_height * (visual_row as f32 + 0.5)),
            );
        cx.update(|window, cx| {
            window.pointer_down(position, gpui_kit::MouseButton::Right, cx);
            window.pointer_up(position, gpui_kit::MouseButton::Right, cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    }

    fn click_label(cx: &mut gpui_kit::VisualTestContext, label: &str) {
        let bounds = cx.update(|window, _| window.find_by_label(label).bounds());
        cx.simulate_mouse_move(bounds.center(), None, gpui_kit::Modifiers::default());
        cx.simulate_click(bounds.center(), gpui_kit::Modifiers::default());
    }

    /// Checkout now lives in a submenu: the commit item detaches HEAD.
    fn click_checkout_detached(cx: &mut gpui_kit::VisualTestContext) {
        hover_label(cx, crate::t!("commit_menu.checkout").as_ref());
        click_label(cx, crate::t!("commit_menu.checkout_detached").as_ref());
    }

    fn hover_label(cx: &mut gpui_kit::VisualTestContext, label: &str) {
        let bounds = cx.update(|window, _| window.find_by_label(label).bounds());
        cx.simulate_mouse_move(bounds.center(), None, gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    }

    /// Narrows the graph to `branch` through the commit context menu.
    fn enter_solo(cx: &mut gpui_kit::VisualTestContext, branch: &str) {
        hover_label(cx, crate::t!("commit_menu.solo").as_ref());
        click_label(
            cx,
            crate::t!("commit_menu.solo_named", name = branch).as_ref(),
        );
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    }

    #[test]
    fn right_click_menu_checks_out_the_bound_commit_without_selecting_it() {
        with_test_context("commit_context_checkout", |cx| {
            rust_i18n::set_locale("en");
            let repo = test_repo_with_parent();
            let selected_oid = repo.history.head.expect("test repository has HEAD");
            let target_oid = repo.history.commits[1].oid;
            let (app, cx) = mount_repo(cx, &repo);
            click_graph_row(cx, 0, gpui_kit::Modifiers::default());
            right_click_graph_row(cx, 1);

            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().unwrap().read(cx);
                assert_eq!(tab.selected_commit(), Some(selected_oid));
            });
            let checkout_label = crate::t!("commit_menu.checkout").to_string();
            assert!(cx.update(|window, _| window.try_find_by_label(&checkout_label).is_some()));
            click_checkout_detached(cx);
            cx.run_until_parked();

            let cli = GitCli::default();
            let head = cli
                .output(&repo.path, &["rev-parse", "HEAD"], None)
                .expect("read checked out HEAD");
            assert_eq!(
                String::from_utf8(head.stdout).unwrap().trim(),
                git_core::oid_hex(&target_oid)
            );
            let snapshot = load_snapshot(&repo.path, &cli).expect("reload detached snapshot");
            assert_eq!(snapshot.branch, "HEAD");
            assert!(
                !cli.output_unchecked(&repo.path, &["symbolic-ref", "HEAD"], None)
                    .unwrap()
                    .status
                    .success()
            );
            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().unwrap().read(cx);
                assert!(tab.busy.is_none());
                assert_eq!(tab.selected_commit(), Some(selected_oid));
                assert_eq!(
                    tab.notice.as_deref(),
                    Some(crate::t!("commit_menu.checked_out").as_ref())
                );
            });
        });
    }

    #[test]
    fn commit_menu_disables_git_actions_while_the_tab_is_busy() {
        with_test_context("commit_context_disabled", |cx| {
            rust_i18n::set_locale("en");
            let repo = test_repo_with_parent();
            let (app, cx) = mount_repo(cx, &repo);
            let initial_oid = repo.history.head.expect("test repository has HEAD");
            let target_oid = repo.history.commits[1].oid;
            app.update(cx, |app, cx| {
                app.active_tab().unwrap().update(cx, |tab, cx| {
                    tab.busy = Some("Working…".into());
                    cx.notify();
                });
            });
            cx.update(|window, cx| window.draw(cx).clear(cx));
            right_click_graph_row(cx, 1);
            click_checkout_detached(cx);
            cx.run_until_parked();

            let cli = GitCli::default();
            let head = cli
                .output(&repo.path, &["rev-parse", "HEAD"], None)
                .expect("read HEAD after disabled checkout");
            assert_eq!(
                String::from_utf8(head.stdout).unwrap().trim(),
                git_core::oid_hex(&initial_oid)
            );
            assert_ne!(initial_oid, target_oid);
            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().unwrap().read(cx);
                assert_eq!(tab.busy.as_deref(), Some("Working…"));
                assert!(tab.notice.is_none());
            });
        });
    }

    #[test]
    fn commit_menu_deletes_the_branch_that_points_at_the_commit() {
        with_test_context("commit_menu_delete_branch", |cx| {
            rust_i18n::set_locale("en");
            let mut repo = test_repo_with_parent();
            let cli = GitCli::default();
            let branch = "feature/to-delete".to_string();
            cli.run(&repo.path, &["branch", branch.as_str()])
                .expect("create branch at the head commit");
            repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload snapshot");

            let (app, cx) = mount_repo_with_root(cx, &repo);
            // The menu now carries every branch action, so the window has to be
            // tall enough for the delete row to be on screen.
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
            cx.run_until_parked();
            right_click_graph_row(cx, 0);

            // A single deletable branch is offered inline; a nested submenu only
            // appears when several branches share the commit.
            let item = crate::t!("commit_menu.delete_branch_named", name = &branch).to_string();
            let checked_out =
                crate::t!("commit_menu.delete_branch_named", name = "main").to_string();
            assert!(
                cx.update(|window, _| window.try_find_by_label(&item).is_some()),
                "the branch at the commit is offered for deletion"
            );
            assert!(
                cx.update(|window, _| window.try_find_by_label(&checked_out).is_none()),
                "the checked out branch is never offered"
            );

            eprintln!("DEBUG menu bounds {:?}", cx.debug_bounds("popup-menu"));
            let bounds = cx.update(|window, _| window.find_by_label(&item).bounds());
            cx.simulate_mouse_move(bounds.center(), None, gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.simulate_click(bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            assert!(
                branch_exists(&repo.path, &branch),
                "the branch survives until the confirmation"
            );

            click_label(cx, crate::t!("commit_menu.delete_branch").as_ref());
            cx.run_until_parked();
            assert!(
                !branch_exists(&repo.path, &branch),
                "confirming deletes the branch"
            );
            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().unwrap().read(cx);
                assert!(tab.busy.is_none());
                assert_eq!(
                    tab.notice.as_deref(),
                    Some(
                        crate::t!("commit_menu.branch_deleted", name = &branch)
                            .to_string()
                            .as_str()
                    )
                );
            });
        });
    }

    #[test]
    fn commit_menu_says_why_delete_branch_is_disabled() {
        with_test_context("commit_menu_delete_branch_reasons", |cx| {
            rust_i18n::set_locale("en");
            let repo = test_repo_with_parent();
            let (_app, cx) = mount_repo_with_root(cx, &repo);

            // The head commit is only the tip of the checked out branch.
            right_click_graph_row(cx, 0);
            assert!(
                menu_has_label(
                    cx,
                    crate::t!("commit_menu.delete_branch_is_current").as_ref()
                ),
                "the checked out branch names the reason it cannot be deleted"
            );

            // Dismiss the open menu and its submenu before opening the next one.
            cx.simulate_keystrokes("escape");
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            // The parent commit has no local branch pointing at it.
            right_click_graph_row(cx, 1);
            assert!(
                menu_has_label(cx, crate::t!("commit_menu.delete_branch_no_local").as_ref()),
                "a commit no local branch points at says so"
            );
        });
    }

    #[test]
    fn commit_menu_renames_the_branch_at_the_commit() {
        with_test_context("commit_menu_rename_branch", |cx| {
            rust_i18n::set_locale("en");
            let mut repo = test_repo_with_parent();
            let cli = GitCli::default();
            cli.run(&repo.path, &["branch", "feature/to-rename"])
                .expect("create branch at the head commit");
            repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload snapshot");

            let (_app, cx) = mount_repo_with_root(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
            cx.run_until_parked();
            right_click_graph_row(cx, 0);
            click_label(
                cx,
                crate::t!("commit_menu.rename_named", name = "feature/to-rename").as_ref(),
            );
            cx.run_until_parked();

            cx.simulate_input("feature/renamed");
            cx.run_until_parked();
            click_label(cx, crate::t!("commit_menu.rename_branch").as_ref());
            cx.run_until_parked();

            assert!(
                branch_exists(&repo.path, "feature/renamed"),
                "the dialog renames the branch it was opened on"
            );
            assert!(!branch_exists(&repo.path, "feature/to-rename"));
        });
    }

    #[test]
    fn commit_menu_edits_the_message_of_the_commit() {
        with_test_context("commit_menu_edit_message", |cx| {
            rust_i18n::set_locale("en");
            let repo = test_repo_with_parent();
            let (_app, cx) = mount_repo_with_root(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
            cx.run_until_parked();
            right_click_graph_row(cx, 0);
            click_label(cx, crate::t!("commit_menu.edit_message").as_ref());
            cx.run_until_parked();

            cx.simulate_input("rewritten subject");
            cx.run_until_parked();
            click_label(cx, crate::t!("commit_menu.edit_message").as_ref());
            cx.run_until_parked();

            let subject = GitCli::default()
                .output(&repo.path, &["log", "-1", "--format=%s"], None)
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
                .expect("read the rewritten subject");
            assert_eq!(subject, "rewritten subject");
        });
    }

    #[test]
    fn commit_menu_drops_a_commit_and_replays_its_descendants() {
        with_test_context("commit_menu_drop", |cx| {
            rust_i18n::set_locale("en");
            let repo = test_repo_with_three_commits();
            let (_, cx) = mount_repo_with_root(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
            cx.run_until_parked();

            // Row 1 is the middle commit: dropping it must keep the child.
            right_click_graph_row(cx, 1);
            click_label(cx, crate::t!("commit_menu.drop_commit").as_ref());
            cx.run_until_parked();

            assert_eq!(
                commit_subjects(&repo.path),
                vec!["Third commit".to_owned(), "Initial commit".to_owned()],
                "only the dropped commit disappears"
            );
        });
    }

    #[test]
    fn commit_menu_moves_a_commit_one_step_down() {
        with_test_context("commit_menu_move_down", |cx| {
            rust_i18n::set_locale("en");
            let repo = test_repo_with_three_commits();
            let (_, cx) = mount_repo_with_root(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
            cx.run_until_parked();

            right_click_graph_row(cx, 0);
            click_label(cx, crate::t!("commit_menu.move_down").as_ref());
            cx.run_until_parked();

            assert_eq!(
                commit_subjects(&repo.path),
                vec![
                    "Second commit".to_owned(),
                    "Third commit".to_owned(),
                    "Initial commit".to_owned()
                ],
                "the commit trades places with its parent"
            );
        });
    }

    #[test]
    fn commit_menu_offers_to_abort_a_rebase_that_stopped_on_a_conflict() {
        with_test_context("commit_menu_conflicting_drop", |cx| {
            rust_i18n::set_locale("en");
            let repo = test_repo_with_conflicting_commits();
            let (_, cx) = mount_repo_with_root(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
            cx.run_until_parked();

            right_click_graph_row(cx, 1);
            click_label(cx, crate::t!("commit_menu.drop_commit").as_ref());
            cx.run_until_parked();
            assert!(
                repo.path.join(".git/rebase-merge").exists(),
                "dropping a commit its child depends on stops the rebase"
            );

            // The graph reloads around the stopped rebase, so the menu has to
            // offer the way out from the snapshot that is now on screen.
            right_click_graph_row(cx, 0);
            click_label(cx, crate::t!("commit_menu.abort_rebase").as_ref());
            cx.run_until_parked();

            assert!(
                !repo.path.join(".git/rebase-merge").exists(),
                "aborting leaves no rebase behind"
            );
            assert_eq!(
                commit_subjects(&repo.path),
                vec![
                    "Third commit".to_owned(),
                    "Second commit".to_owned(),
                    "Initial commit".to_owned()
                ],
                "aborting restores the branch"
            );
        });
    }

    #[test]
    fn commit_menu_deletes_a_remote_branch() {
        with_test_context("commit_menu_delete_remote", |cx| {
            rust_i18n::set_locale("en");
            let mut repo = test_repo_with_remote();
            let cli = GitCli::default();
            let parent_oid = repo.history.commits[1].oid;
            let parent = git_core::oid_hex(&parent_oid);
            cli.run(&repo.path, &["branch", "feature/pushed", &parent])
                .expect("create the branch");
            cli.run(&repo.path, &["push", "origin", "feature/pushed"])
                .expect("publish the branch");
            reload_test_repo(&mut repo);

            let (_, cx) = mount_repo_with_root(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
            cx.run_until_parked();

            right_click_graph_row(cx, 1);
            click_label(
                cx,
                crate::t!(
                    "commit_menu.delete_branch_named",
                    name = "origin/feature/pushed"
                )
                .as_ref(),
            );
            cx.run_until_parked();
            click_label(cx, crate::t!("commit_menu.delete_branch").as_ref());
            cx.run_until_parked();

            let output = cli
                .output(
                    remote_of(&repo),
                    &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
                    None,
                )
                .expect("list the remote branches");
            let branches = String::from_utf8_lossy(&output.stdout);
            assert!(
                !branches.contains("feature/pushed"),
                "the remote branch is gone: {branches}"
            );
        });
    }

    #[test]
    fn commit_menu_sets_the_tracking_branch() {
        with_test_context("commit_menu_set_upstream", |cx| {
            rust_i18n::set_locale("en");
            let mut repo = test_repo_with_remote();
            let cli = GitCli::default();
            let parent_oid = repo.history.commits[1].oid;
            let parent = git_core::oid_hex(&parent_oid);
            cli.run(&repo.path, &["branch", "feature/track", &parent])
                .expect("create the branch");
            cli.run(&repo.path, &["push", "origin", "feature/track"])
                .expect("publish the branch");
            cli.run(&repo.path, &["switch", "feature/track"])
                .expect("check the branch out");
            reload_test_repo(&mut repo);
            assert!(
                !upstream_of(&repo.path, "feature/track").contains("origin"),
                "the branch starts without a tracking branch"
            );

            let (_app, cx) = mount_repo_with_root(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
            cx.run_until_parked();

            // Row 0 is main's tip; the checked out branch is one commit older.
            right_click_graph_row(cx, 1);
            click_label(cx, crate::t!("commit_menu.set_upstream").as_ref());
            cx.run_until_parked();

            assert_eq!(
                upstream_of(&repo.path, "feature/track"),
                "origin/feature/track"
            );
        });
    }

    /// The tracking branch of `branch`, or the empty string when it has none
    /// (git exits non-zero in that case).
    fn upstream_of(path: &std::path::Path, branch: &str) -> String {
        let output = GitCli::default()
            .output(
                path,
                &[
                    "rev-parse",
                    "--abbrev-ref",
                    &format!("{branch}@{{upstream}}"),
                ],
                None,
            )
            .ok();
        output
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
            .unwrap_or_default()
    }

    #[test]
    fn stash_lines_are_painted_with_dashes() {
        with_test_context("graph_stash_dashed", |cx| {
            let mut repo = test_repo_with_parent();
            let cli = GitCli::default();
            fs::write(repo.path.join("notes.txt"), "stashed work\n")
                .expect("write stashed content");
            cli.run(
                &repo.path,
                &[
                    "-c",
                    "user.name=GitHunk Tests",
                    "-c",
                    "user.email=githunk@example.invalid",
                    "stash",
                    "push",
                    "-qm",
                    "wip",
                ],
            )
            .expect("stash the work in progress");
            reload_test_repo(&mut repo);

            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
            cx.run_until_parked();

            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().unwrap().read(cx);
                let layout = tab.graph_layout().expect("graph is laid out");
                assert!(
                    layout.rows.iter().any(|row| !row.dashed_lanes.is_empty()),
                    "the stash line is marked as a dashed lane"
                );
            });

            // A dashed vertical line paints one two-pixel wide quad per dash
            // instead of a single tall one, which is what the count looks for.
            let dashes = cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                let scale = window.scale_factor();
                window
                    .painted_quads()
                    .into_iter()
                    .filter(|quad| {
                        (quad.bounds.size.width.as_f32() - 2.0 * scale).abs() < 0.75
                            && (quad.bounds.size.height.as_f32() - 4.0 * scale).abs() < 0.75
                    })
                    .count()
            });
            assert!(
                dashes >= 2,
                "the stash line is drawn as dashes, found {dashes} dash quads"
            );
        });
    }

    fn commit_subjects(path: &std::path::Path) -> Vec<String> {
        let output = GitCli::default()
            .output(path, &["log", "--format=%s"], None)
            .expect("read the commit subjects");
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn solo_narrows_the_history_to_one_branch() {
        with_test_context("commit_menu_solo", |cx| {
            rust_i18n::set_locale("en");
            let mut repo = test_repo_with_parent();
            let cli = GitCli::default();
            let parent_oid = repo.history.commits[1].oid;
            cli.run(
                &repo.path,
                &["branch", "feature/solo", &git_core::oid_hex(&parent_oid)],
            )
            .expect("create branch at the parent commit");
            repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload snapshot");

            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
            cx.run_until_parked();

            // Solo only lists branches associated with the right-clicked commit:
            // row 0 is `main`'s tip, so unrelated `feature/solo` does not appear
            // there, whereas row 1 (`feature/solo`) exposes `feature/solo`.
            right_click_graph_row(cx, 0);
            hover_label(cx, crate::t!("commit_menu.solo").as_ref());
            let solo_main = crate::t!("commit_menu.solo_named", name = "main").to_string();
            let solo_side = crate::t!("commit_menu.solo_named", name = "feature/solo").to_string();
            assert!(
                cx.update(|window, _| window.try_find_by_label(&solo_main).is_some()),
                "main tip should offer soloing main"
            );
            assert!(
                cx.update(|window, _| window.try_find_by_label(&solo_side).is_none()),
                "unrelated feature/solo branch must not clutter main's Solo menu"
            );
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();

            right_click_graph_row(cx, 1);
            enter_solo(cx, "feature/solo");

            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().unwrap().read(cx);
                assert_eq!(tab.solo(), Some("feature/solo"));
                let history = tab.history().expect("history loaded");
                assert_eq!(
                    history.commits.len(),
                    1,
                    "solo shows only the commits of that branch"
                );
            });
        });
    }

    #[test]
    fn solo_menu_scopes_to_associated_branches_and_preserves_graph_colors() {
        with_test_context("commit_menu_solo_scoped_and_colors", |cx| {
            rust_i18n::set_locale("en");
            let mut repo = test_repo();
            let cli = GitCli::default();
            let remote_dir = repo.path.with_extension("remote.git");
            let _ = std::fs::remove_dir_all(&remote_dir);
            cli.run(
                &repo.path,
                &["init", "--bare", remote_dir.to_str().unwrap()],
            )
            .unwrap();
            cli.run(
                &repo.path,
                &["remote", "add", "origin", remote_dir.to_str().unwrap()],
            )
            .unwrap();
            cli.run(&repo.path, &["checkout", "-b", "feature/side"])
                .unwrap();
            std::fs::write(repo.path.join("side.txt"), "side\n").unwrap();
            cli.run(&repo.path, &["add", "side.txt"]).unwrap();
            cli.run(
                &repo.path,
                &[
                    "-c",
                    "user.name=GitHunk Tests",
                    "-c",
                    "user.email=githunk@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-m",
                    "Side commit",
                ],
            )
            .unwrap();
            let side_oid = git_core::head_oid(&repo.snapshot.context, &cli)
                .unwrap()
                .unwrap();
            cli.run(&repo.path, &["push", "-u", "origin", "feature/side"])
                .unwrap();
            cli.run(&repo.path, &["checkout", "-b", "unrelated", "main"])
                .unwrap();
            std::fs::write(repo.path.join("unrelated.txt"), "unrelated\n").unwrap();
            cli.run(&repo.path, &["add", "unrelated.txt"]).unwrap();
            cli.run(
                &repo.path,
                &[
                    "-c",
                    "user.name=GitHunk Tests",
                    "-c",
                    "user.email=githunk@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-m",
                    "Unrelated commit",
                ],
            )
            .unwrap();
            cli.run(&repo.path, &["push", "-u", "origin", "unrelated"])
                .unwrap();
            cli.run(&repo.path, &["checkout", "main"]).unwrap();
            std::fs::write(repo.path.join("main.txt"), "main\n").unwrap();
            cli.run(&repo.path, &["add", "main.txt"]).unwrap();
            cli.run(
                &repo.path,
                &[
                    "-c",
                    "user.name=GitHunk Tests",
                    "-c",
                    "user.email=githunk@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-m",
                    "Main tip",
                ],
            )
            .unwrap();
            reload_test_repo(&mut repo);

            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
            cx.run_until_parked();
            let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());

            let (side_row, expected_color) = with_app(cx, |cx| {
                let tab_ref = tab.read(cx);
                let history = tab_ref.history().unwrap();
                let layout = tab_ref.graph_layout().unwrap();
                let row = history
                    .commits
                    .iter()
                    .position(|commit| commit.oid == side_oid)
                    .unwrap();
                (row, layout.rows[row].color)
            });

            right_click_graph_row(cx, side_row);
            hover_label(cx, crate::t!("commit_menu.solo").as_ref());

            let solo_side = crate::t!("commit_menu.solo_named", name = "feature/side").to_string();
            let solo_remote_side =
                crate::t!("commit_menu.solo_named", name = "origin/feature/side").to_string();
            let solo_pair = crate::t!(
                "commit_menu.solo_with_remote",
                branch = "feature/side",
                remote = "origin/feature/side"
            )
            .to_string();
            let solo_main = crate::t!("commit_menu.solo_named", name = "main").to_string();
            let solo_unrelated_remote =
                crate::t!("commit_menu.solo_named", name = "origin/unrelated").to_string();

            cx.update(|window, _| {
                assert!(window.try_find_by_label(&solo_side).is_some());
                assert!(window.try_find_by_label(&solo_remote_side).is_some());
                assert!(window.try_find_by_label(&solo_pair).is_some());
                assert!(
                    window.try_find_by_label(&solo_main).is_none(),
                    "Solo menu must not list unrelated local branch main"
                );
                assert!(
                    window.try_find_by_label(&solo_unrelated_remote).is_none(),
                    "Solo menu must not list unrelated remote branch"
                );
            });

            click_label(cx, &solo_side);
            cx.run_until_parked();

            with_app(cx, |cx| {
                let tab_ref = tab.read(cx);
                let history = tab_ref.history().unwrap();
                let layout = tab_ref.graph_layout().unwrap();
                let row = history
                    .commits
                    .iter()
                    .position(|commit| commit.oid == side_oid)
                    .unwrap();
                assert_eq!(layout.rows[row].lane, 0);
                assert_eq!(
                    layout.rows[row].color, expected_color,
                    "entering Solo must keep the commit's baseline graph line color"
                );
            });
            let _ = std::fs::remove_dir_all(&remote_dir);
        });
    }

    #[test]
    fn solo_banner_exits_solo_in_one_click() {
        with_test_context("graph_solo_banner", |cx| {
            rust_i18n::set_locale("en");
            let mut repo = test_repo_with_parent();
            let cli = GitCli::default();
            let parent_oid = repo.history.commits[1].oid;
            cli.run(
                &repo.path,
                &["branch", "feature/solo", &git_core::oid_hex(&parent_oid)],
            )
            .expect("create branch at the parent commit");
            repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload snapshot");

            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
            cx.run_until_parked();
            assert!(
                cx.debug_bounds("graph-solo-banner").is_none(),
                "the banner only shows while solo is active"
            );

            right_click_graph_row(cx, 1);
            enter_solo(cx, "feature/solo");
            assert!(
                cx.debug_bounds("graph-solo-banner").is_some(),
                "entering solo shows the banner"
            );

            cx.update(|window, cx| window.click("graph-solo-exit", cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().unwrap().read(cx);
                assert_eq!(tab.solo(), None, "the banner exits solo");
                let history = tab.history().expect("history loaded");
                assert_eq!(
                    history.commits.len(),
                    2,
                    "exiting solo restores the whole repository"
                );
            });
            assert!(
                cx.debug_bounds("graph-solo-banner").is_none(),
                "the banner disappears with solo"
            );
        });
    }

    fn branch_exists(path: &std::path::Path, branch: &str) -> bool {
        let output = GitCli::default()
            .output(path, &["branch", "--list", branch], None)
            .expect("list branches");
        !String::from_utf8_lossy(&output.stdout).trim().is_empty()
    }

    #[test]
    fn hard_reset_requires_danger_confirmation_before_changing_the_repository() {
        with_test_context("commit_context_hard_reset", |cx| {
            rust_i18n::set_locale("en");
            let repo = test_repo_with_parent();
            let initial_oid = repo.history.head.expect("test repository has HEAD");
            let target_oid = repo.history.commits[1].oid;
            let (app, cx) = mount_repo_with_root(cx, &repo);
            right_click_graph_row(cx, 1);
            hover_label(
                cx,
                crate::t!("commit_menu.reset_named", name = "main").as_ref(),
            );
            click_label(cx, crate::t!("commit_menu.reset_hard").as_ref());

            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().unwrap().read(cx);
                assert!(tab.busy.is_none());
            });
            let cli = GitCli::default();
            let head = cli
                .output(&repo.path, &["rev-parse", "HEAD"], None)
                .expect("read HEAD before confirmation");
            assert_eq!(
                String::from_utf8(head.stdout).unwrap().trim(),
                git_core::oid_hex(&initial_oid)
            );
            let confirm_label = crate::t!("commit_menu.hard_reset_confirm").to_string();
            assert!(cx.update(|window, _| window.try_find_by_label(&confirm_label).is_some()));
            click_label(cx, &confirm_label);
            cx.run_until_parked();

            let head = cli
                .output(&repo.path, &["rev-parse", "HEAD"], None)
                .expect("read reset HEAD");
            assert_eq!(
                String::from_utf8(head.stdout).unwrap().trim(),
                git_core::oid_hex(&target_oid)
            );
            assert_eq!(
                fs::read_to_string(repo.path.join("notes.txt")).unwrap(),
                "one\n"
            );
            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().unwrap().read(cx);
                assert!(tab.busy.is_none());
                assert!(tab.error.is_none());
                assert_eq!(
                    tab.notice.as_deref(),
                    Some(crate::t!("commit_menu.reset_complete").as_ref())
                );
            });
        });
    }

    fn run_graph_column_resize_and_reset_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo();
        let (app, cx) = mount_repo(cx, &repo);
        let viewport = cx
            .debug_bounds("commit-history-scroll")
            .expect("graph viewport is laid out");
        let handle = gpui_kit::point(
            viewport.origin.x + gpui_kit::px(176.0),
            viewport.origin.y + gpui_kit::px(18.0),
        );

        drag(cx, handle, gpui_kit::px(40.0));
        with_app(cx, |cx| {
            let widths = app.read(cx).commit_graph_column_widths;
            assert_eq!(widths[0], 216.0);
            assert_eq!(widths[1], 260.0);
            assert_eq!(widths[2], 0.0);
            assert_eq!(widths[3], 80.0);
            assert_eq!(widths[4], 100.0);
            assert_eq!(widths[5], 52.0);
        });

        cx.update(|window, cx| window.double_click("commit-ref-resize-body", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let widths = app.read(cx).commit_graph_column_widths;
            assert_eq!(widths[0], 176.0);
            assert_eq!(widths[2], 0.0);
        });
    }

    #[test]
    fn graph_column_resizes_and_double_click_resets_through_the_ui() {
        with_test_context(
            "graph_column_resizes_and_double_click_resets_through_the_ui",
            run_graph_column_resize_and_reset_through_the_ui,
        );
    }

    fn run_commit_comparison_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
        let repo = author_filter_repo();
        let (app, cx) = mount_repo(cx, &repo);
        #[cfg(target_os = "macos")]
        let modifiers = gpui_kit::Modifiers::command();
        #[cfg(not(target_os = "macos"))]
        let modifiers = gpui_kit::Modifiers::control();
        let commits = repo.history.commits.clone();
        let earlier = commits[0].oid;
        let later = commits[1].oid;
        let rem = f32::from(cx.update(|window, _| window.rem_size()));

        click_graph_row(cx, 0, gpui_kit::Modifiers::default());
        cx.update(|window, cx| window.render_frame(cx));
        let single_card = cx
            .debug_bounds("commit-card")
            .expect("single commit renders the shared card");
        assert!(f32::from(single_card.size.height) <= 5.5 * rem);
        assert!(cx.debug_bounds("commit-card-a").is_none());
        assert!(cx.debug_bounds("commit-card-b").is_none());

        click_graph_row(cx, 0, modifiers);
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert_eq!(tab.comparison_pair(), None);
            assert_eq!(tab.selected_commits(), &[earlier]);
        });
        assert!(cx.debug_bounds("commit-detail-title").is_some());
        assert!(cx.debug_bounds("comparison-diff").is_none());

        click_graph_row(cx, 1, modifiers);
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert_eq!(
                tab.comparison_pair(),
                Some(git_core::CommitPair::new(earlier, later))
            );
            assert!(
                !tab.comparison_files(tab.comparison_pair().unwrap())
                    .unwrap()
                    .is_empty()
            );
            assert!(
                tab.comparison_diff()
                    .is_some_and(|diff| !diff.patch.is_empty())
            );
            assert_eq!(tab.center_view(), CenterView::Graph);
        });
        assert!(cx.debug_bounds("commit-history-view").is_some());
        assert!(cx.debug_bounds("comparison-diff").is_none());
        assert!(cx.debug_bounds("diff-view").is_none());
        cx.update(|window, cx| window.render_frame(cx));
        for selector in ["commit-card-a", "commit-card-b"] {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} is laid out"));
            assert!(f32::from(bounds.size.height) <= 5.5 * rem);
        }

        fn settle(cx: &mut gpui_kit::VisualTestContext) {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
        }

        settle(cx);
        assert!(
            cx.update(|window, _| window.try_find("file:src/lib.rs").is_none()),
            "nested files stay hidden while their directory is collapsed"
        );

        cx.update(|window, cx| window.click("dir:src", cx));
        settle(cx);
        assert!(cx.update(|window, _| window.try_find("file:src/lib.rs").is_some()));
        cx.update(|window, cx| window.click("dir:src", cx));
        settle(cx);
        assert!(cx.update(|window, _| window.try_find("file:src/lib.rs").is_none()));

        cx.update(|window, cx| window.click("toggle-all-commit-file-items", cx));
        settle(cx);
        assert!(cx.update(|window, _| window.try_find("file:src/lib.rs").is_some()));
        with_app(cx, |cx| {
            assert!(
                app.read(cx)
                    .expanded_tree_items
                    .contains(&gpui_kit::SharedString::from("dir:src"))
            );
        });
        cx.update(|window, cx| window.click("toggle-all-commit-file-items", cx));
        settle(cx);
        assert!(cx.update(|window, _| window.try_find("file:src/lib.rs").is_none()));

        cx.update(|window, cx| window.click("toggle-commit-files-view", cx));
        settle(cx);
        with_app(cx, |cx| {
            assert_eq!(
                app.read(cx).commit_file_tree_view,
                crate::ui::FileTreeView::List
            );
        });
        assert!(cx.update(|window, _| window.try_find("file:src/lib.rs").is_some()));
        assert!(cx.update(|window, _| window.try_find("dir:src").is_none()));
        cx.update(|window, cx| window.click("toggle-commit-files-view", cx));
        settle(cx);
        with_app(cx, |cx| {
            assert_eq!(
                app.read(cx).commit_file_tree_view,
                crate::ui::FileTreeView::Tree
            );
        });
        assert!(cx.update(|window, _| window.try_find("file:src/lib.rs").is_none()));

        cx.update(|window, cx| window.click("file:notes.txt", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert_eq!(
                tab.comparison_pair(),
                Some(git_core::CommitPair::new(earlier, later))
            );
            assert_eq!(tab.center_view(), CenterView::Diff);
        });
        assert!(cx.debug_bounds("comparison-diff").is_none());
        assert!(cx.debug_bounds("diff-view").is_some());

        let original_patch = with_app(cx, |cx| {
            app.read(cx)
                .active_tab()
                .unwrap()
                .read(cx)
                .comparison_diff()
                .unwrap()
                .patch
                .clone()
        });
        cx.update(|window, cx| window.click("swap-comparison", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert_eq!(
                tab.comparison_pair(),
                Some(git_core::CommitPair::new(later, earlier))
            );
            assert!(
                tab.comparison_diff()
                    .is_some_and(|diff| diff.patch.contains("-Alice review"))
            );
            assert_eq!(tab.center_view(), CenterView::Graph);
        });
        assert!(cx.debug_bounds("comparison-diff").is_none());
        assert!(cx.debug_bounds("diff-view").is_none());

        cx.update(|window, cx| window.click("swap-comparison", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert_eq!(
                tab.comparison_pair(),
                Some(git_core::CommitPair::new(earlier, later))
            );
            assert_eq!(tab.comparison_diff().unwrap().patch, original_patch);
        });
        assert!(cx.debug_bounds("comparison-diff").is_none());

        click_graph_row(cx, 2, gpui_kit::Modifiers::default());
        click_graph_row(cx, 1, modifiers);
        click_graph_row(cx, 0, modifiers);
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert_eq!(
                tab.comparison_pair(),
                Some(git_core::CommitPair::new(earlier, later))
            );
            assert_eq!(tab.comparison_diff().unwrap().patch, original_patch);
            assert_eq!(tab.center_view(), CenterView::Graph);
        });
        assert!(cx.debug_bounds("comparison-diff").is_none());

        click_graph_row(cx, 2, gpui_kit::Modifiers::default());
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert_eq!(tab.comparison_pair(), None);
            assert!(tab.selected_commits().is_empty());
            assert_eq!(tab.selected_commit(), Some(commits[2].oid));
        });
        assert!(cx.debug_bounds("comparison-diff").is_none());
        assert!(cx.debug_bounds("commit-history-view").is_some());
    }

    #[test]
    fn commit_comparison_selects_swaps_and_clears_through_the_graph() {
        with_test_context(
            "commit_comparison_selects_swaps_and_clears_through_the_graph",
            run_commit_comparison_through_the_ui,
        );
    }

    fn run_ctrl_click_adds_to_single_selection(cx: &mut gpui_kit::TestAppContext) {
        let repo = author_filter_repo();
        let (app, cx) = mount_repo(cx, &repo);
        let commits = repo.history.commits.clone();
        let first = commits[0].oid;
        let second = commits[1].oid;

        click_graph_row(cx, 0, gpui_kit::Modifiers::default());
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert_eq!(tab.selected_commit(), Some(first));
            assert!(tab.selected_commits().is_empty());
        });

        click_graph_row(cx, 1, gpui_kit::Modifiers::control());
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert_eq!(tab.selected_commits(), &[first, second]);
            assert_eq!(
                tab.comparison_pair(),
                Some(git_core::CommitPair::new(first, second))
            );
            assert_eq!(tab.selected_commit(), Some(second));
        });
    }

    #[test]
    fn ctrl_click_adds_to_single_selection() {
        with_test_context(
            "ctrl_click_adds_to_single_selection",
            run_ctrl_click_adds_to_single_selection,
        );
    }

    fn mount_empty(
        cx: &mut gpui_kit::TestAppContext,
    ) -> (Entity<GitHunk>, &mut gpui_kit::VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        });
        cx.add_window_view(GitHunk::new)
    }

    fn run_welcome_and_settings_tabs(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo();
        let (app, cx) = mount_repo(cx, &repo);
        cx.update(|window, cx| window.click("titlebar-add-repository", cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Welcome);
            assert!(app.active_tab().is_none());
            assert_eq!(
                app.tabs
                    .iter()
                    .filter(|tab| tab.id == AppTabId::Welcome)
                    .count(),
                1
            );
        });
        assert!(cx.debug_bounds("welcome").is_some());
        assert!(cx.debug_bounds("app-command-toolbar").is_none());

        cx.update(|window, cx| window.click("titlebar-settings", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Settings);
            assert!(app.active_tab().is_none());
            assert_eq!(
                app.tabs
                    .iter()
                    .filter(|tab| tab.id == AppTabId::Settings)
                    .count(),
                1
            );
        });
        assert!(cx.debug_bounds("settings-page").is_some());
        assert!(cx.debug_bounds("welcome").is_none());
        assert!(cx.debug_bounds("app-command-toolbar").is_none());

        cx.update(|window, cx| window.click(("close-app-tab", AppTabId::Settings.key()), cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            assert_eq!(app.read(cx).active_app_tab().unwrap().id, AppTabId::Welcome);
        });

        cx.update(|window, cx| window.click("titlebar-settings", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.click(("repo-tab", 1_u64), cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.click("titlebar-settings", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.click(("close-app-tab", AppTabId::Settings.key()), cx));
        cx.run_until_parked();
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Repository(1));
            assert!(app.active_tab().is_some());
        });
        cx.update(|window, cx| window.render_frame(cx));
        assert!(cx.debug_bounds("app-command-toolbar").is_some());

        cx.update(|window, cx| window.click("titlebar-add-repository", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.click("titlebar-settings", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.click("titlebar-add-repository", cx));
        cx.run_until_parked();
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Welcome);
            assert_eq!(
                app.tool_return_tabs.get(&AppTabId::Welcome),
                Some(&AppTabId::Settings)
            );
            assert!(!app.tool_return_tabs.contains_key(&AppTabId::Settings));
        });

        cx.update(|window, cx| window.click(("close-app-tab", AppTabId::Welcome.key()), cx));
        cx.run_until_parked();
        with_app(cx, |cx| {
            assert_eq!(
                app.read(cx).active_app_tab().unwrap().id,
                AppTabId::Settings
            );
        });
        cx.update(|window, cx| window.click(("close-app-tab", AppTabId::Settings.key()), cx));
        cx.run_until_parked();
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Repository(1));
        });
    }

    fn run_empty_startup_and_last_repository_close(cx: &mut gpui_kit::TestAppContext) {
        let (app, cx) = mount_empty(cx);
        app.update(cx, |app, cx| app.show_initial_welcome(cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Welcome);
            assert!(app.repository_tabs().next().is_none());
        });
        assert!(cx.debug_bounds("welcome").is_some());
        assert!(cx.debug_bounds("commit-history-view").is_none());

        let repo = test_repo();
        let path = repo.snapshot.context.work_dir.clone();
        app.update(cx, |app, cx| {
            app.open_repository(path.clone(), cx);
        });
        cx.run_until_parked();
        app.update(cx, |app, cx| {
            let index = app
                .app_tab_index(AppTabId::Repository(1))
                .expect("repository tab");
            app.close_tab(index, cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Welcome);
            assert!(app.repository_tabs().next().is_none());
            assert!(app.recent_repositories.paths().contains(&path));
            assert!(app.file_tree_revision.is_none());
            assert!(app.commit_file_tree_revision.is_none());
        });
    }

    fn run_settings_persist_and_apply(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo();
        let (app, cx) = mount_repo(cx, &repo);
        let path = std::env::temp_dir().join(format!(
            "githunk-settings-ui-{}-{}.json",
            std::process::id(),
            NEXT_REPO.fetch_add(1, Ordering::Relaxed)
        ));
        app.update(cx, |app, _| app.settings_path = Some(path.clone()));
        cx.update(|window, cx| window.click("titlebar-settings", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        cx.update(|window, cx| window.click("settings-theme-light", cx));
        cx.update(|window, cx| window.click("settings-language-en", cx));
        cx.run_until_parked();
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.settings.theme, crate::settings::ThemePreference::Light);
            assert_eq!(
                app.settings.language,
                crate::settings::LanguagePreference::English
            );
        });
        let saved = crate::settings::AppSettings::load(&path);
        assert_eq!(saved.theme, crate::settings::ThemePreference::Light);
        assert_eq!(saved.language, crate::settings::LanguagePreference::English);
        fs::remove_file(path).expect("remove settings fixture");
    }

    fn run_restore_does_not_steal_user_focus(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo();
        let mut record = RecentRepositories::default();
        record.record(&repo.path);
        let record_path = std::env::temp_dir().join(format!(
            "githunk-restore-focus-{}-{}.json",
            std::process::id(),
            NEXT_REPO.fetch_add(1, Ordering::Relaxed)
        ));
        crate::recent_repositories::save(&record_path, &record)
            .expect("save restore focus fixture");
        let (app, cx) = mount_empty(cx);
        app.update(cx, |app, cx| {
            app.recent_repositories_path = Some(record_path.clone());
            app.recent_repositories = RecentRepositories::load(&record_path);
            app.restore_repositories(cx);
            app.open_settings(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Settings);
            assert_eq!(app.repository_tabs().count(), 1);
        });
        fs::remove_file(record_path).expect("remove restore focus record");
    }

    fn run_failed_restore_shows_welcome(cx: &mut gpui_kit::TestAppContext) {
        let missing = std::env::temp_dir().join(format!(
            "githunk-missing-restore-{}-{}",
            std::process::id(),
            NEXT_REPO.fetch_add(1, Ordering::Relaxed)
        ));
        let mut record = RecentRepositories::default();
        record.set_active(&missing);
        let record_path = std::env::temp_dir().join(format!(
            "githunk-failed-restore-{}-{}.json",
            std::process::id(),
            NEXT_REPO.fetch_add(1, Ordering::Relaxed)
        ));
        crate::recent_repositories::save(&record_path, &record)
            .expect("save failed restore fixture");
        let (app, cx) = mount_empty(cx);
        app.update(cx, |app, cx| {
            app.recent_repositories_path = Some(record_path.clone());
            app.recent_repositories = RecentRepositories::load(&record_path);
            app.restore_repositories(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Welcome);
            assert!(app.repository_tabs().next().is_none());
            assert!(app.last_active_repository.is_none());
        });
        let saved = crate::recent_repositories::RecentRepositories::load(&record_path);
        assert!(saved.is_empty());
        assert!(saved.active_path().is_none());
        fs::remove_file(record_path).expect("remove failed restore record");
    }

    fn run_failed_restore_keeps_existing_path(cx: &mut gpui_kit::TestAppContext) {
        let existing = std::env::temp_dir().join(format!(
            "githunk-existing-restore-{}-{}",
            std::process::id(),
            NEXT_REPO.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&existing).expect("create existing restore directory");
        let existing =
            fs::canonicalize(&existing).expect("canonicalize existing restore directory");
        let mut record = RecentRepositories::default();
        record.set_active(&existing);
        let record_path = std::env::temp_dir().join(format!(
            "githunk-existing-restore-{}-{}.json",
            std::process::id(),
            NEXT_REPO.fetch_add(1, Ordering::Relaxed)
        ));
        crate::recent_repositories::save(&record_path, &record)
            .expect("save existing restore fixture");
        let (app, cx) = mount_empty(cx);
        app.update(cx, |app, cx| {
            app.recent_repositories_path = Some(record_path.clone());
            app.recent_repositories = RecentRepositories::load(&record_path);
            app.restore_repositories(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Welcome);
            assert!(app.repository_tabs().next().is_none());
            assert_eq!(app.recent_repositories.paths(), vec![existing.clone()]);
            assert_eq!(
                app.recent_repositories.active_path(),
                Some(existing.clone())
            );
            assert_eq!(app.last_active_repository, Some(existing.clone()));
        });
        let saved = crate::recent_repositories::RecentRepositories::load(&record_path);
        assert_eq!(saved.paths(), vec![existing.clone()]);
        assert_eq!(saved.active_path(), Some(existing.clone()));
        fs::remove_file(record_path).expect("remove existing restore record");
        fs::remove_dir_all(existing).expect("remove existing restore directory");
    }

    #[test]
    fn repository_restore_keeps_existing_paths_after_load_errors() {
        with_test_context(
            "repository_restore_keeps_existing_paths_after_load_errors",
            run_failed_restore_keeps_existing_path,
        );
    }

    #[test]
    fn titlebar_opens_singleton_welcome_and_settings_tabs_and_closes_back() {
        with_test_context(
            "titlebar_opens_singleton_welcome_and_settings_tabs_and_closes_back",
            run_welcome_and_settings_tabs,
        );
    }

    #[test]
    fn empty_startup_and_closing_last_repository_show_welcome_and_keep_history() {
        with_test_context(
            "empty_startup_and_closing_last_repository_show_welcome_and_keep_history",
            run_empty_startup_and_last_repository_close,
        );
    }

    #[test]
    fn settings_controls_apply_and_persist_preferences() {
        with_test_context(
            "settings_controls_apply_and_persist_preferences",
            run_settings_persist_and_apply,
        );
    }

    #[test]
    fn repository_restore_does_not_steal_a_user_selected_tool_tab() {
        with_test_context(
            "repository_restore_does_not_steal_a_user_selected_tool_tab",
            run_restore_does_not_steal_user_focus,
        );
    }

    fn run_restore_preserves_preselected_tool_tab(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo();
        let restored_path = repo.snapshot.context.work_dir.clone();
        let (app, cx) = mount_empty(cx);
        app.update(cx, |app, cx| {
            app.recent_repositories.record(&restored_path);
            app.open_settings(cx);
            app.restore_repositories(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Settings);
            assert_eq!(app.repository_tabs().count(), 1);
            assert!(app.recent_repositories.paths().contains(&restored_path));
        });
    }

    fn run_restore_keeps_repository_closed_while_loading(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo();
        let restored_path = repo.snapshot.context.work_dir.clone();
        let (app, cx) = mount_empty(cx);
        app.update(cx, |app, cx| {
            app.recent_repositories.record(&restored_path);
            app.recent_repositories.set_active(&restored_path);
            app.restore_repositories(cx);
            let index = app
                .app_tab_index(AppTabId::Repository(1))
                .expect("restored repository tab");
            app.close_tab(index, cx);
        });
        cx.run_until_parked();
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Welcome);
            assert!(app.repository_tabs().next().is_none());
            assert_eq!(app.recent_repositories.paths(), vec![restored_path.clone()]);
        });
    }

    #[test]
    fn repository_restore_preserves_a_preselected_settings_tab() {
        with_test_context(
            "repository_restore_preserves_a_preselected_settings_tab",
            run_restore_preserves_preselected_tool_tab,
        );
    }

    fn run_restore_preserves_user_selected_repository(cx: &mut gpui_kit::TestAppContext) {
        let first = test_repo();
        let second = test_repo();
        let first_path = first.snapshot.context.work_dir.clone();
        let second_path = second.snapshot.context.work_dir.clone();
        let (app, cx) = mount_empty(cx);
        app.update(cx, |app, cx| {
            app.recent_repositories.record(&first_path);
            app.recent_repositories.record(&second_path);
            app.recent_repositories
                .set_tab_order(&[first_path.clone(), second_path.clone()]);
            app.recent_repositories.set_active(&first_path);
            app.restore_repositories(cx);
            // The user picks the other restored tab while the recorded one is
            // still loading.
            let index = app
                .app_tab_index(AppTabId::Repository(2))
                .expect("second restored repository tab");
            app.activate_app_tab(index, cx);
        });
        cx.run_until_parked();
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Repository(2));
            assert_eq!(app.recent_repositories.active_path(), Some(second_path));
        });
    }

    #[test]
    fn repository_restore_preserves_a_user_selected_repository() {
        with_test_context(
            "repository_restore_preserves_a_user_selected_repository",
            run_restore_preserves_user_selected_repository,
        );
    }

    /// Startup used to show the welcome page and swap it for the repository tab
    /// once the snapshot was ready, which read as a second, unexplained load.
    fn run_restore_shows_the_repository_immediately(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo();
        let restored_path = repo.snapshot.context.work_dir.clone();
        let (app, cx) = mount_empty(cx);
        app.update(cx, |app, cx| {
            app.recent_repositories.record(&restored_path);
            app.restore_repositories(cx);
        });

        // Before the snapshot lands the tab is already the active view, and no
        // welcome page is waiting behind it.
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert!(app.app_tab_index(AppTabId::Welcome).is_none());
            let tab = app.active_app_tab().expect("restored tab is active");
            assert_eq!(tab.id, AppTabId::Repository(1));
            let repository = tab.repository.clone().expect("repository tab");
            assert!(repository.read(cx).loading);
            assert!(repository.read(cx).snapshot.is_none());
        });
        cx.update(|window, cx| window.render_frame(cx));
        assert!(cx.debug_bounds("welcome").is_none());

        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Repository(1));
            let tab = app
                .active_tab()
                .expect("restored tab stays active")
                .read(cx);
            assert!(!tab.loading);
            assert!(tab.snapshot.is_some());
        });
        assert!(cx.debug_bounds("welcome").is_none());
    }

    /// Startup used to read every recorded repository up front. Only the tab
    /// that is activated should cost a snapshot; the rest load on first show.
    fn run_restore_loads_only_the_active_repository(cx: &mut gpui_kit::TestAppContext) {
        let first = test_repo();
        let second = test_repo();
        let third = test_repo();
        let first_path = first.snapshot.context.work_dir.clone();
        let second_path = second.snapshot.context.work_dir.clone();
        let third_path = third.snapshot.context.work_dir.clone();
        let (app, cx) = mount_empty(cx);
        app.update(cx, |app, cx| {
            app.recent_repositories.record(&first_path);
            app.recent_repositories.record(&second_path);
            app.recent_repositories.record(&third_path);
            app.recent_repositories.set_active(&second_path);
            app.recent_repositories.set_tab_order(&[
                first_path.clone(),
                second_path.clone(),
                third_path.clone(),
            ]);
            app.restore_repositories(cx);
        });

        // All three tabs are on screen before a single snapshot is read, and
        // only the recorded active one has a load in flight.
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.repository_tabs().count(), 3);
            assert_eq!(app.active_app_tab().unwrap().id, AppTabId::Repository(2));
            let loaded = app
                .repository_tabs()
                .filter(|tab| tab.read(cx).loading)
                .map(|tab| tab.read(cx).id)
                .collect::<Vec<_>>();
            assert_eq!(loaded, vec![1, 2, 3]);
            assert!(app.pending_repositories.contains(&second_path));
            assert!(!app.pending_repositories.contains(&first_path));
            assert!(!app.pending_repositories.contains(&third_path));
        });

        cx.run_until_parked();
        with_app(cx, |cx| {
            let app = app.read(cx);
            let active = app.active_tab().expect("restored active tab").read(cx);
            assert!(!active.loading);
            assert!(active.snapshot.is_some());
            let untouched = app
                .repository_tabs()
                .filter(|tab| tab.read(cx).snapshot.is_none())
                .map(|tab| tab.read(cx).id)
                .collect::<Vec<_>>();
            assert_eq!(untouched, vec![1, 3]);
            // The watcher follows the tab that is on screen, not every tab.
            assert_eq!(app.watched_worktree.as_deref(), Some(second_path.as_path()));
        });

        app.update(cx, |app, cx| {
            let index = app
                .app_tab_index(AppTabId::Repository(3))
                .expect("third restored tab");
            app.activate_app_tab(index, cx);
        });
        cx.run_until_parked();
        with_app(cx, |cx| {
            let app = app.read(cx);
            let third = app
                .repository_tab(3, cx)
                .expect("third restored tab")
                .read(cx);
            assert!(!third.loading);
            assert!(third.snapshot.is_some());
            assert_eq!(app.watched_worktree.as_deref(), Some(third_path.as_path()));
        });
    }

    #[test]
    fn repository_restore_loads_only_the_active_repository() {
        with_test_context(
            "repository_restore_loads_only_the_active_repository",
            run_restore_loads_only_the_active_repository,
        );
    }

    #[test]
    fn repository_restore_shows_the_repository_instead_of_the_welcome_page() {
        with_test_context(
            "repository_restore_shows_the_repository_instead_of_the_welcome_page",
            run_restore_shows_the_repository_immediately,
        );
    }

    #[test]
    fn repository_restore_keeps_history_for_repositories_closed_while_loading() {
        with_test_context(
            "repository_restore_keeps_history_for_repositories_closed_while_loading",
            run_restore_keeps_repository_closed_while_loading,
        );
    }

    #[test]
    fn failed_repository_restore_shows_welcome_and_cleans_invalid_history() {
        with_test_context(
            "failed_repository_restore_shows_welcome_and_cleans_invalid_history",
            run_failed_restore_shows_welcome,
        );
    }

    fn with_test_context(name: &'static str, test: fn(&mut gpui_kit::TestAppContext)) {
        gpui_kit::run_test_once(
            0,
            Box::new(move |dispatcher| {
                let mut cx = gpui_kit::TestAppContext::build(dispatcher.clone(), Some(name));
                let _entity_refcounts = cx.app.borrow().ref_counts_drop_handle();
                test(&mut cx);
                cx.run_until_parked();
                cx.update(|cx| {
                    cx.background_executor().forbid_parking();
                    cx.quit();
                });
                cx.run_until_parked();
                drop(cx);
                dispatcher.drain_tasks();
            }),
        );
    }

    #[test]
    fn placeholder_tab_paints_skeleton_panes() {
        with_test_context(
            "placeholder_tab_paints_skeleton_panes",
            run_placeholder_tab_paints_skeleton_panes,
        );
    }

    fn run_placeholder_tab_paints_skeleton_panes(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo();
        cx.update(|cx| {
            gpui_kit::init(cx);
            Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        });
        let (app, cx) = cx.add_window_view(GitHunk::new);
        app.update(cx, |app, cx| app.open_repository(repo.path.clone(), cx));
        // Nothing has been read yet. The tab is a placeholder, and both panes
        // paint a skeleton of the content they are about to receive instead of
        // a spinner.
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("sidebar-loading").is_some());
    }

    #[test]
    fn startup_repository_load_creates_a_populated_tab() {
        with_test_context(
            "startup_repository_load_creates_a_populated_tab",
            run_startup_repository_load,
        );
    }

    #[test]
    fn recent_repositories_restore_valid_tabs_and_remove_missing_paths() {
        with_test_context(
            "recent_repositories_restore_valid_tabs_and_remove_missing_paths",
            run_recent_repository_restore,
        );
    }

    fn run_unborn_repository_load(cx: &mut gpui_kit::TestAppContext) {
        let path = unborn_repo();
        cx.update(|cx| {
            gpui_kit::init(cx);
            Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        });
        let (app, cx) = cx.add_window_view(GitHunk::new);
        app.update(cx, |app, cx| app.open_repository(path.clone(), cx));
        // Refs first, working tree second: two rounds of the executor.
        cx.run_until_parked();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| {
            let app = app.read(cx);
            let tab = app.active_tab().expect("unborn repository tab").read(cx);
            assert_eq!(tab.center_view(), CenterView::Graph);
            assert_eq!(
                tab.snapshot.as_ref().and_then(|snapshot| snapshot.head),
                None
            );
            assert_eq!(tab.changes().len(), 1);
            assert!(
                tab.history()
                    .is_some_and(|history| history.commits.is_empty())
            );
            assert!(tab.diff().is_none());
        });
        assert!(cx.debug_bounds("commit-history-view").is_some());
        assert!(cx.debug_bounds("diff-view").is_none());
        assert!(cx.debug_bounds("commit-box").is_some());
        assert!(cx.debug_bounds("show-history-action").is_none());
        assert!(cx.update(|window, _| window.try_find("app-toolbar").is_some()));
        cx.update(|window, cx| window.click("file:staged:first.txt", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let tab = app
                .read(cx)
                .active_tab()
                .expect("unborn repository tab")
                .read(cx);
            assert_eq!(tab.center_view(), CenterView::Diff);
            assert!(tab.diff().is_some_and(|diff| diff.patch.contains("+first")));
        });
        assert!(cx.debug_bounds("diff-view").is_some());
        fs::remove_dir_all(path).expect("remove unborn test repository");
    }

    #[test]
    fn unborn_repository_load_shows_staged_changes_and_commit_input() {
        with_test_context(
            "unborn_repository_load_shows_staged_changes_and_commit_input",
            run_unborn_repository_load,
        );
    }

    fn run_titlebar_only_contains_repository_tabs_and_orders_the_command_toolbar(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let repo = test_repo();
        let (app, cx) = mount_repo(cx, &repo);
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));

        let titlebar = cx.update(|window, _| window.find("title-bar").bounds());
        let toolbar = cx.update(|window, _| window.find("app-toolbar").bounds());
        let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
        let repo_tab = cx.update(|window, _| window.find(("repo-tab", tab_id)).bounds());
        assert!(repo_tab.origin.y >= titlebar.origin.y);
        assert!(repo_tab.bottom() <= titlebar.bottom());
        assert!(toolbar.origin.y >= titlebar.bottom());
        assert!((f32::from(toolbar.size.width) - f32::from(titlebar.size.width)).abs() <= 1.0);
        assert!(cx.debug_bounds("worktree-switcher").is_none());
        assert!(cx.debug_bounds("submodule-breadcrumb").is_none());
        assert!(cx.debug_bounds("branch-breadcrumb-worktree-main").is_some());
        assert!(
            cx.debug_bounds("branch-breadcrumb-worktree-linked")
                .is_none()
        );

        app.update(cx, |app, cx| {
            if let Some(tab) = app.active_tab() {
                tab.update(cx, |tab, cx| {
                    if let Some(snapshot) = &mut tab.snapshot {
                        let linked_path = tab.path.join("linked-worktree");
                        snapshot.worktrees = vec![
                            git_core::WorktreeInfo {
                                path: tab.path.clone(),
                                branch: Some("main".into()),
                                is_current: false,
                                is_main: true,
                                uncommitted_changes: 0,
                                ahead: 0,
                                behind: 0,
                            },
                            git_core::WorktreeInfo {
                                path: linked_path.clone(),
                                branch: Some(snapshot.branch.clone()),
                                is_current: true,
                                is_main: false,
                                uncommitted_changes: 1,
                                ahead: 0,
                                behind: 0,
                            },
                        ];
                        snapshot.context.parent_stack.push(tab.path.clone());
                        snapshot.context.work_dir = linked_path;
                        snapshot.context.git_dir = snapshot.context.work_dir.join(".git");
                        tab.active_worktree = snapshot.context.work_dir.clone();
                    }
                    cx.notify();
                });
            }
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        let repo = cx
            .debug_bounds("repo-breadcrumb")
            .expect("repository breadcrumb");
        assert!(cx.debug_bounds("worktree-switcher").is_none());
        let submodule = cx
            .debug_bounds("submodule-breadcrumb")
            .expect("submodule breadcrumb");
        let branch = cx
            .debug_bounds("branch-breadcrumb")
            .expect("branch breadcrumb");
        assert!(
            cx.debug_bounds("branch-breadcrumb-worktree-linked")
                .is_some()
        );
        assert!(cx.debug_bounds("branch-breadcrumb-worktree-main").is_none());
        assert!(repo.origin.x <= submodule.origin.x);
        assert!(submodule.origin.x <= branch.origin.x);
        for action in ["pull", "push", "stash", "pop", "header-refresh", "open"] {
            assert!(
                cx.update(|window, _| window.try_find(action).is_some()),
                "{action} is in the toolbar"
            );
            let bounds = cx.update(|window, _| window.find(action).bounds());
            assert!(
                bounds.origin.y >= titlebar.bottom(),
                "{action} must be below the title bar"
            );
        }
        assert!(cx.debug_bounds("show-history").is_none());
        assert!(cx.debug_bounds("commit-history-view").is_some());
        assert!(cx.debug_bounds("diff-view").is_none());
    }

    #[test]
    fn titlebar_only_contains_repository_tabs_and_orders_the_command_toolbar() {
        with_test_context(
            "titlebar_only_contains_repository_tabs_and_orders_the_command_toolbar",
            run_titlebar_only_contains_repository_tabs_and_orders_the_command_toolbar,
        );
    }

    fn run_repository_tabs_scroll_and_reorder(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo();
        let (app, cx) = mount_repo(cx, &repo);
        let paths = [
            "/repos/one/shared",
            "/repos/two/shared",
            "/repos/three/another-long-repository-name",
            "/repos/four/another-long-repository-name",
            "/repos/five/project",
            "/repos/six/project",
            "/repos/seven/project",
        ];
        app.update(cx, |app, cx| {
            for (offset, path) in paths.iter().enumerate() {
                let id = offset as u64 + 2;
                let repository = cx.new(|_| RepoTab::new(id, PathBuf::from(path)));
                app.tabs.push(AppTab::repository(id, repository));
            }
            app.next_tab_id = paths.len() as u64 + 2;
            cx.notify();
        });
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(640.), gpui_kit::px(640.)));
        cx.run_until_parked();
        let window_size = cx.update(|window, _| window.bounds().size);
        assert_eq!(
            window_size,
            gpui_kit::size(gpui_kit::px(640.), gpui_kit::px(640.)),
            "window size: {window_size:?}"
        );
        cx.update(|window, cx| window.render_frame(cx));
        let tab_bar_bounds = cx.update(|window, _| window.find(("repo-tab", 1_u64)).bounds());
        let root_bounds = cx.update(|window, _| window.find("title-bar").bounds());
        assert_eq!(
            tab_bar_bounds.origin.y,
            root_bounds.origin.y + gpui_kit::px(4.5)
        );

        let viewport = cx.update(|window, _| window.find("title-bar").bounds());
        let last = cx.update(|window, _| window.find(("repo-tab", 8_u64)).bounds());
        assert!(
            last.right() > viewport.right(),
            "tabs overflow horizontally: viewport={viewport:?}, last={last:?}, window={window_size:?}"
        );
        let duplicate_label =
            cx.update(|window, _| window.find(("repo-tab", 2_u64)).label().map(str::to_owned));
        assert_eq!(
            duplicate_label.as_deref(),
            Some("shared (one): /repos/one/shared")
        );

        let scroll_target = cx.update(|window, _| window.find(("repo-tab", 2_u64)).bounds());
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: scroll_target.center(),
            delta: gpui_kit::ScrollDelta::Lines(gpui_kit::point(0.0, -8.0)),
            ..Default::default()
        });
        cx.run_until_parked();
        with_app(cx, |cx| {
            let handle = &app.read(cx).tab_bar_scroll;
            assert!(
                handle.offset().x < gpui_kit::px(0.0),
                "vertical wheel scrolls the tab strip horizontally: offset={:?}, content={:?}, viewport={:?}",
                handle.offset(),
                gpui_kit::base::ScrollbarHandle::content_size(handle),
                gpui_kit::base::ScrollbarHandle::viewport_bounds(handle)
            );
        });

        app.update(cx, |app, cx| {
            app.tab_bar_scroll
                .set_offset(gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(0.0)));
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.drag_to(("repo-tab", 1_u64), ("repo-tab", 2_u64), cx);
        });
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(
                app.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>(),
                vec![
                    AppTabId::Repository(2),
                    AppTabId::Repository(1),
                    AppTabId::Repository(3),
                    AppTabId::Repository(4),
                    AppTabId::Repository(5),
                    AppTabId::Repository(6),
                    AppTabId::Repository(7),
                    AppTabId::Repository(8),
                ]
            );
            assert_eq!(
                app.active_app_tab().map(|tab| tab.id),
                Some(AppTabId::Repository(1))
            );
        });

        cx.update(|window, cx| {
            window.render_frame(cx);
            window.drag_to(("repo-tab", 1_u64), ("repo-tab", 2_u64), cx);
        });
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.tabs[0].id, AppTabId::Repository(1));
            assert_eq!(app.active_tab, Some(0));
            assert_eq!(
                app.recent_repositories.tab_paths(),
                app.repository_tabs()
                    .map(|tab| tab.read(cx).active_worktree.clone())
                    .collect::<Vec<_>>()
            );
        });
    }

    #[test]
    fn repository_tabs_scroll_and_reorder_without_losing_the_active_repository() {
        with_test_context(
            "repository_tabs_scroll_and_reorder_without_losing_the_active_repository",
            run_repository_tabs_scroll_and_reorder,
        );
    }

    #[test]
    fn three_column_dragging_only_resizes_the_adjacent_column() {
        with_test_context(
            "three_column_dragging_only_resizes_the_adjacent_column",
            run_three_column_dragging_only_resizes_the_adjacent_column,
        );
    }

    fn run_file_selection_loads_each_section_and_reopens_from_graph(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut repo = test_repo();
        let cli = GitCli::default();
        cli.run(&repo.path, &["add", "notes.txt"])
            .expect("stage partial change");
        fs::write(repo.path.join("notes.txt"), "one\ntwo\nthree\n")
            .expect("modify staged file in worktree");
        fs::create_dir(repo.path.join("src")).expect("create source directory");
        fs::write(repo.path.join("src/nested.rs"), "nested\nstaged\n")
            .expect("write staged nested change");
        cli.run(&repo.path, &["add", "src/nested.rs"])
            .expect("stage nested change");
        fs::write(
            repo.path.join("src/nested.rs"),
            "nested\nstaged\nworktree\n",
        )
        .expect("modify staged nested file in worktree");
        repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload partial snapshot");
        let (app, cx) = mount_repo(cx, &repo);
        let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());

        cx.update(|window, cx| window.click("file:staged:notes.txt", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert_eq!(tab.center_view(), CenterView::Diff);
            assert!(tab.selected_change_is_staged());
            let patch = &tab.diff().expect("staged diff loaded").patch;
            assert!(patch.contains("+two\n"));
            assert!(!patch.contains("+three\n"));
        });

        cx.update(|window, cx| window.click("file:unstaged:notes.txt", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert!(!tab.selected_change_is_staged());
            let patch = &tab.diff().expect("unstaged diff loaded").patch;
            assert!(patch.contains("+three\n"));
            assert!(!patch.contains("+two\n"));
        });

        focus_commit_search_shortcut(cx);
        cx.update(|window, cx| window.click("file:unstaged:notes.txt", cx));
        cx.run_until_parked();
        with_app(cx, |cx| {
            assert_eq!(tab.read(cx).center_view(), CenterView::Diff);
            assert!(tab.read(cx).diff().is_some());
        });

        focus_commit_search_shortcut(cx);
        cx.update(|window, cx| window.click("dir:staged:src", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert!(!tab.selected_change_is_staged());
            assert_eq!(tab.selected_path(), Some(Path::new("notes.txt")));
        });
        assert!(
            cx.update(|window, _| window.try_find("file:staged:src/nested.rs").is_some()),
            "clicking a directory only expands it"
        );

        cx.update(|window, cx| window.click("dir:unstaged:src", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert!(!tab.selected_change_is_staged());
            assert_eq!(tab.selected_path(), Some(Path::new("notes.txt")));
        });
        assert!(
            cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_some()),
            "clicking a directory only expands it"
        );
        cx.update(|window, cx| window.click("file:unstaged:src/nested.rs", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert!(cx.debug_bounds("diff-view").is_some());
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert_eq!(tab.selected_path(), Some(Path::new("src/nested.rs")));
            let diff = tab.diff().expect("latest nested diff loaded");
            assert_eq!(diff.path, Path::new("src/nested.rs"));
            assert!(diff.patch.contains("+worktree\n"));
        });

        cx.update(|_, cx| {
            tab.update(cx, |tab, cx| {
                tab.clear_diff();
                tab.error = Some("test diff failure".into());
                cx.notify();
            });
        });
        cx.update(|window, cx| window.render_frame(cx));
        assert!(cx.debug_bounds("diff-error").is_some());
        cx.update(|window, cx| window.click("file:unstaged:src/nested.rs", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert!(cx.debug_bounds("diff-error").is_none());
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert!(tab.error.is_none());
            assert!(tab.diff().is_some());
        });
    }

    fn diff_mode(cx: &mut gpui_kit::VisualTestContext, app: &Entity<GitHunk>) -> DiffMode {
        with_app(cx, |cx| {
            let app = app.read(cx);
            let tab = app.active_tab().expect("active repository tab").read(cx);
            let target = tab.active_diff_target().expect("active diff target");
            app.diff_states
                .peek(&(tab.id, tab.active_worktree.clone(), target))
                .expect("diff state is cached for the active target")
                .read(cx)
                .mode()
        })
    }

    fn run_diff_toolbar_switches_mode_and_returns_to_the_graph(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo();
        let (app, cx) = mount_repo(cx, &repo);

        let focus_handle = with_app(cx, |cx| app.read(cx).focus_handle.clone());
        cx.update(|window, cx| focus_handle.focus(window, cx));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            assert_eq!(
                app.read(cx)
                    .active_tab()
                    .expect("active repository tab")
                    .read(cx)
                    .center_view(),
                CenterView::Graph
            );
        });

        cx.update(|window, cx| window.click("file:unstaged:notes.txt", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert!(cx.debug_bounds("diff-view").is_some());
        assert_eq!(diff_mode(cx, &app), DiffMode::Unified);

        cx.update(|window, cx| window.click("diff-mode-split", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert_eq!(diff_mode(cx, &app), DiffMode::Split);

        cx.update(|window, cx| window.click("diff-mode-unified", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert_eq!(diff_mode(cx, &app), DiffMode::Unified);

        cx.update(|window, cx| window.click("diff-next-change", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        cx.update(|window, cx| window.click("diff-previous-change", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            assert_eq!(
                app.read(cx)
                    .active_tab()
                    .expect("active repository tab")
                    .read(cx)
                    .center_view(),
                CenterView::Diff
            );
        });
        assert!(cx.debug_bounds("diff-view").is_some());

        let focus_handle = with_app(cx, |cx| app.read(cx).focus_handle.clone());
        cx.update(|window, cx| focus_handle.focus(window, cx));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            assert_eq!(
                app.read(cx)
                    .active_tab()
                    .expect("active repository tab")
                    .read(cx)
                    .center_view(),
                CenterView::Graph
            );
        });
        assert!(cx.debug_bounds("diff-view").is_none());
        assert!(cx.debug_bounds("commit-history-view").is_some());

        cx.update(|window, cx| window.click("file:unstaged:notes.txt", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert!(cx.debug_bounds("diff-view").is_some());

        cx.update(|window, cx| window.click("diff-close", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            assert_eq!(
                app.read(cx)
                    .active_tab()
                    .expect("active repository tab")
                    .read(cx)
                    .center_view(),
                CenterView::Graph
            );
        });
        assert!(cx.debug_bounds("diff-view").is_none());
        assert!(cx.debug_bounds("commit-history-view").is_some());
    }

    fn run_diff_mode_persists_across_files(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo();
        let (app, cx) = mount_repo(cx, &repo);

        cx.update(|window, cx| window.click("file:unstaged:notes.txt", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert_eq!(diff_mode(cx, &app), DiffMode::Unified);

        cx.update(|window, cx| window.click("diff-mode-split", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert_eq!(diff_mode(cx, &app), DiffMode::Split);
        assert_eq!(
            with_app(cx, |cx| app.read(cx).settings.diff_mode),
            DiffMode::Split,
            "the chosen layout is written to the saved settings"
        );

        cx.update(|window, cx| window.click("file:unstaged:README.md", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert_eq!(diff_mode(cx, &app), DiffMode::Split);

        cx.update(|window, cx| window.click("diff-mode-unified", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert_eq!(diff_mode(cx, &app), DiffMode::Unified);

        cx.update(|window, cx| window.click("file:unstaged:notes.txt", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert_eq!(diff_mode(cx, &app), DiffMode::Unified);
    }

    fn run_commit_file_selection_opens_the_central_diff(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo_with_parent();
        let (app, cx) = mount_repo(cx, &repo);
        let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
        click_graph_row(cx, 0, gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));

        cx.update(|window, cx| window.click("file:notes.txt", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert_eq!(tab.center_view(), CenterView::Diff);
            let diff = tab.diff().expect("commit diff loaded");
            assert_eq!(diff.path, Path::new("notes.txt"));
            assert!(diff.patch.contains("+three\n"));
        });
        assert!(cx.debug_bounds("diff-view").is_some());

        focus_commit_search_shortcut(cx);
        cx.update(|window, cx| window.click("file:notes.txt", cx));
        cx.run_until_parked();
        with_app(cx, |cx| {
            assert_eq!(tab.read(cx).center_view(), CenterView::Diff);
            assert!(tab.read(cx).diff().is_some());
        });
    }

    fn run_commit_directory_toggles_without_opening_a_diff(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo_with_directory_history();
        let (app, cx) = mount_repo(cx, &repo);
        let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
        click_graph_row(cx, 0, gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert_eq!(tab.center_view(), CenterView::Graph);
            assert_eq!(tab.selected_commit_path(), None);
            assert!(tab.diff().is_none());
        });
        assert!(cx.update(|window, _| window.try_find("file:src/one.rs").is_none()));
        assert!(cx.debug_bounds("diff-view").is_none());

        cx.update(|window, cx| window.click("dir:src", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert!(cx.update(|window, _| window.try_find("file:src/one.rs").is_some()));
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert_eq!(tab.center_view(), CenterView::Graph);
            assert_eq!(tab.selected_commit_path(), None);
            assert!(tab.diff().is_none());
        });
        assert!(cx.debug_bounds("diff-view").is_none());

        cx.update(|window, cx| window.click("dir:src", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert!(cx.update(|window, _| window.try_find("file:src/one.rs").is_none()));
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert_eq!(tab.center_view(), CenterView::Graph);
            assert_eq!(tab.selected_commit_path(), None);
            assert!(tab.diff().is_none());
        });
        assert!(cx.debug_bounds("diff-view").is_none());

        cx.update(|window, cx| window.click("dir:src", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        cx.update(|window, cx| window.click("file:src/one.rs", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert_eq!(tab.selected_commit_path(), Some(Path::new("src/one.rs")));
            assert_eq!(tab.center_view(), CenterView::Diff);
            let diff = tab.diff().expect("commit file diff loaded");
            assert_eq!(diff.path, Path::new("src/one.rs"));
        });
        assert!(cx.debug_bounds("diff-view").is_some());
    }

    fn run_comparison_directory_toggles_without_opening_a_diff(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo_with_directory_history();
        let (app, cx) = mount_repo(cx, &repo);
        let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
        #[cfg(target_os = "macos")]
        let modifiers = gpui_kit::Modifiers::command();
        #[cfg(not(target_os = "macos"))]
        let modifiers = gpui_kit::Modifiers::control();
        click_graph_row(cx, 2, modifiers);
        click_graph_row(cx, 0, modifiers);
        cx.update(|_, cx| app.update(cx, |app, cx| app.swap_comparison(cx)));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let history = repo.history.commits.as_slice();
            assert_eq!(
                tab.read(cx).comparison_pair(),
                Some(git_core::CommitPair::new(history[2].oid, history[0].oid))
            );
        });
        let preview_path = with_app(cx, |cx| {
            tab.read(cx)
                .comparison_selected_path()
                .map(Path::to_path_buf)
        })
        .expect("the comparison previews its first changed file");

        cx.update(|window, cx| window.click("dir:src", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert!(cx.update(|window, _| window.try_find("file:src/one.rs").is_some()));
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert_eq!(
                tab.comparison_selected_path(),
                Some(preview_path.as_path()),
                "clicking a directory keeps the previous file selection"
            );
            assert_eq!(tab.center_view(), CenterView::Graph);
            assert!(
                tab.comparison_diff()
                    .is_none_or(|diff| diff.path != Path::new("src")),
                "clicking a directory does not load its merged diff"
            );
        });
        assert!(cx.debug_bounds("diff-view").is_none());

        cx.update(|window, cx| window.click("dir:src", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert!(cx.update(|window, _| window.try_find("file:src/one.rs").is_none()));
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert_eq!(
                tab.comparison_selected_path(),
                Some(preview_path.as_path()),
                "collapsing a directory keeps the previous file selection"
            );
            assert_eq!(tab.center_view(), CenterView::Graph);
            assert!(
                tab.comparison_diff()
                    .is_none_or(|diff| diff.path != Path::new("src"))
            );
        });
        assert!(cx.debug_bounds("diff-view").is_none());

        cx.update(|window, cx| window.click("dir:src", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        cx.update(|window, cx| window.click("file:src/one.rs", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert_eq!(
                tab.comparison_selected_path(),
                Some(Path::new("src/one.rs"))
            );
            assert_eq!(tab.center_view(), CenterView::Diff);
            let diff = tab.comparison_diff().expect("comparison file diff loaded");
            assert_eq!(diff.path, Path::new("src/one.rs"));
        });
        assert!(cx.debug_bounds("diff-view").is_some());
        assert!(cx.debug_bounds("comparison-diff").is_none());
    }

    fn run_file_clicks_replace_history_and_close_tabs_through_the_ui(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let repo = test_repo();
        let (app, cx) = mount_repo(cx, &repo);
        with_app(cx, |cx| {
            assert_eq!(
                app.read(cx).active_tab().unwrap().read(cx).center_view(),
                CenterView::Graph
            );
        });
        assert!(cx.debug_bounds("commit-history-view").is_some());
        assert!(cx.debug_bounds("diff-view").is_none());
        assert!(cx.debug_bounds("show-history-action").is_none());
        assert!(cx.debug_bounds("show-changes").is_none());

        let date_handle = cx
            .debug_bounds("commit-date-resize-header")
            .expect("date resize handle is laid out");
        drag(cx, date_handle.center(), gpui_kit::px(24.0));
        let widths = with_app(cx, |cx| app.read(cx).commit_graph_column_widths);
        assert_eq!(widths[CommitGraphColumn::Date.index()], 100.0);
        assert_eq!(widths[CommitGraphColumn::Author.index()], 80.0);

        cx.update(|window, cx| window.click("file:unstaged:notes.txt", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
        with_app(cx, |cx| {
            assert_eq!(tab.read(cx).center_view(), CenterView::Diff);
            let diff = tab.read(cx).diff().expect("commit diff is loaded");
            assert!(diff.rows.iter().any(|row| {
                matches!(row, DiffRow::CodeLine { content, .. } if content.as_ref() == "one")
            }));
        });
        assert!(cx.debug_bounds("commit-history-view").is_none());
        assert!(cx.debug_bounds("diff-view").is_some());
        assert!(cx.debug_bounds("show-history-action").is_none());
        assert!(cx.debug_bounds("show-changes").is_none());

        focus_commit_search_shortcut(cx);
        with_app(cx, |cx| {
            assert_eq!(tab.read(cx).center_view(), CenterView::Graph);
        });
        assert!(cx.debug_bounds("commit-history-view").is_some());
        assert!(cx.debug_bounds("show-history-action").is_none());
        assert!(cx.debug_bounds("show-changes").is_none());

        let second = cx.new(|_| RepoTab::new(2, repo.path.clone()));
        second.update(cx, |tab, cx| {
            tab.apply_snapshot(repo.snapshot.clone());
            tab.apply_history(repo.history.clone(), repo.graph.clone());
            cx.notify();
        });
        app.update(cx, |app, cx| {
            app.tabs.push(AppTab::repository(2, second.clone()));
            app.active_tab = Some(1);
            cx.notify();
        });
        cx.update(|window, cx| window.render_frame(cx));
        cx.update(|window, cx| window.click(("close-app-tab", 1_u64), cx));
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.tabs.len(), 1);
            assert_eq!(app.active_tab, Some(0));
            assert_eq!(app.tabs[0].repository.as_ref().unwrap().read(cx).id, 2);
        });
    }

    fn run_file_staging_actions_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo();
        let (app, cx) = mount_repo(cx, &repo);
        assert!(cx.update(|window, _| window.try_find("unstage-all-changes").is_none()));
        let group = cx.update(|window, _| window.find("group:unstaged").bounds());
        let batch = cx.update(|window, _| window.find("stage-all-changes").bounds());
        assert!((group.center().y - batch.center().y).abs() <= gpui_kit::px(1.));

        cx.update(|window, cx| window.click("file:unstaged:notes.txt", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let row = cx.update(|window, _| window.find("file:unstaged:README.md").bounds());
        cx.simulate_mouse_move(row.center(), None, gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.update(|window, cx| window.click("file:unstaged:README.md:stage", cx));
        cx.run_until_parked();
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert_eq!(
                tab.selected_path(),
                Some(PathBuf::from("notes.txt").as_path())
            );
            let change = tab
                .changes()
                .iter()
                .find(|change| change.path == *"README.md")
                .unwrap();
            assert!(change.staged.is_some());
        });

        cx.update(|window, cx| window.draw(cx).clear(cx));
        let row = cx.update(|window, _| window.find("file:staged:README.md").bounds());
        cx.simulate_mouse_move(row.center(), None, gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.update(|window, cx| window.click("file:staged:README.md:stage", cx));
        cx.run_until_parked();
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert!(
                tab.changes()
                    .iter()
                    .find(|change| change.path == *"README.md")
                    .unwrap()
                    .staged
                    .is_none()
            );
        });

        cx.update(|window, cx| window.click("stage-all-changes", cx));
        cx.run_until_parked();
        with_app(cx, |cx| {
            assert!(
                app.read(cx)
                    .active_tab()
                    .unwrap()
                    .read(cx)
                    .changes()
                    .iter()
                    .all(|change| change.staged.is_some())
            );
        });

        cx.update(|window, cx| window.click("unstage-all-changes", cx));
        cx.run_until_parked();
        with_app(cx, |cx| {
            assert!(
                app.read(cx)
                    .active_tab()
                    .unwrap()
                    .read(cx)
                    .changes()
                    .iter()
                    .all(|change| change.staged.is_none())
            );
        });
    }

    #[test]
    fn file_staging_actions_do_not_select_files_and_update_the_repository() {
        with_test_context(
            "file_staging_actions_do_not_select_files_and_update_the_repository",
            run_file_staging_actions_through_the_ui,
        );
    }

    fn run_sidebar_groups_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
        let repo = sidebar_repo();
        let (app, cx) = mount_repo(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let headers = [
            (SidebarGroup::Local, "Local"),
            (SidebarGroup::Remote, "Remote"),
            (SidebarGroup::Stashes, "Stashes"),
            (SidebarGroup::Tags, "Tags"),
            (SidebarGroup::Worktrees, "Worktrees"),
            (SidebarGroup::Submodules, "Submodules"),
        ];
        let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
        let tab_id = with_app(cx, |cx| tab.read(cx).id);
        let mut previous_y = None;
        for (group, title) in headers {
            let expanded = !group.collapsed_by_default();
            let label = if expanded {
                format!("Collapse {title}")
            } else {
                format!("Expand {title}")
            };
            let header =
                cx.update(|window, _| window.find(sidebar_header(tab_id, &format!("{group:?}"))));
            assert!(header.visible(), "{title} header is visible");
            let origin_y = header.bounds().origin.y;
            if let Some(prev_y) = previous_y {
                assert!(prev_y < origin_y, "{title} header follows previous group");
            }
            previous_y = Some(origin_y);
            assert_eq!(header.label(), Some(label.as_str()));
            assert_eq!(header.expanded(), Some(expanded));
            with_app(cx, |cx| {
                assert_eq!(
                    tab.read(cx).is_sidebar_group_collapsed(group),
                    group.collapsed_by_default(),
                    "{title} matches default collapsed state"
                );
            });
        }
        assert!(!element_exists(cx, sidebar_header(tab_id, "Branches")));

        app.update(cx, |app, cx| {
            let tab = app.active_tab().expect("sidebar tab").clone();
            tab.update(cx, |tab, cx| {
                let mut snapshot = tab.snapshot.clone().expect("sidebar snapshot");
                snapshot.tags = (0..100).map(|index| format!("tag-{index}")).collect();
                snapshot.sidebar_fingerprint += 1;
                tab.apply_snapshot(snapshot);
                tab.toggle_sidebar_group(SidebarGroup::Local);
                tab.toggle_sidebar_group(SidebarGroup::Tags);
                cx.notify();
            });
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        for (group, title) in headers {
            let header =
                cx.update(|window, _| window.find(sidebar_header(tab_id, &format!("{group:?}"))));
            assert!(header.visible(), "{title} header stays visible");
        }

        cx.update(|window, cx| {
            window.scroll(
                gpui_kit::ElementId::Name(format!("sidebar-entry-{tab_id}-Tags-tag-0").into()),
                gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
                    gpui_kit::px(0.),
                    gpui_kit::px(-10_000.),
                )),
                cx,
            );
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(element_exists(
            cx,
            gpui_kit::ElementId::Name(format!("sidebar-entry-{tab_id}-Tags-tag-99").into())
        ));
        assert!(element_exists(cx, sidebar_header(tab_id, "Tags")));
        assert!(element_exists(cx, sidebar_header(tab_id, "Submodules")));
        let submodules_header =
            cx.update(|window, _| window.find(sidebar_header(tab_id, "Submodules")));
        assert!(submodules_header.visible());
        assert_eq!(submodules_header.label(), Some("Expand Submodules"));
        assert_eq!(submodules_header.expanded(), Some(false));

        cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            let snapshot = tab.snapshot.as_ref().unwrap();
            assert_eq!(snapshot.tags.len(), 100);
            assert_eq!(snapshot.tags[0], "tag-0");
            assert_eq!(snapshot.tags[99], "tag-99");
            assert_eq!(snapshot.stashes.len(), 1);
            assert_eq!(snapshot.remote_branches, ["origin/main"]);
            assert_eq!(snapshot.branches, ["feature/review", "main"]);
        });

        let tags_header = sidebar_header(tab_id, "Tags");
        cx.update(|window, cx| window.click(tags_header, cx));
        cx.run_until_parked();
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert!(!tab.is_sidebar_collapsed());
            assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Tags));
            assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Stashes));
            assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Remote));
            assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Local));
            assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Worktrees));
            assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Submodules));
        });
    }

    #[test]
    fn sidebar_shows_tags_stashes_remote_and_local_groups() {
        with_test_context(
            "sidebar_shows_tags_stashes_remote_and_local_groups",
            run_sidebar_groups_through_the_ui,
        );
    }

    fn right_click_element(cx: &mut gpui_kit::VisualTestContext, id: gpui_kit::ElementId) {
        let position = cx.update(|window, _| window.find(id).bounds().center());
        cx.update(|window, cx| {
            window.pointer_down(position, gpui_kit::MouseButton::Right, cx);
            window.pointer_up(position, gpui_kit::MouseButton::Right, cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    }

    fn sidebar_entry(tab_id: u64, group: &str, identity: &str) -> gpui_kit::ElementId {
        gpui_kit::ElementId::Name(format!("sidebar-entry-{tab_id}-{group}-{identity}").into())
    }

    fn menu_has_label(cx: &mut gpui_kit::VisualTestContext, label: &str) -> bool {
        cx.update(|window, _| window.try_find_by_label(label).is_some())
    }

    fn run_sidebar_right_click_opens_the_menu_on_the_first_press(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        rust_i18n::set_locale("en");
        let repo = sidebar_repo();
        let (app, cx) = mount_repo(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
        let tab_id = with_app(cx, |cx| tab.read(cx).id);
        let stash_reference = with_app(cx, |cx| {
            tab.read(cx)
                .snapshot
                .as_ref()
                .expect("sidebar snapshot")
                .stashes[0]
                .reference
                .clone()
        });
        let checkout_label = crate::t!("sidebar_menu.checkout_tag", name = "v1.0.0").to_string();
        let apply_label =
            crate::t!("sidebar_menu.apply_stash", reference = &stash_reference).to_string();
        let head_before = GitCli::default()
            .output(&repo.path, &["rev-parse", "HEAD"], None)
            .expect("read HEAD before right clicks");
        assert!(
            !menu_has_label(cx, &checkout_label),
            "the menu starts closed"
        );

        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Tags"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Stashes"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        right_click_element(cx, sidebar_entry(tab_id, "Tags", "v1.0.0"));

        assert!(
            menu_has_label(cx, &checkout_label),
            "the first right click opens the tag context menu"
        );
        with_app(cx, |cx| {
            assert!(
                app.read(cx)
                    .sidebar_view
                    .read(cx)
                    .selected_entry()
                    .is_none(),
                "a right click must not select the entry"
            );
        });

        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        right_click_element(cx, sidebar_entry(tab_id, "Stashes", &stash_reference));

        assert!(
            menu_has_label(cx, &apply_label),
            "the first right click on a stash opens its context menu"
        );
        assert!(
            !menu_has_label(cx, &checkout_label),
            "the previous entry's menu is closed"
        );
        with_app(cx, |cx| {
            assert!(
                app.read(cx)
                    .sidebar_view
                    .read(cx)
                    .selected_entry()
                    .is_none(),
                "right clicking a stash must not select it"
            );
        });

        click_graph_row(cx, 1, gpui_kit::Modifiers::default());
        assert!(
            !menu_has_label(cx, &apply_label),
            "clicking outside the menu dismisses it"
        );
        let head_after = GitCli::default()
            .output(&repo.path, &["rev-parse", "HEAD"], None)
            .expect("read HEAD after right clicks");
        assert_eq!(
            head_after.stdout, head_before.stdout,
            "right clicks must not check out anything"
        );
    }

    #[test]
    fn sidebar_right_click_opens_the_menu_on_the_first_press() {
        with_test_context(
            "sidebar_right_click_opens_the_menu_on_the_first_press",
            run_sidebar_right_click_opens_the_menu_on_the_first_press,
        );
    }

    fn run_sidebar_context_menu_closes_and_reopens(cx: &mut gpui_kit::TestAppContext) {
        rust_i18n::set_locale("en");
        let repo = sidebar_repo();
        let (app, cx) = mount_repo(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
        let checkout_label = crate::t!("sidebar_menu.checkout_tag", name = "v1.0.0").to_string();

        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Tags"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        right_click_element(cx, sidebar_entry(tab_id, "Tags", "v1.0.0"));
        assert!(menu_has_label(cx, &checkout_label));

        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(
            !menu_has_label(cx, &checkout_label),
            "Escape dismisses the sidebar context menu"
        );

        cx.simulate_keystrokes("shift-f10");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(
            menu_has_label(cx, &checkout_label),
            "dismissing returns focus to the entry, so Shift+F10 reopens the menu"
        );

        cx.simulate_keystrokes("shift-f10");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(
            !menu_has_label(cx, &checkout_label),
            "Shift+F10 on an open menu closes it"
        );
    }

    #[test]
    fn sidebar_context_menu_closes_and_reopens() {
        with_test_context(
            "sidebar_context_menu_closes_and_reopens",
            run_sidebar_context_menu_closes_and_reopens,
        );
    }

    fn run_sidebar_context_menu_action_reuses_the_active_app_borrow(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        rust_i18n::set_locale("en");
        let repo = sidebar_repo();
        let (app, cx) = mount_repo(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);

        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Tags"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        right_click_element(cx, sidebar_entry(tab_id, "Tags", "v1.0.0"));
        let checkout_label = crate::t!("sidebar_menu.checkout_tag", name = "v1.0.0").to_string();
        assert!(menu_has_label(cx, &checkout_label));
        click_label(cx, &checkout_label);
        cx.run_until_parked();

        let cli = GitCli::default();
        assert!(
            !cli.output_unchecked(&repo.path, &["symbolic-ref", "HEAD"], None)
                .expect("inspect HEAD after tag checkout")
                .status
                .success(),
            "checking out the tag detaches HEAD"
        );
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert!(tab.busy.is_none());
            assert!(tab.error.is_none());
            assert_eq!(
                tab.notice.as_deref(),
                Some(crate::t!("commit.branch_switched").as_ref())
            );
        });
    }

    #[test]
    fn sidebar_context_menu_action_reuses_the_active_app_borrow() {
        with_test_context(
            "sidebar_context_menu_action_reuses_the_active_app_borrow",
            run_sidebar_context_menu_action_reuses_the_active_app_borrow,
        );
    }

    fn double_click_element(cx: &mut gpui_kit::VisualTestContext, id: gpui_kit::ElementId) {
        let position = cx.update(|window, _| window.find(id).bounds().center());
        let modifiers = gpui_kit::Modifiers::default();
        cx.simulate_mouse_move(position, None, modifiers);
        for click_count in 1..=2 {
            cx.simulate_event(gpui_kit::MouseDownEvent {
                button: gpui_kit::MouseButton::Left,
                position,
                modifiers,
                click_count,
                first_mouse: false,
            });
            cx.simulate_event(gpui_kit::MouseUpEvent {
                button: gpui_kit::MouseButton::Left,
                position,
                modifiers,
                click_count,
            });
        }
        cx.run_until_parked();
    }

    fn run_submodule_entry_requires_double_click(cx: &mut gpui_kit::TestAppContext) {
        rust_i18n::set_locale("en");
        let repo = submodule_repo();
        let (app, cx) = mount_repo(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);

        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Submodules"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let entry = sidebar_entry(tab_id, "Submodules", "vendor/lib");
        assert!(
            element_exists(cx, entry.clone()),
            "submodule entry is visible"
        );

        cx.update(|window, cx| window.click(entry.clone(), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(
                app.tabs.len(),
                1,
                "a single click must not open the submodule"
            );
            assert!(app.open_error.is_none());
            assert!(
                app.sidebar_view.read(cx).selected_entry().is_none(),
                "a single click must not select the submodule entry"
            );
        });

        double_click_element(cx, entry);
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.tabs.len(), 1, "the submodule opens in the current tab");
            let tab = app.active_tab().expect("active tab");
            let tab = tab.read(cx);
            assert!(
                tab.active_worktree.ends_with("vendor/lib"),
                "the submodule becomes the active worktree"
            );
            assert_eq!(
                tab.parent_stack,
                vec![std::fs::canonicalize(&repo.path).unwrap()],
                "the parent repository stays in the breadcrumb chain"
            );
            assert_eq!(
                std::fs::canonicalize(&tab.path).unwrap(),
                std::fs::canonicalize(&repo.path).unwrap(),
                "the tab keeps the parent repository identity"
            );
        });
        assert!(cx.debug_bounds("repo-breadcrumb").is_some());
        assert!(cx.debug_bounds("submodule-breadcrumb").is_some());

        cx.update(|window, cx| window.click(("repo-crumb", tab_id), cx));
        cx.run_until_parked();
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.tabs.len(), 1);
            let tab = app.active_tab().expect("active tab");
            let tab = tab.read(cx);
            assert_eq!(
                tab.active_worktree,
                std::fs::canonicalize(&repo.path).unwrap()
            );
            assert!(tab.parent_stack.is_empty());
        });
    }

    #[test]
    fn submodule_entry_requires_double_click() {
        with_test_context(
            "submodule_entry_requires_double_click",
            run_submodule_entry_requires_double_click,
        );
    }

    fn sidebar_menu_button(tab_id: u64, group: &str, identity: &str) -> gpui_kit::ElementId {
        gpui_kit::ElementId::Name(
            format!("sidebar-entry-menu:sidebar-entry-{tab_id}-{group}-{identity}").into(),
        )
    }

    fn run_sidebar_menu_button_opens_the_context_menu(cx: &mut gpui_kit::TestAppContext) {
        rust_i18n::set_locale("en");
        let repo = sidebar_repo();
        let (app, cx) = mount_repo(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);

        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Tags"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let entry = sidebar_entry(tab_id, "Tags", "v1.0.0");
        let menu_button = sidebar_menu_button(tab_id, "Tags", "v1.0.0");
        let checkout_label = crate::t!("sidebar_menu.checkout_tag", name = "v1.0.0").to_string();
        let head_before = GitCli::default()
            .output(&repo.path, &["rev-parse", "HEAD"], None)
            .expect("read HEAD before opening the menu");
        assert!(
            !menu_has_label(cx, &checkout_label),
            "the menu starts closed"
        );

        let row_bounds = cx.update(|window, _| window.find(entry).bounds());
        cx.simulate_mouse_move(row_bounds.center(), None, gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(
            element_exists(cx, menu_button.clone()),
            "the trailing menu button is laid out inside the hovered row"
        );

        let button_bounds = cx.update(|window, _| window.find(menu_button).bounds());
        cx.simulate_mouse_move(button_bounds.center(), None, gpui_kit::Modifiers::default());
        cx.simulate_click(button_bounds.center(), gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert!(
            menu_has_label(cx, &checkout_label),
            "clicking the row menu button opens the same context menu"
        );
        with_app(cx, |cx| {
            assert!(
                app.read(cx)
                    .sidebar_view
                    .read(cx)
                    .selected_entry()
                    .is_none(),
                "the menu button must not select the entry"
            );
        });
        let head_after = GitCli::default()
            .output(&repo.path, &["rev-parse", "HEAD"], None)
            .expect("read HEAD after opening the menu");
        assert_eq!(
            head_after.stdout, head_before.stdout,
            "opening the row menu must not check out anything"
        );

        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(
            !menu_has_label(cx, &checkout_label),
            "escape dismisses the row menu"
        );
    }

    #[test]
    fn sidebar_menu_button_keeps_the_menu_focused() {
        with_test_context(
            "sidebar_menu_button_keeps_the_menu_focused",
            run_sidebar_menu_button_keeps_the_menu_focused,
        );
    }

    fn run_sidebar_menu_button_keeps_the_menu_focused(cx: &mut gpui_kit::TestAppContext) {
        rust_i18n::set_locale("en");
        let repo = sidebar_repo();
        let (app, cx) = mount_repo(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Tags"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let entry = sidebar_entry(tab_id, "Tags", "v1.0.0");
        let menu_button = sidebar_menu_button(tab_id, "Tags", "v1.0.0");
        let checkout_label = crate::t!("sidebar_menu.checkout_tag", name = "v1.0.0").to_string();

        let row_bounds = cx.update(|window, _| window.find(entry).bounds());
        cx.simulate_mouse_move(row_bounds.center(), None, gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let button_bounds = cx.update(|window, _| window.find(menu_button).bounds());
        cx.simulate_mouse_move(button_bounds.center(), None, gpui_kit::Modifiers::default());
        cx.simulate_click(button_bounds.center(), gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(menu_has_label(cx, &checkout_label), "the menu opens");

        cx.simulate_keystrokes("down");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let cli = GitCli::default();
        assert!(
            !cli.output_unchecked(&repo.path, &["symbolic-ref", "HEAD"], None)
                .expect("inspect HEAD after keyboard activation")
                .status
                .success(),
            "the menu keeps focus after opening from the row menu button"
        );
        assert!(
            !menu_has_label(cx, &checkout_label),
            "activating an item closes the menu"
        );
    }

    #[test]
    fn sidebar_right_click_on_the_row_menu_button_opens_the_menu() {
        with_test_context(
            "sidebar_right_click_on_the_row_menu_button_opens_the_menu",
            run_sidebar_right_click_on_the_row_menu_button_opens_the_menu,
        );
    }

    fn run_sidebar_right_click_on_the_row_menu_button_opens_the_menu(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        rust_i18n::set_locale("en");
        let repo = sidebar_repo();
        let (app, cx) = mount_repo(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Tags"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let checkout_label = crate::t!("sidebar_menu.checkout_tag", name = "v1.0.0").to_string();

        let row_bounds = cx.update(|window, _| {
            window
                .find(sidebar_entry(tab_id, "Tags", "v1.0.0"))
                .bounds()
        });
        cx.simulate_mouse_move(row_bounds.center(), None, gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        right_click_element(cx, sidebar_menu_button(tab_id, "Tags", "v1.0.0"));
        assert!(
            menu_has_label(cx, &checkout_label),
            "a right click on the row menu button opens the menu"
        );
    }

    #[test]
    fn sidebar_right_click_switches_rows_while_a_menu_is_open() {
        with_test_context(
            "sidebar_right_click_switches_rows_while_a_menu_is_open",
            run_sidebar_right_click_switches_rows_while_a_menu_is_open,
        );
    }

    fn run_sidebar_right_click_switches_rows_while_a_menu_is_open(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        rust_i18n::set_locale("en");
        let repo = sidebar_repo();
        let (app, cx) = mount_repo(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Tags"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let tag_checkout = crate::t!("sidebar_menu.checkout_tag", name = "v1.0.0").to_string();
        let branch_menu = crate::t!("commit_menu.create_tag").to_string();

        right_click_element(cx, sidebar_entry(tab_id, "Tags", "v1.0.0"));
        assert!(menu_has_label(cx, &tag_checkout), "the tag menu opens");

        right_click_element(cx, sidebar_entry(tab_id, "Local", "main"));
        assert!(
            menu_has_label(cx, &branch_menu),
            "a right click on another row opens its menu on the first press"
        );
        assert!(
            !menu_has_label(cx, &tag_checkout),
            "the previous menu is replaced"
        );
    }

    #[test]
    fn sidebar_branch_row_opens_the_commit_menu() {
        with_test_context(
            "sidebar_branch_row_opens_the_commit_menu",
            run_sidebar_branch_row_opens_the_commit_menu,
        );
    }

    fn run_sidebar_branch_row_opens_the_commit_menu(cx: &mut gpui_kit::TestAppContext) {
        rust_i18n::set_locale("en");
        let repo = sidebar_repo();
        let tip = repo.history.head.expect("test repository has HEAD");
        let (app, cx) = mount_repo(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);

        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Remote"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        right_click_element(cx, sidebar_entry(tab_id, "Remote", "origin/main"));
        assert!(
            menu_has_label(cx, &crate::t!("commit_menu.create_branch")),
            "a remote branch row shows the commit menu"
        );

        right_click_element(cx, sidebar_entry(tab_id, "Local", "main"));

        for label in commit_menu_labels() {
            assert!(
                menu_has_label(cx, &label),
                "a branch row shows the commit menu: {label}"
            );
        }
        click_checkout_detached(cx);
        cx.run_until_parked();

        let cli = GitCli::default();
        let head = cli
            .output(&repo.path, &["rev-parse", "HEAD"], None)
            .expect("read checked out HEAD");
        assert_eq!(
            String::from_utf8(head.stdout).unwrap().trim(),
            git_core::oid_hex(&tip),
            "the menu acts on the branch tip commit"
        );
    }

    fn commit_menu_labels() -> [String; 6] {
        [
            crate::t!("commit_menu.checkout").to_string(),
            crate::t!("commit_menu.create_branch").to_string(),
            crate::t!("commit_menu.cherry_pick").to_string(),
            crate::t!("commit_menu.reset_named", name = "main").to_string(),
            crate::t!("commit_menu.revert").to_string(),
            crate::t!("commit_menu.create_tag").to_string(),
        ]
    }

    #[test]
    fn sidebar_right_click_keeps_the_open_menu() {
        with_test_context(
            "sidebar_right_click_keeps_the_open_menu",
            run_sidebar_right_click_keeps_the_open_menu,
        );
    }

    fn run_sidebar_right_click_keeps_the_open_menu(cx: &mut gpui_kit::TestAppContext) {
        rust_i18n::set_locale("en");
        let repo = sidebar_repo();
        let (app, cx) = mount_repo(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Tags"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let checkout_label = crate::t!("sidebar_menu.checkout_tag", name = "v1.0.0").to_string();

        right_click_element(cx, sidebar_entry(tab_id, "Tags", "v1.0.0"));
        assert!(menu_has_label(cx, &checkout_label), "the tag menu opens");

        right_click_element(cx, sidebar_entry(tab_id, "Tags", "v1.0.0"));
        assert!(
            menu_has_label(cx, &checkout_label),
            "right clicking an open row keeps its menu visible"
        );
    }

    #[test]
    fn sidebar_menu_button_opens_the_context_menu() {
        with_test_context(
            "sidebar_menu_button_opens_the_context_menu",
            run_sidebar_menu_button_opens_the_context_menu,
        );
    }

    #[test]
    fn sidebar_context_menu_survives_a_scroll_without_travel() {
        with_test_context(
            "sidebar_context_menu_survives_a_scroll_without_travel",
            run_sidebar_context_menu_survives_a_scroll_without_travel,
        );
    }

    /// A trackpad reports scroll events that carry no travel around a
    /// two-finger click. Treating those as "the list moved" closed the menu the
    /// same press had just opened, which read as the menu flashing and closing.
    fn run_sidebar_context_menu_survives_a_scroll_without_travel(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        rust_i18n::set_locale("en");
        let repo = sidebar_repo();
        let (app, cx) = mount_repo(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Tags"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let entry = sidebar_entry(tab_id, "Tags", "v1.0.0");
        let row = cx.update(|window, _| window.find(entry.clone()).bounds());
        let checkout_label = crate::t!("sidebar_menu.checkout_tag", name = "v1.0.0").to_string();

        right_click_element(cx, entry.clone());
        assert!(menu_has_label(cx, &checkout_label), "the tag menu opens");

        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::ScrollEvent {
                    position: row.center(),
                    delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
                        gpui_kit::px(0.0),
                        gpui_kit::px(0.0),
                    )),
                    modifiers: window.modifiers(),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(
            menu_has_label(cx, &checkout_label),
            "a scroll with no travel keeps the open menu"
        );

        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::ScrollEvent {
                    position: row.center(),
                    delta: gpui_kit::ScrollDelta::Lines(gpui_kit::point(0.0, -3.0)),
                    modifiers: window.modifiers(),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(
            !menu_has_label(cx, &checkout_label),
            "a scroll that moves the list closes it"
        );
    }

    fn run_rail_flyout_entry_right_click(cx: &mut gpui_kit::TestAppContext) {
        rust_i18n::set_locale("en");
        let repo = sidebar_repo();
        let (app, cx) = mount_repo(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
        cx.update(|window, cx| {
            window.click("status-bar-sidebar-toggle", cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Tags"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let entry = rail_sidebar_id(sidebar_entry(tab_id, "Tags", "v1.0.0"));
        assert!(
            cx.update(|window, _| window.find(entry.clone()).visible()),
            "the flyout shows its entries"
        );

        right_click_element(cx, entry);

        let checkout_label = crate::t!("sidebar_menu.checkout_tag", name = "v1.0.0").to_string();
        assert!(
            menu_has_label(cx, &checkout_label),
            "the first right click opens the flyout entry's menu"
        );
    }

    #[test]
    fn rail_flyout_entry_opens_its_menu_on_the_first_right_click() {
        with_test_context(
            "rail_flyout_entry_opens_its_menu_on_the_first_right_click",
            run_rail_flyout_entry_right_click,
        );
    }

    fn run_sidebar_cache_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
        let repo = search_repo();
        let (app, cx) = mount_repo(cx, &repo);
        let sidebar_view = with_app(cx, |cx| app.read(cx).sidebar_view.clone());
        let invalidations = std::rc::Rc::new(std::cell::Cell::new(0));
        let observer_invalidations = invalidations.clone();
        let _sidebar_observer = cx.update(|_, cx| {
            cx.observe(&sidebar_view, move |_, _| {
                observer_invalidations.set(observer_invalidations.get() + 1);
            })
        });
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(320.)));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let graph_bounds = cx
            .debug_bounds("commit-history-scroll")
            .expect("graph viewport is laid out");
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: graph_bounds.center(),
                    pressed_button: None,
                    modifiers: window.modifiers(),
                }
                .to_platform_input(),
                cx,
            );
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let render_count = invalidations.get();
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::ScrollEvent {
                    position: graph_bounds.center(),
                    delta: gpui_kit::ScrollDelta::Lines(gpui_kit::point(0.0, -3.0)),
                    modifiers: window.modifiers(),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert_eq!(
            invalidations.get(),
            render_count,
            "graph scrolling should reuse the cached sidebar",
        );
        assert!(
            with_app(cx, |cx| app.read(cx).commit_graph_offset_y) > 0.0,
            "the native wheel event should move the graph down",
        );
        assert!(
            with_app(cx, |cx| app.read(cx).commit_graph_scroll.offset().y) < gpui_kit::px(0.0),
            "the graph should use the scroll owner's negative downward offset",
        );
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::ScrollEvent {
                    position: graph_bounds.center(),
                    delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
                        gpui_kit::px(0.0),
                        gpui_kit::px(-10_000.0),
                    )),
                    modifiers: window.modifiers(),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let (row_height, commit_count) = with_app(cx, |cx| {
            let app = app.read(cx);
            let tab = app.active_tab().expect("graph tab");
            (
                gpui_kit::px(app.commit_graph_row_height),
                tab.read(cx).history().expect("graph history").commits.len(),
            )
        });
        let max_offset = row_height * commit_count as f32 - graph_bounds.size.height;
        assert_eq!(
            with_app(cx, |cx| app.read(cx).commit_graph_scroll.offset().y),
            gpui_kit::px(-f32::from(max_offset.max(gpui_kit::px(0.0)))),
            "scrolling past the end should stop with the last row at the viewport bottom",
        );

        let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
        let tags_header = with_app(cx, |cx| sidebar_header(tab.read(cx).id, "Tags"));
        cx.update(|window, cx| window.click(tags_header.clone(), cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let expanded_count = invalidations.get();
        assert!(expanded_count > render_count);
        cx.update(|window, cx| window.click(tags_header.clone(), cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let mut snapshot = repo.snapshot.clone();
        snapshot.tags.push("refreshed-tag".into());
        snapshot.refs_fingerprint += 1;
        snapshot.sidebar_fingerprint += 1;
        app.update(cx, |app, cx| {
            let tab = app.active_tab().expect("sidebar tab");
            tab.update(cx, |tab, cx| {
                tab.apply_snapshot(snapshot);
                cx.notify();
            });
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.update(|window, cx| window.click(tags_header, cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let tab_id = with_app(cx, |cx| tab.read(cx).id);
        let refreshed_tag =
            gpui_kit::ElementId::Name(format!("sidebar-entry-{tab_id}-Tags-refreshed-tag").into());
        assert!(
            cx.update(|window, _| window.find(refreshed_tag).bounds())
                .size
                .height
                > gpui_kit::px(0.0),
            "a changed repository snapshot should refresh sidebar entries",
        );
    }

    #[test]
    fn graph_scroll_reuses_sidebar_until_its_state_changes() {
        with_test_context(
            "graph_scroll_reuses_sidebar_until_its_state_changes",
            run_sidebar_cache_through_the_ui,
        );
    }

    #[test]
    fn sidebar_rows_jump_to_their_commit_in_the_graph() {
        with_test_context(
            "sidebar_rows_jump_to_their_commit_in_the_graph",
            run_sidebar_commit_jump_through_the_ui,
        );
    }

    #[test]
    fn sidebar_jump_keeps_the_graph_still_when_the_commit_is_visible() {
        with_test_context(
            "sidebar_jump_keeps_the_graph_still_when_the_commit_is_visible",
            run_sidebar_visible_jump_through_the_ui,
        );
    }

    /// Clicks a sidebar row and checks that the graph selected the commit the
    /// row points at and scrolled its row to the middle of the viewport.
    fn assert_sidebar_commit_jump(
        cx: &mut gpui_kit::VisualTestContext,
        app: &Entity<GitHunk>,
        tab_id: u64,
        group: &str,
        identity: &str,
        oid: [u8; 20],
    ) {
        let entry = sidebar_entry(tab_id, group, identity);
        cx.update(|window, cx| window.click(entry, cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let (selected, offset, expected) = with_app(cx, |cx| {
            let app = app.read(cx);
            let tab = app.active_tab().expect("repository tab");
            let tab = tab.read(cx);
            let index = tab
                .commit_index_by_oid(oid)
                .unwrap_or_else(|| panic!("{identity} points at a commit in the graph"));
            let wip_offset = crate::ui::commit_row_offset_for_tab(tab);
            let total_rows = tab.history().expect("graph history").commits.len() + wip_offset;
            let viewport = f32::from(app.commit_graph_scroll.bounds().size.height);
            let content_height = app.commit_graph_row_height * total_rows as f32;
            let expected = ((index + wip_offset) as f32 * app.commit_graph_row_height
                - (viewport - app.commit_graph_row_height) * 0.5)
                .clamp(0.0, (content_height - viewport).max(0.0));
            (tab.selected_commit(), app.commit_graph_offset_y, expected)
        });
        assert_eq!(
            selected,
            Some(oid),
            "clicking {identity} selects its commit"
        );
        assert!(
            expected > 0.0,
            "{identity} should sit far enough down the graph to scroll"
        );
        assert!(
            (offset - expected).abs() < 1.0,
            "clicking {identity} should center its commit: {offset} vs {expected}"
        );
    }

    fn commit_oid_by_subject(tab: &RepoTab, subject: &str) -> [u8; 20] {
        tab.history()
            .expect("graph history")
            .commits
            .iter()
            .find(|commit| commit.subject == subject)
            .unwrap_or_else(|| panic!("history has {subject}"))
            .oid
    }

    fn run_sidebar_commit_jump_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
        rust_i18n::set_locale("en");
        let repo = sidebar_jump_repo();
        let stash_oid = repo.snapshot.stashes.first().expect("fixture stash").oid;
        let (app, cx) = mount_repo(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(560.)));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("repository tab"));
        let tab_id = with_app(cx, |cx| tab.read(cx).id);
        let branch_oid = with_app(cx, |cx| {
            commit_oid_by_subject(tab.read(cx), "Jump commit 2")
        });
        let tag_oid = with_app(cx, |cx| {
            commit_oid_by_subject(tab.read(cx), "Jump commit 3")
        });

        assert_sidebar_commit_jump(cx, &app, tab_id, "Local", "old-line", branch_oid);

        // Tags and stashes start collapsed, so their rows only exist once the
        // group is expanded.
        for group in ["Tags", "Stashes"] {
            let header = sidebar_header(tab_id, group);
            cx.update(|window, cx| window.click(header, cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }

        assert_sidebar_commit_jump(cx, &app, tab_id, "Tags", "v-early", tag_oid);
        assert_sidebar_commit_jump(cx, &app, tab_id, "Stashes", "stash@{0}", stash_oid);
    }

    /// A sidebar row whose commit is already on screen must not move the graph:
    /// only the selection changes.
    fn run_sidebar_visible_jump_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
        rust_i18n::set_locale("en");
        let repo = sidebar_jump_repo();
        let (app, cx) = mount_repo(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(560.)));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("repository tab"));
        let tab_id = with_app(cx, |cx| tab.read(cx).id);
        let branch_oid = with_app(cx, |cx| {
            commit_oid_by_subject(tab.read(cx), "Jump commit 2")
        });
        let tag_oid = with_app(cx, |cx| {
            commit_oid_by_subject(tab.read(cx), "Jump commit 3")
        });

        // Scrolling to the branch first leaves its neighbouring tag row inside
        // the viewport, which is exactly the case that used to recenter.
        assert_sidebar_commit_jump(cx, &app, tab_id, "Local", "old-line", branch_oid);
        let offset_before = with_app(cx, |cx| app.read(cx).commit_graph_offset_y);
        assert!(offset_before > 0.0, "the first jump scrolls the graph");

        let header = sidebar_header(tab_id, "Tags");
        cx.update(|window, cx| window.click(header, cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let entry = sidebar_entry(tab_id, "Tags", "v-early");
        cx.update(|window, cx| window.click(entry, cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        with_app(cx, |cx| {
            let app = app.read(cx);
            let tab = app.active_tab().expect("repository tab");
            assert_eq!(
                tab.read(cx).selected_commit(),
                Some(tag_oid),
                "clicking a visible tag still selects its commit"
            );
            assert_eq!(
                app.commit_graph_offset_y, offset_before,
                "a commit that is already on screen should not move the graph"
            );
        });
    }

    fn run_commit_search_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
        let repo = search_repo();
        let (app, cx) = mount_repo(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("commit-search-overlay").is_none());

        focus_commit_search_shortcut(cx);
        assert!(cx.debug_bounds("commit-search-overlay").is_some());
        assert!(cx.debug_bounds("commit-search-control").is_some());
        assert!(cx.debug_bounds("commit-search-previous").is_some());
        assert!(cx.debug_bounds("commit-search-next").is_some());
        cx.update(|window, cx| {
            assert!(
                app.read(cx)
                    .commit_search_input
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
            );
            window.draw(cx).clear(cx);
        });
        cx.simulate_input("graph");
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
        let layout = with_app(cx, |cx| tab.read(cx).graph_layout().unwrap().clone());
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert_eq!(tab.commit_search_query(), "graph");
            assert_eq!(tab.commit_search_match_count(), 3);
            assert_eq!(tab.commit_search_match_position(), Some(1));
            let first_match_oid = tab.commit_search_match_oid().unwrap();
            assert_eq!(tab.selected_commit(), Some(first_match_oid));
        });

        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let matching_oid = with_app(cx, |cx| {
            let tab = tab.read(cx);
            let history = tab.history().unwrap();
            let graph_rows = git_core::matching_commit_indexes(history, "graph");
            let expected_oid = history.commits[graph_rows[1]].oid;
            assert_eq!(tab.commit_search_match_position(), Some(2));
            assert_eq!(tab.selected_commit(), Some(expected_oid));
            expected_oid
        });
        cx.simulate_keystrokes("shift-enter");
        cx.run_until_parked();
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert_eq!(tab.commit_search_match_position(), Some(1));
            assert_eq!(tab.selected_commit(), tab.commit_search_match_oid());
        });
        cx.update(|window, cx| window.click("commit-search-next", cx));
        cx.run_until_parked();
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert_eq!(tab.commit_search_match_position(), Some(2));
            assert_eq!(tab.selected_commit(), Some(matching_oid));
        });

        let short_oid = git_core::oid_hex(&matching_oid)[..7].to_owned();
        replace_search_input(cx, &short_oid);
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert_eq!(tab.commit_search_match_count(), 1);
            assert_eq!(tab.commit_search_match_oid(), Some(matching_oid));
            assert_eq!(tab.selected_commit(), Some(matching_oid));
            assert!(std::sync::Arc::ptr_eq(tab.graph_layout().unwrap(), &layout));
            assert_eq!(tab.history().unwrap().commits.len(), 16);
        });

        replace_search_input(cx, "commit");
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert_eq!(tab.commit_search_match_count(), 13);
            assert_eq!(tab.commit_search_match_position(), Some(1));
        });
        for _ in 0..10 {
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
        }
        cx.update(|window, cx| window.draw(cx).clear(cx));
        with_app(cx, |cx| {
            let app = app.read(cx);
            let tab = tab.read(cx);
            assert_eq!(tab.commit_search_match_position(), Some(11));
            assert!(app.commit_graph_offset_y > 0.0);
        });

        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        with_app(cx, |cx| {
            assert_eq!(tab.read(cx).commit_search_query(), "");
            assert_eq!(tab.read(cx).commit_search_match_count(), 0);
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("commit-search-overlay").is_none());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(
                !app.read(cx)
                    .commit_search_input
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
            );
        });

        focus_commit_search_shortcut(cx);
        cx.simulate_input("graph");
        cx.run_until_parked();
        let second = cx.new(|_| RepoTab::new(2, repo.path.clone()));
        second.update(cx, |tab, cx| {
            tab.apply_snapshot(repo.snapshot.clone());
            tab.apply_history(repo.history.clone(), repo.graph.clone());
            cx.notify();
        });
        app.update(cx, |app, cx| {
            app.tabs.push(AppTab::repository(2, second.clone()));
            app.active_tab = Some(1);
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        with_app(cx, |cx| {
            let active = app.read(cx).active_tab().unwrap();
            assert_eq!(active.read(cx).commit_search_query(), "");
            assert_eq!(
                app.read(cx).commit_search_input.read(cx).value().as_ref(),
                ""
            );
        });
        cx.update(|window, cx| window.click(("repo-tab", 1_u64), cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        with_app(cx, |cx| {
            let active = app.read(cx).active_tab().unwrap();
            assert_eq!(active.read(cx).commit_search_query(), "graph");
            assert_eq!(
                app.read(cx).commit_search_input.read(cx).value().as_ref(),
                "graph"
            );
        });
    }

    #[test]
    fn commit_search_matches_navigates_reveals_and_restores_per_tab() {
        with_test_context(
            "commit_search_matches_navigates_reveals_and_restores_per_tab",
            run_commit_search_through_the_ui,
        );
    }

    fn run_commit_search_overlay_toggles_with_the_keyboard(cx: &mut gpui_kit::TestAppContext) {
        let repo = search_repo();
        let (app, cx) = mount_repo(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("commit-search-overlay").is_none());

        focus_commit_search_shortcut(cx);
        assert!(cx.debug_bounds("commit-search-overlay").is_some());
        cx.update(|window, cx| {
            assert!(app.read(cx).commit_search_open);
            assert!(
                app.read(cx)
                    .commit_search_input
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
            );
        });

        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("commit-search-overlay").is_none());
        let root_focus = with_app(cx, |cx| app.read(cx).focus_handle.clone());
        with_app(cx, |cx| {
            assert!(!app.read(cx).commit_search_open);
            assert_eq!(
                app.read(cx)
                    .active_tab()
                    .unwrap()
                    .read(cx)
                    .commit_search_query(),
                ""
            );
        });
        cx.update(|window, cx| {
            assert!(
                !app.read(cx)
                    .commit_search_input
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
            );
            assert!(root_focus.is_focused(window));
        });
    }

    #[test]
    fn commit_search_overlay_opens_and_closes_with_the_keyboard() {
        with_test_context(
            "commit_search_overlay_opens_and_closes_with_the_keyboard",
            run_commit_search_overlay_toggles_with_the_keyboard,
        );
    }

    fn run_commit_author_filter_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
        let repo = author_filter_repo();
        let (app, cx) = mount_repo(cx, &repo);
        let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
        tab.update(cx, |tab, cx| {
            tab.show_graph();
            cx.notify();
        });
        app.update(cx, |_, cx| cx.notify());
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1600.), gpui_kit::px(900.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| {
            assert_eq!(tab.read(cx).center_view(), CenterView::Graph)
        });
        assert!(cx.debug_bounds("commit-history-view").is_some());

        let layout = with_app(cx, |cx| tab.read(cx).graph_layout().unwrap().clone());
        let selected = with_app(cx, |cx| tab.read(cx).selected_commit());
        let commit_count = with_app(cx, |cx| tab.read(cx).history().unwrap().commits.len());
        let combo_state = with_app(cx, |cx| {
            app.read(cx)
                .commit_author_filter_comboboxes
                .values()
                .next()
                .expect("author combobox created")
                .clone()
        });
        cx.focus(&combo_state);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|window, cx| {
            for _ in 0..6 {
                window.draw(cx).clear(cx);
            }
            assert!(window.try_find_by_label("Clear author filter").is_some());
        });
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert!(tab.commit_author_filter_active());
            assert_eq!(tab.commit_author_match_oids().len(), 1);
        });

        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert_eq!(tab.commit_author_match_oids().len(), 2);
        });

        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            let clear = window
                .find_by_label("Clear author filter")
                .bounds()
                .center();
            window.pointer_down(clear, gpui_kit::MouseButton::Left, cx);
            window.pointer_up(clear, gpui_kit::MouseButton::Left, cx);
        });
        cx.run_until_parked();
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert!(!tab.commit_author_filter_active());
            assert!(tab.commit_author_match_oids().is_empty());
            assert_eq!(tab.selected_commit(), selected);
            assert_eq!(tab.history().unwrap().commits.len(), commit_count);
            assert!(std::sync::Arc::ptr_eq(tab.graph_layout().unwrap(), &layout));
        });
    }

    #[test]
    fn commit_author_filter_multiselects_and_clears_without_changing_graph() {
        with_test_context(
            "commit_author_filter_multiselects_and_clears_without_changing_graph",
            run_commit_author_filter_through_the_ui,
        );
    }

    #[test]
    fn switching_to_an_option_like_branch_does_not_reset_another_branch() {
        with_test_context(
            "switching_to_an_option_like_branch_does_not_reset_another_branch",
            |cx| {
                let repo = test_repo();
                let cli = GitCli::default();
                cli.run(&repo.path, &["branch", "victim"])
                    .expect("create victim branch");
                let victim = cli
                    .output(&repo.path, &["rev-parse", "victim"], None)
                    .expect("read victim branch")
                    .stdout;
                cli.output(
                    &repo.path,
                    &[
                        "-c",
                        "user.name=GitHunk Tests",
                        "-c",
                        "user.email=githunk@example.invalid",
                        "-c",
                        "commit.gpgsign=false",
                        "commit",
                        "--allow-empty",
                        "-m",
                        "Advance main",
                    ],
                    None,
                )
                .expect("advance main beyond victim");
                cli.run(&repo.path, &["update-ref", "refs/heads/-Cvictim", "HEAD"])
                    .expect("create option-like branch");
                let (app, cx) = mount_repo(cx, &repo);

                app.update(cx, |app, cx| app.switch_branch("-Cvictim".into(), cx));
                cx.run_until_parked();

                let head = cli
                    .output(&repo.path, &["symbolic-ref", "--short", "HEAD"], None)
                    .expect("read current branch")
                    .stdout;
                assert_eq!(String::from_utf8(head).unwrap().trim(), "-Cvictim");
                let victim_after = cli
                    .output(&repo.path, &["rev-parse", "victim"], None)
                    .expect("read victim branch after switching")
                    .stdout;
                assert_eq!(victim_after, victim);
            },
        );
    }

    #[test]
    fn stale_worktree_diff_completion_allows_the_same_file_to_reload() {
        with_test_context(
            "stale_worktree_diff_completion_allows_the_same_file_to_reload",
            |cx| {
                let repo = test_repo();
                let (app, cx) = mount_repo(cx, &repo);
                let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
                let (target, generation, worktree, diff_generation) = tab.update(cx, |tab, _| {
                    tab.select("notes.txt".into());
                    let target = ActiveDiff::Worktree {
                        path: "notes.txt".into(),
                    };
                    let diff_generation = tab.begin_diff_load(target.clone()).unwrap();
                    (
                        target,
                        tab.generation,
                        tab.active_worktree.clone(),
                        diff_generation,
                    )
                });
                fs::write(repo.path.join("notes.txt"), "one\nfresh\n")
                    .expect("update diff fixture");
                tab.update(cx, |tab, _| tab.generation += 1);
                let stale = git_core::FileDiff {
                    path: "notes.txt".into(),
                    rows: std::sync::Arc::new(Vec::new()),
                    patch: "stale".into(),
                    added: 0,
                    removed: 0,
                    fingerprint: 0,
                };
                app.update(cx, |app, cx| {
                    app.finish_diff_load_timed(
                        tab.clone(),
                        target.clone(),
                        generation,
                        worktree,
                        diff_generation,
                        Ok((stale, Vec::new())),
                        None,
                        cx,
                    );
                });
                assert!(with_app(cx, |cx| tab.read(cx).diff().is_none()));

                app.update(cx, |app, cx| app.load_diff(tab.clone(), cx));
                cx.run_until_parked();
                with_app(cx, |cx| {
                    assert!(
                        tab.read(cx)
                            .diff()
                            .is_some_and(|diff| diff.patch.contains("+fresh"))
                    );
                });
            },
        );
    }

    #[test]
    fn stale_comparison_request_retries_after_returning_to_the_original_worktree() {
        with_test_context(
            "stale_comparison_request_retries_after_returning_to_the_original_worktree",
            |cx| {
                let repo = author_filter_repo();
                let (app, cx) = mount_repo(cx, &repo);
                let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
                let worktree_a = repo.path.clone();
                let worktree_b = repo.path.join("linked-worktree");
                let (pair, generation) = tab.update(cx, |tab, _| {
                    let earlier = repo.history.commits[0].oid;
                    let later = repo.history.commits[1].oid;
                    tab.toggle_commit_selection(earlier);
                    let pair = tab.toggle_commit_selection(later).unwrap();
                    assert!(tab.begin_comparison_files_load(pair));
                    (pair, tab.generation)
                });
                let request_key = with_app(cx, |cx| {
                    (
                        tab.read(cx).id,
                        worktree_a.clone(),
                        Comparison::Commits(pair),
                    )
                });
                app.update(cx, |app, _| {
                    app.comparison_file_requests.insert(request_key.clone());
                });
                assert!(tab.update(cx, |tab, _| tab.begin_worktree_switch(worktree_b.clone())));
                let mut snapshot_b = repo.snapshot.clone();
                snapshot_b.context.work_dir = worktree_b.clone();
                snapshot_b.context.git_dir = worktree_b.join(".git");
                tab.update(cx, |tab, _| tab.apply_snapshot(snapshot_b));
                assert!(tab.update(cx, |tab, _| tab.begin_worktree_switch(worktree_a.clone())));
                tab.update(cx, |tab, _| tab.apply_snapshot(repo.snapshot.clone()));

                app.update(cx, |app, cx| {
                    app.load_comparison_files(tab.clone(), Comparison::Commits(pair), cx)
                });
                with_app(cx, |cx| {
                    assert!(app.read(cx).comparison_file_requests.contains(&request_key));
                    assert!(tab.read(cx).comparison_files(pair).is_none());
                });
                app.update(cx, |app, cx| {
                    app.comparison_file_requests.remove(&request_key);
                    app.finish_comparison_files_load(
                        tab.clone(),
                        worktree_a,
                        Comparison::Commits(pair),
                        generation,
                        Ok(Vec::new()),
                        cx,
                    );
                });
                cx.run_until_parked();

                with_app(cx, |cx| {
                    let tab = tab.read(cx);
                    assert!(!tab.comparison_files_loading(pair));
                    assert!(
                        tab.comparison_files(pair)
                            .is_some_and(|files| !files.is_empty())
                    );
                    assert!(app.read(cx).comparison_file_requests.is_empty());
                });
            },
        );
    }

    #[test]
    fn file_clicks_replace_history_and_close_tabs_through_the_ui() {
        with_test_context(
            "file_clicks_replace_history_and_close_tabs_through_the_ui",
            run_file_clicks_replace_history_and_close_tabs_through_the_ui,
        );
    }

    #[test]
    fn file_selection_loads_each_section_and_reopens_from_graph() {
        with_test_context(
            "file_selection_loads_each_section_and_reopens_from_graph",
            run_file_selection_loads_each_section_and_reopens_from_graph,
        );
    }

    #[test]
    fn diff_toolbar_switches_mode_and_returns_to_the_graph() {
        with_test_context(
            "diff_toolbar_switches_mode_and_returns_to_the_graph",
            run_diff_toolbar_switches_mode_and_returns_to_the_graph,
        );
    }

    #[test]
    fn diff_mode_persists_across_files() {
        with_test_context(
            "diff_mode_persists_across_files",
            run_diff_mode_persists_across_files,
        );
    }

    #[test]
    fn commit_file_selection_opens_the_central_diff() {
        with_test_context(
            "commit_file_selection_opens_the_central_diff",
            run_commit_file_selection_opens_the_central_diff,
        );
    }

    #[test]
    fn commit_directory_toggles_without_opening_a_diff() {
        with_test_context(
            "commit_directory_toggles_without_opening_a_diff",
            run_commit_directory_toggles_without_opening_a_diff,
        );
    }

    #[test]
    fn comparison_directory_toggles_without_opening_a_diff() {
        with_test_context(
            "comparison_directory_toggles_without_opening_a_diff",
            run_comparison_directory_toggles_without_opening_a_diff,
        );
    }

    #[test]
    fn stage_all_stages_tracked_and_untracked_changes() {
        let repo = test_repo();
        let cli = GitCli::default();
        fs::create_dir(repo.path.join("src")).expect("create source directory");
        fs::write(repo.path.join("src/new.rs"), "new\n").expect("write untracked file");

        stage_all_changes(&cli, &repo.snapshot.context).expect("stage all changes");
        let snapshot = load_snapshot(&repo.path, &cli).expect("reload staged repository");

        assert!(!snapshot.changes.is_empty());
        assert!(snapshot.changes.iter().all(|change| change.is_staged()));
        assert!(
            snapshot
                .changes
                .iter()
                .any(|change| change.path.as_os_str() == "src/new.rs")
        );
    }

    #[test]
    fn unstage_all_restores_the_worktree_changes_with_head() {
        let repo = test_repo();
        let cli = GitCli::default();
        stage_all_changes(&cli, &repo.snapshot.context).expect("stage all changes");

        unstage_all_changes(&cli, &repo.snapshot.context).expect("unstage all changes");
        let snapshot = load_snapshot(&repo.path, &cli).expect("reload unstaged repository");

        assert!(!snapshot.changes.is_empty());
        assert!(snapshot.changes.iter().all(|change| !change.is_staged()));
        assert!(
            snapshot
                .changes
                .iter()
                .all(|change| change.unstaged.is_some())
        );
    }

    #[test]
    fn unstage_all_without_head_removes_only_the_index_entries() {
        let path = unborn_repo();
        let cli = GitCli::default();
        let snapshot = load_snapshot(&path, &cli).expect("load unborn repository");

        unstage_all_changes(&cli, &snapshot.context).expect("unstage unborn repository");
        let tracked = cli
            .output(&path, &["ls-files"], None)
            .expect("list unborn repository index");
        let reloaded = load_snapshot(&path, &cli).expect("reload unborn repository");

        assert!(
            String::from_utf8(tracked.stdout)
                .expect("UTF-8 index paths")
                .trim()
                .is_empty()
        );
        assert!(path.join("first.txt").is_file());
        assert!(reloaded.changes.iter().any(|change| {
            change.path.as_os_str() == "first.txt"
                && change.staged.is_none()
                && change.unstaged == Some(git_core::ChangeKind::Untracked)
        }));
        fs::remove_dir_all(path).expect("remove unborn test repository");
    }

    #[test]
    fn changed_files_controls_expand_switch_view_and_run_bulk_operations() {
        with_test_context(
            "changed_files_controls_expand_switch_view_and_run_bulk_operations",
            |cx| {
                let mut repo = test_repo();
                fs::create_dir(repo.path.join("src")).expect("create source directory");
                fs::write(repo.path.join("src/nested.rs"), "nested\n")
                    .expect("write nested change");
                repo.snapshot = load_snapshot(&repo.path, &GitCli::default())
                    .expect("reload nested test repository");
                let (app, cx) = mount_repo(cx, &repo);
                cx.run_until_parked();
                cx.update(|window, cx| window.render_frame(cx));

                assert!(
                    cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_none())
                );
                cx.update(|window, cx| window.click("toggle-all-file-items", cx));
                cx.update(|window, cx| window.render_frame(cx));
                assert!(
                    cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_some())
                );

                cx.update(|window, cx| window.click("toggle-all-file-items", cx));
                cx.update(|window, cx| window.render_frame(cx));
                assert!(
                    cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_none())
                );
                cx.update(|window, cx| window.click("toggle-all-file-items", cx));
                cx.update(|window, cx| window.render_frame(cx));
                assert!(
                    cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_some())
                );

                cx.update(|window, cx| window.click("toggle-changed-files-view", cx));
                cx.update(|window, cx| window.render_frame(cx));
                with_app(cx, |cx| {
                    assert_eq!(app.read(cx).file_tree_view, crate::ui::FileTreeView::List);
                });
                assert!(
                    cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_some())
                );
                assert!(cx.update(|window, _| window.try_find("expand-unstaged").is_none()));
                assert!(cx.update(|window, _| window.try_find("toggle-all-file-items").is_some()));

                cx.update(|window, cx| window.click("stage-all-changes", cx));
                cx.run_until_parked();
                cx.update(|window, cx| window.render_frame(cx));
                with_app(cx, |cx| {
                    let tab = app.read(cx).active_tab().unwrap().read(cx);
                    assert!(tab.busy.is_none());
                    assert!(!tab.changes().is_empty());
                    assert!(tab.changes().iter().all(|change| change.is_staged()));
                });
                assert!(
                    cx.update(|window, _| window.try_find("file:staged:src/nested.rs").is_some())
                );

                cx.update(|window, cx| window.click("unstage-all-changes", cx));
                cx.run_until_parked();
                cx.update(|window, cx| window.render_frame(cx));
                with_app(cx, |cx| {
                    let tab = app.read(cx).active_tab().unwrap().read(cx);
                    assert!(tab.busy.is_none());
                    assert!(tab.changes().iter().all(|change| !change.is_staged()));
                    assert!(tab.changes().iter().all(|change| change.unstaged.is_some()));
                });
            },
        );
    }

    #[test]
    fn directory_rows_expand_without_changing_the_selected_file_diff() {
        with_test_context(
            "directory_rows_expand_without_changing_the_selected_file_diff",
            |cx| {
                let mut repo = test_repo();
                fs::create_dir(repo.path.join("src")).expect("create source directory");
                fs::write(repo.path.join("src/nested.rs"), "nested\n")
                    .expect("write nested change");
                repo.snapshot = load_snapshot(&repo.path, &GitCli::default())
                    .expect("reload nested test repository");
                let (app, cx) = mount_repo(cx, &repo);
                let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
                cx.update(|window, cx| window.render_frame(cx));

                with_app(cx, |cx| assert_eq!(tab.read(cx).selected_path(), None));
                assert!(
                    cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_none())
                );

                cx.update(|window, cx| window.click("toggle-all-file-items", cx));
                cx.run_until_parked();
                cx.update(|window, cx| window.render_frame(cx));
                assert!(
                    cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_some())
                );

                cx.update(|window, cx| window.click("dir:unstaged:src", cx));
                cx.run_until_parked();
                cx.update(|window, cx| window.render_frame(cx));
                with_app(cx, |cx| {
                    let tab = tab.read(cx);
                    assert_eq!(tab.selected_path(), None);
                    assert!(tab.diff().is_none());
                });
                assert!(
                    cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_none()),
                    "clicking an expanded directory collapses it"
                );

                cx.update(|window, cx| window.click("dir:unstaged:src", cx));
                cx.run_until_parked();
                cx.update(|window, cx| window.render_frame(cx));
                with_app(cx, |cx| assert_eq!(tab.read(cx).selected_path(), None));
                assert!(
                    cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_some()),
                    "clicking a collapsed directory expands it"
                );

                cx.update(|window, cx| window.click("file:unstaged:src/nested.rs", cx));
                cx.run_until_parked();
                cx.update(|window, cx| window.render_frame(cx));
                with_app(cx, |cx| {
                    let tab = tab.read(cx);
                    assert_eq!(tab.selected_path(), Some(Path::new("src/nested.rs")));
                    assert_eq!(tab.center_view(), CenterView::Diff);
                    assert!(tab.diff().is_some());
                });

                cx.update(|window, cx| window.click("dir:unstaged:src", cx));
                cx.run_until_parked();
                cx.update(|window, cx| window.render_frame(cx));
                with_app(cx, |cx| {
                    assert_eq!(
                        tab.read(cx).selected_path(),
                        Some(Path::new("src/nested.rs"))
                    );
                });

                cx.update(|window, cx| window.click("toggle-changed-files-view", cx));
                cx.run_until_parked();
                cx.update(|window, cx| window.render_frame(cx));
                with_app(cx, |cx| {
                    let app = app.read(cx);
                    assert_eq!(app.file_tree_view, crate::ui::FileTreeView::List);
                    assert_eq!(
                        app.active_tab().unwrap().read(cx).selected_path(),
                        Some(Path::new("src/nested.rs"))
                    );
                });
                assert!(
                    cx.update(|window, _| window.try_find("file:unstaged:src/nested.rs").is_some()),
                    "list view shows flat file rows"
                );
                assert!(
                    cx.update(|window, _| window.try_find("dir:unstaged:src").is_none()),
                    "list view has no directory rows"
                );
            },
        );
    }

    #[test]
    fn bulk_operation_completion_is_rejected_after_a_worktree_switch() {
        with_test_context(
            "bulk_operation_completion_is_rejected_after_a_worktree_switch",
            |cx| {
                let repo = test_repo();
                let (app, cx) = mount_repo(cx, &repo);
                let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
                app.update(cx, |app, cx| app.stage_all(cx));
                assert!(with_app(cx, |cx| tab.read(cx).busy.is_some()));

                let target = repo.path.join("other-worktree");
                assert!(tab.update(cx, |tab, _| tab.begin_worktree_switch(target.clone())));
                let mut target_snapshot = repo.snapshot.clone();
                target_snapshot.context.work_dir = target.clone();
                target_snapshot.context.git_dir = target.join(".git");
                target_snapshot.changes.clear();
                tab.update(cx, |tab, _| tab.apply_snapshot(target_snapshot));
                let generation = with_app(cx, |cx| tab.read(cx).generation);
                cx.run_until_parked();

                with_app(cx, |cx| {
                    let tab = tab.read(cx);
                    assert_eq!(tab.active_worktree, target);
                    assert!(tab.busy.is_none());
                    assert!(tab.changes().is_empty());
                    assert_eq!(tab.generation, generation);
                });
            },
        );
    }

    #[test]
    fn custom_command_results_are_rejected_after_tab_or_generation_changes() {
        with_test_context(
            "custom_command_results_are_rejected_after_tab_or_generation_changes",
            |cx| {
                let repo = test_repo();
                let (app, cx) = mount_repo(cx, &repo);
                let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
                let worktree = with_app(cx, |cx| tab.read(cx).active_worktree.clone());
                let generation = with_app(cx, |cx| tab.read(cx).generation);
                let operation = tab.update(cx, |tab, _| tab.begin_operation());

                with_app(cx, |cx| {
                    assert!(!custom_command_result_is_stale(
                        tab.read(cx),
                        &worktree,
                        generation,
                        operation
                    ));
                });
                tab.update(cx, |tab, _| tab.active_worktree = repo.path.join("other"));
                with_app(cx, |cx| {
                    assert!(custom_command_result_is_stale(
                        tab.read(cx),
                        &worktree,
                        generation,
                        operation
                    ));
                });
                tab.update(cx, |tab, _| tab.active_worktree = worktree.clone());
                tab.update(cx, |tab, _| tab.generation += 1);
                with_app(cx, |cx| {
                    assert!(custom_command_result_is_stale(
                        tab.read(cx),
                        &worktree,
                        generation,
                        operation
                    ));
                });
                tab.update(cx, |tab, _| tab.generation -= 1);
                tab.update(cx, |tab, _| {
                    tab.begin_operation();
                });
                with_app(cx, |cx| {
                    assert!(custom_command_result_is_stale(
                        tab.read(cx),
                        &worktree,
                        generation,
                        operation
                    ));
                });
            },
        );
    }

    #[test]
    fn commit_menu_lists_only_configured_custom_commands() {
        with_test_context("commit_menu_lists_only_configured_custom_commands", |cx| {
            let repo = test_repo();
            let (app, cx) = mount_repo(cx, &repo);
            assert!(with_app(cx, |cx| app
                .read(cx)
                .custom_menu_commands()
                .is_empty()));

            let commands = vec![
                CustomCommand {
                    id: "first".into(),
                    name: "Open file".into(),
                    program: "/usr/bin/true".into(),
                    args: "\"{file}\"".into(),
                },
                CustomCommand {
                    id: "second".into(),
                    name: "Log commit".into(),
                    program: "/usr/bin/echo".into(),
                    args: "{short_commit}".into(),
                },
                CustomCommand::empty(),
            ];
            let visible = commands[..2].to_vec();
            app.update(cx, |app, cx| {
                app.settings.custom_commands = commands;
                cx.notify();
            });
            assert_eq!(
                with_app(cx, |cx| app.read(cx).custom_menu_commands()),
                visible
            );
        });
    }

    #[test]
    fn custom_command_reports_unavailable_file_placeholder() {
        with_test_context(
            "custom_command_reports_unavailable_file_placeholder",
            |cx| {
                let repo = test_repo();
                let (app, cx) = mount_repo(cx, &repo);
                let oid = repo.history.head.expect("test repository has a commit");
                let command = CustomCommand {
                    id: "file-command".into(),
                    name: "Open file".into(),
                    program: "/usr/bin/true".into(),
                    args: "{file}".into(),
                };
                let started = app.update(cx, |app, cx| {
                    let tab = app.active_tab().expect("active repository tab");
                    app.run_custom_command(tab, command, oid, cx)
                });
                assert!(!started);
                with_app(cx, |cx| {
                    let tab = app.read(cx).active_tab().expect("active repository tab");
                    let tab = tab.read(cx);
                    assert!(tab.busy.is_none());
                    assert!(
                        tab.error
                            .as_ref()
                            .is_some_and(|error| error.contains("{file}"))
                    );
                });
            },
        );
    }

    #[test]
    fn configured_custom_command_is_reachable_from_the_context_menu() {
        with_test_context(
            "configured_custom_command_is_reachable_from_the_context_menu",
            |cx| {
                let repo = test_repo();
                let (app, cx) = mount_repo(cx, &repo);
                app.update(cx, |app, cx| {
                    app.settings.custom_commands = vec![CustomCommand {
                        id: "menu-command".into(),
                        name: "UI Command".into(),
                        program: "git".into(),
                        args: "--version".into(),
                    }];
                    cx.notify();
                });
                cx.run_until_parked();
                cx.update(|window, cx| window.draw(cx).clear(cx));

                right_click_graph_row(cx, 0);
                assert!(cx.update(|window, _| {
                    window
                        .try_find_by_label(crate::t!("commit_menu.copy_short_sha").as_ref())
                        .is_some()
                }));
                assert!(cx.update(|window, _| {
                    window
                        .try_find_by_label(crate::t!("commit_menu.compare_worktree").as_ref())
                        .is_some()
                }));
                assert!(cx.update(|window, _| window.try_find_by_label("UI Command").is_some()));
                hover_label(cx, "UI Command");
                click_label(cx, "UI Command");
                cx.run_until_parked();
                with_app(cx, |cx| {
                    let tab = app.read(cx).active_tab().expect("active repository tab");
                    let tab = tab.read(cx);
                    assert!(tab.busy.is_none());
                    assert!(tab.error.is_none());
                });
            },
        );
    }

    #[cfg(unix)]
    #[test]
    fn custom_command_runs_in_background_and_reports_success() {
        with_test_context(
            "custom_command_runs_in_background_and_reports_success",
            |cx| {
                let repo = test_repo();
                let (app, cx) = mount_repo(cx, &repo);
                let oid = repo.history.head.expect("test repository has a commit");
                let command = CustomCommand {
                    id: "success-command".into(),
                    name: "Check commit".into(),
                    program: "/usr/bin/true".into(),
                    args: "{commit} {short_commit}".into(),
                };
                let started = app.update(cx, |app, cx| {
                    let tab = app.active_tab().expect("active repository tab");
                    app.run_custom_command(tab, command, oid, cx)
                });
                assert!(started);
                assert!(with_app(cx, |cx| {
                    app.read(cx)
                        .active_tab()
                        .expect("active repository tab")
                        .read(cx)
                        .busy
                        .is_some()
                }));
                cx.run_until_parked();
                with_app(cx, |cx| {
                    let tab = app.read(cx).active_tab().expect("active repository tab");
                    let tab = tab.read(cx);
                    assert!(tab.busy.is_none());
                    assert!(tab.error.is_none());
                    assert!(
                        tab.notice
                            .as_ref()
                            .is_some_and(|notice| notice.contains("Check commit"))
                    );
                });
            },
        );
    }

    #[test]
    fn first_page_graph_layout_matches_full_history_prefix() {
        let repo = test_repo();
        let cli = GitCli::default();
        let dated_cli = |when: &str| {
            let env = std::collections::HashMap::from([
                ("GIT_AUTHOR_DATE".to_string(), when.to_string()),
                ("GIT_COMMITTER_DATE".to_string(), when.to_string()),
            ]);
            GitCli::with_environment(ShellEnvironment(Arc::new(env)))
        };
        let commit_at = |when: &str, message: &str| {
            dated_cli(when)
                .run(
                    &repo.path,
                    &[
                        "-c",
                        "user.name=GitHunk Tests",
                        "-c",
                        "user.email=githunk@example.invalid",
                        "-c",
                        "commit.gpgsign=false",
                        "commit",
                        "--allow-empty",
                        "-qm",
                        message,
                    ],
                )
                .expect("create dated commit");
        };

        cli.run(&repo.path, &["checkout", "-qb", "feature"])
            .expect("create feature branch");
        commit_at("2030-01-01T00:00:01Z", "feature 1");
        commit_at("2030-01-01T00:00:02Z", "feature 2");
        cli.run(&repo.path, &["checkout", "-q", "main"])
            .expect("switch to main");
        commit_at("2030-01-01T00:00:03Z", "main 1");
        dated_cli("2030-01-01T00:00:04Z")
            .run(
                &repo.path,
                &[
                    "-c",
                    "user.name=GitHunk Tests",
                    "-c",
                    "user.email=githunk@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "merge",
                    "--no-ff",
                    "-qm",
                    "merge feature",
                    "feature",
                ],
            )
            .expect("merge feature branch");
        cli.run(&repo.path, &["checkout", "-qb", "side", "HEAD~2"])
            .expect("create side branch from initial commit");
        commit_at("2030-01-01T00:00:05Z", "side tip");

        let context = repo.snapshot.context.clone();
        let limit = 3;
        let page = load_history_page(&context, &cli, limit).expect("load first page");
        assert_eq!(page.commits.len(), limit);
        let full = load_history(&context, &cli).expect("load full history");
        assert!(full.commits.len() > limit);

        let page_layout = layout_history_graph(&page, page.is_complete(), false);
        let full_layout = layout_history_graph(&full, true, false);

        assert_eq!(page_layout.rows, full_layout.rows[..limit]);
        assert_eq!(
            page_layout.lane_colors,
            full_layout.lane_colors[..page_layout.lane_count]
        );
        for (commit, row) in page.commits.iter().zip(&page_layout.rows) {
            if !commit.parents.is_empty() {
                assert!(
                    !row.outgoing_lanes.is_empty(),
                    "non-root commit {} must keep outgoing lanes on truncated first page",
                    commit.subject
                );
            }
        }
    }

    #[test]
    fn first_page_with_stash_keeps_truncated_flag_and_outgoing_lanes() {
        let mut repo = test_repo();
        let cli = GitCli::default();
        for index in 0..4 {
            fs::write(repo.path.join("notes.txt"), format!("step {index}\n")).expect("write file");
            cli.run(&repo.path, &["add", "."]).expect("stage file");
            cli.output(
                &repo.path,
                &[
                    "-c",
                    "user.name=GitHunk Tests",
                    "-c",
                    "user.email=githunk@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-qm",
                    &format!("commit {index}"),
                ],
                None,
            )
            .expect("commit step");
        }
        fs::write(repo.path.join("notes.txt"), "dirty tracked\n").expect("dirty tracked");
        fs::write(repo.path.join("untracked.txt"), "untracked\n").expect("untracked");
        cli.run(&repo.path, &["stash", "push", "-u", "-qm", "stash page"])
            .expect("create stash with untracked files");
        repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload snapshot");

        let limit = 4;
        let page = load_history_page(&repo.snapshot.context, &cli, limit).expect("load first page");
        assert!(page.commits.len() < limit);
        assert!(!page.is_complete());

        let page_layout = layout_history_graph(&page, page.is_complete(), false);
        for (commit, row) in page.commits.iter().zip(&page_layout.rows) {
            if !commit.parents.is_empty() {
                assert!(
                    !row.outgoing_lanes.is_empty(),
                    "commit {} must keep its outgoing lane even when stash stripping shrank page below limit",
                    commit.subject
                );
            }
        }
    }

    #[test]
    fn sidebar_custom_dash_grouping_renders_and_collapses_nested_folders() {
        with_test_context(
            "sidebar_custom_dash_grouping_renders_and_collapses_nested_folders",
            |cx| {
                let mut repo = test_repo();
                let cli = GitCli::default();
                let branch_name = "20260115-dev-featSampleItemsPanelSimpleBatchEdit";
                cli.run(&repo.path, &["branch", branch_name])
                    .expect("create nested branch fixture");
                repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload snapshot");

                let (app, cx) = mount_repo(cx, &repo);
                cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
                app.update(cx, |app, cx| {
                    let id = app.settings.branch_grouping_separator.rules()[0].id.clone();
                    app.set_branch_grouping_rule_pattern(id, "-".into(), cx);
                });
                cx.run_until_parked();
                cx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                    window.draw(cx).clear(cx);
                });

                let tab_id = with_app(cx, |cx| {
                    app.read(cx).active_tab().expect("active tab").read(cx).id
                });
                let root_folder = crate::state::repo_tab::SidebarFolderId::new(
                    SidebarGroup::Local,
                    vec!["20260115".into()],
                );
                let dev_folder = crate::state::repo_tab::SidebarFolderId::new(
                    SidebarGroup::Local,
                    vec!["20260115".into(), "dev".into()],
                );
                let root_id = sidebar_entry(tab_id, "Local", &root_folder.identity());
                let dev_id = sidebar_entry(tab_id, "Local", &dev_folder.identity());
                let leaf_id = sidebar_entry(tab_id, "Local", branch_name);

                assert!(element_exists(cx, root_id.clone()));
                assert!(element_exists(cx, dev_id.clone()));
                assert!(element_exists(cx, leaf_id.clone()));
                cx.update(|window, _| {
                    let root_bounds = window.find(root_id.clone()).bounds();
                    let dev_bounds = window.find(dev_id.clone()).bounds();
                    let leaf_bounds = window.find(leaf_id.clone()).bounds();
                    assert!(root_bounds.origin.y < dev_bounds.origin.y);
                    assert!(dev_bounds.origin.y < leaf_bounds.origin.y);
                });

                cx.update(|window, cx| window.click(dev_id.clone(), cx));
                cx.run_until_parked();
                cx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                    window.draw(cx).clear(cx);
                });
                assert!(element_exists(cx, root_id));
                assert!(element_exists(cx, dev_id));
                assert!(!element_exists(cx, leaf_id));
            },
        );
    }

    #[test]
    fn default_window_size_scales_comfortably_across_displays() {
        assert_eq!(
            super::default_window_size(None),
            gpui_kit::size(gpui_kit::px(1800.), gpui_kit::px(1080.)),
        );
        assert_eq!(
            super::default_window_size(Some(gpui_kit::size(
                gpui_kit::px(1512.),
                gpui_kit::px(944.),
            ))),
            gpui_kit::size(gpui_kit::px(1512.), gpui_kit::px(944.)),
        );
        assert_eq!(
            super::default_window_size(Some(gpui_kit::size(
                gpui_kit::px(1728.),
                gpui_kit::px(1079.),
            ))),
            gpui_kit::size(gpui_kit::px(1728.), gpui_kit::px(1060.)),
        );
        assert_eq!(
            super::default_window_size(Some(gpui_kit::size(
                gpui_kit::px(1920.),
                gpui_kit::px(1040.),
            ))),
            gpui_kit::size(gpui_kit::px(1766.), gpui_kit::px(1040.)),
        );
        assert_eq!(
            super::default_window_size(Some(gpui_kit::size(
                gpui_kit::px(2560.),
                gpui_kit::px(1415.),
            ))),
            gpui_kit::size(gpui_kit::px(2048.), gpui_kit::px(1240.)),
        );
    }

    #[test]
    fn commit_message_textarea_grows_when_inspector_splitter_resizes() {
        with_test_context(
            "commit_message_textarea_grows_when_inspector_splitter_resizes",
            |cx| {
                let repo = test_repo();
                let (app, cx) = mount_repo(cx, &repo);
                cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(760.)));
                cx.run_until_parked();
                cx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                    window.draw(cx).clear(cx);
                });

                let box_before = cx
                    .debug_bounds("commit-box")
                    .expect("commit box is laid out");
                let wrapper_before = cx
                    .debug_bounds("commit-message")
                    .expect("commit message wrapper is laid out");
                let input_before = with_app(cx, |cx| {
                    app.read(cx)
                        .commit_input
                        .read(cx)
                        .input_bounds()
                        .size
                        .height
                });

                let from = gpui_kit::point(box_before.center().x, box_before.top());
                let to = gpui_kit::point(from.x, from.y - gpui_kit::px(140.));
                cx.update(|window, cx| window.drag(from, to, cx));
                cx.run_until_parked();
                cx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                    window.draw(cx).clear(cx);
                });

                let wrapper_after = cx
                    .debug_bounds("commit-message")
                    .expect("commit message wrapper stays laid out");
                let input_after = with_app(cx, |cx| {
                    app.read(cx)
                        .commit_input
                        .read(cx)
                        .input_bounds()
                        .size
                        .height
                });

                assert!(
                    wrapper_after.size.height > wrapper_before.size.height + gpui_kit::px(60.),
                    "expected commit message wrapper height {:?} to grow well beyond {:?}",
                    wrapper_after.size.height,
                    wrapper_before.size.height,
                );
                assert!(
                    input_after > input_before + gpui_kit::px(60.),
                    "expected inner Textarea height {:?} to grow well beyond {:?}",
                    input_after,
                    input_before,
                );

                let focus = with_app(cx, |cx| app.read(cx).commit_input.read(cx).focus_handle(cx));
                cx.update(|window, cx| focus.focus(window, cx));
                cx.simulate_input("Subject line\nBody details");
                cx.run_until_parked();
                with_app(cx, |cx| {
                    let tab = app.read(cx).active_tab().expect("active tab").read(cx);
                    assert_eq!(tab.commit_message(), "Subject line\nBody details");
                });
            },
        );
    }

    #[test]
    fn sidebar_fuzzy_search_filters_counts_expands_and_restores_groups() {
        with_test_context(
            "sidebar_fuzzy_search_filters_counts_expands_and_restores_groups",
            |cx| {
                let repo = sidebar_repo();
                let (app, cx) = mount_repo(cx, &repo);
                cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
                cx.run_until_parked();
                cx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                    window.draw(cx).clear(cx);
                });

                let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("active tab"));
                let tab_id = with_app(cx, |cx| tab.read(cx).id);
                let tag_entry = sidebar_entry(tab_id, "Tags", "v1.0.0");
                let feature_entry = sidebar_entry(tab_id, "Local", "feature/review");
                let main_entry = sidebar_entry(tab_id, "Local", "main");

                // Tags starts collapsed by default.
                assert!(!element_exists(cx, tag_entry.clone()));
                assert!(element_exists(cx, feature_entry.clone()));
                assert!(cx.debug_bounds("sidebar-search-control").is_some());
                assert!(cx.debug_bounds("sidebar-search-count").is_none());

                // Type fuzzy query targeting the collapsed Tags group ("v100" -> "v1.0.0").
                let search_focus = with_app(cx, |cx| {
                    app.read(cx).sidebar_search_input.read(cx).focus_handle(cx)
                });
                cx.update(|window, cx| search_focus.focus(window, cx));
                cx.simulate_input("v100");
                cx.run_until_parked();
                cx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                    window.draw(cx).clear(cx);
                });

                assert!(cx.debug_bounds("sidebar-search-count").is_some());
                assert!(element_exists(cx, tag_entry.clone()));
                assert!(!element_exists(cx, main_entry.clone()));
                assert!(!element_exists(cx, feature_entry.clone()));
                with_app(cx, |cx| {
                    let tab = tab.read(cx);
                    assert_eq!(tab.sidebar_search_query(), "v100");
                    assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Tags));
                });

                // Unmatched query renders empty state.
                replace_search_input(cx, "zzz-no-match");
                cx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                    window.draw(cx).clear(cx);
                });
                assert!(cx.debug_bounds("sidebar-search-empty").is_some());

                // Pressing Escape clears the sidebar search and restores original collapse state.
                cx.update(|window, cx| search_focus.focus(window, cx));
                cx.simulate_keystrokes("escape");
                cx.run_until_parked();
                cx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                    window.draw(cx).clear(cx);
                });
                assert!(cx.debug_bounds("sidebar-search-count").is_none());
                assert!(cx.debug_bounds("sidebar-search-empty").is_none());
                assert!(!element_exists(cx, tag_entry));
                assert!(element_exists(cx, feature_entry));
                with_app(cx, |cx| {
                    assert_eq!(tab.read(cx).sidebar_search_query(), "");
                    assert!(tab.read(cx).is_sidebar_group_collapsed(SidebarGroup::Tags));
                });

                // Search query is isolated per tab.
                cx.update(|window, cx| search_focus.focus(window, cx));
                cx.simulate_input("review");
                cx.run_until_parked();
                let second = cx.new(|_| RepoTab::new(2, repo.path.clone()));
                second.update(cx, |second_tab, cx| {
                    second_tab.apply_snapshot(repo.snapshot.clone());
                    cx.notify();
                });
                app.update(cx, |app, cx| {
                    app.tabs.push(AppTab::repository(2, second.clone()));
                    app.active_tab = Some(1);
                    cx.notify();
                });
                cx.run_until_parked();
                cx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                    window.draw(cx).clear(cx);
                });
                with_app(cx, |cx| {
                    assert_eq!(
                        app.read(cx).sidebar_search_input.read(cx).value().as_ref(),
                        ""
                    );
                });
                cx.update(|window, cx| window.click(("repo-tab", 1_u64), cx));
                cx.run_until_parked();
                cx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                    window.draw(cx).clear(cx);
                });
                with_app(cx, |cx| {
                    assert_eq!(
                        app.read(cx).sidebar_search_input.read(cx).value().as_ref(),
                        "review"
                    );
                });
            },
        );
    }

    fn clear_and_type_into(
        cx: &mut gpui_kit::VisualTestContext,
        element_id: &'static str,
        text: &str,
    ) {
        let bounds = cx.update(|window, _| window.find(element_id).bounds());
        let target = gpui_kit::point(bounds.left() + gpui_kit::px(32.), bounds.center().y);
        cx.simulate_click(target, gpui_kit::Modifiers::default());
        cx.run_until_parked();
        #[cfg(target_os = "macos")]
        cx.simulate_keystrokes("cmd-a backspace");
        #[cfg(not(target_os = "macos"))]
        cx.simulate_keystrokes("ctrl-a backspace");
        cx.simulate_input(text);
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    }

    #[test]
    fn sidebar_remote_header_add_remote_dialog_and_validation() {
        with_test_context("sidebar_remote_header_add_remote", |cx| {
            rust_i18n::set_locale("en");
            let repo = test_repo_with_parent();
            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(760.)));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
            let tab_id = with_app(cx, |cx| tab.read(cx).id);

            // Right-clicking the Remote header opens the popup menu with "Add remote…".
            right_click_element(cx, sidebar_header(tab_id, "Remote"));
            assert!(cx.update(|window, _| window.try_find("popup-menu").is_some()));
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            assert!(cx.update(|window, _| window.try_find("popup-menu").is_none()));

            // Hovering the Remote header exposes the `+` button without toggling collapse.
            let header_bounds = cx
                .debug_bounds("sidebar-header-remote")
                .expect("remote header laid out");
            cx.simulate_mouse_move(header_bounds.center(), None, gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            let add_bounds = cx
                .debug_bounds("sidebar-remote-add")
                .expect("remote header + button laid out");
            cx.simulate_click(add_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            // Submitting without a Fetch URL keeps the dialog open and shows validation inline.
            click_label(cx, crate::t!("remote_dialog.add_submit").as_ref());
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            assert!(cx.debug_bounds("remote-dialog-error").is_some());

            clear_and_type_into(
                cx,
                "remote-fetch-url-input",
                "https://example.invalid/org/repo.git",
            );
            clear_and_type_into(
                cx,
                "remote-push-url-input",
                "git@example.invalid:org/repo.git",
            );
            click_label(cx, crate::t!("remote_dialog.add_submit").as_ref());
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            with_app(cx, |cx| {
                let tab = tab.read(cx);
                assert!(!tab.is_sidebar_group_collapsed(SidebarGroup::Remote));
                let snapshot = tab.snapshot.as_ref().expect("snapshot reloaded");
                assert_eq!(snapshot.remotes.len(), 1);
                assert_eq!(snapshot.remotes[0].name, "origin");
                assert_eq!(
                    snapshot.remotes[0].fetch_url,
                    "https://example.invalid/org/repo.git"
                );
                assert_eq!(
                    snapshot.remotes[0].push_url.as_deref(),
                    Some("git@example.invalid:org/repo.git")
                );
            });
            assert!(element_exists(
                cx,
                sidebar_entry(tab_id, "Remote", "remote-host:origin")
            ));
        });
    }

    #[test]
    fn sidebar_remote_host_menu_edit_copy_visibility_and_remove() {
        with_test_context("sidebar_remote_host_menu", |cx| {
            rust_i18n::set_locale("en");
            let mut repo = test_repo_with_remote();
            let cli = GitCli::default();
            cli.run(
                &repo.path,
                &[
                    "remote",
                    "set-url",
                    "origin",
                    "git@github.com:example/origin-repo.git",
                ],
            )
            .expect("set https-convertible origin url");
            reload_test_repo(&mut repo);

            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(760.)));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
            let tab_id = with_app(cx, |cx| tab.read(cx).id);

            cx.update(|window, cx| window.click(sidebar_header(tab_id, "Remote"), cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            let origin_entry = sidebar_entry(tab_id, "Remote", "folder:Remote:6:origin");
            assert!(element_exists(cx, origin_entry.clone()));
            right_click_element(cx, origin_entry.clone());

            for expected in [
                crate::t!("sidebar_menu.fetch_remote", name = "origin").to_string(),
                crate::t!("sidebar_menu.edit_remote", name = "origin").to_string(),
                crate::t!("sidebar_menu.remove_remote", name = "origin").to_string(),
                crate::t!("sidebar_menu.hide").to_string(),
                crate::t!("sidebar_menu.solo").to_string(),
                crate::t!("sidebar_menu.copy_remote_link", name = "origin").to_string(),
            ] {
                assert!(menu_has_label(cx, &expected), "missing item {expected}");
            }

            // Copy link copies normalized web URL.
            click_label(
                cx,
                crate::t!("sidebar_menu.copy_remote_link", name = "origin").as_ref(),
            );
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            assert_eq!(
                cx.read_from_clipboard().and_then(|item| item.text()),
                Some("https://github.com/example/origin-repo".to_owned())
            );

            // Solo origin displays banner, then exiting clears it.
            right_click_element(cx, origin_entry.clone());
            click_label(cx, crate::t!("sidebar_menu.solo").as_ref());
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            assert!(cx.debug_bounds("graph-solo-banner").is_some());
            with_app(cx, |cx| {
                assert_eq!(
                    tab.read(cx).history_visibility().solo,
                    vec![git_core::VisibilityTarget::Remote("origin".into())]
                );
            });
            cx.update(|window, cx| window.click("graph-solo-exit", cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            with_app(cx, |cx| {
                assert!(tab.read(cx).history_visibility().is_empty());
            });

            // Hide origin hides remote commits cleanly.
            right_click_element(cx, origin_entry.clone());
            click_label(cx, crate::t!("sidebar_menu.hide").as_ref());
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            with_app(cx, |cx| {
                assert_eq!(
                    tab.read(cx).history_visibility().hidden,
                    vec![git_core::VisibilityTarget::Remote("origin".into())]
                );
            });
            cx.update(|window, cx| window.click("graph-solo-exit", cx));
            cx.run_until_parked();

            // Edit renames origin -> upstream and updates its fetch URL.
            right_click_element(cx, origin_entry);
            click_label(
                cx,
                crate::t!("sidebar_menu.edit_remote", name = "origin").as_ref(),
            );
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            clear_and_type_into(cx, "remote-name-input", "upstream");
            clear_and_type_into(
                cx,
                "remote-fetch-url-input",
                "https://gitlab.com/example/upstream-repo.git",
            );
            click_label(cx, crate::t!("remote_dialog.save_submit").as_ref());
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            with_app(cx, |cx| {
                let snapshot = tab.read(cx).snapshot.as_ref().unwrap();
                assert_eq!(snapshot.remotes.len(), 1);
                assert_eq!(snapshot.remotes[0].name, "upstream");
                assert_eq!(
                    snapshot.remotes[0].fetch_url,
                    "https://gitlab.com/example/upstream-repo.git"
                );
            });

            // Remove asks for confirmation before deleting the remote.
            let upstream_entry = sidebar_entry(tab_id, "Remote", "folder:Remote:8:upstream");
            right_click_element(cx, upstream_entry);
            click_label(
                cx,
                crate::t!("sidebar_menu.remove_remote", name = "upstream").as_ref(),
            );
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            with_app(cx, |cx| {
                assert_eq!(tab.read(cx).snapshot.as_ref().unwrap().remotes.len(), 1);
            });
            click_label(cx, crate::t!("sidebar_menu.remove_remote_confirm").as_ref());
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            with_app(cx, |cx| {
                assert!(tab.read(cx).snapshot.as_ref().unwrap().remotes.is_empty());
            });
        });
    }

    #[test]
    fn commit_menu_solo_branch_with_associated_remote_and_hide() {
        with_test_context("commit_menu_solo_associated_remote", |cx| {
            rust_i18n::set_locale("en");
            let mut repo = test_repo_with_remote();
            let cli = GitCli::default();
            let base_oid = repo.history.commits[1].oid;
            let base_hex = git_core::oid_hex(&base_oid);

            // Local branch `feature/pair` with a diverged commit.
            cli.run(&repo.path, &["switch", "-c", "feature/pair", &base_hex])
                .unwrap();
            fs::write(repo.path.join("local-pair.txt"), "local\n").unwrap();
            cli.run(&repo.path, &["add", "local-pair.txt"]).unwrap();
            cli.output(
                &repo.path,
                &[
                    "-c",
                    "user.name=GitHunk Tests",
                    "-c",
                    "user.email=githunk@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-m",
                    "Local feature commit",
                ],
                None,
            )
            .unwrap();
            let local_hex = String::from_utf8_lossy(
                &cli.output(&repo.path, &["rev-parse", "HEAD"], None)
                    .unwrap()
                    .stdout,
            )
            .trim()
            .to_owned();

            // Diverged remote commit pointed to by `origin/feature/pair`.
            cli.run(&repo.path, &["switch", "--detach", &base_hex])
                .unwrap();
            fs::write(repo.path.join("remote-pair.txt"), "remote\n").unwrap();
            cli.run(&repo.path, &["add", "remote-pair.txt"]).unwrap();
            cli.output(
                &repo.path,
                &[
                    "-c",
                    "user.name=GitHunk Tests",
                    "-c",
                    "user.email=githunk@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-m",
                    "Remote feature commit",
                ],
                None,
            )
            .unwrap();
            let remote_hex = String::from_utf8_lossy(
                &cli.output(&repo.path, &["rev-parse", "HEAD"], None)
                    .unwrap()
                    .stdout,
            )
            .trim()
            .to_owned();
            cli.run(
                &repo.path,
                &[
                    "update-ref",
                    "refs/remotes/origin/feature/pair",
                    &remote_hex,
                ],
            )
            .unwrap();
            cli.run(&repo.path, &["switch", "main"]).unwrap();
            fs::write(repo.path.join("main-local.txt"), "unpushed\n").unwrap();
            cli.run(&repo.path, &["add", "main-local.txt"]).unwrap();
            cli.output(
                &repo.path,
                &[
                    "-c",
                    "user.name=GitHunk Tests",
                    "-c",
                    "user.email=githunk@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-m",
                    "Unpushed main commit",
                ],
                None,
            )
            .unwrap();
            let main_unpushed_oid = git_core::oid_hex(
                &git_core::head_oid(&repo.snapshot.context, &cli)
                    .unwrap()
                    .unwrap(),
            );
            let main_oid = cli
                .output(&repo.path, &["rev-parse", "main"], None)
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
                .unwrap();
            assert_eq!(main_oid, main_unpushed_oid);
            cli.run(
                &repo.path,
                &[
                    "branch",
                    "--set-upstream-to=origin/feature/pair",
                    "feature/pair",
                ],
            )
            .unwrap();
            reload_test_repo(&mut repo);
            let main_head_oid = repo.history.head.unwrap();

            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
            cx.run_until_parked();
            let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());

            let local_row = with_app(cx, |cx| {
                tab.read(cx)
                    .history()
                    .unwrap()
                    .commits
                    .iter()
                    .position(|commit| git_core::oid_hex(&commit.oid) == local_hex)
                    .unwrap()
            });
            right_click_graph_row(cx, local_row);
            hover_label(cx, crate::t!("commit_menu.solo").as_ref());
            click_label(
                cx,
                crate::t!(
                    "commit_menu.solo_with_remote",
                    branch = "feature/pair",
                    remote = "origin/feature/pair"
                )
                .as_ref(),
            );
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            with_app(cx, |cx| {
                let history = tab.read(cx).history().unwrap();
                let oids: Vec<String> = history
                    .commits
                    .iter()
                    .map(|commit| git_core::oid_hex(&commit.oid))
                    .collect();
                assert!(oids.contains(&local_hex));
                assert!(oids.contains(&remote_hex));
                assert!(!oids.contains(&main_unpushed_oid));
            });

            cx.update(|window, cx| window.click("graph-solo-exit", cx));
            cx.run_until_parked();

            // Hide `main` via commit menu and verify its unpushed commit disappears.
            let main_row = with_app(cx, |cx| {
                tab.read(cx)
                    .history()
                    .unwrap()
                    .commits
                    .iter()
                    .position(|commit| commit.oid == main_head_oid)
                    .unwrap()
            });
            right_click_graph_row(cx, main_row);
            click_label(
                cx,
                crate::t!("commit_menu.hide_named", name = "main").as_ref(),
            );
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            with_app(cx, |cx| {
                let history = tab.read(cx).history().unwrap();
                assert!(
                    history
                        .commits
                        .iter()
                        .all(|commit| commit.oid != main_head_oid)
                );
            });
        });
    }

    fn run_wip_row_appears_only_with_changes_and_selects_working_tree(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let repo = test_repo();
        assert!(
            !repo.snapshot.changes.is_empty(),
            "fixture test_repo starts with uncommitted changes"
        );

        let (app, cx) = mount_repo(cx, &repo);
        assert!(
            cx.debug_bounds("commit-history-wip-row").is_some(),
            "dirty repo should render a WIP row at row 0"
        );

        click_graph_row(cx, 0, gpui_kit::Modifiers::default());
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap();
            assert!(tab.read(cx).selected_commit().is_some());
        });

        click_graph_visual_row(cx, 0, gpui_kit::Modifiers::default());
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap();
            assert_eq!(tab.read(cx).selected_commit(), None);
        });

        let cli = GitCli::default();
        cli.run(&repo.path, &["reset", "--hard", "HEAD"])
            .expect("reset fixture working tree");
        cli.run(&repo.path, &["clean", "-fd"])
            .expect("clean fixture untracked files");
        let snapshot = load_snapshot(&repo.path, &cli).expect("reload clean snapshot");
        assert!(snapshot.changes.is_empty());
        let clean_app = app.clone();
        clean_app.update(cx, |app, cx| {
            let tab = app.active_tab().expect("active tab");
            tab.update(cx, |tab, cx| {
                tab.apply_snapshot(snapshot);
                cx.notify();
            });
            app.sync_file_tree(cx);
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert_eq!(
            cx.debug_bounds("commit-history-wip-row"),
            None,
            "clean repo should not render a WIP row"
        );
    }

    #[test]
    fn wip_row_appears_only_with_changes_and_selects_working_tree() {
        with_test_context(
            "wip_row_appears_only_with_changes_and_selects_working_tree",
            run_wip_row_appears_only_with_changes_and_selects_working_tree,
        );
    }

    fn run_stash_changes_uses_commit_draft_message_and_clears_it(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut repo = test_repo();
        let cli = GitCli::default();
        fs::write(repo.path.join("notes.txt"), "one\nstash-me\n").expect("dirty working tree");
        repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload dirty snapshot");
        let (app, cx) = mount_repo(cx, &repo);

        app.update(cx, |app, cx| {
            let tab = app.active_tab().expect("active tab");
            tab.update(cx, |tab, cx| {
                tab.set_commit_message("wip feature draft".into());
                cx.notify();
            });
        });
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| {
            assert_eq!(
                app.read(cx).commit_input.read(cx).value().as_ref(),
                "wip feature draft"
            );
        });

        app.update(cx, |app, cx| {
            app.stash_changes(false, cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().expect("active tab");
            let tab = tab.read(cx);
            assert!(tab.commit_message().is_empty());
            assert!(app.read(cx).commit_input.read(cx).value().is_empty());
            assert!(tab.changes().is_empty());
            let stashes = &tab.snapshot.as_ref().expect("snapshot").stashes;
            assert!(
                stashes
                    .iter()
                    .any(|stash| stash.subject.contains("wip feature draft")),
                "expected stash message containing draft, got {stashes:?}"
            );
        });
    }

    #[test]
    fn stash_changes_uses_commit_draft_message_and_clears_it() {
        with_test_context(
            "stash_changes_uses_commit_draft_message_and_clears_it",
            run_stash_changes_uses_commit_draft_message_and_clears_it,
        );
    }

    fn run_open_repository_opens_placeholder_tab_immediately_and_handles_worktree_and_error(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut repo = test_repo();
        let cli = GitCli::default();
        let worktree_dir = std::env::temp_dir().join(format!(
            "githunk-open-wt-{}-{}",
            std::process::id(),
            NEXT_REPO.fetch_add(1, Ordering::Relaxed)
        ));
        cli.run(
            &repo.path,
            &[
                "worktree",
                "add",
                worktree_dir.to_str().expect("utf8 worktree path"),
                "-b",
                "linked-wt",
            ],
        )
        .expect("create linked worktree");
        repo.extra_paths.push(worktree_dir.clone());

        cx.update(|cx| {
            gpui_kit::init(cx);
            Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        });
        let (app, cx) = cx.add_window_view(GitHunk::new);

        app.update(cx, |app, cx| {
            app.open_repository(repo.path.clone(), cx);
            assert_eq!(app.tabs.len(), 1);
            let tab = app.active_tab().expect("immediate placeholder tab");
            assert!(tab.read(cx).loading);
            assert!(tab.read(cx).snapshot.is_none());
        });
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });

        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.tabs.len(), 1);
            let tab = app.active_tab().expect("populated repo tab").read(cx);
            assert!(!tab.loading);
            assert!(tab.snapshot.is_some());
        });

        app.update(cx, |app, cx| {
            app.open_repository(worktree_dir.clone(), cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(
                app.tabs.len(),
                1,
                "opening a linked worktree must reuse the existing repository tab"
            );
            let tab = app.active_tab().expect("active tab").read(cx);
            let canonical_wt = fs::canonicalize(&worktree_dir).unwrap_or(worktree_dir.clone());
            assert_eq!(tab.active_worktree, canonical_wt);
        });

        let missing = std::env::temp_dir().join(format!(
            "githunk-missing-placeholder-{}-{}",
            std::process::id(),
            NEXT_REPO.fetch_add(1, Ordering::Relaxed)
        ));
        app.update(cx, |app, cx| {
            app.open_repository(missing, cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });

        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(app.tabs.len(), 1);
            assert!(app.open_error.is_some());
        });
    }

    #[test]
    fn open_repository_opens_placeholder_tab_immediately_and_handles_worktree_and_error() {
        with_test_context(
            "open_repository_opens_placeholder_tab_immediately_and_handles_worktree_and_error",
            run_open_repository_opens_placeholder_tab_immediately_and_handles_worktree_and_error,
        );
    }

    fn run_status_bar_log_toggle_opens_filters_copies_and_clears_log_panel(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let repo = test_repo();
        let cli = GitCli::default();
        git_core::oplog::repo_action(&repo.path, "ui-test", "repo opened");
        let _ = cli.output(
            &repo.path,
            &["rev-parse", "--verify", "refs/heads/no-such-branch-for-log"],
            None,
        );

        let (app, cx) = mount_repo(cx, &repo);
        assert_eq!(cx.debug_bounds("log-panel"), None);

        let toggle_bounds = cx
            .debug_bounds("status-bar-log-toggle")
            .expect("status bar log toggle button");
        cx.simulate_click(toggle_bounds.center(), gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert!(cx.debug_bounds("log-panel").is_some());
        with_app(cx, |cx| assert!(app.read(cx).log_panel_open));

        let errors_btn = cx
            .debug_bounds("log-panel-filter-errors")
            .expect("errors filter button");
        cx.simulate_click(errors_btn.center(), gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| assert!(app.read(cx).log_panel_errors_only));

        let copy_btn = cx
            .debug_bounds("log-panel-copy-all")
            .expect("copy all button");
        cx.simulate_click(copy_btn.center(), gpui_kit::Modifiers::default());
        cx.run_until_parked();
        with_app(cx, |cx| {
            let copied = cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .unwrap_or_default();
            assert!(
                copied.contains("no-such-branch-for-log"),
                "expected copied failed command in {copied:?}"
            );
            assert!(!copied.contains("[action] ui-test"));
        });

        let clear_btn = cx.debug_bounds("log-panel-clear").expect("clear button");
        cx.simulate_click(clear_btn.center(), gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(
            git_core::oplog::entries_for_directories(std::slice::from_ref(&repo.path)).is_empty()
        );

        let close_btn = cx.debug_bounds("log-panel-close").expect("close button");
        cx.simulate_click(close_btn.center(), gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert_eq!(cx.debug_bounds("log-panel"), None);
    }

    #[test]
    fn status_bar_log_toggle_opens_filters_copies_and_clears_log_panel() {
        with_test_context(
            "status_bar_log_toggle_opens_filters_copies_and_clears_log_panel",
            run_status_bar_log_toggle_opens_filters_copies_and_clears_log_panel,
        );
    }

    fn run_sidebar_branch_rows_suppress_focus_ring_after_click_or_menu_dismiss(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        rust_i18n::set_locale("en");
        let repo = sidebar_repo();
        let (app, cx) = mount_repo(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);

        let main_entry = sidebar_entry(tab_id, "Local", "main");
        let bounds = cx.update(|window, _| window.find(main_entry.clone()).bounds());
        cx.simulate_click(bounds.center(), gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(
            cx.debug_bounds("focus-ring").is_none(),
            "left-clicking a sidebar branch row must not paint a focus ring"
        );

        let feature_entry = sidebar_entry(tab_id, "Local", "feature/review");
        right_click_element(cx, feature_entry);
        assert!(cx.update(|window, _| window.try_find("popup-menu").is_some()));

        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(cx.update(|window, _| window.try_find("popup-menu").is_none()));
        assert!(
            cx.debug_bounds("focus-ring").is_none(),
            "dismissing a sidebar context menu must not leave a focus ring on the row"
        );
    }

    #[test]
    fn sidebar_branch_rows_suppress_focus_ring_after_click_or_menu_dismiss() {
        with_test_context(
            "sidebar_branch_rows_suppress_focus_ring_after_click_or_menu_dismiss",
            run_sidebar_branch_rows_suppress_focus_ring_after_click_or_menu_dismiss,
        );
    }

    fn run_graph_stash_context_menu_matches_sidebar_and_menus_omit_top_title(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        rust_i18n::set_locale("en");
        let mut repo = sidebar_repo();
        reload_test_repo(&mut repo);
        let (app, cx) = mount_repo(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
        let tab_id = with_app(cx, |cx| tab.read(cx).id);

        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Stashes"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let stash_entry = sidebar_entry(tab_id, "Stashes", "stash@{0}");
        let stash_row_bounds = cx.update(|window, _| window.find(stash_entry.clone()).bounds());
        assert!(stash_row_bounds.size.width > gpui_kit::px(0.));

        right_click_element(cx, stash_entry);
        let apply_label =
            crate::t!("sidebar_menu.apply_stash", reference = "stash@{0}").to_string();
        let pop_label = crate::t!("sidebar_menu.pop_stash", reference = "stash@{0}").to_string();
        let drop_label = crate::t!("sidebar_menu.drop_stash").to_string();
        for expected in [&apply_label, &pop_label, &drop_label] {
            assert!(
                menu_has_label(cx, expected),
                "sidebar menu missing {expected}"
            );
        }
        assert!(
            !menu_has_label(cx, "stash@{0}"),
            "sidebar stash menu must not render a top title header"
        );

        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let stash_row = with_app(cx, |cx| {
            tab.read(cx)
                .history()
                .expect("history loaded")
                .commits
                .iter()
                .position(|commit| {
                    commit
                        .refs
                        .iter()
                        .any(|reference| reference == "refs/stash")
                })
                .expect("stash commit in graph")
        });
        right_click_graph_row(cx, stash_row);
        for expected in [&apply_label, &pop_label, &drop_label] {
            assert!(
                menu_has_label(cx, expected),
                "graph stash menu missing {expected}"
            );
        }
    }

    #[test]
    fn graph_stash_context_menu_matches_sidebar_and_menus_omit_top_title() {
        with_test_context(
            "graph_stash_context_menu_matches_sidebar_and_menus_omit_top_title",
            run_graph_stash_context_menu_matches_sidebar_and_menus_omit_top_title,
        );
    }

    fn double_click_at(
        cx: &mut gpui_kit::VisualTestContext,
        position: gpui_kit::Point<gpui_kit::Pixels>,
    ) {
        let modifiers = gpui_kit::Modifiers::default();
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::MouseDownEvent {
                    position,
                    modifiers,
                    button: gpui_kit::MouseButton::Left,
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                gpui_kit::MouseUpEvent {
                    position,
                    modifiers,
                    button: gpui_kit::MouseButton::Left,
                    click_count: 1,
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                gpui_kit::MouseDownEvent {
                    position,
                    modifiers,
                    button: gpui_kit::MouseButton::Left,
                    click_count: 2,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                gpui_kit::MouseUpEvent {
                    position,
                    modifiers,
                    button: gpui_kit::MouseButton::Left,
                    click_count: 2,
                }
                .to_platform_input(),
                cx,
            );
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    }

    fn run_remote_and_graph_double_click_checkout_and_status_dismiss(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        rust_i18n::set_locale("en");
        let mut repo = test_repo_with_remote();
        let cli = GitCli::default();
        cli.run(&repo.path, &["switch", "main"]).unwrap();
        let base_oid = repo.history.commits[1].oid;
        let base_hex = git_core::oid_hex(&base_oid);
        cli.run(
            &repo.path,
            &[
                "update-ref",
                "refs/remotes/origin/20260101-dev-fixWindowTips",
                &base_hex,
            ],
        )
        .unwrap();
        reload_test_repo(&mut repo);

        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
        let tab_id = with_app(cx, |cx| tab.read(cx).id);

        cx.update(|window, cx| window.click(sidebar_header(tab_id, "Remote"), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let remote_entry = sidebar_entry(tab_id, "Remote", "origin/20260101-dev-fixWindowTips");
        double_click_element(cx, remote_entry);
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert!(
                tab.error.is_none(),
                "sidebar remote checkout should succeed without error: {:?}",
                tab.error
            );
            assert_eq!(
                tab.snapshot.as_ref().map(|s| s.branch.as_str()),
                Some("20260101-dev-fixWindowTips")
            );
        });

        let main_row = with_app(cx, |cx| {
            tab.read(cx)
                .history()
                .unwrap()
                .commits
                .iter()
                .position(|commit| {
                    commit
                        .refs
                        .iter()
                        .any(|r| r == "main" || r == "HEAD -> main" || r == "refs/heads/main")
                })
                .expect("main commit in graph")
        });
        let visual_row = main_row + active_graph_wip_offset(cx);
        let bounds = cx
            .debug_bounds("commit-history-scroll")
            .expect("graph viewport laid out");
        let row_height = f32::from(rems(2.25).to_pixels(cx.update(|window, _| window.rem_size())));
        let ref_pill_pos = bounds.origin
            + gpui_kit::point(
                gpui_kit::px(36.0),
                gpui_kit::px(row_height * (visual_row as f32 + 0.5)),
            );
        double_click_at(cx, ref_pill_pos);
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert!(
                tab.error.is_none(),
                "graph double-click checkout should succeed without error: {:?}",
                tab.error
            );
            assert_eq!(
                tab.snapshot.as_ref().map(|s| s.branch.as_str()),
                Some("main")
            );
        });

        tab.update(cx, |tab, cx| {
            tab.error = Some("fatal: simulated git error".into());
            cx.notify();
        });
        app.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("status-bar-status-message").is_some());
        let dismiss_bounds = cx
            .debug_bounds("status-bar-dismiss-status")
            .expect("dismiss status button shown when error is active");
        cx.simulate_click(dismiss_bounds.center(), gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| assert!(tab.read(cx).error.is_none()));
        assert!(cx.debug_bounds("status-bar-dismiss-status").is_none());
    }

    #[test]
    fn remote_and_graph_double_click_checkout_and_status_dismiss() {
        with_test_context(
            "remote_and_graph_double_click_checkout_and_status_dismiss",
            run_remote_and_graph_double_click_checkout_and_status_dismiss,
        );
    }

    fn run_dock_layout_icon_only_log_toggle_and_titlebar_settings_spacing(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (_, cx) = mount_repo(cx, &repo);
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert!(
            cx.update(|window, _| window.try_find("dock-area").is_some()),
            "workspace uses gpui-kit DockArea"
        );
        assert!(width(cx, "workspace-sidebar") > 0.0);
        assert!(width(cx, "workspace-center") > 0.0);
        assert!(width(cx, "workspace-inspector") > 0.0);

        let log_toggle = cx
            .debug_bounds("status-bar-log-toggle")
            .expect("status bar log toggle");
        assert!(
            log_toggle.size.width <= log_toggle.size.height + gpui_kit::px(8.),
            "status bar log toggle should be icon-only, got {:?}",
            log_toggle.size
        );

        let add_repo = cx.update(|window, _| window.find("titlebar-add-repository").bounds());
        let settings = cx.update(|window, _| window.find("titlebar-settings").bounds());
        assert!(
            settings.left() - add_repo.right() >= gpui_kit::px(12.),
            "titlebar settings icon should have clear gap after add button: add={add_repo:?}, settings={settings:?}"
        );
    }

    #[test]
    fn dock_layout_icon_only_log_toggle_and_titlebar_settings_spacing() {
        with_test_context(
            "dock_layout_icon_only_log_toggle_and_titlebar_settings_spacing",
            run_dock_layout_icon_only_log_toggle_and_titlebar_settings_spacing,
        );
    }

    fn run_status_bar_panel_toggles(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo();
        let (app, cx) = mount_repo(cx, &repo);
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert!(element_exists(cx, "status-bar-sidebar-toggle".into()));
        assert!(element_exists(cx, "status-bar-inspector-toggle".into()));
        assert!(width(cx, "workspace-inspector") > 0.0);

        let center_before = width(cx, "workspace-center");
        cx.update(|window, cx| window.click("status-bar-inspector-toggle", cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert!(cx.debug_bounds("workspace-inspector").is_none());
        assert!(cx.debug_bounds("workspace-inspector-rail").is_none());
        assert!(width(cx, "workspace-center") > center_before);
        with_app(cx, |cx| assert!(app.read(cx).inspector_collapsed));

        cx.update(|window, cx| window.click("status-bar-inspector-toggle", cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert!(cx.debug_bounds("workspace-inspector").is_some());
        assert_eq!(width(cx, "workspace-center"), center_before);
        with_app(cx, |cx| assert!(!app.read(cx).inspector_collapsed));
    }

    #[test]
    fn status_bar_panel_toggles_collapse_and_expand_both_panels() {
        with_test_context(
            "status_bar_panel_toggles_collapse_and_expand_both_panels",
            run_status_bar_panel_toggles,
        );
    }

    fn run_bottom_panel_switches_between_terminal_repo_log_and_app_log(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::{BottomPanelTab, app_log};
        use std::time::Instant;

        rust_i18n::set_locale("en");
        let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
        };

        // 1. On Welcome tab (no open repository), log toggle still works and opens App Log.
        let (app, cx) = mount_empty(cx);
        draw_frames(cx);
        let toggle = cx
            .debug_bounds("status-bar-log-toggle")
            .expect("status bar log toggle should be visible on Welcome tab");
        cx.simulate_click(toggle.center(), gpui_kit::Modifiers::default());
        draw_frames(cx);
        assert!(cx.debug_bounds("log-panel").is_some());
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert!(app.log_panel_open);
            assert_eq!(app.bottom_panel_tab, BottomPanelTab::AppLog);
        });

        // 2. Open two repositories, switch bottom panel tabs, verify App Log timings/filters,
        // and confirm Terminal sessions are isolated per repository tab and cleaned on close.
        let repo_a = test_repo();
        let repo_b = test_repo();
        let repo_a_dir = repo_a.snapshot.context.work_dir.clone();
        let repo_b_dir = repo_b.snapshot.context.work_dir.clone();
        let marker = "bottom-panel-app-log-marker";
        let started = Instant::now();
        app_log::timed("repo", "load-snapshot", format!("{marker} ok"), started);
        app_log::error("git", "fetch", format!("{marker} failed"));

        app.update(cx, |app, cx| app.open_repository(repo_a.path.clone(), cx));
        draw_frames(cx);
        app.update(cx, |app, cx| app.open_repository(repo_b.path.clone(), cx));
        draw_frames(cx);

        let tab_b_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
        let tab_a_index = with_app(cx, |cx| {
            app.read(cx)
                .tabs
                .iter()
                .position(|tab| {
                    tab.repository
                        .as_ref()
                        .is_some_and(|repo| repo.read(cx).active_worktree == repo_a_dir)
                })
                .expect("repo_a tab")
        });
        let tab_a_id = with_app(cx, |cx| {
            app.read(cx).tabs[tab_a_index]
                .repository
                .as_ref()
                .unwrap()
                .read(cx)
                .id
        });

        // Switch to Repo Log tab on active repository.
        let repo_tab_btn = cx
            .debug_bounds("bottom-panel-tab-repo")
            .expect("repo log tab");
        cx.simulate_click(repo_tab_btn.center(), gpui_kit::Modifiers::default());
        draw_frames(cx);
        with_app(cx, |cx| {
            assert_eq!(app.read(cx).bottom_panel_tab, BottomPanelTab::RepoLog);
        });

        // Switch to App Log tab, filter errors, copy all, clear.
        let app_tab_btn = cx
            .debug_bounds("bottom-panel-tab-app")
            .expect("app log tab");
        cx.simulate_click(app_tab_btn.center(), gpui_kit::Modifiers::default());
        draw_frames(cx);
        with_app(cx, |cx| {
            assert_eq!(app.read(cx).bottom_panel_tab, BottomPanelTab::AppLog);
        });
        let alerts_btn = cx
            .debug_bounds("app-log-filter-errors")
            .expect("app log alerts filter");
        cx.simulate_click(alerts_btn.center(), gpui_kit::Modifiers::default());
        draw_frames(cx);
        with_app(cx, |cx| assert!(app.read(cx).app_log_errors_only));

        let copy_btn = cx
            .debug_bounds("app-log-copy-all")
            .expect("app log copy all");
        cx.simulate_click(copy_btn.center(), gpui_kit::Modifiers::default());
        draw_frames(cx);
        with_app(cx, |cx| {
            let copied = cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .unwrap_or_default();
            assert!(
                copied.contains(&format!("{marker} failed")),
                "expected error marker in copied app log: {copied:?}"
            );
            assert!(!copied.contains(&format!("{marker} ok")));
        });

        // Disable filter to verify timed entry copies cleanly, then clear.
        let all_btn = cx
            .debug_bounds("app-log-filter-all")
            .expect("app log all filter");
        cx.simulate_click(all_btn.center(), gpui_kit::Modifiers::default());
        draw_frames(cx);
        cx.simulate_click(copy_btn.center(), gpui_kit::Modifiers::default());
        draw_frames(cx);
        with_app(cx, |cx| {
            let copied = cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .unwrap_or_default();
            assert!(
                copied.contains(&format!("{marker} ok")) && copied.contains("ms)"),
                "expected timed entry with ms duration in {copied:?}"
            );
        });

        let clear_btn = cx.debug_bounds("app-log-clear").expect("app log clear");
        cx.simulate_click(clear_btn.center(), gpui_kit::Modifiers::default());
        draw_frames(cx);
        assert!(
            !app_log::entries()
                .iter()
                .any(|entry| entry.detail.contains(marker)),
            "expected app log entries to be cleared"
        );

        // Switch to Terminal tab and verify isolated sessions per tab + cleanup on close.
        let term_tab_btn = cx
            .debug_bounds("bottom-panel-tab-terminal")
            .expect("terminal tab");
        cx.simulate_click(term_tab_btn.center(), gpui_kit::Modifiers::default());
        draw_frames(cx);
        assert!(cx.debug_bounds("terminal-view").is_some());
        let term_b = with_app(cx, |cx| {
            app.read(cx)
                .terminal_sessions
                .get(&(tab_b_id, repo_b_dir.clone()))
                .cloned()
                .expect("terminal session for repo_b")
        });

        app.update(cx, |app, cx| app.activate_app_tab(tab_a_index, cx));
        draw_frames(cx);
        let term_a = with_app(cx, |cx| {
            app.read(cx)
                .terminal_sessions
                .get(&(tab_a_id, repo_a_dir.clone()))
                .cloned()
                .expect("terminal session for repo_a")
        });
        assert_ne!(term_a.entity_id(), term_b.entity_id());
        with_app(cx, |cx| {
            assert_eq!(term_a.read(cx).working_dir(), repo_a_dir.as_path());
            assert_eq!(term_b.read(cx).working_dir(), repo_b_dir.as_path());
        });

        let tab_b_index = with_app(cx, |cx| {
            app.read(cx)
                .tabs
                .iter()
                .position(|tab| {
                    tab.repository
                        .as_ref()
                        .is_some_and(|repo| repo.read(cx).id == tab_b_id)
                })
                .expect("repo_b tab")
        });
        app.update(cx, |app, cx| app.close_tab(tab_b_index, cx));
        draw_frames(cx);
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert!(
                app.terminal_sessions
                    .contains_key(&(tab_a_id, repo_a_dir.clone()))
            );
            assert!(
                !app.terminal_sessions
                    .contains_key(&(tab_b_id, repo_b_dir.clone()))
            );
        });
    }

    #[test]
    fn bottom_panel_switches_between_terminal_repo_log_and_app_log_with_isolated_sessions() {
        with_test_context(
            "bottom_panel_switches_between_terminal_repo_log_and_app_log_with_isolated_sessions",
            run_bottom_panel_switches_between_terminal_repo_log_and_app_log,
        );
    }

    fn run_stash_apply_pop_and_push_update_graph_and_differentiate_apply_from_pop(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::ui::sidebar::{SidebarGitAction, SidebarStashAction};

        rust_i18n::set_locale("en");
        let repo = test_repo();
        let cli = GitCli::default();
        for (key, value) in [
            ("user.name", "GitHunk Tests"),
            ("user.email", "githunk@example.invalid"),
            ("commit.gpgsign", "false"),
        ] {
            cli.run(&repo.path, &["config", key, value])
                .expect("configure test repo");
        }
        let worktree = repo.snapshot.context.work_dir.clone();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        let pump_and_draw = |cx: &mut gpui_kit::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
        };
        pump_and_draw(cx);

        let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("active tab"));
        assert!(cx.debug_bounds("commit-history-wip-row").is_some());
        with_app(cx, |cx| {
            assert!(tab.read(cx).snapshot.as_ref().unwrap().stashes.is_empty());
        });

        // 1. Stash changes: WIP row disappears and new stash commit appears in graph history.
        app.update(cx, |app, cx| app.stash_changes(false, cx));
        pump_and_draw(cx);

        let stash_oid = with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert!(tab.changes().is_empty(), "worktree clean after stash");
            let snapshot = tab.snapshot.as_ref().expect("refreshed snapshot");
            assert_eq!(snapshot.stashes.len(), 1);
            let stash_oid = snapshot.stashes[0].oid;
            let history = tab.history().expect("history reloaded after stash push");
            assert!(
                history.commits.iter().any(|commit| commit.oid == stash_oid),
                "graph history should contain newly stashed commit"
            );
            stash_oid
        });
        assert_eq!(
            cx.debug_bounds("commit-history-wip-row"),
            None,
            "WIP row should disappear from graph after stash push"
        );

        // 2. Apply stash: WIP row returns, stash commit stays in snapshot & graph history.
        cx.update(|window, cx| {
            let ran = app.update(cx, |app, cx| {
                app.execute_sidebar_git_action(
                    tab.clone(),
                    SidebarGitAction::Stash {
                        reference: "stash@{0}".into(),
                        action: SidebarStashAction::Apply,
                    },
                    worktree.clone(),
                    window,
                    cx,
                )
            });
            assert!(ran, "stash apply started");
        });
        pump_and_draw(cx);

        assert!(
            cx.debug_bounds("commit-history-wip-row").is_some(),
            "WIP row should reappear on graph after stash apply"
        );
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert!(!tab.changes().is_empty(), "changes restored after apply");
            let snapshot = tab.snapshot.as_ref().expect("refreshed snapshot");
            assert_eq!(snapshot.stashes.len(), 1, "apply must keep stash@{{0}}");
            let history = tab.history().expect("graph history available after apply");
            assert!(
                history.commits.iter().any(|commit| commit.oid == stash_oid),
                "apply must keep stash commit in graph"
            );
        });

        // Clean working tree before popping so pop succeeds without conflict.
        cli.run(&repo.path, &["checkout", "--", "notes.txt", "README.md"])
            .expect("reset applied tracked files");
        app.update(cx, |app, cx| app.refresh_tab(tab.clone(), cx));
        pump_and_draw(cx);
        assert_eq!(cx.debug_bounds("commit-history-wip-row"), None);

        // 3. Pop stash: WIP row returns AND stash@{0} disappears from snapshot & graph history.
        cx.update(|window, cx| {
            let ran = app.update(cx, |app, cx| {
                app.execute_sidebar_git_action(
                    tab.clone(),
                    SidebarGitAction::Stash {
                        reference: "stash@{0}".into(),
                        action: SidebarStashAction::Pop,
                    },
                    worktree.clone(),
                    window,
                    cx,
                )
            });
            assert!(ran, "stash pop started");
        });
        pump_and_draw(cx);

        assert!(
            cx.debug_bounds("commit-history-wip-row").is_some(),
            "WIP row should reappear on graph after stash pop"
        );
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            assert!(!tab.changes().is_empty(), "changes restored after pop");
            let snapshot = tab.snapshot.as_ref().expect("refreshed snapshot");
            assert!(snapshot.stashes.is_empty(), "pop must remove stash@{{0}}");
            let history = tab.history().expect("history reloaded after stash pop");
            assert!(
                !history.commits.iter().any(|commit| commit.oid == stash_oid),
                "pop must remove popped stash commit from graph history"
            );
        });

        // 4. Older stashes (stash@{1}) appear in graph history and snapshot reload keeps existing graph visible without blanking.
        std::fs::write(repo.path.join("notes.txt"), "older stash content\n")
            .expect("write older stash change");
        cli.run(&repo.path, &["stash", "push", "-u", "-qm", "older stash"])
            .expect("push older stash");
        std::fs::write(repo.path.join("notes.txt"), "newer stash content\n")
            .expect("write newer stash change");
        cli.run(&repo.path, &["stash", "push", "-u", "-qm", "newer stash"])
            .expect("push newer stash");
        let multi_stash_snapshot =
            git_core::load_snapshot(&repo.path, &cli).expect("load multi-stash snapshot");
        assert_eq!(multi_stash_snapshot.stashes.len(), 2);
        let newer_oid = multi_stash_snapshot.stashes[0].oid;
        let older_oid = multi_stash_snapshot.stashes[1].oid;

        let kept_visible = tab.update(cx, |tab, cx| {
            tab.apply_snapshot(multi_stash_snapshot);
            cx.notify();
            tab.history().is_some() && tab.graph_layout().is_some() && tab.history_needs_load()
        });
        assert!(
            kept_visible,
            "applying a new snapshot must keep previous history & graph visible until reload finishes"
        );
        app.update(cx, |app, cx| {
            assert!(app.load_history(tab.clone(), cx));
        });
        pump_and_draw(cx);
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            let history = tab.history().expect("multi-stash history reloaded");
            assert!(history.commits.iter().any(|commit| commit.oid == newer_oid));
            assert!(
                history.commits.iter().any(|commit| commit.oid == older_oid
                    && commit.refs.iter().any(|r| r == "refs/stash@{1}")),
                "graph history must include older stash@{{1}} with its reflog tag"
            );
        });
    }

    #[test]
    fn stash_apply_pop_and_push_update_graph_and_differentiate_apply_from_pop() {
        with_test_context(
            "stash_apply_pop_and_push_update_graph_and_differentiate_apply_from_pop",
            run_stash_apply_pop_and_push_update_graph_and_differentiate_apply_from_pop,
        );
    }
}

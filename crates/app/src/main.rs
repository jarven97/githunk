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

pub(crate) struct GitHunk {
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
            events::set_tray_menu_handler(cx, tray::dispatch_menu);
            events::listen(receiver, cx);
            tray::init(cx);
            updater::init(cx, updater::default_check_path());
            updater::set_open_window_handler(cx, update_view::open_first);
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
mod tests;

macro_rules! t {
    ($($tokens:tt)*) => {
        rust_i18n::t!($($tokens)*)
    };
}
pub(crate) use t;

mod custom_commands;
mod drag_drop;
mod events;
mod i18n;
mod recent_repositories;
mod settings;
mod state;
mod tray;
mod ui;
mod update_view;
mod updater;

use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc::Receiver};
use std::time::Duration;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::InteractiveElementExt;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::breadcrumb::BreadcrumbItem;
use gpui_kit::component::button::{
    Button, ButtonCustomVariant, ButtonVariant, ButtonVariants as _, DropdownButton,
};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::diff::{DiffFile, DiffMode, DiffState};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::resizable::{ResizableState, h_resizable, resizable_panel, v_resizable};
use gpui_kit::component::toolbar::Toolbar;
use gpui_kit::component::tree::{TreeEvent, TreeState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::*;
use lru::LruCache;

use git_core::{
    CommitPatchKind, FileChange, FileDiff, GitCli, HISTORY_FIRST_PAGE_SIZE, RepoSnapshot,
    ResetMode, WatchEvent, capture_login_shell_environment, checkout_commit, cherry_pick_commit,
    commit, commit_branch_name, commit_url_from_remote, create_branch, create_tag,
    head_commit_message, load_commit_file_diff, load_commit_files, load_commit_pair_file_diff,
    load_commit_pair_files, load_commit_patch, load_file_diff, load_history, load_history_page,
    load_snapshot, load_staged_file_diff, reset_commit, revert_commit, spawn_watcher, stage_file,
    unstage_file,
};

rust_i18n::i18n!("locales", fallback = "en");

use custom_commands::{CommandPlaceholders, CustomCommand};
use recent_repositories::RecentRepositories;
use review_model::layout_graph;
use settings::{AppSettings, LanguagePreference, ThemePreference};
use state::repo_tab::{ActiveDiff, CenterView, CommitAuthor, Comparison, RepoTab};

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

#[derive(Clone, Debug)]
pub(crate) enum CommitHistoryAction {
    Checkout,
    CreateBranch(String),
    CreateTag {
        name: String,
        message: Option<String>,
    },
    CherryPick,
    Reset(ResetMode),
    Revert,
}

impl CommitHistoryAction {
    fn busy_message(&self) -> String {
        match self {
            Self::Checkout => t!("commit_menu.checking_out").to_string(),
            Self::CreateBranch(_) => t!("commit_menu.creating_branch").to_string(),
            Self::CreateTag { .. } => t!("commit_menu.creating_tag").to_string(),
            Self::CherryPick => t!("commit_menu.cherry_picking").to_string(),
            Self::Reset(_) => t!("commit_menu.resetting").to_string(),
            Self::Revert => t!("commit_menu.reverting").to_string(),
        }
    }

    fn success_message(&self) -> String {
        match self {
            Self::Checkout => t!("commit_menu.checked_out").to_string(),
            Self::CreateBranch(name) => t!("commit_menu.branch_created", name = name).to_string(),
            Self::CreateTag { name, .. } => t!("commit_menu.tag_created", name = name).to_string(),
            Self::CherryPick => t!("commit_menu.cherry_picked").to_string(),
            Self::Reset(_) => t!("commit_menu.reset_complete").to_string(),
            Self::Revert => t!("commit_menu.reverted").to_string(),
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

fn repository_tab_label(repository: &RepoTab, duplicate_names: &HashSet<String>) -> String {
    let name = repository.repo_name();
    if !duplicate_names.contains(&name) {
        return name;
    }
    let path = repository
        .snapshot
        .as_ref()
        .map(|snapshot| snapshot.context.work_dir.as_path())
        .unwrap_or(repository.active_worktree.as_path());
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
    restore_should_activate: bool,
    open_error: Option<String>,
    cli: GitCli,
    commit_input: Entity<InputState>,
    commit_input_scope: Option<(u64, PathBuf)>,
    commit_search_input: Entity<InputState>,
    commit_search_open: bool,
    commit_search_input_scope: Option<(u64, PathBuf)>,
    commit_search_reveal_generation: u64,
    commit_author_filter_comboboxes: HashMap<(u64, PathBuf), Entity<ui::AuthorFilterComboboxState>>,
    commit_author_filter_subscriptions: HashMap<(u64, PathBuf), Subscription>,
    commit_author_filter_authors: HashMap<(u64, PathBuf), Arc<Vec<CommitAuthor>>>,
    commit_graph_row_height: f32,
    tab_bar_scroll: ScrollHandle,
    commit_graph_scroll: ScrollHandle,
    commit_graph_offset_y: f32,
    commit_graph_horizontal_scroll: ScrollHandle,
    commit_graph_column_widths: [f32; 6],
    commit_graph_resize_origin: Option<(f32, CommitGraphColumn, [f32; 6])>,
    _commit_subscription: Subscription,
    _commit_search_subscription: Subscription,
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
    sidebar_state: Entity<ResizableState>,
    sidebar_expanded_width: Pixels,
    sidebar_panel_target: Option<Pixels>,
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
    recent_repositories: RecentRepositories,
    recent_repositories_path: Option<PathBuf>,
    restoring_repositories: bool,
    pending_repositories: HashSet<PathBuf>,
}

const DIFF_STATE_CACHE_CAPACITY: usize = 32;
const COMPARISON_DIFF_CACHE_CAPACITY: usize = 8;
const SIDEBAR_DEFAULT_WIDTH: f32 = 17.;
const SIDEBAR_RAIL_WIDTH: f32 = 2.25;
/// The divider only snaps to the rail once it is essentially on top of it, so
/// narrow-but-usable widths stay expanded.
const SIDEBAR_COLLAPSE_SLACK: f32 = 0.5;
const SIDEBAR_MIN_EXPANDED_WIDTH: f32 = 6.;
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
            InputState::new(window, cx).placeholder(t!("commit.message_label").to_string())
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
        let sidebar_state = cx.new(|_| ResizableState::default());
        let mut custom_command_inputs = Vec::new();
        let mut custom_command_subscriptions = Vec::new();
        for command in &settings.custom_commands {
            let (input, subscriptions) = Self::new_custom_command_input(command, window, cx);
            custom_command_inputs.push(input);
            custom_command_subscriptions.extend(subscriptions);
        }
        Self {
            tabs: Vec::new(),
            active_tab: None,
            next_tab_id: 1,
            last_active_repository: None,
            tool_return_tabs: HashMap::new(),
            restore_should_activate: true,
            open_error: None,
            cli: GitCli::default(),
            commit_input,
            commit_input_scope: None,
            commit_search_input,
            commit_search_open: false,
            commit_search_input_scope: None,
            commit_search_reveal_generation: 0,
            commit_author_filter_comboboxes: HashMap::new(),
            commit_author_filter_subscriptions: HashMap::new(),
            commit_author_filter_authors: HashMap::new(),
            commit_graph_row_height: 36.0,
            tab_bar_scroll: ScrollHandle::new(),
            commit_graph_scroll: ScrollHandle::new(),
            commit_graph_offset_y: 0.0,
            commit_graph_horizontal_scroll: ScrollHandle::new(),
            commit_graph_column_widths: [176.0, 120.0, 0.0, 80.0, 100.0, 52.0],
            commit_graph_resize_origin: None,
            _commit_subscription: subscription,
            _commit_search_subscription: commit_search_subscription,
            file_tree,
            commit_file_tree,
            comparison_file_tree,
            diff_states: bounded_cache(DIFF_STATE_CACHE_CAPACITY),
            diff_mode: DiffMode::Unified,
            empty_diff_state: cx.new(|cx| DiffState::new(Vec::new(), cx)),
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
            sidebar_state,
            sidebar_expanded_width: rems(SIDEBAR_DEFAULT_WIDTH).to_pixels(window.rem_size()),
            sidebar_panel_target: None,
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
            recent_repositories: if cfg!(test) {
                RecentRepositories::default()
            } else {
                RecentRepositories::load(&recent_repositories::default_path())
            },
            recent_repositories_path: (!cfg!(test)).then(recent_repositories::default_path),
            restoring_repositories: false,
            pending_repositories: HashSet::new(),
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

    fn sidebar_panel_width(&self, collapsed: bool, rem_size: Pixels) -> Pixels {
        if collapsed {
            rems(SIDEBAR_RAIL_WIDTH).to_pixels(rem_size)
        } else {
            self.sidebar_expanded_width.clamp(
                rems(SIDEBAR_MIN_EXPANDED_WIDTH).to_pixels(rem_size),
                rems(SIDEBAR_MAX_WIDTH).to_pixels(rem_size),
            )
        }
    }

    /// The rail shows mid-drag once the divider passes the threshold, before the
    /// release commits the collapsed state to the tab.
    fn sidebar_shows_rail(
        state: &Entity<ResizableState>,
        collapsed: bool,
        window: &Window,
        cx: &App,
    ) -> bool {
        let state = state.read(cx);
        if !state.is_resizing() {
            return collapsed;
        }
        state.sizes().first().is_some_and(|width| {
            *width < rems(SIDEBAR_COLLAPSE_THRESHOLD).to_pixels(window.rem_size())
        })
    }

    fn sync_sidebar_panel_width(
        &mut self,
        state: &Entity<ResizableState>,
        collapsed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = {
            let state = state.read(cx);
            if state.is_resizing() {
                return;
            }
            let Some(current) = state.sizes().first().copied() else {
                return;
            };
            current
        };
        let target = self.sidebar_panel_width(collapsed, window.rem_size());
        // A target the layout could not honor is not retried every frame.
        if (current - target).abs() < px(0.5) || self.sidebar_panel_target == Some(target) {
            return;
        }
        state.update(cx, |state, cx| state.resize_panel(0, target, window, cx));
        self.sidebar_panel_target = Some(target);
    }

    fn set_sidebar_collapsed(
        &mut self,
        collapsed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.sidebar_state.clone();
        self.apply_sidebar_collapsed(collapsed, &state, window, cx);
    }

    fn apply_sidebar_collapsed(
        &mut self,
        collapsed: bool,
        state: &Entity<ResizableState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut changed = false;
        if let Some(tab) = self
            .active_tab()
            .filter(|tab| tab.read(cx).is_sidebar_collapsed() != collapsed)
        {
            tab.update(cx, |tab, cx| {
                tab.set_sidebar_collapsed(collapsed);
                cx.notify();
            });
            changed = true;
        }
        let target = self.sidebar_panel_width(collapsed, window.rem_size());
        let current = state.read(cx).sizes().first().copied();
        if current.is_none_or(|current| (current - target).abs() >= px(0.5)) {
            state.update(cx, |state, cx| state.resize_panel(0, target, window, cx));
            self.sidebar_panel_target = Some(target);
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    fn commit_sidebar_resize(
        &mut self,
        state: &Entity<ResizableState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rem_size = window.rem_size();
        let Some(width) = state.read(cx).sizes().first().copied() else {
            return;
        };
        let collapsed = width < rems(SIDEBAR_COLLAPSE_THRESHOLD).to_pixels(rem_size);
        if !collapsed {
            self.sidebar_expanded_width = width.clamp(
                rems(SIDEBAR_MIN_EXPANDED_WIDTH).to_pixels(rem_size),
                rems(SIDEBAR_MAX_WIDTH).to_pixels(rem_size),
            );
        }
        self.apply_sidebar_collapsed(collapsed, state, window, cx);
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
        let existing = self
            .repository_tabs()
            .find(|tab| tab.read(cx).owns_worktree(&path));
        if let Some(tab) = existing {
            let id = tab.read(cx).id;
            if let Some(index) = self.app_tab_index(AppTabId::Repository(id)) {
                self.select_app_tab(index, cx);
            }
            self.switch_worktree(id, path, cx);
            return;
        }
        if !self.pending_repositories.insert(path.clone()) {
            return;
        }

        let cli = self.cli.clone();
        let app = cx.entity();
        let load_path = path.clone();
        let error_path = load_path.clone();
        cx.spawn(async move |_, cx| {
            let snapshot = cx
                .background_executor()
                .spawn(async move { load_snapshot(&load_path, &cli) })
                .await;
            app.update(cx, |app, cx| {
                app.pending_repositories.remove(&path);
                match snapshot {
                    Ok(snapshot) => app.apply_repository_snapshot(snapshot, true, cx),
                    Err(error) => {
                        app.open_error = Some(format!("{}: {error}", error_path.display()));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn apply_repository_snapshot(
        &mut self,
        snapshot: RepoSnapshot,
        activate: bool,
        cx: &mut Context<Self>,
    ) {
        if activate && self.restoring_repositories && self.restore_should_activate {
            self.dismiss_restore_welcome();
            self.restore_should_activate = false;
        }
        let existing = self
            .repository_tabs()
            .find(|tab| tab.read(cx).owns_repository(&snapshot.context.common_dir));
        if let Some(tab) = existing {
            let id = tab.read(cx).id;
            if activate && let Some(index) = self.app_tab_index(AppTabId::Repository(id)) {
                self.select_app_tab(index, cx);
            }
            if activate {
                self.switch_worktree(id, snapshot.context.work_dir, cx);
            }
            return;
        }

        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let tab = cx.new(|_| RepoTab::new(id, snapshot.context.work_dir.clone()));
        tab.update(cx, |tab, cx| {
            tab.apply_snapshot(snapshot);
            cx.notify();
        });
        self.tabs.push(AppTab::repository(id, tab.clone()));
        if activate {
            self.select_app_tab(self.tabs.len() - 1, cx);
        }
        self.watch_active(cx);
        self.sync_file_tree(cx);
        self.sync_commit_file_tree(cx);
        self.load_active_diff(tab.clone(), cx);
        self.load_history(tab, cx);
        self.sync_recent_repositories(cx);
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

    fn restore_repositories(&mut self, cx: &mut Context<Self>) {
        let mut paths = self.recent_repositories.tab_paths();
        if let Some(active) = self.recent_repositories.active_path() {
            paths.retain(|path| path != &active);
            paths.insert(0, active);
        }
        if paths.is_empty() {
            self.show_initial_welcome(cx);
            return;
        }
        let should_activate = self.tabs.is_empty()
            || (self.tabs.len() == 1
                && self.active_app_tab().map(|tab| tab.id) == Some(AppTabId::Welcome));
        self.last_active_repository = self.recent_repositories.active_path();
        self.restore_should_activate = should_activate;
        self.restoring_repositories = true;
        if should_activate {
            self.show_initial_welcome(cx);
        }
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let mut missing_paths = Vec::new();
            for path in paths {
                let load_path = path.clone();
                let cli = cli.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { load_snapshot(&load_path, &cli) })
                    .await;
                match result {
                    Ok(snapshot) => {
                        app.update(cx, |app, cx| {
                            let activate = app.restore_should_activate;
                            app.apply_repository_snapshot(snapshot, activate, cx);
                        });
                    }
                    Err(error) => {
                        log::warn!("Could not restore repository {}: {error}", path.display());
                        if matches!(
                            std::fs::metadata(&path),
                            Err(error) if error.kind() == std::io::ErrorKind::NotFound
                        ) {
                            missing_paths.push(path);
                        }
                    }
                }
            }
            app.update(cx, |app, cx| {
                app.finish_repository_restore(&missing_paths, cx);
            });
        })
        .detach();
    }

    fn finish_repository_restore(&mut self, missing_paths: &[PathBuf], cx: &mut Context<Self>) {
        self.restoring_repositories = false;
        self.restore_should_activate = false;
        for path in missing_paths {
            self.recent_repositories.remove(path);
        }
        let open_paths = self
            .repository_tabs()
            .map(|tab| tab.read(cx).active_worktree.clone())
            .collect::<Vec<_>>();
        for path in &open_paths {
            self.recent_repositories.record(path);
        }
        if self.repository_tabs().next().is_none()
            && self.active_app_tab().map(|tab| tab.id) != Some(AppTabId::Settings)
        {
            self.show_initial_welcome(cx);
        }
        self.sync_recent_repositories(cx);
        cx.notify();
    }

    fn sync_recent_repositories(&mut self, cx: &Context<Self>) {
        if self.restoring_repositories {
            return;
        }
        let paths = self
            .repository_tabs()
            .map(|tab| tab.read(cx).active_worktree.clone())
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
        self.restore_should_activate = false;
        self.open_error = None;
        self.open_tool_tab(AppTabId::Welcome, cx);
    }

    fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.restore_should_activate = false;
        self.open_tool_tab(AppTabId::Settings, cx);
    }

    fn open_tool_tab(&mut self, id: AppTabId, cx: &mut Context<Self>) {
        if let Some(index) = self.app_tab_index(id) {
            if let Some(active) = self.active_app_tab().map(|tab| tab.id) {
                self.set_tool_return_tab(id, active);
            }
            self.select_app_tab(index, cx);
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
        self.select_app_tab(self.tabs.len() - 1, cx);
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

    fn select_app_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        self.restore_should_activate = false;
        self.activate_app_tab(index, cx);
    }

    fn activate_app_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        self.active_tab = Some(index);
        self.tab_bar_scroll.scroll_to_item(index);
        self.commit_graph_offset_y = 0.0;
        self.commit_graph_scroll
            .set_offset(gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(0.0)));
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
            let tab_id = repository.read(cx).id;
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
        self.restore_should_activate = false;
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
        let Some(tab) = self.repository_tab(tab_id, cx) else {
            return;
        };
        if !tab.update(cx, |tab, _| tab.begin_worktree_switch(path)) {
            return;
        }
        if let Some(index) = self.app_tab_index(AppTabId::Repository(tab_id)) {
            self.select_app_tab(index, cx);
        }
        self.refresh_tab_inner(tab, cx, false);
        cx.notify();
    }

    fn refresh_tab(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        self.refresh_tab_inner(tab, cx, true);
    }

    fn refresh_tab_inner(
        &mut self,
        tab: Entity<RepoTab>,
        cx: &mut Context<Self>,
        invalidate_generation: bool,
    ) {
        let (id, path, generation) = tab.update(cx, |tab, _| {
            if invalidate_generation {
                tab.generation += 1;
            }
            (tab.id, tab.active_worktree.clone(), tab.generation)
        });
        tab.update(cx, |tab, cx| {
            tab.loading = tab.snapshot.is_none();
            tab.error = None;
            if invalidate_generation {
                tab.finish_history_load();
                tab.clear_commit_files_loading();
            }
            cx.notify();
        });
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { load_snapshot(&path, &cli) })
                .await;
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let succeeded = result.is_ok();
                let mut applied = false;
                current.update(cx, |tab, cx| {
                    if tab.generation != generation {
                        cx.notify();
                        return;
                    }
                    applied = true;
                    match result {
                        Ok(snapshot) => tab.apply_snapshot(snapshot),
                        Err(error) => {
                            tab.loading = false;
                            tab.error = Some(error.to_string());
                        }
                    }
                    cx.notify();
                });
                if applied && succeeded {
                    app.watch_active(cx);
                    app.sync_file_tree(cx);
                    app.sync_commit_file_tree(cx);
                    app.load_active_diff(current.clone(), cx);
                    if current.read(cx).history_needs_load() {
                        app.load_history(current, cx);
                    }
                }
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
                app.finish_diff_load(
                    current,
                    target,
                    generation,
                    worktree,
                    diff_generation,
                    result,
                    cx,
                );
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_diff_load(
        &mut self,
        current: Entity<RepoTab>,
        target: ActiveDiff,
        generation: u64,
        worktree: PathBuf,
        diff_generation: u64,
        result: Result<(FileDiff, Vec<DiffFile>), String>,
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
        let mut menu = menu.min_w(px(280.0)).max_h(px(420.0)).scrollable(true);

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
        menu = menu.item(branch_item).separator();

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
        menu = menu.item(link_item).separator();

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
                app.finish_diff_load(
                    current,
                    target,
                    generation,
                    worktree,
                    diff_generation,
                    result,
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

    fn load_history(&mut self, tab: Entity<RepoTab>, cx: &mut Context<Self>) {
        let Some((id, context, generation, worktree, history_generation)) =
            tab.update(cx, |tab, _| {
                let context = tab.snapshot.as_ref()?.context.clone();
                let history_generation = tab.begin_history_load()?;
                Some((
                    tab.id,
                    context,
                    tab.generation,
                    tab.active_worktree.clone(),
                    history_generation,
                ))
            })
        else {
            return;
        };
        let cli = self.cli.clone();
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            // First paint: a small page using git's default order. `--topo-order`
            // must walk the entire graph before emitting even one commit, which
            // dominates open time on large repositories.
            let page = cx
                .background_executor()
                .spawn({
                    let context = context.clone();
                    let cli = cli.clone();
                    async move {
                        let history = load_history_page(&context, &cli, HISTORY_FIRST_PAGE_SIZE)?;
                        let layout = layout_graph(history.commits.iter().map(|commit| {
                            (
                                &commit.oid,
                                commit.parents.as_slice(),
                                commit.refs.as_slice(),
                            )
                        }));
                        Ok::<_, git_core::HistoryError>((history, layout))
                    }
                })
                .await;
            // A short page means `git log -n` ran out of commits: the page is
            // already the complete history, so the second full walk would only
            // repeat the same work.
            let page_is_complete = matches!(
                &page,
                Ok((history, _)) if history.commits.len() < HISTORY_FIRST_PAGE_SIZE
            );
            let applied = app.update(cx, |app, cx| {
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
                        Ok((history, layout)) if page_is_complete => {
                            tab.apply_history(history, layout);
                        }
                        Ok((history, layout)) => tab.apply_history_page(history, layout),
                        Err(error) => {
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

            // Then load the complete history in the background. The session
            // stays open until this result arrives, so stale results from a
            // switched tab are still rejected. Both loads share the same
            // ordering, so the full history keeps the visible page as its
            // prefix and the graph does not re-lay out underneath the user.
            let result = cx
                .background_executor()
                .spawn(async move {
                    let history = load_history(&context, &cli)?;
                    let layout = layout_graph(history.commits.iter().map(|commit| {
                        (
                            &commit.oid,
                            commit.parents.as_slice(),
                            commit.refs.as_slice(),
                        )
                    }));
                    Ok::<_, git_core::HistoryError>((history, layout))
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
                        Ok((history, layout)) => tab.apply_history(history, layout),
                        Err(error) => {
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
    }

    /// Reload whatever the detail pane shows once a history result has been
    /// applied, so the diff or file list matches the refreshed commits.
    fn after_history_applied(&mut self, current: Entity<RepoTab>, cx: &mut Context<Self>) {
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
                    match app_cx
                        .watch_receiver
                        .as_ref()
                        .map(|receiver| receiver.try_recv())
                    {
                        Some(Ok(WatchEvent::Changed)) => (true, true, false),
                        Some(Ok(WatchEvent::Failed(error))) => {
                            let message = t!("commit.file_watcher", error = error).to_string();
                            if let Some(tab) = app_cx.active_tab() {
                                tab.update(cx, |tab, _| tab.notice = Some(message));
                            }
                            app_cx._watcher = None;
                            app_cx.watch_receiver = None;
                            app_cx.watched_worktree = None;
                            (true, false, true)
                        }
                        _ => (true, false, false),
                    }
                });
                if !running {
                    break;
                }
                if changed {
                    let keep_watching = app.update(cx, |app, cx| {
                        if let Some(tab) = app.active_tab() {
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
                    match result {
                        Ok(()) => tab.finish_operation(operation_generation),
                        Err(error) => {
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
                    match result {
                        Ok(()) => tab.finish_operation(operation_generation),
                        Err(error) => {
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
                    match result {
                        Ok(()) => {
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

    fn capture_shell_environment(&mut self, cx: &mut Context<Self>) {
        let shell = std::env::var_os("SHELL")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/bin/sh"));
        let app = cx.entity();
        cx.spawn(async move |_, cx| {
            let environment = cx
                .background_executor()
                .spawn(async move { capture_login_shell_environment(&shell) })
                .await;
            match environment {
                Ok(environment) => {
                    app.update(cx, |app, cx| {
                        app.cli = GitCli::with_environment(environment);
                        cx.notify();
                    });
                }
                Err(error) => log::warn!("Could not capture login shell environment: {error}"),
            }
            app.update(cx, |app, cx| {
                if app.has_recent_repositories() {
                    app.restore_repositories(cx);
                } else {
                    app.show_initial_welcome(cx);
                }
            });
        })
        .detach();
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
        let Some(index) = self.active_tab().and_then(|tab| {
            tab.read(cx)
                .history()
                .and_then(|history| history.commits.iter().position(|commit| commit.oid == oid))
        }) else {
            return;
        };
        let viewport_height = f32::from(self.commit_graph_scroll.bounds().size.height);
        let content_height = self.commit_graph_row_height
            * self
                .active_tab()
                .and_then(|tab| tab.read(cx).history().map(|history| history.commits.len()))
                .unwrap_or(0) as f32;
        let max_offset = (content_height - viewport_height).max(0.0);
        let target = (index as f32 * self.commit_graph_row_height
            - (viewport_height - self.commit_graph_row_height) * 0.5)
            .clamp(0.0, max_offset);
        self.commit_graph_offset_y = target;
        self.commit_graph_scroll
            .set_offset(point(px(0.0), px(-target)));
        cx.notify();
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
        self.diff_mode = mode;
        state.update(cx, |state, cx| state.set_mode(mode, cx));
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
        let cli = self.cli.clone();
        let app = cx.entity();
        let command_worktree = worktree.clone();
        let background_worktree = command_worktree.clone();
        let result_name = name.clone();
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
                            tab.notice = Some(
                                t!("custom_command.completed", name = result_name).to_string(),
                            );
                            cx.notify();
                            true
                        }
                        Err(error) => {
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
                    app.refresh_tab(current, cx);
                }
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
            if tab.busy.is_some()
                || !tab
                    .history()
                    .is_some_and(|history| history.commits.iter().any(|commit| commit.oid == oid))
            {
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
                        CommitHistoryAction::CreateBranch(name) => {
                            create_branch(&cli, &context, &name, &oid)
                        }
                        CommitHistoryAction::CreateTag { name, message } => {
                            create_tag(&cli, &context, &name, &oid, message.as_deref())
                        }
                        CommitHistoryAction::CherryPick => cherry_pick_commit(&cli, &context, &oid),
                        CommitHistoryAction::Reset(mode) => {
                            reset_commit(&cli, &context, &oid, mode)
                        }
                        CommitHistoryAction::Revert => revert_commit(&cli, &context, &oid),
                    }
                })
                .await;
            app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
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
                            tab.notice = Some(success_message);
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
                    app.refresh_tab(current, cx);
                }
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
        let cli = self.cli.clone();
        let operation_worktree = worktree.clone();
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
                let succeeded = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree || !tab.accepts_operation(generation) {
                        return false;
                    }
                    if !tab.finish_operation(generation) {
                        return false;
                    }
                    match result {
                        Ok(()) => {
                            tab.notice = success;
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
                    app.refresh_tab(current, cx);
                }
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
            SidebarGitAction::PullBranch {
                remote: Some(_),
                branch,
            } => branch
                .split_once('/')
                .is_some_and(|(_, branch)| current == Some(branch)),
            SidebarGitAction::PullBranch {
                remote: None,
                branch,
            }
            | SidebarGitAction::PushBranch(branch) => current == Some(branch.as_str()),
            SidebarGitAction::DeleteBranch { name, remote: None } => current != Some(name.as_str()),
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

    pub(crate) fn open_sidebar_branch_dialog(
        &mut self,
        tab: Entity<RepoTab>,
        from: String,
        worktree: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.sidebar_action_is_current(&tab, &worktree, cx) || tab.read(cx).busy.is_some() {
            return;
        }
        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("commit_menu.branch_name_placeholder").to_string())
        });
        let focus_input = name_input.clone();
        window.defer(cx, move |window, cx| {
            focus_input.read(cx).focus_handle(cx).focus(window, cx);
        });
        let submit_input = name_input.clone();
        let submit_tab = tab.clone();
        let submit_worktree = worktree.clone();
        let submit_from = from.clone();
        let submit_app = cx.weak_entity();
        let submit = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            let name = submit_input.read(cx).value().trim().to_string();
            if name.is_empty() {
                submit_tab.update(cx, |tab, cx| {
                    tab.error = Some(t!("commit_menu.branch_name_required").to_string());
                    cx.notify();
                });
                return false;
            }
            submit_app
                .update(cx, |app: &mut GitHunk, cx| {
                    app.execute_sidebar_git_action(
                        submit_tab.clone(),
                        ui::sidebar::SidebarGitAction::CreateBranch {
                            from: submit_from.clone(),
                            name,
                        },
                        submit_worktree.clone(),
                        window,
                        cx,
                    )
                })
                .unwrap_or(false)
        };
        let label = t!("commit_menu.branch_name_label").to_string();
        let title = t!("sidebar_menu.new_branch_from", name = from).to_string();
        let tab_id = tab.read(cx).id;
        window.open_dialog(cx, move |dialog, window, cx| {
            let submit = submit.clone();
            dialog
                .title(title.clone())
                .child(
                    div()
                        .w(rems(26.).to_pixels(window.rem_size()))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().colors.foreground)
                                .child(label.clone()),
                        )
                        .child(
                            Input::new(&name_input)
                                .id(("sidebar-new-branch", tab_id))
                                .aria_label(label.clone())
                                .prefix(Icon::new(AssetIconName::GitBranch))
                                .cleanable(true)
                                .w_full(),
                        ),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            DialogClose::new()
                                .trigger(|button| button.label(t!("common.cancel").to_string())),
                        )
                        .child(
                            DialogAction::new().child(
                                Button::new("sidebar-create-branch")
                                    .label(t!("common.create").to_string()),
                            ),
                        ),
                )
                .on_ok(move |event, window, cx| submit(event, window, cx))
        });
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
            if tab.read(cx).changes().is_empty() {
                tab.update(cx, |tab, cx| {
                    tab.notice = Some(t!("commit.no_changes_to_stash").to_string());
                    cx.notify();
                });
                return;
            }
            self.run_toolbar_git_operation(
                tab,
                t!("commit.stashing_changes").to_string(),
                vec!["stash".into(), "push".into()],
                Some(t!("commit.changes_stashed").to_string()),
                cx,
            );
        }
    }

    fn render_worktree_switcher(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let tab_id = tab.read(cx).id;
        let label = tab.read(cx).worktree_label();
        let app = cx.weak_entity();
        let menu_tab = tab;
        div()
            .debug_selector(|| "worktree-switcher".into())
            .child(
                DropdownButton::new(("worktree-switcher", tab_id))
                    .button(
                        Button::new(("worktree-label", tab_id))
                            .label(label)
                            .small()
                            .ghost(),
                    )
                    .menu_accessibility_label(t!("navigation.switch_worktree").to_string())
                    .dropdown_menu(move |menu, _, menu_cx| {
                        let mut menu = menu;
                        let worktrees = menu_tab
                            .read(menu_cx)
                            .snapshot
                            .as_ref()
                            .map(|snapshot| snapshot.worktrees.clone())
                            .unwrap_or_default();
                        for worktree in &worktrees {
                            let path = worktree.path.clone();
                            let app = app.clone();
                            let label = worktree.branch.clone().unwrap_or_else(|| {
                                worktree
                                    .path
                                    .file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned()
                            });
                            menu = menu.item(
                                PopupMenuItem::new(label)
                                    .checked(worktree.is_current)
                                    .on_click(move |_, _, cx| {
                                        app.update(cx, |app, cx| {
                                            app.switch_worktree(tab_id, path.clone(), cx)
                                        })
                                        .ok();
                                    }),
                            );
                        }
                        menu
                    }),
            )
            .into_any_element()
    }

    fn render_branch_switcher(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let tab_id = tab.read(cx).id;
        let (branch, current_branch) = tab.read(cx).snapshot.as_ref().map_or_else(
            || (t!("common.loading").to_string(), String::new()),
            |snapshot| (snapshot.branch.clone(), snapshot.branch.clone()),
        );
        let branches = tab
            .read(cx)
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.branches.clone())
            .unwrap_or_default();
        let app = cx.weak_entity();
        div()
            .id("branch-breadcrumb")
            .debug_selector(|| "branch-breadcrumb".into())
            .max_w(rems(14.).to_pixels(window.rem_size()))
            .child(
                DropdownButton::new(("branch-switcher", tab_id))
                    .button(
                        Button::new(("branch-label", tab_id))
                            .label(branch)
                            .small()
                            .ghost(),
                    )
                    .menu_accessibility_label(t!("navigation.switch_branch").to_string())
                    .dropdown_menu(move |menu, _, _| {
                        let mut menu = menu;
                        for branch in &branches {
                            let branch = branch.clone();
                            let app = app.clone();
                            menu = menu.item(
                                PopupMenuItem::new(branch.clone())
                                    .checked(branch == current_branch)
                                    .on_click(move |_, _, cx| {
                                        app.update(cx, |app, cx| {
                                            app.switch_branch(branch.clone(), cx)
                                        })
                                        .ok();
                                    }),
                            );
                        }
                        menu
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
        let root_path = tab
            .snapshot
            .as_ref()
            .and_then(|snapshot| {
                snapshot
                    .context
                    .parent_stack
                    .first()
                    .map(|path| path.as_path())
            })
            .or_else(|| {
                tab.snapshot
                    .as_ref()
                    .and_then(|snapshot| snapshot.context.common_dir.parent())
            })
            .map(|path| path.to_path_buf())
            .unwrap_or_else(|| tab.path.clone());
        let repo_name = root_path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let submodule = tab
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| !snapshot.context.parent_stack.is_empty())
            .then(|| tab.repo_name());
        let show_worktree = tab
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.context.git_dir != snapshot.context.common_dir);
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
                    .child(BreadcrumbItem::new(repo_name).text_color(colors.muted_foreground)),
            )
            .when(show_worktree, |breadcrumb| {
                breadcrumb
                    .child(separator())
                    .child(self.render_worktree_switcher(cx))
            });
        if let Some(submodule) = submodule {
            breadcrumb = breadcrumb.child(separator()).child(
                div()
                    .id("submodule-breadcrumb")
                    .debug_selector(|| "submodule-breadcrumb".into())
                    .max_w(rems(10.).to_pixels(window.rem_size()))
                    .overflow_hidden()
                    .child(BreadcrumbItem::new(submodule).text_color(colors.muted_foreground)),
            );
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
        ui::sidebar::sync(&self.sidebar_view, self, cx);
        let colors = cx.theme().colors;
        let center_view = self
            .active_tab()
            .map(|tab| tab.read(cx).center_view())
            .unwrap_or(CenterView::Graph);
        let active_diff = self
            .active_tab()
            .and_then(|tab| tab.read(cx).active_diff_target());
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
                                        app.select_app_tab(index, cx);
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
            .gap_1()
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
        let footer = self.active_tab().map(|tab| {
            let tab = tab.read(cx);
            let branch = tab
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.branch.clone())
                .unwrap_or_else(|| t!("common.loading").to_string());
            let worktree = tab.worktree_label();
            let changes = tab.changes().len();
            (branch, worktree, changes)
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
                match self.active_app_tab().map(|tab| tab.id) {
                    Some(AppTabId::Settings) => {
                        ui::render_settings(self, cx, window).into_any_element()
                    }
                    _ => ui::render_welcome(self, cx, window).into_any_element(),
                }
            } else {
                let center_content: AnyElement = match center_view {
                    CenterView::Graph => {
                        ui::render_commit_graph(self, cx, window).into_any_element()
                    }
                    CenterView::Diff => ui::render_diff(self, cx).into_any_element(),
                };
                let center = div()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .debug_selector(|| "workspace-center".into())
                    .child(center_content);
                let inspector: AnyElement = match active_diff {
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
                                .size(rems(10.).to_pixels(window.rem_size()))
                                .size_range(
                                    rems(8.).to_pixels(window.rem_size())
                                        ..rems(18.).to_pixels(window.rem_size()),
                                )
                                .child(ui::render_commit_box(self, cx)),
                        )
                        .into_any_element(),
                    Some(ActiveDiff::Commit { .. } | ActiveDiff::Comparison { .. }) => {
                        ui::render_commit_detail(self, cx, window).into_any_element()
                    }
                };

                let sidebar_collapsed = self
                    .active_tab()
                    .is_some_and(|tab| tab.read(cx).is_sidebar_collapsed());
                let sidebar_state = self.sidebar_state.clone();
                let sidebar_rail =
                    Self::sidebar_shows_rail(&sidebar_state, sidebar_collapsed, window, cx);
                self.sync_sidebar_panel_width(&sidebar_state, sidebar_collapsed, window, cx);
                let app_weak = cx.weak_entity();
                let sidebar_view = self.sidebar_view.clone();
                let sidebar_content: AnyElement = if sidebar_rail {
                    ui::sidebar::render_collapsed(&sidebar_view, self, cx).into_any_element()
                } else {
                    sidebar_view
                        .cached(StyleRefinement::default().size_full())
                        .into_any_element()
                };
                let columns = h_resizable("workspace-columns")
                    .with_state(&sidebar_state)
                    .on_resize(move |state, window, cx| {
                        let state = state.clone();
                        app_weak
                            .update(cx, |app, cx| app.commit_sidebar_resize(&state, window, cx))
                            .ok();
                    })
                    .child(
                        resizable_panel()
                            .size(rems(SIDEBAR_DEFAULT_WIDTH).to_pixels(window.rem_size()))
                            .size_range(
                                rems(SIDEBAR_RAIL_WIDTH).to_pixels(window.rem_size())
                                    ..rems(SIDEBAR_MAX_WIDTH).to_pixels(window.rem_size()),
                            )
                            .fixed()
                            .child(
                                div()
                                    .size_full()
                                    .debug_selector(|| "workspace-sidebar".into())
                                    .child(sidebar_content),
                            ),
                    )
                    .child(
                        resizable_panel()
                            .size_range(rems(28.).to_pixels(window.rem_size())..px(f32::INFINITY))
                            .child(center),
                    )
                    .child(
                        resizable_panel()
                            .size(rems(19.).to_pixels(window.rem_size()))
                            .size_range(
                                rems(17.).to_pixels(window.rem_size())
                                    ..rems(28.).to_pixels(window.rem_size()),
                            )
                            .fixed()
                            .child(
                                div()
                                    .size_full()
                                    .debug_selector(|| "workspace-inspector".into())
                                    .child(inspector),
                            ),
                    );
                div().flex_1().min_h_0().child(columns).into_any_element()
            })
            .child(
                div()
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
                    .child(if let Some((branch, worktree, changes)) = footer {
                        div()
                            .flex()
                            .min_w_0()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .text_color(colors.muted_foreground)
                                    .child(format!("{branch}  ·  {worktree}")),
                            )
                            .child(
                                div()
                                    .text_color(colors.muted_foreground)
                                    .child(t!("footer.changed", count = changes).to_string()),
                            )
                    } else {
                        div()
                    })
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(
                                status
                                    .as_ref()
                                    .map_or(colors.muted_foreground, |(_, color)| *color),
                            )
                            .child(status.map_or_else(String::new, |(message, _)| message)),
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

fn main() {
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
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1320.), px(840.)),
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
            app.update(cx, |app, cx| {
                app.show_initial_welcome(cx);
                app.capture_shell_environment(cx);
            });
        });
}

#[cfg(test)]
mod tests {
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
        combine_change_diffs, custom_command_result_is_stale, layout_graph, rems,
        repository_tab_label, stage_all_changes, unstage_all_changes,
    };
    use crate::custom_commands::CustomCommand;
    use crate::state::repo_tab::CenterView;
    use crate::state::repo_tab::Comparison;
    use crate::state::repo_tab::SidebarGroup;
    use git_core::{
        CommitHistory, FileChange, FileDiff, GitCli, RepoSnapshot, load_commit_files, load_history,
        load_snapshot,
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
    }

    impl Drop for TestRepo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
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
            window.click(
                gpui_kit::ElementId::NamedInteger("toggle-sidebar".into(), tab_id),
                cx,
            );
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
        assert_eq!(width(cx, "workspace-sidebar"), rail_width);
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().expect("sidebar tab").read(cx);
            assert!(tab.is_sidebar_collapsed());
            assert!(!tab.is_sidebar_group_collapsed(SidebarGroup::Tags));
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
            assert!(!tab.is_sidebar_group_collapsed(SidebarGroup::Tags));
            assert!(!tab.is_sidebar_group_collapsed(SidebarGroup::Stashes));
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

        cx.update(|window, cx| window.click("expand-sidebar", cx));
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
        assert!(element_exists(
            cx,
            gpui_kit::ElementId::NamedInteger("toggle-sidebar".into(), tab_id)
        ));
        assert!(!element_exists(cx, "expand-sidebar".into()));
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().expect("sidebar tab").read(cx);
            assert!(!tab.is_sidebar_collapsed());
            for group in [
                SidebarGroup::Tags,
                SidebarGroup::Stashes,
                SidebarGroup::Remote,
                SidebarGroup::Local,
                SidebarGroup::Worktrees,
                SidebarGroup::Submodules,
            ] {
                assert!(!tab.is_sidebar_group_collapsed(group));
            }
        });

        cx.update(|window, cx| {
            window.click(
                gpui_kit::ElementId::NamedInteger("toggle-sidebar".into(), tab_id),
                cx,
            );
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert_eq!(width(cx, "workspace-sidebar"), rail_width);
        assert!(element_exists(cx, "expand-sidebar".into()));
        assert!(!element_exists(
            cx,
            gpui_kit::ElementId::NamedInteger("toggle-sidebar".into(), tab_id)
        ));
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

    fn run_sidebar_drag_collapses_to_the_rail(cx: &mut gpui_kit::TestAppContext) {
        let repo = test_repo();
        let (app, cx) = mount_repo(cx, &repo);
        let tab_id = with_app(cx, |cx| {
            app.read(cx).active_tab().expect("sidebar tab").read(cx).id
        });
        let rem_size = cx.update(|window, _| window.rem_size());
        let rail_width = f32::from(rems(crate::SIDEBAR_RAIL_WIDTH).to_pixels(rem_size));
        let sidebar_before = width(cx, "workspace-sidebar");
        let dragged_width =
            f32::from(rems(crate::SIDEBAR_COLLAPSE_THRESHOLD - 0.25).to_pixels(rem_size));
        let sidebar = cx
            .debug_bounds("workspace-sidebar")
            .expect("sidebar laid out");

        drag(
            cx,
            sidebar.right_center(),
            gpui_kit::px(dragged_width - sidebar_before),
        );
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert_eq!(width(cx, "workspace-sidebar"), rail_width);
        assert!(cx.debug_bounds("workspace-sidebar-collapsed").is_some());
        assert!(element_exists(cx, "expand-sidebar".into()));
        assert!(!element_exists(
            cx,
            gpui_kit::ElementId::NamedInteger("toggle-sidebar".into(), tab_id)
        ));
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
        let tab_id = with_app(cx, |cx| {
            app.read(cx).active_tab().expect("sidebar tab").read(cx).id
        });
        let rem_size = cx.update(|window, _| window.rem_size());
        cx.update(|window, cx| {
            window.click(
                gpui_kit::ElementId::NamedInteger("toggle-sidebar".into(), tab_id),
                cx,
            );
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
        drag(cx, rail.right_center(), gpui_kit::px(dragged_width));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        // The rail plus the drag lands below the minimum expanded width, so
        // expanding snaps to that minimum and remembers it.
        let expanded_width = f32::from(rems(crate::SIDEBAR_MIN_EXPANDED_WIDTH).to_pixels(rem_size));
        assert!((width(cx, "workspace-sidebar") - expanded_width).abs() < 1.0);
        assert!(!element_exists(cx, "expand-sidebar".into()));
        assert!(element_exists(
            cx,
            gpui_kit::ElementId::NamedInteger("toggle-sidebar".into(), tab_id)
        ));
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(f32::from(app.sidebar_expanded_width), expanded_width);
            let tab = app.active_tab().expect("sidebar tab").read(cx);
            assert!(!tab.is_sidebar_collapsed());
        });

        cx.update(|window, cx| {
            window.click(
                gpui_kit::ElementId::NamedInteger("toggle-sidebar".into(), tab_id),
                cx,
            );
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert_eq!(width(cx, "workspace-sidebar"), rail_width);
        cx.update(|window, cx| window.click("expand-sidebar", cx));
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
        let origin = sidebar.right_center();
        let released = gpui_kit::point(gpui_kit::px(dragged_width), origin.y);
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
        let sidebar_before = width(cx, "workspace-sidebar");
        let dragged_width = f32::from(rems(9.).to_pixels(rem_size));
        let sidebar = cx
            .debug_bounds("workspace-sidebar")
            .expect("sidebar laid out");

        drag(
            cx,
            sidebar.right_center(),
            gpui_kit::px(dragged_width - sidebar_before),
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
        drag(cx, sidebar.right_center(), gpui_kit::px(40.0));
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
        let rem_size = cx.update(|window, _| window.rem_size());
        let sidebar_max = f32::from(rems(24.).to_pixels(rem_size));
        drag(cx, sidebar.right_center(), gpui_kit::px(1000.0));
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

    fn click_graph_row(
        cx: &mut gpui_kit::VisualTestContext,
        row: usize,
        modifiers: gpui_kit::Modifiers,
    ) {
        let bounds = cx
            .debug_bounds("commit-history-scroll")
            .expect("graph viewport is laid out");
        let row_height = f32::from(rems(2.25).to_pixels(cx.update(|window, _| window.rem_size())));
        let position = bounds.origin
            + gpui_kit::point(
                gpui_kit::px(f32::from(bounds.size.width) / 2.0),
                gpui_kit::px(row_height * (row as f32 + 0.5)),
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
        let bounds = cx
            .debug_bounds("commit-history-scroll")
            .expect("graph viewport is laid out");
        let row_height = f32::from(rems(2.25).to_pixels(cx.update(|window, _| window.rem_size())));
        let position = bounds.origin
            + gpui_kit::point(
                gpui_kit::px(f32::from(bounds.size.width) / 2.0),
                gpui_kit::px(row_height * (row as f32 + 0.5)),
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

    fn hover_label(cx: &mut gpui_kit::VisualTestContext, label: &str) {
        let bounds = cx.update(|window, _| window.find_by_label(label).bounds());
        cx.simulate_mouse_move(bounds.center(), None, gpui_kit::Modifiers::default());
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
            click_label(cx, &checkout_label);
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
            let checkout_label = crate::t!("commit_menu.checkout").to_string();
            click_label(cx, &checkout_label);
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
    fn hard_reset_requires_danger_confirmation_before_changing_the_repository() {
        with_test_context("commit_context_hard_reset", |cx| {
            rust_i18n::set_locale("en");
            let repo = test_repo_with_parent();
            let initial_oid = repo.history.head.expect("test repository has HEAD");
            let target_oid = repo.history.commits[1].oid;
            let (app, cx) = mount_repo_with_root(cx, &repo);
            right_click_graph_row(cx, 1);
            hover_label(cx, crate::t!("commit_menu.reset").as_ref());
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
            assert_eq!(widths[1], 120.0);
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
        let snapshot = repo.snapshot.clone();
        let path = repo.snapshot.context.work_dir.clone();
        app.update(cx, |app, cx| {
            app.apply_repository_snapshot(snapshot, true, cx);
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
            app.last_active_repository = Some(restored_path.clone());
            app.restoring_repositories = true;
            app.apply_repository_snapshot(repo.snapshot.clone(), false, cx);
            let index = app
                .app_tab_index(AppTabId::Repository(1))
                .expect("restored repository tab");
            app.close_tab(index, cx);
            app.finish_repository_restore(&[], cx);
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
            app.recent_repositories.set_active(&first_path);
            app.last_active_repository = Some(first_path.clone());
            app.restoring_repositories = true;
            app.restore_should_activate = true;
            app.apply_repository_snapshot(first.snapshot.clone(), false, cx);
            app.apply_repository_snapshot(second.snapshot.clone(), false, cx);
            let index = app
                .app_tab_index(AppTabId::Repository(2))
                .expect("second restored repository tab");
            app.select_app_tab(index, cx);
            app.finish_repository_restore(&[], cx);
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

        app.update(cx, |app, cx| {
            if let Some(tab) = app.active_tab() {
                tab.update(cx, |tab, cx| {
                    if let Some(snapshot) = &mut tab.snapshot {
                        snapshot.context.parent_stack.push(tab.path.clone());
                        snapshot.context.work_dir = tab.path.join("linked-worktree");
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
        let worktree = cx
            .debug_bounds("worktree-switcher")
            .expect("worktree breadcrumb");
        let submodule = cx
            .debug_bounds("submodule-breadcrumb")
            .expect("submodule breadcrumb");
        let branch = cx
            .debug_bounds("branch-breadcrumb")
            .expect("branch breadcrumb");
        assert!(repo.origin.x <= worktree.origin.x);
        assert!(worktree.origin.x <= submodule.origin.x);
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

        let scroll_target = cx.update(|window, _| window.find(("repo-tab", 3_u64)).bounds());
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
            window.drag_to(("repo-tab", 1_u64), ("repo-tab", 3_u64), cx);
        });
        with_app(cx, |cx| {
            let app = app.read(cx);
            assert_eq!(
                app.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>(),
                vec![
                    AppTabId::Repository(2),
                    AppTabId::Repository(3),
                    AppTabId::Repository(1),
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
            (SidebarGroup::Tags, "Tags"),
            (SidebarGroup::Stashes, "Stashes"),
            (SidebarGroup::Remote, "Remote"),
            (SidebarGroup::Local, "Local"),
            (SidebarGroup::Worktrees, "Worktrees"),
            (SidebarGroup::Submodules, "Submodules"),
        ];
        let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
        let tab_id = with_app(cx, |cx| tab.read(cx).id);
        for (group, title) in headers {
            let label = format!("Collapse {title}");
            let header =
                cx.update(|window, _| window.find(sidebar_header(tab_id, &format!("{group:?}"))));
            assert!(header.visible(), "{title} header is visible");
            assert_eq!(header.label(), Some(label.as_str()));
            assert_eq!(header.expanded(), Some(true));
            with_app(cx, |cx| {
                assert!(
                    !tab.read(cx).is_sidebar_group_collapsed(group),
                    "{title} starts expanded"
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
                for group in [
                    SidebarGroup::Stashes,
                    SidebarGroup::Remote,
                    SidebarGroup::Local,
                    SidebarGroup::Worktrees,
                    SidebarGroup::Submodules,
                ] {
                    tab.toggle_sidebar_group(group);
                }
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
            window.click(
                gpui_kit::ElementId::NamedInteger("toggle-sidebar".into(), tab_id),
                cx,
            );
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
        let collapsed_count = invalidations.get();
        assert!(collapsed_count > render_count);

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
                    app.finish_diff_load(
                        tab.clone(),
                        target.clone(),
                        generation,
                        worktree,
                        diff_generation,
                        Ok((stale, Vec::new())),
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
}

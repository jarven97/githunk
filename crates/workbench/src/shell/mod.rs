mod file_tree_state;
pub use file_tree_state::*;
mod theme_and_layout;
pub use theme_and_layout::*;
#[cfg(test)]
mod navigator_tests;
mod plugins_and_nav;
#[cfg(test)]
use plugins_and_nav::parse_hex_oid;

pub mod code_context_menu;
pub mod command_palette;
pub mod diff_trees;
pub use diff_trees::{normalize_diff_line_range, register_extra_languages};
pub mod git_ops;
pub mod history;
pub mod plugin_runtime;
pub mod render;
pub mod settings_panels;
pub mod snapshot;
pub mod sync_registry;
pub mod tabs;
pub mod types;

use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use web_time::Instant;

use githunk_plugin_api::DiffDecoration;
use githunk_ui::ui::native_diff::{NativeDiffEvent as DiffEvent, NativeDiffState as DiffState};
use gpui_diff::{
    DiffDocumentFile as DiffFile, DiffLinePosition, DiffLineRange, DiffMode, DiffSide,
};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::combobox::{Combobox, ComboboxEvent, ComboboxState};
use gpui_kit::component::input::{
    EditorState, InputEvent, InputState, ShowCompletions, ShowHover, TextareaState,
};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::tree::{TreeEvent, TreeState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IndexPath, Selectable, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;
use lru::LruCache;

use githunk_core::{
    CommitPatchKind, FileChange, FileDiff, RepoSnapshot, VisibilityTarget, WatchEvent,
    WorktreeRemovalBlocker, commit_branch_name, commit_url_from_remote,
};

use githunk_core::workspace::{WorkspaceColor, WorkspaceStore};
use githunk_core::{layout_graph_with_head_and_colors, layout_graph_with_wip_and_colors};
use githunk_ui::settings::{
    ActivityBranchScopePreference, ActivityDateBasisPreference, ActivityWeekStartPreference,
    AppSettings, AuthorAliasGroup, LanguagePreference, TabBarDisplayMode, ThemePreference,
};
use githunk_ui::state::repo_tab::{
    ActiveDiff, CenterView, CommitAuthor, Comparison, RepoTab, SidebarGroup,
};

use crate::shell_ui as ui;
#[allow(unused_imports)]
pub(crate) use crate::t;
use githunk_logger::app_log;
use githunk_ui::actions::{
    ClearCommitSearch, ClearSidebarSearch, CloseDiff, CloseDiffSearch, CodeCursorDown,
    CodeCursorUp, CommitActive, ConflictRedo, ConflictUndo, DiffDiscardHunk, DiffNextHunk,
    DiffPrevHunk, DiffSelectNextMatch, DiffStageHunk, DiffUnstageHunk, FocusBranchSearch,
    FocusCommitSearch, NextCommitSearchMatch, NextDiffSearchMatch, NextWorkspaceGroup,
    OpenActivity, OpenCommandPalette, OpenFilePalette, OpenRepository, PrevWorkspaceGroup,
    PreviousCommitSearchMatch, PreviousDiffSearchMatch, Refresh, SaveResolvedConflict, ZoomIn,
    ZoomOut, ZoomReset,
};
use githunk_ui::{i18n, settings, state};

#[cfg(any(test, feature = "test-support"))]
pub use diff_trees::{
    combine_change_diffs, next_diff_cursor_position, resolve_code_selection_range,
};
#[cfg(any(test, feature = "test-support"))]
pub use settings_panels::is_conflict_error_message;
pub use types::*;

/// Default number of inactive repository tabs kept warm in memory alongside
/// the active tab. Setting this to `0` immediately parks idle inactive tabs on
/// tab switch (unless guarded by an unsaved commit draft or in-flight task) so
/// only the active repository keeps snapshots, histories, and `gix` packfiles
/// in memory.
pub const WARM_INACTIVE_REPO_BUDGET: usize = 0;

/// Default number of inactive remote repository tabs (backends advertising
/// `prefers_warm_cache = true`, such as SSH, Remote Web, and Forge VFS) kept
/// warm in memory so switching tabs and returning avoids re-fetching over the
/// network.
pub const WARM_INACTIVE_REMOTE_REPO_BUDGET: usize = 6;

/// Inactive warm repository tabs untouched for this duration are parked
/// automatically to reclaim snapshots, histories, and `gix` packfile handles.
pub const WARM_INACTIVE_REPO_IDLE_TTL: Duration = Duration::from_secs(15 * 60);

/// Inactive warm remote repository tabs untouched for this duration are parked
/// automatically.
pub const WARM_INACTIVE_REMOTE_REPO_IDLE_TTL: Duration = Duration::from_secs(60 * 60);

/// Hidden Activity views untouched for this duration are evicted automatically
/// to reclaim cached commit headers, aggregations, and monthly reports.
pub const ACTIVITY_VIEW_IDLE_TTL: Duration = Duration::from_secs(10 * 60);

/// Sweep cadence for checking whether any warm inactive tab or hidden Activity
/// view has exceeded its idle TTL.
const IDLE_PARK_SWEEP_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HubSection {
    #[default]
    Workspaces,
    Activity,
}

pub struct TabState {
    pub tabs: Vec<AppTab>,
    pub active_tab: Option<usize>,
    pub hub_section: HubSection,
    pub next_tab_id: u64,
    pub last_active_repository: Option<PathBuf>,
    pub tool_return_tabs: HashMap<AppTabId, AppTabId>,
    pub open_error: Option<String>,
    pub open_busy: Option<String>,
    pub tab_bar_scroll: ScrollHandle,
    pub pending_tab_bar_scroll: Option<AppTabId>,
    pub tab_drag_indicator: Option<(AppTabId, DragInsertSide)>,
    pub tab_drag_cursor_x: Option<f32>,
    pub tab_drag_auto_scroll_task: Option<Task<()>>,
    pub workspaces: WorkspaceStore,
    pub last_saved_workspaces: Option<WorkspaceStore>,
    pub workspaces_path: Option<PathBuf>,
    /// Tabs brought back from the previous session (or parked while inactive)
    /// whose repository has not been read yet. Their snapshot is loaded the
    /// next time they are shown.
    pub restored_tabs: HashSet<u64>,
    pub session_restored: bool,
    pub pending_repositories: HashSet<(String, PathBuf)>,
    /// Refs-only snapshots whose working tree has not been read yet, keyed by
    /// tab. They wait here until the tab's first history page is on screen, so
    /// the graph paints before the status walk starts competing for the disk.
    pub deferred_working_tree: HashMap<u64, RepoSnapshot>,
    /// Monotonic sequence stamped on repository tabs when activated so MRU
    /// parking evicts the least-recently-used inactive repositories first.
    pub tab_activation_seq: u64,
    /// Maximum number of inactive local repositories kept warm in memory.
    pub warm_inactive_repo_budget: usize,
    /// Maximum number of inactive remote repositories (`prefers_warm_cache`)
    /// kept warm in memory.
    pub warm_inactive_remote_repo_budget: usize,
    /// Cooperative cancellation token per repository tab, cancelled whenever
    /// the tab is closed, parked, switched to another worktree, or refreshed.
    pub tab_cancel_tokens: HashMap<u64, githunk_executor::CancellationToken>,
    /// Active origin filter (All / Local / Remote) in the Hub.
    pub hub_origin_filter: ui::HubOriginFilter,
    /// Cached real-time status badges for repositories displayed in the Hub.
    pub hub_repo_statuses: HashMap<PathBuf, (ui::HubRepoBadgeState, Instant)>,
    /// Monotonic generation bumped on manual Hub status refresh to drop stale scans.
    pub hub_status_scan_generation: u64,
    /// Active background sweep scanning Hub repository status badges.
    pub hub_status_scan_task: Option<Task<()>>,
    /// Per-repository batch pull status pills shown in the Hub.
    pub hub_batch_pull_states: HashMap<PathBuf, ui::HubBatchPullState>,
    /// Active batch pull tasks keyed by workspace id.
    pub hub_batch_pull_tasks: HashMap<String, Task<()>>,
    /// Monotonic generation for debounced `workspaces.json` saves.
    pub workspaces_save_generation: u64,
    /// Set once the user confirms closing the window/app so `on_window_should_close` allows it.
    pub close_window_confirmed: bool,
    /// Prevents opening duplicate close-guard confirmation dialogs while a check or prompt is active.
    pub close_guard_in_flight: bool,
}

pub struct StartupConfig {
    pub settings: AppSettings,
    pub workspaces: WorkspaceStore,
    pub keymap: githunk_ui::keymap::KeymapStore,
}

#[derive(Clone, Debug)]
pub struct AppBootstrapPaths {
    pub activity_cache_dir: PathBuf,
    pub reviews_dir: PathBuf,
    pub settings_path: Option<PathBuf>,
    pub keymap_path: Option<PathBuf>,
    pub workspaces_path: Option<PathBuf>,
}

impl TabState {
    fn new_with(workspaces: WorkspaceStore, workspaces_path: Option<PathBuf>) -> Self {
        Self {
            tabs: Vec::new(),
            active_tab: None,
            hub_section: HubSection::Workspaces,
            next_tab_id: 1,
            last_active_repository: None,
            tool_return_tabs: HashMap::new(),
            open_error: None,
            open_busy: None,
            tab_bar_scroll: ScrollHandle::new(),
            pending_tab_bar_scroll: None,
            tab_drag_indicator: None,
            tab_drag_cursor_x: None,
            tab_drag_auto_scroll_task: None,
            last_saved_workspaces: workspaces_path.as_ref().map(|_| workspaces.clone()),
            workspaces,
            workspaces_path,
            restored_tabs: HashSet::new(),
            session_restored: false,
            pending_repositories: HashSet::new(),
            deferred_working_tree: HashMap::new(),
            tab_activation_seq: 0,
            warm_inactive_repo_budget: WARM_INACTIVE_REPO_BUDGET,
            warm_inactive_remote_repo_budget: WARM_INACTIVE_REMOTE_REPO_BUDGET,
            tab_cancel_tokens: HashMap::new(),
            hub_origin_filter: ui::HubOriginFilter::All,
            hub_repo_statuses: HashMap::new(),
            hub_status_scan_generation: 0,
            hub_status_scan_task: None,
            hub_batch_pull_states: HashMap::new(),
            hub_batch_pull_tasks: HashMap::new(),
            workspaces_save_generation: 0,
            close_window_confirmed: false,
            close_guard_in_flight: false,
        }
    }
}

pub struct CommitGraphUiState {
    pub commit_graph_row_height: f32,
    /// Width of one lane in the graph column, published by the graph's render
    /// pass so a reveal can tell whether a commit's node is off to the side.
    pub commit_graph_lane_step: f32,
    pub commit_graph_scroll: ScrollHandle,
    pub commit_graph_offset_y: f32,
    pub commit_graph_horizontal_scroll: ScrollHandle,
    pub commit_graph_view: Entity<ui::CommitGraphBodyView>,
    pub commit_graph_column_widths: [f32; 6],
    pub commit_graph_column_order: [CommitGraphColumn; 6],
    pub commit_graph_hidden_columns: Vec<CommitGraphColumn>,
    pub commit_graph_column_drag_indicator: Option<(CommitGraphColumn, DragInsertSide)>,
    pub commit_graph_resize_origin: Option<(f32, CommitGraphColumn, [f32; 6])>,
    /// A commit picked from the sidebar that the graph could not center yet
    /// (its row was not in the loaded history): retried once the history
    /// finishes loading.
    pub pending_reveal: Option<(u64, [u8; 20])>,
    /// A saved review record clicked from Activity whose repository history
    /// had not loaded yet: restored once history becomes available.
    pub pending_review_restore: Option<(
        u64,
        githunk_plugin_review_api::ReviewRecord,
        Option<PathBuf>,
    )>,
    pub bisect_last_message: Option<String>,
}

impl CommitGraphUiState {
    fn new(cx: &mut Context<AppShell>, settings: &AppSettings) -> Self {
        let commit_graph_scroll = ScrollHandle::new();
        let commit_graph_horizontal_scroll = ScrollHandle::new();
        let commit_graph_view = cx.new(|_| {
            ui::CommitGraphBodyView::new(
                commit_graph_scroll.clone(),
                commit_graph_horizontal_scroll.clone(),
            )
        });
        Self {
            commit_graph_row_height: 36.0,
            commit_graph_lane_step: 0.0,
            commit_graph_scroll,
            commit_graph_offset_y: 0.0,
            commit_graph_horizontal_scroll,
            commit_graph_view,
            commit_graph_column_widths: settings
                .commit_graph_column_widths
                .unwrap_or(ui::DEFAULT_COMMIT_GRAPH_COLUMN_WIDTHS),
            commit_graph_column_order: settings
                .commit_graph_column_order
                .unwrap_or(CommitGraphColumn::DEFAULT_ORDER),
            commit_graph_hidden_columns: settings.commit_graph_hidden_columns.clone(),
            commit_graph_column_drag_indicator: None,
            commit_graph_resize_origin: None,
            pending_reveal: None,
            pending_review_restore: None,
            bisect_last_message: None,
        }
    }

    pub fn visible_columns(&self) -> Vec<CommitGraphColumn> {
        CommitGraphColumn::visible_columns(
            self.commit_graph_column_order,
            &self.commit_graph_hidden_columns,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartialPatchKind {
    Stage,
    Unstage,
    Discard,
}

pub type BlameCacheKey = (u64, PathBuf, PathBuf, Option<String>);

#[derive(Clone)]
pub enum BlameCacheEntry {
    Loading,
    Loaded(Arc<githunk_core::FileBlame>),
    Failed(String),
}

const BLAME_CACHE_CAPACITY: usize = 3;

pub type FileHistoryCacheKey = (u64, PathBuf, PathBuf, Option<(usize, usize)>);

#[derive(Clone)]
pub enum FileHistoryCacheEntry {
    Loading,
    Loaded(Arc<Vec<githunk_core::FileHistoryEntry>>),
    Failed(String),
}

const FILE_HISTORY_CACHE_CAPACITY: usize = 4;

pub type FileTreeRevealKey = (u64, PathBuf, Option<SharedString>, bool);
pub type CommitFileTreeRevealKey = (
    u64,
    Option<[u8; 20]>,
    Option<Comparison>,
    Option<SharedString>,
);

pub use diff_trees::MultiFileDiffScope;

pub struct FileTreeDiffState {
    pub file_tree: Entity<TreeState>,
    pub unstaged_file_tree: Entity<TreeState>,
    pub staged_file_tree: Entity<TreeState>,
    pub commit_file_tree: Entity<TreeState>,
    pub comparison_file_tree: Entity<TreeState>,
    pub repo_file_tree: Entity<TreeState>,
    pub diff_states: LruCache<(u64, PathBuf, ActiveDiff), Entity<DiffState>>,
    pub code_cursors: LruCache<(u64, PathBuf, String), DiffLinePosition>,
    pub diff_line_drag_active: bool,
    pub hovered_code_line: Option<DiffLinePosition>,
    pub code_text_dragging: bool,
    pub code_text_drag_anchor: Option<DiffLinePosition>,
    pub code_text_drag_focus: Option<DiffLinePosition>,
    pub blame_focus_handle: FocusHandle,
    pub conflict_focus_handle: FocusHandle,
    pub diff_mode: DiffMode,
    pub conflict_view_mode: settings::ConflictViewMode,
    pub conflict_show_base: bool,
    pub conflict_inline_editing: bool,
    pub conflict_model_key: Option<(u64, PathBuf, PathBuf, u64)>,
    pub conflict_model: Option<ui::ThreeWayConflictModel>,
    pub conflict_result_textarea: Option<Entity<EditorState>>,
    pub conflict_editor_language: std::rc::Rc<std::cell::RefCell<String>>,
    pub conflict_result_last_synced: String,
    pub conflict_current_scroll: ui::ConflictPaneScroll,
    pub conflict_incoming_scroll: ui::ConflictPaneScroll,
    pub conflict_advance_after_resolve: bool,
    pub _conflict_result_subscription: Option<Subscription>,
    pub conflict_diagnostics_task: Option<Task<()>>,
    pub diff_split_ratio: f32,
    pub diff_markdown_preview: bool,
    pub diff_full_context: bool,
    pub diff_multi_file: bool,
    pub multi_file_diff_states: LruCache<(u64, PathBuf, MultiFileDiffScope), Entity<DiffState>>,
    pub multi_file_diffs: LruCache<(u64, PathBuf, MultiFileDiffScope), Arc<FileDiff>>,
    pub multi_file_diff_generation: u64,
    pub active_plugin_center_view: Option<(u64, String, githunk_plugin_api::CenterViewRenderFn)>,
    pub diff_inline_mode: settings::DiffInlineMode,
    pub active_hunk_index: usize,
    pub diff_blame_enabled: bool,
    pub blame_cache: LruCache<BlameCacheKey, BlameCacheEntry>,
    pub blame_expanded_line: Option<gpui_diff::DiffLinePosition>,
    pub blame_rev_override: Option<(PathBuf, String)>,
    pub blame_rev_stack: Vec<(PathBuf, Option<String>)>,
    pub blame_scroll: gpui_kit::UniformListScrollHandle,
    pub file_history_open: bool,
    pub file_history_range: Option<(usize, usize)>,
    pub file_history_cache: LruCache<FileHistoryCacheKey, FileHistoryCacheEntry>,
    pub file_history_expanded_oid: Option<[u8; 20]>,
    pub empty_diff_state: Entity<DiffState>,
    pub file_preview_editor: Option<Entity<EditorState>>,
    pub file_preview_editor_language: std::rc::Rc<std::cell::RefCell<String>>,
    pub file_preview_editor_key: Option<(u64, PathBuf, PathBuf, u64, usize)>,
    pub image_view: ui::ImageViewState,
    pub comparison_diff_states: LruCache<(u64, PathBuf, PathBuf, Comparison), Entity<DiffState>>,
    pub comparison_diffs: LruCache<(u64, PathBuf, PathBuf, Comparison), Arc<FileDiff>>,
    pub comparison_file_requests: HashSet<(u64, PathBuf, Comparison)>,
    pub file_tree_view: ui::FileTreeView,
    pub commit_file_tree_view: ui::FileTreeView,
    pub repo_file_tree_view: ui::FileTreeView,
    pub file_tree_revision: Option<FileTreeRevision>,
    pub file_tree_last_revealed: Option<FileTreeRevealKey>,
    pub changed_files_index: Arc<ui::ChangedFilesIndex>,
    pub commit_file_tree_revision: Option<CommitFileTreeRevision>,
    pub commit_file_tree_last_revealed: Option<CommitFileTreeRevealKey>,
    pub commit_files_statuses: Arc<HashMap<PathBuf, githunk_core::ChangeKind>>,
    pub commit_files_statuses_revision: u64,
    pub commit_files_all_expanded: bool,
    pub repo_file_tree_revision: Option<(
        u64,
        PathBuf,
        usize,
        ui::FileTreeView,
        String,
        githunk_core::SearchOptions,
    )>,
    pub repo_files_status_maps: Arc<ui::ChangeStatusMaps>,
    pub repo_files_status_revision: Option<(u64, PathBuf, u64)>,
    pub repo_files_all_expanded: bool,
    pub tree_expansion_generation: u64,
    pub tree_expansion_save_gen: u64,
    pub expanded_tree_items: HashSet<SharedString>,
    pub repo_file_expanded_items: HashSet<SharedString>,
    pub commit_files_collapsed: bool,
    pub wt_unstaged_collapsed: bool,
    pub wt_staged_collapsed: bool,
    pub cd_commits_collapsed: bool,
    pub wt_pane_stack: Entity<ui::AccordionPaneStackState>,
    pub cd_pane_stack: Entity<ui::AccordionPaneStackState>,
    pub diff_center_view: Entity<render::DiffCenterView>,
    pub unstaged_section_view: Entity<render::ChangedFilesSectionView>,
    pub staged_section_view: Entity<render::ChangedFilesSectionView>,
    pub commit_detail_files_view: Entity<render::CommitDetailFilesView>,
    pub _tree_subscription: Subscription,
    pub _tree_observer: Subscription,
    pub _unstaged_tree_subscription: Subscription,
    pub _unstaged_tree_observer: Subscription,
    pub _staged_tree_subscription: Subscription,
    pub _staged_tree_observer: Subscription,
    pub _commit_tree_subscription: Subscription,
    pub _commit_tree_observer: Subscription,
    pub _comparison_tree_subscription: Subscription,
    pub _comparison_tree_observer: Subscription,
    pub _repo_tree_subscription: Subscription,
}

#[derive(Default)]
pub struct WatcherState {
    pub _watch_guard: Option<githunk_backend::WatchGuard>,
    pub watch_task: Option<Task<()>>,
    pub watched_key: Option<(String, PathBuf)>,
    pub watch_generation: u64,
    pub watch_suppress_until: Option<Instant>,
    pub last_worktree_scan_duration: Duration,
    pub next_worktree_refresh_after: Option<Instant>,
    pub pending_worktree_refresh_scope: Option<githunk_core::WatchScope>,
    pub auto_refresh_generation: u64,
}

impl WatcherState {
    #[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
    pub fn watched_worktree(&self) -> Option<&Path> {
        self.watched_key.as_ref().map(|(_, path)| path.as_path())
    }
}

impl Drop for WatcherState {
    fn drop(&mut self) {
        let Some(guard) = self._watch_guard.take() else {
            return;
        };
        #[cfg(all(not(target_family = "wasm"), not(any(test, feature = "test-support"))))]
        {
            // Offload OS watcher teardown (e.g. macOS FSEventStreamStop/Invalidate)
            // when the window/AppShell drops directly; if spawning fails, `guard`
            // drops synchronously as a safe fallback.
            let _ = std::thread::Builder::new()
                .name("watch-guard-drop".into())
                .spawn(move || drop(guard));
        }
        #[cfg(any(target_family = "wasm", test, feature = "test-support"))]
        {
            drop(guard);
        }
    }
}

pub struct TerminalInstance {
    pub id: u64,
    pub view: Entity<ui::TerminalView>,
    pub _subscription: Subscription,
    pub _event_subscription: Subscription,
}

#[derive(Default)]
pub struct TerminalSessionGroup {
    pub instances: Vec<TerminalInstance>,
    pub active_index: usize,
}

impl TerminalSessionGroup {
    pub fn active_view(&self) -> Option<Entity<ui::TerminalView>> {
        self.instances
            .get(self.active_index)
            .or_else(|| self.instances.first())
            .map(|instance| instance.view.clone())
    }
}

pub struct BottomPanelState {
    pub log_panel_open: bool,
    pub log_panel_minimized: bool,
    pub non_repo_log_panel_open: bool,
    pub non_repo_log_panel_minimized: bool,
    pub bottom_panel_tab: BottomPanelTab,
    pub log_panel_errors_only: bool,
    pub log_panel_expanded_entry: Option<u64>,
    pub log_panel_scroll: UniformListScrollHandle,
    pub log_panel_last_revision: u64,
    pub log_panel_cache: Option<ui::RepoLogCache>,
    pub repo_log_loading: bool,
    pub repo_log_loading_key: Option<(u64, Vec<PathBuf>, bool)>,
    pub app_log_filter: ui::AppLogFilter,
    pub app_log_scroll: UniformListScrollHandle,
    pub app_log_last_revision: u64,
    pub app_log_cache: Option<ui::AppLogCache>,
    pub app_log_loading: bool,
    pub app_log_loading_key: Option<(u64, ui::AppLogFilter)>,
    pub terminal_tabs_scroll: ScrollHandle,
    pub terminal_tab_drag_indicator: Option<(u64, DragInsertSide)>,
    pub terminal_tab_drag_cursor_x: Option<f32>,
    pub terminal_tab_drag_auto_scroll_task: Option<Task<()>>,
    pub terminal_sessions: HashMap<(u64, PathBuf), TerminalSessionGroup>,
    pub fallback_terminal_sessions: TerminalSessionGroup,
    pub next_terminal_id: u64,
    pub terminal_focused: bool,
    pub last_visible_terminal_id: Option<gpui_kit::EntityId>,
    pub terminal_visibility_dirty: bool,
    pub last_terminal_command_alert: Option<Instant>,
    pub last_handled_repo_error: Option<(u64, String)>,
    pub reflog_entries: Vec<githunk_core::ReflogEntry>,
    pub reflog_loading: bool,
    pub reflog_error: Option<String>,
    pub reflog_loaded_scope: Option<(u64, PathBuf, u64)>,
    pub reflog_scroll: ScrollHandle,
    pub log_body_view: Option<Entity<render::LogPanelBodyView>>,
}

impl Default for BottomPanelState {
    fn default() -> Self {
        Self {
            log_panel_open: false,
            log_panel_minimized: false,
            non_repo_log_panel_open: false,
            non_repo_log_panel_minimized: false,
            bottom_panel_tab: BottomPanelTab::RepoLog,
            log_panel_errors_only: false,
            log_panel_expanded_entry: None,
            log_panel_scroll: UniformListScrollHandle::new(),
            log_panel_last_revision: 0,
            log_panel_cache: None,
            repo_log_loading: false,
            repo_log_loading_key: None,
            app_log_filter: ui::AppLogFilter::All,
            app_log_scroll: UniformListScrollHandle::new(),
            app_log_last_revision: 0,
            app_log_cache: None,
            app_log_loading: false,
            app_log_loading_key: None,
            terminal_tabs_scroll: ScrollHandle::new(),
            terminal_tab_drag_indicator: None,
            terminal_tab_drag_cursor_x: None,
            terminal_tab_drag_auto_scroll_task: None,
            terminal_sessions: HashMap::new(),
            fallback_terminal_sessions: TerminalSessionGroup::default(),
            next_terminal_id: 1,
            terminal_focused: false,
            last_visible_terminal_id: None,
            terminal_visibility_dirty: false,
            last_terminal_command_alert: None,
            last_handled_repo_error: None,
            reflog_entries: Vec::new(),
            reflog_loading: false,
            reflog_error: None,
            reflog_loaded_scope: None,
            reflog_scroll: ScrollHandle::new(),
            log_body_view: None,
        }
    }
}

pub struct SettingsFormState {
    pub active_section: SettingsSection,
    pub inputs_initialized: bool,
    pub settings_view_state: Option<Entity<gpui_kit::component::setting::SettingsState>>,
    pub branch_grouping_rule_inputs: Vec<BranchGroupingRuleInput>,
    pub branch_grouping_rule_subscriptions: Vec<(String, Subscription)>,
    pub author_alias_group_inputs: Vec<AuthorAliasGroupInput>,
    pub author_alias_group_subscriptions: Vec<(String, Subscription)>,
    pub settings: AppSettings,
    pub settings_path: Option<PathBuf>,
    pub activity_cache_summary: githunk_activity::cache::DiskCacheSummary,
    pub log_storage_summary: githunk_logger::LogStorageSummary,
    pub storage_summary_generation: u64,
    pub storage_summary_loaded: bool,
    pub cli_install_status: Option<githunk_platform::CliInstallSummary>,
    pub cli_busy: bool,
    pub cli_feedback: Option<(bool, String)>,
    pub keymap: githunk_ui::keymap::KeymapStore,
    pub keymap_path: Option<PathBuf>,
    pub recording_keymap_action: Option<String>,
    pub global_hotkey_error: Option<String>,
    pub pending_settings_page_id: Option<String>,
    pub plugin_text_inputs: HashMap<(String, String), Entity<InputState>>,
    pub plugin_textarea_inputs: HashMap<(String, String), Entity<TextareaState>>,
    pub _plugin_input_subscriptions: Vec<Subscription>,
}

impl SettingsFormState {
    fn new_with(
        settings: AppSettings,
        keymap: githunk_ui::keymap::KeymapStore,
        settings_path: Option<PathBuf>,
        keymap_path: Option<PathBuf>,
    ) -> Self {
        Self {
            active_section: SettingsSection::General,
            inputs_initialized: false,
            settings_view_state: None,
            branch_grouping_rule_inputs: Vec::new(),
            branch_grouping_rule_subscriptions: Vec::new(),
            author_alias_group_inputs: Vec::new(),
            author_alias_group_subscriptions: Vec::new(),
            settings,
            settings_path,
            activity_cache_summary: githunk_activity::cache::DiskCacheSummary::default(),
            log_storage_summary: githunk_logger::LogStorageSummary::default(),
            storage_summary_generation: 0,
            storage_summary_loaded: false,
            cli_install_status: None,
            cli_busy: false,
            cli_feedback: None,
            keymap,
            keymap_path,
            recording_keymap_action: None,
            global_hotkey_error: None,
            pending_settings_page_id: None,
            plugin_text_inputs: HashMap::new(),
            plugin_textarea_inputs: HashMap::new(),
            _plugin_input_subscriptions: Vec::new(),
        }
    }
}

pub struct PendingPushRejected {
    pub tab: Entity<RepoTab>,
    /// `Some((remote, local_branch, remote_branch))` for an explicit branch push,
    /// or `None` for the active branch `git push`.
    pub branch_target: Option<(String, String, String)>,
}

#[derive(Clone, Copy, Debug)]
pub enum RemoteBranchPromptKind {
    Pull { mode: githunk_core::PullMode },
    Push,
}

pub struct PendingRemoteBranchPrompt {
    pub tab: Entity<RepoTab>,
    pub kind: RemoteBranchPromptKind,
}

pub struct PendingMissingGitLfs {
    pub tab: Entity<RepoTab>,
    pub from_error: bool,
}

pub struct PendingForceRemoveWorktree {
    pub tab: Entity<RepoTab>,
    pub path: PathBuf,
    pub blocker: WorktreeRemovalBlocker,
}

pub struct AppShell {
    pub tab_state: TabState,
    #[allow(clippy::type_complexity)]
    pub embedded_bounds: std::rc::Rc<std::cell::Cell<Option<(f32, f32, f32, f32)>>>,
    pub activity_summary_cache: plugin_runtime::ActivityHeaderCache,
    pub activity_summary_scan_gen: u64,
    pub activity_summary_scan_task: Option<Task<()>>,
    pub last_plugin_runtime_sync: Option<plugin_runtime::PluginRuntimeSyncKey>,
    pub graph_ui: CommitGraphUiState,
    pub file_tree_diff: FileTreeDiffState,
    pub search_inputs: SearchInputState,
    pub watcher: WatcherState,
    pub bottom_panel: BottomPanelState,
    pub settings_form: SettingsFormState,
    pub services: githunk_backend::AppServices,
    pub host: Arc<dyn githunk_platform::AppHost>,
    pub platform_callbacks: githunk_ui::ShellPlatformCallbacks,
    pub plugins: crate::plugin::PluginRegistry,
    pub(crate) diff_host: std::rc::Rc<plugins_and_nav::WorkbenchDiffHostImpl>,
    pub titlebar_view: Entity<render::TitlebarView>,
    pub sidebar_view: Entity<ui::sidebar::SidebarView>,
    pub host_adapter: githunk_ui::WorkspaceHostAdapter,
    pub sidebar_host: ui::sidebar::SidebarHost,
    pub workspace_dock: ui::WorkspaceDock,
    pub sidebar_expanded_width: Pixels,
    pub active_sidebar_panel: settings::SidebarPanel,
    pub active_plugin_sidebar_view: Option<String>,
    pub activity_bar_drag_indicator: Option<(String, ui::ActivityBarDropEdge)>,
    pub sidebar_panel_overrides: HashMap<(u64, PathBuf), settings::SidebarPanel>,
    pub focus_handle: FocusHandle,
    pub _appearance_subscription: Subscription,
    pub _activation_subscription: Subscription,
    pub inspector_collapsed: bool,
    pub commit_box_collapsed: bool,
    pub activity_view: Option<Entity<githunk_activity::ActivityView>>,
    pub activity_host_state: Entity<tabs::ActivityHostState>,
    pub activity_view_last_active_at: Option<Instant>,
    pub activity_cache_dir: PathBuf,
    pub reviews_dir: PathBuf,
    pub remote_connection_badge: Option<githunk_ui::ui::status_bar::RemoteConnectionBadge>,
    pub command_palette_open: bool,
    pub command_palette_dialog_id: Option<gpui_kit::component::dialog::DialogId>,
    pub command_palette_view: Option<Entity<ui::CommandPaletteView>>,
    pub command_palette_is_commands: bool,
    pub pending_push_rejected: Option<PendingPushRejected>,
    pub pending_remote_branch_prompt: Option<PendingRemoteBranchPrompt>,
    pub pending_missing_git_lfs: Option<PendingMissingGitLfs>,
    pub pending_force_remove_worktree: Option<PendingForceRemoveWorktree>,
    pub git_lfs_checked_repos: std::collections::HashSet<PathBuf>,
    pub git_slots: GitTaskSlots,
    pub sync_registry: sync_registry::RepoSyncRegistry,
}

#[derive(Default)]
pub struct GitTaskSlots {
    pub active_diff: githunk_executor::LatestGenerationSlot,
    pub comparison_diff: githunk_executor::LatestGenerationSlot,
    pub commit_files: githunk_executor::LatestGenerationSlot,
    pub comparison_files: githunk_executor::LatestGenerationSlot,
    pub file_preview: githunk_executor::LatestGenerationSlot,
    pub commit_search: githunk_executor::LatestGenerationSlot,
    pub repo_file_tree: githunk_executor::LatestGenerationSlot,
    pub refresh_snapshot: HashMap<u64, githunk_executor::LatestGenerationSlot>,
}

pub fn bounded_cache<K: std::hash::Hash + Eq, V>(capacity: usize) -> LruCache<K, V> {
    LruCache::new(NonZeroUsize::new(capacity.max(1)).expect("nonzero cache capacity"))
}

pub fn retain_cached<K: std::hash::Hash + Eq + Clone, V>(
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
pub struct CurrentThemePreference(pub ThemePreference);

impl Global for CurrentThemePreference {}

pub use githunk_ui::{
    BASE_REM_SIZE, CurrentCodeDiffFontSize, CurrentUiZoom, DEFAULT_APP_FONT_SIZE,
    base_code_diff_font_size_f32, current_code_diff_font_size_f32, current_ui_zoom,
};

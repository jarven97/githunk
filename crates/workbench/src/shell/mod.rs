mod file_tree_state;
pub use file_tree_state::*;
mod theme_and_layout;
pub use theme_and_layout::*;
#[cfg(test)]
mod navigator_tests;
mod plugins_and_nav;
mod theme_studio;
#[cfg(test)]
use plugins_and_nav::parse_hex_oid;

pub mod code_context_menu;
pub mod command_palette;
pub mod detached_diff;
pub mod diff_trees;
pub use diff_trees::normalize_diff_line_range;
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

use githunk_diff::{
    DiffDocumentFile as DiffFile, DiffLinePosition, DiffLineRange, DiffMode, DiffSide,
    NativeDiffEvent as DiffEvent, NativeDiffState as DiffState,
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
use githunk_ui::settings::{AppSettings, LanguagePreference, TabBarDisplayMode, ThemePreference};
use githunk_ui::state::repo_tab::{
    ActiveDiff, CenterView, CommitAuthor, Comparison, RepoTab, SidebarGroup,
};

use crate::shell_ui as ui;
#[allow(unused_imports)]
pub(crate) use crate::t;
use githunk_logger::app_log;
use githunk_ui::actions::{
    ClearCommitSearch, ClearSidebarSearch, CloseDiff, CloseDiffSearch, CodeCursorDown,
    CodeCursorUp, CommitActive, ConflictRedo, ConflictUndo, DiffNextHunk, DiffPrevHunk,
    DiffSelectNextMatch, FocusBranchSearch, FocusCommitSearch, NextCommitSearchMatch,
    NextDiffSearchMatch, NextTab, OpenCommandPalette, OpenFilePalette, OpenRepository, PrevTab,
    PreviousCommitSearchMatch, PreviousDiffSearchMatch, Refresh, SaveResolvedConflict, ZoomIn,
    ZoomOut, ZoomReset,
};
use githunk_ui::{i18n, settings, state};

#[cfg(any(test, feature = "test-support"))]
pub use diff_trees::{combine_change_diffs, resolve_code_selection_range};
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

/// Sweep cadence for checking whether any warm inactive tab or hidden plugin
/// view has exceeded its idle TTL.
const IDLE_PARK_SWEEP_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HubSection {
    #[default]
    Workspaces,
    Plugin(&'static str),
}

impl HubSection {
    pub fn is_plugin(self, plugin_id: &str) -> bool {
        matches!(self, Self::Plugin(id) if id == plugin_id)
    }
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

pub type InlineBlameDetailCacheKey = (u64, [u8; 20], PathBuf);

#[derive(Clone)]
pub enum InlineBlameDetailCacheEntry {
    Loading,
    Loaded(ui::InlineBlameDetail),
}

const INLINE_BLAME_DETAIL_CACHE_CAPACITY: usize = 16;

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

pub struct ActivePluginCenterView {
    pub tab_id: u64,
    pub view_id: String,
    pub render: githunk_plugin_api::CenterViewRenderFn,
    pub inspector: Option<githunk_plugin_api::CenterViewRenderFn>,
}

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
    pub conflict_result_last_synced: String,
    pub conflict_current_scroll: ui::ConflictPaneScroll,
    pub conflict_incoming_scroll: ui::ConflictPaneScroll,
    pub conflict_advance_after_resolve: bool,
    pub _conflict_result_subscription: Option<Subscription>,
    pub diff_split_ratio: f32,
    pub diff_markdown_preview: bool,
    pub diff_full_context: bool,
    pub diff_multi_file: bool,
    pub multi_file_diff_states: LruCache<(u64, PathBuf, MultiFileDiffScope), Entity<DiffState>>,
    pub multi_file_diffs: LruCache<(u64, PathBuf, MultiFileDiffScope), Arc<FileDiff>>,
    pub multi_file_loading: Option<((u64, PathBuf, MultiFileDiffScope), usize, usize)>,
    pub multi_file_pending_scroll: Option<((u64, PathBuf, MultiFileDiffScope), String)>,
    pub pending_single_file_viewport_anchor: Option<githunk_diff::DiffViewportAnchor>,
    pub multi_file_diff_generation: u64,
    pub multi_file_scroll_sync_last: Option<Instant>,
    pub multi_file_scroll_sync_gen: u64,
    pub multi_file_scroll_sync_task: Option<Task<()>>,
    pub active_plugin_center_view: Option<ActivePluginCenterView>,
    pub diff_inline_mode: settings::DiffInlineMode,
    pub active_hunk_index: usize,
    pub parsed_single_file_patch_cache: Option<(u64, Arc<githunk_core::ParsedPatch>)>,
    pub diff_blame_enabled: bool,
    pub blame_cache: LruCache<BlameCacheKey, BlameCacheEntry>,
    pub inline_blame_detail_cache: LruCache<InlineBlameDetailCacheKey, InlineBlameDetailCacheEntry>,
    pub inline_blame_revealed_pos: Option<DiffLinePosition>,
    pub inline_blame_delay_gen: u64,
    pub inline_blame_delay_task: Option<Task<()>>,
    pub blame_expanded_line: Option<githunk_diff::DiffLinePosition>,
    pub blame_rev_override: Option<(PathBuf, String)>,
    pub blame_rev_stack: Vec<(PathBuf, Option<String>)>,
    pub blame_scroll: gpui_kit::UniformListScrollHandle,
    pub last_blame_scroll_key: Option<BlameCacheKey>,
    pub file_history_open: bool,
    pub file_history_range: Option<(usize, usize)>,
    pub file_history_cache: LruCache<FileHistoryCacheKey, FileHistoryCacheEntry>,
    pub file_history_expanded_oid: Option<[u8; 20]>,
    pub empty_diff_state: Entity<DiffState>,
    pub file_preview_editor: Option<Entity<EditorState>>,
    pub file_preview_editor_key: Option<(u64, PathBuf, PathBuf, u64, usize)>,
    pub file_preview_editing: bool,
    pub file_preview_dirty: bool,
    pub file_preview_saving: bool,
    pub file_preview_original_text: String,
    pub _file_preview_editor_subscription: Option<gpui_kit::Subscription>,
    pub _file_preview_editor_change_subscription: Option<gpui_kit::Subscription>,
    pub custom_diff_view: githunk_diff::DiffRendererViewSlot,
    pub custom_preview_view: githunk_diff::DiffRendererViewSlot,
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
    pub commit_detail_decorations_cache: std::cell::RefCell<Option<CommitDetailDecorationsCache>>,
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

pub type BottomPanelVisibilitySnapshot = (bool, String, Option<(u64, PathBuf)>);

#[derive(Default)]
pub struct BottomPanelState {
    pub log_panel_open: bool,
    pub log_panel_minimized: bool,
    pub log_panel_maximized: Rc<std::cell::Cell<bool>>,
    pub log_panel_restore_height: Option<Pixels>,
    pub bottom_panel_tab: BottomPanelTab,
    pub last_bottom_panel_visibility: Option<BottomPanelVisibilitySnapshot>,
    pub last_handled_repo_error: Option<(u64, String)>,
}

pub struct SettingsFormState {
    pub active_section: SettingsSection,
    pub inputs_initialized: bool,
    pub settings_view_state: Option<Entity<gpui_kit::component::setting::SettingsState>>,
    pub branch_grouping_rule_inputs: Vec<BranchGroupingRuleInput>,
    pub branch_grouping_rule_subscriptions: Vec<(String, Subscription)>,
    pub settings: AppSettings,
    pub settings_path: Option<PathBuf>,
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
    pub code_font_family_combobox: Option<Entity<githunk_ui::fonts::CodeFontComboboxState>>,
    pub _code_font_family_subscription: Option<Subscription>,
    pub code_diff_font_size_input: Option<Entity<InputState>>,
    pub _code_diff_font_size_subscription: Option<Subscription>,
    pub plugin_text_inputs: HashMap<(String, String), Entity<InputState>>,
    pub plugin_textarea_inputs: HashMap<(String, String), Entity<TextareaState>>,
    pub _plugin_input_subscriptions: Vec<Subscription>,
    pub theme_editor: theme_studio::ThemeEditorState,
    pub discovered_external_themes: Vec<githunk_ui::themes::DiscoveredExternalTheme>,
    pub external_themes_scanning: bool,
    pub external_theme_error: Option<String>,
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
            settings,
            settings_path,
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
            code_font_family_combobox: None,
            _code_font_family_subscription: None,
            code_diff_font_size_input: None,
            _code_diff_font_size_subscription: None,
            plugin_text_inputs: HashMap::new(),
            plugin_textarea_inputs: HashMap::new(),
            _plugin_input_subscriptions: Vec::new(),
            theme_editor: theme_studio::ThemeEditorState::default(),
            discovered_external_themes: Vec::new(),
            external_themes_scanning: false,
            external_theme_error: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PushRejectedTarget {
    CurrentBranch,
    Branch {
        remote: String,
        local_branch: String,
        remote_branch: String,
    },
    Tag {
        remote: String,
        tag: String,
    },
}

pub struct PendingPushRejected {
    pub tab: Entity<RepoTab>,
    pub target: PushRejectedTarget,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoundRemoteAuthPromptReason {
    HttpAuthRejected,
    Blocked(githunk_plugin_api::BlockedBoundRemoteAuthReason),
}

pub struct PendingBoundRemoteAuthPrompt {
    pub tab: Option<Entity<RepoTab>>,
    pub account_login: String,
    pub host: String,
    pub binding_key: String,
    pub is_explicit_binding: bool,
    pub reason: BoundRemoteAuthPromptReason,
    pub manage_accounts_command_id: Option<&'static str>,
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
    pub last_plugin_runtime_sync: Option<plugin_runtime::PluginRuntimeSyncKey>,
    pub window_bounds_save_task: Option<Task<()>>,
    pub author_identity_listener_bound: std::cell::Cell<bool>,
    pub graph_ui: CommitGraphUiState,
    pub file_tree_diff: FileTreeDiffState,
    pub search_inputs: SearchInputState,
    pub watcher: WatcherState,
    pub bottom_panel: BottomPanelState,
    pub settings_form: SettingsFormState,
    pub services: githunk_backend::AppServices,
    pub host: Arc<dyn githunk_platform::AppHost>,
    pub platform_callbacks: githunk_ui::ShellPlatformCallbacks,
    pub plugins: crate::plugin::PluginHost,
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
    pub nav_popover: NavPopoverState,
    pub vertical_tab_hover: VerticalTabHoverState,
    pub focus_handle: FocusHandle,
    pub _focus_lost_subscription: Subscription,
    pub _appearance_subscription: Subscription,
    pub _activation_subscription: Subscription,
    pub inspector_collapsed: bool,
    pub commit_box_collapsed: bool,
    pub workspace_catalog: std::rc::Rc<std::cell::RefCell<tabs::HostWorkspaceSnapshot>>,
    pub remote_connection_badge: Option<githunk_ui::ui::status_bar::RemoteConnectionBadge>,
    pub command_palette_open: bool,
    pub command_palette_dialog_id: Option<gpui_kit::component::dialog::DialogId>,
    pub command_palette_view: Option<Entity<ui::CommandPaletteView>>,
    pub command_palette_is_commands: bool,
    pub pending_push_rejected: Option<PendingPushRejected>,
    pub pending_remote_branch_prompt: Option<PendingRemoteBranchPrompt>,
    pub pending_missing_git_lfs: Option<PendingMissingGitLfs>,
    pub pending_bound_remote_auth_prompt: Option<PendingBoundRemoteAuthPrompt>,
    pub pending_force_remove_worktree: Option<PendingForceRemoveWorktree>,
    pub pending_dialog_drain_scheduled: bool,
    pub(crate) remote_auth_ui_cache: std::cell::RefCell<git_ops::remote_auth::RemoteAuthUiCache>,
    pub git_lfs_checked_repos: std::collections::HashSet<PathBuf>,
    pub git_slots: GitTaskSlots,
    pub sync_registry: sync_registry::RepoSyncRegistry,
    pub detached_diff: detached_diff::DetachedDiffState,
    pub detached_diff_host: Option<detached_diff::DetachedDiffHostContext>,
}

pub struct NavPopoverState {
    pub open: bool,
    pub focus_handle: FocusHandle,
    pub pointer_in_activity_bar: bool,
    pub pointer_in_sidebar: bool,
    pub hovered_item: Option<ui::ActivityBarTarget>,
    pub open_gen: u64,
    pub pending_open_task: Option<Task<()>>,
    pub close_gen: u64,
    pub pending_close_task: Option<Task<()>>,
}

impl NavPopoverState {
    pub fn new(focus_handle: FocusHandle) -> Self {
        Self {
            open: false,
            focus_handle,
            pointer_in_activity_bar: false,
            pointer_in_sidebar: false,
            hovered_item: None,
            open_gen: 0,
            pending_open_task: None,
            close_gen: 0,
            pending_close_task: None,
        }
    }
}

#[derive(Default)]
pub struct VerticalTabHoverState {
    pub pointer_inside: bool,
    pub expanded: bool,
    pub last_collapsed_at: Option<Instant>,
    pub motion_epoch: u64,
    pub active_context_menu_token: Option<u64>,
    pub next_context_menu_token: u64,
    pub delay_gen: u64,
    pub pending_delay_task: Option<Task<()>>,
}

pub struct CommitDetailDecorationsCache {
    pub tab_id: u64,
    pub worktree: PathBuf,
    pub oids: Vec<[u8; 20]>,
    pub locale: String,
    pub plugin_revision: u64,
    pub lines: std::rc::Rc<HashMap<String, Vec<crate::plugin::TextDecoration>>>,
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

/// Runs a CPU-intensive closure on `GithunkExecutorPool::Compute` (non-WASM)
/// so heavy diff/parse/layout work never competes with UI frames or Git I/O.
pub(crate) async fn run_on_compute_pool<F, R>(bg: &BackgroundExecutor, f: F) -> R
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    #[cfg(all(not(target_family = "wasm"), not(any(test, feature = "test-support"))))]
    {
        let _ = bg;
        githunk_executor::GithunkExecutor::global()
            .spawn_oneshot(githunk_executor::GithunkExecutorPool::Compute, f)
            .await
            .expect("githunk compute pool task dropped before producing a result")
    }
    #[cfg(any(target_family = "wasm", test, feature = "test-support"))]
    {
        bg.spawn(async move { f() }).await
    }
}

/// Runs a blocking I/O closure on `GithunkExecutorPool::DiffAndMetadata` (non-WASM)
/// so filesystem operations never stall the UI thread.
pub(crate) async fn run_on_io_pool<F, R>(bg: &BackgroundExecutor, f: F) -> R
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    #[cfg(all(not(target_family = "wasm"), not(any(test, feature = "test-support"))))]
    {
        let _ = bg;
        githunk_executor::GithunkExecutor::global()
            .spawn_oneshot(githunk_executor::GithunkExecutorPool::DiffAndMetadata, f)
            .await
            .expect("githunk io pool task dropped before producing a result")
    }
    #[cfg(any(target_family = "wasm", test, feature = "test-support"))]
    {
        bg.spawn(async move { f() }).await
    }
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

#[derive(Clone, Default)]
pub struct CurrentThemePreference(pub ThemePreference);

impl Global for CurrentThemePreference {}

pub use githunk_ui::{
    BASE_REM_SIZE, CurrentCodeDiffFontSize, CurrentUiZoom, DEFAULT_APP_FONT_SIZE,
    base_code_diff_font_size_f32, current_code_diff_font_size_f32, current_ui_zoom,
};

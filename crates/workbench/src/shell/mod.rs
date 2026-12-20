pub mod code_context_menu;
pub mod command_palette;
pub mod diff_trees;
pub use diff_trees::{normalize_diff_line_range, register_extra_languages};
pub mod git_ops;
pub mod history;
pub mod pet;
pub mod render;
pub mod review;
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

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::combobox::{Combobox, ComboboxEvent, ComboboxState};
use gpui_kit::component::diff::{
    DiffDecoration, DiffEvent, DiffFile, DiffLinePosition, DiffLineRange, DiffMode, DiffSide,
    DiffState,
};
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

use githunk_git_types::{
    CommitPatchKind, FileChange, FileDiff, RepoSnapshot, VisibilityTarget, WatchEvent,
    WorktreeRemovalBlocker, commit_branch_name, commit_url_from_remote,
};

use githunk_git_types::workspace::{self as workspaces, WorkspaceColor, WorkspaceStore};
use githunk_review_model::{layout_graph_with_head_and_colors, layout_graph_with_wip_and_colors};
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
    Loaded(Arc<githunk_git_types::FileBlame>),
    Failed(String),
}

const BLAME_CACHE_CAPACITY: usize = 3;

pub type FileHistoryCacheKey = (u64, PathBuf, PathBuf, Option<(usize, usize)>);

#[derive(Clone)]
pub enum FileHistoryCacheEntry {
    Loading,
    Loaded(Arc<Vec<githunk_git_types::FileHistoryEntry>>),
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
    pub diff_inline_mode: settings::DiffInlineMode,
    pub active_hunk_index: usize,
    pub diff_blame_enabled: bool,
    pub blame_cache: LruCache<BlameCacheKey, BlameCacheEntry>,
    pub blame_expanded_line: Option<gpui_kit::component::diff::DiffLinePosition>,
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
    pub commit_files_statuses: Arc<HashMap<PathBuf, githunk_git_types::ChangeKind>>,
    pub commit_files_statuses_revision: u64,
    pub commit_files_all_expanded: bool,
    pub repo_file_tree_revision: Option<(
        u64,
        PathBuf,
        usize,
        ui::FileTreeView,
        String,
        githunk_git_types::SearchOptions,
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

impl FileTreeDiffState {
    fn new(settings: &AppSettings, cx: &mut Context<AppShell>) -> Self {
        let diff_mode = settings.diff_mode;
        let file_tree = cx.new(|cx| TreeState::new(cx));
        let _tree_subscription = cx.subscribe(&file_tree, |app, _, event, cx| {
            match event {
                TreeEvent::Expanded(id) => {
                    app.file_tree_diff.expanded_tree_items.insert(id.clone());
                    app.file_tree_diff.tree_expansion_generation += 1;
                }
                TreeEvent::Collapsed(id) => {
                    app.file_tree_diff.expanded_tree_items.remove(id);
                    app.file_tree_diff.tree_expansion_generation += 1;
                }
            }
            app.schedule_save_file_tree_expanded_items(cx);
            cx.notify();
        });
        cx.on_release(|app: &mut AppShell, cx: &mut App| {
            app.unmount_plugins(cx);
        })
        .detach();
        let app_weak = cx.weak_entity();
        let _tree_observer = cx.observe(&file_tree, move |app, tree, cx| {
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
                let app_weak = app_weak.clone();
                cx.defer(move |cx| {
                    app_weak
                        .update(cx, |app, cx| {
                            app.select_path(path, staged, cx);
                        })
                        .ok();
                });
            }
        });
        let unstaged_file_tree = cx.new(|cx| TreeState::new(cx));
        let _unstaged_tree_subscription = cx.subscribe(&unstaged_file_tree, |app, _, event, cx| {
            match event {
                TreeEvent::Expanded(id) => {
                    app.file_tree_diff.expanded_tree_items.insert(id.clone());
                }
                TreeEvent::Collapsed(id) => {
                    app.file_tree_diff.expanded_tree_items.remove(id);
                }
            }
            let prev = app.file_tree_diff.changed_files_index.all_expanded;
            app.refresh_changed_files_all_expanded(cx);
            app.schedule_save_file_tree_expanded_items(cx);
            if app.file_tree_diff.changed_files_index.all_expanded != prev {
                cx.notify();
            }
        });
        let _unstaged_tree_observer = cx.observe(&unstaged_file_tree, |app, tree, cx| {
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
                let app_weak = cx.weak_entity();
                cx.defer(move |cx| {
                    app_weak
                        .update(cx, |app, cx| app.select_path(path, staged, cx))
                        .ok();
                });
            }
        });
        let staged_file_tree = cx.new(|cx| TreeState::new(cx));
        let _staged_tree_subscription = cx.subscribe(&staged_file_tree, |app, _, event, cx| {
            match event {
                TreeEvent::Expanded(id) => {
                    app.file_tree_diff.expanded_tree_items.insert(id.clone());
                }
                TreeEvent::Collapsed(id) => {
                    app.file_tree_diff.expanded_tree_items.remove(id);
                }
            }
            let prev = app.file_tree_diff.changed_files_index.all_expanded;
            app.refresh_changed_files_all_expanded(cx);
            app.schedule_save_file_tree_expanded_items(cx);
            if app.file_tree_diff.changed_files_index.all_expanded != prev {
                cx.notify();
            }
        });
        let _staged_tree_observer = cx.observe(&staged_file_tree, |app, tree, cx| {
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
                let app_weak = cx.weak_entity();
                cx.defer(move |cx| {
                    app_weak
                        .update(cx, |app, cx| app.select_path(path, staged, cx))
                        .ok();
                });
            }
        });
        let commit_file_tree = cx.new(|cx| TreeState::new(cx));
        let _commit_tree_subscription = cx.subscribe(&commit_file_tree, |app, _, event, cx| {
            match event {
                TreeEvent::Expanded(id) => {
                    app.file_tree_diff.expanded_tree_items.insert(id.clone());
                }
                TreeEvent::Collapsed(id) => {
                    app.file_tree_diff.expanded_tree_items.remove(id);
                }
            }
            let prev = app.file_tree_diff.commit_files_all_expanded;
            app.refresh_commit_files_all_expanded(cx);
            app.schedule_save_file_tree_expanded_items(cx);
            if app.file_tree_diff.commit_files_all_expanded != prev {
                cx.notify();
            }
        });
        let _commit_tree_observer = cx.observe(&commit_file_tree, |app, tree, cx| {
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
                let app_weak = cx.weak_entity();
                cx.defer(move |cx| {
                    app_weak
                        .update(cx, |app, cx| app.select_commit_path(path, cx))
                        .ok();
                });
            }
        });
        let comparison_file_tree = cx.new(|cx| TreeState::new(cx));
        let _comparison_tree_subscription =
            cx.subscribe(&comparison_file_tree, |app, _, event, cx| {
                match event {
                    TreeEvent::Expanded(id) => {
                        app.file_tree_diff.expanded_tree_items.insert(id.clone());
                    }
                    TreeEvent::Collapsed(id) => {
                        app.file_tree_diff.expanded_tree_items.remove(id);
                    }
                }
                let prev = app.file_tree_diff.commit_files_all_expanded;
                app.refresh_commit_files_all_expanded(cx);
                app.schedule_save_file_tree_expanded_items(cx);
                if app.file_tree_diff.commit_files_all_expanded != prev {
                    cx.notify();
                }
            });
        let _comparison_tree_observer = cx.observe(&comparison_file_tree, |app, tree, cx| {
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
                let app_weak = cx.weak_entity();
                cx.defer(move |cx| {
                    app_weak
                        .update(cx, |app, cx| app.select_comparison_path(path, cx))
                        .ok();
                });
            }
        });
        let repo_file_tree = cx.new(|cx| TreeState::new(cx));
        let _repo_tree_subscription = cx.subscribe(&repo_file_tree, |app, _, event, cx| {
            match event {
                TreeEvent::Expanded(id) => {
                    app.file_tree_diff
                        .repo_file_expanded_items
                        .insert(id.clone());
                }
                TreeEvent::Collapsed(id) => {
                    app.file_tree_diff.repo_file_expanded_items.remove(id);
                    app.file_tree_diff.repo_files_all_expanded = false;
                    return;
                }
            }
            if let Some(tab) = app.active_tab() {
                app.file_tree_diff.repo_files_all_expanded =
                    githunk_file_tree::repo_items_all_expanded(
                        tab.read(cx).repo_files(),
                        &app.file_tree_diff.repo_file_expanded_items,
                    );
            }
        });
        let wt_pane_stack = cx.new(|_| ui::AccordionPaneStackState::default());
        cx.observe(&wt_pane_stack, |_, _, cx| cx.notify()).detach();
        let cd_pane_stack = cx.new(|_| ui::AccordionPaneStackState::default());
        cx.observe(&cd_pane_stack, |_, _, cx| cx.notify()).detach();
        let app_weak = cx.weak_entity();
        let diff_center_view = cx.new(|_| render::DiffCenterView::new(app_weak.clone()));
        let unstaged_section_view = cx.new(|cx| {
            render::ChangedFilesSectionView::new(
                app_weak.clone(),
                ui::ChangeSection::Unstaged,
                unstaged_file_tree.clone(),
                cx,
            )
        });
        let staged_section_view = cx.new(|cx| {
            render::ChangedFilesSectionView::new(
                app_weak.clone(),
                ui::ChangeSection::Staged,
                staged_file_tree.clone(),
                cx,
            )
        });
        let commit_detail_files_view = cx.new(|cx| {
            render::CommitDetailFilesView::new(
                app_weak,
                commit_file_tree.clone(),
                comparison_file_tree.clone(),
                cx,
            )
        });
        Self {
            file_tree,
            unstaged_file_tree,
            staged_file_tree,
            commit_file_tree,
            comparison_file_tree,
            repo_file_tree,
            diff_states: bounded_cache(DIFF_STATE_CACHE_CAPACITY),
            code_cursors: bounded_cache(64),
            diff_line_drag_active: false,
            hovered_code_line: None,
            code_text_dragging: false,
            code_text_drag_anchor: None,
            code_text_drag_focus: None,
            blame_focus_handle: cx.focus_handle(),
            conflict_focus_handle: cx.focus_handle(),
            diff_mode,
            conflict_view_mode: settings.conflict_view_mode,
            conflict_show_base: settings.conflict_show_base,
            conflict_inline_editing: false,
            conflict_model_key: None,
            conflict_model: None,
            conflict_result_textarea: None,
            conflict_editor_language: std::rc::Rc::new(std::cell::RefCell::new("plain".to_owned())),
            conflict_result_last_synced: String::new(),
            conflict_current_scroll: ui::ConflictPaneScroll::new(),
            conflict_incoming_scroll: ui::ConflictPaneScroll::new(),
            conflict_advance_after_resolve: false,
            _conflict_result_subscription: None,
            conflict_diagnostics_task: None,
            diff_split_ratio: settings
                .diff_split_ratio
                .unwrap_or(settings::DEFAULT_DIFF_SPLIT_RATIO),
            diff_markdown_preview: settings.diff_markdown_preview,
            diff_full_context: settings.diff_full_context,
            diff_inline_mode: settings.diff_inline_mode,
            active_hunk_index: 0,
            diff_blame_enabled: false,
            blame_cache: bounded_cache(BLAME_CACHE_CAPACITY),
            blame_expanded_line: None,
            blame_rev_override: None,
            blame_rev_stack: Vec::new(),
            blame_scroll: gpui_kit::UniformListScrollHandle::new(),
            file_history_open: false,
            file_history_range: None,
            file_history_cache: bounded_cache(FILE_HISTORY_CACHE_CAPACITY),
            file_history_expanded_oid: None,
            empty_diff_state: cx.new(|cx| DiffState::new(Vec::new(), cx).with_mode(diff_mode)),
            file_preview_editor: None,
            file_preview_editor_language: std::rc::Rc::new(std::cell::RefCell::new(
                "plain".to_owned(),
            )),
            file_preview_editor_key: None,
            image_view: ui::ImageViewState::default(),
            comparison_diff_states: bounded_cache(COMPARISON_DIFF_CACHE_CAPACITY),
            comparison_diffs: bounded_cache(COMPARISON_DIFF_CACHE_CAPACITY),
            comparison_file_requests: HashSet::new(),
            file_tree_view: ui::FileTreeView::default(),
            commit_file_tree_view: ui::FileTreeView::default(),
            repo_file_tree_view: ui::FileTreeView::default(),
            file_tree_revision: None,
            file_tree_last_revealed: None,
            changed_files_index: Arc::default(),
            commit_file_tree_revision: None,
            commit_file_tree_last_revealed: None,
            commit_files_statuses: Arc::default(),
            commit_files_statuses_revision: 0,
            commit_files_all_expanded: false,
            repo_file_tree_revision: None,
            repo_files_status_maps: Arc::default(),
            repo_files_status_revision: None,
            repo_files_all_expanded: false,
            tree_expansion_generation: 0,
            tree_expansion_save_gen: 0,
            expanded_tree_items: match &settings.dock.file_tree_expanded_items {
                Some(items) => items.iter().cloned().map(SharedString::from).collect(),
                None => ui::change_expansion_ids(&[]),
            },
            repo_file_expanded_items: HashSet::new(),
            commit_files_collapsed: false,
            wt_unstaged_collapsed: false,
            wt_staged_collapsed: false,
            cd_commits_collapsed: false,
            wt_pane_stack,
            cd_pane_stack,
            diff_center_view,
            unstaged_section_view,
            staged_section_view,
            commit_detail_files_view,
            _tree_subscription,
            _tree_observer,
            _unstaged_tree_subscription,
            _unstaged_tree_observer,
            _staged_tree_subscription,
            _staged_tree_observer,
            _commit_tree_subscription,
            _commit_tree_observer,
            _comparison_tree_subscription,
            _comparison_tree_observer,
            _repo_tree_subscription,
        }
    }
}

pub struct SearchInputState {
    pub commit_summary_input: Entity<InputState>,
    pub commit_summary_counter_view: Entity<ui::CommitSummaryCounterView>,
    pub commit_input: Entity<TextareaState>,
    pub commit_input_scope: Option<(u64, PathBuf)>,
    pub commit_input_last_synced_message: String,
    pub commit_search_input: Entity<InputState>,
    pub commit_search_open: bool,
    pub commit_search_input_scope: Option<(u64, PathBuf)>,
    pub commit_search_last_synced_query: String,
    pub commit_search_reveal_generation: u64,
    pub commit_search_debounce_gen: u64,
    pub sidebar_search_input: Entity<InputState>,
    pub sidebar_search_input_scope: Option<(u64, PathBuf, SidebarGroup)>,
    pub sidebar_search_last_synced_query: String,
    pub sidebar_search_debounce_gen: u64,
    pub repo_files_search_input: Entity<InputState>,
    pub repo_files_search_query: String,
    pub repo_files_search_options: githunk_git_types::SearchOptions,
    pub repo_files_search_error: Option<String>,
    pub repo_files_search_debounce_gen: u64,
    pub diff_search_left_input: Entity<InputState>,
    pub diff_search_right_input: Entity<InputState>,
    pub diff_search_debounce_gen: [u64; 2],
    pub diff_search_pending: [bool; 2],
    pub diff_search: ui::DiffSearchState,
    pub pointer_in_left_sidebar: bool,
    pub commit_author_filter_comboboxes:
        HashMap<(u64, PathBuf), Entity<ui::AuthorFilterComboboxState>>,
    pub commit_author_filter_subscriptions: HashMap<(u64, PathBuf), Subscription>,
    pub commit_author_filter_authors: HashMap<(u64, PathBuf), Arc<Vec<CommitAuthor>>>,
    pub branch_switcher_comboboxes: HashMap<(u64, PathBuf), Entity<BranchSwitcherComboboxState>>,
    pub branch_switcher_subscriptions: HashMap<(u64, PathBuf), Subscription>,
    pub branch_switcher_revisions: HashMap<(u64, PathBuf), (Option<u64>, String)>,
    pub repo_switcher_combobox: Option<Entity<RepoSwitcherComboboxState>>,
    pub repo_switcher_subscription: Option<Subscription>,
    pub repo_switcher_items: Vec<RepoSwitcherItem>,
    pub repo_switcher_fingerprint: Option<u64>,
    pub _commit_summary_subscription: Subscription,
    pub _commit_subscription: Subscription,
    pub _commit_search_subscription: Subscription,
    pub _sidebar_search_subscription: Subscription,
    pub _repo_files_search_subscription: Subscription,
    pub _diff_search_left_subscription: Subscription,
    pub _diff_search_right_subscription: Subscription,
}

impl SearchInputState {
    fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        let commit_summary_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("commit.summary_placeholder").to_string())
        });
        let commit_summary_counter_view =
            cx.new(|cx| ui::CommitSummaryCounterView::new(commit_summary_input.clone(), cx));
        let commit_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t!("commit.description_placeholder").to_string())
                .soft_wrap(true)
        });
        let sync_from_inputs = |app: &mut AppShell, cx: &mut Context<AppShell>| {
            let summary = app
                .search_inputs
                .commit_summary_input
                .read(cx)
                .value()
                .to_string();
            let description = app.search_inputs.commit_input.read(cx).value().to_string();
            let message = ui::join_commit_message(&summary, &description);
            if let Some(tab) = app.active_tab() {
                let (id, active_worktree) = {
                    let tab = tab.read(cx);
                    (tab.id, tab.active_worktree.clone())
                };
                if app.search_inputs.commit_input_scope == Some((id, active_worktree.clone())) {
                    let user_typed = message != app.search_inputs.commit_input_last_synced_message;
                    let target_tab = app.repository_tabs().find(|tab| tab.read(cx).id == id);
                    if let Some(tab) = target_tab {
                        app.search_inputs.commit_input_last_synced_message = message.clone();
                        tab.update(cx, |tab, cx| {
                            if tab.active_worktree == active_worktree {
                                let prev_can_commit = tab.is_committable();
                                tab.set_commit_message(message);
                                if tab.is_committable() != prev_can_commit {
                                    cx.notify();
                                }
                            }
                        });
                    }
                    if user_typed {
                        app.notify_pet_typing_pulse(cx);
                    }
                }
            }
        };
        let _commit_summary_subscription = cx.subscribe_in(
            &commit_summary_input,
            window,
            move |app, _, event, window, cx| match event {
                InputEvent::PressEnter {
                    secondary: false, ..
                } => {
                    let body_focus = app.search_inputs.commit_input.read(cx).focus_handle(cx);
                    body_focus.focus(window, cx);
                }
                InputEvent::Change => {
                    let summary = app
                        .search_inputs
                        .commit_summary_input
                        .read(cx)
                        .value()
                        .to_string();
                    let description = app.search_inputs.commit_input.read(cx).value().to_string();
                    if let Some((first_line, merged_description)) =
                        ui::split_pasted_summary(&summary, &description)
                    {
                        app.search_inputs
                            .commit_summary_input
                            .update(cx, |input, cx| {
                                input.set_value(first_line, window, cx);
                            });
                        app.search_inputs.commit_input.update(cx, |input, cx| {
                            input.set_value(merged_description, window, cx);
                        });
                        let body_focus = app.search_inputs.commit_input.read(cx).focus_handle(cx);
                        body_focus.focus(window, cx);
                    }
                    sync_from_inputs(app, cx);
                }
                _ => {}
            },
        );
        let _commit_subscription = cx.subscribe(&commit_input, move |app, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                sync_from_inputs(app, cx);
            }
        });
        let commit_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("graph.search_commits").to_string())
        });
        let _commit_search_subscription =
            cx.subscribe(&commit_search_input, |app, input, event, cx| {
                if let InputEvent::Change = event {
                    let query = input.read(cx).value().to_string();
                    app.set_commit_search_query(query, cx);
                }
            });
        let sidebar_search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("sidebar.search_placeholder_branches").to_string())
        });
        let _sidebar_search_subscription =
            cx.subscribe(&sidebar_search_input, |app, input, event, cx| {
                if let InputEvent::Change = event {
                    let query = input.read(cx).value().to_string();
                    app.set_sidebar_search_query(query, cx);
                }
            });
        let repo_files_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("sidebar.repo_files_search").to_string())
        });
        let _repo_files_search_subscription =
            cx.subscribe(&repo_files_search_input, |app, input, event, cx| {
                if let InputEvent::Change = event {
                    let query = input.read(cx).value().to_string();
                    app.set_repo_files_search_query(query, cx);
                }
            });
        let diff_search_left_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("diff.search_placeholder").to_string())
        });
        let _diff_search_left_subscription =
            cx.subscribe(&diff_search_left_input, |app, input, event, cx| {
                if let InputEvent::Change = event {
                    let query = input.read(cx).value().to_string();
                    app.set_diff_search_query(
                        gpui_kit::component::diff::DiffSide::Original,
                        query,
                        cx,
                    );
                }
            });
        let diff_search_right_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("diff.search_placeholder").to_string())
        });
        let _diff_search_right_subscription =
            cx.subscribe(&diff_search_right_input, |app, input, event, cx| {
                if let InputEvent::Change = event {
                    let query = input.read(cx).value().to_string();
                    app.set_diff_search_query(
                        gpui_kit::component::diff::DiffSide::Modified,
                        query,
                        cx,
                    );
                }
            });
        Self {
            commit_summary_input,
            commit_summary_counter_view,
            commit_input,
            commit_input_scope: None,
            commit_input_last_synced_message: String::new(),
            commit_search_input,
            commit_search_open: false,
            commit_search_input_scope: None,
            commit_search_last_synced_query: String::new(),
            commit_search_reveal_generation: 0,
            commit_search_debounce_gen: 0,
            sidebar_search_input,
            sidebar_search_input_scope: None,
            sidebar_search_last_synced_query: String::new(),
            sidebar_search_debounce_gen: 0,
            repo_files_search_input,
            repo_files_search_query: String::new(),
            repo_files_search_options: githunk_git_types::SearchOptions::default(),
            repo_files_search_error: None,
            repo_files_search_debounce_gen: 0,
            diff_search_left_input,
            diff_search_right_input,
            diff_search_debounce_gen: [0, 0],
            diff_search_pending: [false, false],
            diff_search: ui::DiffSearchState::default(),
            pointer_in_left_sidebar: false,
            commit_author_filter_comboboxes: HashMap::new(),
            commit_author_filter_subscriptions: HashMap::new(),
            commit_author_filter_authors: HashMap::new(),
            branch_switcher_comboboxes: HashMap::new(),
            branch_switcher_subscriptions: HashMap::new(),
            branch_switcher_revisions: HashMap::new(),
            repo_switcher_combobox: None,
            repo_switcher_subscription: None,
            repo_switcher_items: Vec::new(),
            repo_switcher_fingerprint: None,
            _commit_summary_subscription,
            _commit_subscription,
            _commit_search_subscription,
            _sidebar_search_subscription,
            _repo_files_search_subscription,
            _diff_search_left_subscription,
            _diff_search_right_subscription,
        }
    }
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
    pub pending_worktree_refresh_scope: Option<githunk_git_types::WatchScope>,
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
    pub last_terminal_pet_alert: Option<Instant>,
    pub last_handled_repo_error: Option<(u64, String)>,
    pub reflog_entries: Vec<githunk_git_types::ReflogEntry>,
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
            last_terminal_pet_alert: None,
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
    pub pet_nickname_input: Option<Entity<InputState>>,
    pub _pet_nickname_subscription: Option<Subscription>,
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
            pet_nickname_input: None,
            _pet_nickname_subscription: None,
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
    Pull { mode: githunk_git_types::PullMode },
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
    pub pet_controller: Entity<githunk_pet::PetController>,
    #[allow(clippy::type_complexity)]
    pub pet_embedded_bounds: std::rc::Rc<std::cell::Cell<Option<(f32, f32, f32, f32)>>>,
    pub pet_status_bar_view: Entity<githunk_pet::PetStatusBarView>,
    pub pet_roam_overlay_view: Entity<githunk_pet::PetRoamOverlayView>,
    pub pet_preview_stage_view: Option<Entity<githunk_pet::PetPreviewStageView>>,
    pub _pet_controller_subscription: Subscription,
    pub pet_growth: githunk_pet::PetGrowthSnapshot,
    pub pet_activity_summary: githunk_pet::PetActivitySummary,
    pub pet_activity_cache: pet::PetActivityHeaderCache,
    pub pet_activity_scan_gen: u64,
    pub pet_activity_scan_task: Option<Task<()>>,
    pub last_pet_runtime_sync: Option<pet::PetRuntimeSyncKey>,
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
    pub review_panel_collapsed: bool,
    pub activity_view: Option<Entity<githunk_activity::ActivityView>>,
    pub activity_host_state: Entity<tabs::ActivityHostState>,
    pub activity_view_last_active_at: Option<Instant>,
    pub activity_cache_dir: PathBuf,
    pub reviews_dir: PathBuf,
    pub remote_connection_badge: Option<githunk_ui::ui::status_bar::RemoteConnectionBadge>,
    pub review: review::ReviewWorkspace,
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
    LruCache::new(NonZeroUsize::new(capacity).expect("nonzero cache capacity"))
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

fn apply_app_theme_defaults(
    theme: &mut gpui_kit::component::Theme,
    zoom: f32,
    code_font_size: f32,
) {
    #[cfg(target_os = "macos")]
    {
        theme.font_family = "Helvetica".into();
        theme.mono_font_family = "Menlo".into();
    }
    #[cfg(target_family = "wasm")]
    {
        theme.font_family = "Noto Sans".into();
        theme.mono_font_family = "Fira Mono".into();
    }
    theme.font_size = DEFAULT_APP_FONT_SIZE * zoom;
    // Scale diff/blame code font size with UI zoom: gpui-component Diff computes
    // `window.rem_size() * (mono_font_size / 16.0)` where `window.rem_size() = 16.0 * zoom`.
    theme.mono_font_size = px(code_font_size);
    theme.focus_ring = false;
    theme.cursor_blink = gpui_kit::base::input::CursorBlink::blinking(Duration::from_millis(500))
        .with_idle_timeout(Duration::from_secs(10));
    theme.scrollbar_mode = gpui_kit::component::scroll::ScrollbarMode::Hover;
    theme.colors.scrollbar = theme.transparent;
    theme.tokens.scrollbar = theme.transparent.into();
}

pub fn apply_ui_zoom_to_window(scale: f32, window: &mut Window, cx: &mut App) {
    let scale = settings::sanitize_ui_zoom(scale);
    let code_font_size = base_code_diff_font_size_f32(cx);
    cx.set_global(CurrentUiZoom(scale));
    gpui_kit::component::Theme::update(cx, |theme| {
        theme.font_size = DEFAULT_APP_FONT_SIZE * scale;
        theme.mono_font_size = px(code_font_size);
    });
    let target_rem = BASE_REM_SIZE * scale;
    window.set_rem_size(target_rem);
    let current_id = window.window_handle().window_id();
    for handle in cx.windows() {
        if handle.window_id() != current_id {
            let _ = handle.update(cx, |_, other_window, _| {
                other_window.set_rem_size(target_rem);
                other_window.refresh();
            });
        }
    }
    window.refresh();
}

pub fn apply_code_diff_font_size_to_window(size: f32, window: &mut Window, cx: &mut App) {
    let size = settings::sanitize_code_diff_font_size(size);
    cx.set_global(CurrentCodeDiffFontSize(size));
    gpui_kit::component::Theme::update(cx, |theme| {
        theme.mono_font_size = px(size);
    });
    let current_id = window.window_handle().window_id();
    for handle in cx.windows() {
        if handle.window_id() != current_id {
            let _ = handle.update(cx, |_, other_window, _| {
                other_window.refresh();
            });
        }
    }
    window.refresh();
}

/// Applies `locale` directly to GitHunk's i18n globals.
/// Embedded hosts call this inside a render/layout scope to isolate GitHunk's locale.
pub fn apply_locale_direct(locale: &str) {
    i18n::apply_locale(locale);
}

pub fn apply_theme(preference: ThemePreference, window: Option<&mut Window>, cx: &mut App) {
    apply_theme_inner(preference, window, true, cx);
}

/// Applies `preference` directly to the active GPUI global `Theme` without
/// changing OS window appearance. Embedded hosts call this inside a
/// theme-capture scope to compute GitHunk's isolated theme snapshot.
pub fn apply_theme_direct(preference: ThemePreference, window: Option<&mut Window>, cx: &mut App) {
    apply_theme_inner(preference, window, false, cx);
}

fn apply_theme_inner(
    preference: ThemePreference,
    window: Option<&mut Window>,
    sync_window_appearance: bool,
    cx: &mut App,
) {
    cx.set_global(CurrentThemePreference(preference));
    let zoom = current_ui_zoom(cx);
    let code_font_size = base_code_diff_font_size_f32(cx);
    if let Some(spec) = githunk_ui::themes::builtin_theme_spec(preference) {
        let appearance = if spec.is_dark {
            WindowAppearance::Dark
        } else {
            WindowAppearance::Light
        };
        if sync_window_appearance {
            cx.set_window_appearance(Some(appearance));
        }
        let config = spec.to_theme_config();
        gpui_kit::component::Theme::update(cx, |theme| {
            theme.apply_config(&config);
            apply_app_theme_defaults(theme, zoom, code_font_size);
        });
        let _ = window;
        return;
    }

    // Reset back to gpui-kit's built-in default light/dark themes and apply
    // mode + app defaults in a single Theme::update pass.
    let default_light = gpui_kit::component::ThemeRegistry::global(cx)
        .default_light_theme()
        .clone();
    let default_dark = gpui_kit::component::ThemeRegistry::global(cx)
        .default_dark_theme()
        .clone();
    if sync_window_appearance {
        cx.set_window_appearance(match preference {
            ThemePreference::System => None,
            ThemePreference::Light => Some(WindowAppearance::Light),
            ThemePreference::Dark => Some(WindowAppearance::Dark),
            _ => unreachable!(),
        });
    }
    let target_dark = match preference {
        ThemePreference::Light => false,
        ThemePreference::Dark => true,
        ThemePreference::System => matches!(
            window
                .as_ref()
                .map(|w| w.appearance())
                .unwrap_or_else(|| cx.window_appearance()),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
        _ => unreachable!(),
    };
    gpui_kit::component::Theme::update(cx, |theme| {
        theme.light_theme = default_light.clone();
        theme.dark_theme = default_dark.clone();
        let active = if target_dark {
            &default_dark
        } else {
            &default_light
        };
        theme.apply_config(active);
        apply_app_theme_defaults(theme, zoom, code_font_size);
    });
}

#[cfg(any(test, feature = "test-support"))]
pub fn layout_history_graph(
    history: &githunk_git_types::CommitHistory,
    complete: bool,
    reserve_wip_lane: bool,
) -> githunk_review_model::GraphLayout {
    layout_history_graph_with_colors(history, complete, reserve_wip_lane, None, None)
}

pub fn layout_history_graph_with_colors(
    history: &githunk_git_types::CommitHistory,
    complete: bool,
    reserve_wip_lane: bool,
    merge_head: Option<[u8; 20]>,
    pinned_colors: Option<&std::collections::HashMap<[u8; 20], usize>>,
) -> githunk_review_model::GraphLayout {
    let mut wip_parents: Vec<[u8; 20]> = Vec::with_capacity(2);
    if reserve_wip_lane
        && !history.commits.is_empty()
        && let Some(head) = history.head
        && (!complete || history.commits.iter().any(|commit| commit.oid == head))
    {
        wip_parents.push(head);
        if let Some(merge_oid) = merge_head
            && merge_oid != head
            && (!complete || history.commits.iter().any(|commit| commit.oid == merge_oid))
        {
            wip_parents.push(merge_oid);
        }
    }
    let commits = history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    });
    if wip_parents.is_empty() {
        layout_graph_with_head_and_colors(commits, history.head, !complete, false, pinned_colors)
    } else {
        layout_graph_with_wip_and_colors(
            commits,
            !complete,
            Some(wip_parents.as_slice()),
            pinned_colors,
        )
    }
}

impl AppShell {
    pub fn new_with_services(
        startup: StartupConfig,
        paths: AppBootstrapPaths,
        services: githunk_backend::AppServices,
        host: Arc<dyn githunk_platform::AppHost>,
        platform_callbacks: githunk_ui::ShellPlatformCallbacks,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Contextual widget-navigation bindings that remain fixed regardless of user keymap.
        cx.bind_keys([
            KeyBinding::new("enter", NextCommitSearchMatch, Some("CommitSearch")),
            KeyBinding::new(
                "shift-enter",
                PreviousCommitSearchMatch,
                Some("CommitSearch"),
            ),
            KeyBinding::new("escape", ClearCommitSearch, Some("CommitSearch")),
            KeyBinding::new("enter", NextDiffSearchMatch, Some("DiffSearch")),
            KeyBinding::new("shift-enter", PreviousDiffSearchMatch, Some("DiffSearch")),
            KeyBinding::new("escape", CloseDiffSearch, Some("DiffSearch")),
            KeyBinding::new("escape", ClearSidebarSearch, Some("SidebarSearch")),
            KeyBinding::new("up", CodeCursorUp, Some("Diff")),
            KeyBinding::new("down", CodeCursorDown, Some("Diff")),
            KeyBinding::new("up", CodeCursorUp, Some("CodeCursorView")),
            KeyBinding::new("down", CodeCursorDown, Some("CodeCursorView")),
            KeyBinding::new(
                "ctrl-space",
                ShowCompletions,
                Some("Input && mode == editor"),
            ),
            KeyBinding::new("alt-space", ShowHover, Some("Input && mode == editor")),
        ]);

        let StartupConfig {
            settings,
            workspaces,
            keymap,
        } = startup;
        let AppBootstrapPaths {
            activity_cache_dir,
            reviews_dir,
            settings_path,
            keymap_path,
            workspaces_path,
        } = paths;
        githunk_ui::keymap::apply_keybindings(&keymap, cx);
        let on_theme_change = platform_callbacks.on_theme_change.clone();
        let initial_code_font_size =
            settings::sanitize_code_diff_font_size(settings.code_diff_font_size);
        cx.set_global(CurrentCodeDiffFontSize(initial_code_font_size));
        let initial_zoom = settings::sanitize_ui_zoom(settings.ui_zoom);
        if let Some(on_ui_zoom_change) = platform_callbacks.on_ui_zoom_change.as_ref() {
            cx.set_global(CurrentUiZoom(initial_zoom));
            if (initial_zoom - settings::UI_ZOOM_DEFAULT).abs() >= 0.001 {
                on_ui_zoom_change(initial_zoom, cx);
            }
        } else {
            apply_ui_zoom_to_window(initial_zoom, window, cx);
        }
        let settings_form =
            SettingsFormState::new_with(settings, keymap, settings_path, keymap_path);
        let file_tree_diff = FileTreeDiffState::new(&settings_form.settings, cx);
        let search_inputs = SearchInputState::new(window, cx);
        let graph_ui = CommitGraphUiState::new(cx, &settings_form.settings);
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        let appearance_app_weak = cx.weak_entity();
        let _appearance_subscription = window.observe_window_appearance(move |window, cx| {
            let follows_system = appearance_app_weak.upgrade().is_some_and(|entity| {
                entity.read(cx).settings_form.settings.theme == ThemePreference::System
            });
            if follows_system {
                if let Some(callback) = on_theme_change.as_ref() {
                    callback(ThemePreference::System, cx);
                } else {
                    let zoom = current_ui_zoom(cx);
                    let code_font_size = base_code_diff_font_size_f32(cx);
                    gpui_kit::component::Theme::sync_system_appearance(Some(window), cx);
                    gpui_kit::component::Theme::update(cx, |theme| {
                        apply_app_theme_defaults(theme, zoom, code_font_size);
                    });
                }
            }
        });
        let _activation_subscription = cx.observe_window_activation(window, |app, window, cx| {
            let focused = window.is_window_active();
            app.emit_plugin_event(
                crate::plugin::WorkbenchEvent::AppFocusChanged { focused },
                cx,
            );
        });
        let sidebar_view = cx.new(ui::sidebar::SidebarView::new);
        let rem_size = window.rem_size();
        let dock_settings = settings_form.settings.dock.clone();
        let sidebar_expanded_width = dock_settings
            .left_width
            .map(px)
            .unwrap_or_else(|| rems(SIDEBAR_DEFAULT_WIDTH).to_pixels(rem_size));
        let initial_right_width = dock_settings
            .right_width
            .map(px)
            .unwrap_or_else(|| rems(ui::INSPECTOR_DEFAULT_WIDTH).to_pixels(rem_size));
        let initial_bottom_height = dock_settings
            .bottom_height
            .map(px)
            .unwrap_or_else(|| rems(ui::LOG_PANEL_DEFAULT_HEIGHT).to_pixels(rem_size));
        let app_weak = cx.weak_entity();
        let host_adapter = Self::workspace_host_adapter(app_weak.clone());
        let sidebar_host = host_adapter.sidebar_host();
        let workspace_dock = ui::WorkspaceDock::new(
            sidebar_view.clone(),
            ui::WorkspaceDockInitialLayout {
                left_width: sidebar_expanded_width,
                right_width: initial_right_width,
                right_collapsed: dock_settings.right_collapsed,
                bottom_height: initial_bottom_height,
                bottom_open: false,
                bottom_minimized: false,
            },
            ui::WorkspaceDockCallbacks {
                render_center: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |window, cx| {
                        app.update(cx, |app, cx| app.render_workspace_center(window, cx))
                            .unwrap_or_else(|_| div().into_any_element())
                    }
                }),
                render_inspector: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |window, cx| {
                        app.update(cx, |app, cx| app.render_workspace_inspector(window, cx))
                            .unwrap_or_else(|_| div().into_any_element())
                    }
                }),
                render_log_panel: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |window, cx| {
                        app.update(cx, |app, cx| app.render_workspace_log_panel(window, cx))
                            .unwrap_or_else(|_| div().into_any_element())
                    }
                }),
                on_bottom_toggled: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |is_expanded, cx| {
                        let app = app.clone();
                        cx.defer(move |cx| {
                            app.update(cx, |app, cx| {
                                if !app.bottom_panel.log_panel_open {
                                    return;
                                }
                                let minimized = !is_expanded;
                                if app.bottom_panel.log_panel_minimized != minimized {
                                    app.bottom_panel.log_panel_minimized = minimized;
                                    cx.notify();
                                }
                            })
                            .ok();
                        });
                    }
                }),
                on_layout_changed: std::rc::Rc::new(move |snapshot, cx| {
                    let app = app_weak.clone();
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| {
                            app.apply_dock_layout_snapshot(snapshot, cx);
                        })
                        .ok();
                    });
                }),
            },
            window,
            cx,
        );
        let log_app_weak = cx.weak_entity();
        let log_body_view = cx.new(|_| render::LogPanelBodyView::new(log_app_weak.clone()));
        let titlebar_view = cx.new(|_| render::TitlebarView::new(log_app_weak));
        let bottom_panel = BottomPanelState {
            log_panel_open: false,
            log_panel_minimized: false,
            bottom_panel_tab: dock_settings.bottom_tab,
            log_body_view: Some(log_body_view),
            ..BottomPanelState::default()
        };
        let pet_growth = githunk_pet::compute_pet_growth(
            &githunk_pet::PetActivitySummary::default(),
            &settings_form.settings.pet,
            chrono::Local::now().date_naive(),
        );
        let pet_controller = cx.new(|_| {
            githunk_pet::PetController::new(settings_form.settings.pet.clone(), pet_growth.clone())
        });
        let pet_embedded_bounds = pet_controller.read(cx).embedded_bounds_handle();
        let pet_status_bar_view =
            cx.new(|cx| githunk_pet::PetStatusBarView::new(pet_controller.clone(), cx));
        let pet_roam_overlay_view =
            cx.new(|cx| githunk_pet::PetRoamOverlayView::new(pet_controller.clone(), cx));

        let _pet_controller_subscription = cx.subscribe_in(
            &pet_controller,
            window,
            |app, _, event: &githunk_pet::PetControllerEvent, window, cx| match event {
                githunk_pet::PetControllerEvent::SettingsChanged(next) => {
                    if app.settings_form.settings.pet != *next {
                        let growth_inputs_changed = app.settings_form.settings.pet.bond
                            != next.bond
                            || app.settings_form.settings.pet.unlocked_accessories
                                != next.unlocked_accessories
                            || app.settings_form.settings.pet.unlocked_species
                                != next.unlocked_species;
                        app.settings_form.settings.pet = next.clone();
                        app.save_settings();
                        if growth_inputs_changed {
                            app.recompute_pet_growth(cx);
                        }
                    }
                }
                githunk_pet::PetControllerEvent::OpenGrowthCard => {
                    app.open_activity(None, window, cx);
                }
                githunk_pet::PetControllerEvent::OpenSettings => {
                    app.open_settings_section(SettingsSection::Pet, cx);
                }
                githunk_pet::PetControllerEvent::OpenTerminal => {
                    app.set_log_panel_open(true, window, cx);
                    app.set_bottom_panel_tab(BottomPanelTab::Terminal, window, cx);
                }
                githunk_pet::PetControllerEvent::FloatingPointerOverChanged(_) => {}
            },
        );
        let activity_host_state = cx.new(|_| tabs::ActivityHostState {
            services: services.clone(),
            review_store: None,
            host: Arc::clone(&host),
            open_repo_tabs: Vec::new(),
            workspaces: workspaces.clone(),
        });
        let mut app = Self {
            tab_state: TabState::new_with(workspaces, workspaces_path),
            pet_controller,
            pet_embedded_bounds,
            pet_status_bar_view,
            pet_roam_overlay_view,
            pet_preview_stage_view: None,
            _pet_controller_subscription,
            pet_growth,
            pet_activity_summary: githunk_pet::PetActivitySummary::default(),
            pet_activity_cache: pet::PetActivityHeaderCache::default(),
            pet_activity_scan_gen: 0,
            pet_activity_scan_task: None,
            last_pet_runtime_sync: None,
            graph_ui,
            file_tree_diff,
            search_inputs,
            watcher: WatcherState::default(),
            bottom_panel,
            settings_form,
            services,
            host,
            platform_callbacks,
            plugins: crate::plugin::PluginRegistry::new(),
            titlebar_view,
            sidebar_view,
            host_adapter,
            sidebar_host,
            workspace_dock,
            sidebar_expanded_width,
            active_sidebar_panel: settings::SidebarPanel::Local,
            active_plugin_sidebar_view: None,
            activity_bar_drag_indicator: None,
            sidebar_panel_overrides: HashMap::new(),
            focus_handle,
            _appearance_subscription,
            _activation_subscription,
            inspector_collapsed: dock_settings.right_collapsed,
            commit_box_collapsed: false,
            review_panel_collapsed: false,
            activity_view: None,
            activity_host_state,
            activity_view_last_active_at: None,
            activity_cache_dir,
            review: review::ReviewWorkspace::new(),
            reviews_dir,
            remote_connection_badge: None,
            command_palette_open: false,
            command_palette_dialog_id: None,
            command_palette_view: None,
            command_palette_is_commands: false,
            pending_push_rejected: None,
            pending_remote_branch_prompt: None,
            pending_missing_git_lfs: None,
            pending_force_remove_worktree: None,
            git_lfs_checked_repos: std::collections::HashSet::new(),
            git_slots: GitTaskSlots::default(),
            sync_registry: sync_registry::RepoSyncRegistry::default(),
        };
        app.restart_auto_refresh_timer(cx);
        app.start_idle_repo_park_timer(cx);
        app.start_remote_state_watcher(cx);
        app
    }

    fn start_remote_state_watcher(&self, cx: &mut Context<Self>) {
        let router = Rc::clone(&self.services.router);
        cx.spawn(async move |this, cx| {
            while router.wait_for_state_change().await {
                if this
                    .update(cx, |app, cx| {
                        app.sync_remote_connection_badge(cx);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn bundle_for_origin(
        &self,
        origin: &githunk_git_types::RepoOrigin,
    ) -> Option<Rc<githunk_backend::RepoServiceBundle>> {
        self.services.router.resolve(origin)
    }

    pub fn bundle_for_tab(
        &self,
        tab: &Entity<RepoTab>,
        cx: &App,
    ) -> Option<Rc<githunk_backend::RepoServiceBundle>> {
        self.bundle_for_origin(&tab.read(cx).origin)
    }

    pub(super) fn apply_shell_theme(
        &self,
        preference: ThemePreference,
        window: Option<&mut Window>,
        cx: &mut App,
    ) {
        if let Some(callback) = self.platform_callbacks.on_theme_change.as_ref() {
            callback(preference, cx);
        } else {
            apply_theme(preference, window, cx);
        }
    }

    /// Registers a [`crate::plugin::WorkbenchPlugin`]. If the plugin also
    /// provides an [`githunk_backend::OriginBackendProvider`], it is
    /// automatically registered into the shell's [`githunk_backend::BackendRouter`].
    pub fn with_plugin(mut self, plugin: Rc<dyn crate::plugin::WorkbenchPlugin>) -> Self {
        if let Some(provider) = plugin.origin_backend() {
            self.services.router.register_provider(provider);
        }
        self.plugins.register(plugin);
        self
    }

    /// Mounts all registered plugins in dependency topological order, syncs
    /// persisted plugin settings, registers any origin backends contributed
    /// during `on_mount`, syncs the global file icon registry, and installs
    /// plugin default keybindings into GPUI.
    pub fn mount_plugins(&mut self, cx: &mut App) {
        if self
            .plugins
            .status(githunk_file_tree::BuiltinIconPackPlugin::ID)
            .is_none()
        {
            self.plugins
                .register(Rc::new(githunk_file_tree::BuiltinIconPackPlugin));
        }
        self.plugins
            .settings_store()
            .replace_all(self.settings_form.settings.plugins.clone());
        self.sync_review_settings_from_plugin_store();
        match self.plugins.mount_all(cx) {
            Ok(extra_backends) => {
                for provider in extra_backends {
                    self.services.router.register_provider(provider);
                }
            }
            Err(err) => {
                log::warn!("plugin host mount failed: {err}");
            }
        }
        if let Some(theme_id) = self.settings_form.settings.file_icon_theme.as_deref() {
            self.plugins.file_icons_mut().set_active_provider(theme_id);
        }
        githunk_file_tree::set_global_file_icon_registry(
            Rc::new(self.plugins.file_icons().clone()),
            cx,
        );
        let plugin_keybindings: Vec<(String, crate::plugin::KeybindingSpec)> = self
            .plugins
            .command_bus()
            .keybindings()
            .into_iter()
            .map(|(id, spec)| (id.to_owned(), spec.clone()))
            .collect();
        if !plugin_keybindings.is_empty() {
            githunk_ui::keymap::apply_plugin_keybindings(
                &plugin_keybindings,
                &self.settings_form.keymap,
                cx,
            );
        }
    }

    fn sync_review_settings_from_plugin_store(&mut self) {
        let store = self.plugins.settings_store();
        if let Some(visible) = store
            .get("review", "show_gutter_annotations")
            .and_then(|v| v.as_bool())
        {
            self.review.annotations_visible = visible;
        }
        if let Some(advance) = store
            .get("review", "auto_update_bookmark")
            .and_then(|v| v.as_bool())
        {
            self.review.bookmark_advance = advance;
        }
    }

    pub fn set_plugin_setting(
        &mut self,
        plugin_id: &str,
        key: &str,
        value: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        self.plugins
            .settings_store()
            .set(plugin_id, key, value.clone());
        self.settings_form.settings.plugins = self.plugins.settings_store().snapshot();
        match (plugin_id, key) {
            ("review", "show_gutter_annotations") => {
                if let Some(visible) = value.as_bool() {
                    self.review.annotations_visible = visible;
                }
            }
            ("review", "auto_update_bookmark") => {
                if let Some(advance) = value.as_bool() {
                    self.review.bookmark_advance = advance;
                }
            }
            _ => {}
        }
        self.save_settings();
        cx.notify();
    }

    /// Unmounts all mounted plugins in reverse registration order.
    pub fn unmount_plugins(&mut self, cx: &mut App) {
        self.plugins.unmount_all(cx);
    }

    /// Notifies the plugin host that a lazy view (such as `"terminal"`) opened.
    pub fn notify_plugin_view_opened(&mut self, view_id: &str) {
        self.plugins.notify_view_opened(view_id);
    }

    pub fn active_repo_info(&self, cx: &App) -> Option<crate::plugin::ActiveRepoInfo> {
        let tab = self.active_tab()?;
        let tab_ref = tab.read(cx);
        let (remotes, head_branch) = tab_ref.snapshot.as_ref().map_or_else(
            || (Vec::new(), None),
            |snapshot| {
                let remotes = snapshot
                    .remotes
                    .iter()
                    .map(|r| (r.name.clone(), r.fetch_url.clone()))
                    .collect();
                let head_branch = (!snapshot.branch.is_empty()).then(|| snapshot.branch.clone());
                (remotes, head_branch)
            },
        );
        Some(crate::plugin::ActiveRepoInfo {
            origin: tab_ref.origin.clone(),
            worktree_path: tab_ref.active_worktree.clone(),
            remotes,
            head_branch,
        })
    }

    pub fn plugin_read_context(&self, cx: &App) -> crate::plugin::PluginReadContext<'_> {
        crate::plugin::PluginReadContext {
            active_repo: self.active_repo_info(cx),
            host: &self.host,
            router: &self.services.router,
            services: self.plugins.services(),
            settings: self.plugins.settings_store(),
        }
    }

    pub fn build_plugin_context(&self, cx: &mut Context<Self>) -> crate::plugin::PluginContext {
        let app_open = cx.weak_entity();
        let app_refresh = cx.weak_entity();
        let app_notify = cx.weak_entity();
        let app_open_sidebar = cx.weak_entity();
        let app_open_clone = cx.weak_entity();
        let nav = Rc::new(AppShellNavigator::new(cx.weak_entity()));
        crate::plugin::PluginContext {
            active_repo: self.active_repo_info(cx),
            host: Arc::clone(&self.host),
            router: Rc::clone(&self.services.router),
            services: Rc::clone(self.plugins.services()),
            settings: Rc::clone(self.plugins.settings_store()),
            reviews_dir: self.reviews_dir.clone(),
            open_repository: Rc::new(move |origin, path, cx| {
                app_open
                    .update(cx, |app, cx| {
                        app.open_repository_for_origin(origin, path, true, cx);
                        app.sync_remote_connection_badge(cx);
                    })
                    .ok();
            }),
            refresh_active_tab: Rc::new(move |cx| {
                app_refresh
                    .update(cx, |app, cx| {
                        if let Some(tab) = app.active_tab() {
                            app.refresh_tab_with_fetch(tab, cx);
                        }
                    })
                    .ok();
            }),
            notify: Rc::new(move |cx| {
                app_notify
                    .update(cx, |app, cx| {
                        let plugin_snapshot = app.plugins.settings_store().snapshot();
                        if app.settings_form.settings.plugins != plugin_snapshot {
                            app.settings_form.settings.plugins = plugin_snapshot;
                            app.save_settings();
                        }
                        app.sync_remote_connection_badge(cx);
                        cx.notify();
                    })
                    .ok();
            }),
            open_sidebar_view: Rc::new(move |view_id, window, cx| {
                let view_id = view_id.to_owned();
                app_open_sidebar
                    .update(cx, |app, cx| {
                        app.open_plugin_sidebar_view(&view_id, window, cx);
                    })
                    .ok();
            }),
            open_clone_dialog: Rc::new(move |initial_url, window, cx| {
                app_open_clone
                    .update(cx, |app, cx| {
                        app.open_clone_dialog_with_url(initial_url, window, cx);
                    })
                    .ok();
            }),
            nav,
        }
    }

    /// Dispatches a CLI subcommand invocation to the owning plugin registered in
    /// the shell's [`crate::plugin::PluginRegistry`].
    ///
    /// Takes `&Entity<Self>` rather than `&mut self` so the `AppShell` entity
    /// lease is released before plugin execution, allowing [`ShellNavigator`]
    /// methods to safely read or update `AppShell` without re-entrant borrows.
    pub fn dispatch_cli_invocation(
        app: &Entity<Self>,
        invocation: &crate::plugin::CliInvocation,
        window: &mut Window,
        cx: &mut App,
    ) -> crate::plugin::CliOutcome {
        let (normalized, candidates, ctx) = app.update(cx, |app, cx| {
            let ctx = app.build_plugin_context(cx);
            let (normalized, candidates) = app.plugins.prepare_cli_dispatch(invocation);
            (normalized, candidates, ctx)
        });
        for plugin in candidates {
            if let Some(outcome) = plugin.execute_cli_command(&normalized, ctx.clone(), window, cx)
            {
                return outcome;
            }
        }
        crate::plugin::CliOutcome::error(format!("unknown command: {}", invocation.command))
    }

    pub fn execute_plugin_command(
        &mut self,
        command_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ctx = self.build_plugin_context(cx);
        if self.plugins.dispatch_command(command_id, ctx, window, cx) {
            return;
        }
        // Fallback dispatch for built-in workbench plugin commands whose
        // execution mutates AppShell state directly.
        match command_id {
            "log_panel.open_app_log" => {
                self.set_log_panel_open(true, window, cx);
                self.set_bottom_panel_tab(BottomPanelTab::AppLog, window, cx);
            }
            "log_panel.open_repo_log" => {
                self.set_log_panel_open(true, window, cx);
                self.set_bottom_panel_tab(BottomPanelTab::RepoLog, window, cx);
            }
            "log_panel.open_reflog" => {
                self.set_log_panel_open(true, window, cx);
                self.set_bottom_panel_tab(BottomPanelTab::Reflog, window, cx);
            }
            "activity.open" | "activity.refresh" => {
                self.open_activity(None, window, cx);
            }
            "terminal.toggle" => {
                if self.bottom_panel.log_panel_open
                    && self.bottom_panel.bottom_panel_tab == BottomPanelTab::Terminal
                {
                    self.set_log_panel_open(false, window, cx);
                } else {
                    self.set_log_panel_open(true, window, cx);
                    self.set_bottom_panel_tab(BottomPanelTab::Terminal, window, cx);
                }
            }
            "terminal.new_session" => {
                self.set_log_panel_open(true, window, cx);
                self.set_bottom_panel_tab(BottomPanelTab::Terminal, window, cx);
                self.add_terminal_session(window, cx);
            }
            "pet.toggle_visible" => {
                let next = if self.settings_form.settings.pet.species.is_visible() {
                    githunk_pet::PetSpecies::None
                } else {
                    githunk_pet::PetSpecies::Cat
                };
                self.set_pet_species(next, cx);
            }
            "pet.toggle_quiet" => {
                let next = !self.settings_form.settings.pet.quiet_mode;
                self.set_pet_quiet_mode(next, cx);
            }
            "pet.toggle_habitat" => {
                let next = match self.settings_form.settings.pet.habitat {
                    githunk_pet::PetHabitatMode::Docked => githunk_pet::PetHabitatMode::FreeRoam,
                    githunk_pet::PetHabitatMode::FreeRoam => githunk_pet::PetHabitatMode::Docked,
                };
                self.set_pet_habitat(next, cx);
            }
            "review.add_comment" => {
                if let Some(path) = self.active_code_file_path(cx) {
                    self.begin_review_comment(
                        review::CommentSelection {
                            path,
                            side: None,
                            start_line: None,
                            end_line: None,
                        },
                        window,
                        cx,
                    );
                }
            }
            "review.start_branch_incremental" => {
                if let Some(branch) = self.active_repo_info(cx).and_then(|repo| repo.head_branch) {
                    self.start_branch_review(branch, review::BranchReviewMode::Incremental, cx);
                }
            }
            "review.start_branch_base" => {
                if let Some(branch) = self.active_repo_info(cx).and_then(|repo| repo.head_branch) {
                    self.start_branch_review(branch, review::BranchReviewMode::Base, cx);
                }
            }
            "review.clear_bookmark" => {
                if let Some(branch) = self.active_repo_info(cx).and_then(|repo| repo.head_branch) {
                    self.clear_branch_bookmark(branch, cx);
                }
            }
            "review.export_multi_repo" => {
                self.open_multi_repo_review_export_dialog(None, window, cx);
            }
            "review.toggle_annotations" => {
                self.toggle_annotations_visible(cx);
            }
            _ => {}
        }
    }

    /// Broadcasts a read-only [`crate::plugin::WorkbenchEvent`] to all active
    /// plugins and records it in the microkernel's [`crate::plugin::EventBus`].
    pub fn emit_plugin_event(
        &mut self,
        event: crate::plugin::WorkbenchEvent,
        cx: &mut Context<Self>,
    ) {
        let ctx = self.build_plugin_context(cx);
        self.plugins.emit_event(event, &ctx, cx);
    }

    /// Returns all plugin-contributed views registered for a [`crate::plugin::ViewSlot`].
    pub fn plugin_views_for_slot(
        &self,
        slot: crate::plugin::ViewSlot,
    ) -> Vec<crate::plugin::ViewContribution> {
        self.plugins.views_for_slot(slot)
    }

    /// Returns plugin-contributed contextual menu items for a [`crate::plugin::MenuTarget`].
    pub fn plugin_context_menu_items(
        &self,
        target: crate::plugin::MenuTarget,
        cx: &App,
    ) -> Vec<crate::plugin::UiItemContribution> {
        self.plugins.collect_ui_items(
            crate::plugin::UiSlot::ContextMenu(target),
            &self.plugin_read_context(cx),
        )
    }

    /// Returns all declarative [`crate::plugin::SettingsSectionSpec`] schemas
    /// registered by mounted plugins.
    pub fn plugin_settings_sections(&self) -> &[crate::plugin::SettingsSectionSpec] {
        self.plugins.settings_sections()
    }

    /// Collects read-only [`crate::plugin::DiffGutterAnnotation`] items from
    /// active plugins for the given file path in the active repository.
    pub fn collect_diff_gutter_annotations(
        &self,
        path: &Path,
        cx: &App,
    ) -> Vec<crate::plugin::DiffGutterAnnotation> {
        let rel = path.to_string_lossy();
        self.plugins
            .collect_diff_annotations(rel.as_ref(), &self.plugin_read_context(cx))
    }

    /// Queries active plugins for an inline diff popover anchored in `path`.
    pub fn active_plugin_diff_popover(
        &self,
        path: &Path,
        cx: &App,
    ) -> Option<crate::plugin::DiffInlinePopoverSpec> {
        let rel = path.to_string_lossy();
        self.plugins
            .active_diff_popover(rel.as_ref(), &self.plugin_read_context(cx))
    }

    /// Renders a plugin-provided inline diff popover by `popover_key`.
    pub fn render_plugin_diff_popover(
        &self,
        popover_key: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<gpui_kit::AnyElement> {
        let read_ctx = self.plugin_read_context(cx);
        self.plugins
            .render_diff_popover(popover_key, &read_ctx, window, cx)
    }

    /// Dispatches a diff selection action to active plugins, returning `true`
    /// if a plugin handled it.
    pub fn dispatch_plugin_diff_selection_action(
        &mut self,
        action_id: &str,
        anchor: &crate::plugin::DiffAnchor,
        code_excerpt: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let ctx = self.build_plugin_context(cx);
        self.plugins.dispatch_diff_selection_action(
            action_id,
            anchor,
            code_excerpt,
            ctx,
            window,
            cx,
        )
    }

    /// Collects read-only [`crate::plugin::TextDecoration`] items (e.g. `#123`
    /// or `!45` autolinks) from active plugins for the given text.
    pub fn decorate_text(&self, text: &str, cx: &App) -> Vec<crate::plugin::TextDecoration> {
        self.plugins
            .decorate_text(text, &self.plugin_read_context(cx))
    }

    pub fn ui_zoom(&self) -> f32 {
        settings::sanitize_ui_zoom(self.settings_form.settings.ui_zoom)
    }

    pub fn apply_embedded_or_global_ui_zoom(&self, scale: f32, window: &mut Window, cx: &mut App) {
        let scale = settings::sanitize_ui_zoom(scale);
        if let Some(cb) = &self.platform_callbacks.on_ui_zoom_change {
            cx.set_global(CurrentUiZoom(scale));
            cb(scale, cx);
        } else {
            apply_ui_zoom_to_window(scale, window, cx);
        }
    }

    pub fn set_ui_zoom(&mut self, next: f32, window: &mut Window, cx: &mut Context<Self>) {
        let prev = self.ui_zoom();
        let next = settings::sanitize_ui_zoom(next);
        if (next - prev).abs() < 0.001 {
            self.apply_embedded_or_global_ui_zoom(next, window, cx);
            return;
        }
        let ratio = next / prev;
        self.settings_form.settings.ui_zoom = next;
        self.apply_embedded_or_global_ui_zoom(next, window, cx);
        let rem_size = if self.platform_callbacks.on_ui_zoom_change.is_some() {
            BASE_REM_SIZE * next
        } else {
            window.rem_size()
        };
        let min_sidebar = rems(SIDEBAR_COLLAPSE_THRESHOLD).to_pixels(rem_size);
        let max_sidebar = rems(SIDEBAR_MAX_WIDTH).to_pixels(rem_size);
        self.sidebar_expanded_width =
            (self.sidebar_expanded_width * ratio).clamp(min_sidebar, max_sidebar);
        self.settings_form.settings.dock.left_width = Some(f32::from(self.sidebar_expanded_width));
        self.workspace_dock.scale_dock_sizes(ratio, window, cx);
        for (ix, width) in self
            .graph_ui
            .commit_graph_column_widths
            .iter_mut()
            .enumerate()
        {
            if ix != CommitGraphColumn::Description.index() && *width > 0.0 {
                *width *= ratio;
            }
        }
        if self
            .settings_form
            .settings
            .commit_graph_column_widths
            .is_some()
        {
            self.settings_form.settings.commit_graph_column_widths =
                Some(self.graph_ui.commit_graph_column_widths);
        }
        self.save_settings();
        cx.notify();
    }

    pub fn zoom_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = settings::ui_zoom_step_in(self.ui_zoom());
        self.set_ui_zoom(next, window, cx);
    }

    pub fn zoom_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = settings::ui_zoom_step_out(self.ui_zoom());
        self.set_ui_zoom(next, window, cx);
    }

    pub fn zoom_reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_ui_zoom(settings::UI_ZOOM_DEFAULT, window, cx);
    }

    pub fn code_diff_font_size(&self) -> f32 {
        settings::sanitize_code_diff_font_size(self.settings_form.settings.code_diff_font_size)
    }

    pub fn set_code_diff_font_size(
        &mut self,
        next: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prev = self.code_diff_font_size();
        let next = settings::sanitize_code_diff_font_size(next);
        if (next - prev).abs() < 0.001 {
            apply_code_diff_font_size_to_window(next, window, cx);
            return;
        }
        self.settings_form.settings.code_diff_font_size = next;
        apply_code_diff_font_size_to_window(next, window, cx);
        self.save_settings();
        cx.notify();
    }
}

/// [`crate::plugin::ShellNavigator`] implementation backed by a weak handle to
/// [`AppShell`], letting CLI and workbench plugins drive navigation without
/// coupling to `AppShell` internals.
struct AppShellNavigator {
    app: WeakEntity<AppShell>,
}

impl AppShellNavigator {
    fn new(app: WeakEntity<AppShell>) -> Self {
        Self { app }
    }
}

impl crate::plugin::ShellNavigator for AppShellNavigator {
    fn open_repositories(&self, paths: Vec<PathBuf>, cx: &mut App) {
        let _ = self.app.update(cx, |app, cx| {
            app.open_repositories(paths, cx);
        });
    }

    fn open_and_reveal_commit(
        &self,
        repo_path: PathBuf,
        rev: String,
        cx: &mut App,
    ) -> Result<(), String> {
        let oid = resolve_commit_oid(&repo_path, &rev)?;
        self.app
            .update(cx, |app, cx| {
                app.open_and_reveal_commit(repo_path, oid, cx);
            })
            .map_err(|_| "workbench window is unavailable".to_owned())
    }

    fn open_file_blame(
        &self,
        repo_path: PathBuf,
        rel_path: String,
        line: Option<usize>,
        cx: &mut App,
    ) -> Result<(), String> {
        self.app
            .update(cx, |app, cx| {
                app.open_repository(repo_path, cx);
                let Some(tab) = app.active_tab() else {
                    return Err("could not open repository tab".to_owned());
                };
                let path = PathBuf::from(&rel_path);
                if tab.read(cx).snapshot.is_some() {
                    app.open_repo_file(path, cx);
                } else {
                    tab.update(cx, |tab, cx| {
                        tab.open_file_preview(path);
                        tab.error = None;
                        cx.notify();
                    });
                }
                app.file_tree_diff.diff_blame_enabled = true;
                app.file_tree_diff.blame_rev_override = None;
                app.file_tree_diff.blame_rev_stack.clear();
                if let Some(line_no) = line {
                    let pos = DiffLinePosition::new(rel_path, DiffSide::Modified, line_no.max(1));
                    app.set_code_cursor(pos.clone(), cx);
                    app.file_tree_diff.blame_expanded_line = Some(pos);
                } else {
                    app.file_tree_diff.blame_expanded_line = None;
                }
                app.ensure_active_blame_loaded(cx);
                cx.notify();
                Ok(())
            })
            .map_err(|_| "workbench window is unavailable".to_owned())?
    }

    fn open_file_history(
        &self,
        repo_path: PathBuf,
        rel_path: String,
        cx: &mut App,
    ) -> Result<(), String> {
        self.app
            .update(cx, |app, cx| {
                app.open_repository(repo_path, cx);
                let Some(tab) = app.active_tab() else {
                    return Err("could not open repository tab".to_owned());
                };
                let path = PathBuf::from(&rel_path);
                if tab.read(cx).snapshot.is_some() {
                    app.open_repo_file(path, cx);
                } else {
                    tab.update(cx, |tab, cx| {
                        tab.open_file_preview(path);
                        tab.error = None;
                        cx.notify();
                    });
                }
                app.file_tree_diff.file_history_open = true;
                app.file_tree_diff.file_history_range = None;
                app.file_tree_diff.file_history_expanded_oid = None;
                app.ensure_active_file_history_loaded(cx);
                cx.notify();
                Ok(())
            })
            .map_err(|_| "workbench window is unavailable".to_owned())?
    }

    fn open_workspace(&self, id_or_name: &str, cx: &mut App) -> Result<(), String> {
        self.app
            .update(cx, |app, cx| {
                let matched_id = app
                    .tab_state
                    .workspaces
                    .workspaces()
                    .iter()
                    .find(|ws| ws.id == id_or_name)
                    .or_else(|| {
                        app.tab_state
                            .workspaces
                            .workspaces()
                            .iter()
                            .find(|ws| ws.name.eq_ignore_ascii_case(id_or_name))
                    })
                    .map(|ws| ws.id.clone());
                let Some(workspace_id) = matched_id else {
                    return Err(format!("workspace not found: {id_or_name}"));
                };
                app.open_workspace_repositories(&workspace_id, cx);
                Ok(())
            })
            .map_err(|_| "workbench window is unavailable".to_owned())?
    }

    fn list_workspaces(&self, cx: &App) -> Vec<crate::plugin::WorkspaceSummary> {
        self.app
            .upgrade()
            .map(|entity| {
                entity
                    .read(cx)
                    .tab_state
                    .workspaces
                    .workspaces()
                    .iter()
                    .map(|ws| crate::plugin::WorkspaceSummary {
                        id: ws.id.clone(),
                        name: ws.name.clone(),
                        repo_count: ws.repositories.len(),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

fn parse_hex_oid(hex: &str) -> Option<[u8; 20]> {
    let bytes = hex.as_bytes();
    if bytes.len() != 40 {
        return None;
    }
    let mut out = [0u8; 20];
    for (idx, chunk) in bytes.as_chunks::<2>().0.iter().enumerate() {
        let hi = (chunk[0] as char).to_digit(16)? as u8;
        let lo = (chunk[1] as char).to_digit(16)? as u8;
        out[idx] = (hi << 4) | lo;
    }
    Some(out)
}

fn resolve_commit_oid(repo_path: &Path, rev: &str) -> Result<[u8; 20], String> {
    let trimmed = rev.trim();
    if trimmed.is_empty() {
        return Err("revision must not be empty".to_owned());
    }
    if let Some(oid) = parse_hex_oid(trimmed) {
        return Ok(oid);
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(repo_path)
            .args(["rev-parse", "--verify", &format!("{trimmed}^{{commit}}")])
            .output()
            .map_err(|err| format!("failed to run git rev-parse: {err}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let detail = stderr.trim();
            return Err(if detail.is_empty() {
                format!("unknown revision '{trimmed}' in {}", repo_path.display())
            } else {
                format!("unknown revision '{trimmed}': {detail}")
            });
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        parse_hex_oid(stdout.trim())
            .ok_or_else(|| format!("unexpected git rev-parse output for '{trimmed}'"))
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = repo_path;
        Err("revision resolution requires a 40-character commit SHA on wasm".to_owned())
    }
}

#[cfg(test)]
mod navigator_tests {
    use super::parse_hex_oid;

    #[test]
    fn parse_hex_oid_parses_40_char_hex_and_rejects_invalid() {
        let oid = parse_hex_oid("0123456789abcdef0123456789abcdef01234567").expect("valid oid");
        assert_eq!(oid[0], 0x01);
        assert_eq!(oid[1], 0x23);
        assert_eq!(oid[7], 0xef);
        assert_eq!(oid[19], 0x67);

        assert!(parse_hex_oid("012345").is_none());
        assert!(parse_hex_oid("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz").is_none());
    }
}

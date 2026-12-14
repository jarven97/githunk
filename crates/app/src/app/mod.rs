mod code_context_menu;
mod command_palette;
mod diff_trees;
pub(crate) use diff_trees::{
    format_line_range_label, normalize_diff_line_range, register_extra_languages,
};
mod git_ops;
mod history;
pub(crate) mod pet;
mod render;
pub(crate) mod review;
mod settings_panels;
mod snapshot;
mod tabs;
mod types;

use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::InteractiveElementExt;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{
    Button, ButtonCustomVariant, ButtonVariant, ButtonVariants as _, DropdownButton,
};
use gpui_kit::component::combobox::{Combobox, ComboboxEvent, ComboboxState};
use gpui_kit::component::diff::{
    DiffDecoration, DiffEvent, DiffFile, DiffLinePosition, DiffLineRange, DiffMode, DiffSide,
    DiffState,
};
use gpui_kit::component::input::{
    EditorState, InputEvent, InputState, ShowCompletions, ShowHover, TextareaState,
};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::toolbar::Toolbar;
use gpui_kit::component::tree::{TreeEvent, TreeState};
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, IndexPath, Selectable, Sizable, TitleBar,
};
use gpui_kit::prelude::*;
use gpui_kit::*;
use lru::LruCache;

#[cfg(not(windows))]
use githunk_git_core::capture_login_shell_environment;
use githunk_git_core::{
    CliError, CommitPatchKind, FileChange, FileDiff, GitCli, HISTORY_FIRST_PAGE_SIZE, RepoSnapshot,
    ResetMode, Rewrite, VisibilityTarget, WatchEvent, abort_rebase as git_abort_rebase, add_remote,
    add_submodule, add_worktree, apply_patch, checkout_branch, checkout_commit,
    checkout_remote_branch, checkout_tag, cherry_pick_commit, commit, commit_branch_name,
    commit_url_from_remote, create_branch, create_tag, delete_branch, delete_remote_branch,
    delete_tag, edit_remote, fetch_remote, head_commit_message, load_commit_files,
    load_commit_pair_files, load_commit_patch, load_history_at_head_with_visibility,
    load_history_page_with_visibility, load_history_with_visibility,
    load_working_tree_snapshot_with_options, merge_branch, pull, pull_branch, pull_with_mode, push,
    push_branch, remove_remote, remove_worktree, rename_branch, reset_commit, revert_commit,
    rewrite, set_upstream, spawn_watcher_with_callback, stage_file, stash_apply, stash_drop,
    stash_pop, stash_push, unstage_file, update_submodule,
};

use crate::custom_commands::{CommandPlaceholders, CustomCommand};
use crate::settings::{
    ActivityBranchScopePreference, ActivityDateBasisPreference, ActivityWeekStartPreference,
    AppSettings, AuthorAliasGroup, LanguagePreference, TabBarDisplayMode, ThemePreference,
};
use crate::state::repo_tab::{
    ActiveDiff, CenterView, CommitAuthor, Comparison, RepoTab, SidebarGroup,
};
use crate::workspaces::{self, WorkspaceColor, WorkspaceStore};
use githunk_review_model::{layout_graph_with_head_and_colors, layout_graph_with_wip_and_colors};

use crate::{
    ClearCommitSearch, ClearSidebarSearch, CloseDiff, CloseDiffSearch, CodeCursorDown,
    CodeCursorUp, CommitActive, ConflictRedo, ConflictUndo, DiffSelectNextMatch, FocusBranchSearch,
    FocusCommitSearch, NextCommitSearchMatch, NextDiffSearchMatch, OpenActivity,
    OpenCommandPalette, OpenFilePalette, OpenRepository, PreviousCommitSearchMatch,
    PreviousDiffSearchMatch, Refresh, SaveResolvedConflict, ZoomIn, ZoomOut, ZoomReset, app_log,
    custom_commands, i18n, open_in, settings, shell_environment, state, tray, ui,
};

#[cfg(test)]
pub(crate) use diff_trees::{
    combine_change_diffs, next_diff_cursor_position, resolve_code_selection_range,
    step_sorted_line_numbers,
};
#[cfg(test)]
pub(crate) use git_ops::custom_command_result_is_stale;
pub(crate) use githunk_git_core::{stage_all_changes, unstage_all_changes};
#[cfg(test)]
pub(crate) use settings_panels::is_conflict_error_message;
pub(crate) use types::*;

/// Default number of inactive repository tabs kept warm in memory alongside
/// the active tab. Setting this to `0` immediately parks idle inactive tabs on
/// tab switch (unless guarded by an unsaved commit draft or in-flight task) so
/// only the active repository keeps snapshots, histories, and `gix` packfiles
/// in memory.
pub(crate) const WARM_INACTIVE_REPO_BUDGET: usize = 0;

/// Inactive warm repository tabs untouched for this duration are parked
/// automatically to reclaim snapshots, histories, and `gix` packfile handles.
pub(crate) const WARM_INACTIVE_REPO_IDLE_TTL: Duration = Duration::from_secs(15 * 60);

/// Hidden Activity views untouched for this duration are evicted automatically
/// to reclaim cached commit headers, aggregations, and monthly reports.
pub(crate) const ACTIVITY_VIEW_IDLE_TTL: Duration = Duration::from_secs(10 * 60);

/// Sweep cadence for checking whether any warm inactive tab or hidden Activity
/// view has exceeded its idle TTL.
const IDLE_PARK_SWEEP_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum HubSection {
    #[default]
    Workspaces,
    Activity,
}

pub(crate) struct TabState {
    pub(crate) tabs: Vec<AppTab>,
    pub(crate) active_tab: Option<usize>,
    pub(crate) hub_section: HubSection,
    pub(crate) next_tab_id: u64,
    pub(crate) last_active_repository: Option<PathBuf>,
    pub(crate) tool_return_tabs: HashMap<AppTabId, AppTabId>,
    pub(crate) open_error: Option<String>,
    pub(crate) open_busy: Option<String>,
    pub(crate) tab_bar_scroll: ScrollHandle,
    pub(crate) pending_tab_bar_scroll: Option<AppTabId>,
    pub(crate) tab_drag_indicator: Option<(AppTabId, DragInsertSide)>,
    pub(crate) tab_drag_cursor_x: Option<f32>,
    pub(crate) tab_drag_auto_scroll_task: Option<Task<()>>,
    pub(crate) workspaces: WorkspaceStore,
    pub(crate) last_saved_workspaces: Option<WorkspaceStore>,
    pub(crate) workspaces_path: Option<PathBuf>,
    #[cfg_attr(windows, allow(dead_code))]
    pub(crate) shell_environment_path: Option<PathBuf>,
    /// Tabs brought back from the previous session (or parked while inactive)
    /// whose repository has not been read yet. Their snapshot is loaded the
    /// next time they are shown.
    pub(crate) restored_tabs: HashSet<u64>,
    pub(crate) session_restored: bool,
    pub(crate) pending_repositories: HashSet<PathBuf>,
    /// Refs-only snapshots whose working tree has not been read yet, keyed by
    /// tab. They wait here until the tab's first history page is on screen, so
    /// the graph paints before the status walk starts competing for the disk.
    pub(crate) deferred_working_tree: HashMap<u64, RepoSnapshot>,
    /// Monotonic sequence stamped on repository tabs when activated so MRU
    /// parking evicts the least-recently-used inactive repositories first.
    pub(crate) tab_activation_seq: u64,
    /// Maximum number of inactive repositories kept warm in memory.
    pub(crate) warm_inactive_repo_budget: usize,
    /// Cooperative cancellation token per repository tab, cancelled whenever
    /// the tab is closed, parked, switched to another worktree, or refreshed.
    pub(crate) tab_cancel_tokens: HashMap<u64, githunk_executor::CancellationToken>,
    /// Cached real-time status badges for repositories displayed in the Hub.
    pub(crate) hub_repo_statuses: HashMap<PathBuf, (ui::HubRepoBadgeState, Instant)>,
    /// Monotonic generation bumped on manual Hub status refresh to drop stale scans.
    pub(crate) hub_status_scan_generation: u64,
    /// Active background sweep scanning Hub repository status badges.
    pub(crate) hub_status_scan_task: Option<Task<()>>,
    /// Per-repository batch pull status pills shown in the Hub.
    pub(crate) hub_batch_pull_states: HashMap<PathBuf, ui::HubBatchPullState>,
    /// Active batch pull tasks keyed by workspace id.
    pub(crate) hub_batch_pull_tasks: HashMap<String, Task<()>>,
}

pub(crate) struct StartupConfig {
    pub(crate) settings: AppSettings,
    pub(crate) workspaces: WorkspaceStore,
}

impl StartupConfig {
    pub(crate) fn load() -> Self {
        if cfg!(test) {
            return Self {
                settings: AppSettings::default(),
                workspaces: WorkspaceStore::default(),
            };
        }
        Self {
            settings: AppSettings::load(&settings::default_path()),
            workspaces: WorkspaceStore::load(&workspaces::default_path()),
        }
    }
}

impl TabState {
    fn new_with(workspaces: WorkspaceStore) -> Self {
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
            last_saved_workspaces: (!cfg!(test)).then(|| workspaces.clone()),
            workspaces,
            workspaces_path: (!cfg!(test)).then(workspaces::default_path),
            shell_environment_path: (!cfg!(test)).then(shell_environment::default_path),
            restored_tabs: HashSet::new(),
            session_restored: false,
            pending_repositories: HashSet::new(),
            deferred_working_tree: HashMap::new(),
            tab_activation_seq: 0,
            warm_inactive_repo_budget: WARM_INACTIVE_REPO_BUDGET,
            tab_cancel_tokens: HashMap::new(),
            hub_repo_statuses: HashMap::new(),
            hub_status_scan_generation: 0,
            hub_status_scan_task: None,
            hub_batch_pull_states: HashMap::new(),
            hub_batch_pull_tasks: HashMap::new(),
        }
    }
}

pub(crate) struct CommitGraphUiState {
    pub(crate) commit_graph_row_height: f32,
    /// Width of one lane in the graph column, published by the graph's render
    /// pass so a reveal can tell whether a commit's node is off to the side.
    pub(crate) commit_graph_lane_step: f32,
    pub(crate) commit_graph_scroll: ScrollHandle,
    pub(crate) commit_graph_offset_y: f32,
    pub(crate) commit_graph_horizontal_scroll: ScrollHandle,
    pub(crate) commit_graph_view: Entity<ui::CommitGraphBodyView>,
    pub(crate) commit_graph_column_widths: [f32; 6],
    pub(crate) commit_graph_column_order: [CommitGraphColumn; 6],
    pub(crate) commit_graph_hidden_columns: Vec<CommitGraphColumn>,
    pub(crate) commit_graph_column_drag_indicator: Option<(CommitGraphColumn, DragInsertSide)>,
    pub(crate) commit_graph_resize_origin: Option<(f32, CommitGraphColumn, [f32; 6])>,
    /// A commit picked from the sidebar that the graph could not center yet
    /// (its row was not in the loaded history): retried once the history
    /// finishes loading.
    pub(crate) pending_reveal: Option<(u64, [u8; 20])>,
    /// A saved review record clicked from Activity whose repository history
    /// had not loaded yet: restored once history becomes available.
    pub(crate) pending_review_restore:
        Option<(u64, githunk_review_ledger::ReviewRecord, Option<PathBuf>)>,
    pub(crate) bisect_last_message: Option<String>,
}

impl CommitGraphUiState {
    fn new(cx: &mut Context<GitHunk>, settings: &AppSettings) -> Self {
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

    pub(crate) fn visible_columns(&self) -> Vec<CommitGraphColumn> {
        CommitGraphColumn::visible_columns(
            self.commit_graph_column_order,
            &self.commit_graph_hidden_columns,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PartialPatchKind {
    Stage,
    Unstage,
    Discard,
}

pub(crate) type BlameCacheKey = (u64, PathBuf, PathBuf, Option<String>);

#[derive(Clone)]
pub(crate) enum BlameCacheEntry {
    Loading,
    Loaded(Arc<githunk_git_core::FileBlame>),
    Failed(String),
}

const BLAME_CACHE_CAPACITY: usize = 3;

pub(crate) type FileHistoryCacheKey = (u64, PathBuf, PathBuf, Option<(usize, usize)>);

#[derive(Clone)]
pub(crate) enum FileHistoryCacheEntry {
    Loading,
    Loaded(Arc<Vec<githunk_git_core::FileHistoryEntry>>),
    Failed(String),
}

const FILE_HISTORY_CACHE_CAPACITY: usize = 4;

pub(crate) struct FileTreeDiffState {
    pub(crate) file_tree: Entity<TreeState>,
    pub(crate) unstaged_file_tree: Entity<TreeState>,
    pub(crate) staged_file_tree: Entity<TreeState>,
    pub(crate) commit_file_tree: Entity<TreeState>,
    pub(crate) comparison_file_tree: Entity<TreeState>,
    pub(crate) repo_file_tree: Entity<TreeState>,
    pub(crate) diff_states: LruCache<(u64, PathBuf, ActiveDiff), Entity<DiffState>>,
    pub(crate) code_cursors: LruCache<(u64, PathBuf, String), DiffLinePosition>,
    pub(crate) diff_line_drag_active: bool,
    pub(crate) hovered_code_line: Option<DiffLinePosition>,
    pub(crate) code_text_dragging: bool,
    pub(crate) code_text_drag_anchor: Option<DiffLinePosition>,
    pub(crate) code_text_drag_focus: Option<DiffLinePosition>,
    pub(crate) blame_focus_handle: FocusHandle,
    pub(crate) conflict_focus_handle: FocusHandle,
    pub(crate) diff_mode: DiffMode,
    pub(crate) conflict_view_mode: settings::ConflictViewMode,
    pub(crate) conflict_show_base: bool,
    pub(crate) conflict_inline_editing: bool,
    pub(crate) conflict_model_key: Option<(u64, PathBuf, PathBuf, u64)>,
    pub(crate) conflict_model: Option<ui::ThreeWayConflictModel>,
    pub(crate) conflict_result_textarea: Option<Entity<EditorState>>,
    pub(crate) conflict_editor_language: std::rc::Rc<std::cell::RefCell<String>>,
    pub(crate) conflict_result_last_synced: String,
    pub(crate) conflict_current_scroll: ui::ConflictPaneScroll,
    pub(crate) conflict_incoming_scroll: ui::ConflictPaneScroll,
    pub(crate) conflict_advance_after_resolve: bool,
    pub(crate) _conflict_result_subscription: Option<Subscription>,
    pub(crate) conflict_diagnostics_task: Option<Task<()>>,
    pub(crate) diff_split_ratio: f32,
    pub(crate) diff_markdown_preview: bool,
    pub(crate) diff_full_context: bool,
    pub(crate) diff_inline_mode: settings::DiffInlineMode,
    pub(crate) active_hunk_index: usize,
    pub(crate) diff_blame_enabled: bool,
    pub(crate) blame_cache: LruCache<BlameCacheKey, BlameCacheEntry>,
    pub(crate) blame_expanded_line: Option<gpui_kit::component::diff::DiffLinePosition>,
    pub(crate) blame_rev_override: Option<(PathBuf, String)>,
    pub(crate) blame_rev_stack: Vec<(PathBuf, Option<String>)>,
    pub(crate) blame_scroll: gpui_kit::UniformListScrollHandle,
    pub(crate) file_history_open: bool,
    pub(crate) file_history_range: Option<(usize, usize)>,
    pub(crate) file_history_cache: LruCache<FileHistoryCacheKey, FileHistoryCacheEntry>,
    pub(crate) file_history_expanded_oid: Option<[u8; 20]>,
    pub(crate) empty_diff_state: Entity<DiffState>,
    pub(crate) file_preview_editor: Option<Entity<EditorState>>,
    pub(crate) file_preview_editor_language: std::rc::Rc<std::cell::RefCell<String>>,
    pub(crate) file_preview_editor_key: Option<(u64, PathBuf, PathBuf, usize, usize)>,
    pub(crate) image_view: ui::ImageViewState,
    pub(crate) comparison_diff_states:
        LruCache<(u64, PathBuf, PathBuf, Comparison), Entity<DiffState>>,
    pub(crate) comparison_diffs: LruCache<(u64, PathBuf, PathBuf, Comparison), Arc<FileDiff>>,
    pub(crate) comparison_file_requests: HashSet<(u64, PathBuf, Comparison)>,
    pub(crate) file_tree_view: ui::FileTreeView,
    pub(crate) commit_file_tree_view: ui::FileTreeView,
    pub(crate) repo_file_tree_view: ui::FileTreeView,
    pub(crate) file_tree_revision: Option<FileTreeRevision>,
    pub(crate) changed_files_index: Arc<ui::ChangedFilesIndex>,
    pub(crate) commit_file_tree_revision: Option<CommitFileTreeRevision>,
    pub(crate) commit_files_statuses: Arc<HashMap<PathBuf, githunk_git_core::ChangeKind>>,
    pub(crate) commit_files_all_expanded: bool,
    pub(crate) repo_file_tree_revision: Option<(
        u64,
        PathBuf,
        usize,
        ui::FileTreeView,
        String,
        githunk_git_core::SearchOptions,
    )>,
    pub(crate) repo_files_status_maps: Arc<ui::ChangeStatusMaps>,
    pub(crate) repo_files_status_revision: Option<(u64, PathBuf, u64)>,
    pub(crate) repo_files_all_expanded: bool,
    pub(crate) tree_expansion_generation: u64,
    pub(crate) tree_expansion_save_gen: u64,
    pub(crate) expanded_tree_items: HashSet<SharedString>,
    pub(crate) repo_file_expanded_items: HashSet<SharedString>,
    pub(crate) commit_files_collapsed: bool,
    pub(crate) wt_unstaged_collapsed: bool,
    pub(crate) wt_staged_collapsed: bool,
    pub(crate) cd_commits_collapsed: bool,
    pub(crate) wt_pane_stack: Entity<ui::AccordionPaneStackState>,
    pub(crate) cd_pane_stack: Entity<ui::AccordionPaneStackState>,
    pub(crate) diff_center_view: Entity<render::DiffCenterView>,
    pub(crate) unstaged_section_view: Entity<render::ChangedFilesSectionView>,
    pub(crate) staged_section_view: Entity<render::ChangedFilesSectionView>,
    pub(crate) commit_detail_files_view: Entity<render::CommitDetailFilesView>,
    pub(crate) _tree_subscription: Subscription,
    pub(crate) _tree_observer: Subscription,
    pub(crate) _unstaged_tree_subscription: Subscription,
    pub(crate) _unstaged_tree_observer: Subscription,
    pub(crate) _staged_tree_subscription: Subscription,
    pub(crate) _staged_tree_observer: Subscription,
    pub(crate) _commit_tree_subscription: Subscription,
    pub(crate) _commit_tree_observer: Subscription,
    pub(crate) _comparison_tree_subscription: Subscription,
    pub(crate) _comparison_tree_observer: Subscription,
    pub(crate) _repo_tree_subscription: Subscription,
}

impl FileTreeDiffState {
    fn new(settings: &AppSettings, cx: &mut Context<GitHunk>) -> Self {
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
        let _tree_observer = cx.observe(&file_tree, |app, tree, cx| {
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
            changed_files_index: Arc::default(),
            commit_file_tree_revision: None,
            commit_files_statuses: Arc::default(),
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

pub(crate) struct SearchInputState {
    pub(crate) commit_summary_input: Entity<InputState>,
    pub(crate) commit_summary_counter_view: Entity<ui::CommitSummaryCounterView>,
    pub(crate) commit_input: Entity<TextareaState>,
    pub(crate) commit_input_scope: Option<(u64, PathBuf)>,
    pub(crate) commit_input_last_synced_message: String,
    pub(crate) commit_search_input: Entity<InputState>,
    pub(crate) commit_search_open: bool,
    pub(crate) commit_search_input_scope: Option<(u64, PathBuf)>,
    pub(crate) commit_search_last_synced_query: String,
    pub(crate) commit_search_reveal_generation: u64,
    pub(crate) commit_search_debounce_gen: u64,
    pub(crate) sidebar_search_input: Entity<InputState>,
    pub(crate) sidebar_search_input_scope: Option<(u64, PathBuf, SidebarGroup)>,
    pub(crate) sidebar_search_last_synced_query: String,
    pub(crate) sidebar_search_debounce_gen: u64,
    pub(crate) repo_files_search_input: Entity<InputState>,
    pub(crate) repo_files_search_query: String,
    pub(crate) repo_files_search_options: githunk_git_core::SearchOptions,
    pub(crate) repo_files_search_error: Option<String>,
    pub(crate) repo_files_search_debounce_gen: u64,
    pub(crate) diff_search_left_input: Entity<InputState>,
    pub(crate) diff_search_right_input: Entity<InputState>,
    pub(crate) diff_search_debounce_gen: [u64; 2],
    pub(crate) diff_search_pending: [bool; 2],
    pub(crate) diff_search: ui::DiffSearchState,
    pub(crate) pointer_in_left_sidebar: bool,
    pub(crate) commit_author_filter_comboboxes:
        HashMap<(u64, PathBuf), Entity<ui::AuthorFilterComboboxState>>,
    pub(crate) commit_author_filter_subscriptions: HashMap<(u64, PathBuf), Subscription>,
    pub(crate) commit_author_filter_authors: HashMap<(u64, PathBuf), Arc<Vec<CommitAuthor>>>,
    pub(crate) branch_switcher_comboboxes:
        HashMap<(u64, PathBuf), Entity<BranchSwitcherComboboxState>>,
    pub(crate) branch_switcher_subscriptions: HashMap<(u64, PathBuf), Subscription>,
    pub(crate) branch_switcher_revisions: HashMap<(u64, PathBuf), (Option<u64>, String)>,
    pub(crate) repo_switcher_combobox: Option<Entity<RepoSwitcherComboboxState>>,
    pub(crate) repo_switcher_subscription: Option<Subscription>,
    pub(crate) repo_switcher_items: Vec<RepoSwitcherItem>,
    pub(crate) repo_switcher_fingerprint: Option<u64>,
    pub(crate) _commit_summary_subscription: Subscription,
    pub(crate) _commit_subscription: Subscription,
    pub(crate) _commit_search_subscription: Subscription,
    pub(crate) _sidebar_search_subscription: Subscription,
    pub(crate) _repo_files_search_subscription: Subscription,
    pub(crate) _diff_search_left_subscription: Subscription,
    pub(crate) _diff_search_right_subscription: Subscription,
}

impl SearchInputState {
    fn new(window: &mut Window, cx: &mut Context<GitHunk>) -> Self {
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
        let sync_from_inputs = |app: &mut GitHunk, cx: &mut Context<GitHunk>| {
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
                                let prev_can_commit = tab.can_commit();
                                tab.set_commit_message(message);
                                if tab.can_commit() != prev_can_commit {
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
            InputState::new(window, cx).placeholder(t!("sidebar.search_placeholder").to_string())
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
            repo_files_search_options: githunk_git_core::SearchOptions::default(),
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
pub(crate) struct WatcherState {
    pub(crate) _watcher: Option<Box<dyn githunk_git_core::RepositoryWatcher + Send>>,
    pub(crate) watch_task: Option<Task<()>>,
    pub(crate) watched_worktree: Option<PathBuf>,
    pub(crate) watch_generation: u64,
    pub(crate) watch_suppress_until: Option<Instant>,
    pub(crate) last_worktree_scan_duration: Duration,
    pub(crate) next_worktree_refresh_after: Option<Instant>,
    pub(crate) pending_worktree_refresh_scope: Option<githunk_git_core::WatchScope>,
    pub(crate) auto_refresh_generation: u64,
}

pub(crate) struct TerminalInstance {
    pub(crate) id: u64,
    pub(crate) view: Entity<ui::TerminalView>,
    pub(crate) _subscription: Subscription,
    pub(crate) _event_subscription: Subscription,
}

#[derive(Default)]
pub(crate) struct TerminalSessionGroup {
    pub(crate) instances: Vec<TerminalInstance>,
    pub(crate) active_index: usize,
}

impl TerminalSessionGroup {
    pub(crate) fn active_view(&self) -> Option<Entity<ui::TerminalView>> {
        self.instances
            .get(self.active_index)
            .or_else(|| self.instances.first())
            .map(|instance| instance.view.clone())
    }
}

pub(crate) struct BottomPanelState {
    pub(crate) log_panel_open: bool,
    pub(crate) log_panel_minimized: bool,
    pub(crate) bottom_panel_tab: BottomPanelTab,
    pub(crate) log_panel_errors_only: bool,
    pub(crate) log_panel_expanded_entry: Option<u64>,
    pub(crate) log_panel_scroll: UniformListScrollHandle,
    pub(crate) log_panel_last_revision: u64,
    pub(crate) log_panel_cache: Option<ui::RepoLogCache>,
    pub(crate) repo_log_loading: bool,
    pub(crate) repo_log_loading_key: Option<(u64, Vec<PathBuf>, bool)>,
    pub(crate) app_log_filter: ui::AppLogFilter,
    pub(crate) app_log_scroll: UniformListScrollHandle,
    pub(crate) app_log_last_revision: u64,
    pub(crate) app_log_cache: Option<ui::AppLogCache>,
    pub(crate) app_log_loading: bool,
    pub(crate) app_log_loading_key: Option<(u64, ui::AppLogFilter)>,
    pub(crate) terminal_tabs_scroll: ScrollHandle,
    pub(crate) terminal_tab_drag_indicator: Option<(u64, DragInsertSide)>,
    pub(crate) terminal_tab_drag_cursor_x: Option<f32>,
    pub(crate) terminal_tab_drag_auto_scroll_task: Option<Task<()>>,
    pub(crate) terminal_sessions: HashMap<(u64, PathBuf), TerminalSessionGroup>,
    pub(crate) fallback_terminal_sessions: TerminalSessionGroup,
    pub(crate) next_terminal_id: u64,
    pub(crate) terminal_focused: bool,
    pub(crate) last_visible_terminal_id: Option<gpui_kit::EntityId>,
    pub(crate) terminal_visibility_dirty: bool,
    pub(crate) last_terminal_pet_alert: Option<Instant>,
    pub(crate) last_handled_repo_error: Option<(u64, String)>,
    pub(crate) reflog_entries: Vec<githunk_git_core::ReflogEntry>,
    pub(crate) reflog_loading: bool,
    pub(crate) reflog_error: Option<String>,
    pub(crate) reflog_loaded_scope: Option<(u64, PathBuf, u64)>,
    pub(crate) reflog_scroll: ScrollHandle,
    pub(crate) log_body_view: Option<Entity<render::LogPanelBodyView>>,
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

pub(crate) struct SettingsFormState {
    pub(crate) active_section: SettingsSection,
    pub(crate) inputs_initialized: bool,
    pub(crate) settings_view_state: Option<Entity<gpui_kit::component::setting::SettingsState>>,
    pub(crate) branch_grouping_rule_inputs: Vec<BranchGroupingRuleInput>,
    pub(crate) branch_grouping_rule_subscriptions: Vec<(String, Subscription)>,
    pub(crate) author_alias_group_inputs: Vec<AuthorAliasGroupInput>,
    pub(crate) author_alias_group_subscriptions: Vec<(String, Subscription)>,
    pub(crate) settings: AppSettings,
    pub(crate) settings_path: Option<PathBuf>,
    pub(crate) custom_command_inputs: Vec<CustomCommandInput>,
    pub(crate) custom_command_subscriptions: Vec<(String, Subscription)>,
    pub(crate) activity_cache_summary: githunk_activity::cache::DiskCacheSummary,
    pub(crate) log_storage_summary: githunk_logger::LogStorageSummary,
    pub(crate) storage_summary_generation: u64,
    pub(crate) storage_summary_loaded: bool,
    pub(crate) cli_install_status: Option<crate::cli::CliInstallStatus>,
    pub(crate) cli_busy: bool,
    pub(crate) cli_feedback: Option<(bool, String)>,
    pub(crate) pet_nickname_input: Option<Entity<InputState>>,
    pub(crate) _pet_nickname_subscription: Option<Subscription>,
}

impl SettingsFormState {
    fn new_with(settings: AppSettings) -> Self {
        Self {
            active_section: SettingsSection::General,
            inputs_initialized: false,
            settings_view_state: None,
            branch_grouping_rule_inputs: Vec::new(),
            branch_grouping_rule_subscriptions: Vec::new(),
            author_alias_group_inputs: Vec::new(),
            author_alias_group_subscriptions: Vec::new(),
            settings,
            settings_path: (!cfg!(test)).then(settings::default_path),
            custom_command_inputs: Vec::new(),
            custom_command_subscriptions: Vec::new(),
            activity_cache_summary: githunk_activity::cache::DiskCacheSummary::default(),
            log_storage_summary: githunk_logger::LogStorageSummary::default(),
            storage_summary_generation: 0,
            storage_summary_loaded: false,
            cli_install_status: None,
            cli_busy: false,
            cli_feedback: None,
            pet_nickname_input: None,
            _pet_nickname_subscription: None,
        }
    }
}

pub(crate) struct PendingPushRejected {
    pub(crate) tab: Entity<RepoTab>,
    /// `Some((remote, local_branch, remote_branch))` for an explicit branch push,
    /// or `None` for the active branch `git push`.
    pub(crate) branch_target: Option<(String, String, String)>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum RemoteBranchPromptKind {
    Pull { mode: githunk_git_core::PullMode },
    Push,
}

pub(crate) struct PendingRemoteBranchPrompt {
    pub(crate) tab: Entity<RepoTab>,
    pub(crate) kind: RemoteBranchPromptKind,
}

pub(crate) struct GitHunk {
    pub(crate) tab_state: TabState,
    pub(crate) pet_controller: Entity<githunk_pet::PetController>,
    pub(crate) pet_status_bar_view: Entity<githunk_pet::PetStatusBarView>,
    pub(crate) pet_roam_overlay_view: Entity<githunk_pet::PetRoamOverlayView>,
    pub(crate) pet_preview_stage_view: Entity<githunk_pet::PetPreviewStageView>,
    pub(crate) _pet_controller_subscription: Subscription,
    pub(crate) pet_growth: githunk_pet::PetGrowthSnapshot,
    pub(crate) pet_activity_summary: githunk_pet::PetActivitySummary,
    pub(crate) pet_activity_cache: pet::PetActivityHeaderCache,
    pub(crate) pet_activity_scan_gen: u64,
    pub(crate) pet_activity_scan_task: Option<Task<()>>,
    pub(crate) last_pet_runtime_sync: Option<pet::PetRuntimeSyncKey>,
    pub(crate) graph_ui: CommitGraphUiState,
    pub(crate) file_tree_diff: FileTreeDiffState,
    pub(crate) search_inputs: SearchInputState,
    pub(crate) watcher: WatcherState,
    pub(crate) bottom_panel: BottomPanelState,
    pub(crate) settings_form: SettingsFormState,
    pub(crate) cli: GitCli,
    pub(crate) titlebar_view: Entity<render::TitlebarView>,
    pub(crate) sidebar_view: Entity<ui::sidebar::SidebarView>,
    pub(crate) sidebar_host: ui::sidebar::SidebarHost,
    pub(crate) workspace_dock: ui::WorkspaceDock,
    pub(crate) sidebar_expanded_width: Pixels,
    pub(crate) active_sidebar_panel: settings::SidebarPanel,
    pub(crate) sidebar_panel_overrides: HashMap<(u64, PathBuf), settings::SidebarPanel>,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) _appearance_subscription: Subscription,
    pub(crate) inspector_collapsed: bool,
    pub(crate) commit_box_collapsed: bool,
    pub(crate) activity_view: Option<Entity<githunk_activity::ActivityView>>,
    pub(crate) activity_view_last_active_at: Option<Instant>,
    pub(crate) activity_cache_dir: PathBuf,
    pub(crate) reviews_dir: PathBuf,
    pub(crate) review: review::ReviewWorkspace,
    pub(crate) command_palette_open: bool,
    pub(crate) command_palette_dialog_id: Option<gpui_kit::component::dialog::DialogId>,
    pub(crate) command_palette_view: Option<Entity<ui::CommandPaletteView>>,
    pub(crate) command_palette_is_commands: bool,
    pub(crate) pending_push_rejected: Option<PendingPushRejected>,
    pub(crate) pending_remote_branch_prompt: Option<PendingRemoteBranchPrompt>,
    pub(crate) git_slots: GitTaskSlots,
}

#[derive(Default)]
pub(crate) struct GitTaskSlots {
    pub(crate) active_diff: githunk_executor::LatestTaskSlot,
    pub(crate) comparison_diff: githunk_executor::LatestTaskSlot,
    pub(crate) commit_files: githunk_executor::LatestTaskSlot,
    pub(crate) comparison_files: githunk_executor::LatestTaskSlot,
    pub(crate) file_preview: githunk_executor::LatestTaskSlot,
    pub(crate) commit_search: githunk_executor::LatestTaskSlot,
    pub(crate) repo_file_tree: githunk_executor::LatestTaskSlot,
    pub(crate) refresh_snapshot: HashMap<u64, githunk_executor::LatestTaskSlot>,
}

pub(crate) async fn run_git_task<T: Send + 'static>(
    cx: &AsyncApp,
    pool: githunk_executor::GitExecutorPool,
    task: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let rx = githunk_executor::GitExecutor::global().spawn_oneshot(pool, task);
    #[cfg(test)]
    {
        cx.background_executor()
            .spawn(async move { futures::executor::block_on(rx).ok() })
            .await
    }
    #[cfg(not(test))]
    {
        let _ = cx;
        rx.await.ok()
    }
}

pub(crate) async fn run_git_latest<T: Send + 'static>(
    cx: &AsyncApp,
    pool: githunk_executor::GitExecutorPool,
    slot: &githunk_executor::LatestTaskSlot,
    task: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let rx = githunk_executor::GitExecutor::global().spawn_latest_oneshot(pool, slot, task);
    #[cfg(test)]
    {
        cx.background_executor()
            .spawn(async move { futures::executor::block_on(rx).ok() })
            .await
    }
    #[cfg(not(test))]
    {
        let _ = cx;
        rx.await.ok()
    }
}

pub(crate) fn bounded_cache<K: std::hash::Hash + Eq, V>(capacity: usize) -> LruCache<K, V> {
    LruCache::new(NonZeroUsize::new(capacity).expect("nonzero cache capacity"))
}

pub(crate) fn retain_cached<K: std::hash::Hash + Eq + Clone, V>(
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
pub(crate) struct CurrentThemePreference(ThemePreference);

impl Global for CurrentThemePreference {}

#[derive(Clone, Copy)]
pub(crate) struct CurrentUiZoom(pub(crate) f32);

impl Default for CurrentUiZoom {
    fn default() -> Self {
        Self(settings::UI_ZOOM_DEFAULT)
    }
}

impl Global for CurrentUiZoom {}

#[derive(Clone, Copy)]
pub(crate) struct CurrentCodeDiffFontSize(pub(crate) f32);

impl Default for CurrentCodeDiffFontSize {
    fn default() -> Self {
        Self(settings::CODE_DIFF_FONT_SIZE_DEFAULT)
    }
}

impl Global for CurrentCodeDiffFontSize {}

pub(crate) const DEFAULT_APP_FONT_SIZE: Pixels = px(14.0);
pub(crate) const BASE_REM_SIZE: Pixels = px(16.0);

pub(crate) fn current_ui_zoom(cx: &App) -> f32 {
    cx.try_global::<CurrentUiZoom>()
        .map(|zoom| settings::sanitize_ui_zoom(zoom.0))
        .unwrap_or(settings::UI_ZOOM_DEFAULT)
}

pub(crate) fn current_code_diff_font_size_f32(cx: &App) -> f32 {
    cx.try_global::<CurrentCodeDiffFontSize>()
        .map(|size| settings::sanitize_code_diff_font_size(size.0))
        .unwrap_or(settings::CODE_DIFF_FONT_SIZE_DEFAULT)
}

pub(crate) fn current_code_diff_font_size(cx: &App) -> Pixels {
    px(current_code_diff_font_size_f32(cx))
}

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
    theme.font_size = DEFAULT_APP_FONT_SIZE * zoom;
    // Decouple diff/blame code font size from UI zoom: gpui-component Diff computes
    // `window.rem_size() * (mono_font_size / 16.0)` where `window.rem_size() = 16.0 * zoom`.
    theme.mono_font_size = px(code_font_size / zoom);
    theme.focus_ring = false;
    theme.cursor_blink = gpui_kit::base::input::CursorBlink::blinking(Duration::from_millis(500))
        .with_idle_timeout(Duration::from_secs(10));
    theme.scrollbar_mode = gpui_kit::component::scroll::ScrollbarMode::Hover;
    theme.colors.scrollbar = theme.transparent;
    theme.tokens.scrollbar = theme.transparent.into();
}

pub(crate) fn apply_ui_zoom_to_window(scale: f32, window: &mut Window, cx: &mut App) {
    let scale = settings::sanitize_ui_zoom(scale);
    let code_font_size = current_code_diff_font_size_f32(cx);
    cx.set_global(CurrentUiZoom(scale));
    gpui_kit::component::Theme::update(cx, |theme| {
        theme.font_size = DEFAULT_APP_FONT_SIZE * scale;
        theme.mono_font_size = px(code_font_size / scale);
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

pub(crate) fn apply_code_diff_font_size_to_window(size: f32, window: &mut Window, cx: &mut App) {
    let size = settings::sanitize_code_diff_font_size(size);
    let zoom = current_ui_zoom(cx);
    cx.set_global(CurrentCodeDiffFontSize(size));
    gpui_kit::component::Theme::update(cx, |theme| {
        theme.mono_font_size = px(size / zoom);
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

pub(crate) fn apply_theme(preference: ThemePreference, window: Option<&mut Window>, cx: &mut App) {
    cx.set_global(CurrentThemePreference(preference));
    let zoom = current_ui_zoom(cx);
    let code_font_size = current_code_diff_font_size_f32(cx);
    if let Some(spec) = crate::themes::builtin_theme_spec(preference) {
        let appearance = if spec.is_dark {
            WindowAppearance::Dark
        } else {
            WindowAppearance::Light
        };
        cx.set_window_appearance(Some(appearance));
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
    cx.set_window_appearance(match preference {
        ThemePreference::System => None,
        ThemePreference::Light => Some(WindowAppearance::Light),
        ThemePreference::Dark => Some(WindowAppearance::Dark),
        _ => unreachable!(),
    });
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

#[cfg(test)]
pub(crate) fn layout_history_graph(
    history: &githunk_git_core::CommitHistory,
    complete: bool,
    reserve_wip_lane: bool,
) -> githunk_review_model::GraphLayout {
    layout_history_graph_with_colors(history, complete, reserve_wip_lane, None, None)
}

pub(crate) fn layout_history_graph_with_colors(
    history: &githunk_git_core::CommitHistory,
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

impl GitHunk {
    #[cfg(test)]
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_with_startup_config(StartupConfig::load(), window, cx)
    }

    pub(crate) fn new_with_startup_config(
        startup: StartupConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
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
            KeyBinding::new("enter", NextDiffSearchMatch, Some("DiffSearch")),
            KeyBinding::new("shift-enter", PreviousDiffSearchMatch, Some("DiffSearch")),
            KeyBinding::new("escape", CloseDiffSearch, Some("DiffSearch")),
            KeyBinding::new("escape", ClearSidebarSearch, Some("SidebarSearch")),
            KeyBinding::new("escape", CloseDiff, Some("GitHunk")),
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
        #[cfg(target_os = "macos")]
        cx.bind_keys([
            KeyBinding::new("cmd-f", FocusCommitSearch, Some("GitHunk")),
            KeyBinding::new("ctrl-shift-f", FocusBranchSearch, Some("GitHunk")),
            KeyBinding::new("cmd-shift-f", FocusBranchSearch, Some("GitHunk")),
            KeyBinding::new("cmd-d", DiffSelectNextMatch, Some("GitHunk")),
            KeyBinding::new("ctrl-d", DiffSelectNextMatch, Some("GitHunk")),
            KeyBinding::new("cmd-s", SaveResolvedConflict, Some("GitHunk")),
            KeyBinding::new("ctrl-s", SaveResolvedConflict, Some("GitHunk")),
            KeyBinding::new("cmd-z", ConflictUndo, Some("CodeCursorView")),
            KeyBinding::new("cmd-shift-z", ConflictRedo, Some("CodeCursorView")),
            KeyBinding::new("cmd-shift-a", OpenActivity, Some("GitHunk")),
            KeyBinding::new("cmd-k", OpenCommandPalette, None),
            KeyBinding::new("cmd-shift-p", OpenCommandPalette, None),
            KeyBinding::new("ctrl-shift-p", OpenCommandPalette, None),
            KeyBinding::new("cmd-p", OpenFilePalette, None),
            KeyBinding::new("ctrl-p", OpenFilePalette, None),
            KeyBinding::new("cmd-=", ZoomIn, None),
            KeyBinding::new("cmd-+", ZoomIn, None),
            KeyBinding::new("cmd--", ZoomOut, None),
            KeyBinding::new("cmd-0", ZoomReset, None),
        ]);
        #[cfg(not(target_os = "macos"))]
        cx.bind_keys([
            KeyBinding::new("ctrl-f", FocusCommitSearch, Some("GitHunk")),
            KeyBinding::new("ctrl-shift-f", FocusBranchSearch, Some("GitHunk")),
            KeyBinding::new("ctrl-d", DiffSelectNextMatch, Some("GitHunk")),
            KeyBinding::new("ctrl-s", SaveResolvedConflict, Some("GitHunk")),
            KeyBinding::new("ctrl-z", ConflictUndo, Some("CodeCursorView")),
            KeyBinding::new("ctrl-y", ConflictRedo, Some("CodeCursorView")),
            KeyBinding::new("ctrl-shift-z", ConflictRedo, Some("CodeCursorView")),
            KeyBinding::new("ctrl-shift-a", OpenActivity, Some("GitHunk")),
            KeyBinding::new("ctrl-k", OpenCommandPalette, None),
            KeyBinding::new("ctrl-shift-p", OpenCommandPalette, None),
            KeyBinding::new("ctrl-p", OpenFilePalette, None),
            KeyBinding::new("ctrl-=", ZoomIn, None),
            KeyBinding::new("ctrl-+", ZoomIn, None),
            KeyBinding::new("ctrl--", ZoomOut, None),
            KeyBinding::new("ctrl-0", ZoomReset, None),
        ]);

        let StartupConfig {
            settings,
            workspaces,
        } = startup;
        let initial_code_font_size =
            settings::sanitize_code_diff_font_size(settings.code_diff_font_size);
        cx.set_global(CurrentCodeDiffFontSize(initial_code_font_size));
        let initial_zoom = settings::sanitize_ui_zoom(settings.ui_zoom);
        apply_ui_zoom_to_window(initial_zoom, window, cx);
        let settings_form = SettingsFormState::new_with(settings);
        let file_tree_diff = FileTreeDiffState::new(&settings_form.settings, cx);
        let search_inputs = SearchInputState::new(window, cx);
        let graph_ui = CommitGraphUiState::new(cx, &settings_form.settings);
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        let _appearance_subscription = window.observe_window_appearance(|window, cx| {
            if cx
                .try_global::<CurrentThemePreference>()
                .is_some_and(|preference| preference.0 == ThemePreference::System)
            {
                let zoom = current_ui_zoom(cx);
                let code_font_size = current_code_diff_font_size_f32(cx);
                gpui_kit::component::Theme::sync_system_appearance(Some(window), cx);
                gpui_kit::component::Theme::update(cx, |theme| {
                    apply_app_theme_defaults(theme, zoom, code_font_size);
                });
            }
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
        let sidebar_host = Self::sidebar_host(app_weak.clone());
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
        let (activity_cache_dir, reviews_dir) = if cfg!(test) {
            static NEXT_TEST_DIR: std::sync::atomic::AtomicU64 =
                std::sync::atomic::AtomicU64::new(0);
            let id = NEXT_TEST_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let base =
                std::env::temp_dir().join(format!("githunk-app-test-{}-{id}", std::process::id()));
            (base.join("activity-cache"), base.join("reviews"))
        } else {
            (
                githunk_activity::cache::default_activity_cache_dir(),
                githunk_review_ledger::default_reviews_dir(),
            )
        };
        let pet_growth = githunk_pet::compute_pet_growth(
            &githunk_pet::PetActivitySummary::default(),
            &settings_form.settings.pet,
            chrono::Local::now().date_naive(),
        );
        let pet_controller = cx.new(|_| {
            githunk_pet::PetController::new(settings_form.settings.pet.clone(), pet_growth.clone())
        });
        let pet_status_bar_view =
            cx.new(|cx| githunk_pet::PetStatusBarView::new(pet_controller.clone(), cx));
        let pet_roam_overlay_view =
            cx.new(|cx| githunk_pet::PetRoamOverlayView::new(pet_controller.clone(), cx));
        let pet_preview_stage_view =
            cx.new(|cx| githunk_pet::PetPreviewStageView::new(pet_controller.clone(), cx));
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
                    app.open_settings_section(SettingsSection::General, cx);
                }
                githunk_pet::PetControllerEvent::OpenTerminal => {
                    app.set_log_panel_open(true, window, cx);
                    app.set_bottom_panel_tab(BottomPanelTab::Terminal, window, cx);
                }
                githunk_pet::PetControllerEvent::FloatingPointerOverChanged(_) => {}
            },
        );
        let mut app = Self {
            tab_state: TabState::new_with(workspaces),
            pet_controller,
            pet_status_bar_view,
            pet_roam_overlay_view,
            pet_preview_stage_view,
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
            cli: GitCli::default(),
            titlebar_view,
            sidebar_view,
            sidebar_host,
            workspace_dock,
            sidebar_expanded_width,
            active_sidebar_panel: settings::SidebarPanel::Local,
            sidebar_panel_overrides: HashMap::new(),
            focus_handle,
            _appearance_subscription,
            inspector_collapsed: dock_settings.right_collapsed,
            commit_box_collapsed: false,
            activity_view: None,
            activity_view_last_active_at: None,
            activity_cache_dir,
            review: review::ReviewWorkspace::new(reviews_dir.clone()),
            reviews_dir,
            command_palette_open: false,
            command_palette_dialog_id: None,
            command_palette_view: None,
            command_palette_is_commands: false,
            pending_push_rejected: None,
            pending_remote_branch_prompt: None,
            git_slots: GitTaskSlots::default(),
        };
        app.restart_auto_refresh_timer(cx);
        app.start_idle_repo_park_timer(cx);
        app
    }

    pub(crate) fn ui_zoom(&self) -> f32 {
        settings::sanitize_ui_zoom(self.settings_form.settings.ui_zoom)
    }

    pub(crate) fn set_ui_zoom(&mut self, next: f32, window: &mut Window, cx: &mut Context<Self>) {
        let prev = self.ui_zoom();
        let next = settings::sanitize_ui_zoom(next);
        if (next - prev).abs() < 0.001 {
            apply_ui_zoom_to_window(next, window, cx);
            return;
        }
        let ratio = next / prev;
        self.settings_form.settings.ui_zoom = next;
        apply_ui_zoom_to_window(next, window, cx);
        let rem_size = window.rem_size();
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

    pub(crate) fn zoom_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = settings::ui_zoom_step_in(self.ui_zoom());
        self.set_ui_zoom(next, window, cx);
    }

    pub(crate) fn zoom_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = settings::ui_zoom_step_out(self.ui_zoom());
        self.set_ui_zoom(next, window, cx);
    }

    pub(crate) fn zoom_reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_ui_zoom(settings::UI_ZOOM_DEFAULT, window, cx);
    }

    pub(crate) fn code_diff_font_size(&self) -> f32 {
        settings::sanitize_code_diff_font_size(self.settings_form.settings.code_diff_font_size)
    }

    pub(crate) fn set_code_diff_font_size(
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

    pub(crate) fn code_diff_font_size_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = settings::code_diff_font_size_step_in(self.code_diff_font_size());
        self.set_code_diff_font_size(next, window, cx);
    }

    pub(crate) fn code_diff_font_size_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = settings::code_diff_font_size_step_out(self.code_diff_font_size());
        self.set_code_diff_font_size(next, window, cx);
    }

    pub(crate) fn code_diff_font_size_reset(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_code_diff_font_size(settings::CODE_DIFF_FONT_SIZE_DEFAULT, window, cx);
    }

    pub(crate) fn is_code_diff_zoom_context(&self, window: &mut Window, cx: &mut App) -> bool {
        if self.bottom_panel.terminal_focused {
            return false;
        }
        if window
            .root::<gpui_kit::component::Root>()
            .flatten()
            .is_some()
            && window.has_active_dialog(cx)
        {
            return false;
        }
        matches!(
            self.active_tab().map(|tab| tab.read(cx).center_view()),
            Some(CenterView::Diff | CenterView::FilePreview)
        )
    }
}

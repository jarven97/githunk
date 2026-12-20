use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use web_time::{Duration, Instant};

use chrono::{Datelike, Local, NaiveDate, TimeZone};
use futures::stream::{self, StreamExt};
#[cfg(test)]
use githunk_backend::ActivityBackend;
use githunk_git_types::{
    ActivityBranchScope, ActivityRepoEntry, ActivityRepoStatus, RepoActivityHeaderScan,
    RepoContext, SearchOptions, oid_hex,
};
use githunk_plugin_review_api::ReviewRecord;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _, DropdownButton};
use gpui_kit::component::calendar::Date as PickerDate;
use gpui_kit::component::date_picker::{
    DatePicker, DatePickerEvent, DatePickerState, DateRangePreset,
};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::table::{TableEvent, TableState};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Icon, Selectable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    Anchor, AnyElement, App, Context, ElementId, Entity, FocusHandle, Focusable, KeyBinding,
    Pixels, SharedString, Subscription, UniformListScrollHandle, Window, div, px, rems,
};

use crate::cache::ActivityMemoryCache;
use crate::charts::render_analytics_charts;
use crate::heatmap::{
    ActivityHeatmap, HeatmapClear, HeatmapDown, HeatmapEnd, HeatmapHome, HeatmapHoverInfo,
    HeatmapLeft, HeatmapRight, HeatmapSelect, HeatmapUp, render_heatmap_hover_popover,
    render_heatmap_legend,
};
use crate::model::{
    ActivityDateBasis, ActivityDimension, ActivityFilter, ActivityLeaderboardSort, ActivityMetric,
    ActivityTimeRange, ActivityWeekStart, AggregatedActivity, AuthorIdentityResolver,
    AuthorRankItem, MonthlyReport, MonthlyReportFilter, RepoActivityInput, RepoRankItem,
    aggregate_activity, build_monthly_report, build_pet_activity_summary, collect_day_commits,
};
use crate::monthly_report::{
    MonthlyReportCallbacks, MonthlyReportProps, MonthlyReportTableDelegate, render_monthly_report,
};
use crate::scanner::{
    LoadedDayCommitDetail, ScanPhase, ScanProgress, collect_missing_line_stat_oids,
    load_day_commit_details, load_day_commit_details_async, load_or_scan_repo_line_stats,
    load_or_scan_repo_line_stats_async, load_reviews_in_range, load_reviews_in_range_async,
    resolve_repos_and_self_emails, resolve_repos_and_self_emails_async, scan_concurrency,
    scan_repo_headers_or_cached, scan_repo_headers_or_cached_async,
};
use crate::sidebar::{
    ACTIVITY_SIDEBAR_COLLAPSE_THRESHOLD, ACTIVITY_SIDEBAR_DEFAULT_WIDTH,
    ACTIVITY_SIDEBAR_MAX_WIDTH, ActivitySidebarDragState, SidebarCallbacks, SidebarProps,
    render_sidebar,
};
use crate::types::{
    ActivityHost, ActivityLabels, ActivityLaunchTarget, ActivityPreferences,
    ActivityRepoSnapshotInput, DEFAULT_REPORT_COLUMN_WIDTHS, REPORT_COLUMN_COUNT,
    REPORT_COLUMN_MAX_WIDTHS, REPORT_COLUMN_MIN_WIDTHS,
};

struct CachedLeaderboard {
    agg_ptr: usize,
    agg_generation: u64,
    sort: ActivityLeaderboardSort,
    show_authors: bool,
    authors: Vec<AuthorRankItem>,
    repos: Vec<RepoRankItem>,
}

pub struct ActivityView {
    prefs: ActivityPreferences,
    cache_dir: PathBuf,
    labels: ActivityLabels,
    host: ActivityHost,

    dimension: ActivityDimension,
    time_range: ActivityTimeRange,
    metric: ActivityMetric,
    active_chart_tab: usize,
    leaderboard_sort: ActivityLeaderboardSort,
    options_open: bool,

    repos: Vec<ActivityRepoEntry>,
    self_emails: HashSet<String>,
    selected_repos: Option<HashSet<PathBuf>>,
    selected_authors: HashSet<String>,

    pending_target_repo: Option<PathBuf>,
    pending_target_author: Option<(String, String)>,

    memory_cache: ActivityMemoryCache,
    scan_progress: ScanProgress,
    scan_generation: u64,
    scan_dirty: bool,
    last_repo_sources: Option<ActivityRepoSnapshotInput>,
    backfill_generation: u64,

    selected_date: Option<NaiveDate>,
    focused_cell: Option<(usize, usize)>,
    hovered_cell: Option<HeatmapHoverInfo>,

    day_detail_generation: u64,
    day_detail_loading: bool,
    day_details: Vec<LoadedDayCommitDetail>,

    monthly_reviews: Vec<ReviewRecord>,
    monthly_reviews_loaded_for: Option<(NaiveDate, NaiveDate)>,
    monthly_generation: u64,
    selected_monthly_member: Option<String>,
    monthly_detail_tab: usize,
    monthly_report: MonthlyReport,
    monthly_report_dirty: bool,
    report_column_widths: [f32; REPORT_COLUMN_COUNT],
    report_table: Entity<TableState<MonthlyReportTableDelegate>>,
    _report_table_subscription: Subscription,
    sidebar_collapsed: bool,
    sidebar_expanded_width: Pixels,
    sidebar_drag: Rc<RefCell<ActivitySidebarDragState>>,
    repo_list_scroll: UniformListScrollHandle,
    author_list_scroll: UniformListScrollHandle,

    aggregation: Option<Arc<AggregatedActivity>>,
    aggregation_generation: u64,
    aggregation_loading: bool,
    leaderboard_cache: RefCell<Option<CachedLeaderboard>>,
    repo_commit_counts: HashMap<PathBuf, u64>,
    me_canonical_ids: HashSet<String>,

    range_picker: Entity<DatePickerState>,
    _range_picker_subscription: Subscription,
    sidebar_search_input: Entity<InputState>,
    sidebar_search_query: String,
    sidebar_search_options: SearchOptions,
    _sidebar_search_subscription: Subscription,
    heatmap_focus_handle: FocusHandle,
    pet_growth_card: Option<Entity<githunk_pet::PetGrowthCardView>>,
}

impl Focusable for ActivityView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.heatmap_focus_handle.clone()
    }
}

impl ActivityView {
    pub fn new(
        prefs: ActivityPreferences,
        cache_dir: PathBuf,
        _reviews_dir: PathBuf,
        host: ActivityHost,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let labels = ActivityLabels::localized();
        cx.bind_keys([
            KeyBinding::new("left", HeatmapLeft, Some("ActivityHeatmap")),
            KeyBinding::new("right", HeatmapRight, Some("ActivityHeatmap")),
            KeyBinding::new("up", HeatmapUp, Some("ActivityHeatmap")),
            KeyBinding::new("down", HeatmapDown, Some("ActivityHeatmap")),
            KeyBinding::new("home", HeatmapHome, Some("ActivityHeatmap")),
            KeyBinding::new("end", HeatmapEnd, Some("ActivityHeatmap")),
            KeyBinding::new("enter", HeatmapSelect, Some("ActivityHeatmap")),
            KeyBinding::new("space", HeatmapSelect, Some("ActivityHeatmap")),
            KeyBinding::new("escape", HeatmapClear, Some("ActivityHeatmap")),
        ]);

        let today = Local::now().date_naive();
        let (init_start, init_end) = ActivityTimeRange::Last12Months.resolve_bounds(today);
        let range_picker = cx.new(|cx| {
            let mut state = DatePickerState::range(window, cx)
                .date_format("%Y-%m-%d")
                .number_of_months(2);
            state.set_date(
                PickerDate::Range(naive_to_jiff_date(init_start), naive_to_jiff_date(init_end)),
                window,
                cx,
            );
            state
        });
        let _range_picker_subscription =
            cx.subscribe(&range_picker, |view, _, event: &DatePickerEvent, cx| {
                let DatePickerEvent::Change(dt) = event;
                if let (Some(start), Some(end)) = (
                    dt.start().and_then(|d| jiff_to_naive_date(d.date())),
                    dt.end().and_then(|d| jiff_to_naive_date(d.date())),
                ) {
                    let today = Local::now().date_naive();
                    let next = classify_time_range(start, end, today);
                    if view.time_range != next {
                        view.time_range = next;
                        view.selected_date = None;
                        view.selected_monthly_member = None;
                        view.recompute_aggregation(cx);
                        if view.dimension == ActivityDimension::MonthlyReport {
                            view.load_monthly_reviews_async(cx);
                        }
                        cx.notify();
                    }
                }
            });
        let sidebar_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(labels.search_repos.to_string()));
        let _sidebar_search_subscription =
            cx.subscribe(&sidebar_search_input, |view, input, event, cx| {
                if matches!(event, InputEvent::Change) {
                    view.sidebar_search_query = input.read(cx).value().to_string();
                    cx.notify();
                }
            });
        let rem_size = window.rem_size();
        let report_column_widths = prefs
            .report_column_widths
            .unwrap_or(DEFAULT_REPORT_COLUMN_WIDTHS);
        let report_table = cx.new(|cx| {
            TableState::new(
                MonthlyReportTableDelegate::new(report_column_widths, labels.clone()),
                window,
                cx,
            )
            .col_movable(false)
            .col_selectable(false)
            .row_selectable(true)
            .col_resizable(true)
            .sortable(true)
        });
        let _report_table_subscription = cx.subscribe_in(
            &report_table,
            window,
            |view, table, event: &TableEvent, window, cx| match event {
                TableEvent::SelectRow(row_ix) => {
                    let canonical_id = table
                        .read(cx)
                        .delegate()
                        .row_canonical_id(*row_ix)
                        .map(str::to_owned);
                    if view.selected_monthly_member != canonical_id {
                        view.selected_monthly_member = canonical_id.clone();
                        view.monthly_detail_tab = 0;
                        table.update(cx, |state, cx| {
                            state
                                .delegate_mut()
                                .set_selected_member(canonical_id.as_deref());
                            cx.notify();
                        });
                        cx.notify();
                    }
                }
                TableEvent::ClearSelection => {
                    if view.selected_monthly_member.is_some() {
                        view.selected_monthly_member = None;
                        table.update(cx, |state, cx| {
                            state.delegate_mut().set_selected_member(None);
                            cx.notify();
                        });
                        cx.notify();
                    }
                }
                TableEvent::ColumnWidthsChanged(widths) if widths.len() == REPORT_COLUMN_COUNT => {
                    let mut next = view.report_column_widths;
                    for (i, w) in widths.iter().enumerate() {
                        next[i] = f32::from(*w)
                            .clamp(REPORT_COLUMN_MIN_WIDTHS[i], REPORT_COLUMN_MAX_WIDTHS[i]);
                    }
                    view.report_column_widths = next;
                    view.prefs.report_column_widths = Some(next);
                    view.persist_preferences(window, cx);
                }
                _ => {}
            },
        );
        let sidebar_collapsed = prefs.sidebar_collapsed;
        let sidebar_expanded_width = prefs
            .sidebar_width
            .filter(|w| w.is_finite() && *w > 0.0)
            .map(px)
            .unwrap_or_else(|| rems(ACTIVITY_SIDEBAR_DEFAULT_WIDTH).to_pixels(rem_size));

        let pet_growth_card = host
            .pet_controller
            .as_ref()
            .map(|ctrl| cx.new(|cx| githunk_pet::PetGrowthCardView::new(ctrl.clone(), cx)));

        Self {
            prefs,
            cache_dir,
            labels,
            host,
            dimension: ActivityDimension::AllRepositories,
            time_range: ActivityTimeRange::Last12Months,
            metric: ActivityMetric::Commits,
            active_chart_tab: 0,
            leaderboard_sort: ActivityLeaderboardSort::Commits,
            options_open: false,
            repos: Vec::new(),
            self_emails: HashSet::new(),
            selected_repos: None,
            selected_authors: HashSet::new(),
            pending_target_repo: None,
            pending_target_author: None,
            memory_cache: ActivityMemoryCache::default(),
            scan_progress: ScanProgress::default(),
            scan_generation: 0,
            scan_dirty: true,
            last_repo_sources: None,
            backfill_generation: 0,
            selected_date: None,
            focused_cell: None,
            hovered_cell: None,
            day_detail_generation: 0,
            day_detail_loading: false,
            day_details: Vec::new(),
            monthly_reviews: Vec::new(),
            monthly_reviews_loaded_for: None,
            monthly_generation: 0,
            selected_monthly_member: None,
            monthly_detail_tab: 0,
            monthly_report: MonthlyReport {
                start_date: init_start,
                end_date: init_end,
                days_in_range: 0,
                summary: Default::default(),
                rows: Vec::new(),
            },
            monthly_report_dirty: true,
            report_column_widths,
            report_table,
            _report_table_subscription,
            sidebar_collapsed,
            sidebar_expanded_width,
            sidebar_drag: Rc::new(RefCell::new(ActivitySidebarDragState::default())),
            repo_list_scroll: UniformListScrollHandle::new(),
            author_list_scroll: UniformListScrollHandle::new(),
            aggregation: None,
            aggregation_generation: 0,
            aggregation_loading: false,
            leaderboard_cache: RefCell::new(None),
            repo_commit_counts: HashMap::new(),
            me_canonical_ids: HashSet::new(),
            range_picker,
            _range_picker_subscription,
            sidebar_search_input,
            sidebar_search_query: String::new(),
            sidebar_search_options: SearchOptions::default(),
            _sidebar_search_subscription,
            heatmap_focus_handle: cx.focus_handle(),
            pet_growth_card,
        }
    }

    pub fn refresh_locale(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.labels = ActivityLabels::localized();
        let placeholder = match self.dimension {
            ActivityDimension::Author => self.labels.search_authors.to_string(),
            _ => self.labels.search_repos.to_string(),
        };
        self.sidebar_search_input.update(cx, |input, cx| {
            input.set_placeholder(placeholder, window, cx);
        });
        self.sync_report_table(cx);
        cx.notify();
    }

    pub fn update_preferences(&mut self, next: ActivityPreferences, cx: &mut Context<Self>) {
        let needs_rescan = self.prefs.branch_scope != next.branch_scope
            || self.prefs.use_mailmap != next.use_mailmap;
        let widths_changed = next
            .report_column_widths
            .is_some_and(|w| w != self.report_column_widths);
        if let Some(widths) = next.report_column_widths {
            self.report_column_widths = widths;
        }
        if let Some(width) = next.sidebar_width.filter(|w| w.is_finite() && *w > 0.0) {
            self.sidebar_expanded_width = px(width);
        }
        self.sidebar_collapsed = next.sidebar_collapsed;
        self.prefs = next;
        self.recompute_aggregation(cx);
        if widths_changed {
            self.sync_report_table(cx);
        }
        if needs_rescan {
            self.refresh(false, cx);
        } else {
            cx.notify();
        }
    }

    pub fn is_sidebar_collapsed(&self) -> bool {
        self.sidebar_collapsed
    }

    pub fn set_sidebar_collapsed(
        &mut self,
        collapsed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sidebar_collapsed != collapsed {
            self.sidebar_collapsed = collapsed;
            self.prefs.sidebar_collapsed = collapsed;
            self.prefs.sidebar_width = Some(f32::from(self.sidebar_expanded_width));
            self.persist_preferences(window, cx);
            cx.notify();
        }
    }

    fn commit_sidebar_live_width(
        &mut self,
        width: Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(width) = width else {
            return;
        };
        let rem_size = window.rem_size();
        let threshold = rems(ACTIVITY_SIDEBAR_COLLAPSE_THRESHOLD).to_pixels(rem_size);
        let max_width = rems(ACTIVITY_SIDEBAR_MAX_WIDTH).to_pixels(rem_size);
        let collapsed = width < threshold;
        if !collapsed {
            self.sidebar_expanded_width = width.clamp(threshold, max_width);
        }
        self.sidebar_collapsed = collapsed;
        self.prefs.sidebar_collapsed = collapsed;
        self.prefs.sidebar_width = Some(f32::from(self.sidebar_expanded_width));
        self.persist_preferences(window, cx);
        cx.notify();
    }

    pub fn invalidate_repo(&mut self, common_dir: &Path, cx: &mut Context<Self>) {
        self.memory_cache.invalidate_repo(common_dir);
        self.scan_dirty = true;
        self.refresh(false, cx);
    }

    /// Marks a repository's cached activity data stale without starting a
    /// background scan. Used when the Activity view is hidden so the next
    /// `refresh_if_needed` call rescans lazily once the user returns to it.
    pub fn mark_repo_dirty(&mut self, common_dir: &Path) {
        self.memory_cache.invalidate_repo(common_dir);
        self.scan_dirty = true;
    }

    /// Propagates Activity page visibility to child views that observe
    /// background controllers (such as `PetGrowthCardView`) so they skip
    /// unnecessary re-render notifications while hidden.
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if let Some(card) = &self.pet_growth_card {
            card.update(cx, |card, cx| card.set_visible(visible, cx));
        }
    }

    pub fn clear_caches(&mut self, cx: &mut Context<Self>) {
        self.memory_cache.clear();
        self.scan_dirty = true;
        self.refresh(true, cx);
    }

    pub fn notify_review_saved(&mut self, cx: &mut Context<Self>) {
        self.monthly_reviews_loaded_for = None;
        if self.dimension == ActivityDimension::MonthlyReport {
            self.load_monthly_reviews_async(cx);
        }
    }

    pub fn select_dimension(
        &mut self,
        dim: ActivityDimension,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dimension_changed = self.dimension != dim;
        if self.sidebar_collapsed {
            self.sidebar_collapsed = false;
            self.prefs.sidebar_collapsed = false;
            self.persist_preferences(window, cx);
        }
        self.dimension = dim;
        if dimension_changed {
            self.selected_date = None;
            let placeholder = match dim {
                ActivityDimension::Author => self.labels.search_authors.to_string(),
                _ => self.labels.search_repos.to_string(),
            };
            self.sidebar_search_input.update(cx, |input, cx| {
                input.set_placeholder(placeholder, window, cx);
            });
        }
        if dim == ActivityDimension::MonthlyReport {
            let bounds = self.time_range.resolve_bounds(Local::now().date_naive());
            if self.monthly_reviews_loaded_for != Some(bounds) {
                self.load_monthly_reviews_async(cx);
            }
        }
        // Preserve `aggregation == None` while the initial scan is still running so
        // `is_initial_loading()` renders the skeleton immediately. When switching to
        // a different dimension with loaded repos, show the loading skeleton right
        // away and compute aggregation on the background thread so the rail switches
        // immediately without blocking the UI thread.
        if !self.repos.is_empty() && (dimension_changed || self.aggregation.is_none()) {
            self.recompute_aggregation_async(false, true, cx);
        }
        cx.notify();
    }

    pub fn open_target(&mut self, target: ActivityLaunchTarget, cx: &mut Context<Self>) {
        match target {
            ActivityLaunchTarget::AllRepositories => {
                self.dimension = ActivityDimension::AllRepositories;
                self.selected_repos = None;
                self.pending_target_repo = None;
                self.pending_target_author = None;
            }
            ActivityLaunchTarget::Repository(path) => {
                self.dimension = ActivityDimension::AllRepositories;
                self.pending_target_repo = Some(path);
                self.apply_pending_targets();
            }
            ActivityLaunchTarget::Author { email, name } => {
                self.dimension = ActivityDimension::Author;
                self.pending_target_author = Some((email, name));
                self.apply_pending_targets();
            }
            ActivityLaunchTarget::MonthlyReport { year, month } => {
                self.dimension = ActivityDimension::MonthlyReport;
                self.time_range = ActivityTimeRange::Month { year, month };
                self.monthly_reviews_loaded_for = None;
            }
        }
        if !self.repos.is_empty() {
            self.recompute_aggregation_async(false, true, cx);
        }
        self.refresh_if_needed(cx);
        if self.dimension == ActivityDimension::MonthlyReport {
            self.load_monthly_reviews_async(cx);
        }
        cx.notify();
    }

    pub fn refresh(&mut self, force: bool, cx: &mut Context<Self>) {
        if force {
            self.memory_cache.clear();
        }
        self.start_scan(cx);
    }

    /// Trigger a scan only when never scanned, invalidated, or the repository source list changed.
    /// Reuses warm in-memory data immediately when switching back from Hub without blocking.
    pub fn refresh_if_needed(&mut self, cx: &mut Context<Self>) {
        if self.scan_dirty || self.scan_generation == 0 {
            self.refresh(false, cx);
            return;
        }
        if matches!(
            self.scan_progress.phase,
            ScanPhase::ScanningHeaders | ScanPhase::ScanningLineStats
        ) {
            return;
        }
        let expected_gen = self.scan_generation;
        let view_weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let _ = view_weak.update(cx, |view, cx| {
                if view.scan_generation != expected_gen {
                    return;
                }
                let sources = (view.host.repo_sources)(cx);
                if view.last_repo_sources.as_ref() != Some(&sources) {
                    view.start_scan(cx);
                }
            });
        })
        .detach();
    }

    #[cfg(test)]
    pub fn aggregation(&self) -> Option<&AggregatedActivity> {
        self.aggregation.as_deref()
    }

    #[cfg(test)]
    pub fn dimension(&self) -> ActivityDimension {
        self.dimension
    }

    #[cfg(test)]
    pub fn selected_date(&self) -> Option<NaiveDate> {
        self.selected_date
    }

    #[cfg(test)]
    pub fn monthly_report(&self) -> &MonthlyReport {
        &self.monthly_report
    }

    #[cfg(test)]
    pub fn heatmap_focus_handle(&self) -> &FocusHandle {
        &self.heatmap_focus_handle
    }

    fn apply_pending_targets(&mut self) {
        if let Some(target_path) = &self.pending_target_repo {
            #[cfg(not(target_family = "wasm"))]
            let target_canon =
                std::fs::canonicalize(target_path).unwrap_or_else(|_| target_path.clone());
            #[cfg(target_family = "wasm")]
            let target_canon = target_path.clone();
            for entry in &self.repos {
                if let ActivityRepoStatus::Ready { context, .. } = &entry.status
                    && (context.common_dir == *target_path
                        || context.work_dir == *target_path
                        || context.common_dir == target_canon
                        || context.work_dir == target_canon)
                {
                    self.selected_repos =
                        Some(std::iter::once(context.common_dir.clone()).collect());
                    self.pending_target_repo = None;
                    break;
                }
            }
        }

        if let Some((email, name)) = self.pending_target_author.take() {
            let resolver = self.identity_resolver();
            let resolved = resolver.resolve(&name, &email);
            self.selected_authors.clear();
            self.selected_authors.insert(resolved.canonical_id);
        }
    }

    fn identity_resolver(&self) -> AuthorIdentityResolver {
        AuthorIdentityResolver::new(&self.prefs.author_alias_groups, &self.self_emails)
    }

    fn ready_repos(&self) -> Vec<(RepoContext, String)> {
        self.repos
            .iter()
            .filter_map(|entry| match &entry.status {
                ActivityRepoStatus::Ready {
                    context,
                    display_name,
                    ..
                } => Some((context.clone(), display_name.clone())),
                _ => None,
            })
            .collect()
    }

    fn active_window_since_ts(&self) -> Option<i64> {
        let today = Local::now().date_naive();
        let (start, _) = self.time_range.resolve_bounds(today);
        let buffered = start.pred_opt().unwrap_or(start);
        Local
            .from_local_datetime(&buffered.and_hms_opt(0, 0, 0).expect("valid midnight"))
            .earliest()
            .map(|dt| dt.timestamp())
    }

    fn start_scan(&mut self, cx: &mut Context<Self>) {
        self.scan_generation += 1;
        self.scan_dirty = false;
        let scan_gen = self.scan_generation;

        let scope = self.prefs.branch_scope.clone();
        let use_mailmap = self.prefs.use_mailmap;
        let cache_dir = self.cache_dir.clone();
        let window_start_ts = self.active_window_since_ts();

        self.scan_progress = ScanProgress {
            phase: ScanPhase::ScanningHeaders,
            total_repos: 0,
            headers_done: 0,
            stats_done: 0,
        };
        cx.notify();

        let view_weak = cx.weak_entity();
        // Defer reading host callbacks (`GitHunk`) to the spawned foreground task so
        // callers like `GitHunk::open_activity` or `invalidate_activity_repo` never
        // trigger a re-entrant `entity.read(cx)` while `GitHunk` is being updated.
        cx.spawn(async move |_, cx| {
            let Ok(Some((backend, async_backend, sources))) = view_weak.update(cx, |view, cx| {
                if view.scan_generation != scan_gen {
                    return None;
                }
                let backend = (view.host.activity_backend)(cx);
                let async_backend = view
                    .host
                    .async_activity_backend
                    .as_ref()
                    .and_then(|f| f(cx));
                let sources = (view.host.repo_sources)(cx);
                view.last_repo_sources = Some(sources.clone());
                view.scan_progress.total_repos =
                    sources.open_paths.len() + sources.recent_paths.len();
                Some((backend, async_backend, sources))
            }) else {
                return;
            };

            let batch = if let Some(async_backend) = async_backend.as_ref() {
                resolve_repos_and_self_emails_async(
                    async_backend.as_ref(),
                    &sources.open_paths,
                    &sources.recent_paths,
                )
                .await
            } else {
                cx.background_executor()
                    .spawn({
                        let backend = backend.clone();
                        async move {
                            resolve_repos_and_self_emails(
                                backend.as_ref(),
                                &sources.open_paths,
                                &sources.recent_paths,
                            )
                        }
                    })
                    .await
            };

            let ready = match view_weak.update(cx, |view, cx| {
                if view.scan_generation != scan_gen {
                    return None;
                }
                view.repos = batch.entries;
                view.self_emails = batch.self_emails;
                view.apply_pending_targets();

                let ready = view.ready_repos();
                view.scan_progress = ScanProgress {
                    phase: if ready.is_empty() {
                        ScanPhase::Ready
                    } else {
                        ScanPhase::ScanningHeaders
                    },
                    total_repos: ready.len(),
                    headers_done: 0,
                    stats_done: 0,
                };
                if ready.is_empty() || view.aggregation.is_some() {
                    view.recompute_aggregation(cx);
                }
                cx.notify();
                Some(ready)
            }) {
                Ok(Some(ready)) => ready,
                _ => return,
            };

            if ready.is_empty() {
                return;
            }

            // Phase A: Fast headers across repositories (bounded concurrency)
            let concurrency = scan_concurrency();
            let cached_scans: HashMap<PathBuf, Arc<RepoActivityHeaderScan>> = view_weak
                .update(cx, |view, _| {
                    ready
                        .iter()
                        .filter_map(|(ctx, _)| {
                            view.memory_cache
                                .get_headers_any_fp_arc(&ctx.common_dir, &scope, use_mailmap)
                                .map(|scan| (ctx.common_dir.clone(), scan))
                        })
                        .collect()
                })
                .unwrap_or_default();

            let bg = cx.background_executor().clone();
            let header_tasks = ready
                .iter()
                .map(|(context, _)| {
                    let backend = backend.clone();
                    let async_backend = async_backend.clone();
                    let cache_dir = cache_dir.clone();
                    let context = context.clone();
                    let scope = scope.clone();
                    let cached_scan = cached_scans.get(&context.common_dir).cloned();
                    let bg = bg.clone();
                    async move {
                        if let Some(async_backend) = async_backend {
                            scan_repo_headers_or_cached_async(
                                async_backend.as_ref(),
                                Some(cache_dir.as_path()),
                                &context,
                                &scope,
                                use_mailmap,
                                cached_scan.as_ref().map(|scan| scan.refs_fingerprint),
                            )
                            .await
                        } else {
                            bg.spawn(async move {
                                scan_repo_headers_or_cached(
                                    backend.as_ref(),
                                    Some(cache_dir.as_path()),
                                    &context,
                                    &scope,
                                    use_mailmap,
                                    cached_scan.as_deref(),
                                )
                            })
                            .await
                        }
                    }
                })
                .collect::<Vec<_>>();
            let mut header_stream = stream::iter(header_tasks).buffer_unordered(concurrency);
            let recompute_interval = Duration::from_millis(250);
            let mut last_recompute = Instant::now();
            let mut headers_dirty = false;

            while let Some(outcome) = header_stream.next().await {
                let should_recompute = last_recompute.elapsed() >= recompute_interval;
                let should_continue = view_weak.update(cx, |view, cx| {
                    if view.scan_generation != scan_gen {
                        return false;
                    }
                    view.scan_progress.headers_done += 1;
                    match outcome.result {
                        Ok(Some(scan)) => {
                            view.memory_cache
                                .put_headers(scope.clone(), use_mailmap, scan);
                            headers_dirty = true;
                        }
                        Ok(None) => {}
                        Err(err) => {
                            log::warn!(
                                "Activity header scan failed for {}: {err}",
                                outcome.common_dir.display()
                            );
                        }
                    }
                    view.apply_pending_targets();
                    if should_recompute && headers_dirty {
                        view.recompute_aggregation(cx);
                        headers_dirty = false;
                        last_recompute = Instant::now();
                    }
                    cx.notify();
                    true
                });
                if !matches!(should_continue, Ok(true)) {
                    return;
                }
            }
            drop(header_stream);

            // Phase B: Line stats (disk cache hit + missing OIDs scan)
            let phase_b_inputs = match view_weak.update(cx, |view, cx| {
                if view.scan_generation != scan_gen {
                    return None;
                }
                if headers_dirty {
                    view.recompute_aggregation(cx);
                }
                view.scan_progress.phase = ScanPhase::ScanningLineStats;
                let mut tasks = Vec::new();
                let mut skipped_done = 0_usize;
                for (ctx, _) in &ready {
                    let Some(scan) = view.memory_cache.get_headers_any_fp_arc(
                        &ctx.common_dir,
                        &scope,
                        use_mailmap,
                    ) else {
                        continue;
                    };
                    let precomputed_missing = view
                        .memory_cache
                        .line_stats_for(&ctx.common_dir)
                        .map(|known| {
                            collect_missing_line_stat_oids(&scan.commits, known, window_start_ts)
                        });
                    if matches!(precomputed_missing.as_ref(), Some(missing) if missing.is_empty()) {
                        skipped_done += 1;
                        continue;
                    }
                    tasks.push((ctx.clone(), scan, precomputed_missing));
                }
                view.scan_progress.stats_done = skipped_done;
                cx.notify();
                Some(tasks)
            }) {
                Ok(Some(inputs)) => inputs,
                _ => return,
            };

            let stats_tasks = phase_b_inputs
                .into_iter()
                .map(|(context, scan, precomputed_missing)| {
                    let backend = backend.clone();
                    let async_backend = async_backend.clone();
                    let cache_dir = cache_dir.clone();
                    let scope = scope.clone();
                    let bg = bg.clone();
                    async move {
                        if let Some(async_backend) = async_backend {
                            load_or_scan_repo_line_stats_async(
                                async_backend.as_ref(),
                                &context,
                                &scan.commits,
                                precomputed_missing,
                                window_start_ts,
                                &scope,
                            )
                            .await
                        } else {
                            bg.spawn(async move {
                                load_or_scan_repo_line_stats(
                                    backend.as_ref(),
                                    &cache_dir,
                                    &context,
                                    &scan.commits,
                                    precomputed_missing,
                                    window_start_ts,
                                    &scope,
                                )
                            })
                            .await
                        }
                    }
                })
                .collect::<Vec<_>>();
            let mut stats_stream = stream::iter(stats_tasks).buffer_unordered(concurrency);
            let mut last_stats_recompute = Instant::now();
            let mut stats_dirty = false;

            while let Some(outcome) = stats_stream.next().await {
                let should_recompute = last_stats_recompute.elapsed() >= recompute_interval;
                let should_continue = view_weak.update(cx, |view, cx| {
                    if view.scan_generation != scan_gen {
                        return false;
                    }
                    view.scan_progress.stats_done += 1;
                    if let Some(err) = outcome.error {
                        log::warn!(
                            "Activity line stat scan warning for {}: {err}",
                            outcome.common_dir.display()
                        );
                    }
                    if !outcome.stats.is_empty() {
                        view.memory_cache
                            .merge_line_stats(&outcome.common_dir, outcome.stats);
                        stats_dirty = true;
                    }
                    if should_recompute && stats_dirty {
                        view.recompute_aggregation(cx);
                        stats_dirty = false;
                        last_stats_recompute = Instant::now();
                    }
                    cx.notify();
                    true
                });
                if !matches!(should_continue, Ok(true)) {
                    return;
                }
            }
            drop(stats_stream);

            let _ = view_weak.update(cx, |view, cx| {
                if view.scan_generation == scan_gen {
                    view.scan_progress.phase = ScanPhase::Ready;
                    if stats_dirty {
                        view.recompute_aggregation(cx);
                    }
                    if view.dimension == ActivityDimension::MonthlyReport {
                        view.load_monthly_reviews_async(cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn start_line_stats_backfill(&mut self, window_start_ts: Option<i64>, cx: &mut Context<Self>) {
        self.backfill_generation += 1;
        let backfill_gen = self.backfill_generation;
        let scope = self.prefs.branch_scope.clone();
        let use_mailmap = self.prefs.use_mailmap;
        let cache_dir = self.cache_dir.clone();

        let inputs = self
            .ready_repos()
            .into_iter()
            .filter_map(|(ctx, _)| {
                let scan = self.memory_cache.get_headers_any_fp_arc(
                    &ctx.common_dir,
                    &scope,
                    use_mailmap,
                )?;
                let precomputed_missing =
                    self.memory_cache
                        .line_stats_for(&ctx.common_dir)
                        .map(|known| {
                            collect_missing_line_stat_oids(&scan.commits, known, window_start_ts)
                        });
                if matches!(precomputed_missing.as_ref(), Some(missing) if missing.is_empty()) {
                    return None;
                }
                Some((ctx, scan, precomputed_missing))
            })
            .collect::<Vec<_>>();
        if inputs.is_empty() {
            return;
        }

        let view_weak = cx.weak_entity();
        let concurrency = scan_concurrency();
        cx.spawn(async move |_, cx| {
            let Ok(Some((backend, async_backend))) = view_weak.update(cx, |view, cx| {
                (view.backfill_generation == backfill_gen).then(|| {
                    (
                        (view.host.activity_backend)(cx),
                        view.host
                            .async_activity_backend
                            .as_ref()
                            .and_then(|f| f(cx)),
                    )
                })
            }) else {
                return;
            };
            let bg = cx.background_executor().clone();
            let tasks = inputs
                .into_iter()
                .map(|(context, scan, precomputed_missing)| {
                    let backend = backend.clone();
                    let async_backend = async_backend.clone();
                    let cache_dir = cache_dir.clone();
                    let scope = scope.clone();
                    let bg = bg.clone();
                    async move {
                        if let Some(async_backend) = async_backend {
                            load_or_scan_repo_line_stats_async(
                                async_backend.as_ref(),
                                &context,
                                &scan.commits,
                                precomputed_missing,
                                window_start_ts,
                                &scope,
                            )
                            .await
                        } else {
                            bg.spawn(async move {
                                load_or_scan_repo_line_stats(
                                    backend.as_ref(),
                                    &cache_dir,
                                    &context,
                                    &scan.commits,
                                    precomputed_missing,
                                    window_start_ts,
                                    &scope,
                                )
                            })
                            .await
                        }
                    }
                })
                .collect::<Vec<_>>();
            let mut stream = stream::iter(tasks).buffer_unordered(concurrency);
            let recompute_interval = Duration::from_millis(250);
            let mut last_recompute = Instant::now();
            let mut dirty = false;

            while let Some(outcome) = stream.next().await {
                let should_recompute = last_recompute.elapsed() >= recompute_interval;
                let ok = view_weak.update(cx, |view, cx| {
                    if view.backfill_generation != backfill_gen {
                        return false;
                    }
                    if !outcome.stats.is_empty() {
                        view.memory_cache
                            .merge_line_stats(&outcome.common_dir, outcome.stats);
                        dirty = true;
                    }
                    if should_recompute && dirty {
                        view.recompute_aggregation(cx);
                        dirty = false;
                        last_recompute = Instant::now();
                    }
                    cx.notify();
                    true
                });
                if !matches!(ok, Ok(true)) {
                    return;
                }
            }
            if dirty {
                let _ = view_weak.update(cx, |view, cx| {
                    if view.backfill_generation == backfill_gen {
                        view.recompute_aggregation(cx);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn load_monthly_reviews_async(&mut self, cx: &mut Context<Self>) {
        self.monthly_generation += 1;
        let monthly_gen = self.monthly_generation;
        let (start_date, end_date) = self.time_range.resolve_bounds(Local::now().date_naive());
        let view_weak = cx.weak_entity();
        // Defer reading host callbacks (`GitHunk`) to the spawned foreground task so
        // callers like `GitHunk::open_activity` or Hub nav clicks never trigger a
        // re-entrant `entity.read(cx)` while `GitHunk` is being updated.
        cx.spawn(async move |_, cx| {
            let Ok(Some((store_opt, async_store_opt))) = view_weak.update(cx, |view, cx| {
                let current_bounds = view.time_range.resolve_bounds(Local::now().date_naive());
                if view.monthly_generation != monthly_gen
                    || current_bounds != (start_date, end_date)
                {
                    return None;
                }
                let async_store = view.host.async_review_store.as_ref().and_then(|f| f(cx));
                let sync_store = async_store
                    .is_none()
                    .then(|| (view.host.ledger_store)(cx))
                    .flatten();
                Some((sync_store, async_store))
            }) else {
                return;
            };
            let records = if let Some(async_store) = async_store_opt {
                load_reviews_in_range_async(async_store.as_ref(), start_date, end_date).await
            } else if let Some(store) = store_opt {
                cx.background_executor()
                    .spawn(
                        async move { load_reviews_in_range(store.as_ref(), start_date, end_date) },
                    )
                    .await
            } else {
                Vec::new()
            };
            let _ = view_weak.update(cx, |view, cx| {
                let current_bounds = view.time_range.resolve_bounds(Local::now().date_naive());
                if view.monthly_generation != monthly_gen
                    || current_bounds != (start_date, end_date)
                {
                    return;
                }
                view.monthly_reviews = records;
                view.monthly_reviews_loaded_for = Some((start_date, end_date));
                view.recompute_aggregation_async(false, false, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn recompute_aggregation(&mut self, cx: &mut Context<Self>) {
        self.recompute_aggregation_async(true, false, cx);
    }

    fn recompute_aggregation_async(
        &mut self,
        notify_pet: bool,
        show_skeleton: bool,
        cx: &mut Context<Self>,
    ) {
        self.aggregation_generation += 1;
        let agg_gen = self.aggregation_generation;
        if show_skeleton {
            self.aggregation_loading = true;
            cx.notify();
        }

        let ready = self.ready_repos();
        let scope = self.prefs.branch_scope.clone();
        let use_mailmap = self.prefs.use_mailmap;
        let include_merges = self.prefs.include_merges;
        let empty_stats = Arc::new(HashMap::new());
        let owned_inputs = ready
            .into_iter()
            .filter_map(|(ctx, name)| {
                let scan = self.memory_cache.get_headers_any_fp_arc(
                    &ctx.common_dir,
                    &scope,
                    use_mailmap,
                )?;
                let stats = self
                    .memory_cache
                    .line_stats_arc(&ctx.common_dir)
                    .unwrap_or_else(|| Arc::clone(&empty_stats));
                Some((ctx.common_dir, ctx.work_dir, name, scan, stats))
            })
            .collect::<Vec<_>>();

        let alias_groups = self.prefs.author_alias_groups.clone();
        let self_emails = self.self_emails.clone();
        let dimension = self.dimension;
        let time_range = self.time_range;
        let metric = self.metric;
        let week_start = self.prefs.week_start;
        let date_basis = self.prefs.date_basis;
        let large_commit_threshold = self.prefs.large_commit_threshold;
        let selected_repos = self.selected_repos.clone();
        let selected_authors = match dimension {
            ActivityDimension::Author if !self.selected_authors.is_empty() => {
                Some(self.selected_authors.clone())
            }
            _ => None,
        };
        let selected_date = self.selected_date;
        let today = Local::now().date_naive();
        let compute_monthly = dimension == ActivityDimension::MonthlyReport;
        let monthly_reviews = if compute_monthly {
            self.monthly_reviews.clone()
        } else {
            Vec::new()
        };
        let compute_pet = notify_pet && self.host.on_pet_activity_summary.is_some();

        let view_weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            // Defer resolving repo IDs via host callbacks (`GitHunk`) to the spawned
            // foreground task so callers inside `&mut GitHunk` never trigger a
            // re-entrant `entity.read(cx)`.
            let selected_repo_ids = if let Some(selected_dirs) = selected_repos.as_ref() {
                let Ok(Some(ids)) = view_weak.update(cx, |view, cx| {
                    if view.aggregation_generation != agg_gen {
                        return None;
                    }
                    Some(
                        owned_inputs
                            .iter()
                            .filter(|(common_dir, _, _, _, _)| selected_dirs.contains(common_dir))
                            .filter_map(|(_, work_dir, _, _, _)| {
                                (view.host.resolve_repo_id_for_path)(work_dir, cx)
                            })
                            .collect::<HashSet<_>>(),
                    )
                }) else {
                    return;
                };
                Some(ids)
            } else {
                None
            };
            let output = cx
                .background_executor()
                .spawn(async move {
                    let resolver = AuthorIdentityResolver::new(&alias_groups, &self_emails);
                    let me_canonical_ids = resolver.me_canonical_ids();
                    let mut repo_commit_counts = HashMap::with_capacity(owned_inputs.len());
                    for (common_dir, _, _, scan, _) in &owned_inputs {
                        let count = if include_merges {
                            scan.commits.len() as u64
                        } else {
                            scan.commits.iter().filter(|c| !c.is_merge).count() as u64
                        };
                        repo_commit_counts.insert(common_dir.clone(), count);
                    }
                    let inputs = owned_inputs
                        .iter()
                        .map(|(common_dir, work_dir, display_name, scan, line_stats)| {
                            RepoActivityInput {
                                common_dir: common_dir.as_path(),
                                work_dir: work_dir.as_path(),
                                display_name: display_name.as_str(),
                                scan: scan.as_ref(),
                                line_stats: line_stats.as_ref(),
                            }
                        })
                        .collect::<Vec<_>>();
                    let has_inputs = !inputs.is_empty();
                    let agg = aggregate_activity(
                        &inputs,
                        &resolver,
                        &ActivityFilter {
                            dimension,
                            time_range,
                            metric,
                            week_start,
                            date_basis,
                            include_merges,
                            selected_repos: selected_repos.clone(),
                            selected_authors,
                            selected_date,
                            today,
                        },
                    );
                    let monthly_report = compute_monthly.then(|| {
                        let (start_date, end_date) = time_range.resolve_bounds(today);
                        build_monthly_report(
                            &inputs,
                            &monthly_reviews,
                            &resolver,
                            &MonthlyReportFilter {
                                start_date,
                                end_date,
                                include_merges,
                                date_basis,
                                large_commit_threshold,
                                selected_repos,
                                selected_repo_ids,
                            },
                        )
                    });
                    let pet_summary = compute_pet
                        .then(|| build_pet_activity_summary(&inputs, &resolver, date_basis, None));
                    (
                        agg,
                        repo_commit_counts,
                        me_canonical_ids,
                        monthly_report,
                        pet_summary,
                        has_inputs,
                    )
                })
                .await;

            let _ = view_weak.update(cx, |view, cx| {
                if view.aggregation_generation != agg_gen {
                    return;
                }
                let (
                    agg,
                    repo_commit_counts,
                    me_canonical_ids,
                    monthly_report,
                    pet_summary,
                    has_inputs,
                ) = output;
                view.repo_commit_counts = repo_commit_counts;
                view.me_canonical_ids = me_canonical_ids;
                let needs_backfill = !agg.line_stats_complete
                    && matches!(view.scan_progress.phase, ScanPhase::Ready)
                    && has_inputs;
                view.aggregation = Some(Arc::new(agg));
                view.aggregation_loading = false;

                if let Some(report) = monthly_report {
                    view.monthly_report = report;
                    view.monthly_report_dirty = false;
                    view.sync_report_table(cx);
                } else {
                    view.monthly_report_dirty = true;
                }

                if let Some(summary) = pet_summary
                    && let Some(on_pet_summary) = &view.host.on_pet_activity_summary
                {
                    on_pet_summary(summary, cx);
                }

                if needs_backfill {
                    let since = view.active_window_since_ts();
                    view.start_line_stats_backfill(since, cx);
                }

                if let Some(date) = view.selected_date {
                    view.load_day_details_for(date, cx);
                } else {
                    view.day_details.clear();
                    view.day_detail_loading = false;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn sync_report_table(&mut self, cx: &mut Context<Self>) {
        let rows = self.monthly_report.rows.clone();
        let widths = self.report_column_widths;
        let selected_member = self.selected_monthly_member.clone();
        let labels = self.labels.clone();
        self.report_table.update(cx, |state, cx| {
            state
                .delegate_mut()
                .sync(rows, widths, selected_member.as_deref(), labels);
            state.refresh(cx);
            if let Some(id) = selected_member.as_deref() {
                if let Some(ix) = state.delegate().row_index_of(id) {
                    state.set_selected_row(ix, cx);
                } else {
                    state.clear_selection(cx);
                }
            } else {
                state.clear_selection(cx);
            }
        });
    }

    fn load_day_details_for(&mut self, date: NaiveDate, cx: &mut Context<Self>) {
        let ready = self.ready_repos();
        let resolver = self.identity_resolver();
        let empty_stats = HashMap::new();
        let scope = &self.prefs.branch_scope;
        let use_mailmap = self.prefs.use_mailmap;
        let mut owned_inputs = Vec::new();
        for (ctx, name) in &ready {
            if let Some(scan) =
                self.memory_cache
                    .get_headers_any_fp(&ctx.common_dir, scope, use_mailmap)
            {
                let stats = self
                    .memory_cache
                    .line_stats_for(&ctx.common_dir)
                    .unwrap_or(&empty_stats);
                owned_inputs.push((
                    ctx.common_dir.as_path(),
                    ctx.work_dir.as_path(),
                    name.as_str(),
                    scan,
                    stats,
                ));
            }
        }
        let inputs: Vec<RepoActivityInput<'_>> = owned_inputs
            .into_iter()
            .map(
                |(common_dir, work_dir, display_name, scan, line_stats)| RepoActivityInput {
                    common_dir,
                    work_dir,
                    display_name,
                    scan,
                    line_stats,
                },
            )
            .collect();
        let selected_repos_filter = self.selected_repos.clone();
        let selected_authors_filter = match self.dimension {
            ActivityDimension::Author if !self.selected_authors.is_empty() => {
                Some(self.selected_authors.clone())
            }
            _ => None,
        };
        let today = Local::now().date_naive();
        let refs = collect_day_commits(
            &inputs,
            &resolver,
            &ActivityFilter {
                dimension: self.dimension,
                time_range: self.time_range,
                metric: self.metric,
                week_start: self.prefs.week_start,
                date_basis: self.prefs.date_basis,
                include_merges: self.prefs.include_merges,
                selected_repos: selected_repos_filter,
                selected_authors: selected_authors_filter,
                selected_date: Some(date),
                today,
            },
            date,
        );
        self.day_detail_generation += 1;
        let detail_gen = self.day_detail_generation;
        if refs.is_empty() {
            self.day_details.clear();
            self.day_detail_loading = false;
            return;
        }

        let contexts: HashMap<PathBuf, RepoContext> = self
            .ready_repos()
            .into_iter()
            .map(|(ctx, _)| (ctx.common_dir.clone(), ctx))
            .collect();
        let use_mailmap = self.prefs.use_mailmap;
        self.day_detail_loading = true;
        let view_weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let Ok(Some((backend, async_backend))) = view_weak.update(cx, |view, cx| {
                (view.day_detail_generation == detail_gen && view.selected_date == Some(date)).then(
                    || {
                        (
                            (view.host.activity_backend)(cx),
                            view.host
                                .async_activity_backend
                                .as_ref()
                                .and_then(|f| f(cx)),
                        )
                    },
                )
            }) else {
                return;
            };
            let details = if let Some(async_backend) = async_backend {
                load_day_commit_details_async(async_backend.as_ref(), &contexts, &refs, use_mailmap)
                    .await
            } else {
                cx.background_executor()
                    .spawn(async move {
                        load_day_commit_details(backend.as_ref(), &contexts, &refs, use_mailmap)
                    })
                    .await
            };
            let _ = view_weak.update(cx, |view, cx| {
                if view.day_detail_generation != detail_gen || view.selected_date != Some(date) {
                    return;
                }
                view.day_detail_loading = false;
                view.day_details = details;
                cx.notify();
            });
        })
        .detach();
    }

    fn move_focused_cell(&mut self, d_week: isize, d_day: isize, cx: &mut Context<Self>) {
        let Some(agg) = &self.aggregation else {
            return;
        };
        let weeks = agg.heatmap.weeks.len();
        if weeks == 0 {
            return;
        }
        let (cur_w, cur_d) = self.focused_cell.unwrap_or_else(|| {
            if let Some(sel) = self.selected_date {
                for (w, week) in agg.heatmap.weeks.iter().enumerate() {
                    for (d, cell) in week.iter().enumerate() {
                        if cell.date == sel {
                            return (w, d);
                        }
                    }
                }
            }
            (weeks.saturating_sub(1), 0)
        });
        let next_w = (cur_w as isize + d_week).clamp(0, weeks as isize - 1) as usize;
        let next_d = (cur_d as isize + d_day).clamp(0, 6) as usize;
        self.focused_cell = Some((next_w, next_d));
        cx.notify();
    }

    fn persist_preferences(&self, window: &mut Window, cx: &mut App) {
        (self.host.on_update_preferences)(self.prefs.clone(), window, cx);
    }

    fn render_header(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let view_weak = cx.weak_entity();
        let current_year = Local::now().date_naive().year();
        let mut years = self
            .aggregation
            .as_ref()
            .map(|a| a.available_years.clone())
            .unwrap_or_default();
        if !years.contains(&current_year) {
            years.insert(0, current_year);
        }

        let today = Local::now().date_naive();
        let mut range_presets = Vec::new();
        for (range, label) in [
            (
                ActivityTimeRange::Last12Months,
                self.labels.range_last_12_months.clone(),
            ),
            (
                ActivityTimeRange::Last90Days,
                self.labels.range_last_90_days.clone(),
            ),
            (
                ActivityTimeRange::Last30Days,
                self.labels.range_last_30_days.clone(),
            ),
        ] {
            let (start, end) = range.resolve_bounds(today);
            if let (Some(s), Some(e)) = (naive_to_jiff_date(start), naive_to_jiff_date(end)) {
                range_presets.push(DateRangePreset::range(label, s, e));
            }
        }
        for &year in &years {
            let (start, end) = ActivityTimeRange::Year(year).resolve_bounds(today);
            if let (Some(s), Some(e)) = (naive_to_jiff_date(start), naive_to_jiff_date(end)) {
                range_presets.push(DateRangePreset::range(
                    (self.labels.format_year_label)(year),
                    s,
                    e,
                ));
            }
        }
        let metric_index = match self.metric {
            ActivityMetric::Commits => 0,
            ActivityMetric::Lines => 1,
        };
        let scanning = matches!(
            self.scan_progress.phase,
            ScanPhase::ScanningHeaders | ScanPhase::ScanningLineStats
        );
        let progress_text = match self.scan_progress.phase {
            ScanPhase::ScanningHeaders if self.scan_progress.total_repos > 0 => {
                Some((self.labels.scan_headers_progress)(
                    self.scan_progress.headers_done,
                    self.scan_progress.total_repos,
                ))
            }
            ScanPhase::ScanningLineStats if self.scan_progress.total_repos > 0 => {
                Some((self.labels.scan_stats_progress)(
                    self.scan_progress.stats_done,
                    self.scan_progress.total_repos,
                ))
            }
            _ => None,
        };

        let is_monthly = self.dimension == ActivityDimension::MonthlyReport;
        let options_open = self.options_open;
        let prefs = self.prefs.clone();
        let labels_for_opts = self.labels.clone();

        h_flex()
            .id("activity-header")
            .h_11()
            .flex_shrink_0()
            .px_4()
            .items_center()
            .justify_between()
            .gap_3()
            .bg(colors.sidebar)
            .border_b_1()
            .border_color(colors.border)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(Icon::new(AssetIconName::Activity).size_4().text_color(colors.primary))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child(self.labels.tab_title.clone()),
                    )
                    .when_some(progress_text, |row, text| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(text),
                        )
                    }),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        DatePicker::new(&self.range_picker)
                            .small()
                            .number_of_months(2)
                            .presets(range_presets)
                            .w(rems(14.5)),
                    )
                    .when(!is_monthly, |controls| {
                        let metric_view = view_weak.clone();

                        controls.child(
                            TabBar::new("activity-metric-tabs")
                                .segmented()
                                .small()
                                .selected_index(metric_index)
                                .on_click(move |index, _, cx| {
                                    let next = if *index == 0 {
                                        ActivityMetric::Commits
                                    } else {
                                        ActivityMetric::Lines
                                    };
                                    metric_view
                                        .update(cx, |v, cx| {
                                            v.metric = next;
                                            v.recompute_aggregation(cx);
                                            cx.notify();
                                        })
                                        .ok();
                                })
                                .child(Tab::new().label(self.labels.metric_commits.clone()))
                                .child(Tab::new().label(self.labels.metric_lines.clone())),
                        )
                    })
                    .child(
                        Popover::new("activity-options-popover")
                            .anchor(Anchor::TopRight)
                            .open(options_open)
                            .on_open_change({
                                let view = view_weak.clone();
                                move |open, _, cx| {
                                    view.update(cx, |v, cx| {
                                        v.options_open = *open;
                                        cx.notify();
                                    })
                                    .ok();
                                }
                            })
                            .trigger(
                                Button::new("activity-options-btn")
                                    .icon(Icon::new(AssetIconName::SlidersHorizontal).size_3p5())
                                    .label(self.labels.options.clone())
                                    .outline()
                                    .small()
                                    .selected(options_open)
                                    .toggled(options_open),
                            )
                            .content(move |_, _, _| {
                                let view_scope = view_weak.clone();
                                let view_merges = view_weak.clone();
                                let view_mailmap = view_weak.clone();
                                let view_week = view_weak.clone();
                                let view_basis = view_weak.clone();
                                let view_alias = view_weak.clone();

                                let scope_btn =
                                    |id: &'static str,
                                     label: SharedString,
                                     target: ActivityBranchScope| {
                                        let active = prefs.branch_scope == target;
                                        let view = view_scope.clone();
                                        Button::new(id)
                                            .label(label)
                                            .small()
                                            .w_full()
                                            .justify_start()
                                            .when(active, |b| b.secondary())
                                            .when(!active, |b| b.ghost())
                                            .selected(active)
                                            .toggled(active)
                                            .on_click(move |_, window, cx| {
                                                let next_scope = target.clone();
                                                view.update(cx, |v, cx| {
                                                    v.prefs.branch_scope = next_scope;
                                                    v.persist_preferences(window, cx);
                                                    v.refresh(false, cx);
                                                })
                                                .ok();
                                            })
                                    };

                                v_flex()
                                    .w(rems(18.0))
                                    .p_2()
                                    .gap_2p5()
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                    .text_color(colors.muted_foreground)
                                                    .child(labels_for_opts.branch_scope_label.clone()),
                                            )
                                            .child(scope_btn(
                                                "activity-scope-local",
                                                labels_for_opts.scope_local_and_head.clone(),
                                                ActivityBranchScope::LocalBranchesAndHead,
                                            ))
                                            .child(scope_btn(
                                                "activity-scope-head",
                                                labels_for_opts.scope_head_only.clone(),
                                                ActivityBranchScope::HeadOnly,
                                            ))
                                            .child(scope_btn(
                                                "activity-scope-all",
                                                labels_for_opts.scope_all_refs.clone(),
                                                ActivityBranchScope::AllRefs,
                                            )),
                                    )
                                    .child(div().h_px().bg(colors.border))
                                    .child(
                                        Switch::new("activity-opt-merges")
                                            .small()
                                            .checked(prefs.include_merges)
                                            .label(labels_for_opts.include_merges.clone())
                                            .on_click(move |next, window, cx| {
                                                view_merges
                                                    .update(cx, |v, cx| {
                                                        v.prefs.include_merges = *next;
                                                        v.persist_preferences(window, cx);
                                                        v.recompute_aggregation(cx);
                                                        cx.notify();
                                                    })
                                                    .ok();
                                            }),
                                    )
                                    .child(
                                        Switch::new("activity-opt-mailmap")
                                            .small()
                                            .checked(prefs.use_mailmap)
                                            .label(labels_for_opts.use_mailmap.clone())
                                            .on_click(move |next, window, cx| {
                                                view_mailmap
                                                    .update(cx, |v, cx| {
                                                        v.prefs.use_mailmap = *next;
                                                        v.persist_preferences(window, cx);
                                                        v.refresh(false, cx);
                                                    })
                                                    .ok();
                                            }),
                                    )
                                    .child(div().h_px().bg(colors.border))
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                    .text_color(colors.muted_foreground)
                                                    .child(labels_for_opts.week_start_label.clone()),
                                            )
                                            .child(h_flex().gap_1().children([
                                                {
                                                    let active = prefs.week_start
                                                        == ActivityWeekStart::Sunday;
                                                    let v = view_week.clone();
                                                    Button::new("activity-week-sun")
                                                        .label(labels_for_opts.week_sunday.clone())
                                                        .small()
                                                        .flex_1()
                                                        .when(active, |b| b.secondary())
                                                        .when(!active, |b| b.ghost())
                                                        .selected(active)
                                                        .on_click(move |_, window, cx| {
                                                            v.update(cx, |view, cx| {
                                                                view.prefs.week_start =
                                                                    ActivityWeekStart::Sunday;
                                                                view.persist_preferences(
                                                                    window, cx,
                                                                );
                                                                view.recompute_aggregation(cx);
                                                                cx.notify();
                                                            })
                                                            .ok();
                                                        })
                                                },
                                                {
                                                    let active = prefs.week_start
                                                        == ActivityWeekStart::Monday;
                                                    let v = view_week.clone();
                                                    Button::new("activity-week-mon")
                                                        .label(labels_for_opts.week_monday.clone())
                                                        .small()
                                                        .flex_1()
                                                        .when(active, |b| b.secondary())
                                                        .when(!active, |b| b.ghost())
                                                        .selected(active)
                                                        .on_click(move |_, window, cx| {
                                                            v.update(cx, |view, cx| {
                                                                view.prefs.week_start =
                                                                    ActivityWeekStart::Monday;
                                                                view.persist_preferences(
                                                                    window, cx,
                                                                );
                                                                view.recompute_aggregation(cx);
                                                                cx.notify();
                                                            })
                                                            .ok();
                                                        })
                                                },
                                            ])),
                                    )
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                    .text_color(colors.muted_foreground)
                                                    .child(labels_for_opts.date_basis_label.clone()),
                                            )
                                            .child(h_flex().gap_1().children([
                                                {
                                                    let active = prefs.date_basis
                                                        == ActivityDateBasis::AuthorDate;
                                                    let v = view_basis.clone();
                                                    Button::new("activity-basis-author")
                                                        .label(labels_for_opts.date_author.clone())
                                                        .small()
                                                        .flex_1()
                                                        .when(active, |b| b.secondary())
                                                        .when(!active, |b| b.ghost())
                                                        .selected(active)
                                                        .on_click(move |_, window, cx| {
                                                            v.update(cx, |view, cx| {
                                                                view.prefs.date_basis =
                                                                    ActivityDateBasis::AuthorDate;
                                                                view.persist_preferences(
                                                                    window, cx,
                                                                );
                                                                view.recompute_aggregation(cx);
                                                                cx.notify();
                                                            })
                                                            .ok();
                                                        })
                                                },
                                                {
                                                    let active = prefs.date_basis
                                                        == ActivityDateBasis::CommitterDate;
                                                    let v = view_basis.clone();
                                                    Button::new("activity-basis-commit")
                                                        .label(
                                                            labels_for_opts.date_committer.clone(),
                                                        )
                                                        .small()
                                                        .flex_1()
                                                        .when(active, |b| b.secondary())
                                                        .when(!active, |b| b.ghost())
                                                        .selected(active)
                                                        .on_click(move |_, window, cx| {
                                                            v.update(cx, |view, cx| {
                                                                view.prefs.date_basis =
                                                                    ActivityDateBasis::CommitterDate;
                                                                view.persist_preferences(
                                                                    window, cx,
                                                                );
                                                                view.recompute_aggregation(cx);
                                                                cx.notify();
                                                            })
                                                            .ok();
                                                        })
                                                },
                                            ])),
                                    )
                                    .child(div().h_px().bg(colors.border))
                                    .child(
                                        Button::new("activity-manage-aliases")
                                            .label(labels_for_opts.manage_aliases.clone())
                                            .ghost()
                                            .small()
                                            .w_full()
                                            .justify_start()
                                            .on_click(move |_, window, cx| {
                                                view_alias
                                                    .update(cx, |view, cx| {
                                                        view.options_open = false;
                                                        (view.host.on_open_alias_settings)(
                                                            window, cx,
                                                        );
                                                        cx.notify();
                                                    })
                                                    .ok();
                                            }),
                                    )
                            }),
                    )
                    .child(
                        Button::new("activity-refresh")
                            .ghost()
                            .small()
                            .when(!scanning, |b| {
                                b.icon(Icon::new(AssetIconName::RefreshCw).size_3p5())
                            })
                            .when(scanning, |b| {
                                b.loading(true)
                                    .loading_icon(Icon::new(AssetIconName::RefreshCw).size_3p5())
                            })
                            .tooltip(self.labels.refresh.clone())
                            .accessibility_label(self.labels.refresh.clone())
                            .on_click(cx.listener(|view, _, _, cx| view.refresh(false, cx))),
                    ),
            )
            .into_any_element()
    }

    fn is_initial_loading(&self) -> bool {
        matches!(
            self.scan_progress.phase,
            ScanPhase::ScanningHeaders | ScanPhase::ScanningLineStats
        ) && self.aggregation.is_none()
    }

    fn render_loading_skeleton(&self, cx: &Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let kpi_cards = (0..4).map(|_| {
            v_flex()
                .flex_1()
                .min_w_0()
                .p_3()
                .gap_2()
                .rounded_lg()
                .bg(colors.background)
                .border_1()
                .border_color(colors.border)
                .child(Skeleton::new().w(rems(5.0)).h_3().rounded_sm().secondary())
                .child(Skeleton::new().w(rems(7.5)).h_6().rounded_sm().secondary())
                .child(Skeleton::new().w(rems(9.0)).h_3().rounded_sm().secondary())
        });
        let leaderboard_rows = (0..6).map(|_| {
            h_flex()
                .items_center()
                .justify_between()
                .gap_2()
                .py_1()
                .child(
                    v_flex()
                        .flex_1()
                        .gap_1()
                        .child(Skeleton::new().w(rems(8.0)).h_3().rounded_sm().secondary())
                        .child(
                            Skeleton::new()
                                .w(rems(11.0))
                                .h_2p5()
                                .rounded_sm()
                                .secondary(),
                        ),
                )
                .child(Skeleton::new().size_5().rounded_sm().secondary())
        });
        div()
            .id("activity-loading-skeleton")
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .child(
                v_flex()
                    .id("activity-skeleton-scroll")
                    .size_full()
                    .overflow_y_scrollbar()
                    .p_4()
                    .gap_4()
                    .child(h_flex().gap_3().children(kpi_cards))
                    .child(
                        v_flex()
                            .p_3()
                            .gap_3()
                            .rounded_lg()
                            .bg(colors.background)
                            .border_1()
                            .border_color(colors.border)
                            .child(
                                h_flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        Skeleton::new().w(rems(7.0)).h_4().rounded_sm().secondary(),
                                    )
                                    .child(
                                        Skeleton::new()
                                            .w(rems(10.0))
                                            .h_3()
                                            .rounded_sm()
                                            .secondary(),
                                    ),
                            )
                            .child(
                                Skeleton::new()
                                    .w_full()
                                    .h(rems(8.5))
                                    .rounded_md()
                                    .secondary(),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_start()
                            .gap_4()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .p_3()
                                    .gap_3()
                                    .rounded_lg()
                                    .bg(colors.background)
                                    .border_1()
                                    .border_color(colors.border)
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                Skeleton::new()
                                                    .w(rems(6.5))
                                                    .h_4()
                                                    .rounded_sm()
                                                    .secondary(),
                                            )
                                            .child(
                                                Skeleton::new()
                                                    .w(rems(12.0))
                                                    .h_6()
                                                    .rounded_sm()
                                                    .secondary(),
                                            ),
                                    )
                                    .child(
                                        Skeleton::new()
                                            .w_full()
                                            .h(rems(12.0))
                                            .rounded_md()
                                            .secondary(),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .w(rems(22.0))
                                    .flex_shrink_0()
                                    .p_3()
                                    .gap_2p5()
                                    .rounded_lg()
                                    .bg(colors.background)
                                    .border_1()
                                    .border_color(colors.border)
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                Skeleton::new()
                                                    .w(rems(7.0))
                                                    .h_4()
                                                    .rounded_sm()
                                                    .secondary(),
                                            )
                                            .child(
                                                Skeleton::new()
                                                    .w(rems(4.5))
                                                    .h_5()
                                                    .rounded_sm()
                                                    .secondary(),
                                            ),
                                    )
                                    .children(leaderboard_rows),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_activity_main(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        if self.is_initial_loading() || self.aggregation_loading {
            return self.render_loading_skeleton(cx);
        }
        let ready_repos = self.ready_repos();
        if ready_repos.is_empty() && !matches!(self.scan_progress.phase, ScanPhase::ScanningHeaders)
        {
            return v_flex()
                .id("activity-empty-repos")
                .size_full()
                .items_center()
                .justify_center()
                .gap_2()
                .p_8()
                .child(
                    Icon::new(AssetIconName::FolderGit2)
                        .size_8()
                        .text_color(colors.muted_foreground),
                )
                .child(
                    div()
                        .text_base()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(self.labels.empty_repos_title.clone()),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(colors.muted_foreground)
                        .child(self.labels.empty_repos_description.clone()),
                )
                .into_any_element();
        }

        if self.dimension == ActivityDimension::MonthlyReport {
            let scope_label = match &self.selected_repos {
                Some(set) => (self.labels.format_repos_count)(set.len()),
                None => self.labels.nav_all_repos.to_string(),
            };
            let view_member = cx.weak_entity();
            let view_tab = cx.weak_entity();
            let view_delete = cx.weak_entity();
            let on_reveal = Rc::clone(&self.host.on_reveal_commit);
            let on_review_target = Rc::clone(&self.host.on_open_review_target);
            let on_toast_for_delete = Rc::clone(&self.host.on_notify_toast);
            let deleted_msg = self.labels.monthly_review_deleted.to_string();
            let on_export = Rc::clone(&self.host.on_export_file);
            let on_preview_md = Rc::clone(&self.host.on_preview_markdown);
            let on_toast = Rc::clone(&self.host.on_notify_toast);

            return div()
                .id("activity-monthly-scroll")
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_y_scrollbar()
                .p_4()
                .child(render_monthly_report(
                    MonthlyReportProps {
                        report: &self.monthly_report,
                        table_state: &self.report_table,
                        scope_label: &scope_label,
                        selected_member: self.selected_monthly_member.as_deref(),
                        detail_tab: self.monthly_detail_tab,
                        labels: &self.labels,
                    },
                    MonthlyReportCallbacks {
                        on_select_member: Rc::new(move |member, _, cx| {
                            view_member
                                .update(cx, |v, cx| {
                                    v.selected_monthly_member = member.clone();
                                    v.monthly_detail_tab = 0;
                                    v.report_table.update(cx, |state, cx| {
                                        state.delegate_mut().set_selected_member(member.as_deref());
                                        if let Some(id) = member.as_deref() {
                                            if let Some(ix) = state.delegate().row_index_of(id) {
                                                state.set_selected_row(ix, cx);
                                            }
                                        } else {
                                            state.clear_selection(cx);
                                        }
                                    });
                                    cx.notify();
                                })
                                .ok();
                        }),
                        on_select_detail_tab: Rc::new(move |tab_ix, _, cx| {
                            view_tab
                                .update(cx, |v, cx| {
                                    v.monthly_detail_tab = tab_ix;
                                    cx.notify();
                                })
                                .ok();
                        }),
                        on_reveal_commit: on_reveal,
                        on_open_review_target: on_review_target,
                        on_delete_review_record: Rc::new(move |id, created_at, window, cx| {
                            let deleted_msg = deleted_msg.clone();
                            let on_toast = Rc::clone(&on_toast_for_delete);
                            let async_store = view_delete
                                .read_with(cx, |v, cx| {
                                    v.host.async_review_store.as_ref().and_then(|f| f(cx))
                                })
                                .ok()
                                .flatten();
                            if let Some(async_store) = async_store {
                                let view = view_delete.clone();
                                let window_handle = window.window_handle();
                                cx.spawn(async move |cx| {
                                    let ok = async_store
                                        .delete_record(id.clone(), created_at)
                                        .await
                                        .unwrap_or(false);
                                    if ok {
                                        let _ = window_handle.update(cx, |_, window, cx| {
                                            let _ = view.update(cx, |v, cx| {
                                                v.monthly_reviews.retain(|r| r.id != id);
                                                v.recompute_aggregation_async(false, false, cx);
                                                cx.notify();
                                            });
                                            on_toast(deleted_msg, window, cx);
                                        });
                                    }
                                })
                                .detach();
                            } else if cfg!(test) {
                                let deleted = view_delete
                                    .update(cx, |v, cx| {
                                        let Some(store) = (v.host.ledger_store)(cx) else {
                                            return false;
                                        };
                                        let ok =
                                            store.delete_record(&id, created_at).unwrap_or(false);
                                        if ok {
                                            v.monthly_reviews.retain(|r| r.id != id);
                                            v.recompute_aggregation_async(false, false, cx);
                                            cx.notify();
                                        }
                                        ok
                                    })
                                    .unwrap_or(false);
                                if deleted {
                                    on_toast(deleted_msg, window, cx);
                                }
                            } else {
                                let Some(store) = view_delete
                                    .read_with(cx, |v, cx| (v.host.ledger_store)(cx))
                                    .ok()
                                    .flatten()
                                else {
                                    return;
                                };
                                let view = view_delete.clone();
                                let window_handle = window.window_handle();
                                cx.spawn(async move |cx| {
                                    let id_bg = id.clone();
                                    let ok = cx
                                        .background_executor()
                                        .spawn(async move {
                                            store.delete_record(&id_bg, created_at).unwrap_or(false)
                                        })
                                        .await;
                                    if ok {
                                        let _ = window_handle.update(cx, |_, window, cx| {
                                            let _ = view.update(cx, |v, cx| {
                                                v.monthly_reviews.retain(|r| r.id != id);
                                                v.recompute_aggregation_async(false, false, cx);
                                                cx.notify();
                                            });
                                            on_toast(deleted_msg, window, cx);
                                        });
                                    }
                                })
                                .detach();
                            }
                        }),
                        on_export_file: on_export,
                        on_preview_markdown: on_preview_md,
                        on_notify_toast: on_toast,
                        resolve_review_repo_name: Rc::clone(&self.host.resolve_review_repo_name),
                        format_review_markdown: Rc::clone(&self.host.format_review_markdown),
                        format_review_markdown_async: self
                            .host
                            .format_review_markdown_async
                            .clone(),
                    },
                    cx,
                ))
                .into_any_element();
        }

        let Some(agg) = self.aggregation.clone() else {
            return div().into_any_element();
        };

        let view_weak = cx.weak_entity();
        let grid_arc = Arc::clone(&agg.heatmap);
        let hover_popover = self.hovered_cell.and_then(|info| {
            agg.heatmap
                .weeks
                .get(info.week_ix)
                .and_then(|week| week.get(info.day_ix))
                .map(|cell| {
                    render_heatmap_hover_popover(
                        cell,
                        info.anchor,
                        window,
                        self.metric,
                        &self.labels,
                        cx,
                    )
                })
        });

        let pet_growth_card = self.pet_growth_card.clone();
        let kpi_strip = self.render_kpi_strip(&agg, cx);
        let heatmap_card = self.render_heatmap_card(&agg, grid_arc, cx);
        let analytics_card = render_analytics_charts(
            &agg,
            self.metric,
            self.active_chart_tab,
            Rc::new({
                let view = view_weak.clone();
                move |tab_ix, _, cx| {
                    view.update(cx, |v, cx| {
                        v.active_chart_tab = tab_ix;
                        cx.notify();
                    })
                    .ok();
                }
            }),
            &self.labels,
            cx,
        );
        let leaderboard_card = self.render_leaderboard_card(&agg, cx);
        let day_drawer = self
            .selected_date
            .map(|date| self.render_day_drawer(date, cx));

        div()
            .id("activity-main-pane")
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .child(
                v_flex()
                    .id("activity-main-scroll")
                    .size_full()
                    .overflow_y_scrollbar()
                    .p_4()
                    .gap_4()
                    .when_some(pet_growth_card, |col, card| col.child(card))
                    .child(kpi_strip)
                    .child(heatmap_card)
                    .when(agg.total_commits == 0, |col| {
                        col.child(
                            v_flex()
                                .id("activity-empty-commits")
                                .p_5()
                                .items_center()
                                .gap_1()
                                .rounded_lg()
                                .border_1()
                                .border_color(colors.border)
                                .bg(colors.background)
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .child(self.labels.empty_commits_title.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(self.labels.empty_commits_description.clone()),
                                ),
                        )
                    })
                    .child(
                        h_flex()
                            .items_start()
                            .gap_4()
                            .child(div().flex_1().min_w_0().child(analytics_card))
                            .child(div().w(rems(22.0)).flex_shrink_0().child(leaderboard_card)),
                    )
                    .when_some(day_drawer, |col, drawer| col.child(drawer)),
            )
            .when_some(hover_popover, |this, pop| this.child(pop))
            .into_any_element()
    }

    fn render_kpi_strip(&self, agg: &AggregatedActivity, cx: &Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let view_peak = cx.weak_entity();
        let active_pct = if agg.elapsed_days > 0 {
            format!(
                "{} / {} ({}%)",
                agg.active_days,
                agg.elapsed_days,
                (u64::from(agg.active_days) * 100) / u64::from(agg.elapsed_days)
            )
        } else {
            agg.active_days.to_string()
        };
        let lines_sub = if agg.line_stats_complete {
            format!("+{} / -{}", agg.total_insertions, agg.total_deletions)
        } else {
            format!(
                "+{} / -{} · {}",
                agg.total_insertions, agg.total_deletions, self.labels.line_stats_partial_hint
            )
        };
        let streak_sub = format!(
            "{}: {}",
            self.labels.kpi_longest_streak,
            (self.labels.format_streak_days)(agg.streaks.longest_days)
        );
        let peak_val = agg
            .peak_day
            .map(|(d, count)| format!("{} ({count})", d.format("%Y-%m-%d")))
            .unwrap_or_else(|| self.labels.kpi_none.to_string());
        let peak_date = agg.peak_day.map(|(d, _)| d);

        h_flex()
            .id("activity-kpi-strip")
            .gap_3()
            .items_stretch()
            .child(self.metric_card(
                "activity-kpi-commits",
                self.labels.kpi_total_commits.clone(),
                agg.total_commits.to_string(),
                Some(lines_sub),
                None,
                cx,
            ))
            .child(self.metric_card(
                "activity-kpi-active-days",
                self.labels.kpi_active_days.clone(),
                active_pct,
                None,
                None,
                cx,
            ))
            .child(self.metric_card(
                "activity-kpi-streak",
                self.labels.kpi_current_streak.clone(),
                (self.labels.format_streak_days)(agg.streaks.current_days),
                Some(streak_sub),
                None,
                cx,
            ))
            .child(
                v_flex()
                    .id("activity-kpi-peak")
                    .flex_1()
                    .min_w_0()
                    .p_3()
                    .gap_1()
                    .rounded_lg()
                    .bg(colors.background)
                    .border_1()
                    .border_color(colors.border)
                    .when(peak_date.is_some(), |card| {
                        let date = peak_date.unwrap();
                        card.cursor_pointer()
                            .hover(|s| s.bg(colors.list_hover))
                            .on_click(move |_, _, cx| {
                                view_peak
                                    .update(cx, |v, cx| {
                                        v.selected_date = Some(date);
                                        v.load_day_details_for(date, cx);
                                        cx.notify();
                                    })
                                    .ok();
                            })
                    })
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(
                                Icon::new(AssetIconName::Flame)
                                    .size_3()
                                    .text_color(colors.warning),
                            )
                            .child(self.labels.kpi_peak_day.clone()),
                    )
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .truncate()
                            .child(peak_val),
                    ),
            )
            .into_any_element()
    }

    fn metric_card(
        &self,
        id: &'static str,
        label: SharedString,
        value: String,
        subtitle: Option<String>,
        icon: Option<AssetIconName>,
        cx: &App,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        v_flex()
            .id(id)
            .flex_1()
            .min_w_0()
            .p_3()
            .gap_1()
            .rounded_lg()
            .bg(colors.background)
            .border_1()
            .border_color(colors.border)
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .when_some(icon, |row, name| row.child(Icon::new(name).size_3()))
                    .child(label),
            )
            .child(
                div()
                    .text_lg()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .truncate()
                    .child(value),
            )
            .when_some(subtitle, |col, sub| {
                col.child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .truncate()
                        .child(sub),
                )
            })
            .into_any_element()
    }

    fn render_heatmap_card(
        &self,
        agg: &AggregatedActivity,
        grid: Arc<crate::model::HeatmapGrid>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let view_hover = cx.weak_entity();
        let view_select = cx.weak_entity();
        let focused_cell = self.focused_cell;
        let hovered_cell = self.hovered_cell.map(|h| (h.week_ix, h.day_ix));

        v_flex()
            .id("activity-heatmap-card")
            .track_focus(&self.heatmap_focus_handle)
            .key_context("ActivityHeatmap")
            .on_action(cx.listener(|view, _: &HeatmapLeft, _, cx| {
                view.move_focused_cell(-1, 0, cx);
            }))
            .on_action(cx.listener(|view, _: &HeatmapRight, _, cx| {
                view.move_focused_cell(1, 0, cx);
            }))
            .on_action(cx.listener(|view, _: &HeatmapUp, _, cx| {
                view.move_focused_cell(0, -1, cx);
            }))
            .on_action(cx.listener(|view, _: &HeatmapDown, _, cx| {
                view.move_focused_cell(0, 1, cx);
            }))
            .on_action(cx.listener(|view, _: &HeatmapHome, _, cx| {
                view.focused_cell = Some((0, 0));
                cx.notify();
            }))
            .on_action(cx.listener(|view, _: &HeatmapEnd, _, cx| {
                if let Some(agg) = &view.aggregation
                    && !agg.heatmap.weeks.is_empty()
                {
                    view.focused_cell = Some((agg.heatmap.weeks.len() - 1, 6));
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|view, _: &HeatmapSelect, _, cx| {
                if let Some((w, d)) = view.focused_cell
                    && let Some(agg) = &view.aggregation
                    && let Some(cell) = agg.heatmap.weeks.get(w).and_then(|wk| wk.get(d))
                    && cell.kind == crate::model::HeatmapCellKind::InRange
                {
                    let next = if view.selected_date == Some(cell.date) {
                        None
                    } else {
                        Some(cell.date)
                    };
                    view.selected_date = next;
                    if let Some(date) = next {
                        view.load_day_details_for(date, cx);
                    } else {
                        view.day_details.clear();
                    }
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|view, _: &HeatmapClear, _, cx| {
                view.selected_date = None;
                view.focused_cell = None;
                view.day_details.clear();
                cx.notify();
            }))
            .p_3()
            .gap_2p5()
            .rounded_lg()
            .bg(colors.background)
            .border_1()
            .border_color(colors.border)
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child(self.labels.heatmap_title.clone()),
                    )
                    .child(render_heatmap_legend(
                        agg.heatmap.thresholds,
                        self.metric,
                        &self.labels,
                        cx,
                    )),
            )
            .child(
                div()
                    .id("activity-heatmap-scroll")
                    .w_full()
                    .overflow_x_scroll()
                    .child(ActivityHeatmap::new(
                        "activity-heatmap-grid",
                        grid,
                        self.selected_date,
                        focused_cell,
                        hovered_cell,
                        self.labels.month_names.clone(),
                        self.labels.weekday_short.clone(),
                        Rc::new(move |info, _, cx| {
                            view_hover
                                .update(cx, |v, cx| {
                                    v.hovered_cell = info;
                                    cx.notify();
                                })
                                .ok();
                        }),
                        Rc::new(move |next_date, _, cx| {
                            view_select
                                .update(cx, |v, cx| {
                                    v.selected_date = next_date;
                                    if let Some(date) = next_date {
                                        v.load_day_details_for(date, cx);
                                    } else {
                                        v.day_details.clear();
                                    }
                                    cx.notify();
                                })
                                .ok();
                        }),
                    )),
            )
            .into_any_element()
    }

    fn single_selected_repo(&self) -> Option<PathBuf> {
        match &self.selected_repos {
            Some(set) if set.len() == 1 => set.iter().next().cloned(),
            None => {
                let ready = self.ready_repos();
                (ready.len() == 1).then(|| ready[0].0.common_dir.clone())
            }
            _ => None,
        }
    }

    fn render_leaderboard_card(&self, agg: &AggregatedActivity, cx: &Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let single_repo = (self.dimension != ActivityDimension::Author)
            .then(|| self.single_selected_repo())
            .flatten();
        let show_authors = single_repo.is_some();
        let title = if show_authors {
            self.labels.leaderboard_authors.clone()
        } else {
            self.labels.leaderboard_repos.clone()
        };

        let sort_label = match self.leaderboard_sort {
            ActivityLeaderboardSort::Commits => self.labels.sort_commits.clone(),
            ActivityLeaderboardSort::Insertions => self.labels.sort_insertions.clone(),
            ActivityLeaderboardSort::TotalLines => self.labels.sort_total_lines.clone(),
            ActivityLeaderboardSort::ActiveDays => self.labels.sort_active_days.clone(),
        };
        let sort_labels = self.labels.clone();
        let current_sort = self.leaderboard_sort;
        let view_sort = cx.weak_entity();

        let agg_ptr = std::ptr::from_ref(agg) as usize;
        let agg_gen = self.aggregation_generation;
        {
            let mut cache = self.leaderboard_cache.borrow_mut();
            let valid = cache.as_ref().is_some_and(|c| {
                c.agg_ptr == agg_ptr
                    && c.agg_generation == agg_gen
                    && c.sort == current_sort
                    && c.show_authors == show_authors
            });
            if !valid {
                let (authors, repos) = if show_authors {
                    let mut items = agg.author_ranks.clone();
                    items.sort_by_key(|item| {
                        std::cmp::Reverse(match current_sort {
                            ActivityLeaderboardSort::Commits => item.commit_count,
                            ActivityLeaderboardSort::Insertions => item.insertions,
                            ActivityLeaderboardSort::TotalLines => {
                                item.insertions.saturating_add(item.deletions)
                            }
                            ActivityLeaderboardSort::ActiveDays => u64::from(item.active_days),
                        })
                    });
                    items.truncate(20);
                    (items, Vec::new())
                } else {
                    let mut items = agg.repo_ranks.clone();
                    items.sort_by_key(|item| {
                        std::cmp::Reverse(match current_sort {
                            ActivityLeaderboardSort::Commits => item.commit_count,
                            ActivityLeaderboardSort::Insertions => item.insertions,
                            ActivityLeaderboardSort::TotalLines => {
                                item.insertions.saturating_add(item.deletions)
                            }
                            ActivityLeaderboardSort::ActiveDays => u64::from(item.active_days),
                        })
                    });
                    items.truncate(20);
                    (Vec::new(), items)
                };
                *cache = Some(CachedLeaderboard {
                    agg_ptr,
                    agg_generation: agg_gen,
                    sort: current_sort,
                    show_authors,
                    authors,
                    repos,
                });
            }
        }
        let cache_borrow = self.leaderboard_cache.borrow();
        let cached = cache_borrow.as_ref().expect("leaderboard cache populated");

        let rows: Vec<AnyElement> = if show_authors {
            let active_work_dir = single_repo.as_ref().and_then(|dir| {
                self.ready_repos()
                    .into_iter()
                    .find(|(ctx, _)| &ctx.common_dir == dir)
                    .map(|(ctx, _)| ctx.work_dir)
            });

            cached
                .authors
                .iter()
                .map(|author| {
                    let view_drill = cx.weak_entity();
                    let id = author.canonical_id.clone();
                    let id_for_click = id.clone();
                    let emails = author.emails.clone();
                    let work_dir = active_work_dir.clone();
                    let on_filter = Rc::clone(&self.host.on_filter_author_in_repo);
                    let filter_tip = self.labels.filter_in_graph.clone();

                    h_flex()
                        .id(ElementId::Name(format!("activity-rank-author:{id}").into()))
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2()
                        .py_1p5()
                        .rounded_sm()
                        .cursor_pointer()
                        .hover(|s| s.bg(colors.list_hover))
                        .on_click(move |_, _, cx| {
                            view_drill
                                .update(cx, |v, cx| {
                                    v.dimension = ActivityDimension::Author;
                                    v.selected_authors.clear();
                                    v.selected_authors.insert(id_for_click.clone());
                                    v.recompute_aggregation(cx);
                                    cx.notify();
                                })
                                .ok();
                        })
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                .truncate()
                                                .child(author.display_name.clone()),
                                        )
                                        .when(author.is_me, |row| {
                                            row.child(
                                                Tag::primary()
                                                    .small()
                                                    .child(self.labels.me_chip.clone()),
                                            )
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child((self.labels.format_commits_count)(
                                            author.commit_count,
                                        ))
                                        .child(format!(
                                            "+{} / -{}",
                                            author.insertions, author.deletions
                                        )),
                                ),
                        )
                        .when_some(work_dir.filter(|_| !emails.is_empty()), |row, wd| {
                            row.child(
                                Button::new(ElementId::Name(
                                    format!("activity-filter-graph:{id}").into(),
                                ))
                                .icon(Icon::new(AssetIconName::ListFilter).size_3p5())
                                .ghost()
                                .small()
                                .tooltip(filter_tip.clone())
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    on_filter(wd.clone(), emails.clone(), window, cx);
                                }),
                            )
                        })
                        .into_any_element()
                })
                .collect()
        } else {
            cached
                .repos
                .iter()
                .map(|repo| {
                    let view_drill = cx.weak_entity();
                    let common_dir = repo.common_dir.clone();
                    let work_dir = repo.work_dir.clone();
                    let on_open = Rc::clone(&self.host.on_open_repo);
                    let open_tip = self.labels.open_repo_action.clone();
                    let id_key = common_dir.display().to_string();

                    h_flex()
                        .id(ElementId::Name(
                            format!("activity-rank-repo:{id_key}").into(),
                        ))
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2()
                        .py_1p5()
                        .rounded_sm()
                        .cursor_pointer()
                        .hover(|s| s.bg(colors.list_hover))
                        .on_click(move |_, _, cx| {
                            view_drill
                                .update(cx, |v, cx| {
                                    v.dimension = ActivityDimension::AllRepositories;
                                    v.selected_repos =
                                        Some(std::iter::once(common_dir.clone()).collect());
                                    v.recompute_aggregation(cx);
                                    cx.notify();
                                })
                                .ok();
                        })
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .truncate()
                                        .child(repo.display_name.clone()),
                                )
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child((self.labels.format_commits_count)(
                                            repo.commit_count,
                                        ))
                                        .child(format!(
                                            "+{} / -{}",
                                            repo.insertions, repo.deletions
                                        )),
                                ),
                        )
                        .child(
                            Button::new(ElementId::Name(
                                format!("activity-open-repo:{id_key}").into(),
                            ))
                            .icon(Icon::new(AssetIconName::ArrowUpRight).size_3p5())
                            .ghost()
                            .small()
                            .tooltip(open_tip)
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                on_open(work_dir.clone(), window, cx);
                            }),
                        )
                        .into_any_element()
                })
                .collect()
        };

        v_flex()
            .id("activity-leaderboard-card")
            .gap_2p5()
            .p_3()
            .rounded_lg()
            .bg(colors.background)
            .border_1()
            .border_color(colors.border)
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        DropdownButton::new("activity-leaderboard-sort")
                            .ghost()
                            .small()
                            .button(Button::new("activity-sort-btn").label(sort_label))
                            .dropdown_menu(move |mut menu, _, _| {
                                for (mode, label) in [
                                    (
                                        ActivityLeaderboardSort::Commits,
                                        sort_labels.sort_commits.to_string(),
                                    ),
                                    (
                                        ActivityLeaderboardSort::Insertions,
                                        sort_labels.sort_insertions.to_string(),
                                    ),
                                    (
                                        ActivityLeaderboardSort::TotalLines,
                                        sort_labels.sort_total_lines.to_string(),
                                    ),
                                    (
                                        ActivityLeaderboardSort::ActiveDays,
                                        sort_labels.sort_active_days.to_string(),
                                    ),
                                ] {
                                    let view = view_sort.clone();
                                    menu = menu.item(
                                        PopupMenuItem::new(label)
                                            .checked(current_sort == mode)
                                            .on_click(move |_, _, cx| {
                                                view.update(cx, |v, cx| {
                                                    v.leaderboard_sort = mode;
                                                    cx.notify();
                                                })
                                                .ok();
                                            }),
                                    );
                                }
                                menu
                            }),
                    ),
            )
            .child(
                div()
                    .id("activity-leaderboard-list")
                    .w_full()
                    .max_h(rems(13.0))
                    .overflow_y_scrollbar()
                    .child(v_flex().w_full().pr_2().gap_0p5().children(rows)),
            )
            .into_any_element()
    }

    fn render_day_drawer(&self, date: NaiveDate, cx: &Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let view_close = cx.weak_entity();
        let on_reveal = Rc::clone(&self.host.on_reveal_commit);

        let body: AnyElement = if self.day_detail_loading && self.day_details.is_empty() {
            div()
                .py_3()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(self.labels.day_commits_loading.clone())
                .into_any_element()
        } else if self.day_details.is_empty() {
            div()
                .py_3()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(self.labels.day_commits_empty.clone())
                .into_any_element()
        } else {
            v_flex()
                .gap_1()
                .children(self.day_details.iter().map(|item| {
                    let hex = oid_hex(&item.detail.oid);
                    let short = hex.chars().take(7).collect::<String>();
                    let wd = item.repo_work_dir.clone();
                    let oid = item.detail.oid;
                    let on_reveal = Rc::clone(&on_reveal);

                    h_flex()
                        .id(ElementId::Name(format!("activity-day-commit:{hex}").into()))
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_2p5()
                        .py_1p5()
                        .rounded_sm()
                        .cursor_pointer()
                        .hover(|s| s.bg(colors.list_hover))
                        .on_click(move |_, window, cx| on_reveal(wd.clone(), oid, window, cx))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap_2()
                                .child(Tag::secondary().small().child(short))
                                .child(Tag::secondary().small().child(item.repo_name.clone()))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .truncate()
                                        .child(item.detail.subject.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(item.detail.author_name.clone()),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .gap_2()
                                .text_xs()
                                .child(
                                    div()
                                        .text_color(colors.success)
                                        .child(format!("+{}", item.insertions)),
                                )
                                .child(
                                    div()
                                        .text_color(colors.danger)
                                        .child(format!("-{}", item.deletions)),
                                ),
                        )
                }))
                .into_any_element()
        };

        v_flex()
            .id("activity-day-drawer")
            .p_3()
            .gap_2()
            .rounded_lg()
            .bg(colors.background)
            .border_1()
            .border_color(colors.border)
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .child(self.labels.day_commits_title.clone()),
                            )
                            .child(
                                Tag::secondary()
                                    .small()
                                    .child(date.format("%Y-%m-%d").to_string()),
                            ),
                    )
                    .child(
                        Button::new("activity-day-close")
                            .icon(Icon::new(AssetIconName::X).size_3p5())
                            .ghost()
                            .small()
                            .on_click(move |_, _, cx| {
                                view_close
                                    .update(cx, |v, cx| {
                                        v.selected_date = None;
                                        v.day_details.clear();
                                        cx.notify();
                                    })
                                    .ok();
                            }),
                    ),
            )
            .child(body)
            .into_any_element()
    }
}

impl Render for ActivityView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        let view_dim = cx.weak_entity();
        let view_toggle_repo = cx.weak_entity();
        let view_all_repos = cx.weak_entity();
        let view_toggle_author = cx.weak_entity();
        let view_me = cx.weak_entity();
        let view_clear_authors = cx.weak_entity();
        let view_merge_authors = cx.weak_entity();

        let header = self.render_header(window, cx);
        let all_authors = self
            .aggregation
            .as_deref()
            .map(|a| a.all_authors.as_slice())
            .unwrap_or(&[]);
        let view_notify = cx.weak_entity();
        let view_commit_sidebar = cx.weak_entity();
        let view_search_options = cx.weak_entity();
        let sidebar = render_sidebar(
            SidebarProps {
                dimension: self.dimension,
                sidebar_collapsed: self.sidebar_collapsed,
                sidebar_expanded_width: self.sidebar_expanded_width,
                drag: self.sidebar_drag.clone(),
                repo_list_scroll: &self.repo_list_scroll,
                author_list_scroll: &self.author_list_scroll,
                loading: self.is_initial_loading(),
                repos: &self.repos,
                repo_commit_counts: &self.repo_commit_counts,
                selected_repos: &self.selected_repos,
                all_authors,
                selected_authors: &self.selected_authors,
                me_canonical_ids: &self.me_canonical_ids,
                search_input: &self.sidebar_search_input,
                search_query: &self.sidebar_search_query,
                search_options: self.sidebar_search_options,
                labels: &self.labels,
            },
            SidebarCallbacks {
                on_open_hub: Rc::clone(&self.host.on_open_hub),
                on_select_dimension: Rc::new(move |dim, window, cx| {
                    view_dim
                        .update(cx, |v, cx| {
                            if !v.sidebar_collapsed && v.dimension == dim {
                                v.set_sidebar_collapsed(true, window, cx);
                                return;
                            }
                            if v.sidebar_collapsed {
                                v.prefs.sidebar_width = Some(f32::from(v.sidebar_expanded_width));
                            }
                            v.select_dimension(dim, window, cx);
                        })
                        .ok();
                }),
                on_notify: Rc::new(move |cx| {
                    view_notify.update(cx, |_, cx| cx.notify()).ok();
                }),
                on_commit_sidebar_width: Rc::new(move |live, window, cx| {
                    view_commit_sidebar
                        .update(cx, |v, cx| v.commit_sidebar_live_width(live, window, cx))
                        .ok();
                }),
                on_set_search_options: Rc::new(move |options, _, cx| {
                    view_search_options
                        .update(cx, |v, cx| {
                            if v.sidebar_search_options != options {
                                v.sidebar_search_options = options;
                                cx.notify();
                            }
                        })
                        .ok();
                }),
                on_toggle_repo: Rc::new(move |common_dir, checked, _, cx| {
                    view_toggle_repo
                        .update(cx, |v, cx| {
                            let all_ready: HashSet<PathBuf> = v
                                .ready_repos()
                                .into_iter()
                                .map(|(ctx, _)| ctx.common_dir)
                                .collect();
                            let mut set =
                                v.selected_repos.take().unwrap_or_else(|| all_ready.clone());
                            set.retain(|path| all_ready.contains(path));
                            if checked {
                                if all_ready.contains(&common_dir) {
                                    set.insert(common_dir);
                                }
                            } else {
                                set.remove(&common_dir);
                            }
                            v.selected_repos = if set.len() == all_ready.len() {
                                None
                            } else {
                                Some(set)
                            };
                            v.selected_date = None;
                            v.recompute_aggregation(cx);
                            cx.notify();
                        })
                        .ok();
                }),
                on_select_all_repos: Rc::new(move |select_all, _, cx| {
                    view_all_repos
                        .update(cx, |v, cx| {
                            v.selected_repos = if select_all {
                                None
                            } else {
                                Some(HashSet::new())
                            };
                            v.selected_date = None;
                            v.recompute_aggregation(cx);
                            cx.notify();
                        })
                        .ok();
                }),
                on_toggle_author: Rc::new(move |id, checked, _, cx| {
                    view_toggle_author
                        .update(cx, |v, cx| {
                            if checked {
                                v.selected_authors.insert(id);
                            } else {
                                v.selected_authors.remove(&id);
                            }
                            v.selected_date = None;
                            v.recompute_aggregation(cx);
                            cx.notify();
                        })
                        .ok();
                }),
                on_select_all_authors: Rc::new({
                    let view_all_authors = cx.weak_entity();
                    move |select_all, _, cx| {
                        view_all_authors
                            .update(cx, |v, cx| {
                                v.selected_authors.clear();
                                if select_all && let Some(agg) = &v.aggregation {
                                    for author in &agg.all_authors {
                                        v.selected_authors.insert(author.canonical_id.clone());
                                    }
                                }
                                v.selected_date = None;
                                v.recompute_aggregation(cx);
                                cx.notify();
                            })
                            .ok();
                    }
                }),
                on_toggle_me: Rc::new(move |_, cx| {
                    view_me
                        .update(cx, |v, cx| {
                            let ids = v.identity_resolver().me_canonical_ids();
                            let all_selected = !ids.is_empty()
                                && ids.iter().all(|id| v.selected_authors.contains(id))
                                && v.selected_authors.len() == ids.len();
                            v.selected_authors.clear();
                            if !all_selected {
                                v.selected_authors.extend(ids);
                            }
                            v.selected_date = None;
                            v.recompute_aggregation(cx);
                            cx.notify();
                        })
                        .ok();
                }),
                on_clear_authors: Rc::new(move |_, cx| {
                    view_clear_authors
                        .update(cx, |v, cx| {
                            v.selected_authors.clear();
                            v.selected_date = None;
                            v.recompute_aggregation(cx);
                            cx.notify();
                        })
                        .ok();
                }),
                on_merge_selected_authors: Rc::new(move |window, cx| {
                    view_merge_authors
                        .update(cx, |v, cx| {
                            let Some(agg) = &v.aggregation else {
                                return;
                            };
                            let mut emails = Vec::new();
                            let mut name = String::new();
                            for info in &agg.all_authors {
                                if v.selected_authors.contains(&info.canonical_id) {
                                    if name.is_empty() {
                                        name = info.display_name.clone();
                                    }
                                    for email in &info.emails {
                                        if !emails.contains(email) {
                                            emails.push(email.clone());
                                        }
                                    }
                                }
                            }
                            if !emails.is_empty() {
                                (v.host.on_create_alias_group)(name, emails, window, cx);
                            }
                        })
                        .ok();
                }),
            },
            window,
            cx,
        );
        let main = self.render_activity_main(window, cx);
        let body = h_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(sidebar)
            .child(main);

        v_flex()
            .id("activity-page")
            .debug_selector(|| "activity-page".into())
            .flex_1()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .bg(colors.background)
            .text_color(colors.foreground)
            .child(header)
            .child(body)
    }
}

fn naive_to_jiff_date(date: NaiveDate) -> Option<jiff::civil::Date> {
    let year = i16::try_from(date.year()).ok()?;
    let month = i8::try_from(date.month()).ok()?;
    let day = i8::try_from(date.day()).ok()?;
    jiff::civil::Date::new(year, month, day).ok()
}

fn jiff_to_naive_date(date: jiff::civil::Date) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(
        i32::from(date.year()),
        u32::try_from(date.month()).ok()?,
        u32::try_from(date.day()).ok()?,
    )
}

fn classify_time_range(start: NaiveDate, end: NaiveDate, today: NaiveDate) -> ActivityTimeRange {
    let (start, end) = if start <= end {
        (start, end)
    } else {
        (end, start)
    };
    for preset in [
        ActivityTimeRange::Last12Months,
        ActivityTimeRange::Last90Days,
        ActivityTimeRange::Last30Days,
    ] {
        if preset.resolve_bounds(today) == (start, end) {
            return preset;
        }
    }
    if start.month() == 1
        && start.day() == 1
        && end.month() == 12
        && end.day() == 31
        && start.year() == end.year()
    {
        return ActivityTimeRange::Year(start.year());
    }
    ActivityTimeRange::Custom { start, end }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::Mutex;

    struct TestActivityBackend;

    impl ActivityBackend for TestActivityBackend {
        fn resolve_repositories(&self, _roots: &[PathBuf]) -> Vec<ActivityRepoEntry> {
            Vec::new()
        }

        fn read_configured_user_emails(&self, _repo_roots: &[PathBuf]) -> HashSet<String> {
            HashSet::new()
        }

        fn scan_headers_incremental(
            &self,
            _context: &RepoContext,
            _scope: &ActivityBranchScope,
            _use_mailmap: bool,
            _cached: Option<&RepoActivityHeaderScan>,
        ) -> Result<githunk_git_types::IncrementalHeaderScanOutcome, githunk_backend::BackendError>
        {
            Err(githunk_backend::BackendError::Unsupported("test".into()))
        }

        fn scan_line_stats_for_oids(
            &self,
            _context: &RepoContext,
            _oids: &[[u8; 20]],
        ) -> Result<
            HashMap<[u8; 20], githunk_git_types::CommitLineStats>,
            githunk_backend::BackendError,
        > {
            Ok(HashMap::new())
        }

        fn scan_line_stats_since(
            &self,
            _context: &RepoContext,
            _scope: &ActivityBranchScope,
            _since_ts: Option<i64>,
        ) -> Result<
            HashMap<[u8; 20], githunk_git_types::CommitLineStats>,
            githunk_backend::BackendError,
        > {
            Ok(HashMap::new())
        }

        fn load_commits_summary(
            &self,
            _context: &RepoContext,
            _oids: &[[u8; 20]],
            _use_mailmap: bool,
        ) -> Result<Vec<githunk_git_types::ActivityCommitDetail>, githunk_backend::BackendError>
        {
            Ok(Vec::new())
        }
    }

    fn test_host(
        sources: Arc<Mutex<ActivityRepoSnapshotInput>>,
        pref_saves: Rc<Cell<usize>>,
    ) -> ActivityHost {
        ActivityHost {
            repo_sources: Rc::new(move |_| sources.lock().unwrap().clone()),
            activity_backend: Rc::new(|_| Arc::new(TestActivityBackend)),
            async_activity_backend: None,
            ledger_store: Rc::new(|_| None),
            async_review_store: None,
            resolve_review_repo_name: Rc::new(|rec, _| rec.repo_id.clone()),
            resolve_repo_id_for_path: Rc::new(|path, _| Some(path.display().to_string())),
            format_review_markdown: Rc::new(|rec, _| {
                let md = githunk_plugin_review_api::format_review_markdown(
                    rec,
                    &rec.repo_id,
                    &HashMap::new(),
                );
                let filename = githunk_plugin_review_api::suggested_review_markdown_filename(
                    rec,
                    &rec.repo_id,
                );
                (rec.repo_id.clone(), filename, md)
            }),
            format_review_markdown_async: None,
            on_open_hub: Rc::new(|_, _| {}),
            on_open_repo: Rc::new(|_, _, _| {}),
            on_reveal_commit: Rc::new(|_, _, _, _| {}),
            on_open_review_target: Rc::new(|_, _, _, _| {}),
            on_filter_author_in_repo: Rc::new(|_, _, _, _| {}),
            on_open_alias_settings: Rc::new(|_, _| {}),
            on_create_alias_group: Rc::new(|_, _, _, _| {}),
            on_update_preferences: Rc::new(move |_, _, _| {
                pref_saves.set(pref_saves.get() + 1);
            }),
            on_export_file: Rc::new(|_, _, _, _| {}),
            on_preview_markdown: Rc::new(|_, _, _, _, _| {}),
            on_notify_toast: Rc::new(|_, _, _| {}),
            pet_controller: None,
            on_pet_activity_summary: None,
        }
    }

    #[gpui_kit::test]
    fn select_dimension_before_scan_preserves_loading_skeleton_and_avoids_double_scan(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let sources = Arc::new(Mutex::new(ActivityRepoSnapshotInput::default()));
        let pref_saves = Rc::new(Cell::new(0));
        let host = test_host(sources, pref_saves.clone());
        let temp_dir = std::env::temp_dir().join("githunk-activity-view-test-1");
        let window = cx.add_window(|window, cx| {
            ActivityView::new(
                ActivityPreferences::default(),
                temp_dir.join("cache"),
                temp_dir.join("reviews"),
                host,
                window,
                cx,
            )
        });

        window
            .update(cx, |view, window, cx| {
                view.refresh(false, cx);
                assert_eq!(view.scan_generation, 1);

                view.select_dimension(ActivityDimension::Author, window, cx);
                view.refresh_if_needed(cx);

                assert_eq!(view.dimension(), ActivityDimension::Author);
                assert!(view.aggregation().is_none());
                assert!(view.is_initial_loading());
                assert_eq!(view.scan_generation, 1);
                assert_eq!(pref_saves.get(), 0);
            })
            .unwrap();
    }

    #[gpui_kit::test]
    fn refresh_if_needed_reuses_warm_cache_until_sources_change(cx: &mut gpui_kit::TestAppContext) {
        cx.update(gpui_kit::init);
        let sources_a = ActivityRepoSnapshotInput {
            open_paths: vec![PathBuf::from("/tmp/repo-a")],
            recent_paths: Vec::new(),
        };
        let sources = Arc::new(Mutex::new(sources_a.clone()));
        let pref_saves = Rc::new(Cell::new(0));
        let host = test_host(sources.clone(), pref_saves);
        let temp_dir = std::env::temp_dir().join("githunk-activity-view-test-2");
        let window = cx.add_window(|window, cx| {
            ActivityView::new(
                ActivityPreferences::default(),
                temp_dir.join("cache"),
                temp_dir.join("reviews"),
                host,
                window,
                cx,
            )
        });

        window
            .update(cx, |view, _window, cx| {
                view.scan_generation = 1;
                view.scan_dirty = false;
                view.scan_progress.phase = ScanPhase::Ready;
                view.last_repo_sources = Some(sources_a);
                view.refresh_if_needed(cx);
            })
            .unwrap();
        cx.run_until_parked();

        window
            .update(cx, |view, _window, _cx| {
                assert_eq!(view.scan_generation, 1);
            })
            .unwrap();

        sources
            .lock()
            .unwrap()
            .open_paths
            .push(PathBuf::from("/tmp/repo-b"));
        window
            .update(cx, |view, _window, cx| {
                view.refresh_if_needed(cx);
            })
            .unwrap();
        cx.run_until_parked();

        window
            .update(cx, |view, _window, _cx| {
                assert_eq!(view.scan_generation, 2);
            })
            .unwrap();
    }

    #[gpui_kit::test]
    fn mark_repo_dirty_defers_rescan_until_refresh_if_needed(cx: &mut gpui_kit::TestAppContext) {
        cx.update(gpui_kit::init);
        let sources = Arc::new(Mutex::new(ActivityRepoSnapshotInput {
            open_paths: vec![PathBuf::from("/tmp/repo-a")],
            recent_paths: Vec::new(),
        }));
        let pref_saves = Rc::new(Cell::new(0));
        let host = test_host(sources, pref_saves);
        let temp_dir = std::env::temp_dir().join("githunk-activity-view-test-dirty");
        let window = cx.add_window(|window, cx| {
            ActivityView::new(
                ActivityPreferences::default(),
                temp_dir.join("cache"),
                temp_dir.join("reviews"),
                host,
                window,
                cx,
            )
        });

        window
            .update(cx, |view, _window, cx| {
                view.refresh_if_needed(cx);
            })
            .unwrap();
        cx.run_until_parked();

        window
            .update(cx, |view, _window, _cx| {
                assert_eq!(view.scan_generation, 1);
                assert!(!view.scan_dirty);
                view.mark_repo_dirty(Path::new("/tmp/repo-a/.git"));
                assert_eq!(view.scan_generation, 1);
                assert!(view.scan_dirty);
            })
            .unwrap();

        window
            .update(cx, |view, _window, cx| {
                view.refresh_if_needed(cx);
            })
            .unwrap();
        cx.run_until_parked();

        window
            .update(cx, |view, _window, _cx| {
                assert_eq!(view.scan_generation, 2);
                assert!(!view.scan_dirty);
            })
            .unwrap();
    }

    #[gpui_kit::test]
    fn select_dimension_switches_immediately_with_skeleton_then_finishes_in_background(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let sources = Arc::new(Mutex::new(ActivityRepoSnapshotInput::default()));
        let pref_saves = Rc::new(Cell::new(0));
        let host = test_host(sources, pref_saves);
        let temp_dir = std::env::temp_dir().join("githunk-activity-view-test-3");
        let window = cx.add_window(|window, cx| {
            ActivityView::new(
                ActivityPreferences::default(),
                temp_dir.join("cache"),
                temp_dir.join("reviews"),
                host,
                window,
                cx,
            )
        });

        let common_dir = PathBuf::from("/tmp/mock-repo/.git");
        window
            .update(cx, |view, window, cx| {
                view.repos.push(ActivityRepoEntry {
                    input_path: PathBuf::from("/tmp/mock-repo"),
                    status: ActivityRepoStatus::Ready {
                        context: RepoContext {
                            work_dir: PathBuf::from("/tmp/mock-repo"),
                            git_dir: common_dir.clone(),
                            common_dir: common_dir.clone(),
                            parent_stack: Vec::new(),
                        },
                        display_name: "mock-repo".to_owned(),
                        local_branches: Vec::new(),
                    },
                });
                view.scan_progress.phase = ScanPhase::Ready;
                view.select_dimension(ActivityDimension::MonthlyReport, window, cx);

                // Switches immediately and shows skeleton before background task completes.
                assert_eq!(view.dimension(), ActivityDimension::MonthlyReport);
                assert!(view.aggregation_loading);
            })
            .unwrap();

        cx.run_until_parked();

        window
            .update(cx, |view, _window, _cx| {
                assert!(!view.aggregation_loading);
                assert!(view.aggregation().is_some());
            })
            .unwrap();
    }

    #[gpui_kit::test]
    fn host_update_reentrancy_never_reads_leased_parent_entity(cx: &mut gpui_kit::TestAppContext) {
        struct ParentHost {
            view: Entity<ActivityView>,
            repo_id_prefix: String,
        }

        impl Render for ParentHost {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                self.view.clone()
            }
        }

        cx.update(gpui_kit::init);
        let ledger_reads = Rc::new(Cell::new(0_usize));
        let repo_id_reads = Rc::new(Cell::new(0_usize));
        let source_reads = Rc::new(Cell::new(0_usize));
        let temp_dir = std::env::temp_dir().join("githunk-activity-view-test-reentrancy");

        let window = cx.add_window({
            let ledger_reads = ledger_reads.clone();
            let repo_id_reads = repo_id_reads.clone();
            let source_reads = source_reads.clone();
            move |window, cx: &mut Context<ParentHost>| {
                let parent_weak = cx.weak_entity();
                let mut host = test_host(
                    Arc::new(Mutex::new(ActivityRepoSnapshotInput::default())),
                    Rc::new(Cell::new(0)),
                );
                host.repo_sources = Rc::new({
                    let parent = parent_weak.clone();
                    let source_reads = source_reads.clone();
                    move |cx| {
                        let _ = parent.upgrade().expect("parent alive").read(cx);
                        source_reads.set(source_reads.get() + 1);
                        ActivityRepoSnapshotInput::default()
                    }
                });
                host.activity_backend = Rc::new({
                    let parent = parent_weak.clone();
                    move |cx| {
                        let _ = parent.upgrade().expect("parent alive").read(cx);
                        Arc::new(TestActivityBackend)
                    }
                });
                host.ledger_store = Rc::new({
                    let parent = parent_weak.clone();
                    let ledger_reads = ledger_reads.clone();
                    move |cx| {
                        let _ = parent.upgrade().expect("parent alive").read(cx);
                        ledger_reads.set(ledger_reads.get() + 1);
                        None
                    }
                });
                host.resolve_repo_id_for_path = Rc::new({
                    let parent = parent_weak.clone();
                    let repo_id_reads = repo_id_reads.clone();
                    move |path, cx| {
                        let prefix = &parent
                            .upgrade()
                            .expect("parent alive")
                            .read(cx)
                            .repo_id_prefix;
                        repo_id_reads.set(repo_id_reads.get() + 1);
                        Some(format!("{prefix}:{}", path.display()))
                    }
                });

                let view = cx.new(|cx| {
                    ActivityView::new(
                        ActivityPreferences::default(),
                        temp_dir.join("cache"),
                        temp_dir.join("reviews"),
                        host,
                        window,
                        cx,
                    )
                });
                ParentHost {
                    view,
                    repo_id_prefix: "repo".to_owned(),
                }
            }
        });

        let common_dir = PathBuf::from("/tmp/reentrancy-repo/.git");
        let work_dir = PathBuf::from("/tmp/reentrancy-repo");

        // Hold an active update lease on `ParentHost` while calling ActivityView methods,
        // mirroring `GitHunk::open_activity` and Hub nav rail clicks.
        window
            .update(cx, |parent, window, cx| {
                parent.view.update(cx, |view, cx| {
                    view.repos.push(ActivityRepoEntry {
                        input_path: work_dir.clone(),
                        status: ActivityRepoStatus::Ready {
                            context: RepoContext {
                                work_dir: work_dir.clone(),
                                git_dir: common_dir.clone(),
                                common_dir: common_dir.clone(),
                                parent_stack: Vec::new(),
                            },
                            display_name: "reentrancy-repo".to_owned(),
                            local_branches: Vec::new(),
                        },
                    });
                    view.memory_cache.put_headers(
                        view.prefs.branch_scope.clone(),
                        view.prefs.use_mailmap,
                        RepoActivityHeaderScan {
                            common_dir: common_dir.clone(),
                            refs_fingerprint: 1,
                            tip_oids: Vec::new(),
                            authors: Vec::new(),
                            commits: Vec::new(),
                        },
                    );
                    view.selected_repos = Some(std::iter::once(common_dir.clone()).collect());
                    view.scan_generation = 1;
                    view.scan_dirty = false;
                    view.scan_progress.phase = ScanPhase::Ready;
                    view.last_repo_sources = Some(ActivityRepoSnapshotInput::default());

                    view.select_dimension(ActivityDimension::MonthlyReport, window, cx);
                    view.open_target(
                        ActivityLaunchTarget::MonthlyReport {
                            year: 2026,
                            month: 12,
                        },
                        cx,
                    );
                    view.update_preferences(ActivityPreferences::default(), cx);
                    view.notify_review_saved(cx);
                    view.refresh_if_needed(cx);
                });
            })
            .unwrap();

        cx.run_until_parked();

        assert!(
            ledger_reads.get() >= 1,
            "expected deferred ledger_store host read to execute"
        );
        assert!(
            repo_id_reads.get() >= 1,
            "expected deferred resolve_repo_id_for_path host read to execute"
        );
        assert!(
            source_reads.get() >= 1,
            "expected deferred repo_sources host read to execute"
        );
    }
}

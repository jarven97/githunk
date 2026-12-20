mod data;
mod header;
mod leaderboard_drawer;
mod main_panel;
mod render;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use chrono::{Datelike, Local, NaiveDate};
#[cfg(test)]
use githunk_backend::ActivityBackend;
use githunk_core::{ActivityRepoEntry, SearchOptions};
use githunk_plugin_review_api::ReviewRecord;
use gpui_kit::component::calendar::Date as PickerDate;
use gpui_kit::component::date_picker::{DatePickerEvent, DatePickerState};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::table::{TableEvent, TableState};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, Entity, FocusHandle, Focusable, KeyBinding, Pixels, Subscription,
    UniformListScrollHandle, Window, px, rems,
};

use crate::cache::ActivityMemoryCache;
use crate::heatmap::{
    HeatmapClear, HeatmapDown, HeatmapEnd, HeatmapHome, HeatmapHoverInfo, HeatmapLeft,
    HeatmapRight, HeatmapSelect, HeatmapUp,
};
use crate::model::{
    ActivityDimension, ActivityLeaderboardSort, ActivityMetric, ActivityTimeRange,
    AggregatedActivity, AuthorRankItem, MonthlyReport, RepoRankItem,
};
use crate::monthly_report::MonthlyReportTableDelegate;
use crate::scanner::{LoadedDayCommitDetail, ScanPhase, ScanProgress};
use crate::sidebar::{
    ACTIVITY_SIDEBAR_COLLAPSE_THRESHOLD, ACTIVITY_SIDEBAR_DEFAULT_WIDTH,
    ACTIVITY_SIDEBAR_MAX_WIDTH, ActivitySidebarDragState,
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

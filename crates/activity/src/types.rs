use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use githunk_backend::ActivityBackend;
use githunk_core::ActivityBranchScope;
use githunk_plugin_review_api::ReviewLedgerStore;
use githunk_plugin_review_api::ReviewRecord;
use gpui_kit::{AnyElement, App, SharedString, Window};

use crate::model::{
    ActivityDateBasis, ActivityMetric, ActivityTimeRange, ActivityWeekStart, AuthorAliasGroupConfig,
};

pub use githunk_plugin_review_api::{
    DEFAULT_REPORT_COLUMN_WIDTHS, REPORT_COLUMN_COUNT, REPORT_COLUMN_MAX_WIDTHS,
    REPORT_COLUMN_MIN_WIDTHS,
};

#[derive(Clone, Debug, PartialEq)]
pub struct ActivityPreferences {
    pub branch_scope: ActivityBranchScope,
    pub include_merges: bool,
    pub week_start: ActivityWeekStart,
    pub date_basis: ActivityDateBasis,
    pub use_mailmap: bool,
    pub large_commit_threshold: u64,
    pub author_alias_groups: Vec<AuthorAliasGroupConfig>,
    pub report_column_widths: Option<[f32; REPORT_COLUMN_COUNT]>,
    pub sidebar_width: Option<f32>,
    pub sidebar_collapsed: bool,
}

impl Default for ActivityPreferences {
    fn default() -> Self {
        Self {
            branch_scope: ActivityBranchScope::LocalBranchesAndHead,
            include_merges: false,
            week_start: ActivityWeekStart::Sunday,
            date_basis: ActivityDateBasis::AuthorDate,
            use_mailmap: true,
            large_commit_threshold: 500,
            author_alias_groups: Vec::new(),
            report_column_widths: None,
            sidebar_width: None,
            sidebar_collapsed: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActivityLaunchTarget {
    AllRepositories,
    Repository(PathBuf),
    Author { email: String, name: String },
    MonthlyReport { year: i32, month: u32 },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActivityRepoSnapshotInput {
    pub open_paths: Vec<PathBuf>,
    pub recent_paths: Vec<PathBuf>,
}

pub use githunk_backend::{AsyncActivityBackend, BoxFuture};

pub type RepoSourcesFn = Rc<dyn Fn(&App) -> ActivityRepoSnapshotInput>;
pub type ActivityBackendFn = Rc<dyn Fn(&App) -> Arc<dyn ActivityBackend>>;
pub type AsyncActivityBackendFn = Rc<dyn Fn(&App) -> Option<Rc<dyn AsyncActivityBackend>>>;
pub type LedgerStoreFn = Rc<dyn Fn(&App) -> Option<Arc<dyn ReviewLedgerStore>>>;
pub type AsyncReviewStoreFn =
    Rc<dyn Fn(&App) -> Option<Rc<dyn githunk_plugin_review_api::AsyncReviewStore>>>;
pub type OpenRepoFn = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;
pub type RevealCommitFn = Rc<dyn Fn(PathBuf, [u8; 20], &mut Window, &mut App)>;
pub type OpenReviewTargetFn = Rc<dyn Fn(ReviewRecord, Option<PathBuf>, &mut Window, &mut App)>;
pub type DeleteReviewRecordFn = Rc<dyn Fn(String, i64, &mut Window, &mut App)>;
pub type FilterAuthorInRepoFn = Rc<dyn Fn(PathBuf, Vec<String>, &mut Window, &mut App)>;
pub type WindowActionFn = Rc<dyn Fn(&mut Window, &mut App)>;
pub type CreateAliasGroupFn = Rc<dyn Fn(String, Vec<String>, &mut Window, &mut App)>;
pub type UpdatePreferencesFn = Rc<dyn Fn(ActivityPreferences, &mut Window, &mut App)>;
pub type ExportFileFn = Rc<dyn Fn(String, Vec<u8>, &mut Window, &mut App)>;
pub type PreviewMarkdownFn = Rc<dyn Fn(String, String, String, &mut Window, &mut App)>;
pub type NotifyToastFn = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type ActivityExtraCardRendererFn = Rc<dyn Fn(&mut Window, &mut App) -> Option<AnyElement>>;
pub type ActivitySummaryFn = Rc<dyn Fn(githunk_plugin_api::ActivitySummarySnapshot, &mut App)>;
pub type ResolveReviewRepoNameFn = Rc<dyn Fn(&ReviewRecord, &App) -> String>;
pub type ResolveRepoIdForPathFn = Rc<dyn Fn(&Path, &App) -> Option<String>>;
pub type FormatReviewMarkdownFn = Rc<dyn Fn(&ReviewRecord, &App) -> (String, String, String)>;
pub type AsyncFormatReviewMarkdownFn =
    Rc<dyn Fn(ReviewRecord, &App) -> BoxFuture<'static, (String, String, String)>>;
pub type EnabledNavDimensionsFn = Rc<dyn Fn(&App) -> Vec<crate::model::ActivityDimension>>;
pub type RenderMonthlyReportFn = Rc<
    dyn Fn(
        githunk_plugin_review_api::MonthlyReportProps<'_>,
        githunk_plugin_review_api::MonthlyReportCallbacks,
        &mut Window,
        &mut App,
    ) -> Option<AnyElement>,
>;

#[derive(Clone)]
pub struct ActivityHost {
    pub repo_sources: RepoSourcesFn,
    pub activity_backend: ActivityBackendFn,
    pub async_activity_backend: Option<AsyncActivityBackendFn>,
    pub ledger_store: LedgerStoreFn,
    pub async_review_store: Option<AsyncReviewStoreFn>,
    pub resolve_review_repo_name: ResolveReviewRepoNameFn,
    pub resolve_repo_id_for_path: ResolveRepoIdForPathFn,
    pub format_review_markdown: FormatReviewMarkdownFn,
    pub format_review_markdown_async: Option<AsyncFormatReviewMarkdownFn>,
    pub on_open_hub: WindowActionFn,
    pub on_open_repo: OpenRepoFn,
    pub on_reveal_commit: RevealCommitFn,
    pub on_open_review_target: OpenReviewTargetFn,
    pub on_filter_author_in_repo: FilterAuthorInRepoFn,
    pub on_open_alias_settings: WindowActionFn,
    pub on_create_alias_group: CreateAliasGroupFn,
    pub on_update_preferences: UpdatePreferencesFn,
    pub on_export_file: ExportFileFn,
    pub on_preview_markdown: PreviewMarkdownFn,
    pub on_notify_toast: NotifyToastFn,
    pub extra_card_renderers: Vec<ActivityExtraCardRendererFn>,
    pub on_activity_summary: Option<ActivitySummaryFn>,
    pub enabled_nav_dimensions: Option<EnabledNavDimensionsFn>,
    pub render_monthly_report: Option<RenderMonthlyReportFn>,
}

#[derive(Clone)]
pub struct ActivityLabels {
    pub tab_title: SharedString,
    pub sidebar_collapse: SharedString,
    pub sidebar_expand: SharedString,
    pub nav_hub: SharedString,
    pub nav_all_repos: SharedString,
    pub nav_repository: SharedString,
    pub nav_author: SharedString,
    pub nav_monthly: SharedString,
    pub search_repos: SharedString,
    pub search_authors: SharedString,
    pub search_match_case: SharedString,
    pub search_whole_word: SharedString,
    pub search_regex: SharedString,
    pub select_all: SharedString,
    pub select_none: SharedString,
    pub open_repos_group: SharedString,
    pub recent_repos_group: SharedString,
    pub me_chip: SharedString,
    pub merge_alias_action: SharedString,
    pub clear_selection: SharedString,
    pub refresh: SharedString,
    pub options: SharedString,
    pub metric_commits: SharedString,
    pub metric_lines: SharedString,
    pub insertions: SharedString,
    pub deletions: SharedString,
    pub range_last_12_months: SharedString,
    pub range_last_90_days: SharedString,
    pub range_last_30_days: SharedString,
    pub branch_scope_label: SharedString,
    pub scope_local_and_head: SharedString,
    pub scope_head_only: SharedString,
    pub scope_all_refs: SharedString,
    pub include_merges: SharedString,
    pub use_mailmap: SharedString,
    pub week_start_label: SharedString,
    pub week_sunday: SharedString,
    pub week_monday: SharedString,
    pub date_basis_label: SharedString,
    pub date_author: SharedString,
    pub date_committer: SharedString,
    pub manage_aliases: SharedString,
    pub kpi_total_commits: SharedString,
    pub kpi_active_days: SharedString,
    pub kpi_current_streak: SharedString,
    pub kpi_longest_streak: SharedString,
    pub kpi_peak_day: SharedString,
    pub kpi_none: SharedString,
    pub heatmap_title: SharedString,
    pub heatmap_less: SharedString,
    pub heatmap_more: SharedString,
    pub heatmap_no_commits: SharedString,
    pub heatmap_unit_commits: SharedString,
    pub heatmap_unit_lines: SharedString,
    pub analytics_title: SharedString,
    pub chart_trend: SharedString,
    pub chart_weekday: SharedString,
    pub chart_hour: SharedString,
    pub leaderboard_repos: SharedString,
    pub leaderboard_authors: SharedString,
    pub sort_commits: SharedString,
    pub sort_insertions: SharedString,
    pub sort_total_lines: SharedString,
    pub sort_active_days: SharedString,
    pub filter_in_graph: SharedString,
    pub day_commits_title: SharedString,
    pub day_commits_loading: SharedString,
    pub day_commits_empty: SharedString,
    pub open_repo_action: SharedString,
    pub empty_repos_title: SharedString,
    pub empty_repos_description: SharedString,
    pub empty_commits_title: SharedString,
    pub empty_commits_description: SharedString,
    pub missing_repo_badge: SharedString,
    pub line_stats_partial_hint: SharedString,
    pub month_names: [SharedString; 12],
    pub weekday_short: [SharedString; 7],
    pub monthly_title: SharedString,
    pub monthly_local_source_hint: SharedString,
    pub monthly_export: SharedString,
    pub monthly_preview_markdown: SharedString,
    pub monthly_copy_markdown: SharedString,
    pub monthly_export_markdown: SharedString,
    pub monthly_delete_review: SharedString,
    pub monthly_review_deleted: SharedString,
    pub monthly_export_csv: SharedString,
    pub monthly_copied: SharedString,
    pub monthly_kpi_members: SharedString,
    pub monthly_kpi_output: SharedString,
    pub monthly_kpi_reviews: SharedString,
    pub monthly_kpi_issues: SharedString,
    pub monthly_col_member: SharedString,
    pub monthly_col_commits: SharedString,
    pub monthly_col_lines: SharedString,
    pub monthly_col_active_days: SharedString,
    pub monthly_col_large_commits: SharedString,
    pub monthly_col_reviewed: SharedString,
    pub monthly_col_approval_rate: SharedString,
    pub monthly_col_issues: SharedString,
    pub monthly_col_reviews_given: SharedString,
    pub monthly_detail_output: SharedString,
    pub monthly_detail_received: SharedString,
    pub monthly_detail_given: SharedString,
    pub monthly_large_commits_title: SharedString,
    pub monthly_empty: SharedString,
    pub monthly_no_reviews: SharedString,
    pub monthly_no_large_commits: SharedString,
    pub verdict_approved: SharedString,
    pub verdict_commented: SharedString,
    pub verdict_changes_requested: SharedString,
    pub severity_blocker: SharedString,
    pub severity_major: SharedString,
    pub severity_suggestion: SharedString,
    pub severity_note: SharedString,
    pub scan_headers_progress: Rc<dyn Fn(usize, usize) -> String>,
    pub scan_stats_progress: Rc<dyn Fn(usize, usize) -> String>,
    pub format_commits_count: Rc<dyn Fn(u64) -> String>,
    pub format_streak_days: Rc<dyn Fn(u32) -> String>,
    pub format_repos_count: Rc<dyn Fn(usize) -> String>,
    pub format_review_counts: Rc<dyn Fn(u32, u32, u32) -> String>,
    pub format_year_label: Rc<dyn Fn(i32) -> String>,
    pub format_files_covered: Rc<dyn Fn(u32, u64, u64) -> String>,
}

impl ActivityLabels {
    pub fn localized() -> Self {
        Self {
            tab_title: rust_i18n::t!("activity.tab").to_string().into(),
            sidebar_collapse: rust_i18n::t!("sidebar.collapse").to_string().into(),
            sidebar_expand: rust_i18n::t!("sidebar.expand").to_string().into(),
            nav_hub: rust_i18n::t!("hub.tab").to_string().into(),
            nav_all_repos: rust_i18n::t!("activity.nav.all_repos").to_string().into(),
            nav_repository: rust_i18n::t!("activity.nav.repository").to_string().into(),
            nav_author: rust_i18n::t!("activity.nav.author").to_string().into(),
            nav_monthly: rust_i18n::t!("activity.nav.monthly").to_string().into(),
            search_repos: rust_i18n::t!("activity.search_repos").to_string().into(),
            search_authors: rust_i18n::t!("activity.search_authors").to_string().into(),
            search_match_case: rust_i18n::t!("diff.search_match_case").to_string().into(),
            search_whole_word: rust_i18n::t!("diff.search_whole_word").to_string().into(),
            search_regex: rust_i18n::t!("diff.search_regex").to_string().into(),
            select_all: rust_i18n::t!("activity.select_all").to_string().into(),
            select_none: rust_i18n::t!("activity.select_none").to_string().into(),
            open_repos_group: rust_i18n::t!("activity.open_repos").to_string().into(),
            recent_repos_group: rust_i18n::t!("activity.recent_repos").to_string().into(),
            me_chip: rust_i18n::t!("activity.me_chip").to_string().into(),
            merge_alias_action: rust_i18n::t!("activity.merge_alias").to_string().into(),
            clear_selection: rust_i18n::t!("activity.clear_selection").to_string().into(),
            refresh: rust_i18n::t!("common.refresh").to_string().into(),
            options: rust_i18n::t!("activity.options").to_string().into(),
            metric_commits: rust_i18n::t!("activity.metric.commits").to_string().into(),
            metric_lines: rust_i18n::t!("activity.metric.lines").to_string().into(),
            insertions: rust_i18n::t!("activity.insertions").to_string().into(),
            deletions: rust_i18n::t!("activity.deletions").to_string().into(),
            range_last_12_months: rust_i18n::t!("activity.range.last_12_months")
                .to_string()
                .into(),
            range_last_90_days: rust_i18n::t!("activity.range.last_90_days")
                .to_string()
                .into(),
            range_last_30_days: rust_i18n::t!("activity.range.last_30_days")
                .to_string()
                .into(),
            branch_scope_label: rust_i18n::t!("activity.branch_scope").to_string().into(),
            scope_local_and_head: rust_i18n::t!("activity.scope_local_and_head")
                .to_string()
                .into(),
            scope_head_only: rust_i18n::t!("activity.scope_head_only").to_string().into(),
            scope_all_refs: rust_i18n::t!("activity.scope_all_refs").to_string().into(),
            include_merges: rust_i18n::t!("activity.include_merges").to_string().into(),
            use_mailmap: rust_i18n::t!("activity.use_mailmap").to_string().into(),
            week_start_label: rust_i18n::t!("activity.week_start").to_string().into(),
            week_sunday: rust_i18n::t!("activity.week_sunday").to_string().into(),
            week_monday: rust_i18n::t!("activity.week_monday").to_string().into(),
            date_basis_label: rust_i18n::t!("activity.date_basis").to_string().into(),
            date_author: rust_i18n::t!("activity.date_author").to_string().into(),
            date_committer: rust_i18n::t!("activity.date_committer").to_string().into(),
            manage_aliases: rust_i18n::t!("activity.manage_aliases").to_string().into(),
            kpi_total_commits: rust_i18n::t!("activity.kpi.total_commits")
                .to_string()
                .into(),
            kpi_active_days: rust_i18n::t!("activity.kpi.active_days").to_string().into(),
            kpi_current_streak: rust_i18n::t!("activity.kpi.current_streak")
                .to_string()
                .into(),
            kpi_longest_streak: rust_i18n::t!("activity.kpi.longest_streak")
                .to_string()
                .into(),
            kpi_peak_day: rust_i18n::t!("activity.kpi.peak_day").to_string().into(),
            kpi_none: rust_i18n::t!("activity.kpi.none").to_string().into(),
            heatmap_title: rust_i18n::t!("activity.heatmap.title").to_string().into(),
            heatmap_less: rust_i18n::t!("activity.heatmap.less").to_string().into(),
            heatmap_more: rust_i18n::t!("activity.heatmap.more").to_string().into(),
            heatmap_no_commits: rust_i18n::t!("activity.heatmap.no_commits")
                .to_string()
                .into(),
            heatmap_unit_commits: rust_i18n::t!("activity.heatmap.unit_commits")
                .to_string()
                .into(),
            heatmap_unit_lines: rust_i18n::t!("activity.heatmap.unit_lines")
                .to_string()
                .into(),
            analytics_title: rust_i18n::t!("activity.analytics.title").to_string().into(),
            chart_trend: rust_i18n::t!("activity.chart.trend").to_string().into(),
            chart_weekday: rust_i18n::t!("activity.chart.weekday").to_string().into(),
            chart_hour: rust_i18n::t!("activity.chart.hour").to_string().into(),
            leaderboard_repos: rust_i18n::t!("activity.leaderboard.repos")
                .to_string()
                .into(),
            leaderboard_authors: rust_i18n::t!("activity.leaderboard.authors")
                .to_string()
                .into(),
            sort_commits: rust_i18n::t!("activity.sort.commits").to_string().into(),
            sort_insertions: rust_i18n::t!("activity.sort.insertions").to_string().into(),
            sort_total_lines: rust_i18n::t!("activity.sort.total_lines")
                .to_string()
                .into(),
            sort_active_days: rust_i18n::t!("activity.sort.active_days")
                .to_string()
                .into(),
            filter_in_graph: rust_i18n::t!("activity.filter_in_graph").to_string().into(),
            day_commits_title: rust_i18n::t!("activity.day.title").to_string().into(),
            day_commits_loading: rust_i18n::t!("activity.day.loading").to_string().into(),
            day_commits_empty: rust_i18n::t!("activity.day.empty").to_string().into(),
            open_repo_action: rust_i18n::t!("activity.open_repo").to_string().into(),
            empty_repos_title: rust_i18n::t!("activity.empty.repos_title")
                .to_string()
                .into(),
            empty_repos_description: rust_i18n::t!("activity.empty.repos_description")
                .to_string()
                .into(),
            empty_commits_title: rust_i18n::t!("activity.empty.commits_title")
                .to_string()
                .into(),
            empty_commits_description: rust_i18n::t!("activity.empty.commits_description")
                .to_string()
                .into(),
            missing_repo_badge: rust_i18n::t!("activity.missing_repo").to_string().into(),
            line_stats_partial_hint: rust_i18n::t!("activity.partial_line_stats")
                .to_string()
                .into(),
            month_names: [
                rust_i18n::t!("graph.month.jan").to_string().into(),
                rust_i18n::t!("graph.month.feb").to_string().into(),
                rust_i18n::t!("graph.month.mar").to_string().into(),
                rust_i18n::t!("graph.month.apr").to_string().into(),
                rust_i18n::t!("graph.month.may").to_string().into(),
                rust_i18n::t!("graph.month.jun").to_string().into(),
                rust_i18n::t!("graph.month.jul").to_string().into(),
                rust_i18n::t!("graph.month.aug").to_string().into(),
                rust_i18n::t!("graph.month.sep").to_string().into(),
                rust_i18n::t!("graph.month.oct").to_string().into(),
                rust_i18n::t!("graph.month.nov").to_string().into(),
                rust_i18n::t!("graph.month.dec").to_string().into(),
            ],
            weekday_short: [
                rust_i18n::t!("activity.weekday.mon").to_string().into(),
                rust_i18n::t!("activity.weekday.tue").to_string().into(),
                rust_i18n::t!("activity.weekday.wed").to_string().into(),
                rust_i18n::t!("activity.weekday.thu").to_string().into(),
                rust_i18n::t!("activity.weekday.fri").to_string().into(),
                rust_i18n::t!("activity.weekday.sat").to_string().into(),
                rust_i18n::t!("activity.weekday.sun").to_string().into(),
            ],
            monthly_title: rust_i18n::t!("activity.monthly.title").to_string().into(),
            monthly_local_source_hint: rust_i18n::t!("activity.monthly.local_source_hint")
                .to_string()
                .into(),
            monthly_export: rust_i18n::t!("activity.monthly.export").to_string().into(),
            monthly_preview_markdown: rust_i18n::t!("activity.monthly.preview_markdown")
                .to_string()
                .into(),
            monthly_copy_markdown: rust_i18n::t!("activity.monthly.copy_markdown")
                .to_string()
                .into(),
            monthly_export_markdown: rust_i18n::t!("activity.monthly.export_markdown")
                .to_string()
                .into(),
            monthly_delete_review: rust_i18n::t!("activity.monthly.delete_review")
                .to_string()
                .into(),
            monthly_review_deleted: rust_i18n::t!("activity.monthly.review_deleted")
                .to_string()
                .into(),
            monthly_export_csv: rust_i18n::t!("activity.monthly.export_csv")
                .to_string()
                .into(),
            monthly_copied: rust_i18n::t!("activity.monthly.copied").to_string().into(),
            monthly_kpi_members: rust_i18n::t!("activity.monthly.kpi_members")
                .to_string()
                .into(),
            monthly_kpi_output: rust_i18n::t!("activity.monthly.kpi_output")
                .to_string()
                .into(),
            monthly_kpi_reviews: rust_i18n::t!("activity.monthly.kpi_reviews")
                .to_string()
                .into(),
            monthly_kpi_issues: rust_i18n::t!("activity.monthly.kpi_issues")
                .to_string()
                .into(),
            monthly_col_member: rust_i18n::t!("activity.monthly.col_member")
                .to_string()
                .into(),
            monthly_col_commits: rust_i18n::t!("activity.monthly.col_commits")
                .to_string()
                .into(),
            monthly_col_lines: rust_i18n::t!("activity.monthly.col_lines")
                .to_string()
                .into(),
            monthly_col_active_days: rust_i18n::t!("activity.monthly.col_active_days")
                .to_string()
                .into(),
            monthly_col_large_commits: rust_i18n::t!("activity.monthly.col_large_commits")
                .to_string()
                .into(),
            monthly_col_reviewed: rust_i18n::t!("activity.monthly.col_reviewed")
                .to_string()
                .into(),
            monthly_col_approval_rate: rust_i18n::t!("activity.monthly.col_approval_rate")
                .to_string()
                .into(),
            monthly_col_issues: rust_i18n::t!("activity.monthly.col_issues")
                .to_string()
                .into(),
            monthly_col_reviews_given: rust_i18n::t!("activity.monthly.col_reviews_given")
                .to_string()
                .into(),
            monthly_detail_output: rust_i18n::t!("activity.monthly.detail_output")
                .to_string()
                .into(),
            monthly_detail_received: rust_i18n::t!("activity.monthly.detail_received")
                .to_string()
                .into(),
            monthly_detail_given: rust_i18n::t!("activity.monthly.detail_given")
                .to_string()
                .into(),
            monthly_large_commits_title: rust_i18n::t!("activity.monthly.large_commits_title")
                .to_string()
                .into(),
            monthly_empty: rust_i18n::t!("activity.monthly.empty").to_string().into(),
            monthly_no_reviews: rust_i18n::t!("activity.monthly.no_reviews")
                .to_string()
                .into(),
            monthly_no_large_commits: rust_i18n::t!("activity.monthly.no_large_commits")
                .to_string()
                .into(),
            verdict_approved: rust_i18n::t!("activity.review.verdict_approved")
                .to_string()
                .into(),
            verdict_commented: rust_i18n::t!("activity.review.verdict_commented")
                .to_string()
                .into(),
            verdict_changes_requested: rust_i18n::t!("activity.review.verdict_changes_requested")
                .to_string()
                .into(),
            severity_blocker: rust_i18n::t!("activity.review.severity_blocker")
                .to_string()
                .into(),
            severity_major: rust_i18n::t!("activity.review.severity_major")
                .to_string()
                .into(),
            severity_suggestion: rust_i18n::t!("activity.review.severity_suggestion")
                .to_string()
                .into(),
            severity_note: rust_i18n::t!("activity.review.severity_note")
                .to_string()
                .into(),
            scan_headers_progress: Rc::new(|done, total| {
                rust_i18n::t!("activity.progress.headers", done = done, total = total).to_string()
            }),
            scan_stats_progress: Rc::new(|done, total| {
                rust_i18n::t!("activity.progress.line_stats", done = done, total = total)
                    .to_string()
            }),
            format_commits_count: Rc::new(|count| {
                rust_i18n::t!("activity.commits_count", count = count).to_string()
            }),
            format_streak_days: Rc::new(|days| {
                rust_i18n::t!("activity.streak_days", days = days).to_string()
            }),
            format_repos_count: Rc::new(|count| {
                rust_i18n::t!("activity.repos_count", count = count).to_string()
            }),
            format_review_counts: Rc::new(|b, m, s| format!("{b} / {m} / {s}")),
            format_year_label: Rc::new(|year| year.to_string()),
            format_files_covered: Rc::new(|total, ins, del| {
                rust_i18n::t!(
                    "activity.monthly.files_reviewed",
                    total = total,
                    ins = ins,
                    del = del
                )
                .to_string()
            }),
        }
    }

    pub fn format_time_range(&self, range: ActivityTimeRange) -> String {
        match range {
            ActivityTimeRange::Last12Months => self.range_last_12_months.to_string(),
            ActivityTimeRange::Last90Days => self.range_last_90_days.to_string(),
            ActivityTimeRange::Last30Days => self.range_last_30_days.to_string(),
            ActivityTimeRange::Year(year) => (self.format_year_label)(year),
            ActivityTimeRange::Month { year, month } => format!("{year:04}-{month:02}"),
            ActivityTimeRange::Custom { start, end } => {
                format!("{} - {}", start.format("%Y-%m-%d"), end.format("%Y-%m-%d"))
            }
        }
    }

    pub fn metric_value_label(
        &self,
        commits: u32,
        ins: u64,
        del: u64,
        metric: ActivityMetric,
    ) -> String {
        match metric {
            ActivityMetric::Commits => (self.format_commits_count)(u64::from(commits)),
            ActivityMetric::Lines => format!("+{ins} / -{del}"),
        }
    }
}

pub use githunk_core::format_bytes_human;

pub fn unique_non_empty_paths(paths: &[PathBuf]) -> HashSet<PathBuf> {
    paths.iter().cloned().collect()
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;

    #[test]
    fn activity_preferences_defaults_are_stable() {
        let prefs = ActivityPreferences::default();
        assert_eq!(
            prefs.branch_scope,
            ActivityBranchScope::LocalBranchesAndHead
        );
        assert!(!prefs.include_merges);
        assert_eq!(prefs.week_start, ActivityWeekStart::Sunday);
        assert_eq!(prefs.date_basis, ActivityDateBasis::AuthorDate);
        assert!(prefs.use_mailmap);
        assert_eq!(prefs.large_commit_threshold, 500);
        assert!(prefs.author_alias_groups.is_empty());
    }

    #[test]
    fn activity_labels_format_ranges_and_metrics() {
        let labels = ActivityLabels::localized();
        assert_eq!(
            labels.format_time_range(ActivityTimeRange::Year(2026)),
            "2026"
        );
        assert_eq!(
            labels.format_time_range(ActivityTimeRange::Month {
                year: 2026,
                month: 4
            }),
            "2026-04"
        );
        assert_eq!(
            labels.format_time_range(ActivityTimeRange::Custom {
                start: NaiveDate::from_ymd_opt(2026, 1, 2).unwrap(),
                end: NaiveDate::from_ymd_opt(2026, 1, 9).unwrap(),
            }),
            "2026-01-02 - 2026-01-09"
        );
        assert_eq!(
            labels.metric_value_label(3, 120, 45, ActivityMetric::Lines),
            "+120 / -45"
        );
    }

    #[test]
    fn unique_non_empty_paths_deduplicates_paths() {
        let set = unique_non_empty_paths(&[
            PathBuf::from("/repo/a"),
            PathBuf::from("/repo/b"),
            PathBuf::from("/repo/a"),
        ]);
        assert_eq!(set.len(), 2);
        assert!(set.contains(&PathBuf::from("/repo/a")));
        assert!(set.contains(&PathBuf::from("/repo/b")));
    }
}

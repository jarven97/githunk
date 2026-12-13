use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use githunk_git_core::{ActivityBranchScope, GitCli};
use githunk_review_ledger::ReviewRecord;
use gpui_kit::{App, Entity, SharedString, Window};

use crate::model::{
    ActivityDateBasis, ActivityMetric, ActivityTimeRange, ActivityWeekStart, AuthorAliasGroupConfig,
};

pub const REPORT_COLUMN_COUNT: usize = 9;
pub const DEFAULT_REPORT_COLUMN_WIDTHS: [f32; REPORT_COLUMN_COUNT] =
    [200.0, 84.0, 116.0, 76.0, 76.0, 84.0, 92.0, 108.0, 88.0];
pub const REPORT_COLUMN_MIN_WIDTHS: [f32; REPORT_COLUMN_COUNT] =
    [120.0, 56.0, 76.0, 52.0, 52.0, 56.0, 60.0, 72.0, 60.0];
pub const REPORT_COLUMN_MAX_WIDTHS: [f32; REPORT_COLUMN_COUNT] = [
    480.0, 200.0, 240.0, 180.0, 180.0, 180.0, 180.0, 220.0, 180.0,
];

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

pub type RepoSourcesFn = Rc<dyn Fn(&App) -> ActivityRepoSnapshotInput>;
pub type GitCliFn = Rc<dyn Fn(&App) -> GitCli>;
pub type OpenRepoFn = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;
pub type RevealCommitFn = Rc<dyn Fn(PathBuf, [u8; 20], &mut Window, &mut App)>;
pub type OpenReviewTargetFn = Rc<dyn Fn(ReviewRecord, Option<PathBuf>, &mut Window, &mut App)>;
pub type FilterAuthorInRepoFn = Rc<dyn Fn(PathBuf, Vec<String>, &mut Window, &mut App)>;
pub type WindowActionFn = Rc<dyn Fn(&mut Window, &mut App)>;
pub type CreateAliasGroupFn = Rc<dyn Fn(String, Vec<String>, &mut Window, &mut App)>;
pub type UpdatePreferencesFn = Rc<dyn Fn(ActivityPreferences, &mut Window, &mut App)>;
pub type ExportFileFn = Rc<dyn Fn(String, Vec<u8>, &mut Window, &mut App)>;
pub type PreviewMarkdownFn = Rc<dyn Fn(String, String, String, &mut Window, &mut App)>;
pub type NotifyToastFn = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type PetActivitySummaryFn = Rc<dyn Fn(githunk_pet::PetActivitySummary, &mut App)>;

#[derive(Clone)]
pub struct ActivityHost {
    pub repo_sources: RepoSourcesFn,
    pub git_cli: GitCliFn,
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
    pub pet_controller: Option<Entity<githunk_pet::PetController>>,
    pub on_pet_activity_summary: Option<PetActivitySummaryFn>,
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
    pub format_files_reviewed: Rc<dyn Fn(u32, u32, u64, u64) -> String>,
}

impl ActivityLabels {
    pub fn english_defaults() -> Self {
        Self {
            tab_title: "Activity".into(),
            sidebar_collapse: "Collapse sidebar".into(),
            sidebar_expand: "Expand sidebar".into(),
            nav_hub: "Workspaces".into(),
            nav_all_repos: "Repositories".into(),
            nav_repository: "Repository".into(),
            nav_author: "Author".into(),
            nav_monthly: "Report".into(),
            search_repos: "Filter repositories…".into(),
            search_authors: "Filter authors…".into(),
            search_match_case: "Match Case".into(),
            search_whole_word: "Match Whole Word".into(),
            search_regex: "Use Regular Expression".into(),
            select_all: "All".into(),
            select_none: "None".into(),
            open_repos_group: "Open Repositories".into(),
            recent_repos_group: "Recent Repositories".into(),
            me_chip: "Me".into(),
            merge_alias_action: "Merge into alias group…".into(),
            clear_selection: "Clear".into(),
            refresh: "Refresh".into(),
            options: "Options".into(),
            metric_commits: "Commits".into(),
            metric_lines: "Lines (+/-)".into(),
            insertions: "Insertions".into(),
            deletions: "Deletions".into(),
            range_last_12_months: "Last 12 Months".into(),
            range_last_90_days: "Last 90 Days".into(),
            range_last_30_days: "Last 30 Days".into(),
            branch_scope_label: "Branch Scope".into(),
            scope_local_and_head: "Local Branches + HEAD".into(),
            scope_head_only: "HEAD Only".into(),
            scope_all_refs: "All Refs (incl. Remotes)".into(),
            include_merges: "Include Merge Commits".into(),
            use_mailmap: "Respect .mailmap".into(),
            week_start_label: "Week Starts On".into(),
            week_sunday: "Sunday".into(),
            week_monday: "Monday".into(),
            date_basis_label: "Timestamp Basis".into(),
            date_author: "Author Date".into(),
            date_committer: "Committer Date".into(),
            manage_aliases: "Manage author email aliases…".into(),
            kpi_total_commits: "Commits".into(),
            kpi_active_days: "Active Days".into(),
            kpi_current_streak: "Current Streak".into(),
            kpi_longest_streak: "Longest Streak".into(),
            kpi_peak_day: "Peak Day".into(),
            kpi_none: "—".into(),
            heatmap_title: "Contributions".into(),
            heatmap_less: "Less".into(),
            heatmap_more: "More".into(),
            heatmap_no_commits: "No commits".into(),
            analytics_title: "Distribution".into(),
            chart_trend: "Trend".into(),
            chart_weekday: "Weekday".into(),
            chart_hour: "Hour".into(),
            leaderboard_repos: "Top Repositories".into(),
            leaderboard_authors: "Contributors".into(),
            sort_commits: "Commits".into(),
            sort_insertions: "Insertions".into(),
            sort_total_lines: "Changed Lines".into(),
            sort_active_days: "Active Days".into(),
            filter_in_graph: "Filter in Graph".into(),
            day_commits_title: "Commits on Selected Day".into(),
            day_commits_loading: "Loading commit details…".into(),
            day_commits_empty: "No commits recorded on this day.".into(),
            open_repo_action: "Open Repository".into(),
            empty_repos_title: "No repositories to analyze".into(),
            empty_repos_description: "Open a repository in GitHunk to see activity statistics."
                .into(),
            empty_commits_title: "No matching commits".into(),
            empty_commits_description:
                "Try expanding the date range, changing branch scope, or clearing filters.".into(),
            missing_repo_badge: "Missing".into(),
            line_stats_partial_hint: "Loading line stats…".into(),
            month_names: [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ]
            .map(Into::into),
            weekday_short: ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].map(Into::into),
            monthly_title: "Output & Review Report".into(),
            monthly_local_source_hint: "Source: Local Reviews (Remote sync reserved)".into(),
            monthly_export: "Export".into(),
            monthly_preview_markdown: "Preview Markdown".into(),
            monthly_copy_markdown: "Copy Markdown".into(),
            monthly_export_markdown: "Save Markdown (.md)".into(),
            monthly_export_csv: "Save CSV (.csv)".into(),
            monthly_copied: "Report Markdown copied".into(),
            monthly_kpi_members: "Active Members".into(),
            monthly_kpi_output: "Team Output".into(),
            monthly_kpi_reviews: "Completed Reviews".into(),
            monthly_kpi_issues: "Review Issues (B/M/S)".into(),
            monthly_col_member: "Member".into(),
            monthly_col_commits: "Commits".into(),
            monthly_col_lines: "Lines (+/-)".into(),
            monthly_col_active_days: "Days".into(),
            monthly_col_large_commits: "Large".into(),
            monthly_col_reviewed: "Reviewed".into(),
            monthly_col_approval_rate: "Pass Rate".into(),
            monthly_col_issues: "Issues".into(),
            monthly_col_reviews_given: "Reviews Given".into(),
            monthly_detail_output: "Output Breakdown".into(),
            monthly_detail_received: "Received Reviews".into(),
            monthly_detail_given: "Reviews Given".into(),
            monthly_large_commits_title: "Large Commits".into(),
            monthly_empty: "No commits or review records in this date range.".into(),
            monthly_no_reviews: "No review records.".into(),
            monthly_no_large_commits: "No large commits.".into(),
            verdict_approved: "Approved".into(),
            verdict_commented: "Commented".into(),
            verdict_changes_requested: "Changes Requested".into(),
            severity_blocker: "Blocker".into(),
            severity_major: "Major".into(),
            severity_suggestion: "Suggestion".into(),
            severity_note: "Note".into(),
            scan_headers_progress: Rc::new(|done, total| {
                format!("Scanning commits {done}/{total}…")
            }),
            scan_stats_progress: Rc::new(|done, total| {
                format!("Scanning line stats {done}/{total}…")
            }),
            format_commits_count: Rc::new(|count| format!("{count} commits")),
            format_streak_days: Rc::new(|days| format!("{days} d")),
            format_repos_count: Rc::new(|count| format!("{count} repos")),
            format_review_counts: Rc::new(|b, m, s| format!("{b} / {m} / {s}")),
            format_year_label: Rc::new(|year| year.to_string()),
            format_files_reviewed: Rc::new(|done, total, ins, del| {
                format!("{done}/{total} files · +{ins} / -{del}")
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

pub fn format_bytes_human(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * 1024;
    if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.1} KB", bytes as f64 / KB as f64)
    } else {
        format!("{bytes} B")
    }
}

pub fn unique_non_empty_paths(paths: &[PathBuf]) -> HashSet<PathBuf> {
    paths.iter().cloned().collect()
}

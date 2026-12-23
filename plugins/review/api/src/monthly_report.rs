use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;

use chrono::NaiveDate;
use githunk_plugin_api::{ActivityReportHostCallbacks, ActivityReportProps};
use githunk_plugin_review_ledger::{AsyncReviewStore, ReviewLedgerStore, ReviewRecord};
use gpui_kit::{AnyElement, App, Window};

pub use githunk_plugin_api::{
    ACTIVITY_REPORT_COLUMN_COUNT as REPORT_COLUMN_COUNT,
    ACTIVITY_REPORT_COLUMN_MAX_WIDTHS as REPORT_COLUMN_MAX_WIDTHS,
    ACTIVITY_REPORT_COLUMN_MIN_WIDTHS as REPORT_COLUMN_MIN_WIDTHS,
    DEFAULT_ACTIVITY_REPORT_COLUMN_WIDTHS as DEFAULT_REPORT_COLUMN_WIDTHS,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonthlyMemberRepoBreakdown {
    pub common_dir: PathBuf,
    pub work_dir: PathBuf,
    pub repo_name: String,
    pub commit_count: u64,
    pub insertions: u64,
    pub deletions: u64,
    pub files_changed: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonthlyLargeCommitRef {
    pub repo_common_dir: PathBuf,
    pub repo_work_dir: PathBuf,
    pub repo_name: String,
    pub oid: [u8; 20],
    pub date: NaiveDate,
    pub insertions: u32,
    pub deletions: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MonthlyReportRow {
    pub canonical_id: String,
    pub display_name: String,
    pub emails: Vec<String>,
    pub is_me: bool,
    pub commit_count: u64,
    pub insertions: u64,
    pub deletions: u64,
    pub files_changed: u64,
    pub active_days: u32,
    pub large_commit_count: u32,
    pub reviewed_count: u32,
    pub approved_count: u32,
    pub approval_rate: Option<f32>,
    pub comment_count: u32,
    pub unresolved_count: u32,
    pub reviews_given_count: u32,
    pub reviews_given_files: u64,
    pub reviews_given_lines: u64,
    pub repo_breakdown: Vec<MonthlyMemberRepoBreakdown>,
    pub large_commits: Vec<MonthlyLargeCommitRef>,
    pub received_reviews: Vec<ReviewRecord>,
    pub given_reviews: Vec<ReviewRecord>,
    pub daily_commits: Vec<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MonthlyReportSummary {
    pub member_count: usize,
    pub total_commits: u64,
    pub total_insertions: u64,
    pub total_deletions: u64,
    pub total_reviews: u32,
    pub total_comments: u32,
    pub total_unresolved: u32,
    pub overall_approval_rate: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MonthlyReport {
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
    pub days_in_range: usize,
    pub summary: MonthlyReportSummary,
    pub rows: Vec<MonthlyReportRow>,
}

pub type SelectMonthlyMemberFn = Rc<dyn Fn(Option<String>, &mut Window, &mut App)>;
pub type SelectMonthlyDetailTabFn = Rc<dyn Fn(usize, &mut Window, &mut App)>;
pub type MonthlyColumnWidthsChangedFn =
    Rc<dyn Fn([f32; REPORT_COLUMN_COUNT], &mut Window, &mut App)>;
pub type RevealCommitFn = Rc<dyn Fn(PathBuf, [u8; 20], &mut Window, &mut App)>;
pub type OpenReviewTargetFn = Rc<dyn Fn(ReviewRecord, Option<PathBuf>, &mut Window, &mut App)>;
pub type DeleteReviewRecordFn = Rc<dyn Fn(String, i64, &mut Window, &mut App)>;
pub type ExportFileFn = Rc<dyn Fn(String, Vec<u8>, &mut Window, &mut App)>;
pub type PreviewMarkdownFn = Rc<dyn Fn(String, String, String, &mut Window, &mut App)>;
pub type NotifyToastFn = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type ResolveReviewRepoNameFn = Rc<dyn Fn(&ReviewRecord, &App) -> String>;
pub type ResolveRepoIdForPathFn = Rc<dyn Fn(&Path, &App) -> Option<String>>;
pub type LedgerStoreFn = Rc<dyn Fn(&App) -> Option<Arc<dyn ReviewLedgerStore>>>;
pub type AsyncReviewStoreFn = Rc<dyn Fn(&App) -> Option<Rc<dyn AsyncReviewStore>>>;
pub type FormatReviewMarkdownFn = Rc<dyn Fn(&ReviewRecord, &App) -> (String, String, String)>;
pub type AsyncFormatReviewMarkdownFn =
    Rc<dyn Fn(ReviewRecord, &App) -> Pin<Box<dyn Future<Output = (String, String, String)>>>>;

#[derive(Clone)]
pub struct ReviewReportHostCallbacks {
    pub ledger_store: LedgerStoreFn,
    pub async_review_store: Option<AsyncReviewStoreFn>,
    pub resolve_review_repo_name: ResolveReviewRepoNameFn,
    pub resolve_repo_id_for_path: ResolveRepoIdForPathFn,
    pub format_review_markdown: FormatReviewMarkdownFn,
    pub format_review_markdown_async: Option<AsyncFormatReviewMarkdownFn>,
    pub on_open_review_target: OpenReviewTargetFn,
}

pub struct MonthlyReportProps<'a> {
    pub report: &'a MonthlyReport,
    pub scope_label: &'a str,
    pub selected_member: Option<&'a str>,
    pub detail_tab: usize,
    pub column_widths: [f32; REPORT_COLUMN_COUNT],
}

pub struct MonthlyReportCallbacks {
    pub on_select_member: SelectMonthlyMemberFn,
    pub on_select_detail_tab: SelectMonthlyDetailTabFn,
    pub on_column_widths_changed: MonthlyColumnWidthsChangedFn,
    pub on_reveal_commit: RevealCommitFn,
    pub on_open_review_target: OpenReviewTargetFn,
    pub on_delete_review_record: DeleteReviewRecordFn,
    pub on_export_file: ExportFileFn,
    pub on_preview_markdown: PreviewMarkdownFn,
    pub on_notify_toast: NotifyToastFn,
    pub resolve_review_repo_name: ResolveReviewRepoNameFn,
    pub format_review_markdown: FormatReviewMarkdownFn,
    pub format_review_markdown_async: Option<AsyncFormatReviewMarkdownFn>,
}

/// Plugin-provided renderer for the Hub Output & Code Review Report page.
pub trait ReviewMonthlyReportRenderer {
    fn render_report(
        &self,
        props: ActivityReportProps<'_>,
        activity_callbacks: ActivityReportHostCallbacks,
        review_callbacks: ReviewReportHostCallbacks,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement;
}

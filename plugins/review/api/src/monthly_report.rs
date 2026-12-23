use std::path::PathBuf;

use chrono::NaiveDate;
use githunk_plugin_review_ledger::ReviewRecord;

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

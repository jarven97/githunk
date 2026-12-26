//! Generic commit-output report contract shared between `githunk-activity`
//! and reporting plugins (such as Code Review) without coupling activity to
//! any review types or ledger storage.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use githunk_backend::RepoServiceBundle;
use githunk_plugin_api::ServiceKey;
use gpui_kit::{AnyElement, App, Window};

pub const ACTIVITY_REPORT_COLUMN_COUNT: usize = 9;
pub const DEFAULT_ACTIVITY_REPORT_COLUMN_WIDTHS: [f32; ACTIVITY_REPORT_COLUMN_COUNT] =
    [200.0, 84.0, 116.0, 76.0, 76.0, 84.0, 92.0, 108.0, 88.0];
pub const ACTIVITY_REPORT_COLUMN_MIN_WIDTHS: [f32; ACTIVITY_REPORT_COLUMN_COUNT] =
    [120.0, 56.0, 76.0, 52.0, 52.0, 56.0, 60.0, 72.0, 60.0];
pub const ACTIVITY_REPORT_COLUMN_MAX_WIDTHS: [f32; ACTIVITY_REPORT_COLUMN_COUNT] = [
    480.0, 200.0, 240.0, 180.0, 180.0, 180.0, 180.0, 220.0, 180.0,
];

/// Calendar date scalar avoiding a `chrono` dependency in `githunk-shell-services`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ActivityReportDate {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl std::fmt::Display for ActivityReportDate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// Canonicalized author identity returned by `githunk-activity`'s resolver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityResolvedAuthor {
    pub canonical_id: String,
    pub preferred_display_name: Option<String>,
    pub is_me: bool,
}

pub type ActivityResolveAuthorFn = Rc<dyn Fn(&str, &str) -> ActivityResolvedAuthor>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityMemberRepoOutput {
    pub common_dir: PathBuf,
    pub work_dir: PathBuf,
    pub repo_name: String,
    pub commit_count: u64,
    pub insertions: u64,
    pub deletions: u64,
    pub files_changed: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityLargeCommitRef {
    pub repo_common_dir: PathBuf,
    pub repo_work_dir: PathBuf,
    pub repo_name: String,
    pub oid: [u8; 20],
    pub date: ActivityReportDate,
    pub insertions: u32,
    pub deletions: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityMemberOutput {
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
    pub repo_breakdown: Vec<ActivityMemberRepoOutput>,
    pub large_commits: Vec<ActivityLargeCommitRef>,
    pub daily_commits: Vec<u32>,
}

/// Commit-only output snapshot passed from `githunk-activity` to report plugins.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActivityOutputReport {
    pub revision: u64,
    pub invalidation_nonce: u64,
    pub start_date: ActivityReportDate,
    pub end_date: ActivityReportDate,
    pub days_in_range: usize,
    pub selected_repo_work_dirs: Option<Vec<PathBuf>>,
    pub members: Vec<ActivityMemberOutput>,
}

pub struct ActivityReportProps<'a> {
    pub output: &'a ActivityOutputReport,
    pub scope_label: &'a str,
    pub column_widths: [f32; ACTIVITY_REPORT_COLUMN_COUNT],
}

pub type ActivityReportColumnWidthsChangedFn =
    Rc<dyn Fn([f32; ACTIVITY_REPORT_COLUMN_COUNT], &mut Window, &mut App)>;
pub type ActivityReportRevealCommitFn = Rc<dyn Fn(PathBuf, [u8; 20], &mut Window, &mut App)>;
pub type ActivityReportExportFileFn = Rc<dyn Fn(String, Vec<u8>, &mut Window, &mut App)>;
pub type ActivityReportPreviewMarkdownFn =
    Rc<dyn Fn(String, String, String, &mut Window, &mut App)>;
pub type ActivityReportNotifyToastFn = Rc<dyn Fn(String, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct ActivityReportHostCallbacks {
    pub resolve_author: ActivityResolveAuthorFn,
    pub on_column_widths_changed: ActivityReportColumnWidthsChangedFn,
    pub on_reveal_commit: ActivityReportRevealCommitFn,
    pub on_export_file: ActivityReportExportFileFn,
    pub on_preview_markdown: ActivityReportPreviewMarkdownFn,
    pub on_notify_toast: ActivityReportNotifyToastFn,
}

pub type RenderActivityReportFn = Rc<
    dyn Fn(
        ActivityReportProps<'_>,
        ActivityReportHostCallbacks,
        &mut Window,
        &mut App,
    ) -> Option<AnyElement>,
>;

pub type ResolveReportRepoNameFn = Rc<dyn Fn(&str, Option<&str>, &App) -> String>;
pub type ResolveReportRepoIdForPathFn = Rc<dyn Fn(&Path, &App) -> Option<String>>;
pub type ResolveReportWorkDirBundleFn =
    Rc<dyn Fn(&str, Option<&str>, &App) -> Option<(PathBuf, Rc<RepoServiceBundle>)>>;
pub type OpenReportRepoTargetFn = Rc<dyn Fn(&str, Option<&str>, &mut App) -> Option<(u64, bool)>>;

/// Domain-neutral host callbacks passed from `AppShell` to report plugins so
/// `githunk-workbench` never needs to import review-specific types.
#[derive(Clone)]
pub struct ActivityReportHostBridge {
    pub resolve_repo_display_name: ResolveReportRepoNameFn,
    pub resolve_repo_id_for_path: ResolveReportRepoIdForPathFn,
    pub resolve_repo_work_dir_and_bundle: ResolveReportWorkDirBundleFn,
    pub open_repo_for_target: OpenReportRepoTargetFn,
}

/// Plugin-provided renderer for the Hub Output & Report page.
pub trait ActivityReportRendererService: 'static {
    fn render_report(
        &self,
        props: ActivityReportProps<'_>,
        activity_callbacks: ActivityReportHostCallbacks,
        host_bridge: ActivityReportHostBridge,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement;
}

pub struct ActivityReportRendererServiceKey;

impl ServiceKey for ActivityReportRendererServiceKey {
    type Service = dyn ActivityReportRendererService;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_report_date_formats_and_orders_chronologically() {
        let d1 = ActivityReportDate {
            year: 2026,
            month: 1,
            day: 5,
        };
        let d2 = ActivityReportDate {
            year: 2026,
            month: 12,
            day: 26,
        };
        assert_eq!(d1.to_string(), "2026-01-05");
        assert_eq!(d2.to_string(), "2026-12-26");
        assert!(d1 < d2);
        assert_eq!(ActivityReportDate::default().to_string(), "0000-00-00");
    }

    #[test]
    fn activity_report_column_width_bounds_are_consistent() {
        for i in 0..ACTIVITY_REPORT_COLUMN_COUNT {
            assert!(
                ACTIVITY_REPORT_COLUMN_MIN_WIDTHS[i] <= DEFAULT_ACTIVITY_REPORT_COLUMN_WIDTHS[i],
                "column {i} min exceeds default"
            );
            assert!(
                DEFAULT_ACTIVITY_REPORT_COLUMN_WIDTHS[i] <= ACTIVITY_REPORT_COLUMN_MAX_WIDTHS[i],
                "column {i} default exceeds max"
            );
        }
    }

    #[test]
    fn activity_output_report_default_is_empty() {
        let report = ActivityOutputReport::default();
        assert_eq!(report.revision, 0);
        assert_eq!(report.invalidation_nonce, 0);
        assert!(report.members.is_empty());
        assert!(report.selected_repo_work_dirs.is_none());
    }
}

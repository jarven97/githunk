use githunk_plugin_review_api::{
    MonthlyReport, MonthlyReportMarkdownLabels, ReviewRecord, escape_markdown_text,
    format_monthly_report_markdown_with_labels,
};

pub(crate) use githunk_plugin_review_api::format_comment_line_suffix;
pub use githunk_plugin_review_api::format_monthly_report_csv_bytes;

pub fn format_monthly_report_markdown(
    report: &MonthlyReport,
    scope_label: &str,
    resolve_repo_name: impl Fn(&ReviewRecord) -> String,
) -> String {
    let safe_scope = escape_markdown_text(scope_label);
    let approval_str = report
        .summary
        .overall_approval_rate
        .map(|rate| format!("{rate:.0}%"))
        .unwrap_or_else(|| "—".to_owned());
    let labels = MonthlyReportMarkdownLabels {
        title: rust_i18n::t!(
            "report.export_md_title",
            start = report.start_date.format("%Y-%m-%d").to_string(),
            end = report.end_date.format("%Y-%m-%d").to_string()
        )
        .to_string(),
        scope_line: rust_i18n::t!("report.export_md_scope", scope = safe_scope).to_string(),
        summary_line: rust_i18n::t!(
            "report.export_md_summary",
            members = report.summary.member_count,
            commits = report.summary.total_commits,
            ins = report.summary.total_insertions,
            del = report.summary.total_deletions,
            reviews = report.summary.total_reviews,
            blockers = report.summary.total_blockers,
            majors = report.summary.total_majors,
            suggestions = report.summary.total_suggestions,
            rate = approval_str
        )
        .to_string(),
        table_header: rust_i18n::t!("report.export_md_table_header").to_string(),
        severity_blocker: rust_i18n::t!("inspector.severity_blocker").to_string(),
        severity_major: rust_i18n::t!("inspector.severity_major").to_string(),
        highlights_heading: rust_i18n::t!("report.export_md_highlights_heading").to_string(),
    };
    format_monthly_report_markdown_with_labels(report, &labels, resolve_repo_name)
}

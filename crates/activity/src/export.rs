use std::fmt::Write as _;

use githunk_review_ledger::ReviewRecord;

use crate::model::MonthlyReport;

pub fn format_monthly_report_markdown(
    report: &MonthlyReport,
    scope_label: &str,
    resolve_repo_name: impl Fn(&ReviewRecord) -> String,
) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# 产出与 Code Review 报表（{} ~ {}）",
        report.start_date.format("%Y-%m-%d"),
        report.end_date.format("%Y-%m-%d")
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "- 统计范围：{scope_label}");
    let approval_str = report
        .summary
        .overall_approval_rate
        .map(|rate| format!("{rate:.0}%"))
        .unwrap_or_else(|| "—".to_owned());
    let _ = writeln!(
        out,
        "- 团队汇总：参与 **{}** 人 | 总提交 **{}** | 代码 **+{} / -{}** | 完成审阅 **{}** 次 | 问题 **{} 阻断 / {} 一般 / {} 建议** | 一次通过率 **{approval_str}**",
        report.summary.member_count,
        report.summary.total_commits,
        report.summary.total_insertions,
        report.summary.total_deletions,
        report.summary.total_reviews,
        report.summary.total_blockers,
        report.summary.total_majors,
        report.summary.total_suggestions,
    );
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "| 人员 | 提交数 | 代码变更 (+/-) | 活跃天数 | 大提交 | 被审次数 | 一次通过率 | 问题 (阻/般/建) | 审阅他人 |"
    );
    let _ = writeln!(
        out,
        "| --- | --: | --- | --: | --: | --: | --: | --- | --: |"
    );

    for row in &report.rows {
        let rate = row
            .approval_rate
            .map(|value| format!("{value:.0}%"))
            .unwrap_or_else(|| "—".to_owned());
        let name = row.display_name.replace('|', "\\|");
        let _ = writeln!(
            out,
            "| {name} | {} | +{} / -{} | {} | {} | {} | {rate} | {} / {} / {} | {} |",
            row.commit_count,
            row.insertions,
            row.deletions,
            row.active_days,
            row.large_commit_count,
            row.reviewed_count,
            row.blockers,
            row.majors,
            row.suggestions,
            row.reviews_given_count
        );
    }

    let mut highlights = Vec::new();
    for row in &report.rows {
        for review in &row.received_reviews {
            let repo_name = resolve_repo_name(review);
            for comment in &review.comments {
                if matches!(
                    comment.severity,
                    githunk_review_ledger::ReviewSeverity::Blocker
                        | githunk_review_ledger::ReviewSeverity::Major
                ) {
                    let sev = match comment.severity {
                        githunk_review_ledger::ReviewSeverity::Blocker => "阻断",
                        githunk_review_ledger::ReviewSeverity::Major => "一般",
                        _ => "",
                    };
                    let line = format_comment_line_suffix(comment.start_line, comment.end_line);
                    highlights.push(format!(
                        "- **{}** [`{}`] `[{sev}]` `{}{line}`: {}",
                        row.display_name,
                        repo_name,
                        comment.path,
                        comment.body.trim().replace('\n', " ")
                    ));
                }
            }
        }
    }
    if !highlights.is_empty() {
        let _ = writeln!(out);
        let _ = writeln!(out, "## 阻断 / 一般问题摘录");
        for item in highlights {
            let _ = writeln!(out, "{item}");
        }
    }

    out
}

pub(crate) fn format_comment_line_suffix(start: Option<u32>, end: Option<u32>) -> String {
    match (start, end) {
        (Some(s), Some(e)) if e > s => format!(" L{s}–L{e}"),
        (Some(s), _) => format!(" L{s}"),
        (None, Some(e)) => format!(" L{e}"),
        (None, None) => String::new(),
    }
}

pub fn format_monthly_report_csv_bytes(report: &MonthlyReport) -> Vec<u8> {
    let mut csv = String::new();
    csv.push_str(
        "Member,Emails,Commits,Insertions,Deletions,FilesChanged,ActiveDays,LargeCommits,ReviewedCount,ApprovalRatePercent,Blockers,Majors,Suggestions,Notes,ReviewsGiven\r\n",
    );

    for row in &report.rows {
        let emails = row.emails.join("; ");
        let rate = row
            .approval_rate
            .map(|value| format!("{value:.1}"))
            .unwrap_or_default();
        let fields = [
            csv_escape(&row.display_name),
            csv_escape(&emails),
            row.commit_count.to_string(),
            row.insertions.to_string(),
            row.deletions.to_string(),
            row.files_changed.to_string(),
            row.active_days.to_string(),
            row.large_commit_count.to_string(),
            row.reviewed_count.to_string(),
            rate,
            row.blockers.to_string(),
            row.majors.to_string(),
            row.suggestions.to_string(),
            row.notes.to_string(),
            row.reviews_given_count.to_string(),
        ];
        csv.push_str(&fields.join(","));
        csv.push_str("\r\n");
    }

    let mut out = Vec::with_capacity(3 + csv.len());
    out.extend_from_slice(b"\xEF\xBB\xBF");
    out.extend_from_slice(csv.as_bytes());
    out
}

fn csv_escape(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        let escaped = value.replace('"', "\"\"");
        format!("\"{escaped}\"")
    } else {
        value.to_owned()
    }
}

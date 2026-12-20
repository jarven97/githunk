use std::fmt::Write as _;

use githunk_plugin_review_api::ReviewRecord;

use crate::model::MonthlyReport;

fn escape_markdown_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\r' | '\n' | '\t' => out.push(' '),
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\\' | '`' | '*' | '_' | '[' | ']' | '|' => {
                out.push('\\');
                out.push(ch);
            }
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

fn format_inline_code_span(raw: &str) -> String {
    let sanitized: String = raw
        .chars()
        .filter_map(|c| match c {
            '\r' | '\n' | '\t' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect();
    let mut max_run = 0usize;
    let mut run = 0usize;
    for ch in sanitized.chars() {
        if ch == '`' {
            run += 1;
            max_run = max_run.max(run);
        } else {
            run = 0;
        }
    }
    let fence = "`".repeat(max_run + 1);
    if sanitized.starts_with('`') || sanitized.ends_with('`') {
        format!("{fence} {sanitized} {fence}")
    } else {
        format!("{fence}{sanitized}{fence}")
    }
}

pub fn format_monthly_report_markdown(
    report: &MonthlyReport,
    scope_label: &str,
    resolve_repo_name: impl Fn(&ReviewRecord) -> String,
) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# {}",
        rust_i18n::t!(
            "activity.export_md.title",
            start = report.start_date.format("%Y-%m-%d").to_string(),
            end = report.end_date.format("%Y-%m-%d").to_string()
        )
    );
    let _ = writeln!(out);
    let safe_scope = escape_markdown_text(scope_label);
    let _ = writeln!(
        out,
        "- {}",
        rust_i18n::t!("activity.export_md.scope", scope = safe_scope)
    );
    let approval_str = report
        .summary
        .overall_approval_rate
        .map(|rate| format!("{rate:.0}%"))
        .unwrap_or_else(|| "—".to_owned());
    let _ = writeln!(
        out,
        "- {}",
        rust_i18n::t!(
            "activity.export_md.summary",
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
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "{}", rust_i18n::t!("activity.export_md.table_header"));
    let _ = writeln!(
        out,
        "| --- | --: | --- | --: | --: | --: | --: | --- | --: |"
    );

    for row in &report.rows {
        let rate = row
            .approval_rate
            .map(|value| format!("{value:.0}%"))
            .unwrap_or_else(|| "—".to_owned());
        let name = escape_markdown_text(&row.display_name);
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
                    githunk_plugin_review_api::ReviewSeverity::Blocker
                        | githunk_plugin_review_api::ReviewSeverity::Major
                ) {
                    let sev = match comment.severity {
                        githunk_plugin_review_api::ReviewSeverity::Blocker => {
                            rust_i18n::t!("activity.review.severity_blocker").to_string()
                        }
                        githunk_plugin_review_api::ReviewSeverity::Major => {
                            rust_i18n::t!("activity.review.severity_major").to_string()
                        }
                        _ => String::new(),
                    };
                    let line = format_comment_line_suffix(comment.start_line, comment.end_line);
                    let code_repo = format_inline_code_span(&repo_name);
                    let code_path = format_inline_code_span(&format!("{}{line}", comment.path));
                    let safe_author = escape_markdown_text(&row.display_name);
                    let safe_body = escape_markdown_text(comment.body.trim());
                    highlights.push(format!(
                        "- **{safe_author}** [{code_repo}] `[{sev}]` {code_path}: {safe_body}"
                    ));
                }
            }
        }
    }
    if !highlights.is_empty() {
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "{}",
            rust_i18n::t!("activity.export_md.highlights_heading")
        );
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
    let guarded = if value
        .trim_start_matches(' ')
        .starts_with(['=', '+', '-', '@', '\t', '\r'])
    {
        std::borrow::Cow::Owned(format!("'{value}"))
    } else {
        std::borrow::Cow::Borrowed(value)
    };
    if guarded.contains([',', '"', '\n', '\r']) {
        let escaped = guarded.replace('"', "\"\"");
        format!("\"{escaped}\"")
    } else {
        guarded.into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_escaping_blocks_html_table_and_code_breakout() {
        let escaped = escape_markdown_text("Alice\n| injected |\r<script>x</script>[p](q)");
        assert!(!escaped.contains('\n'));
        assert!(!escaped.contains('\r'));
        assert!(!escaped.contains("<script>"));
        assert!(escaped.contains("&lt;script&gt;"));
        assert!(escaped.contains("\\|"));
        assert!(escaped.contains("\\[p\\]"));

        assert_eq!(format_inline_code_span("a`b\nc"), "``a`b c``");
        assert_eq!(format_inline_code_span("`backtick`"), "`` `backtick` ``");
    }
}

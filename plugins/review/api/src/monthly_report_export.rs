use std::fmt::Write as _;

use githunk_plugin_review_ledger::{ReviewRecord, ReviewSeverity};

use crate::MonthlyReport;

/// Localized strings supplied by a caller when rendering a [`MonthlyReport`] to Markdown.
#[derive(Clone, Debug)]
pub struct MonthlyReportMarkdownLabels {
    pub title: String,
    pub scope_line: String,
    pub summary_line: String,
    pub table_header: String,
    pub severity_blocker: String,
    pub severity_major: String,
    pub highlights_heading: String,
}

/// Escapes untrusted text for safe inline embedding inside Markdown tables and lists.
pub fn escape_markdown_text(raw: &str) -> String {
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

/// Wraps text in a Markdown inline code span using a backtick fence wider than
/// any consecutive backtick run in `raw`.
pub fn format_inline_code_span(raw: &str) -> String {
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

/// Formats a review comment's optional line range suffix (e.g. `" L12–L20"` or `" L12"`).
pub fn format_comment_line_suffix(start: Option<u32>, end: Option<u32>) -> String {
    match (start, end) {
        (Some(s), Some(e)) if e > s => format!(" L{s}–L{e}"),
        (Some(s), _) => format!(" L{s}"),
        (None, Some(e)) => format!(" L{e}"),
        (None, None) => String::new(),
    }
}

/// Renders a [`MonthlyReport`] to Markdown using caller-supplied localized labels.
pub fn format_monthly_report_markdown_with_labels(
    report: &MonthlyReport,
    labels: &MonthlyReportMarkdownLabels,
    resolve_repo_name: impl Fn(&ReviewRecord) -> String,
) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# {}", labels.title);
    let _ = writeln!(out);
    let _ = writeln!(out, "- {}", labels.scope_line);
    let _ = writeln!(out, "- {}", labels.summary_line);
    let _ = writeln!(out);
    let _ = writeln!(out, "{}", labels.table_header);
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
                    ReviewSeverity::Blocker | ReviewSeverity::Major
                ) {
                    let sev = match comment.severity {
                        ReviewSeverity::Blocker => &labels.severity_blocker,
                        ReviewSeverity::Major => &labels.severity_major,
                        _ => "",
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
        let _ = writeln!(out, "{}", labels.highlights_heading);
        for item in highlights {
            let _ = writeln!(out, "{item}");
        }
    }

    out
}

/// Renders a [`MonthlyReport`] to UTF-8 CSV bytes with a BOM and formula-injection guards.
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
    use crate::{MonthlyReportRow, MonthlyReportSummary};
    use chrono::NaiveDate;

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
        assert_eq!(format_comment_line_suffix(Some(10), Some(15)), " L10–L15");
        assert_eq!(format_comment_line_suffix(Some(10), None), " L10");
        assert_eq!(format_comment_line_suffix(None, Some(7)), " L7");
        assert_eq!(format_comment_line_suffix(None, None), "");
    }

    #[test]
    fn csv_export_guards_formula_injection_and_quotes() {
        let report = MonthlyReport {
            start_date: NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            end_date: NaiveDate::from_ymd_opt(2026, 1, 31).unwrap(),
            days_in_range: 31,
            summary: MonthlyReportSummary::default(),
            rows: vec![
                MonthlyReportRow {
                    canonical_id: "id1".to_owned(),
                    display_name: "=SUM(A1:A2)".to_owned(),
                    emails: vec!["+evil@example.com".to_owned()],
                    is_me: false,
                    commit_count: 1,
                    insertions: 2,
                    deletions: 3,
                    files_changed: 1,
                    active_days: 1,
                    large_commit_count: 0,
                    reviewed_count: 0,
                    approved_count: 0,
                    approval_rate: None,
                    blockers: 0,
                    majors: 0,
                    suggestions: 0,
                    notes: 0,
                    reviews_given_count: 0,
                    reviews_given_files: 0,
                    reviews_given_lines: 0,
                    repo_breakdown: Vec::new(),
                    large_commits: Vec::new(),
                    received_reviews: Vec::new(),
                    given_reviews: Vec::new(),
                    daily_commits: Vec::new(),
                },
                MonthlyReportRow {
                    canonical_id: "id2".to_owned(),
                    display_name: "@cmd, \"quoted\"".to_owned(),
                    emails: vec!["-neg@example.com".to_owned()],
                    is_me: false,
                    commit_count: 0,
                    insertions: 0,
                    deletions: 0,
                    files_changed: 0,
                    active_days: 0,
                    large_commit_count: 0,
                    reviewed_count: 0,
                    approved_count: 0,
                    approval_rate: Some(100.0),
                    blockers: 0,
                    majors: 0,
                    suggestions: 0,
                    notes: 0,
                    reviews_given_count: 0,
                    reviews_given_files: 0,
                    reviews_given_lines: 0,
                    repo_breakdown: Vec::new(),
                    large_commits: Vec::new(),
                    received_reviews: Vec::new(),
                    given_reviews: Vec::new(),
                    daily_commits: Vec::new(),
                },
            ],
        };
        let bytes = format_monthly_report_csv_bytes(&report);
        assert!(bytes.starts_with(b"\xEF\xBB\xBF"));
        let csv = std::str::from_utf8(&bytes[3..]).unwrap();
        assert!(csv.contains("'=SUM(A1:A2),'+evil@example.com,"));
        assert!(csv.contains("\"'@cmd, \"\"quoted\"\"\",'-neg@example.com,"));
    }
}

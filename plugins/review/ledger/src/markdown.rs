use std::collections::HashMap;
use std::fmt::Write as _;

use chrono::{Local, TimeZone, Utc};

use crate::model::{
    ReviewCategory, ReviewComment, ReviewRecord, ReviewSeverity, ReviewTarget, ReviewVerdict,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MarkdownLocale {
    #[default]
    ZhCn,
    En,
}

impl MarkdownLocale {
    pub fn from_locale(locale: &str) -> Self {
        if locale.trim().to_ascii_lowercase().starts_with("zh") {
            Self::ZhCn
        } else {
            Self::En
        }
    }

    fn is_zh(self) -> bool {
        matches!(self, Self::ZhCn)
    }
}

pub struct ReviewMarkdownInput<'a> {
    pub record: &'a ReviewRecord,
    pub repo_display_name: &'a str,
    pub excerpts: &'a HashMap<String, String>,
}

pub fn format_review_markdown(
    record: &ReviewRecord,
    repo_display_name: &str,
    excerpts: &HashMap<String, String>,
) -> String {
    format_review_markdown_with_locale(record, repo_display_name, excerpts, MarkdownLocale::ZhCn)
}

pub fn format_review_markdown_with_locale(
    record: &ReviewRecord,
    repo_display_name: &str,
    excerpts: &HashMap<String, String>,
    locale: MarkdownLocale,
) -> String {
    let mut out = String::new();
    let target_label = match &record.target {
        ReviewTarget::Commit { oid } => format!("`{}`", short_oid(oid)),
        ReviewTarget::CommitRange {
            base_oid,
            target_oid,
            branch_name,
        } => match branch_name {
            Some(branch) => format!(
                "`{branch}`: `{}..{}`",
                short_oid(base_oid),
                short_oid(target_oid)
            ),
            None => format!("`{}..{}`", short_oid(base_oid), short_oid(target_oid)),
        },
        ReviewTarget::PullRequest { number, title, .. } => format!("PR #{number}: {title}"),
    };

    if locale.is_zh() {
        let _ = writeln!(
            out,
            "### Code Review 意见 — `{repo_display_name}` ({target_label})"
        );
    } else {
        let _ = writeln!(
            out,
            "### Code Review Feedback — `{repo_display_name}` ({target_label})"
        );
    }

    let counts = record.issue_counts();
    let verdict_label = verdict_label(record.verdict, locale);
    if locale.is_zh() {
        let _ = writeln!(
            out,
            "- 结论：**{verdict_label}**（阻断 {} · 一般 {} · 建议 {} · 备注 {}）",
            counts.blockers, counts.majors, counts.suggestions, counts.notes
        );
    } else {
        let _ = writeln!(
            out,
            "- Verdict: **{verdict_label}** (Blocker {} · Major {} · Suggestion {} · Note {})",
            counts.blockers, counts.majors, counts.suggestions, counts.notes
        );
    }
    if !record.reviewer.name.trim().is_empty() {
        if locale.is_zh() {
            let _ = writeln!(out, "- 评审人：{}", record.reviewer.name.trim());
        } else {
            let _ = writeln!(out, "- Reviewer: {}", record.reviewer.name.trim());
        }
    }
    let reviewees: Vec<&str> = record
        .reviewees
        .iter()
        .map(|author| author.name.trim())
        .filter(|name| !name.is_empty())
        .collect();
    if !reviewees.is_empty() {
        if locale.is_zh() {
            let _ = writeln!(out, "- 作者：{}", reviewees.join(", "));
        } else {
            let _ = writeln!(out, "- Author: {}", reviewees.join(", "));
        }
    }
    if let Some(time_label) = format_timestamp(record.updated_at.max(record.created_at)) {
        if locale.is_zh() {
            let _ = writeln!(out, "- 时间：{time_label}");
        } else {
            let _ = writeln!(out, "- Time: {time_label}");
        }
    }
    if record.total_files > 0
        || record.covered_commits > 0
        || record.covered_insertions > 0
        || record.covered_deletions > 0
    {
        if locale.is_zh() {
            let _ = writeln!(
                out,
                "- 覆盖范围：{} 文件 · {} commits（+{} / -{}）",
                record.total_files,
                record.covered_commits,
                record.covered_insertions,
                record.covered_deletions
            );
        } else {
            let _ = writeln!(
                out,
                "- Coverage: {} files · {} commits (+{} / -{})",
                record.total_files,
                record.covered_commits,
                record.covered_insertions,
                record.covered_deletions
            );
        }
    }
    if !record.summary.trim().is_empty() {
        if locale.is_zh() {
            let _ = writeln!(out, "- 总结：{}", record.summary.trim());
        } else {
            let _ = writeln!(out, "- Summary: {}", record.summary.trim());
        }
    }

    if record.comments.is_empty() {
        return out;
    }

    let mut file_order: Vec<&str> = Vec::new();
    let mut by_file: HashMap<&str, Vec<&ReviewComment>> = HashMap::new();
    for comment in &record.comments {
        let path = comment.path.as_str();
        if !by_file.contains_key(path) {
            file_order.push(path);
        }
        by_file.entry(path).or_default().push(comment);
    }

    for path in file_order {
        let Some(mut comments) = by_file.remove(path) else {
            continue;
        };
        comments.sort_by_key(|comment| (comment.start_line.unwrap_or(0), comment.created_at));
        let _ = writeln!(out);
        let _ = writeln!(out, "#### `{path}`");
        for (ix, comment) in comments.iter().enumerate() {
            let line_label = format_line_range(comment.start_line, comment.end_line);
            let sev = severity_label(comment.severity, locale);
            let cat = category_label(comment.category);
            let resolved_suffix = if comment.resolved {
                if locale.is_zh() {
                    " [已解决]"
                } else {
                    " [Resolved]"
                }
            } else {
                ""
            };
            if line_label.is_empty() {
                let _ = writeln!(out, "{}. **[{sev}][{cat}]**{resolved_suffix}", ix + 1);
            } else {
                let _ = writeln!(
                    out,
                    "{}. **[{sev}][{cat}] {line_label}**{resolved_suffix}",
                    ix + 1
                );
            }
            for line in comment.body.trim().lines() {
                let _ = writeln!(out, "   > {line}");
            }
            let resolved_excerpt = excerpts
                .get(&comment.id)
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty())
                .or_else(|| {
                    comment
                        .code_excerpt
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                });
            if let Some(excerpt) = resolved_excerpt {
                let lang = fence_language(path);
                let marker = backtick_fence(excerpt);
                let _ = writeln!(out, "   {marker}{lang}");
                for line in clean_code_excerpt_lines(excerpt, lang) {
                    let _ = writeln!(out, "   {line}");
                }
                let _ = writeln!(out, "   {marker}");
            }
        }
    }

    out
}

/// Formats a single review comment into concise, Agent-friendly structured
/// Markdown containing file path, repository/branch/commit base, old/new line
/// range, severity/category metadata, comment text, and optional code/hunk snippet.
pub fn format_single_comment_markdown(
    repo_display_name: &str,
    target: &ReviewTarget,
    comment: &ReviewComment,
    code_excerpt: Option<&str>,
) -> String {
    format_single_comment_markdown_with_locale(
        repo_display_name,
        target,
        comment,
        code_excerpt,
        MarkdownLocale::ZhCn,
    )
}

pub fn format_single_comment_markdown_with_locale(
    repo_display_name: &str,
    target: &ReviewTarget,
    comment: &ReviewComment,
    code_excerpt: Option<&str>,
    locale: MarkdownLocale,
) -> String {
    let mut out = String::new();
    let target_label = match target {
        ReviewTarget::Commit { oid } => format!("`{}`", short_oid(oid)),
        ReviewTarget::CommitRange {
            base_oid,
            target_oid,
            branch_name,
        } => match branch_name {
            Some(branch) => format!(
                "`{branch}` (`{}..{}`)",
                short_oid(base_oid),
                short_oid(target_oid)
            ),
            None => format!("`{}..{}`", short_oid(base_oid), short_oid(target_oid)),
        },
        ReviewTarget::PullRequest { number, title, .. } => format!("PR #{number}: {title}"),
    };

    let line_range = format_line_range(comment.start_line, comment.end_line);
    let side_label = match comment.side.as_deref() {
        Some("original") => Some("old"),
        Some("modified") => Some("new"),
        Some(other) if !other.trim().is_empty() => Some(other.trim()),
        _ => None,
    };
    let location = match (side_label, line_range.is_empty()) {
        (Some(side), false) => format!("{line_range} ({side})"),
        (None, false) => line_range,
        (_, true) => "File level".to_owned(),
    };

    let sev = severity_label(comment.severity, locale);
    let cat = category_label(comment.category);
    let resolved_suffix = if comment.resolved {
        if locale.is_zh() {
            " [已解决]"
        } else {
            " [Resolved]"
        }
    } else {
        ""
    };

    let _ = writeln!(out, "- File: `{}`", comment.path);
    let _ = writeln!(out, "- Context: `{repo_display_name}` · {target_label}");
    let _ = writeln!(out, "- Location: {location}");
    let _ = writeln!(out, "- Tag: **[{sev}][{cat}]**{resolved_suffix}");

    let body = comment.body.trim();
    if !body.is_empty() {
        let _ = writeln!(out);
        for line in body.lines() {
            let _ = writeln!(out, "> {line}");
        }
    }

    let resolved_excerpt = code_excerpt.filter(|s| !s.trim().is_empty()).or_else(|| {
        comment
            .code_excerpt
            .as_deref()
            .filter(|s| !s.trim().is_empty())
    });
    if let Some(excerpt) = resolved_excerpt {
        let lang = fence_language(&comment.path);
        let is_diff = looks_like_diff_excerpt(excerpt, lang);
        let fence = if is_diff { "diff" } else { lang };
        let marker = backtick_fence(excerpt);
        let _ = writeln!(out);
        let _ = writeln!(out, "{marker}{fence}");
        for line in excerpt.lines() {
            let _ = writeln!(out, "{line}");
        }
        let _ = writeln!(out, "{marker}");
    }

    out
}

pub fn suggested_review_markdown_filename(
    record: &ReviewRecord,
    repo_display_name: &str,
) -> String {
    let repo = sanitize_filename_segment(repo_display_name);
    let target = match &record.target {
        ReviewTarget::Commit { oid } => short_oid(oid).to_owned(),
        ReviewTarget::CommitRange {
            target_oid,
            branch_name,
            ..
        } => match branch_name {
            Some(branch) => format!(
                "{}-{}",
                sanitize_filename_segment(branch),
                short_oid(target_oid)
            ),
            None => short_oid(target_oid).to_owned(),
        },
        ReviewTarget::PullRequest { number, .. } => format!("pr-{number}"),
    };
    let date = format_date_compact(record.updated_at.max(record.created_at))
        .unwrap_or_else(|| "export".to_owned());
    format!("review-{repo}-{target}-{date}.md")
}

pub fn format_multi_repo_review_markdown(
    items: &[ReviewMarkdownInput<'_>],
    title: Option<&str>,
) -> String {
    format_multi_repo_review_markdown_with_locale(items, title, MarkdownLocale::ZhCn)
}

pub fn format_multi_repo_review_markdown_with_locale(
    items: &[ReviewMarkdownInput<'_>],
    title: Option<&str>,
    locale: MarkdownLocale,
) -> String {
    let mut out = String::new();
    let default_heading = if locale.is_zh() {
        "多仓库 Code Review 汇总"
    } else {
        "Multi-Repo Code Review Summary"
    };
    let heading = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_heading);
    let _ = writeln!(out, "# {heading}");
    let _ = writeln!(out);

    let mut total_blockers = 0usize;
    let mut total_majors = 0usize;
    let mut total_suggestions = 0usize;
    let mut total_notes = 0usize;
    for item in items {
        let counts = item.record.issue_counts();
        total_blockers += counts.blockers;
        total_majors += counts.majors;
        total_suggestions += counts.suggestions;
        total_notes += counts.notes;
    }

    if locale.is_zh() {
        let _ = writeln!(
            out,
            "- 涉及仓库：**{} 个** · 总计：阻断 {} · 一般 {} · 建议 {} · 备注 {}",
            items.len(),
            total_blockers,
            total_majors,
            total_suggestions,
            total_notes
        );
    } else {
        let _ = writeln!(
            out,
            "- Repositories: **{}** · Total: Blocker {} · Major {} · Suggestion {} · Note {}",
            items.len(),
            total_blockers,
            total_majors,
            total_suggestions,
            total_notes
        );
    }
    if !items.is_empty() {
        let _ = writeln!(out);
        if locale.is_zh() {
            let _ = writeln!(
                out,
                "| 仓库 | 评审目标 | 结论 | 阻断 | 一般 | 建议 | 备注 |"
            );
        } else {
            let _ = writeln!(
                out,
                "| Repository | Target | Verdict | Blocker | Major | Suggestion | Note |"
            );
        }
        let _ = writeln!(out, "| --- | --- | --- | ---: | ---: | ---: | ---: |");
        for item in items {
            let record = item.record;
            let counts = record.issue_counts();
            let target_label = match &record.target {
                ReviewTarget::Commit { oid } => format!("`{}`", short_oid(oid)),
                ReviewTarget::CommitRange {
                    base_oid,
                    target_oid,
                    branch_name,
                } => match branch_name {
                    Some(branch) => format!(
                        "`{branch}`: `{}..{}`",
                        short_oid(base_oid),
                        short_oid(target_oid)
                    ),
                    None => format!("`{}..{}`", short_oid(base_oid), short_oid(target_oid)),
                },
                ReviewTarget::PullRequest { number, title, .. } => format!("PR #{number}: {title}"),
            };
            let verdict = verdict_label(record.verdict, locale);
            let _ = writeln!(
                out,
                "| `{}` | {} | {} | {} | {} | {} | {} |",
                escape_markdown_table_cell(item.repo_display_name),
                escape_markdown_table_cell(&target_label),
                escape_markdown_table_cell(verdict),
                counts.blockers,
                counts.majors,
                counts.suggestions,
                counts.notes
            );
        }
    }

    for item in items {
        let _ = writeln!(out);
        let _ = writeln!(out, "---");
        let _ = writeln!(out);
        out.push_str(
            format_review_markdown_with_locale(
                item.record,
                item.repo_display_name,
                item.excerpts,
                locale,
            )
            .trim_end(),
        );
        out.push('\n');
    }

    out
}

pub fn suggested_multi_repo_review_markdown_filename(
    records: &[ReviewRecord],
    title: Option<&str>,
) -> String {
    let prefix = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(sanitize_filename_segment)
        .filter(|s| s != "repo")
        .unwrap_or_else(|| format!("multi-repo-{}repos", records.len()));
    let latest_ts = records
        .iter()
        .map(|r| r.updated_at.max(r.created_at))
        .max()
        .unwrap_or(0);
    let date = format_date_compact(latest_ts).unwrap_or_else(|| "export".to_owned());
    format!("review-{prefix}-{date}.md")
}

fn sanitize_filename_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "repo".to_owned()
    } else {
        out
    }
}

fn format_timestamp(ts: i64) -> Option<String> {
    if ts <= 0 {
        return None;
    }
    if let Some(dt) = Local.timestamp_opt(ts, 0).single() {
        return Some(dt.format("%Y-%m-%d %H:%M:%S").to_string());
    }
    Utc.timestamp_opt(ts, 0)
        .single()
        .map(|dt| dt.format("%Y-%m-%d %H:%M:%S UTC").to_string())
}

fn format_date_compact(ts: i64) -> Option<String> {
    if ts <= 0 {
        return None;
    }
    if let Some(dt) = Local.timestamp_opt(ts, 0).single() {
        return Some(dt.format("%Y-%m-%d").to_string());
    }
    Utc.timestamp_opt(ts, 0)
        .single()
        .map(|dt| dt.format("%Y-%m-%d").to_string())
}

fn short_oid(oid: &str) -> &str {
    oid.char_indices()
        .nth(7)
        .map_or(oid, |(idx, _)| &oid[..idx])
}

fn format_line_range(start: Option<u32>, end: Option<u32>) -> String {
    match (start, end) {
        (Some(s), Some(e)) if e > s => format!("L{s}–L{e}"),
        (Some(s), _) => format!("L{s}"),
        (None, Some(e)) => format!("L{e}"),
        (None, None) => String::new(),
    }
}

fn verdict_label(verdict: ReviewVerdict, locale: MarkdownLocale) -> &'static str {
    if locale.is_zh() {
        match verdict {
            ReviewVerdict::Approved => "通过",
            ReviewVerdict::Commented => "有意见通过",
            ReviewVerdict::ChangesRequested => "需修改",
        }
    } else {
        match verdict {
            ReviewVerdict::Approved => "Approved",
            ReviewVerdict::Commented => "Commented",
            ReviewVerdict::ChangesRequested => "Changes Requested",
        }
    }
}

fn severity_label(severity: ReviewSeverity, locale: MarkdownLocale) -> &'static str {
    if locale.is_zh() {
        match severity {
            ReviewSeverity::Blocker => "阻断",
            ReviewSeverity::Major => "一般",
            ReviewSeverity::Suggestion => "建议",
            ReviewSeverity::Note => "备注",
        }
    } else {
        match severity {
            ReviewSeverity::Blocker => "Blocker",
            ReviewSeverity::Major => "Major",
            ReviewSeverity::Suggestion => "Suggestion",
            ReviewSeverity::Note => "Note",
        }
    }
}

fn category_label(category: ReviewCategory) -> &'static str {
    match category {
        ReviewCategory::Bug => "Bug",
        ReviewCategory::Security => "Security",
        ReviewCategory::Performance => "Performance",
        ReviewCategory::Design => "Design",
        ReviewCategory::Style => "Style",
        ReviewCategory::Test => "Test",
        ReviewCategory::General => "General",
    }
}

fn fence_language(path: &str) -> &'static str {
    let file_name = path.rsplit('/').next().unwrap_or(path);
    match file_name.to_ascii_lowercase().as_str() {
        "dockerfile" => return "dockerfile",
        "makefile" => return "makefile",
        _ => {}
    }
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "rs" => "rust",
        "ts" | "tsx" => "ts",
        "js" | "jsx" | "mjs" | "cjs" => "js",
        "py" => "python",
        "go" => "go",
        "c" | "h" => "c",
        "cpp" | "cc" | "cxx" | "hpp" | "hh" => "cpp",
        "swift" => "swift",
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "rb" => "ruby",
        "php" => "php",
        "lua" => "lua",
        "zig" => "zig",
        "css" => "css",
        "scss" => "scss",
        "html" | "htm" => "html",
        "vue" => "vue",
        "svelte" => "svelte",
        "sql" => "sql",
        "proto" => "protobuf",
        "xml" => "xml",
        "json" => "json",
        "yml" | "yaml" => "yaml",
        "toml" => "toml",
        "md" => "markdown",
        "sh" | "bash" | "zsh" => "bash",
        _ => "",
    }
}

fn backtick_fence(excerpt: &str) -> String {
    let mut max_run = 0usize;
    let mut run = 0usize;
    for ch in excerpt.chars() {
        if ch == '`' {
            run += 1;
            max_run = max_run.max(run);
        } else {
            run = 0;
        }
    }
    "`".repeat(max_run.max(2) + 1)
}

fn escape_markdown_table_cell(value: &str) -> String {
    value.replace('|', "\\|").replace(['\r', '\n'], " ")
}

fn clean_code_excerpt_lines<'a>(excerpt: &'a str, lang: &str) -> Vec<&'a str> {
    if !looks_like_diff_excerpt(excerpt, lang) {
        return excerpt.lines().collect();
    }
    excerpt
        .lines()
        .filter(|line| !line.starts_with("@@"))
        .map(|line| {
            line.strip_prefix('+')
                .or_else(|| line.strip_prefix('-'))
                .or_else(|| line.strip_prefix(' '))
                .unwrap_or(line)
        })
        .collect()
}

fn looks_like_diff_excerpt(excerpt: &str, lang: &str) -> bool {
    let mut has_plus = false;
    let mut has_minus = false;
    let mut all_minus_are_md_bullets = true;
    for line in excerpt.lines() {
        if line.is_empty() || line.starts_with("@@") {
            continue;
        }
        if line.starts_with('+') {
            has_plus = true;
        } else if line.starts_with('-') {
            has_minus = true;
            if !line.starts_with("- ") {
                all_minus_are_md_bullets = false;
            }
        } else if !line.starts_with(' ') {
            return false;
        }
    }
    if lang == "markdown" && !has_plus && has_minus && all_minus_are_md_bullets {
        return false;
    }
    has_plus || has_minus
}

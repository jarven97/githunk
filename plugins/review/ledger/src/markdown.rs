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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MarkdownTemplatePreset {
    #[default]
    Standard,
    Compact,
    AiAgent,
    Custom,
}

impl MarkdownTemplatePreset {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Compact => "compact",
            Self::AiAgent => "ai_agent",
            Self::Custom => "custom",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "compact" => Self::Compact,
            "ai_agent" | "ai-agent" | "agent" => Self::AiAgent,
            "custom" => Self::Custom,
            _ => Self::Standard,
        }
    }
}

pub const DEFAULT_CUSTOM_REPORT_TEMPLATE: &str = "\
### Code Review — `{{repo}}` ({{target}})
- Verdict: **{{verdict}}** (Blocker {{blockers}} · Major {{majors}} · Suggestion {{suggestions}} · Note {{notes}})
{{#if reviewer}}- Reviewer: {{reviewer}}
{{/if}}{{#if authors}}- Author: {{authors}}
{{/if}}{{#if time}}- Time: {{time}}
{{/if}}{{#if coverage}}- Coverage: {{coverage}}
{{/if}}{{#if summary}}- Summary: {{summary}}
{{/if}}{{#if comments}}
{{comments}}{{/if}}";

pub const DEFAULT_CUSTOM_COMMENT_TEMPLATE: &str = "\
- **[{{severity}}][{{category}}]** `{{file}}`{{#if location}} ({{location}}){{/if}}{{#if resolved}} [{{resolved}}]{{/if}}
{{#if body_quoted}}{{body_quoted}}
{{/if}}{{#if code_block}}{{code_block}}
{{/if}}";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkdownExportOptions {
    pub locale: MarkdownLocale,
    pub preset: MarkdownTemplatePreset,
    pub include_resolved: bool,
    pub include_code_excerpts: bool,
    pub custom_report_template: Option<String>,
    pub custom_comment_template: Option<String>,
}

impl Default for MarkdownExportOptions {
    fn default() -> Self {
        Self {
            locale: MarkdownLocale::ZhCn,
            preset: MarkdownTemplatePreset::Standard,
            include_resolved: true,
            include_code_excerpts: true,
            custom_report_template: None,
            custom_comment_template: None,
        }
    }
}

pub struct ReviewMarkdownInput<'a> {
    pub record: &'a ReviewRecord,
    pub repo_display_name: &'a str,
    pub excerpts: &'a HashMap<String, String>,
}

/// Zero-dependency template renderer supporting `{{var}}` interpolation and
/// `{{#if var}}...{{/if}}` conditional blocks (including nested blocks).
/// A variable is truthy iff present and non-empty. Unknown variables render as `""`.
pub fn render_template(template: &str, vars: &HashMap<&str, String>) -> String {
    render_template_slice(template, vars)
}

fn render_template_slice(template: &str, vars: &HashMap<&str, String>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open_idx) = rest.find("{{") {
        out.push_str(&rest[..open_idx]);
        let after_open = &rest[open_idx + 2..];
        let Some(close_idx) = after_open.find("}}") else {
            out.push_str(&rest[open_idx..]);
            return out;
        };
        let token = after_open[..close_idx].trim();
        let after_tag = &after_open[close_idx + 2..];

        if let Some(cond_name) = token.strip_prefix("#if ").map(str::trim) {
            if let Some((inner, tail)) = split_if_block(after_tag) {
                let truthy = vars.get(cond_name).is_some_and(|v| !v.is_empty());
                if truthy {
                    out.push_str(&render_template_slice(inner, vars));
                }
                rest = tail;
            } else {
                // Unclosed {{#if ...}}; emit literally to avoid silent data loss.
                out.push_str(&rest[open_idx..open_idx + 2 + close_idx + 2]);
                rest = after_tag;
            }
        } else {
            if let Some(val) = vars.get(token) {
                out.push_str(val);
            }
            rest = after_tag;
        }
    }
    out.push_str(rest);
    out
}

fn split_if_block(s: &str) -> Option<(&str, &str)> {
    let mut depth = 1usize;
    let mut cursor = 0usize;
    while let Some(rel) = s[cursor..].find("{{") {
        let open = cursor + rel;
        let after_open = &s[open + 2..];
        let close_rel = after_open.find("}}")?;
        let token = after_open[..close_rel].trim();
        let tag_end = open + 2 + close_rel + 2;
        if token.starts_with("#if ") {
            depth += 1;
        } else if token == "/if" {
            depth -= 1;
            if depth == 0 {
                return Some((&s[..open], &s[tag_end..]));
            }
        }
        cursor = tag_end;
    }
    None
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
    let options = MarkdownExportOptions {
        locale,
        ..MarkdownExportOptions::default()
    };
    format_review_markdown_with_options(record, repo_display_name, excerpts, &options)
}

pub fn format_review_markdown_with_options(
    record: &ReviewRecord,
    repo_display_name: &str,
    excerpts: &HashMap<String, String>,
    options: &MarkdownExportOptions,
) -> String {
    match options.preset {
        MarkdownTemplatePreset::Standard => {
            format_review_standard(record, repo_display_name, excerpts, options)
        }
        MarkdownTemplatePreset::Compact => {
            format_review_compact(record, repo_display_name, excerpts, options)
        }
        MarkdownTemplatePreset::AiAgent => {
            format_review_ai_agent(record, repo_display_name, excerpts, options)
        }
        MarkdownTemplatePreset::Custom => {
            format_review_custom(record, repo_display_name, excerpts, options)
        }
    }
}

fn filtered_comments<'a>(
    record: &'a ReviewRecord,
    include_resolved: bool,
) -> Vec<&'a ReviewComment> {
    record
        .comments
        .iter()
        .filter(|comment| include_resolved || !comment.resolved)
        .collect()
}

fn resolved_comment_excerpt<'a>(
    comment: &'a ReviewComment,
    excerpts: &'a HashMap<String, String>,
    include_code_excerpts: bool,
) -> Option<&'a str> {
    if !include_code_excerpts {
        return None;
    }
    excerpts
        .get(&comment.id)
        .map(String::as_str)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            comment
                .code_excerpt
                .as_deref()
                .filter(|s| !s.trim().is_empty())
        })
}

fn format_target_label(target: &ReviewTarget) -> String {
    match target {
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
    }
}

fn format_target_plain(target: &ReviewTarget) -> String {
    match target {
        ReviewTarget::Commit { oid } => short_oid(oid).to_owned(),
        ReviewTarget::CommitRange {
            base_oid,
            target_oid,
            branch_name,
        } => match branch_name {
            Some(branch) => format!("{branch}: {}..{}", short_oid(base_oid), short_oid(target_oid)),
            None => format!("{}..{}", short_oid(base_oid), short_oid(target_oid)),
        },
        ReviewTarget::PullRequest { number, title, .. } => format!("PR #{number}: {title}"),
    }
}

fn format_review_standard(
    record: &ReviewRecord,
    repo_display_name: &str,
    excerpts: &HashMap<String, String>,
    options: &MarkdownExportOptions,
) -> String {
    let locale = options.locale;
    let mut out = String::new();
    let target_label = format_target_label(&record.target);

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

    let visible_comments = filtered_comments(record, options.include_resolved);
    if visible_comments.is_empty() {
        return out;
    }

    let mut file_order: Vec<&str> = Vec::new();
    let mut by_file: HashMap<&str, Vec<&ReviewComment>> = HashMap::new();
    for comment in visible_comments {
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
            if let Some(excerpt) =
                resolved_comment_excerpt(comment, excerpts, options.include_code_excerpts)
            {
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

fn format_review_compact(
    record: &ReviewRecord,
    repo_display_name: &str,
    excerpts: &HashMap<String, String>,
    options: &MarkdownExportOptions,
) -> String {
    let locale = options.locale;
    let mut out = String::new();
    let target_label = format_target_label(&record.target);
    let verdict = verdict_label(record.verdict, locale);
    let _ = writeln!(out, "**`{repo_display_name}`** ({target_label}) — **{verdict}**");
    if !record.summary.trim().is_empty() {
        let _ = writeln!(out, "{}", record.summary.trim());
    }
    let visible = filtered_comments(record, options.include_resolved);
    if !visible.is_empty() {
        let _ = writeln!(out);
        for comment in visible {
            let sev = severity_label(comment.severity, locale);
            let cat = category_label(comment.category);
            let line_label = format_line_range(comment.start_line, comment.end_line);
            let loc = if line_label.is_empty() {
                format!("`{}`", comment.path)
            } else {
                format!("`{}:{line_label}`", comment.path)
            };
            let resolved_suffix = if comment.resolved {
                if locale.is_zh() { " [已解决]" } else { " [Resolved]" }
            } else {
                ""
            };
            let body_one_line = comment
                .body
                .trim()
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let _ = writeln!(out, "- [{sev}][{cat}] {loc}{resolved_suffix}: {body_one_line}");
            if let Some(excerpt) =
                resolved_comment_excerpt(comment, excerpts, options.include_code_excerpts)
            {
                let lang = fence_language(&comment.path);
                let marker = backtick_fence(excerpt);
                let _ = writeln!(out, "  {marker}{lang}");
                for line in clean_code_excerpt_lines(excerpt, lang) {
                    let _ = writeln!(out, "  {line}");
                }
                let _ = writeln!(out, "  {marker}");
            }
        }
    }
    out
}

fn format_review_ai_agent(
    record: &ReviewRecord,
    repo_display_name: &str,
    excerpts: &HashMap<String, String>,
    options: &MarkdownExportOptions,
) -> String {
    let locale = options.locale;
    let mut out = String::new();
    let target = format_target_plain(&record.target);
    let verdict = verdict_label(record.verdict, locale);
    let _ = writeln!(
        out,
        "<code_review repo=\"{repo_display_name}\" target=\"{target}\" verdict=\"{verdict}\">"
    );
    if !record.summary.trim().is_empty() {
        let _ = writeln!(out, "<summary>{}</summary>", record.summary.trim());
    }
    for comment in filtered_comments(record, options.include_resolved) {
        let sev = severity_label(comment.severity, locale);
        let cat = category_label(comment.category);
        let location = format_comment_location(comment);
        let resolved_attr = if comment.resolved {
            " resolved=\"true\""
        } else {
            ""
        };
        let _ = writeln!(
            out,
            "<comment file=\"{}\" location=\"{location}\" severity=\"{sev}\" category=\"{cat}\"{resolved_attr}>",
            comment.path
        );
        let body = comment.body.trim();
        if !body.is_empty() {
            let _ = writeln!(out, "{body}");
        }
        if let Some(excerpt) =
            resolved_comment_excerpt(comment, excerpts, options.include_code_excerpts)
        {
            let lang = fence_language(&comment.path);
            let marker = backtick_fence(excerpt);
            let _ = writeln!(out, "{marker}{lang}");
            for line in clean_code_excerpt_lines(excerpt, lang) {
                let _ = writeln!(out, "{line}");
            }
            let _ = writeln!(out, "{marker}");
        }
        let _ = writeln!(out, "</comment>");
    }
    let _ = writeln!(out, "</code_review>");
    out
}

fn format_review_custom(
    record: &ReviewRecord,
    repo_display_name: &str,
    excerpts: &HashMap<String, String>,
    options: &MarkdownExportOptions,
) -> String {
    let locale = options.locale;
    let report_tpl = options
        .custom_report_template
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(DEFAULT_CUSTOM_REPORT_TEMPLATE);
    let comment_tpl = options
        .custom_comment_template
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(DEFAULT_CUSTOM_COMMENT_TEMPLATE);

    let visible = filtered_comments(record, options.include_resolved);
    let mut rendered_comments = String::new();
    for (ix, comment) in visible.iter().enumerate() {
        let excerpt = resolved_comment_excerpt(comment, excerpts, options.include_code_excerpts);
        let vars = build_comment_template_vars(
            ix + 1,
            repo_display_name,
            &record.target,
            comment,
            excerpt,
            locale,
        );
        rendered_comments.push_str(&render_template(comment_tpl, &vars));
    }

    let counts = record.issue_counts();
    let reviewees: Vec<&str> = record
        .reviewees
        .iter()
        .map(|author| author.name.trim())
        .filter(|name| !name.is_empty())
        .collect();
    let coverage = if record.total_files > 0
        || record.covered_commits > 0
        || record.covered_insertions > 0
        || record.covered_deletions > 0
    {
        if locale.is_zh() {
            format!(
                "{} 文件 · {} commits（+{} / -{}）",
                record.total_files,
                record.covered_commits,
                record.covered_insertions,
                record.covered_deletions
            )
        } else {
            format!(
                "{} files · {} commits (+{} / -{})",
                record.total_files,
                record.covered_commits,
                record.covered_insertions,
                record.covered_deletions
            )
        }
    } else {
        String::new()
    };

    let mut vars: HashMap<&str, String> = HashMap::new();
    vars.insert("repo", repo_display_name.to_owned());
    vars.insert("target", format_target_label(&record.target));
    vars.insert("verdict", verdict_label(record.verdict, locale).to_owned());
    vars.insert("blockers", counts.blockers.to_string());
    vars.insert("majors", counts.majors.to_string());
    vars.insert("suggestions", counts.suggestions.to_string());
    vars.insert("notes", counts.notes.to_string());
    vars.insert("reviewer", record.reviewer.name.trim().to_owned());
    vars.insert("authors", reviewees.join(", "));
    vars.insert(
        "time",
        format_timestamp(record.updated_at.max(record.created_at)).unwrap_or_default(),
    );
    vars.insert("coverage", coverage);
    vars.insert("summary", record.summary.trim().to_owned());
    vars.insert("comments", rendered_comments);
    vars.insert("comment_count", visible.len().to_string());

    render_template(report_tpl, &vars)
}

fn build_comment_template_vars<'a>(
    index: usize,
    repo_display_name: &str,
    target: &ReviewTarget,
    comment: &ReviewComment,
    excerpt: Option<&str>,
    locale: MarkdownLocale,
) -> HashMap<&'a str, String> {
    let lines = format_line_range(comment.start_line, comment.end_line);
    let side = match comment.side.as_deref() {
        Some("original") => "old".to_owned(),
        Some("modified") => "new".to_owned(),
        Some(other) => other.trim().to_owned(),
        None => String::new(),
    };
    let location = format_comment_location(comment);
    let body = comment.body.trim().to_owned();
    let body_quoted = if body.is_empty() {
        String::new()
    } else {
        body.lines()
            .map(|l| format!("> {l}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let (excerpt_str, code_block) = if let Some(raw) = excerpt.filter(|s| !s.trim().is_empty()) {
        let lang = fence_language(&comment.path);
        let is_diff = looks_like_diff_excerpt(raw, lang);
        let fence = if is_diff { "diff" } else { lang };
        let marker = backtick_fence(raw);
        let mut block = String::new();
        let _ = writeln!(block, "{marker}{fence}");
        for line in raw.lines() {
            let _ = writeln!(block, "{line}");
        }
        let _ = write!(block, "{marker}");
        (raw.to_owned(), block)
    } else {
        (String::new(), String::new())
    };
    let resolved = if comment.resolved {
        if locale.is_zh() {
            "已解决".to_owned()
        } else {
            "Resolved".to_owned()
        }
    } else {
        String::new()
    };

    let mut vars: HashMap<&'a str, String> = HashMap::new();
    vars.insert("index", index.to_string());
    vars.insert("repo", repo_display_name.to_owned());
    vars.insert("target", format_target_label(target));
    vars.insert("file", comment.path.clone());
    vars.insert("location", location);
    vars.insert("lines", lines);
    vars.insert("side", side);
    vars.insert("severity", severity_label(comment.severity, locale).to_owned());
    vars.insert("category", category_label(comment.category).to_owned());
    vars.insert("resolved", resolved);
    vars.insert("body", body);
    vars.insert("body_quoted", body_quoted);
    vars.insert("excerpt", excerpt_str);
    vars.insert("code_block", code_block);
    vars
}

fn format_comment_location(comment: &ReviewComment) -> String {
    let line_range = format_line_range(comment.start_line, comment.end_line);
    let side_label = match comment.side.as_deref() {
        Some("original") => Some("old"),
        Some("modified") => Some("new"),
        Some(other) if !other.trim().is_empty() => Some(other.trim()),
        _ => None,
    };
    match (side_label, line_range.is_empty()) {
        (Some(side), false) => format!("{line_range} ({side})"),
        (None, false) => line_range,
        (_, true) => "File level".to_owned(),
    }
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
    let options = MarkdownExportOptions {
        locale,
        ..MarkdownExportOptions::default()
    };
    format_single_comment_markdown_with_options(
        repo_display_name,
        target,
        comment,
        code_excerpt,
        &options,
    )
}

pub fn format_single_comment_markdown_with_options(
    repo_display_name: &str,
    target: &ReviewTarget,
    comment: &ReviewComment,
    code_excerpt: Option<&str>,
    options: &MarkdownExportOptions,
) -> String {
    let locale = options.locale;
    let resolved_excerpt = if options.include_code_excerpts {
        code_excerpt.filter(|s| !s.trim().is_empty()).or_else(|| {
            comment
                .code_excerpt
                .as_deref()
                .filter(|s| !s.trim().is_empty())
        })
    } else {
        None
    };

    if options.preset == MarkdownTemplatePreset::Custom {
        let tpl = options
            .custom_comment_template
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(DEFAULT_CUSTOM_COMMENT_TEMPLATE);
        let vars = build_comment_template_vars(
            1,
            repo_display_name,
            target,
            comment,
            resolved_excerpt,
            locale,
        );
        return render_template(tpl, &vars);
    }

    if options.preset == MarkdownTemplatePreset::AiAgent {
        let mut out = String::new();
        let sev = severity_label(comment.severity, locale);
        let cat = category_label(comment.category);
        let location = format_comment_location(comment);
        let target_plain = format_target_plain(target);
        let _ = writeln!(
            out,
            "<comment repo=\"{repo_display_name}\" target=\"{target_plain}\" file=\"{}\" location=\"{location}\" severity=\"{sev}\" category=\"{cat}\">",
            comment.path
        );
        if !comment.body.trim().is_empty() {
            let _ = writeln!(out, "{}", comment.body.trim());
        }
        if let Some(excerpt) = resolved_excerpt {
            let lang = fence_language(&comment.path);
            let fence = if looks_like_diff_excerpt(excerpt, lang) {
                "diff"
            } else {
                lang
            };
            let marker = backtick_fence(excerpt);
            let _ = writeln!(out, "{marker}{fence}");
            for line in excerpt.lines() {
                let _ = writeln!(out, "{line}");
            }
            let _ = writeln!(out, "{marker}");
        }
        let _ = writeln!(out, "</comment>");
        return out;
    }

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

    let location = format_comment_location(comment);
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
    let options = MarkdownExportOptions {
        locale,
        ..MarkdownExportOptions::default()
    };
    format_multi_repo_review_markdown_with_options(items, title, &options)
}

pub fn format_multi_repo_review_markdown_with_options(
    items: &[ReviewMarkdownInput<'_>],
    title: Option<&str>,
    options: &MarkdownExportOptions,
) -> String {
    let locale = options.locale;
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
            let target_label = format_target_label(&record.target);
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
            format_review_markdown_with_options(
                item.record,
                item.repo_display_name,
                item.excerpts,
                options,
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

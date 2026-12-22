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

pub(super) fn filtered_comments(
    record: &ReviewRecord,
    include_resolved: bool,
) -> Vec<&ReviewComment> {
    record
        .comments
        .iter()
        .filter(|comment| include_resolved || !comment.resolved)
        .collect()
}

pub(super) fn resolved_comment_excerpt<'a>(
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

pub(super) fn format_target_label(target: &ReviewTarget) -> String {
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

pub(super) fn format_target_plain(target: &ReviewTarget) -> String {
    match target {
        ReviewTarget::Commit { oid } => short_oid(oid).to_owned(),
        ReviewTarget::CommitRange {
            base_oid,
            target_oid,
            branch_name,
        } => match branch_name {
            Some(branch) => format!(
                "{branch}: {}..{}",
                short_oid(base_oid),
                short_oid(target_oid)
            ),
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
            let extra_refs = format_extra_snippet_refs(comment);
            let extra_suffix = if extra_refs.is_empty() {
                String::new()
            } else {
                format!(" + {}", extra_refs.join(", "))
            };
            if line_label.is_empty() {
                let _ = writeln!(
                    out,
                    "{}. **[{sev}][{cat}]**{extra_suffix}{resolved_suffix}",
                    ix + 1
                );
            } else {
                let _ = writeln!(
                    out,
                    "{}. **[{sev}][{cat}] {line_label}**{extra_suffix}{resolved_suffix}",
                    ix + 1
                );
            }
            for line in comment.body.trim().lines() {
                let _ = writeln!(out, "   > {line}");
            }
            let primary_excerpt =
                resolved_comment_excerpt(comment, excerpts, options.include_code_excerpts);
            out.push_str(&render_comment_code_blocks(
                comment,
                primary_excerpt,
                options.include_code_excerpts,
                "   ",
                true,
            ));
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
    let _ = writeln!(
        out,
        "**`{repo_display_name}`** ({target_label}) — **{verdict}**"
    );
    if !record.summary.trim().is_empty() {
        let _ = writeln!(out, "{}", record.summary.trim());
    }
    let visible = filtered_comments(record, options.include_resolved);
    if !visible.is_empty() {
        let _ = writeln!(out);
        for comment in visible {
            let sev = severity_label(comment.severity, locale);
            let cat = category_label(comment.category);
            let loc = if comment.extra_snippets.is_empty() {
                let line_label = format_line_range(comment.start_line, comment.end_line);
                if line_label.is_empty() {
                    format!("`{}`", comment.path)
                } else {
                    format!("`{}:{line_label}`", comment.path)
                }
            } else {
                format_all_comment_locations_backticked(comment)
            };
            let resolved_suffix = if comment.resolved {
                if locale.is_zh() {
                    " [已解决]"
                } else {
                    " [Resolved]"
                }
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
            let _ = writeln!(
                out,
                "- [{sev}][{cat}] {loc}{resolved_suffix}: {body_one_line}"
            );
            let primary_excerpt =
                resolved_comment_excerpt(comment, excerpts, options.include_code_excerpts);
            out.push_str(&render_comment_code_blocks(
                comment,
                primary_excerpt,
                options.include_code_excerpts,
                "  ",
                true,
            ));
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
        let locations_attr = if comment.extra_snippets.is_empty() {
            String::new()
        } else {
            format!(" locations=\"{}\"", format_all_comment_locations(comment))
        };
        let _ = writeln!(
            out,
            "<comment file=\"{}\" location=\"{location}\"{locations_attr} severity=\"{sev}\" category=\"{cat}\"{resolved_attr}>",
            comment.path
        );
        let body = comment.body.trim();
        if !body.is_empty() {
            let _ = writeln!(out, "{body}");
        }
        let primary_excerpt =
            resolved_comment_excerpt(comment, excerpts, options.include_code_excerpts);
        out.push_str(&render_comment_code_blocks(
            comment,
            primary_excerpt,
            options.include_code_excerpts,
            "",
            true,
        ));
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

pub(super) fn build_comment_template_vars<'a>(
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
    let include_code = excerpt.is_some()
        || comment.extra_snippets.iter().any(|s| {
            s.code_excerpt
                .as_deref()
                .is_some_and(|e| !e.trim().is_empty())
        });
    let excerpt_str = excerpt
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_default()
        .to_owned();
    let code_block = render_comment_code_blocks(comment, excerpt, include_code, "", false)
        .trim_end_matches('\n')
        .to_owned();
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
    vars.insert("locations", format_all_comment_locations(comment));
    vars.insert("snippet_count", comment.snippet_count().to_string());
    vars.insert("lines", lines);
    vars.insert("side", side);
    vars.insert(
        "severity",
        severity_label(comment.severity, locale).to_owned(),
    );
    vars.insert("category", category_label(comment.category).to_owned());
    vars.insert("resolved", resolved);
    vars.insert("body", body);
    vars.insert("body_quoted", body_quoted);
    vars.insert("excerpt", excerpt_str);
    vars.insert("code_block", code_block);
    vars
}

pub(super) fn format_snippet_ref(
    path: &str,
    start_line: Option<u32>,
    end_line: Option<u32>,
) -> String {
    let line_range = format_line_range(start_line, end_line);
    if line_range.is_empty() {
        path.to_owned()
    } else {
        format!("{path}:{line_range}")
    }
}

pub(super) fn format_extra_snippet_refs(comment: &ReviewComment) -> Vec<String> {
    comment
        .extra_snippets
        .iter()
        .map(|s| {
            format!(
                "`{}`",
                format_snippet_ref(&s.path, s.start_line, s.end_line)
            )
        })
        .collect()
}

pub(super) fn format_all_comment_locations(comment: &ReviewComment) -> String {
    comment
        .all_snippets()
        .into_iter()
        .map(|s| format_snippet_ref(&s.path, s.start_line, s.end_line))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn format_all_comment_locations_backticked(comment: &ReviewComment) -> String {
    comment
        .all_snippets()
        .into_iter()
        .map(|s| {
            format!(
                "`{}`",
                format_snippet_ref(&s.path, s.start_line, s.end_line)
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn render_comment_code_blocks(
    comment: &ReviewComment,
    primary_excerpt: Option<&str>,
    include_code_excerpts: bool,
    indent: &str,
    clean_diff_prefix: bool,
) -> String {
    if !include_code_excerpts {
        return String::new();
    }
    let is_multi = !comment.extra_snippets.is_empty();
    let mut out = String::new();
    let snippets = comment.all_snippets();
    for (idx, snippet) in snippets.iter().enumerate() {
        let raw = if idx == 0 {
            primary_excerpt
                .filter(|s| !s.trim().is_empty())
                .or_else(|| {
                    snippet
                        .code_excerpt
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                })
        } else {
            snippet
                .code_excerpt
                .as_deref()
                .filter(|s| !s.trim().is_empty())
        };
        let Some(raw) = raw else {
            continue;
        };
        if is_multi {
            let label = format_snippet_ref(&snippet.path, snippet.start_line, snippet.end_line);
            let _ = writeln!(out, "{indent}`{label}`");
        }
        let lang = fence_language(&snippet.path);
        let fence = if !clean_diff_prefix && looks_like_diff_excerpt(raw, lang) {
            "diff"
        } else {
            lang
        };
        let marker = backtick_fence(raw);
        let _ = writeln!(out, "{indent}{marker}{fence}");
        if clean_diff_prefix {
            for line in clean_code_excerpt_lines(raw, lang) {
                let _ = writeln!(out, "{indent}{line}");
            }
        } else {
            for line in raw.lines() {
                let _ = writeln!(out, "{indent}{line}");
            }
        }
        let _ = writeln!(out, "{indent}{marker}");
    }
    out
}

pub(super) fn format_comment_location(comment: &ReviewComment) -> String {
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

mod export;
mod helpers;
mod template_editor;

pub use export::{
    format_multi_repo_review_markdown, format_multi_repo_review_markdown_with_locale,
    format_multi_repo_review_markdown_with_options, format_single_comment_markdown,
    format_single_comment_markdown_with_locale, format_single_comment_markdown_with_options,
    suggested_multi_repo_review_markdown_filename, suggested_review_markdown_filename,
};
use helpers::*;
pub use template_editor::{
    COMMENT_TEMPLATE_VARS, NamedMarkdownTemplate, REPORT_TEMPLATE_VARS, TemplateDiagnostic,
    TemplateDiagnosticKind, parse_named_templates, sample_preview_review_record,
    serialize_named_templates, validate_template,
};

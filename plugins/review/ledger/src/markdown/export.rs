use super::*;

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


use super::*;

pub(super) fn sanitize_filename_segment(raw: &str) -> String {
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

pub(super) fn format_timestamp(ts: i64) -> Option<String> {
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

pub(super) fn format_date_compact(ts: i64) -> Option<String> {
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

pub(super) fn short_oid(oid: &str) -> &str {
    oid.char_indices()
        .nth(7)
        .map_or(oid, |(idx, _)| &oid[..idx])
}

pub(super) fn format_line_range(start: Option<u32>, end: Option<u32>) -> String {
    match (start, end) {
        (Some(s), Some(e)) if e > s => format!("L{s}–L{e}"),
        (Some(s), _) => format!("L{s}"),
        (None, Some(e)) => format!("L{e}"),
        (None, None) => String::new(),
    }
}

pub(super) fn verdict_label(verdict: ReviewVerdict, locale: MarkdownLocale) -> &'static str {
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

pub(super) fn severity_label(severity: ReviewSeverity, locale: MarkdownLocale) -> &'static str {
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

pub(super) fn category_label(category: ReviewCategory) -> &'static str {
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

pub(super) fn fence_language(path: &str) -> &'static str {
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

pub(super) fn backtick_fence(excerpt: &str) -> String {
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

pub(super) fn escape_markdown_table_cell(value: &str) -> String {
    value.replace('|', "\\|").replace(['\r', '\n'], " ")
}

pub(super) fn clean_code_excerpt_lines<'a>(excerpt: &'a str, lang: &str) -> Vec<&'a str> {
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

pub(super) fn looks_like_diff_excerpt(excerpt: &str, lang: &str) -> bool {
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

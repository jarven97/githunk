use super::*;

pub(super) fn sanitize_filename_segment(raw: &str) -> String {
    githunk_util::sanitize_filename_segment(raw, "repo")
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
    githunk_util::format_optional_line_range_label(start, end)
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

pub(super) fn fence_language(path: &str) -> &'static str {
    let file_name = path.rsplit(['/', '\\']).next().unwrap_or(path);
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
    githunk_util::markdown::backtick_fence(excerpt, 3)
}

pub(super) fn escape_markdown_table_cell(value: &str) -> String {
    githunk_util::markdown::escape_markdown_table_cell(value)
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

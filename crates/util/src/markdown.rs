//! Pure Markdown backtick-fence and escaping helpers.

/// Returns the length of the longest consecutive run of backticks in `text`.
pub fn max_backtick_run(text: &str) -> usize {
    let mut max_run = 0usize;
    let mut run = 0usize;
    for ch in text.chars() {
        if ch == '`' {
            run += 1;
            max_run = max_run.max(run);
        } else {
            run = 0;
        }
    }
    max_run
}

/// Returns a backtick fence strictly longer than any consecutive backtick run
/// inside `content`, and at least `min_backticks` characters long.
pub fn backtick_fence(content: &str, min_backticks: usize) -> String {
    let min_prev = min_backticks.saturating_sub(1);
    "`".repeat(max_backtick_run(content).max(min_prev) + 1)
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
    let fence = backtick_fence(&sanitized, 1);
    if sanitized.starts_with('`') || sanitized.ends_with('`') {
        format!("{fence} {sanitized} {fence}")
    } else {
        format!("{fence}{sanitized}{fence}")
    }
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

/// Escapes pipe characters and newlines for Markdown table cells.
pub fn escape_markdown_table_cell(value: &str) -> String {
    value.replace('|', "\\|").replace(['\r', '\n'], " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fences_and_escapes_markdown_safely() {
        assert_eq!(backtick_fence("plain", 3), "```");
        assert_eq!(backtick_fence("has ``` ticks", 3), "````");
        assert_eq!(format_inline_code_span("a`b"), "``a`b``");
        assert_eq!(format_inline_code_span("`edge`"), "`` `edge` ``");
        assert_eq!(
            escape_markdown_text("<b>a|b</b>\n*c*"),
            "&lt;b&gt;a\\|b&lt;/b&gt; \\*c\\*"
        );
        assert_eq!(escape_markdown_table_cell("a|b\nc\rd"), "a\\|b c d");
    }
}

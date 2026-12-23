use crate::markdown::CommentMarkdownLabels;
use gpui_kit::Hsla;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::ThemeColor;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommentAlertKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

impl CommentAlertKind {
    fn from_marker(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "NOTE" => Some(Self::Note),
            "TIP" => Some(Self::Tip),
            "IMPORTANT" => Some(Self::Important),
            "WARNING" => Some(Self::Warning),
            "CAUTION" => Some(Self::Caution),
            _ => None,
        }
    }

    pub(super) fn color(self, colors: &ThemeColor) -> Hsla {
        match self {
            Self::Note => colors.info,
            Self::Tip => colors.success,
            Self::Important => colors.primary,
            Self::Warning => colors.warning,
            Self::Caution => colors.danger,
        }
    }

    pub(super) fn icon(self) -> AssetIconName {
        match self {
            Self::Note => AssetIconName::Info,
            Self::Tip => AssetIconName::Lightbulb,
            Self::Important => AssetIconName::CircleAlert,
            Self::Warning => AssetIconName::TriangleAlert,
            Self::Caution => AssetIconName::OctagonAlert,
        }
    }

    pub(super) fn label(self, labels: &CommentMarkdownLabels) -> &gpui_kit::SharedString {
        match self {
            Self::Note => &labels.alert_note,
            Self::Tip => &labels.alert_tip,
            Self::Important => &labels.alert_important,
            Self::Warning => &labels.alert_warning,
            Self::Caution => &labels.alert_caution,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommentBlock {
    Markdown(String),
    Suggestion {
        content: String,
        index: usize,
    },
    Alert {
        kind: CommentAlertKind,
        body: String,
    },
    Details {
        summary: String,
        body: String,
        index: usize,
    },
}

/// Formats a GitHub-style `suggestion` fence guaranteed not to collide with any
/// backtick run inside `source`.
pub fn format_suggestion_fence(source: &str) -> String {
    let fence = githunk_util::markdown::backtick_fence(source, 3);
    if source.is_empty() {
        format!("{fence}suggestion\n{fence}")
    } else if source.ends_with('\n') {
        format!("{fence}suggestion\n{source}{fence}")
    } else {
        format!("{fence}suggestion\n{source}\n{fence}")
    }
}

fn leading_backtick_run(trimmed: &str) -> usize {
    trimmed.bytes().take_while(|&b| b == b'`').count()
}

fn is_closing_backtick_fence(trimmed: &str, min_len: usize) -> bool {
    let count = leading_backtick_run(trimmed);
    count >= min_len && trimmed[count..].trim().is_empty()
}

fn parse_alert_marker(line: &str) -> Option<CommentAlertKind> {
    let trimmed = line.trim_start();
    let after_gt = trimmed.strip_prefix('>')?;
    let rest = after_gt.strip_prefix(' ').unwrap_or(after_gt).trim();
    let inner = rest.strip_prefix("[!")?.strip_suffix(']')?;
    CommentAlertKind::from_marker(inner)
}

fn strip_blockquote_prefix(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    let after_gt = trimmed.strip_prefix('>')?;
    Some(after_gt.strip_prefix(' ').unwrap_or(after_gt))
}

fn find_tag_ci(haystack: &str, needle_lower: &str) -> Option<usize> {
    haystack.to_ascii_lowercase().find(needle_lower)
}

fn push_markdown(out: &mut Vec<CommentBlock>, buf: &mut String) {
    let trimmed = buf.trim_matches('\n');
    if !trimmed.is_empty() {
        out.push(CommentBlock::Markdown(trimmed.to_owned()));
    }
    buf.clear();
}

/// Parses GitHub-flavored review comment Markdown into structured blocks:
/// plain Markdown, ```` ```suggestion ```` fences, GFM Alerts, and `<details>` blocks.
pub fn parse_comment_markdown(body: &str) -> Vec<CommentBlock> {
    let normalized = body.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut blocks = Vec::new();
    let mut md_buf = String::new();
    let mut suggestion_ix = 0usize;
    let mut details_ix = 0usize;
    let mut i = 0usize;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim_start();

        let fence_len = leading_backtick_run(trimmed);
        if fence_len >= 3 {
            let info = trimmed[fence_len..].trim();
            let is_suggestion = info.eq_ignore_ascii_case("suggestion");
            let mut j = i + 1;
            let mut closed = false;
            while j < lines.len() {
                if is_closing_backtick_fence(lines[j].trim_start(), fence_len) {
                    closed = true;
                    break;
                }
                j += 1;
            }
            if is_suggestion && closed {
                push_markdown(&mut blocks, &mut md_buf);
                let content = if j == i + 1 {
                    String::new()
                } else if j == i + 2 && lines[i + 1].is_empty() {
                    "\n".to_owned()
                } else {
                    lines[i + 1..j].join("\n")
                };
                blocks.push(CommentBlock::Suggestion {
                    content,
                    index: suggestion_ix,
                });
                suggestion_ix += 1;
                i = j + 1;
                continue;
            }
            if closed {
                for l in &lines[i..=j] {
                    md_buf.push_str(l);
                    md_buf.push('\n');
                }
                i = j + 1;
                continue;
            }
        }

        if let Some(kind) = parse_alert_marker(line) {
            let mut alert_lines = Vec::new();
            let mut j = i + 1;
            while j < lines.len() {
                let Some(inner) = strip_blockquote_prefix(lines[j]) else {
                    break;
                };
                alert_lines.push(inner);
                j += 1;
            }
            push_markdown(&mut blocks, &mut md_buf);
            blocks.push(CommentBlock::Alert {
                kind,
                body: alert_lines.join("\n").trim_matches('\n').to_owned(),
            });
            i = j;
            continue;
        }

        if trimmed.to_ascii_lowercase().starts_with("<details")
            && let Some(open_end) = trimmed.find('>')
        {
            let after_open = &trimmed[open_end + 1..];
            if let Some(pos) = find_tag_ci(after_open, "</details>") {
                let raw_inner = &after_open[..pos];
                let tail_after_close = &after_open[pos + "</details>".len()..];
                let (summary, body_text) = extract_details_summary(raw_inner);
                push_markdown(&mut blocks, &mut md_buf);
                blocks.push(CommentBlock::Details {
                    summary,
                    body: body_text,
                    index: details_ix,
                });
                details_ix += 1;
                if !tail_after_close.trim().is_empty() {
                    md_buf.push_str(tail_after_close.trim_start());
                    md_buf.push('\n');
                }
                i += 1;
                continue;
            }
            let mut raw_inner = String::new();
            if !after_open.is_empty() {
                raw_inner.push_str(after_open);
                raw_inner.push('\n');
            }
            let mut j = i + 1;
            let mut closed_at = None;
            let mut tail_after_close = "";
            while j < lines.len() {
                if let Some(pos) = find_tag_ci(lines[j], "</details>") {
                    raw_inner.push_str(&lines[j][..pos]);
                    tail_after_close = &lines[j][pos + "</details>".len()..];
                    closed_at = Some(j);
                    break;
                }
                raw_inner.push_str(lines[j]);
                raw_inner.push('\n');
                j += 1;
            }
            if let Some(end_ix) = closed_at {
                let (summary, body_text) = extract_details_summary(&raw_inner);
                push_markdown(&mut blocks, &mut md_buf);
                blocks.push(CommentBlock::Details {
                    summary,
                    body: body_text,
                    index: details_ix,
                });
                details_ix += 1;
                if !tail_after_close.trim().is_empty() {
                    md_buf.push_str(tail_after_close.trim_start());
                    md_buf.push('\n');
                }
                i = end_ix + 1;
                continue;
            }
        }

        md_buf.push_str(line);
        md_buf.push('\n');
        i += 1;
    }

    push_markdown(&mut blocks, &mut md_buf);
    blocks
}

fn extract_details_summary(raw: &str) -> (String, String) {
    let Some(start) = find_tag_ci(raw, "<summary") else {
        return ("Details".to_owned(), raw.trim_matches('\n').to_owned());
    };
    let after_tag = &raw[start..];
    let Some(open_end) = after_tag.find('>') else {
        return ("Details".to_owned(), raw.trim_matches('\n').to_owned());
    };
    let summary_start = start + open_end + 1;
    let Some(close_rel) = find_tag_ci(&raw[summary_start..], "</summary>") else {
        return ("Details".to_owned(), raw.trim_matches('\n').to_owned());
    };
    let summary_end = summary_start + close_rel;
    let summary = raw[summary_start..summary_end].trim().to_owned();
    let rest_start = summary_end + "</summary>".len();
    let body = raw[rest_start..].trim_matches('\n').to_owned();
    let summary = if summary.is_empty() {
        "Details".to_owned()
    } else {
        summary
    };
    (summary, body)
}

pub(super) fn split_replacement_lines(replacement: &str) -> Vec<&str> {
    if replacement.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<&str> = replacement.split('\n').collect();
    if replacement.ends_with('\n') && lines.last() == Some(&"") {
        lines.pop();
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_comment_markdown_handles_suggestion_alerts_details_and_nested_fences() {
        let input = r#"Intro paragraph

````suggestion
let x = "```";
let y = 1;
````

> [!WARNING]
> Be careful here
> Second line

<details>
<summary>More context</summary>
Hidden **text**
</details>

```suggestion
```
"#;
        let blocks = parse_comment_markdown(input);
        assert_eq!(blocks.len(), 5);
        assert_eq!(blocks[0], CommentBlock::Markdown("Intro paragraph".into()));
        assert_eq!(
            blocks[1],
            CommentBlock::Suggestion {
                content: "let x = \"```\";\nlet y = 1;".into(),
                index: 0
            }
        );
        assert_eq!(
            blocks[2],
            CommentBlock::Alert {
                kind: CommentAlertKind::Warning,
                body: "Be careful here\nSecond line".into()
            }
        );
        assert_eq!(
            blocks[3],
            CommentBlock::Details {
                summary: "More context".into(),
                body: "Hidden **text**".into(),
                index: 0
            }
        );
        assert_eq!(
            blocks[4],
            CommentBlock::Suggestion {
                content: String::new(),
                index: 1
            }
        );
    }

    #[test]
    fn parse_comment_markdown_falls_back_for_unclosed_blocks() {
        let unclosed = "```suggestion\nlet a = 1;\n<details><summary>Hi</summary>no close";
        let blocks = parse_comment_markdown(unclosed);
        assert_eq!(blocks.len(), 1);
        assert!(matches!(blocks[0], CommentBlock::Markdown(_)));
    }

    #[test]
    fn format_suggestion_fence_picks_longer_backticks() {
        let fence = format_suggestion_fence("let s = \"```\";");
        assert!(fence.starts_with("````suggestion\n"));
        assert!(fence.ends_with("\n````"));
    }

    #[test]
    fn parse_comment_markdown_handles_single_line_details_and_blank_line_suggestion() {
        let input =
            "<details><summary>Info</summary>Inline note</details>\n\n```suggestion\n\n```\n";
        let blocks = parse_comment_markdown(input);
        assert_eq!(blocks.len(), 2);
        assert_eq!(
            blocks[0],
            CommentBlock::Details {
                summary: "Info".into(),
                body: "Inline note".into(),
                index: 0
            }
        );
        assert_eq!(
            blocks[1],
            CommentBlock::Suggestion {
                content: "\n".into(),
                index: 0
            }
        );
        assert_eq!(split_replacement_lines("\n"), vec![""]);
        assert_eq!(split_replacement_lines(""), Vec::<&str>::new());
    }
}

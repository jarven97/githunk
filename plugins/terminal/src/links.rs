use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::OnceLock;

use gpui_kit::{App, Modifiers};
use regex::Regex;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalLinkTarget {
    Url(String),
    FilePath {
        /// Repository-relative path when inside `working_dir`, or absolute/raw path.
        path: PathBuf,
        line: Option<usize>,
        col: Option<usize>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalLinkMatch {
    pub row: usize,
    pub start_col: usize,
    /// Inclusive end column.
    pub end_col: usize,
    pub target: TerminalLinkTarget,
}

pub type TerminalLinkOpener = Rc<dyn Fn(TerminalLinkTarget, &Path, &mut App)>;

pub(crate) fn is_link_activation_modifier(modifiers: Modifiers) -> bool {
    if cfg!(target_os = "macos") {
        modifiers.platform && !modifiers.control && !modifiers.alt
    } else {
        modifiers.control && !modifiers.platform && !modifiers.alt
    }
}

fn char_display_width(ch: char) -> usize {
    if ch.is_control() {
        0
    } else if is_wide_char(ch) {
        2
    } else {
        1
    }
}

fn is_wide_char(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x1100..=0x115F
            | 0x2329..=0x232A
            | 0x2E80..=0x303E
            | 0x3040..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x3FFFD
    )
}

fn byte_offset_to_col(line: &str, byte_idx: usize) -> usize {
    let mut col = 0usize;
    for (idx, ch) in line.char_indices() {
        if idx >= byte_idx {
            break;
        }
        col += char_display_width(ch);
    }
    col
}

fn url_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"https?://[^\s<>]+").expect("valid URL regex"))
}

fn file_path_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        // Matches relative or absolute paths like:
        //   src/main.rs:42:10
        //   ./plugins/terminal/src/lib.rs:12
        //   /Users/foo/bar.ts
        //   Cargo.toml:8
        Regex::new(
            r#"(?P<path>(?:\.{0,2}/|/)?[A-Za-z0-9_.\-]+(?:/[A-Za-z0-9_.\-]+)*(?:\.[A-Za-z0-9_]+)?)(?::(?P<line>\d+)(?::(?P<col>\d+))?)?"#,
        )
        .expect("valid file path regex")
    })
}

fn trim_trailing_url_punctuation(raw: &str) -> &str {
    let mut end = raw.len();
    while end > 0 {
        let slice = &raw[..end];
        let Some(ch) = slice.chars().next_back() else {
            break;
        };
        let strip = match ch {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '"' | '`' => true,
            ')' => slice.matches('(').count() < slice.matches(')').count(),
            ']' => slice.matches('[').count() < slice.matches(']').count(),
            '}' => slice.matches('{').count() < slice.matches('}').count(),
            _ => false,
        };
        if strip {
            end -= ch.len_utf8();
        } else {
            break;
        }
    }
    &raw[..end]
}

fn looks_like_file_path(raw_path: &str, working_dir: &Path, has_line: bool) -> bool {
    if raw_path.is_empty() || raw_path.starts_with("http://") || raw_path.starts_with("https://") {
        return false;
    }
    if raw_path.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return false;
    }
    let candidate = Path::new(raw_path);
    let resolved = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        working_dir.join(raw_path.trim_start_matches("./"))
    };
    if resolved.exists() {
        return true;
    }
    let has_slash = raw_path.contains('/');
    let has_ext = Path::new(raw_path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            !ext.is_empty() && ext.len() <= 8 && ext.chars().all(|c| c.is_ascii_alphanumeric())
        });
    (has_slash && (has_ext || has_line)) || (has_ext && has_line)
}

fn normalize_repo_path(raw_path: &str, working_dir: &Path) -> PathBuf {
    let stripped = raw_path.strip_prefix("./").unwrap_or(raw_path);
    let p = Path::new(stripped);
    if (p.is_absolute() || p.has_root())
        && let Ok(rel) = p.strip_prefix(working_dir)
    {
        return rel.to_path_buf();
    }
    p.to_path_buf()
}

/// Detects a clickable URL or `path[:line[:col]]` at `(row, col)` in `line_text`.
pub fn detect_link_at(
    line_text: &str,
    row: usize,
    col: usize,
    working_dir: &Path,
) -> Option<TerminalLinkMatch> {
    if line_text.is_empty() {
        return None;
    }
    for m in url_regex().find_iter(line_text) {
        let trimmed = trim_trailing_url_punctuation(m.as_str());
        if trimmed.is_empty() {
            continue;
        }
        let start_col = byte_offset_to_col(line_text, m.start());
        let end_col_excl = byte_offset_to_col(line_text, m.start() + trimmed.len());
        let end_col = end_col_excl.saturating_sub(1).max(start_col);
        if col >= start_col && col <= end_col {
            return Some(TerminalLinkMatch {
                row,
                start_col,
                end_col,
                target: TerminalLinkTarget::Url(trimmed.to_owned()),
            });
        }
    }

    for caps in file_path_regex().captures_iter(line_text) {
        let Some(full) = caps.get(0) else {
            continue;
        };
        let Some(path_match) = caps.name("path") else {
            continue;
        };
        let start_col = byte_offset_to_col(line_text, full.start());
        let end_col_excl = byte_offset_to_col(line_text, full.end());
        let end_col = end_col_excl.saturating_sub(1).max(start_col);
        if col < start_col || col > end_col {
            continue;
        }
        let raw_path = path_match.as_str();
        let line = caps
            .name("line")
            .and_then(|m| m.as_str().parse::<usize>().ok());
        let col_num = caps
            .name("col")
            .and_then(|m| m.as_str().parse::<usize>().ok());
        if !looks_like_file_path(raw_path, working_dir, line.is_some()) {
            continue;
        }
        return Some(TerminalLinkMatch {
            row,
            start_col,
            end_col,
            target: TerminalLinkTarget::FilePath {
                path: normalize_repo_path(raw_path, working_dir),
                line,
                col: col_num,
            },
        });
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_urls_with_trailing_punctuation_and_balanced_parens() {
        let wd = Path::new("/repo");
        let line = "See (https://en.wikipedia.org/wiki/Rust_(programming_language)).";
        let found = detect_link_at(line, 2, 10, wd).expect("url detected");
        assert_eq!(found.row, 2);
        assert_eq!(
            found.target,
            TerminalLinkTarget::Url(
                "https://en.wikipedia.org/wiki/Rust_(programming_language)".to_owned()
            )
        );
    }

    #[test]
    fn detects_file_path_with_line_and_col_and_strips_working_dir() {
        let wd = Path::new("/repo");
        let line = "error at plugins/terminal/src/lib.rs:42:7 failed";
        let found = detect_link_at(line, 0, 15, wd).expect("path detected");
        assert_eq!(
            found.target,
            TerminalLinkTarget::FilePath {
                path: PathBuf::from("plugins/terminal/src/lib.rs"),
                line: Some(42),
                col: Some(7),
            }
        );

        let abs_line = "  --> /repo/src/main.rs:10";
        let found_abs = detect_link_at(abs_line, 1, 10, wd).expect("abs path detected");
        assert_eq!(
            found_abs.target,
            TerminalLinkTarget::FilePath {
                path: PathBuf::from("src/main.rs"),
                line: Some(10),
                col: None,
            }
        );
    }

    #[test]
    fn maps_cjk_prefix_columns_for_links() {
        let wd = Path::new("/repo");
        let line = "文档 https://example.com/docs 结束";
        // "文档 " = 2 + 2 + 1 = 5 cols
        let found = detect_link_at(line, 0, 8, wd).expect("url after cjk detected");
        assert_eq!(found.start_col, 5);
        assert_eq!(
            found.target,
            TerminalLinkTarget::Url("https://example.com/docs".to_owned())
        );
    }
}

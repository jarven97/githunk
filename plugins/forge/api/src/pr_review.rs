use serde::{Deserialize, Serialize};

use crate::types::ForgeUser;

/// Side of a Pull Request diff that an inline review thread or comment targets.
///
/// Mirrors GitHub's REST/GraphQL `"LEFT"` (original/base) and `"RIGHT"` (modified/head).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PrDiffSide {
    Left,
    #[default]
    Right,
}

impl PrDiffSide {
    pub const fn as_github_str(self) -> &'static str {
        match self {
            Self::Left => "LEFT",
            Self::Right => "RIGHT",
        }
    }

    pub fn from_github_str(raw: &str) -> Self {
        if raw.eq_ignore_ascii_case("LEFT") || raw.eq_ignore_ascii_case("original") {
            Self::Left
        } else {
            Self::Right
        }
    }
}

/// Changed file entry belonging to a Pull Request / Merge Request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrChangedFile {
    pub path: String,
    #[serde(default)]
    pub previous_path: Option<String>,
    pub status: String,
    #[serde(default)]
    pub additions: u32,
    #[serde(default)]
    pub deletions: u32,
    #[serde(default)]
    pub patch: Option<String>,
    #[serde(default)]
    pub blob_sha: Option<String>,
    #[serde(default)]
    pub viewed: bool,
}

/// Individual comment inside a Pull Request review thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrReviewComment {
    pub id: String,
    #[serde(default)]
    pub node_id: Option<String>,
    pub author: ForgeUser,
    pub body: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub is_pending: bool,
    #[serde(default)]
    pub commit_id: Option<String>,
    #[serde(default)]
    pub original_commit_id: Option<String>,
    #[serde(default)]
    pub in_reply_to_id: Option<String>,
}

/// Review discussion thread anchored to a line or line range in a PR diff.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrReviewThread {
    pub id: String,
    pub path: String,
    #[serde(default)]
    pub side: PrDiffSide,
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub start_side: Option<PrDiffSide>,
    #[serde(default)]
    pub start_line: Option<u32>,
    #[serde(default)]
    pub original_line: Option<u32>,
    #[serde(default)]
    pub diff_hunk: String,
    #[serde(default)]
    pub is_resolved: bool,
    #[serde(default)]
    pub is_outdated: bool,
    #[serde(default)]
    pub is_collapsed: bool,
    #[serde(default)]
    pub comments: Vec<PrReviewComment>,
}

impl PrReviewThread {
    /// Returns the numeric/REST comment ID of the thread's opening comment, used
    /// when posting replies via GitHub's `/comments/{id}/replies` endpoint.
    pub fn root_comment_id(&self) -> Option<&str> {
        self.comments.first().map(|c| c.id.as_str())
    }

    /// Returns `(start_line, end_line)` normalized so `start <= end`, falling
    /// back to `original_line` for outdated threads.
    pub fn display_line_range(&self) -> Option<(u32, u32)> {
        let end = self.line.or(self.original_line)?;
        let start = self.start_line.unwrap_or(end);
        Some((start.min(end), start.max(end)))
    }
}

/// Aggregated changed files and review threads powering the PR Review workspace.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrReviewData {
    #[serde(default)]
    pub pr_node_id: Option<String>,
    #[serde(default)]
    pub files: Vec<PrChangedFile>,
    #[serde(default)]
    pub threads: Vec<PrReviewThread>,
}

/// Parsed segment of a review comment body separating normal Markdown prose
/// from GitHub fenced ```` ```suggestion ```` blocks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommentBodySegment {
    Markdown(String),
    Suggestion(String),
}

/// Splits a review comment body into prose and GitHub `suggestion` blocks.
///
/// Handles both LF and CRLF line endings and optional trailing whitespace on
/// fence lines. Unclosed ```` ```suggestion ```` fences are preserved as
/// Markdown so partial drafts never silently drop text.
pub fn split_comment_suggestions(body: &str) -> Vec<CommentBodySegment> {
    if body.is_empty() {
        return Vec::new();
    }

    let normalized = body.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut segments = Vec::new();
    let mut md_buf: Vec<&str> = Vec::new();
    let mut idx = 0usize;

    while idx < lines.len() {
        let trimmed = lines[idx].trim_end();
        if trimmed == "```suggestion"
            && let Some(close_rel) = lines[idx + 1..]
                .iter()
                .position(|line| line.trim_end() == "```")
        {
            let close_idx = idx + 1 + close_rel;
            let md_text = md_buf.join("\n");
            if !md_text.trim().is_empty() {
                segments.push(CommentBodySegment::Markdown(md_text));
            }
            md_buf.clear();
            let suggestion_text = lines[idx + 1..close_idx].join("\n");
            segments.push(CommentBodySegment::Suggestion(suggestion_text));
            idx = close_idx + 1;
            continue;
        }
        md_buf.push(lines[idx]);
        idx += 1;
    }

    let md_tail = md_buf.join("\n");
    if !md_tail.trim().is_empty() || segments.is_empty() {
        segments.push(CommentBodySegment::Markdown(md_tail));
    }
    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user() -> ForgeUser {
        ForgeUser {
            login: "reviewer".into(),
            display_name: None,
            avatar_url: None,
        }
    }

    #[test]
    fn pr_diff_side_round_trips_github_strings() {
        assert_eq!(PrDiffSide::Left.as_github_str(), "LEFT");
        assert_eq!(PrDiffSide::Right.as_github_str(), "RIGHT");
        assert_eq!(PrDiffSide::from_github_str("LEFT"), PrDiffSide::Left);
        assert_eq!(PrDiffSide::from_github_str("left"), PrDiffSide::Left);
        assert_eq!(PrDiffSide::from_github_str("original"), PrDiffSide::Left);
        assert_eq!(PrDiffSide::from_github_str("RIGHT"), PrDiffSide::Right);
        assert_eq!(PrDiffSide::from_github_str("anything"), PrDiffSide::Right);
    }

    #[test]
    fn thread_line_range_and_root_comment_helpers() {
        let thread = PrReviewThread {
            id: "PRRT_1".into(),
            path: "src/lib.rs".into(),
            side: PrDiffSide::Right,
            line: Some(12),
            start_side: Some(PrDiffSide::Right),
            start_line: Some(15),
            original_line: Some(10),
            diff_hunk: String::new(),
            is_resolved: false,
            is_outdated: false,
            is_collapsed: false,
            comments: vec![PrReviewComment {
                id: "1001".into(),
                node_id: Some("PRRC_1".into()),
                author: user(),
                body: "fix".into(),
                created_at: String::new(),
                updated_at: String::new(),
                is_pending: false,
                commit_id: None,
                original_commit_id: None,
                in_reply_to_id: None,
            }],
        };
        assert_eq!(thread.root_comment_id(), Some("1001"));
        assert_eq!(thread.display_line_range(), Some((12, 15)));

        let outdated = PrReviewThread {
            line: None,
            start_line: None,
            is_outdated: true,
            ..thread
        };
        assert_eq!(outdated.display_line_range(), Some((10, 10)));
    }

    #[test]
    fn split_comment_suggestions_parses_single_multiple_crlf_and_unclosed() {
        assert!(split_comment_suggestions("").is_empty());

        let prose_only = split_comment_suggestions("Please rename this variable.");
        assert_eq!(
            prose_only,
            vec![CommentBodySegment::Markdown(
                "Please rename this variable.".into()
            )]
        );

        let single = split_comment_suggestions("Try this:\n```suggestion\nlet x = 2;\n```\nThanks");
        assert_eq!(
            single,
            vec![
                CommentBodySegment::Markdown("Try this:".into()),
                CommentBodySegment::Suggestion("let x = 2;".into()),
                CommentBodySegment::Markdown("Thanks".into()),
            ]
        );

        let multi_crlf = split_comment_suggestions(
            "```suggestion  \r\nfoo();\r\n```\r\nand\r\n```suggestion\r\nbar();\r\n```",
        );
        assert_eq!(
            multi_crlf,
            vec![
                CommentBodySegment::Suggestion("foo();".into()),
                CommentBodySegment::Markdown("and".into()),
                CommentBodySegment::Suggestion("bar();".into()),
            ]
        );

        let unclosed = split_comment_suggestions("Draft\n```suggestion\nlet x = 1;");
        assert_eq!(
            unclosed,
            vec![CommentBodySegment::Markdown(
                "Draft\n```suggestion\nlet x = 1;".into()
            )]
        );
    }
}

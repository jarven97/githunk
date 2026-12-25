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

/// Summary of a commit belonging to a Pull Request / Merge Request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrCommitSummary {
    pub sha: String,
    pub short_sha: String,
    pub subject: String,
    #[serde(default)]
    pub body: Option<String>,
    pub author: ForgeUser,
    #[serde(default)]
    pub authored_at: String,
    #[serde(default)]
    pub html_url: Option<String>,
}

/// Mapping hint linking a Git commit SHA or email to a Forge user identity.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitAuthorHint {
    #[serde(default)]
    pub sha: String,
    #[serde(default)]
    pub email: String,
    pub user: ForgeUser,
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
    #[serde(default)]
    pub commits: Vec<PrCommitSummary>,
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
}

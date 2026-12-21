use serde::{Deserialize, Serialize};

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewVerdict {
    Approved,
    Commented,
    ChangesRequested,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewSeverity {
    Blocker,
    Major,
    Suggestion,
    Note,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewCategory {
    Bug,
    Security,
    Performance,
    Design,
    Style,
    Test,
    General,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReviewAuthorRef {
    pub name: String,
    pub email: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewCodeSnippet {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_line: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_excerpt: Option<String>,
}

impl ReviewCodeSnippet {
    pub fn covers_line(&self, path: &str, side: &str, line: u32) -> bool {
        if self.path != path {
            return false;
        }
        let snippet_side = match self.side.as_deref() {
            Some("original") => "original",
            _ => "modified",
        };
        if snippet_side != side {
            return false;
        }
        let Some(start) = self.start_line else {
            return false;
        };
        let lo = start.max(1);
        let hi = self.end_line.unwrap_or(lo).max(lo);
        line >= lo && line <= hi
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewComment {
    pub id: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_line: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_excerpt: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_snippets: Vec<ReviewCodeSnippet>,
    pub severity: ReviewSeverity,
    pub category: ReviewCategory,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_author: Option<ReviewAuthorRef>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub resolved: bool,
    pub created_at: i64,
}

impl ReviewComment {
    /// Returns the primary code snippet followed by any merged extra snippets.
    pub fn all_snippets(&self) -> Vec<ReviewCodeSnippet> {
        let mut out = Vec::with_capacity(1 + self.extra_snippets.len());
        out.push(ReviewCodeSnippet {
            path: self.path.clone(),
            side: self.side.clone(),
            start_line: self.start_line,
            end_line: self.end_line,
            code_excerpt: self.code_excerpt.clone(),
        });
        out.extend(self.extra_snippets.iter().cloned());
        out
    }

    pub fn snippet_count(&self) -> usize {
        1 + self.extra_snippets.len()
    }

    /// Returns whether the primary snippet or any merged extra snippet covers `(path, side, line)`.
    pub fn covers_line(&self, path: &str, side: &str, line: u32) -> bool {
        let primary = ReviewCodeSnippet {
            path: self.path.clone(),
            side: self.side.clone(),
            start_line: self.start_line,
            end_line: self.end_line,
            code_excerpt: None,
        };
        primary.covers_line(path, side, line)
            || self
                .extra_snippets
                .iter()
                .any(|s| s.covers_line(path, side, line))
    }
}

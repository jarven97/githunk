use serde::{Deserialize, Serialize};

/// Canonical coordinates of a remote repository hosted on a Git forge
/// (GitHub, GitLab, or self-hosted instances).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ForgeRepoRef {
    /// Stable provider identifier (e.g. `"github"`, `"gitlab"`).
    pub provider_id: String,
    /// Lowercased host name (e.g. `"github.com"`, `"gitlab.company.com"`).
    pub host: String,
    /// Owner or nested group path (e.g. `"jarven97"` or `"org/team/sub"`).
    pub namespace: String,
    /// Repository name without trailing `.git`.
    pub name: String,
}

impl ForgeRepoRef {
    pub fn full_name(&self) -> String {
        format!("{}/{}", self.namespace, self.name)
    }

    /// Returns the percent-encoded project path used by GitLab's REST v4 API.
    pub fn url_encoded_path(&self) -> String {
        crate::auth::percent_encode_query(&self.full_name())
    }
}

/// Brand accent color hint advertised by a [`crate::ForgeProvider`] for
/// default virtual workspace badges without hardcoding provider IDs in UI.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForgeBrandColor {
    #[default]
    Purple,
    Orange,
    Blue,
    Green,
    Teal,
    Pink,
}

/// Feature flags advertised by a [`crate::ForgeProvider`] so UI layers can
/// adapt gracefully to platform differences without hardcoding provider names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeCapabilities {
    pub supports_pull_requests: bool,
    pub supports_issues: bool,
    pub supports_inline_review: bool,
    pub supports_ci_checks: bool,
    pub supports_self_hosted: bool,
}

impl Default for ForgeCapabilities {
    fn default() -> Self {
        Self {
            supports_pull_requests: true,
            supports_issues: true,
            supports_inline_review: true,
            supports_ci_checks: true,
            supports_self_hosted: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForgeItemState {
    Open,
    Closed,
    Merged,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForgeStateFilter {
    #[default]
    Open,
    Closed,
    All,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CiState {
    Pending,
    Success,
    Failure,
    Neutral,
    #[default]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeUser {
    pub login: String,
    pub display_name: Option<String>,
    pub avatar_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeLabel {
    pub name: String,
    pub color: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeComment {
    pub id: String,
    pub author: ForgeUser,
    pub body: String,
    pub path: Option<String>,
    pub line: Option<u32>,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestSummary {
    pub number: u64,
    pub title: String,
    pub state: ForgeItemState,
    pub is_draft: bool,
    pub author: ForgeUser,
    pub source_branch: String,
    pub target_branch: String,
    pub url: String,
    pub labels: Vec<ForgeLabel>,
    pub ci_state: CiState,
    pub comments_count: u32,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestDetail {
    pub summary: PullRequestSummary,
    pub body: String,
    pub mergeable: Option<bool>,
    pub head_sha: Option<String>,
    pub base_sha: Option<String>,
    #[serde(default)]
    pub node_id: Option<String>,
    #[serde(default)]
    pub changed_files_count: Option<u32>,
    pub comments: Vec<ForgeComment>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueSummary {
    pub number: u64,
    pub title: String,
    pub state: ForgeItemState,
    pub author: ForgeUser,
    pub labels: Vec<ForgeLabel>,
    pub assignees: Vec<ForgeUser>,
    pub url: String,
    pub comments_count: u32,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueDetail {
    pub summary: IssueSummary,
    pub body: String,
    pub comments: Vec<ForgeComment>,
}

/// Clamps pagination parameters to `(page >= 1, 1 <= per_page <= 100)` with
/// default `per_page = 30` when `0` is passed.
pub fn clamp_page_params(page: u32, per_page: u32) -> (u32, u32) {
    (
        page.max(1),
        if per_page == 0 { 30 } else { per_page.min(100) },
    )
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListPrQuery {
    pub state: ForgeStateFilter,
    pub page: u32,
    pub per_page: u32,
}

impl ListPrQuery {
    pub fn effective_page(&self) -> u32 {
        clamp_page_params(self.page, self.per_page).0
    }

    pub fn effective_per_page(&self) -> u32 {
        clamp_page_params(self.page, self.per_page).1
    }
}

pub type ListIssueQuery = ListPrQuery;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreatePrRequest {
    pub title: String,
    pub body: String,
    pub source_branch: String,
    pub target_branch: String,
    pub draft: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewDecision {
    Comment,
    Approve,
    RequestChanges,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineReviewComment {
    pub path: String,
    pub line: u32,
    pub side: Option<crate::pr_review::PrDiffSide>,
    pub start_line: Option<u32>,
    pub start_side: Option<crate::pr_review::PrDiffSide>,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubmitReviewRequest {
    pub decision: ReviewDecision,
    pub body: String,
    pub commit_id: Option<String>,
    pub inline_comments: Vec<InlineReviewComment>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateIssueRequest {
    pub title: String,
    pub body: String,
    pub labels: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeRepositorySummary {
    pub repo: ForgeRepoRef,
    pub default_branch: String,
    pub private: bool,
    pub description: Option<String>,
    pub clone_url: String,
    pub ssh_url: Option<String>,
    pub web_url: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiStatusSummary {
    pub state: CiState,
    pub total_count: u32,
    pub passed_count: u32,
    pub failed_count: u32,
    pub pending_count: u32,
    pub target_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeBranch {
    pub name: String,
    pub commit_sha: String,
    pub is_protected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeTag {
    pub name: String,
    pub commit_sha: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeCommit {
    pub sha: String,
    pub message: String,
    pub author_name: String,
    pub author_email: String,
    pub timestamp: String,
    pub parents: Vec<String>,
}

/// Page of commits aggregated across multiple branches of a repository.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeAllCommitsPage {
    pub commits: Vec<ForgeCommit>,
    /// Opaque cursor to fetch the next page; `None` when no further commits remain.
    pub next_cursor: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForgeTreeEntryKind {
    Blob,
    Tree,
    Submodule,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeTreeEntry {
    pub path: String,
    pub kind: ForgeTreeEntryKind,
    pub sha: String,
    pub size: Option<u64>,
    pub mode: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeCompareFile {
    pub path: String,
    pub previous_path: Option<String>,
    pub status: String,
    pub additions: u32,
    pub deletions: u32,
    pub patch: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AtomicFileAction {
    Create { path: String, content: String },
    Update { path: String, content: String },
    Delete { path: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AtomicCommitRequest {
    pub branch: String,
    pub expected_parent_sha: String,
    pub message: String,
    pub actions: Vec<AtomicFileAction>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AtomicCommitResult {
    pub commit_sha: String,
    pub tree_sha: Option<String>,
    pub web_url: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ForgeError {
    #[error("authentication required for {0}")]
    Unauthenticated(String),
    #[error("access forbidden: {0}")]
    Forbidden(String),
    #[error("resource not found: {0}")]
    NotFound(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("API rate limit exceeded: {0}")]
    RateLimited(String),
    #[error("network error: {0}")]
    Network(String),
    #[error("protocol/parse error: {0}")]
    Protocol(String),
    #[error("unsupported operation: {0}")]
    Unsupported(String),
}

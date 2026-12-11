use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

static NEXT_LEDGER_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Error)]
pub enum ReviewLedgerError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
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

/// Placeholder for remote review platform integration (not yet implemented).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteReviewPlatform {
    GitHub,
    GitLab,
    Gitea,
    Bitbucket,
    Custom,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReviewSource {
    Local,
    Remote {
        provider: RemoteReviewPlatform,
        external_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        web_url: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReviewTarget {
    Commit {
        oid: String,
    },
    CommitRange {
        base_oid: String,
        target_oid: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch_name: Option<String>,
    },
    /// Reserved for future remote pull/merge request tracking.
    PullRequest {
        number: u64,
        title: String,
        head_oid: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReviewAuthorRef {
    pub name: String,
    pub email: String,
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
    pub severity: ReviewSeverity,
    pub category: ReviewCategory,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_excerpt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_author: Option<ReviewAuthorRef>,
    #[serde(default)]
    pub resolved: bool,
    pub created_at: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReviewIssueCounts {
    pub blockers: usize,
    pub majors: usize,
    pub suggestions: usize,
    pub notes: usize,
}

impl ReviewIssueCounts {
    pub fn total_issues(&self) -> usize {
        self.blockers + self.majors + self.suggestions
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewRecord {
    pub id: String,
    pub source: ReviewSource,
    pub repo_common_dir: PathBuf,
    pub repo_name: String,
    pub target: ReviewTarget,
    pub reviewer: ReviewAuthorRef,
    #[serde(default)]
    pub reviewees: Vec<ReviewAuthorRef>,
    pub verdict: ReviewVerdict,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub comments: Vec<ReviewComment>,
    #[serde(default)]
    pub viewed_files: Vec<String>,
    #[serde(default)]
    pub reviewed_files: u32,
    #[serde(default)]
    pub total_files: u32,
    #[serde(default)]
    pub covered_commits: u32,
    #[serde(default)]
    pub covered_insertions: u64,
    #[serde(default)]
    pub covered_deletions: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

impl ReviewRecord {
    pub fn issue_counts(&self) -> ReviewIssueCounts {
        let mut counts = ReviewIssueCounts::default();
        for comment in &self.comments {
            match comment.severity {
                ReviewSeverity::Blocker => counts.blockers += 1,
                ReviewSeverity::Major => counts.majors += 1,
                ReviewSeverity::Suggestion => counts.suggestions += 1,
                ReviewSeverity::Note => counts.notes += 1,
            }
        }
        counts
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewDraft {
    pub key: String,
    pub repo_common_dir: PathBuf,
    pub repo_name: String,
    pub target: ReviewTarget,
    #[serde(default)]
    pub viewed_files: HashMap<String, String>,
    #[serde(default)]
    pub comments: Vec<ReviewComment>,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub selected_reviewees: Vec<ReviewAuthorRef>,
    #[serde(default)]
    pub verdict: Option<ReviewVerdict>,
    pub updated_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchReviewBookmark {
    pub repo_common_dir: PathBuf,
    pub branch_ref: String,
    pub last_reviewed_oid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_branch: Option<String>,
    pub last_review_id: String,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Default)]
pub struct ReviewQuery {
    pub since_ts: Option<i64>,
    pub until_ts: Option<i64>,
    pub repo_common_dirs: Option<HashSet<PathBuf>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReviewStoreStats {
    pub total_records: usize,
    pub total_bookmarks: usize,
    pub total_drafts: usize,
}

/// Unified read-only source of review records.
///
/// The local store implements this directly; future remote PR/MR sync adapters
/// can implement the same trait without changing the monthly report aggregator.
pub trait ReviewRecordSource: Send + Sync {
    fn source_id(&self) -> &'static str;
    fn query_records(&self, query: &ReviewQuery) -> Result<Vec<ReviewRecord>, ReviewLedgerError>;
}

pub fn new_ledger_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let seq = NEXT_LEDGER_ID.fetch_add(1, Ordering::Relaxed);
    format!("{nanos:x}-{}-{seq}", std::process::id())
}

pub fn draft_key_for_commit(common_dir: &Path, oid_hex: &str) -> String {
    let hash = common_dir_hash(common_dir);
    format!("commit:{hash}:{oid_hex}")
}

pub fn draft_key_for_range(common_dir: &Path, base_hex: &str, target_hex: &str) -> String {
    let hash = common_dir_hash(common_dir);
    format!("range:{hash}:{base_hex}..{target_hex}")
}

fn common_dir_hash(common_dir: &Path) -> String {
    let mut hasher = Sha256::new();
    hasher.update(common_dir.to_string_lossy().as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(16);
    for byte in &digest[..8] {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

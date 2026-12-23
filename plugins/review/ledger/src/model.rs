use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use web_time::{SystemTime, UNIX_EPOCH};

static NEXT_LEDGER_ID: AtomicU64 = AtomicU64::new(0);

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

fn is_zero_u64(value: &u64) -> bool {
    *value == 0
}

/// Overall review conclusion matching GitHub PR review decisions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewVerdict {
    Approved,
    Commented,
    ChangesRequested,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReviewAuthorRef {
    pub name: String,
    pub email: String,
}

/// Single-anchor inline or file-level code review comment.
///
/// Unknown legacy fields (`severity`, `category`, `extra_snippets`) are
/// silently ignored during deserialization so older ledger files stay readable.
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
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_author: Option<ReviewAuthorRef>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub resolved: bool,
    pub created_at: i64,
}

impl ReviewComment {
    /// Returns whether this comment's line range covers `(path, side, line)`.
    pub fn covers_line(&self, path: &str, side: &str, line: u32) -> bool {
        if self.path != path {
            return false;
        }
        let comment_side = match self.side.as_deref() {
            Some("original") => "original",
            _ => "modified",
        };
        if comment_side != side {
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

#[derive(Debug, Error)]
pub enum ReviewLedgerError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReviewCommentCounts {
    pub total: usize,
    pub unresolved: usize,
    pub resolved: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewRecord {
    pub id: String,
    pub source: ReviewSource,
    pub repo_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submodule_path: Option<String>,
    pub target: ReviewTarget,
    pub reviewer: ReviewAuthorRef,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviewees: Vec<ReviewAuthorRef>,
    pub verdict: ReviewVerdict,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<ReviewComment>,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub total_files: u32,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub covered_commits: u32,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub covered_insertions: u64,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub covered_deletions: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

impl ReviewRecord {
    pub fn comment_counts(&self) -> ReviewCommentCounts {
        let total = self.comments.len();
        let resolved = self.comments.iter().filter(|c| c.resolved).count();
        ReviewCommentCounts {
            total,
            unresolved: total.saturating_sub(resolved),
            resolved,
        }
    }
}

/// In-memory review draft for an active target (not persisted to disk).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewDraft {
    pub key: String,
    pub repo_id: String,
    pub submodule_path: Option<String>,
    pub target: ReviewTarget,
    pub comments: Vec<ReviewComment>,
    pub summary: String,
    pub selected_reviewees: Vec<ReviewAuthorRef>,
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

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ReviewQuery {
    pub since_ts: Option<i64>,
    pub until_ts: Option<i64>,
    pub repo_ids: Option<HashSet<String>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewStoreStats {
    pub total_records: usize,
    pub total_bookmarks: usize,
}

/// Unified read-only source of review records.
pub trait ReviewRecordSource: Send + Sync {
    fn source_id(&self) -> &'static str;
    fn query_records(&self, query: &ReviewQuery) -> Result<Vec<ReviewRecord>, ReviewLedgerError>;
}

/// Abstract read/write persistence store for review records and branch bookmarks.
pub trait ReviewLedgerStore: ReviewRecordSource {
    fn save_record(&self, record: &ReviewRecord) -> Result<(), ReviewLedgerError>;
    fn delete_record(&self, id: &str, created_at: i64) -> Result<bool, ReviewLedgerError>;
    fn load_all_records(&self) -> Result<Vec<ReviewRecord>, ReviewLedgerError>;
    fn find_latest_record_for_target(
        &self,
        repo_id: &str,
        submodule_path: Option<&str>,
        target: &ReviewTarget,
    ) -> Result<Option<ReviewRecord>, ReviewLedgerError>;
    fn load_bookmarks(&self) -> Result<Vec<BranchReviewBookmark>, ReviewLedgerError>;
    fn bookmark_for(
        &self,
        common_dir: &Path,
        branch_ref: &str,
    ) -> Result<Option<BranchReviewBookmark>, ReviewLedgerError>;
    fn upsert_bookmark(&self, bookmark: BranchReviewBookmark) -> Result<(), ReviewLedgerError>;
    fn remove_bookmark(
        &self,
        common_dir: &Path,
        branch_ref: &str,
    ) -> Result<bool, ReviewLedgerError>;
    fn stats(&self) -> ReviewStoreStats;
}

fn session_nonce() -> u64 {
    static NONCE: OnceLock<u64> = OnceLock::new();
    *NONCE.get_or_init(|| {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;
        let addr = (&NEXT_LEDGER_ID as *const AtomicU64) as usize as u64;
        let mut z = nanos ^ addr.rotate_left(17) ^ 0x9e37_79b9_7f4a_7c15;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    })
}

pub fn new_ledger_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let seq = NEXT_LEDGER_ID.fetch_add(1, Ordering::Relaxed);
    format!("{nanos:x}-{:x}-{seq}", session_nonce())
}

pub fn draft_key_for_commit(repo_id: &str, submodule_path: Option<&str>, oid_hex: &str) -> String {
    match submodule_path {
        Some(sub) if !sub.is_empty() => format!("commit:{repo_id}:{sub}:{oid_hex}"),
        _ => format!("commit:{repo_id}:{oid_hex}"),
    }
}

pub fn draft_key_for_range(
    repo_id: &str,
    submodule_path: Option<&str>,
    base_hex: &str,
    target_hex: &str,
) -> String {
    match submodule_path {
        Some(sub) if !sub.is_empty() => format!("range:{repo_id}:{sub}:{base_hex}..{target_hex}"),
        _ => format!("range:{repo_id}:{base_hex}..{target_hex}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_ledger_id_generates_unique_non_empty_ids() {
        let first = new_ledger_id();
        let second = new_ledger_id();
        assert!(!first.is_empty());
        assert!(!second.is_empty());
        assert_ne!(first, second);
    }

    #[test]
    fn legacy_review_comment_json_with_severity_category_and_extra_snippets_deserializes() {
        let legacy = r#"{
            "id": "c-legacy",
            "path": "src/lib.rs",
            "side": "modified",
            "start_line": 10,
            "end_line": 12,
            "code_excerpt": "let x = 1;",
            "extra_snippets": [{ "path": "src/other.rs", "start_line": 4, "end_line": 5 }],
            "severity": "blocker",
            "category": "bug",
            "body": "Fix this",
            "resolved": false,
            "created_at": 1700000000
        }"#;
        let parsed: ReviewComment = serde_json::from_str(legacy).expect("deserialize legacy");
        assert_eq!(parsed.id, "c-legacy");
        assert_eq!(parsed.path, "src/lib.rs");
        assert_eq!(parsed.start_line, Some(10));
        assert_eq!(parsed.end_line, Some(12));
        assert_eq!(parsed.body, "Fix this");
        assert!(parsed.covers_line("src/lib.rs", "modified", 11));
        assert!(!parsed.covers_line("src/other.rs", "modified", 4));
    }
}

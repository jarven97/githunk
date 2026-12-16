pub mod demo;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub use demo::DemoRepoBackend;
use githunk_git_types::{
    ActivityBranchScope, ActivityCommitDetail, ActivityRepoEntry, CommitLineStats, FileChange,
    IncrementalHeaderScanOutcome, RepoActivityHeaderScan, RepoContext,
};
pub use githunk_review_ledger::{ReviewLedgerStore, ReviewRecordSource};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Error, Serialize, Deserialize)]
pub enum BackendError {
    #[error("{0}")]
    Git(String),
    #[error("I/O error: {0}")]
    Io(String),
    #[error("invalid argument or ref: {0}")]
    InvalidInput(String),
    #[error("operation not supported by this backend: {0}")]
    Unsupported(String),
    #[error("remote transport error: {0}")]
    Transport(String),
}

impl From<std::io::Error> for BackendError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

/// Abstract backend for activity scanning and commit-range analytics.
///
/// Implemented locally in `githunk-git-core` and remotely in `githunk-remote-client`.
pub trait ActivityBackend: Send + Sync {
    fn resolve_repositories(&self, roots: &[PathBuf]) -> Vec<ActivityRepoEntry>;

    fn read_configured_user_emails(&self, repo_roots: &[PathBuf]) -> HashSet<String>;

    fn scan_headers_incremental(
        &self,
        context: &RepoContext,
        scope: &ActivityBranchScope,
        use_mailmap: bool,
        cached: Option<&RepoActivityHeaderScan>,
    ) -> Result<IncrementalHeaderScanOutcome, BackendError>;

    fn scan_line_stats_for_oids(
        &self,
        context: &RepoContext,
        oids: &[[u8; 20]],
    ) -> Result<HashMap<[u8; 20], CommitLineStats>, BackendError>;

    fn scan_line_stats_since(
        &self,
        context: &RepoContext,
        scope: &ActivityBranchScope,
        since_ts: Option<i64>,
    ) -> Result<HashMap<[u8; 20], CommitLineStats>, BackendError>;

    fn load_commits_summary(
        &self,
        context: &RepoContext,
        oids: &[[u8; 20]],
        use_mailmap: bool,
    ) -> Result<Vec<ActivityCommitDetail>, BackendError>;
}

/// Minimal repository-level backend abstraction for local, remote-SSH, and web clients.
///
/// Expanded in Phase 4/5 with full diff, history, and mutation RPCs.
pub trait RepoBackend: Send + Sync {
    fn context(&self) -> &RepoContext;

    fn list_changes(&self) -> Result<Vec<FileChange>, BackendError>;

    fn head_hex(&self) -> Result<Option<String>, BackendError>;

    fn stage_file(&self, path: &Path) -> Result<(), BackendError>;

    fn unstage_file(&self, path: &Path) -> Result<(), BackendError>;

    fn commit(&self, message: &str) -> Result<(), BackendError>;
}

pub mod activity;
pub mod activity_cache;
pub mod async_api;
pub mod snapshot_builder;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub use activity::{
    ActivityBranchScope, ActivityCommitDetail, ActivityCommitRecord, ActivityRepoEntry,
    ActivityRepoStatus, CommitLineStats, IncrementalHeaderScanOutcome, RangeAuthorInfo,
    RangeAuthorSummary, RawActivityAuthor, RepoActivityHeaderScan,
};
pub use activity_cache::{
    LINE_STATS_CACHE_MAGIC, LINE_STATS_HEADER_BYTES, LINE_STATS_RECORD_BYTES,
    decode_line_stats_cache, encode_line_stats_cache,
};
pub use async_api::*;
pub use githunk_core::workspace;
use githunk_core::{
    CommitSummary, FileChange, FileDiffData, RefInfo, RepoContext, StashEntry, SubmoduleInfo,
    WorkbenchWorktreeEntry,
};
use serde::{Deserialize, Serialize};
pub use snapshot_builder::{
    SplitRefs, build_commit_history, build_file_diff, build_remote_snapshot,
    build_repo_badge_status, parse_oid_hex_str, split_refs,
};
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
    #[error("path not found: {0}")]
    NotFound(String),
    #[error("operation cancelled")]
    Cancelled,
}

impl BackendError {
    /// Returns raw stderr text when this error came from a failed Git CLI invocation.
    pub fn stderr_text(&self) -> &str {
        match self {
            Self::Git(msg) | Self::NotFound(msg) => msg.as_str(),
            _ => "",
        }
    }
}

impl From<std::io::Error> for BackendError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

/// Abstract backend for activity scanning and commit-range analytics.
///
/// Implemented locally in `githunk-git-core` and remotely in `githunk-plugin-remote-client`.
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

/// Default no-op [`ActivityBackend`] used when callers operate via [`AsyncActivityBackend`].
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopActivityBackend;

impl ActivityBackend for NoopActivityBackend {
    fn resolve_repositories(&self, _roots: &[PathBuf]) -> Vec<ActivityRepoEntry> {
        Vec::new()
    }

    fn read_configured_user_emails(&self, _repo_roots: &[PathBuf]) -> HashSet<String> {
        HashSet::new()
    }

    fn scan_headers_incremental(
        &self,
        _context: &RepoContext,
        _scope: &ActivityBranchScope,
        _use_mailmap: bool,
        _cached: Option<&RepoActivityHeaderScan>,
    ) -> Result<IncrementalHeaderScanOutcome, BackendError> {
        Err(BackendError::Unsupported(
            "scan_headers_incremental".to_owned(),
        ))
    }

    fn scan_line_stats_for_oids(
        &self,
        _context: &RepoContext,
        _oids: &[[u8; 20]],
    ) -> Result<HashMap<[u8; 20], CommitLineStats>, BackendError> {
        Err(BackendError::Unsupported(
            "scan_line_stats_for_oids".to_owned(),
        ))
    }

    fn scan_line_stats_since(
        &self,
        _context: &RepoContext,
        _scope: &ActivityBranchScope,
        _since_ts: Option<i64>,
    ) -> Result<HashMap<[u8; 20], CommitLineStats>, BackendError> {
        Err(BackendError::Unsupported(
            "scan_line_stats_since".to_owned(),
        ))
    }

    fn load_commits_summary(
        &self,
        _context: &RepoContext,
        _oids: &[[u8; 20]],
        _use_mailmap: bool,
    ) -> Result<Vec<ActivityCommitDetail>, BackendError> {
        Err(BackendError::Unsupported("load_commits_summary".to_owned()))
    }
}

/// Repository-level backend abstraction for local, remote-SSH, web, and
/// in-memory demo clients.
pub trait RepoBackend: Send + Sync {
    fn context(&self) -> &RepoContext;

    fn list_changes(&self) -> Result<Vec<FileChange>, BackendError>;

    fn head_hex(&self) -> Result<Option<String>, BackendError>;

    fn stage_file(&self, path: &Path) -> Result<(), BackendError>;

    fn unstage_file(&self, path: &Path) -> Result<(), BackendError>;

    fn commit(&self, message: &str) -> Result<(), BackendError>;

    fn list_refs(&self) -> Result<Vec<RefInfo>, BackendError> {
        Err(BackendError::Unsupported("list_refs".to_owned()))
    }

    fn list_stashes(&self) -> Result<Vec<StashEntry>, BackendError> {
        Err(BackendError::Unsupported("list_stashes".to_owned()))
    }

    fn list_worktrees(&self) -> Result<Vec<WorkbenchWorktreeEntry>, BackendError> {
        Err(BackendError::Unsupported("list_worktrees".to_owned()))
    }

    fn list_submodules(&self) -> Result<Vec<SubmoduleInfo>, BackendError> {
        Err(BackendError::Unsupported("list_submodules".to_owned()))
    }

    fn list_commits(&self, _limit: usize) -> Result<Vec<CommitSummary>, BackendError> {
        Err(BackendError::Unsupported("list_commits".to_owned()))
    }

    fn file_diff(&self, _path: &Path, _staged: bool) -> Result<FileDiffData, BackendError> {
        Err(BackendError::Unsupported("file_diff".to_owned()))
    }

    fn commit_changes(&self, _oid: &str) -> Result<Vec<FileChange>, BackendError> {
        Err(BackendError::Unsupported("commit_changes".to_owned()))
    }

    fn commit_file_diff(&self, _oid: &str, _path: &Path) -> Result<FileDiffData, BackendError> {
        Err(BackendError::Unsupported("commit_file_diff".to_owned()))
    }

    fn checkout_ref(&self, _ref_name: &str) -> Result<(), BackendError> {
        Err(BackendError::Unsupported("checkout_ref".to_owned()))
    }

    fn discard_file(&self, _path: &Path) -> Result<(), BackendError> {
        Err(BackendError::Unsupported("discard_file".to_owned()))
    }

    fn fetch(&self, _prune: bool) -> Result<(), BackendError> {
        Err(BackendError::Unsupported("fetch".to_owned()))
    }

    fn pull(&self, _rebase: bool) -> Result<(), BackendError> {
        Err(BackendError::Unsupported("pull".to_owned()))
    }

    fn push(&self, _force_with_lease: bool) -> Result<(), BackendError> {
        Err(BackendError::Unsupported("push".to_owned()))
    }

    fn create_branch(&self, _name: &str, _start_point: Option<&str>) -> Result<(), BackendError> {
        Err(BackendError::Unsupported("create_branch".to_owned()))
    }

    fn delete_branch(&self, _name: &str, _force: bool) -> Result<(), BackendError> {
        Err(BackendError::Unsupported("delete_branch".to_owned()))
    }

    fn rename_branch(&self, _from: &str, _to: &str) -> Result<(), BackendError> {
        Err(BackendError::Unsupported("rename_branch".to_owned()))
    }

    fn stash_save(
        &self,
        _message: Option<&str>,
        _include_untracked: bool,
    ) -> Result<(), BackendError> {
        Err(BackendError::Unsupported("stash_save".to_owned()))
    }

    fn stash_pop(&self, _index: Option<usize>) -> Result<(), BackendError> {
        Err(BackendError::Unsupported("stash_pop".to_owned()))
    }

    fn stash_apply(&self, _index: usize) -> Result<(), BackendError> {
        Err(BackendError::Unsupported("stash_apply".to_owned()))
    }

    fn stash_drop(&self, _index: usize) -> Result<(), BackendError> {
        Err(BackendError::Unsupported("stash_drop".to_owned()))
    }
}

/// Abstract persistence backend for `WorkspaceStore` (shared across Desktop
/// local JSON, `githunk-server`, Web RPC, and in-memory Demo).
pub trait WorkspaceStoreBackend: Send + Sync {
    fn load_workspaces(&self) -> Result<githunk_core::WorkspaceStore, BackendError>;

    fn save_workspaces(&self, store: &githunk_core::WorkspaceStore) -> Result<(), BackendError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MinimalRepoBackend(RepoContext);

    impl RepoBackend for MinimalRepoBackend {
        fn context(&self) -> &RepoContext {
            &self.0
        }

        fn list_changes(&self) -> Result<Vec<FileChange>, BackendError> {
            Ok(Vec::new())
        }

        fn head_hex(&self) -> Result<Option<String>, BackendError> {
            Ok(None)
        }

        fn stage_file(&self, _path: &Path) -> Result<(), BackendError> {
            Ok(())
        }

        fn unstage_file(&self, _path: &Path) -> Result<(), BackendError> {
            Ok(())
        }

        fn commit(&self, _message: &str) -> Result<(), BackendError> {
            Ok(())
        }
    }

    #[test]
    fn backend_error_stderr_text_and_io_conversion() {
        assert_eq!(
            BackendError::Git("fatal: bad revision".into()).stderr_text(),
            "fatal: bad revision"
        );
        assert_eq!(
            BackendError::NotFound("missing.txt".into()).stderr_text(),
            "missing.txt"
        );
        assert_eq!(BackendError::Cancelled.stderr_text(), "");
        assert_eq!(BackendError::Transport("timeout".into()).stderr_text(), "");

        let io_err = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied");
        let converted: BackendError = io_err.into();
        assert!(matches!(converted, BackendError::Io(ref s) if s.contains("denied")));
    }

    #[test]
    fn noop_activity_backend_returns_empty_and_unsupported() {
        let noop = NoopActivityBackend;
        let ctx = RepoContext {
            work_dir: PathBuf::from("/tmp/repo"),
            git_dir: PathBuf::from("/tmp/repo/.git"),
            common_dir: PathBuf::from("/tmp/repo/.git"),
            parent_stack: Vec::new(),
        };
        assert!(
            noop.resolve_repositories(&[PathBuf::from("/tmp/repo")])
                .is_empty()
        );
        assert!(
            noop.read_configured_user_emails(&[PathBuf::from("/tmp/repo")])
                .is_empty()
        );
        assert!(matches!(
            noop.scan_headers_incremental(&ctx, &ActivityBranchScope::HeadOnly, false, None),
            Err(BackendError::Unsupported(_))
        ));
        assert!(matches!(
            noop.scan_line_stats_for_oids(&ctx, &[]),
            Err(BackendError::Unsupported(_))
        ));
        assert!(matches!(
            noop.scan_line_stats_since(&ctx, &ActivityBranchScope::HeadOnly, None),
            Err(BackendError::Unsupported(_))
        ));
        assert!(matches!(
            noop.load_commits_summary(&ctx, &[], false),
            Err(BackendError::Unsupported(_))
        ));
    }

    #[test]
    fn repo_backend_default_methods_return_unsupported() {
        let backend = MinimalRepoBackend(RepoContext {
            work_dir: PathBuf::from("/tmp/repo"),
            git_dir: PathBuf::from("/tmp/repo/.git"),
            common_dir: PathBuf::from("/tmp/repo/.git"),
            parent_stack: Vec::new(),
        });
        assert!(matches!(
            backend.list_refs(),
            Err(BackendError::Unsupported(_))
        ));
        assert!(matches!(
            backend.list_stashes(),
            Err(BackendError::Unsupported(_))
        ));
        assert!(matches!(
            backend.list_worktrees(),
            Err(BackendError::Unsupported(_))
        ));
        assert!(matches!(
            backend.list_submodules(),
            Err(BackendError::Unsupported(_))
        ));
        assert!(matches!(
            backend.list_commits(10),
            Err(BackendError::Unsupported(_))
        ));
        assert!(matches!(
            backend.fetch(true),
            Err(BackendError::Unsupported(_))
        ));
        assert!(matches!(
            backend.pull(false),
            Err(BackendError::Unsupported(_))
        ));
        assert!(matches!(
            backend.push(false),
            Err(BackendError::Unsupported(_))
        ));
    }
}

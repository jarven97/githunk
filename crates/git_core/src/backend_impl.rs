use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use githunk_backend::{ActivityBackend, BackendError, RepoBackend};
use githunk_git_types::{
    ActivityBranchScope, ActivityCommitDetail, ActivityRepoEntry, CommitLineStats, FileChange,
    IncrementalHeaderScanOutcome, RepoActivityHeaderScan, RepoContext,
};

use crate::activity::{
    load_activity_commits_summary, read_configured_user_emails, resolve_activity_repositories,
    scan_repo_activity_headers_incremental, scan_repo_line_stats_for_oids,
    scan_repo_line_stats_since,
};
use crate::cli_runner::GitCli;
use crate::error::ActivityError;
use crate::operations::{commit, resolve_head_hex, stage_file, unstage_file};
use crate::status::list_changes;

#[derive(Clone, Debug, Default)]
pub struct LocalActivityBackend {
    cli: GitCli,
}

impl LocalActivityBackend {
    pub fn new(cli: GitCli) -> Self {
        Self { cli }
    }
}

fn map_activity_error(error: ActivityError) -> BackendError {
    match error {
        ActivityError::InvalidRef(value) => BackendError::InvalidInput(value),
        other => BackendError::Git(other.to_string()),
    }
}

impl ActivityBackend for LocalActivityBackend {
    fn resolve_repositories(&self, roots: &[PathBuf]) -> Vec<ActivityRepoEntry> {
        resolve_activity_repositories(roots)
    }

    fn read_configured_user_emails(&self, repo_roots: &[PathBuf]) -> HashSet<String> {
        read_configured_user_emails(repo_roots, &self.cli)
    }

    fn scan_headers_incremental(
        &self,
        context: &RepoContext,
        scope: &ActivityBranchScope,
        use_mailmap: bool,
        cached: Option<&RepoActivityHeaderScan>,
    ) -> Result<IncrementalHeaderScanOutcome, BackendError> {
        scan_repo_activity_headers_incremental(context, &self.cli, scope, use_mailmap, cached)
            .map_err(map_activity_error)
    }

    fn scan_line_stats_for_oids(
        &self,
        context: &RepoContext,
        oids: &[[u8; 20]],
    ) -> Result<HashMap<[u8; 20], CommitLineStats>, BackendError> {
        scan_repo_line_stats_for_oids(context, &self.cli, oids).map_err(map_activity_error)
    }

    fn scan_line_stats_since(
        &self,
        context: &RepoContext,
        scope: &ActivityBranchScope,
        since_ts: Option<i64>,
    ) -> Result<HashMap<[u8; 20], CommitLineStats>, BackendError> {
        scan_repo_line_stats_since(context, &self.cli, scope, since_ts).map_err(map_activity_error)
    }

    fn load_commits_summary(
        &self,
        context: &RepoContext,
        oids: &[[u8; 20]],
        use_mailmap: bool,
    ) -> Result<Vec<ActivityCommitDetail>, BackendError> {
        load_activity_commits_summary(context, &self.cli, oids, use_mailmap)
            .map_err(map_activity_error)
    }
}

#[derive(Clone, Debug)]
pub struct LocalRepoBackend {
    context: RepoContext,
    cli: GitCli,
}

impl LocalRepoBackend {
    pub fn new(context: RepoContext, cli: GitCli) -> Self {
        Self { context, cli }
    }
}

impl RepoBackend for LocalRepoBackend {
    fn context(&self) -> &RepoContext {
        &self.context
    }

    fn list_changes(&self) -> Result<Vec<FileChange>, BackendError> {
        let repo = crate::open_repo_uncached(&self.context.work_dir)
            .map_err(|e| BackendError::Git(e.to_string()))?;
        list_changes(&repo).map_err(|e| BackendError::Git(e.to_string()))
    }

    fn head_hex(&self) -> Result<Option<String>, BackendError> {
        Ok(resolve_head_hex(&self.context))
    }

    fn stage_file(&self, path: &Path) -> Result<(), BackendError> {
        stage_file(&self.cli, &self.context, path).map_err(|e| BackendError::Git(e.to_string()))
    }

    fn unstage_file(&self, path: &Path) -> Result<(), BackendError> {
        unstage_file(&self.cli, &self.context, path).map_err(|e| BackendError::Git(e.to_string()))
    }

    fn commit(&self, message: &str) -> Result<(), BackendError> {
        commit(&self.cli, &self.context, message, false, false)
            .map_err(|e| BackendError::Git(e.to_string()))
    }
}

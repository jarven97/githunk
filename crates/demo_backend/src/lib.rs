mod fixtures;
pub mod service;
pub use service::DemoAsyncGitService;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use githunk_core::{
    ChangeKind, CommitSummary, FileChange, FileDiffData, RefInfo, RefKind, RepoContext, ResetMode,
    StashEntry, SubmoduleInfo, WorkbenchWorktreeEntry,
};

use githunk_backend::{BackendError, RepoBackend};

use self::fixtures::{demo_head_hex, initial_state};

struct DemoState {
    commit_count: u64,
    head_branch: String,
    head_oid: String,
    changes: Vec<FileChange>,
    refs: Vec<RefInfo>,
    stashes: Vec<StashEntry>,
    worktrees: Vec<WorkbenchWorktreeEntry>,
    submodules: Vec<SubmoduleInfo>,
    commits: Vec<CommitSummary>,
    detached_commits: HashMap<String, CommitSummary>,
    working_diffs: HashMap<String, (Option<String>, Option<String>)>,
    commit_files: HashMap<String, Vec<FileChange>>,
    commit_diffs: HashMap<(String, String), (Option<String>, Option<String>)>,
}

/// Interactive, WASM-safe in-memory Git repository backend for demos and Web
/// previews without requiring a live `githunk-server` or local filesystem.
pub struct DemoRepoBackend {
    context: RepoContext,
    state: Mutex<DemoState>,
}

impl Default for DemoRepoBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl DemoRepoBackend {
    pub fn new() -> Self {
        Self {
            context: RepoContext {
                work_dir: PathBuf::from("/demo/githunk-playground"),
                git_dir: PathBuf::from("/demo/githunk-playground/.git"),
                common_dir: PathBuf::from("/demo/githunk-playground/.git"),
                parent_stack: Vec::new(),
            },
            state: Mutex::new(initial_state()),
        }
    }

    /// Resets the in-memory demo repository back to its initial sample state.
    pub fn reset(&self) {
        if let Ok(mut guard) = self.state.lock() {
            *guard = initial_state();
        }
    }

    /// Returns the number of commits created since initialization or reset.
    pub fn commit_count(&self) -> u64 {
        self.state.lock().map(|g| g.commit_count).unwrap_or(0)
    }

    /// Resets the current HEAD of the in-memory demo repository to `oid`.
    ///
    /// Supports both moving backward along first-parent history (e.g. Undo
    /// Commit) and moving forward to previously detached commits (e.g. Redo
    /// Commit).
    pub fn reset_commit(&self, oid: &str, mode: ResetMode) -> Result<(), BackendError> {
        let target_oid = oid.trim();
        let mut guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;

        if target_oid == guard.head_oid {
            match mode {
                ResetMode::Soft => {}
                ResetMode::Mixed => {
                    for change in &mut guard.changes {
                        if let Some(staged_kind) = change.staged.take() {
                            change.unstaged.get_or_insert(match staged_kind {
                                ChangeKind::Added => ChangeKind::Untracked,
                                other => other,
                            });
                        }
                    }
                }
                ResetMode::Hard => {
                    guard.changes.clear();
                }
            }
            return Ok(());
        }

        // Case 1: Reset backward along the first-parent chain from HEAD.
        let mut chain_indices = Vec::new();
        let mut cursor = guard.head_oid.clone();
        let mut reached_target = false;
        while let Some(idx) = guard.commits.iter().position(|c| c.oid == cursor) {
            let parent = guard.commits[idx].parents.first().cloned();
            chain_indices.push(idx);
            if let Some(parent_oid) = parent {
                if parent_oid == target_oid {
                    reached_target = true;
                    break;
                }
                cursor = parent_oid;
            } else {
                break;
            }
        }

        if reached_target && guard.commits.iter().any(|c| c.oid == target_oid) {
            let mut popped = Vec::with_capacity(chain_indices.len());
            let mut remove_indices = chain_indices;
            remove_indices.sort_unstable_by(|a, b| b.cmp(a));
            for idx in remove_indices {
                popped.push(guard.commits.remove(idx));
            }
            let popped_count = popped.len() as u32;
            let mut restored_files = Vec::new();
            for commit in popped {
                if let Some(files) = guard.commit_files.get(&commit.oid) {
                    restored_files.extend(files.iter().cloned());
                }
                guard.detached_commits.insert(commit.oid.clone(), commit);
            }

            guard.head_oid = target_oid.to_owned();
            let active_branch = guard.head_branch.clone();
            for r in &mut guard.refs {
                if r.kind == RefKind::LocalBranch && r.name == active_branch {
                    r.target_oid = target_oid.to_owned();
                    r.ahead = r.ahead.saturating_sub(popped_count);
                }
            }

            match mode {
                ResetMode::Soft => {
                    for file in restored_files {
                        let staged_kind = file
                            .staged
                            .or(file.unstaged)
                            .unwrap_or(ChangeKind::Modified);
                        if let Some(existing) =
                            guard.changes.iter_mut().find(|c| c.path == file.path)
                        {
                            existing.staged = Some(staged_kind);
                        } else {
                            guard.changes.push(FileChange {
                                path: file.path,
                                old_path: file.old_path,
                                staged: Some(staged_kind),
                                unstaged: None,
                            });
                        }
                    }
                }
                ResetMode::Mixed => {
                    for change in &mut guard.changes {
                        if let Some(staged_kind) = change.staged.take() {
                            change.unstaged.get_or_insert(match staged_kind {
                                ChangeKind::Added => ChangeKind::Untracked,
                                other => other,
                            });
                        }
                    }
                    for file in restored_files {
                        let raw_kind = file
                            .staged
                            .or(file.unstaged)
                            .unwrap_or(ChangeKind::Modified);
                        let unstaged_kind = match raw_kind {
                            ChangeKind::Added => ChangeKind::Untracked,
                            other => other,
                        };
                        if let Some(existing) =
                            guard.changes.iter_mut().find(|c| c.path == file.path)
                        {
                            existing.unstaged = Some(unstaged_kind);
                        } else {
                            guard.changes.push(FileChange {
                                path: file.path,
                                old_path: file.old_path,
                                staged: None,
                                unstaged: Some(unstaged_kind),
                            });
                        }
                    }
                }
                ResetMode::Hard => {
                    guard.changes.clear();
                }
            }
            return Ok(());
        }

        // Case 2: Reset forward to a previously detached commit (e.g. Redo Commit).
        if guard.detached_commits.contains_key(target_oid) {
            let mut chain_oids = Vec::new();
            let mut cur = target_oid.to_owned();
            while let Some(commit) = guard.detached_commits.get(&cur) {
                chain_oids.push(cur.clone());
                if let Some(parent) = commit.parents.first() {
                    if guard.commits.iter().any(|c| c.oid == *parent) {
                        break;
                    }
                    cur = parent.clone();
                } else {
                    break;
                }
            }

            let mut restored_commits = Vec::with_capacity(chain_oids.len());
            for commit_oid in chain_oids {
                if let Some(commit) = guard.detached_commits.remove(&commit_oid) {
                    restored_commits.push(commit);
                }
            }
            let restored_count = restored_commits.len() as u32;
            let mut committed_paths = Vec::new();
            for commit in restored_commits.into_iter().rev() {
                if let Some(files) = guard.commit_files.get(&commit.oid) {
                    committed_paths.extend(files.iter().map(|f| f.path.clone()));
                }
                guard.commits.insert(0, commit);
            }

            guard.head_oid = target_oid.to_owned();
            let active_branch = guard.head_branch.clone();
            for r in &mut guard.refs {
                if r.kind == RefKind::LocalBranch && r.name == active_branch {
                    r.target_oid = target_oid.to_owned();
                    r.ahead += restored_count;
                }
            }

            match mode {
                ResetMode::Soft => {
                    for change in &mut guard.changes {
                        if committed_paths.iter().any(|p| p == &change.path) {
                            change.staged = None;
                        }
                    }
                    guard
                        .changes
                        .retain(|c| c.staged.is_some() || c.unstaged.is_some());
                }
                ResetMode::Mixed => {
                    for change in &mut guard.changes {
                        if committed_paths.iter().any(|p| p == &change.path) {
                            change.staged = None;
                        } else if let Some(staged_kind) = change.staged.take() {
                            change.unstaged.get_or_insert(match staged_kind {
                                ChangeKind::Added => ChangeKind::Untracked,
                                other => other,
                            });
                        }
                    }
                    guard
                        .changes
                        .retain(|c| c.staged.is_some() || c.unstaged.is_some());
                }
                ResetMode::Hard => {
                    guard.changes.clear();
                }
            }
            return Ok(());
        }

        // Case 3: Target exists elsewhere in commit history.
        if guard.commits.iter().any(|c| c.oid == target_oid) {
            guard.head_oid = target_oid.to_owned();
            let active_branch = guard.head_branch.clone();
            for r in &mut guard.refs {
                if r.kind == RefKind::LocalBranch && r.name == active_branch {
                    r.target_oid = target_oid.to_owned();
                }
            }
            match mode {
                ResetMode::Soft => {}
                ResetMode::Mixed => {
                    for change in &mut guard.changes {
                        if let Some(staged_kind) = change.staged.take() {
                            change.unstaged.get_or_insert(match staged_kind {
                                ChangeKind::Added => ChangeKind::Untracked,
                                other => other,
                            });
                        }
                    }
                }
                ResetMode::Hard => {
                    guard.changes.clear();
                }
            }
            return Ok(());
        }

        Err(BackendError::NotFound(format!(
            "commit not found in demo repo: {target_oid}"
        )))
    }
}

impl RepoBackend for DemoRepoBackend {
    fn context(&self) -> &RepoContext {
        &self.context
    }

    fn list_changes(&self) -> Result<Vec<FileChange>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        Ok(guard.changes.clone())
    }

    fn head_hex(&self) -> Result<Option<String>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        Ok(Some(guard.head_oid.clone()))
    }

    fn stage_file(&self, path: &Path) -> Result<(), BackendError> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let Some(entry) = guard.changes.iter_mut().find(|c| c.path == path) else {
            return Err(BackendError::InvalidInput(format!(
                "file not found in demo working tree: {}",
                path.display()
            )));
        };
        let next_staged = match entry.unstaged {
            Some(ChangeKind::Untracked) => Some(ChangeKind::Added),
            Some(kind) => Some(kind),
            None => entry.staged,
        };
        entry.staged = next_staged;
        entry.unstaged = None;
        Ok(())
    }

    fn unstage_file(&self, path: &Path) -> Result<(), BackendError> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let Some(entry) = guard.changes.iter_mut().find(|c| c.path == path) else {
            return Err(BackendError::InvalidInput(format!(
                "file not found in demo index: {}",
                path.display()
            )));
        };
        if let Some(staged_kind) = entry.staged.take() {
            entry.unstaged = Some(match staged_kind {
                ChangeKind::Added => ChangeKind::Untracked,
                other => other,
            });
        }
        Ok(())
    }

    fn commit(&self, message: &str) -> Result<(), BackendError> {
        let trimmed = message.trim();
        if trimmed.is_empty() {
            return Err(BackendError::InvalidInput(
                "commit message must not be empty".to_owned(),
            ));
        }
        let mut guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let staged_files: Vec<FileChange> = guard
            .changes
            .iter()
            .filter(|c| c.is_staged())
            .cloned()
            .collect();
        if staged_files.is_empty() {
            return Err(BackendError::InvalidInput(
                "no staged changes to commit".to_owned(),
            ));
        }

        let parent_oid = guard.head_oid.clone();
        guard.commit_count += 1;
        let new_oid = demo_head_hex(guard.commit_count + 0x1000);
        let (subject, body) = match trimmed.split_once('\n') {
            Some((s, b)) => (s.trim().to_owned(), b.trim().to_owned()),
            None => (trimmed.to_owned(), String::new()),
        };

        let mut committed_diffs = Vec::new();
        for file in &staged_files {
            let key = file.path.to_string_lossy().into_owned();
            if let Some(diff_pair) = guard.working_diffs.get(&key).cloned() {
                committed_diffs.push((key, diff_pair));
            }
        }
        for (path, diff_pair) in committed_diffs {
            guard
                .commit_diffs
                .insert((new_oid.clone(), path), diff_pair);
        }
        guard.commit_files.insert(new_oid.clone(), staged_files);

        let commit_count = guard.commit_count;
        guard.commits.insert(
            0,
            CommitSummary {
                oid: new_oid.clone(),
                parents: vec![parent_oid],
                author_name: "Demo User".to_owned(),
                author_email: "demo@githunk.dev".to_owned(),
                timestamp: 1_765_900_000 + (commit_count as i64) * 60,
                subject,
                body,
            },
        );
        guard.head_oid = new_oid.clone();
        let active_branch = guard.head_branch.clone();
        for r in &mut guard.refs {
            if r.kind == RefKind::LocalBranch && r.name == active_branch {
                r.target_oid = new_oid.clone();
                r.ahead += 1;
            }
        }

        for change in &mut guard.changes {
            change.staged = None;
        }
        guard
            .changes
            .retain(|c| c.staged.is_some() || c.unstaged.is_some());
        Ok(())
    }

    fn list_refs(&self) -> Result<Vec<RefInfo>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        Ok(guard.refs.clone())
    }

    fn list_stashes(&self) -> Result<Vec<StashEntry>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        Ok(guard.stashes.clone())
    }

    fn list_worktrees(&self) -> Result<Vec<WorkbenchWorktreeEntry>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        Ok(guard.worktrees.clone())
    }

    fn list_submodules(&self) -> Result<Vec<SubmoduleInfo>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        Ok(guard.submodules.clone())
    }

    fn list_commits(&self, limit: usize) -> Result<Vec<CommitSummary>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        Ok(guard.commits.iter().take(limit).cloned().collect())
    }

    fn file_diff(&self, path: &Path, _staged: bool) -> Result<FileDiffData, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let key = path.to_string_lossy().into_owned();
        let (old_content, new_content) = guard
            .working_diffs
            .get(&key)
            .cloned()
            .unwrap_or((None, Some(format!("// Preview for {key}\n"))));
        Ok(FileDiffData {
            path: key,
            old_content,
            new_content,
            is_binary: false,
        })
    }

    fn commit_changes(&self, oid: &str) -> Result<Vec<FileChange>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        if let Some(files) = guard.commit_files.get(oid) {
            return Ok(files.clone());
        }
        Ok(vec![FileChange {
            path: PathBuf::from("README.md"),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        }])
    }

    fn commit_file_diff(&self, oid: &str, path: &Path) -> Result<FileDiffData, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let key = path.to_string_lossy().into_owned();
        let (old_content, new_content) = guard
            .commit_diffs
            .get(&(oid.to_owned(), key.clone()))
            .cloned()
            .unwrap_or_else(|| {
                (
                    Some(format!("// Previous version of {key}\n")),
                    Some(format!(
                        "// Updated in commit {}\n",
                        oid.chars().take(7).collect::<String>()
                    )),
                )
            });
        Ok(FileDiffData {
            path: key,
            old_content,
            new_content,
            is_binary: false,
        })
    }

    fn checkout_ref(&self, ref_name: &str) -> Result<(), BackendError> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let Some(target) = guard
            .refs
            .iter()
            .find(|r| r.name == ref_name || r.full_name == ref_name)
            .cloned()
        else {
            return Err(BackendError::InvalidInput(format!(
                "ref not found in demo repo: {ref_name}"
            )));
        };
        guard.head_oid = target.target_oid.clone();
        guard.head_branch = target.name.clone();
        for r in &mut guard.refs {
            r.is_head = r.kind == RefKind::LocalBranch && r.name == target.name;
        }
        Ok(())
    }

    fn discard_file(&self, path: &Path) -> Result<(), BackendError> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let Some(pos) = guard.changes.iter().position(|c| c.path == path) else {
            return Err(BackendError::InvalidInput(format!(
                "file not found in demo working tree: {}",
                path.display()
            )));
        };
        guard.changes[pos].unstaged = None;
        if guard.changes[pos].staged.is_none() {
            guard.changes.remove(pos);
        }
        Ok(())
    }
}

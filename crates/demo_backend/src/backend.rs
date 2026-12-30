use std::path::{Path, PathBuf};
use std::sync::Mutex;

use githunk_backend::{BackendError, RepoBackend};
use githunk_core::{
    ChangeKind, CommitSummary, FileChange, FileDiffData, RefInfo, RepoContext, RepoTargetKind,
    ResetMode, ResolvedRepoTarget, StashEntry, SubmoduleInfo, WorkbenchWorktreeEntry,
};

use crate::fixtures::{MAIN_GIT_DIR, MAIN_WORKTREE_PATH, initial_workspace};
use crate::{DemoRepoSlot, DemoWorkspaceState, submodule_parent_worktree};

/// Interactive, WASM-safe in-memory Git repository backend for demos and Web
/// previews without requiring a live `githunk-server` or local filesystem.
pub struct DemoRepoBackend {
    context: RepoContext,
    state: Mutex<DemoWorkspaceState>,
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
                work_dir: PathBuf::from(MAIN_WORKTREE_PATH),
                git_dir: PathBuf::from(MAIN_GIT_DIR),
                common_dir: PathBuf::from(MAIN_GIT_DIR),
                parent_stack: Vec::new(),
            },
            state: Mutex::new(initial_workspace()),
        }
    }

    /// Resets the in-memory demo workspace back to its initial sample state.
    pub fn reset(&self) {
        if let Ok(mut guard) = self.state.lock() {
            *guard = initial_workspace();
        }
    }

    /// Returns the number of commits created on the main demo repository since initialization or reset.
    pub fn commit_count(&self) -> u64 {
        self.state
            .lock()
            .map(|g| g.playground.commit_count)
            .unwrap_or(0)
    }

    pub(crate) fn resolve_target(&self, path: &Path) -> Result<ResolvedRepoTarget, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let (slot, norm) = guard.resolve_slot(path);
        match slot {
            DemoRepoSlot::PlaygroundWorktree(idx) => {
                let wt = &guard.playground.worktrees[idx];
                Ok(ResolvedRepoTarget {
                    kind: if wt.is_main {
                        RepoTargetKind::MainWorktree
                    } else {
                        RepoTargetKind::LinkedWorktree {
                            main_work_dir: PathBuf::from(MAIN_WORKTREE_PATH),
                        }
                    },
                    root_work_dir: PathBuf::from(MAIN_WORKTREE_PATH),
                    active_worktree: wt.path.clone(),
                    common_dir: guard.playground.common_dir.clone(),
                    parent_stack: Vec::new(),
                })
            }
            DemoRepoSlot::Submodule => {
                let parent = submodule_parent_worktree(&norm);
                Ok(ResolvedRepoTarget {
                    kind: RepoTargetKind::MainWorktree,
                    root_work_dir: norm.clone(),
                    active_worktree: norm,
                    common_dir: guard.submodule.common_dir.clone(),
                    parent_stack: vec![parent],
                })
            }
        }
    }

    pub(crate) fn context_for(
        &self,
        path: &Path,
        parent_stack: Option<Vec<PathBuf>>,
    ) -> Result<RepoContext, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let (slot, norm) = guard.resolve_slot(path);
        match slot {
            DemoRepoSlot::PlaygroundWorktree(idx) => {
                let wt = &guard.playground.worktrees[idx];
                Ok(RepoContext {
                    work_dir: wt.path.clone(),
                    git_dir: wt.git_dir.clone(),
                    common_dir: guard.playground.common_dir.clone(),
                    parent_stack: parent_stack.unwrap_or_default(),
                })
            }
            DemoRepoSlot::Submodule => {
                let wt = &guard.submodule.worktrees[0];
                let stack = match parent_stack {
                    Some(stack) if !stack.is_empty() => stack,
                    _ => vec![submodule_parent_worktree(&norm)],
                };
                Ok(RepoContext {
                    work_dir: norm,
                    git_dir: wt.git_dir.clone(),
                    common_dir: guard.submodule.common_dir.clone(),
                    parent_stack: stack,
                })
            }
        }
    }

    pub(crate) fn head_hex_for(&self, repo_path: &Path) -> Result<Option<String>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let (slot, _) = guard.resolve_slot(repo_path);
        let (repo, wt_idx) = guard.repo_and_wt(slot);
        Ok(Some(repo.worktrees[wt_idx].head_oid.clone()))
    }

    pub(crate) fn list_changes_for(
        &self,
        repo_path: &Path,
    ) -> Result<Vec<FileChange>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let (slot, _) = guard.resolve_slot(repo_path);
        let (repo, wt_idx) = guard.repo_and_wt(slot);
        Ok(repo.worktrees[wt_idx].changes.clone())
    }

    pub(crate) fn list_refs_for(&self, repo_path: &Path) -> Result<Vec<RefInfo>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let (slot, _) = guard.resolve_slot(repo_path);
        let (repo, wt_idx) = guard.repo_and_wt(slot);
        Ok(repo.refs_for_worktree(wt_idx))
    }

    pub(crate) fn list_stashes_for(
        &self,
        repo_path: &Path,
    ) -> Result<Vec<StashEntry>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let (slot, _) = guard.resolve_slot(repo_path);
        let (repo, _) = guard.repo_and_wt(slot);
        Ok(repo.stashes.clone())
    }

    pub(crate) fn list_worktrees_for(
        &self,
        repo_path: &Path,
    ) -> Result<Vec<WorkbenchWorktreeEntry>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let (slot, norm) = guard.resolve_slot(repo_path);
        match slot {
            DemoRepoSlot::PlaygroundWorktree(_) => Ok(guard.playground.worktree_entries()),
            DemoRepoSlot::Submodule => {
                let wt = &guard.submodule.worktrees[0];
                Ok(vec![WorkbenchWorktreeEntry {
                    path: norm.to_string_lossy().into_owned(),
                    branch: wt.head_branch.clone(),
                    head_oid: Some(wt.head_oid.clone()),
                    is_main: true,
                }])
            }
        }
    }

    pub(crate) fn list_submodules_for(
        &self,
        repo_path: &Path,
    ) -> Result<Vec<SubmoduleInfo>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let (slot, _) = guard.resolve_slot(repo_path);
        let (repo, _) = guard.repo_and_wt(slot);
        Ok(repo.submodules.clone())
    }

    pub(crate) fn list_commits_for(
        &self,
        repo_path: &Path,
        limit: usize,
    ) -> Result<Vec<CommitSummary>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let (slot, _) = guard.resolve_slot(repo_path);
        let (repo, _) = guard.repo_and_wt(slot);
        Ok(repo.commits.iter().take(limit).cloned().collect())
    }

    pub(crate) fn file_diff_for(
        &self,
        repo_path: &Path,
        file_path: &Path,
        _staged: bool,
    ) -> Result<FileDiffData, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let (slot, _) = guard.resolve_slot(repo_path);
        let (repo, wt_idx) = guard.repo_and_wt(slot);
        let key = githunk_util::path::to_posix_path_string(file_path);
        let (old_content, new_content) = repo.worktrees[wt_idx]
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

    pub(crate) fn commit_changes_for(
        &self,
        repo_path: &Path,
        oid: &str,
    ) -> Result<Vec<FileChange>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let (slot, _) = guard.resolve_slot(repo_path);
        let (repo, _) = guard.repo_and_wt(slot);
        if let Some(files) = repo.commit_files.get(oid) {
            return Ok(files.clone());
        }
        Ok(vec![FileChange {
            path: PathBuf::from("README.md"),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        }])
    }

    pub(crate) fn commit_file_diff_for(
        &self,
        repo_path: &Path,
        oid: &str,
        file_path: &Path,
    ) -> Result<FileDiffData, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let (slot, _) = guard.resolve_slot(repo_path);
        let (repo, _) = guard.repo_and_wt(slot);
        let key = githunk_util::path::to_posix_path_string(file_path);
        let (old_content, new_content) = repo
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

    pub(crate) fn stage_file_for(
        &self,
        repo_path: &Path,
        file_path: &Path,
    ) -> Result<(), BackendError> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let (slot, _) = guard.resolve_slot(repo_path);
        let (repo, wt_idx) = guard.repo_and_wt_mut(slot);
        repo.stage_file(wt_idx, file_path)
    }

    pub(crate) fn unstage_file_for(
        &self,
        repo_path: &Path,
        file_path: &Path,
    ) -> Result<(), BackendError> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let (slot, _) = guard.resolve_slot(repo_path);
        let (repo, wt_idx) = guard.repo_and_wt_mut(slot);
        repo.unstage_file(wt_idx, file_path)
    }

    pub(crate) fn discard_file_for(
        &self,
        repo_path: &Path,
        file_path: &Path,
    ) -> Result<(), BackendError> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let (slot, _) = guard.resolve_slot(repo_path);
        let (repo, wt_idx) = guard.repo_and_wt_mut(slot);
        repo.discard_file(wt_idx, file_path)
    }

    pub(crate) fn commit_for(&self, repo_path: &Path, message: &str) -> Result<(), BackendError> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let (slot, _) = guard.resolve_slot(repo_path);
        let (repo, wt_idx) = guard.repo_and_wt_mut(slot);
        repo.commit(wt_idx, message)
    }

    pub(crate) fn checkout_ref_for(
        &self,
        repo_path: &Path,
        ref_name: &str,
    ) -> Result<(), BackendError> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let (slot, _) = guard.resolve_slot(repo_path);
        let (repo, wt_idx) = guard.repo_and_wt_mut(slot);
        repo.checkout_ref(wt_idx, ref_name)
    }

    pub(crate) fn checkout_remote_branch_for(
        &self,
        repo_path: &Path,
        remote_branch: &str,
        local_branch: &str,
        create_tracking: bool,
    ) -> Result<(), BackendError> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let (slot, _) = guard.resolve_slot(repo_path);
        let (repo, wt_idx) = guard.repo_and_wt_mut(slot);
        repo.checkout_remote_branch(wt_idx, remote_branch, local_branch, create_tracking)
    }

    pub(crate) fn reset_branch_to_remote_for(
        &self,
        repo_path: &Path,
        remote_branch: &str,
        local_branch: &str,
    ) -> Result<(), BackendError> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let (slot, _) = guard.resolve_slot(repo_path);
        let (repo, wt_idx) = guard.repo_and_wt_mut(slot);
        repo.reset_branch_to_remote(wt_idx, remote_branch, local_branch)
    }

    pub(crate) fn create_branch_for(
        &self,
        repo_path: &Path,
        name: &str,
        oid: &str,
    ) -> Result<(), BackendError> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let (slot, _) = guard.resolve_slot(repo_path);
        let (repo, _) = guard.repo_and_wt_mut(slot);
        repo.create_branch(name, oid)
    }

    /// Resets the current HEAD of the main in-memory demo repository to `oid`.
    ///
    /// Supports both moving backward along first-parent history (e.g. Undo
    /// Commit) and moving forward to previously detached commits (e.g. Redo
    /// Commit).
    pub fn reset_commit(&self, oid: &str, mode: ResetMode) -> Result<(), BackendError> {
        self.reset_commit_for(&self.context.work_dir, oid, mode)
    }

    pub(crate) fn reset_commit_for(
        &self,
        repo_path: &Path,
        oid: &str,
        mode: ResetMode,
    ) -> Result<(), BackendError> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let (slot, _) = guard.resolve_slot(repo_path);
        let (repo, wt_idx) = guard.repo_and_wt_mut(slot);
        repo.reset_commit(wt_idx, oid, mode)
    }
}

impl RepoBackend for DemoRepoBackend {
    fn context(&self) -> &RepoContext {
        &self.context
    }

    fn list_changes(&self) -> Result<Vec<FileChange>, BackendError> {
        self.list_changes_for(&self.context.work_dir)
    }

    fn head_hex(&self) -> Result<Option<String>, BackendError> {
        self.head_hex_for(&self.context.work_dir)
    }

    fn stage_file(&self, path: &Path) -> Result<(), BackendError> {
        self.stage_file_for(&self.context.work_dir, path)
    }

    fn unstage_file(&self, path: &Path) -> Result<(), BackendError> {
        self.unstage_file_for(&self.context.work_dir, path)
    }

    fn commit(&self, message: &str) -> Result<(), BackendError> {
        self.commit_for(&self.context.work_dir, message)
    }

    fn list_refs(&self) -> Result<Vec<RefInfo>, BackendError> {
        self.list_refs_for(&self.context.work_dir)
    }

    fn list_stashes(&self) -> Result<Vec<StashEntry>, BackendError> {
        self.list_stashes_for(&self.context.work_dir)
    }

    fn list_worktrees(&self) -> Result<Vec<WorkbenchWorktreeEntry>, BackendError> {
        self.list_worktrees_for(&self.context.work_dir)
    }

    fn list_submodules(&self) -> Result<Vec<SubmoduleInfo>, BackendError> {
        self.list_submodules_for(&self.context.work_dir)
    }

    fn list_commits(&self, limit: usize) -> Result<Vec<CommitSummary>, BackendError> {
        self.list_commits_for(&self.context.work_dir, limit)
    }

    fn file_diff(&self, path: &Path, staged: bool) -> Result<FileDiffData, BackendError> {
        self.file_diff_for(&self.context.work_dir, path, staged)
    }

    fn commit_changes(&self, oid: &str) -> Result<Vec<FileChange>, BackendError> {
        self.commit_changes_for(&self.context.work_dir, oid)
    }

    fn commit_file_diff(&self, oid: &str, path: &Path) -> Result<FileDiffData, BackendError> {
        self.commit_file_diff_for(&self.context.work_dir, oid, path)
    }

    fn checkout_ref(&self, ref_name: &str) -> Result<(), BackendError> {
        self.checkout_ref_for(&self.context.work_dir, ref_name)
    }

    fn discard_file(&self, path: &Path) -> Result<(), BackendError> {
        self.discard_file_for(&self.context.work_dir, path)
    }
}

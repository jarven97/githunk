mod fixtures;
pub mod service;
pub use service::DemoAsyncGitService;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use githunk_core::{
    ChangeKind, CommitSummary, FileChange, FileDiffData, RefInfo, RefKind, RepoContext,
    RepoTargetKind, ResetMode, ResolvedRepoTarget, StashEntry, SubmoduleInfo,
    WorkbenchWorktreeEntry,
};

use githunk_backend::{BackendError, RepoBackend};

use self::fixtures::{
    LINKED_WORKTREE_PATH, MAIN_GIT_DIR, MAIN_WORKTREE_PATH, SUBMODULE_REL_PATH, SUBMODULE_WORK_DIR,
    demo_head_hex, initial_workspace,
};

pub(crate) struct DemoWorktreeState {
    pub(crate) path: PathBuf,
    pub(crate) git_dir: PathBuf,
    pub(crate) is_main: bool,
    pub(crate) head_branch: Option<String>,
    pub(crate) head_oid: String,
    pub(crate) changes: Vec<FileChange>,
    pub(crate) working_diffs: HashMap<String, (Option<String>, Option<String>)>,
}

pub(crate) struct DemoRepoState {
    pub(crate) common_dir: PathBuf,
    pub(crate) commit_count: u64,
    pub(crate) refs: Vec<RefInfo>,
    pub(crate) stashes: Vec<StashEntry>,
    pub(crate) submodules: Vec<SubmoduleInfo>,
    pub(crate) commits: Vec<CommitSummary>,
    pub(crate) detached_commits: HashMap<String, CommitSummary>,
    pub(crate) commit_files: HashMap<String, Vec<FileChange>>,
    pub(crate) commit_diffs: HashMap<(String, String), (Option<String>, Option<String>)>,
    pub(crate) worktrees: Vec<DemoWorktreeState>,
}

pub(crate) struct DemoWorkspaceState {
    pub(crate) playground: DemoRepoState,
    pub(crate) submodule: DemoRepoState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DemoRepoSlot {
    PlaygroundWorktree(usize),
    Submodule,
}

fn normalize_demo_path(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        PathBuf::from(MAIN_WORKTREE_PATH)
    } else {
        PathBuf::from(trimmed)
    }
}

fn is_submodule_path(norm: &Path) -> bool {
    let s = norm.to_string_lossy();
    s == SUBMODULE_WORK_DIR
        || s == format!("{LINKED_WORKTREE_PATH}/{SUBMODULE_REL_PATH}")
        || s.ends_with(&format!("/{SUBMODULE_REL_PATH}"))
}

fn submodule_parent_worktree(norm: &Path) -> PathBuf {
    let s = norm.to_string_lossy();
    if let Some(prefix) = s.strip_suffix(&format!("/{SUBMODULE_REL_PATH}"))
        && !prefix.is_empty()
    {
        return PathBuf::from(prefix);
    }
    PathBuf::from(MAIN_WORKTREE_PATH)
}

impl DemoWorkspaceState {
    fn resolve_slot(&self, path: &Path) -> (DemoRepoSlot, PathBuf) {
        let norm = normalize_demo_path(path);
        if is_submodule_path(&norm) {
            return (DemoRepoSlot::Submodule, norm);
        }
        if let Some(idx) = self.playground.worktrees.iter().position(|wt| wt.path == norm) {
            return (DemoRepoSlot::PlaygroundWorktree(idx), norm);
        }
        (
            DemoRepoSlot::PlaygroundWorktree(0),
            PathBuf::from(MAIN_WORKTREE_PATH),
        )
    }

    fn repo_and_wt(&self, slot: DemoRepoSlot) -> (&DemoRepoState, usize) {
        match slot {
            DemoRepoSlot::PlaygroundWorktree(idx) => (&self.playground, idx),
            DemoRepoSlot::Submodule => (&self.submodule, 0),
        }
    }

    fn repo_and_wt_mut(&mut self, slot: DemoRepoSlot) -> (&mut DemoRepoState, usize) {
        match slot {
            DemoRepoSlot::PlaygroundWorktree(idx) => (&mut self.playground, idx),
            DemoRepoSlot::Submodule => (&mut self.submodule, 0),
        }
    }
}

impl DemoRepoState {
    fn refs_for_worktree(&self, wt_idx: usize) -> Vec<RefInfo> {
        let head_branch = self.worktrees[wt_idx].head_branch.as_deref();
        self.refs
            .iter()
            .cloned()
            .map(|mut r| {
                r.is_head =
                    r.kind == RefKind::LocalBranch && head_branch == Some(r.name.as_str());
                r
            })
            .collect()
    }

    fn worktree_entries(&self) -> Vec<WorkbenchWorktreeEntry> {
        self.worktrees
            .iter()
            .map(|wt| WorkbenchWorktreeEntry {
                path: wt.path.to_string_lossy().into_owned(),
                branch: wt.head_branch.clone(),
                head_oid: Some(wt.head_oid.clone()),
                is_main: wt.is_main,
            })
            .collect()
    }

    fn stage_file(&mut self, wt_idx: usize, path: &Path) -> Result<(), BackendError> {
        let wt = &mut self.worktrees[wt_idx];
        let Some(entry) = wt.changes.iter_mut().find(|c| c.path == path) else {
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

    fn unstage_file(&mut self, wt_idx: usize, path: &Path) -> Result<(), BackendError> {
        let wt = &mut self.worktrees[wt_idx];
        let Some(entry) = wt.changes.iter_mut().find(|c| c.path == path) else {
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

    fn discard_file(&mut self, wt_idx: usize, path: &Path) -> Result<(), BackendError> {
        let wt = &mut self.worktrees[wt_idx];
        let Some(pos) = wt.changes.iter().position(|c| c.path == path) else {
            return Err(BackendError::InvalidInput(format!(
                "file not found in demo working tree: {}",
                path.display()
            )));
        };
        wt.changes[pos].unstaged = None;
        if wt.changes[pos].staged.is_none() {
            wt.changes.remove(pos);
        }
        Ok(())
    }

    fn commit(&mut self, wt_idx: usize, message: &str) -> Result<(), BackendError> {
        let trimmed = message.trim();
        if trimmed.is_empty() {
            return Err(BackendError::InvalidInput(
                "commit message must not be empty".to_owned(),
            ));
        }
        let staged_files: Vec<FileChange> = self.worktrees[wt_idx]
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

        let parent_oid = self.worktrees[wt_idx].head_oid.clone();
        let active_branch = self.worktrees[wt_idx].head_branch.clone();
        self.commit_count += 1;
        let new_oid = demo_head_hex(self.commit_count + 0x1000);
        let (subject, body) = match trimmed.split_once('\n') {
            Some((s, b)) => (s.trim().to_owned(), b.trim().to_owned()),
            None => (trimmed.to_owned(), String::new()),
        };

        let mut committed_diffs = Vec::new();
        for file in &staged_files {
            let key = file.path.to_string_lossy().into_owned();
            if let Some(diff_pair) = self.worktrees[wt_idx].working_diffs.get(&key).cloned() {
                committed_diffs.push((key, diff_pair));
            }
        }
        for (path, diff_pair) in committed_diffs {
            self.commit_diffs.insert((new_oid.clone(), path), diff_pair);
        }
        self.commit_files.insert(new_oid.clone(), staged_files);

        let commit_count = self.commit_count;
        self.commits.insert(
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
        self.worktrees[wt_idx].head_oid = new_oid.clone();
        if let Some(active_branch) = active_branch {
            for r in &mut self.refs {
                if r.kind == RefKind::LocalBranch && r.name == active_branch {
                    r.target_oid = new_oid.clone();
                    r.ahead += 1;
                }
            }
        }

        for change in &mut self.worktrees[wt_idx].changes {
            change.staged = None;
        }
        self.worktrees[wt_idx]
            .changes
            .retain(|c| c.staged.is_some() || c.unstaged.is_some());
        Ok(())
    }

    fn checkout_ref(&mut self, wt_idx: usize, ref_name: &str) -> Result<(), BackendError> {
        let trimmed = ref_name.trim();
        if let Some(target) = self
            .refs
            .iter()
            .find(|r| r.name == trimmed || r.full_name == trimmed)
            .cloned()
        {
            self.worktrees[wt_idx].head_oid = target.target_oid.clone();
            self.worktrees[wt_idx].head_branch = match target.kind {
                RefKind::LocalBranch => Some(target.name),
                RefKind::RemoteBranch | RefKind::Tag => None,
            };
            return Ok(());
        }
        if let Some(commit) = self
            .commits
            .iter()
            .find(|c| c.oid == trimmed || c.oid.starts_with(trimmed))
            .cloned()
        {
            self.worktrees[wt_idx].head_oid = commit.oid;
            self.worktrees[wt_idx].head_branch = None;
            return Ok(());
        }
        Err(BackendError::InvalidInput(format!(
            "ref not found in demo repo: {ref_name}"
        )))
    }

    fn checkout_remote_branch(
        &mut self,
        wt_idx: usize,
        remote_branch: &str,
        local_branch: &str,
        create_tracking: bool,
    ) -> Result<(), BackendError> {
        let remote = self
            .refs
            .iter()
            .find(|r| {
                r.kind == RefKind::RemoteBranch
                    && (r.name == remote_branch || r.full_name == remote_branch)
            })
            .cloned()
            .ok_or_else(|| {
                BackendError::InvalidInput(format!(
                    "remote branch not found in demo repo: {remote_branch}"
                ))
            })?;

        if let Some(existing) = self
            .refs
            .iter()
            .find(|r| r.kind == RefKind::LocalBranch && r.name == local_branch)
            .cloned()
        {
            self.worktrees[wt_idx].head_branch = Some(existing.name);
            self.worktrees[wt_idx].head_oid = existing.target_oid;
            return Ok(());
        }

        if create_tracking {
            self.refs.push(RefInfo {
                name: local_branch.to_owned(),
                full_name: format!("refs/heads/{local_branch}"),
                kind: RefKind::LocalBranch,
                target_oid: remote.target_oid.clone(),
                is_head: false,
                upstream: Some(remote.name),
                ahead: 0,
                behind: 0,
            });
            self.worktrees[wt_idx].head_branch = Some(local_branch.to_owned());
            self.worktrees[wt_idx].head_oid = remote.target_oid;
            return Ok(());
        }

        Err(BackendError::InvalidInput(format!(
            "local branch not found in demo repo: {local_branch}"
        )))
    }

    fn reset_branch_to_remote(
        &mut self,
        wt_idx: usize,
        remote_branch: &str,
        local_branch: &str,
    ) -> Result<(), BackendError> {
        let remote_oid = self
            .refs
            .iter()
            .find(|r| {
                r.kind == RefKind::RemoteBranch
                    && (r.name == remote_branch || r.full_name == remote_branch)
            })
            .map(|r| r.target_oid.clone())
            .ok_or_else(|| {
                BackendError::InvalidInput(format!(
                    "remote branch not found in demo repo: {remote_branch}"
                ))
            })?;

        if let Some(local) = self
            .refs
            .iter_mut()
            .find(|r| r.kind == RefKind::LocalBranch && r.name == local_branch)
        {
            local.target_oid = remote_oid.clone();
            local.ahead = 0;
            local.behind = 0;
        } else {
            self.refs.push(RefInfo {
                name: local_branch.to_owned(),
                full_name: format!("refs/heads/{local_branch}"),
                kind: RefKind::LocalBranch,
                target_oid: remote_oid.clone(),
                is_head: false,
                upstream: Some(remote_branch.to_owned()),
                ahead: 0,
                behind: 0,
            });
        }
        self.worktrees[wt_idx].head_branch = Some(local_branch.to_owned());
        self.worktrees[wt_idx].head_oid = remote_oid;
        Ok(())
    }

    fn create_branch(&mut self, name: &str, oid: &str) -> Result<(), BackendError> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(BackendError::InvalidInput(
                "branch name must not be empty".to_owned(),
            ));
        }
        if self
            .refs
            .iter()
            .any(|r| r.kind == RefKind::LocalBranch && r.name == trimmed)
        {
            return Err(BackendError::InvalidInput(format!(
                "branch already exists: {trimmed}"
            )));
        }
        let target_oid = self
            .commits
            .iter()
            .find(|c| c.oid == oid || c.oid.starts_with(oid))
            .map(|c| c.oid.clone())
            .or_else(|| {
                self.refs
                    .iter()
                    .find(|r| r.name == oid || r.full_name == oid)
                    .map(|r| r.target_oid.clone())
            })
            .unwrap_or_else(|| self.worktrees[0].head_oid.clone());
        self.refs.push(RefInfo {
            name: trimmed.to_owned(),
            full_name: format!("refs/heads/{trimmed}"),
            kind: RefKind::LocalBranch,
            target_oid,
            is_head: false,
            upstream: None,
            ahead: 0,
            behind: 0,
        });
        Ok(())
    }

    fn reset_commit(
        &mut self,
        wt_idx: usize,
        oid: &str,
        mode: ResetMode,
    ) -> Result<(), BackendError> {
        let target_oid = oid.trim();

        if target_oid == self.worktrees[wt_idx].head_oid {
            let wt = &mut self.worktrees[wt_idx];
            match mode {
                ResetMode::Soft => {}
                ResetMode::Mixed => {
                    for change in &mut wt.changes {
                        if let Some(staged_kind) = change.staged.take() {
                            change.unstaged.get_or_insert(match staged_kind {
                                ChangeKind::Added => ChangeKind::Untracked,
                                other => other,
                            });
                        }
                    }
                }
                ResetMode::Hard => {
                    wt.changes.clear();
                }
            }
            return Ok(());
        }

        // Case 1: Reset backward along the first-parent chain from HEAD.
        let mut chain_indices = Vec::new();
        let mut cursor = self.worktrees[wt_idx].head_oid.clone();
        let mut reached_target = false;
        while let Some(idx) = self.commits.iter().position(|c| c.oid == cursor) {
            let parent = self.commits[idx].parents.first().cloned();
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

        if reached_target && self.commits.iter().any(|c| c.oid == target_oid) {
            let mut popped = Vec::with_capacity(chain_indices.len());
            let mut remove_indices = chain_indices;
            remove_indices.sort_unstable_by(|a, b| b.cmp(a));
            for idx in remove_indices {
                popped.push(self.commits.remove(idx));
            }
            let popped_count = popped.len() as u32;
            let mut restored_files = Vec::new();
            for commit in popped {
                if let Some(files) = self.commit_files.get(&commit.oid) {
                    restored_files.extend(files.iter().cloned());
                }
                self.detached_commits.insert(commit.oid.clone(), commit);
            }

            self.worktrees[wt_idx].head_oid = target_oid.to_owned();
            if let Some(active_branch) = self.worktrees[wt_idx].head_branch.clone() {
                for r in &mut self.refs {
                    if r.kind == RefKind::LocalBranch && r.name == active_branch {
                        r.target_oid = target_oid.to_owned();
                        r.ahead = r.ahead.saturating_sub(popped_count);
                    }
                }
            }

            let wt = &mut self.worktrees[wt_idx];
            match mode {
                ResetMode::Soft => {
                    for file in restored_files {
                        let staged_kind = file
                            .staged
                            .or(file.unstaged)
                            .unwrap_or(ChangeKind::Modified);
                        if let Some(existing) =
                            wt.changes.iter_mut().find(|c| c.path == file.path)
                        {
                            existing.staged = Some(staged_kind);
                        } else {
                            wt.changes.push(FileChange {
                                path: file.path,
                                old_path: file.old_path,
                                staged: Some(staged_kind),
                                unstaged: None,
                            });
                        }
                    }
                }
                ResetMode::Mixed => {
                    for change in &mut wt.changes {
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
                            wt.changes.iter_mut().find(|c| c.path == file.path)
                        {
                            existing.unstaged = Some(unstaged_kind);
                        } else {
                            wt.changes.push(FileChange {
                                path: file.path,
                                old_path: file.old_path,
                                staged: None,
                                unstaged: Some(unstaged_kind),
                            });
                        }
                    }
                }
                ResetMode::Hard => {
                    wt.changes.clear();
                }
            }
            return Ok(());
        }

        // Case 2: Reset forward to a previously detached commit (e.g. Redo Commit).
        if self.detached_commits.contains_key(target_oid) {
            let mut chain_oids = Vec::new();
            let mut cur = target_oid.to_owned();
            while let Some(commit) = self.detached_commits.get(&cur) {
                chain_oids.push(cur.clone());
                if let Some(parent) = commit.parents.first() {
                    if self.commits.iter().any(|c| c.oid == *parent) {
                        break;
                    }
                    cur = parent.clone();
                } else {
                    break;
                }
            }

            let mut restored_commits = Vec::with_capacity(chain_oids.len());
            for commit_oid in chain_oids {
                if let Some(commit) = self.detached_commits.remove(&commit_oid) {
                    restored_commits.push(commit);
                }
            }
            let restored_count = restored_commits.len() as u32;
            let mut committed_paths = Vec::new();
            for commit in restored_commits.into_iter().rev() {
                if let Some(files) = self.commit_files.get(&commit.oid) {
                    committed_paths.extend(files.iter().map(|f| f.path.clone()));
                }
                self.commits.insert(0, commit);
            }

            self.worktrees[wt_idx].head_oid = target_oid.to_owned();
            if let Some(active_branch) = self.worktrees[wt_idx].head_branch.clone() {
                for r in &mut self.refs {
                    if r.kind == RefKind::LocalBranch && r.name == active_branch {
                        r.target_oid = target_oid.to_owned();
                        r.ahead += restored_count;
                    }
                }
            }

            let wt = &mut self.worktrees[wt_idx];
            match mode {
                ResetMode::Soft => {
                    for change in &mut wt.changes {
                        if committed_paths.iter().any(|p| p == &change.path) {
                            change.staged = None;
                        }
                    }
                    wt.changes
                        .retain(|c| c.staged.is_some() || c.unstaged.is_some());
                }
                ResetMode::Mixed => {
                    for change in &mut wt.changes {
                        if committed_paths.iter().any(|p| p == &change.path) {
                            change.staged = None;
                        } else if let Some(staged_kind) = change.staged.take() {
                            change.unstaged.get_or_insert(match staged_kind {
                                ChangeKind::Added => ChangeKind::Untracked,
                                other => other,
                            });
                        }
                    }
                    wt.changes
                        .retain(|c| c.staged.is_some() || c.unstaged.is_some());
                }
                ResetMode::Hard => {
                    wt.changes.clear();
                }
            }
            return Ok(());
        }

        // Case 3: Target exists elsewhere in commit history.
        if self.commits.iter().any(|c| c.oid == target_oid) {
            self.worktrees[wt_idx].head_oid = target_oid.to_owned();
            if let Some(active_branch) = self.worktrees[wt_idx].head_branch.clone() {
                for r in &mut self.refs {
                    if r.kind == RefKind::LocalBranch && r.name == active_branch {
                        r.target_oid = target_oid.to_owned();
                    }
                }
            }
            let wt = &mut self.worktrees[wt_idx];
            match mode {
                ResetMode::Soft => {}
                ResetMode::Mixed => {
                    for change in &mut wt.changes {
                        if let Some(staged_kind) = change.staged.take() {
                            change.unstaged.get_or_insert(match staged_kind {
                                ChangeKind::Added => ChangeKind::Untracked,
                                other => other,
                            });
                        }
                    }
                }
                ResetMode::Hard => {
                    wt.changes.clear();
                }
            }
            return Ok(());
        }

        Err(BackendError::NotFound(format!(
            "commit not found in demo repo: {target_oid}"
        )))
    }
}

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
        let key = file_path.to_string_lossy().into_owned();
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
        let key = file_path.to_string_lossy().into_owned();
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

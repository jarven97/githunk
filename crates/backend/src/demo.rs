use std::path::{Path, PathBuf};
use std::sync::Mutex;

use githunk_git_types::{ChangeKind, FileChange, RepoContext};

use crate::{BackendError, RepoBackend};

const INITIAL_HEAD_HEX: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";

#[derive(Debug, Clone)]
struct DemoState {
    commit_seq: u64,
    head_hex: String,
    changes: Vec<FileChange>,
}

impl DemoState {
    fn initial() -> Self {
        Self {
            commit_seq: 1,
            head_hex: INITIAL_HEAD_HEX.to_owned(),
            changes: vec![
                FileChange {
                    path: PathBuf::from("src/auth/token.rs"),
                    old_path: None,
                    staged: Some(ChangeKind::Added),
                    unstaged: None,
                },
                FileChange {
                    path: PathBuf::from("src/server/router.rs"),
                    old_path: None,
                    staged: Some(ChangeKind::Modified),
                    unstaged: Some(ChangeKind::Modified),
                },
                FileChange {
                    path: PathBuf::from("apps/web/index.html"),
                    old_path: None,
                    staged: None,
                    unstaged: Some(ChangeKind::Modified),
                },
                FileChange {
                    path: PathBuf::from("scripts/legacy-serve.sh"),
                    old_path: None,
                    staged: None,
                    unstaged: Some(ChangeKind::Deleted),
                },
                FileChange {
                    path: PathBuf::from("docs/demo-guide.md"),
                    old_path: None,
                    staged: None,
                    unstaged: Some(ChangeKind::Untracked),
                },
            ],
        }
    }
}

/// Pure in-memory [`RepoBackend`] for interactive Web demos and static hosting.
///
/// Supports staging, unstaging, committing, and resetting without requiring a
/// live `githunk-server` or filesystem access.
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
            state: Mutex::new(DemoState::initial()),
        }
    }

    /// Resets the demo repository back to its initial sample changes and HEAD.
    pub fn reset(&self) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        *guard = DemoState::initial();
    }
}

impl RepoBackend for DemoRepoBackend {
    fn context(&self) -> &RepoContext {
        &self.context
    }

    fn list_changes(&self) -> Result<Vec<FileChange>, BackendError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.changes.clone())
    }

    fn head_hex(&self) -> Result<Option<String>, BackendError> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(Some(guard.head_hex.clone()))
    }

    fn stage_file(&self, path: &Path) -> Result<(), BackendError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = guard.changes.iter_mut().find(|c| c.path == path) else {
            return Err(BackendError::InvalidInput(format!(
                "demo path not found: {}",
                path.display()
            )));
        };
        if let Some(unstaged) = entry.unstaged.take() {
            let promoted = match unstaged {
                ChangeKind::Untracked => ChangeKind::Added,
                other => other,
            };
            entry.staged = Some(entry.staged.unwrap_or(promoted));
        }
        Ok(())
    }

    fn unstage_file(&self, path: &Path) -> Result<(), BackendError> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = guard.changes.iter_mut().find(|c| c.path == path) else {
            return Err(BackendError::InvalidInput(format!(
                "demo path not found: {}",
                path.display()
            )));
        };
        if let Some(staged) = entry.staged.take() {
            let demoted = match staged {
                ChangeKind::Added => ChangeKind::Untracked,
                other => other,
            };
            entry.unstaged = Some(entry.unstaged.unwrap_or(demoted));
        }
        Ok(())
    }

    fn commit(&self, message: &str) -> Result<(), BackendError> {
        if message.trim().is_empty() {
            return Err(BackendError::InvalidInput(
                "commit message cannot be empty".to_owned(),
            ));
        }
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.changes.iter().any(|c| c.staged.is_some()) {
            return Err(BackendError::InvalidInput(
                "nothing staged to commit".to_owned(),
            ));
        }
        guard.changes.retain_mut(|entry| {
            entry.staged = None;
            entry.unstaged.is_some()
        });
        guard.commit_seq = guard.commit_seq.wrapping_add(1);
        let seq = guard.commit_seq;
        guard.head_hex = format!("d3m0{seq:08x}a1b2c3d4e5f60718293a4b5c");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_repo_backend_supports_stage_unstage_commit_and_reset() {
        let demo = DemoRepoBackend::new();
        let initial_head = demo.head_hex().unwrap().unwrap();
        assert_eq!(demo.list_changes().unwrap().len(), 5);

        // Stage an untracked file -> becomes staged Added.
        demo.stage_file(Path::new("docs/demo-guide.md")).unwrap();
        let after_stage = demo.list_changes().unwrap();
        let doc = after_stage
            .iter()
            .find(|c| c.path == Path::new("docs/demo-guide.md"))
            .unwrap();
        assert_eq!(doc.staged, Some(ChangeKind::Added));
        assert_eq!(doc.unstaged, None);

        // Unstage it -> returns to Untracked.
        demo.unstage_file(Path::new("docs/demo-guide.md")).unwrap();
        let after_unstage = demo.list_changes().unwrap();
        let doc = after_unstage
            .iter()
            .find(|c| c.path == Path::new("docs/demo-guide.md"))
            .unwrap();
        assert_eq!(doc.staged, None);
        assert_eq!(doc.unstaged, Some(ChangeKind::Untracked));

        // Commit clears staged entries and advances HEAD.
        demo.commit("feat: apply staged demo changes").unwrap();
        let new_head = demo.head_hex().unwrap().unwrap();
        assert_ne!(new_head, initial_head);
        let remaining = demo.list_changes().unwrap();
        assert_eq!(remaining.len(), 4);
        assert!(remaining.iter().all(|c| c.staged.is_none()));

        // Committing with nothing staged fails.
        assert!(demo.commit("empty").is_err());

        // Reset restores initial state.
        demo.reset();
        assert_eq!(demo.head_hex().unwrap().unwrap(), initial_head);
        assert_eq!(demo.list_changes().unwrap().len(), 5);
    }
}

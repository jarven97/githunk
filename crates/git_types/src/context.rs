use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RepoContext {
    pub work_dir: PathBuf,
    pub git_dir: PathBuf,
    pub common_dir: PathBuf,
    pub parent_stack: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepoTargetKind {
    MainWorktree,
    LinkedWorktree { main_work_dir: PathBuf },
    Submodule,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedRepoTarget {
    pub root_work_dir: PathBuf,
    pub active_worktree: PathBuf,
    pub parent_stack: Vec<PathBuf>,
    pub common_dir: PathBuf,
    pub kind: RepoTargetKind,
}

impl ResolvedRepoTarget {
    pub fn is_submodule(&self) -> bool {
        matches!(self.kind, RepoTargetKind::Submodule)
    }

    pub fn is_linked_worktree(&self) -> bool {
        matches!(self.kind, RepoTargetKind::LinkedWorktree { .. })
    }
}

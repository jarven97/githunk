use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChangeKind {
    Added,
    Deleted,
    Modified,
    TypeChanged,
    Conflict,
    Untracked,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    pub path: PathBuf,
    pub old_path: Option<PathBuf>,
    pub staged: Option<ChangeKind>,
    pub unstaged: Option<ChangeKind>,
}

impl FileChange {
    pub fn is_untracked(&self) -> bool {
        self.staged == Some(ChangeKind::Untracked) || self.unstaged == Some(ChangeKind::Untracked)
    }

    pub fn is_staged(&self) -> bool {
        self.staged.is_some()
    }

    pub fn is_unstaged(&self) -> bool {
        self.unstaged.is_some()
    }

    pub fn is_conflict(&self) -> bool {
        self.staged == Some(ChangeKind::Conflict) || self.unstaged == Some(ChangeKind::Conflict)
    }
}

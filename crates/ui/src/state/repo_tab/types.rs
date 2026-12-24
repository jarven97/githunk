use std::path::{Path, PathBuf};

use githunk_core::CommitPair;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SidebarFolderId {
    group: SidebarGroup,
    path: Vec<String>,
}

impl SidebarFolderId {
    pub fn new(group: SidebarGroup, path: Vec<String>) -> Self {
        Self { group, path }
    }

    pub const fn group(&self) -> SidebarGroup {
        self.group
    }

    pub fn path(&self) -> &[String] {
        &self.path
    }

    pub fn identity(&self) -> String {
        let mut identity = format!("folder:{:?}:", self.group);
        for segment in self.path() {
            identity.push_str(&format!("{}:{segment}", segment.len()));
        }
        identity
    }

    pub fn accessibility_label(&self) -> String {
        self.path().join("/")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CenterView {
    #[default]
    Graph,
    Diff,
    FilePreview,
    PluginView,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveToolbarOperation {
    Undo,
    Redo,
    Pull,
    Push,
    Branch,
    Stash,
    Pop,
    Commit,
    AbortMerge,
    AbortRebase,
    SkipRebase,
    ContinueRebase,
    ContinueMerge,
    ContinueCherryPick,
    AbortCherryPick,
    ContinueRevert,
    AbortRevert,
    StageAll,
    UnstageAll,
    DiscardAll,
    StageSelected,
    SaveResolved,
    BisectGood,
    BisectBad,
    BisectSkip,
    BisectReset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Comparison {
    Commits(CommitPair),
    WorkingTree { oid: [u8; 20] },
}

impl From<CommitPair> for Comparison {
    fn from(pair: CommitPair) -> Self {
        Self::Commits(pair)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ActiveDiff {
    WorkingTree {
        path: PathBuf,
    },
    Commit {
        oid: [u8; 20],
        path: PathBuf,
    },
    Comparison {
        comparison: Comparison,
        path: PathBuf,
    },
}

impl ActiveDiff {
    pub fn path(&self) -> &Path {
        match self {
            Self::WorkingTree { path }
            | Self::Commit { path, .. }
            | Self::Comparison { path, .. } => path,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SidebarGroup {
    Local,
    Remote,
    Stashes,
    Tags,
    Worktrees,
    Submodules,
}

impl SidebarGroup {
    pub const ALL: [Self; 6] = [
        Self::Local,
        Self::Remote,
        Self::Stashes,
        Self::Tags,
        Self::Worktrees,
        Self::Submodules,
    ];

    pub const fn collapsed_by_default(self) -> bool {
        !matches!(self, Self::Local)
    }

    pub const fn index(self) -> usize {
        match self {
            Self::Local => 0,
            Self::Remote => 1,
            Self::Stashes => 2,
            Self::Tags => 3,
            Self::Worktrees => 4,
            Self::Submodules => 5,
        }
    }
}

pub use githunk_commit_graph::{CommitAuthor, commit_author_identity, compute_commit_authors};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckoutTarget {
    Branch(String),
    Detached(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepoUndoAction {
    Checkout {
        prev_target: CheckoutTarget,
        next_target: CheckoutTarget,
    },
    Commit {
        prev_head: String,
        next_head: String,
        message: String,
    },
    CreateBranch {
        name: String,
        oid: String,
    },
    DeleteBranch {
        name: String,
        oid: String,
    },
    RenameBranch {
        from: String,
        to: String,
    },
    HeadMove {
        prev_head: String,
        next_head: String,
        mode: githunk_core::ResetMode,
    },
    StashPush {
        message: Option<String>,
    },
    StashPop {
        message: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UndoPrecheck {
    Proceed,
    NeedsDirtyConfirmation,
    HeadMovedExternally,
}

pub fn validate_undo_preconditions(
    expected_head: Option<&str>,
    current_head: Option<&str>,
    is_dirty: bool,
    requires_clean: bool,
) -> UndoPrecheck {
    if let Some(expected) = expected_head
        && current_head != Some(expected)
    {
        return UndoPrecheck::HeadMovedExternally;
    }
    if is_dirty && requires_clean {
        return UndoPrecheck::NeedsDirtyConfirmation;
    }
    UndoPrecheck::Proceed
}

impl RepoUndoAction {
    pub fn requires_clean_worktree_check(&self) -> bool {
        matches!(
            self,
            Self::Checkout { .. }
                | Self::HeadMove {
                    mode: githunk_core::ResetMode::Hard | githunk_core::ResetMode::Mixed,
                    ..
                }
        )
    }

    pub fn expected_post_head(&self) -> Option<&str> {
        match self {
            Self::Commit { next_head, .. } | Self::HeadMove { next_head, .. } => {
                Some(next_head.as_str())
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoUndoEntry {
    pub label: String,
    pub action: RepoUndoAction,
    pub expected_post_head: Option<String>,
}

impl RepoUndoEntry {
    pub fn expected_head_for_undo(&self) -> Option<&str> {
        self.expected_post_head
            .as_deref()
            .or_else(|| self.action.expected_post_head())
    }
}

#[inline]
fn oid_prefix_key(oid: &[u8; 20]) -> u64 {
    u64::from_be_bytes([
        oid[0], oid[1], oid[2], oid[3], oid[4], oid[5], oid[6], oid[7],
    ])
}

/// Compact 4-byte-per-commit sorted OID lookup table (`Box<[u32]>`), saving ~8 MB
/// over `HashMap<[u8; 20], usize>` on a 128k-commit repository while preserving
/// exact `O(log n)` lookup via binary search against `history.commits`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompactOidIndex(Box<[u32]>);

impl CompactOidIndex {
    pub fn build(commits: &[githunk_core::CommitInfo]) -> Self {
        let mut entries: Vec<(u64, u32)> = commits
            .iter()
            .enumerate()
            .map(|(idx, commit)| (oid_prefix_key(&commit.oid), idx as u32))
            .collect();
        entries.sort_unstable_by(|&(pa, ia), &(pb, ib)| {
            pa.cmp(&pb)
                .then_with(|| commits[ia as usize].oid.cmp(&commits[ib as usize].oid))
        });
        Self(entries.into_iter().map(|(_, idx)| idx).collect())
    }

    pub fn get(&self, commits: &[githunk_core::CommitInfo], oid: [u8; 20]) -> Option<usize> {
        self.0
            .binary_search_by(|&idx| commits[idx as usize].oid.cmp(&oid))
            .ok()
            .map(|pos| self.0[pos] as usize)
    }

    #[cfg(test)]
    pub fn heap_bytes(&self) -> usize {
        self.0.len() * std::mem::size_of::<u32>()
    }
}

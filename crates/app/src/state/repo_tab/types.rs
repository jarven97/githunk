use std::collections::HashMap;
use std::path::{Path, PathBuf};

use githunk_git_core::{CommitHistory, CommitPair};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SidebarFolderId {
    group: SidebarGroup,
    path: Vec<String>,
}

impl SidebarFolderId {
    pub(crate) fn new(group: SidebarGroup, path: Vec<String>) -> Self {
        Self { group, path }
    }

    pub(crate) const fn group(&self) -> SidebarGroup {
        self.group
    }

    pub(crate) fn path(&self) -> &[String] {
        &self.path
    }

    pub(crate) fn identity(&self) -> String {
        let mut identity = format!("folder:{:?}:", self.group);
        for segment in self.path() {
            identity.push_str(&format!("{}:{segment}", segment.len()));
        }
        identity
    }

    pub(crate) fn accessibility_label(&self) -> String {
        self.path().join("/")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CenterView {
    #[default]
    Graph,
    Diff,
    FilePreview,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ActiveToolbarOperation {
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
pub(crate) enum Comparison {
    Commits(CommitPair),
    Worktree { oid: [u8; 20] },
}

impl From<CommitPair> for Comparison {
    fn from(pair: CommitPair) -> Self {
        Self::Commits(pair)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ActiveDiff {
    Worktree {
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
    pub(crate) fn path(&self) -> &Path {
        match self {
            Self::Worktree { path } | Self::Commit { path, .. } | Self::Comparison { path, .. } => {
                path
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SidebarGroup {
    Local,
    Remote,
    Stashes,
    Tags,
    Worktrees,
    Submodules,
}

impl SidebarGroup {
    pub(crate) const ALL: [Self; 6] = [
        Self::Local,
        Self::Remote,
        Self::Stashes,
        Self::Tags,
        Self::Worktrees,
        Self::Submodules,
    ];

    pub(crate) const fn collapsed_by_default(self) -> bool {
        !matches!(self, Self::Local)
    }

    pub(crate) const fn index(self) -> usize {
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CommitAuthor {
    pub(crate) identity: String,
    pub(crate) name: String,
    pub(crate) email: String,
    pub(crate) commit_count: usize,
    name_search: String,
    email_search: String,
}

impl CommitAuthor {
    pub(crate) fn matches_query(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        query.is_empty() || self.name_search.contains(&query) || self.email_search.contains(&query)
    }
}

pub(super) fn commit_author_identity(name: &str, email: &str) -> String {
    let email = email.trim().to_lowercase();
    if email.is_empty() {
        format!("name:{}", name.trim().to_lowercase())
    } else {
        format!("email:{email}")
    }
}

pub(crate) fn compute_commit_authors(history: &CommitHistory) -> Vec<CommitAuthor> {
    let mut authors = Vec::<CommitAuthor>::new();
    let mut identity_map = HashMap::<String, usize>::new();
    let mut raw_cache = HashMap::<(&str, &str), usize>::new();

    for commit in &history.commits {
        let raw_key = (commit.author_name(), commit.author_email());
        if let Some(&idx) = raw_cache.get(&raw_key) {
            authors[idx].commit_count += 1;
            continue;
        }
        let identity = commit_author_identity(raw_key.0, raw_key.1);
        let idx = match identity_map.get(&identity).copied() {
            Some(idx) => {
                let author = &mut authors[idx];
                author.commit_count += 1;
                if author.name.is_empty() && !raw_key.0.trim().is_empty() {
                    author.name = raw_key.0.trim().to_owned();
                    author.name_search = author.name.to_lowercase();
                }
                if author.email.is_empty() && !raw_key.1.trim().is_empty() {
                    author.email = raw_key.1.trim().to_owned();
                    author.email_search = author.email.to_lowercase();
                }
                idx
            }
            None => {
                let name = raw_key.0.trim().to_owned();
                let email = raw_key.1.trim().to_owned();
                let idx = authors.len();
                identity_map.insert(identity.clone(), idx);
                authors.push(CommitAuthor {
                    identity,
                    name_search: name.to_lowercase(),
                    email_search: email.to_lowercase(),
                    name,
                    email,
                    commit_count: 1,
                });
                idx
            }
        };
        raw_cache.insert(raw_key, idx);
    }

    authors.sort_by(|left, right| {
        right
            .commit_count
            .cmp(&left.commit_count)
            .then_with(|| left.name_search.cmp(&right.name_search))
            .then_with(|| left.email_search.cmp(&right.email_search))
            .then_with(|| left.identity.cmp(&right.identity))
    });
    authors
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CheckoutTarget {
    Branch(String),
    Detached(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RepoUndoAction {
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
        mode: githunk_git_core::ResetMode,
    },
    StashPush {
        message: Option<String>,
    },
    StashPop {
        message: Option<String>,
    },
}

pub(crate) const UNDO_BANNER_TTL: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UndoBanner {
    pub(crate) id: u64,
    pub(crate) label: String,
    pub(crate) expires_at: std::time::Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UndoPrecheck {
    Proceed,
    NeedsDirtyConfirmation,
    HeadMovedExternally,
}

pub(crate) fn validate_undo_preconditions(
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
    pub(crate) fn requires_clean_worktree_check(&self) -> bool {
        matches!(
            self,
            Self::Checkout { .. }
                | Self::HeadMove {
                    mode: githunk_git_core::ResetMode::Hard | githunk_git_core::ResetMode::Mixed,
                    ..
                }
        )
    }

    pub(crate) fn expected_post_head(&self) -> Option<&str> {
        match self {
            Self::Commit { next_head, .. } | Self::HeadMove { next_head, .. } => {
                Some(next_head.as_str())
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RepoUndoEntry {
    pub(crate) label: String,
    pub(crate) action: RepoUndoAction,
    pub(crate) expected_post_head: Option<String>,
}

impl RepoUndoEntry {
    pub(crate) fn expected_head_for_undo(&self) -> Option<&str> {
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
pub(crate) struct CompactOidIndex(Box<[u32]>);

impl CompactOidIndex {
    pub(crate) fn build(commits: &[githunk_git_core::CommitInfo]) -> Self {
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

    pub(crate) fn get(
        &self,
        commits: &[githunk_git_core::CommitInfo],
        oid: [u8; 20],
    ) -> Option<usize> {
        self.0
            .binary_search_by(|&idx| commits[idx as usize].oid.cmp(&oid))
            .ok()
            .map(|pos| self.0[pos] as usize)
    }

    #[cfg(test)]
    pub(crate) fn heap_bytes(&self) -> usize {
        self.0.len() * std::mem::size_of::<u32>()
    }
}

/// Classification of a Git reference shown in the workbench sidebar and graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RefKind {
    LocalBranch,
    RemoteBranch,
    Tag,
}

/// Summary of a local branch, remote-tracking branch, or tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefInfo {
    pub name: String,
    pub full_name: String,
    pub kind: RefKind,
    pub target_oid: String,
    pub is_head: bool,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
}

/// Summary of a stash entry in `refs/stash`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StashEntry {
    pub index: usize,
    pub oid: String,
    pub message: String,
}

/// Summary of a linked or main Git worktree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkbenchWorktreeEntry {
    pub path: String,
    pub branch: Option<String>,
    pub head_oid: Option<String>,
    pub is_main: bool,
}

/// Summary of a Git submodule entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubmoduleInfo {
    pub name: String,
    pub path: String,
    pub head_oid: Option<String>,
    pub status: String,
}

/// Commit metadata displayed in the commit graph and inspector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitSummary {
    pub oid: String,
    pub parents: Vec<String>,
    pub author_name: String,
    pub author_email: String,
    pub timestamp: i64,
    pub subject: String,
    pub body: String,
}

/// Textual before/after content for rendering a file diff in the workbench.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDiffData {
    pub path: String,
    pub old_content: Option<String>,
    pub new_content: Option<String>,
    pub is_binary: bool,
}

/// Discovered repository entry returned by `DiscoverRepos`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoSummary {
    pub path: String,
    pub name: String,
    pub head_branch: Option<String>,
}

pub mod cli_runner;
pub mod commit_actions;
pub mod commit_store;
pub mod context;
pub mod diff_tree;
pub mod operations;
pub mod repository;
pub mod status;
pub mod watcher;

pub use diff_tree::{
    DiffError, FileDiff, diff_contents, load_commit_file_diff, load_commit_pair_file_diff,
    load_commit_worktree_file_diff, load_file_diff, load_staged_file_diff,
};
pub use notify::Watcher as RepositoryWatcher;
pub use repository::{RepoSnapshot, SnapshotError, StashInfo, WorktreeInfo, load_snapshot};
pub use status::{ChangeKind, FileChange, list_changes};
pub use watcher::{WatchEvent, spawn_watcher};

pub use cli_runner::{CliError, GitCli, ShellEnvironment, capture_login_shell_environment};
pub use commit_actions::{
    CommitActionError, CommitPatchKind, commit_branch_name, commit_url_from_remote,
    commit_worktree_files, load_commit_patch, load_remote_url,
};
pub use commit_store::{
    CommitHistory, CommitInfo, CommitPair, HISTORY_FIRST_PAGE_SIZE, HistoryError, head_oid,
    load_commit_files, load_commit_pair_files, load_history, load_history_page,
    matching_commit_indexes, oid_hex,
};
pub use context::{ContextError, RepoContext};
pub use operations::{
    ResetMode, checkout_commit, cherry_pick_commit, commit, create_branch, create_tag,
    head_commit_message, reset_commit, revert_commit, stage_file, unstage_file,
};

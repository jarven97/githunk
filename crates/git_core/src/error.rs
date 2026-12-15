use std::io;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::time::Duration;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum CliError {
    #[error("failed to spawn {program}: {source}")]
    Spawn {
        program: String,
        #[source]
        source: io::Error,
    },
    #[error("failed to collect output from {program}: {source}")]
    Output {
        program: String,
        #[source]
        source: io::Error,
    },
    #[error("{program} exited with {status}: {stderr}")]
    Failed {
        program: String,
        status: ExitStatus,
        stderr: String,
    },
    #[error("{program} cancelled")]
    Cancelled { program: String },
    #[error("{program} timed out after {}s", timeout.as_secs())]
    TimedOut { program: String, timeout: Duration },
}

#[derive(Debug, Error)]
pub enum ContextError {
    #[error("cannot open repository at {path}: {source}")]
    Open {
        path: PathBuf,
        #[source]
        source: gix::Error,
    },
    #[error("cannot resolve repository path {path}: {source}")]
    Canonicalize {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("repository has no working directory")]
    NoWorkTree,
}

#[derive(Debug, Error)]
pub enum StatusError {
    #[error(transparent)]
    Git(#[from] gix::Error),
    #[error("repository path is not valid on this platform: {0}")]
    InvalidPath(String),
}

#[derive(Debug, Error)]
pub enum SnapshotError {
    #[error(transparent)]
    Context(#[from] ContextError),
    #[error(transparent)]
    Git(#[from] gix::Error),
    #[error(transparent)]
    Status(#[from] StatusError),
    #[error(transparent)]
    Cli(#[from] CliError),
    #[error("repository status task panicked")]
    StatusTaskPanicked,
}

#[derive(Debug, Error)]
pub enum HistoryError {
    #[error(transparent)]
    Cli(#[from] CliError),
    #[error(transparent)]
    Git(#[from] gix::Error),
    #[error("invalid commit record from git log")]
    InvalidRecord,
}

#[derive(Debug, Error)]
pub enum DiffError {
    #[error(transparent)]
    Git(#[from] gix::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("merge conflicts require a dedicated conflict view")]
    Conflict,
    #[error("submodule diffs require a dedicated view")]
    Submodule,
}

#[derive(Debug, Error)]
pub enum CommitActionError {
    #[error(transparent)]
    Cli(#[from] CliError),
    #[error("git returned a patch that is not valid UTF-8")]
    InvalidPatch,
}

#[derive(Debug, Error)]
pub enum RewriteError {
    #[error(transparent)]
    Cli(#[from] CliError),
    #[error("cannot rewrite a merge commit")]
    MergeCommit,
    #[error("this commit has no parent to move past")]
    RootCommit,
    #[error("this commit has no child to move past")]
    HeadCommit,
    #[error("this commit is not part of the checked out history")]
    Unreachable,
    #[error("history rewriting failed: {0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, Error)]
pub enum ActivityError {
    #[error(transparent)]
    Cli(#[from] CliError),
    #[error(transparent)]
    Context(#[from] ContextError),
    #[error(transparent)]
    Git(#[from] gix::Error),
    #[error("invalid activity record from git log")]
    InvalidRecord,
    #[error("invalid git reference: {0}")]
    InvalidRef(String),
}

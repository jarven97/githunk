//! Cooperative cancellation token shared across background Git tasks and
//! child subprocesses.
//!
//! When a repository tab is closed, parked, switched to another worktree, or
//! superseded by a newer refresh, calling [`CancellationToken::cancel`] signals
//! in-flight tasks and allows subprocess runners (`GitCli`) to terminate running
//! child process trees promptly instead of leaking background CPU/IO work.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Dedicated execution pools for isolating Git/gix and CPU-bound compute work
/// from GPUI's UI thread and from each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GithunkExecutorPool {
    /// User-initiated mutations and commands (Pull, Push, Commit, Stage, Checkout, Rebase).
    Interactive,
    /// Repository open, full snapshot refresh, and history loading.
    RepoLoad,
    /// File diffs, commit file lists, previews, and metadata scans.
    DiffAndMetadata,
    /// Background periodic and Hub batch `git fetch` network I/O, isolated from
    /// interactive and diff/metadata pools so slow remotes never stall local UI.
    BackgroundFetch,
    /// Heavy background full-history traversals, isolated from `RepoLoad` so
    /// interactive snapshot refreshes and first-page history loads never queue
    /// behind multi-second full-history scans.
    BackgroundHistory,
    /// Bounded CPU-bound compute pool for patch parsing, inline word-diff, and
    /// syntax highlighting, isolated from Git I/O pools and capped to avoid
    /// saturating all CPU cores.
    Compute,
}


impl GithunkExecutorPool {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Interactive => "githunk-git-interactive",
            Self::RepoLoad => "githunk-git-repo-load",
            Self::DiffAndMetadata => "githunk-git-diff",
            Self::BackgroundFetch => "githunk-git-bg-fetch",
            Self::BackgroundHistory => "githunk-git-bg-history",
            Self::Compute => "githunk-compute",
        }
    }
}

/// Lock-free monotonic generation slot used to coalesce rapid superseded async
/// requests across both Native and WASM targets.
#[derive(Clone, Debug, Default)]
pub struct LatestGenerationSlot {
    generation: Arc<AtomicU64>,
}

impl LatestGenerationSlot {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn next(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn current(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn is_current(&self, generation: u64) -> bool {
        self.current() == generation
    }
}

#[derive(Clone, Debug, Default)]
pub struct CancellationToken {
    cancelled: Arc<AtomicBool>,
}

impl CancellationToken {
    pub fn new() -> Self {
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn from_atomic(cancelled: Arc<AtomicBool>) -> Self {
        Self { cancelled }
    }

    pub fn as_atomic(&self) -> &Arc<AtomicBool> {
        &self.cancelled
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

/// RAII guard that cancels its [`CancellationToken`] when dropped.
#[derive(Debug)]
pub struct CancelOnDrop {
    token: CancellationToken,
}

impl CancelOnDrop {
    pub fn new(token: CancellationToken) -> Self {
        Self { token }
    }

    pub fn token(&self) -> &CancellationToken {
        &self.token
    }
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.token.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_propagates_across_clones() {
        let token = CancellationToken::new();
        let clone = token.clone();
        assert!(!token.is_cancelled());
        assert!(!clone.is_cancelled());

        token.cancel();
        assert!(token.is_cancelled());
        assert!(clone.is_cancelled());
    }

    #[test]
    fn cancel_on_drop_cancels_token() {
        let token = CancellationToken::new();
        {
            let _guard = CancelOnDrop::new(token.clone());
            assert!(!token.is_cancelled());
        }
        assert!(token.is_cancelled());
    }
}

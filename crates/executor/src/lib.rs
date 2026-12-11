//! Isolated background executor pools, latest-task coalescing, cooperative
//! cancellation, and per-repository read/write concurrency governance.
//!
//! Kept intentionally free of `gix` and GPUI dependencies so every workspace
//! crate (`git_core`, `activity`, `app`, etc.) can share the same concurrency
//! primitives with fast incremental compilation and centralized observability.

pub mod cancellation;
pub mod mutation_gate;
pub mod pool;

pub use cancellation::{CancelOnDrop, CancellationToken};
pub use mutation_gate::{MutationGate, MutationGateMetrics};
pub use pool::{
    GitExecutor, GitExecutorMetrics, GitExecutorPool, LatestTaskSlot, diff_worker_threads,
    init_git_executor, interactive_worker_threads, repo_load_worker_threads,
};

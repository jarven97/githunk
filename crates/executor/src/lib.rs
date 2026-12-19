//! Isolated background executor pools, latest-task coalescing, cooperative
//! cancellation, and per-repository read/write concurrency governance.
//!
//! Kept intentionally free of `gix` and GPUI dependencies so every workspace
//! crate (`git_core`, `activity`, `app`, etc.) can share the same concurrency
//! primitives with fast incremental compilation and centralized observability.

pub mod cancellation;
#[cfg(not(target_family = "wasm"))]
pub mod mutation_gate;
#[cfg(not(target_family = "wasm"))]
pub mod pool;

pub use cancellation::{CancelOnDrop, CancellationToken, GitExecutorPool, LatestGenerationSlot};
#[cfg(not(target_family = "wasm"))]
pub use mutation_gate::{MutationGate, MutationGateMetrics};
#[cfg(not(target_family = "wasm"))]
pub use pool::{
    GitExecutor, GitExecutorMetrics, LatestTaskSlot, background_fetch_worker_threads,
    background_history_worker_threads, diff_worker_threads, init_git_executor,
    interactive_worker_threads, repo_load_worker_threads,
};

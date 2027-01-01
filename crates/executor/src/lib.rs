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

pub use cancellation::{
    CancelOnDrop, CancellationToken, GithunkExecutorPool, LatestGenerationSlot,
};
#[cfg(not(target_family = "wasm"))]
pub use mutation_gate::{MutationGate, MutationGateMetrics};
#[cfg(not(target_family = "wasm"))]
pub use pool::{
    GithunkExecutor, GithunkExecutorMetrics, LatestTaskSlot,
    background_fetch_worker_threads, background_history_worker_threads, compute_worker_threads,
    diff_worker_threads, init_githunk_executor, interactive_worker_threads,
    repo_load_worker_threads,
};

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

/// Optional callback invoked when a background blocking operation finishes and
/// wants to wake its [`BoxFuture`] waiter on a specific executor/dispatcher
/// thread (for example, GPUI's `TestDispatcher` under `#[gpui_kit::test]`).
pub type AsyncDeliveryRunner =
    Arc<dyn Fn(Box<dyn FnOnce() + Send + 'static>) + Send + Sync + 'static>;

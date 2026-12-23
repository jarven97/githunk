pub mod async_service;
pub mod backend_impl;
pub mod local_stores;

pub use async_service::{LocalAsyncActivityBackend, LocalAsyncGitService};
pub use backend_impl::{LocalActivityBackend, LocalRepoBackend};
pub use githunk_git_core::discover_workspace_repositories;
pub use local_stores::LocalFileAsyncPersistenceStore;

mod restore_and_layout_helpers;
use restore_and_layout_helpers::*;
mod parking_and_submodule_helpers;
use parking_and_submodule_helpers::*;
mod session_and_tabs;

mod progress_refresh_and_activity;

mod parking_cache_and_worktree;

mod worktree_hub_and_remote;

mod async_remote_and_folders;

mod close_guard;

#[derive(Clone, Copy, Debug, Default)]
struct TestWebHost;

impl githunk_platform::AppHost for TestWebHost {
    fn capabilities(&self) -> githunk_platform::HostCapabilities {
        githunk_platform::HostCapabilities::web()
    }
}

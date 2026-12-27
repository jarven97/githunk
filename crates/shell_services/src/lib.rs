//! Internal service contracts shared between built-in workbench plugins
//! (`activity`, `terminal`, `log_panel`, `review`).
//!
//! Kept separate from `githunk-plugin-api` so general-purpose plugins and
//! shared UI crates (`githunk-ui`, `pet`, `forge/*`, `remote/*`) stay isolated
//! from built-in panel contracts.

pub mod activity_report;
pub mod host_backends;
pub mod panel_navigator;

pub use activity_report::*;
pub use host_backends::{
    HostActivityBackend, HostActivityBackendKey, HostTerminalExecutor, HostTerminalExecutorKey,
    MailmapPreferenceKey, MailmapPreferenceProvider,
};
pub use panel_navigator::{
    BuiltinPanelNavigator, BuiltinPanelNavigatorKey, SharedBuiltinPanelNavigator,
};

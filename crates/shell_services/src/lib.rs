//! Internal host runtime service contracts shared between `githunk-workbench`
//! and built-in shell modules (`activity`, `terminal`, `log_panel`, `review`).
//!
//! Kept separate from `githunk-plugin-api` so general-purpose plugins and
//! shared UI crates (`githunk-ui`, `pet`, `forge/*`, `remote/*`) stay isolated
//! from built-in panel host contracts.

pub mod activity_host;
pub mod activity_report;
pub mod inspector;
pub mod log_panel;
pub mod panel_navigator;
pub mod terminal;

pub use activity_host::*;
pub use activity_report::*;
pub use inspector::{InspectorRuntimeService, InspectorRuntimeServiceKey};
pub use log_panel::{
    LOG_PANEL_PLUGIN_ID, LogPanelAppLogFilter, LogPanelClearAppLogCallback,
    LogPanelClearRepoLogCallback, LogPanelDragSide, LogPanelHostCallbacks, LogPanelOpenDirCallback,
    LogPanelReflogAction, LogPanelReflogActionCallback, LogPanelReflogRefreshCallback,
    LogPanelRenderInput, LogPanelRuntimeService, LogPanelRuntimeServiceKey,
    LogPanelSelectAppLogFilterCallback, LogPanelSelectTabCallback, LogPanelTabKind,
    LogPanelTerminalDragAutoScrollCallback, LogPanelTerminalDragIndicatorCallback,
    LogPanelTerminalDropCallback, LogPanelTerminalDropIndicatorCallback,
    LogPanelTerminalIndexCallback, LogPanelTerminalTab, LogPanelToggleEntryCallback,
    LogPanelToggleFilterCallback, LogPanelWindowCallback,
};
pub use panel_navigator::{
    BuiltinPanelNavigator, BuiltinPanelNavigatorKey, SharedBuiltinPanelNavigator,
};
pub use terminal::{
    TERMINAL_PLUGIN_ID, TerminalAlertCallback, TerminalPidInspector, TerminalRuntimeService,
    TerminalRuntimeServiceKey, TerminalScope,
};

//! Host-provided navigation contract for built-in workbench panels
//! (Activity hub, Integrated Terminal, Bottom Log Panel).
//!
//! Kept in `githunk-shell-services` rather than `githunk-plugin-api::ShellNavigator`
//! so third-party and generic plugins only see stable, panel-agnostic navigation APIs.

use std::rc::Rc;

use githunk_plugin_api::ServiceKey;
use gpui_kit::App;

/// Internal navigation surface provided by `githunk-workbench` for built-in
/// shell panels (`activity`, `terminal`, `log_panel`).
pub trait BuiltinPanelNavigator {
    /// Opens the Activity dashboard tab.
    fn open_activity(&self, _cx: &mut App) {}

    /// Opens the bottom panel focused on the Terminal tab.
    fn open_terminal(&self, _cx: &mut App) {}

    /// Opens the bottom panel focused on a named tab (`"app_log"`, `"repo_log"`,
    /// `"reflog"`, or `"terminal"`).
    fn open_bottom_panel_tab(&self, _tab_id: &str, _cx: &mut App) {}

    /// Toggles the bottom panel Terminal tab open or closed.
    fn toggle_terminal(&self, _cx: &mut App) {}

    /// Opens the bottom panel Terminal tab and spawns a new terminal session.
    fn new_terminal_session(&self, _cx: &mut App) {}

    /// Closes the active terminal session, or hides the bottom terminal panel
    /// when only one session remains.
    fn close_terminal(&self, _cx: &mut App) {}

    /// Toggles the bottom log/console panel open or closed.
    fn toggle_log_panel(&self, _cx: &mut App) {}
}

/// Service wrapper exposing [`BuiltinPanelNavigator`] through `ServiceRegistry`.
pub struct SharedBuiltinPanelNavigator(pub Rc<dyn BuiltinPanelNavigator>);

/// [`ServiceKey`] for retrieving [`SharedBuiltinPanelNavigator`] from `ServiceRegistry`.
pub struct BuiltinPanelNavigatorKey;

impl ServiceKey for BuiltinPanelNavigatorKey {
    type Service = SharedBuiltinPanelNavigator;
}

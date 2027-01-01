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
    /// Opens a plugin-backed section in the Hub (or its dedicated tool tab).
    fn open_hub_plugin_section(&self, _plugin_id: &'static str, _cx: &mut App) {}

    /// Opens the bottom panel focused on a named tab (`"app_log"`, `"repo_log"`,
    /// `"reflog"`, or a plugin tab ID such as `"terminal"`).
    fn open_bottom_panel_tab(&self, _tab_id: &str, _cx: &mut App) {}

    /// Toggles the bottom panel open/closed for a named tab: closes the bottom
    /// panel when it is already open on `tab_id`, otherwise opens it on `tab_id`.
    fn toggle_bottom_panel_tab(&self, _tab_id: &str, _cx: &mut App) {}

    /// Toggles the bottom panel open or closed without changing its active tab.
    fn toggle_bottom_panel(&self, _cx: &mut App) {}

    /// Closes the bottom panel if it is currently open on `tab_id` (routing
    /// through the standard close-guard pipeline).
    fn close_bottom_panel_if_tab(&self, _tab_id: &str, _cx: &mut App) {}

    /// Toggles the bottom panel between normal height and maximized height.
    fn toggle_bottom_panel_maximized(&self, _cx: &mut App) {}

    /// Returns whether the bottom panel is currently maximized.
    fn is_bottom_panel_maximized(&self, _cx: &App) -> bool {
        false
    }
}

/// Service wrapper exposing [`BuiltinPanelNavigator`] through `ServiceRegistry`.
pub struct SharedBuiltinPanelNavigator(pub Rc<dyn BuiltinPanelNavigator>);

/// [`ServiceKey`] for retrieving [`SharedBuiltinPanelNavigator`] from `ServiceRegistry`.
pub struct BuiltinPanelNavigatorKey;

impl ServiceKey for BuiltinPanelNavigatorKey {
    type Service = SharedBuiltinPanelNavigator;
}

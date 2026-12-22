use std::cell::Cell;
use std::rc::{Rc, Weak};

use gpui_kit::App;

use crate::{PluginSettingsScope, ServiceKey, ServiceRegistry, ShellNavigator, ShellNavigatorKey};

/// Long-lived, cycle-safe handle handed to a plugin during [`crate::WorkbenchPlugin::on_mount`]
/// or [`crate::WorkbenchPlugin::on_activate`].
///
/// - **Cycle-safe (`Weak`)**: holds a [`Weak`] reference to [`ServiceRegistry`]
///   rather than a strong `Rc`, preventing reference cycles between
///   `PluginHost -> CommandRegistry -> CommandProvider -> PluginHandle -> ServiceRegistry`.
/// - **Re-entrancy-safe (`cx.defer`)**: host mutations such as
///   [`Self::execute_command`] and [`Self::persist_settings`] delegate to
///   [`ShellNavigator`], which defers shell updates outside active GPUI borrows.
/// - **Generation-guarded**: handles obtained from [`crate::ActivePluginRegistrar::handle`]
///   carry an activation token flipped to `false` on `on_deactivate` (or failed
///   `on_activate`), silently dropping late async callbacks from deactivated plugins.
#[derive(Clone)]
pub struct PluginHandle {
    plugin_id: &'static str,
    services: Weak<ServiceRegistry>,
    settings: PluginSettingsScope,
    active_token: Option<Rc<Cell<bool>>>,
}

impl PluginHandle {
    pub(crate) fn new_mount(
        plugin_id: &'static str,
        services: &Rc<ServiceRegistry>,
        settings: PluginSettingsScope,
    ) -> Self {
        Self {
            plugin_id,
            services: Rc::downgrade(services),
            settings,
            active_token: None,
        }
    }

    pub(crate) fn new_active(
        plugin_id: &'static str,
        services: &Rc<ServiceRegistry>,
        settings: PluginSettingsScope,
        active_token: Rc<Cell<bool>>,
    ) -> Self {
        let guarded_settings = settings.with_active_token(Rc::clone(&active_token));
        Self {
            plugin_id,
            services: Rc::downgrade(services),
            settings: guarded_settings,
            active_token: Some(active_token),
        }
    }

    /// Returns the plugin ID locked into this handle by the host.
    pub fn plugin_id(&self) -> &'static str {
        self.plugin_id
    }

    /// Returns `true` while this handle's activation generation is still active
    /// (always `true` for mount-scoped handles).
    pub fn is_active(&self) -> bool {
        self.active_token.as_ref().is_none_or(|token| token.get())
    }

    /// Returns the plugin-isolated settings scope bound to this handle.
    pub fn settings(&self) -> &PluginSettingsScope {
        &self.settings
    }

    /// Looks up a host or cross-plugin service without retaining a strong cycle.
    /// Returns `None` once this handle's activation generation has ended.
    pub fn service<K: ServiceKey>(&self) -> Option<Rc<K::Service>> {
        if !self.is_active() {
            return None;
        }
        self.services.upgrade()?.get::<K>()
    }

    /// Returns the host [`ShellNavigator`] bridge if available and this handle
    /// is still active.
    pub fn nav(&self) -> Option<Rc<dyn ShellNavigator>> {
        if !self.is_active() {
            return None;
        }
        self.service::<ShellNavigatorKey>()
            .map(|shared| Rc::clone(&shared.0))
    }

    /// Executes a registered command ID asynchronously via the host's deferred
    /// navigation bridge (no-op if this handle's activation generation ended).
    pub fn execute_command(&self, command_id: &str, cx: &mut App) {
        if !self.is_active() {
            return;
        }
        if let Some(nav) = self.nav() {
            nav.execute_command(command_id, cx);
        }
    }

    /// Persists the current plugin settings snapshot to disk via the host's
    /// deferred navigation bridge (no-op if this handle's activation generation ended).
    pub fn persist_settings(&self, cx: &mut App) {
        if !self.is_active() {
            return;
        }
        if let Some(nav) = self.nav() {
            nav.persist_plugin_settings(cx);
        }
    }
}

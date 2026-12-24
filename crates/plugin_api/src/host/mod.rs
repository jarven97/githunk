use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::*;

mod dispatch;
mod lifecycle;

pub(super) struct RegisteredPlugin {
    pub(super) plugin: Rc<dyn WorkbenchPlugin>,
    pub(super) manifest: PluginManifest,
    pub(super) status: PluginStatus,
    pub(super) active_token: Option<Rc<Cell<bool>>>,
}

/// Microkernel plugin host owning lifecycle ordering, fault isolation,
/// hot activate/deactivate, command/view/icon/settings registries, event bus,
/// and cross-plugin services.
pub struct PluginHost {
    pub(super) entries: Vec<RegisteredPlugin>,
    disabled_plugins: HashSet<String>,
    command_registry: Rc<CommandRegistry>,
    cli_registry: Rc<CliCommandRegistry>,
    shortcuts: Vec<PluginShortcutSpec>,
    runtime_shortcut_ids: HashSet<String>,
    overwritten_static_shortcuts: HashMap<(&'static str, String), PluginShortcutSpec>,
    pub(super) views: Vec<ViewContribution>,
    pub(super) runtime_view_ids: HashSet<&'static str>,
    overwritten_static_views: HashMap<(&'static str, &'static str), ViewContribution>,
    file_icons: FileIconRegistry,
    settings_sections: Vec<SettingsSectionSpec>,
    pub(super) settings_store: Rc<PluginSettingsStore>,
    services: Rc<ServiceRegistry>,
    event_bus: EventBus,
    current_locale: String,
    lifecycle_revision: u64,
}

impl Default for PluginHost {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginHost {
    pub fn new() -> Self {
        let services = Rc::new(ServiceRegistry::new());
        let command_registry = Rc::new(CommandRegistry::new());
        let cli_registry = Rc::new(CliCommandRegistry::new());
        services.provide_protected::<CommandServiceKey>(Rc::clone(&command_registry));
        services.provide_protected::<CliCommandServiceKey>(Rc::clone(&cli_registry));
        services.provide_protected::<CloseGuardServiceKey>(Rc::new(CloseGuardRegistry::new()));
        services.provide_protected::<CodeViewExtensionServiceKey>(Rc::new(
            CodeViewExtensionRegistry::new(),
        ));
        services.provide_protected::<DiffRendererRegistryServiceKey>(Rc::new(
            DiffRendererRegistryService::new(),
        ));
        services.provide_protected::<OriginExtensionServiceKey>(Rc::new(
            OriginExtensionRegistry::new(),
        ));
        services
            .provide_protected::<TextDecorationServiceKey>(Rc::new(TextDecorationRegistry::new()));
        Self {
            entries: Vec::new(),
            disabled_plugins: HashSet::new(),
            command_registry,
            cli_registry,
            shortcuts: Vec::new(),
            runtime_shortcut_ids: HashSet::new(),
            overwritten_static_shortcuts: HashMap::new(),
            views: Vec::new(),
            runtime_view_ids: HashSet::new(),
            overwritten_static_views: HashMap::new(),
            file_icons: FileIconRegistry::new(),
            settings_sections: Vec::new(),
            settings_store: Rc::new(PluginSettingsStore::default()),
            services,
            event_bus: EventBus::new(128),
            current_locale: "en".to_owned(),
            lifecycle_revision: 0,
        }
    }

    /// Monotonic counter bumped whenever plugins activate, deactivate, unmount,
    /// or switch locale — used by UI caches keyed on plugin output.
    pub fn lifecycle_revision(&self) -> u64 {
        self.lifecycle_revision
    }

    /// Configures the initial set of user-disabled plugin IDs before mounting.
    pub fn set_disabled_plugins(&mut self, disabled: impl IntoIterator<Item = String>) {
        self.disabled_plugins = disabled.into_iter().collect();
    }

    /// Returns `true` if `id` is currently marked disabled by the user.
    pub fn is_plugin_disabled(&self, id: &str) -> bool {
        self.disabled_plugins.contains(id)
    }

    /// Returns a snapshot of all currently disabled plugin IDs (including
    /// cascaded dependents deactivated via [`Self::deactivate_plugin`]).
    pub fn disabled_plugin_ids(&self) -> std::collections::BTreeSet<String> {
        self.disabled_plugins.iter().cloned().collect()
    }

    /// Returns a snapshot of all registered plugin manifests and statuses.
    pub fn plugin_entries(&self) -> Vec<(Rc<dyn WorkbenchPlugin>, PluginManifest, PluginStatus)> {
        self.entries
            .iter()
            .map(|e| (Rc::clone(&e.plugin), e.manifest.clone(), e.status.clone()))
            .collect()
    }

    /// Updates the host locale and broadcasts it to every registered plugin.
    pub fn set_locale(&mut self, locale: &str) {
        self.current_locale = locale.to_owned();
        self.lifecycle_revision = self.lifecycle_revision.wrapping_add(1);
        for entry in &self.entries {
            let id = entry.plugin.id();
            let _ = Self::run_isolated(id, "set_locale", || entry.plugin.set_locale(locale));
        }
    }

    pub fn current_locale(&self) -> &str {
        &self.current_locale
    }

    /// Registers a plugin (replacing any existing plugin with the same ID).
    pub fn register(&mut self, plugin: Rc<dyn WorkbenchPlugin>) {
        let id = plugin.id();
        let mut manifest = plugin.manifest();
        if manifest.id != id {
            log::warn!(
                "plugin '{}' returned mismatched manifest.id '{}'; normalizing to '{}'",
                id,
                manifest.id,
                id
            );
            manifest.id = id;
        }
        let entry = RegisteredPlugin {
            plugin,
            manifest,
            status: PluginStatus::Registered,
            active_token: None,
        };
        if let Some(existing) = self.entries.iter_mut().find(|e| e.plugin.id() == id) {
            if let Some(token) = existing.active_token.take() {
                token.set(false);
            }
            let was_live = !matches!(
                existing.status,
                PluginStatus::Registered | PluginStatus::Unmounted
            );
            *existing = entry;
            if was_live {
                self.reclaim_all_resources(id);
            }
        } else {
            self.entries.push(entry);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn get(&self, id: &str) -> Option<Rc<dyn WorkbenchPlugin>> {
        self.entries
            .iter()
            .find(|e| e.plugin.id() == id)
            .map(|e| Rc::clone(&e.plugin))
    }

    pub fn status(&self, id: &str) -> Option<&PluginStatus> {
        self.entries
            .iter()
            .find(|e| e.plugin.id() == id)
            .map(|e| &e.status)
    }

    pub fn command_bus(&self) -> &CommandRegistry {
        &self.command_registry
    }

    pub fn shortcuts(&self) -> &[PluginShortcutSpec] {
        &self.shortcuts
    }

    pub fn cli_commands(&self) -> Vec<CliCommandSpec> {
        self.cli_registry.all()
    }

    pub fn cli_registry(&self) -> &CliCommandRegistry {
        &self.cli_registry
    }

    pub fn file_icons(&self) -> &FileIconRegistry {
        &self.file_icons
    }

    pub fn file_icons_mut(&mut self) -> &mut FileIconRegistry {
        &mut self.file_icons
    }

    pub fn settings_sections(&self) -> &[SettingsSectionSpec] {
        &self.settings_sections
    }

    pub fn settings_store(&self) -> &Rc<PluginSettingsStore> {
        &self.settings_store
    }

    pub fn services(&self) -> &Rc<ServiceRegistry> {
        &self.services
    }

    pub fn event_bus(&self) -> &EventBus {
        &self.event_bus
    }

    pub(super) fn is_runtime_view(&self, id: &str) -> bool {
        self.runtime_view_ids.contains(id)
    }

    pub(super) fn is_entry_callable(status: &PluginStatus) -> bool {
        matches!(status, PluginStatus::Active)
    }

    pub(super) fn is_entry_static_callable(status: &PluginStatus) -> bool {
        matches!(status, PluginStatus::Mounted | PluginStatus::Active)
    }

    pub(super) fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
        if let Some(msg) = payload.downcast_ref::<&str>() {
            (*msg).to_owned()
        } else if let Some(msg) = payload.downcast_ref::<String>() {
            msg.clone()
        } else {
            "unknown plugin panic".to_owned()
        }
    }

    pub(crate) fn run_isolated<R>(
        plugin_id: &str,
        phase: &str,
        f: impl FnOnce() -> R,
    ) -> Result<R, String> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|payload| {
            let msg = Self::panic_message(payload);
            log::error!("plugin '{plugin_id}' panicked during {phase}: {msg}");
            msg
        })
    }
}

pub(crate) fn run_isolated<R>(
    plugin_id: &str,
    phase: &str,
    f: impl FnOnce() -> R,
) -> Result<R, String> {
    PluginHost::run_isolated(plugin_id, phase, f)
}

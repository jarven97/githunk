use std::collections::HashSet;
use std::rc::Rc;

use super::*;

mod dispatch;
mod lifecycle;

pub(super) struct RegisteredPlugin {
    pub(super) plugin: Rc<dyn WorkbenchPlugin>,
    pub(super) manifest: PluginManifest,
    pub(super) status: PluginStatus,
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
    pub(super) views: Vec<ViewContribution>,
    runtime_view_ids: HashSet<&'static str>,
    file_icons: FileIconRegistry,
    settings_sections: Vec<SettingsSectionSpec>,
    pub(super) settings_store: Rc<PluginSettingsStore>,
    services: Rc<ServiceRegistry>,
    event_bus: EventBus,
    current_locale: String,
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
        services.provide::<CommandServiceKey>(Rc::clone(&command_registry));
        services.provide::<CliCommandServiceKey>(Rc::clone(&cli_registry));
        services.provide::<CloseGuardServiceKey>(Rc::new(CloseGuardRegistry::new()));
        services.provide::<CodeViewExtensionServiceKey>(Rc::new(CodeViewExtensionRegistry::new()));
        services.provide::<OriginExtensionServiceKey>(Rc::new(OriginExtensionRegistry::new()));
        services.provide::<TextDecorationServiceKey>(Rc::new(TextDecorationRegistry::new()));
        Self {
            entries: Vec::new(),
            disabled_plugins: HashSet::new(),
            command_registry,
            cli_registry,
            shortcuts: Vec::new(),
            runtime_shortcut_ids: HashSet::new(),
            views: Vec::new(),
            runtime_view_ids: HashSet::new(),
            file_icons: FileIconRegistry::new(),
            settings_sections: Vec::new(),
            settings_store: Rc::new(PluginSettingsStore::default()),
            services,
            event_bus: EventBus::new(128),
            current_locale: "en".to_owned(),
        }
    }

    /// Configures the initial set of user-disabled plugin IDs before mounting.
    pub fn set_disabled_plugins(&mut self, disabled: impl IntoIterator<Item = String>) {
        self.disabled_plugins = disabled.into_iter().collect();
    }

    /// Returns `true` if `id` is currently marked disabled by the user.
    pub fn is_plugin_disabled(&self, id: &str) -> bool {
        self.disabled_plugins.contains(id)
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
        for entry in &self.entries {
            entry.plugin.set_locale(locale);
        }
    }

    pub fn current_locale(&self) -> &str {
        &self.current_locale
    }

    /// Registers a plugin (replacing any existing plugin with the same ID).
    pub fn register(&mut self, plugin: Rc<dyn WorkbenchPlugin>) {
        let id = plugin.id();
        let manifest = plugin.manifest();
        let entry = RegisteredPlugin {
            plugin,
            manifest,
            status: PluginStatus::Registered,
        };
        if let Some(existing) = self.entries.iter_mut().find(|e| e.plugin.id() == id) {
            *existing = entry;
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

    pub(super) fn is_entry_callable(status: &PluginStatus) -> bool {
        !matches!(
            status,
            PluginStatus::Failed(_) | PluginStatus::Unmounted | PluginStatus::Disabled
        )
    }

}

use githunk_backend::OriginBackendProvider;
use gpui_kit::{App, Window};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::*;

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
    command_bus: CommandBus,
    shortcuts: Vec<PluginShortcutSpec>,
    runtime_shortcut_ids: HashSet<String>,
    cli_registry: CliCommandRegistry,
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
        Self {
            entries: Vec::new(),
            disabled_plugins: HashSet::new(),
            command_bus: CommandBus::new(),
            shortcuts: Vec::new(),
            runtime_shortcut_ids: HashSet::new(),
            cli_registry: CliCommandRegistry::new(),
            views: Vec::new(),
            runtime_view_ids: HashSet::new(),
            file_icons: FileIconRegistry::new(),
            settings_sections: Vec::new(),
            settings_store: Rc::new(PluginSettingsStore::default()),
            services: Rc::new(ServiceRegistry::new()),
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

    pub fn command_bus(&self) -> &CommandBus {
        &self.command_bus
    }

    pub fn shortcuts(&self) -> &[PluginShortcutSpec] {
        &self.shortcuts
    }

    pub fn cli_commands(&self) -> &[CliCommandSpec] {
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

    /// Returns registered plugin IDs ordered by dependency topology. Returns an
    /// error if a declared dependency is missing or cyclic.
    pub fn resolve_load_order(&self) -> Result<Vec<&'static str>, PluginError> {
        let map: HashMap<&'static str, &PluginManifest> = self
            .entries
            .iter()
            .map(|e| (e.plugin.id(), &e.manifest))
            .collect();
        let mut visiting: HashSet<&'static str> = HashSet::new();
        let mut visited: HashSet<&'static str> = HashSet::new();
        let mut order: Vec<&'static str> = Vec::with_capacity(self.entries.len());

        fn dfs(
            id: &'static str,
            map: &HashMap<&'static str, &PluginManifest>,
            visiting: &mut HashSet<&'static str>,
            visited: &mut HashSet<&'static str>,
            order: &mut Vec<&'static str>,
        ) -> Result<(), PluginError> {
            if visited.contains(id) {
                return Ok(());
            }
            if !visiting.insert(id) {
                return Err(PluginError::CyclicDependency(id));
            }
            let manifest = map.get(id).ok_or(PluginError::MissingDependency(id))?;
            for &dep in manifest.dependencies {
                if !map.contains_key(dep) {
                    return Err(PluginError::MissingDependency(dep));
                }
                dfs(dep, map, visiting, visited, order)?;
            }
            visiting.remove(id);
            visited.insert(id);
            order.push(id);
            Ok(())
        }

        for entry in &self.entries {
            dfs(
                entry.plugin.id(),
                &map,
                &mut visiting,
                &mut visited,
                &mut order,
            )?;
        }
        Ok(order)
    }

    /// Mounts all unmounted plugins in two phases:
    /// 1. Static `on_mount` in topological order (settings pages, wake commands).
    /// 2. Runtime `on_activate` for `Startup` plugins that are not disabled and
    ///    pass [`WorkbenchPlugin::should_activate`].
    pub fn mount_all(
        &mut self,
        cx: &mut App,
    ) -> Result<Vec<Rc<dyn OriginBackendProvider>>, PluginError> {
        let order = self.resolve_load_order()?;
        let mut new_backends = Vec::new();

        for id in &order {
            let Some(idx) = self.entries.iter().position(|e| e.plugin.id() == *id) else {
                continue;
            };
            if self.entries[idx].status != PluginStatus::Registered {
                continue;
            }
            // If any dependency failed to mount, mark this plugin as failed too.
            let failed_dep = self.entries[idx]
                .manifest
                .dependencies
                .iter()
                .find(|&&dep| {
                    self.entries
                        .iter()
                        .find(|e| e.plugin.id() == dep)
                        .is_some_and(|e| matches!(e.status, PluginStatus::Failed(_)))
                })
                .copied();
            if let Some(dep) = failed_dep {
                self.entries[idx].status =
                    PluginStatus::Failed(format!("dependency '{dep}' failed to mount"));
                continue;
            }

            let plugin = Rc::clone(&self.entries[idx].plugin);
            plugin.set_locale(&self.current_locale);
            if let Some(provider) = plugin.origin_backend() {
                new_backends.push(provider);
            }

            for &spec in plugin.cli_commands() {
                self.cli_registry.register(spec);
            }
            let mut registrar = PluginRegistrar {
                plugin_id: id,
                commands: &mut self.command_bus,
                shortcuts: &mut self.shortcuts,
                cli_commands: &mut self.cli_registry,
                views: &mut self.views,
                origin_backends: &mut new_backends,
                file_icons: &mut self.file_icons,
                settings_sections: &mut self.settings_sections,
                settings_store: &self.settings_store,
                services: &self.services,
            };
            match plugin.on_mount(&mut registrar, cx) {
                Ok(()) => {
                    self.entries[idx].status = PluginStatus::Mounted;
                }
                Err(err) => {
                    log::warn!("plugin '{id}' failed to mount: {err}");
                    self.entries[idx].status = PluginStatus::Failed(err.to_string());
                }
            }
        }

        // Phase 2: activate eligible Startup plugins (and mark disabled ones).
        for id in order {
            let Some(idx) = self.entries.iter().position(|e| e.plugin.id() == id) else {
                continue;
            };
            if self.entries[idx].status != PluginStatus::Mounted {
                continue;
            }
            let user_disabled =
                self.entries[idx].manifest.toggleable && self.disabled_plugins.contains(id);
            let settings_view = self.settings_store.read_view(id);
            let should_apply = self.entries[idx].plugin.should_activate(&settings_view);
            if user_disabled || !should_apply {
                self.entries[idx].status = PluginStatus::Disabled;
                continue;
            }
            if self.entries[idx].manifest.activation == ActivationPolicy::Startup
                && let Err(err) = self.activate_plugin_internal(id, cx)
            {
                log::warn!("plugin '{id}' failed to activate: {err}");
            }
        }

        self.views.sort_by_key(|v| v.order);
        Ok(new_backends)
    }

    /// Mounts a single newly registered plugin immediately (convenient for
    /// incremental `.with_plugin(...)` calls during shell construction).
    pub fn mount_plugin(
        &mut self,
        id: &'static str,
        cx: &mut App,
    ) -> Vec<Rc<dyn OriginBackendProvider>> {
        let mut new_backends = Vec::new();
        let Some(idx) = self.entries.iter().position(|e| e.plugin.id() == id) else {
            return new_backends;
        };
        if self.entries[idx].status != PluginStatus::Registered {
            return new_backends;
        }
        let plugin = Rc::clone(&self.entries[idx].plugin);
        plugin.set_locale(&self.current_locale);
        let activation = self.entries[idx].manifest.activation;
        let toggleable = self.entries[idx].manifest.toggleable;
        if let Some(provider) = plugin.origin_backend() {
            new_backends.push(provider);
        }
        for &spec in plugin.cli_commands() {
            self.cli_registry.register(spec);
        }
        let mut registrar = PluginRegistrar {
            plugin_id: id,
            commands: &mut self.command_bus,
            shortcuts: &mut self.shortcuts,
            cli_commands: &mut self.cli_registry,
            views: &mut self.views,
            origin_backends: &mut new_backends,
            file_icons: &mut self.file_icons,
            settings_sections: &mut self.settings_sections,
            settings_store: &self.settings_store,
            services: &self.services,
        };
        match plugin.on_mount(&mut registrar, cx) {
            Ok(()) => {
                self.entries[idx].status = PluginStatus::Mounted;
                let user_disabled = toggleable && self.disabled_plugins.contains(id);
                let settings_view = self.settings_store.read_view(id);
                let should_apply = plugin.should_activate(&settings_view);
                if user_disabled || !should_apply {
                    self.entries[idx].status = PluginStatus::Disabled;
                } else if activation == ActivationPolicy::Startup
                    && let Err(err) = self.activate_plugin_internal(id, cx)
                {
                    log::warn!("plugin '{id}' failed to activate: {err}");
                }
            }
            Err(err) => {
                log::warn!("plugin '{id}' failed to mount: {err}");
                self.entries[idx].status = PluginStatus::Failed(err.to_string());
            }
        }
        self.views.sort_by_key(|v| v.order);
        new_backends
    }

    fn activate_plugin_internal(
        &mut self,
        id: &'static str,
        cx: &mut App,
    ) -> Result<(), PluginError> {
        let Some(idx) = self.entries.iter().position(|e| e.plugin.id() == id) else {
            return Err(PluginError::MissingDependency(id));
        };
        if self.entries[idx].status == PluginStatus::Active {
            return Ok(());
        }
        if matches!(
            self.entries[idx].status,
            PluginStatus::Failed(_) | PluginStatus::Unmounted | PluginStatus::Registered
        ) {
            return Ok(());
        }

        // Check that all declared dependencies are active.
        let deps: Vec<&'static str> = self.entries[idx].manifest.dependencies.to_vec();
        for dep in deps {
            let dep_active = self
                .entries
                .iter()
                .find(|e| e.plugin.id() == dep)
                .is_some_and(|e| e.status == PluginStatus::Active);
            if !dep_active {
                return Err(PluginError::MissingDependency(dep));
            }
        }

        let plugin = Rc::clone(&self.entries[idx].plugin);
        let prev_view_ids: HashSet<&'static str> = self.views.iter().map(|v| v.id).collect();
        let prev_shortcut_ids: HashSet<String> =
            self.shortcuts.iter().map(|s| s.command_id.clone()).collect();

        let mut registrar = ActivePluginRegistrar {
            plugin_id: id,
            commands: &mut self.command_bus,
            shortcuts: &mut self.shortcuts,
            views: &mut self.views,
            file_icons: &mut self.file_icons,
            settings_store: &self.settings_store,
            services: &self.services,
        };
        match plugin.on_activate(&mut registrar, cx) {
            Ok(()) => {
                for view in &self.views {
                    if view.plugin_id == id && !prev_view_ids.contains(view.id) {
                        self.runtime_view_ids.insert(view.id);
                    }
                }
                for shortcut in &self.shortcuts {
                    if shortcut.plugin_id == id && !prev_shortcut_ids.contains(&shortcut.command_id)
                    {
                        self.runtime_shortcut_ids.insert(shortcut.command_id.clone());
                    }
                }
                self.views.sort_by_key(|v| v.order);
                self.entries[idx].status = PluginStatus::Active;
                self.event_bus.record(WorkbenchEvent::PluginActivated {
                    plugin_id: id.to_owned(),
                });
                Ok(())
            }
            Err(err) => {
                self.entries[idx].status = PluginStatus::Failed(err.to_string());
                Err(err)
            }
        }
    }

    /// Activates a mounted or disabled plugin at runtime (removing it from
    /// `disabled_plugins`). Returns `Ok(true)` if the plugin transitioned to
    /// `Active`, `Ok(false)` if it was already active or not found.
    pub fn activate_plugin(&mut self, id: &str, cx: &mut App) -> Result<bool, PluginError> {
        let Some(static_id) = self
            .entries
            .iter()
            .find(|e| e.plugin.id() == id)
            .map(|e| e.plugin.id())
        else {
            return Ok(false);
        };
        self.disabled_plugins.remove(id);
        let was_active = self
            .entries
            .iter()
            .find(|e| e.plugin.id() == static_id)
            .is_some_and(|e| e.status == PluginStatus::Active);
        if was_active {
            return Ok(false);
        }
        self.activate_plugin_internal(static_id, cx)?;
        Ok(true)
    }

    /// Deactivates a plugin at runtime (adding it to `disabled_plugins`),
    /// cascading to any active dependent plugins, invoking `on_deactivate`,
    /// and automatically reclaiming its runtime views, commands, shortcuts,
    /// file icon providers, and services.
    pub fn deactivate_plugin(&mut self, id: &str, cx: &mut App) -> bool {
        let Some(static_id) = self
            .entries
            .iter()
            .find(|e| e.plugin.id() == id)
            .map(|e| e.plugin.id())
        else {
            return false;
        };
        self.disabled_plugins.insert(static_id.to_owned());

        // Cascade deactivate active dependents first.
        let dependents: Vec<&'static str> = self
            .entries
            .iter()
            .filter(|e| {
                e.status == PluginStatus::Active && e.manifest.dependencies.contains(&static_id)
            })
            .map(|e| e.plugin.id())
            .collect();
        for dep in dependents {
            self.deactivate_plugin(dep, cx);
        }

        let Some(idx) = self.entries.iter().position(|e| e.plugin.id() == static_id) else {
            return false;
        };
        let was_active = self.entries[idx].status == PluginStatus::Active;
        if was_active {
            let plugin = Rc::clone(&self.entries[idx].plugin);
            plugin.on_deactivate(cx);
        }

        self.reclaim_runtime_resources(static_id);
        if !matches!(
            self.entries[idx].status,
            PluginStatus::Failed(_) | PluginStatus::Unmounted
        ) {
            self.entries[idx].status = PluginStatus::Disabled;
        }
        if was_active {
            self.event_bus.record(WorkbenchEvent::PluginDeactivated {
                plugin_id: static_id.to_owned(),
            });
        }
        was_active
    }

    fn reclaim_runtime_resources(&mut self, plugin_id: &'static str) {
        self.command_bus.remove_runtime_by_owner(plugin_id);
        self.services.remove_by_owner(plugin_id);
        self.file_icons.unregister_by_owner(plugin_id);

        let rt_views = &mut self.runtime_view_ids;
        self.views.retain(|v| {
            let drop_it = v.plugin_id == plugin_id
                && rt_views.contains(v.id)
                && !matches!(v.slot, ViewSlot::SettingsPageHeader { .. });
            if drop_it {
                rt_views.remove(v.id);
            }
            !drop_it
        });

        let rt_shortcuts = &mut self.runtime_shortcut_ids;
        self.shortcuts.retain(|s| {
            let drop_it = s.plugin_id == plugin_id && rt_shortcuts.contains(&s.command_id);
            if drop_it {
                rt_shortcuts.remove(&s.command_id);
            }
            !drop_it
        });
    }

    /// Unmounts all plugins in reverse registration order, calling
    /// `on_deactivate` on active plugins first.
    pub fn unmount_all(&mut self, cx: &mut App) {
        let ids: Vec<&'static str> = self.entries.iter().rev().map(|e| e.plugin.id()).collect();
        for id in ids {
            let Some(idx) = self.entries.iter().position(|e| e.plugin.id() == id) else {
                continue;
            };
            let status = self.entries[idx].status.clone();
            if status == PluginStatus::Active {
                let plugin = Rc::clone(&self.entries[idx].plugin);
                plugin.on_deactivate(cx);
                self.reclaim_runtime_resources(id);
            }
            if matches!(
                status,
                PluginStatus::Mounted | PluginStatus::Active | PluginStatus::Disabled
            ) {
                let plugin = Rc::clone(&self.entries[idx].plugin);
                plugin.on_unmount(cx);
                self.entries[idx].status = PluginStatus::Unmounted;
            }
        }
    }

    /// Broadcasts a [`WorkbenchEvent`] to all active plugins and records it in
    /// the [`EventBus`].
    pub fn emit_event(&mut self, event: WorkbenchEvent, ctx: &PluginContext, cx: &mut App) {
        // Lazily activate OnOriginKind plugins when a matching repo opens.
        if let WorkbenchEvent::RepoOpened { ref origin, .. } = event {
            let kind = origin.kind_id();
            let to_activate: Vec<&'static str> = self
                .entries
                .iter()
                .filter(|e| {
                    e.status == PluginStatus::Mounted
                        && e.manifest.activation == ActivationPolicy::OnOriginKind(kind)
                        && !self.disabled_plugins.contains(e.plugin.id())
                        && e.plugin
                            .should_activate(&self.settings_store.read_view(e.plugin.id()))
                })
                .map(|e| e.plugin.id())
                .collect();
            for id in to_activate {
                let _ = self.activate_plugin_internal(id, cx);
            }
        }

        self.event_bus.record(event.clone());
        let active_plugins: Vec<Rc<dyn WorkbenchPlugin>> = self
            .entries
            .iter()
            .filter(|e| e.status == PluginStatus::Active)
            .map(|e| Rc::clone(&e.plugin))
            .collect();
        for plugin in active_plugins {
            let scoped_ctx = ctx.with_settings(self.settings_store.scoped(plugin.id()));
            plugin.on_event(&event, &scoped_ctx, cx);
        }
    }

    /// Collects static + dynamic commands across all callable (non-failed,
    /// non-unmounted, non-disabled) plugins in O(N).
    pub fn collect_commands(&self, ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        let mut out: Vec<CommandSpec> = self.command_bus.all().to_vec();
        let mut index_by_id: HashMap<String, usize> = out
            .iter()
            .enumerate()
            .map(|(idx, c)| (c.id.clone(), idx))
            .collect();
        for entry in &self.entries {
            if !Self::is_entry_callable(&entry.status) {
                continue;
            }
            let scoped_ctx = ctx.with_settings(self.settings_store.read_view(entry.plugin.id()));
            for cmd in entry.plugin.commands(&scoped_ctx) {
                if let Some(&idx) = index_by_id.get(&cmd.id) {
                    out[idx] = cmd;
                } else {
                    let idx = out.len();
                    index_by_id.insert(cmd.id.clone(), idx);
                    out.push(cmd);
                }
            }
        }
        out
    }

    /// Collects UI action items for a [`UiSlot`].
    pub fn collect_ui_items(
        &self,
        slot: UiSlot,
        ctx: &PluginReadContext<'_>,
    ) -> Vec<UiItemContribution> {
        let mut out = Vec::new();
        for entry in &self.entries {
            if !Self::is_entry_callable(&entry.status) {
                continue;
            }
            let scoped_ctx = ctx.with_settings(self.settings_store.read_view(entry.plugin.id()));
            out.extend(entry.plugin.ui_items(slot, &scoped_ctx));
        }
        out
    }

    /// Returns all view contributions registered for a [`ViewSlot`], sorted by `order`.
    pub fn views_for_slot(&self, slot: ViewSlot) -> Vec<ViewContribution> {
        self.views
            .iter()
            .filter(|v| v.slot == slot)
            .cloned()
            .collect()
    }

    /// Returns all custom header view contributions registered for plugin settings pages.
    pub fn settings_page_header_views(&self) -> Vec<(&'static str, ViewContribution)> {
        self.views
            .iter()
            .filter_map(|v| match v.slot {
                ViewSlot::SettingsPageHeader { page_id } => Some((page_id, v.clone())),
                _ => None,
            })
            .collect()
    }

    /// Marks any `OnViewOpen(view_id)` plugin as active (and invokes `on_activate` if `cx` is used).
    pub fn notify_view_opened(&mut self, view_id: &str) {
        for entry in &mut self.entries {
            if entry.status == PluginStatus::Mounted
                && !self.disabled_plugins.contains(entry.plugin.id())
                && matches!(entry.manifest.activation, ActivationPolicy::OnViewOpen(id) if id == view_id)
            {
                entry.status = PluginStatus::Active;
            }
        }
    }

    /// Activates any lazy `OnViewOpen(view_id)` plugin including invoking `on_activate`.
    pub fn notify_view_opened_with_cx(&mut self, view_id: &str, cx: &mut App) {
        let to_activate: Vec<&'static str> = self
            .entries
            .iter()
            .filter(|e| {
                e.status == PluginStatus::Mounted
                    && !self.disabled_plugins.contains(e.plugin.id())
                    && matches!(e.manifest.activation, ActivationPolicy::OnViewOpen(id) if id == view_id)
            })
            .map(|e| e.plugin.id())
            .collect();
        for id in to_activate {
            let _ = self.activate_plugin_internal(id, cx);
        }
    }

    /// Dispatches a command ID to plugins, activating any lazy `OnCommand`
    /// plugin matching `command_id`.
    ///
    /// Note: Disabled plugins still receive command dispatch if the command is
    /// a static wake command registered during `on_mount` (e.g. `pet.wake`).
    pub fn dispatch_command(
        &mut self,
        command_id: &str,
        ctx: PluginContext,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let to_activate: Vec<&'static str> = self
            .entries
            .iter()
            .filter(|e| {
                e.status == PluginStatus::Mounted
                    && !self.disabled_plugins.contains(e.plugin.id())
                    && matches!(e.manifest.activation, ActivationPolicy::OnCommand(id) if id == command_id)
            })
            .map(|e| e.plugin.id())
            .collect();
        for id in to_activate {
            let _ = self.activate_plugin_internal(id, cx);
        }
        let candidates: Vec<Rc<dyn WorkbenchPlugin>> = self
            .entries
            .iter()
            .filter(|e| !matches!(e.status, PluginStatus::Failed(_) | PluginStatus::Unmounted))
            .map(|e| Rc::clone(&e.plugin))
            .collect();
        for plugin in candidates {
            let scoped_ctx = ctx.with_settings(self.settings_store.scoped(plugin.id()));
            if plugin.execute_command(command_id, scoped_ctx, window, cx) {
                return true;
            }
        }
        false
    }

    /// Strongly-typed dispatch helper guaranteeing at compile time that the
    /// command ID matches [`CommandMarker::ID`].
    pub fn dispatch_typed<M: CommandMarker>(
        &mut self,
        ctx: PluginContext,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        self.dispatch_command(M::ID, ctx, window, cx)
    }

    /// Resolves alias -> canonical command name, lazily activates any matching
    /// [`ActivationPolicy::OnCliCommand`] plugin, and snapshots candidate
    /// plugins so callers holding a GPUI entity lease can release it before
    /// executing plugin code (avoiding re-entrant borrow panics via
    /// [`ShellNavigator`]).
    pub fn prepare_cli_dispatch(
        &mut self,
        invocation: &CliInvocation,
        cx: &mut App,
    ) -> (CliInvocation, Vec<Rc<dyn WorkbenchPlugin>>) {
        let canonical = self
            .cli_registry
            .canonical_name(&invocation.command)
            .unwrap_or(&invocation.command)
            .to_owned();
        let to_activate: Vec<&'static str> = self
            .entries
            .iter()
            .filter(|e| {
                e.status == PluginStatus::Mounted
                    && !self.disabled_plugins.contains(e.plugin.id())
                    && matches!(
                        e.manifest.activation,
                        ActivationPolicy::OnCliCommand(cmd) if cmd == canonical || cmd == invocation.command
                    )
            })
            .map(|e| e.plugin.id())
            .collect();
        for id in to_activate {
            if let Err(err) = self.activate_plugin_internal(id, cx) {
                log::warn!("lazy CLI plugin '{id}' failed to activate: {err}");
            }
        }
        let normalized = if canonical == invocation.command {
            invocation.clone()
        } else {
            CliInvocation {
                command: canonical,
                args: invocation.args.clone(),
                cwd: invocation.cwd.clone(),
            }
        };
        let candidates: Vec<Rc<dyn WorkbenchPlugin>> = self
            .entries
            .iter()
            .filter(|e| Self::is_entry_callable(&e.status))
            .map(|e| Rc::clone(&e.plugin))
            .collect();
        (normalized, candidates)
    }

    /// Dispatches a CLI subcommand invocation to plugins, resolving aliases to
    /// their canonical subcommand name and lazily activating any
    /// [`ActivationPolicy::OnCliCommand`] plugin matching the subcommand.
    pub fn dispatch_cli_command(
        &mut self,
        invocation: &CliInvocation,
        ctx: PluginContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<CliOutcome> {
        let (normalized, candidates) = self.prepare_cli_dispatch(invocation, cx);
        for plugin in candidates {
            let scoped_ctx = ctx.with_settings(self.settings_store.scoped(plugin.id()));
            if let Some(outcome) = plugin.execute_cli_command(&normalized, scoped_ctx, window, cx) {
                return Some(outcome);
            }
        }
        None
    }

    /// Queries active plugins for a repository tab SVG icon `(asset_path, tooltip)`
    /// for the given [`githunk_core::RepoOrigin`].
    pub fn origin_tab_icon(
        &self,
        origin: &githunk_core::RepoOrigin,
    ) -> Option<(String, Option<String>)> {
        for entry in &self.entries {
            if !Self::is_entry_callable(&entry.status) {
                continue;
            }
            if let Some(icon) = entry.plugin.origin_tab_icon(origin) {
                return Some(icon);
            }
        }
        None
    }

    /// Queries active plugins for a default workspace group `(name, color)` for
    /// a newly opened [`githunk_core::RepoOrigin`].
    pub fn origin_default_workspace(
        &self,
        origin: &githunk_core::RepoOrigin,
    ) -> Option<(String, githunk_core::workspace::WorkspaceColor)> {
        for entry in &self.entries {
            if !Self::is_entry_callable(&entry.status) {
                continue;
            }
            let settings_view = self.settings_store.read_view(entry.plugin.id());
            if let Some(ws) = entry.plugin.origin_default_workspace(origin, &settings_view) {
                return Some(ws);
            }
        }
        None
    }

    /// Queries active plugins for a display path (e.g. HTTPS URL) for
    /// [`githunk_core::RepoOrigin`].
    pub fn origin_display_path(&self, origin: &githunk_core::RepoOrigin) -> Option<String> {
        for entry in &self.entries {
            if !Self::is_entry_callable(&entry.status) {
                continue;
            }
            if let Some(path) = entry.plugin.origin_display_path(origin) {
                return Some(path);
            }
        }
        None
    }

    /// Collects and sorts inline text decorations across all active plugins.
    pub fn decorate_text(&self, text: &str, ctx: &PluginReadContext<'_>) -> Vec<TextDecoration> {
        let mut out = Vec::new();
        for entry in &self.entries {
            if !Self::is_entry_callable(&entry.status) {
                continue;
            }
            let scoped_ctx = ctx.with_settings(self.settings_store.read_view(entry.plugin.id()));
            out.extend(entry.plugin.decorate_text(text, &scoped_ctx));
        }
        out.sort_by_key(|d| (d.range.start, d.range.end));
        out
    }

    /// Collects line-level diff gutter annotations across all active plugins.
    pub fn collect_diff_annotations(
        &self,
        file_path: &str,
        ctx: &PluginReadContext<'_>,
    ) -> Vec<DiffGutterAnnotation> {
        let mut out = Vec::new();
        for entry in &self.entries {
            if !Self::is_entry_callable(&entry.status) {
                continue;
            }
            let scoped_ctx = ctx.with_settings(self.settings_store.read_view(entry.plugin.id()));
            out.extend(entry.plugin.diff_annotations(file_path, &scoped_ctx));
        }
        out.sort_by_key(|a| a.line);
        out
    }

    /// Queries active plugins for an inline diff popover anchored in `file_path`.
    pub fn active_diff_popover(
        &self,
        file_path: &str,
        ctx: &PluginReadContext<'_>,
    ) -> Option<DiffInlinePopoverSpec> {
        for entry in &self.entries {
            if !Self::is_entry_callable(&entry.status) {
                continue;
            }
            let scoped_ctx = ctx.with_settings(self.settings_store.read_view(entry.plugin.id()));
            if let Some(spec) = entry.plugin.active_diff_popover(file_path, &scoped_ctx) {
                return Some(spec);
            }
        }
        None
    }

    /// Renders an inline diff popover identified by `popover_key` from the
    /// first active plugin that recognizes it.
    pub fn render_diff_popover(
        &self,
        popover_key: &str,
        ctx: &PluginReadContext<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<gpui_kit::AnyElement> {
        for entry in &self.entries {
            if !Self::is_entry_callable(&entry.status) {
                continue;
            }
            let scoped_ctx = ctx.with_settings(self.settings_store.read_view(entry.plugin.id()));
            if let Some(element) = entry
                .plugin
                .render_diff_popover(popover_key, &scoped_ctx, window, cx)
            {
                return Some(element);
            }
        }
        None
    }

    /// Dispatches an action triggered on a selected line range in the diff
    /// viewer to active plugins, returning `true` if any plugin handled it.
    pub fn dispatch_diff_selection_action(
        &mut self,
        action_id: &str,
        anchor: &DiffAnchor,
        code_excerpt: Option<&str>,
        ctx: PluginContext,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let candidates: Vec<Rc<dyn WorkbenchPlugin>> = self
            .entries
            .iter()
            .filter(|e| Self::is_entry_callable(&e.status))
            .map(|e| Rc::clone(&e.plugin))
            .collect();
        for plugin in candidates {
            let scoped_ctx = ctx.with_settings(self.settings_store.scoped(plugin.id()));
            if plugin.on_diff_selection_action(
                action_id,
                anchor,
                code_excerpt,
                scoped_ctx,
                window,
                cx,
            ) {
                return true;
            }
        }
        false
    }
}

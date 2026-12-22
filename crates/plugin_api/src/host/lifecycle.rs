use githunk_backend::OriginBackendProvider;
use gpui_kit::App;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::PluginHost;
use crate::*;

impl PluginHost {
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

            let mut registrar = PluginRegistrar {
                plugin_id: id,
                shortcuts: &mut self.shortcuts,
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
        let mut registrar = PluginRegistrar {
            plugin_id: id,
            shortcuts: &mut self.shortcuts,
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

    pub(super) fn activate_plugin_internal(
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
                for shortcut in &self.shortcuts {
                    if shortcut.plugin_id == id && !prev_shortcut_ids.contains(&shortcut.command_id)
                    {
                        self.runtime_shortcut_ids.insert(shortcut.command_id.clone());
                    }
                }
                self.reclaim_runtime_resources(id);
                self.views
                    .retain(|v| !(v.plugin_id == id && !prev_view_ids.contains(v.id)));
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
        self.command_registry.remove_runtime_by_owner(plugin_id);
        self.cli_registry.unregister_runtime_by_owner(plugin_id);
        self.services.remove_by_owner(plugin_id);
        if let Some(close_guards) = self.services.get::<CloseGuardServiceKey>() {
            close_guards.unregister_by_owner(plugin_id);
        }
        if let Some(code_views) = self.services.get::<CodeViewExtensionServiceKey>() {
            code_views.unregister_by_owner(plugin_id);
        }
        if let Some(origins) = self.services.get::<OriginExtensionServiceKey>() {
            origins.unregister_runtime_by_owner(plugin_id);
        }
        if let Some(decorators) = self.services.get::<TextDecorationServiceKey>() {
            decorators.unregister_by_owner(plugin_id);
        }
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

}

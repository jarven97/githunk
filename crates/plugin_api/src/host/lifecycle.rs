use githunk_backend::OriginBackendProvider;
use gpui_kit::App;
use std::cell::Cell;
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

    /// Resolves load order while isolating plugins with missing or cyclic
    /// dependencies so healthy plugins still mount.
    pub(super) fn resolve_isolated_load_order(
        &self,
    ) -> (Vec<&'static str>, Vec<(&'static str, PluginError)>) {
        let map: HashMap<&'static str, &PluginManifest> = self
            .entries
            .iter()
            .map(|e| (e.plugin.id(), &e.manifest))
            .collect();
        let mut visiting: HashSet<&'static str> = HashSet::new();
        let mut visited: HashSet<&'static str> = HashSet::new();
        let mut order: Vec<&'static str> = Vec::with_capacity(self.entries.len());
        let mut failed: Vec<(&'static str, PluginError)> = Vec::new();
        let mut failed_ids: HashSet<&'static str> = HashSet::new();

        #[allow(clippy::too_many_arguments)]
        fn dfs(
            id: &'static str,
            map: &HashMap<&'static str, &PluginManifest>,
            visiting: &mut HashSet<&'static str>,
            visited: &mut HashSet<&'static str>,
            order: &mut Vec<&'static str>,
            failed: &mut Vec<(&'static str, PluginError)>,
            failed_ids: &mut HashSet<&'static str>,
        ) -> Result<(), PluginError> {
            if visited.contains(id) {
                return Ok(());
            }
            if failed_ids.contains(id) {
                return Err(PluginError::MissingDependency(id));
            }
            if !visiting.insert(id) {
                return Err(PluginError::CyclicDependency(id));
            }
            let manifest = map.get(id).ok_or(PluginError::MissingDependency(id))?;
            for &dep in manifest.dependencies {
                if !map.contains_key(dep) {
                    visiting.remove(id);
                    if failed_ids.insert(id) {
                        failed.push((id, PluginError::MissingDependency(dep)));
                    }
                    return Err(PluginError::MissingDependency(dep));
                }
                if let Err(err) = dfs(dep, map, visiting, visited, order, failed, failed_ids) {
                    visiting.remove(id);
                    let reported = err;
                    if failed_ids.insert(id) {
                        failed.push((id, reported.clone()));
                    }
                    return Err(reported);
                }
            }
            visiting.remove(id);
            visited.insert(id);
            order.push(id);
            Ok(())
        }

        for entry in &self.entries {
            let id = entry.plugin.id();
            let _ = dfs(
                id,
                &map,
                &mut visiting,
                &mut visited,
                &mut order,
                &mut failed,
                &mut failed_ids,
            );
        }
        (order, failed)
    }

    /// Mounts all unmounted plugins in two phases:
    /// 1. Static `on_mount` in topological order (settings pages, wake commands).
    /// 2. Runtime `on_activate` for `Startup` plugins that are not disabled and
    ///    pass [`WorkbenchPlugin::should_activate`].
    pub fn mount_all(
        &mut self,
        cx: &mut App,
    ) -> Result<Vec<Rc<dyn OriginBackendProvider>>, PluginError> {
        let (order, dep_failures) = self.resolve_isolated_load_order();
        for (failed_id, err) in dep_failures {
            if let Some(entry) = self.entries.iter_mut().find(|e| e.plugin.id() == failed_id)
                && entry.status == PluginStatus::Registered
            {
                log::warn!("plugin '{failed_id}' skipped during mount: {err}");
                entry.status = PluginStatus::Failed(err.to_string());
            }
        }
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
            let _ =
                Self::run_isolated(id, "set_locale", || plugin.set_locale(&self.current_locale));
            let backends_before = new_backends.len();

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
            let mount_result =
                Self::run_isolated(id, "on_mount", || plugin.on_mount(&mut registrar, cx))
                    .unwrap_or_else(|msg| Err(PluginError::MountFailed(format!("panic: {msg}"))));
            match mount_result {
                Ok(()) => {
                    self.entries[idx].status = PluginStatus::Mounted;
                }
                Err(err) => {
                    log::warn!("plugin '{id}' failed to mount: {err}");
                    new_backends.truncate(backends_before);
                    self.reclaim_all_resources(id);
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
            let should_apply = Self::run_isolated(id, "should_activate", || {
                self.entries[idx].plugin.should_activate(&settings_view)
            })
            .unwrap_or(false);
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
        let deps: Vec<&'static str> = self.entries[idx].manifest.dependencies.to_vec();
        for dep in deps {
            if dep == id {
                self.entries[idx].status =
                    PluginStatus::Failed(format!("plugin '{id}' cannot depend on itself"));
                return new_backends;
            }
            let dep_entry = self.entries.iter().find(|e| e.plugin.id() == dep);
            match dep_entry.map(|e| &e.status) {
                None => {
                    self.entries[idx].status =
                        PluginStatus::Failed(format!("missing required dependency '{dep}'"));
                    return new_backends;
                }
                Some(PluginStatus::Failed(_)) => {
                    self.entries[idx].status =
                        PluginStatus::Failed(format!("dependency '{dep}' failed to mount"));
                    return new_backends;
                }
                Some(_) => {}
            }
        }
        let plugin = Rc::clone(&self.entries[idx].plugin);
        let _ = Self::run_isolated(id, "set_locale", || plugin.set_locale(&self.current_locale));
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
        let mount_result =
            Self::run_isolated(id, "on_mount", || plugin.on_mount(&mut registrar, cx))
                .unwrap_or_else(|msg| Err(PluginError::MountFailed(format!("panic: {msg}"))));
        match mount_result {
            Ok(()) => {
                self.entries[idx].status = PluginStatus::Mounted;
                let user_disabled = toggleable && self.disabled_plugins.contains(id);
                let settings_view = self.settings_store.read_view(id);
                let should_apply = Self::run_isolated(id, "should_activate", || {
                    plugin.should_activate(&settings_view)
                })
                .unwrap_or(false);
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
                new_backends.clear();
                self.reclaim_all_resources(id);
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
    ) -> Result<bool, PluginError> {
        let mut visiting = HashSet::new();
        self.activate_plugin_recursive(id, &mut visiting, cx)
    }

    fn activate_plugin_recursive(
        &mut self,
        id: &'static str,
        visiting: &mut HashSet<&'static str>,
        cx: &mut App,
    ) -> Result<bool, PluginError> {
        if !visiting.insert(id) {
            return Err(PluginError::CyclicDependency(id));
        }
        let res = self.activate_plugin_step(id, visiting, cx);
        visiting.remove(id);
        res
    }

    fn activate_plugin_step(
        &mut self,
        id: &'static str,
        visiting: &mut HashSet<&'static str>,
        cx: &mut App,
    ) -> Result<bool, PluginError> {
        let Some(idx) = self.entries.iter().position(|e| e.plugin.id() == id) else {
            return Err(PluginError::MissingDependency(id));
        };
        if self.entries[idx].status == PluginStatus::Active {
            return Ok(false);
        }
        if matches!(
            self.entries[idx].status,
            PluginStatus::Failed(_) | PluginStatus::Unmounted | PluginStatus::Registered
        ) {
            return Ok(false);
        }

        let settings_view = self.settings_store.read_view(id);
        let should_apply = Self::run_isolated(id, "should_activate", || {
            self.entries[idx].plugin.should_activate(&settings_view)
        })
        .unwrap_or(false);
        if !should_apply {
            self.entries[idx].status = PluginStatus::Disabled;
            return Ok(false);
        }

        // Check that all declared dependencies are active (activating mounted
        // lazy dependencies transitively with cycle protection).
        let deps: Vec<&'static str> = self.entries[idx].manifest.dependencies.to_vec();
        for dep in deps {
            let dep_status = self
                .entries
                .iter()
                .find(|e| e.plugin.id() == dep)
                .map(|e| e.status.clone());
            match dep_status {
                Some(PluginStatus::Active) => {}
                Some(PluginStatus::Mounted) => {
                    if !self.activate_plugin_recursive(dep, visiting, cx)? {
                        return Err(PluginError::MissingDependency(dep));
                    }
                }
                _ => {
                    return Err(PluginError::MissingDependency(dep));
                }
            }
        }

        let plugin = Rc::clone(&self.entries[idx].plugin);
        let active_token = Rc::new(Cell::new(true));
        let mut registrar = ActivePluginRegistrar {
            plugin_id: id,
            shortcuts: &mut self.shortcuts,
            runtime_shortcut_ids: &mut self.runtime_shortcut_ids,
            overwritten_static_shortcuts: &mut self.overwritten_static_shortcuts,
            views: &mut self.views,
            runtime_view_ids: &mut self.runtime_view_ids,
            overwritten_static_views: &mut self.overwritten_static_views,
            file_icons: &mut self.file_icons,
            settings_store: &self.settings_store,
            services: &self.services,
            active_token: Rc::clone(&active_token),
        };
        let activate_result =
            Self::run_isolated(id, "on_activate", || plugin.on_activate(&mut registrar, cx))
                .unwrap_or_else(|msg| Err(PluginError::ActivateFailed(format!("panic: {msg}"))));
        match activate_result {
            Ok(()) => {
                self.views.sort_by_key(|v| v.order);
                self.entries[idx].active_token = Some(active_token);
                self.entries[idx].status = PluginStatus::Active;
                self.lifecycle_revision = self.lifecycle_revision.wrapping_add(1);
                self.event_bus.record(WorkbenchEvent::PluginActivated {
                    plugin_id: id.to_owned(),
                });
                Ok(true)
            }
            Err(err) => {
                active_token.set(false);
                self.reclaim_runtime_resources(id);
                self.entries[idx].active_token = None;
                self.entries[idx].status = PluginStatus::Failed(err.to_string());
                self.lifecycle_revision = self.lifecycle_revision.wrapping_add(1);
                Err(err)
            }
        }
    }

    /// Activates a mounted or disabled plugin at runtime (removing it from
    /// `disabled_plugins`). Returns `Ok(true)` if the plugin transitioned to
    /// `Active`, `Ok(false)` if it was already active, ineligible, or not found.
    pub fn activate_plugin(&mut self, id: &str, cx: &mut App) -> Result<bool, PluginError> {
        let Some(static_id) = self
            .entries
            .iter()
            .find(|e| e.plugin.id() == id)
            .map(|e| e.plugin.id())
        else {
            return Ok(false);
        };
        let was_disabled = self.disabled_plugins.remove(id);
        let was_active = self
            .entries
            .iter()
            .find(|e| e.plugin.id() == static_id)
            .is_some_and(|e| e.status == PluginStatus::Active);
        if was_active {
            return Ok(false);
        }
        match self.activate_plugin_internal(static_id, cx) {
            Ok(transitioned) => {
                if !transitioned && was_disabled {
                    self.disabled_plugins.insert(static_id.to_owned());
                }
                Ok(transitioned)
            }
            Err(err) => {
                if was_disabled {
                    self.disabled_plugins.insert(static_id.to_owned());
                }
                Err(err)
            }
        }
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
        if let Some(token) = self.entries[idx].active_token.take() {
            token.set(false);
        }
        let was_active = self.entries[idx].status == PluginStatus::Active;
        if was_active {
            let plugin = Rc::clone(&self.entries[idx].plugin);
            let _ = Self::run_isolated(static_id, "on_deactivate", || plugin.on_deactivate(cx));
        }

        self.reclaim_runtime_resources(static_id);
        if !matches!(
            self.entries[idx].status,
            PluginStatus::Failed(_) | PluginStatus::Unmounted
        ) {
            self.entries[idx].status = PluginStatus::Disabled;
        }
        if was_active {
            self.lifecycle_revision = self.lifecycle_revision.wrapping_add(1);
            self.event_bus.record(WorkbenchEvent::PluginDeactivated {
                plugin_id: static_id.to_owned(),
            });
        }
        was_active
    }

    pub(super) fn reclaim_runtime_resources(&mut self, plugin_id: &'static str) {
        self.command_registry.remove_runtime_by_owner(plugin_id);
        self.cli_registry.unregister_runtime_by_owner(plugin_id);
        self.services.remove_by_owner(plugin_id);
        if let Some(close_guards) = self.services.get::<CloseGuardServiceKey>() {
            close_guards.unregister_by_owner(plugin_id);
        }
        if let Some(code_views) = self.services.get::<CodeViewExtensionServiceKey>() {
            code_views.unregister_by_owner(plugin_id);
        }
        if let Some(diff_renderers) = self.services.get::<DiffRendererRegistryServiceKey>() {
            diff_renderers.unregister_by_owner(plugin_id);
        }
        if let Some(origins) = self.services.get::<OriginExtensionServiceKey>() {
            origins.unregister_runtime_by_owner(plugin_id);
        }
        if let Some(decorators) = self.services.get::<TextDecorationServiceKey>() {
            decorators.unregister_by_owner(plugin_id);
        }
        self.file_icons.unregister_runtime_by_owner(plugin_id);

        let rt_views = &mut self.runtime_view_ids;
        self.views.retain(|v| {
            let drop_it = v.plugin_id == plugin_id && rt_views.contains(v.id);
            if drop_it {
                rt_views.remove(v.id);
            }
            !drop_it
        });
        let restored_views: Vec<ViewContribution> = self
            .overwritten_static_views
            .keys()
            .filter(|(owner, _)| *owner == plugin_id)
            .copied()
            .collect::<Vec<_>>()
            .into_iter()
            .filter_map(|key| self.overwritten_static_views.remove(&key))
            .collect();
        for view in restored_views {
            if let Some(existing) = self
                .views
                .iter_mut()
                .find(|v| v.plugin_id == plugin_id && v.id == view.id)
            {
                *existing = view;
            } else {
                self.views.push(view);
            }
        }
        self.views.sort_by_key(|v| v.order);

        let rt_shortcuts = &mut self.runtime_shortcut_ids;
        self.shortcuts.retain(|s| {
            let drop_it = s.plugin_id == plugin_id && rt_shortcuts.contains(&s.command_id);
            if drop_it {
                rt_shortcuts.remove(&s.command_id);
            }
            !drop_it
        });
        let restored_shortcuts: Vec<PluginShortcutSpec> = self
            .overwritten_static_shortcuts
            .keys()
            .filter(|(owner, _)| *owner == plugin_id)
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .filter_map(|key| self.overwritten_static_shortcuts.remove(&key))
            .collect();
        for spec in restored_shortcuts {
            if let Some(existing) = self
                .shortcuts
                .iter_mut()
                .find(|s| s.plugin_id == plugin_id && s.command_id == spec.command_id)
            {
                *existing = spec;
            } else {
                self.shortcuts.push(spec);
            }
        }
    }

    pub(super) fn reclaim_all_resources(&mut self, plugin_id: &'static str) {
        self.command_registry.remove_all_by_owner(plugin_id);
        self.cli_registry.unregister_all_by_owner(plugin_id);
        self.services.remove_by_owner(plugin_id);
        if let Some(close_guards) = self.services.get::<CloseGuardServiceKey>() {
            close_guards.unregister_by_owner(plugin_id);
        }
        if let Some(code_views) = self.services.get::<CodeViewExtensionServiceKey>() {
            code_views.unregister_by_owner(plugin_id);
        }
        if let Some(diff_renderers) = self.services.get::<DiffRendererRegistryServiceKey>() {
            diff_renderers.unregister_by_owner(plugin_id);
        }
        if let Some(origins) = self.services.get::<OriginExtensionServiceKey>() {
            origins.unregister_by_owner(plugin_id);
        }
        if let Some(decorators) = self.services.get::<TextDecorationServiceKey>() {
            decorators.unregister_by_owner(plugin_id);
        }
        self.file_icons.unregister_by_owner(plugin_id);
        self.views.retain(|v| {
            if v.plugin_id == plugin_id {
                self.runtime_view_ids.remove(v.id);
                false
            } else {
                true
            }
        });
        self.shortcuts.retain(|s| {
            if s.plugin_id == plugin_id {
                self.runtime_shortcut_ids.remove(&s.command_id);
                false
            } else {
                true
            }
        });
        self.overwritten_static_views
            .retain(|(owner, _), _| *owner != plugin_id);
        self.overwritten_static_shortcuts
            .retain(|(owner, _), _| *owner != plugin_id);
        self.settings_sections.retain(|s| s.plugin_id != plugin_id);
    }

    /// Unmounts all plugins in reverse dependency topological order (falling
    /// back to reverse registration order if dependencies are invalid), calling
    /// `on_deactivate` on active plugins first and reclaiming all static +
    /// runtime contributions.
    pub fn unmount_all(&mut self, cx: &mut App) {
        let mut ids: Vec<&'static str> = self
            .resolve_load_order()
            .unwrap_or_else(|_| self.entries.iter().map(|e| e.plugin.id()).collect());
        ids.reverse();
        for id in ids {
            let Some(idx) = self.entries.iter().position(|e| e.plugin.id() == id) else {
                continue;
            };
            let status = self.entries[idx].status.clone();
            if let Some(token) = self.entries[idx].active_token.take() {
                token.set(false);
            }
            if status == PluginStatus::Active {
                let plugin = Rc::clone(&self.entries[idx].plugin);
                let _ = Self::run_isolated(id, "on_deactivate", || plugin.on_deactivate(cx));
            }
            if matches!(
                status,
                PluginStatus::Mounted | PluginStatus::Active | PluginStatus::Disabled
            ) {
                let plugin = Rc::clone(&self.entries[idx].plugin);
                let _ = Self::run_isolated(id, "on_unmount", || plugin.on_unmount(cx));
                self.entries[idx].status = PluginStatus::Unmounted;
            }
            self.reclaim_all_resources(id);
        }
        self.lifecycle_revision = self.lifecycle_revision.wrapping_add(1);
    }
}

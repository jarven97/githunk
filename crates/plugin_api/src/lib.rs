pub mod cli;
pub mod commands;
pub mod events;
pub mod file_icon;
pub mod services;
pub mod settings;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use githunk_backend::{BackendRouter, OriginBackendProvider};
use githunk_git_types::RepoOrigin;
use githunk_platform::AppHost;
use gpui_kit::{App, Window};
use thiserror::Error;

pub use cli::{
    CliCommandRegistry, CliCommandSpec, CliInvocation, CliOutcome, NoopShellNavigator,
    ShellNavigator, WorkspaceSummary,
};
pub use commands::{
    CommandBus, CommandMarker, CommandSpec, KeybindingContext, KeybindingSpec, MenuTarget,
    UiItemContribution, UiSlot, ViewContribution, ViewRenderFn, ViewSlot,
};
pub use events::{
    ActiveDiffTarget, DiffAnchor, DiffAnnotationSeverity, DiffGutterAnnotation,
    DiffInlinePopoverSpec, DiffLineSide, EventBus, ReviewVerdictKind, TextDecoration,
    WorkbenchEvent,
};
pub use file_icon::{
    FileIconProvider, FileIconQuery, FileIconRegistry, JsonFileIconTheme,
    JsonFileIconThemeOverrides, JsonFileIconThemeProvider, JsonIconDefinition, ResolvedFileIcon,
};
pub use services::{ServiceKey, ServiceRegistry};
pub use settings::{
    PluginSettingsStore, SettingFieldKind, SettingFieldSpec, SettingKey, SettingOption,
    SettingsSectionSpec, plugin_secret_key,
};

/// Determines when a plugin becomes active after being mounted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ActivationPolicy {
    /// Activate immediately when the workbench mounts plugins.
    #[default]
    Startup,
    /// Activate lazily when the specified command ID is executed.
    OnCommand(&'static str),
    /// Activate lazily when the specified CLI subcommand is invoked.
    OnCliCommand(&'static str),
    /// Activate lazily when a repository of the specified origin kind is opened.
    OnOriginKind(&'static str),
    /// Activate lazily when the specified contributed view is opened.
    OnViewOpen(&'static str),
}

/// Static plugin metadata used for deduplication, dependency ordering, and
/// lifecycle activation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginManifest {
    pub id: &'static str,
    pub display_name: &'static str,
    pub version: &'static str,
    pub dependencies: &'static [&'static str],
    pub activation: ActivationPolicy,
}

impl PluginManifest {
    pub fn simple(id: &'static str, display_name: &'static str) -> Self {
        Self {
            id,
            display_name,
            version: env!("CARGO_PKG_VERSION"),
            dependencies: &[],
            activation: ActivationPolicy::Startup,
        }
    }
}

/// Error returned by plugin mount/activation hooks; isolated by [`PluginHost`]
/// so a failing plugin never brings down the microkernel.
#[derive(Debug, Error)]
pub enum PluginError {
    #[error("missing required plugin dependency: {0}")]
    MissingDependency(&'static str),
    #[error("cyclic plugin dependency involving: {0}")]
    CyclicDependency(&'static str),
    #[error("plugin mount failed: {0}")]
    MountFailed(String),
}

/// Runtime lifecycle state of a registered plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginStatus {
    Registered,
    Mounted,
    Active,
    Failed(String),
    Unmounted,
}

/// Read-only summary of the currently active repository tab passed to plugins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveRepoInfo {
    pub origin: RepoOrigin,
    pub worktree_path: PathBuf,
    pub remotes: Vec<(String, String)>,
    pub head_branch: Option<String>,
}

/// Read-only context supplied to plugins during render/snapshot collection.
///
/// Strictly immutable and side-effect-free to prevent GPUI re-entrant borrow
/// panics during `render()`.
pub struct PluginReadContext<'a> {
    pub active_repo: Option<ActiveRepoInfo>,
    pub host: &'a Arc<dyn AppHost>,
    pub router: &'a Rc<dyn BackendRouter>,
    pub services: &'a Rc<ServiceRegistry>,
    pub settings: &'a Rc<PluginSettingsStore>,
}

impl PluginReadContext<'_> {
    pub fn service<K: ServiceKey>(&self) -> Option<Rc<K::Service>> {
        self.services.get::<K>()
    }

    pub fn setting<K: SettingKey>(&self) -> Option<K::Value> {
        self.settings.get_typed::<K>()
    }
}

/// Controlled execution context supplied to [`WorkbenchPlugin::execute_command`]
/// and [`WorkbenchPlugin::on_event`].
#[allow(clippy::type_complexity)]
#[derive(Clone)]
pub struct PluginContext {
    pub active_repo: Option<ActiveRepoInfo>,
    pub host: Arc<dyn AppHost>,
    pub router: Rc<dyn BackendRouter>,
    pub services: Rc<ServiceRegistry>,
    pub settings: Rc<PluginSettingsStore>,
    pub reviews_dir: PathBuf,
    pub open_repository: Rc<dyn Fn(RepoOrigin, PathBuf, &mut App)>,
    pub refresh_active_tab: Rc<dyn Fn(&mut App)>,
    pub notify: Rc<dyn Fn(&mut App)>,
    pub open_sidebar_view: Rc<dyn Fn(&str, &mut Window, &mut App)>,
    pub open_clone_dialog: Rc<dyn Fn(Option<String>, &mut Window, &mut App)>,
    pub nav: Rc<dyn ShellNavigator>,
}

impl PluginContext {
    pub fn read(&self) -> PluginReadContext<'_> {
        PluginReadContext {
            active_repo: self.active_repo.clone(),
            host: &self.host,
            router: &self.router,
            services: &self.services,
            settings: &self.settings,
        }
    }

    pub fn service<K: ServiceKey>(&self) -> Option<Rc<K::Service>> {
        self.services.get::<K>()
    }

    pub fn get_setting(&self, plugin_id: &str, key: &str) -> Option<serde_json::Value> {
        self.settings.get(plugin_id, key)
    }

    pub fn get_setting_typed<K: SettingKey>(&self) -> Option<K::Value> {
        self.settings.get_typed::<K>()
    }

    pub fn set_setting(&self, plugin_id: &str, key: &str, value: serde_json::Value) {
        self.settings.set(plugin_id, key, value);
    }

    pub fn set_setting_typed<K: SettingKey>(
        &self,
        value: &K::Value,
    ) -> Result<(), serde_json::Error> {
        self.settings.set_typed::<K>(value)
    }

    pub fn get_plugin_secret(
        &self,
        plugin_id: &str,
        key: &str,
    ) -> Result<Option<String>, githunk_platform::PlatformError> {
        self.host.get_secret(&plugin_secret_key(plugin_id, key))
    }

    pub fn set_plugin_secret(
        &self,
        plugin_id: &str,
        key: &str,
        value: &str,
    ) -> Result<(), githunk_platform::PlatformError> {
        self.host
            .set_secret(&plugin_secret_key(plugin_id, key), value)
    }

    pub fn delete_plugin_secret(
        &self,
        plugin_id: &str,
        key: &str,
    ) -> Result<(), githunk_platform::PlatformError> {
        self.host.delete_secret(&plugin_secret_key(plugin_id, key))
    }
}

/// Registrar passed to [`WorkbenchPlugin::on_mount`] allowing a plugin to
/// statically declare commands, keybindings, views, icon providers, settings
/// schemas, origin backends, and cross-plugin services.
pub struct PluginRegistrar<'a> {
    plugin_id: &'static str,
    commands: &'a mut CommandBus,
    cli_commands: &'a mut CliCommandRegistry,
    views: &'a mut Vec<ViewContribution>,
    origin_backends: &'a mut Vec<Rc<dyn OriginBackendProvider>>,
    file_icons: &'a mut FileIconRegistry,
    settings_sections: &'a mut Vec<SettingsSectionSpec>,
    services: &'a Rc<ServiceRegistry>,
}

impl<'a> PluginRegistrar<'a> {
    pub fn plugin_id(&self) -> &'static str {
        self.plugin_id
    }

    pub fn register_command(&mut self, spec: CommandSpec) {
        self.commands.register(spec);
    }

    pub fn register_cli_command(&mut self, spec: CliCommandSpec) {
        self.cli_commands.register(spec);
    }

    pub fn register_view(&mut self, view: ViewContribution) {
        self.views.push(view);
    }

    pub fn register_origin_backend(&mut self, provider: Rc<dyn OriginBackendProvider>) {
        self.origin_backends.push(provider);
    }

    pub fn register_file_icon_provider(&mut self, provider: Rc<dyn FileIconProvider>) {
        self.file_icons.register(provider);
    }

    pub fn register_settings_section(&mut self, section: SettingsSectionSpec) {
        self.settings_sections.push(section);
    }

    pub fn provide_service<K: ServiceKey>(&mut self, service: Rc<K::Service>) {
        self.services.provide::<K>(service);
    }
}

/// Unified microkernel plugin contract implemented by both built-in modules
/// (Terminal, Pet, Activity, LogPanel, BuiltinIconPack) and external extensions
/// (Remote-SSH, Forge GitHub/GitLab, AI Review).
pub trait WorkbenchPlugin: 'static {
    fn id(&self) -> &'static str;

    fn display_name(&self) -> String;

    fn manifest(&self) -> PluginManifest {
        PluginManifest::simple(self.id(), self.id())
    }

    /// Static mount hook executed once in dependency topological order.
    fn on_mount(
        &self,
        _registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        Ok(())
    }

    /// Cleanup hook invoked when the host unmounts plugins.
    fn on_unmount(&self, _cx: &mut App) {}

    /// React to read-only microkernel events (only invoked while active).
    fn on_event(&self, _event: &WorkbenchEvent, _ctx: &PluginContext, _cx: &mut App) {}

    /// Optional repository origin backend automatically registered into the
    /// shell's [`BackendRouter`].
    fn origin_backend(&self) -> Option<Rc<dyn OriginBackendProvider>> {
        None
    }

    /// Optional SVG icon asset path and tooltip rendered in repository tabs for
    /// a plugin-provided [`githunk_git_types::RepoOrigin`] (replacing the
    /// generic origin text badge).
    fn origin_tab_icon(
        &self,
        _origin: &githunk_git_types::RepoOrigin,
    ) -> Option<(String, Option<String>)> {
        None
    }

    /// Optional default workspace group `(name, color)` for repositories opened
    /// with a plugin-provided [`githunk_git_types::RepoOrigin`].
    fn origin_default_workspace(
        &self,
        _origin: &githunk_git_types::RepoOrigin,
        _settings: &PluginSettingsStore,
    ) -> Option<(String, githunk_git_types::workspace::WorkspaceColor)> {
        None
    }

    /// Optional human-readable display path (for example a canonical HTTPS URL)
    /// rendered in the Hub for a plugin-provided [`githunk_git_types::RepoOrigin`].
    fn origin_display_path(&self, _origin: &githunk_git_types::RepoOrigin) -> Option<String> {
        None
    }

    /// Dynamic commands evaluated against the current read-only snapshot.
    fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        Vec::new()
    }

    /// Action items contributed to a [`UiSlot`].
    fn ui_items(&self, _slot: UiSlot, _ctx: &PluginReadContext<'_>) -> Vec<UiItemContribution> {
        Vec::new()
    }

    /// Execute a command ID; return `true` if handled by this plugin.
    fn execute_command(
        &self,
        _command_id: &str,
        _ctx: PluginContext,
        _window: &mut Window,
        _cx: &mut App,
    ) -> bool {
        false
    }

    /// Static CLI subcommands contributed by this plugin.
    ///
    /// Automatically registered into [`CliCommandRegistry`] when the plugin
    /// mounts, and can also be inspected before GUI startup for `--help` and
    /// CLI argument parsing.
    fn cli_commands(&self) -> &'static [CliCommandSpec] {
        &[]
    }

    /// Execute a CLI subcommand invocation. Return `Some(CliOutcome)` if this
    /// plugin owns the subcommand, or `None` to fall through to other plugins.
    fn execute_cli_command(
        &self,
        _invocation: &CliInvocation,
        _ctx: PluginContext,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<CliOutcome> {
        None
    }

    /// Inline text decorations (e.g. `#123` / `!45` autolinks).
    fn decorate_text(&self, _text: &str, _ctx: &PluginReadContext<'_>) -> Vec<TextDecoration> {
        Vec::new()
    }

    /// Line-level diff gutter annotations for `file_path`.
    fn diff_annotations(
        &self,
        _file_path: &str,
        _ctx: &PluginReadContext<'_>,
    ) -> Vec<DiffGutterAnnotation> {
        Vec::new()
    }

    /// Optional inline popover currently anchored inside `file_path`.
    fn active_diff_popover(
        &self,
        _file_path: &str,
        _ctx: &PluginReadContext<'_>,
    ) -> Option<DiffInlinePopoverSpec> {
        None
    }

    /// Renders an inline diff popover identified by `popover_key`.
    fn render_diff_popover(
        &self,
        _popover_key: &str,
        _ctx: &PluginReadContext<'_>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<gpui_kit::AnyElement> {
        None
    }

    /// Handles an action triggered on a selected line range in the diff viewer.
    fn on_diff_selection_action(
        &self,
        _action_id: &str,
        _anchor: &DiffAnchor,
        _code_excerpt: Option<&str>,
        _ctx: PluginContext,
        _window: &mut Window,
        _cx: &mut App,
    ) -> bool {
        false
    }
}

struct RegisteredPlugin {
    plugin: Rc<dyn WorkbenchPlugin>,
    manifest: PluginManifest,
    status: PluginStatus,
}

/// Microkernel plugin host owning lifecycle ordering, fault isolation,
/// command/view/icon/settings registries, event bus, and cross-plugin services.
pub struct PluginHost {
    entries: Vec<RegisteredPlugin>,
    command_bus: CommandBus,
    cli_registry: CliCommandRegistry,
    views: Vec<ViewContribution>,
    file_icons: FileIconRegistry,
    settings_sections: Vec<SettingsSectionSpec>,
    settings_store: Rc<PluginSettingsStore>,
    services: Rc<ServiceRegistry>,
    event_bus: EventBus,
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
            command_bus: CommandBus::new(),
            cli_registry: CliCommandRegistry::new(),
            views: Vec::new(),
            file_icons: FileIconRegistry::new(),
            settings_sections: Vec::new(),
            settings_store: Rc::new(PluginSettingsStore::default()),
            services: Rc::new(ServiceRegistry::new()),
            event_bus: EventBus::new(128),
        }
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

    /// Mounts all unmounted plugins in topological dependency order with fault
    /// isolation, returning any newly registered [`OriginBackendProvider`]s.
    pub fn mount_all(
        &mut self,
        cx: &mut App,
    ) -> Result<Vec<Rc<dyn OriginBackendProvider>>, PluginError> {
        let order = self.resolve_load_order()?;
        let mut new_backends = Vec::new();

        for id in order {
            let Some(idx) = self.entries.iter().position(|e| e.plugin.id() == id) else {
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
            let activation = self.entries[idx].manifest.activation;
            if let Some(provider) = plugin.origin_backend() {
                new_backends.push(provider);
            }

            for &spec in plugin.cli_commands() {
                self.cli_registry.register(spec);
            }
            let mut registrar = PluginRegistrar {
                plugin_id: id,
                commands: &mut self.command_bus,
                cli_commands: &mut self.cli_registry,
                views: &mut self.views,
                origin_backends: &mut new_backends,
                file_icons: &mut self.file_icons,
                settings_sections: &mut self.settings_sections,
                services: &self.services,
            };
            match plugin.on_mount(&mut registrar, cx) {
                Ok(()) => {
                    self.entries[idx].status = match activation {
                        ActivationPolicy::Startup => PluginStatus::Active,
                        _ => PluginStatus::Mounted,
                    };
                }
                Err(err) => {
                    log::warn!("plugin '{id}' failed to mount: {err}");
                    self.entries[idx].status = PluginStatus::Failed(err.to_string());
                }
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
        let activation = self.entries[idx].manifest.activation;
        if let Some(provider) = plugin.origin_backend() {
            new_backends.push(provider);
        }
        for &spec in plugin.cli_commands() {
            self.cli_registry.register(spec);
        }
        let mut registrar = PluginRegistrar {
            plugin_id: id,
            commands: &mut self.command_bus,
            cli_commands: &mut self.cli_registry,
            views: &mut self.views,
            origin_backends: &mut new_backends,
            file_icons: &mut self.file_icons,
            settings_sections: &mut self.settings_sections,
            services: &self.services,
        };
        match plugin.on_mount(&mut registrar, cx) {
            Ok(()) => {
                self.entries[idx].status = match activation {
                    ActivationPolicy::Startup => PluginStatus::Active,
                    _ => PluginStatus::Mounted,
                };
            }
            Err(err) => {
                log::warn!("plugin '{id}' failed to mount: {err}");
                self.entries[idx].status = PluginStatus::Failed(err.to_string());
            }
        }
        self.views.sort_by_key(|v| v.order);
        new_backends
    }

    /// Unmounts all plugins in reverse registration order.
    pub fn unmount_all(&mut self, cx: &mut App) {
        for entry in self.entries.iter_mut().rev() {
            if matches!(entry.status, PluginStatus::Mounted | PluginStatus::Active) {
                entry.plugin.on_unmount(cx);
                entry.status = PluginStatus::Unmounted;
            }
        }
    }

    /// Broadcasts a [`WorkbenchEvent`] to all active plugins and records it in
    /// the [`EventBus`].
    pub fn emit_event(&mut self, event: WorkbenchEvent, ctx: &PluginContext, cx: &mut App) {
        // Lazily activate OnOriginKind plugins when a matching repo opens.
        if let WorkbenchEvent::RepoOpened { ref origin, .. } = event {
            let kind = origin.kind_id();
            for entry in &mut self.entries {
                if entry.status == PluginStatus::Mounted
                    && entry.manifest.activation == ActivationPolicy::OnOriginKind(kind)
                {
                    entry.status = PluginStatus::Active;
                }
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
            plugin.on_event(&event, ctx, cx);
        }
    }

    /// Collects static + dynamic commands across all non-failed plugins in O(N).
    pub fn collect_commands(&self, ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        let mut out: Vec<CommandSpec> = self.command_bus.all().to_vec();
        let mut index_by_id: HashMap<String, usize> = out
            .iter()
            .enumerate()
            .map(|(idx, c)| (c.id.clone(), idx))
            .collect();
        for entry in &self.entries {
            if matches!(
                entry.status,
                PluginStatus::Failed(_) | PluginStatus::Unmounted
            ) {
                continue;
            }
            for cmd in entry.plugin.commands(ctx) {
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
            if matches!(
                entry.status,
                PluginStatus::Failed(_) | PluginStatus::Unmounted
            ) {
                continue;
            }
            out.extend(entry.plugin.ui_items(slot, ctx));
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

    /// Marks any `OnViewOpen(view_id)` plugin as active.
    pub fn notify_view_opened(&mut self, view_id: &str) {
        for entry in &mut self.entries {
            if entry.status == PluginStatus::Mounted
                && matches!(entry.manifest.activation, ActivationPolicy::OnViewOpen(id) if id == view_id)
            {
                entry.status = PluginStatus::Active;
            }
        }
    }

    /// Dispatches a command ID to plugins, activating any lazy `OnCommand`
    /// plugin matching `command_id`.
    pub fn dispatch_command(
        &mut self,
        command_id: &str,
        ctx: PluginContext,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        for entry in &mut self.entries {
            if entry.status == PluginStatus::Mounted
                && matches!(entry.manifest.activation, ActivationPolicy::OnCommand(id) if id == command_id)
            {
                entry.status = PluginStatus::Active;
            }
        }
        let candidates: Vec<Rc<dyn WorkbenchPlugin>> = self
            .entries
            .iter()
            .filter(|e| !matches!(e.status, PluginStatus::Failed(_) | PluginStatus::Unmounted))
            .map(|e| Rc::clone(&e.plugin))
            .collect();
        for plugin in candidates {
            if plugin.execute_command(command_id, ctx.clone(), window, cx) {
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
    ) -> (CliInvocation, Vec<Rc<dyn WorkbenchPlugin>>) {
        let canonical = self
            .cli_registry
            .canonical_name(&invocation.command)
            .unwrap_or(&invocation.command);
        for entry in &mut self.entries {
            if entry.status == PluginStatus::Mounted
                && matches!(
                    entry.manifest.activation,
                    ActivationPolicy::OnCliCommand(cmd) if cmd == canonical || cmd == invocation.command
                )
            {
                entry.status = PluginStatus::Active;
            }
        }
        let normalized = if canonical == invocation.command {
            invocation.clone()
        } else {
            CliInvocation {
                command: canonical.to_owned(),
                args: invocation.args.clone(),
                cwd: invocation.cwd.clone(),
            }
        };
        let candidates: Vec<Rc<dyn WorkbenchPlugin>> = self
            .entries
            .iter()
            .filter(|e| !matches!(e.status, PluginStatus::Failed(_) | PluginStatus::Unmounted))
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
        let (normalized, candidates) = self.prepare_cli_dispatch(invocation);
        for plugin in candidates {
            if let Some(outcome) = plugin.execute_cli_command(&normalized, ctx.clone(), window, cx)
            {
                return Some(outcome);
            }
        }
        None
    }

    /// Queries active plugins for a repository tab SVG icon `(asset_path, tooltip)`
    /// for the given [`githunk_git_types::RepoOrigin`].
    pub fn origin_tab_icon(
        &self,
        origin: &githunk_git_types::RepoOrigin,
    ) -> Option<(String, Option<String>)> {
        for entry in &self.entries {
            if matches!(
                entry.status,
                PluginStatus::Failed(_) | PluginStatus::Unmounted
            ) {
                continue;
            }
            if let Some(icon) = entry.plugin.origin_tab_icon(origin) {
                return Some(icon);
            }
        }
        None
    }

    /// Queries active plugins for a default workspace group `(name, color)` for
    /// a newly opened [`githunk_git_types::RepoOrigin`].
    pub fn origin_default_workspace(
        &self,
        origin: &githunk_git_types::RepoOrigin,
    ) -> Option<(String, githunk_git_types::workspace::WorkspaceColor)> {
        for entry in &self.entries {
            if matches!(
                entry.status,
                PluginStatus::Failed(_) | PluginStatus::Unmounted
            ) {
                continue;
            }
            if let Some(ws) = entry
                .plugin
                .origin_default_workspace(origin, &self.settings_store)
            {
                return Some(ws);
            }
        }
        None
    }

    /// Queries active plugins for a display path (e.g. HTTPS URL) for
    /// [`githunk_git_types::RepoOrigin`].
    pub fn origin_display_path(&self, origin: &githunk_git_types::RepoOrigin) -> Option<String> {
        for entry in &self.entries {
            if matches!(
                entry.status,
                PluginStatus::Failed(_) | PluginStatus::Unmounted
            ) {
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
            if matches!(
                entry.status,
                PluginStatus::Failed(_) | PluginStatus::Unmounted
            ) {
                continue;
            }
            out.extend(entry.plugin.decorate_text(text, ctx));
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
            if matches!(
                entry.status,
                PluginStatus::Failed(_) | PluginStatus::Unmounted
            ) {
                continue;
            }
            out.extend(entry.plugin.diff_annotations(file_path, ctx));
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
            if matches!(
                entry.status,
                PluginStatus::Failed(_) | PluginStatus::Unmounted
            ) {
                continue;
            }
            if let Some(spec) = entry.plugin.active_diff_popover(file_path, ctx) {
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
            if matches!(
                entry.status,
                PluginStatus::Failed(_) | PluginStatus::Unmounted
            ) {
                continue;
            }
            if let Some(element) = entry
                .plugin
                .render_diff_popover(popover_key, ctx, window, cx)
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
            .filter(|e| !matches!(e.status, PluginStatus::Failed(_) | PluginStatus::Unmounted))
            .map(|e| Rc::clone(&e.plugin))
            .collect();
        for plugin in candidates {
            if plugin.on_diff_selection_action(
                action_id,
                anchor,
                code_excerpt,
                ctx.clone(),
                window,
                cx,
            ) {
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::assets::IconName;
    use std::cell::Cell;

    struct DepPlugin {
        id: &'static str,
        deps: &'static [&'static str],
        fail_mount: bool,
        events_seen: Rc<Cell<usize>>,
    }

    impl WorkbenchPlugin for DepPlugin {
        fn id(&self) -> &'static str {
            self.id
        }

        fn display_name(&self) -> String {
            self.id.to_owned()
        }

        fn manifest(&self) -> PluginManifest {
            PluginManifest {
                id: self.id,
                display_name: self.id,
                version: "1.0.0",
                dependencies: self.deps,
                activation: ActivationPolicy::Startup,
            }
        }

        fn on_mount(
            &self,
            registrar: &mut PluginRegistrar<'_>,
            _cx: &mut App,
        ) -> Result<(), PluginError> {
            if self.fail_mount {
                return Err(PluginError::MountFailed("boom".into()));
            }
            registrar.register_command(CommandSpec {
                id: format!("{}.run", self.id),
                category: "Test".into(),
                label: format!("Run {}", self.id),
                detail: None,
                icon: IconName::Globe,
                icon_path: None,
                keywords: vec![self.id.into()],
                disabled: false,
                default_keybinding: Some(
                    KeybindingSpec::new("cmd-shift-k", KeybindingContext::ActiveRepo)
                        .with_non_macos("ctrl-shift-k"),
                ),
            });
            Ok(())
        }

        fn on_event(&self, _event: &WorkbenchEvent, _ctx: &PluginContext, _cx: &mut App) {
            self.events_seen.set(self.events_seen.get() + 1);
        }
    }

    #[test]
    fn plugin_host_topological_sort_detects_cycles_and_missing_deps() {
        let mut host = PluginHost::new();
        host.register(Rc::new(DepPlugin {
            id: "child",
            deps: &["parent"],
            fail_mount: false,
            events_seen: Rc::new(Cell::new(0)),
        }));
        host.register(Rc::new(DepPlugin {
            id: "parent",
            deps: &[],
            fail_mount: false,
            events_seen: Rc::new(Cell::new(0)),
        }));
        let order = host.resolve_load_order().expect("valid DAG");
        assert_eq!(order, vec!["parent", "child"]);

        // Missing dependency
        let mut missing = PluginHost::new();
        missing.register(Rc::new(DepPlugin {
            id: "orphan",
            deps: &["nonexistent"],
            fail_mount: false,
            events_seen: Rc::new(Cell::new(0)),
        }));
        assert!(matches!(
            missing.resolve_load_order(),
            Err(PluginError::MissingDependency("nonexistent"))
        ));

        // Cycle detection
        let mut cyclic = PluginHost::new();
        cyclic.register(Rc::new(DepPlugin {
            id: "a",
            deps: &["b"],
            fail_mount: false,
            events_seen: Rc::new(Cell::new(0)),
        }));
        cyclic.register(Rc::new(DepPlugin {
            id: "b",
            deps: &["a"],
            fail_mount: false,
            events_seen: Rc::new(Cell::new(0)),
        }));
        assert!(matches!(
            cyclic.resolve_load_order(),
            Err(PluginError::CyclicDependency(_))
        ));
    }

    #[test]
    fn service_registry_and_plugin_settings_store_isolate_correctly() {
        #[derive(Debug, PartialEq, Eq)]
        struct SharedForgeContext {
            repo_slug: String,
        }

        struct SharedForgeKey;
        impl ServiceKey for SharedForgeKey {
            type Service = SharedForgeContext;
        }

        let services = ServiceRegistry::new();
        assert!(!services.has::<SharedForgeKey>());
        services.provide::<SharedForgeKey>(Rc::new(SharedForgeContext {
            repo_slug: "jarven97/githunk".into(),
        }));
        assert!(services.has::<SharedForgeKey>());
        assert_eq!(
            services.get::<SharedForgeKey>().unwrap().repo_slug,
            "jarven97/githunk"
        );

        let settings = PluginSettingsStore::default();
        settings.set("pet", "quiet", serde_json::json!(true));
        settings.set("forge", "quiet", serde_json::json!(false));
        assert_eq!(settings.get("pet", "quiet"), Some(serde_json::json!(true)));
        assert_eq!(
            settings.get("forge", "quiet"),
            Some(serde_json::json!(false))
        );
        assert_eq!(
            plugin_secret_key("forge", "github.com"),
            "plugin:forge:github.com"
        );
    }

    #[test]
    fn file_icon_registry_caches_and_resolves_json_theme_priorities() {
        let json = r#"{
            "id": "demo-theme",
            "name": "Demo Theme",
            "iconDefinitions": {
                "_file": { "iconPath": "./icons/file.svg" },
                "_folder": { "iconPath": "./icons/folder.svg" },
                "_folder_open": { "iconPath": "./icons/folder-open.svg" },
                "_rust": { "iconPath": "./icons/rust.svg" },
                "_cargo": { "iconPath": "./icons/cargo.svg" },
                "_ci": { "iconPath": "./icons/ci.svg" },
                "_rust_light": { "iconPath": "./icons/rust-light.svg" }
            },
            "file": "_file",
            "folder": "_folder",
            "folderExpanded": "_folder_open",
            "filePaths": { ".github/workflows/ci.yml": "_ci" },
            "fileNames": { "cargo.toml": "_cargo" },
            "fileExtensions": { "rs": "_rust" },
            "light": {
                "fileExtensions": { "rs": "_rust_light" }
            }
        }"#;

        let provider =
            JsonFileIconThemeProvider::from_json("demo-theme", json, "/themes/demo").expect("json");
        let mut registry = FileIconRegistry::new();
        registry.register(Rc::new(provider));

        // 1. Exact relative path beats everything
        let ci = registry.resolve(&FileIconQuery::for_file(".github/workflows/ci.yml"), true);
        assert_eq!(
            ci,
            Some(ResolvedFileIcon::SvgAsset {
                path: "/themes/demo/icons/ci.svg".into(),
                tint: None,
            })
        );

        // 2. Exact filename beats extension
        let cargo = registry.resolve(&FileIconQuery::for_file("crates/app/Cargo.toml"), true);
        assert_eq!(
            cargo,
            Some(ResolvedFileIcon::SvgAsset {
                path: "/themes/demo/icons/cargo.svg".into(),
                tint: None,
            })
        );

        // 3. Extension dark vs light override
        let rs_dark = registry.resolve(&FileIconQuery::for_file("src/main.rs"), true);
        assert_eq!(
            rs_dark,
            Some(ResolvedFileIcon::SvgAsset {
                path: "/themes/demo/icons/rust.svg".into(),
                tint: None,
            })
        );
        let rs_light = registry.resolve(&FileIconQuery::for_file("src/main.rs"), false);
        assert_eq!(
            rs_light,
            Some(ResolvedFileIcon::SvgAsset {
                path: "/themes/demo/icons/rust-light.svg".into(),
                tint: None,
            })
        );

        // 4. Directory collapsed vs expanded + cache invalidation
        let dir_closed = registry.resolve(&FileIconQuery::for_dir("src", false), true);
        assert_eq!(
            dir_closed,
            Some(ResolvedFileIcon::SvgAsset {
                path: "/themes/demo/icons/folder.svg".into(),
                tint: None,
            })
        );
        let dir_open = registry.resolve(&FileIconQuery::for_dir("src", true), true);
        assert_eq!(
            dir_open,
            Some(ResolvedFileIcon::SvgAsset {
                path: "/themes/demo/icons/folder-open.svg".into(),
                tint: None,
            })
        );
        assert!(registry.cache_len() >= 6);
        registry.invalidate_cache();
        assert_eq!(registry.cache_len(), 0);
    }

    #[test]
    fn keybinding_spec_selects_platform_keystroke() {
        let kb = KeybindingSpec::new("cmd-shift-g", KeybindingContext::ActiveRepo)
            .with_non_macos("ctrl-shift-g");
        assert_eq!(kb.effective_keystroke(true), "cmd-shift-g");
        assert_eq!(kb.effective_keystroke(false), "ctrl-shift-g");
    }

    #[test]
    fn event_bus_records_bounded_history_and_typed_command_markers() {
        struct DemoCmd;
        impl CommandMarker for DemoCmd {
            const ID: &'static str = "demo.action";
        }

        let spec = CommandSpec::for_marker::<DemoCmd>(
            "Demo",
            "Run Demo",
            gpui_kit::assets::IconName::Globe,
        )
        .with_default_keybinding(KeybindingSpec::new("cmd-k", KeybindingContext::Global));

        let mut bus = CommandBus::new();
        bus.register(spec);
        assert_eq!(bus.get(DemoCmd::ID).unwrap().label, "Run Demo");
        assert_eq!(bus.keybindings().len(), 1);
        assert_eq!(bus.keybindings()[0].0, DemoCmd::ID);

        let mut event_bus = EventBus::new(16);
        event_bus.record(WorkbenchEvent::Committed {
            origin: RepoOrigin::Local,
            worktree_path: PathBuf::from("/tmp/repo"),
            summary: "feat: microkernel".into(),
        });
        event_bus.record(WorkbenchEvent::Pushed {
            origin: RepoOrigin::Local,
            worktree_path: PathBuf::from("/tmp/repo"),
        });
        assert_eq!(event_bus.recent().len(), 2);
    }

    struct LifecycleSpyPlugin {
        id: &'static str,
        activation: ActivationPolicy,
        events: Rc<std::cell::RefCell<Vec<&'static str>>>,
        unmounted: Rc<std::cell::RefCell<Vec<&'static str>>>,
        dynamic_label: Option<&'static str>,
    }

    impl WorkbenchPlugin for LifecycleSpyPlugin {
        fn id(&self) -> &'static str {
            self.id
        }
        fn display_name(&self) -> String {
            self.id.to_owned()
        }
        fn manifest(&self) -> PluginManifest {
            PluginManifest {
                id: self.id,
                display_name: self.id,
                version: "0.1.0",
                dependencies: &[],
                activation: self.activation,
            }
        }
        fn on_mount(
            &self,
            registrar: &mut PluginRegistrar<'_>,
            _cx: &mut App,
        ) -> Result<(), PluginError> {
            struct SharedCmd;
            impl CommandMarker for SharedCmd {
                const ID: &'static str = "shared.cmd";
            }
            if self.dynamic_label.is_some() {
                registrar.register_command(CommandSpec::for_marker::<SharedCmd>(
                    "Test",
                    "Static Label",
                    gpui_kit::assets::IconName::Globe,
                ));
            }
            Ok(())
        }
        fn on_unmount(&self, _cx: &mut App) {
            self.unmounted.borrow_mut().push(self.id);
        }
        fn on_event(&self, _event: &WorkbenchEvent, _ctx: &PluginContext, _cx: &mut App) {
            self.events.borrow_mut().push(self.id);
        }
        fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
            struct SharedCmd;
            impl CommandMarker for SharedCmd {
                const ID: &'static str = "shared.cmd";
            }
            match self.dynamic_label {
                Some(label) => vec![CommandSpec::for_marker::<SharedCmd>(
                    "Test",
                    label,
                    gpui_kit::assets::IconName::Globe,
                )],
                None => Vec::new(),
            }
        }
    }

    fn dummy_plugin_context(host: &PluginHost) -> PluginContext {
        let router: Rc<dyn BackendRouter> = Rc::new(githunk_backend::CompositeBackendRouter::new(
            RepoOrigin::Local,
        ));
        PluginContext {
            active_repo: None,
            host: std::sync::Arc::new(githunk_platform::NoopAppHost),
            router,
            services: Rc::clone(host.services()),
            settings: Rc::clone(host.settings_store()),
            reviews_dir: PathBuf::from("/tmp/reviews"),
            open_repository: Rc::new(|_, _, _| {}),
            refresh_active_tab: Rc::new(|_| {}),
            notify: Rc::new(|_| {}),
            open_sidebar_view: Rc::new(|_, _, _| {}),
            open_clone_dialog: Rc::new(|_, _, _| {}),
            nav: Rc::new(NoopShellNavigator),
        }
    }

    #[gpui_kit::test]
    fn plugin_lifecycle_enforces_active_events_lazy_activation_and_reverse_unmount(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let unmounted = Rc::new(std::cell::RefCell::new(Vec::new()));

        let mut host = PluginHost::new();
        host.register(Rc::new(LifecycleSpyPlugin {
            id: "p.view",
            activation: ActivationPolicy::OnViewOpen("terminal"),
            events: Rc::clone(&events),
            unmounted: Rc::clone(&unmounted),
            dynamic_label: Some("Dynamic Override"),
        }));
        host.register(Rc::new(LifecycleSpyPlugin {
            id: "p.origin",
            activation: ActivationPolicy::OnOriginKind("remote_web"),
            events: Rc::clone(&events),
            unmounted: Rc::clone(&unmounted),
            dynamic_label: None,
        }));

        // Registered (unmounted) plugins must NOT receive events.
        let ctx = dummy_plugin_context(&host);
        cx.update(|cx| {
            host.emit_event(
                WorkbenchEvent::RepoOpened {
                    origin: RepoOrigin::Local,
                    worktree_path: PathBuf::from("/tmp/a"),
                },
                &ctx,
                cx,
            );
        });
        assert!(events.borrow().is_empty());

        // Mount puts lazy plugins into Mounted state (still inactive).
        cx.update(|cx| {
            host.mount_all(cx).unwrap();
        });
        assert_eq!(host.status("p.view"), Some(&PluginStatus::Mounted));
        assert_eq!(host.status("p.origin"), Some(&PluginStatus::Mounted));

        // Opening the "terminal" view activates p.view.
        host.notify_view_opened("terminal");
        assert_eq!(host.status("p.view"), Some(&PluginStatus::Active));
        assert_eq!(host.status("p.origin"), Some(&PluginStatus::Mounted));

        // Opening a RemoteWeb repo activates p.origin via origin.kind_id().
        cx.update(|cx| {
            host.emit_event(
                WorkbenchEvent::RepoOpened {
                    origin: RepoOrigin::RemoteWeb {
                        endpoint: "remote-web".into(),
                    },
                    worktree_path: PathBuf::from("/tmp/b"),
                },
                &ctx,
                cx,
            );
        });
        assert_eq!(host.status("p.origin"), Some(&PluginStatus::Active));
        assert_eq!(*events.borrow(), vec!["p.view", "p.origin"]);

        // collect_commands overrides static command with dynamic command in O(N).
        let read_ctx = ctx.read();
        let cmds = host.collect_commands(&read_ctx);
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0].label, "Dynamic Override");

        // unmount_all invokes plugins in reverse order.
        cx.update(|cx| {
            host.unmount_all(cx);
        });
        assert_eq!(*unmounted.borrow(), vec!["p.origin", "p.view"]);
        assert_eq!(host.status("p.view"), Some(&PluginStatus::Unmounted));
        assert_eq!(host.status("p.origin"), Some(&PluginStatus::Unmounted));
    }

    #[test]
    fn cli_command_registry_deduplicates_and_resolves_aliases() {
        let mut reg = CliCommandRegistry::new();
        assert!(reg.is_empty());
        reg.register(CliCommandSpec {
            name: "ws",
            aliases: &["workspace"],
            summary: "Old summary",
            usage: "githunk ws [name]",
            examples: &[],
        });
        reg.register(CliCommandSpec {
            name: "ws",
            aliases: &["workspace"],
            summary: "Updated summary",
            usage: "githunk ws [name]",
            examples: &["githunk ws work"],
        });
        assert_eq!(reg.len(), 1);
        assert_eq!(reg.resolve("ws").unwrap().summary, "Updated summary");
        assert_eq!(reg.resolve("workspace").unwrap().name, "ws");
        assert_eq!(reg.canonical_name("workspace"), Some("ws"));
        assert!(reg.resolve("unknown").is_none());
    }

    struct EchoCliPlugin;

    const ECHO_SPECS: &[CliCommandSpec] = &[CliCommandSpec {
        name: "echo",
        aliases: &["ec"],
        summary: "Echo arguments",
        usage: "githunk echo <args...>",
        examples: &["githunk echo hello"],
    }];

    impl WorkbenchPlugin for EchoCliPlugin {
        fn id(&self) -> &'static str {
            "test.echo-cli"
        }
        fn display_name(&self) -> String {
            "Echo CLI".into()
        }
        fn manifest(&self) -> PluginManifest {
            PluginManifest {
                id: self.id(),
                display_name: "Echo CLI",
                version: "0.1.0",
                dependencies: &[],
                activation: ActivationPolicy::OnCliCommand("echo"),
            }
        }
        fn cli_commands(&self) -> &'static [CliCommandSpec] {
            ECHO_SPECS
        }
        fn execute_cli_command(
            &self,
            invocation: &CliInvocation,
            _ctx: PluginContext,
            _window: &mut Window,
            _cx: &mut App,
        ) -> Option<CliOutcome> {
            if invocation.command != "echo" {
                return None;
            }
            if invocation.args.is_empty() {
                return Some(CliOutcome::error("missing argument"));
            }
            Some(CliOutcome::ok_with_stdout(invocation.args.join(" ")))
        }
    }

    #[gpui_kit::test]
    fn plugin_host_dispatches_cli_commands_and_lazily_activates_on_alias(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut host = PluginHost::new();
        host.register(Rc::new(EchoCliPlugin));
        cx.update(|cx| {
            host.mount_all(cx).unwrap();
        });
        assert_eq!(host.cli_commands().len(), 1);
        assert_eq!(host.status("test.echo-cli"), Some(&PluginStatus::Mounted));

        let ctx = dummy_plugin_context(&host);
        let window = cx.add_empty_window();
        let handled = window.update(|window, cx| {
            host.dispatch_cli_command(
                &CliInvocation {
                    command: "ec".into(),
                    args: vec!["hello".into(), "world".into()],
                    cwd: PathBuf::from("/tmp"),
                },
                ctx.clone(),
                window,
                cx,
            )
        });
        assert_eq!(handled, Some(CliOutcome::ok_with_stdout("hello world")));
        assert_eq!(host.status("test.echo-cli"), Some(&PluginStatus::Active));

        let failed = window.update(|window, cx| {
            host.dispatch_cli_command(
                &CliInvocation {
                    command: "echo".into(),
                    args: vec![],
                    cwd: PathBuf::from("/tmp"),
                },
                ctx.clone(),
                window,
                cx,
            )
        });
        assert_eq!(failed, Some(CliOutcome::error("missing argument")));

        let unknown = window.update(|window, cx| {
            host.dispatch_cli_command(
                &CliInvocation {
                    command: "nonexistent".into(),
                    args: vec![],
                    cwd: PathBuf::from("/tmp"),
                },
                ctx,
                window,
                cx,
            )
        });
        assert_eq!(unknown, None);
    }

    type RecordedDiffAction = (String, String, Option<String>);

    struct DiffHookPlugin {
        actions_seen: Rc<std::cell::RefCell<Vec<RecordedDiffAction>>>,
    }

    impl WorkbenchPlugin for DiffHookPlugin {
        fn id(&self) -> &'static str {
            "test.diff-hooks"
        }
        fn display_name(&self) -> String {
            "Diff Hooks".into()
        }
        fn active_diff_popover(
            &self,
            file_path: &str,
            _ctx: &PluginReadContext<'_>,
        ) -> Option<DiffInlinePopoverSpec> {
            (file_path == "src/lib.rs").then(|| DiffInlinePopoverSpec {
                plugin_id: "test.diff-hooks".to_owned(),
                anchor: DiffAnchor {
                    file_path: file_path.to_owned(),
                    side: DiffLineSide::Modified,
                    start_line: 10,
                    end_line: 12,
                },
                popover_key: "review.comment.1".to_owned(),
            })
        }
        fn render_diff_popover(
            &self,
            popover_key: &str,
            _ctx: &PluginReadContext<'_>,
            _window: &mut Window,
            _cx: &mut App,
        ) -> Option<gpui_kit::AnyElement> {
            use gpui_kit::IntoElement as _;
            (popover_key == "review.comment.1").then(|| gpui_kit::div().into_any_element())
        }
        fn on_diff_selection_action(
            &self,
            action_id: &str,
            anchor: &DiffAnchor,
            code_excerpt: Option<&str>,
            _ctx: PluginContext,
            _window: &mut Window,
            _cx: &mut App,
        ) -> bool {
            if action_id != "test.explain" {
                return false;
            }
            self.actions_seen.borrow_mut().push((
                action_id.to_owned(),
                anchor.file_path.clone(),
                code_excerpt.map(str::to_owned),
            ));
            true
        }
    }

    #[gpui_kit::test]
    fn plugin_host_forwards_diff_popover_and_selection_action_hooks(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let seen = Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut host = PluginHost::new();
        host.register(Rc::new(DiffHookPlugin {
            actions_seen: Rc::clone(&seen),
        }));
        cx.update(|cx| {
            host.mount_all(cx).unwrap();
        });

        let ctx = dummy_plugin_context(&host);
        let read_ctx = ctx.read();
        let spec = host
            .active_diff_popover("src/lib.rs", &read_ctx)
            .expect("matching popover");
        assert_eq!(spec.popover_key, "review.comment.1");
        assert!(host.active_diff_popover("other.rs", &read_ctx).is_none());

        let window = cx.add_empty_window();
        let rendered = window.update(|window, cx| {
            let some = host
                .render_diff_popover("review.comment.1", &read_ctx, window, cx)
                .is_some();
            let none = host
                .render_diff_popover("unknown", &read_ctx, window, cx)
                .is_none();
            (some, none)
        });
        assert_eq!(rendered, (true, true));

        let anchor = DiffAnchor {
            file_path: "src/lib.rs".to_owned(),
            side: DiffLineSide::Modified,
            start_line: 3,
            end_line: 5,
        };
        let (handled, unhandled) = window.update(|window, cx| {
            let h = host.dispatch_diff_selection_action(
                "test.explain",
                &anchor,
                Some("let x = 1;"),
                ctx.clone(),
                window,
                cx,
            );
            let u =
                host.dispatch_diff_selection_action("test.other", &anchor, None, ctx, window, cx);
            (h, u)
        });
        assert!(handled);
        assert!(!unhandled);
        assert_eq!(
            *seen.borrow(),
            vec![(
                "test.explain".to_owned(),
                "src/lib.rs".to_owned(),
                Some("let x = 1;".to_owned()),
            )]
        );
    }
}

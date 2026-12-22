mod host;
mod host_hooks;
#[cfg(test)]
mod tests;

pub use self::host::PluginHost;

pub mod cli;
pub mod commands;
pub mod diff_host;
pub mod diff_overlay;
pub mod events;
pub mod extensions;
pub mod file_icon;
pub mod services;
pub mod settings;

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use githunk_backend::{BackendRouter, OriginBackendProvider};
use githunk_core::RepoOrigin;
use githunk_platform::AppHost;
use gpui_kit::{App, Window};
use thiserror::Error;

pub use cli::{
    CliCommandHandler, CliCommandRegistry, CliCommandServiceKey, CliCommandSpec, CliInvocation,
    CliOutcome, NoopShellNavigator, SharedShellNavigator, ShellNavigator, ShellNavigatorKey,
    WorkspaceSummary,
};
pub use commands::{
    CommandBus, CommandHandler, CommandMarker, CommandRegistry, CommandServiceKey, CommandSpec,
    DynamicCommandsFn, KeybindingContext, KeybindingSpec, MenuTarget, PluginShortcutSpec,
    QueryCommandProvider, UiItemContribution, UiSlot, ViewContribution, ViewRenderFn, ViewSlot,
    ViewVisibilityFn,
};
pub use diff_host::{
    ActiveDiffContext, BranchRefInfo, ResolvedRepoInfo, WorkbenchDiffHost, WorkbenchDiffHostKey,
};
pub use diff_overlay::{DiffOverlayLayer, GutterMarkerRenderFn};
pub use events::{
    ActionNotification, ActiveDiffTarget, ActivityDaySummary, ActivitySummarySnapshot, DiffAnchor,
    DiffSide, EventBus, GitOperationKind, NotificationLevel, ProgressSnapshot, TextDecoration,
    WorkbenchEvent, WorkspaceAlertState,
};
pub use extensions::{
    CodeMenuContext, CodeViewExtension, CodeViewExtensionRegistry, CodeViewExtensionServiceKey,
    OriginExtension, OriginExtensionRegistry, OriginExtensionServiceKey, TextDecorationRegistry,
    TextDecorationServiceKey, TextDecorator,
};
pub use file_icon::{FileIconProvider, FileIconQuery, FileIconRegistry, ResolvedFileIcon};
pub use services::{
    ActivitySummaryScope, ActivitySummaryService, ActivitySummaryServiceKey, CloseBlocker,
    CloseGuard, CloseGuardRegistry, CloseGuardScope, CloseGuardServiceKey, ServiceKey,
    ServiceRegistry,
};
pub use settings::{
    LocalizedText, PluginSettingsRead, PluginSettingsScope, PluginSettingsStore,
    PluginSettingsView, SettingFieldKind, SettingFieldSpec, SettingKey, SettingOption,
    SettingsPlacement, SettingsSectionSpec, plugin_secret_key,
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
    pub toggleable: bool,
}

impl PluginManifest {
    pub fn simple(id: &'static str, display_name: &'static str) -> Self {
        Self {
            id,
            display_name,
            version: env!("CARGO_PKG_VERSION"),
            dependencies: &[],
            activation: ActivationPolicy::Startup,
            toggleable: false,
        }
    }

    pub fn with_toggleable(mut self, toggleable: bool) -> Self {
        self.toggleable = toggleable;
        self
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
    #[error("plugin activation failed: {0}")]
    ActivateFailed(String),
}

/// Runtime lifecycle state of a registered plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginStatus {
    Registered,
    Mounted,
    Active,
    Disabled,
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

/// Context-menu metadata supplied to [`WorkbenchPlugin::ui_items`] and
/// [`CommandHandler`] callbacks without requiring plugin-specific host bridges.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginMenuContext {
    /// Target branch name when invoking a `MenuTarget::BranchItem` command.
    pub target_branch: Option<String>,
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
    pub settings: PluginSettingsView,
    pub menu_context: PluginMenuContext,
}

impl<'a> PluginReadContext<'a> {
    pub fn with_settings(&self, settings: PluginSettingsView) -> PluginReadContext<'a> {
        PluginReadContext {
            active_repo: self.active_repo.clone(),
            host: self.host,
            router: self.router,
            services: self.services,
            settings,
            menu_context: self.menu_context.clone(),
        }
    }

    pub fn service<K: ServiceKey>(&self) -> Option<Rc<K::Service>> {
        self.services.get::<K>()
    }

    pub fn setting<K: SettingKey>(&self) -> Option<K::Value> {
        self.settings.get_typed::<K>()
    }
}

/// Controlled execution context supplied to [`CommandHandler`],
/// [`CliCommandHandler`], and [`WorkbenchPlugin::on_event`].
#[allow(clippy::type_complexity)]
#[derive(Clone)]
pub struct PluginContext {
    pub active_repo: Option<ActiveRepoInfo>,
    pub host: Arc<dyn AppHost>,
    pub router: Rc<dyn BackendRouter>,
    pub services: Rc<ServiceRegistry>,
    pub settings: PluginSettingsScope,
    pub open_repository: Rc<dyn Fn(RepoOrigin, PathBuf, &mut App)>,
    pub refresh_active_tab: Rc<dyn Fn(&mut App)>,
    pub notify: Rc<dyn Fn(&mut App)>,
    pub open_sidebar_view: Rc<dyn Fn(&str, &mut Window, &mut App)>,
    pub open_clone_dialog: Rc<dyn Fn(Option<String>, &mut Window, &mut App)>,
    pub nav: Rc<dyn ShellNavigator>,
    pub menu_context: PluginMenuContext,
    /// Optional completion callback for commands executed from the Command
    /// Palette with `async_keep_open = true`. Calling with `Ok(())` closes the
    /// palette; calling with `Err(msg)` keeps the palette open and shows `msg`.
    pub finish_command_palette: Option<Rc<dyn Fn(Result<(), String>, &mut Window, &mut App)>>,
}

impl PluginContext {
    pub fn with_settings(&self, settings: PluginSettingsScope) -> Self {
        let mut next = self.clone();
        next.settings = settings;
        next
    }

    pub fn read(&self) -> PluginReadContext<'_> {
        PluginReadContext {
            active_repo: self.active_repo.clone(),
            host: &self.host,
            router: &self.router,
            services: &self.services,
            settings: self.settings.read_only(),
            menu_context: self.menu_context.clone(),
        }
    }

    pub fn service<K: ServiceKey>(&self) -> Option<Rc<K::Service>> {
        self.services.get::<K>()
    }

    pub fn get_setting(&self, key: &str) -> Option<serde_json::Value> {
        self.settings.get(key)
    }

    pub fn get_setting_typed<K: SettingKey>(&self) -> Option<K::Value> {
        self.settings.get_typed::<K>()
    }

    pub fn set_setting(&self, key: &str, value: serde_json::Value) {
        self.settings.set(key, value);
    }

    pub fn set_setting_typed<K: SettingKey>(
        &self,
        value: &K::Value,
    ) -> Result<(), serde_json::Error> {
        self.settings.set_typed::<K>(value)
    }

    pub fn get_plugin_secret(
        &self,
        key: &str,
    ) -> Result<Option<String>, githunk_platform::PlatformError> {
        self.host
            .get_secret(&plugin_secret_key(self.settings.plugin_id(), key))
    }

    pub fn set_plugin_secret(
        &self,
        key: &str,
        value: &str,
    ) -> Result<(), githunk_platform::PlatformError> {
        self.host
            .set_secret(&plugin_secret_key(self.settings.plugin_id(), key), value)
    }

    pub fn delete_plugin_secret(
        &self,
        key: &str,
    ) -> Result<(), githunk_platform::PlatformError> {
        self.host
            .delete_secret(&plugin_secret_key(self.settings.plugin_id(), key))
    }
}

/// Registrar passed to [`WorkbenchPlugin::on_mount`] allowing a plugin to
/// statically declare commands, keybindings, views, icon providers, settings
/// schemas, CLI subcommands, origin extensions, and cross-plugin services.
pub struct PluginRegistrar<'a> {
    plugin_id: &'static str,
    shortcuts: &'a mut Vec<PluginShortcutSpec>,
    views: &'a mut Vec<ViewContribution>,
    origin_backends: &'a mut Vec<Rc<dyn OriginBackendProvider>>,
    file_icons: &'a mut FileIconRegistry,
    settings_sections: &'a mut Vec<SettingsSectionSpec>,
    settings_store: &'a Rc<PluginSettingsStore>,
    services: &'a Rc<ServiceRegistry>,
}

impl<'a> PluginRegistrar<'a> {
    pub fn plugin_id(&self) -> &'static str {
        self.plugin_id
    }

    pub fn settings(&self) -> PluginSettingsScope {
        self.settings_store.scoped(self.plugin_id)
    }

    pub fn services(&self) -> &Rc<ServiceRegistry> {
        self.services
    }

    /// Registers a static command spec (survives disable; useful for
    /// `ActivationPolicy::OnCommand` wake-up entries or host-handled commands).
    pub fn register_command(&mut self, spec: CommandSpec) {
        if let Some(reg) = self.services.get::<CommandServiceKey>() {
            reg.register_owned(self.plugin_id, spec);
        }
    }

    /// Registers a static command spec together with its O(1) handler
    /// (survives disable, e.g. `pet.wake`).
    pub fn register_command_with_handler(&mut self, spec: CommandSpec, handler: CommandHandler) {
        if let Some(reg) = self.services.get::<CommandServiceKey>() {
            let id = spec.id.clone();
            reg.register_owned(self.plugin_id, spec);
            reg.register_handler(self.plugin_id, id, handler);
        }
    }

    /// Registers a static O(1) handler for `command_id` (survives disable).
    pub fn register_command_handler(
        &mut self,
        command_id: impl Into<String>,
        handler: CommandHandler,
    ) {
        if let Some(reg) = self.services.get::<CommandServiceKey>() {
            reg.register_handler(self.plugin_id, command_id, handler);
        }
    }

    /// Registers a static dynamic-commands provider (survives disable).
    pub fn register_dynamic_commands(&mut self, provider: DynamicCommandsFn) {
        if let Some(reg) = self.services.get::<CommandServiceKey>() {
            reg.register_dynamic_provider(self.plugin_id, provider);
        }
    }

    pub fn register_shortcut(&mut self, spec: PluginShortcutSpec) {
        if let Some(existing) = self
            .shortcuts
            .iter_mut()
            .find(|s| s.command_id == spec.command_id)
        {
            *existing = spec;
        } else {
            self.shortcuts.push(spec);
        }
    }

    /// Registers a static CLI subcommand together with its handler (supports
    /// `--help` discovery and `ActivationPolicy::OnCliCommand` lazy activation).
    pub fn register_cli_command(&mut self, spec: CliCommandSpec, handler: CliCommandHandler) {
        if let Some(reg) = self.services.get::<CliCommandServiceKey>() {
            reg.register(self.plugin_id, spec, handler);
        }
    }

    pub fn register_view(&mut self, view: ViewContribution) {
        if let Some(existing) = self.views.iter_mut().find(|v| v.id == view.id) {
            *existing = view;
        } else {
            self.views.push(view);
        }
    }

    pub fn register_origin_extension(&mut self, ext: Rc<dyn OriginExtension>) {
        if let Some(provider) = ext.origin_backend() {
            self.origin_backends.push(provider);
        }
        if let Some(registry) = self.services.get::<OriginExtensionServiceKey>() {
            registry.register(self.plugin_id, ext);
        }
    }

    pub fn register_file_icon_provider(&mut self, provider: Rc<dyn FileIconProvider>) {
        self.file_icons.register_owned(self.plugin_id, provider);
    }

    pub fn register_settings_section(&mut self, section: SettingsSectionSpec) {
        self.settings_sections.push(section);
    }

    pub fn provide_service<K: ServiceKey>(&mut self, service: Rc<K::Service>) {
        self.services.provide::<K>(service);
    }
}

/// Registrar passed to [`WorkbenchPlugin::on_activate`]. Every command,
/// shortcut, view, file icon provider, extension, and service registered here
/// is tagged with `plugin_id` and automatically reclaimed when the plugin
/// deactivates.
pub struct ActivePluginRegistrar<'a> {
    plugin_id: &'static str,
    shortcuts: &'a mut Vec<PluginShortcutSpec>,
    views: &'a mut Vec<ViewContribution>,
    file_icons: &'a mut FileIconRegistry,
    settings_store: &'a Rc<PluginSettingsStore>,
    services: &'a Rc<ServiceRegistry>,
}

impl<'a> ActivePluginRegistrar<'a> {
    pub fn plugin_id(&self) -> &'static str {
        self.plugin_id
    }

    pub fn settings(&self) -> PluginSettingsScope {
        self.settings_store.scoped(self.plugin_id)
    }

    pub fn services(&self) -> &Rc<ServiceRegistry> {
        self.services
    }

    /// Registers a runtime command spec (reclaimed on deactivate).
    pub fn register_command(&mut self, spec: CommandSpec) {
        if let Some(reg) = self.services.get::<CommandServiceKey>() {
            reg.register_runtime(self.plugin_id, spec);
        }
    }

    /// Registers a runtime command spec together with its O(1) handler
    /// (reclaimed on deactivate).
    pub fn register_command_with_handler(&mut self, spec: CommandSpec, handler: CommandHandler) {
        if let Some(reg) = self.services.get::<CommandServiceKey>() {
            let id = spec.id.clone();
            reg.register_runtime(self.plugin_id, spec);
            reg.register_runtime_handler(self.plugin_id, id, handler);
        }
    }

    /// Registers a runtime O(1) handler for `command_id` (reclaimed on deactivate).
    pub fn register_command_handler(
        &mut self,
        command_id: impl Into<String>,
        handler: CommandHandler,
    ) {
        if let Some(reg) = self.services.get::<CommandServiceKey>() {
            reg.register_runtime_handler(self.plugin_id, command_id, handler);
        }
    }

    /// Registers a runtime dynamic-commands provider (reclaimed on deactivate).
    pub fn register_dynamic_commands(&mut self, provider: DynamicCommandsFn) {
        if let Some(reg) = self.services.get::<CommandServiceKey>() {
            reg.register_runtime_dynamic_provider(self.plugin_id, provider);
        }
    }

    /// Registers a runtime [`QueryCommandProvider`] inside [`CommandRegistry`].
    pub fn register_query_command_provider(&mut self, provider: Rc<dyn QueryCommandProvider>) {
        if let Some(reg) = self.services.get::<CommandServiceKey>() {
            reg.register_query_provider(self.plugin_id, provider);
        }
    }

    /// Registers a runtime CLI subcommand together with its handler (reclaimed on deactivate).
    pub fn register_cli_command(&mut self, spec: CliCommandSpec, handler: CliCommandHandler) {
        if let Some(reg) = self.services.get::<CliCommandServiceKey>() {
            reg.register_runtime(self.plugin_id, spec, handler);
        }
    }

    pub fn register_shortcut(&mut self, spec: PluginShortcutSpec) {
        if let Some(existing) = self
            .shortcuts
            .iter_mut()
            .find(|s| s.command_id == spec.command_id)
        {
            *existing = spec;
        } else {
            self.shortcuts.push(spec);
        }
    }

    pub fn register_view(&mut self, view: ViewContribution) {
        if let Some(existing) = self.views.iter_mut().find(|v| v.id == view.id) {
            *existing = view;
        } else {
            self.views.push(view);
        }
    }

    pub fn register_file_icon_provider(&mut self, provider: Rc<dyn FileIconProvider>) {
        self.file_icons.register_owned(self.plugin_id, provider);
    }

    pub fn register_code_view_extension(&mut self, ext: Rc<dyn CodeViewExtension>) {
        if let Some(registry) = self.services.get::<CodeViewExtensionServiceKey>() {
            registry.register(self.plugin_id, ext);
        }
    }

    /// Registers a runtime [`OriginExtension`] (reclaimed on deactivate).
    ///
    /// Note: backend providers returned by [`OriginExtension::origin_backend`]
    /// are only wired into [`BackendRouter`] when registered during
    /// [`WorkbenchPlugin::on_mount`].
    pub fn register_origin_extension(&mut self, ext: Rc<dyn OriginExtension>) {
        if let Some(registry) = self.services.get::<OriginExtensionServiceKey>() {
            registry.register_runtime(self.plugin_id, ext);
        }
    }

    pub fn register_text_decorator(&mut self, decorator: Rc<dyn TextDecorator>) {
        if let Some(registry) = self.services.get::<TextDecorationServiceKey>() {
            registry.register(self.plugin_id, decorator);
        }
    }

    pub fn provide_service<K: ServiceKey>(&mut self, service: Rc<K::Service>) {
        self.services.provide_owned::<K>(self.plugin_id, service);
    }
}

/// Unified microkernel plugin contract implemented by both built-in modules
/// (Terminal, Pet, Activity, LogPanel, ThemePlugin) and external extensions
/// (Remote-SSH, Forge GitHub/GitLab, AI Review).
pub trait WorkbenchPlugin: 'static {
    fn id(&self) -> &'static str;

    fn display_name(&self) -> String;

    fn manifest(&self) -> PluginManifest {
        PluginManifest::simple(self.id(), self.id())
    }

    /// Static mount hook executed once in dependency topological order.
    ///
    /// Use this for lightweight declarations that must stay visible even when
    /// the plugin is disabled (e.g. settings pages, origin extensions, CLI
    /// subcommands, and wake-up commands).
    fn on_mount(
        &self,
        _registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        Ok(())
    }

    /// Declarative condition checked after settings are loaded (analogous to
    /// Vite's `apply`). Returning `false` keeps the plugin in `Disabled` state
    /// without invoking [`Self::on_activate`].
    fn should_activate(&self, _settings: &PluginSettingsView) -> bool {
        true
    }

    /// Runtime activation hook invoked on startup (when enabled and
    /// [`Self::should_activate`] returns `true`), on lazy trigger, or when the
    /// user re-enables the plugin in settings.
    fn on_activate(
        &self,
        _registrar: &mut ActivePluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        Ok(())
    }

    /// Runtime deactivation hook invoked when the plugin is disabled in
    /// settings or before unmounting at shutdown. Release owned GPUI entities
    /// and subscriptions here; host-registered runtime items are reclaimed
    /// automatically.
    fn on_deactivate(&self, _cx: &mut App) {}

    /// Cleanup hook invoked when the host unmounts plugins.
    fn on_unmount(&self, _cx: &mut App) {}

    /// Synchronizes the plugin's active locale (e.g. `"en"`, `"zh-CN"`).
    /// Called by [`PluginHost::set_locale`] at startup, whenever the user
    /// switches language, and automatically right before mounting a plugin.
    fn set_locale(&self, _locale: &str) {}

    /// React to read-only microkernel events (only invoked while active).
    fn on_event(&self, _event: &WorkbenchEvent, _ctx: &PluginContext, _cx: &mut App) {}

    /// Action items contributed to a [`UiSlot`].
    fn ui_items(&self, _slot: UiSlot, _ctx: &PluginReadContext<'_>) -> Vec<UiItemContribution> {
        Vec::new()
    }
}

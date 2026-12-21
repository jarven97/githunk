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
    CliCommandRegistry, CliCommandSpec, CliInvocation, CliOutcome, NoopShellNavigator,
    SharedShellNavigator, ShellNavigator, ShellNavigatorKey, WorkspaceSummary,
};
pub use commands::{
    CommandBus, CommandMarker, CommandSpec, KeybindingContext, KeybindingSpec, MenuTarget,
    PluginShortcutSpec, UiItemContribution, UiSlot, ViewContribution, ViewRenderFn, ViewSlot,
};
pub use diff_host::{
    ActiveDiffContext, BranchRefInfo, ResolvedRepoInfo, WorkbenchDiffHost, WorkbenchDiffHostKey,
};
pub use diff_overlay::{
    ActiveDiffPopover, DiffAnnotationItem, DiffAnnotationLayer, DiffGutterMarkerKind,
    DiffOverlayRenderer, DiffPopoverMode, build_diff_decorations, build_diff_gutter_markers,
    classify_diff_gutter_marker, diff_popover_header_label, format_diff_line_range_label,
};
pub use events::{
    ActionNotification, ActiveDiffTarget, ActivityDaySummary, ActivitySummarySnapshot, DiffAnchor,
    DiffAnnotationSeverity, DiffGutterAnnotation, DiffInlinePopoverSpec, DiffLineSide, EventBus,
    GitOperationKind, NotificationLevel, ProgressSnapshot, TextDecoration, WorkbenchEvent,
    WorkspaceAlertState,
};
pub use file_icon::{
    FileIconProvider, FileIconQuery, FileIconRegistry, JsonFileIconTheme,
    JsonFileIconThemeOverrides, JsonFileIconThemeProvider, JsonIconDefinition, ResolvedFileIcon,
};
pub use services::{ServiceKey, ServiceRegistry};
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
/// [`WorkbenchPlugin::execute_command`] without requiring plugin-specific host
/// bridges.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginMenuContext {
    /// Target branch name when invoking a `MenuTarget::BranchItem` command.
    pub target_branch: Option<String>,
    /// Human-readable line range label (e.g. `"L12"` or `"L12-L18"`) for a diff/blame context menu.
    pub diff_selection_range_label: Option<String>,
    /// Whether a concrete line/range selection is available for the active code context menu.
    pub diff_selection_available: bool,
    /// Whether the active code view is a merge conflict editor (suppressing normal diff review).
    pub diff_is_conflict: bool,
    /// Whether appending a snippet to an existing review comment is allowed in this surface (false in blame).
    pub allow_append_snippet: bool,
    /// Active diff target when opening a diff/blame context menu.
    pub active_diff_target: Option<ActiveDiffTarget>,
}

/// Scope describing which repository tabs are about to be closed when querying
/// plugins for unsaved draft guards.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginCloseGuardScope {
    pub closing_all: bool,
    pub closing_repo_ids: Vec<String>,
    pub closing_active_tab: bool,
}

/// Unsaved-work counts reported by a plugin during close-guard inspection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PluginCloseGuardReport {
    pub unsaved_draft_count: usize,
    pub unsaved_item_count: usize,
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

/// Controlled execution context supplied to [`WorkbenchPlugin::execute_command`]
/// and [`WorkbenchPlugin::on_event`].
#[allow(clippy::type_complexity)]
#[derive(Clone)]
pub struct PluginContext {
    pub active_repo: Option<ActiveRepoInfo>,
    pub host: Arc<dyn AppHost>,
    pub router: Rc<dyn BackendRouter>,
    pub services: Rc<ServiceRegistry>,
    pub settings: PluginSettingsScope,
    pub reviews_dir: PathBuf,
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
/// schemas, origin backends, and cross-plugin services.
pub struct PluginRegistrar<'a> {
    plugin_id: &'static str,
    commands: &'a mut CommandBus,
    shortcuts: &'a mut Vec<PluginShortcutSpec>,
    cli_commands: &'a mut CliCommandRegistry,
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

    pub fn register_command(&mut self, spec: CommandSpec) {
        self.commands.register_owned(self.plugin_id, spec);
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
/// shortcut, view, file icon provider, and service registered here is tagged
/// with `plugin_id` and automatically reclaimed when the plugin deactivates.
pub struct ActivePluginRegistrar<'a> {
    plugin_id: &'static str,
    commands: &'a mut CommandBus,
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

    pub fn register_command(&mut self, spec: CommandSpec) {
        self.commands.register_runtime(self.plugin_id, spec);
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
        self.views.push(view);
    }

    pub fn register_file_icon_provider(&mut self, provider: Rc<dyn FileIconProvider>) {
        self.file_icons.register_owned(self.plugin_id, provider);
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
    /// the plugin is disabled (e.g. settings pages and wake-up commands).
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

    /// Optional repository origin backend automatically registered into the
    /// shell's [`BackendRouter`].
    fn origin_backend(&self) -> Option<Rc<dyn OriginBackendProvider>> {
        None
    }

    /// Optional SVG icon asset path and tooltip rendered in repository tabs for
    /// a plugin-provided [`githunk_core::RepoOrigin`] (replacing the
    /// generic origin text badge).
    fn origin_tab_icon(
        &self,
        _origin: &githunk_core::RepoOrigin,
    ) -> Option<(String, Option<String>)> {
        None
    }

    /// Optional default workspace group `(name, color)` for repositories opened
    /// with a plugin-provided [`githunk_core::RepoOrigin`].
    fn origin_default_workspace(
        &self,
        _origin: &githunk_core::RepoOrigin,
        _settings: &PluginSettingsView,
    ) -> Option<(String, githunk_core::workspace::WorkspaceColor)> {
        None
    }

    /// Optional human-readable display path (for example a canonical HTTPS URL)
    /// rendered in the Hub for a plugin-provided [`githunk_core::RepoOrigin`].
    fn origin_display_path(&self, _origin: &githunk_core::RepoOrigin) -> Option<String> {
        None
    }

    /// Dynamic commands evaluated against the current read-only snapshot.
    fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        Vec::new()
    }

    /// Dynamic commands synthesized in response to the user's live Command
    /// Palette query string (e.g. opening a pasted GitHub/GitLab repository URL).
    fn query_commands(&self, _query: &str, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        Vec::new()
    }

    /// Returns whether a plugin-contributed view (`view_id`) should currently
    /// be visible for the given read context. Defaults to `true`.
    fn is_view_visible(&self, _view_id: &str, _ctx: &PluginReadContext<'_>) -> bool {
        true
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

    /// Synchronizes any window-bound UI inputs or pending overlay jumps once
    /// per workbench render frame (only invoked while active).
    fn sync_render_frame(&self, _window: &mut Window, _cx: &mut App) {}

    /// Returns `true` when this plugin currently displays a modal/inline code
    /// overlay that should suspend keyboard line-cursor navigation.
    fn blocks_code_cursor_navigation(&self, _cx: &App) -> bool {
        false
    }

    /// Dismisses any active inline overlay owned by this plugin (e.g. on Escape).
    /// Returns `true` if an overlay was dismissed and the key should be consumed.
    fn dismiss_overlay(&self, _cx: &mut App) -> bool {
        false
    }

    /// Reports unsaved draft/item counts owned by this plugin for the given
    /// tab-close scope so the workbench can prompt before closing.
    fn check_close_guard(
        &self,
        _scope: &PluginCloseGuardScope,
        _cx: &App,
    ) -> PluginCloseGuardReport {
        PluginCloseGuardReport::default()
    }

    /// Discards unsaved drafts/items owned by this plugin after the user
    /// confirms closing the tabs in `scope`.
    fn on_close_guard_discarded(&self, _scope: &PluginCloseGuardScope, _cx: &mut App) {}
}

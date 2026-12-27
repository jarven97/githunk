mod host;
mod host_hooks;
#[cfg(test)]
mod tests;

pub use self::host::PluginHost;

pub mod assets;
pub mod author_identity;
pub mod cli;
pub mod commands;
pub mod diff_host;
pub mod diff_overlay;
pub mod diff_renderer;
pub mod events;
pub mod export_preview;
pub mod extensions;
pub mod file_icon;
pub mod git_http_auth;
pub mod handle;
pub mod remote_web_url;
pub mod services;
pub mod settings;
pub mod window_overlay;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use githunk_backend::{BackendRouter, OriginBackendProvider};
use githunk_core::RepoOrigin;
use githunk_platform::AppHost;
use gpui_kit::{App, Window};
use thiserror::Error;

pub use assets::{list_extra_icons, load_extra_icon, register_extra_icon};
pub use author_identity::{
    AuthorIdentityNotifyCallback, AuthorIdentityProvider, AuthorIdentityServiceKey,
    ResolvedAuthorIdentity,
};
pub use cli::{
    CenterViewRenderFn, CliCommandHandler, CliCommandRegistry, CliCommandServiceKey,
    CliCommandSpec, CliInvocation, CliOutcome, NoopShellNavigator, SharedShellNavigator,
    ShellNavigator, ShellNavigatorKey, WorkspaceSummary,
};
pub use commands::{
    CommandMarker, CommandProvider, CommandRegistry, CommandServiceKey, CommandSpec,
    KeybindingContext, KeybindingSpec, MenuTarget, PluginShortcutSpec, UiItemContribution, UiSlot,
    ViewActivateFn, ViewContribution, ViewHeaderParts, ViewHeaderRenderFn, ViewPaneParts,
    ViewPaneRenderFn, ViewRenderFn, ViewSlot, ViewVisibilityFn,
};
pub use diff_host::{
    ActiveDiffContext, BranchRefInfo, DiffViewPreferences, ResolvedRepoInfo, WorkbenchDiffHost,
    WorkbenchDiffHostKey,
};
pub use diff_overlay::{
    DiffDecoration, DiffGutterLane, DiffOverlayLayer, DiffSpanHighlight, FileHeaderActionRenderFn,
    GutterLaneRenderFn, GutterMarkerRenderFn, InlineWidgetRenderFn, LineTrailingRenderFn,
};
pub use diff_renderer::{DiffRendererRegistryService, DiffRendererRegistryServiceKey};
pub use events::{
    ActionNotification, ActiveDiffTarget, ActivityDaySummary, ActivitySummarySnapshot, DiffAnchor,
    DiffSide, EventBus, GitOperationKind, NotificationLevel, ProgressSnapshot, TextDecoration,
    WorkbenchEvent, WorkspaceAlertState,
};
pub use export_preview::{
    ExportResultCallback, MarkdownPreviewLabels, export_file_bytes_to_dir_or_prompt,
    export_file_bytes_with_host, export_file_bytes_with_host_cb,
    extract_code_excerpt_from_full_patch, extract_code_excerpt_from_rows,
    extract_code_excerpt_from_source_lines, open_markdown_preview_dialog,
    open_markdown_preview_dialog_with_dir, resolve_unique_export_path,
};
pub use extensions::{
    CodeMenuContext, CodeViewExtension, CodeViewExtensionRegistry, CodeViewExtensionServiceKey,
    OriginExtension, OriginExtensionRegistry, OriginExtensionServiceKey, TextDecorationRegistry,
    TextDecorationServiceKey, TextDecorator,
};
pub use file_icon::{FileIconProvider, FileIconQuery, FileIconRegistry, ResolvedFileIcon};
pub use git_http_auth::{
    BlockedBoundRemoteAuth, BlockedBoundRemoteAuthReason, BoundRemoteAuthResolution,
    CommitEmailMismatchHint, GitHttpAuthProvider, GitHttpAuthServiceKey, RemoteAccountBadge,
    ResolvedGitHttpAuth,
};
pub use githunk_diff::{
    DiffInlineSlotAnchor, DiffInlineSlotTarget, DiffLinePosition, DiffLineRange, DiffMode,
    DiffTextPosition,
};
pub use handle::PluginHandle;
pub use remote_web_url::{RemoteWebUrlProvider, RemoteWebUrlServiceKey};
pub use services::{
    ActivitySummaryScope, ActivitySummaryService, ActivitySummaryServiceKey, CloseBlocker,
    CloseGuard, CloseGuardBackgroundTask, CloseGuardRegistry, CloseGuardScope,
    CloseGuardServiceKey, HostWorkspaceCatalog, HostWorkspaceCatalogKey, ServiceKey,
    ServiceRegistry, ServiceRegistryView, WorkspaceRepoSources,
};
pub use settings::{
    LocalizedText, PluginSettingsRead, PluginSettingsScope, PluginSettingsStore,
    PluginSettingsView, SettingFieldKind, SettingFieldSpec, SettingKey, SettingOption,
    SettingsPlacement, SettingsSectionSpec, plugin_secret_key,
};
pub use window_overlay::{
    WindowOverlay, WindowOverlayActiveCallback, WindowOverlayHost, WindowOverlayHostKey,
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
#[derive(Clone, Debug, Error)]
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
    pub repo_context: Option<githunk_core::RepoContext>,
    pub worktree_paths: Vec<PathBuf>,
}

impl ActiveRepoInfo {
    /// Returns deduplicated worktree/repository directories associated with
    /// the active repository tab, always including `worktree_path`.
    pub fn all_worktree_paths(&self) -> Vec<PathBuf> {
        let mut dirs = Vec::with_capacity(self.worktree_paths.len().max(1));
        if !self.worktree_paths.is_empty() {
            for path in &self.worktree_paths {
                if !dirs.contains(path) {
                    dirs.push(path.clone());
                }
            }
        }
        if !dirs.contains(&self.worktree_path) {
            dirs.insert(0, self.worktree_path.clone());
        }
        dirs
    }
}

/// Context-menu metadata supplied to [`WorkbenchPlugin::ui_items`] and
/// [`CommandProvider::execute`] without requiring plugin-specific host bridges.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginMenuContext {
    /// Target branch name when invoking a `MenuTarget::BranchItem` command.
    pub target_branch: Option<String>,
    /// Target commit author email when invoking a `MenuTarget::Commit` command.
    pub target_commit_author_email: Option<String>,
    /// Target commit author name when invoking a `MenuTarget::Commit` command.
    pub target_commit_author_name: Option<String>,
    /// Target workspace ID when invoking a `MenuTarget::WorkspaceItem` command.
    pub target_workspace_id: Option<String>,
}

/// Read-only context supplied to plugins during render/snapshot collection.
///
/// Strictly immutable and side-effect-free to prevent GPUI re-entrant borrow
/// panics during `render()`.
pub struct PluginReadContext<'a> {
    pub active_repo: Option<ActiveRepoInfo>,
    pub host: &'a Arc<dyn AppHost>,
    pub router: &'a Rc<dyn BackendRouter>,
    pub services: ServiceRegistryView,
    pub settings: PluginSettingsView,
    pub menu_context: PluginMenuContext,
}

impl<'a> PluginReadContext<'a> {
    pub fn with_settings(&self, settings: PluginSettingsView) -> PluginReadContext<'a> {
        PluginReadContext {
            active_repo: self.active_repo.clone(),
            host: self.host,
            router: self.router,
            services: self.services.clone(),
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

/// Controlled execution context supplied to [`CommandProvider::execute`],
/// [`CliCommandHandler`], and [`WorkbenchPlugin::on_event`].
#[allow(clippy::type_complexity)]
#[derive(Clone)]
pub struct PluginContext {
    pub active_repo: Option<ActiveRepoInfo>,
    pub host: Arc<dyn AppHost>,
    pub router: Rc<dyn BackendRouter>,
    pub services: ServiceRegistryView,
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
            services: self.services.clone(),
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

    pub fn delete_plugin_secret(&self, key: &str) -> Result<(), githunk_platform::PlatformError> {
        self.host
            .delete_secret(&plugin_secret_key(self.settings.plugin_id(), key))
    }
}

fn register_owned_shortcut(
    plugin_id: &'static str,
    shortcuts: &mut Vec<PluginShortcutSpec>,
    mut spec: PluginShortcutSpec,
) -> Option<PluginShortcutSpec> {
    spec.plugin_id = plugin_id;
    if let Some(existing) = shortcuts
        .iter_mut()
        .find(|s| s.command_id == spec.command_id)
    {
        if existing.plugin_id != plugin_id {
            log::warn!(
                "plugin '{plugin_id}' attempted to overwrite shortcut '{}' owned by '{}'",
                spec.command_id,
                existing.plugin_id
            );
            return None;
        }
        return Some(std::mem::replace(existing, spec));
    }
    shortcuts.push(spec);
    None
}

fn register_owned_view(
    plugin_id: &'static str,
    views: &mut Vec<ViewContribution>,
    mut view: ViewContribution,
) -> Option<ViewContribution> {
    view.plugin_id = plugin_id;
    if let ViewSlot::SettingsPageHeader { page_id } = view.slot
        && page_id != plugin_id
    {
        log::warn!(
            "plugin '{plugin_id}' registered SettingsPageHeader for foreign page_id '{page_id}'; normalizing to '{plugin_id}'"
        );
        view.slot = ViewSlot::SettingsPageHeader { page_id: plugin_id };
    }
    if let Some(existing) = views.iter_mut().find(|v| v.id == view.id) {
        if existing.plugin_id != plugin_id {
            log::warn!(
                "plugin '{plugin_id}' attempted to overwrite view '{}' owned by '{}'",
                view.id,
                existing.plugin_id
            );
            return None;
        }
        return Some(std::mem::replace(existing, view));
    }
    views.push(view);
    None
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

    /// Returns a cycle-safe, mount-scoped [`PluginHandle`] locked to this plugin.
    pub fn handle(&self) -> PluginHandle {
        PluginHandle::new_mount(self.plugin_id, self.services, self.settings())
    }

    pub fn settings(&self) -> PluginSettingsScope {
        self.settings_store.scoped(self.plugin_id)
    }

    pub fn services(&self) -> ServiceRegistryView {
        self.services.read_view()
    }

    /// Registers a static [`CommandProvider`] (survives disable; useful for
    /// wake-up commands such as `pet.wake` and `ActivationPolicy::OnCommand`).
    pub fn register_command_provider(&mut self, provider: Rc<dyn CommandProvider>) {
        if let Some(reg) = self.services.get::<CommandServiceKey>() {
            reg.register_static_provider(self.plugin_id, provider);
        }
    }

    pub fn register_shortcut(&mut self, spec: PluginShortcutSpec) {
        let _ = register_owned_shortcut(self.plugin_id, self.shortcuts, spec);
    }

    /// Registers a static CLI subcommand together with its handler (supports
    /// `--help` discovery and `ActivationPolicy::OnCliCommand` lazy activation).
    pub fn register_cli_command(&mut self, spec: CliCommandSpec, handler: CliCommandHandler) {
        if let Some(reg) = self.services.get::<CliCommandServiceKey>() {
            reg.register(self.plugin_id, spec, handler);
        }
    }

    pub fn register_view(&mut self, view: ViewContribution) {
        let _ = register_owned_view(self.plugin_id, self.views, view);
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
        self.file_icons
            .register_static_owned(self.plugin_id, provider);
    }

    pub fn register_settings_section(&mut self, mut section: SettingsSectionSpec) {
        section.plugin_id = self.plugin_id;
        if let SettingsPlacement::Page { ref mut id, .. } = section.placement
            && id != self.plugin_id
        {
            log::warn!(
                "plugin '{}' registered SettingsPlacement::Page with foreign id '{}'; normalizing to '{}'",
                self.plugin_id,
                id,
                self.plugin_id
            );
            *id = self.plugin_id.to_owned();
        }
        if let Some(existing) = self.settings_sections.iter_mut().find(|s| {
            s.plugin_id == section.plugin_id
                && s.placement == section.placement
                && s.title == section.title
        }) {
            *existing = section;
        } else {
            self.settings_sections.push(section);
        }
    }

    pub fn register_close_guard(&mut self, guard: Rc<dyn CloseGuard>) {
        if let Some(reg) = self.services.get::<CloseGuardServiceKey>() {
            reg.register(self.plugin_id, guard);
        }
    }

    pub fn provide_service<K: ServiceKey>(&mut self, service: Rc<K::Service>) {
        self.services.provide_owned::<K>(self.plugin_id, service);
    }
}

/// Registrar passed to [`WorkbenchPlugin::on_activate`]. Every command
/// provider, shortcut, view, file icon provider, extension, and service
/// registered here is tagged with `plugin_id` and automatically reclaimed when
/// the plugin deactivates.
pub struct ActivePluginRegistrar<'a> {
    plugin_id: &'static str,
    shortcuts: &'a mut Vec<PluginShortcutSpec>,
    runtime_shortcut_ids: &'a mut std::collections::HashSet<String>,
    overwritten_static_shortcuts:
        &'a mut std::collections::HashMap<(&'static str, String), PluginShortcutSpec>,
    views: &'a mut Vec<ViewContribution>,
    runtime_view_ids: &'a mut std::collections::HashSet<&'static str>,
    overwritten_static_views:
        &'a mut std::collections::HashMap<(&'static str, &'static str), ViewContribution>,
    file_icons: &'a mut FileIconRegistry,
    settings_store: &'a Rc<PluginSettingsStore>,
    services: &'a Rc<ServiceRegistry>,
    active_token: Rc<Cell<bool>>,
}

impl<'a> ActivePluginRegistrar<'a> {
    pub fn plugin_id(&self) -> &'static str {
        self.plugin_id
    }

    /// Returns a cycle-safe, activation-scoped [`PluginHandle`] whose token is
    /// automatically invalidated when this plugin deactivates (or fails to activate).
    pub fn handle(&self) -> PluginHandle {
        PluginHandle::new_active(
            self.plugin_id,
            self.services,
            self.settings(),
            Rc::clone(&self.active_token),
        )
    }

    pub fn settings(&self) -> PluginSettingsScope {
        self.settings_store.scoped(self.plugin_id)
    }

    pub fn services(&self) -> ServiceRegistryView {
        self.services.read_view()
    }

    /// Registers a runtime [`CommandProvider`] (automatically reclaimed on deactivate).
    pub fn register_command_provider(&mut self, provider: Rc<dyn CommandProvider>) {
        if let Some(reg) = self.services.get::<CommandServiceKey>() {
            reg.register_runtime_provider(self.plugin_id, provider);
        }
    }

    /// Registers a runtime CLI subcommand together with its handler (reclaimed on deactivate).
    pub fn register_cli_command(&mut self, spec: CliCommandSpec, handler: CliCommandHandler) {
        if let Some(reg) = self.services.get::<CliCommandServiceKey>() {
            reg.register_runtime(self.plugin_id, spec, handler);
        }
    }

    pub fn register_shortcut(&mut self, spec: PluginShortcutSpec) {
        let cmd_id = spec.command_id.clone();
        match register_owned_shortcut(self.plugin_id, self.shortcuts, spec) {
            Some(previous) => {
                if previous.plugin_id == self.plugin_id
                    && !self.runtime_shortcut_ids.contains(&cmd_id)
                {
                    self.overwritten_static_shortcuts
                        .entry((self.plugin_id, cmd_id))
                        .or_insert(previous);
                }
            }
            None => {
                if self
                    .shortcuts
                    .iter()
                    .any(|s| s.plugin_id == self.plugin_id && s.command_id == cmd_id)
                {
                    self.runtime_shortcut_ids.insert(cmd_id);
                }
            }
        }
    }

    pub fn register_view(&mut self, view: ViewContribution) {
        let view_id = view.id;
        match register_owned_view(self.plugin_id, self.views, view) {
            Some(previous) => {
                if previous.plugin_id == self.plugin_id && !self.runtime_view_ids.contains(view_id)
                {
                    self.overwritten_static_views
                        .entry((self.plugin_id, view_id))
                        .or_insert(previous);
                }
            }
            None => {
                if self
                    .views
                    .iter()
                    .any(|v| v.plugin_id == self.plugin_id && v.id == view_id)
                {
                    self.runtime_view_ids.insert(view_id);
                }
            }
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

    pub fn register_diff_renderer(&mut self, renderer: Arc<dyn githunk_diff::DiffRenderer>) {
        if let Some(registry) = self.services.get::<DiffRendererRegistryServiceKey>() {
            registry.register(self.plugin_id, renderer);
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

    pub fn register_close_guard(&mut self, guard: Rc<dyn CloseGuard>) {
        if let Some(reg) = self.services.get::<CloseGuardServiceKey>() {
            reg.register(self.plugin_id, guard);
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

    /// Static CLI subcommands contributed by this plugin, readable before
    /// GPUI initialization so `--help` and subcommand parsing stay instant.
    fn static_cli_commands(&self) -> &'static [CliCommandSpec] {
        &[]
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

    /// Refreshes any live GPUI views/inputs owned by the plugin after a locale
    /// change (for example, updating localized input placeholders).
    fn on_locale_changed(&self, _locale: &str, _window: &mut Window, _cx: &mut App) {}

    /// Evicts any idle hidden views owned by the plugin during the host's
    /// periodic idle sweep, returning the number of views evicted.
    fn evict_idle_views(&self, _now: web_time::Instant, _cx: &mut App) -> usize {
        0
    }

    /// Returns whether this plugin's standalone page currently has a
    /// collapsible sidebar (`Some(collapsed)`), or `None` if the page does not
    /// expose a status-bar sidebar toggle.
    fn page_sidebar_collapsed(&self, _cx: &App) -> Option<bool> {
        None
    }

    /// Toggles the collapsible sidebar on this plugin's standalone page.
    /// Returns `true` if handled.
    fn toggle_page_sidebar(&self, _window: &mut Window, _cx: &mut App) -> bool {
        false
    }

    /// React to read-only microkernel events (only invoked while active).
    fn on_event(&self, _event: &WorkbenchEvent, _ctx: &PluginContext, _cx: &mut App) {}

    /// Action items contributed to a [`UiSlot`].
    fn ui_items(&self, _slot: UiSlot, _ctx: &PluginReadContext<'_>) -> Vec<UiItemContribution> {
        Vec::new()
    }
}

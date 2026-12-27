//! Microkernel plugin host bridge for `githunk-workbench`.
//!
//! All plugin traits and registries live in the lightweight, zero-business-logic
//! [`githunk_plugin_api`] crate so plugins never need to depend on
//! `githunk-workbench`.

pub use githunk_plugin_api::{
    ActivationPolicy, ActiveDiffTarget, ActiveRepoInfo, ActivitySummaryScope,
    ActivitySummaryService, ActivitySummaryServiceKey, CliCommandHandler, CliCommandRegistry,
    CliCommandServiceKey, CliCommandSpec, CliInvocation, CliOutcome, CloseBlocker, CloseGuard,
    CloseGuardBackgroundTask, CloseGuardRegistry, CloseGuardScope, CloseGuardServiceKey,
    CodeMenuContext, CodeViewExtension, CodeViewExtensionRegistry, CodeViewExtensionServiceKey,
    CommandBus, CommandMarker, CommandProvider, CommandRegistry, CommandServiceKey, CommandSpec,
    DiffAnchor, DiffOverlayLayer, DiffSide, EventBus, FileIconProvider, FileIconQuery,
    FileIconRegistry, GutterMarkerRenderFn, KeybindingContext, KeybindingSpec, LocalizedText,
    MenuTarget, NoopShellNavigator, OriginExtension, OriginExtensionRegistry,
    OriginExtensionServiceKey, PluginContext, PluginError, PluginHandle, PluginHost,
    PluginManifest, PluginMenuContext, PluginReadContext, PluginRegistrar, PluginSettingsRead,
    PluginSettingsScope, PluginSettingsStore, PluginSettingsView, PluginShortcutSpec, PluginStatus,
    ResolvedFileIcon, ServiceKey, ServiceRegistry, SettingFieldKind, SettingFieldSpec, SettingKey,
    SettingOption, SettingsPlacement, SettingsSectionSpec, ShellNavigator, TextDecoration,
    TextDecorationRegistry, TextDecorationServiceKey, TextDecorator, UiItemContribution, UiSlot,
    ViewActivateFn, ViewContribution, ViewRenderFn, ViewSlot, ViewVisibilityFn, WindowOverlay,
    WindowOverlayActiveCallback, WindowOverlayHost, WindowOverlayHostKey, WorkbenchDiffHost,
    WorkbenchDiffHostKey, WorkbenchEvent, WorkbenchPlugin, WorkspaceSummary, plugin_secret_key,
};

use githunk_ui::ui::{PluginActionItem, PluginCommandItem};

/// Compatibility alias pointing at the v2 microkernel [`PluginHost`].
pub type PluginRegistry = PluginHost;

/// Converts a [`CommandSpec`] from `githunk-plugin-api` into a UI Command
/// Palette entry.
pub fn command_spec_to_palette_item(
    spec: CommandSpec,
    shortcut: Option<gpui_kit::SharedString>,
) -> PluginCommandItem {
    PluginCommandItem {
        id: spec.id,
        category: spec.category,
        label: spec.label,
        detail: spec.detail,
        icon: spec.icon,
        icon_path: spec.icon_path,
        keywords: spec.keywords,
        disabled: spec.disabled,
        shortcut,
        mru_key: spec.mru_key,
        async_keep_open: spec.async_keep_open,
    }
}

/// Converts a [`UiItemContribution`] from `githunk-plugin-api` into a UI slot
/// button item.
pub fn ui_item_to_action_item(item: UiItemContribution) -> PluginActionItem {
    PluginActionItem {
        id: item.id,
        label: item.label,
        icon: item.icon,
        icon_path: item.icon_path,
    }
}

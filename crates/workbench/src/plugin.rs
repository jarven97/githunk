//! Microkernel plugin host bridge for `githunk-workbench`.
//!
//! All plugin traits and registries live in the lightweight, zero-business-logic
//! [`githunk_plugin_api`] crate so plugins never need to depend on
//! `githunk-workbench`.

pub use githunk_plugin_api::{
    ActivationPolicy, ActiveDiffTarget, ActiveRepoInfo, CliCommandRegistry, CliCommandSpec,
    CliInvocation, CliOutcome, CommandBus, CommandMarker, CommandSpec, DiffAnchor,
    DiffAnnotationSeverity, DiffGutterAnnotation, DiffInlinePopoverSpec, DiffLineSide, EventBus,
    FileIconProvider, FileIconQuery, FileIconRegistry, JsonFileIconTheme,
    JsonFileIconThemeOverrides, JsonFileIconThemeProvider, JsonIconDefinition, KeybindingContext,
    KeybindingSpec, LocalizedText, MenuTarget, NoopShellNavigator, PluginCloseGuardReport,
    PluginCloseGuardScope, PluginContext, PluginError, PluginHost, PluginManifest,
    PluginMenuContext, PluginReadContext, PluginRegistrar, PluginSettingsRead,
    PluginSettingsScope, PluginSettingsStore, PluginSettingsView, PluginShortcutSpec, PluginStatus,
    ResolvedFileIcon, ReviewVerdictKind, ServiceKey, ServiceRegistry, SettingFieldKind,
    SettingFieldSpec, SettingKey, SettingOption, SettingsPlacement, SettingsSectionSpec,
    ShellNavigator, TextDecoration, UiItemContribution, UiSlot, ViewContribution, ViewRenderFn,
    ViewSlot, WorkbenchDiffHost, WorkbenchDiffHostKey, WorkbenchEvent, WorkbenchPlugin,
    WorkspaceSummary, plugin_secret_key,
};

use githunk_ui::ui::{PluginActionItem, PluginCommandItem};

/// Compatibility alias pointing at the v2 microkernel [`PluginHost`].
pub type PluginRegistry = PluginHost;

/// Converts a [`CommandSpec`] from `githunk-plugin-api` into a UI Command
/// Palette entry.
pub fn command_spec_to_palette_item(spec: CommandSpec) -> PluginCommandItem {
    PluginCommandItem {
        id: spec.id,
        category: spec.category,
        label: spec.label,
        detail: spec.detail,
        icon: spec.icon,
        icon_path: spec.icon_path,
        keywords: spec.keywords,
        disabled: spec.disabled,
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

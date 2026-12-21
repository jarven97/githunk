//! File Tree Icon plugin integration (`BuiltinFileIconProvider`,
//! `BuiltinIconPackPlugin`, GPUI global registry handle, and cached rendering).

use std::path::Path;
use std::rc::Rc;

use githunk_plugin_api::{
    ActivationPolicy, ActivePluginRegistrar, FileIconProvider, FileIconQuery, FileIconRegistry,
    PluginError, PluginManifest, ResolvedFileIcon, WorkbenchPlugin,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Global, svg};

use crate::language_icons::file_icon_for_path;

/// Built-in [`FileIconProvider`] wrapping GitHunk's zero-I/O language and file
/// type icon recognizer (`file_icon_for_path`).
#[derive(Debug, Default)]
pub struct BuiltinFileIconProvider;

impl BuiltinFileIconProvider {
    pub const ID: &'static str = "icons.builtin";
}

impl FileIconProvider for BuiltinFileIconProvider {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn display_name(&self) -> &str {
        "GitHunk Built-in Icons"
    }

    fn resolve(&self, query: &FileIconQuery<'_>, _is_dark: bool) -> Option<ResolvedFileIcon> {
        if query.is_dir {
            let icon = if query.is_expanded {
                IconName::FolderOpen
            } else {
                IconName::FolderClosed
            };
            return Some(ResolvedFileIcon::Builtin { icon, color: None });
        }

        let path = Path::new(query.rel_path);
        let spec = file_icon_for_path(path);
        Some(ResolvedFileIcon::Builtin {
            icon: spec.icon,
            color: None,
        })
    }
}

/// Built-in [`WorkbenchPlugin`] managing file icon themes (built-in icon pack
/// plus optional extra [`FileIconProvider`] themes). Disabling it cleanly
/// unregisters its providers and lets the host fall back to its minimal
/// built-in icon renderer.
#[derive(Default)]
pub struct ThemePlugin {
    extra_providers: Vec<Rc<dyn FileIconProvider>>,
}

impl ThemePlugin {
    pub const ID: &'static str = "theme";

    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_icon_provider(mut self, provider: Rc<dyn FileIconProvider>) -> Self {
        self.extra_providers.push(provider);
        self
    }
}

/// Backward-compatible alias for [`ThemePlugin`].
pub type BuiltinIconPackPlugin = ThemePlugin;

impl WorkbenchPlugin for ThemePlugin {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn display_name(&self) -> String {
        "Themes & Icons".to_owned()
    }

    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: Self::ID,
            display_name: "Themes & Icons",
            version: env!("CARGO_PKG_VERSION"),
            dependencies: &[],
            activation: ActivationPolicy::Startup,
            toggleable: true,
        }
    }

    fn on_activate(
        &self,
        registrar: &mut ActivePluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        registrar.register_file_icon_provider(Rc::new(BuiltinFileIconProvider));
        for provider in &self.extra_providers {
            registrar.register_file_icon_provider(Rc::clone(provider));
        }
        Ok(())
    }
}

/// GPUI global holding the active [`FileIconRegistry`] synced from
/// `PluginHost` so hot-path file tree rendering can resolve plugin icons with
/// caching without threading extra props through every tree component.
#[derive(Clone)]
pub struct FileIconRegistryGlobal {
    pub registry: Rc<FileIconRegistry>,
}

impl Global for FileIconRegistryGlobal {}

/// Installs or replaces the active [`FileIconRegistry`] in GPUI's global state.
pub fn set_global_file_icon_registry(registry: Rc<FileIconRegistry>, cx: &mut App) {
    cx.set_global(FileIconRegistryGlobal { registry });
}

/// Renders a file or folder icon using the active [`FileIconRegistry`] if
/// installed, falling back seamlessly to [`file_icon_for_path`] and built-in
/// folder icons.
pub fn render_tree_item_icon(
    path: Option<&Path>,
    is_folder: bool,
    is_expanded: bool,
    colors: ThemeColor,
    is_dark: bool,
    cx: &App,
) -> AnyElement {
    let fallback_color = if is_folder {
        colors.muted_foreground
    } else if let Some(p) = path {
        file_icon_for_path(p).accent.color(colors)
    } else {
        colors.foreground
    };

    if let Some(global) = cx.try_global::<FileIconRegistryGlobal>()
        && let Some(p) = path
    {
        let rel_str = p.to_string_lossy();
        let file_name = p
            .file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_else(|| rel_str.clone());
        let ext = p.extension().map(|e| e.to_string_lossy());
        let query = FileIconQuery {
            rel_path: rel_str.as_ref(),
            file_name: file_name.as_ref(),
            extension: ext.as_deref(),
            is_dir: is_folder,
            is_expanded,
            is_symlink: false,
            is_submodule: false,
        };
        if let Some(resolved) = global.registry.resolve(&query, is_dark) {
            return match resolved {
                ResolvedFileIcon::Builtin { icon, color } => Icon::new(icon)
                    .size_4()
                    .text_color(color.unwrap_or(fallback_color))
                    .into_any_element(),
                ResolvedFileIcon::SvgAsset {
                    path: svg_path,
                    tint,
                } => svg()
                    .path(svg_path)
                    .size_4()
                    .text_color(tint.unwrap_or(fallback_color))
                    .into_any_element(),
            };
        }
    }

    if is_folder {
        Icon::new(if is_expanded {
            IconName::FolderOpen
        } else {
            IconName::FolderClosed
        })
        .size_4()
        .text_color(colors.muted_foreground)
        .into_any_element()
    } else if let Some(p) = path {
        let spec = file_icon_for_path(p);
        Icon::new(spec.icon)
            .size_4()
            .text_color(spec.accent.color(colors))
            .into_any_element()
    } else {
        Icon::new(IconName::File)
            .size_4()
            .text_color(colors.muted_foreground)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct CustomThemeProvider;
    impl FileIconProvider for CustomThemeProvider {
        fn id(&self) -> &'static str {
            "custom-theme"
        }
        fn display_name(&self) -> &str {
            "Custom Theme"
        }
        fn resolve(&self, query: &FileIconQuery<'_>, is_dark: bool) -> Option<ResolvedFileIcon> {
            (query.extension == Some("rs")).then(|| ResolvedFileIcon::SvgAsset {
                path: if is_dark {
                    "themes/rust-dark.svg".into()
                } else {
                    "themes/rust-light.svg".into()
                },
                tint: None,
            })
        }
    }

    #[test]
    fn builtin_provider_resolves_folders_and_known_files() {
        let provider = BuiltinFileIconProvider;

        let dir_open = provider.resolve(
            &FileIconQuery {
                rel_path: "src",
                file_name: "src",
                extension: None,
                is_dir: true,
                is_expanded: true,
                is_symlink: false,
                is_submodule: false,
            },
            true,
        );
        assert_eq!(
            dir_open,
            Some(ResolvedFileIcon::Builtin {
                icon: IconName::FolderOpen,
                color: None,
            })
        );

        let rs_file = provider.resolve(
            &FileIconQuery {
                rel_path: "src/main.rs",
                file_name: "main.rs",
                extension: Some("rs"),
                is_dir: false,
                is_expanded: false,
                is_symlink: false,
                is_submodule: false,
            },
            true,
        );
        assert_eq!(
            rs_file,
            Some(ResolvedFileIcon::Builtin {
                icon: IconName::FileCode,
                color: None,
            })
        );
    }

    #[test]
    fn custom_provider_overrides_builtin_and_caches_per_theme_and_mode() {
        let mut reg = FileIconRegistry::new();
        reg.register(Rc::new(BuiltinFileIconProvider));
        reg.register(Rc::new(CustomThemeProvider));
        assert!(reg.set_active_provider("custom-theme"));

        let q = FileIconQuery {
            rel_path: "crates/app/src/lib.rs",
            file_name: "lib.rs",
            extension: Some("rs"),
            is_dir: false,
            is_expanded: false,
            is_symlink: false,
            is_submodule: false,
        };

        let dark = reg.resolve(&q, true);
        let light = reg.resolve(&q, false);
        assert!(
            matches!(dark, Some(ResolvedFileIcon::SvgAsset { ref path, .. }) if path.as_ref() == "themes/rust-dark.svg")
        );
        assert!(
            matches!(light, Some(ResolvedFileIcon::SvgAsset { ref path, .. }) if path.as_ref() == "themes/rust-light.svg")
        );
        assert_eq!(reg.cache_len(), 2);

        // Switching active provider invalidates cache and falls back to builtin
        assert!(reg.set_active_provider(BuiltinFileIconProvider::ID));
        assert_eq!(reg.cache_len(), 0);
        let builtin = reg.resolve(&q, true);
        assert_eq!(
            builtin,
            Some(ResolvedFileIcon::Builtin {
                icon: IconName::FileCode,
                color: None,
            })
        );
    }

    #[gpui_kit::test]
    fn theme_plugin_registers_and_unregisters_icon_providers_on_toggle(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut host = githunk_plugin_api::PluginHost::new();
        host.register(Rc::new(ThemePlugin::new()));
        cx.update(|cx| {
            host.mount_all(cx).unwrap();
        });
        assert_eq!(
            host.status(ThemePlugin::ID),
            Some(&githunk_plugin_api::PluginStatus::Active)
        );
        assert_eq!(host.file_icons().providers().len(), 1);

        cx.update(|cx| {
            assert!(host.deactivate_plugin(ThemePlugin::ID, cx));
        });
        assert_eq!(
            host.status(ThemePlugin::ID),
            Some(&githunk_plugin_api::PluginStatus::Disabled)
        );
        assert!(host.file_icons().providers().is_empty());

        cx.update(|cx| {
            assert!(host.activate_plugin(ThemePlugin::ID, cx).unwrap());
        });
        assert_eq!(host.file_icons().providers().len(), 1);
    }
}

pub mod builtin_vscode_icons;
pub mod color_importers;
pub mod file_icon;
pub mod icon_assets;
pub mod icon_font_svg;
pub mod icon_importers;
pub mod local_discovery;
pub mod service;
mod vscode_language_ids;

pub use builtin_vscode_icons::{
    BUILTIN_FILE_ICON_THEME_ID, FileIconRegistryGlobal, NativeIconDef, NativeIconGlyph,
    NativeIconPack, NativeIconRef, builtin_file_icon_theme, load_builtin_icon_themes,
    set_global_file_icon_registry,
};
pub use color_importers::{
    parse_any_color_theme_json, parse_vscode_color_theme_json, parse_zed_color_theme_json,
};
pub use file_icon::{FileIconRegistry, FileIconTheme, FileIconTint, IconEntry, ResolvedFileIcon};
pub use icon_assets::{
    list_dynamic_icons, load_dynamic_icon_bytes, load_dynamic_icon_image, register_dynamic_icon,
    unregister_dynamic_icons_with_prefix,
};
pub use icon_importers::{
    convert_any_icon_theme_to_native_pack, convert_vscode_icon_theme_to_native_pack,
    convert_zed_icon_theme_to_native_pack, parse_any_icon_theme_json, parse_vscode_icon_theme_json,
    parse_zed_icon_theme_json,
};
pub use local_discovery::{
    DiscoveredExternalTheme, ExternalEditorKind, ExternalThemeKind, import_color_themes_from_file,
    import_icon_theme_from_file, scan_local_editor_themes,
};
pub use service::ThemeService;

#[cfg(not(target_family = "wasm"))]
use std::path::PathBuf;

use gpui_kit::component::{Colorize as _, ThemeConfig};
use gpui_kit::{App, Hsla};
use serde::{Serialize, Serializer};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
    Named(String),
}

impl Serialize for ThemePreference {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl ThemePreference {
    pub fn named(name: impl Into<String>) -> Self {
        Self::Named(name.into())
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
            Self::Named(name) => name.as_str(),
        }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn from_str(value: &str) -> Self {
        let trimmed = value.trim();
        match trimmed {
            "" | "system" => Self::System,
            "light" => Self::Light,
            "dark" => Self::Dark,
            other => Self::Named(other.to_owned()),
        }
    }
}

/// Default built-in dark theme name.
pub const DEFAULT_DARK_THEME_NAME: &str = "Dark Modern";
/// Default built-in light theme name.
pub const DEFAULT_LIGHT_THEME_NAME: &str = "Light Modern";

/// Inline built-in native `ThemeConfig` JSON payloads for WASM builds.
#[cfg(target_family = "wasm")]
pub const BUILTIN_COLOR_THEME_JSONS: &[(&str, &str)] = &[
    (
        "Dark Modern",
        include_str!("../builtin/color/dark_modern.json"),
    ),
    (
        "Light Modern",
        include_str!("../builtin/color/light_modern.json"),
    ),
];

/// Resolves the bundled built-in `themes/` directory on Desktop:
/// 1. macOS `.app` bundle: `<exe_dir>/../Resources/themes`
/// 2. Windows / Linux portable or installed layout: `<exe_dir>/themes`
/// 3. Development fallback: `<CARGO_MANIFEST_DIR>/builtin`
#[cfg(not(target_family = "wasm"))]
pub fn builtin_themes_dir() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        #[cfg(target_os = "macos")]
        {
            let macos_resources = exe_dir.join("..").join("Resources").join("themes");
            if macos_resources.is_dir() {
                return Some(macos_resources);
            }
        }
        let sibling_themes = exe_dir.join("themes");
        if sibling_themes.is_dir() {
            return Some(sibling_themes);
        }
    }
    let dev_builtin = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("builtin");
    if dev_builtin.is_dir() {
        return Some(dev_builtin);
    }
    None
}

/// Loads all built-in native color themes into [`ThemeConfig`]s.
///
/// - Desktop: reads `themes/color/*.json` from the bundled resources directory.
/// - WASM: deserializes the inline `BUILTIN_COLOR_THEME_JSONS` payloads.
pub fn load_builtin_color_themes() -> Vec<ThemeConfig> {
    #[cfg(target_family = "wasm")]
    {
        let mut out = Vec::with_capacity(BUILTIN_COLOR_THEME_JSONS.len());
        for &(fallback_name, content) in BUILTIN_COLOR_THEME_JSONS {
            match serde_json::from_str::<ThemeConfig>(content) {
                Ok(config) => out.push(config),
                Err(err) => log::warn!("Failed to parse built-in theme `{fallback_name}`: {err}"),
            }
        }
        out
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let Some(base) = builtin_themes_dir() else {
            log::warn!("Built-in themes directory not found; no built-in color themes loaded");
            return Vec::new();
        };
        let dir = base.join("color");
        let Ok(entries) = std::fs::read_dir(&dir) else {
            log::warn!(
                "Failed to read built-in color themes directory {}",
                dir.display()
            );
            return Vec::new();
        };
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
            .collect();
        paths.sort();

        let mut out = Vec::with_capacity(paths.len());
        for path in paths {
            let Ok(content) = std::fs::read_to_string(&path) else {
                log::warn!("Failed to read built-in color theme {}", path.display());
                continue;
            };
            match serde_json::from_str::<ThemeConfig>(&content) {
                Ok(config) => out.push(config),
                Err(err) => log::warn!(
                    "Failed to parse built-in color theme {}: {err}",
                    path.display()
                ),
            }
        }
        out
    }
}

/// Initializes [`ThemeService`] with all built-in themes and icon themes.
/// Idempotent.
pub fn register_builtin_themes(cx: &mut App) {
    ThemeService::ensure_initialized(cx);
}

fn parse_swatch_color(raw: Option<&str>) -> Option<Hsla> {
    let raw = raw?.trim();
    if let Ok(color) = Hsla::parse_hex(raw) {
        return Some(color);
    }
    let start = raw.find('#')?;
    let rest = &raw[start..];
    let end = rest
        .find(|ch: char| !(ch == '#' || ch.is_ascii_hexdigit()))
        .unwrap_or(rest.len());
    Hsla::parse_hex(&rest[..end]).ok()
}

/// Extracts `(background, primary)` preview swatch colors from a `ThemeConfig`.
pub fn theme_swatch_colors(
    config: &ThemeConfig,
    fallback_bg: Hsla,
    fallback_primary: Hsla,
) -> (Hsla, Hsla) {
    let bg = parse_swatch_color(config.colors.background.as_deref()).unwrap_or(fallback_bg);
    let primary = parse_swatch_color(config.colors.primary.as_deref()).unwrap_or(fallback_primary);
    (bg, primary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_builtin_color_themes_parse_with_syntax_highlights_and_swatches() {
        let themes = load_builtin_color_themes();
        assert_eq!(themes.len(), 2);

        for config in &themes {
            let highlight = config
                .highlight
                .as_ref()
                .unwrap_or_else(|| panic!("{} must include highlight palette", config.name));
            assert!(
                highlight.syntax.keyword.is_some(),
                "{} missing syntax.keyword",
                config.name
            );
            assert!(
                highlight.syntax.string.is_some(),
                "{} missing syntax.string",
                config.name
            );
            assert!(
                highlight.syntax.comment.is_some(),
                "{} missing syntax.comment",
                config.name
            );
            assert!(
                parse_swatch_color(config.colors.background.as_deref()).is_some(),
                "{} missing background swatch",
                config.name
            );
            assert!(
                parse_swatch_color(config.colors.primary.as_deref()).is_some(),
                "{} missing primary swatch",
                config.name
            );
        }

        assert!(
            themes
                .iter()
                .any(|t| t.name.as_ref() == DEFAULT_DARK_THEME_NAME)
        );
        assert!(
            themes
                .iter()
                .any(|t| t.name.as_ref() == DEFAULT_LIGHT_THEME_NAME)
        );
    }
}

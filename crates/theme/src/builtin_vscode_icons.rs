//! Compact native icon pack format (`NativeIconPack`) shared by both built-in
//! `themes/icons/*.json` and user-imported `themes/icons/*.json`, plus GPUI's
//! global [`FileIconRegistryGlobal`] handle.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::{App, Global};
use serde::{Deserialize, Serialize};

use crate::file_icon::{FileIconRegistry, FileIconTheme, IconEntry, ResolvedFileIcon};

/// Identifier for GitHunk's default built-in file icon theme (`seti.json`).
pub const BUILTIN_FILE_ICON_THEME_ID: &str = "githunk.builtin.vscode-icons";

#[cfg(target_family = "wasm")]
const BUILTIN_SETI_ICON_PACK_JSON: &str = include_str!("../builtin/icons/seti.json");

/// Pre-extracted vector glyph outline (used by icon-font packs such as Seti).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeIconGlyph {
    pub vb: String,
    pub d: String,
}

/// Colored icon definition referencing a shared glyph in [`NativeIconPack::glyphs`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeIconDef {
    pub g: String,
    pub c: String,
}

/// Dark/light icon reference pointing to an entry in [`NativeIconPack::icons`]
/// or [`NativeIconPack::svgs`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeIconRef {
    pub dark: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<String>,
}

impl NativeIconRef {
    pub fn same(dark: String) -> Self {
        Self { dark, light: None }
    }

    pub fn themed(dark: String, light: Option<String>) -> Self {
        let light = light.filter(|l| l != &dark);
        Self { dark, light }
    }
}

/// Self-contained native file icon pack serialized as a single `.json` file
/// under `themes/icons/`. Supports both glyph-based packs (`glyphs` + `icons`)
/// and standalone SVG packs (`svgs`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NativeIconPack {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub glyphs: BTreeMap<String, NativeIconGlyph>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub icons: BTreeMap<String, NativeIconDef>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub svgs: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_file: Option<NativeIconRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_folder: Option<NativeIconRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_folder_open: Option<NativeIconRef>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub file_names: BTreeMap<String, NativeIconRef>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub file_extensions: BTreeMap<String, NativeIconRef>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub folder_names: BTreeMap<String, NativeIconRef>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub folder_names_expanded: BTreeMap<String, NativeIconRef>,
}

impl NativeIconPack {
    /// Drops any unreferenced `icons`, `svgs`, and `glyphs` so persisted packs
    /// only store assets actually mapped by this theme.
    pub fn prune_unused(&mut self) {
        let mut referenced_icons: HashSet<String> = HashSet::new();
        let mut mark = |icon_ref: &NativeIconRef| {
            referenced_icons.insert(icon_ref.dark.clone());
            if let Some(light) = &icon_ref.light {
                referenced_icons.insert(light.clone());
            }
        };
        if let Some(r) = &self.default_file {
            mark(r);
        }
        if let Some(r) = &self.default_folder {
            mark(r);
        }
        if let Some(r) = &self.default_folder_open {
            mark(r);
        }
        for r in self.file_names.values() {
            mark(r);
        }
        for r in self.file_extensions.values() {
            mark(r);
        }
        for r in self.folder_names.values() {
            mark(r);
        }
        for r in self.folder_names_expanded.values() {
            mark(r);
        }

        self.icons.retain(|id, _| referenced_icons.contains(id));
        self.svgs.retain(|id, _| referenced_icons.contains(id));

        let used_glyphs: HashSet<String> = self.icons.values().map(|def| def.g.clone()).collect();
        self.glyphs.retain(|g, _| used_glyphs.contains(g));
    }

    /// Compiles this pack into a runtime [`FileIconTheme`] and registers its
    /// SVG payloads into `githunk-theme`'s dynamic icon registry.
    pub fn to_file_icon_theme(&self, fallback_id: &str) -> FileIconTheme {
        let theme_id = self
            .id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(fallback_id);

        let mut resolved_icons: HashMap<String, ResolvedFileIcon> =
            HashMap::with_capacity(self.icons.len() + self.svgs.len());

        for (icon_id, def) in &self.icons {
            let Some(glyph) = self.glyphs.get(&def.g) else {
                continue;
            };
            let uri = format!("icon-theme://{theme_id}/{icon_id}.svg");
            let svg = format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\" viewBox=\"{}\"><path d=\"{}\" fill=\"{}\"/></svg>",
                glyph.vb, glyph.d, def.c
            );
            crate::register_dynamic_icon(uri.clone(), svg.into_bytes());
            resolved_icons.insert(icon_id.clone(), ResolvedFileIcon::svg(uri));
        }

        for (icon_id, svg_str) in &self.svgs {
            let uri = format!("icon-theme://{theme_id}/{icon_id}.svg");
            crate::register_dynamic_icon(uri.clone(), svg_str.as_bytes().to_vec());
            resolved_icons.insert(icon_id.clone(), ResolvedFileIcon::svg(uri));
        }

        let mut theme = FileIconTheme::new(theme_id.to_owned(), self.name.clone());
        if let Some(icon_ref) = &self.default_file
            && let Some(entry) = resolve_entry(icon_ref, &resolved_icons)
        {
            theme = theme.with_default_file(entry);
        }
        if let Some(icon_ref) = &self.default_folder
            && let Some(entry) = resolve_entry(icon_ref, &resolved_icons)
        {
            theme = theme.with_default_folder(entry);
        }
        if let Some(icon_ref) = &self.default_folder_open
            && let Some(entry) = resolve_entry(icon_ref, &resolved_icons)
        {
            theme = theme.with_default_folder_open(entry);
        }
        for (name, icon_ref) in &self.file_names {
            if let Some(entry) = resolve_entry(icon_ref, &resolved_icons) {
                theme = theme.with_file_name(name, entry);
            }
        }
        for (ext, icon_ref) in &self.file_extensions {
            if let Some(entry) = resolve_entry(icon_ref, &resolved_icons) {
                theme = theme.with_extension(ext, entry);
            }
        }
        for (name, icon_ref) in &self.folder_names {
            if let Some(entry) = resolve_entry(icon_ref, &resolved_icons) {
                theme = theme.with_folder_name(name, entry);
            }
        }
        for (name, icon_ref) in &self.folder_names_expanded {
            if let Some(entry) = resolve_entry(icon_ref, &resolved_icons) {
                theme = theme.with_folder_name_expanded(name, entry);
            }
        }
        theme
    }
}

fn resolve_entry(
    icon_ref: &NativeIconRef,
    resolved_icons: &HashMap<String, ResolvedFileIcon>,
) -> Option<IconEntry> {
    let dark = resolved_icons.get(&icon_ref.dark).cloned()?;
    let light = icon_ref
        .light
        .as_deref()
        .and_then(|id| resolved_icons.get(id).cloned())
        .filter(|l| l != &dark);
    Some(match light {
        Some(l) => IconEntry::themed(dark, l),
        None => IconEntry::same(dark),
    })
}

#[cfg(not(target_family = "wasm"))]
fn load_builtin_icon_themes_from_disk() -> Vec<FileIconTheme> {
    let Some(base) = crate::builtin_themes_dir() else {
        log::warn!("Built-in themes directory not found; no built-in icon themes loaded");
        return Vec::new();
    };
    let dir = base.join("icons");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        log::warn!(
            "Failed to read built-in icon themes directory {}",
            dir.display()
        );
        return Vec::new();
    };
    let mut paths: Vec<std::path::PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    paths.sort();

    let mut out = Vec::new();
    for path in paths {
        let Ok(content) = std::fs::read_to_string(&path) else {
            log::warn!("Failed to read built-in icon theme {}", path.display());
            continue;
        };
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("builtin");
        let fallback_id = if stem == "seti" {
            BUILTIN_FILE_ICON_THEME_ID.to_owned()
        } else {
            format!("githunk.builtin.{stem}")
        };
        match serde_json::from_str::<NativeIconPack>(&content) {
            Ok(pack) => out.push(pack.to_file_icon_theme(&fallback_id)),
            Err(err) => log::warn!(
                "Failed to parse built-in icon theme {}: {err}",
                path.display()
            ),
        }
    }
    out
}

/// Loads all built-in file icon themes.
///
/// - Desktop: reads `themes/icons/*.json` from the bundled resources directory.
/// - WASM: deserializes the inline `builtin/icons/seti.json` payload.
pub fn load_builtin_icon_themes() -> Vec<FileIconTheme> {
    #[cfg(target_family = "wasm")]
    {
        vec![builtin_file_icon_theme()]
    }
    #[cfg(not(target_family = "wasm"))]
    {
        load_builtin_icon_themes_from_disk()
    }
}

/// Builds GitHunk's default built-in [`FileIconTheme`] (`seti.json`).
pub fn builtin_file_icon_theme() -> FileIconTheme {
    #[cfg(target_family = "wasm")]
    {
        let pack: NativeIconPack = serde_json::from_str(BUILTIN_SETI_ICON_PACK_JSON)
            .expect("built-in Seti icon pack JSON must deserialize");
        pack.to_file_icon_theme(BUILTIN_FILE_ICON_THEME_ID)
    }
    #[cfg(not(target_family = "wasm"))]
    {
        load_builtin_icon_themes_from_disk()
            .into_iter()
            .find(|t| t.id() == BUILTIN_FILE_ICON_THEME_ID)
            .unwrap_or_else(|| {
                log::warn!("Built-in Seti icon theme missing from bundled themes/icons/seti.json");
                FileIconTheme::new(BUILTIN_FILE_ICON_THEME_ID, "Seti (Visual Studio Code)")
            })
    }
}

/// GPUI global holding the active [`FileIconRegistry`] synced from
/// [`crate::ThemeService`] so hot-path file tree rendering resolves icons
/// directly from compiled theme tables without threading extra props.
#[derive(Clone)]
pub struct FileIconRegistryGlobal {
    pub registry: Rc<FileIconRegistry>,
}

impl Global for FileIconRegistryGlobal {}

/// Installs or replaces the active [`FileIconRegistry`] in GPUI's global state.
pub fn set_global_file_icon_registry(registry: Rc<FileIconRegistry>, cx: &mut App) {
    cx.set_global(FileIconRegistryGlobal { registry });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_vscode_icon_theme_resolves_core_types_and_registers_svgs() {
        let theme = builtin_file_icon_theme();
        assert_eq!(theme.id(), BUILTIN_FILE_ICON_THEME_ID);
        assert_eq!(theme.display_name(), "Seti (Visual Studio Code)");

        let default_icon = theme
            .resolve("unknown.xyz", "unknown.xyz", false, false, true)
            .expect("default file icon")
            .clone();

        for (path, file_name) in [
            ("src/main.rs", "main.rs"),
            ("src/api.ts", "api.ts"),
            ("index.html", "index.html"),
            ("package.json", "package.json"),
            ("eslint.config.mjs", "eslint.config.mjs"),
            (".gitignore", ".gitignore"),
            ("Cargo.toml", "Cargo.toml"),
            ("Dockerfile", "Dockerfile"),
            ("src/App.vue", "App.vue"),
        ] {
            let resolved = theme
                .resolve(path, file_name, false, false, true)
                .unwrap_or_else(|| panic!("missing icon for {path}"));
            assert_ne!(
                resolved, &default_icon,
                "expected specific Seti icon (not default) for {path}"
            );
            match resolved {
                ResolvedFileIcon::SvgAsset { path: uri, .. } => {
                    let bytes = crate::load_dynamic_icon_bytes(uri.as_ref())
                        .unwrap_or_else(|| panic!("dynamic SVG bytes missing for {uri}"));
                    assert!(bytes.starts_with(b"<svg"));
                    assert!(
                        crate::load_dynamic_icon_image(uri.as_ref()).is_some(),
                        "expected full-color Image for {path} ({uri})"
                    );
                }
                other => panic!("expected SvgAsset for {path}, got {other:?}"),
            }
        }

        // Light vs dark variants should differ for Seti icons.
        assert_ne!(
            theme.resolve("src/api.ts", "api.ts", false, false, true),
            theme.resolve("src/api.ts", "api.ts", false, false, false),
        );
    }

    #[test]
    fn custom_theme_overrides_builtin_with_dark_and_light_variants() {
        let custom = FileIconTheme::new("custom-theme", "Custom Theme").with_extension(
            "rs",
            IconEntry::themed(
                ResolvedFileIcon::svg("themes/rust-dark.svg"),
                ResolvedFileIcon::svg("themes/rust-light.svg"),
            ),
        );

        let mut reg = FileIconRegistry::new();
        reg.register(Rc::new(builtin_file_icon_theme()));
        reg.register(Rc::new(custom));
        assert!(reg.set_active_theme("custom-theme"));

        assert_eq!(
            reg.resolve_file("crates/app/src/lib.rs", true),
            Some(&ResolvedFileIcon::svg("themes/rust-dark.svg"))
        );
        assert_eq!(
            reg.resolve_file("crates/app/src/lib.rs", false),
            Some(&ResolvedFileIcon::svg("themes/rust-light.svg"))
        );

        // Unmatched file falls back to built-in Seti icon theme seamlessly.
        assert!(matches!(
            reg.resolve_file("Cargo.toml", true),
            Some(ResolvedFileIcon::SvgAsset { .. })
        ));
    }

    #[test]
    fn native_icon_pack_prunes_unused_icons_and_glyphs() {
        let mut pack = NativeIconPack {
            id: Some("imported.sample".to_owned()),
            name: "Sample".to_owned(),
            ..Default::default()
        };
        pack.glyphs.insert(
            "g1".to_owned(),
            NativeIconGlyph {
                vb: "0 0 16 16".to_owned(),
                d: "M0 0".to_owned(),
            },
        );
        pack.glyphs.insert(
            "unused_glyph".to_owned(),
            NativeIconGlyph {
                vb: "0 0 16 16".to_owned(),
                d: "M1 1".to_owned(),
            },
        );
        pack.icons.insert(
            "used_icon".to_owned(),
            NativeIconDef {
                g: "g1".to_owned(),
                c: "#fff".to_owned(),
            },
        );
        pack.icons.insert(
            "unused_icon".to_owned(),
            NativeIconDef {
                g: "unused_glyph".to_owned(),
                c: "#000".to_owned(),
            },
        );
        pack.svgs.insert("used_svg".to_owned(), "<svg/>".to_owned());
        pack.svgs
            .insert("unused_svg".to_owned(), "<svg/>".to_owned());
        pack.file_extensions
            .insert("rs".to_owned(), NativeIconRef::same("used_icon".to_owned()));
        pack.file_names.insert(
            "Cargo.toml".to_owned(),
            NativeIconRef::same("used_svg".to_owned()),
        );

        pack.prune_unused();
        assert_eq!(pack.icons.len(), 1);
        assert!(pack.icons.contains_key("used_icon"));
        assert_eq!(pack.glyphs.len(), 1);
        assert!(pack.glyphs.contains_key("g1"));
        assert_eq!(pack.svgs.len(), 1);
        assert!(pack.svgs.contains_key("used_svg"));
    }
}

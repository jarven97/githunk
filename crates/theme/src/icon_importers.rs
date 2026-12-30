use std::collections::{BTreeMap, HashMap};
use std::path::{Component, Path};

use serde_json::Value;

use crate::builtin_vscode_icons::{NativeIconDef, NativeIconGlyph, NativeIconPack, NativeIconRef};
use crate::file_icon::FileIconTheme;

use super::color_importers::strip_jsonc;

/// Normalizes a relative asset path inside a theme pack, rejecting absolute
/// paths and `..` parent directory traversal.
pub fn normalize_theme_asset_rel_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim().replace('\\', "/");
    if trimmed.is_empty() || trimmed.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for comp in Path::new(&trimmed).components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => {
                let s = seg.to_str()?;
                if !s.is_empty() {
                    parts.push(s);
                }
            }
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join("/"))
}

/// Normalizes a relative asset path from a theme JSON that may live inside a
/// subdirectory (e.g. `dist/material-icons.json` referencing `../icons/ts.svg`).
/// Collapses internal `a/../b` segments, rejects absolute paths and excessive
/// parent traversal (> 3 leading `..`), and leaves root-directory containment
/// checks to the file loader.
fn normalize_theme_pack_asset_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim().replace('\\', "/");
    if trimmed.is_empty() || trimmed.starts_with('/') {
        return None;
    }
    let mut leading_parents = 0usize;
    let mut parts: Vec<&str> = Vec::new();
    for comp in Path::new(&trimmed).components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => {
                let s = seg.to_str()?;
                if !s.is_empty() {
                    parts.push(s);
                }
            }
            Component::ParentDir => {
                if parts.pop().is_none() {
                    leading_parents += 1;
                    if leading_parents > 3 {
                        return None;
                    }
                }
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if parts.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(leading_parents + parts.len());
    out.extend(std::iter::repeat_n("..", leading_parents));
    out.extend(parts);
    Some(out.join("/"))
}

fn sanitize_icon_key(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "icon".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn load_svg_into_pack(
    raw_path: &str,
    load_svg: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    path_to_id: &mut HashMap<String, String>,
    svgs: &mut BTreeMap<String, String>,
) -> Option<String> {
    let rel = normalize_theme_pack_asset_path(raw_path)?;
    if let Some(existing_id) = path_to_id.get(&rel) {
        return Some(existing_id.clone());
    }
    let bytes = load_svg(&rel)?;
    let svg_str = String::from_utf8(bytes).ok()?;
    let trimmed = svg_str.trim();
    if trimmed.is_empty() {
        return None;
    }
    let stem = rel
        .strip_suffix(".svg")
        .or_else(|| rel.strip_suffix(".SVG"))
        .unwrap_or(&rel);
    let base_key = sanitize_icon_key(stem);
    let mut key = base_key.clone();
    let mut suffix = 2usize;
    while svgs.contains_key(&key) {
        key = format!("{base_key}_{suffix}");
        suffix += 1;
    }
    svgs.insert(key.clone(), trimmed.to_owned());
    path_to_id.insert(rel, key.clone());
    Some(key)
}

#[derive(Default)]
struct AppearanceIconIdSet {
    default_file: Option<String>,
    default_folder: Option<String>,
    default_folder_open: Option<String>,
    file_names: HashMap<String, String>,
    file_extensions: HashMap<String, String>,
    folder_names: HashMap<String, String>,
    folder_names_expanded: HashMap<String, String>,
}

fn merge_icon_ref(dark: Option<String>, light: Option<String>) -> Option<NativeIconRef> {
    match (dark, light) {
        (Some(d), Some(l)) => Some(NativeIconRef::themed(d, Some(l))),
        (Some(d), None) => Some(NativeIconRef::same(d)),
        (None, Some(l)) => Some(NativeIconRef::same(l)),
        (None, None) => None,
    }
}

fn merge_maps(
    dark: &HashMap<String, String>,
    light: &HashMap<String, String>,
) -> BTreeMap<String, NativeIconRef> {
    let mut out = BTreeMap::new();
    for (k, d) in dark {
        let l = light.get(k).cloned();
        out.insert(k.clone(), NativeIconRef::themed(d.clone(), l));
    }
    for (k, l) in light {
        if !out.contains_key(k) {
            out.insert(k.clone(), NativeIconRef::same(l.clone()));
        }
    }
    out
}

fn build_pack_from_appearances(
    theme_id: &str,
    display_name: &str,
    glyphs: BTreeMap<String, NativeIconGlyph>,
    icons: BTreeMap<String, NativeIconDef>,
    svgs: BTreeMap<String, String>,
    dark: AppearanceIconIdSet,
    light: AppearanceIconIdSet,
) -> NativeIconPack {
    let mut pack = NativeIconPack {
        id: Some(theme_id.to_owned()),
        name: display_name.to_owned(),
        glyphs,
        icons,
        svgs,
        default_file: merge_icon_ref(dark.default_file, light.default_file),
        default_folder: merge_icon_ref(dark.default_folder, light.default_folder),
        default_folder_open: merge_icon_ref(dark.default_folder_open, light.default_folder_open),
        file_names: merge_maps(&dark.file_names, &light.file_names),
        file_extensions: merge_maps(&dark.file_extensions, &light.file_extensions),
        folder_names: merge_maps(&dark.folder_names, &light.folder_names),
        folder_names_expanded: merge_maps(
            &dark.folder_names_expanded,
            &light.folder_names_expanded,
        ),
    };
    pack.prune_unused();
    pack
}

/// Converts a Zed `icon_themes/*.json` payload into a self-contained
/// [`NativeIconPack`], merging `dark` and `light` appearance entries when both
/// are present and pruning any unreferenced SVGs.
pub fn convert_zed_icon_theme_to_native_pack(
    theme_id: &str,
    json_str: &str,
    load_svg: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<NativeIconPack, String> {
    let cleaned = strip_jsonc(json_str);
    let root: Value = serde_json::from_str(&cleaned)
        .map_err(|err| format!("Invalid Zed icon theme JSON: {err}"))?;
    let obj = root
        .as_object()
        .ok_or_else(|| "Zed icon theme JSON root must be an object".to_owned())?;

    let themes_arr = obj
        .get("themes")
        .and_then(Value::as_array)
        .ok_or_else(|| "Zed icon theme JSON missing `themes` array".to_owned())?;

    let display_name = obj
        .get("name")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            themes_arr
                .first()
                .and_then(|v| v.get("name"))
                .and_then(Value::as_str)
        })
        .unwrap_or(theme_id);

    let mut path_to_id = HashMap::new();
    let mut svgs = BTreeMap::new();
    let mut dark = AppearanceIconIdSet::default();
    let mut light = AppearanceIconIdSet::default();
    let mut matched_any = false;

    for entry in themes_arr {
        let Some(entry_obj) = entry.as_object() else {
            continue;
        };
        let is_light = entry_obj
            .get("appearance")
            .and_then(Value::as_str)
            .is_some_and(|a| a.eq_ignore_ascii_case("light"));
        let target = if is_light { &mut light } else { &mut dark };

        let mut icon_key_to_id: HashMap<String, String> = HashMap::new();
        if let Some(file_icons) = entry_obj.get("file_icons").and_then(Value::as_object) {
            for (icon_key, def) in file_icons {
                if let Some(path) = def.get("path").and_then(Value::as_str)
                    && let Some(id) = load_svg_into_pack(path, load_svg, &mut path_to_id, &mut svgs)
                {
                    icon_key_to_id.insert(icon_key.clone(), id);
                    matched_any = true;
                }
            }
        }

        if let Some(default_icon) = icon_key_to_id.get("default").cloned() {
            target.default_file = Some(default_icon);
        }

        if let Some(dir_icons) = entry_obj.get("directory_icons").and_then(Value::as_object) {
            if let Some(path) = dir_icons.get("collapsed").and_then(Value::as_str)
                && let Some(id) = load_svg_into_pack(path, load_svg, &mut path_to_id, &mut svgs)
            {
                target.default_folder = Some(id);
                matched_any = true;
            }
            if let Some(path) = dir_icons.get("expanded").and_then(Value::as_str)
                && let Some(id) = load_svg_into_pack(path, load_svg, &mut path_to_id, &mut svgs)
            {
                target.default_folder_open = Some(id);
                matched_any = true;
            }
        }

        if let Some(named_dirs) = entry_obj
            .get("named_directory_icons")
            .and_then(Value::as_object)
        {
            for (dir_name, dir_def) in named_dirs {
                let lower = dir_name.to_ascii_lowercase();
                if let Some(path) = dir_def.get("collapsed").and_then(Value::as_str)
                    && let Some(id) = load_svg_into_pack(path, load_svg, &mut path_to_id, &mut svgs)
                {
                    target.folder_names.insert(lower.clone(), id);
                    matched_any = true;
                }
                if let Some(path) = dir_def.get("expanded").and_then(Value::as_str)
                    && let Some(id) = load_svg_into_pack(path, load_svg, &mut path_to_id, &mut svgs)
                {
                    target.folder_names_expanded.insert(lower, id);
                    matched_any = true;
                }
            }
        }

        if let Some(stems) = entry_obj.get("file_stems").and_then(Value::as_object) {
            for (stem, icon_key) in stems {
                if let Some(key_str) = icon_key.as_str()
                    && let Some(id) = icon_key_to_id.get(key_str).cloned()
                {
                    target.file_names.insert(stem.to_ascii_lowercase(), id);
                }
            }
        }

        if let Some(suffixes) = entry_obj.get("file_suffixes").and_then(Value::as_object) {
            for (suffix, icon_key) in suffixes {
                if let Some(key_str) = icon_key.as_str()
                    && let Some(id) = icon_key_to_id.get(key_str).cloned()
                {
                    target
                        .file_extensions
                        .insert(suffix.trim_start_matches('.').to_ascii_lowercase(), id);
                }
            }
        }
    }

    if !matched_any {
        return Err("No loadable SVG icons found in Zed icon theme".to_owned());
    }

    Ok(build_pack_from_appearances(
        theme_id,
        display_name,
        BTreeMap::new(),
        BTreeMap::new(),
        svgs,
        dark,
        light,
    ))
}

fn populate_vscode_section(
    section: &serde_json::Map<String, Value>,
    defs: &HashMap<String, String>,
    target: &mut AppearanceIconIdSet,
) {
    if let Some(key) = section.get("file").and_then(Value::as_str)
        && let Some(id) = defs.get(key).cloned()
    {
        target.default_file = Some(id);
    }
    if let Some(key) = section.get("folder").and_then(Value::as_str)
        && let Some(id) = defs.get(key).cloned()
    {
        target.default_folder = Some(id);
    }
    if let Some(key) = section.get("folderExpanded").and_then(Value::as_str)
        && let Some(id) = defs.get(key).cloned()
    {
        target.default_folder_open = Some(id);
    }
    if let Some(map) = section.get("fileNames").and_then(Value::as_object) {
        for (name, key_val) in map {
            if let Some(key) = key_val.as_str()
                && let Some(id) = defs.get(key).cloned()
            {
                target.file_names.insert(name.to_ascii_lowercase(), id);
            }
        }
    }
    if let Some(map) = section.get("fileExtensions").and_then(Value::as_object) {
        for (ext, key_val) in map {
            if let Some(key) = key_val.as_str()
                && let Some(id) = defs.get(key).cloned()
            {
                target
                    .file_extensions
                    .insert(ext.trim_start_matches('.').to_ascii_lowercase(), id);
            }
        }
    }
    if let Some(map) = section.get("folderNames").and_then(Value::as_object) {
        for (name, key_val) in map {
            if let Some(key) = key_val.as_str()
                && let Some(id) = defs.get(key).cloned()
            {
                target.folder_names.insert(name.to_ascii_lowercase(), id);
            }
        }
    }
    if let Some(map) = section
        .get("folderNamesExpanded")
        .and_then(Value::as_object)
    {
        for (name, key_val) in map {
            if let Some(key) = key_val.as_str()
                && let Some(id) = defs.get(key).cloned()
            {
                target
                    .folder_names_expanded
                    .insert(name.to_ascii_lowercase(), id);
            }
        }
    }
    // VS Code icon themes (notably built-in Seti) map many core languages
    // (html, typescript, javascript, json, ignore, css, rust, etc.) only via
    // `languageIds`. Expand them as a lower-priority fallback that never
    // overwrites explicit `fileNames` or `fileExtensions` entries.
    if let Some(map) = section.get("languageIds").and_then(Value::as_object) {
        for (lang_id, key_val) in map {
            let Some(key) = key_val.as_str() else {
                continue;
            };
            let Some(id) = defs.get(key) else {
                continue;
            };
            let Some(mapping) = super::vscode_language_ids::vscode_language_id_mapping(lang_id)
            else {
                continue;
            };
            for &ext in mapping.extensions {
                target
                    .file_extensions
                    .entry(ext.to_owned())
                    .or_insert_with(|| id.clone());
            }
            for &name in mapping.file_names {
                target
                    .file_names
                    .entry(name.to_owned())
                    .or_insert_with(|| id.clone());
            }
        }
    }
}

/// Converts a VS Code `*icon-theme.json` payload into a self-contained
/// [`NativeIconPack`].
///
/// Supports both SVG `iconPath` definitions (e.g. Material Icon Theme,
/// Catppuccin Icons, VSCode Icons) and icon-font glyph definitions (e.g.
/// VS Code / Cursor built-in Seti `vs-seti` using `.woff` / `.ttf` / `.otf`
/// fonts with `fontCharacter` + `fontColor`), extracting only referenced
/// glyphs/SVGs.
pub fn convert_vscode_icon_theme_to_native_pack(
    theme_id: &str,
    display_name: &str,
    json_str: &str,
    load_svg: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<NativeIconPack, String> {
    let cleaned = strip_jsonc(json_str);
    let root: Value = serde_json::from_str(&cleaned)
        .map_err(|err| format!("Invalid VS Code icon theme JSON: {err}"))?;
    let obj = root
        .as_object()
        .ok_or_else(|| "VS Code icon theme JSON root must be an object".to_owned())?;

    let raw_defs = obj
        .get("iconDefinitions")
        .and_then(Value::as_object)
        .ok_or_else(|| "VS Code icon theme JSON missing `iconDefinitions`".to_owned())?;

    let mut fonts_by_id: HashMap<String, super::icon_font_svg::IconFontFace> = HashMap::new();
    let mut default_font_id: Option<String> = None;
    if let Some(fonts_arr) = obj.get("fonts").and_then(Value::as_array) {
        for font_entry in fonts_arr {
            let Some(font_obj) = font_entry.as_object() else {
                continue;
            };
            let Some(font_id) = font_obj.get("id").and_then(Value::as_str) else {
                continue;
            };
            if default_font_id.is_none() {
                default_font_id = Some(font_id.to_owned());
            }
            let Some(srcs) = font_obj.get("src").and_then(Value::as_array) else {
                continue;
            };
            for src in srcs {
                let Some(raw_path) = src.get("path").and_then(Value::as_str) else {
                    continue;
                };
                let Some(rel) = normalize_theme_pack_asset_path(raw_path) else {
                    continue;
                };
                let Some(bytes) = load_svg(&rel) else {
                    continue;
                };
                match super::icon_font_svg::IconFontFace::from_bytes(&bytes) {
                    Ok(face) => {
                        fonts_by_id.insert(font_id.to_owned(), face);
                        break;
                    }
                    Err(err) => {
                        log::warn!(
                            "Skipping unsupported icon font `{rel}` in `{display_name}`: {err}"
                        );
                    }
                }
            }
        }
    }

    let mut path_to_id = HashMap::new();
    let mut svgs = BTreeMap::new();
    let mut glyphs = BTreeMap::new();
    let mut icons = BTreeMap::new();
    let mut defs: HashMap<String, String> = HashMap::new();
    let mut saw_font_glyph_only = false;

    for (def_id, def_val) in raw_defs {
        let Some(def_obj) = def_val.as_object() else {
            continue;
        };
        if let Some(path) = def_obj.get("iconPath").and_then(Value::as_str) {
            if let Some(id) = load_svg_into_pack(path, load_svg, &mut path_to_id, &mut svgs) {
                defs.insert(def_id.clone(), id);
            }
        } else if let Some(raw_char) = def_obj.get("fontCharacter").and_then(Value::as_str) {
            saw_font_glyph_only = true;
            let font_id = def_obj
                .get("fontId")
                .and_then(Value::as_str)
                .or(default_font_id.as_deref());
            let Some(face) = font_id.and_then(|id| fonts_by_id.get(id)) else {
                continue;
            };
            let Some(ch) = super::icon_font_svg::parse_font_character(raw_char) else {
                continue;
            };
            let glyph_key = format!(
                "{}_{:x}",
                sanitize_icon_key(font_id.unwrap_or("font")),
                ch as u32
            );
            if !glyphs.contains_key(&glyph_key) {
                let Some((vb, d)) = face.extract_glyph_outline(ch) else {
                    continue;
                };
                glyphs.insert(glyph_key.clone(), NativeIconGlyph { vb, d });
            }
            let raw_color = def_obj
                .get("fontColor")
                .and_then(Value::as_str)
                .unwrap_or("currentColor")
                .trim();
            let safe_color = if raw_color.is_empty()
                || raw_color.contains('"')
                || raw_color.contains('<')
                || raw_color.contains('>')
            {
                "currentColor"
            } else {
                raw_color
            };
            let icon_key = sanitize_icon_key(def_id);
            icons.insert(
                icon_key.clone(),
                NativeIconDef {
                    g: glyph_key,
                    c: safe_color.to_owned(),
                },
            );
            defs.insert(def_id.clone(), icon_key);
        }
    }

    if defs.is_empty() {
        if saw_font_glyph_only {
            return Err(
                "This VS Code icon theme uses icon font glyphs, but no loadable WOFF/TTF/OTF font file was found next to the theme JSON."
                    .to_owned(),
            );
        }
        return Err("No loadable SVG icons found in VS Code icon theme".to_owned());
    }

    let mut dark = AppearanceIconIdSet::default();
    populate_vscode_section(obj, &defs, &mut dark);

    let mut light = AppearanceIconIdSet::default();
    if let Some(light_section) = obj.get("light").and_then(Value::as_object) {
        populate_vscode_section(light_section, &defs, &mut light);
    }

    Ok(build_pack_from_appearances(
        theme_id,
        display_name,
        glyphs,
        icons,
        svgs,
        dark,
        light,
    ))
}

/// Auto-detects native [`NativeIconPack`], Zed, or VS Code icon theme JSON and
/// converts it into a self-contained [`NativeIconPack`].
pub fn convert_any_icon_theme_to_native_pack(
    theme_id: &str,
    display_name: &str,
    json_str: &str,
    load_svg: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<NativeIconPack, String> {
    let cleaned = strip_jsonc(json_str);
    let root: Value =
        serde_json::from_str(&cleaned).map_err(|err| format!("Invalid icon theme JSON: {err}"))?;
    let Some(obj) = root.as_object() else {
        return Err("Icon theme JSON root must be an object".to_owned());
    };

    if obj.get("iconDefinitions").is_some() {
        return convert_vscode_icon_theme_to_native_pack(
            theme_id,
            display_name,
            &cleaned,
            load_svg,
        );
    }
    if obj.get("themes").is_some() {
        return convert_zed_icon_theme_to_native_pack(theme_id, &cleaned, load_svg);
    }
    if obj.get("svgs").is_some() || obj.get("glyphs").is_some() {
        let mut pack: NativeIconPack = serde_json::from_value(root)
            .map_err(|err| format!("Invalid native icon pack JSON: {err}"))?;
        if pack.id.as_deref().is_none_or(|s| s.trim().is_empty()) {
            pack.id = Some(theme_id.to_owned());
        }
        if pack.name.trim().is_empty() {
            pack.name = display_name.to_owned();
        }
        return Ok(pack);
    }
    Err(
        "Unrecognized icon theme JSON (expected Zed `themes[]` or VS Code `iconDefinitions`)"
            .to_owned(),
    )
}

/// Parses a Zed `icon_themes/*.json` payload directly into a [`FileIconTheme`].
pub fn parse_zed_icon_theme_json(
    theme_id: &str,
    json_str: &str,
    load_svg: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<FileIconTheme, String> {
    let pack = convert_zed_icon_theme_to_native_pack(theme_id, json_str, load_svg)?;
    Ok(pack.to_file_icon_theme(theme_id))
}

/// Parses a VS Code `*icon-theme.json` payload directly into a [`FileIconTheme`].
pub fn parse_vscode_icon_theme_json(
    theme_id: &str,
    display_name: &str,
    json_str: &str,
    load_svg: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<FileIconTheme, String> {
    let pack =
        convert_vscode_icon_theme_to_native_pack(theme_id, display_name, json_str, load_svg)?;
    Ok(pack.to_file_icon_theme(theme_id))
}

/// Auto-detects Zed vs VS Code icon theme JSON and parses it into a [`FileIconTheme`].
pub fn parse_any_icon_theme_json(
    theme_id: &str,
    display_name: &str,
    json_str: &str,
    load_svg: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<FileIconTheme, String> {
    let pack = convert_any_icon_theme_to_native_pack(theme_id, display_name, json_str, load_svg)?;
    Ok(pack.to_file_icon_theme(theme_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_icon::ResolvedFileIcon;

    fn fake_svg(rel: &str) -> Option<Vec<u8>> {
        Some(format!("<svg data-src=\"{rel}\"/>").into_bytes())
    }

    #[test]
    fn rejects_parent_traversal_and_absolute_paths() {
        assert_eq!(
            normalize_theme_asset_rel_path("./icons/rust.svg").as_deref(),
            Some("icons/rust.svg")
        );
        assert!(normalize_theme_asset_rel_path("../secret.svg").is_none());
        assert!(normalize_theme_asset_rel_path("/etc/passwd").is_none());
    }

    #[test]
    fn parses_zed_icon_theme_merging_dark_and_light_into_native_pack() {
        let zed_json = r##"{
            "name": "Test Zed Pack",
            "themes": [
                {
                    "name": "Test Zed Dark",
                    "appearance": "dark",
                    "directory_icons": {
                        "collapsed": "./icons/folder-dark.svg",
                        "expanded": "./icons/folder-open-dark.svg"
                    },
                    "named_directory_icons": {
                        "src": {
                            "collapsed": "./icons/src.svg",
                            "expanded": "./icons/src-open.svg"
                        }
                    },
                    "file_stems": { "Makefile": "make" },
                    "file_suffixes": { "rs": "rust", "ts": "ts" },
                    "file_icons": {
                        "default": { "path": "./icons/file.svg" },
                        "make": { "path": "./icons/make.svg" },
                        "rust": { "path": "./icons/rust-dark.svg" },
                        "ts": { "path": "./icons/ts.svg" },
                        "unused": { "path": "./icons/unused.svg" }
                    }
                },
                {
                    "name": "Test Zed Light",
                    "appearance": "light",
                    "file_suffixes": { "rs": "rust" },
                    "file_icons": {
                        "rust": { "path": "./icons/rust-light.svg" }
                    }
                }
            ]
        }"##;

        let pack =
            convert_any_icon_theme_to_native_pack("test.zed", "Fallback", zed_json, &mut fake_svg)
                .expect("convert Zed icon theme");
        assert_eq!(pack.name, "Test Zed Pack");
        assert!(
            !pack.svgs.values().any(|s| s.contains("unused.svg")),
            "unreferenced SVGs should be pruned"
        );

        // Round-trip through JSON to verify self-contained serialization.
        let serialized = serde_json::to_string(&pack).expect("serialize pack");
        let reloaded: NativeIconPack = serde_json::from_str(&serialized).expect("deserialize pack");
        let theme = reloaded.to_file_icon_theme("test.zed");

        let dark_rs = theme
            .resolve("src/main.rs", "main.rs", false, false, true)
            .expect("dark rs");
        let light_rs = theme
            .resolve("src/main.rs", "main.rs", false, false, false)
            .expect("light rs");
        assert_ne!(dark_rs, light_rs);
        assert!(
            theme
                .resolve("Makefile", "Makefile", false, false, true)
                .is_some()
        );
        assert!(theme.resolve("src", "src", true, false, true).is_some());
        assert!(theme.resolve("src", "src", true, true, true).is_some());
    }

    #[test]
    fn parses_vscode_svg_icon_theme_and_rejects_font_only_theme() {
        let vsc_svg = r##"{
            "iconDefinitions": {
                "_file": { "iconPath": "./icons/file.svg" },
                "_folder": { "iconPath": "./icons/folder.svg" },
                "_ts": { "iconPath": "./icons/ts.svg" },
                "_ts_light": { "iconPath": "./icons/ts-light.svg" }
            },
            "file": "_file",
            "folder": "_folder",
            "fileExtensions": { "ts": "_ts" },
            "light": {
                "fileExtensions": { "ts": "_ts_light" }
            }
        }"##;

        let theme = parse_any_icon_theme_json("test.vsc", "VS Code Pack", vsc_svg, &mut fake_svg)
            .expect("parse VS Code icon theme");
        assert_ne!(
            theme.resolve("index.ts", "index.ts", false, false, true),
            theme.resolve("index.ts", "index.ts", false, false, false)
        );
        assert!(theme.resolve("any", "any", true, false, true).is_some());

        let vsc_font_only = r##"{
            "iconDefinitions": {
                "_ts": { "fontCharacter": "\\E099", "fontColor": "#519aba" }
            },
            "fileExtensions": { "ts": "_ts" }
        }"##;
        let err = parse_any_icon_theme_json("test.seti", "Seti", vsc_font_only, &mut fake_svg)
            .expect_err("font-only theme should fail with guidance");
        assert!(err.contains("font glyphs"));
    }

    #[test]
    fn expands_vscode_language_ids_without_overriding_explicit_entries() {
        let vsc_json = r##"{
            "iconDefinitions": {
                "_file": { "iconPath": "../icons/file.svg" },
                "_html": { "iconPath": "../icons/html.svg" },
                "_ts": { "iconPath": "../icons/ts.svg" },
                "_js": { "iconPath": "../icons/js.svg" },
                "_json": { "iconPath": "../icons/json.svg" },
                "_npm": { "iconPath": "../icons/npm.svg" },
                "_git": { "iconPath": "../icons/git.svg" }
            },
            "file": "_file",
            "fileNames": {
                "package.json": "_npm"
            },
            "languageIds": {
                "html": "_html",
                "typescript": "_ts",
                "javascript": "_js",
                "json": "_json",
                "ignore": "_git"
            }
        }"##;

        let theme = parse_any_icon_theme_json("test.langids", "Seti Like", vsc_json, &mut fake_svg)
            .expect("parse VS Code theme with languageIds and ../ paths");

        let resolve_path = |p: &str| match theme.resolve(p, p, false, false, true).unwrap() {
            ResolvedFileIcon::SvgAsset { path, .. } => path.to_string(),
            other => panic!("expected SvgAsset, got {other:?}"),
        };

        assert!(resolve_path("index.html").contains("icons_html"));
        assert!(resolve_path("app.ts").contains("icons_ts"));
        assert!(resolve_path("eslint.config.mjs").contains("icons_js"));
        assert!(resolve_path(".gitignore").contains("icons_git"));
        assert!(resolve_path("data.json").contains("icons_json"));
        // Explicit fileNames entry must win over languageIds["json"].
        assert!(resolve_path("package.json").contains("icons_npm"));
    }
}

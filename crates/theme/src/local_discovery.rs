#[cfg(not(target_family = "wasm"))]
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
#[cfg(not(target_family = "wasm"))]
use std::sync::atomic::{AtomicU64, Ordering};

use gpui_kit::component::ThemeConfig;
use serde::{Deserialize, Serialize};

use crate::builtin_vscode_icons::NativeIconPack;
use crate::file_icon::FileIconTheme;

#[cfg(not(target_family = "wasm"))]
use super::color_importers::{
    parse_any_color_theme_json, parse_any_color_theme_json_with_resolver,
};
#[cfg(not(target_family = "wasm"))]
use super::icon_importers::convert_any_icon_theme_to_native_pack;

/// Maximum byte size allowed for a single color or icon theme JSON file (4 MiB).
#[cfg(not(target_family = "wasm"))]
const MAX_THEME_JSON_BYTES: u64 = 4 * 1024 * 1024;
/// Maximum byte size allowed for a single imported icon SVG/font/raster asset (2 MiB).
#[cfg(not(target_family = "wasm"))]
const MAX_ICON_ASSET_BYTES: u64 = 2 * 1024 * 1024;
/// Maximum number of VS Code `"include"` parent hops resolved for a single theme.
#[cfg(not(target_family = "wasm"))]
const MAX_COLOR_THEME_INCLUDE_DEPTH: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExternalEditorKind {
    VsCode,
    Zed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExternalThemeKind {
    ColorTheme,
    IconTheme,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredExternalTheme {
    pub app_id: String,
    pub app_label: String,
    pub editor: ExternalEditorKind,
    pub kind: ExternalThemeKind,
    pub display_name: String,
    pub json_path: PathBuf,
    pub root_dir: PathBuf,
}

#[cfg(not(target_family = "wasm"))]
fn fnv1a_32(input: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for &b in input.as_bytes() {
        hash ^= u32::from(b);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

#[cfg(not(target_family = "wasm"))]
fn sanitize_filename(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut had_lossy_char = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
            out.push(ch.to_ascii_lowercase());
        } else if matches!(ch, ' ' | '.' | '/') {
            if !out.ends_with('-') {
                out.push('-');
            }
        } else {
            had_lossy_char = true;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        format!("custom-theme-{:08x}", fnv1a_32(name))
    } else if had_lossy_char {
        format!("{trimmed}-{:08x}", fnv1a_32(name))
    } else {
        trimmed.to_owned()
    }
}

#[cfg(not(target_family = "wasm"))]
fn icon_theme_slug(id: &str) -> String {
    let stripped = id.strip_prefix("imported.").unwrap_or(id);
    sanitize_filename(stripped)
}

#[cfg(not(target_family = "wasm"))]
fn read_bounded_bytes(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path)
        .map_err(|err| format!("Failed to read {}: {err}", path.display()))?;
    if let Ok(meta) = file.metadata()
        && meta.len() > max_bytes
    {
        return Err(format!(
            "File {} exceeds maximum allowed size of {} bytes",
            path.display(),
            max_bytes
        ));
    }
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|err| format!("Failed to read {}: {err}", path.display()))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!(
            "File {} exceeds maximum allowed size of {} bytes",
            path.display(),
            max_bytes
        ));
    }
    Ok(buf)
}

#[cfg(not(target_family = "wasm"))]
fn read_bounded_string(path: &Path, max_bytes: u64) -> Result<String, String> {
    let bytes = read_bounded_bytes(path, max_bytes)?;
    String::from_utf8(bytes)
        .map_err(|err| format!("File {} is not valid UTF-8: {err}", path.display()))
}

#[cfg(not(target_family = "wasm"))]
fn write_atomic_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let parent = path
        .parent()
        .ok_or_else(|| format!("Target path has no parent directory: {}", path.display()))?;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("theme.json");
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(".{file_name}.tmp.{}.{seq}", std::process::id()));

    let write_res = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!(
            "Failed to write temp file {}: {err}",
            tmp_path.display()
        ));
    }

    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!(
            "Failed to atomically replace {}: {err}",
            path.display()
        ));
    }
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
fn home_dir() -> Option<PathBuf> {
    githunk_util::path::home_dir_from_env()
}

#[cfg(not(target_family = "wasm"))]
fn config_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        home_dir().map(|h| h.join("Library").join("Application Support"))
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .or_else(|| home_dir().map(|h| h.join("AppData").join("Roaming")))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home_dir().map(|h| h.join(".config")))
    }
}

/// Returns GitHunk's user themes root directory (`<config_dir>/githunk/themes`) on desktop.
#[cfg(not(target_family = "wasm"))]
pub fn user_themes_dir() -> Option<PathBuf> {
    let base = config_dir()?;
    Some(base.join("githunk").join("themes"))
}

#[cfg(target_family = "wasm")]
pub fn user_themes_dir() -> Option<PathBuf> {
    None
}

/// Returns GitHunk's user color themes directory (`<config_dir>/githunk/themes/color`) on desktop.
#[cfg(not(target_family = "wasm"))]
pub fn user_color_themes_dir() -> Option<PathBuf> {
    Some(user_themes_dir()?.join("color"))
}

#[cfg(target_family = "wasm")]
pub fn user_color_themes_dir() -> Option<PathBuf> {
    None
}

/// Returns GitHunk's user icon themes directory (`<config_dir>/githunk/themes/icons`) on desktop.
#[cfg(not(target_family = "wasm"))]
pub fn user_icon_themes_dir() -> Option<PathBuf> {
    Some(user_themes_dir()?.join("icons"))
}

#[cfg(target_family = "wasm")]
pub fn user_icon_themes_dir() -> Option<PathBuf> {
    None
}

/// Persists a user-created or imported color [`ThemeConfig`] to `<config_dir>/githunk/themes/color/<slug>.json`.
#[cfg(not(target_family = "wasm"))]
pub fn save_user_color_theme(config: &ThemeConfig) -> Result<PathBuf, String> {
    let dir =
        user_color_themes_dir().ok_or_else(|| "Unable to resolve config directory".to_owned())?;
    std::fs::create_dir_all(&dir)
        .map_err(|err| format!("Failed to create color themes dir: {err}"))?;
    let file_path = dir.join(format!("{}.json", sanitize_filename(config.name.as_ref())));
    let json = serde_json::to_string_pretty(config)
        .map_err(|err| format!("Failed to serialize theme config: {err}"))?;
    write_atomic_bytes(&file_path, json.as_bytes())?;
    Ok(file_path)
}

#[cfg(target_family = "wasm")]
pub fn save_user_color_theme(_config: &ThemeConfig) -> Result<PathBuf, String> {
    Ok(PathBuf::new())
}

/// Deletes a persisted user color theme file by theme name.
#[cfg(not(target_family = "wasm"))]
pub fn delete_user_color_theme_file(name: &str) -> Result<bool, String> {
    let Some(dir) = user_color_themes_dir() else {
        return Ok(false);
    };
    let candidate = dir.join(format!("{}.json", sanitize_filename(name)));
    if candidate.is_file() {
        std::fs::remove_file(&candidate)
            .map_err(|err| format!("Failed to delete {}: {err}", candidate.display()))?;
        return Ok(true);
    }
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Ok(false);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(content) = read_bounded_string(&path, MAX_THEME_JSON_BYTES) else {
            continue;
        };
        let fallback = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Custom Theme");
        if let Ok(configs) = parse_any_color_theme_json(&content, fallback)
            && configs.len() == 1
            && configs[0].name.as_ref() == name
        {
            std::fs::remove_file(&path)
                .map_err(|err| format!("Failed to delete {}: {err}", path.display()))?;
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(target_family = "wasm")]
pub fn delete_user_color_theme_file(_name: &str) -> Result<bool, String> {
    Ok(false)
}

/// Loads all persisted user color themes from `<config_dir>/githunk/themes/color/*.json`.
#[cfg(not(target_family = "wasm"))]
pub fn load_user_color_themes() -> Vec<ThemeConfig> {
    let Some(dir) = user_color_themes_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    paths.sort();

    let mut out = Vec::new();
    for path in paths {
        let content = match read_bounded_string(&path, MAX_THEME_JSON_BYTES) {
            Ok(c) => c,
            Err(err) => {
                log::warn!("Skipping user color theme {}: {err}", path.display());
                continue;
            }
        };
        let fallback_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Custom Theme");
        match parse_any_color_theme_json(&content, fallback_name) {
            Ok(mut configs) => out.append(&mut configs),
            Err(err) => log::warn!("Skipping user color theme {}: {err}", path.display()),
        }
    }
    out
}

#[cfg(target_family = "wasm")]
pub fn load_user_color_themes() -> Vec<ThemeConfig> {
    Vec::new()
}

/// Persists a converted [`NativeIconPack`] as a self-contained single JSON file
/// under `<config_dir>/githunk/themes/icons/<slug>.json`.
#[cfg(not(target_family = "wasm"))]
pub fn save_user_icon_theme(pack: &NativeIconPack) -> Result<PathBuf, String> {
    let dir =
        user_icon_themes_dir().ok_or_else(|| "Unable to resolve config directory".to_owned())?;
    std::fs::create_dir_all(&dir)
        .map_err(|err| format!("Failed to create icon themes dir: {err}"))?;
    let slug = pack
        .id
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(icon_theme_slug)
        .unwrap_or_else(|| sanitize_filename(&pack.name));
    let file_path = dir.join(format!("{slug}.json"));
    let json = serde_json::to_string(pack)
        .map_err(|err| format!("Failed to serialize icon pack: {err}"))?;
    write_atomic_bytes(&file_path, json.as_bytes())?;
    Ok(file_path)
}

#[cfg(target_family = "wasm")]
pub fn save_user_icon_theme(_pack: &NativeIconPack) -> Result<PathBuf, String> {
    Ok(PathBuf::new())
}

/// Deletes a persisted user icon theme JSON file by theme `id`.
#[cfg(not(target_family = "wasm"))]
pub fn delete_user_icon_theme_file(id: &str) -> Result<bool, String> {
    let Some(dir) = user_icon_themes_dir() else {
        return Ok(false);
    };
    let candidate = dir.join(format!("{}.json", icon_theme_slug(id)));
    if candidate.is_file() {
        std::fs::remove_file(&candidate)
            .map_err(|err| format!("Failed to delete {}: {err}", candidate.display()))?;
        return Ok(true);
    }
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Ok(false);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(content) = read_bounded_string(&path, MAX_THEME_JSON_BYTES)
            && let Ok(pack) = serde_json::from_str::<NativeIconPack>(&content)
            && pack.id.as_deref() == Some(id)
        {
            std::fs::remove_file(&path)
                .map_err(|err| format!("Failed to delete {}: {err}", path.display()))?;
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(target_family = "wasm")]
pub fn delete_user_icon_theme_file(_id: &str) -> Result<bool, String> {
    Ok(false)
}

/// Loads raw persisted user [`NativeIconPack`] entries from
/// `<config_dir>/githunk/themes/icons/*.json` without registering their dynamic
/// SVG/image assets into global memory yet.
#[cfg(not(target_family = "wasm"))]
pub fn load_user_icon_packs() -> Vec<(String, NativeIconPack)> {
    let Some(dir) = user_icon_themes_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    paths.sort();

    let mut out = Vec::new();
    for path in paths {
        let content = match read_bounded_string(&path, MAX_THEME_JSON_BYTES) {
            Ok(c) => c,
            Err(err) => {
                log::warn!("Skipping user icon theme {}: {err}", path.display());
                continue;
            }
        };
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("custom-icons");
        let fallback_id = format!("imported.{stem}");
        match serde_json::from_str::<NativeIconPack>(&content) {
            Ok(pack) => {
                let id = pack
                    .id
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_owned)
                    .unwrap_or(fallback_id);
                out.push((id, pack));
            }
            Err(err) => log::warn!("Skipping user icon theme {}: {err}", path.display()),
        }
    }
    out
}

#[cfg(target_family = "wasm")]
pub fn load_user_icon_packs() -> Vec<(String, NativeIconPack)> {
    Vec::new()
}

/// Loads all persisted user icon themes from `<config_dir>/githunk/themes/icons/*.json`.
#[cfg(not(target_family = "wasm"))]
pub fn load_user_icon_themes() -> Vec<FileIconTheme> {
    load_user_icon_packs()
        .into_iter()
        .map(|(id, pack)| pack.to_file_icon_theme(&id))
        .collect()
}

#[cfg(target_family = "wasm")]
pub fn load_user_icon_themes() -> Vec<FileIconTheme> {
    Vec::new()
}

/// Imports one or more color themes from a local JSON/JSONC file (gpui-kit,
/// Zed, or VS Code), recursively resolving relative VS Code `"include"` parent
/// theme files contained within the theme's directory.
#[cfg(not(target_family = "wasm"))]
pub fn import_color_themes_from_file(path: &Path) -> Result<Vec<ThemeConfig>, String> {
    let content = read_bounded_string(path, MAX_THEME_JSON_BYTES)?;
    let fallback_name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Imported Theme");
    let canon_entry = std::fs::canonicalize(path)
        .map_err(|err| format!("Failed to resolve {}: {err}", path.display()))?;
    let canon_root = canon_entry
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "Color theme path has no parent directory".to_owned())?;
    let mut current_dir = canon_root.clone();
    let mut visited = std::collections::HashSet::new();
    visited.insert(canon_entry);
    let mut include_hops = 0usize;

    parse_any_color_theme_json_with_resolver(&content, fallback_name, &mut |rel| {
        if include_hops >= MAX_COLOR_THEME_INCLUDE_DEPTH {
            return None;
        }
        let normalized = rel.trim_start_matches("./");
        let candidate = current_dir.join(normalized);
        let canon = std::fs::canonicalize(&candidate).ok()?;
        if !canon.starts_with(&canon_root) {
            return None;
        }
        if !visited.insert(canon.clone()) {
            return None;
        }
        let raw = read_bounded_string(&canon, MAX_THEME_JSON_BYTES).ok()?;
        include_hops += 1;
        if let Some(parent) = canon.parent() {
            current_dir = parent.to_path_buf();
        }
        Some(raw)
    })
}

#[cfg(target_family = "wasm")]
pub fn import_color_themes_from_file(_path: &Path) -> Result<Vec<ThemeConfig>, String> {
    Err("Importing local files is only supported on Desktop".to_owned())
}

/// Imports a Zed or VS Code file icon theme from a local JSON file, converts
/// it once into a self-contained pruned [`NativeIconPack`], and resolves
/// relative SVG/font paths strictly inside `root_dir` (defaulting to the JSON's
/// parent dir, or extension root for Zed `icon_themes/*.json`).
#[cfg(not(target_family = "wasm"))]
pub fn import_icon_theme_from_file(
    json_path: &Path,
    root_dir: Option<&Path>,
    display_name: Option<&str>,
) -> Result<NativeIconPack, String> {
    let content = read_bounded_string(json_path, MAX_THEME_JSON_BYTES)?;
    let json_dir = json_path
        .parent()
        .ok_or_else(|| "Icon theme path has no parent directory".to_owned())?;

    // Zed icon themes live in `<ext_root>/icon_themes/<name>.json` and resolve
    // `./icons/...` relative to `<ext_root>`.
    let inferred_root = if let Some(root) = root_dir {
        root.to_path_buf()
    } else if json_dir
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("icon_themes"))
    {
        json_dir.parent().unwrap_or(json_dir).to_path_buf()
    } else {
        json_dir.to_path_buf()
    };

    let fallback_label = display_name
        .filter(|s| !s.trim().is_empty())
        .or_else(|| json_path.file_stem().and_then(|s| s.to_str()))
        .unwrap_or("Imported Icons");
    let theme_id = format!("imported.{}", sanitize_filename(fallback_label));

    let canon_root = std::fs::canonicalize(&inferred_root).map_err(|err| {
        format!(
            "Failed to resolve icon theme root {}: {err}",
            inferred_root.display()
        )
    })?;

    let mut pack =
        convert_any_icon_theme_to_native_pack(&theme_id, fallback_label, &content, &mut |rel| {
            let candidates = if rel.starts_with("..") {
                [json_dir.join(rel), inferred_root.join(rel)]
            } else {
                [inferred_root.join(rel), json_dir.join(rel)]
            };
            for candidate in candidates {
                let Ok(canon) = std::fs::canonicalize(&candidate) else {
                    continue;
                };
                if !canon.starts_with(&canon_root) {
                    continue;
                }
                if let Ok(bytes) = read_bounded_bytes(&canon, MAX_ICON_ASSET_BYTES) {
                    return Some(bytes);
                }
            }
            None
        })?;

    pack.id = Some(theme_id);
    if let Some(explicit_name) = display_name.filter(|s| !s.trim().is_empty()) {
        pack.name = explicit_name.to_owned();
    }
    Ok(pack)
}

#[cfg(target_family = "wasm")]
pub fn import_icon_theme_from_file(
    _json_path: &Path,
    _root_dir: Option<&Path>,
    _display_name: Option<&str>,
) -> Result<NativeIconPack, String> {
    Err("Importing local icon themes is only supported on Desktop".to_owned())
}

/// Scans all supported local external editors (VS Code, Cursor, Windsurf,
/// Trae, Qoder, Antigravity, Zed) via `githunk-external-apps`' unified
/// discovery & manifest parsing API.
#[cfg(not(target_family = "wasm"))]
pub fn scan_local_editor_themes() -> Vec<DiscoveredExternalTheme> {
    githunk_external_apps::discover_external_themes()
        .into_iter()
        .map(|entry| DiscoveredExternalTheme {
            app_id: entry.app_id,
            app_label: entry.app_label,
            editor: match entry.format {
                githunk_external_apps::ExternalThemeFormat::VsCode => ExternalEditorKind::VsCode,
                githunk_external_apps::ExternalThemeFormat::Zed => ExternalEditorKind::Zed,
            },
            kind: match entry.kind {
                githunk_external_apps::ExternalThemeKind::ColorTheme => {
                    ExternalThemeKind::ColorTheme
                }
                githunk_external_apps::ExternalThemeKind::IconTheme => ExternalThemeKind::IconTheme,
            },
            display_name: entry.display_name,
            json_path: entry.json_path,
            root_dir: entry.root_dir,
        })
        .collect()
}

#[cfg(target_family = "wasm")]
pub fn scan_local_editor_themes() -> Vec<DiscoveredExternalTheme> {
    Vec::new()
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let id = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "githunk-theme-local-{label}-{}-{id}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn sanitize_filename_keeps_ascii_clean_and_avoids_cjk_or_punctuation_collisions() {
        assert_eq!(sanitize_filename("One Dark"), "one-dark");
        assert_eq!(sanitize_filename("My_Theme-2"), "my_theme-2");
        let cjk_a = sanitize_filename("暗夜蓝");
        let cjk_b = sanitize_filename("暖纸浅色");
        assert!(cjk_a.starts_with("custom-theme-"));
        assert!(cjk_b.starts_with("custom-theme-"));
        assert_ne!(cjk_a, cjk_b);
        assert_ne!(
            sanitize_filename("My Theme!"),
            sanitize_filename("My Theme?")
        );
    }

    #[test]
    fn color_theme_include_cannot_escape_theme_directory() {
        let root = TempDir::new("include-escape");
        let themes_dir = root.0.join("themes");
        std::fs::create_dir_all(&themes_dir).unwrap();
        // Outside file containing a distinct background color
        std::fs::write(
            root.0.join("outside.json"),
            r##"{"type":"dark","colors":{"editor.background":"#112233"}}"##,
        )
        .unwrap();
        let child = themes_dir.join("child.json");
        std::fs::write(
            &child,
            r##"{"name":"Child","type":"dark","include":"../outside.json","colors":{"editor.foreground":"#abcdef"}}"##,
        )
        .unwrap();

        let imported = import_color_themes_from_file(&child).expect("child theme parses");
        assert_eq!(imported.len(), 1);
        assert_ne!(
            imported[0].colors.background.as_deref(),
            Some("#112233"),
            "parent include outside theme directory must not be loaded"
        );
    }

    #[test]
    fn oversized_theme_json_is_rejected() {
        let root = TempDir::new("oversized");
        let big = root.0.join("huge.json");
        let payload = vec![b' '; (MAX_THEME_JSON_BYTES as usize) + 64];
        std::fs::write(&big, payload).unwrap();

        let err = import_color_themes_from_file(&big).expect_err("must reject >4 MiB theme");
        assert!(err.contains("exceeds maximum allowed size"));
    }

    #[test]
    fn write_atomic_bytes_replaces_file_without_leaving_temp_files() {
        let root = TempDir::new("atomic");
        let target = root.0.join("theme.json");
        write_atomic_bytes(&target, b"{\"v\":1}").expect("first atomic write");
        write_atomic_bytes(&target, b"{\"v\":2}").expect("second atomic write");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "{\"v\":2}");

        let entries: Vec<_> = std::fs::read_dir(&root.0)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["theme.json"]);
    }
}

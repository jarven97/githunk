use std::collections::HashSet;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

mod scanners;
#[cfg(test)]
mod tests;

use self::scanners::*;
use crate::specs::EXTERNAL_APP_SPECS;

/// Extension / theme storage format used by an external editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExternalThemeFormat {
    VsCode,
    Zed,
}

/// Whether a discovered external theme provides UI/syntax colors or file icons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExternalThemeKind {
    ColorTheme,
    IconTheme,
}

/// A local directory on disk containing themes or extensions for an installed
/// external editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalThemeSourceDir {
    pub app_id: &'static str,
    pub app_label: &'static str,
    pub format: ExternalThemeFormat,
    pub dir: PathBuf,
    pub is_bundled: bool,
}

/// A single color theme or file icon theme discovered inside an external
/// editor's local extension or user theme directory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalThemeEntry {
    pub app_id: String,
    pub app_label: String,
    pub format: ExternalThemeFormat,
    pub kind: ExternalThemeKind,
    pub display_name: String,
    pub json_path: PathBuf,
    pub root_dir: PathBuf,
}

#[derive(Clone, Debug)]
pub(super) struct ScannedCandidate {
    entry: ExternalThemeEntry,
    match_keys: Vec<String>,
}

/// Discovers existing theme and extension directories (both user-installed and
/// editor-bundled) for all supported external editors (VS Code, Cursor,
/// Windsurf, Trae, Qoder, Antigravity, Zed).
pub fn discover_installed_theme_sources() -> Vec<ExternalThemeSourceDir> {
    let mut seen_dirs = HashSet::new();
    let mut sources = Vec::new();

    let mut push_dir = |app_id: &'static str,
                        app_label: &'static str,
                        format: ExternalThemeFormat,
                        dir: PathBuf,
                        is_bundled: bool| {
        if !dir.is_dir() {
            return;
        }
        let dedup_key = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        if seen_dirs.insert(dedup_key) {
            sources.push(ExternalThemeSourceDir {
                app_id,
                app_label,
                format,
                dir,
                is_bundled,
            });
        }
    };

    // 1. User-installed extension / theme directories (highest priority).
    if let Some(home) = home_dir() {
        for spec in EXTERNAL_APP_SPECS {
            let Some(format) = spec.theme_format else {
                continue;
            };
            let candidates: Vec<PathBuf> = match format {
                ExternalThemeFormat::VsCode => spec
                    .vscode_ext_dir_names
                    .iter()
                    .map(|dot_dir| home.join(dot_dir).join("extensions"))
                    .collect(),
                ExternalThemeFormat::Zed => zed_theme_dirs(&home),
            };
            for dir in candidates {
                push_dir(spec.id, spec.default_label, format, dir, false);
            }
        }
    }

    // 2. Bundled extension directories inside installed VS Code-family apps
    //    (e.g. `<App>.app/Contents/Resources/app/extensions` on macOS).
    for app in crate::installed_apps() {
        let Some(spec) = EXTERNAL_APP_SPECS.iter().find(|s| s.id == app.id) else {
            continue;
        };
        if spec.theme_format != Some(ExternalThemeFormat::VsCode) {
            continue;
        }
        let Some(target) = app.target_path.as_deref() else {
            continue;
        };
        for dir in vscode_bundled_extensions_dirs(target) {
            push_dir(
                spec.id,
                spec.default_label,
                ExternalThemeFormat::VsCode,
                dir,
                true,
            );
        }
    }

    sources
}

/// Scans a single external editor theme/extension directory and parses its
/// manifests (`package.json` for VS Code-family editors; `themes/*.json` and
/// `icon_themes/*.json` for Zed).
pub fn scan_theme_source_dir(source: &ExternalThemeSourceDir) -> Vec<ExternalThemeEntry> {
    scan_candidates_in_source(source)
        .into_iter()
        .map(|c| c.entry)
        .collect()
}

fn scan_candidates_in_source(source: &ExternalThemeSourceDir) -> Vec<ScannedCandidate> {
    match source.format {
        ExternalThemeFormat::VsCode => scan_vscode_extensions_dir(source),
        ExternalThemeFormat::Zed => scan_zed_dir(source),
    }
}

#[derive(Default, Debug)]
struct ActiveEditorThemes {
    color_names: Vec<String>,
    icon_names: Vec<String>,
    icon_theme_explicitly_disabled: bool,
}

fn push_unique_non_empty(target: &mut Vec<String>, value: Option<&str>) {
    let Some(s) = value.map(str::trim).filter(|s| !s.is_empty()) else {
        return;
    };
    if !target
        .iter()
        .any(|existing| existing.eq_ignore_ascii_case(s))
    {
        target.push(s.to_owned());
    }
}

fn parse_vscode_active_themes_json(content: &str) -> ActiveEditorThemes {
    let mut active = ActiveEditorThemes::default();
    let Some(root) = parse_jsonc(content) else {
        return active;
    };
    let Some(obj) = root.as_object() else {
        return active;
    };
    let auto_detect = obj
        .get("window.autoDetectColorScheme")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if auto_detect {
        push_unique_non_empty(
            &mut active.color_names,
            obj.get("workbench.preferredDarkColorTheme")
                .and_then(|v| v.as_str()),
        );
        push_unique_non_empty(
            &mut active.color_names,
            obj.get("workbench.preferredLightColorTheme")
                .and_then(|v| v.as_str()),
        );
    }
    push_unique_non_empty(
        &mut active.color_names,
        obj.get("workbench.colorTheme").and_then(|v| v.as_str()),
    );
    match obj.get("workbench.iconTheme") {
        Some(serde_json::Value::Null) => {
            active.icon_theme_explicitly_disabled = true;
        }
        Some(val) => {
            push_unique_non_empty(&mut active.icon_names, val.as_str());
        }
        None => {}
    }
    active
}

fn extract_zed_theme_setting(val: &serde_json::Value, out: &mut Vec<String>) {
    if let Some(s) = val.as_str() {
        push_unique_non_empty(out, Some(s));
        return;
    }
    let Some(obj) = val.as_object() else {
        return;
    };
    let mode = obj.get("mode").and_then(|v| v.as_str()).unwrap_or("system");
    match mode {
        "light" => push_unique_non_empty(out, obj.get("light").and_then(|v| v.as_str())),
        "dark" => push_unique_non_empty(out, obj.get("dark").and_then(|v| v.as_str())),
        _ => {
            push_unique_non_empty(out, obj.get("dark").and_then(|v| v.as_str()));
            push_unique_non_empty(out, obj.get("light").and_then(|v| v.as_str()));
        }
    }
}

fn parse_zed_active_themes_json(content: &str) -> ActiveEditorThemes {
    let mut active = ActiveEditorThemes::default();
    let Some(root) = parse_jsonc(content) else {
        return active;
    };
    let Some(obj) = root.as_object() else {
        return active;
    };
    if let Some(theme_val) = obj.get("theme") {
        extract_zed_theme_setting(theme_val, &mut active.color_names);
    }
    if let Some(icon_val) = obj.get("icon_theme") {
        extract_zed_theme_setting(icon_val, &mut active.icon_names);
    }
    active
}

/// Merges ordered settings files (highest priority first, e.g. active profile
/// before root `User/settings.json`) so higher-priority overrides win while
/// unset fields inherit from lower-priority settings.
fn merge_ordered_active_themes(
    settings_paths: &[PathBuf],
    format: ExternalThemeFormat,
) -> ActiveEditorThemes {
    let mut active = ActiveEditorThemes::default();
    for path in settings_paths {
        let Ok(content) = std::fs::read_to_string(path) else {
            continue;
        };
        let parsed = match format {
            ExternalThemeFormat::VsCode => parse_vscode_active_themes_json(&content),
            ExternalThemeFormat::Zed => parse_zed_active_themes_json(&content),
        };
        if active.color_names.is_empty() {
            for name in parsed.color_names {
                push_unique_non_empty(&mut active.color_names, Some(&name));
            }
        }
        if active.icon_names.is_empty() && !active.icon_theme_explicitly_disabled {
            if parsed.icon_theme_explicitly_disabled {
                active.icon_theme_explicitly_disabled = true;
            } else {
                for name in parsed.icon_names {
                    push_unique_non_empty(&mut active.icon_names, Some(&name));
                }
            }
        }
    }
    active
}

fn find_matching_candidate(
    candidates: &[ScannedCandidate],
    kind: ExternalThemeKind,
    target_name: &str,
) -> Option<ExternalThemeEntry> {
    let needle = target_name.trim();
    if needle.is_empty() {
        return None;
    }
    for cand in candidates {
        if cand.entry.kind != kind {
            continue;
        }
        if cand
            .match_keys
            .iter()
            .any(|k| k.eq_ignore_ascii_case(needle))
        {
            let mut entry = cand.entry.clone();
            // For Zed multi-theme files (e.g. `catppuccin.json` containing
            // `Catppuccin Mocha`), display the exact active theme name.
            if entry.format == ExternalThemeFormat::Zed {
                entry.display_name = needle.to_owned();
            }
            return Some(entry);
        }
    }
    None
}

fn resolve_default_fallback_candidate(
    candidates: &[ScannedCandidate],
    kind: ExternalThemeKind,
    fallbacks: &[&str],
    app_id: &str,
    app_label: &str,
) -> Option<ExternalThemeEntry> {
    for name in fallbacks {
        if let Some(entry) = find_matching_candidate(candidates, kind, name) {
            return Some(entry);
        }
    }
    if kind == ExternalThemeKind::ColorTheme {
        let id_lower = app_id.to_ascii_lowercase();
        let label_lower = app_label.to_ascii_lowercase();
        if let Some(cand) = candidates.iter().find(|c| {
            c.entry.kind == kind && {
                let n = c.entry.display_name.to_ascii_lowercase();
                (n.contains(&id_lower) || n.contains(&label_lower)) && n.contains("dark")
            }
        }) {
            return Some(cand.entry.clone());
        }
        if let Some(cand) = candidates.iter().find(|c| {
            c.entry.kind == kind && {
                let n = c.entry.display_name.to_ascii_lowercase();
                n.contains(&id_lower) || n.contains(&label_lower)
            }
        }) {
            return Some(cand.entry.clone());
        }
        if let Some(cand) = candidates.iter().find(|c| c.entry.kind == kind) {
            return Some(cand.entry.clone());
        }
    }
    None
}

/// Unified entry point: reads each installed editor's `settings.json` (and
/// active VS Code-family profile if configured) to find its **currently
/// applied** color theme and file icon theme, resolves them against that
/// editor's user + bundled extension directories (falling back to the editor's
/// built-in default when omitted in `settings.json`), and returns the active
/// [`ExternalThemeEntry`] items (typically 1 color theme + 1 icon theme per
/// editor).
pub fn discover_external_themes() -> Vec<ExternalThemeEntry> {
    let Some(home) = home_dir() else {
        return Vec::new();
    };
    let all_sources = discover_installed_theme_sources();
    let mut found = Vec::new();
    let mut seen_per_app: HashSet<(String, ExternalThemeKind, String)> = HashSet::new();

    for spec in EXTERNAL_APP_SPECS {
        let Some(format) = spec.theme_format else {
            continue;
        };
        let app_sources: Vec<&ExternalThemeSourceDir> =
            all_sources.iter().filter(|s| s.app_id == spec.id).collect();
        if app_sources.is_empty() {
            continue;
        }

        let settings_paths = match format {
            ExternalThemeFormat::VsCode => vscode_settings_paths(spec, &home),
            ExternalThemeFormat::Zed => zed_settings_paths(&home),
        };
        let active = merge_ordered_active_themes(&settings_paths, format);

        // Scan this editor's user extension dirs first, then bundled dirs.
        let mut candidates = Vec::new();
        for source in app_sources.iter().filter(|s| !s.is_bundled) {
            candidates.extend(scan_candidates_in_source(source));
        }
        for source in app_sources.iter().filter(|s| s.is_bundled) {
            candidates.extend(scan_candidates_in_source(source));
        }

        let mut matched_color = false;
        for color_name in &active.color_names {
            if let Some(entry) =
                find_matching_candidate(&candidates, ExternalThemeKind::ColorTheme, color_name)
            {
                matched_color = true;
                let key = (
                    entry.app_id.clone(),
                    entry.kind,
                    entry.display_name.to_lowercase(),
                );
                if seen_per_app.insert(key) {
                    found.push(entry);
                }
            } else {
                log::warn!(
                    "Active color theme `{color_name}` for {} was not found in scanned extension dirs",
                    spec.default_label
                );
            }
        }
        if !matched_color
            && active.color_names.is_empty()
            && let Some(entry) = resolve_default_fallback_candidate(
                &candidates,
                ExternalThemeKind::ColorTheme,
                spec.default_color_theme_fallbacks,
                spec.id,
                spec.default_label,
            )
        {
            let key = (
                entry.app_id.clone(),
                entry.kind,
                entry.display_name.to_lowercase(),
            );
            if seen_per_app.insert(key) {
                found.push(entry);
            }
        }

        let mut matched_icon = false;
        for icon_name in &active.icon_names {
            if let Some(entry) =
                find_matching_candidate(&candidates, ExternalThemeKind::IconTheme, icon_name)
            {
                matched_icon = true;
                let key = (
                    entry.app_id.clone(),
                    entry.kind,
                    entry.display_name.to_lowercase(),
                );
                if seen_per_app.insert(key) {
                    found.push(entry);
                }
            } else {
                log::warn!(
                    "Active icon theme `{icon_name}` for {} was not found in scanned extension dirs",
                    spec.default_label
                );
            }
        }
        if !matched_icon
            && active.icon_names.is_empty()
            && !active.icon_theme_explicitly_disabled
            && let Some(entry) = resolve_default_fallback_candidate(
                &candidates,
                ExternalThemeKind::IconTheme,
                spec.default_icon_theme_fallbacks,
                spec.id,
                spec.default_label,
            )
        {
            let key = (
                entry.app_id.clone(),
                entry.kind,
                entry.display_name.to_lowercase(),
            );
            if seen_per_app.insert(key) {
                found.push(entry);
            }
        }
    }

    found.sort_by(|a, b| {
        a.app_label
            .cmp(&b.app_label)
            .then_with(|| (a.kind as u8).cmp(&(b.kind as u8)))
            .then_with(|| {
                a.display_name
                    .to_lowercase()
                    .cmp(&b.display_name.to_lowercase())
            })
    });
    log::info!(
        "Discovered {} active external editor theme(s) across {} source dir(s)",
        found.len(),
        all_sources.len()
    );
    found
}

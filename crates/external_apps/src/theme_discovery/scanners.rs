use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::specs::ExternalAppSpec;

use super::{
    ExternalThemeEntry, ExternalThemeFormat, ExternalThemeKind, ExternalThemeSourceDir,
    ScannedCandidate, push_unique_non_empty,
};

pub(super) fn home_dir() -> Option<PathBuf> {
    githunk_util::path::home_dir_from_env()
}

pub(super) fn strip_jsonc(input: &str) -> String {
    let raw = input.trim_start_matches('\u{feff}');
    let bytes = raw.as_bytes();
    let mut no_comments = String::with_capacity(raw.len());
    let mut i = 0;
    let mut in_string = false;
    let mut escaped = false;

    while i < bytes.len() {
        if in_string {
            let ch = raw[i..].chars().next().unwrap();
            no_comments.push(ch);
            i += ch.len_utf8();
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        if bytes[i] == b'"' {
            in_string = true;
            no_comments.push('"');
            i += 1;
            continue;
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        let ch = raw[i..].chars().next().unwrap();
        no_comments.push(ch);
        i += ch.len_utf8();
    }

    // Strip trailing commas before `}` or `]`.
    let nc_bytes = no_comments.as_bytes();
    let mut out = String::with_capacity(no_comments.len());
    let mut j = 0;
    in_string = false;
    escaped = false;
    while j < nc_bytes.len() {
        if in_string {
            let ch = no_comments[j..].chars().next().unwrap();
            out.push(ch);
            j += ch.len_utf8();
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        if nc_bytes[j] == b'"' {
            in_string = true;
            out.push('"');
            j += 1;
            continue;
        }
        if nc_bytes[j] == b',' {
            let mut k = j + 1;
            while k < nc_bytes.len() && nc_bytes[k].is_ascii_whitespace() {
                k += 1;
            }
            if k < nc_bytes.len() && (nc_bytes[k] == b'}' || nc_bytes[k] == b']') {
                j += 1;
                continue;
            }
        }
        let ch = no_comments[j..].chars().next().unwrap();
        out.push(ch);
        j += ch.len_utf8();
    }
    out
}

pub(super) fn parse_jsonc(input: &str) -> Option<serde_json::Value> {
    serde_json::from_str(&strip_jsonc(input)).ok()
}

pub(super) fn zed_theme_dirs(
    #[cfg_attr(target_os = "windows", allow(unused_variables))] home: &Path,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(target_os = "macos")]
    {
        let app_support = home.join("Library").join("Application Support").join("Zed");
        dirs.push(app_support.join("extensions").join("installed"));
        dirs.push(app_support.join("themes"));
        dirs.push(home.join(".config").join("zed").join("themes"));
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            dirs.push(local.join("Zed").join("extensions").join("installed"));
        }
        if let Some(roaming) = std::env::var_os("APPDATA").map(PathBuf::from) {
            dirs.push(roaming.join("Zed").join("themes"));
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let data_dir = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local").join("share"));
        dirs.push(data_dir.join("zed").join("extensions").join("installed"));

        let config_dir = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"));
        dirs.push(config_dir.join("zed").join("themes"));
    }
    dirs
}

pub(super) fn zed_settings_paths(
    #[cfg_attr(target_os = "windows", allow(unused_variables))] home: &Path,
) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    #[cfg(target_os = "windows")]
    {
        if let Some(roaming) = std::env::var_os("APPDATA").map(PathBuf::from) {
            paths.push(roaming.join("Zed").join("settings.json"));
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
            paths.push(xdg.join("zed").join("settings.json"));
        }
        paths.push(home.join(".config").join("zed").join("settings.json"));
    }
    paths
}

pub(super) fn vscode_user_dirs(
    spec: &ExternalAppSpec,
    #[cfg_attr(target_os = "windows", allow(unused_variables))] home: &Path,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for dir_name in spec.vscode_app_support_dirs {
        #[cfg(target_os = "macos")]
        {
            dirs.push(
                home.join("Library")
                    .join("Application Support")
                    .join(dir_name)
                    .join("User"),
            );
        }
        #[cfg(target_os = "windows")]
        {
            if let Some(roaming) = std::env::var_os("APPDATA").map(PathBuf::from) {
                dirs.push(roaming.join(dir_name).join("User"));
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let config_dir = std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".config"));
            dirs.push(config_dir.join(dir_name).join("User"));
        }
    }
    dirs
}

/// Resolves ordered `settings.json` candidates inside a VS Code-family `User`
/// directory: active profile (`User/profiles/<id>/settings.json` from
/// `User/globalStorage/storage.json`) first, then root `User/settings.json`.
pub(super) fn resolve_vscode_profile_settings_paths(user_dir: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let storage_path = user_dir.join("globalStorage").join("storage.json");
    if let Ok(content) = std::fs::read_to_string(&storage_path)
        && let Some(root) = parse_jsonc(&content)
    {
        let mut profile_ids: Vec<String> = Vec::new();
        let mut push_profile = |raw: Option<&str>| {
            let Some(id) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
                return;
            };
            if id == "__default__profile__" {
                return;
            }
            if !profile_ids.iter().any(|existing| existing == id) {
                profile_ids.push(id.to_owned());
            }
        };

        push_profile(
            root.pointer("/windowsState/lastActiveWindow/profile")
                .and_then(|v| v.as_str()),
        );
        if let Some(empty_windows) = root
            .pointer("/profileAssociations/emptyWindows")
            .and_then(|v| v.as_object())
        {
            for val in empty_windows.values() {
                push_profile(val.as_str());
            }
        }

        for profile_id in profile_ids {
            let profile_settings = user_dir
                .join("profiles")
                .join(&profile_id)
                .join("settings.json");
            if profile_settings.is_file() {
                paths.push(profile_settings);
            }
        }
    }
    paths.push(user_dir.join("settings.json"));
    paths
}

pub(super) fn vscode_settings_paths(spec: &ExternalAppSpec, home: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for user_dir in vscode_user_dirs(spec, home) {
        paths.extend(resolve_vscode_profile_settings_paths(&user_dir));
    }
    paths
}

pub(super) fn vscode_bundled_extensions_dirs(app_target: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(target_os = "macos")]
    {
        dirs.push(
            app_target
                .join("Contents")
                .join("Resources")
                .join("app")
                .join("extensions"),
        );
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(parent) = app_target.parent() {
            dirs.push(parent.join("resources").join("app").join("extensions"));
            if let Some(grandparent) = parent.parent() {
                dirs.push(grandparent.join("resources").join("app").join("extensions"));
            }
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let resolved =
            std::fs::canonicalize(app_target).unwrap_or_else(|_| app_target.to_path_buf());
        if let Some(parent) = resolved.parent() {
            dirs.push(parent.join("resources").join("app").join("extensions"));
            if let Some(grandparent) = parent.parent() {
                dirs.push(grandparent.join("resources").join("app").join("extensions"));
            }
        }
    }
    dirs
}

fn resolve_nls_label(
    raw: &str,
    nls: Option<&serde_json::Map<String, serde_json::Value>>,
) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 3
        && trimmed.starts_with('%')
        && trimmed.ends_with('%')
        && let Some(nls_map) = nls
    {
        let key = &trimmed[1..trimmed.len() - 1];
        if let Some(resolved) = nls_map.get(key).and_then(|v| v.as_str())
            && !resolved.trim().is_empty()
        {
            return resolved.trim().to_owned();
        }
    }
    trimmed.to_owned()
}

fn collect_vscode_extension_dirs(extensions_root: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut seen = HashSet::new();
    let mut push_dir = |dir: PathBuf| {
        if !dir.is_dir() {
            return;
        }
        let key = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        if seen.insert(key) {
            dirs.push(dir);
        }
    };

    if let Ok(entries) = std::fs::read_dir(extensions_root) {
        for entry in entries.flatten() {
            push_dir(entry.path());
        }
    }

    // VS Code / Cursor / Qoder also maintain `extensions.json`, which can
    // reference extensions via `location.fsPath`, `location.path`, or
    // `relativeLocation` (including cross-editor paths).
    let registry_path = extensions_root.join("extensions.json");
    if let Ok(raw) = std::fs::read_to_string(&registry_path)
        && let Some(serde_json::Value::Array(items)) = parse_jsonc(&raw)
    {
        for item in items {
            if let Some(fs_path) = item
                .pointer("/location/fsPath")
                .or_else(|| item.pointer("/location/path"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                push_dir(PathBuf::from(fs_path));
            }
            if let Some(rel) = item
                .get("relativeLocation")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                push_dir(extensions_root.join(rel));
            }
        }
    }

    dirs
}

pub(super) fn scan_vscode_extensions_dir(source: &ExternalThemeSourceDir) -> Vec<ScannedCandidate> {
    let mut found = Vec::new();

    for ext_dir in collect_vscode_extension_dirs(&source.dir) {
        let pkg_path = ext_dir.join("package.json");
        let Ok(pkg_str) = std::fs::read_to_string(&pkg_path) else {
            continue;
        };
        let Some(pkg) = parse_jsonc(&pkg_str) else {
            continue;
        };
        let Some(contributes) = pkg.get("contributes").and_then(|v| v.as_object()) else {
            continue;
        };

        let nls_value = std::fs::read_to_string(ext_dir.join("package.nls.json"))
            .ok()
            .and_then(|s| parse_jsonc(&s));
        let nls_map = nls_value.as_ref().and_then(|v| v.as_object());

        let mut collect = |key: &str, kind: ExternalThemeKind, default_label: &str| {
            let Some(items) = contributes.get(key).and_then(|v| v.as_array()) else {
                return;
            };
            for item in items {
                let Some(rel) = item.get("path").and_then(|v| v.as_str()) else {
                    continue;
                };
                let normalized_rel = rel.trim_start_matches("./").trim_start_matches('/');
                let json_path = ext_dir.join(normalized_rel);
                if !json_path.is_file() {
                    continue;
                }
                let raw_id = item.get("id").and_then(|v| v.as_str());
                let raw_label = item
                    .get("label")
                    .and_then(|v| v.as_str())
                    .or(raw_id)
                    .or_else(|| json_path.file_stem().and_then(|s| s.to_str()))
                    .unwrap_or(default_label);
                let display_name = resolve_nls_label(raw_label, nls_map);

                let mut match_keys = vec![display_name.clone()];
                if let Some(id) = raw_id {
                    let resolved_id = resolve_nls_label(id, nls_map);
                    push_unique_non_empty(&mut match_keys, Some(&resolved_id));
                    push_unique_non_empty(&mut match_keys, Some(id));
                }
                push_unique_non_empty(&mut match_keys, Some(raw_label));

                found.push(ScannedCandidate {
                    entry: ExternalThemeEntry {
                        app_id: source.app_id.to_owned(),
                        app_label: source.app_label.to_owned(),
                        format: ExternalThemeFormat::VsCode,
                        kind,
                        display_name,
                        json_path,
                        root_dir: ext_dir.clone(),
                    },
                    match_keys,
                });
            }
        };

        collect("themes", ExternalThemeKind::ColorTheme, "VS Code Theme");
        collect("iconThemes", ExternalThemeKind::IconTheme, "VS Code Icons");
    }

    found
}

fn extract_zed_json_theme_names(json_path: &Path) -> Vec<String> {
    let mut names = Vec::new();
    let Ok(raw) = std::fs::read_to_string(json_path) else {
        return names;
    };
    let Some(val) = parse_jsonc(&raw) else {
        return names;
    };
    if let Some(themes) = val.get("themes").and_then(|v| v.as_array()) {
        for theme in themes {
            push_unique_non_empty(&mut names, theme.get("name").and_then(|v| v.as_str()));
        }
    }
    push_unique_non_empty(&mut names, val.get("name").and_then(|v| v.as_str()));
    names
}

pub(super) fn scan_zed_dir(source: &ExternalThemeSourceDir) -> Vec<ScannedCandidate> {
    let Ok(entries) = std::fs::read_dir(&source.dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();

    let push_zed_file = |found: &mut Vec<ScannedCandidate>,
                         json_path: PathBuf,
                         root_dir: PathBuf,
                         kind: ExternalThemeKind,
                         default_label: &str| {
        let stem = json_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(default_label)
            .to_owned();
        let mut match_keys = extract_zed_json_theme_names(&json_path);
        push_unique_non_empty(&mut match_keys, Some(&stem));
        let display_name = match_keys.first().cloned().unwrap_or(stem);
        found.push(ScannedCandidate {
            entry: ExternalThemeEntry {
                app_id: source.app_id.to_owned(),
                app_label: source.app_label.to_owned(),
                format: ExternalThemeFormat::Zed,
                kind,
                display_name,
                json_path,
                root_dir,
            },
            match_keys,
        });
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("json") {
            push_zed_file(
                &mut found,
                path,
                source.dir.clone(),
                ExternalThemeKind::ColorTheme,
                "Zed Theme",
            );
            continue;
        }
        if !path.is_dir() {
            continue;
        }

        for (subdir_name, kind, default_label) in [
            ("themes", ExternalThemeKind::ColorTheme, "Zed Theme"),
            ("icon_themes", ExternalThemeKind::IconTheme, "Zed Icons"),
        ] {
            let subdir = path.join(subdir_name);
            let Ok(files) = std::fs::read_dir(&subdir) else {
                continue;
            };
            for f in files.flatten() {
                let json_path = f.path();
                if json_path.extension().and_then(|e| e.to_str()) == Some("json") {
                    push_zed_file(&mut found, json_path, path.clone(), kind, default_label);
                }
            }
        }
    }

    found
}

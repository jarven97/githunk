//! Native macOS Dock integration, runtime application icon, menu bar, and
//! file/folder drop URL parsing.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gpui_kit::{App, Menu, MenuItem};

use crate::actions::{CheckUpdates, OpenRecentRepository, OpenRepository, OpenSettings, QuitApp};
use crate::workspaces::WorkspaceStore;

pub(crate) const MAX_RECENT_MENU_ITEMS: usize = 10;

#[cfg(target_os = "macos")]
const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/githunk-icon.png");

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RecentMenuEntry {
    pub(crate) label: String,
    pub(crate) path: PathBuf,
}

#[cfg(target_os = "macos")]
fn is_app_bundle_executable(path: &Path) -> bool {
    path.ancestors().any(|ancestor| {
        ancestor
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
    })
}

/// Applies the bundled PNG as the runtime macOS `NSApplication` icon so `cargo run`
/// (and unbundled invocations) show GitHunk's icon in the Dock and Cmd+Tab switcher
/// instead of the generic terminal/executable icon.
#[cfg(target_os = "macos")]
pub(crate) fn apply_runtime_app_icon() {
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    if std::env::current_exe()
        .ok()
        .is_some_and(|exe| is_app_bundle_executable(&exe))
    {
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else {
        log::warn!("Skipping runtime app icon setup: not on main thread");
        return;
    };
    let data = NSData::with_bytes(APP_ICON_PNG);
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
        log::warn!("Could not decode embedded PNG for NSApplication icon");
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    #[allow(unsafe_code)]
    // SAFETY: `mtm` guarantees execution on the main thread, and `image` is a
    // valid `NSImage` decoded above.
    unsafe {
        app.setApplicationIconImage(Some(&image));
    }
}

#[cfg(not(target_os = "macos"))]
#[allow(dead_code)]
pub(crate) fn apply_runtime_app_icon() {}

/// Formats recent repository paths in most-recently-used order (most recent first),
/// capped at [`MAX_RECENT_MENU_ITEMS`], disambiguating duplicate folder names with
/// their parent directory name.
pub(crate) fn recent_menu_entries(paths: &[PathBuf]) -> Vec<RecentMenuEntry> {
    recent_menu_entries_with_aliases(paths, &HashMap::new())
}

pub(crate) fn recent_menu_entries_with_aliases(
    paths: &[PathBuf],
    aliases: &HashMap<PathBuf, String>,
) -> Vec<RecentMenuEntry> {
    let mut ordered = Vec::new();
    for path in paths.iter().rev() {
        if ordered.contains(path) {
            continue;
        }
        ordered.push(path.clone());
        if ordered.len() >= MAX_RECENT_MENU_ITEMS {
            break;
        }
    }

    let mut name_counts: HashMap<String, usize> = HashMap::new();
    for path in &ordered {
        let name = base_folder_name(path);
        *name_counts.entry(name).or_insert(0) += 1;
    }

    ordered
        .into_iter()
        .map(|path| {
            let label = if let Some(alias) = aliases
                .get(&path)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
            {
                alias.to_owned()
            } else {
                let base = base_folder_name(&path);
                if name_counts.get(&base).copied().unwrap_or(0) > 1 {
                    if let Some(parent) = path
                        .parent()
                        .and_then(|p| p.file_name())
                        .and_then(|n| n.to_str())
                        .filter(|s| !s.is_empty())
                    {
                        format!("{base} ({parent})")
                    } else {
                        path.display().to_string()
                    }
                } else {
                    base
                }
            };
            RecentMenuEntry { label, path }
        })
        .collect()
}

fn base_folder_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| path.display().to_string())
}

pub(crate) fn refresh_with_store(store: &WorkspaceStore, cx: &mut App) {
    let paths = store.repository_paths();
    let aliases = store.display_names_map();
    refresh_with_aliases(&paths, &aliases, cx);
}

/// Refreshes the native application menu bar and macOS Dock right-click menu
/// from an explicit list of recent repository paths and optional custom aliases.
pub(crate) fn refresh_with_aliases(
    paths: &[PathBuf],
    aliases: &HashMap<PathBuf, String>,
    cx: &mut App,
) {
    let entries = recent_menu_entries_with_aliases(paths, aliases);
    cx.set_menus(build_app_menus(&entries));
    cx.set_dock_menu(build_dock_menu(&entries));
}

fn build_app_menus(entries: &[RecentMenuEntry]) -> Vec<Menu> {
    let recent_items: Vec<MenuItem> = if entries.is_empty() {
        vec![MenuItem::Action {
            name: crate::t!("tray.no_recent_repositories").to_string().into(),
            action: Box::new(OpenRepository),
            os_action: None,
            checked: false,
            disabled: true,
        }]
    } else {
        entries
            .iter()
            .map(|entry| {
                MenuItem::action(
                    entry.label.clone(),
                    OpenRecentRepository {
                        path: entry.path.clone(),
                    },
                )
            })
            .collect()
    };

    vec![
        Menu::new("GitHunk").items([
            MenuItem::action(crate::t!("tray.settings").to_string(), OpenSettings),
            MenuItem::action(crate::t!("tray.check_updates").to_string(), CheckUpdates),
            MenuItem::separator(),
            MenuItem::action(crate::t!("tray.quit").to_string(), QuitApp),
        ]),
        Menu::new(crate::t!("menu.file").to_string()).items([
            MenuItem::action(
                crate::t!("tray.open_repository").to_string(),
                OpenRepository,
            ),
            MenuItem::submenu(
                Menu::new(crate::t!("tray.recent_repositories").to_string()).items(recent_items),
            ),
        ]),
    ]
}

fn build_dock_menu(entries: &[RecentMenuEntry]) -> Vec<MenuItem> {
    let mut items = Vec::with_capacity(entries.len() + 3);
    for entry in entries {
        items.push(MenuItem::action(
            entry.label.clone(),
            OpenRecentRepository {
                path: entry.path.clone(),
            },
        ));
    }
    if !entries.is_empty() {
        items.push(MenuItem::separator());
    }
    items.push(MenuItem::action(
        crate::t!("tray.open_repository").to_string(),
        OpenRepository,
    ));
    items.push(MenuItem::action(
        crate::t!("tray.settings").to_string(),
        OpenSettings,
    ));
    items
}

/// Converts macOS `application:openURLs:` strings (`file:///...`) into normalized
/// directory paths ready for `open_repositories`. Files are mapped to their
/// parent directory so dropping a file inside a repository onto the Dock icon
/// opens that repository.
pub(crate) fn parse_open_urls(urls: &[String]) -> Vec<PathBuf> {
    let raw_paths: Vec<PathBuf> = urls
        .iter()
        .filter_map(|url| file_url_to_path(url))
        .collect();
    normalize_drop_paths(&raw_paths)
}

fn normalize_drop_paths(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut result = Vec::new();
    for path in paths {
        let target = if path.is_dir() {
            path.clone()
        } else if path.is_file() {
            let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) else {
                continue;
            };
            parent.to_path_buf()
        } else {
            continue;
        };
        let canonical = githunk_util::path::canonicalize_path(&target)
            .unwrap_or_else(|_| githunk_util::path::strip_windows_verbatim_prefix(&target));
        if !result.iter().any(|existing: &PathBuf| {
            githunk_util::path::paths_equivalent_lexical(existing, &canonical)
        }) {
            result.push(canonical);
        }
    }
    result
}

pub(crate) fn file_url_to_path(url: &str) -> Option<PathBuf> {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    let (rest, is_unc) = if lower.starts_with("file://localhost/") {
        (format!("/{}", &trimmed["file://localhost/".len()..]), false)
    } else if lower.starts_with("file:///") {
        (format!("/{}", &trimmed["file:///".len()..]), false)
    } else if lower.starts_with("file://") {
        // UNC file URL: `file://server/share/path` -> `\\server\share\path` (Windows) or `//server/share/path`
        let after = &trimmed["file://".len()..];
        let mut parts = after.splitn(2, '/');
        let host = parts.next().unwrap_or("");
        let rest_path = parts.next().unwrap_or("");
        if host.is_empty() || rest_path.is_empty() {
            return None;
        }
        (format!("{host}/{rest_path}"), true)
    } else if trimmed.starts_with('/') {
        (trimmed.to_owned(), false)
    } else {
        return None;
    };
    let path_only = rest.split(['?', '#']).next().unwrap_or(&rest);
    let decoded = percent_decode_utf8(path_only)?;
    let path = if is_unc {
        #[cfg(windows)]
        {
            PathBuf::from(format!(r"\\{}", decoded.replace('/', "\\")))
        }
        #[cfg(not(windows))]
        {
            PathBuf::from(format!("//{decoded}"))
        }
    } else {
        let normalized = strip_windows_drive_leading_slash(&decoded);
        PathBuf::from(normalized)
    };
    (!path.as_os_str().is_empty()).then_some(path)
}

fn strip_windows_drive_leading_slash(path: &str) -> &str {
    let bytes = path.as_bytes();
    if bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b':' {
        &path[1..]
    } else {
        path
    }
}

fn percent_decode_utf8(input: &str) -> Option<String> {
    githunk_core::url_util::percent_decode(input)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_menu_entries_reverse_to_mru_and_disambiguate_duplicates() {
        let paths = vec![
            PathBuf::from("/work/alpha/shared"),
            PathBuf::from("/work/beta/unique"),
            PathBuf::from("/work/gamma/shared"),
        ];
        let entries = recent_menu_entries(&paths);
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.label.as_str())
                .collect::<Vec<_>>(),
            vec!["shared (gamma)", "unique", "shared (alpha)"]
        );
        assert_eq!(entries[0].path, PathBuf::from("/work/gamma/shared"));
    }

    #[test]
    fn recent_menu_entries_cap_at_limit() {
        let paths: Vec<PathBuf> = (0..15)
            .map(|idx| PathBuf::from(format!("/repos/repo-{idx}")))
            .collect();
        let entries = recent_menu_entries(&paths);
        assert_eq!(entries.len(), MAX_RECENT_MENU_ITEMS);
        assert_eq!(entries[0].label, "repo-14");
        assert_eq!(entries[MAX_RECENT_MENU_ITEMS - 1].label, "repo-5");
    }

    #[test]
    fn file_url_to_path_decodes_spaces_and_utf8() {
        assert_eq!(
            file_url_to_path("file:///Users/jarven/My%20Repo/%E9%A1%B9%E7%9B%AE"),
            Some(PathBuf::from("/Users/jarven/My Repo/项目"))
        );
        assert_eq!(
            file_url_to_path("file://localhost/tmp/demo"),
            Some(PathBuf::from("/tmp/demo"))
        );
        assert_eq!(
            file_url_to_path("file:///C:/Users/demo/My%20Repo"),
            Some(PathBuf::from("C:/Users/demo/My Repo"))
        );
        assert_eq!(
            file_url_to_path("FILE:///C:/Users/demo/My%20Repo"),
            Some(PathBuf::from("C:/Users/demo/My Repo"))
        );
        let unc = file_url_to_path("file://fileserver/share/My%20Repo").unwrap();
        assert!(
            unc == Path::new("//fileserver/share/My Repo")
                || unc == Path::new(r"\\fileserver\share\My Repo")
        );
        assert_eq!(file_url_to_path("https://example.com/repo"), None);
    }

    fn path_to_file_url(path: &Path) -> String {
        let raw = path.display().to_string().replace('\\', "/");
        if raw.starts_with('/') {
            format!("file://{raw}")
        } else {
            format!("file:///{raw}")
        }
    }

    #[test]
    fn parse_open_urls_resolves_files_to_parent_directory_and_deduplicates() {
        let dir = std::env::temp_dir().join(format!(
            "githunk-dock-drop-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("README.md");
        std::fs::write(&file, "hello").unwrap();

        let dir_url = path_to_file_url(&dir);
        let file_url = path_to_file_url(&file);
        let resolved = parse_open_urls(&[file_url, dir_url]);
        let canonical = githunk_util::path::canonicalize_path(&dir).unwrap();
        assert_eq!(resolved, vec![canonical]);

        let _ = std::fs::remove_dir_all(&dir);
    }
}

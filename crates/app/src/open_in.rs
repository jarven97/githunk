use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::Icon;
use gpui_kit::{AnyElement, IntoElement, Pixels, Styled, img};

#[derive(Clone, Copy, Debug)]
struct ExternalAppSpec {
    id: &'static str,
    label: &'static str,
    label_i18n_key: Option<&'static str>,
    macos_bundles: &'static [&'static str],
    always_available_macos: bool,
    fallback_icon: AssetIconName,
}

const EXTERNAL_APP_SPECS: &[ExternalAppSpec] = &[
    ExternalAppSpec {
        id: "qoder",
        label: "Qoder IDE",
        label_i18n_key: None,
        macos_bundles: &["Qoder.app", "Qoder IDE.app"],
        always_available_macos: false,
        fallback_icon: AssetIconName::Code,
    },
    ExternalAppSpec {
        id: "finder",
        label: "Finder",
        label_i18n_key: Some("open_in.finder"),
        macos_bundles: &["/System/Library/CoreServices/Finder.app"],
        always_available_macos: true,
        fallback_icon: AssetIconName::FolderOpen,
    },
    ExternalAppSpec {
        id: "cursor",
        label: "Cursor",
        label_i18n_key: None,
        macos_bundles: &["Cursor.app"],
        always_available_macos: false,
        fallback_icon: AssetIconName::Code,
    },
    ExternalAppSpec {
        id: "vscode",
        label: "VS Code",
        label_i18n_key: None,
        macos_bundles: &[
            "Visual Studio Code.app",
            "Visual Studio Code - Insiders.app",
        ],
        always_available_macos: false,
        fallback_icon: AssetIconName::Code,
    },
    ExternalAppSpec {
        id: "zed",
        label: "Zed",
        label_i18n_key: None,
        macos_bundles: &["Zed.app", "Zed Preview.app"],
        always_available_macos: false,
        fallback_icon: AssetIconName::Code,
    },
    ExternalAppSpec {
        id: "terminal",
        label: "Terminal",
        label_i18n_key: Some("open_in.terminal"),
        macos_bundles: &["/System/Applications/Utilities/Terminal.app"],
        always_available_macos: true,
        fallback_icon: AssetIconName::Terminal,
    },
    ExternalAppSpec {
        id: "windsurf",
        label: "Windsurf",
        label_i18n_key: None,
        macos_bundles: &["Windsurf.app"],
        always_available_macos: false,
        fallback_icon: AssetIconName::Code,
    },
    ExternalAppSpec {
        id: "trae",
        label: "Trae",
        label_i18n_key: None,
        macos_bundles: &["Trae.app"],
        always_available_macos: false,
        fallback_icon: AssetIconName::Code,
    },
    ExternalAppSpec {
        id: "antigravity",
        label: "Antigravity",
        label_i18n_key: None,
        macos_bundles: &["Antigravity.app"],
        always_available_macos: false,
        fallback_icon: AssetIconName::Code,
    },
    ExternalAppSpec {
        id: "iterm",
        label: "iTerm",
        label_i18n_key: None,
        macos_bundles: &["iTerm.app"],
        always_available_macos: false,
        fallback_icon: AssetIconName::Terminal,
    },
    ExternalAppSpec {
        id: "warp",
        label: "Warp",
        label_i18n_key: None,
        macos_bundles: &["Warp.app"],
        always_available_macos: false,
        fallback_icon: AssetIconName::Terminal,
    },
    ExternalAppSpec {
        id: "ghostty",
        label: "Ghostty",
        label_i18n_key: None,
        macos_bundles: &["Ghostty.app"],
        always_available_macos: false,
        fallback_icon: AssetIconName::Terminal,
    },
    ExternalAppSpec {
        id: "webstorm",
        label: "WebStorm",
        label_i18n_key: None,
        macos_bundles: &["WebStorm.app"],
        always_available_macos: false,
        fallback_icon: AssetIconName::Code,
    },
    ExternalAppSpec {
        id: "rustrover",
        label: "RustRover",
        label_i18n_key: None,
        macos_bundles: &["RustRover.app"],
        always_available_macos: false,
        fallback_icon: AssetIconName::Code,
    },
    ExternalAppSpec {
        id: "idea",
        label: "IntelliJ IDEA",
        label_i18n_key: None,
        macos_bundles: &["IntelliJ IDEA.app", "IntelliJ IDEA CE.app"],
        always_available_macos: false,
        fallback_icon: AssetIconName::Code,
    },
    ExternalAppSpec {
        id: "xcode",
        label: "Xcode",
        label_i18n_key: None,
        macos_bundles: &["Xcode.app"],
        always_available_macos: false,
        fallback_icon: AssetIconName::Code,
    },
    ExternalAppSpec {
        id: "sublime",
        label: "Sublime Text",
        label_i18n_key: None,
        macos_bundles: &["Sublime Text.app"],
        always_available_macos: false,
        fallback_icon: AssetIconName::Code,
    },
];

#[derive(Clone, Debug)]
pub(crate) struct DetectedExternalApp {
    pub(crate) id: &'static str,
    label: &'static str,
    label_i18n_key: Option<&'static str>,
    pub(crate) bundle_path: Option<PathBuf>,
    pub(crate) fallback_icon: AssetIconName,
}

impl DetectedExternalApp {
    pub(crate) fn display_label(&self) -> String {
        match self.label_i18n_key {
            Some("open_in.finder") => crate::t!("open_in.finder").to_string(),
            Some("open_in.terminal") => crate::t!("open_in.terminal").to_string(),
            _ => self.label.to_owned(),
        }
    }

    pub(crate) fn cached_icon_path(&self) -> PathBuf {
        icon_cache_dir().join(format!("{}.png", self.id))
    }
}

static INSTALLED_APPS: OnceLock<Vec<DetectedExternalApp>> = OnceLock::new();
static ICON_WARMUP_STARTED: OnceLock<()> = OnceLock::new();

pub(crate) fn installed_apps() -> &'static [DetectedExternalApp] {
    INSTALLED_APPS.get_or_init(detect_installed_apps)
}

pub(crate) fn resolve_selected_app(preferred_id: Option<&str>) -> DetectedExternalApp {
    let apps = installed_apps();
    if let Some(id) = preferred_id
        && let Some(found) = apps.iter().find(|app| app.id == id)
    {
        return found.clone();
    }
    for default_id in ["vscode", "cursor", "zed", "finder", "terminal"] {
        if let Some(found) = apps.iter().find(|app| app.id == default_id) {
            return found.clone();
        }
    }
    apps.first().cloned().unwrap_or(DetectedExternalApp {
        id: "finder",
        label: "Finder",
        label_i18n_key: Some("open_in.finder"),
        bundle_path: None,
        fallback_icon: AssetIconName::FolderOpen,
    })
}

pub(crate) fn render_app_icon(app: &DetectedExternalApp, size: Pixels) -> AnyElement {
    #[cfg(target_os = "macos")]
    {
        let icon_path = app.cached_icon_path();
        if icon_path.is_file() {
            return img(icon_path)
                .size(size)
                .rounded_xs()
                .flex_shrink_0()
                .into_any_element();
        }
    }
    Icon::new(app.fallback_icon)
        .size(size)
        .flex_shrink_0()
        .into_any_element()
}

pub(crate) fn warm_icon_cache_sync() -> bool {
    #[cfg(not(target_os = "macos"))]
    {
        false
    }

    #[cfg(target_os = "macos")]
    {
        if ICON_WARMUP_STARTED.set(()).is_err() {
            return false;
        }
        let mut extracted_any = false;
        for app in installed_apps() {
            let target = app.cached_icon_path();
            if target.is_file() {
                continue;
            }
            let Some(bundle) = app.bundle_path.as_deref() else {
                continue;
            };
            if extract_macos_app_icon_png(bundle, &target) {
                extracted_any = true;
            }
        }
        extracted_any
    }
}

pub(crate) fn open_directory_in_app(app: &DetectedExternalApp, dir: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("open");
        if app.id != "finder" {
            if let Some(bundle) = &app.bundle_path {
                cmd.arg("-a").arg(bundle);
            } else {
                cmd.arg("-a").arg(app.label);
            }
        }
        cmd.arg(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        let _ = app;
        Command::new("explorer")
            .arg(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = app;
        Command::new("xdg-open")
            .arg(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(())
    }
}

fn detect_installed_apps() -> Vec<DetectedExternalApp> {
    let mut detected = Vec::new();
    #[cfg(target_os = "macos")]
    {
        let mut search_dirs = vec![
            PathBuf::from("/Applications"),
            PathBuf::from("/System/Applications"),
            PathBuf::from("/System/Applications/Utilities"),
        ];
        if let Some(home) = std::env::var_os("HOME") {
            search_dirs.push(PathBuf::from(home).join("Applications"));
        }

        for spec in EXTERNAL_APP_SPECS {
            let bundle_path = find_macos_bundle(spec.macos_bundles, &search_dirs);
            if bundle_path.is_some() || spec.always_available_macos {
                detected.push(DetectedExternalApp {
                    id: spec.id,
                    label: spec.label,
                    label_i18n_key: spec.label_i18n_key,
                    bundle_path,
                    fallback_icon: spec.fallback_icon,
                });
            }
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        for spec in EXTERNAL_APP_SPECS {
            if matches!(spec.id, "finder" | "terminal") {
                detected.push(DetectedExternalApp {
                    id: spec.id,
                    label: spec.label,
                    label_i18n_key: spec.label_i18n_key,
                    bundle_path: None,
                    fallback_icon: spec.fallback_icon,
                });
            }
        }
    }

    detected
}

#[cfg(target_os = "macos")]
fn find_macos_bundle(candidates: &[&str], search_dirs: &[PathBuf]) -> Option<PathBuf> {
    for candidate in candidates {
        let candidate_path = Path::new(candidate);
        if candidate_path.is_absolute() {
            if candidate_path.exists() {
                return Some(candidate_path.to_path_buf());
            }
            continue;
        }
        for dir in search_dirs {
            let full = dir.join(candidate);
            if full.exists() {
                return Some(full);
            }
        }
    }
    None
}

fn icon_cache_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("dev.GitHunk.GitHunk")
        })
        .unwrap_or_else(std::env::temp_dir);
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("GitHunk");
    #[cfg(all(unix, not(target_os = "macos")))]
    let base = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".githunk"))
        .unwrap_or_else(std::env::temp_dir);
    base.join("cache").join("app-icons")
}

#[cfg(target_os = "macos")]
fn extract_macos_app_icon_png(bundle: &Path, dest_png: &Path) -> bool {
    let Some(icns_path) = find_bundle_icns(bundle) else {
        return false;
    };
    if let Some(parent) = dest_png.parent()
        && std::fs::create_dir_all(parent).is_err()
    {
        return false;
    }
    let tmp_path = dest_png.with_extension("png.tmp");
    let status = Command::new("/usr/bin/sips")
        .args(["-s", "format", "png", "-z", "64", "64"])
        .arg(&icns_path)
        .arg("--out")
        .arg(&tmp_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if status.is_ok_and(|s| s.success()) && tmp_path.is_file() {
        if std::fs::rename(&tmp_path, dest_png).is_ok() {
            return true;
        }
        let _ = std::fs::remove_file(&tmp_path);
    }
    false
}

#[cfg(target_os = "macos")]
fn find_bundle_icns(bundle: &Path) -> Option<PathBuf> {
    let resources = bundle.join("Contents").join("Resources");
    if !resources.is_dir() {
        return None;
    }
    let info_plist = bundle.join("Contents").join("Info.plist");
    if info_plist.is_file()
        && let Ok(output) = Command::new("/usr/bin/plutil")
            .args(["-extract", "CFBundleIconFile", "raw", "-o", "-"])
            .arg(&info_plist)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        && output.status.success()
    {
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if !raw.is_empty() {
            let direct = resources.join(&raw);
            if direct.is_file() {
                return Some(direct);
            }
            if !raw.ends_with(".icns") {
                let with_ext = resources.join(format!("{raw}.icns"));
                if with_ext.is_file() {
                    return Some(with_ext);
                }
            }
        }
    }
    for common in ["AppIcon.icns", "Application.icns", "icon.icns"] {
        let candidate = resources.join(common);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let entries = std::fs::read_dir(&resources).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("icns") {
            return Some(path);
        }
    }
    None
}

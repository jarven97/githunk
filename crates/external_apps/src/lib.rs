//! Cross-platform external application detection, icon extraction/caching, and
//! directory launching for GitHunk.
//!
//! Supports macOS (`.app` bundle discovery + `plutil`/`sips` icon caching + `open`),
//! Windows (standard install path & `PATH` discovery + PowerShell `System.Drawing`
//! icon extraction + `Command` launching), and Linux (`xdg-open` + `PATH` discovery).

use std::collections::HashSet;
#[cfg(any(target_os = "windows", test))]
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

static NEXT_ICON_TMP_ID: AtomicU64 = AtomicU64::new(0);

fn unique_icon_tmp_path(dest_png: &Path) -> PathBuf {
    let id = NEXT_ICON_TMP_ID.fetch_add(1, Ordering::Relaxed);
    let stem = dest_png
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("icon");
    dest_png.with_file_name(format!(".{stem}.{}.{id}.png.tmp", std::process::id()))
}

#[cfg(any(target_os = "windows", test))]
fn format_windows_cmd_launch_arg(program: &Path, dir: &Path) -> std::io::Result<OsString> {
    let program_str = program.to_str().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "program path is not valid UTF-8",
        )
    })?;
    let dir_str = dir.to_str().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "directory path is not valid UTF-8",
        )
    })?;
    for value in [program_str, dir_str] {
        if value.contains(['\r', '\n', '\0', '"', '%']) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "path contains characters unsupported by cmd.exe quoting",
            ));
        }
    }
    let quote_arg = |s: &str| -> String {
        let trailing_slashes = s.chars().rev().take_while(|&c| c == '\\').count();
        format!("\"{s}{}\"", "\\".repeat(trailing_slashes))
    };
    Ok(OsString::from(format!(
        "\"{} {}\"",
        quote_arg(program_str),
        quote_arg(dir_str),
    )))
}

#[cfg(target_os = "windows")]
fn windows_powershell_path() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(|root| {
            PathBuf::from(root)
                .join("System32")
                .join("WindowsPowerShell")
                .join("v1.0")
                .join("powershell.exe")
        })
        .unwrap_or_else(|| PathBuf::from("powershell.exe"))
}

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Broad category of an external application, used by UI layers to choose a
/// fallback vector icon before or when a native PNG icon is unavailable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExternalAppKind {
    Editor,
    FileManager,
    Terminal,
}

/// An external application detected on the current machine (or guaranteed by
/// the operating system, such as Finder / Explorer / Terminal).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetectedExternalApp {
    pub id: &'static str,
    pub default_label: &'static str,
    pub kind: ExternalAppKind,
    /// On macOS this is the `.app` bundle path; on Windows/Linux this is the
    /// resolved executable path (when known).
    pub target_path: Option<PathBuf>,
}

impl DetectedExternalApp {
    /// Returns the deterministic path where this app's cached 64×64 PNG icon
    /// is stored.
    pub fn cached_icon_path(&self) -> PathBuf {
        icon_cache_dir().join(format!("{}.png", self.id))
    }

    /// Returns the cached icon path when background icon warmup has verified
    /// that the PNG exists on disk, without performing any filesystem `stat()`
    /// on the calling thread.
    pub fn cached_icon_path_if_ready(&self) -> Option<PathBuf> {
        let ready = CACHED_ICON_IDS
            .get()
            .and_then(|set| set.lock().ok().map(|guard| guard.contains(self.id)))
            .unwrap_or(false);
        ready.then(|| self.cached_icon_path())
    }
}

#[derive(Clone, Copy, Debug)]
struct ExternalAppSpec {
    id: &'static str,
    default_label: &'static str,
    kind: ExternalAppKind,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    macos_bundles: &'static [&'static str],
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    always_available_macos: bool,
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    windows_paths: &'static [&'static str],
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    windows_executables: &'static [&'static str],
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    always_available_windows: bool,
    #[cfg_attr(any(target_os = "macos", target_os = "windows"), allow(dead_code))]
    linux_executables: &'static [&'static str],
    #[cfg_attr(any(target_os = "macos", target_os = "windows"), allow(dead_code))]
    always_available_linux: bool,
}

const EXTERNAL_APP_SPECS: &[ExternalAppSpec] = &[
    ExternalAppSpec {
        id: "qoder",
        default_label: "Qoder IDE",
        kind: ExternalAppKind::Editor,
        macos_bundles: &["Qoder.app", "Qoder IDE.app"],
        always_available_macos: false,
        windows_paths: &[
            r"%LOCALAPPDATA%\Programs\Qoder\Qoder.exe",
            r"%ProgramFiles%\Qoder\Qoder.exe",
        ],
        windows_executables: &["qoder.exe"],
        always_available_windows: false,
        linux_executables: &["qoder"],
        always_available_linux: false,
    },
    ExternalAppSpec {
        id: "finder",
        default_label: "Finder",
        kind: ExternalAppKind::FileManager,
        macos_bundles: &["/System/Library/CoreServices/Finder.app"],
        always_available_macos: true,
        windows_paths: &[r"%WINDIR%\explorer.exe"],
        windows_executables: &["explorer.exe"],
        always_available_windows: true,
        linux_executables: &["xdg-open"],
        always_available_linux: true,
    },
    ExternalAppSpec {
        id: "cursor",
        default_label: "Cursor",
        kind: ExternalAppKind::Editor,
        macos_bundles: &["Cursor.app"],
        always_available_macos: false,
        windows_paths: &[
            r"%LOCALAPPDATA%\Programs\cursor\Cursor.exe",
            r"%ProgramFiles%\Cursor\Cursor.exe",
        ],
        windows_executables: &["cursor.exe", "cursor.cmd"],
        always_available_windows: false,
        linux_executables: &["cursor"],
        always_available_linux: false,
    },
    ExternalAppSpec {
        id: "vscode",
        default_label: "VS Code",
        kind: ExternalAppKind::Editor,
        macos_bundles: &[
            "Visual Studio Code.app",
            "Visual Studio Code - Insiders.app",
        ],
        always_available_macos: false,
        windows_paths: &[
            r"%LOCALAPPDATA%\Programs\Microsoft VS Code\Code.exe",
            r"%ProgramFiles%\Microsoft VS Code\Code.exe",
            r"%LOCALAPPDATA%\Programs\Microsoft VS Code Insiders\Code - Insiders.exe",
        ],
        windows_executables: &["code.exe", "code.cmd"],
        always_available_windows: false,
        linux_executables: &["code", "code-insiders"],
        always_available_linux: false,
    },
    ExternalAppSpec {
        id: "zed",
        default_label: "Zed",
        kind: ExternalAppKind::Editor,
        macos_bundles: &["Zed.app", "Zed Preview.app"],
        always_available_macos: false,
        windows_paths: &[
            r"%LOCALAPPDATA%\Programs\Zed\Zed.exe",
            r"%ProgramFiles%\Zed\Zed.exe",
        ],
        windows_executables: &["zed.exe"],
        always_available_windows: false,
        linux_executables: &["zed", "zeditor"],
        always_available_linux: false,
    },
    ExternalAppSpec {
        id: "terminal",
        default_label: "Terminal",
        kind: ExternalAppKind::Terminal,
        macos_bundles: &["/System/Applications/Utilities/Terminal.app"],
        always_available_macos: true,
        windows_paths: &[
            r"%LOCALAPPDATA%\Microsoft\WindowsApps\wt.exe",
            r"%ProgramFiles%\PowerShell\7\pwsh.exe",
            r"%WINDIR%\System32\WindowsPowerShell\v1.0\powershell.exe",
            r"%WINDIR%\System32\cmd.exe",
        ],
        windows_executables: &["wt.exe", "pwsh.exe", "powershell.exe", "cmd.exe"],
        always_available_windows: true,
        linux_executables: &[
            "x-terminal-emulator",
            "gnome-terminal",
            "konsole",
            "alacritty",
            "kitty",
        ],
        always_available_linux: true,
    },
    ExternalAppSpec {
        id: "windsurf",
        default_label: "Windsurf",
        kind: ExternalAppKind::Editor,
        macos_bundles: &["Windsurf.app"],
        always_available_macos: false,
        windows_paths: &[
            r"%LOCALAPPDATA%\Programs\Windsurf\Windsurf.exe",
            r"%ProgramFiles%\Windsurf\Windsurf.exe",
        ],
        windows_executables: &["windsurf.exe", "windsurf.cmd"],
        always_available_windows: false,
        linux_executables: &["windsurf"],
        always_available_linux: false,
    },
    ExternalAppSpec {
        id: "trae",
        default_label: "Trae",
        kind: ExternalAppKind::Editor,
        macos_bundles: &["Trae.app"],
        always_available_macos: false,
        windows_paths: &[
            r"%LOCALAPPDATA%\Programs\Trae\Trae.exe",
            r"%ProgramFiles%\Trae\Trae.exe",
        ],
        windows_executables: &["trae.exe", "trae.cmd"],
        always_available_windows: false,
        linux_executables: &["trae"],
        always_available_linux: false,
    },
    ExternalAppSpec {
        id: "antigravity",
        default_label: "Antigravity",
        kind: ExternalAppKind::Editor,
        macos_bundles: &["Antigravity.app"],
        always_available_macos: false,
        windows_paths: &[
            r"%LOCALAPPDATA%\Programs\Antigravity\Antigravity.exe",
            r"%ProgramFiles%\Antigravity\Antigravity.exe",
        ],
        windows_executables: &["antigravity.exe"],
        always_available_windows: false,
        linux_executables: &["antigravity"],
        always_available_linux: false,
    },
    ExternalAppSpec {
        id: "iterm",
        default_label: "iTerm",
        kind: ExternalAppKind::Terminal,
        macos_bundles: &["iTerm.app"],
        always_available_macos: false,
        windows_paths: &[],
        windows_executables: &[],
        always_available_windows: false,
        linux_executables: &[],
        always_available_linux: false,
    },
    ExternalAppSpec {
        id: "warp",
        default_label: "Warp",
        kind: ExternalAppKind::Terminal,
        macos_bundles: &["Warp.app"],
        always_available_macos: false,
        windows_paths: &[
            r"%LOCALAPPDATA%\Programs\Warp\warp.exe",
            r"%ProgramFiles%\Warp\warp.exe",
        ],
        windows_executables: &["warp.exe"],
        always_available_windows: false,
        linux_executables: &["warp-terminal"],
        always_available_linux: false,
    },
    ExternalAppSpec {
        id: "ghostty",
        default_label: "Ghostty",
        kind: ExternalAppKind::Terminal,
        macos_bundles: &["Ghostty.app"],
        always_available_macos: false,
        windows_paths: &[],
        windows_executables: &[],
        always_available_windows: false,
        linux_executables: &["ghostty"],
        always_available_linux: false,
    },
    ExternalAppSpec {
        id: "webstorm",
        default_label: "WebStorm",
        kind: ExternalAppKind::Editor,
        macos_bundles: &["WebStorm.app"],
        always_available_macos: false,
        windows_paths: &[r"%ProgramFiles%\JetBrains\WebStorm\bin\webstorm64.exe"],
        windows_executables: &["webstorm64.exe", "webstorm.cmd"],
        always_available_windows: false,
        linux_executables: &["webstorm"],
        always_available_linux: false,
    },
    ExternalAppSpec {
        id: "rustrover",
        default_label: "RustRover",
        kind: ExternalAppKind::Editor,
        macos_bundles: &["RustRover.app"],
        always_available_macos: false,
        windows_paths: &[r"%ProgramFiles%\JetBrains\RustRover\bin\rustrover64.exe"],
        windows_executables: &["rustrover64.exe", "rustrover.cmd"],
        always_available_windows: false,
        linux_executables: &["rustrover"],
        always_available_linux: false,
    },
    ExternalAppSpec {
        id: "idea",
        default_label: "IntelliJ IDEA",
        kind: ExternalAppKind::Editor,
        macos_bundles: &["IntelliJ IDEA.app", "IntelliJ IDEA CE.app"],
        always_available_macos: false,
        windows_paths: &[r"%ProgramFiles%\JetBrains\IntelliJ IDEA\bin\idea64.exe"],
        windows_executables: &["idea64.exe", "idea.cmd"],
        always_available_windows: false,
        linux_executables: &["idea"],
        always_available_linux: false,
    },
    ExternalAppSpec {
        id: "xcode",
        default_label: "Xcode",
        kind: ExternalAppKind::Editor,
        macos_bundles: &["Xcode.app"],
        always_available_macos: false,
        windows_paths: &[],
        windows_executables: &[],
        always_available_windows: false,
        linux_executables: &[],
        always_available_linux: false,
    },
    ExternalAppSpec {
        id: "sublime",
        default_label: "Sublime Text",
        kind: ExternalAppKind::Editor,
        macos_bundles: &["Sublime Text.app"],
        always_available_macos: false,
        windows_paths: &[
            r"%ProgramFiles%\Sublime Text\subl.exe",
            r"%ProgramFiles%\Sublime Text\sublime_text.exe",
            r"%ProgramFiles%\Sublime Text 3\sublime_text.exe",
        ],
        windows_executables: &["subl.exe", "sublime_text.exe"],
        always_available_windows: false,
        linux_executables: &["subl", "sublime_text"],
        always_available_linux: false,
    },
];

static INSTALLED_APPS: OnceLock<Vec<DetectedExternalApp>> = OnceLock::new();
static ICON_WARMUP_STARTED: OnceLock<()> = OnceLock::new();
static CACHED_ICON_IDS: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();

/// Returns all detected external applications on this machine, cached once per
/// process.
pub fn installed_apps() -> &'static [DetectedExternalApp] {
    INSTALLED_APPS.get_or_init(detect_installed_apps)
}

/// Returns the cached external applications if background discovery has already
/// completed, without performing any filesystem I/O on the calling thread.
pub fn try_installed_apps() -> Option<&'static [DetectedExternalApp]> {
    INSTALLED_APPS.get().map(Vec::as_slice)
}

/// Resolves the user's preferred app ID, falling back to the best available
/// editor / file manager / terminal.
pub fn resolve_selected_app(preferred_id: Option<&str>) -> DetectedExternalApp {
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
        default_label: "Finder",
        kind: ExternalAppKind::FileManager,
        target_path: None,
    })
}

/// Non-blocking variant of [`resolve_selected_app`] for UI render paths.
///
/// Uses the full detected list once background discovery has completed; before
/// that, returns a lightweight placeholder derived from the static spec table
/// without touching the filesystem.
pub fn resolve_selected_app_nonblocking(preferred_id: Option<&str>) -> DetectedExternalApp {
    if INSTALLED_APPS.get().is_some() {
        return resolve_selected_app(preferred_id);
    }
    if let Some(id) = preferred_id
        && let Some(spec) = EXTERNAL_APP_SPECS.iter().find(|spec| spec.id == id)
    {
        return DetectedExternalApp {
            id: spec.id,
            default_label: spec.default_label,
            kind: spec.kind,
            target_path: None,
        };
    }
    DetectedExternalApp {
        id: "finder",
        default_label: "Finder",
        kind: ExternalAppKind::FileManager,
        target_path: None,
    }
}

/// Returns the platform-specific directory used to cache extracted PNG icons.
pub fn icon_cache_dir() -> PathBuf {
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

/// Extracts and caches 64×64 PNG icons for any detected apps that don't yet have
/// a cached icon on disk. Safe to run on a background thread; returns `true` if
/// at least one new icon was extracted.
pub fn warm_icon_cache_sync() -> bool {
    if ICON_WARMUP_STARTED.set(()).is_err() {
        return false;
    }
    let ready_ids = CACHED_ICON_IDS.get_or_init(|| Mutex::new(HashSet::new()));
    let mut extracted_any = false;
    let mut found_ready = Vec::new();
    for app in installed_apps() {
        let target = app.cached_icon_path();
        if target.is_file() {
            found_ready.push(app.id);
            continue;
        }
        let Some(app_target) = app.target_path.as_deref() else {
            continue;
        };
        if extract_platform_app_icon_png(app_target, &target) {
            found_ready.push(app.id);
            extracted_any = true;
        }
    }
    let has_ready = !found_ready.is_empty();
    if has_ready && let Ok(mut guard) = ready_ids.lock() {
        guard.extend(found_ready);
    }
    extracted_any || has_ready
}

/// Launches `dir` in the selected external application.
pub fn open_directory_in_app(app: &DetectedExternalApp, dir: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("open");
        if app.id != "finder" {
            if let Some(bundle) = &app.target_path {
                cmd.arg("-a").arg(bundle);
            } else {
                cmd.arg("-a").arg(app.default_label);
            }
        }
        cmd.arg("--")
            .arg(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;

        if app.id == "finder" {
            Command::new("explorer")
                .arg(dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            return Ok(());
        }

        let program = app
            .target_path
            .clone()
            .unwrap_or_else(|| PathBuf::from("explorer.exe"));
        let file_name = program
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();

        let mut cmd = if file_name.ends_with(".cmd") || file_name.ends_with(".bat") {
            let launch_arg = format_windows_cmd_launch_arg(&program, dir)?;
            let mut c = Command::new("cmd");
            c.args(["/D", "/S", "/C"]).raw_arg(launch_arg);
            c.creation_flags(CREATE_NO_WINDOW);
            c
        } else if file_name == "wt.exe" {
            let mut c = Command::new(&program);
            c.args(["-d"]).arg(dir);
            c
        } else if file_name == "pwsh.exe" || file_name == "powershell.exe" {
            let mut c = Command::new(&program);
            c.args([
                "-NoExit",
                "-Command",
                "Set-Location -LiteralPath $env:GITHUNK_TARGET_DIR",
            ])
            .env("GITHUNK_TARGET_DIR", dir);
            c
        } else if file_name == "cmd.exe" {
            let mut c = Command::new(&program);
            c.args(["/K"]).current_dir(dir);
            c
        } else {
            let mut c = Command::new(&program);
            c.arg("--").arg(dir);
            c
        };

        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if app.id == "finder" {
            Command::new("xdg-open")
                .arg("--")
                .arg(dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            return Ok(());
        }
        let program = app
            .target_path
            .clone()
            .unwrap_or_else(|| PathBuf::from("xdg-open"));
        let mut cmd = Command::new(&program);
        if app.kind == ExternalAppKind::Terminal {
            cmd.current_dir(dir);
        } else {
            cmd.arg("--").arg(dir);
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(())
    }
}

/// Resolves the effective filesystem path to pass to an external app.
///
/// Terminals always receive a directory (the parent directory when `target` is a file),
/// while editors and file managers receive `target` directly.
pub fn effective_open_target(kind: ExternalAppKind, target: &Path, is_dir: bool) -> PathBuf {
    if !is_dir && kind == ExternalAppKind::Terminal {
        target
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(target)
            .to_path_buf()
    } else {
        target.to_path_buf()
    }
}

/// Opens either a directory or a file in the selected external application.
///
/// - Directories delegate to [`open_directory_in_app`].
/// - Files opened in the system file manager are revealed (`open -R` on macOS, `explorer /select,` on Windows).
/// - Files opened in a terminal open their parent directory.
/// - Files opened in an editor are passed directly to that editor.
pub fn open_path_in_app(app: &DetectedExternalApp, target: &Path) -> std::io::Result<()> {
    let is_dir = target.is_dir();
    if is_dir {
        return open_directory_in_app(app, target);
    }
    if app.kind == ExternalAppKind::Terminal {
        let dir = effective_open_target(app.kind, target, false);
        return open_directory_in_app(app, &dir);
    }
    if app.kind == ExternalAppKind::FileManager {
        #[cfg(target_os = "macos")]
        {
            Command::new("open")
                .arg("-R")
                .arg("--")
                .arg(target)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            return Ok(());
        }
        #[cfg(target_os = "windows")]
        {
            Command::new("explorer")
                .arg(format!("/select,{}", target.display()))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            return Ok(());
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let dir = target.parent().unwrap_or(target);
            return open_directory_in_app(app, dir);
        }
    }
    // Editor opening a file directly.
    open_directory_in_app(app, target)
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
                    default_label: spec.default_label,
                    kind: spec.kind,
                    target_path: bundle_path,
                });
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        for spec in EXTERNAL_APP_SPECS {
            let exe_path = find_windows_executable(spec.windows_paths, spec.windows_executables);
            if exe_path.is_some() || spec.always_available_windows {
                detected.push(DetectedExternalApp {
                    id: spec.id,
                    default_label: spec.default_label,
                    kind: spec.kind,
                    target_path: exe_path,
                });
            }
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for spec in EXTERNAL_APP_SPECS {
            let exe_path = find_on_path(spec.linux_executables);
            if exe_path.is_some() || spec.always_available_linux {
                detected.push(DetectedExternalApp {
                    id: spec.id,
                    default_label: spec.default_label,
                    kind: spec.kind,
                    target_path: exe_path,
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

#[cfg(target_os = "windows")]
fn expand_windows_env(template: &str) -> Option<PathBuf> {
    let mut out = String::with_capacity(template.len() + 32);
    let mut rest = template;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after_start = &rest[start + 1..];
        let Some(end) = after_start.find('%') else {
            out.push('%');
            out.push_str(after_start);
            return Some(PathBuf::from(out));
        };
        let var_name = &after_start[..end];
        let val = std::env::var(var_name).ok()?;
        out.push_str(&val);
        rest = &after_start[end + 1..];
    }
    out.push_str(rest);
    Some(PathBuf::from(out))
}

#[cfg(target_os = "windows")]
fn find_windows_executable(paths: &[&str], executables: &[&str]) -> Option<PathBuf> {
    for template in paths {
        if let Some(candidate) = expand_windows_env(template)
            && candidate.is_file()
        {
            return Some(candidate);
        }
    }
    find_on_path(executables)
}

#[cfg(not(target_os = "macos"))]
fn find_on_path(executables: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for exe in executables {
        for dir in std::env::split_paths(&path_var) {
            let full = dir.join(exe);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

fn extract_platform_app_icon_png(app_target: &Path, dest_png: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        extract_macos_app_icon_png(app_target, dest_png)
    }
    #[cfg(target_os = "windows")]
    {
        extract_windows_app_icon_png(app_target, dest_png)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = (app_target, dest_png);
        false
    }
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
    let tmp_path = unique_icon_tmp_path(dest_png);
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

#[cfg(target_os = "windows")]
fn extract_windows_app_icon_png(exe_path: &Path, dest_png: &Path) -> bool {
    use std::os::windows::process::CommandExt as _;

    if !exe_path.is_file() {
        return false;
    }
    if let Some(parent) = dest_png.parent()
        && std::fs::create_dir_all(parent).is_err()
    {
        return false;
    }
    let tmp_path = unique_icon_tmp_path(dest_png);
    let script = r#"
Add-Type -AssemblyName System.Drawing
$icon = [System.Drawing.Icon]::ExtractAssociatedIcon($env:GITHUNK_ICON_SRC)
if ($null -eq $icon) { exit 1 }
$bmp = $icon.ToBitmap()
$resized = New-Object System.Drawing.Bitmap(64, 64)
$g = [System.Drawing.Graphics]::FromImage($resized)
$g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
$g.DrawImage($bmp, 0, 0, 64, 64)
$resized.Save($env:GITHUNK_ICON_DST, [System.Drawing.Imaging.ImageFormat]::Png)
$g.Dispose()
$resized.Dispose()
$bmp.Dispose()
$icon.Dispose()
"#;
    let status = Command::new(windows_powershell_path())
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            script,
        ])
        .env("GITHUNK_ICON_SRC", exe_path)
        .env("GITHUNK_ICON_DST", &tmp_path)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_apps_always_includes_file_manager_and_terminal() {
        let apps = installed_apps();
        assert!(apps.iter().any(|app| app.id == "finder"));
        assert!(apps.iter().any(|app| app.id == "terminal"));
    }

    #[test]
    fn resolve_selected_app_respects_preference_and_falls_back() {
        let terminal = resolve_selected_app(Some("terminal"));
        assert_eq!(terminal.id, "terminal");

        let fallback = resolve_selected_app(Some("non-existent-editor-xyz"));
        assert!(!fallback.id.is_empty());
        assert!(installed_apps().iter().any(|app| app.id == fallback.id));
    }

    #[test]
    fn cached_icon_path_uses_app_id_png() {
        let app = resolve_selected_app(Some("finder"));
        let path = app.cached_icon_path();
        assert_eq!(
            path.file_name().and_then(|n| n.to_str()),
            Some("finder.png")
        );
    }

    #[test]
    fn windows_cmd_launch_arg_wraps_both_paths_in_outer_quotes() {
        let arg = format_windows_cmd_launch_arg(
            Path::new(r"C:\Program Files\VS Code\bin\code.cmd"),
            Path::new(r"C:\Users\My User\repo & test"),
        )
        .unwrap();
        assert_eq!(
            arg,
            OsString::from(
                r#"""C:\Program Files\VS Code\bin\code.cmd" "C:\Users\My User\repo & test"""#
            )
        );
        assert!(
            format_windows_cmd_launch_arg(Path::new("code.cmd"), Path::new("bad\"path")).is_err()
        );
        assert!(
            format_windows_cmd_launch_arg(Path::new("code.cmd"), Path::new(r"C:\%TEMP%\repo"))
                .is_err()
        );
        let trailing =
            format_windows_cmd_launch_arg(Path::new(r"C:\bin\code.cmd"), Path::new(r"C:\repo\"))
                .unwrap();
        assert_eq!(
            trailing,
            OsString::from(r#"""C:\bin\code.cmd" "C:\repo\\"""#)
        );
    }

    #[test]
    fn effective_open_target_uses_parent_dir_for_terminals_on_files() {
        let file = Path::new("/tmp/repo/src/main.rs");
        assert_eq!(
            effective_open_target(ExternalAppKind::Terminal, file, false),
            PathBuf::from("/tmp/repo/src")
        );
        assert_eq!(
            effective_open_target(ExternalAppKind::Editor, file, false),
            PathBuf::from("/tmp/repo/src/main.rs")
        );
        assert_eq!(
            effective_open_target(ExternalAppKind::FileManager, file, false),
            PathBuf::from("/tmp/repo/src/main.rs")
        );
        let dir = Path::new("/tmp/repo/src");
        assert_eq!(
            effective_open_target(ExternalAppKind::Terminal, dir, true),
            PathBuf::from("/tmp/repo/src")
        );
    }
}

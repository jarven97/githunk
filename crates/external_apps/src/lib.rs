//! Cross-platform external application detection, icon extraction/caching, and
//! directory launching for GitHunk.
//!
//! Supports macOS (`.app` bundle discovery + `plutil`/`sips` icon caching + `open`),
//! Windows (standard install path & `PATH` discovery + PowerShell `System.Drawing`
//! icon extraction + `Command` launching), and Linux (`xdg-open` + `PATH` discovery).

mod specs;
mod theme_discovery;

pub use theme_discovery::{
    ExternalThemeEntry, ExternalThemeFormat, ExternalThemeKind, ExternalThemeSourceDir,
    discover_external_themes, discover_installed_theme_sources, scan_theme_source_dir,
};

use self::specs::EXTERNAL_APP_SPECS;

use std::collections::HashSet;
#[cfg(any(target_os = "windows", test))]
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
#[cfg(any(target_os = "macos", target_os = "windows"))]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

pub fn reap_child(mut child: std::process::Child) {
    #[cfg(unix)]
    {
        let _ = std::thread::Builder::new()
            .name("githunk-extapp-reaper".to_owned())
            .spawn(move || {
                let _ = child.wait();
            });
    }
    #[cfg(not(unix))]
    {
        let _ = &mut child;
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
static NEXT_ICON_TMP_ID: AtomicU64 = AtomicU64::new(0);

#[cfg(any(target_os = "macos", target_os = "windows"))]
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
    let raw_program = program.to_str().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "program path is not valid UTF-8",
        )
    })?;
    let raw_dir = dir.to_str().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "directory path is not valid UTF-8",
        )
    })?;
    let program_clean = githunk_platform::format_windows_shell_path_str(raw_program);
    let dir_clean = githunk_platform::format_windows_shell_path_str(raw_dir);
    for value in [program_clean.as_str(), dir_clean.as_str()] {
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
        quote_arg(&program_clean),
        quote_arg(&dir_clean),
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
    githunk_platform::default_app_data_dir()
        .join("cache")
        .join("app-icons")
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
        let child = cmd
            .arg("--")
            .arg(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        reap_child(child);
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;

        let clean_dir = githunk_platform::windows_shell_path(dir);

        if app.id == "finder" {
            Command::new("explorer")
                .arg(&clean_dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            return Ok(());
        }

        let program = app
            .target_path
            .as_deref()
            .map(githunk_platform::windows_shell_path)
            .unwrap_or_else(|| PathBuf::from("explorer.exe"));
        let file_name = program
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();

        let mut cmd = if file_name.ends_with(".cmd") || file_name.ends_with(".bat") {
            let launch_arg = format_windows_cmd_launch_arg(&program, &clean_dir)?;
            let mut c = Command::new("cmd");
            c.args(["/D", "/S", "/C"]).raw_arg(launch_arg);
            c.creation_flags(CREATE_NO_WINDOW);
            c
        } else if file_name == "wt.exe" {
            let mut c = Command::new(&program);
            c.args(["-d"]).arg(&clean_dir);
            c
        } else if file_name == "pwsh.exe" || file_name == "powershell.exe" {
            let mut c = Command::new(&program);
            c.args([
                "-NoExit",
                "-Command",
                "Set-Location -LiteralPath $env:GITHUNK_TARGET_DIR",
            ])
            .env("GITHUNK_TARGET_DIR", &clean_dir);
            c
        } else if file_name == "cmd.exe" {
            let mut c = Command::new(&program);
            c.args(["/K"]).current_dir(&clean_dir);
            c
        } else {
            let mut c = Command::new(&program);
            c.arg("--").arg(&clean_dir);
            c
        };

        let child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        reap_child(child);
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if app.id == "finder" {
            let child = Command::new("xdg-open")
                .arg("--")
                .arg(dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            reap_child(child);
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
        let child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        reap_child(child);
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
            let child = Command::new("open")
                .arg("-R")
                .arg("--")
                .arg(target)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            reap_child(child);
            return Ok(());
        }
        #[cfg(target_os = "windows")]
        {
            let clean_target = githunk_platform::windows_shell_path(target);
            Command::new("explorer")
                .arg(format!("/select,{}", clean_target.display()))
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

/// Reveals a file or directory in the host system's file manager and reaps the
/// spawned launcher process in the background on Unix.
pub fn reveal_in_file_manager(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let spawn_result = {
        let mut cmd = Command::new("open");
        if path.is_file() {
            cmd.arg("-R");
        }
        cmd.arg("--")
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    };
    #[cfg(target_os = "windows")]
    let spawn_result = {
        let clean_path = githunk_platform::windows_shell_path(path);
        let mut cmd = Command::new("explorer");
        if clean_path.is_file() {
            cmd.arg(format!("/select,{}", clean_path.display()));
        } else {
            cmd.arg(&clean_path);
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let spawn_result = {
        let target = if path.is_file() {
            path.parent().unwrap_or(path)
        } else {
            path
        };
        Command::new("xdg-open")
            .arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    };
    reap_child(spawn_result?);
    Ok(())
}

/// Opens a path using the host OS default handler and reaps the spawned
/// launcher process in the background on Unix.
pub fn open_path_default(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let spawn_result = Command::new("open")
        .arg("--")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    #[cfg(target_os = "windows")]
    let spawn_result = {
        let clean_path = githunk_platform::windows_shell_path(path);
        Command::new("rundll32.exe")
            .arg("shell32.dll,ShellExec_RunDLL")
            .arg(&clean_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let spawn_result = Command::new("xdg-open")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    reap_child(spawn_result?);
    Ok(())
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
        let verbatim = format_windows_cmd_launch_arg(
            Path::new(r"\\?\C:\Program Files\VS Code\bin\code.cmd"),
            Path::new(r"\\?\C:\Users\dev\repo"),
        )
        .unwrap();
        assert_eq!(
            verbatim,
            OsString::from(r#"""C:\Program Files\VS Code\bin\code.cmd" "C:\Users\dev\repo"""#)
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

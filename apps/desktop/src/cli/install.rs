use super::*;

#[cfg(unix)]
pub(crate) fn build_unix_wrapper_script(exe_path: &Path) -> String {
    let quoted = shell_single_quote(&exe_path.to_string_lossy());
    format!(
        "#!/bin/sh\n\
         # GitHunk CLI launcher\n\
         export {CLI_ENV_FLAG}=1\n\
         exec {quoted} \"$@\"\n"
    )
}

#[cfg(unix)]
pub(super) fn shell_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

#[cfg(target_os = "macos")]
pub(super) fn app_bundle_cli_wrapper_path(exe_path: &Path) -> Option<PathBuf> {
    let app_dir = exe_path.ancestors().find(|ancestor| {
        ancestor
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
    })?;
    Some(app_dir.join("Contents/Resources/bin/githunk"))
}

#[cfg(unix)]
pub(super) fn fallback_cli_wrapper_path() -> PathBuf {
    settings::default_path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(std::env::temp_dir)
        .join("bin/githunk")
}

#[cfg(unix)]
pub(super) fn ensure_unix_wrapper_script_with_fallback(
    exe_path: &Path,
    fallback_path: &Path,
) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;

    #[cfg(target_os = "macos")]
    if let Some(bundle_script) = app_bundle_cli_wrapper_path(exe_path)
        && bundle_script.is_file()
    {
        return Ok(bundle_script);
    }

    let script = build_unix_wrapper_script(exe_path);
    if let Some(parent) = fallback_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(fallback_path, script)?;
    std::fs::set_permissions(fallback_path, std::fs::Permissions::from_mode(0o755))?;
    Ok(fallback_path.to_path_buf())
}

#[cfg(unix)]
pub(super) fn is_githunk_cli_target(link_target: &Path) -> bool {
    let text = link_target.to_string_lossy().to_ascii_lowercase();
    text.contains("githunk")
}

#[cfg(unix)]
pub(crate) fn cli_install_status_at(target: &Path) -> CliInstallStatus {
    match std::fs::symlink_metadata(target) {
        Ok(meta) => {
            if meta.file_type().is_symlink()
                && let Ok(dest) = std::fs::read_link(target)
            {
                if is_githunk_cli_target(&dest) && target.exists() {
                    return CliInstallStatus::Installed {
                        target: target.to_path_buf(),
                    };
                }
                return CliInstallStatus::Conflict {
                    target: target.to_path_buf(),
                    existing: dest,
                };
            }
            CliInstallStatus::Conflict {
                target: target.to_path_buf(),
                existing: target.to_path_buf(),
            }
        }
        Err(_) => CliInstallStatus::NotInstalled {
            target: target.to_path_buf(),
        },
    }
}

#[cfg(unix)]
pub(crate) fn default_unix_cli_target_with_home(home: Option<&Path>) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        let _ = home;
        PathBuf::from(DEFAULT_UNIX_CLI_TARGET)
    }
    #[cfg(not(target_os = "macos"))]
    {
        home.map(|h| h.join(".local/bin/githunk"))
            .unwrap_or_else(|| PathBuf::from(DEFAULT_UNIX_CLI_TARGET))
    }
}

#[cfg(unix)]
pub(crate) fn default_unix_cli_target() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    default_unix_cli_target_with_home(home.as_deref())
}

#[cfg(unix)]
pub(crate) fn cli_install_status() -> CliInstallStatus {
    cli_install_status_at(&default_unix_cli_target())
}

#[cfg(target_os = "macos")]
pub(super) fn run_macos_admin_shell(shell_command: &str) -> Result<(), String> {
    let escaped = shell_command.replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!("do shell script \"{escaped}\" with administrator privileges");
    let output = Command::new("osascript")
        .arg("-e")
        .arg(script)
        .output()
        .map_err(|error| format!("failed to launch osascript: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        if stderr.is_empty() {
            Err("administrator authorization was cancelled or failed".to_owned())
        } else {
            Err(stderr)
        }
    }
}

#[cfg(unix)]
pub(crate) fn install_cli_at(exe_path: &Path, target: &Path) -> Result<PathBuf, String> {
    install_cli_at_with_fallback(exe_path, target, &fallback_cli_wrapper_path())
}

#[cfg(unix)]
pub(super) fn install_cli_at_with_fallback(
    exe_path: &Path,
    target: &Path,
    fallback_path: &Path,
) -> Result<PathBuf, String> {
    let wrapper = ensure_unix_wrapper_script_with_fallback(exe_path, fallback_path)
        .map_err(|error| format!("failed to prepare githunk CLI wrapper: {error}"))?;

    if let CliInstallStatus::Conflict { existing, .. } = cli_install_status_at(target) {
        return Err(format!(
            "{} already exists and points to {}",
            target.display(),
            existing.display()
        ));
    }

    let direct_result = (|| -> std::io::Result<()> {
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if std::fs::symlink_metadata(target).is_ok() {
            std::fs::remove_file(target)?;
        }
        std::os::unix::fs::symlink(&wrapper, target)
    })();

    match direct_result {
        Ok(()) => Ok(target.to_path_buf()),
        #[cfg(target_os = "macos")]
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            let parent = target
                .parent()
                .map(|p| shell_single_quote(&p.to_string_lossy()))
                .unwrap_or_else(|| "'/usr/local/bin'".to_owned());
            let src = shell_single_quote(&wrapper.to_string_lossy());
            let dst = shell_single_quote(&target.to_string_lossy());
            run_macos_admin_shell(&format!("mkdir -p {parent} && ln -sf {src} {dst}"))?;
            Ok(target.to_path_buf())
        }
        Err(error) => Err(format!(
            "failed to install symlink at {}: {error}",
            target.display()
        )),
    }
}

#[cfg(unix)]
pub(crate) fn uninstall_cli_at(target: &Path) -> Result<PathBuf, String> {
    match cli_install_status_at(target) {
        CliInstallStatus::NotInstalled { .. } => Ok(target.to_path_buf()),
        CliInstallStatus::Conflict { existing, .. } => Err(format!(
            "refusing to remove {}: managed by {}",
            target.display(),
            existing.display()
        )),
        CliInstallStatus::Installed { .. } => match std::fs::remove_file(target) {
            Ok(()) => Ok(target.to_path_buf()),
            #[cfg(target_os = "macos")]
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                let dst = shell_single_quote(&target.to_string_lossy());
                run_macos_admin_shell(&format!("rm -f {dst}"))?;
                Ok(target.to_path_buf())
            }
            Err(error) => Err(format!("failed to remove {}: {error}", target.display())),
        },
    }
}

#[cfg(unix)]
pub(crate) fn install_cli() -> Result<PathBuf, String> {
    let exe = std::env::current_exe()
        .map_err(|error| format!("failed to locate GitHunk executable: {error}"))?;
    let target = default_unix_cli_target();
    install_cli_at(&exe, &target)
}

#[cfg(unix)]
pub(crate) fn uninstall_cli() -> Result<PathBuf, String> {
    let target = default_unix_cli_target();
    uninstall_cli_at(&target)
}

#[cfg(windows)]
pub(super) fn windows_exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
}

#[cfg(windows)]
pub(super) fn windows_powershell_exe() -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .unwrap_or_else(|| std::ffi::OsString::from(r"C:\Windows"));
    PathBuf::from(root)
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe")
}

#[cfg(windows)]
pub(super) fn read_windows_user_path() -> Result<String, String> {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let output = Command::new(windows_powershell_exe())
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "[Environment]::GetEnvironmentVariable('Path', 'User')",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("failed to query user PATH: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[cfg(windows)]
pub(super) fn write_windows_user_path(new_path: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let output = Command::new(windows_powershell_exe())
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "[Environment]::SetEnvironmentVariable('Path', $env:GITHUNK_NEW_USER_PATH, 'User')",
        ])
        .env("GITHUNK_NEW_USER_PATH", new_path)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("failed to update user PATH: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

#[cfg(windows)]
pub(super) fn normalize_windows_path_entry(entry: &str) -> String {
    entry.trim().trim_end_matches('\\').to_ascii_lowercase()
}

#[cfg(windows)]
pub(crate) fn cli_install_status() -> CliInstallStatus {
    let Some(dir) = windows_exe_dir() else {
        return CliInstallStatus::NotInstalled {
            target: PathBuf::from("HKCU\\Environment\\Path"),
        };
    };
    let needle = normalize_windows_path_entry(&dir.to_string_lossy());
    let installed = read_windows_user_path().is_ok_and(|path_var| {
        path_var
            .split(';')
            .any(|entry| normalize_windows_path_entry(entry) == needle)
    });
    if installed {
        CliInstallStatus::Installed { target: dir }
    } else {
        CliInstallStatus::NotInstalled { target: dir }
    }
}

#[cfg(windows)]
pub(crate) fn install_cli() -> Result<PathBuf, String> {
    let dir = windows_exe_dir()
        .ok_or_else(|| "failed to locate GitHunk executable directory".to_owned())?;
    let dir_str = dir.to_string_lossy().to_string();
    let needle = normalize_windows_path_entry(&dir_str);
    let current = read_windows_user_path()?;
    let mut entries: Vec<&str> = current
        .split(';')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .collect();
    if !entries
        .iter()
        .any(|entry| normalize_windows_path_entry(entry) == needle)
    {
        entries.push(&dir_str);
        write_windows_user_path(&entries.join(";"))?;
    }
    Ok(dir)
}

#[cfg(windows)]
pub(crate) fn uninstall_cli() -> Result<PathBuf, String> {
    let dir = windows_exe_dir()
        .ok_or_else(|| "failed to locate GitHunk executable directory".to_owned())?;
    let needle = normalize_windows_path_entry(&dir.to_string_lossy());
    let current = read_windows_user_path()?;
    let filtered: Vec<&str> = current
        .split(';')
        .map(str::trim)
        .filter(|entry| !entry.is_empty() && normalize_windows_path_entry(entry) != needle)
        .collect();
    write_windows_user_path(&filtered.join(";"))?;
    Ok(dir)
}

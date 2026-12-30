//! Zero-unsafe cross-platform Launch at Login registration.
//!
//! - macOS: `~/Library/LaunchAgents/com.githunk.app.plist`
//! - Windows: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (`GitHunk`) via `reg.exe`
//! - Linux: `~/.config/autostart/githunk.desktop`

use std::fs;
use std::path::{Path, PathBuf};

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const MACOS_LAUNCH_AGENT_LABEL: &str = "com.githunk.app";
pub(crate) const SILENT_START_ARG: &str = "--silent";

/// Registers or removes GitHunk's launch-at-login entry for the current user.
pub(crate) fn apply(launch_at_login: bool, silent_start: bool) -> Result<(), String> {
    let exe = std::env::current_exe()
        .map(|path| {
            githunk_util::path::canonicalize_path(&path)
                .unwrap_or_else(|_| githunk_util::path::strip_windows_verbatim_prefix(&path))
        })
        .map_err(|err| format!("failed to locate executable: {err}"))?;
    apply_for_executable(&exe, launch_at_login, silent_start)
}

#[cfg(target_os = "macos")]
fn apply_for_executable(
    exe: &Path,
    launch_at_login: bool,
    silent_start: bool,
) -> Result<(), String> {
    let plist_path = macos_launch_agent_path()
        .ok_or_else(|| "could not determine home directory for LaunchAgents".to_owned())?;
    apply_macos_plist_at(&plist_path, exe, launch_at_login, silent_start)
}

#[cfg(target_os = "windows")]
fn apply_for_executable(
    exe: &Path,
    launch_at_login: bool,
    silent_start: bool,
) -> Result<(), String> {
    use std::os::windows::process::CommandExt as _;
    use std::process::Command;

    const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    const VALUE_NAME: &str = "GitHunk";
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let system_root = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .unwrap_or_else(|| std::ffi::OsString::from(r"C:\Windows"));
    let reg_exe = PathBuf::from(system_root).join("System32").join("reg.exe");
    let mut cmd = Command::new(reg_exe);
    cmd.creation_flags(CREATE_NO_WINDOW);
    if launch_at_login {
        let command = format_windows_run_command(exe, silent_start);
        cmd.args([
            "add", RUN_KEY, "/v", VALUE_NAME, "/t", "REG_SZ", "/d", &command, "/f",
        ]);
    } else {
        cmd.args(["delete", RUN_KEY, "/v", VALUE_NAME, "/f"]);
    }

    let output = cmd
        .output()
        .map_err(|err| format!("failed to run reg.exe: {err}"))?;
    if output.status.success() || !launch_at_login {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(format!("reg.exe failed: {}", stderr.trim()))
    }
}

#[cfg(target_os = "linux")]
fn apply_for_executable(
    exe: &Path,
    launch_at_login: bool,
    silent_start: bool,
) -> Result<(), String> {
    let desktop_path = linux_autostart_path()
        .ok_or_else(|| "could not determine autostart directory".to_owned())?;
    apply_linux_desktop_at(&desktop_path, exe, launch_at_login, silent_start)
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn apply_for_executable(
    _exe: &Path,
    _launch_at_login: bool,
    _silent_start: bool,
) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "macos")]
fn macos_launch_agent_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    Some(
        home.join("Library")
            .join("LaunchAgents")
            .join(format!("{MACOS_LAUNCH_AGENT_LABEL}.plist")),
    )
}

#[cfg(target_os = "linux")]
fn linux_autostart_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(base.join("autostart").join("githunk.desktop"))
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn apply_macos_plist_at(
    plist_path: &Path,
    exe: &Path,
    launch_at_login: bool,
    silent_start: bool,
) -> Result<(), String> {
    if !launch_at_login {
        match fs::remove_file(plist_path) {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(format!("failed to remove LaunchAgent plist: {err}")),
        }
    }
    if let Some(parent) = plist_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("failed to create LaunchAgents directory: {err}"))?;
    }
    let content = render_macos_plist(MACOS_LAUNCH_AGENT_LABEL, exe, silent_start);
    let tmp_path = plist_path.with_extension("plist.tmp");
    fs::write(&tmp_path, content)
        .map_err(|err| format!("failed to write temporary LaunchAgent plist: {err}"))?;
    fs::rename(&tmp_path, plist_path).map_err(|err| {
        let _ = fs::remove_file(&tmp_path);
        format!("failed to install LaunchAgent plist: {err}")
    })
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn apply_linux_desktop_at(
    desktop_path: &Path,
    exe: &Path,
    launch_at_login: bool,
    silent_start: bool,
) -> Result<(), String> {
    if !launch_at_login {
        match fs::remove_file(desktop_path) {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(format!("failed to remove autostart desktop entry: {err}")),
        }
    }
    if let Some(parent) = desktop_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("failed to create autostart directory: {err}"))?;
    }
    let content = render_linux_desktop_entry(exe, silent_start);
    fs::write(desktop_path, content)
        .map_err(|err| format!("failed to write autostart desktop entry: {err}"))
}

#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(crate) fn render_macos_plist(label: &str, exe: &Path, silent_start: bool) -> String {
    let mut args = format!(
        "        <string>{}</string>\n",
        xml_escape(&exe.to_string_lossy())
    );
    if silent_start {
        args.push_str(&format!("        <string>{SILENT_START_ARG}</string>\n"));
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{label}</string>
    <key>ProgramArguments</key>
    <array>
{args}    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <false/>
</dict>
</plist>
"#,
        label = xml_escape(label),
        args = args
    )
}

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn format_windows_run_command(exe: &Path, silent_start: bool) -> String {
    let clean = githunk_util::path::format_windows_shell_path_str(&exe.to_string_lossy());
    let quoted = format!("\"{}\"", clean.replace('"', "\\\""));
    if silent_start {
        format!("{quoted} {SILENT_START_ARG}")
    } else {
        quoted
    }
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
pub(crate) fn render_linux_desktop_entry(exe: &Path, silent_start: bool) -> String {
    let quoted = format!("\"{}\"", exe.to_string_lossy().replace('"', "\\\""));
    let exec = if silent_start {
        format!("{quoted} {SILENT_START_ARG}")
    } else {
        quoted
    };
    format!(
        "[Desktop Entry]\nType=Application\nName=GitHunk\nExec={exec}\nX-GNOME-Autostart-enabled=true\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "githunk-autostart-{tag}-{}-{id}",
            std::process::id()
        ))
    }

    #[test]
    fn macos_plist_renders_and_escapes_xml() {
        let exe = Path::new("/Applications/GitHunk & Co.app/Contents/MacOS/githunk");
        let normal = render_macos_plist(MACOS_LAUNCH_AGENT_LABEL, exe, false);
        assert!(normal.contains("<string>com.githunk.app</string>"));
        assert!(normal.contains("/Applications/GitHunk &amp; Co.app/Contents/MacOS/githunk"));
        assert!(!normal.contains(SILENT_START_ARG));

        let silent = render_macos_plist(MACOS_LAUNCH_AGENT_LABEL, exe, true);
        assert!(silent.contains("<string>--silent</string>"));
    }

    #[test]
    fn macos_plist_install_update_and_remove_round_trip() {
        let dir = unique_temp_dir("plist");
        let plist_path = dir.join("LaunchAgents").join("com.githunk.app.plist");
        let exe = Path::new("/Applications/GitHunk.app/Contents/MacOS/githunk");

        apply_macos_plist_at(&plist_path, exe, true, false).expect("install plist");
        let content = fs::read_to_string(&plist_path).expect("read plist");
        assert!(!content.contains(SILENT_START_ARG));

        apply_macos_plist_at(&plist_path, exe, true, true).expect("update plist to silent");
        let updated = fs::read_to_string(&plist_path).expect("read updated plist");
        assert!(updated.contains(SILENT_START_ARG));

        apply_macos_plist_at(&plist_path, exe, false, true).expect("remove plist");
        assert!(!plist_path.exists());
        // Removing a second time is idempotent.
        apply_macos_plist_at(&plist_path, exe, false, false).expect("idempotent remove");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn windows_and_linux_autostart_commands_include_silent_flag_when_enabled() {
        let win_exe = Path::new(r"C:\Program Files\GitHunk\githunk.exe");
        assert_eq!(
            format_windows_run_command(win_exe, false),
            r#""C:\Program Files\GitHunk\githunk.exe""#
        );
        assert_eq!(
            format_windows_run_command(win_exe, true),
            r#""C:\Program Files\GitHunk\githunk.exe" --silent"#
        );

        let linux_exe = Path::new("/usr/bin/githunk");
        assert!(
            render_linux_desktop_entry(linux_exe, false).contains("Exec=\"/usr/bin/githunk\"\n")
        );
        assert!(
            render_linux_desktop_entry(linux_exe, true)
                .contains("Exec=\"/usr/bin/githunk\" --silent\n")
        );
    }
}

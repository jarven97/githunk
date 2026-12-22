use std::path::Path;

use githunk_plugin_remote_proto::{RpcError, RpcErrorCode};

pub(super) fn reveal_path_on_host(target: &Path) -> Result<(), RpcError> {
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        if target.is_file() {
            c.arg("-R").arg("--").arg(target);
        } else {
            c.arg("--").arg(target);
        }
        c
    };

    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("explorer");
        if target.is_file() {
            c.arg(format!("/select,{}", target.display()));
        } else {
            c.arg(target);
        }
        c
    };

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let mut cmd = {
        let dir = if target.is_file() {
            target.parent().unwrap_or(target)
        } else {
            target
        };
        let mut c = std::process::Command::new("xdg-open");
        c.arg(dir);
        c
    };

    cmd.spawn()
        .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("reveal path failed: {e}")))?;
    Ok(())
}

pub(super) fn open_path_in_editor_on_host(
    target: &Path,
    editor: Option<&str>,
) -> Result<(), RpcError> {
    let normalized = editor
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    #[cfg(target_os = "macos")]
    {
        let app_name = match normalized.as_deref() {
            Some("vscode" | "code" | "visual-studio-code") => Some("Visual Studio Code"),
            Some("cursor") => Some("Cursor"),
            Some("zed") => Some("Zed"),
            Some("windsurf") => Some("Windsurf"),
            Some("sublime" | "subl" | "sublime-text") => Some("Sublime Text"),
            Some("rustrover") => Some("RustRover"),
            Some("webstorm") => Some("WebStorm"),
            Some("idea" | "intellij") => Some("IntelliJ IDEA"),
            Some("finder") => return reveal_path_on_host(target),
            Some(other) => {
                return Err(RpcError::new(
                    RpcErrorCode::InvalidRequest,
                    format!("unsupported editor identifier: {other}"),
                ));
            }
            None => None,
        };
        if let Some(app) = app_name {
            std::process::Command::new("open")
                .arg("-a")
                .arg(app)
                .arg("--")
                .arg(target)
                .spawn()
                .map_err(|e| {
                    RpcError::new(RpcErrorCode::Internal, format!("open in {app} failed: {e}"))
                })?;
            return Ok(());
        }
        for app in ["Cursor", "Visual Studio Code", "Zed"] {
            let status = std::process::Command::new("open")
                .arg("-a")
                .arg(app)
                .arg("--")
                .arg(target)
                .status();
            if status.is_ok_and(|s| s.success()) {
                return Ok(());
            }
        }
        reveal_path_on_host(target)
    }

    #[cfg(not(target_os = "macos"))]
    {
        let bin = match normalized.as_deref() {
            Some("vscode" | "code" | "visual-studio-code") | None => "code",
            Some("cursor") => "cursor",
            Some("zed") => "zed",
            Some("windsurf") => "windsurf",
            Some("sublime" | "subl" | "sublime-text") => "subl",
            Some("rustrover") => "rustrover",
            Some("webstorm") => "webstorm",
            Some("idea" | "intellij") => "idea",
            Some("finder" | "explorer") => return reveal_path_on_host(target),
            Some(other) => {
                return Err(RpcError::new(
                    RpcErrorCode::InvalidRequest,
                    format!("unsupported editor identifier: {other}"),
                ));
            }
        };
        std::process::Command::new(bin)
            .arg("--")
            .arg(target)
            .spawn()
            .map_err(|e| {
                RpcError::new(RpcErrorCode::Internal, format!("open in {bin} failed: {e}"))
            })?;
        Ok(())
    }
}

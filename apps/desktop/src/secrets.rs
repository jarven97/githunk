use githunk_platform::PlatformError;

#[cfg(target_os = "macos")]
const KEYCHAIN_SERVICE: &str = "dev.GitHunk.GitHunk";

#[cfg(any(target_os = "windows", test))]
pub(crate) fn windows_credential_target(key: &str) -> String {
    format!("GitHunk:{key}")
}

#[cfg(any(target_os = "windows", test))]
pub(crate) fn encode_utf16_nul(value: &str) -> Result<Vec<u16>, PlatformError> {
    if value.contains('\0') {
        return Err(PlatformError::Failed(
            "credential string must not contain NUL characters".into(),
        ));
    }
    let mut wide: Vec<u16> = value.encode_utf16().collect();
    wide.push(0);
    Ok(wide)
}

/// Formats an interactive `/usr/bin/security -i` command line so secret values
/// are passed over stdin rather than process argv.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn format_security_add_password_stdin(
    service: &str,
    key: &str,
    value: &str,
) -> Result<String, PlatformError> {
    fn escape_security_arg(field: &str, s: &str) -> Result<String, PlatformError> {
        if s.chars().any(|ch| ch == '\0' || ch == '\r' || ch == '\n') {
            return Err(PlatformError::Failed(format!(
                "keychain {field} must not contain NUL or newline characters"
            )));
        }
        let mut out = String::with_capacity(s.len() + 2);
        out.push('"');
        for ch in s.chars() {
            match ch {
                '\\' => out.push_str("\\\\"),
                '"' => out.push_str("\\\""),
                other => out.push(other),
            }
        }
        out.push('"');
        Ok(out)
    }

    let svc = escape_security_arg("service", service)?;
    let acct = escape_security_arg("key", key)?;
    let secret = escape_security_arg("value", value)?;
    Ok(format!(
        "add-generic-password -U -s {svc} -a {acct} -w {secret}\n"
    ))
}

#[cfg(target_os = "macos")]
pub(crate) fn get_secret(key: &str) -> Result<Option<String>, PlatformError> {
    let output = std::process::Command::new("/usr/bin/security")
        .args([
            "find-generic-password",
            "-s",
            KEYCHAIN_SERVICE,
            "-a",
            key,
            "-w",
        ])
        .output()
        .map_err(|err| PlatformError::Failed(err.to_string()))?;
    if output.status.success() {
        let value = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        Ok((!value.is_empty()).then_some(value))
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("could not be found") || output.status.code() == Some(44) {
            Ok(None)
        } else {
            Err(PlatformError::Failed(stderr.trim().to_owned()))
        }
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn set_secret(key: &str, value: &str) -> Result<(), PlatformError> {
    use std::io::Write as _;
    use std::process::Stdio;

    let stdin_script = format_security_add_password_stdin(KEYCHAIN_SERVICE, key, value)?;
    let mut child = std::process::Command::new("/usr/bin/security")
        .arg("-i")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| PlatformError::Failed(err.to_string()))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(stdin_script.as_bytes())
            .map_err(|err| PlatformError::Failed(err.to_string()))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|err| PlatformError::Failed(err.to_string()))?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stderr_trimmed = stderr.trim();
    if output.status.success() && !stderr_trimmed.contains("security:") {
        Ok(())
    } else {
        Err(PlatformError::Failed(stderr_trimmed.to_owned()))
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn delete_secret(key: &str) -> Result<(), PlatformError> {
    let output = std::process::Command::new("/usr/bin/security")
        .args(["delete-generic-password", "-s", KEYCHAIN_SERVICE, "-a", key])
        .output()
        .map_err(|err| PlatformError::Failed(err.to_string()))?;
    if output.status.success() || output.status.code() == Some(44) {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("could not be found") {
            Ok(())
        } else {
            Err(PlatformError::Failed(stderr.trim().to_owned()))
        }
    }
}

#[cfg(target_os = "windows")]
mod win_cred {
    use std::ptr;

    use githunk_platform::PlatformError;

    use super::{encode_utf16_nul, windows_credential_target};

    const CRED_TYPE_GENERIC: u32 = 1;
    const CRED_PERSIST_LOCAL_MACHINE: u32 = 2;
    const ERROR_NOT_FOUND: u32 = 1168;

    #[repr(C)]
    struct FileTime {
        low_date_time: u32,
        high_date_time: u32,
    }

    #[repr(C)]
    struct CredentialW {
        flags: u32,
        cred_type: u32,
        target_name: *mut u16,
        comment: *mut u16,
        last_written: FileTime,
        credential_blob_size: u32,
        credential_blob: *mut u8,
        persist: u32,
        attribute_count: u32,
        attributes: *mut core::ffi::c_void,
        target_alias: *mut u16,
        user_name: *mut u16,
    }

    #[allow(unsafe_code)]
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLastError() -> u32;
    }

    #[allow(unsafe_code)]
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn CredReadW(
            target_name: *const u16,
            cred_type: u32,
            flags: u32,
            credential: *mut *mut CredentialW,
        ) -> i32;
        fn CredWriteW(credential: *const CredentialW, flags: u32) -> i32;
        fn CredDeleteW(target_name: *const u16, cred_type: u32, flags: u32) -> i32;
        fn CredFree(buffer: *mut core::ffi::c_void);
    }

    #[allow(unsafe_code)]
    pub(super) fn get_secret(key: &str) -> Result<Option<String>, PlatformError> {
        let target = encode_utf16_nul(&windows_credential_target(key))?;
        let mut cred_ptr: *mut CredentialW = ptr::null_mut();
        // SAFETY: `target` is NUL-terminated UTF-16 and lives across the call.
        let ok = unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred_ptr) };
        if ok == 0 {
            // SAFETY: `GetLastError` reads the calling thread's last Win32 error code.
            let err = unsafe { GetLastError() };
            if err == ERROR_NOT_FOUND {
                return Ok(None);
            }
            return Err(PlatformError::Failed(format!(
                "Windows CredReadW failed (error {err})"
            )));
        }
        if cred_ptr.is_null() {
            return Err(PlatformError::Failed(
                "Windows CredReadW returned null credential".into(),
            ));
        }
        struct CredGuard(*mut CredentialW);
        impl Drop for CredGuard {
            #[allow(unsafe_code)]
            fn drop(&mut self) {
                // SAFETY: `self.0` is a non-null buffer returned by `CredReadW`.
                unsafe { CredFree(self.0.cast()) };
            }
        }
        let _guard = CredGuard(cred_ptr);
        // SAFETY: `CredReadW` succeeded and `cred_ptr` is non-null, so it
        // points to a valid `CredentialW` allocated by advapi32 until `_guard`
        // drops and calls `CredFree`.
        let result = unsafe {
            let cred = &*cred_ptr;
            let bytes = if cred.credential_blob.is_null() || cred.credential_blob_size == 0 {
                &[]
            } else {
                std::slice::from_raw_parts(cred.credential_blob, cred.credential_blob_size as usize)
            };
            let text = String::from_utf8(bytes.to_vec()).map_err(|_| {
                PlatformError::Failed("stored credential is not valid UTF-8".into())
            })?;
            Ok((!text.trim().is_empty()).then_some(text))
        };
        drop(_guard);
        result
    }

    #[allow(unsafe_code)]
    pub(super) fn set_secret(key: &str, value: &str) -> Result<(), PlatformError> {
        let mut target = encode_utf16_nul(&windows_credential_target(key))?;
        let mut user = encode_utf16_nul(key)?;
        let mut blob = value.as_bytes().to_vec();
        let cred_blob_size = u32::try_from(blob.len())
            .map_err(|_| PlatformError::Failed("credential value is too large".into()))?;
        let cred = CredentialW {
            flags: 0,
            cred_type: CRED_TYPE_GENERIC,
            target_name: target.as_mut_ptr(),
            comment: ptr::null_mut(),
            last_written: FileTime {
                low_date_time: 0,
                high_date_time: 0,
            },
            credential_blob_size: cred_blob_size,
            credential_blob: if blob.is_empty() {
                ptr::null_mut()
            } else {
                blob.as_mut_ptr()
            },
            persist: CRED_PERSIST_LOCAL_MACHINE,
            attribute_count: 0,
            attributes: ptr::null_mut(),
            target_alias: ptr::null_mut(),
            user_name: user.as_mut_ptr(),
        };
        // SAFETY: All pointers in `cred` reference live stack/Vec buffers for
        // the duration of `CredWriteW`.
        let ok = unsafe { CredWriteW(&cred, 0) };
        if ok == 0 {
            // SAFETY: `GetLastError` reads the calling thread's last Win32 error code.
            let err = unsafe { GetLastError() };
            return Err(PlatformError::Failed(format!(
                "Windows CredWriteW failed (error {err})"
            )));
        }
        Ok(())
    }

    #[allow(unsafe_code)]
    pub(super) fn delete_secret(key: &str) -> Result<(), PlatformError> {
        let target = encode_utf16_nul(&windows_credential_target(key))?;
        // SAFETY: `target` is NUL-terminated UTF-16 and lives across the call.
        let ok = unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) };
        if ok == 0 {
            // SAFETY: `GetLastError` reads the calling thread's last Win32 error code.
            let err = unsafe { GetLastError() };
            if err == ERROR_NOT_FOUND {
                return Ok(());
            }
            return Err(PlatformError::Failed(format!(
                "Windows CredDeleteW failed (error {err})"
            )));
        }
        Ok(())
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn get_secret(key: &str) -> Result<Option<String>, PlatformError> {
    win_cred::get_secret(key)
}

#[cfg(target_os = "windows")]
pub(crate) fn set_secret(key: &str, value: &str) -> Result<(), PlatformError> {
    win_cred::set_secret(key, value)
}

#[cfg(target_os = "windows")]
pub(crate) fn delete_secret(key: &str) -> Result<(), PlatformError> {
    win_cred::delete_secret(key)
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn linux_secret_label(key: &str) -> Result<String, PlatformError> {
    if key.is_empty() || key.chars().any(|ch| ch == '\0' || ch == '\r' || ch == '\n') {
        return Err(PlatformError::Failed(
            "secret key must be non-empty and must not contain NUL or newline characters".into(),
        ));
    }
    Ok(format!("GitHunk ({key})"))
}

#[cfg(target_os = "linux")]
mod linux_secret {
    use std::io::Write as _;
    use std::process::{Command, Stdio};

    use githunk_platform::PlatformError;

    use super::linux_secret_label;

    const SECRET_SERVICE_ATTR: &str = "dev.GitHunk.GitHunk";

    fn map_spawn_error(err: std::io::Error) -> PlatformError {
        if err.kind() == std::io::ErrorKind::NotFound {
            PlatformError::Unsupported(
                "secret-tool not found (install libsecret-tools for Linux keyring support)".into(),
            )
        } else {
            PlatformError::Failed(err.to_string())
        }
    }

    pub(super) fn get_secret(key: &str) -> Result<Option<String>, PlatformError> {
        let _ = linux_secret_label(key)?;
        let output = Command::new("secret-tool")
            .args(["lookup", "service", SECRET_SERVICE_ATTR, "account", key])
            .output()
            .map_err(map_spawn_error)?;
        if output.status.success() {
            let value = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            Ok((!value.is_empty()).then_some(value))
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stderr_trimmed = stderr.trim();
            if output.status.code() == Some(1) && stderr_trimmed.is_empty() {
                Ok(None)
            } else {
                Err(PlatformError::Failed(if stderr_trimmed.is_empty() {
                    format!("secret-tool lookup failed ({})", output.status)
                } else {
                    stderr_trimmed.to_owned()
                }))
            }
        }
    }

    pub(super) fn set_secret(key: &str, value: &str) -> Result<(), PlatformError> {
        let label = linux_secret_label(key)?;
        if value.contains('\0') {
            return Err(PlatformError::Failed(
                "secret value must not contain NUL characters".into(),
            ));
        }
        let mut child = Command::new("secret-tool")
            .args([
                "store",
                "--label",
                &label,
                "service",
                SECRET_SERVICE_ATTR,
                "account",
                key,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(map_spawn_error)?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(value.as_bytes())
                .map_err(|err| PlatformError::Failed(err.to_string()))?;
        }
        let output = child
            .wait_with_output()
            .map_err(|err| PlatformError::Failed(err.to_string()))?;
        if output.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            Err(PlatformError::Failed(if stderr.is_empty() {
                format!("secret-tool store failed ({})", output.status)
            } else {
                stderr
            }))
        }
    }

    pub(super) fn delete_secret(key: &str) -> Result<(), PlatformError> {
        let _ = linux_secret_label(key)?;
        let output = Command::new("secret-tool")
            .args(["clear", "service", SECRET_SERVICE_ATTR, "account", key])
            .output()
            .map_err(map_spawn_error)?;
        if output.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            Err(PlatformError::Failed(if stderr.is_empty() {
                format!("secret-tool clear failed ({})", output.status)
            } else {
                stderr
            }))
        }
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn get_secret(key: &str) -> Result<Option<String>, PlatformError> {
    linux_secret::get_secret(key)
}

#[cfg(target_os = "linux")]
pub(crate) fn set_secret(key: &str, value: &str) -> Result<(), PlatformError> {
    linux_secret::set_secret(key, value)
}

#[cfg(target_os = "linux")]
pub(crate) fn delete_secret(key: &str) -> Result<(), PlatformError> {
    linux_secret::delete_secret(key)
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub(crate) fn get_secret(_key: &str) -> Result<Option<String>, PlatformError> {
    Err(PlatformError::Unsupported(
        "secret store unavailable".into(),
    ))
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub(crate) fn set_secret(_key: &str, _value: &str) -> Result<(), PlatformError> {
    Err(PlatformError::Unsupported(
        "secret store unavailable".into(),
    ))
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub(crate) fn delete_secret(_key: &str) -> Result<(), PlatformError> {
    Err(PlatformError::Unsupported(
        "secret store unavailable".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_credential_helpers_format_and_reject_nul() {
        assert_eq!(
            windows_credential_target("forge.github.token"),
            "GitHunk:forge.github.token"
        );
        let wide = encode_utf16_nul("abc").unwrap();
        assert_eq!(wide, vec![b'a' as u16, b'b' as u16, b'c' as u16, 0]);
        assert!(encode_utf16_nul("bad\0val").is_err());
    }

    #[test]
    fn linux_secret_label_formats_and_validates_key() {
        assert_eq!(
            linux_secret_label("forge.github.token").unwrap(),
            "GitHunk (forge.github.token)"
        );
        assert!(linux_secret_label("").is_err());
        assert!(linux_secret_label("bad\nkey").is_err());
        assert!(linux_secret_label("bad\0key").is_err());
    }
}

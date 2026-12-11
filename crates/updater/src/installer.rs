#[cfg(target_os = "windows")]
use std::fs;
#[cfg(any(target_os = "windows", test))]
use std::path::{Path, PathBuf};
#[cfg(target_os = "windows")]
use std::process::Command;

#[cfg(target_os = "windows")]
use anyhow::Result;

#[cfg(any(target_os = "windows", test))]
use super::MAX_PACKAGE_BYTES;
#[cfg(target_os = "windows")]
use super::download::verify_file;

#[cfg(any(target_os = "windows", test))]
pub(super) const UPDATE_INSTALL_ARG: &str = "--install-update";

#[cfg(any(target_os = "windows", test))]
#[derive(Debug, PartialEq, Eq)]
pub(super) enum InstallerArgs {
    Normal,
    Invalid,
    Install {
        setup: PathBuf,
        exe: PathBuf,
        pid: u32,
        sha256: String,
        size: u64,
    },
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn installer_args<I, S>(args: I) -> InstallerArgs
where
    I: IntoIterator<Item = S>,
    S: Into<std::ffi::OsString>,
{
    use std::ffi::OsStr;
    let args: Vec<_> = args.into_iter().map(Into::into).collect();
    if args
        .get(1)
        .is_none_or(|arg| arg.as_os_str() != OsStr::new(UPDATE_INSTALL_ARG))
    {
        return InstallerArgs::Normal;
    }
    let [_, _, setup, exe, pid, sha256, size] = args.as_slice() else {
        return InstallerArgs::Invalid;
    };
    let (Some(pid), Some(sha256), Some(size)) = (
        pid.to_str().and_then(|value| value.parse::<u32>().ok()),
        sha256.to_str(),
        size.to_str().and_then(|value| value.parse::<u64>().ok()),
    ) else {
        return InstallerArgs::Invalid;
    };
    if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return InstallerArgs::Invalid;
    }
    if size == 0 || size > MAX_PACKAGE_BYTES {
        return InstallerArgs::Invalid;
    }
    InstallerArgs::Install {
        setup: PathBuf::from(setup),
        exe: PathBuf::from(exe),
        pid,
        sha256: sha256.to_string(),
        size,
    }
}

/// Windows entry point: call once before creating any windows. Ordinary launches
/// return immediately; helper launches wait for the app, install, and restart.
#[cfg(target_os = "windows")]
pub(crate) fn run_update_installer_helper() {
    let args = match installer_args(std::env::args_os()) {
        InstallerArgs::Normal => return,
        InstallerArgs::Invalid => {
            eprintln!("Invalid update helper arguments.");
            std::process::exit(1);
        }
        InstallerArgs::Install {
            setup,
            exe,
            pid,
            sha256,
            size,
        } => (setup, exe, pid, sha256, size),
    };
    let (setup, exe, pid, sha256, size) = args;
    let helper = match std::env::current_exe().and_then(fs::canonicalize) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("Update helper: {error}");
            std::process::exit(1);
        }
    };
    let setup = match fs::canonicalize(&setup) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("Update helper: {error}");
            std::process::exit(1);
        }
    };
    if helper
        .file_name()
        .is_none_or(|name| name != "githunk-update-helper.exe")
        || helper.parent() != setup.parent()
        || setup
            .extension()
            .is_none_or(|extension| !extension.eq_ignore_ascii_case("exe"))
    {
        eprintln!("Update helper: package is outside its work directory.");
        std::process::exit(1);
    }
    if let Err(error) = wait_for_process(pid) {
        eprintln!("Update helper: {error}");
        std::process::exit(1);
    }
    if let Err(error) = verify_file(&setup, size, &sha256) {
        eprintln!("Update helper: package verification failed: {error:#}");
        std::process::exit(1);
    }
    let script = installer_script(&setup, &exe, pid, size, &sha256);
    let status = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .status();
    match status {
        Ok(status) if status.success() => std::process::exit(0),
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(error) => {
            eprintln!("Update helper: {error}");
            std::process::exit(1);
        }
    }
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn installer_script(
    setup: &Path,
    exe: &Path,
    pid: u32,
    size: u64,
    sha256: &str,
) -> String {
    format!(
        r#"$ErrorActionPreference='Stop'; $secureDir=$null
try {{
  $p=Get-Process -Id {pid} -ErrorAction SilentlyContinue; if ($p) {{ $p.WaitForExit() }}
  $secureDir=Join-Path $env:ProgramFiles ('GitHunk-update-' + [guid]::NewGuid().ToString('N'))
  [IO.Directory]::CreateDirectory($secureDir) | Out-Null
  $acl=New-Object Security.AccessControl.DirectorySecurity
  $acl.SetAccessRuleProtection($true,$false)
  foreach ($sid in @('S-1-5-32-544','S-1-5-18')) {{
    $identity=New-Object Security.Principal.SecurityIdentifier($sid)
    $rule=New-Object Security.AccessControl.FileSystemAccessRule($identity,'FullControl','ContainerInherit,ObjectInherit','None','Allow')
    $acl.AddAccessRule($rule)
  }}
  Set-Acl -Path $secureDir -AclObject $acl
  $verifiedSetup=Join-Path $secureDir ([IO.Path]::GetFileName({setup}))
  $source=[IO.File]::Open({setup},[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::Read)
  $destination=[IO.File]::Open($verifiedSetup,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None)
  $hasher=[Security.Cryptography.SHA256]::Create()
  try {{
    $buffer=New-Object byte[] 1048576
    $total=0
    while (($read=$source.Read($buffer,0,$buffer.Length)) -gt 0) {{
      $destination.Write($buffer,0,$read)
      [void]$hasher.TransformBlock($buffer,0,$read,$null,0)
      $total += $read
    }}
    [void]$hasher.TransformFinalBlock($buffer,0,0)
    $actual=([BitConverter]::ToString($hasher.Hash)).Replace('-','').ToLowerInvariant()
  }} finally {{
    $destination.Dispose(); $source.Dispose(); $hasher.Dispose()
  }}
  if ($total -ne {size} -or $actual -ne '{sha256}') {{ throw 'Downloaded installer verification failed.' }}
  $p=Start-Process -FilePath $verifiedSetup -ArgumentList '/S' -Verb Runas -Wait -PassThru
  if ($p.ExitCode -ne 0) {{ exit $p.ExitCode }}
  Start-Process -FilePath {exe}
}} finally {{
  if ($secureDir -and [IO.Directory]::Exists($secureDir)) {{ Remove-Item -LiteralPath $secureDir -Recurse -Force }}
}}"#,
        setup = powershell_quote(setup),
        exe = powershell_quote(exe),
        sha256 = sha256.to_ascii_lowercase(),
    )
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn powershell_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "''"))
}

#[cfg(target_os = "windows")]
pub(super) fn wait_for_process(pid: u32) -> Result<()> {
    let script = format!(
        "$p=Get-Process -Id {pid} -ErrorAction SilentlyContinue; if ($p) {{ $p.WaitForExit() }}"
    );
    let status = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .status()?;
    if status.success() {
        Ok(())
    } else {
        anyhow::bail!("could not wait for process {pid}")
    }
}

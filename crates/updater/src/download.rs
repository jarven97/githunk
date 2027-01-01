use std::fmt;
use std::fs;
use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex};

use anyhow::{Context as _, Result, bail};
use sha2::{Digest as _, Sha256};

use super::source::Asset;
use super::{
    CONNECT_TIMEOUT_SECS, DOWNLOAD_TIMEOUT_SECS, MAX_METADATA_BYTES, MAX_STDERR_BYTES,
    METADATA_TIMEOUT_SECS, USER_AGENT, UpdateError,
};

// -- bounded, cancellable curl -------------------------------------------------

#[derive(Clone, Default)]
pub struct CancelToken(Arc<CancelState>);

#[derive(Default)]
struct CancelState {
    cancelled: AtomicBool,
    child: Mutex<Option<std::process::Child>>,
}

impl CancelToken {
    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(AtomicOrdering::Acquire)
    }

    pub(super) fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(Cancelled.into())
        } else {
            Ok(())
        }
    }

    pub fn cancel(&self) {
        self.0.cancelled.store(true, AtomicOrdering::Release);
        if let Ok(mut child) = self.0.child.lock()
            && let Some(child) = child.as_mut()
        {
            let _ = child.kill();
        }
    }
}

#[derive(Debug)]
pub struct Cancelled;

impl fmt::Display for Cancelled {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("cancelled")
    }
}

impl std::error::Error for Cancelled {}

pub(super) struct Body {
    stdout: std::process::ChildStdout,
    stderr: Option<std::thread::JoinHandle<String>>,
    cancel: CancelToken,
    max_len: u64,
    received: u64,
}

impl Read for Body {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.cancel
            .check()
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::Interrupted, error))?;
        let read = self.stdout.read(buffer)?;
        self.received += read as u64;
        if self.received > self.max_len {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "response exceeds its size limit",
            ));
        }
        Ok(read)
    }
}

impl Body {
    pub(super) fn finish(mut self) -> Result<()> {
        self.cancel.check()?;
        let stderr = self
            .stderr
            .take()
            .context("curl stderr reader is missing")?
            .join()
            .map_err(|_| anyhow::anyhow!("curl stderr reader failed"))?;
        self.cancel.check()?;
        let mut child = self
            .cancel
            .0
            .child
            .lock()
            .map_err(|_| anyhow::anyhow!("curl lock poisoned"))?
            .take()
            .context("curl child is missing")?;
        let status = child.wait()?;
        self.cancel.check()?;
        if status.success() {
            Ok(())
        } else {
            Err(UpdateError(format!("Download failed: {status} {}", stderr.trim())).into())
        }
    }
}

impl Drop for Body {
    fn drop(&mut self) {
        if let Ok(mut child) = self.cancel.0.child.lock()
            && let Some(mut child) = child.take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub(super) fn curl() -> Command {
    #[cfg(target_os = "macos")]
    let mut command = Command::new("/usr/bin/curl");
    #[cfg(target_os = "windows")]
    let command = {
        let system = std::env::var_os("SystemRoot")
            .map(|root| PathBuf::from(root).join("System32").join("curl.exe"));
        let mut command = Command::new(system.as_deref().unwrap_or_else(|| Path::new("curl.exe")));
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
        command
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let command = Command::new("curl");
    #[cfg(target_os = "macos")]
    for var in [
        "MallocStackLogging",
        "MallocStackLoggingNoCompact",
        "MallocStackLoggingLite",
        "MallocStackLoggingDirectory",
    ] {
        command.env_remove(var);
    }
    command
}

pub(super) fn curl_protocol_options(allow_http: bool) -> [&'static str; 4] {
    if allow_http {
        ["--proto", "=http,https", "--proto-redir", "=http,https"]
    } else {
        ["--proto", "=https", "--proto-redir", "=https"]
    }
}

pub(super) fn get(
    url: &str,
    timeout_secs: u64,
    max_len: u64,
    cancel: &CancelToken,
) -> Result<Body> {
    cancel.check()?;
    let mut child = curl()
        .arg("--disable")
        .args([
            "--silent",
            "--show-error",
            "--fail",
            "--location",
            "--max-redirs",
            "10",
        ])
        .args(curl_protocol_options(cfg!(debug_assertions)))
        .arg("--connect-timeout")
        .arg(CONNECT_TIMEOUT_SECS.to_string())
        .arg("--max-time")
        .arg(timeout_secs.to_string())
        .arg("--max-filesize")
        .arg(max_len.to_string())
        .arg("--user-agent")
        .arg(USER_AGENT)
        .arg("--url")
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .context("Could not start curl.")?;
    let stdout = child.stdout.take().context("curl stdout is missing")?;
    let mut stderr = child.stderr.take().context("curl stderr is missing")?;
    let stderr = std::thread::spawn(move || {
        let mut buffer = [0; 4096];
        let mut captured = Vec::new();
        loop {
            match stderr.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    let remaining = MAX_STDERR_BYTES.saturating_sub(captured.len() as u64) as usize;
                    captured.extend_from_slice(&buffer[..read.min(remaining)]);
                }
            }
        }
        String::from_utf8_lossy(&captured).into_owned()
    });
    if let Ok(mut slot) = cancel.0.child.lock() {
        *slot = Some(child);
        if cancel.is_cancelled()
            && let Some(c) = slot.as_mut()
        {
            let _ = c.kill();
        }
    }
    Ok(Body {
        stdout,
        stderr: Some(stderr),
        cancel: cancel.clone(),
        max_len,
        received: 0,
    })
}

pub(super) fn get_text(url: &str) -> Result<String> {
    let mut body = get(
        url,
        METADATA_TIMEOUT_SECS,
        MAX_METADATA_BYTES,
        &CancelToken::default(),
    )?;
    let mut text = String::new();
    body.read_to_string(&mut text)
        .context("Could not read the update response.")?;
    body.finish()?;
    Ok(text)
}

// -- downloads -----------------------------------------------------------------

pub(super) fn hex(bytes: &[u8]) -> String {
    githunk_util::hex::encode_hex_lower(bytes)
}

pub(super) fn verify_values(
    size: u64,
    sha256: &str,
    expected_size: u64,
    expected_sha256: &str,
) -> Result<()> {
    if size != expected_size || !sha256.eq_ignore_ascii_case(expected_sha256) {
        bail!("Package verification failed (size or SHA-256 mismatch).");
    }
    Ok(())
}

#[cfg(any(target_os = "windows", test))]
pub fn verify_file(path: &Path, expected_size: u64, expected_sha256: &str) -> Result<()> {
    let mut file =
        fs::File::open(path).with_context(|| format!("Could not open {}", path.display()))?;
    let size = file.metadata()?.len();
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    verify_values(
        size,
        &hex(&hasher.finalize()),
        expected_size,
        expected_sha256,
    )
}

pub fn download(
    asset: &Asset,
    destination: &Path,
    progress: &AtomicU64,
    cancel: &CancelToken,
) -> Result<()> {
    let mut created = false;
    let result = (|| -> Result<()> {
        cancel.check()?;
        let mut body = get(
            &asset.url,
            DOWNLOAD_TIMEOUT_SECS,
            asset.size.saturating_add(1),
            cancel,
        )?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(destination)
            .with_context(|| format!("Could not create {}", destination.display()))?;
        created = true;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0; 64 * 1024];
        let mut size = 0;
        loop {
            cancel.check()?;
            let read = match body.read(&mut buffer) {
                Ok(read) => read,
                Err(_) if cancel.is_cancelled() => return Err(Cancelled.into()),
                Err(error) => return Err(error.into()),
            };
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
            file.write_all(&buffer[..read])?;
            size += read as u64;
            progress.store(size, AtomicOrdering::Relaxed);
        }
        cancel.check()?;
        if let Err(error) = body.finish() {
            if cancel.is_cancelled() {
                return Err(Cancelled.into());
            }
            return Err(error);
        }
        file.sync_all()?;
        drop(file);
        cancel.check()?;
        verify_values(size, &hex(&hasher.finalize()), asset.size, &asset.sha256)?;
        cancel.check()
    })();
    if result.is_err()
        && created
        && let Err(error) = fs::remove_file(destination)
    {
        log::warn!(
            "Could not remove cancelled download {}: {error}",
            destination.display()
        );
    }
    result
}

pub fn url_file_name(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let name = path.rsplit('/').next().unwrap_or_default();
    let safe = !name.is_empty()
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|char| char.is_ascii_alphanumeric() || "-_.".contains(char));
    if safe {
        name.to_string()
    } else {
        "update-package".to_string()
    }
}

pub(super) fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

static NEXT_NONCE: AtomicU64 = AtomicU64::new(1);

pub fn unique_staging(target: &Path) -> PathBuf {
    let nonce = NEXT_NONCE.fetch_add(1, AtomicOrdering::Relaxed);
    with_suffix(target, &format!(".{}-{nonce}.part", std::process::id()))
}

#[cfg(any(target_os = "windows", test))]
pub fn work_dir(version: &str) -> Result<PathBuf> {
    let base = std::env::temp_dir();
    loop {
        let nonce = NEXT_NONCE.fetch_add(1, AtomicOrdering::Relaxed);
        let path = base.join(format!(
            "githunk-update-{version}-{}-{nonce}",
            std::process::id()
        ));
        match fs::create_dir(&path) {
            Ok(()) => {
                fs::write(
                    path.join(".owner"),
                    format!("{} {nonce}\n", std::process::id()),
                )?;
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub fn download_dir() -> PathBuf {
    #[cfg(target_os = "linux")]
    if let Some(dir) = std::env::var_os("XDG_DOWNLOAD_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
    {
        return dir;
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|home| home.join("Downloads"))
        .filter(|path| path.is_dir())
        .unwrap_or_else(std::env::temp_dir)
}

pub fn platform_extension(name: &str) -> String {
    #[cfg(target_os = "macos")]
    if !name.to_ascii_lowercase().ends_with(".dmg") && !name.to_ascii_lowercase().ends_with(".zip")
    {
        return format!("{name}.dmg");
    }
    #[cfg(target_os = "windows")]
    if !name.to_ascii_lowercase().ends_with(".exe") {
        return format!("{name}.exe");
    }
    #[cfg(target_os = "linux")]
    if !name.to_ascii_lowercase().ends_with(".tar.gz")
        && !name.to_ascii_lowercase().ends_with(".appimage")
    {
        return format!("{name}.tar.gz");
    }
    name.to_string()
}

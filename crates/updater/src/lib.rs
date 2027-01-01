//! Verified GitHub release updates (headless core).
//!
//! The repository is never inferred: configure `GITHUNK_UPDATE_REPO=owner/repo`
//! at build time, or use `GITHUNK_UPDATE_MANIFEST_URL` in a debug build for a
//! local release server. GPUI window/global state lives in the desktop host
//! (`apps/desktop/src/updater_host.rs`).

mod download;
mod installer;
mod source;
mod version;

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde::{Deserialize, Serialize};

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub use download::download_dir;
#[cfg(any(target_os = "windows", test))]
pub use download::verify_file;
use download::with_suffix;
#[cfg(any(target_os = "windows", test))]
pub use download::work_dir;
pub use download::{
    CancelToken, Cancelled, download, platform_extension, unique_staging, url_file_name,
};
#[cfg(any(target_os = "windows", test))]
pub use installer::UPDATE_INSTALL_ARG;
#[cfg(target_os = "windows")]
pub use installer::run_update_installer_helper;
pub use source::{
    Asset, Manifest, Release, Source, evaluate, fetch_manifest, is_configured, platform_key,
    resolve_source,
};
#[cfg(test)]
use {
    download::{curl_protocol_options, hex, verify_values},
    installer::{
        InstallerArgs, elevated_installer_script, encode_powershell_utf16le_base64, installer_args,
        installer_script,
    },
    source::{
        ReleaseEntry, atom_source, atom_tags, expanded_manifest_url, newest_release,
        parse_manifest, parse_repo, select_asset,
    },
    version::{Version, is_newer, needs_confirmation},
};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const CHECK_INTERVAL_SECS: i64 = 24 * 60 * 60;
pub const STARTUP_DELAY: Duration = Duration::from_secs(5);
pub const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
const CONNECT_TIMEOUT_SECS: u64 = 10;
const METADATA_TIMEOUT_SECS: u64 = 60;
const DOWNLOAD_TIMEOUT_SECS: u64 = 30 * 60;
const MAX_METADATA_BYTES: u64 = 1 << 20;
const MAX_PACKAGE_BYTES: u64 = 1 << 30;
const MAX_STDERR_BYTES: u64 = 64 * 1024;
const MAX_NOTES_CHARS: usize = 4000;
const MAX_ATOM_RELEASES: usize = 10;
const USER_AGENT: &str = concat!("GitHunk/", env!("CARGO_PKG_VERSION"));
const CHECK_FILE: &str = "update-check.json";

#[derive(Debug)]
pub struct UpdateError(pub String);

impl fmt::Display for UpdateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for UpdateError {}

pub fn error_text(error: &anyhow::Error) -> String {
    match error.downcast_ref::<UpdateError>() {
        Some(error) => error.0.clone(),
        None => format!("{error:#}"),
    }
}

pub fn due(last_check: Option<i64>, now: i64) -> bool {
    last_check.is_none_or(|last| now.saturating_sub(last) >= CHECK_INTERVAL_SECS || last > now)
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64)
}

// -- persistence ---------------------------------------------------------------

#[derive(Default, Serialize, Deserialize)]
struct CheckRecord {
    last_check: Option<i64>,
}

pub fn load_check(path: &Path) -> Option<i64> {
    let text = fs::read_to_string(path)
        .inspect_err(|error| {
            if error.kind() != std::io::ErrorKind::NotFound {
                log::warn!("Could not read {}: {error}", path.display());
            }
        })
        .ok()?;
    serde_json::from_str::<CheckRecord>(&text)
        .ok()
        .and_then(|record| record.last_check)
}

pub fn save_check(path: &Path, last_check: i64) {
    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);
    let result = (|| -> Result<()> {
        use std::io::Write as _;

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let seq = NEXT_TEMP_ID.fetch_add(1, AtomicOrdering::Relaxed);
        let temporary = with_suffix(path, &format!(".{}.{}.tmp", std::process::id(), seq));
        let payload = serde_json::to_vec(&CheckRecord {
            last_check: Some(last_check),
        })?;
        {
            let mut file = fs::File::create(&temporary)?;
            file.write_all(&payload)?;
            file.sync_all()?;
        }
        #[cfg(not(target_os = "windows"))]
        {
            if let Err(error) = fs::rename(&temporary, path) {
                let _ = fs::remove_file(&temporary);
                return Err(error.into());
            }
        }
        #[cfg(target_os = "windows")]
        {
            if let Err(error) = fs::rename(&temporary, path) {
                if !path.exists() {
                    let _ = fs::remove_file(&temporary);
                    return Err(error.into());
                }
                let backup = with_suffix(path, &format!(".{}.{}.bak", std::process::id(), seq));
                let _ = fs::remove_file(&backup);
                fs::rename(path, &backup)?;
                match fs::rename(&temporary, path) {
                    Ok(()) => {
                        let _ = fs::remove_file(&backup);
                    }
                    Err(replace_err) => {
                        let _ = fs::rename(&backup, path);
                        let _ = fs::remove_file(&temporary);
                        return Err(replace_err.into());
                    }
                }
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        log::warn!(
            "Could not persist update check time in {}: {error:#}",
            path.display()
        );
    }
}

pub fn default_check_path() -> PathBuf {
    githunk_platform::default_app_data_dir().join(CHECK_FILE)
}

pub fn cleanup_work(work: &Path) {
    if let Err(error) = fs::remove_dir_all(work) {
        log::warn!("Could not remove {}: {error}", work.display());
    }
}

pub fn cleanup_files(archive: &Path, work: Option<&Path>) {
    if let Err(error) = fs::remove_file(archive)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!("Could not remove {}: {error}", archive.display());
    }
    if let Some(work) = work {
        cleanup_work(work);
    }
}

#[cfg(test)]
mod tests;

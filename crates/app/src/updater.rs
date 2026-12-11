//! Verified GitHub release updates. The repository is never inferred: configure
//! `GITHUNK_UPDATE_REPO=owner/repo` at build time, or use
//! `GITHUNK_UPDATE_MANIFEST_URL` in a debug build for a local release server.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};
use gpui_kit::{App, Global};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const CHECK_INTERVAL_SECS: i64 = 24 * 60 * 60;
const STARTUP_DELAY: Duration = Duration::from_secs(5);
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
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
struct UpdateError(String);

impl fmt::Display for UpdateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for UpdateError {}

fn error_text(error: &anyhow::Error) -> String {
    match error.downcast_ref::<UpdateError>() {
        Some(error) => error.0.clone(),
        None => format!("{error:#}"),
    }
}

#[derive(Clone, Debug)]
struct Source {
    manifest_url: String,
    page_url: String,
}

fn parse_repo(value: &str) -> Option<String> {
    let value = value.trim().trim_end_matches('/');
    let value = value.strip_suffix(".git").unwrap_or(value);
    let path = ["https://github.com/", "http://github.com/", "github.com/"]
        .iter()
        .find_map(|prefix| value.strip_prefix(prefix))
        .unwrap_or(value);
    let mut parts = path.split('/');
    let owner = parts.next()?;
    let repo = parts.next()?;
    let valid = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .chars()
                .all(|char| char.is_ascii_alphanumeric() || matches!(char, '-' | '_' | '.'))
    };
    (parts.next().is_none() && valid(owner) && valid(repo)).then(|| format!("{owner}/{repo}"))
}

fn configured_repo() -> Option<String> {
    option_env!("GITHUNK_UPDATE_REPO").and_then(parse_repo)
}

pub fn repo_url() -> Option<String> {
    configured_repo().map(|repo| format!("https://github.com/{repo}"))
}

fn override_source() -> Option<Source> {
    #[cfg(debug_assertions)]
    if let Ok(url) = std::env::var("GITHUNK_UPDATE_MANIFEST_URL")
        && !url.trim().is_empty()
    {
        return Some(Source {
            page_url: repo_url().unwrap_or_else(|| url.clone()),
            manifest_url: url,
        });
    }
    None
}

pub fn is_configured() -> bool {
    override_source().is_some() || configured_repo().is_some()
}

fn resolve_source() -> Result<Source> {
    if let Some(source) = override_source() {
        return Ok(source);
    }
    let repo = configured_repo()
        .ok_or_else(|| UpdateError("Updates are not configured for this build.".to_string()))?;
    api_source(&repo).or_else(|error| {
        log::warn!("GitHub release API unavailable, trying Atom: {error:#}");
        web_source(&repo)
    })
}

fn api_source(repo: &str) -> Result<Source> {
    let url = format!("https://api.github.com/repos/{repo}/releases?per_page=20");
    let entries: Vec<ReleaseEntry> =
        serde_json::from_str(&get_text(&url)?).context("Could not read GitHub releases.")?;
    newest_release(&entries)
        .ok_or_else(|| UpdateError("No published release contains latest.json.".to_string()).into())
}

fn web_source(repo: &str) -> Result<Source> {
    let feed = get_text(&format!("https://github.com/{repo}/releases.atom"))?;
    let tags = atom_tags(&feed);
    atom_source(repo, &tags, |tag| {
        get_text(&format!(
            "https://github.com/{repo}/releases/expanded_assets/{tag}"
        ))
    })
}

fn atom_source(
    repo: &str,
    tags: &[String],
    mut fetch: impl FnMut(&str) -> Result<String>,
) -> Result<Source> {
    let checked = tags.len().min(MAX_ATOM_RELEASES);
    if checked == 0 {
        return Err(
            UpdateError("No versioned release was found in the Atom feed.".to_string()).into(),
        );
    }
    for tag in tags.iter().take(MAX_ATOM_RELEASES) {
        let html = match fetch(tag) {
            Ok(html) => html,
            Err(error) => {
                log::warn!("Could not read Atom assets for {tag}: {error:#}");
                continue;
            }
        };
        if let Some(manifest_url) = expanded_manifest_url(&html, tag) {
            return Ok(Source {
                manifest_url,
                page_url: format!("https://github.com/{repo}/releases/tag/{tag}"),
            });
        }
        log::warn!("Atom release {tag} does not contain latest.json; trying an older release");
    }
    Err(UpdateError(format!(
        "No release among the newest {checked} Atom entries contains latest.json."
    ))
    .into())
}

#[derive(Debug, Deserialize)]
struct ReleaseEntry {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<EntryAsset>,
}

#[derive(Debug, Deserialize)]
struct EntryAsset {
    name: String,
    browser_download_url: String,
}

fn newest_release(entries: &[ReleaseEntry]) -> Option<Source> {
    entries
        .iter()
        .filter(|entry| !entry.draft && Version::parse(&entry.tag_name).is_some())
        .filter_map(|entry| {
            let asset = entry
                .assets
                .iter()
                .find(|asset| asset.name == "latest.json")?;
            Some((entry, &asset.browser_download_url))
        })
        .max_by(|(left, _), (right, _)| {
            Version::parse(&left.tag_name).cmp(&Version::parse(&right.tag_name))
        })
        .map(|(entry, url)| Source {
            manifest_url: url.clone(),
            page_url: entry.html_url.clone(),
        })
}

fn atom_tags(feed: &str) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    let mut rest = feed;
    while let Some(offset) = rest.find("/releases/tag/") {
        rest = &rest[offset + "/releases/tag/".len()..];
        let end = rest.find(['"', '\'']).unwrap_or(rest.len());
        let tag = &rest[..end];
        if Version::parse(tag).is_some() && !tags.iter().any(|existing| existing == tag) {
            tags.push(tag.to_string());
        }
        rest = &rest[end..];
    }
    tags.sort_by(|left, right| Version::parse(right).cmp(&Version::parse(left)));
    tags
}

fn expanded_manifest_url(html: &str, tag: &str) -> Option<String> {
    let needle = format!("/releases/download/{tag}/latest.json");
    let offset = html.find(&needle)?;
    let start = html[..offset].rfind(['"', '\''])? + 1;
    let url = &html[start..offset + needle.len()];
    if url.starts_with('/') {
        Some(format!("https://github.com{url}"))
    } else if url.starts_with("https://github.com/") {
        Some(url.to_string())
    } else {
        None
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Version {
    core: [u64; 3],
    prerelease: Option<String>,
}

impl Version {
    fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        let value = value.strip_prefix('v').unwrap_or(value);
        let (version, build) = value
            .split_once('+')
            .map_or((value, None), |(a, b)| (a, Some(b)));
        if build.is_some_and(|build| {
            build.split('.').any(|part| {
                part.is_empty()
                    || !part
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            })
        }) {
            return None;
        }
        let (core, prerelease) = match version.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (version, None),
        };
        if prerelease.is_some_and(|pre| {
            pre.split('.').any(|part| {
                part.is_empty()
                    || !part
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                    || (part.bytes().all(|byte| byte.is_ascii_digit())
                        && part.len() > 1
                        && part.starts_with('0'))
            })
        }) {
            return None;
        }
        let mut numbers = core.split('.');
        let parse_number = |value: &str| {
            (!value.is_empty()
                && !(value.len() > 1 && value.starts_with('0'))
                && value.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| value.parse::<u64>().ok())
            .flatten()
        };
        let parsed = Self {
            core: [
                parse_number(numbers.next()?)?,
                parse_number(numbers.next()?)?,
                parse_number(numbers.next()?)?,
            ],
            prerelease: prerelease.map(str::to_string),
        };
        numbers.next().is_none().then_some(parsed)
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.core
            .cmp(&other.core)
            .then_with(|| match (&self.prerelease, &other.prerelease) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(left), Some(right)) => {
                    let mut left = left.split('.');
                    let mut right = right.split('.');
                    loop {
                        match (left.next(), right.next()) {
                            (None, None) => return Ordering::Equal,
                            (None, Some(_)) => return Ordering::Less,
                            (Some(_), None) => return Ordering::Greater,
                            (Some(left), Some(right)) => {
                                let ordering = match (left.parse::<u64>(), right.parse::<u64>()) {
                                    (Ok(left), Ok(right)) => left.cmp(&right),
                                    (Ok(_), Err(_)) => Ordering::Less,
                                    (Err(_), Ok(_)) => Ordering::Greater,
                                    (Err(_), Err(_)) => left.cmp(right),
                                };
                                if ordering != Ordering::Equal {
                                    return ordering;
                                }
                            }
                        }
                    }
                }
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn is_newer(candidate: &str, current: &str) -> bool {
    match (Version::parse(candidate), Version::parse(current)) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => false,
    }
}

fn platform_key() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

#[derive(Clone, Debug, Deserialize)]
struct Manifest {
    version: String,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    assets: HashMap<String, Asset>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Asset {
    url: String,
    sha256: String,
    size: u64,
}

#[derive(Clone, Debug)]
pub struct Release {
    version: String,
    notes: String,
    asset: Option<Asset>,
}

impl Release {
    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn notes(&self) -> &str {
        &self.notes
    }

    pub fn asset(&self) -> Option<&Asset> {
        self.asset.as_ref()
    }

    pub fn is_prerelease(&self) -> bool {
        Version::parse(&self.version).is_some_and(|version| version.prerelease.is_some())
    }

    pub fn needs_prerelease_confirmation(&self) -> bool {
        needs_confirmation(CURRENT_VERSION, &self.version)
    }
}

fn needs_confirmation(current: &str, target: &str) -> bool {
    Version::parse(current).is_some_and(|current| current.prerelease.is_none())
        && Version::parse(target).is_some_and(|target| target.prerelease.is_some())
}

fn parse_manifest(text: &str) -> Result<Manifest> {
    let manifest: Manifest = serde_json::from_str(text).context("Could not read latest.json.")?;
    if Version::parse(&manifest.version).is_none() {
        bail!("latest.json contains an invalid version.");
    }
    Ok(manifest)
}

fn select_asset(manifest: &Manifest, key: &str) -> Option<Asset> {
    let asset = manifest.assets.get(key)?;
    let valid_checksum =
        asset.sha256.len() == 64 && asset.sha256.bytes().all(|byte| byte.is_ascii_hexdigit());
    let valid_url = if cfg!(debug_assertions) {
        asset.url.starts_with("https://") || asset.url.starts_with("http://")
    } else {
        asset.url.starts_with("https://")
    };
    (valid_checksum && valid_url && asset.size > 0 && asset.size <= MAX_PACKAGE_BYTES)
        .then(|| asset.clone())
}

fn update_asset(manifest: &Manifest, key: &str) -> Option<Asset> {
    #[cfg(target_os = "macos")]
    if let Some(asset) = select_asset(manifest, &format!("{key}-dmg")) {
        return Some(asset);
    }
    #[cfg(target_os = "windows")]
    if let Some(asset) = select_asset(manifest, &format!("{key}-setup")) {
        return Some(asset);
    }
    select_asset(manifest, key)
}

fn evaluate(manifest: Manifest, current: &str, key: &str) -> Option<Release> {
    if !is_newer(&manifest.version, current) {
        return None;
    }
    Some(Release {
        version: manifest.version.trim().trim_start_matches('v').to_string(),
        notes: truncate_notes(manifest.notes.trim(), MAX_NOTES_CHARS),
        asset: update_asset(&manifest, key),
    })
}

fn truncate_notes(notes: &str, max_chars: usize) -> String {
    match notes.char_indices().nth(max_chars) {
        Some((end, _)) => format!("{}…", notes[..end].trim_end()),
        None => notes.to_string(),
    }
}

fn due(last_check: Option<i64>, now: i64) -> bool {
    last_check.is_none_or(|last| now.saturating_sub(last) >= CHECK_INTERVAL_SECS || last > now)
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64)
}

// -- bounded, cancellable curl -------------------------------------------------

#[derive(Clone, Default)]
struct CancelToken(Arc<CancelState>);

#[derive(Default)]
struct CancelState {
    cancelled: AtomicBool,
    child: Mutex<Option<std::process::Child>>,
}

impl CancelToken {
    fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(AtomicOrdering::Acquire)
    }

    fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(Cancelled.into())
        } else {
            Ok(())
        }
    }

    fn cancel(&self) {
        self.0.cancelled.store(true, AtomicOrdering::Release);
        if let Ok(mut child) = self.0.child.lock()
            && let Some(child) = child.as_mut()
        {
            let _ = child.kill();
        }
    }
}

#[derive(Debug)]
struct Cancelled;

impl fmt::Display for Cancelled {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("cancelled")
    }
}

impl std::error::Error for Cancelled {}

struct Body {
    child: Arc<Mutex<Option<std::process::Child>>>,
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
    fn finish(mut self) -> Result<()> {
        self.cancel.check()?;
        let stderr = self
            .stderr
            .take()
            .context("curl stderr reader is missing")?
            .join()
            .map_err(|_| anyhow::anyhow!("curl stderr reader failed"))?;
        self.cancel.check()?;
        let mut child = self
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
        if let Ok(mut child) = self.child.lock()
            && let Some(mut child) = child.take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn curl() -> Command {
    #[cfg(target_os = "macos")]
    let command = Command::new("/usr/bin/curl");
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
    command
}

fn curl_protocol_options(allow_http: bool) -> [&'static str; 4] {
    if allow_http {
        ["--proto", "=http,https", "--proto-redir", "=http,https"]
    } else {
        ["--proto", "=https", "--proto-redir", "=https"]
    }
}

fn get(url: &str, timeout_secs: u64, max_len: u64, cancel: &CancelToken) -> Result<Body> {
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
    let child = Arc::new(Mutex::new(Some(child)));
    if cancel.is_cancelled()
        && let Ok(mut child) = child.lock()
        && let Some(child) = child.as_mut()
    {
        let _ = child.kill();
    }
    Ok(Body {
        child,
        stdout,
        stderr: Some(stderr),
        cancel: cancel.clone(),
        max_len,
        received: 0,
    })
}

fn get_text(url: &str) -> Result<String> {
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

fn fetch_manifest(url: &str) -> Result<Manifest> {
    parse_manifest(&get_text(url)?)
}

// -- downloads -----------------------------------------------------------------

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn verify_values(size: u64, sha256: &str, expected_size: u64, expected_sha256: &str) -> Result<()> {
    if size != expected_size || !sha256.eq_ignore_ascii_case(expected_sha256) {
        bail!("Package verification failed (size or SHA-256 mismatch).");
    }
    Ok(())
}

#[cfg(any(target_os = "windows", test))]
fn verify_file(path: &Path, expected_size: u64, expected_sha256: &str) -> Result<()> {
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

fn download(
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

fn url_file_name(url: &str) -> String {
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

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

static NEXT_NONCE: AtomicU64 = AtomicU64::new(1);

fn unique_staging(target: &Path) -> PathBuf {
    let nonce = NEXT_NONCE.fetch_add(1, AtomicOrdering::Relaxed);
    with_suffix(target, &format!(".{}-{nonce}.part", std::process::id()))
}

#[cfg(any(not(target_os = "macos"), test))]
fn work_dir(version: &str) -> Result<PathBuf> {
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

#[cfg(target_os = "macos")]
fn download_dir() -> PathBuf {
    if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|home| home.join("Downloads"))
            .filter(|path| path.is_dir())
            .unwrap_or_else(std::env::temp_dir)
    } else {
        std::env::temp_dir()
    }
}

fn platform_extension(name: &str) -> String {
    #[cfg(target_os = "macos")]
    if !name.to_ascii_lowercase().ends_with(".dmg") && !name.to_ascii_lowercase().ends_with(".zip")
    {
        return format!("{name}.dmg");
    }
    #[cfg(target_os = "windows")]
    if !name.to_ascii_lowercase().ends_with(".exe") {
        return format!("{name}.exe");
    }
    name.to_string()
}

// -- persistence ---------------------------------------------------------------

#[derive(Default, Serialize, Deserialize)]
struct CheckRecord {
    last_check: Option<i64>,
}

fn load_check(path: &Path) -> Option<i64> {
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

fn save_check(path: &Path, last_check: i64) {
    let result = (|| -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temporary = with_suffix(path, &format!(".{}.tmp", std::process::id()));
        fs::write(
            &temporary,
            serde_json::to_vec(&CheckRecord {
                last_check: Some(last_check),
            })?,
        )?;
        if let Err(error) = fs::rename(&temporary, path) {
            if path.exists() {
                fs::remove_file(path)?;
                fs::rename(&temporary, path)?
            } else {
                return Err(error.into());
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
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    #[cfg(not(target_os = "windows"))]
    let base = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".githunk"))
        .unwrap_or_else(std::env::temp_dir);
    #[cfg(target_os = "windows")]
    let base = base.join("GitHunk");
    base.join(CHECK_FILE)
}

// -- global state --------------------------------------------------------------

pub struct UpdateState {
    checking: bool,
    checked: bool,
    release: Option<Release>,
    error: Option<String>,
    source: Option<Source>,
    job: Option<Job>,
    last_check_path: PathBuf,
    last_check: Option<i64>,
    awaiting_prerelease_confirmation: bool,
}

impl Default for UpdateState {
    fn default() -> Self {
        Self {
            checking: false,
            checked: false,
            release: None,
            error: None,
            source: None,
            job: None,
            last_check_path: default_check_path(),
            last_check: None,
            awaiting_prerelease_confirmation: false,
        }
    }
}

impl Global for UpdateState {}

pub struct Job {
    id: u64,
    downloaded: Arc<AtomicU64>,
    total: u64,
    cancel: CancelToken,
    phase: Phase,
    archive: Option<PathBuf>,
    work: Option<PathBuf>,
    #[cfg(target_os = "windows")]
    asset: Asset,
}

pub enum Phase {
    Downloading,
    Ready,
    #[cfg(target_os = "windows")]
    Installing,
    Failed(String),
}

impl UpdateState {
    pub fn is_checking(&self) -> bool {
        self.checking
    }
    pub fn has_checked(&self) -> bool {
        self.checked
    }
    pub fn release(&self) -> Option<&Release> {
        self.release.as_ref()
    }
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    pub fn job(&self) -> Option<&Job> {
        self.job.as_ref()
    }
    pub fn page_url(&self) -> Option<&str> {
        self.source.as_ref().map(|source| source.page_url.as_str())
    }
    pub fn is_awaiting_prerelease_confirmation(&self) -> bool {
        self.awaiting_prerelease_confirmation
    }
    pub fn downloaded(&self) -> u64 {
        self.job
            .as_ref()
            .map_or(0, |job| job.downloaded.load(AtomicOrdering::Relaxed))
    }
    pub fn is_busy(&self) -> bool {
        self.job
            .as_ref()
            .is_some_and(|job| !matches!(job.phase, Phase::Failed(_)))
    }
    fn can_publish_ready(&self, id: u64, cancel: &CancelToken) -> bool {
        !cancel.is_cancelled()
            && self
                .job
                .as_ref()
                .is_some_and(|job| job.id == id && matches!(job.phase, Phase::Downloading))
    }
}

impl Job {
    pub fn total(&self) -> u64 {
        self.total
    }
    pub fn phase(&self) -> &Phase {
        &self.phase
    }
    pub fn archive(&self) -> Option<&Path> {
        self.archive.as_deref()
    }
}

pub fn state(cx: &App) -> &UpdateState {
    cx.global::<UpdateState>()
}

fn ensure_initialized(cx: &mut App) {
    if cx.try_global::<UpdateState>().is_none() {
        cx.set_global(UpdateState::default());
    }
}

/// Initialize persistence. Pass a stable file in the app's data directory.
/// On Windows this also handles an update-helper launch before windows open.
pub fn init(cx: &mut App, last_check_path: impl Into<PathBuf>) {
    #[cfg(target_os = "windows")]
    run_update_installer_helper();
    let path = last_check_path.into();
    let last_check = load_check(&path);
    let mut state = UpdateState {
        last_check,
        ..UpdateState::default()
    };
    state.last_check_path = path;
    cx.set_global(state);
}

/// Called from the launch closure after opening the main window.
pub fn schedule_automatic_check(cx: &mut App) {
    ensure_initialized(cx);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(STARTUP_DELAY).await;
        cx.update(|cx| {
            ensure_initialized(cx);
            let timestamp = now();
            if due(cx.global::<UpdateState>().last_check, timestamp) {
                check(false, cx);
            }
        });
    })
    .detach();
}

fn open_update_window(cx: &mut App) {
    crate::update_view::open_first(cx);
}

/// Check GitHub releases. Manual checks always open the update window.
pub fn check(manual: bool, cx: &mut App) {
    ensure_initialized(cx);
    if !is_configured() {
        let state = cx.global_mut::<UpdateState>();
        state.checked = true;
        state.checking = false;
        state.error = Some("Updates are not configured for this build.".to_string());
        cx.refresh_windows();
        if manual {
            open_update_window(cx);
        }
        return;
    }
    {
        let state = cx.global_mut::<UpdateState>();
        if state.checking || state.is_busy() {
            if manual {
                open_update_window(cx);
            }
            return;
        }
        state.checking = true;
        state.checked = false;
        state.release = None;
        state.error = None;
        state.source = None;
        state.awaiting_prerelease_confirmation = false;
        state.last_check = Some(now());
        let path = state.last_check_path.clone();
        let timestamp = state.last_check;
        if let Some(timestamp) = timestamp {
            save_check(&path, timestamp);
        }
    }
    cx.refresh_windows();
    if manual {
        open_update_window(cx);
    }
    cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move {
                let source = resolve_source()?;
                let manifest = fetch_manifest(&source.manifest_url)?;
                anyhow::Ok((source, manifest))
            })
            .await;
        cx.update(|cx| {
            let mut available = false;
            match result {
                Ok((source, manifest)) => {
                    let found = evaluate(manifest, CURRENT_VERSION, &platform_key());
                    let state = cx.global_mut::<UpdateState>();
                    state.source = Some(source);
                    state.release = found;
                    state.error = None;
                    available = state.release.is_some();
                }
                Err(error) => {
                    log::warn!("Update check failed: {error:#}");
                    let state = cx.global_mut::<UpdateState>();
                    state.error = Some(error_text(&error));
                }
            }
            let state = cx.global_mut::<UpdateState>();
            state.checking = false;
            state.checked = true;
            cx.refresh_windows();
            if available && !manual {
                open_update_window(cx);
            }
        });
    })
    .detach();
}

/// Start a download, asking first when a stable build moves to a prerelease.
pub fn start_update(cx: &mut App) {
    ensure_initialized(cx);
    let Some(release) = cx.global::<UpdateState>().release.clone() else {
        return;
    };
    if release.needs_prerelease_confirmation()
        && !cx
            .global::<UpdateState>()
            .is_awaiting_prerelease_confirmation()
    {
        cx.global_mut::<UpdateState>()
            .awaiting_prerelease_confirmation = true;
        cx.refresh_windows();
        return;
    }
    let Some(asset) = release.asset.clone() else {
        return;
    };
    let state = cx.global_mut::<UpdateState>();
    if state.checking || state.is_busy() {
        return;
    }
    state.error = None;
    state.awaiting_prerelease_confirmation = false;
    let downloaded = Arc::new(AtomicU64::new(0));
    let cancel = CancelToken::default();
    static NEXT_JOB_ID: AtomicU64 = AtomicU64::new(1);
    let id = NEXT_JOB_ID.fetch_add(1, AtomicOrdering::Relaxed);
    state.job = Some(Job {
        id,
        downloaded: downloaded.clone(),
        total: asset.size,
        cancel: cancel.clone(),
        phase: Phase::Downloading,
        archive: None,
        work: None,
        #[cfg(target_os = "windows")]
        asset: asset.clone(),
    });
    cx.refresh_windows();

    let progress_finished = Arc::new(AtomicBool::new(false));
    let poll_finished = progress_finished.clone();
    cx.spawn(async move |cx| {
        while !poll_finished.load(AtomicOrdering::Relaxed) {
            cx.background_executor().timer(PROGRESS_INTERVAL).await;
            cx.update(|cx| cx.refresh_windows());
        }
    })
    .detach();

    cx.spawn(async move |cx| {
        let worker_cancel = cancel.clone();
        let worker_progress = downloaded.clone();
        let result = cx
            .background_executor()
            .spawn(async move {
                let name = platform_extension(&url_file_name(&asset.url));
                #[cfg(target_os = "macos")]
                let (target, work) = (download_dir().join(name), None);
                #[cfg(not(target_os = "macos"))]
                let (target, work) = {
                    let work = work_dir(&release.version)?;
                    (work.join(name), Some(work))
                };
                let staging = unique_staging(&target);
                let result = download(&asset, &staging, &worker_progress, &worker_cancel);
                match result {
                    Ok(()) => Ok((staging, target, work)),
                    Err(error) => {
                        if let Some(work) = work {
                            let _ = fs::remove_dir_all(work);
                        }
                        Err(error)
                    }
                }
            })
            .await;
        progress_finished.store(true, AtomicOrdering::Relaxed);
        cx.update(|cx| match result {
            Ok((staging, target, work)) => publish_download(id, &cancel, staging, target, work, cx),
            Err(error) => fail(id, error, cx),
        });
    })
    .detach();
}

fn publish_download(
    id: u64,
    cancel: &CancelToken,
    staging: PathBuf,
    target: PathBuf,
    work: Option<PathBuf>,
    cx: &mut App,
) {
    if !cx.global::<UpdateState>().can_publish_ready(id, cancel) {
        cleanup_files(&staging, work.as_deref());
        return;
    }
    if let Err(error) = fs::rename(&staging, &target) {
        cleanup_files(&staging, work.as_deref());
        fail(
            id,
            UpdateError(format!("Could not publish {}: {error}", target.display())).into(),
            cx,
        );
        return;
    }
    if !cx.global::<UpdateState>().can_publish_ready(id, cancel) {
        cleanup_files(&target, work.as_deref());
        return;
    }
    if let Some(job) = &mut cx.global_mut::<UpdateState>().job {
        job.archive = Some(target);
        job.work = work;
        job.phase = Phase::Ready;
    }
    cx.refresh_windows();
}

fn cleanup_work(work: &Path) {
    if let Err(error) = fs::remove_dir_all(work) {
        log::warn!("Could not remove {}: {error}", work.display());
    }
}

fn cleanup_files(archive: &Path, work: Option<&Path>) {
    if let Err(error) = fs::remove_file(archive)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!("Could not remove {}: {error}", archive.display());
    }
    if let Some(work) = work {
        cleanup_work(work);
    }
}

fn fail(id: u64, error: anyhow::Error, cx: &mut App) {
    if error.is::<Cancelled>() {
        if cx
            .global::<UpdateState>()
            .job
            .as_ref()
            .is_some_and(|job| job.id == id)
        {
            cx.global_mut::<UpdateState>().job = None;
            cx.refresh_windows();
        }
        return;
    }
    if let Some(job) = &mut cx.global_mut::<UpdateState>().job
        && job.id == id
    {
        job.phase = Phase::Failed(error_text(&error));
    }
    cx.refresh_windows();
}

/// Cancel a download or remove a finished package.
pub fn dismiss_job(cx: &mut App) {
    ensure_initialized(cx);
    let (archive, work) = {
        let state = cx.global::<UpdateState>();
        let Some(job) = &state.job else {
            state_awaiting_false(cx);
            return;
        };
        #[cfg(target_os = "windows")]
        if matches!(job.phase, Phase::Installing) {
            return;
        }
        if matches!(job.phase, Phase::Downloading) {
            job.cancel.cancel();
        }
        (job.archive.clone(), job.work.clone())
    };
    cx.global_mut::<UpdateState>().job = None;
    cx.global_mut::<UpdateState>()
        .awaiting_prerelease_confirmation = false;
    cx.refresh_windows();
    if let Some(archive) = archive {
        cleanup_files(&archive, work.as_deref());
    } else if let Some(work) = work {
        cleanup_work(&work);
    }
}

fn state_awaiting_false(cx: &mut App) {
    cx.global_mut::<UpdateState>()
        .awaiting_prerelease_confirmation = false;
    cx.refresh_windows();
}

pub fn cancel_prerelease_confirmation(cx: &mut App) {
    ensure_initialized(cx);
    cx.global_mut::<UpdateState>()
        .awaiting_prerelease_confirmation = false;
    cx.refresh_windows();
}

/// macOS reveals the verified disk image; it never replaces or mounts the app.
#[cfg(target_os = "macos")]
pub fn reveal_ready(cx: &mut App) {
    let archive = {
        let state = cx.global::<UpdateState>();
        let job = state.job();
        if !job.is_some_and(|job| matches!(job.phase, Phase::Ready)) {
            return;
        }
        job.and_then(|job| job.archive.clone())
    };
    let Some(archive) = archive else {
        return;
    };
    if !archive.is_file() {
        cx.global_mut::<UpdateState>().job = None;
        cx.refresh_windows();
        return;
    }
    if let Err(error) = Command::new("/usr/bin/open")
        .arg("-R")
        .arg(&archive)
        .spawn()
    {
        let message = format!("Could not reveal {}: {error}", archive.display());
        log::warn!("{message}");
        cx.global_mut::<UpdateState>().error = Some(message);
        cx.refresh_windows();
    }
}

/// Start the verified Windows installer through a detached, elevated helper.
#[cfg(target_os = "windows")]
pub fn install_ready(cx: &mut App) {
    let Some((id, archive, work, size, sha256)) = (|| {
        let state = cx.global::<UpdateState>();
        let job = state.job()?;
        if !matches!(job.phase, Phase::Ready) {
            return None;
        }
        Some((
            job.id,
            job.archive.clone()?,
            job.work.clone()?,
            job.asset.size,
            job.asset.sha256.clone(),
        ))
    })() else {
        return;
    };
    if let Err(error) = verify_file(&archive, size, &sha256) {
        fail(id, error, cx);
        return;
    }
    if let Some(job) = &mut cx.global_mut::<UpdateState>().job {
        job.phase = Phase::Installing;
    }
    cx.refresh_windows();
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => {
            fail(id, error.into(), cx);
            return;
        }
    };
    let helper = work.join("githunk-update-helper.exe");
    if let Err(error) = fs::copy(&exe, &helper) {
        fail(
            id,
            UpdateError(format!("Could not create the update helper: {error}")).into(),
            cx,
        );
        return;
    }
    let mut command = Command::new(&helper);
    command
        .arg(UPDATE_INSTALL_ARG)
        .arg(&archive)
        .arg(&exe)
        .arg(std::process::id().to_string())
        .arg(&sha256)
        .arg(size.to_string());
    use std::os::windows::process::CommandExt as _;
    command.creation_flags(0x0000_0008 | 0x0000_0200);
    match command.spawn() {
        Ok(_) => cx.quit(),
        Err(error) => fail(
            id,
            UpdateError(format!("Could not start the update helper: {error}")).into(),
            cx,
        ),
    }
}

#[cfg(any(target_os = "windows", test))]
const UPDATE_INSTALL_ARG: &str = "--install-update";

#[cfg(any(target_os = "windows", test))]
#[derive(Debug, PartialEq, Eq)]
enum InstallerArgs {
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
fn installer_args<I, S>(args: I) -> InstallerArgs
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
pub fn run_update_installer_helper() {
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
fn installer_script(setup: &Path, exe: &Path, pid: u32, size: u64, sha256: &str) -> String {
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
fn powershell_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "''"))
}

#[cfg(target_os = "windows")]
fn wait_for_process(pid: u32) -> Result<()> {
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

#[cfg(test)]
pub(crate) fn set_test_release(cx: &mut App, version: &str, notes: &str) {
    ensure_initialized(cx);
    cx.global_mut::<UpdateState>().release = Some(Release {
        version: version.to_string(),
        notes: notes.to_string(),
        asset: Some(Asset {
            url: "https://example.com/update.pkg".to_string(),
            sha256: "0".repeat(64),
            size: 1,
        }),
    });
    cx.global_mut::<UpdateState>().checked = true;
    cx.global_mut::<UpdateState>().error = None;
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::mpsc;

    fn asset(contents: &[u8]) -> Asset {
        Asset {
            url: String::new(),
            sha256: hex(&Sha256::digest(contents)),
            size: contents.len() as u64,
        }
    }

    #[test]
    fn semver_precedence_and_validation() {
        let ordered = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
        ];
        for pair in ordered.windows(2) {
            assert!(is_newer(pair[1], pair[0]), "{} <= {}", pair[0], pair[1]);
        }
        assert!(is_newer("v0.10.0", "0.9.0"));
        assert!(!is_newer("1.0.0+build.2", "1.0.0+build.1"));
        assert!(!is_newer("1.0.0", "1.0.0"));
        for invalid in [
            "latest",
            "1",
            "1.0",
            "01.0.0",
            "1.0.0-",
            "1.0.0-01",
            "1.0.0-a..b",
            "1.0.0+",
            "1.0.0-../../x",
            "1.0.0.1",
        ] {
            assert!(Version::parse(invalid).is_none(), "{invalid}");
        }
    }

    #[test]
    fn release_selection_skips_drafts_and_missing_manifests() {
        let entries: Vec<ReleaseEntry> = serde_json::from_str(r#"[
          {"tag_name":"v9.0.0","html_url":"https://x/9","draft":true,"assets":[{"name":"latest.json","browser_download_url":"https://x/9.json"}]},
          {"tag_name":"v8.0.0","html_url":"https://x/8","assets":[]},
          {"tag_name":"v2.0.0-beta.2","html_url":"https://x/b","assets":[{"name":"latest.json","browser_download_url":"https://x/b.json"}]},
          {"tag_name":"v2.0.0-beta.11","html_url":"https://x/c","assets":[{"name":"latest.json","browser_download_url":"https://x/c.json"}]}
        ]"#).unwrap();
        let source = newest_release(&entries).unwrap();
        assert_eq!(source.manifest_url, "https://x/c.json");
        assert_eq!(source.page_url, "https://x/c");
    }

    #[test]
    fn atom_fallback_is_bounded_and_validated() {
        let feed = r#"<feed><link href="https://github.com/o/r/releases/tag/v1.0.0"/><link href='https://github.com/o/r/releases/tag/v2.0.0'/></feed>"#;
        let tags = atom_tags(feed);
        assert_eq!(tags, vec!["v2.0.0", "v1.0.0"]);
        let html = r#"<a href="/o/r/releases/download/v2.0.0/latest.json">latest.json</a>"#;
        assert_eq!(
            expanded_manifest_url(html, "v2.0.0").as_deref(),
            Some("https://github.com/o/r/releases/download/v2.0.0/latest.json")
        );
        assert!(expanded_manifest_url(html, "v1.0.0").is_none());
        assert!(
            expanded_manifest_url(
                r#"<a href="https://evil.example/o/r/releases/download/v2.0.0/latest.json">x</a>"#,
                "v2.0.0"
            )
            .is_none()
        );
    }

    #[test]
    fn atom_fallback_searches_older_releases_and_is_bounded() {
        let tags = vec![
            "v3.0.0".to_string(),
            "v2.0.0".to_string(),
            "v1.0.0".to_string(),
        ];
        let mut requested = Vec::new();
        let source = atom_source("o/r", &tags, |tag| {
            requested.push(tag.to_string());
            if tag == "v3.0.0" {
                Ok("<html>no manifest</html>".to_string())
            } else {
                Ok(format!(
                    r#"<a href="/o/r/releases/download/{tag}/latest.json">latest.json</a>"#
                ))
            }
        })
        .unwrap();
        assert_eq!(requested, vec!["v3.0.0", "v2.0.0"]);
        assert_eq!(
            source.manifest_url,
            "https://github.com/o/r/releases/download/v2.0.0/latest.json"
        );
        assert_eq!(
            source.page_url,
            "https://github.com/o/r/releases/tag/v2.0.0"
        );

        let tags: Vec<_> = (1..=MAX_ATOM_RELEASES + 5)
            .map(|number| format!("v{number}.0.0"))
            .collect();
        let mut requests = 0;
        let error = atom_source("o/r", &tags, |_| {
            requests += 1;
            Ok(String::new())
        })
        .unwrap_err();
        assert_eq!(requests, MAX_ATOM_RELEASES);
        assert!(
            error
                .to_string()
                .contains(&format!("newest {MAX_ATOM_RELEASES}"))
        );
    }

    #[test]
    fn repository_is_explicit() {
        assert_eq!(parse_repo("owner/repo"), Some("owner/repo".into()));
        assert_eq!(
            parse_repo("https://github.com/owner/repo.git/"),
            Some("owner/repo".into())
        );
        assert_eq!(parse_repo("OWNER/repo"), Some("OWNER/repo".into()));
        for invalid in [
            "",
            "own er/repo",
            "https://gitlab.com/o/r",
            "https://github.com/o/r/issues",
            "repo",
            "../repo",
        ] {
            assert!(parse_repo(invalid).is_none(), "{invalid}");
        }
    }

    #[test]
    fn manifest_selects_only_verified_assets() {
        let sha = "AB".repeat(32);
        let manifest = parse_manifest(&format!(
            r#"{{"version":"v1.2.3","notes":"notes","assets":{{
          "test-key":{{"url":"https://example.com/a.dmg","sha256":"{sha}","size":12}},
          "bad-size":{{"url":"https://example.com/b","sha256":"{sha}","size":0}},
          "bad-sha":{{"url":"https://example.com/c","sha256":"no","size":1}},
          "bad-url":{{"url":"file:///etc/passwd","sha256":"{sha}","size":1}}
        }}}}"#
        ))
        .unwrap();
        assert_eq!(select_asset(&manifest, "test-key").unwrap().size, 12);
        assert!(select_asset(&manifest, "bad-size").is_none());
        assert!(select_asset(&manifest, "bad-sha").is_none());
        assert!(select_asset(&manifest, "bad-url").is_none());
        assert!(select_asset(&manifest, "missing").is_none());
        let release = evaluate(manifest, "1.2.2", "test-key").unwrap();
        assert_eq!(release.version(), "1.2.3");
        assert_eq!(release.notes(), "notes");
        assert!(!release.is_prerelease());
        assert!(parse_manifest("<html>").is_err());
        assert!(parse_manifest(r#"{"version":"latest"}"#).is_err());
    }

    #[test]
    fn prerelease_confirmation_is_only_stable_to_prerelease() {
        let release = |version: &str| {
            evaluate(
                parse_manifest(&format!(r#"{{"version":"{version}"}}"#)).unwrap(),
                "0.0.0",
                "x",
            )
            .unwrap()
        };
        assert!(release("1.0.0-beta.1").needs_prerelease_confirmation());
        assert!(!release("1.0.0").needs_prerelease_confirmation());
        assert!(needs_confirmation("1.0.0", "2.0.0-beta.1"));
        assert!(!needs_confirmation("1.0.0-beta.1", "2.0.0-beta.2"));
        assert!(!needs_confirmation("1.0.0", "2.0.0"));
    }

    #[test]
    fn curl_redirects_cannot_downgrade_release_builds() {
        assert_eq!(
            curl_protocol_options(true),
            ["--proto", "=http,https", "--proto-redir", "=http,https"]
        );
        assert_eq!(
            curl_protocol_options(false),
            ["--proto", "=https", "--proto-redir", "=https"]
        );
    }

    #[test]
    fn check_interval_handles_clock_changes() {
        assert!(due(None, 10));
        assert!(!due(Some(10), 10 + CHECK_INTERVAL_SECS - 1));
        assert!(due(Some(10), 10 + CHECK_INTERVAL_SECS));
        assert!(due(Some(100), 10));
    }

    #[test]
    fn check_timestamp_round_trips() {
        let directory = work_dir("test").unwrap();
        let path = directory.join(CHECK_FILE);
        assert_eq!(load_check(&path), None);
        save_check(&path, 1234);
        assert_eq!(load_check(&path), Some(1234));
        save_check(&path, 5678);
        assert_eq!(load_check(&path), Some(5678));
        fs::remove_dir_all(directory).unwrap();
    }

    fn serve_once(response: &'static [u8]) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/update.dmg", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.write_all(response).unwrap();
        });
        (url, server)
    }

    #[test]
    fn downloads_verify_and_publish_only_complete_bytes() {
        let contents = b"verified package";
        let response =
            b"HTTP/1.1 200 OK\r\nContent-Length: 16\r\nConnection: close\r\n\r\nverified package";
        let (url, server) = serve_once(response);
        let directory = work_dir("download").unwrap();
        let staging = directory.join("package.dmg.part");
        let target = directory.join("package.dmg");
        let mut asset = asset(contents);
        asset.url = url;
        let progress = AtomicU64::new(0);
        download(&asset, &staging, &progress, &CancelToken::default()).unwrap();
        assert_eq!(
            progress.load(AtomicOrdering::Relaxed),
            contents.len() as u64
        );
        fs::rename(&staging, &target).unwrap();
        assert!(verify_file(&target, asset.size, &asset.sha256).is_ok());
        server.join().unwrap();
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn truncated_and_mismatched_packages_are_removed() {
        let response = b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nabc";
        let (url, server) = serve_once(response);
        let directory = work_dir("truncated").unwrap();
        let staging = directory.join("package.dmg");
        let mut asset = asset(b"abc");
        asset.url = url;
        assert!(
            download(
                &asset,
                &staging,
                &AtomicU64::new(0),
                &CancelToken::default()
            )
            .is_err()
        );
        assert!(!staging.exists());
        server.join().unwrap();
        assert!(verify_values(3, &asset.sha256, 4, &asset.sha256).is_err());
        assert!(verify_values(3, &"0".repeat(64), 3, &asset.sha256).is_err());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn cancellation_interrupts_a_blocked_download() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/slow", listener.local_addr().unwrap());
        let (started_tx, started_rx) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nabc")
                .unwrap();
            started_tx.send(()).unwrap();
            std::thread::sleep(Duration::from_secs(10));
        });
        let directory = work_dir("cancel").unwrap();
        let staging = directory.join("package.dmg");
        let mut asset = asset(b"abc");
        asset.url = url;
        let cancel = CancelToken::default();
        let worker_cancel = cancel.clone();
        let worker_staging = staging.clone();
        let worker = std::thread::spawn(move || {
            download(&asset, &worker_staging, &AtomicU64::new(0), &worker_cancel)
        });
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        cancel.cancel();
        let error = worker.join().unwrap().unwrap_err();
        assert!(error.is::<Cancelled>());
        assert!(!staging.exists());
        fs::remove_dir_all(directory).unwrap();
        drop(server);
    }

    #[test]
    fn safe_names_and_staging_paths() {
        assert_eq!(
            url_file_name("https://x/a/GitHunk.dmg?token=x"),
            "GitHunk.dmg"
        );
        for invalid in ["https://x/", "https://x/..", "https://x/%2e%2e"] {
            assert_eq!(url_file_name(invalid), "update-package");
        }
        let target = Path::new("/tmp/GitHunk.dmg");
        assert_ne!(unique_staging(target), unique_staging(target));
        assert_eq!(
            with_suffix(target, ".part"),
            PathBuf::from("/tmp/GitHunk.dmg.part")
        );
    }

    #[test]
    fn elevated_installer_revalidates_a_protected_copy() {
        let sha = "AB".repeat(32);
        let script = installer_script(
            Path::new("C:\\Users\\O'Brien\\setup.exe"),
            Path::new("C:\\Program Files\\GitHunk\\GitHunk.exe"),
            42,
            123,
            &sha,
        );
        assert!(script.contains("[IO.FileShare]::Read"));
        assert!(script.contains("$total -ne 123 -or $actual -ne 'ab"));
        assert!(script.contains("SetAccessRuleProtection($true,$false)"));
        assert!(script.contains("Start-Process -FilePath $verifiedSetup"));
        assert!(script.contains("'C:\\Users\\O''Brien\\setup.exe'"));
        assert!(!script.contains("Start-Process -FilePath 'C:\\Users\\O''Brien\\setup.exe'"));
    }

    #[test]
    fn helper_arguments_are_strict() {
        let sha = "ab".repeat(32);
        let setup = PathBuf::from("setup.exe");
        let exe = PathBuf::from("app.exe");
        assert_eq!(installer_args(["app"]), InstallerArgs::Normal);
        assert_eq!(
            installer_args(["app", "--other", "x"]),
            InstallerArgs::Normal
        );
        assert_eq!(
            installer_args([
                "app",
                UPDATE_INSTALL_ARG,
                "setup.exe",
                "app.exe",
                "42",
                sha.as_str(),
                "3"
            ]),
            InstallerArgs::Install {
                setup,
                exe,
                pid: 42,
                sha256: sha.clone(),
                size: 3
            }
        );
        assert_eq!(
            installer_args([
                "app",
                UPDATE_INSTALL_ARG,
                "setup.exe",
                "app.exe",
                "0",
                "bad",
                "3"
            ]),
            InstallerArgs::Invalid
        );
        assert_eq!(
            installer_args(["app", UPDATE_INSTALL_ARG]),
            InstallerArgs::Invalid
        );
        for size in ["0", &(MAX_PACKAGE_BYTES + 1).to_string()] {
            assert_eq!(
                installer_args([
                    "app",
                    UPDATE_INSTALL_ARG,
                    "setup.exe",
                    "app.exe",
                    "42",
                    sha.as_str(),
                    size
                ]),
                InstallerArgs::Invalid
            );
        }
    }
}

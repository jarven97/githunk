use std::collections::HashMap;

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

use super::download::get_text;
use super::version::{Version, is_newer, needs_confirmation};
use super::{MAX_ATOM_RELEASES, MAX_NOTES_CHARS, MAX_PACKAGE_BYTES, UpdateError};

#[derive(Clone, Debug)]
pub struct Source {
    pub manifest_url: String,
    pub page_url: String,
}

pub(super) fn parse_repo(value: &str) -> Option<String> {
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

pub(super) fn configured_repo() -> Option<String> {
    option_env!("GITHUNK_UPDATE_REPO").and_then(parse_repo)
}

#[cfg(debug_assertions)]
pub(crate) fn repo_url() -> Option<String> {
    configured_repo().map(|repo| format!("https://github.com/{repo}"))
}

pub(super) fn override_source() -> Option<Source> {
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

pub fn resolve_source() -> Result<Source> {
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

pub(super) fn api_source(repo: &str) -> Result<Source> {
    let url = format!("https://api.github.com/repos/{repo}/releases?per_page=20");
    let entries: Vec<ReleaseEntry> =
        serde_json::from_str(&get_text(&url)?).context("Could not read GitHub releases.")?;
    let source = newest_release(&entries)
        .ok_or_else(|| UpdateError("No published release contains latest.json.".to_string()))?;
    if !is_trusted_release_asset_url(&source.manifest_url) {
        bail!(
            "untrusted manifest download URL host: {}",
            source.manifest_url
        );
    }
    if !is_trusted_release_page_url(&source.page_url) {
        bail!("untrusted release page URL host: {}", source.page_url);
    }
    Ok(source)
}

pub(super) fn is_trusted_release_asset_url(url: &str) -> bool {
    url.starts_with("https://github.com/")
        || url.starts_with("https://objects.githubusercontent.com/")
}

pub(super) fn is_trusted_release_page_url(url: &str) -> bool {
    url.starts_with("https://github.com/")
        && !url.chars().any(|ch| ch.is_control() || ch.is_whitespace())
}

pub(super) fn web_source(repo: &str) -> Result<Source> {
    let feed = get_text(&format!("https://github.com/{repo}/releases.atom"))?;
    let tags = atom_tags(&feed, repo);
    atom_source(repo, &tags, |tag| {
        get_text(&format!(
            "https://github.com/{repo}/releases/expanded_assets/{tag}"
        ))
    })
}

pub(super) fn atom_source(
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
pub(super) struct ReleaseEntry {
    pub(super) tag_name: String,
    pub(super) html_url: String,
    #[serde(default)]
    pub(super) draft: bool,
    #[serde(default)]
    pub(super) assets: Vec<EntryAsset>,
}

#[derive(Debug, Deserialize)]
pub(super) struct EntryAsset {
    pub(super) name: String,
    pub(super) browser_download_url: String,
}

pub(super) fn newest_release(entries: &[ReleaseEntry]) -> Option<Source> {
    entries
        .iter()
        .filter(|entry| !entry.draft && Version::parse(&entry.tag_name).is_some())
        .filter_map(|entry| {
            let asset = entry
                .assets
                .iter()
                .find(|asset| asset.name == "latest.json")?;
            (asset.browser_download_url.starts_with("https://")
                && is_trusted_release_page_url(&entry.html_url))
            .then_some((entry, &asset.browser_download_url))
        })
        .max_by(|(left, _), (right, _)| {
            Version::parse(&left.tag_name).cmp(&Version::parse(&right.tag_name))
        })
        .map(|(entry, url)| Source {
            manifest_url: url.clone(),
            page_url: entry.html_url.clone(),
        })
}

pub(super) fn atom_tags(feed: &str, repo: &str) -> Vec<String> {
    let needle = format!("/{repo}/releases/tag/");
    let mut tags: Vec<String> = Vec::new();
    let mut rest = feed;
    while let Some(offset) = rest.find(&needle) {
        rest = &rest[offset + needle.len()..];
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

pub(super) fn expanded_manifest_url(html: &str, tag: &str) -> Option<String> {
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

pub fn platform_key() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

#[derive(Clone, Debug, Deserialize)]
pub struct Manifest {
    pub version: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    assets: HashMap<String, Asset>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Asset {
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug)]
pub struct Release {
    pub(super) version: String,
    pub(super) notes: String,
    pub(super) asset: Option<Asset>,
    pub(super) current_version: String,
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
        needs_confirmation(&self.current_version, &self.version)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn new_test_release(version: &str, notes: &str) -> Self {
        Self {
            version: version.to_string(),
            notes: notes.to_string(),
            asset: Some(Asset {
                url: "https://example.com/update.pkg".to_string(),
                sha256: "0".repeat(64),
                size: 1,
            }),
            current_version: "0.0.0".to_string(),
        }
    }
}

pub(super) fn parse_manifest(text: &str) -> Result<Manifest> {
    let manifest: Manifest = serde_json::from_str(text).context("Could not read latest.json.")?;
    if Version::parse(&manifest.version).is_none() {
        bail!("latest.json contains an invalid version.");
    }
    Ok(manifest)
}

pub(super) fn select_asset(manifest: &Manifest, key: &str) -> Option<Asset> {
    let asset = manifest.assets.get(key)?;
    let valid_checksum =
        asset.sha256.len() == 64 && asset.sha256.bytes().all(|byte| byte.is_ascii_hexdigit());
    let valid_url = (if cfg!(debug_assertions) {
        asset.url.starts_with("https://") || asset.url.starts_with("http://")
    } else {
        is_trusted_release_asset_url(&asset.url)
            || asset
                .url
                .starts_with("https://release-assets.githubusercontent.com/")
    }) && !asset
        .url
        .chars()
        .any(|c| c.is_whitespace() || c.is_control());
    (valid_checksum && valid_url && asset.size > 0 && asset.size <= MAX_PACKAGE_BYTES)
        .then(|| asset.clone())
}

pub(super) fn update_asset(manifest: &Manifest, key: &str) -> Option<Asset> {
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

pub fn evaluate(manifest: Manifest, current: &str, key: &str) -> Option<Release> {
    if !is_newer(&manifest.version, current) {
        return None;
    }
    Some(Release {
        version: manifest.version.trim().trim_start_matches('v').to_string(),
        notes: truncate_notes(manifest.notes.trim(), MAX_NOTES_CHARS),
        asset: update_asset(&manifest, key),
        current_version: current.to_string(),
    })
}

pub(super) fn truncate_notes(notes: &str, max_chars: usize) -> String {
    match notes.char_indices().nth(max_chars) {
        Some((end, _)) => format!("{}…", notes[..end].trim_end()),
        None => notes.to_string(),
    }
}

pub fn fetch_manifest(url: &str) -> Result<Manifest> {
    parse_manifest(&get_text(url)?)
}

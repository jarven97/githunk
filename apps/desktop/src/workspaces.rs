use std::fs;
use std::io::ErrorKind;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use gpui_kit::{Hsla, hsla};
use serde::{Deserialize, Serialize};

const FILE_NAME: &str = "workspaces.json";
static NEXT_WORKSPACE_ID: AtomicU64 = AtomicU64::new(0);
static NEXT_REPO_ID: AtomicU64 = AtomicU64::new(0);

pub(crate) const HUB_TAB_ID: &str = "hub";
pub(crate) const SETTINGS_TAB_ID: &str = "settings";
pub(crate) const ACTIVITY_TAB_ID: &str = "activity";

/// Caches successful `fs::canonicalize` resolutions so frequent tab switches
/// and session syncs do not hit the filesystem repeatedly for the same paths.
pub(crate) fn canonicalize_cached(path: &Path) -> PathBuf {
    static CACHE: OnceLock<Mutex<lru::LruCache<PathBuf, PathBuf>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| {
        Mutex::new(lru::LruCache::new(
            NonZeroUsize::new(256).expect("non-zero canonicalize cache cap"),
        ))
    });
    if let Ok(mut guard) = cache.lock()
        && let Some(cached) = guard.get(path)
    {
        return cached.clone();
    }
    match fs::canonicalize(path) {
        Ok(canonical) => {
            if let Ok(mut guard) = cache.lock() {
                guard.put(path.to_path_buf(), canonical.clone());
                if canonical != path {
                    guard.put(canonical.clone(), canonical.clone());
                }
            }
            canonical
        }
        Err(_) => path.to_path_buf(),
    }
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn short_hex_id(prefix: &str, counter: &AtomicU64) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let seq = counter.fetch_add(1, Ordering::Relaxed);
    let mixed = splitmix64(nanos ^ seq.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let suffix = (mixed as u32) ^ ((mixed >> 32) as u32);
    format!("{prefix}{suffix:08x}")
}

pub(crate) fn new_repo_id() -> String {
    short_hex_id("r_", &NEXT_REPO_ID)
}

pub(crate) fn is_tool_tab_id(id: &str) -> bool {
    matches!(id, HUB_TAB_ID | SETTINGS_TAB_ID | ACTIVITY_TAB_ID)
}

/// Chrome-inspired tab group & workspace color tag palette, supporting both
/// built-in presets and arbitrary custom `#RRGGBB` colors.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub(crate) enum WorkspaceColor {
    #[default]
    Blue,
    Red,
    Yellow,
    Green,
    Pink,
    Purple,
    Cyan,
    Orange,
    Custom(u8, u8, u8),
}

impl Serialize for WorkspaceColor {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match *self {
            Self::Blue => serializer.serialize_str("blue"),
            Self::Red => serializer.serialize_str("red"),
            Self::Yellow => serializer.serialize_str("yellow"),
            Self::Green => serializer.serialize_str("green"),
            Self::Pink => serializer.serialize_str("pink"),
            Self::Purple => serializer.serialize_str("purple"),
            Self::Cyan => serializer.serialize_str("cyan"),
            Self::Orange => serializer.serialize_str("orange"),
            Self::Custom(r, g, b) => serializer.serialize_str(&format!("#{r:02x}{g:02x}{b:02x}")),
        }
    }
}

impl<'de> Deserialize<'de> for WorkspaceColor {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(match s.trim().to_ascii_lowercase().as_str() {
            "blue" => Self::Blue,
            "red" => Self::Red,
            "yellow" => Self::Yellow,
            "green" => Self::Green,
            "pink" => Self::Pink,
            "purple" => Self::Purple,
            "cyan" => Self::Cyan,
            "orange" => Self::Orange,
            other => Self::from_hex(other).unwrap_or_default(),
        })
    }
}

impl WorkspaceColor {
    pub(crate) const ALL: [Self; 8] = [
        Self::Blue,
        Self::Red,
        Self::Yellow,
        Self::Green,
        Self::Pink,
        Self::Purple,
        Self::Cyan,
        Self::Orange,
    ];

    pub(crate) fn for_index(index: usize) -> Self {
        Self::ALL[index % Self::ALL.len()]
    }

    pub(crate) fn from_hex(input: &str) -> Option<Self> {
        let hex = input.trim().strip_prefix('#').unwrap_or(input.trim());
        if hex.len() != 6 {
            return None;
        }
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some(Self::Custom(r, g, b))
    }

    pub(crate) fn to_rgb(self, is_dark: bool) -> (u8, u8, u8) {
        if let Self::Custom(r, g, b) = self {
            return (r, g, b);
        }
        let hsla = self.accent(is_dark);
        let rgba: gpui_kit::Rgba = hsla.into();
        (
            (rgba.r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (rgba.g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (rgba.b.clamp(0.0, 1.0) * 255.0).round() as u8,
        )
    }

    pub(crate) fn from_hsla(color: Hsla, is_dark: bool) -> Self {
        let rgba: gpui_kit::Rgba = color.into();
        let rgb = (
            (rgba.r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (rgba.g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (rgba.b.clamp(0.0, 1.0) * 255.0).round() as u8,
        );
        for preset in Self::ALL {
            if preset.to_rgb(is_dark) == rgb {
                return preset;
            }
        }
        Self::Custom(rgb.0, rgb.1, rgb.2)
    }

    pub(crate) fn label(self) -> String {
        match self {
            Self::Blue => crate::t!("workspace.color.blue").to_string(),
            Self::Red => crate::t!("workspace.color.red").to_string(),
            Self::Yellow => crate::t!("workspace.color.yellow").to_string(),
            Self::Green => crate::t!("workspace.color.green").to_string(),
            Self::Pink => crate::t!("workspace.color.pink").to_string(),
            Self::Purple => crate::t!("workspace.color.purple").to_string(),
            Self::Cyan => crate::t!("workspace.color.cyan").to_string(),
            Self::Orange => crate::t!("workspace.color.orange").to_string(),
            Self::Custom(r, g, b) => format!("#{r:02X}{g:02X}{b:02X}"),
        }
    }

    /// Vivid accent color used for Chrome-style tab group underlines, dots, and active pills.
    pub(crate) fn accent(self, is_dark: bool) -> Hsla {
        match (self, is_dark) {
            (Self::Blue, true) => hsla(214.0 / 360.0, 0.90, 0.68, 1.0),
            (Self::Blue, false) => hsla(214.0 / 360.0, 0.82, 0.51, 1.0),
            (Self::Red, true) => hsla(4.0 / 360.0, 0.86, 0.68, 1.0),
            (Self::Red, false) => hsla(4.0 / 360.0, 0.78, 0.52, 1.0),
            (Self::Yellow, true) => hsla(43.0 / 360.0, 0.94, 0.64, 1.0),
            (Self::Yellow, false) => hsla(38.0 / 360.0, 0.90, 0.44, 1.0),
            (Self::Green, true) => hsla(142.0 / 360.0, 0.64, 0.60, 1.0),
            (Self::Green, false) => hsla(142.0 / 360.0, 0.68, 0.38, 1.0),
            (Self::Pink, true) => hsla(330.0 / 360.0, 0.84, 0.72, 1.0),
            (Self::Pink, false) => hsla(330.0 / 360.0, 0.74, 0.50, 1.0),
            (Self::Purple, true) => hsla(270.0 / 360.0, 0.82, 0.74, 1.0),
            (Self::Purple, false) => hsla(270.0 / 360.0, 0.68, 0.52, 1.0),
            (Self::Cyan, true) => hsla(192.0 / 360.0, 0.80, 0.62, 1.0),
            (Self::Cyan, false) => hsla(192.0 / 360.0, 0.82, 0.40, 1.0),
            (Self::Orange, true) => hsla(24.0 / 360.0, 0.92, 0.66, 1.0),
            (Self::Orange, false) => hsla(24.0 / 360.0, 0.88, 0.48, 1.0),
            (Self::Custom(r, g, b), _) => {
                let packed = ((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | 0xff;
                gpui_kit::rgba(packed).into()
            }
        }
    }

    /// Subtle translucent background for workspace cards and tab group pills.
    pub(crate) fn soft_bg(self, is_dark: bool) -> Hsla {
        let mut color = self.accent(is_dark);
        color.a = if is_dark { 0.18 } else { 0.14 };
        color
    }

    /// High-contrast foreground text on top of a filled Chrome tab group pill.
    pub(crate) fn pill_fg(self, is_dark: bool) -> Hsla {
        if let Self::Custom(r, g, b) = self {
            let luminance = 0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32;
            return if luminance > 150.0 {
                hsla(0.0, 0.0, 0.08, 1.0)
            } else {
                hsla(0.0, 0.0, 1.0, 1.0)
            };
        }
        if is_dark {
            hsla(0.0, 0.0, 0.08, 1.0)
        } else {
            hsla(0.0, 0.0, 1.0, 1.0)
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct RepositoryEntry {
    pub(crate) id: String,
    pub(crate) path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) last_fetched_at: Option<i64>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct Workspace {
    pub(crate) id: String,
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) color: WorkspaceColor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) root_path: Option<PathBuf>,
    /// Repository IDs referencing `WorkspaceStore::repositories`.
    #[serde(default)]
    pub(crate) repositories: Vec<String>,
    #[serde(default)]
    pub(crate) collapsed_in_home: bool,
    #[serde(default)]
    pub(crate) collapsed_in_tabbar: bool,
}

impl Workspace {
    fn new_id() -> String {
        short_hex_id("ws_", &NEXT_WORKSPACE_ID)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct WorkspaceRepoGroup {
    pub(crate) workspace: Workspace,
    pub(crate) repositories: Vec<PathBuf>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct GroupedRepositories {
    pub(crate) groups: Vec<WorkspaceRepoGroup>,
    pub(crate) ungrouped: Vec<PathBuf>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct WorkspaceStore {
    #[serde(default = "default_version")]
    version: u8,
    #[serde(default)]
    repositories: Vec<RepositoryEntry>,
    #[serde(default)]
    workspaces: Vec<Workspace>,
    #[serde(default)]
    tabs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active_tab_id: Option<String>,
}

fn default_version() -> u8 {
    1
}

impl Default for WorkspaceStore {
    fn default() -> Self {
        Self {
            version: 1,
            repositories: Vec::new(),
            workspaces: Vec::new(),
            tabs: Vec::new(),
            active_tab_id: None,
        }
    }
}

impl WorkspaceStore {
    pub(crate) fn load(path: &Path) -> Self {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => {
                if error.kind() != ErrorKind::NotFound {
                    log::warn!("Could not read {}: {error}", path.display());
                }
                return Self::default();
            }
        };
        match serde_json::from_str::<Self>(&text) {
            Ok(mut store) => {
                store.version = 1;
                let mut unique_repos: Vec<RepositoryEntry> =
                    Vec::with_capacity(store.repositories.len());
                for entry in store.repositories.drain(..) {
                    if entry.id.is_empty() || !entry.path.is_absolute() {
                        continue;
                    }
                    let canonical = canonicalize_cached(&entry.path);
                    if unique_repos
                        .iter()
                        .any(|r| r.id == entry.id || r.path == canonical)
                    {
                        continue;
                    }
                    unique_repos.push(RepositoryEntry {
                        id: entry.id,
                        path: canonical,
                        display_name: entry
                            .display_name
                            .map(|value| value.trim().to_owned())
                            .filter(|value| !value.is_empty()),
                        last_fetched_at: entry.last_fetched_at,
                    });
                }
                store.repositories = unique_repos;

                for workspace in &mut store.workspaces {
                    workspace.root_path =
                        workspace.root_path.take().map(|p| canonicalize_cached(&p));
                    workspace.repositories = deduplicated_strings(
                        workspace
                            .repositories
                            .drain(..)
                            .filter(|id| store.repositories.iter().any(|r| r.id == *id))
                            .collect(),
                    );
                }

                store.tabs = deduplicated_strings(
                    store
                        .tabs
                        .drain(..)
                        .filter(|id| {
                            is_tool_tab_id(id) || store.repositories.iter().any(|r| r.id == *id)
                        })
                        .collect(),
                );
                store.active_tab_id = store
                    .active_tab_id
                    .filter(|active| store.tabs.iter().any(|id| id == active));
                store
            }
            Err(error) => {
                log::warn!("Could not parse {}: {error}", path.display());
                Self::default()
            }
        }
    }

    pub(crate) fn workspaces(&self) -> &[Workspace] {
        &self.workspaces
    }

    pub(crate) fn has_saved_session(&self) -> bool {
        !self.tabs.is_empty() || !self.repositories.is_empty()
    }

    pub(crate) fn repository_paths(&self) -> Vec<PathBuf> {
        self.repositories.iter().map(|r| r.path.clone()).collect()
    }

    /// Returns all repository paths in the exact visual display order of the Hub:
    /// each workspace group in order (preserving each group's repository order),
    /// followed by ungrouped repositories.
    pub(crate) fn hub_display_order_repository_paths(&self) -> Vec<PathBuf> {
        let all = self.repository_paths();
        if !self.should_group() {
            return all;
        }
        let grouped = self.group_repositories(&all);
        let mut ordered = Vec::with_capacity(all.len());
        for group in grouped.groups {
            ordered.extend(group.repositories);
        }
        ordered.extend(grouped.ungrouped);
        ordered
    }

    /// Returns repository paths currently visible in the Hub (skipping
    /// repositories inside collapsed workspace groups when grouping is active).
    pub(crate) fn visible_hub_repository_paths(&self) -> Vec<PathBuf> {
        let all = self.repository_paths();
        if !self.should_group() {
            return all;
        }
        let grouped = self.group_repositories(&all);
        let mut visible = Vec::with_capacity(all.len());
        for group in grouped.groups {
            if !group.workspace.collapsed_in_home {
                visible.extend(group.repositories);
            }
        }
        visible.extend(grouped.ungrouped);
        visible
    }

    pub(crate) fn repo_entry(&self, id: &str) -> Option<&RepositoryEntry> {
        self.repositories.iter().find(|r| r.id == id)
    }

    pub(crate) fn repo_path(&self, id: &str) -> Option<&PathBuf> {
        self.repo_entry(id).map(|r| &r.path)
    }

    pub(crate) fn repo_id_for_path(&self, path: &Path) -> Option<&str> {
        if let Some(entry) = self.repositories.iter().find(|r| r.path == path) {
            return Some(entry.id.as_str());
        }
        let canonical = canonicalize_cached(path);
        self.repositories
            .iter()
            .find(|r| r.path == canonical)
            .map(|r| r.id.as_str())
    }

    pub(crate) fn tabs(&self) -> &[String] {
        &self.tabs
    }

    pub(crate) fn active_tab_id(&self) -> Option<&str> {
        self.active_tab_id.as_deref()
    }

    fn unique_repo_id(&self) -> String {
        loop {
            let candidate = new_repo_id();
            if !is_tool_tab_id(&candidate) && !self.repositories.iter().any(|r| r.id == candidate) {
                return candidate;
            }
        }
    }

    fn unique_workspace_id(&self) -> String {
        loop {
            let candidate = Workspace::new_id();
            if !self.workspaces.iter().any(|ws| ws.id == candidate) {
                return candidate;
            }
        }
    }

    /// Ensures `path` exists in the repository table without changing MRU order,
    /// returning its stable repository ID.
    pub(crate) fn ensure_repository(&mut self, path: &Path) -> String {
        let canonical = canonicalize_cached(path);
        if let Some(entry) = self.repositories.iter().find(|r| r.path == canonical) {
            return entry.id.clone();
        }
        let id = self.unique_repo_id();
        self.repositories.push(RepositoryEntry {
            id: id.clone(),
            path: canonical,
            display_name: None,
            last_fetched_at: None,
        });
        id
    }

    /// Records `path` as the most recently used repository, preserving its
    /// existing ID (or `preferred_id` if new and unused), and returns that ID.
    pub(crate) fn record_repository(&mut self, path: &Path, preferred_id: Option<&str>) -> String {
        let canonical = canonicalize_cached(path);
        if let Some(idx) = self.repositories.iter().position(|r| r.path == canonical) {
            let entry = self.repositories.remove(idx);
            let id = entry.id.clone();
            self.repositories.push(entry);
            return id;
        }
        let id = preferred_id
            .filter(|id| {
                !id.is_empty()
                    && !is_tool_tab_id(id)
                    && !self.repositories.iter().any(|r| r.id == *id)
            })
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| self.unique_repo_id());
        self.repositories.push(RepositoryEntry {
            id: id.clone(),
            path: canonical,
            display_name: None,
            last_fetched_at: None,
        });
        id
    }

    pub(crate) fn last_fetched_at(&self, repo_id: &str) -> Option<i64> {
        self.repositories
            .iter()
            .find(|entry| entry.id == repo_id)
            .and_then(|entry| entry.last_fetched_at)
    }

    /// Records the last successful fetch timestamp (Unix seconds) for `repo_id`.
    /// Returns `true` if the stored timestamp changed.
    pub(crate) fn record_fetch_timestamp(&mut self, repo_id: &str, unix_secs: i64) -> bool {
        let Some(entry) = self.repositories.iter_mut().find(|e| e.id == repo_id) else {
            return false;
        };
        if entry.last_fetched_at == Some(unix_secs) {
            return false;
        }
        entry.last_fetched_at = Some(unix_secs);
        true
    }

    /// Returns whether `repo_id` is due for a background fetch given the
    /// configured interval (in seconds). Includes a 60s clock-rollback guard so
    /// backward system clock jumps never stall auto-fetch indefinitely.
    pub(crate) fn is_fetch_due(
        &self,
        repo_id: &str,
        now_unix_secs: i64,
        interval_secs: u64,
    ) -> bool {
        let Some(last) = self.last_fetched_at(repo_id) else {
            return true;
        };
        if last > now_unix_secs.saturating_add(60) {
            return true;
        }
        now_unix_secs.saturating_sub(last) >= interval_secs as i64
    }

    pub(crate) fn display_name_for_path(&self, path: &Path) -> Option<&str> {
        let canonical = canonicalize_cached(path);
        self.repositories
            .iter()
            .find(|entry| entry.path == path || entry.path == canonical)
            .and_then(|entry| entry.display_name.as_deref())
            .map(str::trim)
            .filter(|name| !name.is_empty())
    }

    pub(crate) fn set_display_name(&mut self, path: &Path, display_name: Option<String>) -> bool {
        let canonical = canonicalize_cached(path);
        let normalized = display_name
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        let Some(entry) = self
            .repositories
            .iter_mut()
            .find(|entry| entry.path == path || entry.path == canonical)
        else {
            return false;
        };
        if entry.display_name == normalized {
            return false;
        }
        entry.display_name = normalized;
        true
    }

    pub(crate) fn display_names_map(&self) -> std::collections::HashMap<PathBuf, String> {
        let mut map = std::collections::HashMap::new();
        for entry in &self.repositories {
            if let Some(alias) = entry
                .display_name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
            {
                map.insert(entry.path.clone(), alias.to_owned());
            }
        }
        map
    }

    pub(crate) fn set_session_tabs(&mut self, tabs: Vec<String>, active_tab_id: Option<String>) {
        let normalized = deduplicated_strings(
            tabs.into_iter()
                .filter(|id| is_tool_tab_id(id) || self.repositories.iter().any(|r| r.id == *id))
                .collect(),
        );
        let normalized_active =
            active_tab_id.filter(|active| normalized.iter().any(|id| id == active));
        self.tabs = normalized;
        self.active_tab_id = normalized_active;
    }

    pub(crate) fn remove_repository(&mut self, path: &Path) {
        let canonical = canonicalize_cached(path);
        let mut removed_ids = Vec::new();
        self.repositories.retain(|entry| {
            if entry.path == path || entry.path == canonical {
                removed_ids.push(entry.id.clone());
                false
            } else {
                true
            }
        });
        if removed_ids.is_empty() {
            return;
        }
        for ws in &mut self.workspaces {
            ws.repositories
                .retain(|id| !removed_ids.iter().any(|r| r == id));
        }
        self.tabs.retain(|id| !removed_ids.iter().any(|r| r == id));
        if self
            .active_tab_id
            .as_ref()
            .is_some_and(|active| removed_ids.iter().any(|r| r == active))
        {
            self.active_tab_id = None;
        }
    }

    pub(crate) fn workspace_repo_paths(&self, ws: &Workspace) -> Vec<PathBuf> {
        ws.repositories
            .iter()
            .filter_map(|id| self.repo_path(id).cloned())
            .collect()
    }

    /// Grouping only activates once at least 2 workspaces are configured;
    /// with 0 or 1 workspace all repository lists stay flat.
    pub(crate) fn should_group(&self) -> bool {
        self.workspaces.len() >= 2
    }

    pub(crate) fn get(&self, id: &str) -> Option<&Workspace> {
        self.workspaces.iter().find(|ws| ws.id == id)
    }

    /// Checks whether a workspace for `root` already exists. If it does, reuses
    /// it and merges any newly discovered repositories without stealing repos
    /// already assigned to another workspace; otherwise creates a new workspace
    /// with an auto-assigned color, adding only unassigned discovered repos.
    /// Returns `(workspace_id, created_new)`.
    pub(crate) fn open_or_create_for_folder(
        &mut self,
        root: &Path,
        discovered_repos: &[PathBuf],
    ) -> (String, bool) {
        let canonical_root = canonicalize_cached(root);
        let repo_ids = deduplicated_strings(
            discovered_repos
                .iter()
                .map(|p| self.ensure_repository(p))
                .collect(),
        );

        if let Some(idx) = self
            .workspaces
            .iter()
            .position(|ws| ws.root_path.as_deref() == Some(canonical_root.as_path()))
        {
            for repo_id in repo_ids {
                let assigned_elsewhere = self
                    .workspaces
                    .iter()
                    .enumerate()
                    .any(|(i, ws)| i != idx && ws.repositories.contains(&repo_id));
                if !assigned_elsewhere && !self.workspaces[idx].repositories.contains(&repo_id) {
                    self.workspaces[idx].repositories.push(repo_id);
                }
            }
            return (self.workspaces[idx].id.clone(), false);
        }

        let unassigned_repos: Vec<PathBuf> = discovered_repos
            .iter()
            .zip(repo_ids.iter())
            .filter(|(_, repo_id)| {
                !self
                    .workspaces
                    .iter()
                    .any(|ws| ws.repositories.contains(*repo_id))
            })
            .map(|(path, _)| path.clone())
            .collect();

        let name = canonical_root
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| canonical_root.display().to_string());
        let color = self.next_unused_color();
        let id = self.create_workspace(name, color, Some(canonical_root), unassigned_repos);
        (id, true)
    }

    pub(crate) fn create_workspace(
        &mut self,
        name: String,
        color: WorkspaceColor,
        root_path: Option<PathBuf>,
        repositories: Vec<PathBuf>,
    ) -> String {
        let id = self.unique_workspace_id();
        let repo_ids = deduplicated_strings(
            repositories
                .iter()
                .map(|p| self.ensure_repository(p))
                .collect(),
        );
        // Remove assigned repos from other workspaces so each repo belongs to at most one workspace.
        for ws in &mut self.workspaces {
            ws.repositories
                .retain(|existing| !repo_ids.contains(existing));
        }
        self.workspaces.push(Workspace {
            id: id.clone(),
            name: name.trim().to_owned(),
            color,
            root_path: root_path.map(|p| canonicalize_cached(&p)),
            repositories: repo_ids,
            collapsed_in_home: false,
            collapsed_in_tabbar: false,
        });
        id
    }

    pub(crate) fn update_workspace(
        &mut self,
        id: &str,
        name: String,
        color: WorkspaceColor,
        repositories: Vec<PathBuf>,
    ) -> bool {
        let Some(index) = self.workspaces.iter().position(|ws| ws.id == id) else {
            return false;
        };
        let repo_ids = deduplicated_strings(
            repositories
                .iter()
                .map(|p| self.ensure_repository(p))
                .collect(),
        );
        for (i, ws) in self.workspaces.iter_mut().enumerate() {
            if i != index {
                ws.repositories
                    .retain(|existing| !repo_ids.contains(existing));
            }
        }
        let ws = &mut self.workspaces[index];
        ws.name = name.trim().to_owned();
        ws.color = color;
        ws.repositories = repo_ids;
        true
    }

    pub(crate) fn set_workspace_color(&mut self, id: &str, color: WorkspaceColor) -> bool {
        let Some(ws) = self.workspaces.iter_mut().find(|ws| ws.id == id) else {
            return false;
        };
        if ws.color == color {
            return false;
        }
        ws.color = color;
        true
    }

    pub(crate) fn delete_workspace(&mut self, id: &str) -> bool {
        let before = self.workspaces.len();
        self.workspaces.retain(|ws| ws.id != id);
        self.workspaces.len() != before
    }

    pub(crate) fn assign_repo(&mut self, repo_path: &Path, workspace_id: Option<&str>) -> bool {
        let repo_id = self.ensure_repository(repo_path);
        let mut changed = false;
        for ws in &mut self.workspaces {
            let is_target = workspace_id.is_some_and(|target| ws.id == target);
            if is_target {
                if !ws.repositories.contains(&repo_id) {
                    ws.repositories.push(repo_id.clone());
                    changed = true;
                }
            } else {
                let before = ws.repositories.len();
                ws.repositories.retain(|stored| stored != &repo_id);
                if ws.repositories.len() != before {
                    changed = true;
                }
            }
        }
        changed
    }

    pub(crate) fn toggle_home_collapsed(&mut self, id: &str) -> bool {
        let Some(ws) = self.workspaces.iter_mut().find(|ws| ws.id == id) else {
            return false;
        };
        ws.collapsed_in_home = !ws.collapsed_in_home;
        true
    }

    pub(crate) fn toggle_tabbar_collapsed(&mut self, id: &str) -> bool {
        let Some(ws) = self.workspaces.iter_mut().find(|ws| ws.id == id) else {
            return false;
        };
        ws.collapsed_in_tabbar = !ws.collapsed_in_tabbar;
        true
    }

    pub(crate) fn set_tabbar_collapsed(&mut self, id: &str, collapsed: bool) -> bool {
        let Some(ws) = self.workspaces.iter_mut().find(|ws| ws.id == id) else {
            return false;
        };
        if ws.collapsed_in_tabbar == collapsed {
            return false;
        }
        ws.collapsed_in_tabbar = collapsed;
        true
    }

    pub(crate) fn workspace_for_repo_id(&self, repo_id: &str) -> Option<&Workspace> {
        if let Some(ws) = self
            .workspaces
            .iter()
            .find(|ws| ws.repositories.iter().any(|stored| stored == repo_id))
        {
            return Some(ws);
        }
        let repo_path = self.repo_path(repo_id)?;
        self.workspaces.iter().find(|ws| {
            ws.root_path
                .as_deref()
                .is_some_and(|root| repo_path.starts_with(root))
        })
    }

    pub(crate) fn workspace_for_repo(&self, repo_path: &Path) -> Option<&Workspace> {
        let repo_id = self
            .repositories
            .iter()
            .find(|r| r.path == repo_path)
            .map(|r| r.id.as_str());
        if let Some(repo_id) = repo_id
            && let Some(ws) = self
                .workspaces
                .iter()
                .find(|ws| ws.repositories.iter().any(|stored| stored == repo_id))
        {
            return Some(ws);
        }
        self.workspaces.iter().find(|ws| {
            ws.root_path
                .as_deref()
                .is_some_and(|root| repo_path.starts_with(root))
        })
    }

    /// Groups a list of repositories (e.g. recent repos + explicitly registered
    /// workspace repos) into workspace buckets plus an ungrouped tail.
    pub(crate) fn group_repositories(&self, all_repos: &[PathBuf]) -> GroupedRepositories {
        let mut groups: Vec<WorkspaceRepoGroup> = self
            .workspaces
            .iter()
            .map(|ws| WorkspaceRepoGroup {
                workspace: ws.clone(),
                repositories: self.workspace_repo_paths(ws),
            })
            .collect();
        let mut ungrouped = Vec::new();

        for repo in all_repos {
            if let Some(ws) = self.workspace_for_repo(repo) {
                if let Some(group) = groups.iter_mut().find(|g| g.workspace.id == ws.id)
                    && !group.repositories.contains(repo)
                {
                    group.repositories.push(repo.clone());
                }
            } else if !ungrouped.contains(repo) {
                ungrouped.push(repo.clone());
            }
        }

        GroupedRepositories { groups, ungrouped }
    }

    pub(crate) fn next_unused_color(&self) -> WorkspaceColor {
        for color in WorkspaceColor::ALL {
            if !self.workspaces.iter().any(|ws| ws.color == color) {
                return color;
            }
        }
        WorkspaceColor::for_index(self.workspaces.len())
    }
}

pub(crate) fn default_path() -> PathBuf {
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("dev.GitHunk.GitHunk")
        })
        .unwrap_or_else(std::env::temp_dir);
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("GitHunk");
    #[cfg(all(unix, not(target_os = "macos")))]
    let base = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".githunk"))
        .unwrap_or_else(std::env::temp_dir);
    base.join(FILE_NAME)
}

pub(crate) fn save(path: &Path, store: &WorkspaceStore) -> std::io::Result<()> {
    crate::settings::save_json(path, store)
}

fn deduplicated_strings(items: Vec<String>) -> Vec<String> {
    let mut unique = Vec::with_capacity(items.len());
    for item in items {
        if !unique.contains(&item) {
            unique.push(item);
        }
    }
    unique
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_hub_repository_paths_skips_collapsed_workspaces_when_grouped() {
        let mut store = WorkspaceStore::default();
        let repo_a = PathBuf::from("/tmp/githunk-vis-a");
        let repo_b = PathBuf::from("/tmp/githunk-vis-b");
        let repo_u = PathBuf::from("/tmp/githunk-vis-u");
        let ws_a = store.create_workspace(
            "Alpha".into(),
            WorkspaceColor::Blue,
            None,
            vec![repo_a.clone()],
        );
        let _ws_b = store.create_workspace(
            "Beta".into(),
            WorkspaceColor::Green,
            None,
            vec![repo_b.clone()],
        );
        store.ensure_repository(&repo_u);

        assert!(store.should_group());
        assert_eq!(store.visible_hub_repository_paths().len(), 3);

        // Collapsing Alpha hides repo_a from visible Hub paths while keeping Beta & ungrouped.
        assert!(store.toggle_home_collapsed(&ws_a));
        let visible = store.visible_hub_repository_paths();
        assert!(!visible.contains(&repo_a));
        assert!(visible.contains(&repo_b));
        assert!(visible.contains(&repo_u));

        // Expanding Alpha restores repo_a.
        assert!(store.toggle_home_collapsed(&ws_a));
        let visible_again = store.visible_hub_repository_paths();
        assert!(visible_again.contains(&repo_a));
    }

    #[test]
    fn hub_display_order_matches_exact_hub_section_order() {
        let mut store = WorkspaceStore::default();
        let repo_u = PathBuf::from("/tmp/githunk-order-u");
        let repo_b1 = PathBuf::from("/tmp/githunk-order-b1");
        let repo_a1 = PathBuf::from("/tmp/githunk-order-a1");
        let repo_a2 = PathBuf::from("/tmp/githunk-order-a2");
        let repo_b2 = PathBuf::from("/tmp/githunk-order-b2");

        // Register repositories in a scrambled order compared to workspace display order.
        store.ensure_repository(&repo_u);
        store.ensure_repository(&repo_b1);
        store.ensure_repository(&repo_a1);
        store.ensure_repository(&repo_b2);
        store.ensure_repository(&repo_a2);

        let ws_a = store.create_workspace(
            "Alpha".into(),
            WorkspaceColor::Blue,
            None,
            vec![repo_a1.clone(), repo_a2.clone()],
        );
        let _ws_b = store.create_workspace(
            "Beta".into(),
            WorkspaceColor::Green,
            None,
            vec![repo_b1.clone(), repo_b2.clone()],
        );

        let expected = vec![repo_a1, repo_a2, repo_b1, repo_b2, repo_u];
        assert!(store.should_group());
        assert_eq!(store.hub_display_order_repository_paths(), expected);

        // Collapsing a workspace does not reorder the Hub's top-to-bottom display order.
        assert!(store.toggle_home_collapsed(&ws_a));
        assert_eq!(store.hub_display_order_repository_paths(), expected);
    }

    #[test]
    fn should_group_only_with_two_or_more_workspaces() {
        let mut store = WorkspaceStore::default();
        assert!(!store.should_group());

        store.create_workspace("Work".into(), WorkspaceColor::Blue, None, vec![]);
        assert!(!store.should_group());

        store.create_workspace("Personal".into(), WorkspaceColor::Green, None, vec![]);
        assert!(store.should_group());
    }

    #[test]
    fn open_or_create_for_folder_reuses_existing_workspace_and_merges_repos() {
        let mut store = WorkspaceStore::default();
        let root = PathBuf::from("/tmp/ws-alpha");
        let repo_a = PathBuf::from("/tmp/ws-alpha/repo-a");
        let repo_b = PathBuf::from("/tmp/ws-alpha/repo-b");

        let (id1, created1) = store.open_or_create_for_folder(&root, std::slice::from_ref(&repo_a));
        assert!(created1);
        assert_eq!(store.workspaces().len(), 1);
        assert_eq!(store.get(&id1).unwrap().name, "ws-alpha");

        let (id2, created2) =
            store.open_or_create_for_folder(&root, &[repo_a.clone(), repo_b.clone()]);
        assert!(!created2);
        assert_eq!(id1, id2);
        assert_eq!(store.workspaces().len(), 1);
        assert_eq!(
            store.workspace_repo_paths(store.get(&id1).unwrap()),
            vec![repo_a, repo_b]
        );
    }

    #[test]
    fn assign_repo_moves_membership_exclusively_and_groups_correctly() {
        let mut store = WorkspaceStore::default();
        let repo1 = PathBuf::from("/repos/one");
        let repo2 = PathBuf::from("/repos/two");
        let repo3 = PathBuf::from("/repos/three");

        let ws_a = store.create_workspace(
            "Alpha".into(),
            WorkspaceColor::Blue,
            None,
            vec![repo1.clone()],
        );
        let ws_b = store.create_workspace(
            "Beta".into(),
            WorkspaceColor::Red,
            None,
            vec![repo2.clone()],
        );

        // Move repo1 from Alpha to Beta.
        assert!(store.assign_repo(&repo1, Some(&ws_b)));
        assert!(store.get(&ws_a).unwrap().repositories.is_empty());
        assert_eq!(
            store.workspace_repo_paths(store.get(&ws_b).unwrap()),
            vec![repo2.clone(), repo1.clone()]
        );

        let grouped = store.group_repositories(&[repo1.clone(), repo2.clone(), repo3.clone()]);
        assert_eq!(grouped.groups.len(), 2);
        assert_eq!(grouped.groups[1].repositories, vec![repo2, repo1]);
        assert_eq!(grouped.ungrouped, vec![repo3]);
    }

    #[test]
    fn unified_store_round_trips_tabs_active_id_and_cascades_repo_removal() {
        let file =
            std::env::temp_dir().join(format!("githunk-unified-ws-{}.json", std::process::id()));
        let repo_a = std::env::temp_dir().join("githunk-unified-repo-a");
        let repo_b = std::env::temp_dir().join("githunk-unified-repo-b");
        let mut store = WorkspaceStore::default();
        let id_a = store.record_repository(&repo_a, Some("repo-a"));
        let id_b = store.record_repository(&repo_b, Some("repo-b"));
        let ws_id = store.create_workspace(
            "Main".into(),
            WorkspaceColor::Blue,
            None,
            vec![repo_a.clone(), repo_b.clone()],
        );
        store.set_session_tabs(
            vec![HUB_TAB_ID.to_owned(), id_a.clone(), id_b.clone()],
            Some(id_b.clone()),
        );
        save(&file, &store).expect("save unified store");

        let mut loaded = WorkspaceStore::load(&file);
        assert_eq!(loaded.tabs(), &[HUB_TAB_ID, "repo-a", "repo-b"]);
        assert_eq!(loaded.active_tab_id(), Some("repo-b"));
        assert_eq!(
            loaded.get(&ws_id).unwrap().repositories,
            vec![id_a.clone(), id_b.clone()]
        );

        loaded.remove_repository(&repo_b);
        assert_eq!(loaded.repository_paths(), vec![repo_a]);
        assert_eq!(loaded.get(&ws_id).unwrap().repositories, vec![id_a]);
        assert_eq!(loaded.tabs(), &[HUB_TAB_ID, "repo-a"]);
        assert_eq!(loaded.active_tab_id(), None);
        let _ = fs::remove_file(file);
    }

    #[test]
    fn custom_repository_display_name_round_trips_and_resets_to_default() {
        let dir = std::env::temp_dir().join(format!("githunk-ws-alias-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let file = dir.join("workspaces.json");
        let repo = PathBuf::from("/tmp/githunk-alias-repo");

        let mut store = WorkspaceStore::default();
        store.record_repository(&repo, None);
        assert_eq!(store.display_name_for_path(&repo), None);

        assert!(store.set_display_name(&repo, Some("  Payments API  ".to_owned())));
        assert_eq!(store.display_name_for_path(&repo), Some("Payments API"));
        assert_eq!(
            store.display_names_map().get(&repo).map(String::as_str),
            Some("Payments API")
        );

        // Re-recording the repository preserves its custom alias.
        store.record_repository(&repo, None);
        assert_eq!(store.display_name_for_path(&repo), Some("Payments API"));

        save(&file, &store).expect("save alias");
        let mut loaded = WorkspaceStore::load(&file);
        assert_eq!(loaded.display_name_for_path(&repo), Some("Payments API"));

        // Whitespace-only input resets alias to None.
        assert!(loaded.set_display_name(&repo, Some("   ".to_owned())));
        assert_eq!(loaded.display_name_for_path(&repo), None);
        assert!(loaded.display_names_map().is_empty());

        let _ = fs::remove_file(file);
    }

    #[test]
    fn short_ids_have_compact_hex_format_and_are_unique() {
        let mut store = WorkspaceStore::default();
        let mut repo_ids = std::collections::HashSet::new();
        for i in 0..32 {
            let id = store.ensure_repository(&PathBuf::from(format!("/tmp/short-repo-{i}")));
            assert!(
                id.starts_with("r_") && id.len() == 10,
                "unexpected repo id: {id}"
            );
            assert!(
                id[2..]
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            );
            assert!(repo_ids.insert(id));
        }
        let ws_id = store.create_workspace("Short".into(), WorkspaceColor::Blue, None, vec![]);
        assert!(
            ws_id.starts_with("ws_") && ws_id.len() == 11,
            "unexpected ws id: {ws_id}"
        );
        assert!(
            ws_id[3..]
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
    }

    #[test]
    fn open_or_create_for_folder_preserves_existing_workspace_assignments() {
        let mut store = WorkspaceStore::default();
        let shared = PathBuf::from("/tmp/ws-shared/repo-shared");
        let fresh = PathBuf::from("/tmp/ws-shared/repo-fresh");
        let existing_ws = store.create_workspace(
            "Existing".into(),
            WorkspaceColor::Green,
            None,
            vec![shared.clone()],
        );

        let (new_ws, created) = store.open_or_create_for_folder(
            Path::new("/tmp/ws-shared"),
            &[shared.clone(), fresh.clone()],
        );
        assert!(created);
        assert_eq!(
            store.workspace_repo_paths(store.get(&existing_ws).unwrap()),
            vec![shared]
        );
        assert_eq!(
            store.workspace_repo_paths(store.get(&new_ws).unwrap()),
            vec![fresh]
        );
    }

    #[test]
    fn last_fetched_at_round_trips_and_guards_against_clock_rollback() {
        let mut store = WorkspaceStore::default();
        let repo = PathBuf::from("/tmp/fetch-ts-repo");
        let id = store.record_repository(&repo, None);

        assert_eq!(store.repo_id_for_path(&repo), Some(id.as_str()));
        assert_eq!(store.last_fetched_at(&id), None);
        assert!(store.is_fetch_due(&id, 1_000, 300));

        assert!(store.record_fetch_timestamp(&id, 1_000));
        assert!(!store.record_fetch_timestamp(&id, 1_000));
        assert_eq!(store.last_fetched_at(&id), Some(1_000));
        assert!(!store.is_fetch_due(&id, 1_200, 300));
        assert!(store.is_fetch_due(&id, 1_300, 300));

        // Clock rollback (> 60s into the future) must immediately mark as due.
        assert!(store.is_fetch_due(&id, 900, 300));

        // Round-trip through JSON serialization.
        let json = serde_json::to_string(&store).expect("serialize store");
        let decoded: WorkspaceStore = serde_json::from_str(&json).expect("deserialize store");
        assert_eq!(decoded.last_fetched_at(&id), Some(1_000));
    }
}

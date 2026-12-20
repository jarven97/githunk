use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::origin::RepoOrigin;

pub const HUB_TAB_ID: &str = "hub";
pub const SETTINGS_TAB_ID: &str = "settings";
pub const ACTIVITY_TAB_ID: &str = "activity";

static NEXT_WORKSPACE_ID: AtomicU64 = AtomicU64::new(0);
static NEXT_REPO_ID: AtomicU64 = AtomicU64::new(0);

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn short_hex_id(prefix: &str, counter: &AtomicU64) -> String {
    #[cfg(not(target_arch = "wasm32"))]
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    #[cfg(target_arch = "wasm32")]
    let seed = 0x517c_c1b7_2722_0a95_u64;
    let seq = counter.fetch_add(1, Ordering::Relaxed);
    let mixed = splitmix64(seed ^ seq.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let suffix = (mixed as u32) ^ ((mixed >> 32) as u32);
    format!("{prefix}{suffix:08x}")
}

pub fn new_repo_id() -> String {
    short_hex_id("r_", &NEXT_REPO_ID)
}

pub fn is_tool_tab_id(id: &str) -> bool {
    matches!(id, HUB_TAB_ID | SETTINGS_TAB_ID | ACTIVITY_TAB_ID)
}

/// Chrome-inspired tab group & workspace color tag palette, supporting both
/// built-in presets and arbitrary custom `#RRGGBB` colors.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum WorkspaceColor {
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
    pub const ALL: [Self; 8] = [
        Self::Blue,
        Self::Red,
        Self::Yellow,
        Self::Green,
        Self::Pink,
        Self::Purple,
        Self::Cyan,
        Self::Orange,
    ];

    pub fn for_index(index: usize) -> Self {
        Self::ALL[index % Self::ALL.len()]
    }

    pub fn from_hex(input: &str) -> Option<Self> {
        let hex = input.trim().strip_prefix('#').unwrap_or(input.trim());
        if hex.len() != 6 || !hex.is_ascii() {
            return None;
        }
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some(Self::Custom(r, g, b))
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RepositoryEntry {
    pub id: String,
    #[serde(default, skip_serializing_if = "RepoOrigin::is_local")]
    pub origin: RepoOrigin,
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_fetched_at: Option<i64>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "RepoOrigin::is_local")]
    pub origin: RepoOrigin,
    #[serde(default)]
    pub color: WorkspaceColor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_path: Option<PathBuf>,
    /// Repository IDs referencing `WorkspaceStore::repositories`.
    #[serde(default)]
    pub repositories: Vec<String>,
    #[serde(default)]
    pub collapsed_in_home: bool,
    #[serde(default)]
    pub collapsed_in_tabbar: bool,
}

impl Workspace {
    fn new_id() -> String {
        short_hex_id("ws_", &NEXT_WORKSPACE_ID)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkspaceRepoGroup {
    pub workspace: Workspace,
    pub repositories: Vec<PathBuf>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GroupedRepositories {
    pub groups: Vec<WorkspaceRepoGroup>,
    pub ungrouped: Vec<PathBuf>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceStore {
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
    /// Normalizes a deserialized store using the caller-provided path canonicalizer.
    pub fn normalize_with<F>(&mut self, mut canonicalize: F)
    where
        F: FnMut(&Path) -> PathBuf,
    {
        self.version = 1;
        let mut unique_repos: Vec<RepositoryEntry> = Vec::with_capacity(self.repositories.len());
        for entry in self.repositories.drain(..) {
            let valid_path = if entry.origin.is_local() {
                entry.path.is_absolute()
            } else {
                !entry.path.as_os_str().is_empty()
            };
            if entry.id.is_empty() || !valid_path {
                continue;
            }
            let canonical = if entry.origin.is_local() {
                canonicalize(&entry.path)
            } else {
                entry.path
            };
            let conn_key = entry.origin.connection_key();
            if unique_repos.iter().any(|r| {
                r.id == entry.id || (r.origin.connection_key() == conn_key && r.path == canonical)
            }) {
                continue;
            }
            unique_repos.push(RepositoryEntry {
                id: entry.id,
                origin: entry.origin,
                path: canonical,
                display_name: entry
                    .display_name
                    .map(|value| value.trim().to_owned())
                    .filter(|value| !value.is_empty()),
                last_fetched_at: entry.last_fetched_at,
            });
        }
        self.repositories = unique_repos;

        for workspace in &mut self.workspaces {
            let is_local = workspace.origin.is_local();
            workspace.root_path = workspace
                .root_path
                .take()
                .map(|p| if is_local { canonicalize(&p) } else { p });
            workspace.repositories = deduplicated_strings(
                workspace
                    .repositories
                    .drain(..)
                    .filter(|id| self.repositories.iter().any(|r| r.id == *id))
                    .collect(),
            );
        }

        self.tabs = deduplicated_strings(
            self.tabs
                .drain(..)
                .filter(|id| is_tool_tab_id(id) || self.repositories.iter().any(|r| r.id == *id))
                .collect(),
        );
        self.active_tab_id = self
            .active_tab_id
            .take()
            .filter(|active| self.tabs.iter().any(|id| id == active));
    }

    /// Normalizes a deserialized store without touching the filesystem (suitable for WASM/Demo).
    pub fn normalize_identity(&mut self) {
        self.normalize_with(Path::to_path_buf);
    }

    pub fn version(&self) -> u8 {
        self.version
    }

    pub fn repositories(&self) -> &[RepositoryEntry] {
        &self.repositories
    }

    pub fn repositories_mut(&mut self) -> &mut [RepositoryEntry] {
        &mut self.repositories
    }

    pub fn workspaces(&self) -> &[Workspace] {
        &self.workspaces
    }

    pub fn has_saved_session(&self) -> bool {
        !self.tabs.is_empty() || !self.repositories.is_empty()
    }

    pub fn repository_paths(&self) -> Vec<PathBuf> {
        self.repositories.iter().map(|r| r.path.clone()).collect()
    }

    pub fn hub_display_order_repository_paths(&self) -> Vec<PathBuf> {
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

    pub fn visible_hub_repository_paths(&self) -> Vec<PathBuf> {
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

    pub fn repo_entry(&self, id: &str) -> Option<&RepositoryEntry> {
        self.repositories.iter().find(|r| r.id == id)
    }

    pub fn repo_path(&self, id: &str) -> Option<&PathBuf> {
        self.repo_entry(id).map(|r| &r.path)
    }

    pub fn repo_id_for_origin_and_path_with<F>(
        &self,
        origin: &RepoOrigin,
        path: &Path,
        canonicalize: F,
    ) -> Option<&str>
    where
        F: Fn(&Path) -> PathBuf,
    {
        let conn_key = origin.connection_key();
        if let Some(entry) = self
            .repositories
            .iter()
            .find(|r| r.origin.connection_key() == conn_key && r.path == path)
        {
            return Some(entry.id.as_str());
        }
        if !origin.is_local() {
            return None;
        }
        let canonical = canonicalize(path);
        self.repositories
            .iter()
            .find(|r| r.origin.is_local() && r.path == canonical)
            .map(|r| r.id.as_str())
    }

    pub fn repo_id_for_path_with<F>(&self, path: &Path, canonicalize: F) -> Option<&str>
    where
        F: Fn(&Path) -> PathBuf,
    {
        self.repo_id_for_origin_and_path_with(&RepoOrigin::Local, path, canonicalize)
    }

    pub fn repo_id_for_path(&self, path: &Path) -> Option<&str> {
        self.repo_id_for_path_with(path, Path::to_path_buf)
    }

    pub fn tabs(&self) -> &[String] {
        &self.tabs
    }

    pub fn active_tab_id(&self) -> Option<&str> {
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

    pub fn ensure_repository_with_origin<F>(
        &mut self,
        origin: RepoOrigin,
        path: &Path,
        canonicalize: F,
    ) -> String
    where
        F: Fn(&Path) -> PathBuf,
    {
        let canonical = if origin.is_local() {
            canonicalize(path)
        } else {
            path.to_path_buf()
        };
        let conn_key = origin.connection_key();
        if let Some(entry) = self
            .repositories
            .iter()
            .find(|r| r.origin.connection_key() == conn_key && r.path == canonical)
        {
            return entry.id.clone();
        }
        let id = self.unique_repo_id();
        self.repositories.push(RepositoryEntry {
            id: id.clone(),
            origin,
            path: canonical,
            display_name: None,
            last_fetched_at: None,
        });
        id
    }

    pub fn ensure_repository_with<F>(&mut self, path: &Path, canonicalize: F) -> String
    where
        F: Fn(&Path) -> PathBuf,
    {
        self.ensure_repository_with_origin(RepoOrigin::Local, path, canonicalize)
    }

    pub fn ensure_repository(&mut self, path: &Path) -> String {
        self.ensure_repository_with(path, Path::to_path_buf)
    }

    pub fn record_repository_with_origin<F>(
        &mut self,
        origin: RepoOrigin,
        path: &Path,
        preferred_id: Option<&str>,
        canonicalize: F,
    ) -> String
    where
        F: Fn(&Path) -> PathBuf,
    {
        let canonical = if origin.is_local() {
            canonicalize(path)
        } else {
            path.to_path_buf()
        };
        let conn_key = origin.connection_key();
        if let Some(idx) = self
            .repositories
            .iter()
            .position(|r| r.origin.connection_key() == conn_key && r.path == canonical)
        {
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
            origin,
            path: canonical,
            display_name: None,
            last_fetched_at: None,
        });
        id
    }

    pub fn record_repository_with<F>(
        &mut self,
        path: &Path,
        preferred_id: Option<&str>,
        canonicalize: F,
    ) -> String
    where
        F: Fn(&Path) -> PathBuf,
    {
        self.record_repository_with_origin(RepoOrigin::Local, path, preferred_id, canonicalize)
    }

    pub fn record_repository(&mut self, path: &Path, preferred_id: Option<&str>) -> String {
        self.record_repository_with(path, preferred_id, Path::to_path_buf)
    }

    pub fn last_fetched_at(&self, repo_id: &str) -> Option<i64> {
        self.repositories
            .iter()
            .find(|entry| entry.id == repo_id)
            .and_then(|entry| entry.last_fetched_at)
    }

    pub fn record_fetch_timestamp(&mut self, repo_id: &str, unix_secs: i64) -> bool {
        let Some(entry) = self.repositories.iter_mut().find(|e| e.id == repo_id) else {
            return false;
        };
        if entry.last_fetched_at == Some(unix_secs) {
            return false;
        }
        entry.last_fetched_at = Some(unix_secs);
        true
    }

    pub fn is_fetch_due(&self, repo_id: &str, now_unix_secs: i64, interval_secs: u64) -> bool {
        let Some(last) = self.last_fetched_at(repo_id) else {
            return true;
        };
        if last > now_unix_secs.saturating_add(60) {
            return true;
        }
        now_unix_secs.saturating_sub(last) >= interval_secs as i64
    }

    pub fn display_name_for_path_with<F>(&self, path: &Path, canonicalize: F) -> Option<&str>
    where
        F: Fn(&Path) -> PathBuf,
    {
        let canonical = canonicalize(path);
        self.repositories
            .iter()
            .find(|entry| entry.path == path || entry.path == canonical)
            .and_then(|entry| entry.display_name.as_deref())
            .map(str::trim)
            .filter(|name| !name.is_empty())
    }

    pub fn display_name_for_path(&self, path: &Path) -> Option<&str> {
        self.display_name_for_path_with(path, Path::to_path_buf)
    }

    pub fn set_display_name_with<F>(
        &mut self,
        path: &Path,
        display_name: Option<String>,
        canonicalize: F,
    ) -> bool
    where
        F: Fn(&Path) -> PathBuf,
    {
        let canonical = canonicalize(path);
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

    pub fn set_display_name(&mut self, path: &Path, display_name: Option<String>) -> bool {
        self.set_display_name_with(path, display_name, Path::to_path_buf)
    }

    pub fn display_names_map(&self) -> HashMap<PathBuf, String> {
        let mut map = HashMap::new();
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

    pub fn set_session_tabs(&mut self, tabs: Vec<String>, active_tab_id: Option<String>) {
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

    pub fn remove_repository_with_origin<F>(
        &mut self,
        origin: &RepoOrigin,
        path: &Path,
        canonicalize: F,
    ) where
        F: Fn(&Path) -> PathBuf,
    {
        let conn_key = origin.connection_key();
        let canonical = if origin.is_local() {
            canonicalize(path)
        } else {
            path.to_path_buf()
        };
        let mut removed_ids = Vec::new();
        self.repositories.retain(|entry| {
            if entry.origin.connection_key() == conn_key
                && (entry.path == path || entry.path == canonical)
            {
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

    pub fn remove_repository_with<F>(&mut self, path: &Path, canonicalize: F)
    where
        F: Fn(&Path) -> PathBuf,
    {
        let canonical = canonicalize(path);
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

    pub fn remove_repository(&mut self, path: &Path) {
        self.remove_repository_with(path, Path::to_path_buf);
    }

    pub fn workspace_repo_paths(&self, ws: &Workspace) -> Vec<PathBuf> {
        ws.repositories
            .iter()
            .filter_map(|id| self.repo_path(id).cloned())
            .collect()
    }

    pub fn should_group(&self) -> bool {
        self.workspaces.len() >= 2
    }

    pub fn get(&self, id: &str) -> Option<&Workspace> {
        self.workspaces.iter().find(|ws| ws.id == id)
    }

    pub fn open_or_create_for_folder_with_origin<F>(
        &mut self,
        origin: RepoOrigin,
        root: &Path,
        discovered_repos: &[PathBuf],
        canonicalize: F,
    ) -> (String, bool)
    where
        F: Fn(&Path) -> PathBuf,
    {
        let canonical_root = if origin.is_local() {
            canonicalize(root)
        } else {
            root.to_path_buf()
        };
        let repo_ids = deduplicated_strings(
            discovered_repos
                .iter()
                .map(|p| self.ensure_repository_with_origin(origin.clone(), p, &canonicalize))
                .collect(),
        );
        let conn_key = origin.connection_key();

        if let Some(idx) = self.workspaces.iter().position(|ws| {
            ws.origin.connection_key() == conn_key
                && ws.root_path.as_deref() == Some(canonical_root.as_path())
        }) {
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
        let id = self.create_workspace_with_origin(
            origin,
            name,
            color,
            Some(canonical_root),
            unassigned_repos,
            canonicalize,
        );
        (id, true)
    }

    pub fn open_or_create_for_folder_with<F>(
        &mut self,
        root: &Path,
        discovered_repos: &[PathBuf],
        canonicalize: F,
    ) -> (String, bool)
    where
        F: Fn(&Path) -> PathBuf,
    {
        self.open_or_create_for_folder_with_origin(
            RepoOrigin::Local,
            root,
            discovered_repos,
            canonicalize,
        )
    }

    pub fn open_or_create_for_folder(
        &mut self,
        root: &Path,
        discovered_repos: &[PathBuf],
    ) -> (String, bool) {
        self.open_or_create_for_folder_with(root, discovered_repos, Path::to_path_buf)
    }

    pub fn create_workspace_with_origin<F>(
        &mut self,
        origin: RepoOrigin,
        name: String,
        color: WorkspaceColor,
        root_path: Option<PathBuf>,
        repositories: Vec<PathBuf>,
        canonicalize: F,
    ) -> String
    where
        F: Fn(&Path) -> PathBuf,
    {
        let id = self.unique_workspace_id();
        let repo_ids = deduplicated_strings(
            repositories
                .iter()
                .map(|p| self.ensure_repository_with_origin(origin.clone(), p, &canonicalize))
                .collect(),
        );
        for ws in &mut self.workspaces {
            ws.repositories
                .retain(|existing| !repo_ids.contains(existing));
        }
        let is_local = origin.is_local();
        self.workspaces.push(Workspace {
            id: id.clone(),
            name: name.trim().to_owned(),
            origin,
            color,
            root_path: root_path.map(|p| if is_local { canonicalize(&p) } else { p }),
            repositories: repo_ids,
            collapsed_in_home: false,
            collapsed_in_tabbar: false,
        });
        id
    }

    pub fn create_workspace_with<F>(
        &mut self,
        name: String,
        color: WorkspaceColor,
        root_path: Option<PathBuf>,
        repositories: Vec<PathBuf>,
        canonicalize: F,
    ) -> String
    where
        F: Fn(&Path) -> PathBuf,
    {
        self.create_workspace_with_origin(
            RepoOrigin::Local,
            name,
            color,
            root_path,
            repositories,
            canonicalize,
        )
    }

    pub fn create_workspace(
        &mut self,
        name: String,
        color: WorkspaceColor,
        root_path: Option<PathBuf>,
        repositories: Vec<PathBuf>,
    ) -> String {
        self.create_workspace_with(name, color, root_path, repositories, Path::to_path_buf)
    }

    pub fn update_workspace_with<F>(
        &mut self,
        id: &str,
        name: String,
        color: WorkspaceColor,
        repositories: Vec<PathBuf>,
        canonicalize: F,
    ) -> bool
    where
        F: Fn(&Path) -> PathBuf,
    {
        let Some(index) = self.workspaces.iter().position(|ws| ws.id == id) else {
            return false;
        };
        let repo_ids = deduplicated_strings(
            repositories
                .iter()
                .map(|p| self.ensure_repository_with(p, &canonicalize))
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

    pub fn update_workspace(
        &mut self,
        id: &str,
        name: String,
        color: WorkspaceColor,
        repositories: Vec<PathBuf>,
    ) -> bool {
        self.update_workspace_with(id, name, color, repositories, Path::to_path_buf)
    }

    pub fn set_workspace_color(&mut self, id: &str, color: WorkspaceColor) -> bool {
        let Some(ws) = self.workspaces.iter_mut().find(|ws| ws.id == id) else {
            return false;
        };
        if ws.color == color {
            return false;
        }
        ws.color = color;
        true
    }

    pub fn delete_workspace(&mut self, id: &str) -> bool {
        let before = self.workspaces.len();
        self.workspaces.retain(|ws| ws.id != id);
        self.workspaces.len() != before
    }

    pub fn assign_repo_with<F>(
        &mut self,
        repo_path: &Path,
        workspace_id: Option<&str>,
        canonicalize: F,
    ) -> bool
    where
        F: Fn(&Path) -> PathBuf,
    {
        let repo_id = self.ensure_repository_with(repo_path, canonicalize);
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

    pub fn assign_repo(&mut self, repo_path: &Path, workspace_id: Option<&str>) -> bool {
        self.assign_repo_with(repo_path, workspace_id, Path::to_path_buf)
    }

    /// Assigns `repo_id` to a workspace matching `name` (case-insensitively),
    /// creating the workspace with `color` if it does not exist yet.
    /// Does nothing and returns `false` if `repo_id` is already assigned to any
    /// workspace.
    pub fn assign_repo_id_to_named_workspace(
        &mut self,
        repo_id: &str,
        name: &str,
        color: WorkspaceColor,
    ) -> bool {
        let trimmed = name.trim();
        if trimmed.is_empty() || self.workspace_for_repo_id(repo_id).is_some() {
            return false;
        }
        if let Some(ws) = self
            .workspaces
            .iter_mut()
            .find(|ws| ws.name.eq_ignore_ascii_case(trimmed))
        {
            if !ws.repositories.iter().any(|existing| existing == repo_id) {
                ws.repositories.push(repo_id.to_owned());
                return true;
            }
            return false;
        }
        let id = self.unique_workspace_id();
        self.workspaces.push(Workspace {
            id,
            name: trimmed.to_owned(),
            origin: RepoOrigin::Local,
            color,
            root_path: None,
            repositories: vec![repo_id.to_owned()],
            collapsed_in_home: false,
            collapsed_in_tabbar: false,
        });
        true
    }

    pub fn toggle_home_collapsed(&mut self, id: &str) -> bool {
        let Some(ws) = self.workspaces.iter_mut().find(|ws| ws.id == id) else {
            return false;
        };
        ws.collapsed_in_home = !ws.collapsed_in_home;
        true
    }

    pub fn toggle_tabbar_collapsed(&mut self, id: &str) -> bool {
        let Some(ws) = self.workspaces.iter_mut().find(|ws| ws.id == id) else {
            return false;
        };
        ws.collapsed_in_tabbar = !ws.collapsed_in_tabbar;
        true
    }

    pub fn set_tabbar_collapsed(&mut self, id: &str, collapsed: bool) -> bool {
        let Some(ws) = self.workspaces.iter_mut().find(|ws| ws.id == id) else {
            return false;
        };
        if ws.collapsed_in_tabbar == collapsed {
            return false;
        }
        ws.collapsed_in_tabbar = collapsed;
        true
    }

    pub fn workspace_for_repo_id(&self, repo_id: &str) -> Option<&Workspace> {
        if let Some(ws) = self
            .workspaces
            .iter()
            .find(|ws| ws.repositories.iter().any(|stored| stored == repo_id))
        {
            return Some(ws);
        }
        let entry = self.repo_entry(repo_id)?;
        let conn_key = entry.origin.connection_key();
        self.workspaces.iter().find(|ws| {
            ws.origin.connection_key() == conn_key
                && ws
                    .root_path
                    .as_deref()
                    .is_some_and(|root| entry.path.starts_with(root))
        })
    }

    pub fn workspace_for_repo(&self, repo_path: &Path) -> Option<&Workspace> {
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

    pub fn group_repositories(&self, all_repos: &[PathBuf]) -> GroupedRepositories {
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

    pub fn next_unused_color(&self) -> WorkspaceColor {
        for color in WorkspaceColor::ALL {
            if !self.workspaces.iter().any(|ws| ws.color == color) {
                return color;
            }
        }
        WorkspaceColor::for_index(self.workspaces.len())
    }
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

        assert!(store.toggle_home_collapsed(&ws_a));
        let visible = store.visible_hub_repository_paths();
        assert!(!visible.contains(&repo_a));
        assert!(visible.contains(&repo_b));
        assert!(visible.contains(&repo_u));

        assert!(store.toggle_home_collapsed(&ws_a));
        assert!(store.visible_hub_repository_paths().contains(&repo_a));
    }

    #[test]
    fn hub_display_order_matches_exact_hub_section_order() {
        let mut store = WorkspaceStore::default();
        let repo_u = PathBuf::from("/tmp/githunk-order-u");
        let repo_b1 = PathBuf::from("/tmp/githunk-order-b1");
        let repo_a1 = PathBuf::from("/tmp/githunk-order-a1");
        let repo_a2 = PathBuf::from("/tmp/githunk-order-a2");
        let repo_b2 = PathBuf::from("/tmp/githunk-order-b2");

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
        assert!(store.is_fetch_due(&id, 900, 300));

        let json = serde_json::to_string(&store).expect("serialize store");
        let decoded: WorkspaceStore = serde_json::from_str(&json).expect("deserialize store");
        assert_eq!(decoded.last_fetched_at(&id), Some(1_000));
    }

    #[test]
    fn mixed_local_and_ssh_origins_do_not_collide_on_identical_paths() {
        let mut store = WorkspaceStore::default();
        let shared_path = PathBuf::from("/srv/code/githunk");
        let ssh_origin = RepoOrigin::RemoteSsh {
            destination: "devbox".to_owned(),
            port: Some(2222),
            remote_binary: None,
            remote_socket: None,
            identity_file: None,
        };

        let local_id = store.ensure_repository(&shared_path);
        let ssh_id = store.ensure_repository_with_origin(
            ssh_origin.clone(),
            &shared_path,
            Path::to_path_buf,
        );
        assert_ne!(local_id, ssh_id);
        assert_eq!(
            store.repo_id_for_path(&shared_path),
            Some(local_id.as_str())
        );
        assert_eq!(
            store.repo_id_for_origin_and_path_with(&ssh_origin, &shared_path, Path::to_path_buf),
            Some(ssh_id.as_str())
        );

        let json = serde_json::to_string(&store).expect("serialize mixed store");
        assert!(!json.contains("Local"));
        assert!(json.contains("devbox"));

        let mut decoded: WorkspaceStore = serde_json::from_str(&json).expect("deserialize");
        decoded.normalize_identity();
        assert_eq!(decoded.repositories().len(), 2);
        assert_eq!(
            decoded.repo_entry(&local_id).unwrap().origin,
            RepoOrigin::Local
        );
        assert_eq!(decoded.repo_entry(&ssh_id).unwrap().origin, ssh_origin);
    }

    #[test]
    fn legacy_workspaces_json_without_origin_defaults_to_local() {
        let legacy = r#"{"version":1,"repositories":[{"id":"r_12345678","path":"/tmp/legacy"}],"workspaces":[],"tabs":["r_12345678"],"active_tab_id":"r_12345678"}"#;
        let mut store: WorkspaceStore = serde_json::from_str(legacy).expect("parse legacy json");
        store.normalize_identity();
        let entry = store.repo_entry("r_12345678").expect("entry exists");
        assert_eq!(entry.origin, RepoOrigin::Local);
        assert!(entry.origin.is_local());
        assert_eq!(entry.origin.connection_key(), "local");
        assert_eq!(entry.origin.short_badge_label(), None);
    }

    #[test]
    fn pure_git_types_helpers_classify_urls_scopes_and_stderr() {
        use crate::ops::*;

        assert_eq!(
            infer_repo_name_from_url("git@github.com:org/githunk.git"),
            Some("githunk".to_owned())
        );
        assert_eq!(
            infer_repo_name_from_url("https://host/a/b/"),
            Some("b".to_owned())
        );
        assert_eq!(infer_repo_name_from_url(".."), None);

        let scope = WatchScope::WORKTREE_FILES.union(WatchScope::REFS_OR_HEAD);
        assert!(scope.contains(WatchScope::WORKTREE_FILES));
        assert!(!scope.is_worktree_files_only());
        assert!(WatchScope::ALL.contains(scope));

        assert!(is_push_rejected_non_fast_forward_stderr(
            "error: failed to push (fetch first)"
        ));
        assert!(is_pull_no_tracking_information_stderr(
            "There is no tracking information for the current branch."
        ));
        assert!(error_mentions_git_lfs_stderr("git-lfs: command not found"));
        assert!(is_push_no_upstream_branch_stderr(
            "fatal: The current branch feat has no upstream branch."
        ));
        assert!(is_push_upstream_branch_mismatch_stderr(
            "fatal: The upstream branch of your current branch does not match"
        ));
        assert_eq!(
            classify_worktree_removal_blocker_stderr(
                "fatal: '/tmp/wt' contains modified or untracked files, use --force to delete it"
            ),
            Some(WorktreeRemovalBlocker::Changes)
        );
    }

    #[test]
    fn remove_repository_with_origin_preserves_other_origins_at_same_path() {
        let shared_path = Path::new("/shared/repo");
        let ssh_origin = RepoOrigin::RemoteSsh {
            destination: "dev@buildbox".to_owned(),
            port: None,
            remote_binary: None,
            remote_socket: None,
            identity_file: None,
        };
        let mut store = WorkspaceStore::default();
        let local_id =
            store.record_repository_with_origin(RepoOrigin::Local, shared_path, None, |p| {
                p.to_path_buf()
            });
        let ssh_id =
            store.record_repository_with_origin(ssh_origin.clone(), shared_path, None, |p| {
                p.to_path_buf()
            });
        let ws_id = store.create_workspace(
            "Mixed".into(),
            WorkspaceColor::Blue,
            None,
            vec![shared_path.to_path_buf()],
        );
        store
            .workspaces
            .iter_mut()
            .find(|ws| ws.id == ws_id)
            .unwrap()
            .repositories
            .push(ssh_id.clone());
        store.set_session_tabs(vec![local_id.clone(), ssh_id.clone()], Some(ssh_id.clone()));

        store.remove_repository_with_origin(&RepoOrigin::Local, shared_path, |p| p.to_path_buf());
        assert!(store.repo_entry(&local_id).is_none());
        let ssh_entry = store.repo_entry(&ssh_id).expect("ssh entry must remain");
        assert_eq!(ssh_entry.origin, ssh_origin);
        assert_eq!(store.tabs(), std::slice::from_ref(&ssh_id));
        assert_eq!(store.active_tab_id(), Some(ssh_id.as_str()));
        assert_eq!(
            store.get(&ws_id).unwrap().repositories,
            std::slice::from_ref(&ssh_id)
        );

        store.remove_repository_with_origin(&ssh_origin, shared_path, |p| p.to_path_buf());
        assert!(store.repo_entry(&ssh_id).is_none());
        assert!(store.tabs().is_empty());
        assert_eq!(store.active_tab_id(), None);
        assert!(store.get(&ws_id).unwrap().repositories.is_empty());
        assert_eq!(WorkspaceColor::from_hex("#中中"), None);
        assert_eq!(
            WorkspaceColor::from_hex("#112233"),
            Some(WorkspaceColor::Custom(0x11, 0x22, 0x33))
        );
    }

    #[test]
    fn open_or_create_for_folder_with_origin_isolates_local_and_remote_same_path() {
        let mut store = WorkspaceStore::default();
        let root = PathBuf::from("/srv/projects");
        let repo_a = PathBuf::from("/srv/projects/repo-a");
        let repo_b = PathBuf::from("/srv/projects/repo-b");
        let ssh_origin = RepoOrigin::RemoteSsh {
            destination: "dev@buildbox".to_owned(),
            port: Some(2222),
            remote_binary: None,
            remote_socket: None,
            identity_file: None,
        };

        let (local_ws_id, local_created) = store.open_or_create_for_folder_with_origin(
            RepoOrigin::Local,
            &root,
            std::slice::from_ref(&repo_a),
            Path::to_path_buf,
        );
        assert!(local_created);

        let (remote_ws_id, remote_created) = store.open_or_create_for_folder_with_origin(
            ssh_origin.clone(),
            &root,
            &[repo_a.clone(), repo_b.clone()],
            |p| PathBuf::from(format!("/should-not-canonicalize{}", p.display())),
        );
        assert!(remote_created);
        assert_ne!(local_ws_id, remote_ws_id);
        assert_eq!(store.workspaces().len(), 2);

        let remote_ws = store.get(&remote_ws_id).expect("remote workspace");
        assert_eq!(remote_ws.origin, ssh_origin);
        assert_eq!(remote_ws.root_path.as_deref(), Some(root.as_path()));
        assert_eq!(remote_ws.repositories.len(), 2);
        for repo_id in &remote_ws.repositories {
            let entry = store.repo_entry(repo_id).expect("remote repo entry");
            assert_eq!(entry.origin, ssh_origin);
            assert_eq!(
                store
                    .workspace_for_repo_id(repo_id)
                    .map(|ws| ws.id.as_str()),
                Some(remote_ws_id.as_str())
            );
        }

        // Re-opening same remote folder merges into existing remote workspace.
        let repo_c = PathBuf::from("/srv/projects/repo-c");
        let (remote_ws_id_2, remote_created_2) = store.open_or_create_for_folder_with_origin(
            ssh_origin.clone(),
            &root,
            &[repo_a.clone(), repo_c.clone()],
            Path::to_path_buf,
        );
        assert!(!remote_created_2);
        assert_eq!(remote_ws_id_2, remote_ws_id);
        assert_eq!(store.get(&remote_ws_id).unwrap().repositories.len(), 3);

        // Round-trip serialization preserves remote origin and does not canonicalize remote root_path.
        let json = serde_json::to_string(&store).expect("serialize store");
        let mut decoded: WorkspaceStore = serde_json::from_str(&json).expect("deserialize store");
        decoded.normalize_with(|p| PathBuf::from(format!("/canonical{}", p.display())));
        let decoded_local = decoded.get(&local_ws_id).unwrap();
        let decoded_remote = decoded.get(&remote_ws_id).unwrap();
        assert_eq!(
            decoded_local.root_path.as_deref(),
            Some(Path::new("/canonical/srv/projects"))
        );
        assert_eq!(decoded_remote.root_path.as_deref(), Some(root.as_path()));
        assert_eq!(decoded_remote.origin, ssh_origin);
    }

    #[test]
    fn assign_repo_id_to_named_workspace_creates_and_reuses_group_without_overwriting() {
        let mut store = WorkspaceStore::default();
        let gh_origin_a = RepoOrigin::Virtual {
            provider_id: "forge-vfs".to_owned(),
            locator: "github/github.com/org/a".to_owned(),
            display_name: None,
        };
        let gh_origin_b = RepoOrigin::Virtual {
            provider_id: "forge-vfs".to_owned(),
            locator: "github/github.com/org/b".to_owned(),
            display_name: None,
        };
        let id_a = store.record_repository_with_origin(
            gh_origin_a,
            Path::new("/forge/github/org/a"),
            None,
            Path::to_path_buf,
        );
        let id_b = store.record_repository_with_origin(
            gh_origin_b,
            Path::new("/forge/github/org/b"),
            None,
            Path::to_path_buf,
        );

        assert!(store.assign_repo_id_to_named_workspace(&id_a, "GitHub", WorkspaceColor::Purple));
        assert_eq!(store.workspaces().len(), 1);
        assert_eq!(store.workspaces()[0].name, "GitHub");
        assert_eq!(
            store
                .workspace_for_repo_id(&id_a)
                .map(|ws| ws.name.as_str()),
            Some("GitHub")
        );

        // Second repo reuses existing GitHub group (case-insensitive).
        assert!(store.assign_repo_id_to_named_workspace(&id_b, "github", WorkspaceColor::Purple));
        assert_eq!(store.workspaces().len(), 1);
        assert_eq!(store.workspaces()[0].repositories.len(), 2);

        // Already assigned repo is not overwritten.
        assert!(!store.assign_repo_id_to_named_workspace(&id_a, "GitLab", WorkspaceColor::Orange));
        assert_eq!(
            store
                .workspace_for_repo_id(&id_a)
                .map(|ws| ws.name.as_str()),
            Some("GitHub")
        );
    }
}

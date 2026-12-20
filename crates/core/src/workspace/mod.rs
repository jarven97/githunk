mod groups;
mod repos;

#[cfg(test)]
mod tests;

use std::path::PathBuf;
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

fn deduplicated_strings(items: Vec<String>) -> Vec<String> {
    let mut unique = Vec::with_capacity(items.len());
    for item in items {
        if !unique.contains(&item) {
            unique.push(item);
        }
    }
    unique
}

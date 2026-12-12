use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use gpui_kit::{Hsla, hsla};
use serde::{Deserialize, Serialize};

const FILE_NAME: &str = "workspaces.json";
static NEXT_WORKSPACE_ID: AtomicU64 = AtomicU64::new(0);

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
pub(crate) struct Workspace {
    pub(crate) id: String,
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) color: WorkspaceColor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) root_path: Option<PathBuf>,
    #[serde(default)]
    pub(crate) repositories: Vec<PathBuf>,
    #[serde(default)]
    pub(crate) collapsed_in_home: bool,
    #[serde(default)]
    pub(crate) collapsed_in_tabbar: bool,
}

impl Workspace {
    fn new_id() -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        format!(
            "ws-{nanos}-{}",
            NEXT_WORKSPACE_ID.fetch_add(1, Ordering::Relaxed)
        )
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
    workspaces: Vec<Workspace>,
}

fn default_version() -> u8 {
    1
}

impl Default for WorkspaceStore {
    fn default() -> Self {
        Self {
            version: 1,
            workspaces: Vec::new(),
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
                for workspace in &mut store.workspaces {
                    workspace.root_path = workspace.root_path.take().map(normalize_path);
                    workspace.repositories = deduplicated_paths(
                        workspace
                            .repositories
                            .drain(..)
                            .filter(|p| p.is_absolute())
                            .map(normalize_path)
                            .collect(),
                    );
                }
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

    /// Grouping only activates once at least 2 workspaces are configured;
    /// with 0 or 1 workspace all repository lists stay flat.
    pub(crate) fn should_group(&self) -> bool {
        self.workspaces.len() >= 2
    }

    pub(crate) fn get(&self, id: &str) -> Option<&Workspace> {
        self.workspaces.iter().find(|ws| ws.id == id)
    }

    /// Checks whether a workspace for `root` already exists. If it does, reuses
    /// it and merges any newly discovered repositories without creating a
    /// duplicate; otherwise creates a new workspace with an auto-assigned color.
    /// Returns `(workspace_id, created_new)`.
    pub(crate) fn open_or_create_for_folder(
        &mut self,
        root: &Path,
        discovered_repos: &[PathBuf],
    ) -> (String, bool) {
        let canonical_root = normalize_path(root.to_path_buf());
        let normalized_repos: Vec<PathBuf> = discovered_repos
            .iter()
            .map(|p| normalize_path(p.clone()))
            .collect();

        if let Some(existing) = self
            .workspaces
            .iter_mut()
            .find(|ws| ws.root_path.as_deref() == Some(canonical_root.as_path()))
        {
            for repo in normalized_repos {
                if !existing.repositories.contains(&repo) {
                    existing.repositories.push(repo);
                }
            }
            return (existing.id.clone(), false);
        }

        let name = canonical_root
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| canonical_root.display().to_string());
        let color = self.next_unused_color();
        let id = self.create_workspace(name, color, Some(canonical_root), normalized_repos);
        (id, true)
    }

    pub(crate) fn create_workspace(
        &mut self,
        name: String,
        color: WorkspaceColor,
        root_path: Option<PathBuf>,
        repositories: Vec<PathBuf>,
    ) -> String {
        let id = Workspace::new_id();
        let normalized_repos =
            deduplicated_paths(repositories.into_iter().map(normalize_path).collect());
        // Remove assigned repos from other workspaces so each repo belongs to at most one workspace.
        for ws in &mut self.workspaces {
            ws.repositories
                .retain(|existing| !normalized_repos.contains(existing));
        }
        self.workspaces.push(Workspace {
            id: id.clone(),
            name: name.trim().to_owned(),
            color,
            root_path: root_path.map(normalize_path),
            repositories: normalized_repos,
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
        let normalized_repos =
            deduplicated_paths(repositories.into_iter().map(normalize_path).collect());
        for (i, ws) in self.workspaces.iter_mut().enumerate() {
            if i != index {
                ws.repositories
                    .retain(|existing| !normalized_repos.contains(existing));
            }
        }
        let ws = &mut self.workspaces[index];
        ws.name = name.trim().to_owned();
        ws.color = color;
        ws.repositories = normalized_repos;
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
        let canonical = normalize_path(repo_path.to_path_buf());
        let mut changed = false;
        for ws in &mut self.workspaces {
            let is_target = workspace_id.is_some_and(|target| ws.id == target);
            if is_target {
                if !ws.repositories.contains(&canonical) {
                    ws.repositories.push(canonical.clone());
                    changed = true;
                }
            } else {
                let before = ws.repositories.len();
                ws.repositories.retain(|stored| stored != &canonical);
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

    pub(crate) fn workspace_for_repo(&self, repo_path: &Path) -> Option<&Workspace> {
        // Stored paths are canonicalized on load/mutation; avoid blocking
        // filesystem `canonicalize` syscalls during hot render lookups.
        self.workspaces
            .iter()
            .find(|ws| ws.repositories.iter().any(|stored| stored == repo_path))
            .or_else(|| {
                self.workspaces.iter().find(|ws| {
                    ws.root_path
                        .as_deref()
                        .is_some_and(|root| repo_path.starts_with(root))
                })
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
                repositories: ws.repositories.clone(),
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

fn normalize_path(path: PathBuf) -> PathBuf {
    fs::canonicalize(&path).unwrap_or(path)
}

fn deduplicated_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut unique = Vec::with_capacity(paths.len());
    for path in paths {
        if !unique.contains(&path) {
            unique.push(path);
        }
    }
    unique
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(store.get(&id1).unwrap().repositories, vec![repo_a, repo_b]);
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
            store.get(&ws_b).unwrap().repositories,
            vec![repo2.clone(), repo1.clone()]
        );

        let grouped = store.group_repositories(&[repo1.clone(), repo2.clone(), repo3.clone()]);
        assert_eq!(grouped.groups.len(), 2);
        assert_eq!(grouped.groups[1].repositories, vec![repo2, repo1]);
        assert_eq!(grouped.ungrouped, vec![repo3]);
    }
}

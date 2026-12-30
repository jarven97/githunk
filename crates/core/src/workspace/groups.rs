use std::path::{Path, PathBuf};

use crate::RepoOrigin;

use super::{
    GroupedRepositories, Workspace, WorkspaceColor, WorkspaceRepoGroup, WorkspaceStore,
    deduplicated_strings,
};

impl WorkspaceStore {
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
                && ws.root_path.as_deref().is_some_and(|root| {
                    super::repos::origin_path_starts_with(&entry.origin, &entry.path, root)
                })
        })
    }

    pub fn workspace_for_repo(&self, repo_path: &Path) -> Option<&Workspace> {
        let repo_id = self
            .repositories
            .iter()
            .find(|r| super::repos::same_origin_path(&r.origin, &r.path, repo_path))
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
            ws.root_path.as_deref().is_some_and(|root| {
                super::repos::origin_path_starts_with(&ws.origin, repo_path, root)
            })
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

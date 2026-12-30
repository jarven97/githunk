use std::collections::HashMap;

use crate::RepoOrigin;
use std::path::{Path, PathBuf};

use super::{
    RepositoryEntry, Workspace, WorkspaceStore, deduplicated_strings, is_tool_tab_id, new_repo_id,
};

pub(super) fn same_origin_path(origin: &RepoOrigin, a: &Path, b: &Path) -> bool {
    if origin.is_local() {
        githunk_util::path::paths_equivalent_lexical(a, b)
    } else {
        githunk_util::path::normalize_posix_path(&a.to_string_lossy())
            == githunk_util::path::normalize_posix_path(&b.to_string_lossy())
    }
}

pub(super) fn origin_path_starts_with(origin: &RepoOrigin, path: &Path, root: &Path) -> bool {
    if origin.is_local() {
        githunk_util::path::path_starts_with_lexical(path, root)
    } else {
        githunk_util::path::strip_path_prefix_posix_for_os(path, root, false, false).is_some()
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
                r.id == entry.id
                    || (r.origin.connection_key() == conn_key
                        && same_origin_path(&entry.origin, &r.path, &canonical))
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
        if let Some(entry) = self.repositories.iter().find(|r| {
            r.origin.connection_key() == conn_key && same_origin_path(origin, &r.path, path)
        }) {
            return Some(entry.id.as_str());
        }
        if !origin.is_local() {
            return None;
        }
        let canonical = canonicalize(path);
        self.repositories
            .iter()
            .find(|r| r.origin.is_local() && same_origin_path(origin, &r.path, &canonical))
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

    pub(super) fn unique_workspace_id(&self) -> String {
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
        if let Some(entry) = self.repositories.iter().find(|r| {
            r.origin.connection_key() == conn_key && same_origin_path(&origin, &r.path, &canonical)
        }) {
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
            .find(|entry| {
                same_origin_path(&entry.origin, &entry.path, path)
                    || (entry.origin.is_local()
                        && same_origin_path(&entry.origin, &entry.path, &canonical))
            })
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
        let Some(entry) = self.repositories.iter_mut().find(|entry| {
            same_origin_path(&entry.origin, &entry.path, path)
                || (entry.origin.is_local()
                    && same_origin_path(&entry.origin, &entry.path, &canonical))
        }) else {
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
                && (same_origin_path(origin, &entry.path, path)
                    || same_origin_path(origin, &entry.path, &canonical))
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
}

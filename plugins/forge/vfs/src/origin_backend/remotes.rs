use std::rc::Rc;

use githunk_backend::BackendError;
use githunk_core::{oid_hex, parse_oid};
use githunk_plugin_forge_api::{ForgeBranch, ForgeCompareFile, ForgeProvider, ForgeRepoRef};

use super::{ForgeVirtualBackendService, map_forge_err};

/// An additional Forge remote added to a clone-less virtual repository for
/// multi-remote history viewing and cross-remote commit comparison.
#[derive(Clone)]
pub(super) struct VirtualRemote {
    pub(super) name: String,
    pub(super) fetch_url: String,
    pub(super) push_url: Option<String>,
    pub(super) provider: Rc<dyn ForgeProvider>,
    pub(super) repo: ForgeRepoRef,
    pub(super) branches: Vec<ForgeBranch>,
}

/// Identifies which Forge provider and repository owns a given commit OID.
#[derive(Clone)]
pub(super) struct CommitSource {
    pub(super) provider: Rc<dyn ForgeProvider>,
    pub(super) repo: ForgeRepoRef,
}

pub(super) fn validate_remote_name(name: &str) -> Result<String, BackendError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(BackendError::Io("remote name cannot be empty".into()));
    }
    if trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err(BackendError::Io(format!("invalid remote name '{trimmed}'")));
    }
    Ok(trimmed.to_owned())
}

impl ForgeVirtualBackendService {
    pub(super) fn primary_source(&self) -> CommitSource {
        CommitSource {
            provider: Rc::clone(&self.provider),
            repo: self.repo.clone(),
        }
    }

    pub(super) fn source_for_oid(&self, oid: [u8; 20]) -> CommitSource {
        self.commit_sources
            .borrow_mut()
            .get(&oid)
            .cloned()
            .unwrap_or_else(|| self.primary_source())
    }

    pub(super) fn record_commit_source(&self, oid: [u8; 20], source: &CommitSource) {
        let mut sources = self.commit_sources.borrow_mut();
        if sources.get(&oid).is_none() {
            sources.put(oid, source.clone());
        }
    }

    pub(super) fn invalidate_history_caches(&self) {
        self.history_pages.borrow_mut().clear();
        *self.all_commits_cache.borrow_mut() = Default::default();
        self.remote_all_commits_cache.borrow_mut().clear();
    }

    fn resolve_remote_url(
        &self,
        fetch_url: &str,
    ) -> Result<(Rc<dyn ForgeProvider>, ForgeRepoRef, String), BackendError> {
        let trimmed = fetch_url.trim();
        if trimmed.is_empty() {
            return Err(BackendError::Io("remote URL cannot be empty".into()));
        }
        if let Some((provider, repo)) = self.registry.resolve_remote(trimmed) {
            return Ok((provider, repo, trimmed.to_owned()));
        }
        if let Some(repo) = self.provider.match_remote(trimmed) {
            return Ok((Rc::clone(&self.provider), repo, trimmed.to_owned()));
        }
        Err(BackendError::Io(format!(
            "unsupported remote URL '{trimmed}': no matching Forge provider"
        )))
    }

    pub(super) async fn add_remote_inner(
        &self,
        name: String,
        fetch_url: String,
        push_url: Option<String>,
    ) -> Result<(), BackendError> {
        let name = validate_remote_name(&name)?;
        if name == "origin" || self.extra_remotes.borrow().iter().any(|r| r.name == name) {
            return Err(BackendError::Io(format!("remote '{name}' already exists")));
        }
        let (provider, repo, normalized_url) = self.resolve_remote_url(&fetch_url)?;
        let branches = provider.list_branches(&repo).await.map_err(map_forge_err)?;
        let normalized_push = push_url
            .map(|u| u.trim().to_owned())
            .filter(|u| !u.is_empty());

        self.extra_remotes.borrow_mut().push(VirtualRemote {
            name,
            fetch_url: normalized_url,
            push_url: normalized_push,
            provider,
            repo,
            branches,
        });
        self.invalidate_history_caches();
        Ok(())
    }

    pub(super) async fn edit_remote_inner(
        &self,
        current_name: String,
        new_name: String,
        fetch_url: String,
        push_url: Option<String>,
    ) -> Result<(), BackendError> {
        let current_name = current_name.trim().to_owned();
        let new_name = validate_remote_name(&new_name)?;
        if current_name == "origin" {
            return Err(BackendError::Io(
                "cannot modify the primary virtual 'origin' remote".into(),
            ));
        }
        let existing_idx = {
            let remotes = self.extra_remotes.borrow();
            let idx = remotes
                .iter()
                .position(|r| r.name == current_name)
                .ok_or_else(|| BackendError::Io(format!("remote '{current_name}' not found")))?;
            if new_name != current_name
                && (new_name == "origin" || remotes.iter().any(|r| r.name == new_name))
            {
                return Err(BackendError::Io(format!(
                    "remote '{new_name}' already exists"
                )));
            }
            idx
        };

        let (provider, repo, normalized_url) = self.resolve_remote_url(&fetch_url)?;
        let branches = provider.list_branches(&repo).await.map_err(map_forge_err)?;
        let normalized_push = push_url
            .map(|u| u.trim().to_owned())
            .filter(|u| !u.is_empty());

        let mut remotes = self.extra_remotes.borrow_mut();
        if existing_idx < remotes.len() {
            remotes[existing_idx] = VirtualRemote {
                name: new_name,
                fetch_url: normalized_url,
                push_url: normalized_push,
                provider,
                repo,
                branches,
            };
        }
        drop(remotes);
        self.invalidate_history_caches();
        Ok(())
    }

    pub(super) fn remove_remote_inner(&self, name: String) -> Result<(), BackendError> {
        let trimmed = name.trim();
        if trimmed == "origin" {
            return Err(BackendError::Io(
                "cannot remove the primary virtual 'origin' remote".into(),
            ));
        }
        let mut remotes = self.extra_remotes.borrow_mut();
        let Some(idx) = remotes.iter().position(|r| r.name == trimmed) else {
            return Err(BackendError::Io(format!("remote '{trimmed}' not found")));
        };
        remotes.remove(idx);
        drop(remotes);
        self.invalidate_history_caches();
        Ok(())
    }

    pub(super) async fn refresh_extra_remotes(&self) {
        let targets: Vec<(String, Rc<dyn ForgeProvider>, ForgeRepoRef)> = self
            .extra_remotes
            .borrow()
            .iter()
            .map(|r| (r.name.clone(), Rc::clone(&r.provider), r.repo.clone()))
            .collect();
        for (name, provider, repo) in targets {
            if let Ok(branches) = provider.list_branches(&repo).await
                && let Some(remote) = self
                    .extra_remotes
                    .borrow_mut()
                    .iter_mut()
                    .find(|r| r.name == name)
            {
                remote.branches = branches;
            }
        }
    }

    pub(super) async fn fetch_remote_inner(&self, name: &str) -> Result<(), BackendError> {
        let trimmed = name.trim();
        if trimmed == "origin" {
            let branches = self
                .provider
                .list_branches(&self.repo)
                .await
                .map_err(map_forge_err)?;
            *self.branches_cache.borrow_mut() = branches;
            if let Ok(tags) = self.provider.list_tags(&self.repo).await {
                *self.tags_cache.borrow_mut() = tags;
            }
            self.invalidate_history_caches();
            return Ok(());
        }
        let target = self
            .extra_remotes
            .borrow()
            .iter()
            .find(|r| r.name == trimmed)
            .map(|r| (Rc::clone(&r.provider), r.repo.clone()))
            .ok_or_else(|| BackendError::Io(format!("remote '{trimmed}' not found")))?;
        let branches = target
            .0
            .list_branches(&target.1)
            .await
            .map_err(map_forge_err)?;
        if let Some(remote) = self
            .extra_remotes
            .borrow_mut()
            .iter_mut()
            .find(|r| r.name == trimmed)
        {
            remote.branches = branches;
        }
        self.invalidate_history_caches();
        Ok(())
    }

    pub(super) async fn fetch_all_inner(&self) -> Result<(), BackendError> {
        let branches = self
            .provider
            .list_branches(&self.repo)
            .await
            .map_err(map_forge_err)?;
        *self.branches_cache.borrow_mut() = branches;
        if let Ok(tags) = self.provider.list_tags(&self.repo).await {
            *self.tags_cache.borrow_mut() = tags;
        }
        self.refresh_extra_remotes().await;
        self.invalidate_history_caches();
        Ok(())
    }

    pub(super) async fn compare_oids_cached(
        &self,
        base_oid: [u8; 20],
        head_oid: [u8; 20],
    ) -> Result<Vec<ForgeCompareFile>, BackendError> {
        let base_hex = oid_hex(&base_oid);
        let head_hex = oid_hex(&head_oid);
        if let Some(cached) = self.cache.get_compare(&base_hex, &head_hex) {
            return Ok((*cached).clone());
        }

        let base_src = self.source_for_oid(base_oid);
        let head_src = self.source_for_oid(head_oid);

        let files = if base_src.repo == head_src.repo {
            head_src
                .provider
                .compare_commits(&head_src.repo, &base_hex, &head_hex)
                .await
                .map_err(map_forge_err)?
        } else {
            // Cross-remote comparison (e.g. upstream vs fork):
            // 1. Try comparing directly in head's repo (works when fork contains upstream base).
            match head_src
                .provider
                .compare_commits(&head_src.repo, &base_hex, &head_hex)
                .await
            {
                Ok(files) => files,
                Err(first_err) => {
                    // 2. On GitHub-compatible hosts, try cross-fork `base...head_owner:head_sha`
                    //    against the base repository.
                    let same_host = base_src.repo.host.eq_ignore_ascii_case(&head_src.repo.host);
                    if same_host && base_src.provider.supports_cross_fork_owner_ref() {
                        let cross_head = format!("{}:{}", head_src.repo.namespace, head_hex);
                        if let Ok(files) = base_src
                            .provider
                            .compare_commits(&base_src.repo, &base_hex, &cross_head)
                            .await
                        {
                            files
                        } else if let Ok(files) = base_src
                            .provider
                            .compare_commits(&base_src.repo, &base_hex, &head_hex)
                            .await
                        {
                            files
                        } else {
                            return Err(map_forge_err(first_err));
                        }
                    } else if let Ok(files) = base_src
                        .provider
                        .compare_commits(&base_src.repo, &base_hex, &head_hex)
                        .await
                    {
                        files
                    } else {
                        return Err(map_forge_err(first_err));
                    }
                }
            }
        };

        self.cache.put_compare(base_hex, head_hex, files.clone());
        Ok(files)
    }

    pub(super) async fn fetch_blob_for_oid_cached(
        &self,
        oid: Option<[u8; 20]>,
        sha: &str,
        path: &str,
    ) -> Result<String, BackendError> {
        if let Some(cached) = self.cache.get_blob(sha, path) {
            return Ok((*cached).clone());
        }
        let source = oid
            .map(|id| self.source_for_oid(id))
            .unwrap_or_else(|| self.primary_source());
        let fetched = match source.provider.get_blob(&source.repo, path, sha).await {
            Ok(text) => text,
            Err(err) if source.repo != self.repo => self
                .provider
                .get_blob(&self.repo, path, sha)
                .await
                .map_err(|_| map_forge_err(err))?,
            Err(err) => return Err(map_forge_err(err)),
        };
        self.cache
            .put_blob(sha.to_owned(), path.to_owned(), fetched.clone());
        Ok(fetched)
    }

    pub(super) async fn resolve_parent_oid(&self, oid: [u8; 20]) -> Option<[u8; 20]> {
        if let Some(parents) = self.commit_parents.borrow_mut().get(&oid) {
            return parents.first().copied();
        }
        let hex = oid_hex(&oid);
        let source = self.source_for_oid(oid);
        if let Ok(commits) = source.provider.list_commits(&source.repo, &hex, 1, 1).await
            && let Some(first) = commits.first()
        {
            let parsed_parents: Vec<[u8; 20]> =
                first.parents.iter().filter_map(|p| parse_oid(p)).collect();
            let mut parents_map = self.commit_parents.borrow_mut();
            parents_map.put(oid, parsed_parents.clone());
            return parsed_parents.first().copied();
        }
        None
    }
}

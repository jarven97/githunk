use std::rc::Rc;

use githunk_plugin_api::{PluginSettingsScope, RemoteWebUrlProvider};
use githunk_plugin_forge_api::ForgeRegistry;

use crate::accounts::{load_forge_config, sync_custom_hosts_from_config};

/// [`RemoteWebUrlProvider`] implementation backed by [`ForgeRegistry`].
/// Resolves commit, branch, and tag browser URLs across all registered Forge
/// providers, including self-hosted / enterprise custom hosts from settings.
pub(crate) struct ForgeRemoteWebUrlService {
    registry: Rc<ForgeRegistry>,
    settings: PluginSettingsScope,
}

impl ForgeRemoteWebUrlService {
    pub(crate) fn new(registry: Rc<ForgeRegistry>, settings: PluginSettingsScope) -> Self {
        Self { registry, settings }
    }

    fn resolve_remote(
        &self,
        remote_url: &str,
    ) -> Option<(
        Rc<dyn githunk_plugin_forge_api::ForgeProvider>,
        githunk_plugin_forge_api::ForgeRepoRef,
    )> {
        let config = load_forge_config(&self.settings);
        sync_custom_hosts_from_config(&self.registry, &config);
        self.registry.resolve_remote(remote_url)
    }
}

impl RemoteWebUrlProvider for ForgeRemoteWebUrlService {
    fn commit_url(&self, remote_url: &str, oid_hex: &str) -> Option<String> {
        let (provider, repo) = self.resolve_remote(remote_url)?;
        Some(provider.commit_web_url(&repo, oid_hex))
    }

    fn branch_url(&self, remote_url: &str, branch: &str) -> Option<String> {
        let branch = branch.trim();
        if branch.is_empty() {
            return None;
        }
        let (provider, repo) = self.resolve_remote(remote_url)?;
        Some(provider.branch_web_url(&repo, branch))
    }

    fn tag_url(&self, remote_url: &str, tag: &str) -> Option<String> {
        let tag = tag.trim();
        if tag.is_empty() {
            return None;
        }
        let (provider, repo) = self.resolve_remote(remote_url)?;
        Some(provider.tag_web_url(&repo, tag))
    }
}

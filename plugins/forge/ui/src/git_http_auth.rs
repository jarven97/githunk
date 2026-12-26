use std::cell::Cell;
use std::rc::Rc;

use githunk_core::{EphemeralHttpAuth, is_https_remote_url};
use githunk_platform::AppHost;
use githunk_plugin_api::{
    CommitEmailMismatchHint, GitHttpAuthProvider, PluginSettingsScope, RemoteAccountBadge,
    ResolvedGitHttpAuth,
};
use githunk_plugin_forge_api::{AccountMatchReason, ForgeRegistry, resolve_account_for_repo};

use crate::accounts::{
    load_forge_config, read_account_token_from_host, repo_binding_key, save_forge_config,
    sync_custom_hosts_from_config,
};

pub(crate) struct ForgeGitHttpAuthService {
    registry: Rc<ForgeRegistry>,
    settings: PluginSettingsScope,
    auth_revision: Rc<Cell<u64>>,
}

impl ForgeGitHttpAuthService {
    pub(crate) fn new(
        registry: Rc<ForgeRegistry>,
        settings: PluginSettingsScope,
        auth_revision: Rc<Cell<u64>>,
    ) -> Self {
        Self {
            registry,
            settings,
            auth_revision,
        }
    }

    fn resolve_https_auth_inner(
        &self,
        url: &str,
        host: &dyn AppHost,
        require_explicit_binding: bool,
    ) -> Option<ResolvedGitHttpAuth> {
        if !is_https_remote_url(url) {
            return None;
        }
        let config = load_forge_config(&self.settings);
        sync_custom_hosts_from_config(&self.registry, &config);
        let (provider, repo_ref) = self.registry.resolve_remotes([("origin", url)])?;
        let binding_key = repo_binding_key(&repo_ref);
        let resolved = resolve_account_for_repo(&config, &repo_ref, &[binding_key.as_str()])?;
        let is_explicit_binding = resolved.reason == AccountMatchReason::ExplicitRepoBinding;
        if require_explicit_binding && !is_explicit_binding {
            return None;
        }
        if !resolved.account.is_active() {
            return None;
        }
        let token = read_account_token_from_host(
            host,
            provider.id(),
            &repo_ref.host,
            &resolved.account.id,
        )?;
        let auth = EphemeralHttpAuth::for_provider(provider.id(), token, Some(&repo_ref.host));
        Some(ResolvedGitHttpAuth {
            auth,
            account_id: resolved.account.id.clone(),
            account_login: resolved.account.login.clone(),
            provider_id: provider.id().to_owned(),
            host: repo_ref.host,
            binding_key,
            is_explicit_binding,
        })
    }
}

impl GitHttpAuthProvider for ForgeGitHttpAuthService {
    fn resolve_https_auth_for_clone(
        &self,
        url: &str,
        host: &dyn AppHost,
    ) -> Option<ResolvedGitHttpAuth> {
        self.resolve_https_auth_inner(url, host, false)
    }

    fn resolve_https_auth_for_bound_remote(
        &self,
        remote_url: &str,
        host: &dyn AppHost,
    ) -> Option<ResolvedGitHttpAuth> {
        self.resolve_https_auth_inner(remote_url, host, true)
    }

    fn mark_account_token_expired(&self, account_id: &str) {
        let mut config = load_forge_config(&self.settings);
        if config.mark_account_token_expired(account_id) {
            save_forge_config(&self.settings, &config);
            self.auth_revision
                .set(self.auth_revision.get().wrapping_add(1));
        }
    }

    fn unbind_repo(&self, binding_key: &str) {
        let mut config = load_forge_config(&self.settings);
        if config.bound_account_id(binding_key).is_some() {
            config.unbind_repo(binding_key);
            save_forge_config(&self.settings, &config);
            self.auth_revision
                .set(self.auth_revision.get().wrapping_add(1));
        }
    }

    fn resolve_remote_account_badge(&self, remote_url: &str) -> Option<RemoteAccountBadge> {
        let config = load_forge_config(&self.settings);
        sync_custom_hosts_from_config(&self.registry, &config);
        let (_, repo_ref) = self.registry.resolve_remotes([("origin", remote_url)])?;
        let binding_key = repo_binding_key(&repo_ref);
        let resolved = resolve_account_for_repo(&config, &repo_ref, &[binding_key.as_str()])?;
        Some(RemoteAccountBadge {
            account_login: resolved.account.login.clone(),
            is_explicit_binding: resolved.reason == AccountMatchReason::ExplicitRepoBinding,
            is_default: resolved.account.is_default,
            needs_attention: !resolved.account.is_active(),
        })
    }

    fn check_commit_email_mismatch(
        &self,
        remotes: &[(String, String)],
        local_git_email: &str,
    ) -> Option<CommitEmailMismatchHint> {
        let trimmed = local_git_email.trim();
        if trimmed.is_empty() {
            return None;
        }
        let config = load_forge_config(&self.settings);
        sync_custom_hosts_from_config(&self.registry, &config);
        for (_, url) in remotes {
            let Some((_, repo_ref)) = self.registry.resolve_remotes([("origin", url.as_str())])
            else {
                continue;
            };
            let binding_key = repo_binding_key(&repo_ref);
            let Some(resolved) =
                resolve_account_for_repo(&config, &repo_ref, &[binding_key.as_str()])
            else {
                continue;
            };
            if resolved.reason != AccountMatchReason::ExplicitRepoBinding {
                continue;
            }
            if resolved.account.emails.is_empty() {
                continue;
            }
            let matches_email = resolved
                .account
                .emails
                .iter()
                .any(|email| email.eq_ignore_ascii_case(trimmed));
            if !matches_email {
                return Some(CommitEmailMismatchHint {
                    account_login: resolved.account.login.clone(),
                    local_email: trimmed.to_owned(),
                });
            }
        }
        None
    }
}

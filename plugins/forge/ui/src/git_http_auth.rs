use std::cell::Cell;
use std::rc::Rc;

use githunk_core::{EphemeralHttpAuth, is_https_remote_url};
use githunk_platform::AppHost;
use githunk_plugin_api::{
    BlockedBoundRemoteAuth, BoundRemoteAuthResolution, CommitEmailMismatchHint,
    GitHttpAuthProvider, PluginSettingsScope, RemoteAccountBadge, ResolvedGitHttpAuth,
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
    ) -> BoundRemoteAuthResolution {
        if !is_https_remote_url(remote_url) {
            return BoundRemoteAuthResolution::UseSystemGit;
        }
        let config = load_forge_config(&self.settings);
        sync_custom_hosts_from_config(&self.registry, &config);
        let Some((provider, repo_ref)) = self.registry.resolve_remotes([("origin", remote_url)])
        else {
            return BoundRemoteAuthResolution::UseSystemGit;
        };
        let binding_key = repo_binding_key(&repo_ref);
        let Some(resolved) = resolve_account_for_repo(&config, &repo_ref, &[binding_key.as_str()])
        else {
            return BoundRemoteAuthResolution::UseSystemGit;
        };
        if resolved.reason != AccountMatchReason::ExplicitRepoBinding {
            return BoundRemoteAuthResolution::UseSystemGit;
        }
        if resolved.account.is_active()
            && let Some(token) = read_account_token_from_host(
                host,
                provider.id(),
                &repo_ref.host,
                &resolved.account.id,
            )
        {
            let auth = EphemeralHttpAuth::for_provider(provider.id(), token, Some(&repo_ref.host));
            return BoundRemoteAuthResolution::Inject(ResolvedGitHttpAuth {
                auth,
                account_id: resolved.account.id.clone(),
                account_login: resolved.account.login.clone(),
                provider_id: provider.id().to_owned(),
                host: repo_ref.host,
                binding_key,
                is_explicit_binding: true,
            });
        }
        BoundRemoteAuthResolution::Blocked(BlockedBoundRemoteAuth {
            account_id: resolved.account.id.clone(),
            account_login: resolved.account.login.clone(),
            provider_id: provider.id().to_owned(),
            host: repo_ref.host,
            binding_key,
        })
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

#[cfg(test)]
mod tests {
    use super::*;
    use githunk_plugin_api::PluginSettingsStore;
    use githunk_plugin_forge_api::{
        AccountAuthStatus, ForgeAccountRecord, ForgePluginConfig, OAuthTokenSet,
    };

    use crate::ForgePlugin;
    use crate::accounts::persist_account_token_to_host;
    use crate::tests::{DummyForgeProvider, MemorySecretHost};

    #[test]
    fn bound_remote_resolution_blocks_expired_signed_out_and_missing_token_without_blocking_ssh_or_unbound()
    {
        let host = MemorySecretHost::new();
        let provider = Rc::new(DummyForgeProvider::new());
        let mut registry = ForgeRegistry::new();
        registry.register(provider.clone());
        let registry = Rc::new(registry);
        let settings_store = Rc::new(PluginSettingsStore::default());
        let settings = settings_store.scoped(ForgePlugin::ID);
        let auth_revision = Rc::new(Cell::new(0u64));
        let service = ForgeGitHttpAuthService::new(registry, settings.clone(), auth_revision);

        let work_id = ForgeAccountRecord::make_id("dummy", "dummy.example", "work");
        let personal_id = ForgeAccountRecord::make_id("dummy", "dummy.example", "personal");
        let https_url = "https://dummy.example/org/repo.git";
        let ssh_url = "git@dummy.example:org/repo.git";
        let binding_key = "dummy:dummy.example/org/repo";

        let mut cfg = ForgePluginConfig::default();
        cfg.upsert_account(ForgeAccountRecord {
            id: personal_id.clone(),
            provider: "dummy".into(),
            host: "dummy.example".into(),
            login: "personal".into(),
            display_name: None,
            emails: Vec::new(),
            orgs: Vec::new(),
            is_default: true,
            auth_status: AccountAuthStatus::Active,
        });
        cfg.upsert_account(ForgeAccountRecord {
            id: work_id.clone(),
            provider: "dummy".into(),
            host: "dummy.example".into(),
            login: "work".into(),
            display_name: None,
            emails: Vec::new(),
            orgs: Vec::new(),
            is_default: false,
            auth_status: AccountAuthStatus::Active,
        });
        save_forge_config(&settings, &cfg);

        // Unbound HTTPS remote -> delegates to system Git / GCM.
        assert!(matches!(
            service.resolve_https_auth_for_bound_remote(https_url, &host),
            BoundRemoteAuthResolution::UseSystemGit
        ));

        // Explicitly bound HTTPS remote with Active status but missing Keychain token -> Blocked.
        cfg.bind_repo(binding_key, work_id.clone());
        save_forge_config(&settings, &cfg);
        assert!(matches!(
            service.resolve_https_auth_for_bound_remote(https_url, &host),
            BoundRemoteAuthResolution::Blocked(ref b)
                if b.account_id == work_id && b.binding_key == binding_key
        ));

        // Persist Keychain token -> Inject.
        persist_account_token_to_host(
            &host,
            provider.as_ref(),
            "dummy.example",
            &work_id,
            &OAuthTokenSet {
                access_token: "tok_work_active".into(),
                refresh_token: None,
                token_type: "bearer".into(),
                scope: None,
                expires_at_unix: None,
            },
        )
        .expect("persist work token");
        assert!(matches!(
            service.resolve_https_auth_for_bound_remote(https_url, &host),
            BoundRemoteAuthResolution::Inject(ref r)
                if r.account_id == work_id && r.auth.token == "tok_work_active"
        ));

        // Mark TokenExpired -> Blocked even though old token still exists in Keychain.
        assert!(cfg.mark_account_token_expired(&work_id));
        save_forge_config(&settings, &cfg);
        assert!(matches!(
            service.resolve_https_auth_for_bound_remote(https_url, &host),
            BoundRemoteAuthResolution::Blocked(ref b) if b.account_id == work_id
        ));

        // Mark SignedOut -> Blocked.
        assert!(cfg.sign_out_account(&work_id));
        save_forge_config(&settings, &cfg);
        assert!(matches!(
            service.resolve_https_auth_for_bound_remote(https_url, &host),
            BoundRemoteAuthResolution::Blocked(ref b) if b.account_id == work_id
        ));

        // SSH remote is never blocked even when repo is bound to a SignedOut account.
        assert!(matches!(
            service.resolve_https_auth_for_bound_remote(ssh_url, &host),
            BoundRemoteAuthResolution::UseSystemGit
        ));

        // Unbinding restores UseSystemGit (fallback to system GCM).
        service.unbind_repo(binding_key);
        assert!(matches!(
            service.resolve_https_auth_for_bound_remote(https_url, &host),
            BoundRemoteAuthResolution::UseSystemGit
        ));
    }
}

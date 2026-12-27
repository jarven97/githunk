use std::cell::Cell;
use std::rc::Rc;

use githunk_core::{EphemeralHttpAuth, is_https_remote_url};
use githunk_platform::AppHost;
use githunk_plugin_api::{
    BlockedBoundRemoteAuth, BlockedBoundRemoteAuthReason, BoundRemoteAuthResolution,
    CommitEmailMismatchHint, GitHttpAuthProvider, PluginSettingsScope, RemoteAccountBadge,
    ResolvedGitHttpAuth,
};
use githunk_plugin_forge_api::{
    AccountAuthStatus, AccountMatchReason, ForgeAccountRecord, ForgePluginConfig, ForgeProvider,
    ForgeRegistry, ForgeRepoRef, resolve_account_for_repo,
};

use crate::accounts::{
    load_forge_config, read_account_token_from_host, repo_binding_key, save_forge_config,
    sync_custom_hosts_from_config,
};

pub(crate) struct ForgeGitHttpAuthService {
    registry: Rc<ForgeRegistry>,
    settings: PluginSettingsScope,
    auth_revision: Rc<Cell<u64>>,
}

struct MatchedHttpsAccount {
    provider: Rc<dyn ForgeProvider>,
    repo_ref: ForgeRepoRef,
    binding_key: String,
    account: ForgeAccountRecord,
    reason: AccountMatchReason,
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

    fn load_synced_config(&self) -> ForgePluginConfig {
        let config = load_forge_config(&self.settings);
        sync_custom_hosts_from_config(&self.registry, &config);
        config
    }

    fn resolve_https_target_account(&self, url: &str) -> Option<MatchedHttpsAccount> {
        if !is_https_remote_url(url) {
            return None;
        }
        let config = self.load_synced_config();
        let (provider, repo_ref) = self.registry.resolve_remotes([("origin", url)])?;
        let binding_key = repo_binding_key(&repo_ref);
        let resolved = resolve_account_for_repo(&config, &repo_ref, &[binding_key.as_str()])?;
        Some(MatchedHttpsAccount {
            provider,
            repo_ref,
            binding_key,
            account: resolved.account.clone(),
            reason: resolved.reason,
        })
    }

    fn build_resolved_auth(
        matched: &MatchedHttpsAccount,
        token: String,
    ) -> ResolvedGitHttpAuth {
        let auth = EphemeralHttpAuth::new(matched.provider.http_git_username(), token)
            .with_allowed_host(&matched.repo_ref.host);
        ResolvedGitHttpAuth {
            auth,
            account_id: matched.account.id.clone(),
            account_login: matched.account.login.clone(),
            provider_id: matched.provider.id().to_owned(),
            host: matched.repo_ref.host.clone(),
            binding_key: matched.binding_key.clone(),
            is_explicit_binding: matched.reason == AccountMatchReason::ExplicitRepoBinding,
        }
    }

    fn badge_for_url(
        &self,
        config: &ForgePluginConfig,
        remote_url: &str,
    ) -> Option<RemoteAccountBadge> {
        let (_, repo_ref) = self.registry.resolve_remotes([("origin", remote_url)])?;
        let binding_key = repo_binding_key(&repo_ref);
        let resolved = resolve_account_for_repo(config, &repo_ref, &[binding_key.as_str()])?;
        Some(RemoteAccountBadge {
            account_login: resolved.account.login.clone(),
            is_explicit_binding: resolved.reason == AccountMatchReason::ExplicitRepoBinding,
            is_default: resolved.account.is_default,
            needs_attention: !resolved.account.is_active(),
        })
    }
}

impl GitHttpAuthProvider for ForgeGitHttpAuthService {
    fn auth_revision(&self) -> u64 {
        self.auth_revision.get()
    }

    fn manage_accounts_command_id(&self) -> Option<&'static str> {
        Some("forge.auth")
    }

    fn resolve_https_auth_for_clone(
        &self,
        url: &str,
        host: &dyn AppHost,
    ) -> Option<ResolvedGitHttpAuth> {
        let matched = self.resolve_https_target_account(url)?;
        if !matched.account.is_active() {
            return None;
        }
        let token = read_account_token_from_host(
            host,
            matched.provider.id(),
            &matched.repo_ref.host,
            &matched.account.id,
        )?;
        Some(Self::build_resolved_auth(&matched, token))
    }

    fn resolve_https_auth_for_bound_remote(
        &self,
        remote_url: &str,
        host: &dyn AppHost,
    ) -> BoundRemoteAuthResolution {
        let Some(matched) = self.resolve_https_target_account(remote_url) else {
            return BoundRemoteAuthResolution::UseSystemGit;
        };
        if matched.reason != AccountMatchReason::ExplicitRepoBinding {
            return BoundRemoteAuthResolution::UseSystemGit;
        }
        let block_reason = match matched.account.auth_status {
            AccountAuthStatus::TokenExpired => BlockedBoundRemoteAuthReason::TokenExpired,
            AccountAuthStatus::SignedOut => BlockedBoundRemoteAuthReason::SignedOut,
            AccountAuthStatus::Active => {
                if let Some(token) = read_account_token_from_host(
                    host,
                    matched.provider.id(),
                    &matched.repo_ref.host,
                    &matched.account.id,
                ) {
                    return BoundRemoteAuthResolution::Inject(Self::build_resolved_auth(
                        &matched, token,
                    ));
                }
                BlockedBoundRemoteAuthReason::MissingToken
            }
        };
        BoundRemoteAuthResolution::Blocked(BlockedBoundRemoteAuth {
            account_id: matched.account.id,
            account_login: matched.account.login,
            provider_id: matched.provider.id().to_owned(),
            host: matched.repo_ref.host,
            binding_key: matched.binding_key,
            reason: block_reason,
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
        let config = self.load_synced_config();
        self.badge_for_url(&config, remote_url)
    }

    fn resolve_remote_account_badges(
        &self,
        remote_urls: &[&str],
    ) -> Vec<Option<RemoteAccountBadge>> {
        if remote_urls.is_empty() {
            return Vec::new();
        }
        let config = self.load_synced_config();
        remote_urls
            .iter()
            .map(|url| self.badge_for_url(&config, url))
            .collect()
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
        let config = self.load_synced_config();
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

        assert_eq!(service.manage_accounts_command_id(), Some("forge.auth"));
        assert_eq!(service.auth_revision(), 0);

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

        // Explicitly bound HTTPS remote with Active status but missing Keychain token -> Blocked(MissingToken).
        cfg.bind_repo(binding_key, work_id.clone());
        save_forge_config(&settings, &cfg);
        assert!(matches!(
            service.resolve_https_auth_for_bound_remote(https_url, &host),
            BoundRemoteAuthResolution::Blocked(ref b)
                if b.account_id == work_id
                    && b.binding_key == binding_key
                    && b.reason == BlockedBoundRemoteAuthReason::MissingToken
        ));

        // Batched badge lookup resolves in one pass.
        let badges = service.resolve_remote_account_badges(&[https_url, "https://other.invalid/a/b"]);
        assert_eq!(badges.len(), 2);
        assert_eq!(
            badges[0].as_ref().map(|b| b.account_login.as_str()),
            Some("work")
        );
        assert!(badges[1].is_none());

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
                if r.account_id == work_id
                    && r.auth.username == "x-access-token"
                    && r.auth.token == "tok_work_active"
        ));

        // Mark TokenExpired -> Blocked(TokenExpired) even though old token still exists in Keychain.
        service.mark_account_token_expired(&work_id);
        assert_eq!(service.auth_revision(), 1);
        assert!(matches!(
            service.resolve_https_auth_for_bound_remote(https_url, &host),
            BoundRemoteAuthResolution::Blocked(ref b)
                if b.account_id == work_id
                    && b.reason == BlockedBoundRemoteAuthReason::TokenExpired
        ));

        // Mark SignedOut -> Blocked(SignedOut).
        let mut cfg = load_forge_config(&settings);
        assert!(cfg.sign_out_account(&work_id));
        save_forge_config(&settings, &cfg);
        assert!(matches!(
            service.resolve_https_auth_for_bound_remote(https_url, &host),
            BoundRemoteAuthResolution::Blocked(ref b)
                if b.account_id == work_id
                    && b.reason == BlockedBoundRemoteAuthReason::SignedOut
        ));

        // SSH remote is never blocked even when repo is bound to a SignedOut account.
        assert!(matches!(
            service.resolve_https_auth_for_bound_remote(ssh_url, &host),
            BoundRemoteAuthResolution::UseSystemGit
        ));

        // Unbinding bumps auth_revision and restores UseSystemGit (fallback to system GCM).
        service.unbind_repo(binding_key);
        assert_eq!(service.auth_revision(), 2);
        assert!(matches!(
            service.resolve_https_auth_for_bound_remote(https_url, &host),
            BoundRemoteAuthResolution::UseSystemGit
        ));
    }
}

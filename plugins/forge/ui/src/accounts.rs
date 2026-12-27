use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_api::{PluginSettingsRead, PluginSettingsScope};
use githunk_plugin_forge_api::{
    AccountAuthStatus, AccountMatchReason, CiState, ForgeAccountRecord, ForgeError, ForgeItemState,
    ForgePluginConfig, ForgeProvider, ForgeRegistry, ForgeRepoRef, OAuthTokenSet,
    resolve_account_for_repo, secret_key_for_account,
};

use crate::ForgePlugin;

pub(crate) fn default_host_for_provider(provider: &dyn ForgeProvider) -> String {
    let host = provider.default_host().trim();
    if !host.is_empty() {
        host.to_owned()
    } else {
        format!("{}.com", provider.id())
    }
}

pub(crate) fn state_badge_label(state: ForgeItemState, is_draft: bool) -> &'static str {
    if is_draft && state == ForgeItemState::Open {
        "Draft"
    } else {
        match state {
            ForgeItemState::Open => "Open",
            ForgeItemState::Closed => "Closed",
            ForgeItemState::Merged => "Merged",
        }
    }
}

pub(crate) fn ci_badge_label(ci: CiState) -> Option<&'static str> {
    match ci {
        CiState::Success => Some("CI: Pass"),
        CiState::Failure => Some("CI: Fail"),
        CiState::Pending => Some("CI: Pending"),
        CiState::Neutral => Some("CI: Neutral"),
        CiState::Unknown => None,
    }
}

pub(crate) fn is_auth_recoverable_error(err: &ForgeError) -> bool {
    matches!(
        err,
        ForgeError::RateLimited(_) | ForgeError::Unauthenticated(_) | ForgeError::Forbidden(_)
    )
}

pub(crate) fn is_access_denied_error(err: &ForgeError) -> bool {
    matches!(err, ForgeError::NotFound(_) | ForgeError::Forbidden(_))
}

pub(crate) fn repo_binding_key(repo: &ForgeRepoRef) -> String {
    format!("{}:{}/{}", repo.provider_id, repo.host, repo.full_name())
}

pub(crate) fn match_reason_label(reason: AccountMatchReason) -> String {
    match reason {
        AccountMatchReason::ExplicitRepoBinding => {
            rust_i18n::t!("forge.account.match_reason.explicit_binding").to_string()
        }
        AccountMatchReason::HostDefault => {
            rust_i18n::t!("forge.account.match_reason.host_default").to_string()
        }
    }
}

pub(crate) fn account_auth_status_label(status: AccountAuthStatus) -> Option<String> {
    match status {
        AccountAuthStatus::Active => None,
        AccountAuthStatus::SignedOut => {
            Some(rust_i18n::t!("forge.account.status.signed_out").to_string())
        }
        AccountAuthStatus::TokenExpired => {
            Some(rust_i18n::t!("forge.account.status.token_expired").to_string())
        }
    }
}

pub(crate) fn account_badge_label(
    reason: AccountMatchReason,
    status: AccountAuthStatus,
) -> String {
    account_auth_status_label(status).unwrap_or_else(|| match_reason_label(reason))
}

/// Loads persisted multi-account Forge configuration from a scoped Forge settings handle.
pub fn load_forge_config(settings: &impl PluginSettingsRead) -> ForgePluginConfig {
    settings
        .get(ForgePlugin::CONFIG_KEY)
        .and_then(|val| serde_json::from_value::<ForgePluginConfig>(val).ok())
        .unwrap_or_default()
}

/// Persists multi-account Forge configuration into a scoped Forge settings handle.
pub fn save_forge_config(settings: &PluginSettingsScope, config: &ForgePluginConfig) {
    if let Ok(val) = serde_json::to_value(config) {
        settings.set(ForgePlugin::CONFIG_KEY, val);
    }
}

/// Auto-registers any saved self-hosted / enterprise hosts from `config` into `registry`.
pub fn sync_custom_hosts_from_config(registry: &ForgeRegistry, config: &ForgePluginConfig) {
    for acc in &config.accounts {
        if let Some(provider) = registry.provider(&acc.provider) {
            provider.register_custom_host(&acc.host);
        }
    }
}

fn extract_access_token(raw: String) -> Option<String> {
    let access_token = serde_json::from_str::<OAuthTokenSet>(&raw)
        .map(|set| set.access_token)
        .unwrap_or(raw);
    let trimmed = access_token.trim().to_owned();
    (!trimmed.is_empty()).then_some(trimmed)
}

/// Reads an account's raw access token from the OS Keychain without mutating provider state.
pub fn read_account_token_from_host(
    host: &dyn githunk_platform::AppHost,
    provider_id: &str,
    host_name: &str,
    account_id: &str,
) -> Option<String> {
    let key = secret_key_for_account(provider_id, host_name, account_id);
    let raw = host.get_secret(&key).ok().flatten()?;
    extract_access_token(raw)
}

/// Restores a specific account's token from `host` into `provider`.
pub fn restore_account_token_from_host(
    host: &dyn githunk_platform::AppHost,
    provider: &dyn ForgeProvider,
    host_name: &str,
    account_id: Option<&str>,
) -> bool {
    if let Some(acc_id) = account_id
        && let Some(token) = read_account_token_from_host(host, provider.id(), host_name, acc_id)
    {
        provider.set_token(host_name, Some(token));
        return true;
    }
    provider.set_token(host_name, None);
    false
}

/// Ensures custom hosts and the bound/default account token are hydrated before
/// connecting a persisted Forge virtual repository. Does not clear an existing
/// in-memory token when no account resolves, so public repos do not clobber an
/// authenticated session on the same host.
pub(crate) fn prepare_forge_virtual_origin(
    origin: &githunk_core::RepoOrigin,
    registry: &ForgeRegistry,
    host: &dyn githunk_platform::AppHost,
    settings: &impl PluginSettingsRead,
) {
    let githunk_core::RepoOrigin::Virtual {
        provider_id,
        locator,
        ..
    } = origin
    else {
        return;
    };
    if provider_id != githunk_plugin_forge_vfs::FORGE_VIRTUAL_PROVIDER_ID {
        return;
    }
    let Some(repo_ref) = githunk_plugin_forge_vfs::parse_forge_virtual_locator(locator) else {
        return;
    };
    let config = load_forge_config(settings);
    sync_custom_hosts_from_config(registry, &config);
    let Some(provider) = registry.provider(&repo_ref.provider_id) else {
        return;
    };
    provider.register_custom_host(&repo_ref.host);
    let binding_key = repo_binding_key(&repo_ref);
    if let Some(resolved) =
        resolve_account_for_repo(&config, &repo_ref, &[binding_key.as_str()])
    {
        let account_id = resolved
            .account
            .is_active()
            .then_some(resolved.account.id.as_str());
        restore_account_token_from_host(host, provider.as_ref(), &repo_ref.host, account_id);
    }
}

/// Persists a per-account `OAuthTokenSet` to `host` and updates `provider`'s in-memory token.
pub fn persist_account_token_to_host(
    host: &dyn githunk_platform::AppHost,
    provider: &dyn ForgeProvider,
    host_name: &str,
    account_id: &str,
    token_set: &OAuthTokenSet,
) -> Result<(), String> {
    let key = secret_key_for_account(provider.id(), host_name, account_id);
    let serialized = serde_json::to_string(token_set)
        .map_err(|err| format!("failed to serialize token: {err}"))?;
    host.set_secret(&key, &serialized)
        .map_err(|err| err.to_string())?;
    provider.set_token(host_name, Some(token_set.access_token.clone()));
    Ok(())
}

/// Deletes a per-account persisted token from `host` and clears `provider`'s in-memory token.
pub fn clear_account_token_from_host(
    host: &dyn githunk_platform::AppHost,
    provider: &dyn ForgeProvider,
    host_name: &str,
    account_id: &str,
) -> Result<(), String> {
    let key = secret_key_for_account(provider.id(), host_name, account_id);
    host.delete_secret(&key).map_err(|err| err.to_string())?;
    provider.set_token(host_name, None);
    Ok(())
}

pub(crate) async fn finalize_account_authentication(
    host_api: Arc<dyn githunk_platform::AppHost>,
    provider: Rc<dyn ForgeProvider>,
    host: String,
    token_set: OAuthTokenSet,
    settings: PluginSettingsScope,
) -> Result<ForgeAccountRecord, String> {
    let normalized_host = host.trim().to_ascii_lowercase();
    provider.register_custom_host(&normalized_host);
    provider.set_token(&normalized_host, Some(token_set.access_token.clone()));

    let identity = provider.get_current_user(&normalized_host).await.ok();
    let login = identity
        .as_ref()
        .map(|i| i.login.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "account".to_owned());

    let account_id = ForgeAccountRecord::make_id(provider.id(), &normalized_host, &login);
    persist_account_token_to_host(
        host_api.as_ref(),
        provider.as_ref(),
        &normalized_host,
        &account_id,
        &token_set,
    )?;

    let mut config = load_forge_config(&settings);
    let existing_default = config
        .find_account(&account_id)
        .map(|a| a.is_default)
        .unwrap_or(false);
    let record = ForgeAccountRecord {
        id: account_id,
        provider: provider.id().to_owned(),
        host: normalized_host,
        login,
        display_name: identity.as_ref().and_then(|i| i.display_name.clone()),
        emails: identity
            .as_ref()
            .map(|i| i.emails.clone())
            .unwrap_or_default(),
        orgs: identity
            .as_ref()
            .map(|i| i.orgs.clone())
            .unwrap_or_default(),
        is_default: existing_default,
        auth_status: AccountAuthStatus::Active,
    };
    config.upsert_account(record.clone());
    save_forge_config(&settings, &config);
    Ok(record)
}

/// Updates an existing account's token in place without losing `is_default` or
/// any `repo_account_bindings`, restoring [`AccountAuthStatus::Active`].
pub(crate) async fn update_account_token_in_place(
    host_api: Arc<dyn githunk_platform::AppHost>,
    provider: Rc<dyn ForgeProvider>,
    account_id: String,
    host: String,
    token_set: OAuthTokenSet,
    settings: PluginSettingsScope,
) -> Result<ForgeAccountRecord, String> {
    let normalized_host = host.trim().to_ascii_lowercase();
    provider.register_custom_host(&normalized_host);
    provider.set_token(&normalized_host, Some(token_set.access_token.clone()));

    let identity = provider.get_current_user(&normalized_host).await.ok();
    persist_account_token_to_host(
        host_api.as_ref(),
        provider.as_ref(),
        &normalized_host,
        &account_id,
        &token_set,
    )?;

    let mut config = load_forge_config(&settings);
    let updated = if let Some(existing) = config.accounts.iter_mut().find(|a| a.id == account_id) {
        if let Some(id_info) = identity.as_ref() {
            if !id_info.login.trim().is_empty() {
                existing.login = id_info.login.trim().to_owned();
            }
            if id_info.display_name.is_some() {
                existing.display_name = id_info.display_name.clone();
            }
            if !id_info.emails.is_empty() {
                existing.emails = id_info.emails.clone();
            }
            if !id_info.orgs.is_empty() {
                existing.orgs = id_info.orgs.clone();
            }
        }
        existing.auth_status = AccountAuthStatus::Active;
        existing.clone()
    } else {
        let login = identity
            .as_ref()
            .map(|i| i.login.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "account".to_owned());
        let record = ForgeAccountRecord {
            id: account_id,
            provider: provider.id().to_owned(),
            host: normalized_host,
            login,
            display_name: identity.as_ref().and_then(|i| i.display_name.clone()),
            emails: identity
                .as_ref()
                .map(|i| i.emails.clone())
                .unwrap_or_default(),
            orgs: identity
                .as_ref()
                .map(|i| i.orgs.clone())
                .unwrap_or_default(),
            is_default: false,
            auth_status: AccountAuthStatus::Active,
        };
        config.upsert_account(record.clone());
        record
    };
    save_forge_config(&settings, &config);
    Ok(updated)
}

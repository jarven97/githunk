use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_api::PluginSettingsStore;
use githunk_plugin_forge_api::{
    AccountMatchReason, CiState, ForgeAccountRecord, ForgeError, ForgeItemState, ForgePluginConfig,
    ForgeProvider, ForgeRegistry, ForgeRepoRef, InlineReviewComment, OAuthTokenSet, ReviewDecision,
    SubmitReviewRequest, secret_key_for_account, secret_key_for_host,
};

use crate::ForgePlugin;

pub(crate) fn default_host_for_provider(provider_id: &str) -> String {
    match provider_id {
        "github" => "github.com".to_owned(),
        "gitlab" => "gitlab.com".to_owned(),
        other => format!("{other}.com"),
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

pub(crate) fn match_reason_label(reason: AccountMatchReason) -> &'static str {
    reason.label_zh()
}

pub(crate) fn parse_ssh_aliases_input(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in raw.split([',', ';', ' ', '\t', '\n']) {
        let trimmed = part.trim().to_ascii_lowercase();
        if !trimmed.is_empty() && !out.contains(&trimmed) {
            out.push(trimmed);
        }
    }
    out
}

/// Loads persisted multi-account Forge configuration from `PluginSettingsStore`.
pub fn load_forge_config(settings: &PluginSettingsStore) -> ForgePluginConfig {
    settings
        .get(ForgePlugin::ID, ForgePlugin::CONFIG_KEY)
        .and_then(|val| serde_json::from_value::<ForgePluginConfig>(val).ok())
        .unwrap_or_default()
}

/// Persists multi-account Forge configuration into `PluginSettingsStore`.
pub fn save_forge_config(settings: &PluginSettingsStore, config: &ForgePluginConfig) {
    if let Ok(val) = serde_json::to_value(config) {
        settings.set(ForgePlugin::ID, ForgePlugin::CONFIG_KEY, val);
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

/// Pure helper converting `review_ledger` comments into Forge inline review comments.
pub fn build_submit_review_request_from_comments(
    summary_body: String,
    decision: ReviewDecision,
    commit_id: Option<String>,
    comments: &[githunk_plugin_review_api::ReviewComment],
) -> SubmitReviewRequest {
    let inline_comments = comments
        .iter()
        .filter(|comment| !comment.resolved)
        .filter_map(|comment| {
            let line = comment.end_line.or(comment.start_line)?;
            if line == 0 || comment.path.trim().is_empty() || comment.body.trim().is_empty() {
                return None;
            }
            Some(InlineReviewComment {
                path: comment.path.clone(),
                line,
                body: format!("[{:?}] {}", comment.severity, comment.body.trim()),
            })
        })
        .collect();

    SubmitReviewRequest {
        decision,
        body: summary_body,
        commit_id,
        inline_comments,
    }
}

fn extract_access_token(raw: String) -> Option<String> {
    let access_token = serde_json::from_str::<OAuthTokenSet>(&raw)
        .map(|set| set.access_token)
        .unwrap_or(raw);
    let trimmed = access_token.trim().to_owned();
    (!trimmed.is_empty()).then_some(trimmed)
}

/// Restores a saved token from `host` into `provider` for `host_name` (legacy host key).
pub fn restore_token_from_host(
    host: &dyn githunk_platform::AppHost,
    provider: &dyn ForgeProvider,
    host_name: &str,
) -> bool {
    let key = secret_key_for_host(provider.id(), host_name);
    let Ok(Some(raw)) = host.get_secret(&key) else {
        return provider.has_token(host_name);
    };
    let Some(access_token) = extract_access_token(raw) else {
        return false;
    };
    provider.set_token(host_name, Some(access_token));
    true
}

/// Restores a specific account's token from `host` into `provider`, with optional
/// fallback to the legacy per-host Keychain entry.
pub fn restore_account_token_from_host(
    host: &dyn githunk_platform::AppHost,
    provider: &dyn ForgeProvider,
    host_name: &str,
    account_id: Option<&str>,
    fallback_legacy: bool,
) -> bool {
    if let Some(acc_id) = account_id {
        let key = secret_key_for_account(provider.id(), host_name, acc_id);
        if let Ok(Some(raw)) = host.get_secret(&key)
            && let Some(token) = extract_access_token(raw)
        {
            provider.set_token(host_name, Some(token));
            return true;
        }
        if !fallback_legacy {
            provider.set_token(host_name, None);
            return false;
        }
    }
    restore_token_from_host(host, provider, host_name)
}

/// Persists an `OAuthTokenSet` to `host` and updates `provider`'s in-memory token (legacy host key).
pub fn persist_token_set_to_host(
    host: &dyn githunk_platform::AppHost,
    provider: &dyn ForgeProvider,
    host_name: &str,
    token_set: &OAuthTokenSet,
) -> Result<(), String> {
    let key = secret_key_for_host(provider.id(), host_name);
    let serialized = serde_json::to_string(token_set)
        .map_err(|err| format!("failed to serialize token: {err}"))?;
    host.set_secret(&key, &serialized)
        .map_err(|err| err.to_string())?;
    provider.set_token(host_name, Some(token_set.access_token.clone()));
    Ok(())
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

/// Deletes a persisted token from `host` and clears `provider`'s in-memory token (legacy host key).
pub fn clear_token_from_host(
    host: &dyn githunk_platform::AppHost,
    provider: &dyn ForgeProvider,
    host_name: &str,
) -> Result<(), String> {
    let key = secret_key_for_host(provider.id(), host_name);
    host.delete_secret(&key).map_err(|err| err.to_string())?;
    provider.set_token(host_name, None);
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
    ssh_hosts: Vec<String>,
    settings: Rc<PluginSettingsStore>,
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
    let mut merged_ssh_hosts = config
        .find_account(&account_id)
        .map(|a| a.ssh_hosts.clone())
        .unwrap_or_default();
    for alias in ssh_hosts {
        if !merged_ssh_hosts.contains(&alias) {
            merged_ssh_hosts.push(alias);
        }
    }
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
        ssh_hosts: merged_ssh_hosts,
        is_default: existing_default,
    };
    config.upsert_account(record.clone());
    save_forge_config(&settings, &config);
    Ok(record)
}

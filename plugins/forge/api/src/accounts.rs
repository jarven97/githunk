use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::ForgeRepoRef;

/// Authenticated user identity fetched from a Forge provider (`GET /user`,
/// `/user/emails`, `/user/orgs`, or GitLab `/api/v4/user` + `/api/v4/groups`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeUserIdentity {
    pub login: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub emails: Vec<String>,
    #[serde(default)]
    pub orgs: Vec<String>,
}

/// Non-destructive authentication state for a persisted Forge account.
///
/// Signing out or encountering an expired/revoked token keeps the account
/// record and its `repo_account_bindings` intact so re-authenticating
/// immediately restores every repository binding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountAuthStatus {
    #[default]
    Active,
    SignedOut,
    TokenExpired,
}

impl AccountAuthStatus {
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Active)
    }
}

/// Non-secret metadata for a single connected Forge account persisted in
/// `settings.plugins["forge"]`. The access token itself lives strictly
/// in the OS Keychain under [`crate::secret_key_for_account`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeAccountRecord {
    pub id: String,
    pub provider: String,
    pub host: String,
    pub login: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub emails: Vec<String>,
    #[serde(default)]
    pub orgs: Vec<String>,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub auth_status: AccountAuthStatus,
}

impl ForgeAccountRecord {
    /// Builds a canonical stable account ID from `(provider, host, login)`.
    pub fn make_id(provider: &str, host: &str, login: &str) -> String {
        format!(
            "{}:{}:{}",
            provider.trim().to_ascii_lowercase(),
            host.trim().to_ascii_lowercase(),
            login.trim().to_ascii_lowercase()
        )
    }

    pub fn new(provider: &str, host: &str, login: &str) -> Self {
        let provider = provider.trim().to_ascii_lowercase();
        let host = host.trim().to_ascii_lowercase();
        let login = login.trim().to_owned();
        let id = Self::make_id(&provider, &host, &login);
        Self {
            id,
            provider,
            host,
            login,
            display_name: None,
            emails: Vec::new(),
            orgs: Vec::new(),
            is_default: false,
            auth_status: AccountAuthStatus::Active,
        }
    }

    pub fn matches_provider_host(&self, provider: &str, host: &str) -> bool {
        self.provider.eq_ignore_ascii_case(provider.trim())
            && self.host.eq_ignore_ascii_case(host.trim())
    }

    pub const fn is_active(&self) -> bool {
        self.auth_status.is_active()
    }
}

/// Persisted multi-account Forge plugin configuration stored in
/// `settings.plugins["forge"]["config"]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgePluginConfig {
    #[serde(default)]
    pub accounts: Vec<ForgeAccountRecord>,
    /// Maps a repository binding key (`provider:host/namespace/name` or remote
    /// binding key) to an explicit [`ForgeAccountRecord::id`].
    #[serde(default)]
    pub repo_account_bindings: BTreeMap<String, String>,
    /// Optional custom autolink rules (e.g. Jira `PROJ-\d+` -> URL template).
    #[serde(default)]
    pub autolink_rules: Vec<crate::AutolinkRule>,
}

impl ForgePluginConfig {
    /// Inserts or updates an account record. Automatically marks it as default
    /// if it is the first account for `(provider, host)`, and ensures at most
    /// one default account per `(provider, host)`.
    pub fn upsert_account(&mut self, mut record: ForgeAccountRecord) {
        record.provider = record.provider.trim().to_ascii_lowercase();
        record.host = record.host.trim().to_ascii_lowercase();
        if record.id.trim().is_empty() {
            record.id = ForgeAccountRecord::make_id(&record.provider, &record.host, &record.login);
        }
        record.emails = normalize_unique_lower(record.emails);
        record.orgs = normalize_unique_lower(record.orgs);

        let has_other_default = self.accounts.iter().any(|a| {
            a.id != record.id
                && a.matches_provider_host(&record.provider, &record.host)
                && a.is_default
        });

        if record.is_default {
            for acc in &mut self.accounts {
                if acc.id != record.id && acc.matches_provider_host(&record.provider, &record.host)
                {
                    acc.is_default = false;
                }
            }
        } else if !has_other_default {
            record.is_default = true;
        }

        if let Some(existing) = self.accounts.iter_mut().find(|a| a.id == record.id) {
            *existing = record;
        } else {
            self.accounts.push(record);
        }
    }

    /// Marks an account as signed out while preserving the account record and
    /// all `repo_account_bindings` pointing to it.
    pub fn sign_out_account(&mut self, account_id: &str) -> bool {
        let Some(acc) = self.accounts.iter_mut().find(|a| a.id == account_id) else {
            return false;
        };
        acc.auth_status = AccountAuthStatus::SignedOut;
        true
    }

    /// Marks an account's token as expired while preserving the account record
    /// and all `repo_account_bindings` pointing to it.
    pub fn mark_account_token_expired(&mut self, account_id: &str) -> bool {
        let Some(acc) = self.accounts.iter_mut().find(|a| a.id == account_id) else {
            return false;
        };
        acc.auth_status = AccountAuthStatus::TokenExpired;
        true
    }

    /// Restores an account's status to [`AccountAuthStatus::Active`] after
    /// re-authentication or in-place token update.
    pub fn mark_account_active(&mut self, account_id: &str) -> bool {
        let Some(acc) = self.accounts.iter_mut().find(|a| a.id == account_id) else {
            return false;
        };
        acc.auth_status = AccountAuthStatus::Active;
        true
    }

    /// Permanently removes an account by ID, removes stale repo bindings
    /// pointing to it, and promotes another account on the same `(provider, host)`
    /// to default if the removed account was default.
    pub fn remove_account(&mut self, account_id: &str) -> Option<ForgeAccountRecord> {
        let pos = self.accounts.iter().position(|a| a.id == account_id)?;
        let removed = self.accounts.remove(pos);
        self.repo_account_bindings
            .retain(|_, bound_id| bound_id != account_id);

        if removed.is_default
            && let Some(next) = self
                .accounts
                .iter_mut()
                .find(|a| a.matches_provider_host(&removed.provider, &removed.host))
        {
            next.is_default = true;
        }
        Some(removed)
    }

    /// Marks `account_id` as the default account for its `(provider, host)`.
    pub fn set_default_account(&mut self, account_id: &str) -> bool {
        let Some((provider, host)) = self
            .accounts
            .iter()
            .find(|a| a.id == account_id)
            .map(|a| (a.provider.clone(), a.host.clone()))
        else {
            return false;
        };
        for acc in &mut self.accounts {
            if acc.matches_provider_host(&provider, &host) {
                acc.is_default = acc.id == account_id;
            }
        }
        true
    }

    pub fn accounts_for_host(&self, provider: &str, host: &str) -> Vec<&ForgeAccountRecord> {
        self.accounts
            .iter()
            .filter(|a| a.matches_provider_host(provider, host))
            .collect()
    }

    pub fn find_account(&self, account_id: &str) -> Option<&ForgeAccountRecord> {
        self.accounts.iter().find(|a| a.id == account_id)
    }

    pub fn bound_account_id(&self, repo_key: &str) -> Option<&str> {
        self.repo_account_bindings.get(repo_key).map(String::as_str)
    }

    pub fn bind_repo(&mut self, repo_key: impl Into<String>, account_id: impl Into<String>) {
        let key = repo_key.into();
        if !key.trim().is_empty() {
            self.repo_account_bindings.insert(key, account_id.into());
        }
    }

    pub fn unbind_repo(&mut self, repo_key: &str) {
        self.repo_account_bindings.remove(repo_key);
    }
}

/// Which tier in the 2-tier deterministic resolver selected the active account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountMatchReason {
    /// Tier 1: Explicit per-repository binding selected by the user.
    ExplicitRepoBinding,
    /// Tier 2: Host default account (or first account on that host).
    HostDefault,
}

impl AccountMatchReason {
    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::ExplicitRepoBinding => "已绑定",
            Self::HostDefault => "默认",
        }
    }

    pub const fn label_en(self) -> &'static str {
        match self {
            Self::ExplicitRepoBinding => "Bound",
            Self::HostDefault => "Default",
        }
    }

    pub const fn label(self, is_zh: bool) -> &'static str {
        if is_zh {
            self.label_zh()
        } else {
            self.label_en()
        }
    }
}

/// Result of resolving which Forge account should authenticate requests for a repo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedForgeAccount<'a> {
    pub account: &'a ForgeAccountRecord,
    pub reason: AccountMatchReason,
}

/// 2-tier deterministic account resolver for a matched repository:
/// 1. Explicit per-repo binding (`repo_account_bindings`)
/// 2. Host default account (`is_default == true`, else first account for `(provider, host)`)
///
/// Accounts in [`AccountAuthStatus::SignedOut`] or [`AccountAuthStatus::TokenExpired`]
/// state remain resolvable when explicitly bound so bindings are never silently
/// dropped or switched to another account.
pub fn resolve_account_for_repo<'a>(
    config: &'a ForgePluginConfig,
    repo: &ForgeRepoRef,
    repo_binding_keys: &[&str],
) -> Option<ResolvedForgeAccount<'a>> {
    let candidates = config.accounts_for_host(&repo.provider_id, &repo.host);
    if candidates.is_empty() {
        return None;
    }

    // Tier 1: Explicit repo binding.
    for key in repo_binding_keys {
        if let Some(bound_id) = config.repo_account_bindings.get(*key)
            && let Some(acc) = candidates.iter().copied().find(|a| a.id == *bound_id)
        {
            return Some(ResolvedForgeAccount {
                account: acc,
                reason: AccountMatchReason::ExplicitRepoBinding,
            });
        }
    }

    // Tier 2: Host default account (fallback to first candidate).
    let default_acc = candidates
        .iter()
        .copied()
        .find(|a| a.is_default)
        .or_else(|| candidates.first().copied())?;
    Some(ResolvedForgeAccount {
        account: default_acc,
        reason: AccountMatchReason::HostDefault,
    })
}

/// Returns `true` when `account`'s login or org memberships match `repo`'s
/// namespace (or top-level GitLab group). Used strictly as a UI picker sort
/// hint — never for silent background account switching.
pub fn account_matches_owner_or_org(account: &ForgeAccountRecord, repo: &ForgeRepoRef) -> bool {
    let namespace = repo.namespace.trim();
    if namespace.is_empty() {
        return false;
    }
    let top_group = namespace.split('/').next().unwrap_or(namespace);
    account.login.eq_ignore_ascii_case(namespace)
        || account.login.eq_ignore_ascii_case(top_group)
        || account
            .orgs
            .iter()
            .any(|org| org.eq_ignore_ascii_case(namespace) || org.eq_ignore_ascii_case(top_group))
}

/// Orders candidate accounts for the UI account switcher dropdown so accounts
/// matching the repository's owner/org appear first, while keeping relative
/// order stable for non-matching accounts.
pub fn sort_accounts_for_repo_picker<'a>(
    accounts: &[&'a ForgeAccountRecord],
    repo: &ForgeRepoRef,
) -> Vec<&'a ForgeAccountRecord> {
    let mut matching = Vec::new();
    let mut rest = Vec::new();
    for &acc in accounts {
        if account_matches_owner_or_org(acc, repo) {
            matching.push(acc);
        } else {
            rest.push(acc);
        }
    }
    matching.extend(rest);
    matching
}

/// Lightweight, zero-subprocess reader for `[user] email = ...` from a
/// repository's `.git/config` (falling back to `~/.gitconfig`).
/// Used only for optional non-blocking commit author email mismatch hints.
pub fn read_git_user_email(worktree_path: &Path, home_dir: Option<&Path>) -> Option<String> {
    #[cfg(not(target_family = "wasm"))]
    {
        let git_entry = worktree_path.join(".git");
        let repo_config = if git_entry.is_dir() {
            Some(git_entry.join("config"))
        } else if git_entry.is_file() {
            // Linked worktree / submodule: `.git` file contains `gitdir: <path>`.
            std::fs::read_to_string(&git_entry).ok().and_then(|txt| {
                txt.lines()
                    .find_map(|l| l.trim().strip_prefix("gitdir:"))
                    .map(|p| {
                        let p = Path::new(p.trim());
                        if p.is_absolute() {
                            p.join("config")
                        } else {
                            worktree_path.join(p).join("config")
                        }
                    })
            })
        } else {
            None
        };

        if let Some(cfg_path) = repo_config
            && let Ok(content) = std::fs::read_to_string(cfg_path)
            && let Some(email) = parse_git_config_user_email(&content)
        {
            return Some(email);
        }

        if let Some(home) = home_dir {
            let global_cfg = home.join(".gitconfig");
            if let Ok(content) = std::fs::read_to_string(global_cfg)
                && let Some(email) = parse_git_config_user_email(&content)
            {
                return Some(email);
            }
        }
        None
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = (worktree_path, home_dir);
        None
    }
}

/// Extracts `email = ...` inside a `[user]` section of a Git config file.
pub fn parse_git_config_user_email(content: &str) -> Option<String> {
    let mut in_user_section = false;
    let mut found: Option<String> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let header = &line[1..line.len() - 1].trim();
            in_user_section = header.eq_ignore_ascii_case("user");
            continue;
        }
        if in_user_section
            && let Some((key, val)) = line.split_once('=')
            && key.trim().eq_ignore_ascii_case("email")
        {
            let clean = val
                .split(['#', ';'])
                .next()
                .unwrap_or("")
                .trim()
                .trim_matches('"')
                .trim();
            if !clean.is_empty() {
                found = Some(clean.to_owned());
            }
        }
    }
    found
}

fn normalize_unique_lower(items: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        let trimmed = item.trim().to_ascii_lowercase();
        if !trimmed.is_empty() && !out.contains(&trimmed) {
            out.push(trimmed);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_repo(provider: &str, host: &str, namespace: &str, name: &str) -> ForgeRepoRef {
        ForgeRepoRef {
            provider_id: provider.into(),
            host: host.into(),
            namespace: namespace.into(),
            name: name.into(),
        }
    }

    fn sample_config() -> ForgePluginConfig {
        let mut cfg = ForgePluginConfig::default();

        let mut personal = ForgeAccountRecord::new("github", "gh.example", "jarven97");
        personal.emails = vec!["jarven@personal.example".into()];
        personal.orgs = vec!["jarven-labs".into()];
        personal.is_default = true;
        cfg.upsert_account(personal);

        let mut work = ForgeAccountRecord::new("github", "gh.example", "jarven-corp");
        work.emails = vec!["jarven@company.example".into()];
        work.orgs = vec!["acme-corp".into()];
        cfg.upsert_account(work);

        cfg
    }

    #[test]
    fn two_tier_account_resolver_prefers_explicit_binding_then_host_default() {
        let mut cfg = sample_config();
        let repo_acme = sample_repo("github", "gh.example", "acme-corp", "backend");

        // Unbound repo resolves to host default even though `jarven-corp` owns `acme-corp`.
        let r_default = resolve_account_for_repo(&cfg, &repo_acme, &[]).unwrap();
        assert_eq!(r_default.account.login, "jarven97");
        assert_eq!(r_default.reason, AccountMatchReason::HostDefault);

        // Explicit binding overrides host default.
        let work_id = ForgeAccountRecord::make_id("github", "gh.example", "jarven-corp");
        let bind_key = "github:gh.example/acme-corp/backend";
        cfg.bind_repo(bind_key, work_id);
        let r_bound = resolve_account_for_repo(&cfg, &repo_acme, &[bind_key]).unwrap();
        assert_eq!(r_bound.account.login, "jarven-corp");
        assert_eq!(r_bound.reason, AccountMatchReason::ExplicitRepoBinding);

        // Unbinding falls back cleanly to host default.
        cfg.unbind_repo(bind_key);
        let r_after_unbind = resolve_account_for_repo(&cfg, &repo_acme, &[bind_key]).unwrap();
        assert_eq!(r_after_unbind.account.login, "jarven97");
        assert_eq!(r_after_unbind.reason, AccountMatchReason::HostDefault);
    }

    #[test]
    fn resolver_falls_back_to_first_candidate_when_no_default_flag_is_set() {
        let mut cfg = ForgePluginConfig::default();
        let first = ForgeAccountRecord::new("github", "gh.example", "alice");
        let second = ForgeAccountRecord::new("github", "gh.example", "bob");
        cfg.accounts.push(first);
        cfg.accounts.push(second);

        let repo = sample_repo("github", "gh.example", "org", "repo");
        let resolved = resolve_account_for_repo(&cfg, &repo, &[]).unwrap();
        assert_eq!(resolved.account.login, "alice");
        assert_eq!(resolved.reason, AccountMatchReason::HostDefault);
    }

    #[test]
    fn multi_remote_different_providers_resolve_independently() {
        let mut cfg = sample_config();
        let gl_acc = ForgeAccountRecord::new("gitlab", "gl.example", "jarven-gl");
        cfg.upsert_account(gl_acc);

        let gh_repo = sample_repo("github", "gh.example", "acme-corp", "app");
        let gl_repo = sample_repo("gitlab", "gl.example", "team/sub", "app");
        let gh_key = "github:gh.example/acme-corp/app";
        let gl_key = "gitlab:gl.example/team/sub/app";
        cfg.bind_repo(
            gh_key,
            ForgeAccountRecord::make_id("github", "gh.example", "jarven-corp"),
        );

        let gh_res = resolve_account_for_repo(&cfg, &gh_repo, &[gh_key]).unwrap();
        let gl_res = resolve_account_for_repo(&cfg, &gl_repo, &[gl_key]).unwrap();

        assert_eq!(gh_res.account.login, "jarven-corp");
        assert_eq!(gh_res.reason, AccountMatchReason::ExplicitRepoBinding);
        assert_eq!(gl_res.account.login, "jarven-gl");
        assert_eq!(gl_res.reason, AccountMatchReason::HostDefault);
    }

    #[test]
    fn non_destructive_sign_out_and_expired_status_preserve_bindings() {
        let mut cfg = sample_config();
        let work_id = ForgeAccountRecord::make_id("github", "gh.example", "jarven-corp");
        let repo = sample_repo("github", "gh.example", "acme-corp", "backend");
        let bind_key = "github:gh.example/acme-corp/backend";
        cfg.bind_repo(bind_key, work_id.clone());

        assert!(cfg.sign_out_account(&work_id));
        let signed_out = resolve_account_for_repo(&cfg, &repo, &[bind_key]).unwrap();
        assert_eq!(signed_out.account.id, work_id);
        assert_eq!(signed_out.account.auth_status, AccountAuthStatus::SignedOut);
        assert_eq!(signed_out.reason, AccountMatchReason::ExplicitRepoBinding);

        assert!(cfg.mark_account_token_expired(&work_id));
        let expired = resolve_account_for_repo(&cfg, &repo, &[bind_key]).unwrap();
        assert_eq!(expired.account.auth_status, AccountAuthStatus::TokenExpired);

        assert!(cfg.mark_account_active(&work_id));
        let restored = resolve_account_for_repo(&cfg, &repo, &[bind_key]).unwrap();
        assert_eq!(restored.account.auth_status, AccountAuthStatus::Active);
    }

    #[test]
    fn picker_sort_prioritizes_owner_or_org_without_changing_default_resolution() {
        let cfg = sample_config();
        let repo = sample_repo("github", "gh.example", "acme-corp", "backend");

        // Background resolution still returns host default (`jarven97`).
        let resolved = resolve_account_for_repo(&cfg, &repo, &[]).unwrap();
        assert_eq!(resolved.account.login, "jarven97");

        // UI picker sorts matching org account (`jarven-corp`) first.
        let candidates = cfg.accounts_for_host("github", "gh.example");
        let sorted = sort_accounts_for_repo_picker(&candidates, &repo);
        assert_eq!(sorted[0].login, "jarven-corp");
        assert_eq!(sorted[1].login, "jarven97");
    }

    #[test]
    fn git_config_email_parser_reads_user_section_only() {
        let cfg = r#"
[core]
    repositoryformatversion = 0
[user]
    name = Jarven
    email = "jarven@company.example"
[remote "origin"]
    url = git@gh.example:acme/app.git
"#;
        assert_eq!(
            parse_git_config_user_email(cfg).as_deref(),
            Some("jarven@company.example")
        );
    }

    #[test]
    fn config_upsert_remove_and_default_promotion() {
        let mut cfg = sample_config();
        let personal_id = ForgeAccountRecord::make_id("github", "gh.example", "jarven97");
        let work_id = ForgeAccountRecord::make_id("github", "gh.example", "jarven-corp");

        cfg.bind_repo("/repo/a", personal_id.clone());
        assert!(cfg.set_default_account(&work_id));
        assert!(!cfg.find_account(&personal_id).unwrap().is_default);
        assert!(cfg.find_account(&work_id).unwrap().is_default);

        // Removing the default promotes the remaining account on the same host.
        cfg.remove_account(&work_id);
        assert!(cfg.find_account(&personal_id).unwrap().is_default);
        assert_eq!(cfg.repo_account_bindings.get("/repo/a"), Some(&personal_id));

        // Removing the bound account cleans up its repo bindings.
        cfg.remove_account(&personal_id);
        assert!(cfg.repo_account_bindings.is_empty());
    }

    #[test]
    fn multi_remote_cross_provider_isolation_and_no_default_fallback() {
        let mut cfg = ForgePluginConfig::default();
        let gh_a = ForgeAccountRecord::make_id("github", "gh.example", "alice");
        let gh_b = ForgeAccountRecord::make_id("github", "gh.example", "bob");
        let gl_a = ForgeAccountRecord::make_id("gitlab", "gl.example", "carol");
        cfg.accounts.push(ForgeAccountRecord {
            id: gh_a.clone(),
            provider: "github".into(),
            host: "gh.example".into(),
            login: "alice".into(),
            display_name: None,
            emails: Vec::new(),
            orgs: Vec::new(),
            is_default: false,
            auth_status: AccountAuthStatus::Active,
        });
        cfg.accounts.push(ForgeAccountRecord {
            id: gh_b.clone(),
            provider: "github".into(),
            host: "gh.example".into(),
            login: "bob".into(),
            display_name: None,
            emails: Vec::new(),
            orgs: Vec::new(),
            is_default: false,
            auth_status: AccountAuthStatus::Active,
        });
        cfg.accounts.push(ForgeAccountRecord {
            id: gl_a.clone(),
            provider: "gitlab".into(),
            host: "gl.example".into(),
            login: "carol".into(),
            display_name: None,
            emails: Vec::new(),
            orgs: Vec::new(),
            is_default: true,
            auth_status: AccountAuthStatus::Active,
        });

        let gh_repo = sample_repo("github", "gh.example", "upstream-org", "app");
        let gl_repo = sample_repo("gitlab", "gl.example", "corp-group", "app");
        let gh_key = format!(
            "{}:{}/{}",
            gh_repo.provider_id,
            gh_repo.host,
            gh_repo.full_name()
        );
        let gl_key = format!(
            "{}:{}/{}",
            gl_repo.provider_id,
            gl_repo.host,
            gl_repo.full_name()
        );

        // No default set on gh.example -> falls back to first account (`alice`).
        let resolved_no_default =
            resolve_account_for_repo(&cfg, &gh_repo, &[gh_key.as_str()]).unwrap();
        assert_eq!(resolved_no_default.account.id, gh_a);
        assert_eq!(resolved_no_default.reason, AccountMatchReason::HostDefault);

        // Binding GitHub upstream to `bob` does not affect GitLab origin (`carol`).
        cfg.bind_repo(gh_key.clone(), gh_b.clone());
        let resolved_gh = resolve_account_for_repo(&cfg, &gh_repo, &[gh_key.as_str()]).unwrap();
        let resolved_gl = resolve_account_for_repo(&cfg, &gl_repo, &[gl_key.as_str()]).unwrap();
        assert_eq!(resolved_gh.account.id, gh_b);
        assert_eq!(resolved_gh.reason, AccountMatchReason::ExplicitRepoBinding);
        assert_eq!(resolved_gl.account.id, gl_a);
        assert_eq!(resolved_gl.reason, AccountMatchReason::HostDefault);

        // Unbinding GitHub upstream falls back cleanly to host default (`alice`).
        cfg.unbind_repo(&gh_key);
        assert!(cfg.bound_account_id(&gh_key).is_none());
        let after_unbind = resolve_account_for_repo(&cfg, &gh_repo, &[gh_key.as_str()]).unwrap();
        assert_eq!(after_unbind.account.id, gh_a);
        assert_eq!(after_unbind.reason, AccountMatchReason::HostDefault);
    }
}

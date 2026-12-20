use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{ForgeRepoRef, parse_git_remote_url};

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
    pub ssh_hosts: Vec<String>,
    #[serde(default)]
    pub is_default: bool,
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
            ssh_hosts: Vec::new(),
            is_default: false,
        }
    }

    pub fn matches_provider_host(&self, provider: &str, host: &str) -> bool {
        self.provider.eq_ignore_ascii_case(provider.trim())
            && self.host.eq_ignore_ascii_case(host.trim())
    }
}

/// Persisted multi-account Forge plugin configuration stored in
/// `settings.plugins["forge"]["config"]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgePluginConfig {
    #[serde(default)]
    pub accounts: Vec<ForgeAccountRecord>,
    /// Maps a repository binding key (worktree path or canonical slug) to an
    /// explicit [`ForgeAccountRecord::id`].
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
        record.ssh_hosts = normalize_unique_lower(record.ssh_hosts);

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
            // Preserve existing SSH host aliases if the updated record omitted them.
            if record.ssh_hosts.is_empty() && !existing.ssh_hosts.is_empty() {
                record.ssh_hosts = existing.ssh_hosts.clone();
            }
            *existing = record;
        } else {
            self.accounts.push(record);
        }
    }

    /// Removes an account by ID, removes stale repo bindings pointing to it,
    /// and promotes another account on the same `(provider, host)` to default
    /// if the removed account was default.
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

/// Which tier in the 5-tier resolver selected the active account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountMatchReason {
    /// Tier 1: Explicit per-repository binding selected by the user.
    ExplicitRepoBinding,
    /// Tier 2: Remote URL SSH `Host` alias matched `account.ssh_hosts`.
    SshHostAlias,
    /// Tier 3: Repository owner/namespace matched `account.login` or `account.orgs`.
    OwnerOrOrg,
    /// Tier 4: Repository's local Git `user.email` matched `account.emails`.
    LocalGitEmail,
    /// Tier 5: Host default account (or first account on that host).
    HostDefault,
}

impl AccountMatchReason {
    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::ExplicitRepoBinding => "仓库绑定",
            Self::SshHostAlias => "SSH 别名",
            Self::OwnerOrOrg => "Owner/Org 匹配",
            Self::LocalGitEmail => "Git 邮箱匹配",
            Self::HostDefault => "默认账号",
        }
    }

    pub const fn label_en(self) -> &'static str {
        match self {
            Self::ExplicitRepoBinding => "Repo Binding",
            Self::SshHostAlias => "SSH Alias",
            Self::OwnerOrOrg => "Owner/Org Match",
            Self::LocalGitEmail => "Git Email Match",
            Self::HostDefault => "Default Account",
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

/// 5-tier deterministic account resolver for a matched repository:
/// 1. Explicit per-repo binding (`repo_account_bindings`)
/// 2. SSH `Host` alias match (`remote_ssh_alias` in `account.ssh_hosts`)
/// 3. Owner / Org match (`repo.namespace` or top-level group == `login` or in `orgs`)
/// 4. Local Git `user.email` match (`local_git_email` in `account.emails`)
/// 5. Host default account (`is_default == true`, else first account for `(provider, host)`)
pub fn resolve_account_for_repo<'a>(
    config: &'a ForgePluginConfig,
    repo: &ForgeRepoRef,
    repo_binding_keys: &[&str],
    remote_ssh_alias: Option<&str>,
    local_git_email: Option<&str>,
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

    // Tier 2: SSH Host alias match.
    if let Some(alias) = remote_ssh_alias.map(str::trim).filter(|s| !s.is_empty())
        && let Some(acc) = candidates
            .iter()
            .copied()
            .find(|a| a.ssh_hosts.iter().any(|h| h.eq_ignore_ascii_case(alias)))
    {
        return Some(ResolvedForgeAccount {
            account: acc,
            reason: AccountMatchReason::SshHostAlias,
        });
    }

    // Tier 3: Owner / Org match (full namespace or top-level group for GitLab subgroups).
    let namespace = repo.namespace.trim();
    let top_group = namespace.split('/').next().unwrap_or(namespace);
    if !namespace.is_empty()
        && let Some(acc) = candidates.iter().copied().find(|a| {
            a.login.eq_ignore_ascii_case(namespace)
                || a.login.eq_ignore_ascii_case(top_group)
                || a.orgs.iter().any(|org| {
                    org.eq_ignore_ascii_case(namespace) || org.eq_ignore_ascii_case(top_group)
                })
        })
    {
        return Some(ResolvedForgeAccount {
            account: acc,
            reason: AccountMatchReason::OwnerOrOrg,
        });
    }

    // Tier 4: Local Git `user.email` match.
    if let Some(email) = local_git_email.map(str::trim).filter(|s| !s.is_empty())
        && let Some(acc) = candidates
            .iter()
            .copied()
            .find(|a| a.emails.iter().any(|e| e.eq_ignore_ascii_case(email)))
    {
        return Some(ResolvedForgeAccount {
            account: acc,
            reason: AccountMatchReason::LocalGitEmail,
        });
    }

    // Tier 5: Host default account (fallback to first candidate).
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

/// Parses `~/.ssh/config` `Host <alias>` -> `HostName <real_host>` mappings.
/// Ignores comments, wildcard patterns (`*`, `?`), and negated entries (`!`).
pub fn parse_ssh_config_aliases(content: &str) -> BTreeMap<String, String> {
    let mut aliases = BTreeMap::new();
    let mut current_hosts: Vec<String> = Vec::new();

    for raw_line in content.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else {
            continue;
        };
        if key.eq_ignore_ascii_case("host") {
            current_hosts = parts
                .filter(|token| {
                    !token.starts_with('!') && !token.contains('*') && !token.contains('?')
                })
                .map(|token| token.to_ascii_lowercase())
                .collect();
        } else if key.eq_ignore_ascii_case("hostname")
            && let Some(hostname) = parts.next()
        {
            let real_host = hostname.trim().to_ascii_lowercase();
            if !real_host.is_empty() {
                for alias in &current_hosts {
                    if alias != &real_host {
                        aliases
                            .entry(alias.clone())
                            .or_insert_with(|| real_host.clone());
                    }
                }
            }
        }
    }

    aliases
}

/// Loads `~/.ssh/config` aliases if readable on non-WASM targets.
pub fn load_user_ssh_config_aliases(home_dir: Option<&Path>) -> BTreeMap<String, String> {
    #[cfg(not(target_family = "wasm"))]
    {
        let Some(home) = home_dir else {
            return BTreeMap::new();
        };
        let path = home.join(".ssh").join("config");
        let Ok(content) = std::fs::read_to_string(path) else {
            return BTreeMap::new();
        };
        parse_ssh_config_aliases(&content)
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = home_dir;
        BTreeMap::new()
    }
}

/// If `remote_url` uses a host present in `aliases`, rewrites the URL to use
/// the real `HostName` and returns `(rewritten_url, Some(original_alias))`.
pub fn rewrite_remote_with_ssh_aliases(
    remote_url: &str,
    aliases: &BTreeMap<String, String>,
) -> (String, Option<String>) {
    let Some(parsed) = parse_git_remote_url(remote_url) else {
        return (remote_url.to_owned(), None);
    };
    let Some(real_host) = aliases.get(&parsed.host) else {
        return (remote_url.to_owned(), None);
    };
    let rewritten = format!("git@{real_host}:{}/{}.git", parsed.namespace, parsed.name);
    (rewritten, Some(parsed.host))
}

/// Lightweight, zero-subprocess reader for `[user] email = ...` from a
/// repository's `.git/config` (falling back to `~/.gitconfig`).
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

    fn sample_repo(namespace: &str, name: &str) -> ForgeRepoRef {
        ForgeRepoRef {
            provider_id: "github".into(),
            host: "github.com".into(),
            namespace: namespace.into(),
            name: name.into(),
        }
    }

    fn sample_config() -> ForgePluginConfig {
        let mut cfg = ForgePluginConfig::default();

        let mut personal = ForgeAccountRecord::new("github", "github.com", "jarven97");
        personal.emails = vec!["jarven@personal.dev".into()];
        personal.orgs = vec!["jarven-labs".into()];
        personal.ssh_hosts = vec!["github-personal".into()];
        personal.is_default = true;
        cfg.upsert_account(personal);

        let mut work = ForgeAccountRecord::new("github", "github.com", "jarven-corp");
        work.emails = vec!["jarven@company.com".into()];
        work.orgs = vec!["acme-corp".into()];
        work.ssh_hosts = vec!["github-work".into()];
        cfg.upsert_account(work);

        cfg
    }

    #[test]
    fn five_tier_account_resolver_respects_priority_chain() {
        let mut cfg = sample_config();
        let repo_acme = sample_repo("acme-corp", "backend");
        let repo_other = sample_repo("random-oss", "tool");

        // Tier 5: Host default when nothing else matches.
        let r5 = resolve_account_for_repo(&cfg, &repo_other, &[], None, None).unwrap();
        assert_eq!(r5.account.login, "jarven97");
        assert_eq!(r5.reason, AccountMatchReason::HostDefault);

        // Tier 4: Local git user.email beats host default.
        let r4 = resolve_account_for_repo(&cfg, &repo_other, &[], None, Some("jarven@company.com"))
            .unwrap();
        assert_eq!(r4.account.login, "jarven-corp");
        assert_eq!(r4.reason, AccountMatchReason::LocalGitEmail);

        // Tier 3: Owner/Org match beats local email.
        let r3 = resolve_account_for_repo(&cfg, &repo_acme, &[], None, Some("jarven@personal.dev"))
            .unwrap();
        assert_eq!(r3.account.login, "jarven-corp");
        assert_eq!(r3.reason, AccountMatchReason::OwnerOrOrg);

        // Tier 2: SSH Host alias beats Owner/Org.
        let r2 = resolve_account_for_repo(
            &cfg,
            &repo_acme,
            &[],
            Some("github-personal"),
            Some("jarven@company.com"),
        )
        .unwrap();
        assert_eq!(r2.account.login, "jarven97");
        assert_eq!(r2.reason, AccountMatchReason::SshHostAlias);

        // Tier 1: Explicit repo binding beats everything.
        cfg.bind_repo(
            "/work/acme-backend",
            ForgeAccountRecord::make_id("github", "github.com", "jarven-corp"),
        );
        let r1 = resolve_account_for_repo(
            &cfg,
            &repo_acme,
            &["/work/acme-backend"],
            Some("github-personal"),
            Some("jarven@personal.dev"),
        )
        .unwrap();
        assert_eq!(r1.account.login, "jarven-corp");
        assert_eq!(r1.reason, AccountMatchReason::ExplicitRepoBinding);
    }

    #[test]
    fn ssh_config_parser_and_remote_rewriter_resolve_aliases() {
        let ssh_cfg = r#"
# Personal GitHub
Host github-personal gh-me
    HostName github.com
    User git

Host github-work
    HostName github.com
    IdentityFile ~/.ssh/id_work

Host *
    AddKeysToAgent yes
"#;
        let aliases = parse_ssh_config_aliases(ssh_cfg);
        assert_eq!(
            aliases.get("github-personal").map(String::as_str),
            Some("github.com")
        );
        assert_eq!(aliases.get("gh-me").map(String::as_str), Some("github.com"));
        assert_eq!(
            aliases.get("github-work").map(String::as_str),
            Some("github.com")
        );
        assert!(!aliases.contains_key("*"));

        let (rewritten, alias) =
            rewrite_remote_with_ssh_aliases("git@github-work:acme-corp/app.git", &aliases);
        assert_eq!(rewritten, "git@github.com:acme-corp/app.git");
        assert_eq!(alias.as_deref(), Some("github-work"));

        let (unchanged, no_alias) =
            rewrite_remote_with_ssh_aliases("git@github.com:jarven97/githunk.git", &aliases);
        assert_eq!(unchanged, "git@github.com:jarven97/githunk.git");
        assert_eq!(no_alias, None);
    }

    #[test]
    fn git_config_email_parser_reads_user_section_only() {
        let cfg = r#"
[core]
    repositoryformatversion = 0
[user]
    name = Jarven
    email = "jarven@company.com"
[remote "origin"]
    url = git@github.com:acme/app.git
"#;
        assert_eq!(
            parse_git_config_user_email(cfg).as_deref(),
            Some("jarven@company.com")
        );
    }

    #[test]
    fn config_upsert_remove_and_default_promotion() {
        let mut cfg = sample_config();
        let personal_id = ForgeAccountRecord::make_id("github", "github.com", "jarven97");
        let work_id = ForgeAccountRecord::make_id("github", "github.com", "jarven-corp");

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
}

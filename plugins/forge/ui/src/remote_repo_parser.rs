use std::collections::BTreeMap;
use std::rc::Rc;

use githunk_plugin_forge_api::{
    ForgeProvider, ForgeRegistry, ForgeRepoRef, ForgeRepositorySummary, parse_git_remote_url,
};
use rust_i18n::t;

use crate::accounts::default_host_for_provider;

/// Parses a user-entered remote repository URL or `owner/repo` slug (including
/// nested GitLab groups) into a resolved [`ForgeProvider`] and [`ForgeRepoRef`].
#[allow(clippy::type_complexity)]
pub fn parse_remote_repo_input(
    registry: &ForgeRegistry,
    raw_input: &str,
    selected_provider_id: &str,
    host_override: Option<&str>,
    ssh_aliases: &BTreeMap<String, String>,
) -> Result<(Rc<dyn ForgeProvider>, ForgeRepoRef, Option<String>), String> {
    let trimmed = raw_input.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return Err(t!("forge.remote_repo.invalid_input").to_string());
    }

    if trimmed.contains(':') {
        if let Some(resolved) = registry
            .resolve_remotes_with_ssh_aliases(std::iter::once(("origin", trimmed)), ssh_aliases)
        {
            return Ok(resolved);
        }
        let Some(parsed) = parse_git_remote_url(trimmed) else {
            return Err(t!("forge.remote_repo.invalid_input").to_string());
        };
        let raw_host = parsed.host.to_ascii_lowercase();
        let (resolved_host, matched_alias) = match ssh_aliases.get(&raw_host) {
            Some(actual) => (actual.to_ascii_lowercase(), Some(raw_host)),
            None => (raw_host, None),
        };
        if parsed.namespace.is_empty() || parsed.name.is_empty() {
            return Err(t!("forge.remote_repo.invalid_input").to_string());
        }
        let Some(provider) = registry.provider(selected_provider_id) else {
            return Err(t!("forge.remote_repo.unsupported_provider").to_string());
        };
        provider.register_custom_host(&resolved_host);
        return Ok((
            Rc::clone(&provider),
            ForgeRepoRef {
                provider_id: provider.id().to_owned(),
                host: resolved_host,
                namespace: parsed.namespace,
                name: parsed.name,
            },
            matched_alias,
        ));
    }

    let clean = trimmed.trim_matches('/').trim_end_matches(".git");
    if let Some((first, rest)) = clean.split_once('/')
        && first.contains('.')
        && rest.contains('/')
    {
        let seg_host = first.to_ascii_lowercase();
        let synthetic = format!("https:{}{}/{seg_host}/{rest}", '/', '/');
        if let Some(resolved) = registry.resolve_remotes_with_ssh_aliases(
            std::iter::once(("origin", synthetic.as_str())),
            ssh_aliases,
        ) {
            return Ok(resolved);
        }
        let Some((namespace, name)) = rest.rsplit_once('/') else {
            return Err(t!("forge.remote_repo.invalid_input").to_string());
        };
        if namespace.is_empty() || name.is_empty() {
            return Err(t!("forge.remote_repo.invalid_input").to_string());
        }
        let Some(provider) = registry.provider(selected_provider_id) else {
            return Err(t!("forge.remote_repo.unsupported_provider").to_string());
        };
        provider.register_custom_host(&seg_host);
        return Ok((
            Rc::clone(&provider),
            ForgeRepoRef {
                provider_id: provider.id().to_owned(),
                host: seg_host,
                namespace: namespace.to_owned(),
                name: name.to_owned(),
            },
            None,
        ));
    }

    let Some((namespace, name)) = clean.rsplit_once('/') else {
        return Err(t!("forge.remote_repo.invalid_input").to_string());
    };
    if namespace.is_empty() || name.is_empty() {
        return Err(t!("forge.remote_repo.invalid_input").to_string());
    }
    let Some(provider) = registry.provider(selected_provider_id) else {
        return Err(t!("forge.remote_repo.unsupported_provider").to_string());
    };
    let host = host_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| default_host_for_provider(provider.id()));
    provider.register_custom_host(&host);
    Ok((
        Rc::clone(&provider),
        ForgeRepoRef {
            provider_id: provider.id().to_owned(),
            host,
            namespace: namespace.to_owned(),
            name: name.to_owned(),
        },
        None,
    ))
}

/// Strictly parses a URL-like command-palette query (HTTPS, HTTP, SSH, SCP
/// `git@host:owner/repo`, or `<host>/owner/repo`) against registered Forge
/// providers and SSH aliases. Strips common GitHub/GitLab web sub-paths
/// (`/tree/...`, `/blob/...`, `/pull/...`, `/issues/...`, `/-/...`, query,
/// fragment) so pasting any repository page URL works directly.
#[allow(clippy::type_complexity)]
pub fn parse_remote_repo_url_query(
    registry: &ForgeRegistry,
    raw_query: &str,
    ssh_aliases: &BTreeMap<String, String>,
) -> Option<(Rc<dyn ForgeProvider>, ForgeRepoRef, Option<String>)> {
    let trimmed = raw_query.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return None;
    }

    let lower = trimmed.to_ascii_lowercase();
    let is_scheme_url = lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("ssh://");
    let is_scp_url = trimmed.starts_with("git@") && trimmed.contains(':');
    let is_host_path = !is_scheme_url
        && !is_scp_url
        && !trimmed.contains(':')
        && trimmed
            .trim_matches('/')
            .split_once('/')
            .is_some_and(|(host, rest)| host.contains('.') && rest.contains('/'));

    if !is_scheme_url && !is_scp_url && !is_host_path {
        return None;
    }

    let mut candidate = if is_host_path {
        format!("https://{}", trimmed.trim_matches('/'))
    } else {
        trimmed.to_owned()
    };

    if !is_scp_url {
        if let Some(idx) = candidate.find(['?', '#']) {
            candidate.truncate(idx);
        }
        // Strip GitLab's `/-/...` web sub-path separator while preserving nested groups.
        if let Some(idx) = candidate.find("/-/") {
            candidate.truncate(idx);
        }
        candidate = candidate.trim_end_matches('/').to_owned();
    }

    if let Some(resolved) = registry.resolve_remotes_with_ssh_aliases(
        std::iter::once(("origin", candidate.as_str())),
        ssh_aliases,
    ) {
        return Some(resolved);
    }

    // For web URLs with GitHub-style sub-paths (e.g. `/tree/main`, `/pull/12`,
    // `/issues/5`, `/blob/main/README.md`), trim to the first two path segments
    // (`owner/repo`) and retry resolution.
    if (lower.starts_with("https://") || lower.starts_with("http://") || is_host_path)
        && let Some(scheme_end) = candidate.find("://")
    {
        let after_scheme = &candidate[scheme_end + 3..];
        let mut parts = after_scheme.split('/').filter(|s| !s.is_empty());
        let host = parts.next()?;
        let owner = parts.next()?;
        let repo = parts.next()?;
        let rest = parts.next();
        if rest.is_some() {
            let trimmed_repo = format!("{}://{host}/{owner}/{repo}", &candidate[..scheme_end]);
            if let Some(resolved) = registry.resolve_remotes_with_ssh_aliases(
                std::iter::once(("origin", trimmed_repo.as_str())),
                ssh_aliases,
            ) {
                return Some(resolved);
            }
        }
    }

    None
}

/// Filters repositories belonging to the selected account by the current URL /
/// search input text (matching full name, web URL, or description).
pub fn filter_user_repositories<'a>(
    repos: &'a [ForgeRepositorySummary],
    raw_query: &str,
) -> Vec<&'a ForgeRepositorySummary> {
    let query = raw_query.trim().to_ascii_lowercase();
    if query.is_empty() {
        return repos.iter().collect();
    }
    repos
        .iter()
        .filter(|item| {
            let full = item.repo.full_name().to_ascii_lowercase();
            let web = item.web_url.to_ascii_lowercase();
            let desc = item
                .description
                .as_deref()
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            full.contains(&query) || web.contains(&query) || desc.contains(&query)
        })
        .collect()
}

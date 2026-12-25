use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_api::{
    AuthorIdentityNotifyCallback, AuthorIdentityProvider, PluginSettingsScope,
    ResolvedAuthorIdentity,
};
use githunk_plugin_forge_api::{ForgeProvider, ForgeRegistry, ForgeRepoRef, ForgeUser};
use gpui_kit::{App, RenderImage};

use crate::accounts::load_forge_config;
use crate::sidebar::forge_user_profile_url;

const MAX_REPO_AUTHOR_CACHE: usize = 16;
#[cfg(not(target_family = "wasm"))]
const MAX_AVATAR_RENDER_CACHE: usize = 192;

#[derive(Default)]
struct RepoAuthorIndex {
    by_oid: HashMap<String, ForgeUser>,
    by_email: HashMap<String, ForgeUser>,
}

#[derive(Default)]
struct ForgeAuthorIdentityInner {
    repo_indexes: HashMap<String, RepoAuthorIndex>,
    repo_in_flight: HashSet<String>,
    repo_failed: HashSet<String>,
    #[cfg(not(target_family = "wasm"))]
    avatar_cache: Option<lru::LruCache<String, Option<Arc<RenderImage>>>>,
    #[cfg(not(target_family = "wasm"))]
    avatar_in_flight: HashSet<String>,
    listener: Option<AuthorIdentityNotifyCallback>,
    notify_scheduled: bool,
}

impl ForgeAuthorIdentityInner {
    #[cfg(not(target_family = "wasm"))]
    fn avatar_cache_mut(&mut self) -> &mut lru::LruCache<String, Option<Arc<RenderImage>>> {
        self.avatar_cache.get_or_insert_with(|| {
            lru::LruCache::new(
                std::num::NonZeroUsize::new(MAX_AVATAR_RENDER_CACHE).expect("nonzero cap"),
            )
        })
    }

    #[cfg(not(target_family = "wasm"))]
    fn peek_avatar(&mut self, url: &str) -> Option<Option<Arc<RenderImage>>> {
        self.avatar_cache_mut().get(url).cloned()
    }
}

/// Parses GitHub noreply commit emails (`12345+login@users.noreply.github.com`
/// or `login@users.noreply.github.com`) into a GitHub login without any network call.
pub(crate) fn parse_github_noreply_login(email: &str) -> Option<String> {
    let trimmed = email.trim();
    let (local, domain) = trimmed.split_once('@')?;
    if !domain.to_ascii_lowercase().starts_with("users.noreply.") {
        return None;
    }
    let login = match local.split_once('+') {
        Some((_, user)) => user,
        None => local,
    }
    .trim();
    if login.is_empty()
        || !login
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '[' | ']'))
    {
        return None;
    }
    Some(login.to_owned())
}

fn build_github_avatar_url(host: &str, login: &str) -> String {
    let host = host.trim().trim_end_matches('/');
    format!("https://{host}/{login}.png?size=64")
}

fn schedule_notify_inner(inner_rc: &Rc<RefCell<ForgeAuthorIdentityInner>>, cx: &App) {
    let listener = {
        let mut inner = inner_rc.borrow_mut();
        if inner.notify_scheduled {
            return;
        }
        let Some(listener) = inner.listener.clone() else {
            return;
        };
        inner.notify_scheduled = true;
        listener
    };
    let notify_done = Rc::clone(inner_rc);
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(std::time::Duration::from_millis(80))
            .await;
        let _ = cx.update(|cx| {
            notify_done.borrow_mut().notify_scheduled = false;
            listener(cx);
        });
    })
    .detach();
}

/// Resolves local Git commit authors to GitHub/GitLab logins, profile URLs, and
/// decoded circular avatar images via non-blocking background caches.
pub(crate) struct ForgeAuthorIdentityService {
    registry: Rc<ForgeRegistry>,
    ssh_aliases: Rc<BTreeMap<String, String>>,
    settings: PluginSettingsScope,
    inner: Rc<RefCell<ForgeAuthorIdentityInner>>,
}

impl ForgeAuthorIdentityService {
    pub(crate) fn new(
        registry: Rc<ForgeRegistry>,
        ssh_aliases: Rc<BTreeMap<String, String>>,
        settings: PluginSettingsScope,
    ) -> Self {
        Self {
            registry,
            ssh_aliases,
            settings,
            inner: Rc::new(RefCell::new(ForgeAuthorIdentityInner::default())),
        }
    }

    fn match_repo(
        &self,
        remotes: &[(String, String)],
    ) -> Option<(Rc<dyn ForgeProvider>, ForgeRepoRef)> {
        let mut fallback = None;
        for (name, url) in remotes {
            if let Some((provider, repo_ref, _)) = self
                .registry
                .resolve_remote_with_ssh_aliases(url, &self.ssh_aliases)
            {
                if name == "origin" {
                    return Some((provider, repo_ref));
                }
                if fallback.is_none() {
                    fallback = Some((provider, repo_ref));
                }
            }
        }
        fallback
    }

    fn ensure_repo_authors_loaded(
        &self,
        provider: &Rc<dyn ForgeProvider>,
        repo: &ForgeRepoRef,
        cx: &App,
    ) {
        let key = format!("{}:{}:{}", provider.id(), repo.host, repo.full_name());
        {
            let mut inner = self.inner.borrow_mut();
            if inner.repo_indexes.contains_key(&key)
                || inner.repo_in_flight.contains(&key)
                || inner.repo_failed.contains(&key)
            {
                return;
            }
            inner.repo_in_flight.insert(key.clone());
        }
        let provider = Rc::clone(provider);
        let repo = repo.clone();
        let inner_rc = Rc::clone(&self.inner);
        let listener_notify = self.inner.clone();
        cx.spawn(async move |cx| {
            let res = provider.list_recent_commit_authors(&repo).await;
            let _ = cx.update(|cx| {
                let mut changed = false;
                {
                    let mut inner = inner_rc.borrow_mut();
                    inner.repo_in_flight.remove(&key);
                    match res {
                        Ok(hints) => {
                            let mut index = RepoAuthorIndex::default();
                            for hint in hints {
                                if !hint.sha.is_empty() {
                                    index
                                        .by_oid
                                        .insert(hint.sha.to_ascii_lowercase(), hint.user.clone());
                                }
                                let email = hint.email.trim().to_ascii_lowercase();
                                if !email.is_empty() {
                                    index.by_email.entry(email).or_insert(hint.user);
                                }
                            }
                            if inner.repo_indexes.len() >= MAX_REPO_AUTHOR_CACHE
                                && let Some(first) = inner.repo_indexes.keys().next().cloned()
                            {
                                inner.repo_indexes.remove(&first);
                            }
                            changed = !index.by_oid.is_empty() || !index.by_email.is_empty();
                            inner.repo_indexes.insert(key, index);
                        }
                        Err(_) => {
                            inner.repo_failed.insert(key);
                        }
                    }
                }
                if changed {
                    schedule_notify_inner(&listener_notify, cx);
                }
            });
        })
        .detach();
    }

    #[cfg(not(target_family = "wasm"))]
    fn resolve_or_fetch_avatar(&self, url: &str, cx: &App) -> Option<Arc<RenderImage>> {
        let trimmed = url.trim();
        if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
            return None;
        }
        {
            let mut inner = self.inner.borrow_mut();
            if let Some(cached) = inner.peek_avatar(trimmed) {
                return cached;
            }
            if !inner.avatar_in_flight.insert(trimmed.to_owned()) {
                return None;
            }
        }
        let url_owned = trimmed.to_owned();
        let inner_rc = Rc::clone(&self.inner);
        let svg_renderer = cx.svg_renderer();
        let notify = self.inner.clone();
        cx.spawn(async move |cx| {
            let url_bg = url_owned.clone();
            let decoded = cx
                .background_executor()
                .spawn(async move {
                    let bytes =
                        githunk_plugin_forge_api::http::fetch_binary_via_curl(&url_bg, 8, 524_288)
                            .ok()?;
                    let fmt = crate::sidebar::detect_image_format(&bytes)?;
                    gpui_kit::Image::from_bytes(fmt, bytes)
                        .to_image_data(svg_renderer)
                        .ok()
                })
                .await;
            let _ = cx.update(|cx| {
                let loaded = decoded.is_some();
                {
                    let mut inner = inner_rc.borrow_mut();
                    inner.avatar_in_flight.remove(&url_owned);
                    inner.avatar_cache_mut().put(url_owned, decoded);
                }
                if loaded {
                    schedule_notify_inner(&notify, cx);
                }
            });
        })
        .detach();
        None
    }

    #[cfg(target_family = "wasm")]
    fn resolve_or_fetch_avatar(&self, _url: &str, _cx: &App) -> Option<Arc<RenderImage>> {
        None
    }
}

impl AuthorIdentityProvider for ForgeAuthorIdentityService {
    fn resolve_commit_author(
        &self,
        remotes: &[(String, String)],
        oid: [u8; 20],
        _author_name: &str,
        author_email: &str,
        cx: &App,
    ) -> Option<ResolvedAuthorIdentity> {
        if remotes.is_empty() {
            return None;
        }
        let (provider, repo) = self.match_repo(remotes)?;
        let is_github = provider.id().eq_ignore_ascii_case("github");
        let email_lower = author_email.trim().to_ascii_lowercase();
        let oid_hex = githunk_core::oid_hex(&oid);

        let mut matched_user: Option<ForgeUser> = None;

        // 1. Check connected Forge accounts for exact email match (zero network).
        if !email_lower.is_empty() {
            let cfg = load_forge_config(&self.settings);
            if let Some(acc) = cfg.accounts.iter().find(|a| {
                a.provider.eq_ignore_ascii_case(provider.id())
                    && a.host.eq_ignore_ascii_case(&repo.host)
                    && a.emails
                        .iter()
                        .any(|e| e.eq_ignore_ascii_case(&email_lower))
            }) {
                let avatar_url = is_github.then(|| build_github_avatar_url(&repo.host, &acc.login));
                matched_user = Some(ForgeUser {
                    login: acc.login.clone(),
                    display_name: acc.display_name.clone(),
                    avatar_url,
                });
            }
        }

        // 2. Check cached remote repo commit author mapping (both GitHub and GitLab).
        let needs_repo_lookup = matched_user.as_ref().is_none_or(|u| u.avatar_url.is_none());
        if needs_repo_lookup {
            let key = format!("{}:{}:{}", provider.id(), repo.host, repo.full_name());
            if let Some(index) = self.inner.borrow().repo_indexes.get(&key) {
                let indexed_user = index.by_oid.get(&oid_hex).or_else(|| {
                    (!email_lower.is_empty())
                        .then(|| index.by_email.get(&email_lower))
                        .flatten()
                });
                if let Some(found) = indexed_user {
                    if let Some(existing) = matched_user.as_mut() {
                        if existing.avatar_url.is_none() {
                            existing.avatar_url = found.avatar_url.clone();
                        }
                    } else {
                        matched_user = Some(found.clone());
                    }
                }
            } else {
                self.ensure_repo_authors_loaded(&provider, &repo, cx);
            }
        }

        // 3. Parse GitHub noreply email immediately (zero network for login/profile).
        if matched_user.is_none()
            && is_github
            && let Some(login) = parse_github_noreply_login(author_email)
        {
            matched_user = Some(ForgeUser {
                avatar_url: Some(build_github_avatar_url(&repo.host, &login)),
                login,
                display_name: None,
            });
        }

        let user = matched_user?;
        let profile_url = forge_user_profile_url(&repo, &user.login);
        let avatar_url = user
            .avatar_url
            .clone()
            .or_else(|| is_github.then(|| build_github_avatar_url(&repo.host, &user.login)));
        let avatar = avatar_url
            .as_deref()
            .and_then(|url| self.resolve_or_fetch_avatar(url, cx));

        Some(ResolvedAuthorIdentity {
            login: user.login,
            display_name: user.display_name,
            profile_url,
            avatar,
        })
    }

    fn set_update_listener(&self, listener: Option<AuthorIdentityNotifyCallback>) {
        self.inner.borrow_mut().listener = listener;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_github_noreply_login_extracts_numeric_and_plain_forms() {
        assert_eq!(
            parse_github_noreply_login("123456+octocat@users.noreply.github.com").as_deref(),
            Some("octocat")
        );
        assert_eq!(
            parse_github_noreply_login("jarven97@users.noreply.github.com").as_deref(),
            Some("jarven97")
        );
        assert_eq!(
            parse_github_noreply_login("42+dev@users.noreply.ghe.example.com").as_deref(),
            Some("dev")
        );
        assert!(parse_github_noreply_login("alice@example.com").is_none());
        assert!(parse_github_noreply_login("@users.noreply.github.com").is_none());
    }
}

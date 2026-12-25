use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use githunk_core::workspace::WorkspaceColor;
use githunk_plugin_api::{
    ActivationPolicy, ActivePluginRegistrar, ActiveRepoInfo, CommandMarker, CommandProvider,
    CommandSpec, LocalizedText, OriginExtension, PluginContext, PluginError, PluginManifest,
    PluginReadContext, PluginRegistrar, PluginSettingsRead, PluginSettingsView, TextDecoration,
    TextDecorator, UiItemContribution, UiSlot, ViewContribution, ViewSlot, WorkbenchEvent,
    WorkbenchPlugin,
};
use githunk_plugin_forge_api::{
    AutolinkSpan, ForgeContextProvider, ForgePluginConfig, ForgeProvider, ForgeRegistry,
    ForgeRepoRef, ForgeRepositorySummary, load_user_ssh_config_aliases, parse_autolinks,
};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::{App, Entity, Window};
use rust_i18n::t;

rust_i18n::i18n!("locales", fallback = "en");

#[cfg(test)]
pub(crate) struct LocaleTestGuard(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

#[cfg(test)]
impl Drop for LocaleTestGuard {
    fn drop(&mut self) {
        rust_i18n::set_locale("en");
    }
}

#[cfg(test)]
pub(crate) fn lock_locale_for_test() -> LocaleTestGuard {
    static LOCALE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    LocaleTestGuard(guard)
}

pub mod accounts;
mod auth_dialog;
mod author_identity;
mod commands;
pub mod pr_review;
pub mod remote_repo_dialog;
mod remote_repo_parser;
mod review_dialog;
mod sidebar;
use commands::{build_forge_commands, has_active_forge_target};
#[cfg(test)]
mod tests;

pub use accounts::{
    clear_account_token_from_host, load_forge_config, persist_account_token_to_host,
    restore_account_token_from_host, save_forge_config, sync_custom_hosts_from_config,
};
pub use githunk_plugin_forge_api as api;
pub use githunk_plugin_forge_api::ForgeContextKey;
pub use githunk_plugin_forge_vfs as vfs;
pub use remote_repo_dialog::{
    filter_user_repositories, parse_remote_repo_input, parse_remote_repo_url_query,
};

use auth_dialog::open_forge_auth_dialog;
use remote_repo_dialog::{open_forge_remote_repo_dialog, open_forge_remote_repo_direct};
use sidebar::{ForgeSidebarMode, ForgeSidebarPanelView, render_or_create_sidebar_view};

pub const GITHUB_ICON_PATH: &str = "icons/github.svg";
pub const GITLAB_ICON_PATH: &str = "icons/gitlab.svg";

pub(crate) type AccountReposCache = Rc<RefCell<HashMap<String, Vec<ForgeRepositorySummary>>>>;

pub(crate) fn provider_icon_path(provider_id: &str) -> Option<&'static str> {
    match provider_id {
        "github" => Some(GITHUB_ICON_PATH),
        "gitlab" => Some(GITLAB_ICON_PATH),
        _ => None,
    }
}

/// Unified Forge plugin (GitHub / GitLab OAuth, inline Pull Requests / Merge
/// Requests & Issues sidebar views, Keychain persistence, Review Ledger
/// submission, clone-less remote repositories, and `#123` / `!45` autolinks).
pub struct ForgePlugin {
    registry: Rc<ForgeRegistry>,
    auth_revision: Rc<Cell<u64>>,
    ssh_aliases: Rc<BTreeMap<String, String>>,
    selected_remote_by_worktree: Rc<RefCell<HashMap<PathBuf, String>>>,
    account_repos_cache: AccountReposCache,
    pr_sidebar_view: Rc<RefCell<Option<Entity<ForgeSidebarPanelView>>>>,
    issues_sidebar_view: Rc<RefCell<Option<Entity<ForgeSidebarPanelView>>>>,
}

impl Default for ForgePlugin {
    fn default() -> Self {
        Self::new()
    }
}

pub struct ForgeAuthCommand;
impl CommandMarker for ForgeAuthCommand {
    const ID: &'static str = "forge.auth";
}

pub struct ForgeOpenGitHubRepoCommand;
impl CommandMarker for ForgeOpenGitHubRepoCommand {
    const ID: &'static str = "forge.open_github_repo";
}

pub struct ForgeOpenGitLabRepoCommand;
impl CommandMarker for ForgeOpenGitLabRepoCommand {
    const ID: &'static str = "forge.open_gitlab_repo";
}

pub struct ForgePullRequestsCommand;
impl CommandMarker for ForgePullRequestsCommand {
    const ID: &'static str = "forge.pull_requests";
}

pub struct ForgeIssuesCommand;
impl CommandMarker for ForgeIssuesCommand {
    const ID: &'static str = "forge.issues";
}

pub struct ForgeCloneToLocalCommand;
impl CommandMarker for ForgeCloneToLocalCommand {
    const ID: &'static str = "forge.clone_to_local";
}

impl ForgePlugin {
    pub const ID: &'static str = "forge";
    pub const CMD_AUTH: &'static str = ForgeAuthCommand::ID;
    pub const CMD_OPEN_GITHUB_REPO: &'static str = ForgeOpenGitHubRepoCommand::ID;
    pub const CMD_OPEN_GITLAB_REPO: &'static str = ForgeOpenGitLabRepoCommand::ID;
    pub const CMD_OPEN_REMOTE_URL_PREFIX: &'static str = "forge.open_remote_url:";
    pub const CMD_PULL_REQUESTS: &'static str = ForgePullRequestsCommand::ID;
    pub const CMD_ISSUES: &'static str = ForgeIssuesCommand::ID;
    pub const CMD_CLONE_TO_LOCAL: &'static str = ForgeCloneToLocalCommand::ID;
    pub const VIEW_PULL_REQUESTS: &'static str = "forge.sidebar.pull_requests";
    pub const VIEW_ISSUES: &'static str = "forge.sidebar.issues";

    pub const CONFIG_KEY: &'static str = "config";

    pub fn new() -> Self {
        Self {
            registry: Rc::new(ForgeRegistry::new()),
            auth_revision: Rc::new(Cell::new(0)),
            ssh_aliases: Rc::new(load_user_ssh_config_aliases(
                std::env::var_os("HOME").map(PathBuf::from).as_deref(),
            )),
            selected_remote_by_worktree: Rc::new(RefCell::new(HashMap::new())),
            account_repos_cache: Rc::new(RefCell::new(HashMap::new())),
            pr_sidebar_view: Rc::new(RefCell::new(None)),
            issues_sidebar_view: Rc::new(RefCell::new(None)),
        }
    }

    pub fn with_provider(mut self, provider: Rc<dyn ForgeProvider>) -> Self {
        let mut next = ForgeRegistry::new();
        for existing in self.registry.providers() {
            next.register(Rc::clone(existing));
        }
        next.register(provider);
        self.registry = Rc::new(next);
        self
    }

    pub fn registry(&self) -> &ForgeRegistry {
        &self.registry
    }

    pub fn resolve_active_target(
        &self,
        active_repo: Option<&ActiveRepoInfo>,
    ) -> Option<(Rc<dyn ForgeProvider>, ForgeRepoRef)> {
        let repo = active_repo?;
        self.registry
            .resolve_remotes_with_ssh_aliases(
                repo.remotes.iter().map(|(n, u)| (n.as_str(), u.as_str())),
                &self.ssh_aliases,
            )
            .map(|(provider, repo, _)| (provider, repo))
    }

    pub fn resolve_active_target_with_alias(
        &self,
        active_repo: Option<&ActiveRepoInfo>,
        settings: &impl PluginSettingsRead,
    ) -> Option<(Rc<dyn ForgeProvider>, ForgeRepoRef, Option<String>)> {
        let config = load_forge_config(settings);
        sync_custom_hosts_from_config(&self.registry, &config);
        let repo = active_repo?;
        self.registry.resolve_remotes_with_ssh_aliases(
            repo.remotes.iter().map(|(n, u)| (n.as_str(), u.as_str())),
            &self.ssh_aliases,
        )
    }

    pub fn resolve_autolinks(
        &self,
        text: &str,
        active_repo: Option<&ActiveRepoInfo>,
    ) -> Vec<AutolinkSpan> {
        if self.resolve_active_target(active_repo).is_none() {
            return Vec::new();
        }
        parse_autolinks(text, &[])
    }

    /// Returns a strongly-typed [`ForgeContextProvider`] handle registered into
    /// [`githunk_plugin_api::ServiceRegistry`] via [`ForgeContextKey`] during
    /// [`WorkbenchPlugin::on_mount`].
    pub fn context_service(&self) -> Rc<dyn ForgeContextProvider> {
        Rc::new(ForgeContextService {
            registry: Rc::clone(&self.registry),
        })
    }
}

/// Concrete implementation of [`ForgeContextProvider`] backed by [`ForgeRegistry`].
pub struct ForgeContextService {
    registry: Rc<ForgeRegistry>,
}

impl ForgeContextProvider for ForgeContextService {
    fn resolve_repo_for_remotes(&self, remotes: &[(String, String)]) -> Option<ForgeRepoRef> {
        self.registry
            .resolve_remotes(remotes.iter().map(|(n, u)| (n.as_str(), u.as_str())))
            .map(|(_, repo)| repo)
    }

    fn provider_names(&self) -> Vec<String> {
        self.registry
            .providers()
            .iter()
            .map(|p| p.display_name().to_owned())
            .collect()
    }
}

struct ForgeOriginExtension {
    registry: Rc<ForgeRegistry>,
}

impl OriginExtension for ForgeOriginExtension {
    fn origin_backend(&self) -> Option<Rc<dyn githunk_backend::OriginBackendProvider>> {
        (!self.registry.is_empty()).then(|| {
            Rc::new(githunk_plugin_forge_vfs::ForgeOriginBackendProvider::new(
                Rc::clone(&self.registry),
            )) as Rc<dyn githunk_backend::OriginBackendProvider>
        })
    }

    fn origin_tab_icon(
        &self,
        origin: &githunk_core::RepoOrigin,
    ) -> Option<(String, Option<String>)> {
        let githunk_core::RepoOrigin::Virtual {
            provider_id,
            locator,
            ..
        } = origin
        else {
            return None;
        };
        if provider_id != githunk_plugin_forge_vfs::FORGE_VIRTUAL_PROVIDER_ID {
            return None;
        }
        let repo = githunk_plugin_forge_vfs::parse_forge_virtual_locator(locator)?;
        let icon_path = provider_icon_path(&repo.provider_id)?;
        let provider_label = match repo.provider_id.as_str() {
            "github" => "GitHub",
            "gitlab" => "GitLab",
            other => other,
        };
        Some((
            icon_path.to_owned(),
            Some(format!("{provider_label} ({})", repo.host)),
        ))
    }

    fn origin_default_workspace(
        &self,
        origin: &githunk_core::RepoOrigin,
        settings: &PluginSettingsView,
    ) -> Option<(String, WorkspaceColor)> {
        let githunk_core::RepoOrigin::Virtual {
            provider_id,
            locator,
            ..
        } = origin
        else {
            return None;
        };
        if provider_id != githunk_plugin_forge_vfs::FORGE_VIRTUAL_PROVIDER_ID {
            return None;
        }
        let repo = githunk_plugin_forge_vfs::parse_forge_virtual_locator(locator)?;
        let (base_label, color) = match repo.provider_id.as_str() {
            "github" => ("GitHub", WorkspaceColor::Purple),
            "gitlab" => ("GitLab", WorkspaceColor::Orange),
            _ => return None,
        };
        let config = load_forge_config(settings);
        let provider_account_count = config
            .accounts
            .iter()
            .filter(|acc| acc.provider == repo.provider_id)
            .count();
        if provider_account_count > 1 {
            let binding_key = accounts::repo_binding_key(&repo);
            if let Some(resolved) = githunk_plugin_forge_api::resolve_account_for_repo(
                &config,
                &repo,
                &[binding_key.as_str()],
                None,
                None,
            ) {
                let login = resolved.account.login.trim();
                if !login.is_empty() {
                    return Some((format!("{base_label} · @{login}"), color));
                }
            }
        }
        Some((base_label.to_owned(), color))
    }

    fn origin_display_path(&self, origin: &githunk_core::RepoOrigin) -> Option<String> {
        let githunk_core::RepoOrigin::Virtual {
            provider_id,
            locator,
            ..
        } = origin
        else {
            return None;
        };
        if provider_id != githunk_plugin_forge_vfs::FORGE_VIRTUAL_PROVIDER_ID {
            return None;
        }
        let repo = githunk_plugin_forge_vfs::parse_forge_virtual_locator(locator)?;
        let scheme = "https";
        Some(format!("{scheme}://{}/{}", repo.host, repo.full_name()))
    }
}

struct ForgeCommandProvider {
    registry: Rc<ForgeRegistry>,
    auth_revision: Rc<Cell<u64>>,
    ssh_aliases: Rc<BTreeMap<String, String>>,
    account_repos_cache: AccountReposCache,
}

impl CommandProvider for ForgeCommandProvider {
    fn commands(&self, ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        build_forge_commands(&self.registry, &self.ssh_aliases, ctx)
    }

    fn query_commands(&self, query: &str, ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        if self.registry.is_empty() {
            return Vec::new();
        }
        let config = load_forge_config(&ctx.settings);
        sync_custom_hosts_from_config(&self.registry, &config);
        let cleaned = query.trim_start().strip_prefix('>').unwrap_or(query).trim();
        let Some((provider, repo_ref, _)) =
            parse_remote_repo_url_query(&self.registry, cleaned, &self.ssh_aliases)
        else {
            return Vec::new();
        };
        let mut spec = CommandSpec::dynamic(
            format!("{}{cleaned}", ForgePlugin::CMD_OPEN_REMOTE_URL_PREFIX),
            t!("forge.category").to_string(),
            t!(
                "forge.cmd.open_remote_url",
                provider = provider.display_name(),
                repo = repo_ref.full_name()
            )
            .to_string(),
            AssetIconName::GitBranch,
        )
        .with_detail(Some(repo_ref.host.clone()))
        .with_keywords(vec![
            cleaned.to_owned(),
            repo_ref.full_name(),
            repo_ref.host,
            provider.id().to_owned(),
            provider.display_name().to_owned(),
        ])
        .with_async_keep_open(true);
        if let Some(icon_path) = provider_icon_path(provider.id()) {
            spec = spec.with_icon_path(icon_path);
        }
        vec![spec]
    }

    fn execute(
        &self,
        command_id: &str,
        ctx: PluginContext,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if let Some(raw_url) = command_id.strip_prefix(ForgePlugin::CMD_OPEN_REMOTE_URL_PREFIX) {
            let config = load_forge_config(&ctx.settings);
            sync_custom_hosts_from_config(&self.registry, &config);
            let Some((provider, repo_ref, ssh_alias)) =
                parse_remote_repo_url_query(&self.registry, raw_url, &self.ssh_aliases)
            else {
                return false;
            };
            open_forge_remote_repo_direct(
                raw_url.to_owned(),
                provider,
                repo_ref,
                ssh_alias,
                Rc::clone(&self.registry),
                Arc::clone(&ctx.host),
                ctx.settings.clone(),
                Rc::clone(&self.ssh_aliases),
                Rc::clone(&self.account_repos_cache),
                Rc::clone(&ctx.router),
                Rc::clone(&ctx.open_repository),
                ctx.finish_command_palette,
                window,
                cx,
            );
            return true;
        }
        match command_id {
            ForgePlugin::CMD_AUTH => {
                let repos_cache = Rc::clone(&self.account_repos_cache);
                let notify = Rc::clone(&ctx.notify);
                let on_changed: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
                    repos_cache.borrow_mut().clear();
                    notify(cx);
                });
                open_forge_auth_dialog(
                    &self.registry,
                    &ctx.host,
                    ctx.settings.clone(),
                    &self.ssh_aliases,
                    ctx.active_repo.as_ref(),
                    Rc::clone(&self.auth_revision),
                    Some(on_changed),
                    window,
                    cx,
                );
                true
            }
            ForgePlugin::CMD_OPEN_GITHUB_REPO => {
                open_forge_remote_repo_dialog(
                    "github",
                    &self.registry,
                    &ctx.host,
                    ctx.settings.clone(),
                    &self.ssh_aliases,
                    Rc::clone(&self.account_repos_cache),
                    Rc::clone(&ctx.router),
                    Rc::clone(&ctx.open_repository),
                    window,
                    cx,
                );
                true
            }
            ForgePlugin::CMD_OPEN_GITLAB_REPO => {
                open_forge_remote_repo_dialog(
                    "gitlab",
                    &self.registry,
                    &ctx.host,
                    ctx.settings.clone(),
                    &self.ssh_aliases,
                    Rc::clone(&self.account_repos_cache),
                    Rc::clone(&ctx.router),
                    Rc::clone(&ctx.open_repository),
                    window,
                    cx,
                );
                true
            }
            ForgePlugin::CMD_PULL_REQUESTS => {
                (ctx.open_sidebar_view)(ForgePlugin::VIEW_PULL_REQUESTS, window, cx);
                true
            }
            ForgePlugin::CMD_ISSUES => {
                (ctx.open_sidebar_view)(ForgePlugin::VIEW_ISSUES, window, cx);
                true
            }
            ForgePlugin::CMD_CLONE_TO_LOCAL => {
                let clone_url = ctx.active_repo.as_ref().and_then(|repo| {
                    let githunk_core::RepoOrigin::Virtual {
                        provider_id,
                        locator,
                        ..
                    } = &repo.origin
                    else {
                        return None;
                    };
                    if provider_id != githunk_plugin_forge_vfs::FORGE_VIRTUAL_PROVIDER_ID {
                        return None;
                    }
                    let forge_repo =
                        githunk_plugin_forge_vfs::parse_forge_virtual_locator(locator)?;
                    let scheme = "https";
                    Some(format!(
                        "{scheme}://{}/{}.git",
                        forge_repo.host,
                        forge_repo.full_name()
                    ))
                });
                (ctx.open_clone_dialog)(clone_url, window, cx);
                true
            }
            _ => false,
        }
    }
}

#[derive(Default)]
struct ForgeDecoratorCache {
    config_raw: Option<serde_json::Value>,
    config: ForgePluginConfig,
    remotes: Vec<(String, String)>,
    active_target: Option<(String, ForgeRepoRef)>,
}

struct ForgeTextDecorator {
    registry: Rc<ForgeRegistry>,
    ssh_aliases: Rc<BTreeMap<String, String>>,
    cache: RefCell<ForgeDecoratorCache>,
}

impl ForgeTextDecorator {
    fn new(registry: Rc<ForgeRegistry>, ssh_aliases: Rc<BTreeMap<String, String>>) -> Self {
        Self {
            registry,
            ssh_aliases,
            cache: RefCell::new(ForgeDecoratorCache::default()),
        }
    }
}

impl TextDecorator for ForgeTextDecorator {
    fn decorate_text(&self, text: &str, ctx: &PluginReadContext<'_>) -> Vec<TextDecoration> {
        let raw_cfg = ctx.settings.get(ForgePlugin::CONFIG_KEY);
        let mut cache = self.cache.borrow_mut();
        let config_changed = cache.config_raw != raw_cfg;
        if config_changed {
            cache.config = raw_cfg
                .clone()
                .and_then(|val| serde_json::from_value::<ForgePluginConfig>(val).ok())
                .unwrap_or_default();
            sync_custom_hosts_from_config(&self.registry, &cache.config);
            cache.config_raw = raw_cfg;
        }
        let current_remotes = ctx
            .active_repo
            .as_ref()
            .map(|r| r.remotes.as_slice())
            .unwrap_or(&[]);
        if config_changed || cache.remotes.as_slice() != current_remotes {
            cache.remotes = current_remotes.to_vec();
            cache.active_target = ctx.active_repo.as_ref().and_then(|repo| {
                self.registry
                    .resolve_remotes_with_ssh_aliases(
                        repo.remotes.iter().map(|(n, u)| (n.as_str(), u.as_str())),
                        &self.ssh_aliases,
                    )
                    .map(|(provider, repo, _)| (provider.id().to_owned(), repo))
            });
        }

        let scheme = "https";
        let spans = parse_autolinks(text, &cache.config.autolink_rules);
        spans
            .into_iter()
            .filter_map(|span| {
                let url = match span.target {
                    githunk_plugin_forge_api::AutolinkTarget::GitLabMr {
                        number,
                        repo_override,
                    } => {
                        let (_, repo) = cache.active_target.as_ref()?;
                        let default_repo = repo.full_name();
                        let target_repo = repo_override.as_deref().unwrap_or(&default_repo);
                        format!(
                            "{scheme}://{}/{target_repo}/-/merge_requests/{number}",
                            repo.host
                        )
                    }
                    githunk_plugin_forge_api::AutolinkTarget::IssueOrPr {
                        number,
                        repo_override,
                    } => {
                        let (provider_id, repo) = cache.active_target.as_ref()?;
                        let default_repo = repo.full_name();
                        let target_repo = repo_override.as_deref().unwrap_or(&default_repo);
                        if provider_id == "gitlab" {
                            format!("{scheme}://{}/{target_repo}/-/issues/{number}", repo.host)
                        } else {
                            format!("{scheme}://{}/{target_repo}/issues/{number}", repo.host)
                        }
                    }
                    githunk_plugin_forge_api::AutolinkTarget::Custom { url, .. } => url,
                };
                Some(TextDecoration {
                    range: span.start..span.end,
                    label: span.text,
                    url: Some(url),
                    command_id: None,
                })
            })
            .collect()
    }
}

impl ForgePlugin {
    #[cfg(test)]
    pub(crate) fn origin_backend(&self) -> Option<Rc<dyn githunk_backend::OriginBackendProvider>> {
        ForgeOriginExtension {
            registry: Rc::clone(&self.registry),
        }
        .origin_backend()
    }

    #[cfg(test)]
    pub(crate) fn origin_tab_icon(
        &self,
        origin: &githunk_core::RepoOrigin,
    ) -> Option<(String, Option<String>)> {
        ForgeOriginExtension {
            registry: Rc::clone(&self.registry),
        }
        .origin_tab_icon(origin)
    }

    #[cfg(test)]
    pub(crate) fn origin_default_workspace(
        &self,
        origin: &githunk_core::RepoOrigin,
        settings: &PluginSettingsView,
    ) -> Option<(String, WorkspaceColor)> {
        ForgeOriginExtension {
            registry: Rc::clone(&self.registry),
        }
        .origin_default_workspace(origin, settings)
    }

    #[cfg(test)]
    pub(crate) fn origin_display_path(&self, origin: &githunk_core::RepoOrigin) -> Option<String> {
        ForgeOriginExtension {
            registry: Rc::clone(&self.registry),
        }
        .origin_display_path(origin)
    }

    #[cfg(test)]
    pub(crate) fn query_commands(
        &self,
        query: &str,
        ctx: &PluginReadContext<'_>,
    ) -> Vec<CommandSpec> {
        ForgeCommandProvider {
            registry: Rc::clone(&self.registry),
            auth_revision: Rc::clone(&self.auth_revision),
            ssh_aliases: Rc::clone(&self.ssh_aliases),
            account_repos_cache: Rc::clone(&self.account_repos_cache),
        }
        .query_commands(query, ctx)
    }

    #[cfg(test)]
    pub(crate) fn decorate_text(
        &self,
        text: &str,
        ctx: &PluginReadContext<'_>,
    ) -> Vec<TextDecoration> {
        ForgeTextDecorator::new(Rc::clone(&self.registry), Rc::clone(&self.ssh_aliases))
            .decorate_text(text, ctx)
    }

    #[cfg(test)]
    pub(crate) fn is_view_visible(&self, view_id: &str, ctx: &PluginReadContext<'_>) -> bool {
        match view_id {
            Self::VIEW_PULL_REQUESTS | Self::VIEW_ISSUES => self
                .resolve_active_target_with_alias(ctx.active_repo.as_ref(), &ctx.settings)
                .is_some(),
            _ => true,
        }
    }

    #[cfg(test)]
    pub(crate) fn commands(&self, ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        build_forge_commands(&self.registry, &self.ssh_aliases, ctx)
    }
}

impl WorkbenchPlugin for ForgePlugin {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn display_name(&self) -> String {
        t!("forge.display_name").to_string()
    }

    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: Self::ID,
            display_name: "Forge (GitHub / GitLab)",
            version: env!("CARGO_PKG_VERSION"),
            dependencies: &[],
            activation: ActivationPolicy::Startup,
            toggleable: true,
        }
    }

    fn on_mount(
        &self,
        registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        registrar.register_origin_extension(Rc::new(ForgeOriginExtension {
            registry: Rc::clone(&self.registry),
        }));
        Ok(())
    }

    fn on_activate(
        &self,
        registrar: &mut ActivePluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        registrar.provide_service::<ForgeContextKey>(self.context_service());
        registrar.provide_service::<githunk_plugin_api::AuthorIdentityServiceKey>(Rc::new(
            author_identity::ForgeAuthorIdentityService::new(
                Rc::clone(&self.registry),
                Rc::clone(&self.ssh_aliases),
                registrar.settings(),
            ),
        ));
        registrar.register_text_decorator(Rc::new(ForgeTextDecorator::new(
            Rc::clone(&self.registry),
            Rc::clone(&self.ssh_aliases),
        )));
        registrar.register_command_provider(Rc::new(ForgeCommandProvider {
            registry: Rc::clone(&self.registry),
            auth_revision: Rc::clone(&self.auth_revision),
            ssh_aliases: Rc::clone(&self.ssh_aliases),
            account_repos_cache: Rc::clone(&self.account_repos_cache),
        }));

        if !self.registry.is_empty() {
            let vis_registry_pr = Rc::clone(&self.registry);
            let vis_ssh_pr = Rc::clone(&self.ssh_aliases);
            let pr_registry = Rc::clone(&self.registry);
            let pr_auth_rev = Rc::clone(&self.auth_revision);
            let pr_ssh_aliases = Rc::clone(&self.ssh_aliases);
            let pr_selected_remote = Rc::clone(&self.selected_remote_by_worktree);
            let pr_slot = Rc::clone(&self.pr_sidebar_view);
            let pr_settings = registrar.settings();
            registrar.register_view(
                ViewContribution {
                    id: Self::VIEW_PULL_REQUESTS,
                    plugin_id: Self::ID,
                    slot: ViewSlot::SidebarSection,
                    title: t!("forge.sidebar.pull_requests").to_string(),
                    localized_title: Some(LocalizedText::bilingual("Pull Requests", "拉取请求")),
                    icon: AssetIconName::GitMerge,
                    order: 100,
                    is_visible: None,
                    render: Rc::new(move |ctx, window, cx| {
                        render_or_create_sidebar_view(
                            &pr_slot,
                            ForgeSidebarMode::PullRequests,
                            &pr_registry,
                            &pr_auth_rev,
                            &pr_ssh_aliases,
                            &pr_selected_remote,
                            &pr_settings,
                            ctx,
                            window,
                            cx,
                        )
                    }),
                }
                .with_visibility(move |ctx| {
                    has_active_forge_target(&vis_registry_pr, &vis_ssh_pr, ctx)
                }),
            );

            let vis_registry_issues = Rc::clone(&self.registry);
            let vis_ssh_issues = Rc::clone(&self.ssh_aliases);
            let issues_registry = Rc::clone(&self.registry);
            let issues_auth_rev = Rc::clone(&self.auth_revision);
            let issues_ssh_aliases = Rc::clone(&self.ssh_aliases);
            let issues_selected_remote = Rc::clone(&self.selected_remote_by_worktree);
            let issues_slot = Rc::clone(&self.issues_sidebar_view);
            let issues_settings = registrar.settings();
            registrar.register_view(
                ViewContribution {
                    id: Self::VIEW_ISSUES,
                    plugin_id: Self::ID,
                    slot: ViewSlot::SidebarSection,
                    title: t!("forge.sidebar.issues").to_string(),
                    localized_title: Some(LocalizedText::bilingual("Issues", "议题")),
                    icon: AssetIconName::MessageSquare,
                    order: 110,
                    is_visible: None,
                    render: Rc::new(move |ctx, window, cx| {
                        render_or_create_sidebar_view(
                            &issues_slot,
                            ForgeSidebarMode::Issues,
                            &issues_registry,
                            &issues_auth_rev,
                            &issues_ssh_aliases,
                            &issues_selected_remote,
                            &issues_settings,
                            ctx,
                            window,
                            cx,
                        )
                    }),
                }
                .with_visibility(move |ctx| {
                    has_active_forge_target(&vis_registry_issues, &vis_ssh_issues, ctx)
                }),
            );
        }

        Ok(())
    }

    fn on_deactivate(&self, _cx: &mut App) {
        self.pr_sidebar_view.borrow_mut().take();
        self.issues_sidebar_view.borrow_mut().take();
        self.account_repos_cache.borrow_mut().clear();
    }

    fn on_event(&self, event: &WorkbenchEvent, ctx: &PluginContext, _cx: &mut App) {
        match event {
            WorkbenchEvent::RepoOpened { origin, .. }
            | WorkbenchEvent::TabActivated { origin, .. } => {
                accounts::prepare_forge_virtual_origin(
                    origin,
                    &self.registry,
                    ctx.host.as_ref(),
                    &ctx.settings,
                );
            }
            _ => {}
        }
    }

    fn set_locale(&self, locale: &str) {
        rust_i18n::set_locale(locale);
        githunk_comment_ui::set_locale(locale);
    }

    fn ui_items(&self, slot: UiSlot, ctx: &PluginReadContext<'_>) -> Vec<UiItemContribution> {
        if self.registry.is_empty() {
            return Vec::new();
        }
        match slot {
            UiSlot::HubOpenRepoDropdown => {
                let mut items = Vec::new();
                if self.registry.provider("github").is_some() {
                    let mut gh = UiItemContribution::new(
                        Self::CMD_OPEN_GITHUB_REPO,
                        t!("forge.hub.open_github").to_string(),
                        AssetIconName::GitBranch,
                    )
                    .with_icon_path(GITHUB_ICON_PATH);
                    gh.tooltip = Some(t!("forge.hub.open_github_tooltip").to_string());
                    items.push(gh);
                }
                if self.registry.provider("gitlab").is_some() {
                    let mut gl = UiItemContribution::new(
                        Self::CMD_OPEN_GITLAB_REPO,
                        t!("forge.hub.open_gitlab").to_string(),
                        AssetIconName::GitBranch,
                    )
                    .with_icon_path(GITLAB_ICON_PATH);
                    gl.tooltip = Some(t!("forge.hub.open_gitlab_tooltip").to_string());
                    items.push(gl);
                }
                items
            }
            UiSlot::HubHeader => {
                let account_count = load_forge_config(&ctx.settings).accounts.len();
                let label = if account_count > 0 {
                    t!("forge.hub.accounts_with_count", count = account_count).to_string()
                } else {
                    t!("forge.hub.accounts").to_string()
                };
                let mut accounts =
                    UiItemContribution::new(Self::CMD_AUTH, label, AssetIconName::Globe);
                accounts.tooltip = Some(t!("forge.hub.accounts_tooltip").to_string());
                vec![accounts]
            }
            UiSlot::RepoToolbar => {
                if !ctx.host.capabilities().can_open_in_external_app {
                    return Vec::new();
                }
                let is_forge_vfs = ctx.active_repo.as_ref().is_some_and(|repo| {
                    matches!(
                        &repo.origin,
                        githunk_core::RepoOrigin::Virtual { provider_id, .. }
                            if provider_id == githunk_plugin_forge_vfs::FORGE_VIRTUAL_PROVIDER_ID
                    )
                });
                if !is_forge_vfs {
                    return Vec::new();
                }
                let mut clone_btn = UiItemContribution::new(
                    Self::CMD_CLONE_TO_LOCAL,
                    t!("forge.toolbar.clone_to_local").to_string(),
                    AssetIconName::Download,
                );
                clone_btn.tooltip = Some(t!("forge.toolbar.clone_to_local_tooltip").to_string());
                vec![clone_btn]
            }
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod decorate_text_tests;

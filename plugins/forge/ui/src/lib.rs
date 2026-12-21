use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::rc::Rc;

use githunk_core::workspace::WorkspaceColor;
use githunk_plugin_api::{
    ActivationPolicy, ActivePluginRegistrar, ActiveRepoInfo, CommandMarker, CommandSpec,
    PluginContext, PluginError, PluginManifest, PluginReadContext, PluginSettingsRead,
    PluginSettingsView,
    TextDecoration, UiItemContribution, UiSlot, ViewContribution, ViewSlot, WorkbenchPlugin,
};
use githunk_plugin_forge_api::{
    AutolinkSpan, ForgeContextProvider, ForgeProvider, ForgeRegistry, ForgeRepoRef,
    ForgeRepositorySummary, load_user_ssh_config_aliases, parse_autolinks,
};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::{App, Entity, Window};
use rust_i18n::t;

rust_i18n::i18n!("locales", fallback = "en");

pub(crate) fn is_zh_locale() -> bool {
    rust_i18n::locale().to_ascii_lowercase().starts_with("zh")
}

pub(crate) fn tr(zh: &'static str, en: &'static str) -> &'static str {
    if is_zh_locale() { zh } else { en }
}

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
pub mod remote_repo_dialog;
mod review_dialog;
mod sidebar;
#[cfg(test)]
mod tests;

pub use accounts::{
    build_submit_review_request_from_comments, clear_account_token_from_host, load_forge_config,
    persist_account_token_to_host, restore_account_token_from_host, save_forge_config,
    sync_custom_hosts_from_config,
};
pub use githunk_plugin_forge_api as api;
pub use githunk_plugin_forge_api::ForgeContextKey;
pub use githunk_plugin_forge_vfs as vfs;
pub use remote_repo_dialog::{filter_user_repositories, parse_remote_repo_input};

use auth_dialog::open_forge_auth_dialog;
use remote_repo_dialog::open_forge_remote_repo_dialog;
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

    fn on_activate(
        &self,
        registrar: &mut ActivePluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        registrar.provide_service::<ForgeContextKey>(self.context_service());

        if !self.registry.is_empty() {
            let pr_registry = Rc::clone(&self.registry);
            let pr_auth_rev = Rc::clone(&self.auth_revision);
            let pr_ssh_aliases = Rc::clone(&self.ssh_aliases);
            let pr_selected_remote = Rc::clone(&self.selected_remote_by_worktree);
            let pr_slot = Rc::clone(&self.pr_sidebar_view);
            let pr_settings = registrar.settings();
            registrar.register_view(ViewContribution {
                id: Self::VIEW_PULL_REQUESTS,
                plugin_id: Self::ID,
                slot: ViewSlot::SidebarSection,
                title: t!("forge.sidebar.pull_requests").to_string(),
                icon: AssetIconName::GitMerge,
                order: 100,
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
            });

            let issues_registry = Rc::clone(&self.registry);
            let issues_auth_rev = Rc::clone(&self.auth_revision);
            let issues_ssh_aliases = Rc::clone(&self.ssh_aliases);
            let issues_selected_remote = Rc::clone(&self.selected_remote_by_worktree);
            let issues_slot = Rc::clone(&self.issues_sidebar_view);
            let issues_settings = registrar.settings();
            registrar.register_view(ViewContribution {
                id: Self::VIEW_ISSUES,
                plugin_id: Self::ID,
                slot: ViewSlot::SidebarSection,
                title: t!("forge.sidebar.issues").to_string(),
                icon: AssetIconName::MessageSquare,
                order: 110,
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
            });
        }

        Ok(())
    }

    fn on_deactivate(&self, _cx: &mut App) {
        self.pr_sidebar_view.borrow_mut().take();
        self.issues_sidebar_view.borrow_mut().take();
        self.account_repos_cache.borrow_mut().clear();
    }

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

    fn commands(&self, ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        if self.registry.is_empty() {
            return Vec::new();
        }
        let provider_names: Vec<String> = self
            .registry
            .providers()
            .iter()
            .map(|p| p.display_name().to_owned())
            .collect();
        let active_target = self.resolve_active_target(ctx.active_repo.as_ref());
        let has_target = active_target.is_some();
        let detail_auth = (!provider_names.is_empty()).then(|| provider_names.join(" / "));
        let target_detail = active_target.as_ref().map(|(_, repo)| repo.full_name());

        let category = t!("forge.category").to_string();
        let mut cmds = vec![
            CommandSpec::for_marker::<ForgeAuthCommand>(
                category.clone(),
                t!("forge.cmd.auth").to_string(),
                AssetIconName::Globe,
            )
            .with_detail(detail_auth)
            .with_keywords(vec![
                "forge".into(),
                "github".into(),
                "gitlab".into(),
                "oauth".into(),
                "login".into(),
                "auth".into(),
                "token".into(),
                "授权".into(),
                "登录".into(),
                "账号".into(),
                "代码托管".into(),
            ]),
        ];

        if self.registry.provider("github").is_some() {
            cmds.push(
                CommandSpec::for_marker::<ForgeOpenGitHubRepoCommand>(
                    category.clone(),
                    t!("forge.cmd.open_github_repo").to_string(),
                    AssetIconName::GitBranch,
                )
                .with_icon_path(GITHUB_ICON_PATH)
                .with_detail(Some("GitHub".to_owned()))
                .with_keywords(vec![
                    "forge".into(),
                    "github".into(),
                    "remote".into(),
                    "open".into(),
                    "connect".into(),
                    "virtual".into(),
                    "vfs".into(),
                    "远程".into(),
                    "打开".into(),
                    "连接".into(),
                    "免克隆".into(),
                    "仓库".into(),
                ]),
            );
        }

        if self.registry.provider("gitlab").is_some() {
            cmds.push(
                CommandSpec::for_marker::<ForgeOpenGitLabRepoCommand>(
                    category.clone(),
                    t!("forge.cmd.open_gitlab_repo").to_string(),
                    AssetIconName::GitBranch,
                )
                .with_icon_path(GITLAB_ICON_PATH)
                .with_detail(Some("GitLab".to_owned()))
                .with_keywords(vec![
                    "forge".into(),
                    "gitlab".into(),
                    "remote".into(),
                    "open".into(),
                    "connect".into(),
                    "virtual".into(),
                    "vfs".into(),
                    "远程".into(),
                    "打开".into(),
                    "连接".into(),
                    "免克隆".into(),
                    "仓库".into(),
                ]),
            );
        }

        cmds.push(
            CommandSpec::for_marker::<ForgePullRequestsCommand>(
                category.clone(),
                t!("forge.cmd.pull_requests").to_string(),
                AssetIconName::GitMerge,
            )
            .with_detail(target_detail.clone())
            .with_disabled(!has_target)
            .with_keywords(vec![
                "forge".into(),
                "github".into(),
                "gitlab".into(),
                "pr".into(),
                "mr".into(),
                "pull".into(),
                "merge".into(),
                "request".into(),
                "review".into(),
                "拉取请求".into(),
                "合并请求".into(),
            ]),
        );

        cmds.push(
            CommandSpec::for_marker::<ForgeIssuesCommand>(
                category,
                t!("forge.cmd.issues").to_string(),
                AssetIconName::MessageSquare,
            )
            .with_detail(target_detail)
            .with_disabled(!has_target)
            .with_keywords(vec![
                "forge".into(),
                "github".into(),
                "gitlab".into(),
                "issue".into(),
                "issues".into(),
                "bug".into(),
                "ticket".into(),
                "问题".into(),
                "议题".into(),
            ]),
        );

        cmds
    }

    fn execute_command(
        &self,
        command_id: &str,
        ctx: PluginContext,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        match command_id {
            Self::CMD_AUTH => {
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
            Self::CMD_OPEN_GITHUB_REPO => {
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
            Self::CMD_OPEN_GITLAB_REPO => {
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
            Self::CMD_PULL_REQUESTS => {
                (ctx.open_sidebar_view)(Self::VIEW_PULL_REQUESTS, window, cx);
                true
            }
            Self::CMD_ISSUES => {
                (ctx.open_sidebar_view)(Self::VIEW_ISSUES, window, cx);
                true
            }
            Self::CMD_CLONE_TO_LOCAL => {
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

    fn decorate_text(&self, text: &str, ctx: &PluginReadContext<'_>) -> Vec<TextDecoration> {
        let config = load_forge_config(&ctx.settings);
        sync_custom_hosts_from_config(&self.registry, &config);
        let active_target = ctx.active_repo.as_ref().and_then(|repo| {
            self.registry
                .resolve_remotes_with_ssh_aliases(
                    repo.remotes.iter().map(|(n, u)| (n.as_str(), u.as_str())),
                    &self.ssh_aliases,
                )
                .map(|(provider, repo, _)| (provider, repo))
        });

        let scheme = "https";
        let spans = parse_autolinks(text, &config.autolink_rules);
        spans
            .into_iter()
            .filter_map(|span| {
                let url = match span.target {
                    githunk_plugin_forge_api::AutolinkTarget::GitLabMr {
                        number,
                        repo_override,
                    } => {
                        let (_, repo) = active_target.as_ref()?;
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
                        let (provider, repo) = active_target.as_ref()?;
                        let default_repo = repo.full_name();
                        let target_repo = repo_override.as_deref().unwrap_or(&default_repo);
                        if provider.id() == "gitlab" {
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

#[cfg(test)]
mod decorate_text_tests {
    use super::*;
    use githunk_backend::BackendRouter;
    use githunk_core::RepoOrigin;
    use githunk_plugin_api::{
        ActiveRepoInfo, PluginReadContext, PluginSettingsStore, ServiceRegistry,
    };
    use githunk_plugin_forge_api::{
        AutolinkRule, CreateIssueRequest, CreatePrRequest, ForgeAccountRecord, ForgeAuthMethod,
        ForgeCapabilities, ForgeError, ForgeFuture, ForgePluginConfig, ForgeProvider, ForgeRepoRef,
        IssueDetail, IssueSummary, ListIssueQuery, ListPrQuery, PullRequestDetail,
        PullRequestSummary, SubmitReviewRequest, parse_git_remote_url,
    };
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::sync::Arc;

    struct CustomHostGitLabProvider {
        hosts: RefCell<Vec<String>>,
    }

    impl CustomHostGitLabProvider {
        fn new() -> Self {
            Self {
                hosts: RefCell::new(vec!["gitlab.com".to_owned()]),
            }
        }
    }

    impl ForgeProvider for CustomHostGitLabProvider {
        fn id(&self) -> &'static str {
            "gitlab"
        }

        fn display_name(&self) -> &'static str {
            "GitLab"
        }

        fn capabilities(&self) -> ForgeCapabilities {
            ForgeCapabilities::default()
        }

        fn auth_method(&self, _host: &str) -> ForgeAuthMethod {
            ForgeAuthMethod::PkceLoopback
        }

        fn register_custom_host(&self, host: &str) {
            let mut hosts = self.hosts.borrow_mut();
            let normalized = host.trim().to_ascii_lowercase();
            if !hosts.iter().any(|h| h == &normalized) {
                hosts.push(normalized);
            }
        }

        fn match_remote(&self, url: &str) -> Option<ForgeRepoRef> {
            let parsed = parse_git_remote_url(url)?;
            self.hosts
                .borrow()
                .iter()
                .any(|h| h.eq_ignore_ascii_case(&parsed.host))
                .then(|| ForgeRepoRef {
                    provider_id: "gitlab".to_owned(),
                    host: parsed.host,
                    namespace: parsed.namespace,
                    name: parsed.name,
                })
        }

        fn set_token(&self, _host: &str, _token: Option<String>) {}

        fn has_token(&self, _host: &str) -> bool {
            false
        }

        fn list_pull_requests(
            &self,
            _repo: &ForgeRepoRef,
            _query: ListPrQuery,
        ) -> ForgeFuture<Vec<PullRequestSummary>> {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn get_pull_request(
            &self,
            _repo: &ForgeRepoRef,
            _number: u64,
        ) -> ForgeFuture<PullRequestDetail> {
            Box::pin(async { Err(ForgeError::NotFound("none".into())) })
        }

        fn create_pull_request(
            &self,
            _repo: &ForgeRepoRef,
            _req: CreatePrRequest,
        ) -> ForgeFuture<PullRequestSummary> {
            Box::pin(async { Err(ForgeError::NotFound("none".into())) })
        }

        fn list_issues(
            &self,
            _repo: &ForgeRepoRef,
            _query: ListIssueQuery,
        ) -> ForgeFuture<Vec<IssueSummary>> {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn get_issue(&self, _repo: &ForgeRepoRef, _number: u64) -> ForgeFuture<IssueDetail> {
            Box::pin(async { Err(ForgeError::NotFound("none".into())) })
        }

        fn create_issue(
            &self,
            _repo: &ForgeRepoRef,
            _req: CreateIssueRequest,
        ) -> ForgeFuture<IssueSummary> {
            Box::pin(async { Err(ForgeError::NotFound("none".into())) })
        }

        fn submit_review(
            &self,
            _repo: &ForgeRepoRef,
            _pr_number: u64,
            _req: SubmitReviewRequest,
        ) -> ForgeFuture<()> {
            Box::pin(async { Ok(()) })
        }

        fn pr_fetch_refspec(&self, pr_number: u64) -> String {
            format!("refs/merge-requests/{pr_number}/head")
        }
    }

    #[test]
    fn decorate_text_supports_custom_gitlab_host_and_custom_autolink_rules() {
        let plugin = ForgePlugin::new().with_provider(Rc::new(CustomHostGitLabProvider::new()));
        let store = Rc::new(PluginSettingsStore::default());
        let scope = store.scoped(ForgePlugin::ID);
        let custom_host = "gitlab.corp.local";
        let tracker_host = "tracker.corp.local";
        let mut config = ForgePluginConfig {
            autolink_rules: vec![AutolinkRule {
                name: "Tracker".to_owned(),
                pattern: r"JIRA-\d+".to_owned(),
                url_template: format!("https://{tracker_host}/browse/{{key}}"),
            }],
            ..ForgePluginConfig::default()
        };
        config.upsert_account(ForgeAccountRecord::new("gitlab", custom_host, "alice"));
        crate::accounts::save_forge_config(&scope, &config);

        let host: Arc<dyn githunk_platform::AppHost> = Arc::new(githunk_platform::NoopAppHost);
        let router: Rc<dyn BackendRouter> = Rc::new(githunk_backend::CompositeBackendRouter::new(
            RepoOrigin::Local,
        ));
        let services = Rc::new(ServiceRegistry::new());
        let active_repo = ActiveRepoInfo {
            origin: RepoOrigin::Local,
            worktree_path: PathBuf::from("/tmp/repo"),
            remotes: vec![(
                "origin".to_owned(),
                format!("git@{custom_host}:team/service.git"),
            )],
            head_branch: Some("main".to_owned()),
        };
        let ctx = PluginReadContext {
            active_repo: Some(active_repo),
            host: &host,
            router: &router,
            services: &services,
            settings: store.read_view(ForgePlugin::ID),
        };
        let decs = plugin.decorate_text("Fixes #12 and !34 (JIRA-567)", &ctx);
        assert_eq!(decs.len(), 3);
        assert_eq!(
            decs[0].url.as_deref(),
            Some(format!("https://{custom_host}/team/service/-/issues/12").as_str())
        );
        assert_eq!(
            decs[1].url.as_deref(),
            Some(format!("https://{custom_host}/team/service/-/merge_requests/34").as_str())
        );
        assert_eq!(
            decs[2].url.as_deref(),
            Some(format!("https://{tracker_host}/browse/JIRA-567").as_str())
        );
    }

    #[test]
    fn decorate_text_applies_custom_rules_without_active_forge_repo() {
        let plugin = ForgePlugin::new();
        let store = Rc::new(PluginSettingsStore::default());
        let scope = store.scoped(ForgePlugin::ID);
        let tracker_host = "issues.corp.local";
        let config = ForgePluginConfig {
            autolink_rules: vec![AutolinkRule {
                name: "Issues".to_owned(),
                pattern: r"ENG-\d+".to_owned(),
                url_template: format!("https://{tracker_host}/issue/{{key}}"),
            }],
            ..ForgePluginConfig::default()
        };
        crate::accounts::save_forge_config(&scope, &config);

        let host: Arc<dyn githunk_platform::AppHost> = Arc::new(githunk_platform::NoopAppHost);
        let router: Rc<dyn BackendRouter> = Rc::new(githunk_backend::CompositeBackendRouter::new(
            RepoOrigin::Local,
        ));
        let services = Rc::new(ServiceRegistry::new());
        let ctx = PluginReadContext {
            active_repo: None,
            host: &host,
            router: &router,
            services: &services,
            settings: store.read_view(ForgePlugin::ID),
        };
        let decs = plugin.decorate_text("Refs #99 and ENG-101", &ctx);
        assert_eq!(decs.len(), 1);
        assert_eq!(decs[0].label, "ENG-101");
        assert_eq!(
            decs[0].url.as_deref(),
            Some(format!("https://{tracker_host}/issue/ENG-101").as_str())
        );
    }
}

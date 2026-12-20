use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_api::{
    ActiveRepoInfo, CommandMarker, CommandSpec, PluginContext, PluginError, PluginReadContext,
    PluginRegistrar, PluginSettingsStore, TextDecoration, UiItemContribution, UiSlot,
    ViewContribution, ViewSlot, WorkbenchPlugin,
};
use githunk_plugin_forge_api::{
    AccountMatchReason, AutolinkSpan, CiState, CreateIssueRequest, CreatePrRequest,
    DeviceCodeChallenge, DevicePollOutcome, ForgeAccountRecord, ForgeAuthMethod,
    ForgeContextProvider, ForgeError, ForgeItemState, ForgePluginConfig, ForgeProvider,
    ForgeRegistry, ForgeRepoRef, ForgeStateFilter, InlineReviewComment, IssueSummary,
    ListIssueQuery, ListPrQuery, OAuthTokenSet, PullRequestSummary, ReviewDecision,
    SubmitReviewRequest, branch_name_for_issue, load_user_ssh_config_aliases,
    parse_autolinks, parse_git_remote_url, read_git_user_email, resolve_account_for_repo,
    secret_key_for_account, secret_key_for_host,
};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::Disableable as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::*;
use gpui_kit::{App, ClipboardItem, Context, Entity, FontWeight, Render, SharedString, Window, div, px};
use rust_i18n::t;

rust_i18n::i18n!("../../../crates/ui/locales", fallback = "en");

pub use githunk_plugin_forge_api as api;
pub use githunk_plugin_forge_vfs as vfs;

/// Unified Forge plugin (GitHub / GitLab OAuth, inline Pull Requests / Merge
/// Requests & Issues sidebar views, Keychain persistence, Review Ledger
/// submission, and `#123` / `!45` autolink decorations) registered into
/// [`githunk_workbench::AppShell::with_plugin`].
pub struct ForgePlugin {
    registry: Rc<ForgeRegistry>,
    auth_revision: Rc<Cell<u64>>,
    ssh_aliases: Rc<BTreeMap<String, String>>,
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

pub struct ForgeOpenRemoteRepoCommand;
impl CommandMarker for ForgeOpenRemoteRepoCommand {
    const ID: &'static str = "forge.open_remote_repo";
}

pub struct ForgePullRequestsCommand;
impl CommandMarker for ForgePullRequestsCommand {
    const ID: &'static str = "forge.pull_requests";
}

pub struct ForgeIssuesCommand;
impl CommandMarker for ForgeIssuesCommand {
    const ID: &'static str = "forge.issues";
}

impl ForgePlugin {
    pub const ID: &'static str = "githunk.forge";
    pub const CMD_AUTH: &'static str = ForgeAuthCommand::ID;
    pub const CMD_OPEN_REMOTE_REPO: &'static str = ForgeOpenRemoteRepoCommand::ID;
    pub const CMD_PULL_REQUESTS: &'static str = ForgePullRequestsCommand::ID;
    pub const CMD_ISSUES: &'static str = ForgeIssuesCommand::ID;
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
        settings: &PluginSettingsStore,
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

/// Re-export of [`githunk_plugin_forge_api::ForgeContextKey`] for callers already
/// importing from `githunk-plugin-forge-ui`. Downstream plugins should prefer
/// importing directly from `githunk-plugin-forge-api` to avoid depending on
/// `githunk-plugin-forge-ui`.
pub use githunk_plugin_forge_api::ForgeContextKey;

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

    fn on_mount(
        &self,
        registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        registrar.provide_service::<ForgeContextKey>(self.context_service());

        if !self.registry.is_empty() {
            let pr_registry = Rc::clone(&self.registry);
            let pr_auth_rev = Rc::clone(&self.auth_revision);
            let pr_ssh_aliases = Rc::clone(&self.ssh_aliases);
            let pr_slot = Rc::clone(&self.pr_sidebar_view);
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
                        ctx,
                        window,
                        cx,
                    )
                }),
            });

            let issues_registry = Rc::clone(&self.registry);
            let issues_auth_rev = Rc::clone(&self.auth_revision);
            let issues_ssh_aliases = Rc::clone(&self.ssh_aliases);
            let issues_slot = Rc::clone(&self.issues_sidebar_view);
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
                        ctx,
                        window,
                        cx,
                    )
                }),
            });
        }

        Ok(())
    }

    fn origin_backend(&self) -> Option<Rc<dyn githunk_backend::OriginBackendProvider>> {
        (!self.registry.is_empty()).then(|| {
            Rc::new(githunk_plugin_forge_vfs::ForgeOriginBackendProvider::new(
                Rc::clone(&self.registry),
            )) as Rc<dyn githunk_backend::OriginBackendProvider>
        })
    }

    fn ui_items(&self, slot: UiSlot, ctx: &PluginReadContext<'_>) -> Vec<UiItemContribution> {
        if self.registry.is_empty() {
            return Vec::new();
        }
        match slot {
            UiSlot::HubHeader => {
                let mut open_remote = UiItemContribution::new(
                    Self::CMD_OPEN_REMOTE_REPO,
                    t!("forge.hub.open_remote_repo").to_string(),
                    AssetIconName::GitBranch,
                );
                open_remote.tooltip = Some(t!("forge.hub.open_remote_repo_tooltip").to_string());
                let mut accounts = UiItemContribution::new(
                    Self::CMD_AUTH,
                    t!("forge.hub.accounts").to_string(),
                    AssetIconName::Globe,
                );
                accounts.tooltip = Some(t!("forge.hub.accounts_tooltip").to_string());
                vec![open_remote, accounts]
            }
            UiSlot::RepoToolbar => {
                let config = load_forge_config(ctx.settings);
                let label = match self
                    .resolve_active_target_with_alias(ctx.active_repo.as_ref(), ctx.settings)
                {
                    Some((provider, repo, ssh_alias)) => {
                        let binding_key = repo_binding_key(&repo);
                        if let Some(resolved) = resolve_account_for_repo(
                            &config,
                            &repo,
                            &[binding_key.as_str()],
                            ssh_alias.as_deref(),
                            None,
                        ) {
                            format!("{} @{}", provider.display_name(), resolved.account.login)
                        } else if provider.has_token(&repo.host) {
                            t!("forge.toolbar.connected", provider = provider.display_name())
                                .to_string()
                        } else {
                            t!(
                                "forge.toolbar.connect_provider",
                                provider = provider.display_name()
                            )
                            .to_string()
                        }
                    }
                    None => t!("forge.hub.accounts").to_string(),
                };
                let mut item =
                    UiItemContribution::new(Self::CMD_AUTH, label, AssetIconName::Globe);
                item.tooltip = Some(t!("forge.toolbar.tooltip").to_string());
                vec![item]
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

        let category = t!("command_palette.category.forge").to_string();
        vec![
            CommandSpec::for_marker::<ForgeAuthCommand>(
                category.clone(),
                t!("forge.cmd.auth").to_string(),
                AssetIconName::Globe,
            )
            .with_detail(detail_auth.clone())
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
            CommandSpec::for_marker::<ForgeOpenRemoteRepoCommand>(
                category.clone(),
                t!("forge.cmd.open_remote_repo").to_string(),
                AssetIconName::GitBranch,
            )
            .with_detail(detail_auth)
            .with_keywords(vec![
                "forge".into(),
                "github".into(),
                "gitlab".into(),
                "remote".into(),
                "open".into(),
                "virtual".into(),
                "vfs".into(),
                "cloud".into(),
                "远程".into(),
                "打开".into(),
                "免克隆".into(),
                "仓库".into(),
                "代码托管".into(),
            ]),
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
        ]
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
                open_forge_auth_dialog(
                    &self.registry,
                    &ctx.host,
                    Rc::clone(&ctx.settings),
                    &self.ssh_aliases,
                    ctx.active_repo.as_ref(),
                    Rc::clone(&self.auth_revision),
                    Some(Rc::clone(&ctx.notify)),
                    window,
                    cx,
                );
                true
            }
            Self::CMD_OPEN_REMOTE_REPO => {
                open_forge_remote_repo_dialog(
                    &self.registry,
                    &ctx.host,
                    Rc::clone(&ctx.settings),
                    &self.ssh_aliases,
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
            _ => false,
        }
    }

    fn decorate_text(&self, text: &str, ctx: &PluginReadContext<'_>) -> Vec<TextDecoration> {
        let Some((provider, repo)) = self.resolve_active_target(ctx.active_repo.as_ref()) else {
            return Vec::new();
        };
        let scheme = "https";
        let default_repo = repo.full_name();
        let is_gitlab = provider.id() == "gitlab";
        parse_autolinks(text, &[])
            .into_iter()
            .map(|span| {
                let url = match span.target {
                    githunk_plugin_forge_api::AutolinkTarget::GitLabMr {
                        number,
                        repo_override,
                    } => {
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
                        let target_repo = repo_override.as_deref().unwrap_or(&default_repo);
                        if is_gitlab {
                            format!("{scheme}://{}/{target_repo}/-/issues/{number}", repo.host)
                        } else {
                            format!("{scheme}://{}/{target_repo}/issues/{number}", repo.host)
                        }
                    }
                    githunk_plugin_forge_api::AutolinkTarget::Custom { url, .. } => url,
                };
                TextDecoration {
                    range: span.start..span.end,
                    label: span.text,
                    url: Some(url),
                    command_id: None,
                }
            })
            .collect()
    }
}

fn default_host_for_provider(provider_id: &str) -> String {
    match provider_id {
        "github" => "github.com".to_owned(),
        "gitlab" => "gitlab.com".to_owned(),
        other => format!("{other}.com"),
    }
}

fn state_badge_label(state: ForgeItemState, is_draft: bool) -> &'static str {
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

fn ci_badge_label(ci: CiState) -> Option<&'static str> {
    match ci {
        CiState::Success => Some("CI: Pass"),
        CiState::Failure => Some("CI: Fail"),
        CiState::Pending => Some("CI: Pending"),
        CiState::Neutral => Some("CI: Neutral"),
        CiState::Unknown => None,
    }
}

fn is_auth_recoverable_error(err: &ForgeError) -> bool {
    matches!(
        err,
        ForgeError::RateLimited(_) | ForgeError::Unauthenticated(_) | ForgeError::Forbidden(_)
    )
}

fn is_access_denied_error(err: &ForgeError) -> bool {
    matches!(err, ForgeError::NotFound(_) | ForgeError::Forbidden(_))
}

fn repo_binding_key(repo: &ForgeRepoRef) -> String {
    format!("{}:{}/{}", repo.provider_id, repo.host, repo.full_name())
}

fn match_reason_label(reason: AccountMatchReason) -> &'static str {
    reason.label_zh()
}

fn parse_ssh_aliases_input(raw: &str) -> Vec<String> {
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
    comments: &[githunk_review_ledger::ReviewComment],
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ForgeSidebarMode {
    PullRequests,
    Issues,
}

impl ForgeSidebarMode {
    const fn title(self) -> &'static str {
        match self {
            Self::PullRequests => "Pull Requests",
            Self::Issues => "Issues",
        }
    }

    const fn id_prefix(self) -> &'static str {
        match self {
            Self::PullRequests => "forge-sidebar-pr",
            Self::Issues => "forge-sidebar-issue",
        }
    }
}

struct ForgeSidebarPanelView {
    mode: ForgeSidebarMode,
    registry: Rc<ForgeRegistry>,
    auth_revision: Rc<Cell<u64>>,
    ssh_aliases: Rc<BTreeMap<String, String>>,
    last_auth_revision: u64,
    active_repo: Option<ActiveRepoInfo>,
    host: Option<Arc<dyn githunk_platform::AppHost>>,
    settings: Option<Rc<PluginSettingsStore>>,
    target: Option<(Rc<dyn ForgeProvider>, ForgeRepoRef)>,
    matched_ssh_alias: Option<String>,
    resolved_account: Option<(ForgeAccountRecord, AccountMatchReason)>,
    host_accounts: Vec<ForgeAccountRecord>,
    repo_key: Option<String>,
    authenticated: bool,
    filter: ForgeStateFilter,
    prs: Vec<PullRequestSummary>,
    issues: Vec<IssueSummary>,
    loading: bool,
    creating: bool,
    status: Option<String>,
    error: Option<String>,
    error_needs_auth: bool,
    error_is_access_denied: bool,
    load_gen: u64,
    title_input: Entity<InputState>,
    source_input: Entity<InputState>,
    target_input: Entity<InputState>,
    body_input: Entity<TextareaState>,
}

#[allow(clippy::too_many_arguments)]
fn render_or_create_sidebar_view(
    slot: &Rc<RefCell<Option<Entity<ForgeSidebarPanelView>>>>,
    mode: ForgeSidebarMode,
    registry: &Rc<ForgeRegistry>,
    auth_revision: &Rc<Cell<u64>>,
    ssh_aliases: &Rc<BTreeMap<String, String>>,
    ctx: &PluginReadContext<'_>,
    window: &mut Window,
    cx: &mut App,
) -> gpui_kit::AnyElement {
    let entity = {
        let mut guard = slot.borrow_mut();
        if let Some(existing) = guard.as_ref() {
            existing.clone()
        } else {
            let created = cx.new(|cx| {
                ForgeSidebarPanelView::new(
                    mode,
                    Rc::clone(registry),
                    Rc::clone(auth_revision),
                    Rc::clone(ssh_aliases),
                    window,
                    cx,
                )
            });
            *guard = Some(created.clone());
            created
        }
    };
    let active_repo = ctx.active_repo.clone();
    let host = Arc::clone(ctx.host);
    let settings = Rc::clone(ctx.settings);
    entity.update(cx, |view, cx| {
        view.sync(active_repo, host, settings, window, cx);
    });
    entity.into_any_element()
}

impl ForgeSidebarPanelView {
    fn new(
        mode: ForgeSidebarMode,
        registry: Rc<ForgeRegistry>,
        auth_revision: Rc<Cell<u64>>,
        ssh_aliases: Rc<BTreeMap<String, String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let title_placeholder = match mode {
            ForgeSidebarMode::PullRequests => "PR / MR 标题",
            ForgeSidebarMode::Issues => "Issue 标题",
        };
        let title_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(title_placeholder));
        let source_input = cx.new(|cx| InputState::new(window, cx).placeholder("源分支"));
        let target_input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder("目标分支");
            input.set_value("main", window, cx);
            input
        });
        let body_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("描述...")
                .soft_wrap(true)
        });
        let initial_rev = auth_revision.get();
        Self {
            mode,
            registry,
            auth_revision,
            ssh_aliases,
            last_auth_revision: initial_rev,
            active_repo: None,
            host: None,
            settings: None,
            target: None,
            matched_ssh_alias: None,
            resolved_account: None,
            host_accounts: Vec::new(),
            repo_key: None,
            authenticated: false,
            filter: ForgeStateFilter::Open,
            prs: Vec::new(),
            issues: Vec::new(),
            loading: false,
            creating: false,
            status: None,
            error: None,
            error_needs_auth: false,
            error_is_access_denied: false,
            load_gen: 0,
            title_input,
            source_input,
            target_input,
            body_input,
        }
    }

    fn resolve_and_restore_active_account(&mut self) {
        let Some((provider, repo)) = self.target.as_ref() else {
            self.resolved_account = None;
            self.host_accounts.clear();
            self.authenticated = false;
            return;
        };
        let config = self
            .settings
            .as_deref()
            .map(load_forge_config)
            .unwrap_or_default();
        sync_custom_hosts_from_config(&self.registry, &config);
        self.host_accounts = config
            .accounts_for_host(provider.id(), &repo.host)
            .into_iter()
            .cloned()
            .collect();
        let local_email = self.active_repo.as_ref().and_then(|active| {
            let home = std::env::var_os("HOME").map(PathBuf::from);
            read_git_user_email(&active.worktree_path, home.as_deref())
        });
        let binding_key = repo_binding_key(repo);
        self.resolved_account = resolve_account_for_repo(
            &config,
            repo,
            &[binding_key.as_str()],
            self.matched_ssh_alias.as_deref(),
            local_email.as_deref(),
        )
        .map(|r| (r.account.clone(), r.reason));
        let fallback_legacy = self.host_accounts.len() <= 1;
        if let Some(host) = self.host.as_ref() {
            self.authenticated = restore_account_token_from_host(
                host.as_ref(),
                provider.as_ref(),
                &repo.host,
                self.resolved_account
                    .as_ref()
                    .map(|(acc, _)| acc.id.as_str()),
                fallback_legacy,
            );
        }
    }

    fn switch_account(&mut self, account_id: &str, cx: &mut Context<Self>) {
        let Some((_, repo)) = self.target.clone() else {
            return;
        };
        let Some(settings) = self.settings.clone() else {
            return;
        };
        let mut config = load_forge_config(&settings);
        let login = config
            .find_account(account_id)
            .map(|a| a.login.clone())
            .unwrap_or_else(|| account_id.to_owned());
        config.bind_repo(repo_binding_key(&repo), account_id);
        save_forge_config(&settings, &config);
        let next_rev = self.auth_revision.get().wrapping_add(1);
        self.auth_revision.set(next_rev);
        self.last_auth_revision = next_rev;
        self.status = Some(format!("已切换到账号 @{login} 并绑定当前仓库"));
        self.error = None;
        self.error_needs_auth = false;
        self.error_is_access_denied = false;
        self.resolve_and_restore_active_account();
        self.load_items(cx);
    }

    fn sync(
        &mut self,
        active_repo: Option<ActiveRepoInfo>,
        host: Arc<dyn githunk_platform::AppHost>,
        settings: Rc<PluginSettingsStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.host = Some(Arc::clone(&host));
        self.settings = Some(Rc::clone(&settings));
        let config = load_forge_config(&settings);
        sync_custom_hosts_from_config(&self.registry, &config);
        let resolved = active_repo.as_ref().and_then(|repo| {
            self.registry.resolve_remotes_with_ssh_aliases(
                repo.remotes.iter().map(|(n, u)| (n.as_str(), u.as_str())),
                &self.ssh_aliases,
            )
        });
        let (target, ssh_alias) = match resolved {
            Some((provider, repo, alias)) => (Some((provider, repo)), alias),
            None => (None, None),
        };
        let next_key = target.as_ref().map(|(provider, repo)| {
            format!(
                "{}:{}/{}@{}",
                provider.id(),
                repo.host,
                repo.full_name(),
                ssh_alias.as_deref().unwrap_or("")
            )
        });
        let auth_rev = self.auth_revision.get();
        let repo_changed = next_key != self.repo_key;
        let auth_changed = auth_rev != self.last_auth_revision;

        if repo_changed
            && let Some(branch) = active_repo
                .as_ref()
                .and_then(|r| r.head_branch.as_deref())
                .filter(|b| !b.is_empty() && *b != "HEAD")
        {
            let branch = branch.to_owned();
            self.source_input.update(cx, |input, cx| {
                input.set_value(branch, window, cx);
            });
        }

        self.active_repo = active_repo;
        self.target = target;
        self.matched_ssh_alias = ssh_alias;
        self.repo_key = next_key;
        self.last_auth_revision = auth_rev;

        if repo_changed || auth_changed {
            self.status = None;
            self.error = None;
            self.error_needs_auth = false;
            self.error_is_access_denied = false;
            self.resolve_and_restore_active_account();
            if self.target.is_some() {
                self.load_items(cx);
            } else {
                self.prs.clear();
                self.issues.clear();
                self.loading = false;
            }
        }
    }

    fn load_items(&mut self, cx: &mut Context<Self>) {
        let Some((provider, repo)) = self.target.clone() else {
            return;
        };
        self.resolve_and_restore_active_account();
        self.load_gen = self.load_gen.wrapping_add(1);
        let load_gen = self.load_gen;
        let filter = self.filter;
        let mode = self.mode;
        self.loading = true;
        self.error = None;
        self.error_needs_auth = false;
        self.error_is_access_denied = false;
        cx.notify();

        cx.spawn(async move |this, cx| match mode {
            ForgeSidebarMode::PullRequests => {
                let res = provider
                    .list_pull_requests(
                        &repo,
                        ListPrQuery {
                            state: filter,
                            page: 1,
                            per_page: 30,
                        },
                    )
                    .await;
                let _ = this.update(cx, |view, cx| {
                    if view.load_gen != load_gen {
                        return;
                    }
                    view.loading = false;
                    match res {
                        Ok(items) => {
                            view.prs = items;
                            view.error = None;
                            view.error_needs_auth = false;
                            view.error_is_access_denied = false;
                        }
                        Err(err) => {
                            view.error_needs_auth = is_auth_recoverable_error(&err);
                            view.error_is_access_denied = is_access_denied_error(&err);
                            view.error = Some(err.to_string());
                        }
                    }
                    cx.notify();
                });
            }
            ForgeSidebarMode::Issues => {
                let res = provider
                    .list_issues(
                        &repo,
                        ListIssueQuery {
                            state: filter,
                            page: 1,
                            per_page: 30,
                        },
                    )
                    .await;
                let _ = this.update(cx, |view, cx| {
                    if view.load_gen != load_gen {
                        return;
                    }
                    view.loading = false;
                    match res {
                        Ok(items) => {
                            view.issues = items;
                            view.error = None;
                            view.error_needs_auth = false;
                            view.error_is_access_denied = false;
                        }
                        Err(err) => {
                            view.error_needs_auth = is_auth_recoverable_error(&err);
                            view.error_is_access_denied = is_access_denied_error(&err);
                            view.error = Some(err.to_string());
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn open_auth(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = self.host.as_ref() else {
            return;
        };
        let settings = self
            .settings
            .clone()
            .unwrap_or_else(|| Rc::new(PluginSettingsStore::default()));
        let this = cx.weak_entity();
        let on_changed: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
            this.update(cx, |view, cx| {
                view.last_auth_revision = view.auth_revision.get();
                view.resolve_and_restore_active_account();
                view.load_items(cx);
            })
            .ok();
        });
        open_forge_auth_dialog(
            &self.registry,
            host,
            settings,
            &self.ssh_aliases,
            self.active_repo.as_ref(),
            Rc::clone(&self.auth_revision),
            Some(on_changed),
            window,
            cx,
        );
    }

    fn submit_create(&mut self, cx: &mut Context<Self>) {
        let Some((provider, repo)) = self.target.clone() else {
            return;
        };
        let title = self.title_input.read(cx).value().trim().to_owned();
        let body = self.body_input.read(cx).value().to_string();
        if title.is_empty() {
            self.error = Some("标题不能为空".to_owned());
            self.error_needs_auth = false;
            cx.notify();
            return;
        }
        match self.mode {
            ForgeSidebarMode::PullRequests => {
                let source = self.source_input.read(cx).value().trim().to_owned();
                let target = self.target_input.read(cx).value().trim().to_owned();
                if source.is_empty() || target.is_empty() {
                    self.error = Some("源分支和目标分支不能为空".to_owned());
                    self.error_needs_auth = false;
                    cx.notify();
                    return;
                }
                self.loading = true;
                self.error = None;
                cx.notify();
                cx.spawn(async move |this, cx| {
                    let res = provider
                        .create_pull_request(
                            &repo,
                            CreatePrRequest {
                                title,
                                body,
                                source_branch: source,
                                target_branch: target,
                                draft: false,
                            },
                        )
                        .await;
                    let _ = this.update(cx, |view, cx| {
                        view.loading = false;
                        match res {
                            Ok(pr) => {
                                view.creating = false;
                                view.status = Some(format!("已创建 PR #{}", pr.number));
                                view.error = None;
                                view.error_needs_auth = false;
                                view.filter = ForgeStateFilter::Open;
                                view.load_items(cx);
                            }
                            Err(err) => {
                                view.error_needs_auth = is_auth_recoverable_error(&err);
                                view.error = Some(err.to_string());
                                cx.notify();
                            }
                        }
                    });
                })
                .detach();
            }
            ForgeSidebarMode::Issues => {
                self.loading = true;
                self.error = None;
                cx.notify();
                cx.spawn(async move |this, cx| {
                    let res = provider
                        .create_issue(
                            &repo,
                            CreateIssueRequest {
                                title,
                                body,
                                labels: Vec::new(),
                            },
                        )
                        .await;
                    let _ = this.update(cx, |view, cx| {
                        view.loading = false;
                        match res {
                            Ok(issue) => {
                                view.creating = false;
                                view.status = Some(format!("已创建 Issue #{}", issue.number));
                                view.error = None;
                                view.error_needs_auth = false;
                                view.filter = ForgeStateFilter::Open;
                                view.load_items(cx);
                            }
                            Err(err) => {
                                view.error_needs_auth = is_auth_recoverable_error(&err);
                                view.error = Some(err.to_string());
                                cx.notify();
                            }
                        }
                    });
                })
                .detach();
            }
        }
    }
}

impl Render for ForgeSidebarPanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        let prefix = self.mode.id_prefix();
        let slug = self
            .target
            .as_ref()
            .map(|(_, repo)| repo.full_name())
            .unwrap_or_default();
        let provider_name = self
            .target
            .as_ref()
            .map(|(p, _)| p.display_name().to_owned())
            .unwrap_or_else(|| "Forge".to_owned());

        let header = div()
            .flex_none()
            .h_8()
            .px_2p5()
            .border_b_1()
            .border_color(colors.sidebar_border)
            .flex()
            .items_center()
            .justify_between()
            .gap_1()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.foreground)
                            .child(self.mode.title()),
                    )
                    .when(!slug.is_empty(), |row| {
                        row.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(slug.clone()),
                        )
                    }),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_0p5()
                    .child(
                        Button::new(SharedString::from(format!("{prefix}-auth")))
                            .icon(Icon::new(AssetIconName::Globe).size_3p5())
                            .ghost()
                            .xsmall()
                            .p_0p5()
                            .tooltip(if self.authenticated {
                                format!("{provider_name} 已连接（点击管理）")
                            } else {
                                "连接 GitHub / GitLab 账号".to_owned()
                            })
                            .text_color(if self.authenticated {
                                colors.success
                            } else {
                                colors.muted_foreground
                            })
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.open_auth(window, cx);
                            })),
                    )
                    .when(self.target.is_some(), |actions| {
                        actions
                            .child(
                                Button::new(SharedString::from(format!("{prefix}-create-toggle")))
                                    .icon(
                                        Icon::new(if self.creating {
                                            AssetIconName::X
                                        } else {
                                            AssetIconName::Plus
                                        })
                                        .size_3p5(),
                                    )
                                    .ghost()
                                    .xsmall()
                                    .p_0p5()
                                    .tooltip(if self.creating {
                                        "返回列表"
                                    } else {
                                        "新建"
                                    })
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.creating = !view.creating;
                                        view.error = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("{prefix}-refresh")))
                                    .icon(Icon::new(AssetIconName::RefreshCw).size_3p5())
                                    .ghost()
                                    .xsmall()
                                    .p_0p5()
                                    .disabled(self.loading)
                                    .tooltip("刷新")
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.load_items(cx);
                                    })),
                            )
                    }),
            );

        let Some((provider, repo)) = self.target.clone() else {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .bg(colors.sidebar)
                .child(header)
                .child(
                    div()
                        .flex_1()
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child("当前仓库未检测到 GitHub / GitLab 远程地址。"),
                        )
                        .child(
                            Button::new(SharedString::from(format!("{prefix}-connect-empty")))
                                .secondary()
                                .small()
                                .icon(Icon::new(AssetIconName::Globe).size_3p5())
                                .label("连接 GitHub / GitLab 账号")
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.open_auth(window, cx);
                                })),
                        ),
                );
        };

        let item_count = match self.mode {
            ForgeSidebarMode::PullRequests => self.prs.len(),
            ForgeSidebarMode::Issues => self.issues.len(),
        };

        let filter_bar = div()
            .flex_none()
            .px_2()
            .py_1p5()
            .border_b_1()
            .border_color(colors.sidebar_border)
            .flex()
            .items_center()
            .justify_between()
            .gap_1()
            .child(
                div().flex().items_center().gap_1().children(
                    [
                        (ForgeStateFilter::Open, "Open"),
                        (ForgeStateFilter::Closed, "Closed"),
                        (ForgeStateFilter::All, "All"),
                    ]
                    .into_iter()
                    .map(|(f, label)| {
                        let btn = Button::new(SharedString::from(format!(
                            "{prefix}-filter-{label}"
                        )))
                        .xsmall()
                        .label(label);
                        let btn = if self.filter == f {
                            btn.primary()
                        } else {
                            btn.ghost()
                        };
                        btn.on_click(cx.listener(move |view, _, _, cx| {
                            if view.filter != f || view.error.is_some() {
                                view.filter = f;
                                view.creating = false;
                                view.load_items(cx);
                            }
                        }))
                    }),
                ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(format!("{item_count}")),
            );

        let active_account_id = self
            .resolved_account
            .as_ref()
            .map(|(acc, _)| acc.id.clone());
        let account_bar = if !self.host_accounts.is_empty() {
            let mut switcher = div().flex().flex_wrap().items_center().gap_1();
            if self.host_accounts.len() >= 2 {
                for (idx, acc) in self.host_accounts.iter().enumerate() {
                    let is_active = active_account_id.as_deref() == Some(acc.id.as_str());
                    let acc_id = acc.id.clone();
                    let btn = Button::new(SharedString::from(format!(
                        "{prefix}-switch-account-{idx}"
                    )))
                    .xsmall()
                    .label(format!("@{}", acc.login));
                    let btn = if is_active { btn.primary() } else { btn.ghost() };
                    switcher = switcher.child(btn.on_click(cx.listener(move |view, _, _, cx| {
                        view.switch_account(&acc_id, cx);
                    })));
                }
            } else if let Some((acc, _)) = self.resolved_account.as_ref() {
                switcher = switcher.child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.foreground)
                        .child(format!("@{}", acc.login)),
                );
            }
            let reason_text = self
                .resolved_account
                .as_ref()
                .map(|(_, reason)| match_reason_label(*reason))
                .unwrap_or("");
            Some(
                div()
                    .flex_none()
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(colors.sidebar_border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(switcher)
                    .when(!reason_text.is_empty(), |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(reason_text),
                        )
                    }),
            )
        } else {
            None
        };

        let other_host_accounts: Vec<(usize, ForgeAccountRecord)> = self
            .host_accounts
            .iter()
            .enumerate()
            .filter(|(_, acc)| active_account_id.as_deref() != Some(acc.id.as_str()))
            .map(|(idx, acc)| (idx, acc.clone()))
            .collect();

        let auth_banner = if self.error_is_access_denied && !other_host_accounts.is_empty() {
            let switch_buttons: Vec<_> = other_host_accounts
                .into_iter()
                .map(|(idx, acc)| {
                    let acc_id = acc.id.clone();
                    Button::new(SharedString::from(format!(
                        "{prefix}-quick-switch-{idx}"
                    )))
                    .primary()
                    .xsmall()
                    .label(format!("切换到 @{}", acc.login))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.switch_account(&acc_id, cx);
                    }))
                })
                .collect();
            Some(
                div()
                    .flex_none()
                    .mx_2()
                    .mt_2()
                    .p_2()
                    .rounded_md()
                    .bg(colors.warning.opacity(0.12))
                    .border_1()
                    .border_color(colors.warning.opacity(0.35))
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.foreground)
                            .child("当前账号无权访问此仓库"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child("检测到该主机存在其他已连接账号，点击一键切换并绑定当前仓库："),
                    )
                    .when_some(self.error.clone(), |box_el, detail| {
                        box_el.child(div().text_xs().text_color(colors.danger).child(detail))
                    })
                    .child(div().flex().flex_wrap().gap_1().children(switch_buttons)),
            )
        } else if self.error_needs_auth {
            Some(
                div()
                    .flex_none()
                    .mx_2()
                    .mt_2()
                    .p_2()
                    .rounded_md()
                    .bg(colors.warning.opacity(0.12))
                    .border_1()
                    .border_color(colors.warning.opacity(0.35))
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.foreground)
                            .child(format!("{provider_name} API 请求受限")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child("未登录请求受限于公共 IP 速率配额，连接账号后可提升额度并访问私有仓库。"),
                    )
                    .when_some(self.error.clone(), |box_el, detail| {
                        box_el.child(
                            div()
                                .text_xs()
                                .text_color(colors.danger)
                                .child(detail),
                        )
                    })
                    .child(
                        Button::new(SharedString::from(format!("{prefix}-connect-ratelimit")))
                            .primary()
                            .xsmall()
                            .icon(Icon::new(AssetIconName::Globe).size_3())
                            .label("立即连接账号")
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.open_auth(window, cx);
                            })),
                    ),
            )
        } else if !self.authenticated {
            Some(
                div()
                    .flex_none()
                    .mx_2()
                    .mt_2()
                    .px_2()
                    .py_1p5()
                    .rounded_md()
                    .bg(colors.muted.opacity(0.5))
                    .border_1()
                    .border_color(colors.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child("未连接账号（受匿名速率限制）"),
                    )
                    .child(
                        Button::new(SharedString::from(format!("{prefix}-connect-hint")))
                            .secondary()
                            .xsmall()
                            .label("连接")
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.open_auth(window, cx);
                            })),
                    ),
            )
        } else {
            None
        };

        let body: gpui_kit::AnyElement = if self.creating {
            let mut form = div()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p_2()
                .flex()
                .flex_col()
                .gap_2()
                .child(Input::new(&self.title_input).small());
            if self.mode == ForgeSidebarMode::PullRequests {
                form = form
                    .child(Input::new(&self.source_input).small())
                    .child(Input::new(&self.target_input).small());
            }
            form.child(div().h(px(120.0)).child(Textarea::new(&self.body_input)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            Button::new(SharedString::from(format!("{prefix}-submit-create")))
                                .primary()
                                .small()
                                .disabled(self.loading)
                                .label(match self.mode {
                                    ForgeSidebarMode::PullRequests => "创建 PR / MR",
                                    ForgeSidebarMode::Issues => "创建 Issue",
                                })
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.submit_create(cx);
                                })),
                        )
                        .child(
                            Button::new(SharedString::from(format!("{prefix}-cancel-create")))
                                .ghost()
                                .small()
                                .label("取消")
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.creating = false;
                                    view.error = None;
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element()
        } else if self.loading && item_count == 0 {
            div()
                .flex_1()
                .p_3()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(match self.mode {
                    ForgeSidebarMode::PullRequests => "正在加载 Pull Requests...",
                    ForgeSidebarMode::Issues => "正在加载 Issues...",
                })
                .into_any_element()
        } else if item_count == 0 {
            div()
                .flex_1()
                .p_3()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(match self.mode {
                    ForgeSidebarMode::PullRequests => "暂无 Pull Request",
                    ForgeSidebarMode::Issues => "暂无 Issue",
                })
                .into_any_element()
        } else {
            let host_api = self.host.clone();
            let mut list = div()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p_2()
                .flex()
                .flex_col()
                .gap_1p5();

            match self.mode {
                ForgeSidebarMode::PullRequests => {
                    let review_req = Rc::new(build_submit_review_request_from_comments(
                        "Submitted from GitHunk Review Ledger".into(),
                        ReviewDecision::Comment,
                        None,
                        &[],
                    ));
                    for pr in &self.prs {
                        let number = pr.number;
                        let url = pr.url.clone();
                        let refspec = provider.pr_fetch_refspec(number);
                        let fetch_cmd = format!("git fetch origin {refspec}:pr-{number}");
                        let badge = state_badge_label(pr.state, pr.is_draft);
                        let ci_label = ci_badge_label(pr.ci_state);
                        let prov_rev = Rc::clone(&provider);
                        let repo_rev = repo.clone();
                        let rev_req = Rc::clone(&review_req);
                        let host_open = host_api.clone();

                        list = list.child(
                            div()
                                .p_2()
                                .rounded_md()
                                .border_1()
                                .border_color(colors.border)
                                .bg(colors.background.opacity(0.4))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(colors.foreground)
                                        .child(format!("#{} {}", pr.number, pr.title)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_1p5()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(badge)
                                        .when_some(ci_label, |el, ci| el.child(ci))
                                        .child(format!("@{}", pr.author.login)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .truncate()
                                        .text_color(colors.muted_foreground)
                                        .child(format!(
                                            "{} → {}",
                                            pr.source_branch, pr.target_branch
                                        )),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "{prefix}-fetch-{number}"
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .label("Copy Fetch")
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    fetch_cmd.clone(),
                                                ));
                                                view.status =
                                                    Some(format!("已复制 #{number} 拉取命令"));
                                                cx.notify();
                                            })),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "{prefix}-review-{number}"
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .label("Push Review")
                                            .on_click(cx.listener(move |_view, _, _, cx| {
                                                let prov = Rc::clone(&prov_rev);
                                                let repo = repo_rev.clone();
                                                let req = (*rev_req).clone();
                                                cx.spawn(async move |this, cx| {
                                                    let res =
                                                        prov.submit_review(&repo, number, req).await;
                                                    let _ = this.update(cx, |view, cx| {
                                                        match res {
                                                            Ok(()) => {
                                                                view.status = Some(format!(
                                                                    "已提交评审到 #{number}"
                                                                ));
                                                                view.error = None;
                                                                view.error_needs_auth = false;
                                                            }
                                                            Err(err) => {
                                                                view.error_needs_auth =
                                                                    is_auth_recoverable_error(&err);
                                                                view.error = Some(err.to_string());
                                                            }
                                                        }
                                                        cx.notify();
                                                    });
                                                })
                                                .detach();
                                            })),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "{prefix}-open-{number}"
                                            )))
                                            .secondary()
                                            .xsmall()
                                            .label("打开")
                                            .on_click(move |_, _, _| {
                                                if let Some(host) = host_open.as_ref() {
                                                    let _ = host.open_url(&url);
                                                }
                                            }),
                                        ),
                                ),
                        );
                    }
                }
                ForgeSidebarMode::Issues => {
                    for issue in &self.issues {
                        let number = issue.number;
                        let url = issue.url.clone();
                        let branch_cmd = format!(
                            "git checkout -b {}",
                            branch_name_for_issue(number, &issue.title, "issue")
                        );
                        let badge = state_badge_label(issue.state, false);
                        let host_open = host_api.clone();

                        list = list.child(
                            div()
                                .p_2()
                                .rounded_md()
                                .border_1()
                                .border_color(colors.border)
                                .bg(colors.background.opacity(0.4))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(colors.foreground)
                                        .child(format!("#{} {}", issue.number, issue.title)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(badge)
                                        .child(format!("@{}", issue.author.login)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "{prefix}-branch-{number}"
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .label("Copy Branch")
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    branch_cmd.clone(),
                                                ));
                                                view.status =
                                                    Some(format!("已复制 #{number} 分支命令"));
                                                cx.notify();
                                            })),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "{prefix}-open-{number}"
                                            )))
                                            .secondary()
                                            .xsmall()
                                            .label("打开")
                                            .on_click(move |_, _, _| {
                                                if let Some(host) = host_open.as_ref() {
                                                    let _ = host.open_url(&url);
                                                }
                                            }),
                                        ),
                                ),
                        );
                    }
                }
            }

            list.into_any_element()
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(colors.sidebar)
            .child(header)
            .child(filter_bar)
            .when_some(account_bar, |panel, bar| panel.child(bar))
            .when_some(auth_banner, |panel, banner| panel.child(banner))
            .child(body)
            .when_some(self.status.clone(), |panel, msg| {
                panel.child(
                    div()
                        .flex_none()
                        .px_2p5()
                        .py_1()
                        .border_t_1()
                        .border_color(colors.sidebar_border)
                        .text_xs()
                        .text_color(colors.success)
                        .child(msg),
                )
            })
            .when(!self.error_needs_auth, |panel| {
                panel.when_some(self.error.clone(), |panel, msg| {
                    panel.child(
                        div()
                            .flex_none()
                            .px_2p5()
                            .py_1()
                            .border_t_1()
                            .border_color(colors.sidebar_border)
                            .text_xs()
                            .text_color(colors.danger)
                            .child(msg),
                    )
                })
            })
    }
}

async fn finalize_account_authentication(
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
        emails: identity.as_ref().map(|i| i.emails.clone()).unwrap_or_default(),
        orgs: identity.as_ref().map(|i| i.orgs.clone()).unwrap_or_default(),
        ssh_hosts: merged_ssh_hosts,
        is_default: existing_default,
    };
    config.upsert_account(record.clone());
    save_forge_config(&settings, &config);
    Ok(record)
}

#[allow(clippy::too_many_arguments)]
fn open_forge_auth_dialog(
    registry: &ForgeRegistry,
    host: &Arc<dyn githunk_platform::AppHost>,
    settings: Rc<PluginSettingsStore>,
    ssh_aliases: &BTreeMap<String, String>,
    active_repo: Option<&ActiveRepoInfo>,
    auth_revision: Rc<Cell<u64>>,
    on_changed: Option<Rc<dyn Fn(&mut App)>>,
    window: &mut Window,
    cx: &mut App,
) {
    let providers: Vec<Rc<dyn ForgeProvider>> = registry.providers().to_vec();
    if providers.is_empty() {
        return;
    }
    let initial_config = load_forge_config(&settings);
    sync_custom_hosts_from_config(registry, &initial_config);

    let active_target = active_repo.and_then(|repo| {
        registry.resolve_remotes_with_ssh_aliases(
            repo.remotes.iter().map(|(n, u)| (n.as_str(), u.as_str())),
            ssh_aliases,
        )
    });
    let initial_provider_idx = active_target
        .as_ref()
        .and_then(|(p, _, _)| providers.iter().position(|cand| cand.id() == p.id()))
        .unwrap_or(0);
    let initial_host = active_target
        .as_ref()
        .map(|(_, repo, _)| repo.host.clone())
        .unwrap_or_else(|| default_host_for_provider(providers[initial_provider_idx].id()));
    let initial_ssh_alias = active_target
        .as_ref()
        .and_then(|(_, _, alias)| alias.clone())
        .unwrap_or_default();
    restore_token_from_host(
        host.as_ref(),
        providers[initial_provider_idx].as_ref(),
        &initial_host,
    );

    let host_input = cx.new(|cx| {
        let mut input = InputState::new(window, cx).placeholder("github.com / gitlab.com");
        input.set_value(initial_host.clone(), window, cx);
        input
    });
    let ssh_aliases_input = cx.new(|cx| {
        let mut input =
            InputState::new(window, cx).placeholder("SSH Host 别名，如 github-work（可选，逗号分隔）");
        if !initial_ssh_alias.is_empty() {
            input.set_value(initial_ssh_alias, window, cx);
        }
        input
    });
    let pat_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder("Personal Access Token (ghp_... / glpat-...)")
            .masked(true)
    });

    #[derive(Clone, Default)]
    struct ForgeAuthDialogState {
        provider_idx: usize,
        device_challenge: Option<DeviceCodeChallenge>,
        status: Option<String>,
        error: Option<String>,
        busy: bool,
    }

    let state = cx.new(|_| ForgeAuthDialogState {
        provider_idx: initial_provider_idx,
        ..ForgeAuthDialogState::default()
    });
    let providers_rc = Rc::new(providers);
    let host_api = Arc::clone(host);
    let notify_auth_changed: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
        auth_revision.set(auth_revision.get().wrapping_add(1));
        if let Some(cb) = &on_changed {
            cb(cx);
        }
    });

    window.defer(cx, move |window, cx| {
        window.open_dialog(cx, move |dialog, _window, cx| {
            let colors = cx.theme().colors;
            let st = state.read(cx).clone();
            let provider = Rc::clone(&providers_rc[st.provider_idx]);
            let current_host = {
                let raw = host_input.read(cx).value().trim().to_owned();
                if raw.is_empty() {
                    default_host_for_provider(provider.id())
                } else {
                    raw
                }
            };
            let config = load_forge_config(&settings);
            let host_account_count = config.accounts_for_host(provider.id(), &current_host).len();
            let is_connected = host_account_count > 0 || provider.has_token(&current_host);
            let auth_method = provider.auth_method(&current_host);

            let provider_buttons: Vec<_> = providers_rc
                .iter()
                .enumerate()
                .map(|(idx, p)| {
                    let selected = idx == st.provider_idx;
                    let state = state.clone();
                    let host_input = host_input.clone();
                    let providers_rc = Rc::clone(&providers_rc);
                    let host_api = Arc::clone(&host_api);
                    let label = p.display_name().to_owned();
                    let btn = Button::new(SharedString::from(format!("forge-auth-prov-{idx}")))
                        .small()
                        .label(label);
                    let btn = if selected {
                        btn.primary()
                    } else {
                        btn.secondary()
                    };
                    btn.on_click(move |_, window, cx| {
                        let next_host = default_host_for_provider(providers_rc[idx].id());
                        restore_token_from_host(
                            host_api.as_ref(),
                            providers_rc[idx].as_ref(),
                            &next_host,
                        );
                        host_input.update(cx, |input, cx| {
                            input.set_value(next_host, window, cx);
                        });
                        state.update(cx, |s, cx| {
                            s.provider_idx = idx;
                            s.device_challenge = None;
                            s.status = None;
                            s.error = None;
                            cx.notify();
                        });
                        window.refresh();
                    })
                })
                .collect();

            let mut body = div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(div().flex().flex_row().gap_2().children(provider_buttons))
                        .child(
                            div()
                                .text_xs()
                                .text_color(if is_connected {
                                    colors.success
                                } else {
                                    colors.muted_foreground
                                })
                                .child(if host_account_count > 0 {
                                    format!("{host_account_count} 个账号已连接 ({current_host})")
                                } else if is_connected {
                                    format!("已连接 ({current_host})")
                                } else {
                                    "未连接".to_owned()
                                }),
                        ),
                );

            if !config.accounts.is_empty() {
                let mut accounts_list = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2()
                    .rounded_md()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.muted.opacity(0.35))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.muted_foreground)
                            .child(format!("已连接账号 ({})", config.accounts.len())),
                    );

                for (idx, acc) in config.accounts.iter().enumerate() {
                    let acc_id_default = acc.id.clone();
                    let acc_id_remove = acc.id.clone();
                    let acc_provider = acc.provider.clone();
                    let acc_host = acc.host.clone();
                    let acc_login = acc.login.clone();
                    let settings_default = Rc::clone(&settings);
                    let settings_remove = Rc::clone(&settings);
                    let notify_default = Rc::clone(&notify_auth_changed);
                    let notify_remove = Rc::clone(&notify_auth_changed);
                    let state_default = state.clone();
                    let state_remove = state.clone();
                    let providers_remove = Rc::clone(&providers_rc);
                    let host_api_remove = Arc::clone(&host_api);

                    let mut subtitle = format!("{} · {}", acc.provider, acc.host);
                    if acc.is_default {
                        subtitle.push_str(" · 默认");
                    }
                    if !acc.ssh_hosts.is_empty() {
                        subtitle.push_str(&format!(" · SSH: {}", acc.ssh_hosts.join(", ")));
                    }

                    accounts_list = accounts_list.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .py_0p5()
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(colors.foreground)
                                            .child(format!("@{}", acc.login)),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .truncate()
                                            .text_color(colors.muted_foreground)
                                            .child(subtitle),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .when(!acc.is_default, |row| {
                                        row.child(
                                            Button::new(SharedString::from(format!(
                                                "forge-account-default-{idx}"
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .label("设为默认")
                                            .on_click(move |_, window, cx| {
                                                let mut next = load_forge_config(&settings_default);
                                                next.set_default_account(&acc_id_default);
                                                save_forge_config(&settings_default, &next);
                                                state_default.update(cx, |s, cx| {
                                                    s.error = None;
                                                    s.status = Some(format!(
                                                        "已将 @{acc_login} 设为默认账号"
                                                    ));
                                                    cx.notify();
                                                });
                                                notify_default(cx);
                                                window.refresh();
                                            }),
                                        )
                                    })
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "forge-account-remove-{idx}"
                                        )))
                                        .danger()
                                        .xsmall()
                                        .label("断开")
                                        .on_click(move |_, window, cx| {
                                            if let Some(p) = providers_remove
                                                .iter()
                                                .find(|p| p.id() == acc_provider)
                                            {
                                                let _ = clear_account_token_from_host(
                                                    host_api_remove.as_ref(),
                                                    p.as_ref(),
                                                    &acc_host,
                                                    &acc_id_remove,
                                                );
                                            }
                                            let mut next = load_forge_config(&settings_remove);
                                            next.remove_account(&acc_id_remove);
                                            save_forge_config(&settings_remove, &next);
                                            state_remove.update(cx, |s, cx| {
                                                s.error = None;
                                                s.status = Some("已断开账号".into());
                                                cx.notify();
                                            });
                                            notify_remove(cx);
                                            window.refresh();
                                        }),
                                    ),
                            ),
                    );
                }

                body = body.child(accounts_list);
            }

            body = body
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child("Host (支持自建 GitHub Enterprise / GitLab 域名)"),
                        )
                        .child(Input::new(&host_input).small()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child("SSH Host 别名（可选，匹配 ~/.ssh/config Host）"),
                        )
                        .child(Input::new(&ssh_aliases_input).small()),
                );

            match &auth_method {
                ForgeAuthMethod::DeviceFlow => {
                    let prov_start = Rc::clone(&provider);
                    let host_start = current_host.clone();
                    let state_start = state.clone();
                    let mut oauth_row = div().flex().flex_row().gap_2().child(
                        Button::new("forge-device-start")
                            .primary()
                            .small()
                            .disabled(st.busy)
                            .label("Start OAuth Device Login")
                            .on_click(move |_, _window, cx| {
                                let prov = Rc::clone(&prov_start);
                                let host = host_start.clone();
                                let state = state_start.clone();
                                state.update(cx, |s, cx| {
                                    s.busy = true;
                                    s.error = None;
                                    s.status = Some("Requesting device code...".into());
                                    cx.notify();
                                });
                                cx.spawn(async move |cx| {
                                    let res = prov.start_device_flow(&host).await;
                                    let _ = cx.update(|cx| {
                                        state.update(cx, |s, cx| {
                                            s.busy = false;
                                            match res {
                                                Ok(challenge) => {
                                                    s.status = Some(format!(
                                                        "Enter code {} in your browser, then click Complete Sign-In.",
                                                        challenge.user_code
                                                    ));
                                                    s.device_challenge = Some(challenge);
                                                }
                                                Err(err) => {
                                                    s.error = Some(err.to_string());
                                                    s.status = None;
                                                }
                                            }
                                            cx.notify();
                                        });
                                    });
                                })
                                .detach();
                            }),
                    );

                    if let Some(challenge) = st.device_challenge.clone() {
                        let code_for_copy = challenge.user_code.clone();
                        let uri_for_open = challenge.verification_uri.clone();
                        let host_for_open = Arc::clone(&host_api);
                        oauth_row = oauth_row.child(
                            Button::new("forge-device-open")
                                .secondary()
                                .small()
                                .label(format!("Copy {} & Open Browser", challenge.user_code))
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        code_for_copy.clone(),
                                    ));
                                    let _ = host_for_open.open_url(&uri_for_open);
                                }),
                        );

                        let prov_poll = Rc::clone(&provider);
                        let host_poll = current_host.clone();
                        let dev_code = challenge.device_code.clone();
                        let state_poll = state.clone();
                        let host_api_poll = Arc::clone(&host_api);
                        let settings_poll = Rc::clone(&settings);
                        let ssh_input_poll = ssh_aliases_input.clone();
                        let notify_poll = Rc::clone(&notify_auth_changed);
                        oauth_row = oauth_row.child(
                            Button::new("forge-device-poll")
                                .primary()
                                .small()
                                .disabled(st.busy)
                                .label("Complete Sign-In")
                                .on_click(move |_, _window, cx| {
                                    let prov = Rc::clone(&prov_poll);
                                    let host = host_poll.clone();
                                    let dev_code = dev_code.clone();
                                    let state = state_poll.clone();
                                    let host_api = Arc::clone(&host_api_poll);
                                    let settings = Rc::clone(&settings_poll);
                                    let ssh_hosts = parse_ssh_aliases_input(
                                        ssh_input_poll.read(cx).value().as_ref(),
                                    );
                                    let notify_poll = Rc::clone(&notify_poll);
                                    state.update(cx, |s, cx| {
                                        s.busy = true;
                                        s.error = None;
                                        cx.notify();
                                    });
                                    cx.spawn(async move |cx| {
                                        let res = prov.poll_device_flow(&host, &dev_code).await;
                                        match res {
                                            Ok(DevicePollOutcome::Authorized(set)) => {
                                                let saved = finalize_account_authentication(
                                                    host_api,
                                                    prov,
                                                    host,
                                                    set,
                                                    ssh_hosts,
                                                    settings,
                                                )
                                                .await;
                                                let _ = cx.update(|cx| {
                                                    let mut authed = false;
                                                    state.update(cx, |s, cx| {
                                                        s.busy = false;
                                                        match saved {
                                                            Ok(acc) => {
                                                                authed = true;
                                                                s.device_challenge = None;
                                                                s.status = Some(format!(
                                                                    "已连接账号 @{} ({})",
                                                                    acc.login, acc.host
                                                                ));
                                                            }
                                                            Err(err) => s.error = Some(err),
                                                        }
                                                        cx.notify();
                                                    });
                                                    if authed {
                                                        notify_poll(cx);
                                                    }
                                                });
                                            }
                                            other => {
                                                let _ = cx.update(|cx| {
                                                    state.update(cx, |s, cx| {
                                                        s.busy = false;
                                                        match other {
                                                            Ok(DevicePollOutcome::Pending) => {
                                                                s.status = Some(
                                                                    "Waiting for browser authorization..."
                                                                        .into(),
                                                                );
                                                            }
                                                            Ok(DevicePollOutcome::SlowDown {
                                                                next_interval_secs,
                                                            }) => {
                                                                s.status = Some(format!(
                                                                    "Please wait {next_interval_secs}s and retry."
                                                                ));
                                                            }
                                                            Ok(DevicePollOutcome::Denied) => {
                                                                s.device_challenge = None;
                                                                s.error = Some(
                                                                    "Authorization was denied."
                                                                        .into(),
                                                                );
                                                            }
                                                            Ok(DevicePollOutcome::Expired) => {
                                                                s.device_challenge = None;
                                                                s.error = Some(
                                                                    "Device code expired. Start again."
                                                                        .into(),
                                                                );
                                                            }
                                                            Err(err) => {
                                                                s.error = Some(err.to_string())
                                                            }
                                                            Ok(DevicePollOutcome::Authorized(_)) => {
                                                                unreachable!()
                                                            }
                                                        }
                                                        cx.notify();
                                                    });
                                                });
                                            }
                                        }
                                    })
                                    .detach();
                                }),
                        );
                    }
                    body = body.child(oauth_row);
                }
                ForgeAuthMethod::PkceLoopback => {
                    #[cfg(not(target_family = "wasm"))]
                    {
                        let prov_pkce = Rc::clone(&provider);
                        let host_pkce = current_host.clone();
                        let state_pkce = state.clone();
                        let host_api_pkce = Arc::clone(&host_api);
                        let settings_pkce = Rc::clone(&settings);
                        let ssh_input_pkce = ssh_aliases_input.clone();
                        let notify_pkce = Rc::clone(&notify_auth_changed);
                        body = body.child(
                            Button::new("forge-pkce-start")
                                .primary()
                                .small()
                                .disabled(st.busy)
                                .label(format!(
                                    "Sign in with {} (Browser OAuth PKCE)",
                                    provider.display_name()
                                ))
                                .on_click(move |_, _window, cx| {
                                    let prov = Rc::clone(&prov_pkce);
                                    let host = host_pkce.clone();
                                    let state = state_pkce.clone();
                                    let host_api = Arc::clone(&host_api_pkce);
                                    let settings = Rc::clone(&settings_pkce);
                                    let ssh_hosts = parse_ssh_aliases_input(
                                        ssh_input_pkce.read(cx).value().as_ref(),
                                    );
                                    let notify_pkce = Rc::clone(&notify_pkce);
                                    let pkce = githunk_plugin_forge_api::PkceChallenge::generate();
                                    let listener = match githunk_plugin_forge_api::auth::LoopbackOAuthListener::bind() {
                                        Ok(l) => l,
                                        Err(err) => {
                                            state.update(cx, |s, cx| {
                                                s.error = Some(err.to_string());
                                                cx.notify();
                                            });
                                            return;
                                        }
                                    };
                                    let redirect_uri = listener.redirect_uri().to_owned();
                                    let auth_url = match prov.build_pkce_authorize_url(
                                        &host,
                                        &redirect_uri,
                                        &pkce,
                                    ) {
                                        Ok(url) => url,
                                        Err(err) => {
                                            state.update(cx, |s, cx| {
                                                s.error = Some(err.to_string());
                                                cx.notify();
                                            });
                                            return;
                                        }
                                    };
                                    if let Err(err) = host_api.open_url(&auth_url) {
                                        state.update(cx, |s, cx| {
                                            s.error = Some(err.to_string());
                                            cx.notify();
                                        });
                                        return;
                                    }
                                    state.update(cx, |s, cx| {
                                        s.busy = true;
                                        s.error = None;
                                        s.status = Some(
                                            "Waiting for browser OAuth callback...".into(),
                                        );
                                        cx.notify();
                                    });
                                    let expected_state = pkce.state.clone();
                                    let verifier = pkce.verifier.clone();
                                    cx.spawn(async move |cx| {
                                        let code_res = cx
                                            .background_executor()
                                            .spawn(async move {
                                                listener.wait_for_code(
                                                    &expected_state,
                                                    std::time::Duration::from_secs(180),
                                                )
                                            })
                                            .await;
                                        let token_res = match code_res {
                                            Ok(code) => {
                                                prov.exchange_pkce_code(
                                                    &host,
                                                    &redirect_uri,
                                                    &code,
                                                    &verifier,
                                                )
                                                .await
                                            }
                                            Err(err) => Err(err),
                                        };
                                        let saved = match token_res {
                                            Ok(set) => {
                                                finalize_account_authentication(
                                                    host_api,
                                                    prov,
                                                    host,
                                                    set,
                                                    ssh_hosts,
                                                    settings,
                                                )
                                                .await
                                            }
                                            Err(err) => Err(err.to_string()),
                                        };
                                        let _ = cx.update(|cx| {
                                            let mut authed = false;
                                            state.update(cx, |s, cx| {
                                                s.busy = false;
                                                match saved {
                                                    Ok(acc) => {
                                                        authed = true;
                                                        s.status = Some(format!(
                                                            "已连接账号 @{} ({})",
                                                            acc.login, acc.host
                                                        ));
                                                    }
                                                    Err(err) => {
                                                        s.error = Some(err);
                                                        s.status = None;
                                                    }
                                                }
                                                cx.notify();
                                            });
                                            if authed {
                                                notify_pkce(cx);
                                            }
                                        });
                                    })
                                    .detach();
                                }),
                        );
                    }
                    #[cfg(target_family = "wasm")]
                    {
                        body = body.child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child("Local loopback OAuth is desktop-only; use a Personal Access Token below in Web mode."),
                        );
                    }
                }
                ForgeAuthMethod::PatFallback { create_token_url } => {
                    let url = create_token_url.clone();
                    let host_open = Arc::clone(&host_api);
                    body = body.child(
                        Button::new("forge-open-pat-url")
                            .secondary()
                            .small()
                            .label("Create Personal Access Token in Browser")
                            .on_click(move |_, _, _| {
                                let _ = host_open.open_url(&url);
                            }),
                    );
                }
            }

            let prov_save = Rc::clone(&provider);
            let host_save = current_host.clone();
            let pat_save = pat_input.clone();
            let ssh_save = ssh_aliases_input.clone();
            let state_save = state.clone();
            let host_api_save = Arc::clone(&host_api);
            let settings_save = Rc::clone(&settings);
            let notify_save = Rc::clone(&notify_auth_changed);

            let prov_clear = Rc::clone(&provider);
            let host_clear = current_host.clone();
            let state_clear = state.clone();
            let host_api_clear = Arc::clone(&host_api);
            let notify_clear = Rc::clone(&notify_auth_changed);

            body = body
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child("Personal Access Token (Self-Hosted / Multi-Account)"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_2()
                                .child(div().flex_1().child(Input::new(&pat_input).small()))
                                .child(
                                    Button::new("forge-pat-save")
                                        .secondary()
                                        .small()
                                        .disabled(st.busy)
                                        .label("添加 / 保存账号")
                                        .on_click(move |_, window, cx| {
                                            let token =
                                                pat_save.read(cx).value().trim().to_owned();
                                            if token.is_empty() {
                                                state_save.update(cx, |s, cx| {
                                                    s.error =
                                                        Some("Token cannot be empty.".into());
                                                    cx.notify();
                                                });
                                                return;
                                            }
                                            let ssh_hosts = parse_ssh_aliases_input(
                                                ssh_save.read(cx).value().as_ref(),
                                            );
                                            let set = OAuthTokenSet {
                                                access_token: token,
                                                refresh_token: None,
                                                token_type: "bearer".into(),
                                                scope: None,
                                                expires_at_unix: None,
                                            };
                                            pat_save.update(cx, |input, cx| {
                                                input.set_value("", window, cx);
                                            });
                                            state_save.update(cx, |s, cx| {
                                                s.busy = true;
                                                s.error = None;
                                                s.status = Some("正在验证账号信息...".into());
                                                cx.notify();
                                            });
                                            let prov = Rc::clone(&prov_save);
                                            let host = host_save.clone();
                                            let host_api = Arc::clone(&host_api_save);
                                            let settings = Rc::clone(&settings_save);
                                            let state = state_save.clone();
                                            let notify = Rc::clone(&notify_save);
                                            cx.spawn(async move |cx| {
                                                let saved = finalize_account_authentication(
                                                    host_api,
                                                    prov,
                                                    host,
                                                    set,
                                                    ssh_hosts,
                                                    settings,
                                                )
                                                .await;
                                                let _ = cx.update(|cx| {
                                                    let mut ok = false;
                                                    state.update(cx, |s, cx| {
                                                        s.busy = false;
                                                        match saved {
                                                            Ok(acc) => {
                                                                ok = true;
                                                                s.error = None;
                                                                s.status = Some(format!(
                                                                    "已保存账号 @{} ({})",
                                                                    acc.login, acc.host
                                                                ));
                                                            }
                                                            Err(err) => {
                                                                s.error = Some(err);
                                                                s.status = None;
                                                            }
                                                        }
                                                        cx.notify();
                                                    });
                                                    if ok {
                                                        notify(cx);
                                                    }
                                                });
                                            })
                                            .detach();
                                        }),
                                ),
                        ),
                )
                .when(is_connected && host_account_count == 0, |el| {
                    el.child(
                        Button::new("forge-disconnect")
                            .danger()
                            .small()
                            .label(format!("Disconnect {current_host}"))
                            .on_click(move |_, window, cx| {
                                let res = clear_token_from_host(
                                    host_api_clear.as_ref(),
                                    prov_clear.as_ref(),
                                    &host_clear,
                                );
                                let ok = res.is_ok();
                                state_clear.update(cx, |s, cx| {
                                    match res {
                                        Ok(()) => {
                                            s.error = None;
                                            s.status = Some("Disconnected.".into());
                                        }
                                        Err(err) => s.error = Some(err),
                                    }
                                    cx.notify();
                                });
                                if ok {
                                    notify_clear(cx);
                                }
                                window.refresh();
                            }),
                    )
                })
                .when_some(st.status, |el, msg| {
                    el.child(div().text_xs().text_color(colors.success).child(msg))
                })
                .when_some(st.error, |el, msg| {
                    el.child(div().text_xs().text_color(colors.danger).child(msg))
                });

            dialog
                .width(px(580.0))
                .title("管理 GitHub / GitLab 多账号")
                .child(body)
                .footer(
                    DialogFooter::new().child(DialogClose::new().trigger(|b| b.label("Close"))),
                )
        });
    });
}

/// Parses a user-entered remote repository URL or `owner/repo` slug (including
/// nested GitLab groups) into a resolved [`ForgeProvider`] and [`ForgeRepoRef`].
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
        if let Some(resolved) =
            registry.resolve_remotes_with_ssh_aliases(std::iter::once(("origin", trimmed)), ssh_aliases)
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

#[allow(clippy::too_many_arguments)]
fn open_forge_remote_repo_dialog(
    registry: &Rc<ForgeRegistry>,
    host: &Arc<dyn githunk_platform::AppHost>,
    settings: Rc<PluginSettingsStore>,
    ssh_aliases: &Rc<BTreeMap<String, String>>,
    router: Rc<dyn githunk_backend::BackendRouter>,
    open_repository: Rc<dyn Fn(githunk_git_types::RepoOrigin, PathBuf, &mut App)>,
    window: &mut Window,
    cx: &mut App,
) {
    let providers: Vec<Rc<dyn ForgeProvider>> = registry.providers().to_vec();
    if providers.is_empty() {
        return;
    }
    let initial_config = load_forge_config(&settings);
    sync_custom_hosts_from_config(registry, &initial_config);

    let initial_host = default_host_for_provider(providers[0].id());
    let repo_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(t!("forge.remote_repo.input_placeholder").to_string())
    });
    let host_input = cx.new(|cx| {
        let mut input = InputState::new(window, cx).placeholder(initial_host.clone());
        input.set_value(initial_host.clone(), window, cx);
        input
    });

    #[derive(Clone, Default)]
    struct RemoteRepoDialogState {
        provider_idx: usize,
        busy: bool,
        status: Option<String>,
        error: Option<String>,
    }

    let state = cx.new(|_| RemoteRepoDialogState::default());
    let registry_rc = Rc::clone(registry);
    let ssh_aliases_rc = Rc::clone(ssh_aliases);
    let providers_rc = Rc::new(providers);
    let host_api = Arc::clone(host);

    window.defer(cx, move |window, cx| {
        window.open_dialog(cx, move |dialog, _window, cx| {
            let colors = cx.theme().colors;
            let st = state.read(cx).clone();
            let selected_provider = Rc::clone(&providers_rc[st.provider_idx]);

            let provider_buttons: Vec<_> = providers_rc
                .iter()
                .enumerate()
                .map(|(idx, p)| {
                    let selected = idx == st.provider_idx;
                    let state = state.clone();
                    let host_input = host_input.clone();
                    let providers_rc = Rc::clone(&providers_rc);
                    let label = p.display_name().to_owned();
                    let btn = Button::new(SharedString::from(format!("forge-remote-prov-{idx}")))
                        .small()
                        .disabled(st.busy)
                        .label(label);
                    let btn = if selected { btn.primary() } else { btn.secondary() };
                    btn.on_click(move |_, window, cx| {
                        let next_host = default_host_for_provider(providers_rc[idx].id());
                        host_input.update(cx, |input, cx| {
                            input.set_value(next_host, window, cx);
                        });
                        state.update(cx, |s, cx| {
                            s.provider_idx = idx;
                            s.error = None;
                            s.status = None;
                            cx.notify();
                        });
                        window.refresh();
                    })
                })
                .collect();

            let body = div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(t!("forge.remote_repo.subtitle").to_string()),
                )
                .child(div().flex().flex_row().gap_2().children(provider_buttons))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(t!("forge.remote_repo.input_label").to_string()),
                        )
                        .child(Input::new(&repo_input).small()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(t!("forge.remote_repo.host_label").to_string()),
                        )
                        .child(Input::new(&host_input).small()),
                )
                .when_some(st.status, |el, msg| {
                    el.child(div().text_xs().text_color(colors.muted_foreground).child(msg))
                })
                .when_some(st.error, |el, msg| {
                    el.child(div().text_xs().text_color(colors.danger).child(msg))
                });

            let state_submit = state.clone();
            let repo_input_submit = repo_input.clone();
            let host_input_submit = host_input.clone();
            let registry_submit = Rc::clone(&registry_rc);
            let ssh_submit = Rc::clone(&ssh_aliases_rc);
            let settings_submit = Rc::clone(&settings);
            let host_api_submit = Arc::clone(&host_api);
            let router_submit = Rc::clone(&router);
            let open_repo_submit = Rc::clone(&open_repository);
            let selected_provider_id = selected_provider.id().to_owned();

            let connect_label = if st.busy {
                t!("forge.remote_repo.connecting").to_string()
            } else {
                t!("forge.remote_repo.connect").to_string()
            };

            dialog
                .width(px(520.0))
                .title(t!("forge.remote_repo.title").to_string())
                .child(body)
                .footer(
                    DialogFooter::new()
                        .child(
                            DialogClose::new().trigger(|b| {
                                b.label(t!("common.cancel").to_string()).disabled(st.busy)
                            }),
                        )
                        .child(
                            Button::new("forge-remote-repo-connect")
                                .primary()
                                .small()
                                .disabled(st.busy)
                                .label(connect_label)
                                .on_click(move |_, window, cx| {
                                    let raw_repo = repo_input_submit.read(cx).value().to_string();
                                    let raw_host = host_input_submit.read(cx).value().to_string();
                                    let config = load_forge_config(&settings_submit);
                                    sync_custom_hosts_from_config(&registry_submit, &config);
                                    let parsed = parse_remote_repo_input(
                                        &registry_submit,
                                        &raw_repo,
                                        &selected_provider_id,
                                        Some(&raw_host),
                                        &ssh_submit,
                                    );
                                    let (provider, repo_ref, ssh_alias) = match parsed {
                                        Ok(res) => res,
                                        Err(err) => {
                                            state_submit.update(cx, |s, cx| {
                                                s.error = Some(err);
                                                s.status = None;
                                                cx.notify();
                                            });
                                            return;
                                        }
                                    };

                                    let binding_key = repo_binding_key(&repo_ref);
                                    let host_accounts =
                                        config.accounts_for_host(provider.id(), &repo_ref.host);
                                    let resolved_account = resolve_account_for_repo(
                                        &config,
                                        &repo_ref,
                                        &[binding_key.as_str()],
                                        ssh_alias.as_deref(),
                                        None,
                                    );
                                    restore_account_token_from_host(
                                        host_api_submit.as_ref(),
                                        provider.as_ref(),
                                        &repo_ref.host,
                                        resolved_account.map(|r| r.account.id.as_str()),
                                        host_accounts.len() <= 1,
                                    );

                                    let origin = githunk_plugin_forge_vfs::forge_virtual_origin(
                                        &repo_ref,
                                        None,
                                    );
                                    let virtual_path =
                                        githunk_plugin_forge_vfs::forge_virtual_path(&repo_ref);

                                    state_submit.update(cx, |s, cx| {
                                        s.busy = true;
                                        s.error = None;
                                        s.status = Some(
                                            t!("forge.remote_repo.connecting").to_string(),
                                        );
                                        cx.notify();
                                    });

                                    let router = Rc::clone(&router_submit);
                                    let open_repo = Rc::clone(&open_repo_submit);
                                    let state_done = state_submit.clone();
                                    window
                                        .spawn(cx, async move |cx| {
                                            let connect_res = router.connect(origin.clone()).await;
                                            let _ = cx.update(|window, cx| match connect_res {
                                                Ok(_) => {
                                                    window.close_dialog(cx);
                                                    (open_repo)(origin, virtual_path, cx);
                                                }
                                                Err(err) => {
                                                    state_done.update(cx, |s, cx| {
                                                        s.busy = false;
                                                        s.status = None;
                                                        s.error = Some(err.to_string());
                                                        cx.notify();
                                                    });
                                                }
                                            });
                                        })
                                        .detach();
                                }),
                        ),
                )
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use githunk_review_ledger::{ReviewCategory, ReviewComment, ReviewSeverity};
    use std::path::PathBuf;
    use std::sync::Mutex;

    struct MemorySecretHost {
        secrets: Mutex<std::collections::HashMap<String, String>>,
    }

    impl MemorySecretHost {
        fn new() -> Self {
            Self {
                secrets: Mutex::new(std::collections::HashMap::new()),
            }
        }
    }

    impl githunk_platform::AppHost for MemorySecretHost {
        fn capabilities(&self) -> githunk_platform::HostCapabilities {
            githunk_platform::HostCapabilities::desktop()
        }

        fn get_secret(&self, key: &str) -> Result<Option<String>, githunk_platform::PlatformError> {
            Ok(self.secrets.lock().expect("lock").get(key).cloned())
        }

        fn set_secret(
            &self,
            key: &str,
            value: &str,
        ) -> Result<(), githunk_platform::PlatformError> {
            self.secrets
                .lock()
                .expect("lock")
                .insert(key.to_owned(), value.to_owned());
            Ok(())
        }

        fn delete_secret(&self, key: &str) -> Result<(), githunk_platform::PlatformError> {
            self.secrets.lock().expect("lock").remove(key);
            Ok(())
        }
    }

    struct DummyForgeProvider {
        tokens: Mutex<std::collections::HashMap<String, String>>,
    }

    impl DummyForgeProvider {
        fn new() -> Self {
            Self {
                tokens: Mutex::new(std::collections::HashMap::new()),
            }
        }
    }

    impl ForgeProvider for DummyForgeProvider {
        fn id(&self) -> &'static str {
            "dummy"
        }

        fn display_name(&self) -> &'static str {
            "DummyForge"
        }

        fn capabilities(&self) -> githunk_plugin_forge_api::ForgeCapabilities {
            githunk_plugin_forge_api::ForgeCapabilities::default()
        }

        fn auth_method(&self, _host: &str) -> ForgeAuthMethod {
            ForgeAuthMethod::DeviceFlow
        }

        fn match_remote(&self, remote_url: &str) -> Option<ForgeRepoRef> {
            remote_url
                .strip_prefix("git@dummy.example:")
                .map(|rest| ForgeRepoRef {
                    provider_id: "dummy".into(),
                    host: "dummy.example".into(),
                    namespace: "org".into(),
                    name: rest.trim_end_matches(".git").to_owned(),
                })
        }

        fn set_token(&self, host: &str, token: Option<String>) {
            let mut guard = self.tokens.lock().expect("lock");
            match token {
                Some(tok) => {
                    guard.insert(host.to_owned(), tok);
                }
                None => {
                    guard.remove(host);
                }
            }
        }

        fn has_token(&self, host: &str) -> bool {
            self.tokens.lock().expect("lock").contains_key(host)
        }

        fn list_pull_requests(
            &self,
            _repo: &ForgeRepoRef,
            _query: ListPrQuery,
        ) -> githunk_plugin_forge_api::ForgeFuture<Vec<PullRequestSummary>> {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn get_pull_request(
            &self,
            _repo: &ForgeRepoRef,
            _number: u64,
        ) -> githunk_plugin_forge_api::ForgeFuture<githunk_plugin_forge_api::PullRequestDetail>
        {
            Box::pin(async {
                Err(githunk_plugin_forge_api::ForgeError::Unsupported(
                    "stub".into(),
                ))
            })
        }

        fn create_pull_request(
            &self,
            _repo: &ForgeRepoRef,
            _request: CreatePrRequest,
        ) -> githunk_plugin_forge_api::ForgeFuture<PullRequestSummary> {
            Box::pin(async {
                Err(githunk_plugin_forge_api::ForgeError::Unsupported(
                    "stub".into(),
                ))
            })
        }

        fn submit_review(
            &self,
            _repo: &ForgeRepoRef,
            _number: u64,
            _request: SubmitReviewRequest,
        ) -> githunk_plugin_forge_api::ForgeFuture<()> {
            Box::pin(async { Ok(()) })
        }

        fn list_issues(
            &self,
            _repo: &ForgeRepoRef,
            _query: ListIssueQuery,
        ) -> githunk_plugin_forge_api::ForgeFuture<Vec<IssueSummary>> {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn get_issue(
            &self,
            _repo: &ForgeRepoRef,
            _number: u64,
        ) -> githunk_plugin_forge_api::ForgeFuture<githunk_plugin_forge_api::IssueDetail> {
            Box::pin(async {
                Err(githunk_plugin_forge_api::ForgeError::Unsupported(
                    "stub".into(),
                ))
            })
        }

        fn create_issue(
            &self,
            _repo: &ForgeRepoRef,
            _request: CreateIssueRequest,
        ) -> githunk_plugin_forge_api::ForgeFuture<IssueSummary> {
            Box::pin(async {
                Err(githunk_plugin_forge_api::ForgeError::Unsupported(
                    "stub".into(),
                ))
            })
        }
    }

    #[test]
    fn keychain_token_persist_restore_and_clear_roundtrip() {
        let host = MemorySecretHost::new();
        let provider = DummyForgeProvider::new();
        let token_set = OAuthTokenSet {
            access_token: "tok_secret_123".into(),
            refresh_token: Some("ref_456".into()),
            token_type: "bearer".into(),
            scope: Some("repo".into()),
            expires_at_unix: Some(1_999_999_999),
        };

        assert!(!restore_token_from_host(&host, &provider, "dummy.example"));
        persist_token_set_to_host(&host, &provider, "dummy.example", &token_set)
            .expect("persist token");
        assert!(provider.has_token("dummy.example"));

        let fresh_provider = DummyForgeProvider::new();
        assert!(!fresh_provider.has_token("dummy.example"));
        assert!(restore_token_from_host(
            &host,
            &fresh_provider,
            "dummy.example"
        ));
        assert!(fresh_provider.has_token("dummy.example"));

        clear_token_from_host(&host, &fresh_provider, "dummy.example").expect("clear token");
        assert!(!fresh_provider.has_token("dummy.example"));
        assert!(!restore_token_from_host(
            &host,
            &fresh_provider,
            "dummy.example"
        ));
    }

    #[test]
    fn review_ledger_comments_convert_to_forge_inline_review_submission() {
        let comments = vec![
            ReviewComment {
                id: "1".into(),
                path: "src/lib.rs".into(),
                side: Some("modified".into()),
                start_line: Some(10),
                end_line: Some(14),
                severity: ReviewSeverity::Blocker,
                category: ReviewCategory::Bug,
                body: "Avoid unwrap here".into(),
                target_author: None,
                resolved: false,
                created_at: 1,
            },
            ReviewComment {
                id: "2".into(),
                path: "src/lib.rs".into(),
                side: Some("modified".into()),
                start_line: Some(20),
                end_line: Some(20),
                severity: ReviewSeverity::Note,
                category: ReviewCategory::General,
                body: "Already fixed".into(),
                target_author: None,
                resolved: true,
                created_at: 2,
            },
        ];

        let req = build_submit_review_request_from_comments(
            "Looks close".into(),
            ReviewDecision::RequestChanges,
            Some("abc1234".into()),
            &comments,
        );
        assert_eq!(req.decision, ReviewDecision::RequestChanges);
        assert_eq!(req.commit_id.as_deref(), Some("abc1234"));
        assert_eq!(req.inline_comments.len(), 1);
        assert_eq!(req.inline_comments[0].path, "src/lib.rs");
        assert_eq!(req.inline_comments[0].line, 14);
        assert!(req.inline_comments[0].body.contains("Avoid unwrap here"));
    }

    #[test]
    fn forge_plugin_emits_commands_ui_items_and_autolink_decorations() {
        let plugin = ForgePlugin::new().with_provider(Rc::new(DummyForgeProvider::new()));
        let host: Arc<dyn githunk_platform::AppHost> = Arc::new(MemorySecretHost::new());
        let router: Rc<dyn githunk_backend::BackendRouter> = Rc::new(
            githunk_backend::CompositeBackendRouter::new(githunk_git_types::RepoOrigin::Local),
        );

        let services = Rc::new(githunk_plugin_api::ServiceRegistry::new());
        let settings = Rc::new(githunk_plugin_api::PluginSettingsStore::default());

        let no_repo_ctx = PluginReadContext {
            active_repo: None,
            host: &host,
            router: &router,
            services: &services,
            settings: &settings,
        };
        assert!(plugin.origin_backend().is_some());

        let cmds_without_repo = plugin.commands(&no_repo_ctx);
        assert_eq!(cmds_without_repo.len(), 4);
        assert!(!cmds_without_repo[0].disabled);
        assert!(!cmds_without_repo[1].disabled);
        assert!(cmds_without_repo[2].disabled);
        assert!(cmds_without_repo[3].disabled);

        let hub_items = plugin.ui_items(UiSlot::HubHeader, &no_repo_ctx);
        assert_eq!(hub_items.len(), 2);
        assert_eq!(hub_items[0].id, ForgePlugin::CMD_OPEN_REMOTE_REPO);
        assert_eq!(hub_items[1].id, ForgePlugin::CMD_AUTH);

        let with_repo_ctx = PluginReadContext {
            active_repo: Some(ActiveRepoInfo {
                origin: githunk_git_types::RepoOrigin::Local,
                worktree_path: PathBuf::from("/tmp/repo"),
                remotes: vec![("origin".into(), "git@dummy.example:repo.git".into())],
                head_branch: Some("main".into()),
            }),
            host: &host,
            router: &router,
            services: &services,
            settings: &settings,
        };
        let cmds_with_repo = plugin.commands(&with_repo_ctx);
        assert!(!cmds_with_repo[1].disabled);
        assert!(!cmds_with_repo[2].disabled);
        assert!(!cmds_with_repo[3].disabled);

        let toolbar_items = plugin.ui_items(UiSlot::RepoToolbar, &with_repo_ctx);
        assert_eq!(toolbar_items.len(), 1);
        assert_eq!(toolbar_items[0].id, ForgePlugin::CMD_AUTH);
        assert!(toolbar_items[0].label.contains("DummyForge"));

        let decs = plugin.decorate_text("Fixes #123 and !45", &with_repo_ctx);
        assert_eq!(decs.len(), 2);
        assert_eq!(decs[0].label, "Fixes #123");
        assert!(
            decs[0]
                .url
                .as_deref()
                .is_some_and(|u| u.ends_with("/issues/123"))
        );
        assert_eq!(decs[1].label, "!45");
        assert!(
            decs[1]
                .url
                .as_deref()
                .is_some_and(|u| u.ends_with("/-/merge_requests/45"))
        );
    }

    #[gpui_kit::test]
    fn forge_plugin_registers_sidebar_views_on_mount(cx: &mut gpui_kit::TestAppContext) {
        let mut host = githunk_plugin_api::PluginHost::new();
        host.register(Rc::new(
            ForgePlugin::new().with_provider(Rc::new(DummyForgeProvider::new())),
        ));
        cx.update(|cx| {
            host.mount_all(cx).expect("mount forge plugin");
        });
        let sidebar_views = host.views_for_slot(ViewSlot::SidebarSection);
        let ids: Vec<&str> = sidebar_views.iter().map(|v| v.id).collect();
        assert_eq!(
            ids,
            vec![ForgePlugin::VIEW_PULL_REQUESTS, ForgePlugin::VIEW_ISSUES]
        );
    }

    #[test]
    fn forge_context_provider_supports_compile_time_injection_and_service_key_degradation() {
        let remotes = vec![("origin".to_owned(), "git@dummy.example:repo.git".to_owned())];

        let services = githunk_plugin_api::ServiceRegistry::new();
        assert!(services.get::<ForgeContextKey>().is_none());

        struct MockAiReviewConsumer {
            forge: Option<Rc<dyn ForgeContextProvider>>,
        }
        impl MockAiReviewConsumer {
            fn target_slug(&self, remotes: &[(String, String)]) -> Option<String> {
                self.forge
                    .as_ref()
                    .and_then(|svc| svc.resolve_repo_for_remotes(remotes))
                    .map(|r| r.full_name())
            }
        }

        let plugin = ForgePlugin::new().with_provider(Rc::new(DummyForgeProvider::new()));
        let injected = MockAiReviewConsumer {
            forge: Some(plugin.context_service()),
        };
        assert_eq!(injected.target_slug(&remotes).as_deref(), Some("org/repo"));

        services.provide::<ForgeContextKey>(plugin.context_service());
        let discovered = services.get::<ForgeContextKey>().unwrap();
        assert_eq!(discovered.provider_names(), vec!["DummyForge".to_owned()]);
        assert_eq!(
            discovered
                .resolve_repo_for_remotes(&remotes)
                .map(|r| r.full_name())
                .as_deref(),
            Some("org/repo")
        );
    }

    struct RateLimitedThenAuthedProvider {
        tokens: Mutex<std::collections::HashMap<String, String>>,
    }

    impl RateLimitedThenAuthedProvider {
        fn new() -> Self {
            Self {
                tokens: Mutex::new(std::collections::HashMap::new()),
            }
        }
    }

    impl ForgeProvider for RateLimitedThenAuthedProvider {
        fn id(&self) -> &'static str {
            "github"
        }

        fn display_name(&self) -> &'static str {
            "GitHub"
        }

        fn capabilities(&self) -> githunk_plugin_forge_api::ForgeCapabilities {
            githunk_plugin_forge_api::ForgeCapabilities::default()
        }

        fn auth_method(&self, _host: &str) -> ForgeAuthMethod {
            ForgeAuthMethod::DeviceFlow
        }

        fn match_remote(&self, remote_url: &str) -> Option<ForgeRepoRef> {
            remote_url.strip_prefix("git@github.com:").map(|rest| {
                let clean = rest.trim_end_matches(".git");
                let (ns, name) = clean.split_once('/').unwrap_or(("org", clean));
                ForgeRepoRef {
                    provider_id: "github".into(),
                    host: "github.com".into(),
                    namespace: ns.to_owned(),
                    name: name.to_owned(),
                }
            })
        }

        fn set_token(&self, host: &str, token: Option<String>) {
            let mut guard = self.tokens.lock().expect("lock");
            match token {
                Some(tok) => {
                    guard.insert(host.to_owned(), tok);
                }
                None => {
                    guard.remove(host);
                }
            }
        }

        fn has_token(&self, host: &str) -> bool {
            self.tokens.lock().expect("lock").contains_key(host)
        }

        fn list_pull_requests(
            &self,
            _repo: &ForgeRepoRef,
            _query: ListPrQuery,
        ) -> githunk_plugin_forge_api::ForgeFuture<Vec<PullRequestSummary>> {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn get_pull_request(
            &self,
            _repo: &ForgeRepoRef,
            _number: u64,
        ) -> githunk_plugin_forge_api::ForgeFuture<githunk_plugin_forge_api::PullRequestDetail>
        {
            Box::pin(async { Err(ForgeError::Unsupported("stub".into())) })
        }

        fn create_pull_request(
            &self,
            _repo: &ForgeRepoRef,
            _request: CreatePrRequest,
        ) -> githunk_plugin_forge_api::ForgeFuture<PullRequestSummary> {
            Box::pin(async { Err(ForgeError::Unsupported("stub".into())) })
        }

        fn submit_review(
            &self,
            _repo: &ForgeRepoRef,
            _number: u64,
            _request: SubmitReviewRequest,
        ) -> githunk_plugin_forge_api::ForgeFuture<()> {
            Box::pin(async { Ok(()) })
        }

        fn list_issues(
            &self,
            repo: &ForgeRepoRef,
            _query: ListIssueQuery,
        ) -> githunk_plugin_forge_api::ForgeFuture<Vec<IssueSummary>> {
            let authed = self.has_token(&repo.host);
            let url = format!("https://{}/{}/issues/42", repo.host, repo.full_name());
            Box::pin(async move {
                if !authed {
                    return Err(ForgeError::RateLimited("API rate limit exceeded".into()));
                }
                Ok(vec![IssueSummary {
                    number: 42,
                    title: "Fix rate limit UX".into(),
                    state: ForgeItemState::Open,
                    author: githunk_plugin_forge_api::ForgeUser {
                        login: "octocat".into(),
                        display_name: None,
                        avatar_url: None,
                    },
                    labels: Vec::new(),
                    assignees: Vec::new(),
                    comments_count: 0,
                    url,
                    created_at: "2026-12-20T00:00:00Z".into(),
                    updated_at: "2026-12-20T00:00:00Z".into(),
                }])
            })
        }

        fn get_issue(
            &self,
            _repo: &ForgeRepoRef,
            _number: u64,
        ) -> githunk_plugin_forge_api::ForgeFuture<githunk_plugin_forge_api::IssueDetail> {
            Box::pin(async { Err(ForgeError::Unsupported("stub".into())) })
        }

        fn create_issue(
            &self,
            _repo: &ForgeRepoRef,
            _request: CreateIssueRequest,
        ) -> githunk_plugin_forge_api::ForgeFuture<IssueSummary> {
            Box::pin(async { Err(ForgeError::Unsupported("stub".into())) })
        }
    }

    #[gpui_kit::test]
    fn forge_sidebar_shows_ratelimit_banner_and_refreshes_after_auth(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;

        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        });

        let provider: Rc<dyn ForgeProvider> = Rc::new(RateLimitedThenAuthedProvider::new());
        let mut registry = ForgeRegistry::new();
        registry.register(Rc::clone(&provider));
        let registry = Rc::new(registry);
        let auth_revision = Rc::new(Cell::new(0u64));
        let ssh_aliases = Rc::new(BTreeMap::new());
        let settings = Rc::new(PluginSettingsStore::default());
        let host: Arc<dyn githunk_platform::AppHost> = Arc::new(MemorySecretHost::new());
        let active_repo = Some(ActiveRepoInfo {
            origin: githunk_git_types::RepoOrigin::Local,
            worktree_path: PathBuf::from("/tmp/repo"),
            remotes: vec![("origin".into(), "git@github.com:jarven97/githunk.git".into())],
            head_branch: Some("main".into()),
        });

        let mut built_view = None;
        let registry_for_view = Rc::clone(&registry);
        let auth_rev_for_view = Rc::clone(&auth_revision);
        let ssh_for_view = Rc::clone(&ssh_aliases);
        let (_root, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                ForgeSidebarPanelView::new(
                    ForgeSidebarMode::Issues,
                    registry_for_view,
                    auth_rev_for_view,
                    ssh_for_view,
                    window,
                    cx,
                )
            });
            built_view = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let view = built_view.expect("ForgeSidebarPanelView mounted");

        // Initial unauthenticated sync triggers RateLimited -> shows rate-limit banner.
        let repo_initial = active_repo.clone();
        let host_initial = Arc::clone(&host);
        let settings_initial = Rc::clone(&settings);
        cx.update(|window, cx| {
            view.update(cx, |v, cx| {
                v.sync(repo_initial, host_initial, settings_initial, window, cx)
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert!(
            cx.update(|window, _| {
                window
                    .try_find("forge-sidebar-issue-connect-ratelimit")
                    .is_some()
            }),
            "rate-limited unauthenticated sidebar must render the connect banner button"
        );
        assert!(
            cx.update(|window, _| window.try_find("forge-sidebar-issue-open-42").is_none()),
            "no issue row should render before auth"
        );

        // Persist token to Keychain and bump auth_revision -> sidebar auto-refreshes and renders #42.
        persist_token_set_to_host(
            host.as_ref(),
            provider.as_ref(),
            "github.com",
            &OAuthTokenSet {
                access_token: "ghp_test_token".into(),
                refresh_token: None,
                token_type: "bearer".into(),
                scope: Some("repo".into()),
                expires_at_unix: None,
            },
        )
        .expect("persist token");
        auth_revision.set(auth_revision.get().wrapping_add(1));

        cx.update(|window, cx| {
            view.update(cx, |v, cx| v.sync(active_repo, host, settings, window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert!(
            cx.update(|window, _| {
                window
                    .try_find("forge-sidebar-issue-connect-ratelimit")
                    .is_none()
            }),
            "rate-limit banner must disappear after authentication"
        );
        assert!(
            cx.update(|window, _| window.try_find("forge-sidebar-issue-open-42").is_some()),
            "authenticated sidebar must auto-refresh and render Issue #42"
        );
    }

    #[test]
    fn multi_account_per_account_keychain_and_config_roundtrip() {
        let host = MemorySecretHost::new();
        let provider = DummyForgeProvider::new();
        let settings = PluginSettingsStore::default();

        let personal_id = ForgeAccountRecord::make_id("dummy", "dummy.example", "personal");
        let work_id = ForgeAccountRecord::make_id("dummy", "dummy.example", "work");

        persist_account_token_to_host(
            &host,
            &provider,
            "dummy.example",
            &personal_id,
            &OAuthTokenSet {
                access_token: "tok_personal".into(),
                refresh_token: None,
                token_type: "bearer".into(),
                scope: None,
                expires_at_unix: None,
            },
        )
        .expect("persist personal");
        persist_account_token_to_host(
            &host,
            &provider,
            "dummy.example",
            &work_id,
            &OAuthTokenSet {
                access_token: "tok_work".into(),
                refresh_token: None,
                token_type: "bearer".into(),
                scope: None,
                expires_at_unix: None,
            },
        )
        .expect("persist work");

        let mut cfg = ForgePluginConfig::default();
        cfg.upsert_account(ForgeAccountRecord {
            id: personal_id.clone(),
            provider: "dummy".into(),
            host: "dummy.example".into(),
            login: "personal".into(),
            display_name: None,
            emails: vec!["me@personal.dev".into()],
            orgs: Vec::new(),
            ssh_hosts: Vec::new(),
            is_default: true,
        });
        cfg.upsert_account(ForgeAccountRecord {
            id: work_id.clone(),
            provider: "dummy".into(),
            host: "dummy.example".into(),
            login: "work".into(),
            display_name: None,
            emails: vec!["me@acme.io".into()],
            orgs: vec!["acme-corp".into()],
            ssh_hosts: vec!["dummy-work".into()],
            is_default: false,
        });
        save_forge_config(&settings, &cfg);

        let reloaded = load_forge_config(&settings);
        assert_eq!(reloaded.accounts.len(), 2);

        assert!(restore_account_token_from_host(
            &host,
            &provider,
            "dummy.example",
            Some(&personal_id),
            false
        ));
        assert_eq!(
            provider
                .tokens
                .lock()
                .expect("lock")
                .get("dummy.example")
                .map(String::as_str),
            Some("tok_personal")
        );

        assert!(restore_account_token_from_host(
            &host,
            &provider,
            "dummy.example",
            Some(&work_id),
            false
        ));
        assert_eq!(
            provider
                .tokens
                .lock()
                .expect("lock")
                .get("dummy.example")
                .map(String::as_str),
            Some("tok_work")
        );

        clear_account_token_from_host(&host, &provider, "dummy.example", &work_id)
            .expect("clear work");
        assert!(!restore_account_token_from_host(
            &host,
            &provider,
            "dummy.example",
            Some(&work_id),
            false
        ));
    }

    struct MultiAccountTokenGatedProvider {
        tokens: Mutex<std::collections::HashMap<String, String>>,
    }

    impl MultiAccountTokenGatedProvider {
        fn new() -> Self {
            Self {
                tokens: Mutex::new(std::collections::HashMap::new()),
            }
        }
    }

    impl ForgeProvider for MultiAccountTokenGatedProvider {
        fn id(&self) -> &'static str {
            "dummy"
        }

        fn display_name(&self) -> &'static str {
            "DummyForge"
        }

        fn capabilities(&self) -> githunk_plugin_forge_api::ForgeCapabilities {
            githunk_plugin_forge_api::ForgeCapabilities::default()
        }

        fn auth_method(&self, _host: &str) -> ForgeAuthMethod {
            ForgeAuthMethod::DeviceFlow
        }

        fn match_remote(&self, remote_url: &str) -> Option<ForgeRepoRef> {
            remote_url.strip_prefix("git@dummy.example:").map(|rest| {
                let clean = rest.trim_end_matches(".git");
                let (ns, name) = clean.split_once('/').unwrap_or(("org", clean));
                ForgeRepoRef {
                    provider_id: "dummy".into(),
                    host: "dummy.example".into(),
                    namespace: ns.to_owned(),
                    name: name.to_owned(),
                }
            })
        }

        fn set_token(&self, host: &str, token: Option<String>) {
            let mut guard = self.tokens.lock().expect("lock");
            match token {
                Some(tok) => {
                    guard.insert(host.to_owned(), tok);
                }
                None => {
                    guard.remove(host);
                }
            }
        }

        fn has_token(&self, host: &str) -> bool {
            self.tokens.lock().expect("lock").contains_key(host)
        }

        fn list_pull_requests(
            &self,
            _repo: &ForgeRepoRef,
            _query: ListPrQuery,
        ) -> githunk_plugin_forge_api::ForgeFuture<Vec<PullRequestSummary>> {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn get_pull_request(
            &self,
            _repo: &ForgeRepoRef,
            _number: u64,
        ) -> githunk_plugin_forge_api::ForgeFuture<githunk_plugin_forge_api::PullRequestDetail>
        {
            Box::pin(async { Err(ForgeError::Unsupported("stub".into())) })
        }

        fn create_pull_request(
            &self,
            _repo: &ForgeRepoRef,
            _request: CreatePrRequest,
        ) -> githunk_plugin_forge_api::ForgeFuture<PullRequestSummary> {
            Box::pin(async { Err(ForgeError::Unsupported("stub".into())) })
        }

        fn submit_review(
            &self,
            _repo: &ForgeRepoRef,
            _number: u64,
            _request: SubmitReviewRequest,
        ) -> githunk_plugin_forge_api::ForgeFuture<()> {
            Box::pin(async { Ok(()) })
        }

        fn list_issues(
            &self,
            repo: &ForgeRepoRef,
            _query: ListIssueQuery,
        ) -> githunk_plugin_forge_api::ForgeFuture<Vec<IssueSummary>> {
            let token = self.tokens.lock().expect("lock").get(&repo.host).cloned();
            Box::pin(async move {
                if token.as_deref() != Some("tok_work_secret") {
                    return Err(ForgeError::NotFound(
                        "private repository not accessible with this account".into(),
                    ));
                }
                Ok(vec![IssueSummary {
                    number: 99,
                    title: "Private corp roadmap".into(),
                    state: ForgeItemState::Open,
                    author: githunk_plugin_forge_api::ForgeUser {
                        login: "work".into(),
                        display_name: None,
                        avatar_url: None,
                    },
                    labels: Vec::new(),
                    assignees: Vec::new(),
                    comments_count: 0,
                    url: "issue-99".into(),
                    created_at: "2026-12-20T00:00:00Z".into(),
                    updated_at: "2026-12-20T00:00:00Z".into(),
                }])
            })
        }

        fn get_issue(
            &self,
            _repo: &ForgeRepoRef,
            _number: u64,
        ) -> githunk_plugin_forge_api::ForgeFuture<githunk_plugin_forge_api::IssueDetail> {
            Box::pin(async { Err(ForgeError::Unsupported("stub".into())) })
        }

        fn create_issue(
            &self,
            _repo: &ForgeRepoRef,
            _request: CreateIssueRequest,
        ) -> githunk_plugin_forge_api::ForgeFuture<IssueSummary> {
            Box::pin(async { Err(ForgeError::Unsupported("stub".into())) })
        }
    }

    #[gpui_kit::test]
    fn forge_sidebar_multi_account_inline_switch_and_404_quick_switch_recovery(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;

        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        });

        let provider: Rc<dyn ForgeProvider> = Rc::new(MultiAccountTokenGatedProvider::new());
        let mut registry = ForgeRegistry::new();
        registry.register(Rc::clone(&provider));
        let registry = Rc::new(registry);
        let auth_revision = Rc::new(Cell::new(0u64));
        let ssh_aliases = Rc::new(BTreeMap::new());
        let settings = Rc::new(PluginSettingsStore::default());
        let host: Arc<dyn githunk_platform::AppHost> = Arc::new(MemorySecretHost::new());

        let personal_id = ForgeAccountRecord::make_id("dummy", "dummy.example", "personal");
        let work_id = ForgeAccountRecord::make_id("dummy", "dummy.example", "work");

        persist_account_token_to_host(
            host.as_ref(),
            provider.as_ref(),
            "dummy.example",
            &personal_id,
            &OAuthTokenSet {
                access_token: "tok_personal".into(),
                refresh_token: None,
                token_type: "bearer".into(),
                scope: None,
                expires_at_unix: None,
            },
        )
        .expect("persist personal");
        persist_account_token_to_host(
            host.as_ref(),
            provider.as_ref(),
            "dummy.example",
            &work_id,
            &OAuthTokenSet {
                access_token: "tok_work_secret".into(),
                refresh_token: None,
                token_type: "bearer".into(),
                scope: None,
                expires_at_unix: None,
            },
        )
        .expect("persist work");

        let mut cfg = ForgePluginConfig::default();
        cfg.upsert_account(ForgeAccountRecord {
            id: personal_id.clone(),
            provider: "dummy".into(),
            host: "dummy.example".into(),
            login: "personal".into(),
            display_name: None,
            emails: Vec::new(),
            orgs: Vec::new(),
            ssh_hosts: Vec::new(),
            is_default: true,
        });
        cfg.upsert_account(ForgeAccountRecord {
            id: work_id.clone(),
            provider: "dummy".into(),
            host: "dummy.example".into(),
            login: "work".into(),
            display_name: None,
            emails: Vec::new(),
            orgs: Vec::new(),
            ssh_hosts: Vec::new(),
            is_default: false,
        });
        save_forge_config(&settings, &cfg);

        // Private repo whose org isn't in `work.orgs` yet -> defaults to `@personal` (default),
        // which hits 404 and offers a 1-click quick-switch button to `@work`.
        let active_repo = Some(ActiveRepoInfo {
            origin: githunk_git_types::RepoOrigin::Local,
            worktree_path: PathBuf::from("/tmp/private-repo"),
            remotes: vec![("origin".into(), "git@dummy.example:secret-org/app.git".into())],
            head_branch: Some("main".into()),
        });

        let mut built_view = None;
        let registry_for_view = Rc::clone(&registry);
        let auth_rev_for_view = Rc::clone(&auth_revision);
        let ssh_for_view = Rc::clone(&ssh_aliases);
        let (_root, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                ForgeSidebarPanelView::new(
                    ForgeSidebarMode::Issues,
                    registry_for_view,
                    auth_rev_for_view,
                    ssh_for_view,
                    window,
                    cx,
                )
            });
            built_view = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let view = built_view.expect("ForgeSidebarPanelView mounted");

        let settings_sync = Rc::clone(&settings);
        cx.update(|window, cx| {
            view.update(cx, |v, cx| {
                v.sync(active_repo, host, settings_sync, window, cx)
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        // Inline switcher pills for both accounts AND 404 quick-switch button for `@work` (idx 1) must exist.
        assert!(
            cx.update(|window, _| window.try_find("forge-sidebar-issue-switch-account-0").is_some()),
            "inline switcher pill for @personal must render"
        );
        assert!(
            cx.update(|window, _| window.try_find("forge-sidebar-issue-switch-account-1").is_some()),
            "inline switcher pill for @work must render"
        );
        assert!(
            cx.update(|window, _| window.try_find("forge-sidebar-issue-quick-switch-1").is_some()),
            "404 quick-switch button for @work must render"
        );
        assert!(
            cx.update(|window, _| window.try_find("forge-sidebar-issue-open-99").is_none()),
            "private issue #99 should not load under @personal"
        );

        // Click the 404 quick-switch button -> switches to `@work`, persists Tier-1 binding, and loads #99.
        let quick_switch_bounds = cx
            .update(|window, _| window.try_find("forge-sidebar-issue-quick-switch-1"))
            .expect("quick-switch button bounds");
        cx.simulate_click(
            quick_switch_bounds.bounds().center(),
            gpui_kit::Modifiers::default(),
        );
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert!(
            cx.update(|window, _| window.try_find("forge-sidebar-issue-open-99").is_some()),
            "switching to @work must reload and display private issue #99"
        );
        let persisted = load_forge_config(&settings);
        assert_eq!(
            persisted
                .repo_account_bindings
                .get("dummy:dummy.example/secret-org/app")
                .map(String::as_str),
            Some(work_id.as_str()),
            "switching account must persist Tier-1 repo binding"
        );
    }

    #[test]
    fn forge_commands_are_localized_in_zh_cn_and_en() {
        let plugin = ForgePlugin::new().with_provider(Rc::new(DummyForgeProvider::new()));
        let host: Arc<dyn githunk_platform::AppHost> = Arc::new(MemorySecretHost::new());
        let router: Rc<dyn githunk_backend::BackendRouter> = Rc::new(
            githunk_backend::CompositeBackendRouter::new(githunk_git_types::RepoOrigin::Local),
        );
        let services = Rc::new(githunk_plugin_api::ServiceRegistry::new());
        let settings = Rc::new(githunk_plugin_api::PluginSettingsStore::default());
        let ctx = PluginReadContext {
            active_repo: None,
            host: &host,
            router: &router,
            services: &services,
            settings: &settings,
        };

        rust_i18n::set_locale("zh-CN");
        let zh_cmds = plugin.commands(&ctx);
        assert_eq!(zh_cmds[0].category, "代码托管");
        assert!(zh_cmds[0].label.contains("账号"));
        assert!(zh_cmds[1].label.contains("远程"));
        assert!(zh_cmds[2].label.contains("拉取请求"));
        assert!(zh_cmds[3].label.contains("议题"));
        assert_eq!(plugin.display_name(), "代码托管（GitHub / GitLab）");

        rust_i18n::set_locale("en");
        let en_cmds = plugin.commands(&ctx);
        assert_eq!(en_cmds[0].category, "Forge");
        assert!(en_cmds[0].label.contains("GitHub"));
        assert!(en_cmds[1].label.contains("Remote"));
        assert_eq!(en_cmds[2].label, "Pull Requests / Merge Requests");
        assert_eq!(en_cmds[3].label, "Issues");
    }

    #[test]
    fn parse_remote_repo_input_supports_slugs_nested_groups_and_urls() {
        let mut registry = ForgeRegistry::new();
        registry.register(Rc::new(DummyForgeProvider::new()));
        let ssh_aliases = BTreeMap::new();

        // Standard owner/repo slug with custom host override
        let (prov, repo, alias) = parse_remote_repo_input(
            &registry,
            "acme/widget",
            "dummy",
            Some("self.example"),
            &ssh_aliases,
        )
        .expect("parse slug");
        assert_eq!(prov.id(), "dummy");
        assert_eq!(repo.host, "self.example");
        assert_eq!(repo.namespace, "acme");
        assert_eq!(repo.name, "widget");
        assert!(alias.is_none());

        // Nested GitLab-style group/subgroup/repo
        let (_, nested, _) = parse_remote_repo_input(
            &registry,
            "corp/platform/core-service.git",
            "dummy",
            Some("git.internal.example"),
            &ssh_aliases,
        )
        .expect("parse nested group");
        assert_eq!(nested.namespace, "corp/platform");
        assert_eq!(nested.name, "core-service");

        // Matched remote URL
        let (_, from_remote, _) = parse_remote_repo_input(
            &registry,
            "git@dummy.example:repo.git",
            "dummy",
            None,
            &ssh_aliases,
        )
        .expect("parse ssh remote");
        assert_eq!(from_remote.host, "dummy.example");
        assert_eq!(from_remote.name, "repo");

        // Invalid input rejected
        assert!(parse_remote_repo_input(&registry, "not-a-repo", "dummy", None, &ssh_aliases).is_err());
        assert!(parse_remote_repo_input(&registry, "", "dummy", None, &ssh_aliases).is_err());
    }
}

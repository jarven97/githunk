use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_api::{
    ActiveRepoInfo, CommandMarker, CommandSpec, PluginContext, PluginError, PluginReadContext,
    PluginRegistrar, TextDecoration, UiItemContribution, UiSlot, ViewContribution, ViewSlot,
    WorkbenchPlugin,
};
use githunk_plugin_forge_api::{
    AutolinkSpan, CiState, CreateIssueRequest, CreatePrRequest, DeviceCodeChallenge,
    DevicePollOutcome, ForgeAuthMethod, ForgeContextProvider, ForgeError, ForgeItemState,
    ForgeProvider, ForgeRegistry, ForgeRepoRef, ForgeStateFilter, InlineReviewComment,
    IssueSummary, ListIssueQuery, ListPrQuery, OAuthTokenSet, PullRequestSummary, ReviewDecision,
    SubmitReviewRequest, branch_name_for_issue, parse_autolinks, secret_key_for_host,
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

pub use githunk_plugin_forge_api as api;
pub use githunk_plugin_forge_vfs as vfs;

/// Unified Forge plugin (GitHub / GitLab OAuth, inline Pull Requests / Merge
/// Requests & Issues sidebar views, Keychain persistence, Review Ledger
/// submission, and `#123` / `!45` autolink decorations) registered into
/// [`githunk_workbench::AppShell::with_plugin`].
pub struct ForgePlugin {
    registry: Rc<ForgeRegistry>,
    auth_revision: Rc<Cell<u64>>,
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
    pub const CMD_PULL_REQUESTS: &'static str = ForgePullRequestsCommand::ID;
    pub const CMD_ISSUES: &'static str = ForgeIssuesCommand::ID;
    pub const VIEW_PULL_REQUESTS: &'static str = "forge.sidebar.pull_requests";
    pub const VIEW_ISSUES: &'static str = "forge.sidebar.issues";

    pub fn new() -> Self {
        Self {
            registry: Rc::new(ForgeRegistry::new()),
            auth_revision: Rc::new(Cell::new(0)),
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
            .resolve_remotes(repo.remotes.iter().map(|(n, u)| (n.as_str(), u.as_str())))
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
        "Forge (GitHub / GitLab)".to_owned()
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
            let pr_slot = Rc::clone(&self.pr_sidebar_view);
            registrar.register_view(ViewContribution {
                id: Self::VIEW_PULL_REQUESTS,
                plugin_id: Self::ID,
                slot: ViewSlot::SidebarSection,
                title: "Pull Requests".to_owned(),
                icon: AssetIconName::GitMerge,
                order: 100,
                render: Rc::new(move |ctx, window, cx| {
                    render_or_create_sidebar_view(
                        &pr_slot,
                        ForgeSidebarMode::PullRequests,
                        &pr_registry,
                        &pr_auth_rev,
                        ctx,
                        window,
                        cx,
                    )
                }),
            });

            let issues_registry = Rc::clone(&self.registry);
            let issues_auth_rev = Rc::clone(&self.auth_revision);
            let issues_slot = Rc::clone(&self.issues_sidebar_view);
            registrar.register_view(ViewContribution {
                id: Self::VIEW_ISSUES,
                plugin_id: Self::ID,
                slot: ViewSlot::SidebarSection,
                title: "Issues".to_owned(),
                icon: AssetIconName::MessageSquare,
                order: 110,
                render: Rc::new(move |ctx, window, cx| {
                    render_or_create_sidebar_view(
                        &issues_slot,
                        ForgeSidebarMode::Issues,
                        &issues_registry,
                        &issues_auth_rev,
                        ctx,
                        window,
                        cx,
                    )
                }),
            });
        }

        Ok(())
    }

    fn ui_items(&self, slot: UiSlot, ctx: &PluginReadContext<'_>) -> Vec<UiItemContribution> {
        if self.registry.is_empty() {
            return Vec::new();
        }
        match slot {
            UiSlot::HubHeader => {
                let mut item = UiItemContribution::new(
                    Self::CMD_AUTH,
                    "GitHub / GitLab",
                    AssetIconName::Globe,
                );
                item.tooltip = Some("连接或管理 GitHub / GitLab 账号".to_owned());
                vec![item]
            }
            UiSlot::RepoToolbar => {
                let label = match self.resolve_active_target(ctx.active_repo.as_ref()) {
                    Some((provider, repo)) => {
                        if provider.has_token(&repo.host) {
                            format!("{} 已连接", provider.display_name())
                        } else {
                            format!("连接 {}", provider.display_name())
                        }
                    }
                    None => "GitHub / GitLab".to_owned(),
                };
                let mut item =
                    UiItemContribution::new(Self::CMD_AUTH, label, AssetIconName::Globe);
                item.tooltip = Some("连接或管理 GitHub / GitLab 账号".to_owned());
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

        vec![
            CommandSpec::for_marker::<ForgeAuthCommand>(
                "Forge",
                "Connect Forge Account (GitHub / GitLab)",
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
            ]),
            CommandSpec::for_marker::<ForgePullRequestsCommand>(
                "Forge",
                "Pull Requests / Merge Requests",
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
                "Forge",
                "Issues",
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
                    ctx.active_repo.as_ref(),
                    Rc::clone(&self.auth_revision),
                    Some(Rc::clone(&ctx.notify)),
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

/// Restores a saved token from `host` into `provider` for `host_name`.
pub fn restore_token_from_host(
    host: &dyn githunk_platform::AppHost,
    provider: &dyn ForgeProvider,
    host_name: &str,
) -> bool {
    let key = secret_key_for_host(provider.id(), host_name);
    let Ok(Some(raw)) = host.get_secret(&key) else {
        return provider.has_token(host_name);
    };
    let access_token = serde_json::from_str::<OAuthTokenSet>(&raw)
        .map(|set| set.access_token)
        .unwrap_or(raw);
    if access_token.trim().is_empty() {
        return false;
    }
    provider.set_token(host_name, Some(access_token));
    true
}

/// Persists an `OAuthTokenSet` to `host` and updates `provider`'s in-memory token.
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

/// Deletes a persisted token from `host` and clears `provider`'s in-memory token.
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
    last_auth_revision: u64,
    active_repo: Option<ActiveRepoInfo>,
    host: Option<Arc<dyn githunk_platform::AppHost>>,
    target: Option<(Rc<dyn ForgeProvider>, ForgeRepoRef)>,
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
    load_gen: u64,
    title_input: Entity<InputState>,
    source_input: Entity<InputState>,
    target_input: Entity<InputState>,
    body_input: Entity<TextareaState>,
}

fn render_or_create_sidebar_view(
    slot: &Rc<RefCell<Option<Entity<ForgeSidebarPanelView>>>>,
    mode: ForgeSidebarMode,
    registry: &Rc<ForgeRegistry>,
    auth_revision: &Rc<Cell<u64>>,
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
    entity.update(cx, |view, cx| {
        view.sync(active_repo, host, window, cx);
    });
    entity.into_any_element()
}

impl ForgeSidebarPanelView {
    fn new(
        mode: ForgeSidebarMode,
        registry: Rc<ForgeRegistry>,
        auth_revision: Rc<Cell<u64>>,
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
            last_auth_revision: initial_rev,
            active_repo: None,
            host: None,
            target: None,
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
            load_gen: 0,
            title_input,
            source_input,
            target_input,
            body_input,
        }
    }

    fn sync(
        &mut self,
        active_repo: Option<ActiveRepoInfo>,
        host: Arc<dyn githunk_platform::AppHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.host = Some(Arc::clone(&host));
        let target = active_repo.as_ref().and_then(|repo| {
            self.registry
                .resolve_remotes(repo.remotes.iter().map(|(n, u)| (n.as_str(), u.as_str())))
        });
        let next_key = target
            .as_ref()
            .map(|(provider, repo)| format!("{}:{}/{}", provider.id(), repo.host, repo.full_name()));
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
        self.repo_key = next_key;
        self.last_auth_revision = auth_rev;

        if repo_changed || auth_changed {
            self.status = None;
            self.error = None;
            self.error_needs_auth = false;
            if let Some((provider, repo)) = self.target.as_ref() {
                self.authenticated =
                    restore_token_from_host(host.as_ref(), provider.as_ref(), &repo.host);
                self.load_items(cx);
            } else {
                self.authenticated = false;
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
        if let Some(host) = self.host.as_ref() {
            self.authenticated =
                restore_token_from_host(host.as_ref(), provider.as_ref(), &repo.host);
        }
        self.load_gen = self.load_gen.wrapping_add(1);
        let load_gen = self.load_gen;
        let filter = self.filter;
        let mode = self.mode;
        self.loading = true;
        self.error = None;
        self.error_needs_auth = false;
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
                        }
                        Err(err) => {
                            view.error_needs_auth = is_auth_recoverable_error(&err);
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
                        }
                        Err(err) => {
                            view.error_needs_auth = is_auth_recoverable_error(&err);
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
        let this = cx.weak_entity();
        let on_changed: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
            this.update(cx, |view, cx| {
                view.last_auth_revision = view.auth_revision.get();
                view.load_items(cx);
            })
            .ok();
        });
        open_forge_auth_dialog(
            &self.registry,
            host,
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

        let auth_banner = if self.error_needs_auth {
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

fn open_forge_auth_dialog(
    registry: &ForgeRegistry,
    host: &Arc<dyn githunk_platform::AppHost>,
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
    let active_target = active_repo.and_then(|repo| {
        registry.resolve_remotes(repo.remotes.iter().map(|(n, u)| (n.as_str(), u.as_str())))
    });
    let initial_provider_idx = active_target
        .as_ref()
        .and_then(|(p, _)| providers.iter().position(|cand| cand.id() == p.id()))
        .unwrap_or(0);
    let initial_host = active_target
        .as_ref()
        .map(|(_, repo)| repo.host.clone())
        .unwrap_or_else(|| default_host_for_provider(providers[initial_provider_idx].id()));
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
            let is_connected = provider.has_token(&current_host);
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
                                .child(if is_connected {
                                    format!("Connected ({current_host})")
                                } else {
                                    "Not connected".to_owned()
                                }),
                        ),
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
                                .child("Host"),
                        )
                        .child(Input::new(&host_input).small()),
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
                                    let notify_poll = Rc::clone(&notify_poll);
                                    state.update(cx, |s, cx| {
                                        s.busy = true;
                                        s.error = None;
                                        cx.notify();
                                    });
                                    cx.spawn(async move |cx| {
                                        let res = prov.poll_device_flow(&host, &dev_code).await;
                                        let _ = cx.update(|cx| {
                                            let mut authed = false;
                                            state.update(cx, |s, cx| {
                                                s.busy = false;
                                                match res {
                                                    Ok(DevicePollOutcome::Authorized(set)) => {
                                                        match persist_token_set_to_host(
                                                            host_api.as_ref(),
                                                            prov.as_ref(),
                                                            &host,
                                                            &set,
                                                        ) {
                                                            Ok(()) => {
                                                                authed = true;
                                                                s.device_challenge = None;
                                                                s.status = Some(
                                                                    "Authorized and saved to Keychain."
                                                                        .into(),
                                                                );
                                                            }
                                                            Err(err) => s.error = Some(err),
                                                        }
                                                    }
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
                                                            "Authorization was denied.".into(),
                                                        );
                                                    }
                                                    Ok(DevicePollOutcome::Expired) => {
                                                        s.device_challenge = None;
                                                        s.error = Some(
                                                            "Device code expired. Start again."
                                                                .into(),
                                                        );
                                                    }
                                                    Err(err) => s.error = Some(err.to_string()),
                                                }
                                                cx.notify();
                                            });
                                            if authed {
                                                notify_poll(cx);
                                            }
                                        });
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
                                        let _ = cx.update(|cx| {
                                            let mut authed = false;
                                            state.update(cx, |s, cx| {
                                                s.busy = false;
                                                match token_res {
                                                    Ok(set) => {
                                                        match persist_token_set_to_host(
                                                            host_api.as_ref(),
                                                            prov.as_ref(),
                                                            &host,
                                                            &set,
                                                        ) {
                                                            Ok(()) => {
                                                                authed = true;
                                                                s.status = Some(
                                                                    "Authorized and saved to Keychain."
                                                                        .into(),
                                                                );
                                                            }
                                                            Err(err) => s.error = Some(err),
                                                        }
                                                    }
                                                    Err(err) => {
                                                        s.error = Some(err.to_string());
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
            let state_save = state.clone();
            let host_api_save = Arc::clone(&host_api);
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
                                .child("Personal Access Token (Self-Hosted / Fallback)"),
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
                                        .label("Save Token")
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
                                            let set = OAuthTokenSet {
                                                access_token: token,
                                                refresh_token: None,
                                                token_type: "bearer".into(),
                                                scope: None,
                                                expires_at_unix: None,
                                            };
                                            let res = persist_token_set_to_host(
                                                host_api_save.as_ref(),
                                                prov_save.as_ref(),
                                                &host_save,
                                                &set,
                                            );
                                            pat_save.update(cx, |input, cx| {
                                                input.set_value("", window, cx);
                                            });
                                            let ok = res.is_ok();
                                            state_save.update(cx, |s, cx| {
                                                match res {
                                                    Ok(()) => {
                                                        s.error = None;
                                                        s.status = Some(
                                                            "Token saved to Keychain.".into(),
                                                        );
                                                    }
                                                    Err(err) => s.error = Some(err),
                                                }
                                                cx.notify();
                                            });
                                            if ok {
                                                notify_save(cx);
                                            }
                                            window.refresh();
                                        }),
                                ),
                        ),
                )
                .when(is_connected, |el| {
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
                .width(px(540.0))
                .title("Connect GitHub / GitLab Account")
                .child(body)
                .footer(
                    DialogFooter::new().child(DialogClose::new().trigger(|b| b.label("Close"))),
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
        let cmds_without_repo = plugin.commands(&no_repo_ctx);
        assert_eq!(cmds_without_repo.len(), 3);
        assert!(!cmds_without_repo[0].disabled);
        assert!(cmds_without_repo[1].disabled);
        assert!(cmds_without_repo[2].disabled);

        let hub_items = plugin.ui_items(UiSlot::HubHeader, &no_repo_ctx);
        assert_eq!(hub_items.len(), 1);
        assert_eq!(hub_items[0].id, ForgePlugin::CMD_AUTH);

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
        let (_root, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                ForgeSidebarPanelView::new(
                    ForgeSidebarMode::Issues,
                    registry_for_view,
                    auth_rev_for_view,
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
        cx.update(|window, cx| {
            view.update(cx, |v, cx| v.sync(repo_initial, host_initial, window, cx));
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
            view.update(cx, |v, cx| v.sync(active_repo, host, window, cx));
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
}

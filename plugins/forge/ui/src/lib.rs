use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_forge_api::{
    AutolinkSpan, CiState, CreateIssueRequest, CreatePrRequest, DeviceCodeChallenge,
    DevicePollOutcome, ForgeAuthMethod, ForgeContextProvider, ForgeItemState, ForgeProvider,
    ForgeRegistry, ForgeRepoRef, ForgeStateFilter, InlineReviewComment, IssueSummary,
    ListIssueQuery, ListPrQuery, OAuthTokenSet, PullRequestSummary, ReviewDecision,
    SubmitReviewRequest, branch_name_for_issue, parse_autolinks, secret_key_for_host,
};
use githunk_plugin_api::{
    ActiveRepoInfo, CommandMarker, CommandSpec, PluginContext, PluginError, PluginReadContext,
    PluginRegistrar, TextDecoration, WorkbenchPlugin,
};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::Disableable as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::*;
use gpui_kit::{App, ClipboardItem, SharedString, Window, div, px};

pub use githunk_plugin_forge_api as api;
pub use githunk_plugin_forge_vfs as vfs;

/// Unified Forge plugin (GitHub / GitLab OAuth, Pull Requests / Merge Requests,
/// Issues, Keychain persistence, Review Ledger submission, and `#123` / `!45`
/// autolink decorations) registered into [`githunk_workbench::AppShell::with_plugin`].
pub struct ForgePlugin {
    registry: Rc<ForgeRegistry>,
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

    pub fn new() -> Self {
        Self {
            registry: Rc::new(ForgeRegistry::new()),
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
        Ok(())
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
                AssetIconName::GitBranch,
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
                AssetIconName::Search,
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
                open_forge_auth_dialog(&self.registry, &ctx, window, cx);
                true
            }
            Self::CMD_PULL_REQUESTS => {
                open_forge_pull_requests_dialog(&self.registry, &ctx, window, cx);
                true
            }
            Self::CMD_ISSUES => {
                open_forge_issues_dialog(&self.registry, &ctx, window, cx);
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
                        format!("{scheme}://{}/{target_repo}/-/merge_requests/{number}", repo.host)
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

fn open_forge_auth_dialog(
    registry: &ForgeRegistry,
    ctx: &PluginContext,
    window: &mut Window,
    cx: &mut App,
) {
    let providers: Vec<Rc<dyn ForgeProvider>> = registry.providers().to_vec();
    if providers.is_empty() {
        return;
    }
    let active_target = ctx.active_repo.as_ref().and_then(|repo| {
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
        ctx.host.as_ref(),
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
    let host_api = Arc::clone(&ctx.host);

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
                                    state.update(cx, |s, cx| {
                                        s.busy = true;
                                        s.error = None;
                                        cx.notify();
                                    });
                                    cx.spawn(async move |cx| {
                                        let res = prov.poll_device_flow(&host, &dev_code).await;
                                        let _ = cx.update(|cx| {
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

            let prov_clear = Rc::clone(&provider);
            let host_clear = current_host.clone();
            let state_clear = state.clone();
            let host_api_clear = Arc::clone(&host_api);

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

fn open_forge_pull_requests_dialog(
    registry: &ForgeRegistry,
    ctx: &PluginContext,
    window: &mut Window,
    cx: &mut App,
) {
    let Some((provider, repo)) = ctx.active_repo.as_ref().and_then(|r| {
        registry.resolve_remotes(r.remotes.iter().map(|(n, u)| (n.as_str(), u.as_str())))
    }) else {
        open_forge_auth_dialog(registry, ctx, window, cx);
        return;
    };
    restore_token_from_host(ctx.host.as_ref(), provider.as_ref(), &repo.host);

    let current_branch = ctx
        .active_repo
        .as_ref()
        .and_then(|r| r.head_branch.clone())
        .unwrap_or_default();
    let review_submission = build_submit_review_request_from_comments(
        "Submitted from GitHunk Review Ledger".into(),
        ReviewDecision::Comment,
        None,
        &[],
    );

    #[derive(Clone, Default)]
    struct PrDialogState {
        filter: ForgeStateFilter,
        items: Vec<PullRequestSummary>,
        loading: bool,
        creating: bool,
        status: Option<String>,
        error: Option<String>,
    }

    let state = cx.new(|_| PrDialogState {
        loading: true,
        ..PrDialogState::default()
    });
    let title_input = cx.new(|cx| InputState::new(window, cx).placeholder("PR / MR title"));
    let source_input = cx.new(|cx| {
        let mut input = InputState::new(window, cx).placeholder("Source branch");
        if !current_branch.is_empty() && current_branch != "HEAD" {
            input.set_value(current_branch, window, cx);
        }
        input
    });
    let target_input = cx.new(|cx| {
        let mut input = InputState::new(window, cx).placeholder("Target branch");
        input.set_value("main", window, cx);
        input
    });
    let body_input = cx.new(|cx| {
        TextareaState::new(window, cx)
            .placeholder("Description...")
            .soft_wrap(true)
    });

    let load_prs = {
        let provider = Rc::clone(&provider);
        let repo = repo.clone();
        let state = state.clone();
        move |filter: ForgeStateFilter, cx: &mut App| {
            let provider = Rc::clone(&provider);
            let repo = repo.clone();
            let state = state.clone();
            state.update(cx, |s, cx| {
                s.filter = filter;
                s.loading = true;
                s.error = None;
                cx.notify();
            });
            cx.spawn(async move |cx| {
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
                let _ = cx.update(|cx| {
                    state.update(cx, |s, cx| {
                        s.loading = false;
                        match res {
                            Ok(items) => s.items = items,
                            Err(err) => s.error = Some(err.to_string()),
                        }
                        cx.notify();
                    });
                });
            })
            .detach();
        }
    };

    load_prs(ForgeStateFilter::Open, cx);

    let host_api = Arc::clone(&ctx.host);
    let review_submission = Rc::new(review_submission);
    let dialog_title = format!(
        "{} Pull Requests — {}",
        provider.display_name(),
        repo.full_name()
    );

    window.defer(cx, move |window, cx| {
        window.open_dialog(cx, move |dialog, _window, cx| {
            let colors = cx.theme().colors;
            let st = state.read(cx).clone();

            let filter_bar = div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div().flex().flex_row().gap_1().children(
                        [
                            (ForgeStateFilter::Open, "Open"),
                            (ForgeStateFilter::Closed, "Closed"),
                            (ForgeStateFilter::All, "All"),
                        ]
                        .into_iter()
                        .map(|(f, label)| {
                            let load = load_prs.clone();
                            let btn = Button::new(SharedString::from(format!(
                                "forge-pr-filter-{label}"
                            )))
                            .xsmall()
                            .label(label);
                            let btn = if st.filter == f {
                                btn.primary()
                            } else {
                                btn.ghost()
                            };
                            btn.on_click(move |_, _, cx| load(f, cx))
                        }),
                    ),
                )
                .child(
                    Button::new("forge-pr-toggle-create")
                        .secondary()
                        .xsmall()
                        .label(if st.creating {
                            "Back to List"
                        } else {
                            "New PR / MR"
                        })
                        .on_click({
                            let state = state.clone();
                            move |_, window, cx| {
                                state.update(cx, |s, cx| {
                                    s.creating = !s.creating;
                                    s.error = None;
                                    cx.notify();
                                });
                                window.refresh();
                            }
                        }),
                );

            let content = if st.creating {
                let prov_create = Rc::clone(&provider);
                let repo_create = repo.clone();
                let state_create = state.clone();
                let load_after = load_prs.clone();
                let title_in = title_input.clone();
                let src_in = source_input.clone();
                let dst_in = target_input.clone();
                let body_in = body_input.clone();

                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(Input::new(&title_input).small())
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .child(div().flex_1().child(Input::new(&source_input).small()))
                            .child(div().flex_1().child(Input::new(&target_input).small())),
                    )
                    .child(div().h(px(120.0)).child(Textarea::new(&body_input)))
                    .child(
                        Button::new("forge-pr-submit-create")
                            .primary()
                            .small()
                            .label("Create Pull Request")
                            .on_click(move |_, _, cx| {
                                let title = title_in.read(cx).value().trim().to_owned();
                                let source = src_in.read(cx).value().trim().to_owned();
                                let target = dst_in.read(cx).value().trim().to_owned();
                                let body = body_in.read(cx).value().to_string();
                                if title.is_empty() || source.is_empty() || target.is_empty() {
                                    state_create.update(cx, |s, cx| {
                                        s.error = Some(
                                            "Title, source, and target branches are required."
                                                .into(),
                                        );
                                        cx.notify();
                                    });
                                    return;
                                }
                                let prov = Rc::clone(&prov_create);
                                let repo = repo_create.clone();
                                let state = state_create.clone();
                                let load_after = load_after.clone();
                                cx.spawn(async move |cx| {
                                    let res = prov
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
                                    let _ = cx.update(|cx| {
                                        state.update(cx, |s, cx| match res {
                                            Ok(pr) => {
                                                s.creating = false;
                                                s.status = Some(format!("Created #{}", pr.number));
                                                s.error = None;
                                                cx.notify();
                                            }
                                            Err(err) => {
                                                s.error = Some(err.to_string());
                                                cx.notify();
                                            }
                                        });
                                        if !state.read(cx).creating {
                                            load_after(ForgeStateFilter::Open, cx);
                                        }
                                    });
                                })
                                .detach();
                            }),
                    )
                    .into_any_element()
            } else if st.loading {
                div()
                    .py_6()
                    .text_sm()
                    .text_color(colors.muted_foreground)
                    .child("Loading pull requests...")
                    .into_any_element()
            } else if st.items.is_empty() {
                div()
                    .py_6()
                    .text_sm()
                    .text_color(colors.muted_foreground)
                    .child("No pull requests found.")
                    .into_any_element()
            } else {
                let rows = st.items.iter().map(|pr| {
                    let url = pr.url.clone();
                    let host_open = Arc::clone(&host_api);
                    let number = pr.number;
                    let refspec = provider.pr_fetch_refspec(number);
                    let fetch_cmd = format!("git fetch origin {refspec}:pr-{number}");
                    let state_copy = state.clone();

                    let prov_rev = Rc::clone(&provider);
                    let repo_rev = repo.clone();
                    let rev_req = Rc::clone(&review_submission);
                    let state_rev = state.clone();

                    let badge = state_badge_label(pr.state, pr.is_draft);
                    let ci_label = ci_badge_label(pr.ci_state);

                    div()
                        .p_2()
                        .rounded_md()
                        .border_1()
                        .border_color(colors.border)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(colors.foreground)
                                        .child(format!("#{} {}", pr.number, pr.title)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap_2()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(badge)
                                        .when_some(ci_label, |el, ci| el.child(ci)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(format!(
                                            "{} -> {} · @{}",
                                            pr.source_branch, pr.target_branch, pr.author.login
                                        )),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap_1()
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "forge-pr-fetch-{number}"
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .label("Copy Fetch")
                                            .on_click(move |_, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    fetch_cmd.clone(),
                                                ));
                                                state_copy.update(cx, |s, cx| {
                                                    s.status = Some(format!(
                                                        "Copied checkout ref for #{number}"
                                                    ));
                                                    cx.notify();
                                                });
                                            }),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "forge-pr-review-{number}"
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .label("Push Review")
                                            .on_click(move |_, _, cx| {
                                                let prov = Rc::clone(&prov_rev);
                                                let repo = repo_rev.clone();
                                                let req = (*rev_req).clone();
                                                let state = state_rev.clone();
                                                cx.spawn(async move |cx| {
                                                    let res =
                                                        prov.submit_review(&repo, number, req).await;
                                                    let _ = cx.update(|cx| {
                                                        state.update(cx, |s, cx| {
                                                            match res {
                                                                Ok(()) => {
                                                                    s.status = Some(format!(
                                                                        "Submitted review to #{number}"
                                                                    ));
                                                                    s.error = None;
                                                                }
                                                                Err(err) => {
                                                                    s.error = Some(err.to_string());
                                                                }
                                                            }
                                                            cx.notify();
                                                        });
                                                    });
                                                })
                                                .detach();
                                            }),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "forge-pr-open-{number}"
                                            )))
                                            .secondary()
                                            .xsmall()
                                            .label("Open")
                                            .on_click(move |_, _, _| {
                                                let _ = host_open.open_url(&url);
                                            }),
                                        ),
                                ),
                        )
                });
                div()
                    .w_full()
                    .max_h(px(340.0))
                    .overflow_y_scrollbar()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(rows)
                    .into_any_element()
            };

            dialog
                .width(px(660.0))
                .title(dialog_title.clone())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(filter_bar)
                        .child(content)
                        .when_some(st.status, |el, msg| {
                            el.child(div().text_xs().text_color(colors.success).child(msg))
                        })
                        .when_some(st.error, |el, msg| {
                            el.child(div().text_xs().text_color(colors.danger).child(msg))
                        }),
                )
                .footer(
                    DialogFooter::new().child(DialogClose::new().trigger(|b| b.label("Close"))),
                )
        });
    });
}

fn open_forge_issues_dialog(
    registry: &ForgeRegistry,
    ctx: &PluginContext,
    window: &mut Window,
    cx: &mut App,
) {
    let Some((provider, repo)) = ctx.active_repo.as_ref().and_then(|r| {
        registry.resolve_remotes(r.remotes.iter().map(|(n, u)| (n.as_str(), u.as_str())))
    }) else {
        open_forge_auth_dialog(registry, ctx, window, cx);
        return;
    };
    restore_token_from_host(ctx.host.as_ref(), provider.as_ref(), &repo.host);

    #[derive(Clone, Default)]
    struct IssueDialogState {
        filter: ForgeStateFilter,
        items: Vec<IssueSummary>,
        loading: bool,
        creating: bool,
        status: Option<String>,
        error: Option<String>,
    }

    let state = cx.new(|_| IssueDialogState {
        loading: true,
        ..IssueDialogState::default()
    });
    let title_input = cx.new(|cx| InputState::new(window, cx).placeholder("Issue title"));
    let body_input = cx.new(|cx| {
        TextareaState::new(window, cx)
            .placeholder("Issue description...")
            .soft_wrap(true)
    });

    let load_issues = {
        let provider = Rc::clone(&provider);
        let repo = repo.clone();
        let state = state.clone();
        move |filter: ForgeStateFilter, cx: &mut App| {
            let provider = Rc::clone(&provider);
            let repo = repo.clone();
            let state = state.clone();
            state.update(cx, |s, cx| {
                s.filter = filter;
                s.loading = true;
                s.error = None;
                cx.notify();
            });
            cx.spawn(async move |cx| {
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
                let _ = cx.update(|cx| {
                    state.update(cx, |s, cx| {
                        s.loading = false;
                        match res {
                            Ok(items) => s.items = items,
                            Err(err) => s.error = Some(err.to_string()),
                        }
                        cx.notify();
                    });
                });
            })
            .detach();
        }
    };

    load_issues(ForgeStateFilter::Open, cx);

    let host_api = Arc::clone(&ctx.host);
    let dialog_title = format!("{} Issues — {}", provider.display_name(), repo.full_name());

    window.defer(cx, move |window, cx| {
        window.open_dialog(cx, move |dialog, _window, cx| {
            let colors = cx.theme().colors;
            let st = state.read(cx).clone();

            let filter_bar = div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div().flex().flex_row().gap_1().children(
                        [
                            (ForgeStateFilter::Open, "Open"),
                            (ForgeStateFilter::Closed, "Closed"),
                            (ForgeStateFilter::All, "All"),
                        ]
                        .into_iter()
                        .map(|(f, label)| {
                            let load = load_issues.clone();
                            let btn = Button::new(SharedString::from(format!(
                                "forge-issue-filter-{label}"
                            )))
                            .xsmall()
                            .label(label);
                            let btn = if st.filter == f {
                                btn.primary()
                            } else {
                                btn.ghost()
                            };
                            btn.on_click(move |_, _, cx| load(f, cx))
                        }),
                    ),
                )
                .child(
                    Button::new("forge-issue-toggle-create")
                        .secondary()
                        .xsmall()
                        .label(if st.creating {
                            "Back to List"
                        } else {
                            "New Issue"
                        })
                        .on_click({
                            let state = state.clone();
                            move |_, window, cx| {
                                state.update(cx, |s, cx| {
                                    s.creating = !s.creating;
                                    s.error = None;
                                    cx.notify();
                                });
                                window.refresh();
                            }
                        }),
                );

            let content = if st.creating {
                let prov_create = Rc::clone(&provider);
                let repo_create = repo.clone();
                let state_create = state.clone();
                let load_after = load_issues.clone();
                let title_in = title_input.clone();
                let body_in = body_input.clone();

                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(Input::new(&title_input).small())
                    .child(div().h(px(140.0)).child(Textarea::new(&body_input)))
                    .child(
                        Button::new("forge-issue-submit-create")
                            .primary()
                            .small()
                            .label("Create Issue")
                            .on_click(move |_, _, cx| {
                                let title = title_in.read(cx).value().trim().to_owned();
                                let body = body_in.read(cx).value().to_string();
                                if title.is_empty() {
                                    state_create.update(cx, |s, cx| {
                                        s.error = Some("Issue title is required.".into());
                                        cx.notify();
                                    });
                                    return;
                                }
                                let prov = Rc::clone(&prov_create);
                                let repo = repo_create.clone();
                                let state = state_create.clone();
                                let load_after = load_after.clone();
                                cx.spawn(async move |cx| {
                                    let res = prov
                                        .create_issue(
                                            &repo,
                                            CreateIssueRequest {
                                                title,
                                                body,
                                                labels: Vec::new(),
                                            },
                                        )
                                        .await;
                                    let _ = cx.update(|cx| {
                                        state.update(cx, |s, cx| match res {
                                            Ok(issue) => {
                                                s.creating = false;
                                                s.status =
                                                    Some(format!("Created #{}", issue.number));
                                                s.error = None;
                                                cx.notify();
                                            }
                                            Err(err) => {
                                                s.error = Some(err.to_string());
                                                cx.notify();
                                            }
                                        });
                                        if !state.read(cx).creating {
                                            load_after(ForgeStateFilter::Open, cx);
                                        }
                                    });
                                })
                                .detach();
                            }),
                    )
                    .into_any_element()
            } else if st.loading {
                div()
                    .py_6()
                    .text_sm()
                    .text_color(colors.muted_foreground)
                    .child("Loading issues...")
                    .into_any_element()
            } else if st.items.is_empty() {
                div()
                    .py_6()
                    .text_sm()
                    .text_color(colors.muted_foreground)
                    .child("No issues found.")
                    .into_any_element()
            } else {
                let rows = st.items.iter().map(|issue| {
                    let url = issue.url.clone();
                    let host_open = Arc::clone(&host_api);
                    let number = issue.number;
                    let branch_cmd = format!(
                        "git checkout -b {}",
                        branch_name_for_issue(number, &issue.title, "issue")
                    );
                    let state_branch = state.clone();
                    let badge = state_badge_label(issue.state, false);

                    div()
                        .p_2()
                        .rounded_md()
                        .border_1()
                        .border_color(colors.border)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(colors.foreground)
                                        .child(format!("#{} {}", issue.number, issue.title)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(badge),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(format!("@{}", issue.author.login)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap_1()
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "forge-issue-branch-{number}"
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .label("Copy Branch Cmd")
                                            .on_click(move |_, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    branch_cmd.clone(),
                                                ));
                                                state_branch.update(cx, |s, cx| {
                                                    s.status = Some(format!(
                                                        "Copied branch command for #{number}"
                                                    ));
                                                    cx.notify();
                                                });
                                            }),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "forge-issue-open-{number}"
                                            )))
                                            .secondary()
                                            .xsmall()
                                            .label("Open")
                                            .on_click(move |_, _, _| {
                                                let _ = host_open.open_url(&url);
                                            }),
                                        ),
                                ),
                        )
                });
                div()
                    .w_full()
                    .max_h(px(340.0))
                    .overflow_y_scrollbar()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(rows)
                    .into_any_element()
            };

            dialog
                .width(px(640.0))
                .title(dialog_title.clone())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(filter_bar)
                        .child(content)
                        .when_some(st.status, |el, msg| {
                            el.child(div().text_xs().text_color(colors.success).child(msg))
                        })
                        .when_some(st.error, |el, msg| {
                            el.child(div().text_xs().text_color(colors.danger).child(msg))
                        }),
                )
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
        ) -> githunk_plugin_forge_api::ForgeFuture<githunk_plugin_forge_api::PullRequestDetail> {
            Box::pin(async { Err(githunk_plugin_forge_api::ForgeError::Unsupported("stub".into())) })
        }

        fn create_pull_request(
            &self,
            _repo: &ForgeRepoRef,
            _request: CreatePrRequest,
        ) -> githunk_plugin_forge_api::ForgeFuture<PullRequestSummary> {
            Box::pin(async { Err(githunk_plugin_forge_api::ForgeError::Unsupported("stub".into())) })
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
            Box::pin(async { Err(githunk_plugin_forge_api::ForgeError::Unsupported("stub".into())) })
        }

        fn create_issue(
            &self,
            _repo: &ForgeRepoRef,
            _request: CreateIssueRequest,
        ) -> githunk_plugin_forge_api::ForgeFuture<IssueSummary> {
            Box::pin(async { Err(githunk_plugin_forge_api::ForgeError::Unsupported("stub".into())) })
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
    fn forge_plugin_emits_commands_and_autolink_decorations() {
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

        let decs = plugin.decorate_text("Fixes #123 and !45", &with_repo_ctx);
        assert_eq!(decs.len(), 2);
        assert_eq!(decs[0].label, "Fixes #123");
        assert!(decs[0].url.as_deref().is_some_and(|u| u.ends_with("/issues/123")));
        assert_eq!(decs[1].label, "!45");
        assert!(
            decs[1]
                .url
                .as_deref()
                .is_some_and(|u| u.ends_with("/-/merge_requests/45"))
        );
    }

    #[test]
    fn forge_context_provider_supports_compile_time_injection_and_service_key_degradation() {
        let remotes = vec![("origin".to_owned(), "git@dummy.example:repo.git".to_owned())];

        // 1. Optional ServiceRegistry lookup degrades gracefully to None when absent
        let services = githunk_plugin_api::ServiceRegistry::new();
        assert!(services.get::<ForgeContextKey>().is_none());

        // 2. Direct compile-time constructor injection via pure ForgeContextProvider trait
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

        // 3. Strongly-typed ServiceKey lookup once registered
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
}

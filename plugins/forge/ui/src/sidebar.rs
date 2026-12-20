use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_api::{ActiveRepoInfo, PluginReadContext, PluginSettingsStore};
use githunk_plugin_forge_api::{
    AccountMatchReason, CreateIssueRequest, CreatePrRequest, ForgeAccountRecord, ForgeProvider,
    ForgeRegistry, ForgeRepoRef, ForgeStateFilter, IssueSummary, ListIssueQuery, ListPrQuery,
    PullRequestSummary, ReviewDecision, branch_name_for_issue, read_git_user_email,
    resolve_account_for_repo,
};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::Disableable as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::*;
use gpui_kit::{App, ClipboardItem, Context, Entity, FontWeight, Render, SharedString, Window, div, px};

use crate::accounts::{
    build_submit_review_request_from_comments, ci_badge_label, is_access_denied_error,
    is_auth_recoverable_error, load_forge_config, match_reason_label, repo_binding_key,
    restore_account_token_from_host, save_forge_config, state_badge_label,
    sync_custom_hosts_from_config,
};
use crate::auth_dialog::open_forge_auth_dialog;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ForgeSidebarMode {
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

pub(crate) struct ForgeSidebarPanelView {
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
pub(crate) fn render_or_create_sidebar_view(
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
    pub(crate) fn new(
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

    pub(crate) fn sync(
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


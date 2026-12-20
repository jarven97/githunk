use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_api::{ActiveRepoInfo, PluginReadContext, PluginSettingsStore};
use githunk_plugin_forge_api::{
    AccountMatchReason, CiState, CiStatusSummary, CreateIssueRequest, CreatePrRequest,
    ForgeAccountRecord, ForgeItemState, ForgeProvider, ForgeRegistry, ForgeRepoRef,
    ForgeStateFilter, IssueDetail, IssueSummary, ListIssueQuery, ListPrQuery, PullRequestDetail,
    PullRequestSummary, ResolvedForgeRemote, branch_name_for_issue, find_pr_template_path,
    read_git_user_email, resolve_account_for_repo,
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
use gpui_kit::{
    App, ClipboardItem, Context, Entity, FontWeight, Render, ScrollHandle, SharedString, Window,
    div, point, px,
};

use crate::accounts::{
    ci_badge_label, is_access_denied_error, is_auth_recoverable_error, load_forge_config,
    match_reason_label, repo_binding_key, restore_account_token_from_host, save_forge_config,
    state_badge_label, sync_custom_hosts_from_config,
};
use crate::auth_dialog::open_forge_auth_dialog;
use crate::provider_icon_path;
use crate::review_dialog::{decision_label, open_push_review_dialog};
use crate::{is_zh_locale, tr};

const PAGE_SIZE: u32 = 30;
const MAX_SIDEBAR_CACHE_ENTRIES: usize = 32;

type SidebarCacheKey = (String, Option<String>, ForgeStateFilter);

#[derive(Clone)]
struct SidebarListCacheEntry<T> {
    items: Vec<T>,
    page: u32,
    has_more: bool,
}

/// Bounded LRU cache for Forge sidebar PR/Issue lists so switching between
/// repository tabs and filters returns cached results instantaneously without
/// unbounded memory growth.
struct BoundedSidebarCache<T> {
    capacity: usize,
    entries: Vec<(SidebarCacheKey, SidebarListCacheEntry<T>)>,
}

impl<T: Clone> BoundedSidebarCache<T> {
    fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: Vec::new(),
        }
    }

    fn get(&mut self, key: &SidebarCacheKey) -> Option<SidebarListCacheEntry<T>> {
        let idx = self.entries.iter().position(|(k, _)| k == key)?;
        let entry = self.entries.remove(idx);
        let cloned = entry.1.clone();
        self.entries.push(entry);
        Some(cloned)
    }

    fn insert(&mut self, key: SidebarCacheKey, value: SidebarListCacheEntry<T>) {
        if let Some(idx) = self.entries.iter().position(|(k, _)| k == &key) {
            self.entries.remove(idx);
        } else if self.entries.len() >= self.capacity {
            self.entries.remove(0);
        }
        self.entries.push((key, value));
    }

    fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Appends paginated items into `existing`, skipping duplicates by item number.
/// Returns the number of newly inserted items.
pub(crate) fn merge_paginated_items_by_number<T, F>(
    existing: &mut Vec<T>,
    incoming: Vec<T>,
    number_of: F,
) -> usize
where
    F: Fn(&T) -> u64,
{
    let mut seen: HashSet<u64> = existing.iter().map(&number_of).collect();
    let mut added = 0usize;
    for item in incoming {
        let num = number_of(&item);
        if seen.insert(num) {
            existing.push(item);
            added += 1;
        }
    }
    added
}

fn compute_has_more(
    provider_id: &str,
    mode: ForgeSidebarMode,
    page: u32,
    fetched_len: usize,
    added: usize,
) -> bool {
    if fetched_len == 0 {
        return false;
    }
    if page > 1 && added == 0 {
        return false;
    }
    // GitHub's `/issues` endpoint includes PRs in its `per_page` window and we
    // filter PRs out client-side, so a non-empty page with `< PAGE_SIZE` issues
    // can still have additional pages.
    if provider_id == "github" && mode == ForgeSidebarMode::Issues {
        true
    } else {
        fetched_len >= PAGE_SIZE as usize
    }
}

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
    selected_remote_by_worktree: Rc<RefCell<HashMap<PathBuf, String>>>,
    last_auth_revision: u64,
    active_repo: Option<ActiveRepoInfo>,
    host: Option<Arc<dyn githunk_platform::AppHost>>,
    settings: Option<Rc<PluginSettingsStore>>,
    all_remotes: Vec<ResolvedForgeRemote>,
    unsupported_remotes: Vec<String>,
    selected_remote_name: Option<String>,
    target: Option<(Rc<dyn ForgeProvider>, ForgeRepoRef)>,
    matched_ssh_alias: Option<String>,
    resolved_account: Option<(ForgeAccountRecord, AccountMatchReason)>,
    host_accounts: Vec<ForgeAccountRecord>,
    repo_key: Option<String>,
    authenticated: bool,
    filter: ForgeStateFilter,
    prs: Vec<PullRequestSummary>,
    issues: Vec<IssueSummary>,
    page: u32,
    has_more: bool,
    loading: bool,
    loading_more: bool,
    creating: bool,
    detail_loading: bool,
    selected_pr_detail: Option<PullRequestDetail>,
    selected_issue_detail: Option<IssueDetail>,
    detail_gen: u64,
    branch_ci: Option<(String, CiStatusSummary)>,
    ci_gen: u64,
    submit_gen: u64,
    template_gen: u64,
    status: Option<String>,
    error: Option<String>,
    error_needs_auth: bool,
    error_is_access_denied: bool,
    load_gen: u64,
    pr_cache: BoundedSidebarCache<PullRequestSummary>,
    issue_cache: BoundedSidebarCache<IssueSummary>,
    list_scroll: ScrollHandle,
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
    selected_remote_by_worktree: &Rc<RefCell<HashMap<PathBuf, String>>>,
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
                    Rc::clone(selected_remote_by_worktree),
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
        selected_remote_by_worktree: Rc<RefCell<HashMap<PathBuf, String>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let title_placeholder = match mode {
            ForgeSidebarMode::PullRequests => tr("PR / MR 标题", "PR / MR title"),
            ForgeSidebarMode::Issues => tr("Issue 标题", "Issue title"),
        };
        let title_input = cx.new(|cx| InputState::new(window, cx).placeholder(title_placeholder));
        let source_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr("源分支", "Source branch")));
        let target_input = cx.new(|cx| {
            let mut input =
                InputState::new(window, cx).placeholder(tr("目标分支", "Target branch"));
            input.set_value("main", window, cx);
            input
        });
        let body_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(tr("描述...", "Description..."))
                .soft_wrap(true)
        });
        let initial_rev = auth_revision.get();
        Self {
            mode,
            registry,
            auth_revision,
            ssh_aliases,
            selected_remote_by_worktree,
            last_auth_revision: initial_rev,
            active_repo: None,
            host: None,
            settings: None,
            all_remotes: Vec::new(),
            unsupported_remotes: Vec::new(),
            selected_remote_name: None,
            target: None,
            matched_ssh_alias: None,
            resolved_account: None,
            host_accounts: Vec::new(),
            repo_key: None,
            authenticated: false,
            filter: ForgeStateFilter::Open,
            prs: Vec::new(),
            issues: Vec::new(),
            page: 0,
            has_more: false,
            loading: false,
            loading_more: false,
            creating: false,
            detail_loading: false,
            selected_pr_detail: None,
            selected_issue_detail: None,
            detail_gen: 0,
            branch_ci: None,
            ci_gen: 0,
            submit_gen: 0,
            template_gen: 0,
            status: None,
            error: None,
            error_needs_auth: false,
            error_is_access_denied: false,
            load_gen: 0,
            pr_cache: BoundedSidebarCache::new(MAX_SIDEBAR_CACHE_ENTRIES),
            issue_cache: BoundedSidebarCache::new(MAX_SIDEBAR_CACHE_ENTRIES),
            list_scroll: ScrollHandle::new(),
            title_input,
            source_input,
            target_input,
            body_input,
        }
    }

    fn remote_key_for(entry: &ResolvedForgeRemote) -> String {
        format!(
            "{}:{}:{}/{}@{}",
            entry.remote_name,
            entry.provider.id(),
            entry.repo.host,
            entry.repo.full_name(),
            entry.ssh_alias.as_deref().unwrap_or("")
        )
    }

    fn current_cache_key(&self) -> Option<SidebarCacheKey> {
        let repo_key = self.repo_key.clone()?;
        let account_id = self
            .resolved_account
            .as_ref()
            .map(|(acc, _)| acc.id.clone());
        Some((repo_key, account_id, self.filter))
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
        if let Some(host) = self.host.as_ref() {
            self.authenticated = restore_account_token_from_host(
                host.as_ref(),
                provider.as_ref(),
                &repo.host,
                self.resolved_account
                    .as_ref()
                    .map(|(acc, _)| acc.id.as_str()),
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
        self.status = Some(if is_zh_locale() {
            format!("已切换到账号 @{login} 并绑定当前仓库")
        } else {
            format!("Switched to @{login} and bound to this repository")
        });
        self.error = None;
        self.error_needs_auth = false;
        self.error_is_access_denied = false;
        self.restore_from_cache_or_load(true, cx);
    }

    fn select_remote(&mut self, remote_name: &str, cx: &mut Context<Self>) {
        let Some(chosen) = self
            .all_remotes
            .iter()
            .find(|r| r.remote_name == remote_name)
            .cloned()
        else {
            return;
        };
        if let Some(worktree) = self.active_repo.as_ref().map(|r| r.worktree_path.clone()) {
            self.selected_remote_by_worktree
                .borrow_mut()
                .insert(worktree, chosen.remote_name.clone());
        }
        let next_key = Some(Self::remote_key_for(&chosen));
        if next_key == self.repo_key {
            return;
        }
        self.selected_remote_name = Some(chosen.remote_name);
        self.target = Some((chosen.provider, chosen.repo));
        self.matched_ssh_alias = chosen.ssh_alias;
        self.repo_key = next_key;
        self.status = None;
        self.error = None;
        self.error_needs_auth = false;
        self.error_is_access_denied = false;
        self.submit_gen = self.submit_gen.wrapping_add(1);
        self.template_gen = self.template_gen.wrapping_add(1);
        self.detail_gen = self.detail_gen.wrapping_add(1);
        self.ci_gen = self.ci_gen.wrapping_add(1);
        self.creating = false;
        self.detail_loading = false;
        self.selected_pr_detail = None;
        self.selected_issue_detail = None;
        self.branch_ci = None;
        self.restore_from_cache_or_load(false, cx);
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

        let all_remotes = active_repo
            .as_ref()
            .map(|repo| {
                self.registry.resolve_all_remotes_with_ssh_aliases(
                    repo.remotes.iter().map(|(n, u)| (n.as_str(), u.as_str())),
                    &self.ssh_aliases,
                )
            })
            .unwrap_or_default();

        let matched_names: HashSet<&str> = all_remotes
            .iter()
            .map(|entry| entry.remote_name.as_str())
            .collect();
        let unsupported_remotes: Vec<String> = active_repo
            .as_ref()
            .map(|repo| {
                let mut names = Vec::new();
                for (name, _) in &repo.remotes {
                    if !matched_names.contains(name.as_str()) && !names.contains(name) {
                        names.push(name.clone());
                    }
                }
                names
            })
            .unwrap_or_default();

        let preferred_remote_name = active_repo.as_ref().and_then(|repo| {
            self.selected_remote_by_worktree
                .borrow()
                .get(&repo.worktree_path)
                .cloned()
        });
        let chosen = preferred_remote_name
            .as_deref()
            .and_then(|name| all_remotes.iter().find(|r| r.remote_name == name))
            .or_else(|| all_remotes.first())
            .cloned();

        let (selected_remote_name, target, ssh_alias, next_key) = match chosen {
            Some(entry) => {
                let key = Self::remote_key_for(&entry);
                (
                    Some(entry.remote_name),
                    Some((entry.provider, entry.repo)),
                    entry.ssh_alias,
                    Some(key),
                )
            }
            None => (None, None, None, None),
        };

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
        self.all_remotes = all_remotes;
        self.unsupported_remotes = unsupported_remotes;
        self.selected_remote_name = selected_remote_name;
        self.target = target;
        self.matched_ssh_alias = ssh_alias;
        self.repo_key = next_key;
        self.last_auth_revision = auth_rev;

        if auth_changed {
            self.pr_cache.clear();
            self.issue_cache.clear();
        }

        if repo_changed {
            self.submit_gen = self.submit_gen.wrapping_add(1);
            self.template_gen = self.template_gen.wrapping_add(1);
            self.detail_gen = self.detail_gen.wrapping_add(1);
            self.ci_gen = self.ci_gen.wrapping_add(1);
            self.creating = false;
            self.detail_loading = false;
            self.selected_pr_detail = None;
            self.selected_issue_detail = None;
            self.branch_ci = None;
        }

        if repo_changed || auth_changed {
            self.status = None;
            self.error = None;
            self.error_needs_auth = false;
            self.error_is_access_denied = false;
            if self.target.is_some() {
                self.restore_from_cache_or_load(auth_changed, cx);
            } else {
                self.resolve_and_restore_active_account();
                self.prs.clear();
                self.issues.clear();
                self.page = 0;
                self.has_more = false;
                self.loading = false;
                self.loading_more = false;
            }
        }
    }

    fn restore_from_cache_or_load(&mut self, force_refresh: bool, cx: &mut Context<Self>) {
        self.resolve_and_restore_active_account();
        if self.target.is_none() {
            return;
        }
        if !force_refresh && let Some(cache_key) = self.current_cache_key() {
            match self.mode {
                ForgeSidebarMode::PullRequests => {
                    if let Some(entry) = self.pr_cache.get(&cache_key) {
                        self.load_gen = self.load_gen.wrapping_add(1);
                        self.prs = entry.items;
                        self.page = entry.page;
                        self.has_more = entry.has_more;
                        self.loading = false;
                        self.loading_more = false;
                        self.error = None;
                        self.error_needs_auth = false;
                        self.error_is_access_denied = false;
                        self.list_scroll.set_offset(point(px(0.0), px(0.0)));
                        cx.notify();
                        return;
                    }
                }
                ForgeSidebarMode::Issues => {
                    if let Some(entry) = self.issue_cache.get(&cache_key) {
                        self.load_gen = self.load_gen.wrapping_add(1);
                        self.issues = entry.items;
                        self.page = entry.page;
                        self.has_more = entry.has_more;
                        self.loading = false;
                        self.loading_more = false;
                        self.error = None;
                        self.error_needs_auth = false;
                        self.error_is_access_denied = false;
                        self.list_scroll.set_offset(point(px(0.0), px(0.0)));
                        cx.notify();
                        return;
                    }
                }
            }
        }

        // Immediately clear stale items from any previous tab/remote before fetching
        // so the user never sees old tab data flash under the new filter.
        if !force_refresh {
            match self.mode {
                ForgeSidebarMode::PullRequests => self.prs.clear(),
                ForgeSidebarMode::Issues => self.issues.clear(),
            }
            self.page = 0;
            self.has_more = false;
            self.list_scroll.set_offset(point(px(0.0), px(0.0)));
        }

        self.fetch_page(1, false, cx);
    }

    fn load_more(&mut self, cx: &mut Context<Self>) {
        if self.loading || self.loading_more || !self.has_more {
            return;
        }
        let next_page = self.page.saturating_add(1).max(1);
        self.fetch_page(next_page, true, cx);
    }

    fn maybe_load_more_on_scroll(&mut self, cx: &mut Context<Self>) {
        if self.loading || self.loading_more || !self.has_more || self.error.is_some() {
            return;
        }
        let max_y = self.list_scroll.max_offset().y;
        let off_y = self.list_scroll.offset().y;
        if max_y > px(0.0) && (max_y + off_y) <= px(140.0) {
            self.load_more(cx);
        }
    }

    fn close_detail(&mut self, cx: &mut Context<Self>) {
        self.detail_gen = self.detail_gen.wrapping_add(1);
        self.detail_loading = false;
        self.selected_pr_detail = None;
        self.selected_issue_detail = None;
        cx.notify();
    }

    fn open_pr_detail(&mut self, number: u64, cx: &mut Context<Self>) {
        let Some((provider, repo)) = self.target.clone() else {
            return;
        };
        self.resolve_and_restore_active_account();
        self.detail_gen = self.detail_gen.wrapping_add(1);
        let detail_gen = self.detail_gen;
        self.creating = false;
        self.detail_loading = true;
        self.selected_pr_detail = None;
        self.selected_issue_detail = None;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = provider.get_pull_request(&repo, number).await;
            let _ = this.update(cx, |view, cx| {
                if view.detail_gen != detail_gen {
                    return;
                }
                view.detail_loading = false;
                match res {
                    Ok(detail) => view.selected_pr_detail = Some(detail),
                    Err(err) => {
                        view.error_needs_auth = is_auth_recoverable_error(&err);
                        view.error_is_access_denied = is_access_denied_error(&err);
                        view.error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_issue_detail(&mut self, number: u64, cx: &mut Context<Self>) {
        let Some((provider, repo)) = self.target.clone() else {
            return;
        };
        self.resolve_and_restore_active_account();
        self.detail_gen = self.detail_gen.wrapping_add(1);
        let detail_gen = self.detail_gen;
        self.creating = false;
        self.detail_loading = true;
        self.selected_pr_detail = None;
        self.selected_issue_detail = None;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = provider.get_issue(&repo, number).await;
            let _ = this.update(cx, |view, cx| {
                if view.detail_gen != detail_gen {
                    return;
                }
                view.detail_loading = false;
                match res {
                    Ok(detail) => view.selected_issue_detail = Some(detail),
                    Err(err) => {
                        view.error_needs_auth = is_auth_recoverable_error(&err);
                        view.error_is_access_denied = is_access_denied_error(&err);
                        view.error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn fetch_branch_ci(&mut self, cx: &mut Context<Self>) {
        if self.mode != ForgeSidebarMode::PullRequests {
            return;
        }
        let Some((provider, repo)) = self.target.clone() else {
            return;
        };
        let Some(branch) = self
            .active_repo
            .as_ref()
            .and_then(|r| r.head_branch.clone())
            .filter(|b| !b.is_empty())
        else {
            self.branch_ci = None;
            return;
        };
        self.ci_gen = self.ci_gen.wrapping_add(1);
        let ci_gen = self.ci_gen;
        cx.spawn(async move |this, cx| {
            let res = provider.get_branch_ci_status(&repo, &branch).await;
            let _ = this.update(cx, |view, cx| {
                if view.ci_gen != ci_gen {
                    return;
                }
                if let Ok(summary) = res {
                    view.branch_ci = Some((branch, summary));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn fetch_page(&mut self, page: u32, append: bool, cx: &mut Context<Self>) {
        let Some((provider, repo)) = self.target.clone() else {
            return;
        };
        self.resolve_and_restore_active_account();
        if !append {
            self.fetch_branch_ci(cx);
        }
        let cache_key = self.current_cache_key();
        self.load_gen = self.load_gen.wrapping_add(1);
        let load_gen = self.load_gen;
        let filter = self.filter;
        let mode = self.mode;
        let provider_id = provider.id().to_owned();
        if append {
            self.loading_more = true;
        } else {
            self.loading = true;
            self.loading_more = false;
        }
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
                            page,
                            per_page: PAGE_SIZE,
                        },
                    )
                    .await;
                let _ = this.update(cx, |view, cx| {
                    if view.load_gen != load_gen {
                        return;
                    }
                    view.loading = false;
                    view.loading_more = false;
                    match res {
                        Ok(items) => {
                            let fetched_len = items.len();
                            let added = if append {
                                merge_paginated_items_by_number(&mut view.prs, items, |pr| {
                                    pr.number
                                })
                            } else {
                                view.prs.clear();
                                merge_paginated_items_by_number(&mut view.prs, items, |pr| {
                                    pr.number
                                })
                            };
                            view.page = page;
                            view.has_more =
                                compute_has_more(&provider_id, mode, page, fetched_len, added);
                            view.error = None;
                            view.error_needs_auth = false;
                            view.error_is_access_denied = false;
                            if let Some(key) = cache_key {
                                view.pr_cache.insert(
                                    key,
                                    SidebarListCacheEntry {
                                        items: view.prs.clone(),
                                        page: view.page,
                                        has_more: view.has_more,
                                    },
                                );
                            }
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
                            page,
                            per_page: PAGE_SIZE,
                        },
                    )
                    .await;
                let _ = this.update(cx, |view, cx| {
                    if view.load_gen != load_gen {
                        return;
                    }
                    view.loading = false;
                    view.loading_more = false;
                    match res {
                        Ok(items) => {
                            let fetched_len = items.len();
                            let added = if append {
                                merge_paginated_items_by_number(&mut view.issues, items, |issue| {
                                    issue.number
                                })
                            } else {
                                view.issues.clear();
                                merge_paginated_items_by_number(&mut view.issues, items, |issue| {
                                    issue.number
                                })
                            };
                            view.page = page;
                            view.has_more =
                                compute_has_more(&provider_id, mode, page, fetched_len, added);
                            view.error = None;
                            view.error_needs_auth = false;
                            view.error_is_access_denied = false;
                            if let Some(key) = cache_key {
                                view.issue_cache.insert(
                                    key,
                                    SidebarListCacheEntry {
                                        items: view.issues.clone(),
                                        page: view.page,
                                        has_more: view.has_more,
                                    },
                                );
                            }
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
                view.pr_cache.clear();
                view.issue_cache.clear();
                view.restore_from_cache_or_load(true, cx);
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
            self.error = Some(tr("标题不能为空", "Title cannot be empty").to_owned());
            self.error_needs_auth = false;
            cx.notify();
            return;
        }
        match self.mode {
            ForgeSidebarMode::PullRequests => {
                let source = self.source_input.read(cx).value().trim().to_owned();
                let target = self.target_input.read(cx).value().trim().to_owned();
                if source.is_empty() || target.is_empty() {
                    self.error = Some(
                        tr(
                            "源分支和目标分支不能为空",
                            "Source and target branches cannot be empty",
                        )
                        .to_owned(),
                    );
                    self.error_needs_auth = false;
                    cx.notify();
                    return;
                }
                self.submit_gen = self.submit_gen.wrapping_add(1);
                let submit_gen = self.submit_gen;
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
                        if view.submit_gen != submit_gen {
                            return;
                        }
                        view.loading = false;
                        match res {
                            Ok(pr) => {
                                view.creating = false;
                                view.status = Some(if is_zh_locale() {
                                    format!("已创建 PR #{}", pr.number)
                                } else {
                                    format!("Created PR #{}", pr.number)
                                });
                                view.error = None;
                                view.error_needs_auth = false;
                                view.pr_cache.clear();
                                view.filter = ForgeStateFilter::Open;
                                view.restore_from_cache_or_load(true, cx);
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
                self.submit_gen = self.submit_gen.wrapping_add(1);
                let submit_gen = self.submit_gen;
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
                        if view.submit_gen != submit_gen {
                            return;
                        }
                        view.loading = false;
                        match res {
                            Ok(issue) => {
                                view.creating = false;
                                view.status = Some(if is_zh_locale() {
                                    format!("已创建 Issue #{}", issue.number)
                                } else {
                                    format!("Created Issue #{}", issue.number)
                                });
                                view.error = None;
                                view.error_needs_auth = false;
                                view.issue_cache.clear();
                                view.filter = ForgeStateFilter::Open;
                                view.restore_from_cache_or_load(true, cx);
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

fn render_state_badge(
    state: ForgeItemState,
    is_draft: bool,
    colors: &gpui_kit::component::ThemeColor,
) -> gpui_kit::AnyElement {
    let label = state_badge_label(state, is_draft);
    let (bg, fg) = if is_draft && state == ForgeItemState::Open {
        (colors.secondary, colors.muted_foreground)
    } else {
        match state {
            ForgeItemState::Open => (colors.success.opacity(0.16), colors.success),
            ForgeItemState::Merged => (colors.accent.opacity(0.18), colors.accent),
            ForgeItemState::Closed => (colors.danger.opacity(0.15), colors.danger),
        }
    };
    div()
        .px_1p5()
        .py(px(1.0))
        .rounded_sm()
        .bg(bg)
        .text_color(fg)
        .font_weight(FontWeight::MEDIUM)
        .child(label)
        .into_any_element()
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

        let auth_status_dot_color = if self.authenticated {
            colors.success
        } else {
            colors.warning
        };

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
                    })
                    .when_some(
                        self.branch_ci
                            .as_ref()
                            .filter(|(_, ci)| ci.state != CiState::Unknown)
                            .cloned(),
                        |row, (branch, ci)| {
                            let host_for_ci = self.host.clone();
                            let ci_url = ci.target_url.clone();
                            let badge = ci_badge_label(ci.state).unwrap_or("CI");
                            let ci_label = format!("{badge} {branch}");
                            let ci_tip = if is_zh_locale() {
                                format!(
                                    "分支 {branch} CI: {badge} ({}/{} 通过)",
                                    ci.passed_count, ci.total_count
                                )
                            } else {
                                format!(
                                    "Branch {branch} CI: {badge} ({}/{} passed)",
                                    ci.passed_count, ci.total_count
                                )
                            };
                            let ci_color = match ci.state {
                                CiState::Success => colors.success,
                                CiState::Failure => colors.danger,
                                CiState::Pending => colors.warning,
                                CiState::Neutral | CiState::Unknown => colors.muted_foreground,
                            };
                            row.child(
                                Button::new(SharedString::from(format!("{prefix}-branch-ci")))
                                    .ghost()
                                    .xsmall()
                                    .label(ci_label)
                                    .text_color(ci_color)
                                    .tooltip(ci_tip)
                                    .on_click(move |_, _, _| {
                                        if let (Some(host), Some(url)) =
                                            (host_for_ci.as_ref(), ci_url.as_deref())
                                        {
                                            let _ = host.open_url(url);
                                        }
                                    }),
                            )
                        },
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_0p5()
                    .child(
                        div()
                            .relative()
                            .child(
                                Button::new(SharedString::from(format!("{prefix}-auth")))
                                    .icon(Icon::new(AssetIconName::Globe).size_3p5())
                                    .ghost()
                                    .xsmall()
                                    .p_0p5()
                                    .tooltip(if self.authenticated {
                                        if is_zh_locale() {
                                            format!("账号管理（已连接 {provider_name}）")
                                        } else {
                                            format!("Accounts ({provider_name} connected)")
                                        }
                                    } else {
                                        tr(
                                            "账号管理（未连接，点击登录或添加账号）",
                                            "Accounts (not connected, click to sign in)",
                                        )
                                        .to_owned()
                                    })
                                    .text_color(if self.authenticated {
                                        colors.foreground
                                    } else {
                                        colors.muted_foreground
                                    })
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.open_auth(window, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .right(px(1.0))
                                    .bottom(px(1.0))
                                    .w(px(6.0))
                                    .h(px(6.0))
                                    .rounded_full()
                                    .bg(auth_status_dot_color)
                                    .border_1()
                                    .border_color(colors.sidebar),
                            ),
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
                                        tr("返回列表", "Back")
                                    } else {
                                        tr("新建", "New")
                                    })
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.creating = !view.creating;
                                        view.error = None;
                                        view.template_gen = view.template_gen.wrapping_add(1);
                                        if view.creating {
                                            view.selected_pr_detail = None;
                                            view.selected_issue_detail = None;
                                            view.detail_loading = false;
                                            if view.mode == ForgeSidebarMode::PullRequests
                                                && view
                                                    .body_input
                                                    .read(cx)
                                                    .value()
                                                    .trim()
                                                    .is_empty()
                                                && let Some(repo) = view.active_repo.as_ref()
                                            {
                                                let worktree = repo.worktree_path.clone();
                                                let template_gen = view.template_gen;
                                                let window_handle = window.window_handle();
                                                cx.spawn(async move |this, cx| {
                                                    let tpl = cx
                                                        .background_executor()
                                                        .spawn(async move {
                                                            load_pr_template_from_worktree(
                                                                &worktree,
                                                            )
                                                        })
                                                        .await;
                                                    let Some(tpl) = tpl else {
                                                        return;
                                                    };
                                                    let _ = window_handle.update(
                                                        cx,
                                                        |_, window, cx| {
                                                            let _ = this.update(cx, |view, cx| {
                                                                if !view.creating
                                                                    || view.template_gen
                                                                        != template_gen
                                                                    || !view
                                                                        .body_input
                                                                        .read(cx)
                                                                        .value()
                                                                        .trim()
                                                                        .is_empty()
                                                                {
                                                                    return;
                                                                }
                                                                view.body_input.update(
                                                                    cx,
                                                                    |input, cx| {
                                                                        input.set_value(
                                                                            tpl, window, cx,
                                                                        );
                                                                    },
                                                                );
                                                            });
                                                        },
                                                    );
                                                })
                                                .detach();
                                            }
                                        }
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
                                    .tooltip(tr("刷新", "Refresh"))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.restore_from_cache_or_load(true, cx);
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
                                .child(tr(
                                    "当前仓库未检测到 GitHub / GitLab 远程地址。",
                                    "No GitHub or GitLab remote detected for this repository.",
                                )),
                        )
                        .child(
                            Button::new(SharedString::from(format!("{prefix}-connect-empty")))
                                .secondary()
                                .small()
                                .icon(Icon::new(AssetIconName::Globe).size_3p5())
                                .label(tr("账号管理", "Accounts"))
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.open_auth(window, cx);
                                })),
                        ),
                );
        };

        let remote_switcher = if self.all_remotes.len() >= 2
            || (!self.all_remotes.is_empty() && !self.unsupported_remotes.is_empty())
        {
            let mut pills = div().flex().flex_wrap().items_center().gap_1();
            for (idx, remote) in self.all_remotes.iter().enumerate() {
                let is_selected = self
                    .selected_remote_name
                    .as_deref()
                    .is_some_and(|n| n == remote.remote_name);
                let remote_name = remote.remote_name.clone();
                let label = format!("{} · {}", remote.remote_name, remote.repo.full_name());
                let tooltip = format!(
                    "{} ({}/{})",
                    remote.provider.display_name(),
                    remote.repo.host,
                    remote.repo.full_name()
                );
                let mut btn = Button::new(SharedString::from(format!("{prefix}-remote-{idx}")))
                    .xsmall()
                    .label(label)
                    .tooltip(tooltip);
                if let Some(icon_path) = provider_icon_path(remote.provider.id()) {
                    btn = btn.icon(Icon::empty().path(SharedString::from(icon_path)).size_3());
                }
                let btn = if is_selected {
                    btn.primary()
                } else {
                    btn.ghost()
                };
                pills = pills.child(btn.on_click(cx.listener(move |view, _, _, cx| {
                    view.select_remote(&remote_name, cx);
                })));
            }
            if !self.unsupported_remotes.is_empty() {
                let names = self.unsupported_remotes.join(", ");
                pills = pills.child(
                    div()
                        .px_1p5()
                        .py(px(1.0))
                        .rounded_sm()
                        .bg(colors.muted.opacity(0.45))
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(if is_zh_locale() {
                            format!("未支持: {names}")
                        } else {
                            format!("Unsupported: {names}")
                        }),
                );
            }
            Some(
                div()
                    .flex_none()
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(colors.sidebar_border)
                    .child(pills),
            )
        } else {
            None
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
                        let btn =
                            Button::new(SharedString::from(format!("{prefix}-filter-{label}")))
                                .xsmall()
                                .label(label);
                        let btn = if self.filter == f {
                            btn.primary()
                        } else {
                            btn.ghost()
                        };
                        btn.on_click(cx.listener(move |view, _, _, cx| {
                            if view.filter != f || view.error.is_some() {
                                let force = view.filter == f && view.error.is_some();
                                view.filter = f;
                                view.creating = false;
                                view.restore_from_cache_or_load(force, cx);
                            }
                        }))
                    }),
                ),
            )
            .child(div().text_xs().text_color(colors.muted_foreground).child(
                if self.has_more && item_count > 0 {
                    format!("{item_count}+")
                } else {
                    format!("{item_count}")
                },
            ));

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
                    let btn =
                        Button::new(SharedString::from(format!("{prefix}-switch-account-{idx}")))
                            .xsmall()
                            .label(format!("@{}", acc.login));
                    let btn = if is_active {
                        btn.primary()
                    } else {
                        btn.ghost()
                    };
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
                    Button::new(SharedString::from(format!("{prefix}-quick-switch-{idx}")))
                        .primary()
                        .xsmall()
                        .label(if is_zh_locale() {
                            format!("切换到 @{}", acc.login)
                        } else {
                            format!("Switch to @{}", acc.login)
                        })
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
                            .child(tr("当前账号无权访问此仓库", "Current account does not have access to this repository")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(tr("检测到该主机存在其他已连接账号，点击一键切换并绑定当前仓库：", "Other connected accounts exist for this host. Click to switch and bind this repository:")),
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
                            .child(if is_zh_locale() { format!("{provider_name} API 请求受限") } else { format!("{provider_name} API rate limit reached") }),
                    )
                    .child(div().text_xs().text_color(colors.muted_foreground).child(
                        tr("未登录请求受限于公共 IP 速率配额，登录账号后可提升额度并访问私有仓库。", "Unauthenticated requests are limited by public IP quota. Sign in to raise limits and access private repos."),
                    ))
                    .when_some(self.error.clone(), |box_el, detail| {
                        box_el.child(div().text_xs().text_color(colors.danger).child(detail))
                    })
                    .child(
                        Button::new(SharedString::from(format!("{prefix}-connect-ratelimit")))
                            .primary()
                            .xsmall()
                            .icon(Icon::new(AssetIconName::Globe).size_3())
                            .label(tr("立即登录账号", "Sign In Now"))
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
                                    ForgeSidebarMode::PullRequests => {
                                        tr("创建 PR / MR", "Create PR / MR")
                                    }
                                    ForgeSidebarMode::Issues => tr("创建 Issue", "Create Issue"),
                                })
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.submit_create(cx);
                                })),
                        )
                        .child(
                            Button::new(SharedString::from(format!("{prefix}-cancel-create")))
                                .ghost()
                                .small()
                                .label(tr("取消", "Cancel"))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.creating = false;
                                    view.error = None;
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element()
        } else if self.detail_loading
            || self.selected_pr_detail.is_some()
            || self.selected_issue_detail.is_some()
        {
            self.render_inline_detail_panel(prefix, &colors, cx)
        } else if self.loading && item_count == 0 {
            div()
                .flex_1()
                .p_3()
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(match self.mode {
                    ForgeSidebarMode::PullRequests => {
                        tr("正在加载 Pull Requests...", "Loading Pull Requests...")
                    }
                    ForgeSidebarMode::Issues => tr("正在加载 Issues...", "Loading Issues..."),
                })
                .into_any_element()
        } else if item_count == 0 {
            div()
                .flex_1()
                .p_3()
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(match self.mode {
                    ForgeSidebarMode::PullRequests => tr("暂无 Pull Request", "No Pull Requests"),
                    ForgeSidebarMode::Issues => tr("暂无 Issue", "No Issues"),
                })
                .into_any_element()
        } else {
            let host_api = self.host.clone();
            let remote_name_for_fetch = self
                .selected_remote_name
                .as_deref()
                .unwrap_or("origin")
                .to_owned();
            let mut list = div()
                .id(SharedString::from(format!("{prefix}-list-scroll")))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.list_scroll)
                .on_scroll(cx.listener(|view, _, _, cx| {
                    view.maybe_load_more_on_scroll(cx);
                }))
                .p_2()
                .flex()
                .flex_col()
                .gap_1p5();

            match self.mode {
                ForgeSidebarMode::PullRequests => {
                    for pr in &self.prs {
                        let number = pr.number;
                        let url = pr.url.clone();
                        let refspec = provider.pr_fetch_refspec(number);
                        let fetch_cmd =
                            format!("git fetch {remote_name_for_fetch} {refspec}:pr-{number}");
                        let ci_label = ci_badge_label(pr.ci_state);
                        let prov_rev = Rc::clone(&provider);
                        let repo_rev = repo.clone();
                        let pr_for_review = pr.clone();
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
                                        .child(render_state_badge(pr.state, pr.is_draft, &colors))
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
                                                    Some(if is_zh_locale() { format!("已复制 #{number} 拉取命令") } else { format!("Copied fetch command for #{number}") });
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
                                            .tooltip(tr("向远端 PR / MR 提交代码评审（评论 / 批准 / 请求修改）", "Submit a review (Comment / Approve / Request Changes) to this PR / MR"))
                                            .on_click(cx.listener(move |view, _, window, cx| {
                                                let this_auth = cx.weak_entity();
                                                #[allow(clippy::type_complexity)]
let on_open_auth:
                                                    Rc<dyn Fn(&mut Window, &mut App)> =
                                                    Rc::new(move |window, cx| {
                                                        let _ = this_auth.update(cx, |v, cx| {
                                                            v.open_auth(window, cx);
                                                        });
                                                    });
                                                let this_done = cx.weak_entity();
                                                #[allow(clippy::type_complexity)]
let on_submitted: Rc<
                                                    dyn Fn(
                                                        u64,
                                                        githunk_plugin_forge_api::ReviewDecision,
                                                        &mut App,
                                                    ),
                                                > = Rc::new(move |pr_num, decision, cx| {
                                                    let _ = this_done.update(cx, |v, cx| {
                                                        v.status = Some(if is_zh_locale() {
                                                            format!(
                                                                "已向 #{pr_num} 提交评审（{}）",
                                                                decision_label(decision)
                                                            )
                                                        } else {
                                                            format!(
                                                                "Submitted review to #{pr_num} ({})",
                                                                decision_label(decision)
                                                            )
                                                        });
                                                        v.error = None;
                                                        v.error_needs_auth = false;
                                                        cx.notify();
                                                    });
                                                });
                                                open_push_review_dialog(
                                                    Rc::clone(&prov_rev),
                                                    repo_rev.clone(),
                                                    pr_for_review.clone(),
                                                    view.authenticated,
                                                    on_open_auth,
                                                    on_submitted,
                                                    window,
                                                    cx,
                                                );
                                            })),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "{prefix}-detail-{number}"
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .label(tr("详情", "Details"))
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                view.open_pr_detail(number, cx);
                                            })),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "{prefix}-open-{number}"
                                            )))
                                            .secondary()
                                            .xsmall()
                                            .label(tr("打开", "Open"))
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
                                        .child(render_state_badge(issue.state, false, &colors))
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
                                                view.status = Some(if is_zh_locale() {
                                                    format!("已复制 #{number} 分支命令")
                                                } else {
                                                    format!("Copied branch command for #{number}")
                                                });
                                                cx.notify();
                                            })),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "{prefix}-detail-{number}"
                                            )))
                                            .ghost()
                                            .xsmall()
                                            .label(tr("详情", "Details"))
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                view.open_issue_detail(number, cx);
                                            })),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "{prefix}-open-{number}"
                                            )))
                                            .secondary()
                                            .xsmall()
                                            .label(tr("打开", "Open"))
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

            if self.loading_more {
                list = list.child(
                    div()
                        .py_2()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(tr("正在加载更多...", "Loading more...")),
                );
            } else if self.has_more {
                list = list.child(
                    div().py_1().flex().items_center().justify_center().child(
                        Button::new(SharedString::from(format!("{prefix}-load-more")))
                            .ghost()
                            .xsmall()
                            .label(tr("加载更多", "Load More"))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.load_more(cx);
                            })),
                    ),
                );
            } else {
                list = list.child(
                    div()
                        .py_1p5()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(if is_zh_locale() {
                            format!("已加载全部 ({item_count})")
                        } else {
                            format!("All loaded ({item_count})")
                        }),
                );
            }

            div()
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(list)
                .vertical_scrollbar(&self.list_scroll)
                .into_any_element()
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(colors.sidebar)
            .child(header)
            .when_some(remote_switcher, |panel, bar| panel.child(bar))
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

impl ForgeSidebarPanelView {
    fn render_inline_detail_panel(
        &self,
        prefix: &str,
        colors: &gpui_kit::component::ThemeColor,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let back_btn = Button::new(SharedString::from(format!("{prefix}-detail-back")))
            .ghost()
            .xsmall()
            .label(tr("← 返回列表", "← Back"))
            .on_click(cx.listener(|view, _, _, cx| {
                view.close_detail(cx);
            }));

        if self.detail_loading {
            return div()
                .flex_1()
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().flex().items_center().child(back_btn))
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(tr("正在加载详情...", "Loading details...")),
                )
                .into_any_element();
        }

        let host_api = self.host.clone();
        let mut content = div()
            .id(SharedString::from(format!("{prefix}-detail-scroll")))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_2p5()
            .flex()
            .flex_col()
            .gap_2();

        if let Some(detail) = &self.selected_pr_detail {
            let url = detail.summary.url.clone();
            let header_row = div()
                .flex()
                .items_center()
                .justify_between()
                .gap_1()
                .child(back_btn)
                .child(
                    Button::new(SharedString::from(format!("{prefix}-detail-open-pr")))
                        .secondary()
                        .xsmall()
                        .label(tr("在浏览器打开", "Open in Browser"))
                        .on_click(move |_, _, _| {
                            if let Some(host) = host_api.as_ref() {
                                let _ = host.open_url(&url);
                            }
                        }),
                );
            content = content
                .child(header_row)
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .child(format!(
                            "#{} {}",
                            detail.summary.number, detail.summary.title
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(render_state_badge(
                            detail.summary.state,
                            detail.summary.is_draft,
                            colors,
                        ))
                        .child(format!("@{}", detail.summary.author.login))
                        .child(format!(
                            "{} → {}",
                            detail.summary.source_branch, detail.summary.target_branch
                        ))
                        .when_some(detail.mergeable, |row, mergeable| {
                            row.child(if mergeable {
                                tr("可合并", "Mergeable")
                            } else {
                                tr("存在冲突", "Conflicts")
                            })
                        }),
                )
                .child(
                    div()
                        .p_2()
                        .rounded_sm()
                        .border_1()
                        .border_color(colors.sidebar_border)
                        .bg(colors.background.opacity(0.45))
                        .text_xs()
                        .text_color(colors.foreground)
                        .whitespace_normal()
                        .child(if detail.body.trim().is_empty() {
                            tr("（无描述）", "(No description)").to_owned()
                        } else {
                            detail.body.clone()
                        }),
                );
            if !detail.comments.is_empty() {
                content = content.child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.muted_foreground)
                        .child(if is_zh_locale() {
                            format!("评论 ({})", detail.comments.len())
                        } else {
                            format!("Comments ({})", detail.comments.len())
                        }),
                );
                for comment in &detail.comments {
                    content = content.child(
                        div()
                            .p_2()
                            .rounded_sm()
                            .border_1()
                            .border_color(colors.sidebar_border)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(colors.muted_foreground)
                                    .child(format!("@{}", comment.author.login)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.foreground)
                                    .whitespace_normal()
                                    .child(comment.body.clone()),
                            ),
                    );
                }
            }
        } else if let Some(detail) = &self.selected_issue_detail {
            let url = detail.summary.url.clone();
            let header_row = div()
                .flex()
                .items_center()
                .justify_between()
                .gap_1()
                .child(back_btn)
                .child(
                    Button::new(SharedString::from(format!("{prefix}-detail-open-issue")))
                        .secondary()
                        .xsmall()
                        .label(tr("在浏览器打开", "Open in Browser"))
                        .on_click(move |_, _, _| {
                            if let Some(host) = host_api.as_ref() {
                                let _ = host.open_url(&url);
                            }
                        }),
                );
            content = content
                .child(header_row)
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .child(format!(
                            "#{} {}",
                            detail.summary.number, detail.summary.title
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(render_state_badge(detail.summary.state, false, colors))
                        .child(format!("@{}", detail.summary.author.login)),
                )
                .child(
                    div()
                        .p_2()
                        .rounded_sm()
                        .border_1()
                        .border_color(colors.sidebar_border)
                        .bg(colors.background.opacity(0.45))
                        .text_xs()
                        .text_color(colors.foreground)
                        .whitespace_normal()
                        .child(if detail.body.trim().is_empty() {
                            tr("（无描述）", "(No description)").to_owned()
                        } else {
                            detail.body.clone()
                        }),
                );
            if !detail.comments.is_empty() {
                content = content.child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.muted_foreground)
                        .child(if is_zh_locale() {
                            format!("评论 ({})", detail.comments.len())
                        } else {
                            format!("Comments ({})", detail.comments.len())
                        }),
                );
                for comment in &detail.comments {
                    content = content.child(
                        div()
                            .p_2()
                            .rounded_sm()
                            .border_1()
                            .border_color(colors.sidebar_border)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(colors.muted_foreground)
                                    .child(format!("@{}", comment.author.login)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.foreground)
                                    .whitespace_normal()
                                    .child(comment.body.clone()),
                            ),
                    );
                }
            }
        } else {
            content = content.child(back_btn);
        }

        content.into_any_element()
    }
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn load_pr_template_from_worktree(worktree: &std::path::Path) -> Option<String> {
    const CANDIDATES: &[&str] = &[
        ".github/pull_request_template.md",
        ".github/PULL_REQUEST_TEMPLATE.md",
        "pull_request_template.md",
        "PULL_REQUEST_TEMPLATE.md",
        "docs/pull_request_template.md",
        "docs/PULL_REQUEST_TEMPLATE.md",
        ".gitlab/merge_request_templates/default.md",
        ".gitlab/merge_request_templates/Default.md",
    ];
    let existing: Vec<&str> = CANDIDATES
        .iter()
        .copied()
        .filter(|rel| worktree.join(rel).is_file())
        .collect();
    let chosen = find_pr_template_path(&existing)?;
    let content = std::fs::read_to_string(worktree.join(chosen)).ok()?;
    let trimmed = content.trim();
    (!trimmed.is_empty()).then_some(content)
}

#[cfg(target_family = "wasm")]
pub(crate) fn load_pr_template_from_worktree(_worktree: &std::path::Path) -> Option<String> {
    None
}

#[cfg(test)]
mod sidebar_cache_tests {
    use super::{BoundedSidebarCache, SidebarListCacheEntry};
    use githunk_plugin_forge_api::ForgeStateFilter;

    fn entry(items: Vec<u32>) -> SidebarListCacheEntry<u32> {
        SidebarListCacheEntry {
            items,
            page: 1,
            has_more: false,
        }
    }

    #[test]
    fn lru_evicts_oldest_and_promotes_on_get() {
        let mut cache = BoundedSidebarCache::new(2);
        let k1 = ("repo-a".to_owned(), None, ForgeStateFilter::Open);
        let k2 = ("repo-b".to_owned(), None, ForgeStateFilter::Open);
        let k3 = ("repo-c".to_owned(), None, ForgeStateFilter::Open);
        cache.insert(k1.clone(), entry(vec![1]));
        cache.insert(k2.clone(), entry(vec![2]));
        assert_eq!(cache.get(&k1).map(|e| e.items), Some(vec![1]));
        cache.insert(k3.clone(), entry(vec![3]));
        assert!(cache.get(&k2).is_none());
        assert_eq!(cache.get(&k1).map(|e| e.items), Some(vec![1]));
        assert_eq!(cache.get(&k3).map(|e| e.items), Some(vec![3]));
        cache.clear();
        assert!(cache.get(&k1).is_none());
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn loads_pr_template_from_worktree_when_present() {
        let dir = std::env::temp_dir().join(format!("githunk-pr-tpl-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let github_dir = dir.join(".github");
        std::fs::create_dir_all(&github_dir).expect("create .github");
        assert!(super::load_pr_template_from_worktree(&dir).is_none());

        std::fs::write(
            github_dir.join("pull_request_template.md"),
            "## Summary\n- [ ] Tested\n",
        )
        .expect("write template");
        assert_eq!(
            super::load_pr_template_from_worktree(&dir).as_deref(),
            Some("## Summary\n- [ ] Tested\n")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

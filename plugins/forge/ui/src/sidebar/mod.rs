mod actions;
mod avatar;
mod detail_comments;
mod detail_panel;
mod items_list;
mod render;
mod search_query;
#[cfg(test)]
mod tests;

#[cfg(not(target_family = "wasm"))]
pub(crate) use avatar::detect_image_format;
pub(crate) use avatar::forge_user_profile_url;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_api::{ActiveRepoInfo, PluginReadContext, PluginSettingsScope};
#[cfg(not(target_family = "wasm"))]
use githunk_plugin_forge_api::find_pr_template_path;
use githunk_plugin_forge_api::{
    AccountMatchReason, CiStatusSummary, ForgeAccountRecord, ForgeProvider, ForgeRegistry,
    ForgeRepoRef, ForgeStateFilter, ForgeUser, IssueDetail, IssueSummary, PrCommitSummary,
    PullRequestDetail, PullRequestSummary, ResolvedForgeRemote, resolve_account_for_repo,
    sort_accounts_for_repo_picker,
};
use gpui_kit::component::input::{
    InlineToken, InlineTokenClickEvent, InputEvent, InputState, TextareaState,
};
use gpui_kit::component::list::ListState;
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, ScrollStrategy, Subscription, Window};

use rust_i18n::t;

use crate::accounts::{
    load_forge_config, repo_binding_key, restore_account_token_from_host, save_forge_config,
    sync_custom_hosts_from_config,
};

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
    issues_endpoint_includes_prs: bool,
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
    // Providers whose `/issues` endpoint includes PRs in its `per_page` window
    // and filters PRs out client-side (e.g. GitHub REST v3) can still have more
    // pages even when a non-empty page returns `< PAGE_SIZE` issues.
    if issues_endpoint_includes_prs && mode == ForgeSidebarMode::Issues {
        true
    } else {
        fetched_len >= PAGE_SIZE as usize
    }
}

/// Case-insensitive multi-token search matcher for Pull Requests.
#[cfg(test)]
pub(crate) fn matches_pr_search(pr: &PullRequestSummary, query: &str) -> bool {
    let parsed = search_query::parse_forge_query(ForgeSidebarMode::PullRequests, query);
    search_query::matches_pr_query(pr, &parsed)
}

/// Case-insensitive multi-token search matcher for Issues.
#[cfg(test)]
pub(crate) fn matches_issue_search(issue: &IssueSummary, query: &str) -> bool {
    let parsed = search_query::parse_forge_query(ForgeSidebarMode::Issues, query);
    search_query::matches_issue_query(issue, &parsed)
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
    selected_remote_by_worktree: Rc<RefCell<HashMap<String, String>>>,
    last_auth_revision: u64,
    active_repo: Option<ActiveRepoInfo>,
    host: Option<Arc<dyn githunk_platform::AppHost>>,
    navigator: Option<Rc<dyn githunk_plugin_api::ShellNavigator>>,
    diff_host: Option<Rc<dyn githunk_plugin_api::WorkbenchDiffHost>>,
    settings: PluginSettingsScope,
    all_remotes: Vec<ResolvedForgeRemote>,
    unsupported_remotes: Vec<String>,
    selected_remote_name: Option<String>,
    target: Option<(Rc<dyn ForgeProvider>, ForgeRepoRef)>,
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
    pr_commits: Vec<PrCommitSummary>,
    pr_commits_collapsed: bool,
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
    #[cfg(not(target_family = "wasm"))]
    avatar_cache: RefCell<avatar::AvatarCache>,
    items_list: Entity<ListState<items_list::ForgeItemsListDelegate>>,
    search_input: Entity<InputState>,
    search_catalog: Rc<RefCell<search_query::SearchSuggestionCatalog>>,
    search_suggestions: Entity<ListState<search_query::ForgeSearchSuggestionDelegate>>,
    syncing_search_tokens: bool,
    _search_sub: Subscription,
    title_input: Entity<InputState>,
    source_input: Entity<InputState>,
    target_input: Entity<InputState>,
    body_input: Entity<TextareaState>,
    _body_sub: Subscription,
    detail_comment_input: Entity<TextareaState>,
    _detail_comment_sub: Subscription,
    comment_submitting: bool,
    comment_submit_gen: u64,
    mentionable_users_cache: HashMap<String, Vec<ForgeUser>>,
    mention_load_gen: u64,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_or_create_sidebar_view(
    slot: &Rc<RefCell<Option<Entity<ForgeSidebarPanelView>>>>,
    mode: ForgeSidebarMode,
    registry: &Rc<ForgeRegistry>,
    auth_revision: &Rc<Cell<u64>>,
    selected_remote_by_worktree: &Rc<RefCell<HashMap<String, String>>>,
    settings: &PluginSettingsScope,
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
                    Rc::clone(selected_remote_by_worktree),
                    settings.clone(),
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
    let navigator = ctx
        .service::<githunk_plugin_api::ShellNavigatorKey>()
        .map(|s| Rc::clone(&s.0));
    let diff_host = ctx.service::<githunk_plugin_api::WorkbenchDiffHostKey>();
    entity.update(cx, |view, cx| {
        view.navigator = navigator;
        view.diff_host = diff_host;
        view.sync(active_repo, host, window, cx);
    });
    entity.into_any_element()
}

impl ForgeSidebarPanelView {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        mode: ForgeSidebarMode,
        registry: Rc<ForgeRegistry>,
        auth_revision: Rc<Cell<u64>>,
        selected_remote_by_worktree: Rc<RefCell<HashMap<String, String>>>,
        settings: PluginSettingsScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search_placeholder = match mode {
            ForgeSidebarMode::PullRequests => "state:open author:@me label:bug branch:main ...",
            ForgeSidebarMode::Issues => "state:open author:@me label:bug ...",
        };
        let search_input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder(search_placeholder);
            input.set_value(search_query::initial_search_content(), window, cx);
            input
        });
        let sidebar_weak = cx.weak_entity();
        let items_list = cx.new(|cx| {
            ListState::new(
                items_list::ForgeItemsListDelegate::new(mode.id_prefix(), sidebar_weak),
                window,
                cx,
            )
            .searchable(false)
        });
        let search_catalog = Rc::new(RefCell::new(
            search_query::SearchSuggestionCatalog::default(),
        ));
        let search_suggestions = cx.new(|cx| {
            ListState::new(
                search_query::ForgeSearchSuggestionDelegate::new(
                    mode,
                    search_input.clone(),
                    Rc::clone(&search_catalog),
                ),
                window,
                cx,
            )
        });
        let _search_sub = cx.subscribe_in(
            &search_input,
            window,
            |view, _, event: &InputEvent, _window, cx| match event {
                InputEvent::Change => {
                    view.sync_search_tokens_and_filter(false, cx);
                }
                InputEvent::PressEnter { .. } => {
                    view.sync_search_tokens_and_filter(true, cx);
                }
                _ => {}
            },
        );
        let title_placeholder = match mode {
            ForgeSidebarMode::PullRequests => t!("forge.sidebar.pr_title_placeholder").to_string(),
            ForgeSidebarMode::Issues => t!("forge.sidebar.issue_title_placeholder").to_string(),
        };
        let title_input = cx.new(|cx| InputState::new(window, cx).placeholder(title_placeholder));
        let source_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("forge.common.source_branch").to_string())
        });
        let target_input = cx.new(|cx| {
            let mut input = InputState::new(window, cx)
                .placeholder(t!("forge.common.target_branch").to_string());
            input.set_value("main", window, cx);
            input
        });
        let body_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(
                    githunk_comment_ui::DEFAULT_COMPOSER_MIN_ROWS,
                    githunk_comment_ui::DEFAULT_COMPOSER_MAX_ROWS,
                )
                .placeholder(t!("forge.common.description_placeholder").to_string())
                .soft_wrap(true)
        });
        let detail_comment_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(
                    githunk_comment_ui::DEFAULT_COMPOSER_MIN_ROWS,
                    githunk_comment_ui::DEFAULT_COMPOSER_MAX_ROWS,
                )
                .placeholder(t!("forge.detail.comment_placeholder").to_string())
                .soft_wrap(true)
        });
        let _body_sub = cx.subscribe(&body_input, |_, _, event: &InputEvent, cx| {
            if matches!(
                event,
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur
            ) {
                cx.notify();
            }
        });
        let _detail_comment_sub =
            cx.subscribe(&detail_comment_input, |_, _, event: &InputEvent, cx| {
                if matches!(
                    event,
                    InputEvent::Change | InputEvent::Focus | InputEvent::Blur
                ) {
                    cx.notify();
                }
            });
        let initial_rev = auth_revision.get();
        Self {
            mode,
            registry,
            auth_revision,
            selected_remote_by_worktree,
            last_auth_revision: initial_rev,
            active_repo: None,
            host: None,
            navigator: None,
            diff_host: None,
            settings,
            all_remotes: Vec::new(),
            unsupported_remotes: Vec::new(),
            selected_remote_name: None,
            target: None,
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
            pr_commits: Vec::new(),
            pr_commits_collapsed: false,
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
            #[cfg(not(target_family = "wasm"))]
            avatar_cache: RefCell::new(avatar::AvatarCache::new(avatar::MAX_AVATAR_CACHE_ENTRIES)),
            items_list,
            search_input,
            search_catalog,
            search_suggestions,
            syncing_search_tokens: false,
            _search_sub,
            title_input,
            source_input,
            target_input,
            body_input,
            _body_sub,
            detail_comment_input,
            _detail_comment_sub,
            comment_submitting: false,
            comment_submit_gen: 0,
            mentionable_users_cache: HashMap::new(),
            mention_load_gen: 0,
        }
    }

    pub(super) fn refresh_search_suggestion_catalog(&self) {
        let mut catalog = self.search_catalog.borrow_mut();
        match self.mode {
            ForgeSidebarMode::PullRequests => catalog.update_from_prs(&self.prs),
            ForgeSidebarMode::Issues => catalog.update_from_issues(&self.issues),
        }
    }

    pub(super) fn search_query(&self, cx: &App) -> String {
        self.search_input.read(cx).value().to_string()
    }

    pub(super) fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_input.update(cx, |input, cx| {
            input.set_value(String::new(), window, cx);
        });
        self.sync_search_tokens_and_filter(true, cx);
    }

    pub(super) fn sync_search_tokens_and_filter(
        &mut self,
        commit_cursor_word: bool,
        cx: &mut Context<Self>,
    ) {
        if self.syncing_search_tokens {
            return;
        }
        let raw = self.search_input.read(cx).value().to_string();
        let cursor = if commit_cursor_word {
            None
        } else {
            Some(self.search_input.read(cx).selected_range().end)
        };
        let content = search_query::build_search_input_content(self.mode, &raw, cursor);
        self.syncing_search_tokens = true;
        self.search_input.update(cx, |input, cx| {
            let _ = input.set_tokens(content, cx);
        });
        self.syncing_search_tokens = false;

        let parsed = search_query::parse_forge_query(self.mode, &raw);
        if parsed.remote_filter != self.filter {
            self.filter = parsed.remote_filter;
            self.creating = false;
            self.restore_from_cache_or_load(false, cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn handle_search_token_click(
        &mut self,
        ev: &InlineTokenClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = ev.range().clone();
        let token_id = ev.token().id().as_ref();
        if let Some(next) = search_query::next_cycled_token(self.mode, token_id) {
            self.search_input.update(cx, |input, cx| {
                let _ =
                    input.replace_range_with_token(range, InlineToken::new(next, next), window, cx);
            });
        } else {
            let raw = self.search_input.read(cx).value().to_string();
            let mut remove_end = range.end.min(raw.len());
            while remove_end < raw.len() && !raw.is_char_boundary(remove_end) {
                remove_end += 1;
            }
            if raw.as_bytes().get(remove_end) == Some(&b' ') {
                remove_end += 1;
            }
            let mut remove_start = range.start.min(remove_end);
            while remove_start > 0 && !raw.is_char_boundary(remove_start) {
                remove_start -= 1;
            }
            let mut next_raw = String::with_capacity(raw.len());
            next_raw.push_str(&raw[..remove_start]);
            next_raw.push_str(&raw[remove_end..]);
            let next_content = search_query::build_search_input_content(self.mode, &next_raw, None);
            self.search_input.update(cx, |input, cx| {
                input.set_value(next_content, window, cx);
            });
        }
        self.sync_search_tokens_and_filter(true, cx);
    }

    fn remote_key_for(entry: &ResolvedForgeRemote) -> String {
        format!(
            "{}:{}:{}/{}",
            entry.remote_name,
            entry.provider.id(),
            entry.repo.host,
            entry.repo.full_name()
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
        let config = load_forge_config(&self.settings);
        sync_custom_hosts_from_config(&self.registry, &config);
        let host_account_refs = config.accounts_for_host(provider.id(), &repo.host);
        self.host_accounts = sort_accounts_for_repo_picker(&host_account_refs, repo)
            .into_iter()
            .cloned()
            .collect();
        let binding_key = repo_binding_key(repo);
        self.resolved_account = resolve_account_for_repo(&config, repo, &[binding_key.as_str()])
            .map(|r| (r.account.clone(), r.reason));
        if let Some(host) = self.host.as_ref() {
            let active_account_id = self
                .resolved_account
                .as_ref()
                .filter(|(acc, _)| acc.is_active())
                .map(|(acc, _)| acc.id.as_str());
            self.authenticated = restore_account_token_from_host(
                host.as_ref(),
                provider.as_ref(),
                &repo.host,
                active_account_id,
            );
        }
    }

    pub(super) fn switch_account(&mut self, account_id: &str, cx: &mut Context<Self>) {
        let Some((_, repo)) = self.target.clone() else {
            return;
        };
        let mut config = load_forge_config(&self.settings);
        let login = config
            .find_account(account_id)
            .map(|a| a.login.clone())
            .unwrap_or_else(|| account_id.to_owned());
        config.bind_repo(repo_binding_key(&repo), account_id);
        save_forge_config(&self.settings, &config);
        let next_rev = self.auth_revision.get().wrapping_add(1);
        self.auth_revision.set(next_rev);
        self.last_auth_revision = next_rev;
        self.status =
            Some(t!("forge.sidebar.switched_account", login = login.as_str()).to_string());
        self.error = None;
        self.error_needs_auth = false;
        self.error_is_access_denied = false;
        self.restore_from_cache_or_load(true, cx);
    }

    pub(super) fn clear_account_binding(&mut self, cx: &mut Context<Self>) {
        let Some((_, repo)) = self.target.clone() else {
            return;
        };
        let mut config = load_forge_config(&self.settings);
        let binding_key = repo_binding_key(&repo);
        if config.bound_account_id(&binding_key).is_none() {
            return;
        }
        config.unbind_repo(&binding_key);
        save_forge_config(&self.settings, &config);
        let next_rev = self.auth_revision.get().wrapping_add(1);
        self.auth_revision.set(next_rev);
        self.last_auth_revision = next_rev;
        self.status = Some(t!("forge.sidebar.restored_default_account").to_string());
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
        if let Some(worktree_key) = self
            .active_repo
            .as_ref()
            .map(|r| githunk_util::path::normalize_path_key_lexical(&r.worktree_path))
        {
            let mut map = self.selected_remote_by_worktree.borrow_mut();
            if map.len() >= 64 && !map.contains_key(&worktree_key) {
                map.clear();
            }
            map.insert(worktree_key, chosen.remote_name.clone());
        }
        let next_key = Some(Self::remote_key_for(&chosen));
        if next_key == self.repo_key {
            return;
        }
        self.selected_remote_name = Some(chosen.remote_name);
        self.target = Some((chosen.provider, chosen.repo));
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.host = Some(Arc::clone(&host));
        let config = load_forge_config(&self.settings);
        sync_custom_hosts_from_config(&self.registry, &config);

        let all_remotes = active_repo
            .as_ref()
            .map(|repo| {
                self.registry
                    .resolve_all_remotes(repo.remotes.iter().map(|(n, u)| (n.as_str(), u.as_str())))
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
            let key = githunk_util::path::normalize_path_key_lexical(&repo.worktree_path);
            self.selected_remote_by_worktree.borrow().get(&key).cloned()
        });
        let chosen = preferred_remote_name
            .as_deref()
            .and_then(|name| all_remotes.iter().find(|r| r.remote_name == name))
            .or_else(|| all_remotes.first())
            .cloned();

        let (selected_remote_name, target, next_key) = match chosen {
            Some(entry) => {
                let key = Self::remote_key_for(&entry);
                (
                    Some(entry.remote_name),
                    Some((entry.provider, entry.repo)),
                    Some(key),
                )
            }
            None => (None, None, None),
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
                        self.refresh_search_suggestion_catalog();
                        self.page = entry.page;
                        self.has_more = entry.has_more;
                        self.loading = false;
                        self.loading_more = false;
                        self.error = None;
                        self.error_needs_auth = false;
                        self.error_is_access_denied = false;
                        self.reset_list_scroll(cx);
                        cx.notify();
                        return;
                    }
                }
                ForgeSidebarMode::Issues => {
                    if let Some(entry) = self.issue_cache.get(&cache_key) {
                        self.load_gen = self.load_gen.wrapping_add(1);
                        self.issues = entry.items;
                        self.refresh_search_suggestion_catalog();
                        self.page = entry.page;
                        self.has_more = entry.has_more;
                        self.loading = false;
                        self.loading_more = false;
                        self.error = None;
                        self.error_needs_auth = false;
                        self.error_is_access_denied = false;
                        self.reset_list_scroll(cx);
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
            self.reset_list_scroll(cx);
        }

        self.fetch_page(1, false, cx);
    }

    fn reset_list_scroll(&self, cx: &mut Context<Self>) {
        self.items_list.update(cx, |list, _| {
            list.scroll_handle().scroll_to_item(0, ScrollStrategy::Top);
        });
    }

    pub(super) fn load_more(&mut self, cx: &mut Context<Self>) {
        if self.loading || self.loading_more || !self.has_more {
            return;
        }
        let next_page = self.page.saturating_add(1).max(1);
        self.fetch_page(next_page, true, cx);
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

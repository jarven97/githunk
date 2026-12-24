use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_api::PluginSettingsScope;
use githunk_plugin_forge_api::{
    ForgeAccountRecord, ForgeProvider, ForgeRegistry, ForgeRepoRef, ForgeRepositorySummary,
    resolve_account_for_repo,
};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::Disableable as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::component::IndexPath;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::list::{List, ListDelegate, ListItem, ListState};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, FontWeight, SharedString, Subscription, Window, div, px};
use rust_i18n::t;

use crate::accounts::{
    default_host_for_provider, load_forge_config, repo_binding_key,
    restore_account_token_from_host, save_forge_config, sync_custom_hosts_from_config,
};
pub use crate::remote_repo_parser::{
    filter_user_repositories, parse_remote_repo_input, parse_remote_repo_url_query,
};
use crate::{AccountReposCache, provider_icon_path};

#[derive(Clone, Default)]
struct RemoteRepoDialogState {
    selected_account_id: Option<String>,
    repos: Vec<ForgeRepositorySummary>,
    repos_loading: bool,
    repos_error: Option<String>,
    repos_gen: u64,
    busy: bool,
    status: Option<String>,
    error: Option<String>,
}

type OnRepoSelectFn = Rc<dyn Fn(String, &mut Window, &mut App)>;

struct RemoteRepoListDelegate {
    items: Vec<ForgeRepositorySummary>,
    query_trimmed: String,
    selected_index: Option<IndexPath>,
    on_select: OnRepoSelectFn,
}

impl RemoteRepoListDelegate {
    fn new(on_select: OnRepoSelectFn) -> Self {
        Self {
            items: Vec::new(),
            query_trimmed: String::new(),
            selected_index: None,
            on_select,
        }
    }

    fn update_items(&mut self, items: Vec<ForgeRepositorySummary>, query_trimmed: String) {
        self.items = items;
        self.query_trimmed = query_trimmed;
        if let Some(ix) = self.selected_index
            && ix.row >= self.items.len()
        {
            self.selected_index = (!self.items.is_empty()).then_some(IndexPath::new(0));
        }
    }
}

impl ListDelegate for RemoteRepoListDelegate {
    type Item = ListItem;

    fn items_count(&self, _section: usize, _cx: &App) -> usize {
        self.items.len()
    }

    fn item_accessibility_label(&self, ix: IndexPath, _cx: &App) -> Option<SharedString> {
        let item = self.items.get(ix.row)?;
        let full_name = item.repo.full_name();
        let badge_label = if item.private {
            t!("forge.remote_repo.badge_private").to_string()
        } else {
            t!("forge.remote_repo.badge_public").to_string()
        };
        Some(SharedString::from(format!("{full_name} ({badge_label})")))
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        let item = self.items.get(ix.row)?;
        let colors = cx.theme().colors;
        let full_name = item.repo.full_name();
        let target_url = if item.web_url.trim().is_empty() {
            full_name.clone()
        } else {
            item.web_url.clone()
        };
        let is_selected_row = !self.query_trimmed.is_empty()
            && (self.query_trimmed == target_url.to_ascii_lowercase()
                || self.query_trimmed == full_name.to_ascii_lowercase());
        let is_private = item.private;
        let badge_label = if is_private {
            t!("forge.remote_repo.badge_private").to_string()
        } else {
            t!("forge.remote_repo.badge_public").to_string()
        };
        let desc = item
            .description
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let row_aria_label = format!("{full_name} ({badge_label})");

        Some(
            ListItem::new(ix.row)
                .w_full()
                .h(px(46.0))
                .px_2()
                .py_1()
                .accessibility_label(row_aria_label)
                .selected(is_selected_row)
                .child(
                    div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .justify_center()
                        .gap_0p5()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .truncate()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(colors.foreground)
                                        .child(full_name),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .px_1p5()
                                        .py(px(1.0))
                                        .rounded_sm()
                                        .text_xs()
                                        .when(is_private, |el| {
                                            el.bg(colors.warning.opacity(0.16))
                                                .text_color(colors.warning)
                                        })
                                        .when(!is_private, |el| {
                                            el.bg(colors.secondary)
                                                .text_color(colors.muted_foreground)
                                        })
                                        .child(badge_label),
                                ),
                        )
                        .when_some(desc, |el, text| {
                            el.child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .child(text),
                            )
                        }),
                ),
        )
    }

    fn render_empty(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        div()
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _window: &mut Window,
        _cx: &mut Context<ListState<Self>>,
    ) {
        self.selected_index = ix;
    }

    fn confirm(
        &mut self,
        _secondary: bool,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) {
        let Some(ix) = self.selected_index else {
            return;
        };
        let Some(item) = self.items.get(ix.row) else {
            return;
        };
        let target_url = if item.web_url.trim().is_empty() {
            item.repo.full_name()
        } else {
            item.web_url.clone()
        };
        (self.on_select)(target_url, window, cx);
    }
}

#[allow(clippy::too_many_arguments)]
fn trigger_load_account_repos(
    state: Entity<RemoteRepoDialogState>,
    provider: Rc<dyn ForgeProvider>,
    host_api: Arc<dyn githunk_platform::AppHost>,
    repos_cache: AccountReposCache,
    account: Option<ForgeAccountRecord>,
    force_refresh: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(account) = account else {
        state.update(cx, |s, cx| {
            s.repos_gen = s.repos_gen.wrapping_add(1);
            s.repos.clear();
            s.repos_loading = false;
            s.repos_error = None;
            cx.notify();
        });
        window.refresh();
        return;
    };

    if !force_refresh && let Some(cached) = repos_cache.borrow().get(&account.id).cloned() {
        state.update(cx, |s, cx| {
            s.repos_gen = s.repos_gen.wrapping_add(1);
            s.repos = cached;
            s.repos_loading = false;
            s.repos_error = None;
            cx.notify();
        });
        window.refresh();
        return;
    }

    provider.register_custom_host(&account.host);
    restore_account_token_from_host(
        host_api.as_ref(),
        provider.as_ref(),
        &account.host,
        Some(account.id.as_str()),
    );

    let next_gen = state.update(cx, |s, cx| {
        s.repos_gen = s.repos_gen.wrapping_add(1);
        if !force_refresh {
            s.repos.clear();
        }
        s.repos_loading = true;
        s.repos_error = None;
        cx.notify();
        s.repos_gen
    });
    let host_name = account.host.clone();
    let account_id = account.id.clone();
    window
        .spawn(cx, async move |cx| {
            let res = provider.list_user_repositories(&host_name, 1, 100).await;
            let _ = cx.update(|window, cx| {
                state.update(cx, |s, cx| {
                    if s.repos_gen != next_gen {
                        return;
                    }
                    s.repos_loading = false;
                    match res {
                        Ok(items) => {
                            repos_cache.borrow_mut().insert(account_id, items.clone());
                            s.repos = items;
                            s.repos_error = None;
                        }
                        Err(err) => {
                            s.repos.clear();
                            s.repos_error = Some(err.to_string());
                        }
                    }
                    cx.notify();
                });
                window.refresh();
            });
        })
        .detach();
}

#[allow(clippy::too_many_arguments)]
#[allow(clippy::type_complexity)]
pub(crate) fn open_forge_remote_repo_direct(
    raw_url: String,
    provider: Rc<dyn ForgeProvider>,
    repo_ref: ForgeRepoRef,
    ssh_alias: Option<String>,
    registry: Rc<ForgeRegistry>,
    host: Arc<dyn githunk_platform::AppHost>,
    settings: PluginSettingsScope,
    ssh_aliases: Rc<BTreeMap<String, String>>,
    account_repos_cache: AccountReposCache,
    router: Rc<dyn githunk_backend::BackendRouter>,
    open_repository: Rc<dyn Fn(githunk_core::RepoOrigin, PathBuf, &mut App)>,
    finish_command_palette: Option<Rc<dyn Fn(Result<(), String>, &mut Window, &mut App)>>,
    window: &mut Window,
    cx: &mut App,
) {
    let config = load_forge_config(&settings);
    sync_custom_hosts_from_config(&registry, &config);
    let binding_key = repo_binding_key(&repo_ref);
    let resolved_account = resolve_account_for_repo(
        &config,
        &repo_ref,
        &[binding_key.as_str()],
        ssh_alias.as_deref(),
        None,
    );
    restore_account_token_from_host(
        host.as_ref(),
        provider.as_ref(),
        &repo_ref.host,
        resolved_account.map(|r| r.account.id.as_str()),
    );

    let origin = githunk_plugin_forge_vfs::forge_virtual_origin(&repo_ref, None);
    let virtual_path = githunk_plugin_forge_vfs::forge_virtual_path(&repo_ref);
    let provider_id = provider.id().to_owned();

    window
        .spawn(cx, async move |cx| {
            let connect_res = router.connect(origin.clone()).await;
            let _ = cx.update(|window, cx| match connect_res {
                Ok(_) => {
                    if let Some(finish) = finish_command_palette.as_ref() {
                        finish(Ok(()), window, cx);
                    }
                    (open_repository)(origin, virtual_path, cx);
                }
                Err(err) => {
                    if let Some(finish) = finish_command_palette.as_ref() {
                        finish(Err(err.to_string()), window, cx);
                    } else {
                        open_forge_remote_repo_dialog_with_initial(
                            &provider_id,
                            &registry,
                            &host,
                            settings,
                            &ssh_aliases,
                            account_repos_cache,
                            router,
                            open_repository,
                            Some(raw_url),
                            Some(err.to_string()),
                            window,
                            cx,
                        );
                    }
                }
            });
        })
        .detach();
}

#[allow(clippy::too_many_arguments)]
#[allow(clippy::type_complexity)]
pub(crate) fn open_forge_remote_repo_dialog(
    provider_id: &str,
    registry: &Rc<ForgeRegistry>,
    host: &Arc<dyn githunk_platform::AppHost>,
    settings: PluginSettingsScope,
    ssh_aliases: &Rc<BTreeMap<String, String>>,
    account_repos_cache: AccountReposCache,
    router: Rc<dyn githunk_backend::BackendRouter>,
    open_repository: Rc<dyn Fn(githunk_core::RepoOrigin, PathBuf, &mut App)>,
    window: &mut Window,
    cx: &mut App,
) {
    open_forge_remote_repo_dialog_with_initial(
        provider_id,
        registry,
        host,
        settings,
        ssh_aliases,
        account_repos_cache,
        router,
        open_repository,
        None,
        None,
        window,
        cx,
    );
}

#[allow(clippy::too_many_arguments)]
#[allow(clippy::type_complexity)]
fn open_forge_remote_repo_dialog_with_initial(
    provider_id: &str,
    registry: &Rc<ForgeRegistry>,
    host: &Arc<dyn githunk_platform::AppHost>,
    settings: PluginSettingsScope,
    ssh_aliases: &Rc<BTreeMap<String, String>>,
    account_repos_cache: AccountReposCache,
    router: Rc<dyn githunk_backend::BackendRouter>,
    open_repository: Rc<dyn Fn(githunk_core::RepoOrigin, PathBuf, &mut App)>,
    initial_url: Option<String>,
    initial_error: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(provider) = registry.provider(provider_id) else {
        return;
    };
    let provider_id_owned = provider.id().to_owned();
    let provider_name = provider.display_name().to_owned();
    let initial_config = load_forge_config(&settings);
    sync_custom_hosts_from_config(registry, &initial_config);

    let provider_accounts: Vec<ForgeAccountRecord> = initial_config
        .accounts
        .iter()
        .filter(|acc| acc.provider == provider_id_owned)
        .cloned()
        .collect();
    let initial_account = provider_accounts
        .iter()
        .find(|acc| acc.is_default)
        .or_else(|| provider_accounts.first())
        .cloned();

    let placeholder = match provider_id_owned.as_str() {
        "gitlab" => t!("forge.remote_repo.input_placeholder_gitlab").to_string(),
        _ => t!("forge.remote_repo.input_placeholder_github").to_string(),
    };
    let repo_input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    if let Some(url) = initial_url {
        repo_input.update(cx, |input, cx| input.set_value(url, window, cx));
    }

    let state = cx.new(|_| RemoteRepoDialogState {
        selected_account_id: initial_account.as_ref().map(|a| a.id.clone()),
        error: initial_error,
        ..RemoteRepoDialogState::default()
    });
    let repo_input_for_list = repo_input.clone();
    let state_for_list = state.clone();
    let repo_list_state = cx.new(|cx| {
        let on_select: OnRepoSelectFn = Rc::new(move |val, window, cx| {
            repo_input_for_list.update(cx, |input, cx| {
                input.set_value(val, window, cx);
            });
            state_for_list.update(cx, |s, cx| {
                s.error = None;
                cx.notify();
            });
            window.refresh();
        });
        ListState::new(RemoteRepoListDelegate::new(on_select), window, cx).searchable(false)
    });

    let _input_sub: Rc<Subscription> =
        Rc::new(
            window.subscribe(&repo_input, cx, |_input, event, window, _cx| {
                if matches!(event, InputEvent::Change) {
                    window.refresh();
                }
            }),
        );

    if let Some(acc) = initial_account.clone() {
        trigger_load_account_repos(
            state.clone(),
            Rc::clone(&provider),
            Arc::clone(host),
            Rc::clone(&account_repos_cache),
            Some(acc),
            false,
            window,
            cx,
        );
    }

    let registry_rc = Rc::clone(registry);
    let ssh_aliases_rc = Rc::clone(ssh_aliases);
    let host_api = Arc::clone(host);
    let accounts_rc = Rc::new(provider_accounts);
    let provider_rc = Rc::clone(&provider);

    window.defer(cx, move |window, cx| {
        let _keep_sub = Rc::clone(&_input_sub);
        window.open_dialog(cx, move |dialog, _window, cx| {
            let _ = &_keep_sub;
            let colors = cx.theme().colors;
            let st = state.read(cx).clone();
            let current_query = repo_input.read(cx).value().to_string();
            let default_host = default_host_for_provider(&provider_id_owned);
            let show_host_in_pill = accounts_rc.iter().any(|acc| acc.host != default_host);

            let selected_account = st
                .selected_account_id
                .as_deref()
                .and_then(|id| accounts_rc.iter().find(|acc| acc.id == id))
                .cloned();

            let mut body = div().flex().flex_col().gap(px(10.0)).child(
                div().text_xs().text_color(colors.muted_foreground).child(
                    t!(
                        "forge.remote_repo.subtitle_provider",
                        provider = provider_name.as_str()
                    )
                    .to_string(),
                ),
            );

            if !accounts_rc.is_empty() {
                let mut account_pills = div().flex().flex_wrap().items_center().gap_1p5();
                for acc in accounts_rc.iter() {
                    let is_selected = st.selected_account_id.as_deref() == Some(acc.id.as_str());
                    let pill_label = if show_host_in_pill {
                        format!("@{} ({})", acc.login, acc.host)
                    } else {
                        format!("@{}", acc.login)
                    };
                    let state_click = state.clone();
                    let provider_click = Rc::clone(&provider_rc);
                    let host_click = Arc::clone(&host_api);
                    let cache_click = Rc::clone(&account_repos_cache);
                    let acc_click = acc.clone();
                    let btn = Button::new(SharedString::from(format!(
                        "forge-remote-account-{}",
                        acc.id
                    )))
                    .xsmall()
                    .disabled(st.busy)
                    .label(pill_label)
                    .aria_selected(is_selected);
                    let btn = if is_selected {
                        btn.secondary().selected(true)
                    } else {
                        btn.ghost()
                    };
                    account_pills = account_pills.child(btn.on_click(move |_, window, cx| {
                        state_click.update(cx, |s, cx| {
                            s.selected_account_id = Some(acc_click.id.clone());
                            s.error = None;
                            cx.notify();
                        });
                        trigger_load_account_repos(
                            state_click.clone(),
                            Rc::clone(&provider_click),
                            Arc::clone(&host_click),
                            Rc::clone(&cache_click),
                            Some(acc_click.clone()),
                            false,
                            window,
                            cx,
                        );
                    }));
                }

                let is_anonymous = st.selected_account_id.is_none();
                let state_anon = state.clone();
                let provider_anon = Rc::clone(&provider_rc);
                let host_anon = Arc::clone(&host_api);
                let cache_anon = Rc::clone(&account_repos_cache);
                let anon_btn = Button::new("forge-remote-account-anonymous")
                    .xsmall()
                    .disabled(st.busy)
                    .label(t!("forge.remote_repo.account_anonymous").to_string())
                    .aria_selected(is_anonymous);
                let anon_btn = if is_anonymous {
                    anon_btn.primary()
                } else {
                    anon_btn.ghost()
                };
                account_pills = account_pills.child(anon_btn.on_click(move |_, window, cx| {
                    state_anon.update(cx, |s, cx| {
                        s.selected_account_id = None;
                        s.error = None;
                        cx.notify();
                    });
                    trigger_load_account_repos(
                        state_anon.clone(),
                        Rc::clone(&provider_anon),
                        Arc::clone(&host_anon),
                        Rc::clone(&cache_anon),
                        None,
                        false,
                        window,
                        cx,
                    );
                }));

                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(t!("forge.remote_repo.account_label").to_string()),
                        )
                        .child(account_pills),
                );
            }

            body = body.child(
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
                    .child(
                        Input::new(&repo_input)
                            .aria_label(t!("forge.remote_repo.input_label").to_string()),
                    ),
            );

            if let Some(acc_for_refresh) = selected_account.clone() {
                let filtered = filter_user_repositories(&st.repos, &current_query);
                let state_refresh = state.clone();
                let provider_refresh = Rc::clone(&provider_rc);
                let host_refresh = Arc::clone(&host_api);
                let cache_refresh = Rc::clone(&account_repos_cache);
                let mut picker_box = div().flex().flex_col().gap_1().child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div().text_xs().text_color(colors.muted_foreground).child(
                                t!("forge.remote_repo.repo_list_label", count = filtered.len())
                                    .to_string(),
                            ),
                        )
                        .child(
                            Button::new("forge-remote-repo-refresh")
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(AssetIconName::RefreshCw).size_3())
                                .label(t!("forge.remote_repo.refresh").to_string())
                                .disabled(st.repos_loading || st.busy)
                                .on_click(move |_, window, cx| {
                                    trigger_load_account_repos(
                                        state_refresh.clone(),
                                        Rc::clone(&provider_refresh),
                                        Arc::clone(&host_refresh),
                                        Rc::clone(&cache_refresh),
                                        Some(acc_for_refresh.clone()),
                                        true,
                                        window,
                                        cx,
                                    );
                                }),
                        ),
                );

                let (list_content, use_fixed_height): (gpui_kit::AnyElement, bool) =
                    if st.repos_loading && st.repos.is_empty() {
                        (
                            div()
                                .py_4()
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(t!("forge.remote_repo.repo_list_loading").to_string())
                                .into_any_element(),
                            false,
                        )
                    } else if let Some(err) = st.repos_error.clone() {
                        (
                            div()
                                .p_2p5()
                                .text_xs()
                                .text_color(colors.danger)
                                .child(err)
                                .into_any_element(),
                            false,
                        )
                    } else if filtered.is_empty() {
                        (
                            div()
                                .py_4()
                                .px_2()
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_center()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(t!("forge.remote_repo.repo_list_empty").to_string())
                                .into_any_element(),
                            false,
                        )
                    } else {
                        let query_trimmed = current_query.trim().to_ascii_lowercase();
                        let items: Vec<ForgeRepositorySummary> =
                            filtered.iter().map(|&item| item.clone()).collect();
                        repo_list_state.update(cx, |list, _| {
                            list.delegate_mut().update_items(items, query_trimmed);
                        });
                        (
                            List::new(&repo_list_state).size_full().into_any_element(),
                            true,
                        )
                    };

                picker_box = picker_box.child(
                    div()
                        .w_full()
                        .when(use_fixed_height, |el| el.h(px(220.0)))
                        .when(!use_fixed_height, |el| el.max_h(px(220.0)).min_h(px(56.0)))
                        .rounded_md()
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.background.opacity(0.5))
                        .overflow_hidden()
                        .child(list_content),
                );
                body = body.child(picker_box);
            }

            body = body
                .when_some(st.status, |el, msg| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(msg),
                    )
                })
                .when_some(st.error, |el, msg| {
                    el.child(div().text_xs().text_color(colors.danger).child(msg))
                });

            let state_submit = state.clone();
            let repo_input_submit = repo_input.clone();
            let registry_submit = Rc::clone(&registry_rc);
            let ssh_submit = Rc::clone(&ssh_aliases_rc);
            let settings_submit = settings.clone();
            let host_api_submit = Arc::clone(&host_api);
            let router_submit = Rc::clone(&router);
            let open_repo_submit = Rc::clone(&open_repository);
            let selected_provider_id = provider_id_owned.clone();
            let selected_account_submit = selected_account.clone();

            let connect_label = if st.busy {
                t!("forge.remote_repo.connecting").to_string()
            } else {
                t!("forge.remote_repo.connect").to_string()
            };

            let title_text = t!(
                "forge.remote_repo.title_provider",
                provider = provider_name.as_str()
            )
            .to_string();
            let title_icon = provider_icon_path(&provider_id_owned);

            dialog
                .width(px(540.0))
                .title(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .when_some(title_icon, |el, path| {
                            el.child(Icon::empty().path(SharedString::from(path)).size_4())
                        })
                        .child(title_text),
                )
                .child(body)
                .footer(
                    DialogFooter::new()
                        .child(DialogClose::new().trigger(|b| {
                            b.label(t!("forge.common.cancel").to_string())
                                .disabled(st.busy)
                        }))
                        .child(
                            Button::new("forge-remote-repo-connect")
                                .primary()
                                .small()
                                .disabled(st.busy)
                                .label(connect_label)
                                .on_click(move |_, window, cx| {
                                    let raw_repo = repo_input_submit.read(cx).value().to_string();
                                    let mut config = load_forge_config(&settings_submit);
                                    sync_custom_hosts_from_config(&registry_submit, &config);
                                    let host_override = selected_account_submit
                                        .as_ref()
                                        .map(|acc| acc.host.as_str());
                                    let parsed = parse_remote_repo_input(
                                        &registry_submit,
                                        &raw_repo,
                                        &selected_provider_id,
                                        host_override,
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
                                            window.refresh();
                                            return;
                                        }
                                    };

                                    let binding_key = repo_binding_key(&repo_ref);
                                    if let Some(acc) =
                                        selected_account_submit.as_ref().filter(|acc| {
                                            acc.provider == provider.id()
                                                && acc.host == repo_ref.host
                                        })
                                    {
                                        restore_account_token_from_host(
                                            host_api_submit.as_ref(),
                                            provider.as_ref(),
                                            &repo_ref.host,
                                            Some(acc.id.as_str()),
                                        );
                                        config.bind_repo(binding_key, acc.id.as_str());
                                        save_forge_config(&settings_submit, &config);
                                    } else {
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
                                        );
                                    }

                                    let origin = githunk_plugin_forge_vfs::forge_virtual_origin(
                                        &repo_ref, None,
                                    );
                                    let virtual_path =
                                        githunk_plugin_forge_vfs::forge_virtual_path(&repo_ref);

                                    state_submit.update(cx, |s, cx| {
                                        s.busy = true;
                                        s.error = None;
                                        s.status =
                                            Some(t!("forge.remote_repo.connecting").to_string());
                                        cx.notify();
                                    });
                                    window.refresh();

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
                                                    window.refresh();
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

mod cards;
mod connect_panel;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_api::{
    PluginReadContext, PluginSettingsScope, ShellNavigator, ShellNavigatorKey, ViewHeaderParts,
};
use githunk_plugin_forge_api::{ForgePluginConfig, ForgeProvider, ForgeRegistry};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, FontWeight, Render, ScrollHandle, SharedString, Subscription,
    Window, div, px, rems,
};
use rust_i18n::t;

use crate::AccountReposCache;
use crate::accounts::{
    default_host_for_provider, load_forge_config, sync_custom_hosts_from_config,
};
use crate::auth_dialog::{ForgeAuthDialogState, UpdatingAccountTarget};

/// Returns all repository binding keys explicitly bound to `account_id`, in deterministic order.
pub(crate) fn bound_repos_for_account(config: &ForgePluginConfig, account_id: &str) -> Vec<String> {
    config
        .repo_account_bindings
        .iter()
        .filter(|(_, bound_id)| bound_id.as_str() == account_id)
        .map(|(repo_key, _)| repo_key.clone())
        .collect()
}

/// Formats a canonical binding key (`provider:host/owner/repo`) into a concise label
/// relative to the owning account's `(provider, host)`.
pub(crate) fn format_binding_key_for_account(
    binding_key: &str,
    provider: &str,
    host: &str,
) -> String {
    let lower_key = binding_key.to_ascii_lowercase();
    let host_prefix = format!(
        "{}:{}/",
        provider.trim().to_ascii_lowercase(),
        host.trim().to_ascii_lowercase()
    );
    if lower_key.starts_with(&host_prefix) && binding_key.len() > host_prefix.len() {
        return binding_key[host_prefix.len()..].to_owned();
    }
    let provider_prefix = format!("{}:", provider.trim().to_ascii_lowercase());
    if lower_key.starts_with(&provider_prefix) && binding_key.len() > provider_prefix.len() {
        return binding_key[provider_prefix.len()..].to_owned();
    }
    binding_key.to_owned()
}

/// Dedicated Workbench (`ViewSlot::NavigationPage`) view for managing all connected
/// GitHub / GitLab accounts, viewing identities (emails / orgs), inspecting and
/// unbinding repository bindings, and adding or refreshing tokens.
pub(crate) struct ForgeAccountsPageView {
    registry: Rc<ForgeRegistry>,
    providers: Rc<Vec<Rc<dyn ForgeProvider>>>,
    host: Arc<dyn githunk_platform::AppHost>,
    settings: PluginSettingsScope,
    auth_revision: Rc<Cell<u64>>,
    account_repos_cache: AccountReposCache,
    navigator: Option<Rc<dyn ShellNavigator>>,
    show_header: bool,
    form_open: bool,
    provider_filter: Option<String>,
    scroll_handle: ScrollHandle,
    auth_state: Entity<ForgeAuthDialogState>,
    host_input: Entity<InputState>,
    pat_input: Entity<InputState>,
    _auth_state_sub: Subscription,
}

impl ForgeAccountsPageView {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        registry: Rc<ForgeRegistry>,
        host: Arc<dyn githunk_platform::AppHost>,
        settings: PluginSettingsScope,
        auth_revision: Rc<Cell<u64>>,
        account_repos_cache: AccountReposCache,
        navigator: Option<Rc<dyn ShellNavigator>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let providers: Vec<Rc<dyn ForgeProvider>> = registry.providers().to_vec();
        let initial_config = load_forge_config(&settings);
        sync_custom_hosts_from_config(&registry, &initial_config);
        let initial_host = providers
            .first()
            .map(|p| default_host_for_provider(p.as_ref()))
            .unwrap_or_else(|| "github.com".to_owned());

        let host_input = cx.new(|cx| {
            let mut input = InputState::new(window, cx)
                .placeholder(t!("forge.auth.host_placeholder").to_string());
            input.set_value(initial_host, window, cx);
            input
        });
        let pat_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("forge.auth.pat_placeholder").to_string())
                .masked(true)
        });
        let auth_state = cx.new(|_| ForgeAuthDialogState::default());
        let auth_state_sub = cx.observe(&auth_state, |_, _, cx| cx.notify());

        Self {
            registry,
            providers: Rc::new(providers),
            host,
            settings,
            auth_revision,
            account_repos_cache,
            navigator,
            show_header: true,
            form_open: initial_config.accounts.is_empty(),
            provider_filter: None,
            scroll_handle: ScrollHandle::new(),
            auth_state,
            host_input,
            pat_input,
            _auth_state_sub: auth_state_sub,
        }
    }

    pub(crate) fn sync_context(
        &mut self,
        host: Arc<dyn githunk_platform::AppHost>,
        navigator: Option<Rc<dyn ShellNavigator>>,
    ) {
        self.host = host;
        if navigator.is_some() {
            self.navigator = navigator;
        }
        let config = load_forge_config(&self.settings);
        sync_custom_hosts_from_config(&self.registry, &config);
    }

    pub(crate) fn set_show_header(&mut self, show: bool, cx: &mut Context<Self>) {
        if self.show_header != show {
            self.show_header = show;
            cx.notify();
        }
    }

    pub(crate) fn on_activate(&mut self, cx: &mut Context<Self>) {
        let config = load_forge_config(&self.settings);
        sync_custom_hosts_from_config(&self.registry, &config);
        if config.accounts.is_empty() {
            self.form_open = true;
        }
        cx.notify();
    }

    pub(crate) fn open_add_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form_open = true;
        let idx = self.auth_state.read(cx).provider_idx;
        if let Some(provider) = self.providers.get(idx) {
            let default_host = default_host_for_provider(provider.as_ref());
            self.host_input.update(cx, |input, cx| {
                input.set_value(default_host, window, cx);
            });
        }
        self.auth_state.update(cx, |s, cx| {
            s.updating_account = None;
            s.device_challenge = None;
            s.error = None;
            s.status = None;
            cx.notify();
        });
        cx.notify();
    }

    pub(crate) fn open_update_token_form(
        &mut self,
        target: UpdatingAccountTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.form_open = true;
        let target_provider_idx = self
            .providers
            .iter()
            .position(|p| p.id() == target.provider);
        self.host_input.update(cx, |input, cx| {
            input.set_value(target.host.clone(), window, cx);
        });
        self.auth_state.update(cx, |s, cx| {
            if let Some(idx) = target_provider_idx {
                s.provider_idx = idx;
            }
            s.device_challenge = None;
            s.error = None;
            s.status = None;
            s.updating_account = Some(target);
            cx.notify();
        });
        cx.notify();
    }

    pub(crate) fn close_form(&mut self, cx: &mut Context<Self>) {
        self.form_open = false;
        self.auth_state.update(cx, |s, cx| {
            s.updating_account = None;
            s.device_challenge = None;
            cx.notify();
        });
        cx.notify();
    }

    pub(crate) fn summary_subtitle(&self) -> Option<String> {
        let config = load_forge_config(&self.settings);
        if config.accounts.is_empty() {
            return None;
        }
        let accounts = config.accounts.len();
        let bindings = config.repo_account_bindings.len();
        Some(if bindings > 0 {
            t!(
                "forge.accounts_page.summary_with_bindings",
                accounts = accounts,
                bindings = bindings
            )
            .to_string()
        } else {
            t!("forge.accounts_page.summary", accounts = accounts).to_string()
        })
    }

    pub(super) fn notify_auth_changed_callback(
        &self,
        cx: &mut Context<Self>,
    ) -> Rc<dyn Fn(&mut App)> {
        let auth_revision = Rc::clone(&self.auth_revision);
        let repos_cache = Rc::clone(&self.account_repos_cache);
        let nav = self.navigator.clone();
        let this = cx.weak_entity();
        Rc::new(move |cx| {
            auth_revision.set(auth_revision.get().wrapping_add(1));
            repos_cache.borrow_mut().clear();
            if let Some(nav) = nav.as_ref() {
                nav.persist_plugin_settings(cx);
            }
            let _ = this.update(cx, |_, cx| cx.notify());
        })
    }

    fn render_add_account_button(&self, id: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.weak_entity();
        Button::new(id)
            .primary()
            .small()
            .icon(Icon::new(AssetIconName::Plus).size_3p5())
            .label(t!("forge.auth.add_account").to_string())
            .on_click(move |_, window, cx| {
                let _ = this.update(cx, |view, cx| view.open_add_form(window, cx));
            })
            .into_any_element()
    }
}

impl Render for ForgeAccountsPageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        let config = load_forge_config(&self.settings);
        let st = self.auth_state.read(cx).clone();
        let notify_auth_changed = self.notify_auth_changed_callback(cx);
        let show_connect_panel =
            self.form_open || st.updating_account.is_some() || config.accounts.is_empty();

        let header = self.show_header.then(|| {
            let subtitle = self.summary_subtitle();
            h_flex()
                .id("forge-accounts-header")
                .test_support()
                .h_11()
                .flex_shrink_0()
                .px_4()
                .items_center()
                .justify_between()
                .gap_3()
                .bg(colors.sidebar)
                .border_b_1()
                .border_color(colors.border)
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .child(
                            Icon::new(AssetIconName::User)
                                .size_4()
                                .text_color(colors.primary),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(t!("forge.accounts_page.title").to_string()),
                        )
                        .when_some(subtitle, |row, text| {
                            row.child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .truncate()
                                    .child(text),
                            )
                        }),
                )
                .child(self.render_add_account_button("forge-accounts-header-add", cx))
        });

        let connect_panel_el = show_connect_panel.then(|| {
            connect_panel::render_connect_panel(
                self,
                &config,
                &st,
                &notify_auth_changed,
                !config.accounts.is_empty(),
                colors,
                cx,
            )
        });

        let filter_bar = (self.providers.len() > 1 && !config.accounts.is_empty()).then(|| {
            let this = cx.weak_entity();
            let active_filter = self.provider_filter.as_deref();
            let mut bar = h_flex()
                .items_center()
                .gap_0p5()
                .p(px(2.0))
                .rounded_md()
                .bg(colors.group_box)
                .border_1()
                .border_color(colors.border.opacity(0.6));

            let all_active = active_filter.is_none();
            let all_btn = Button::new("forge-accounts-filter-all")
                .xsmall()
                .label(
                    t!(
                        "forge.accounts_page.filter_all",
                        count = config.accounts.len()
                    )
                    .to_string(),
                )
                .on_click({
                    let this = this.clone();
                    move |_, _, cx| {
                        let _ = this.update(cx, |view, cx| {
                            view.provider_filter = None;
                            cx.notify();
                        });
                    }
                });
            bar = bar.child(if all_active {
                all_btn.secondary().selected(true)
            } else {
                all_btn.ghost()
            });

            for provider in self.providers.iter() {
                let prov_id = provider.id().to_owned();
                let count = config
                    .accounts
                    .iter()
                    .filter(|a| a.provider.eq_ignore_ascii_case(&prov_id))
                    .count();
                let is_active = active_filter.is_some_and(|f| f.eq_ignore_ascii_case(&prov_id));
                let mut btn = Button::new(SharedString::from(format!(
                    "forge-accounts-filter-{prov_id}"
                )))
                .xsmall()
                .label(format!("{} ({count})", provider.display_name()));
                if let Some(icon_path) = provider.icon_path() {
                    btn = btn.icon(Icon::empty().path(SharedString::from(icon_path)).size_3());
                }
                let btn = btn.on_click({
                    let this = this.clone();
                    let prov_id = prov_id.clone();
                    move |_, _, cx| {
                        let _ = this.update(cx, |view, cx| {
                            view.provider_filter = Some(prov_id.clone());
                            cx.notify();
                        });
                    }
                });
                bar = bar.child(if is_active {
                    btn.secondary().selected(true)
                } else {
                    btn.ghost()
                });
            }
            bar
        });

        let filtered_accounts: Vec<_> = config
            .accounts
            .iter()
            .filter(|acc| {
                self.provider_filter
                    .as_deref()
                    .is_none_or(|f| acc.provider.eq_ignore_ascii_case(f))
            })
            .collect();

        let status_banner = (!show_connect_panel).then(|| {
            let status_el = st.status.as_ref().map(|msg| {
                div()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .border_1()
                    .border_color(colors.success.opacity(0.35))
                    .bg(colors.success.opacity(0.1))
                    .text_xs()
                    .text_color(colors.success)
                    .child(msg.clone())
            });
            let error_el = st.error.as_ref().map(|msg| {
                div()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .border_1()
                    .border_color(colors.danger.opacity(0.4))
                    .bg(colors.danger.opacity(0.1))
                    .text_xs()
                    .text_color(colors.danger)
                    .child(msg.clone())
            });
            (status_el, error_el)
        });

        let accounts_section = if config.accounts.is_empty() {
            div()
                .p_4()
                .rounded_lg()
                .border_1()
                .border_color(colors.border)
                .bg(colors.group_box.opacity(0.5))
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(t!("forge.accounts_page.empty_hint").to_string())
                .into_any_element()
        } else {
            let mut list = v_flex().gap_3();
            if filtered_accounts.is_empty() {
                list = list.child(
                    div()
                        .p_4()
                        .rounded_lg()
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.group_box.opacity(0.5))
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(t!("forge.accounts_page.filter_empty").to_string()),
                );
            } else {
                for acc in filtered_accounts {
                    let bound_repos = bound_repos_for_account(&config, &acc.id);
                    let is_updating_this = st
                        .updating_account
                        .as_ref()
                        .is_some_and(|t| t.account_id == acc.id);
                    list = list.child(cards::render_account_card(
                        self,
                        acc,
                        &bound_repos,
                        is_updating_this,
                        &notify_auth_changed,
                        colors,
                        cx,
                    ));
                }
            }
            v_flex()
                .gap_3()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(colors.foreground)
                                .child(
                                    t!(
                                        "forge.auth.connected_accounts",
                                        count = config.accounts.len()
                                    )
                                    .to_string(),
                                ),
                        )
                        .when_some(filter_bar, |row, bar| row.child(bar)),
                )
                .child(list)
                .into_any_element()
        };

        let scroll_content = v_flex()
            .id("forge-accounts-content")
            .w_full()
            .max_w(rems(60.0))
            .mx_auto()
            .px(rems(2.5))
            .py(rems(1.75))
            .gap(rems(1.25))
            .when_some(status_banner, |col, (status_el, error_el)| {
                col.when_some(status_el, |col, el| col.child(el))
                    .when_some(error_el, |col, el| col.child(el))
            })
            .when_some(connect_panel_el, |col, panel| col.child(panel))
            .child(accounts_section);

        v_flex()
            .id("forge-accounts-page")
            .size_full()
            .min_w_0()
            .min_h_0()
            .bg(colors.background)
            .text_color(colors.foreground)
            .when_some(header, |col, header| col.child(header))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .w_full()
                    .child(
                        div()
                            .id("forge-accounts-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll_handle)
                            .child(scroll_content),
                    )
                    .vertical_scrollbar(&self.scroll_handle),
            )
    }
}

#[allow(clippy::too_many_arguments)]
fn ensure_accounts_page_entity(
    slot: &Rc<RefCell<Option<Entity<ForgeAccountsPageView>>>>,
    registry: &Rc<ForgeRegistry>,
    auth_revision: &Rc<Cell<u64>>,
    account_repos_cache: &AccountReposCache,
    settings: &PluginSettingsScope,
    ctx: &PluginReadContext<'_>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ForgeAccountsPageView> {
    let navigator = ctx.service::<ShellNavigatorKey>().map(|s| Rc::clone(&s.0));
    let host = Arc::clone(ctx.host);
    let entity = {
        let mut guard = slot.borrow_mut();
        if let Some(existing) = guard.as_ref() {
            existing.clone()
        } else {
            let created = cx.new(|cx| {
                ForgeAccountsPageView::new(
                    Rc::clone(registry),
                    Arc::clone(&host),
                    settings.clone(),
                    Rc::clone(auth_revision),
                    Rc::clone(account_repos_cache),
                    navigator.clone(),
                    window,
                    cx,
                )
            });
            *guard = Some(created.clone());
            created
        }
    };
    entity.update(cx, |view, _| {
        view.sync_context(host, navigator);
    });
    entity
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_or_create_accounts_page(
    slot: &Rc<RefCell<Option<Entity<ForgeAccountsPageView>>>>,
    registry: &Rc<ForgeRegistry>,
    auth_revision: &Rc<Cell<u64>>,
    account_repos_cache: &AccountReposCache,
    settings: &PluginSettingsScope,
    ctx: &PluginReadContext<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let entity = ensure_accounts_page_entity(
        slot,
        registry,
        auth_revision,
        account_repos_cache,
        settings,
        ctx,
        window,
        cx,
    );
    div().size_full().child(entity).into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn activate_accounts_page(
    slot: &Rc<RefCell<Option<Entity<ForgeAccountsPageView>>>>,
    registry: &Rc<ForgeRegistry>,
    auth_revision: &Rc<Cell<u64>>,
    account_repos_cache: &AccountReposCache,
    settings: &PluginSettingsScope,
    ctx: &PluginReadContext<'_>,
    window: &mut Window,
    cx: &mut App,
) {
    let entity = ensure_accounts_page_entity(
        slot,
        registry,
        auth_revision,
        account_repos_cache,
        settings,
        ctx,
        window,
        cx,
    );
    entity.update(cx, |view, cx| view.on_activate(cx));
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_accounts_header_parts(
    hoisted: bool,
    slot: &Rc<RefCell<Option<Entity<ForgeAccountsPageView>>>>,
    registry: &Rc<ForgeRegistry>,
    auth_revision: &Rc<Cell<u64>>,
    account_repos_cache: &AccountReposCache,
    settings: &PluginSettingsScope,
    ctx: &PluginReadContext<'_>,
    window: &mut Window,
    cx: &mut App,
) -> Option<ViewHeaderParts> {
    if !hoisted {
        if let Some(entity) = slot.borrow().as_ref().cloned() {
            entity.update(cx, |view, cx| view.set_show_header(true, cx));
        }
        return None;
    }
    let entity = ensure_accounts_page_entity(
        slot,
        registry,
        auth_revision,
        account_repos_cache,
        settings,
        ctx,
        window,
        cx,
    );
    let subtitle = entity.update(cx, |view, cx| {
        view.set_show_header(false, cx);
        view.summary_subtitle()
    });
    let entity_for_btn = entity.clone();
    let add_btn = Button::new("forge-accounts-hoisted-add")
        .primary()
        .small()
        .icon(Icon::new(AssetIconName::Plus).size_3p5())
        .label(t!("forge.auth.add_account").to_string())
        .on_click(move |_, window, cx| {
            entity_for_btn.update(cx, |view, cx| view.open_add_form(window, cx));
        })
        .into_any_element();
    Some(ViewHeaderParts {
        subtitle,
        actions: vec![add_btn],
    })
}

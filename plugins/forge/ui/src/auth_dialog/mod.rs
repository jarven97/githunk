pub(crate) mod accounts_list;
pub(crate) mod oauth_flows;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_api::{ActiveRepoInfo, PluginSettingsScope, ShellNavigator};
use githunk_plugin_forge_api::{DeviceCodeChallenge, ForgeProvider, ForgeRegistry};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, FontWeight, SharedString, Window, div};
use rust_i18n::t;

use crate::accounts::{
    default_host_for_provider, load_forge_config, sync_custom_hosts_from_config,
};

pub(crate) type OnAuthChanged = Rc<dyn Fn(&mut App)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UpdatingAccountTarget {
    pub(crate) account_id: String,
    pub(crate) provider: String,
    pub(crate) host: String,
    pub(crate) login: String,
}

#[derive(Clone, Default)]
pub(crate) struct ForgeAuthDialogState {
    pub(crate) provider_idx: usize,
    pub(crate) device_challenge: Option<DeviceCodeChallenge>,
    pub(crate) updating_account: Option<UpdatingAccountTarget>,
    pub(crate) status: Option<String>,
    pub(crate) error: Option<String>,
    pub(crate) busy: bool,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn open_forge_auth_dialog(
    registry: &ForgeRegistry,
    host: &Arc<dyn githunk_platform::AppHost>,
    settings: PluginSettingsScope,
    active_repo: Option<&ActiveRepoInfo>,
    auth_revision: Rc<Cell<u64>>,
    on_changed: Option<OnAuthChanged>,
    navigator: Option<Rc<dyn ShellNavigator>>,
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
        registry.resolve_remotes(repo.remotes.iter().map(|(n, u)| (n.as_str(), u.as_str())))
    });
    let active_repo_ref = active_target.as_ref().map(|(_, repo)| repo.clone());
    let initial_provider_idx = active_target
        .as_ref()
        .and_then(|(p, _)| providers.iter().position(|cand| cand.id() == p.id()))
        .unwrap_or(0);
    let initial_host = active_target
        .as_ref()
        .map(|(_, repo)| repo.host.clone())
        .unwrap_or_else(|| default_host_for_provider(providers[initial_provider_idx].as_ref()));

    let host_input = cx.new(|cx| {
        let mut input =
            InputState::new(window, cx).placeholder(t!("forge.auth.host_placeholder").to_string());
        input.set_value(initial_host.clone(), window, cx);
        input
    });
    let pat_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(t!("forge.auth.pat_placeholder").to_string())
            .masked(true)
    });

    let state: Entity<ForgeAuthDialogState> = cx.new(|_| ForgeAuthDialogState {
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
        let dialog_id = Rc::new(Cell::new(None));
        let dialog_id_for_nav = Rc::clone(&dialog_id);
        let opened_id = window.open_dialog(cx, move |dialog, window, cx| {
            let colors = cx.theme().colors;
            let st = state.read(cx).clone();
            let provider = Rc::clone(&providers_rc[st.provider_idx]);
            let current_host = {
                let raw = host_input.read(cx).value().trim().to_owned();
                if raw.is_empty() {
                    default_host_for_provider(provider.as_ref())
                } else {
                    raw
                }
            };
            let config = load_forge_config(&settings);
            let host_account_count = config.accounts_for_host(provider.id(), &current_host).len();
            let is_connected = host_account_count > 0;
            let auth_method = provider.auth_method(&current_host);

            let provider_buttons: Vec<_> = providers_rc
                .iter()
                .enumerate()
                .map(|(idx, p)| {
                    let selected = idx == st.provider_idx;
                    let state = state.clone();
                    let host_input = host_input.clone();
                    let providers_rc = Rc::clone(&providers_rc);
                    let prov_id = p.id();
                    let label = p.display_name().to_owned();
                    let mut btn =
                        Button::new(SharedString::from(format!("forge-auth-prov-{prov_id}")))
                            .small()
                            .label(label)
                            .aria_selected(selected);
                    if let Some(icon_path) = p.icon_path() {
                        btn =
                            btn.icon(Icon::empty().path(SharedString::from(icon_path)).size_3p5());
                    }
                    let btn = if selected {
                        btn.secondary().selected(true)
                    } else {
                        btn.ghost()
                    };
                    btn.on_click(move |_, window, cx| {
                        let next_host = default_host_for_provider(providers_rc[idx].as_ref());
                        host_input.update(cx, |input, cx| {
                            input.set_value(next_host, window, cx);
                        });
                        state.update(cx, |s, cx| {
                            s.provider_idx = idx;
                            s.device_challenge = None;
                            s.updating_account = None;
                            s.status = None;
                            s.error = None;
                            cx.notify();
                        });
                    })
                })
                .collect();

            let accounts_section =
                accounts_list::render_accounts_section(accounts_list::AccountsSectionCtx {
                    config: &config,
                    active_repo: active_repo_ref.as_ref(),
                    settings: &settings,
                    providers_rc: &providers_rc,
                    host_api: &host_api,
                    host_input: &host_input,
                    state: &state,
                    updating_account_id: st
                        .updating_account
                        .as_ref()
                        .map(|t| t.account_id.as_str()),
                    notify_auth_changed: &notify_auth_changed,
                    colors,
                });

            let updating_banner = st.updating_account.as_ref().map(|target| {
                let state_cancel = state.clone();
                div()
                    .px_2p5()
                    .py_1p5()
                    .rounded_md()
                    .border_1()
                    .border_color(colors.warning.opacity(0.4))
                    .bg(colors.warning.opacity(0.12))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_xs()
                            .text_color(colors.foreground)
                            .child(
                                t!(
                                    "forge.auth.updating_token_banner",
                                    login = target.login.as_str(),
                                    host = target.host.as_str()
                                )
                                .to_string(),
                            ),
                    )
                    .child(
                        Button::new("forge-auth-cancel-update-token")
                            .ghost()
                            .xsmall()
                            .label(t!("forge.common.cancel").to_string())
                            .on_click(move |_, _, cx| {
                                state_cancel.update(cx, |s, cx| {
                                    s.updating_account = None;
                                    s.error = None;
                                    cx.notify();
                                });
                            }),
                    )
            });

            let flow_ctx = oauth_flows::OAuthFlowCtx {
                provider: &provider,
                current_host: &current_host,
                state: &state,
                st: &st,
                host_api: &host_api,
                settings: &settings,
                pat_input: &pat_input,
                notify_auth_changed: &notify_auth_changed,
                colors,
            };

            let body = div()
                .flex()
                .flex_col()
                .gap_2p5()
                .child(accounts_section)
                .when_some(updating_banner, |el, banner| el.child(banner))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(colors.foreground)
                                        .child(t!("forge.auth.add_account").to_string()),
                                )
                                .children(provider_buttons),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(if is_connected {
                                    colors.success
                                } else {
                                    colors.muted_foreground
                                })
                                .child(if host_account_count > 0 {
                                    t!(
                                        "forge.auth.connected_count",
                                        count = host_account_count,
                                        host = current_host.as_str()
                                    )
                                    .to_string()
                                } else {
                                    t!("forge.auth.not_connected").to_string()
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
                                .child(t!("forge.auth.host_label").to_string()),
                        )
                        .child(Input::new(&host_input).aria_label("Host")),
                )
                .child(oauth_flows::render_auth_method_section(
                    &auth_method,
                    &flow_ctx,
                ))
                .child(oauth_flows::render_pat_section(&flow_ctx))
                .when_some(st.status, |el, msg| {
                    el.child(div().text_xs().text_color(colors.success).child(msg))
                })
                .when_some(st.error, |el, msg| {
                    el.child(div().text_xs().text_color(colors.danger).child(msg))
                });

            let mut footer = DialogFooter::new();
            if let Some(nav) = navigator.as_ref() {
                let nav = Rc::clone(nav);
                let dialog_id_for_nav = Rc::clone(&dialog_id_for_nav);
                footer = footer.child(
                    Button::new("forge-auth-open-workbench-page")
                        .ghost()
                        .small()
                        .icon(Icon::new(AssetIconName::ExternalLink).size_3p5())
                        .label(t!("forge.auth.manage_in_workbench").to_string())
                        .on_click(move |_, window, cx| {
                            if let Some(id) = dialog_id_for_nav.get() {
                                window.close_dialog_by_id(id, cx);
                            } else {
                                window.close_dialog(cx);
                            }
                            nav.open_hub_navigation_view(crate::ForgePlugin::VIEW_ACCOUNTS, cx);
                        }),
                );
            }
            footer = footer.child(
                DialogClose::new().trigger(|b| b.label(t!("forge.common.close").to_string())),
            );

            dialog
                .width(window.rem_size() * 40.0)
                .title(t!("forge.auth.title").to_string())
                .child(body)
                .footer(footer)
        });
        dialog_id.set(Some(opened_id));
    });
}

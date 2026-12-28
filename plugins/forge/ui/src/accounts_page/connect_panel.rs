use std::rc::Rc;

use githunk_plugin_forge_api::ForgePluginConfig;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, ThemeColor, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, FontWeight, SharedString, div};
use rust_i18n::t;

use crate::accounts::default_host_for_provider;
use crate::auth_dialog::ForgeAuthDialogState;
use crate::auth_dialog::oauth_flows::{
    OAuthFlowCtx, render_auth_method_section, render_pat_section,
};

use super::ForgeAccountsPageView;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_connect_panel(
    view: &ForgeAccountsPageView,
    config: &ForgePluginConfig,
    st: &ForgeAuthDialogState,
    notify_auth_changed: &Rc<dyn Fn(&mut App)>,
    allow_close: bool,
    colors: ThemeColor,
    cx: &mut Context<ForgeAccountsPageView>,
) -> AnyElement {
    let Some(provider) = view.providers.get(st.provider_idx).cloned() else {
        return div().into_any_element();
    };
    let current_host = {
        let raw = view.host_input.read(cx).value().trim().to_owned();
        if raw.is_empty() {
            default_host_for_provider(provider.as_ref())
        } else {
            raw
        }
    };
    let host_account_count = config.accounts_for_host(provider.id(), &current_host).len();
    let is_connected = host_account_count > 0;
    let auth_method = provider.auth_method(&current_host);

    let provider_buttons: Vec<_> = view
        .providers
        .iter()
        .enumerate()
        .map(|(idx, p)| {
            let selected = idx == st.provider_idx;
            let state = view.auth_state.clone();
            let host_input = view.host_input.clone();
            let providers = Rc::clone(&view.providers);
            let prov_id = p.id();
            let label = p.display_name().to_owned();
            let mut btn = Button::new(SharedString::from(format!("forge-page-prov-{prov_id}")))
                .small()
                .label(label)
                .aria_selected(selected);
            if let Some(icon_path) = p.icon_path() {
                btn = btn.icon(Icon::empty().path(SharedString::from(icon_path)).size_3p5());
            }
            let btn = if selected {
                btn.secondary().selected(true)
            } else {
                btn.ghost()
            };
            btn.on_click(move |_, window, cx| {
                let next_host = default_host_for_provider(providers[idx].as_ref());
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

    let updating_banner = st.updating_account.as_ref().map(|target| {
        let state_cancel = view.auth_state.clone();
        h_flex()
            .px_2p5()
            .py_1p5()
            .rounded_md()
            .border_1()
            .border_color(colors.warning.opacity(0.4))
            .bg(colors.warning.opacity(0.12))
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
                Button::new("forge-page-cancel-update-token")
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

    let flow_ctx = OAuthFlowCtx {
        provider: &provider,
        current_host: &current_host,
        state: &view.auth_state,
        st,
        host_api: &view.host,
        settings: &view.settings,
        pat_input: &view.pat_input,
        notify_auth_changed,
        colors,
    };

    let title = if st.updating_account.is_some() {
        t!("forge.auth.update_token").to_string()
    } else {
        t!("forge.auth.add_account").to_string()
    };

    let this_close = cx.weak_entity();
    v_flex()
        .id("forge-accounts-connect-panel")
        .p_4()
        .gap_3()
        .rounded_lg()
        .border_1()
        .border_color(if st.updating_account.is_some() {
            colors.warning.opacity(0.55)
        } else {
            colors.border
        })
        .bg(colors.group_box)
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    h_flex()
                        .items_center()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(colors.foreground)
                                .child(title),
                        )
                        .children(provider_buttons),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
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
                        )
                        .when(allow_close && !st.busy, |row| {
                            row.child(
                                Button::new("forge-accounts-close-panel")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(AssetIconName::X).size_3p5())
                                    .tooltip(t!("forge.common.close").to_string())
                                    .accessibility_label(t!("forge.common.close").to_string())
                                    .on_click(move |_, _, cx| {
                                        let _ = this_close
                                            .update(cx, |view, cx| view.close_form(cx));
                                    }),
                            )
                        }),
                ),
        )
        .when_some(updating_banner, |col, banner| col.child(banner))
        .child(
            v_flex()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(t!("forge.auth.host_label").to_string()),
                )
                .child(Input::new(&view.host_input).aria_label("Host")),
        )
        .child(render_auth_method_section(&auth_method, &flow_ctx))
        .child(render_pat_section(&flow_ctx))
        .when_some(st.status.clone(), |col, msg| {
            col.child(div().text_xs().text_color(colors.success).child(msg))
        })
        .when_some(st.error.clone(), |col, msg| {
            col.child(div().text_xs().text_color(colors.danger).child(msg))
        })
        .into_any_element()
}

use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_api::PluginSettingsScope;
use githunk_plugin_forge_api::{ForgePluginConfig, ForgeProvider};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Sizable as _, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, FontWeight, SharedString, div, rems};
use rust_i18n::t;

use crate::accounts::{clear_account_token_from_host, load_forge_config, save_forge_config};
use crate::provider_icon_path;

use super::ForgeAuthDialogState;

pub(super) fn render_accounts_section(
    config: &ForgePluginConfig,
    settings: &PluginSettingsScope,
    providers_rc: &Rc<Vec<Rc<dyn ForgeProvider>>>,
    host_api: &Arc<dyn githunk_platform::AppHost>,
    state: &Entity<ForgeAuthDialogState>,
    notify_auth_changed: &Rc<dyn Fn(&mut App)>,
    colors: ThemeColor,
) -> AnyElement {
    if config.accounts.is_empty() {
        return div()
            .p_2p5()
            .rounded_md()
            .border_1()
            .border_color(colors.border)
            .bg(colors.muted.opacity(0.3))
            .text_xs()
            .text_color(colors.muted_foreground)
            .child(t!("forge.auth.empty").to_string())
            .into_any_element();
    }

    let mut rows = div().flex().flex_col().gap_1();
    for acc in &config.accounts {
        let acc_id_default = acc.id.clone();
        let acc_id_remove = acc.id.clone();
        let acc_provider = acc.provider.clone();
        let acc_host = acc.host.clone();
        let acc_login = acc.login.clone();
        let acc_login_remove = acc.login.clone();
        let settings_default = settings.clone();
        let settings_remove = settings.clone();
        let notify_default = Rc::clone(notify_auth_changed);
        let notify_remove = Rc::clone(notify_auth_changed);
        let state_default = state.clone();
        let state_remove = state.clone();
        let providers_remove = Rc::clone(providers_rc);
        let host_api_remove = Arc::clone(host_api);
        let icon_path = provider_icon_path(&acc.provider);

        let provider_label = match acc.provider.as_str() {
            "github" => "GitHub",
            "gitlab" => "GitLab",
            other => other,
        };
        let mut subtitle = format!("{provider_label} · {}", acc.host);
        if acc.is_default {
            subtitle.push_str(&t!("forge.auth.default_suffix"));
        }
        if !acc.ssh_hosts.is_empty() {
            subtitle.push_str(&format!(" · SSH: {}", acc.ssh_hosts.join(", ")));
        }

        rows = rows.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .px_1p5()
                .py_1()
                .rounded_sm()
                .hover(|s| s.bg(colors.list_hover))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap_2()
                        .when_some(icon_path, |row, path| {
                            row.child(
                                Icon::empty()
                                    .path(SharedString::from(path))
                                    .size_4()
                                    .flex_shrink_0(),
                            )
                        })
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
                                    "forge-account-default-{acc_id_default}"
                                )))
                                .ghost()
                                .xsmall()
                                .label(t!("forge.auth.set_default").to_string())
                                .on_click(
                                    move |_, _, cx| {
                                        let mut next = load_forge_config(&settings_default);
                                        next.set_default_account(&acc_id_default);
                                        save_forge_config(&settings_default, &next);
                                        state_default.update(cx, |s, cx| {
                                            s.error = None;
                                            s.status = Some(
                                                t!(
                                                    "forge.auth.set_default_done",
                                                    login = acc_login.as_str()
                                                )
                                                .to_string(),
                                            );
                                            cx.notify();
                                        });
                                        notify_default(cx);
                                    },
                                ),
                            )
                        })
                        .child(
                            Button::new(SharedString::from(format!(
                                "forge-account-remove-{acc_id_remove}"
                            )))
                                .danger()
                                .xsmall()
                                .label(t!("forge.common.remove").to_string())
                                .on_click(move |_, window, cx| {
                                    let mut token_clear_err = None;
                                    if let Some(p) =
                                        providers_remove.iter().find(|p| p.id() == acc_provider)
                                        && let Err(err) = clear_account_token_from_host(
                                            host_api_remove.as_ref(),
                                            p.as_ref(),
                                            &acc_host,
                                            &acc_id_remove,
                                        )
                                    {
                                        log::warn!(
                                            "Could not clear stored token for @{acc_login_remove}: {err}"
                                        );
                                        token_clear_err = Some(err.to_string());
                                    }
                                    let mut next = load_forge_config(&settings_remove);
                                    next.remove_account(&acc_id_remove);
                                    save_forge_config(&settings_remove, &next);
                                    state_remove.update(cx, |s, cx| {
                                        s.error = token_clear_err.map(|err| {
                                            t!(
                                                "forge.auth.remove_token_error",
                                                error = err.as_str()
                                            )
                                            .to_string()
                                        });
                                        s.status = Some(
                                            t!(
                                                "forge.auth.removed_done",
                                                login = acc_login_remove.as_str()
                                            )
                                            .to_string(),
                                        );
                                        cx.notify();
                                    });
                                    notify_remove(cx);
                                    window.refresh();
                                }),
                        ),
                ),
        );
    }

    div()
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
                .child(
                    t!(
                        "forge.auth.connected_accounts",
                        count = config.accounts.len()
                    )
                    .to_string(),
                ),
        )
        .child(div().max_h(rems(11.25)).overflow_y_scrollbar().child(rows))
        .into_any_element()
}

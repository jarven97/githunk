use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_api::PluginSettingsScope;
use githunk_plugin_forge_api::{ForgePluginConfig, ForgeProvider};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Sizable as _, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, FontWeight, SharedString, div, px};

use crate::accounts::{clear_account_token_from_host, load_forge_config, save_forge_config};
use crate::{is_zh_locale, provider_icon_path, tr};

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
            .child(tr(
                "尚未添加任何 GitHub / GitLab 账号，请在下方选择平台登录或粘贴 Token。",
                "No GitHub / GitLab accounts added yet. Sign in or paste a token below.",
            ))
            .into_any_element();
    }

    let mut rows = div().flex().flex_col().gap_1();
    for (idx, acc) in config.accounts.iter().enumerate() {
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
            subtitle.push_str(tr(" · 默认", " · Default"));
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
                                    "forge-account-default-{idx}"
                                )))
                                .ghost()
                                .xsmall()
                                .label(tr("设为默认", "Set Default"))
                                .on_click(
                                    move |_, window, cx| {
                                        let mut next = load_forge_config(&settings_default);
                                        next.set_default_account(&acc_id_default);
                                        save_forge_config(&settings_default, &next);
                                        state_default.update(cx, |s, cx| {
                                            s.error = None;
                                            s.status = Some(if is_zh_locale() {
                                                format!("已将 @{acc_login} 设为默认账号")
                                            } else {
                                                format!("Set @{acc_login} as default account")
                                            });
                                            cx.notify();
                                        });
                                        notify_default(cx);
                                        window.refresh();
                                    },
                                ),
                            )
                        })
                        .child(
                            Button::new(SharedString::from(format!("forge-account-remove-{idx}")))
                                .danger()
                                .xsmall()
                                .label(tr("删除", "Remove"))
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
                                            if is_zh_locale() {
                                                format!("账号已移除，但清理凭据失败：{err}")
                                            } else {
                                                format!(
                                                    "Account removed, but clearing saved token failed: {err}"
                                                )
                                            }
                                        });
                                        s.status = Some(if is_zh_locale() {
                                            format!("已删除账号 @{acc_login_remove}")
                                        } else {
                                            format!("Removed account @{acc_login_remove}")
                                        });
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
                .child(if is_zh_locale() {
                    format!("已添加账号 ({})", config.accounts.len())
                } else {
                    format!("Connected Accounts ({})", config.accounts.len())
                }),
        )
        .child(div().max_h(px(180.0)).overflow_y_scrollbar().child(rows))
        .into_any_element()
}

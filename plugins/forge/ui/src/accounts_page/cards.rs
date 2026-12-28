use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_forge_api::{AccountAuthStatus, ForgeAccountRecord};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, ThemeColor, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, FontWeight, SharedString, div, px};
use rust_i18n::t;

use crate::accounts::{
    account_auth_status_label, load_forge_config, save_forge_config,
};
use crate::auth_dialog::UpdatingAccountTarget;
use crate::auth_dialog::accounts_list::{
    apply_sign_out_account, apply_unbind_repo, clear_token_for_account,
};

use super::{ForgeAccountsPageView, format_binding_key_for_account};

pub(super) fn render_account_card(
    view: &ForgeAccountsPageView,
    acc: &ForgeAccountRecord,
    bound_repos: &[String],
    is_updating_this: bool,
    notify_auth_changed: &Rc<dyn Fn(&mut App)>,
    colors: ThemeColor,
    cx: &mut Context<ForgeAccountsPageView>,
) -> AnyElement {
    let matched_provider = view.providers.iter().find(|p| p.id() == acc.provider);
    let icon_path = matched_provider.and_then(|p| p.icon_path());
    let provider_label = matched_provider
        .map(|p| p.display_name())
        .unwrap_or(acc.provider.as_str());

    let (status_label, status_color) = match acc.auth_status {
        AccountAuthStatus::Active => (
            t!("forge.accounts_page.status_active").to_string(),
            colors.success,
        ),
        AccountAuthStatus::SignedOut => (
            account_auth_status_label(AccountAuthStatus::SignedOut).unwrap_or_default(),
            colors.warning,
        ),
        AccountAuthStatus::TokenExpired => (
            account_auth_status_label(AccountAuthStatus::TokenExpired).unwrap_or_default(),
            colors.danger,
        ),
    };

    let this = cx.weak_entity();
    let settings = view.settings.clone();
    let providers = Rc::clone(&view.providers);
    let host_api = Arc::clone(&view.host);
    let auth_state = view.auth_state.clone();
    let notify = Rc::clone(notify_auth_changed);

    let account_id = acc.id.clone();
    let provider_id = acc.provider.clone();
    let host = acc.host.clone();
    let login = acc.login.clone();

    let display_name = acc
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case(&acc.login))
        .map(str::to_owned);

    let update_label = if acc.is_active() {
        t!("forge.auth.update_token").to_string()
    } else {
        t!("forge.accounts_page.reauth").to_string()
    };

    let actions_row = h_flex()
        .flex_shrink_0()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap_1()
        .when(!acc.is_default, |row| {
            let settings = settings.clone();
            let auth_state = auth_state.clone();
            let notify = Rc::clone(&notify);
            let account_id = account_id.clone();
            let login = login.clone();
            row.child(
                Button::new(SharedString::from(format!(
                    "forge-page-default-{account_id}"
                )))
                .ghost()
                .xsmall()
                .label(t!("forge.auth.set_default").to_string())
                .on_click(move |_, _, cx| {
                    let mut next = load_forge_config(&settings);
                    next.set_default_account(&account_id);
                    save_forge_config(&settings, &next);
                    auth_state.update(cx, |s, cx| {
                        s.error = None;
                        s.status =
                            Some(t!("forge.auth.set_default_done", login = login.as_str()).to_string());
                        cx.notify();
                    });
                    notify(cx);
                }),
            )
        })
        .child({
            let this = this.clone();
            let target = UpdatingAccountTarget {
                account_id: account_id.clone(),
                provider: provider_id.clone(),
                host: host.clone(),
                login: login.clone(),
            };
            let btn = Button::new(SharedString::from(format!(
                "forge-page-update-token-{account_id}"
            )))
            .xsmall()
            .label(update_label);
            let btn = if acc.is_active() {
                btn.ghost()
            } else {
                btn.secondary()
            };
            btn.on_click(move |_, window, cx| {
                let _ = this.update(cx, |view, cx| {
                    view.open_update_token_form(target.clone(), window, cx);
                });
            })
        })
        .when(acc.is_active(), |row| {
            let settings = settings.clone();
            let providers = Rc::clone(&providers);
            let host_api = Arc::clone(&host_api);
            let auth_state = auth_state.clone();
            let notify = Rc::clone(&notify);
            let account_id = account_id.clone();
            let provider_id = provider_id.clone();
            let host = host.clone();
            let login = login.clone();
            row.child(
                Button::new(SharedString::from(format!(
                    "forge-page-signout-{account_id}"
                )))
                .ghost()
                .xsmall()
                .label(t!("forge.auth.sign_out").to_string())
                .on_click(move |_, _, cx| {
                    let token_clear_err = clear_token_for_account(
                        &providers,
                        host_api.as_ref(),
                        &provider_id,
                        &host,
                        &account_id,
                        &login,
                        "sign-out",
                    );
                    apply_sign_out_account(&settings, &account_id);
                    auth_state.update(cx, |s, cx| {
                        s.error = token_clear_err.map(|err| {
                            t!("forge.auth.sign_out_token_error", error = err.as_str()).to_string()
                        });
                        s.status =
                            Some(t!("forge.auth.signed_out_done", login = login.as_str()).to_string());
                        cx.notify();
                    });
                    notify(cx);
                }),
            )
        })
        .child({
            let settings = settings.clone();
            let providers = Rc::clone(&providers);
            let host_api = Arc::clone(&host_api);
            let auth_state = auth_state.clone();
            let notify = Rc::clone(&notify);
            let account_id = account_id.clone();
            let provider_id = provider_id.clone();
            let host = host.clone();
            let login = login.clone();
            Button::new(SharedString::from(format!(
                "forge-page-remove-{account_id}"
            )))
            .danger()
            .xsmall()
            .label(t!("forge.common.remove").to_string())
            .on_click(move |_, _, cx| {
                let token_clear_err = clear_token_for_account(
                    &providers,
                    host_api.as_ref(),
                    &provider_id,
                    &host,
                    &account_id,
                    &login,
                    "remove",
                );
                let mut next = load_forge_config(&settings);
                next.remove_account(&account_id);
                save_forge_config(&settings, &next);
                auth_state.update(cx, |s, cx| {
                    if s.updating_account
                        .as_ref()
                        .is_some_and(|t| t.account_id == account_id)
                    {
                        s.updating_account = None;
                    }
                    s.error = token_clear_err.map(|err| {
                        t!("forge.auth.remove_token_error", error = err.as_str()).to_string()
                    });
                    s.status =
                        Some(t!("forge.auth.removed_done", login = login.as_str()).to_string());
                    cx.notify();
                });
                notify(cx);
            })
        });

    let identity_chips = (!acc.emails.is_empty() || !acc.orgs.is_empty()).then(|| {
        let mut col = v_flex().gap_1p5().pt_1();
        if !acc.emails.is_empty() {
            let mut row = h_flex().flex_wrap().items_center().gap_1p5().child(
                div()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(t!("forge.accounts_page.emails_label").to_string()),
            );
            for email in &acc.emails {
                row = row.child(
                    div()
                        .px_1p5()
                        .py(px(1.0))
                        .rounded_sm()
                        .bg(colors.muted.opacity(0.6))
                        .text_xs()
                        .text_color(colors.foreground)
                        .child(email.clone()),
                );
            }
            col = col.child(row);
        }
        if !acc.orgs.is_empty() {
            let mut row = h_flex().flex_wrap().items_center().gap_1p5().child(
                div()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(t!("forge.accounts_page.orgs_label").to_string()),
            );
            for org in &acc.orgs {
                row = row.child(
                    div()
                        .px_1p5()
                        .py(px(1.0))
                        .rounded_sm()
                        .bg(colors.muted.opacity(0.6))
                        .text_xs()
                        .text_color(colors.foreground)
                        .child(org.clone()),
                );
            }
            col = col.child(row);
        }
        col
    });

    let bindings_section = (!bound_repos.is_empty()).then(|| {
        let mut chips = h_flex().flex_wrap().items_center().gap_1p5();
        for (idx, repo_key) in bound_repos.iter().enumerate() {
            let display_slug = format_binding_key_for_account(repo_key, &acc.provider, &acc.host);
            let settings = settings.clone();
            let auth_state = auth_state.clone();
            let notify = Rc::clone(&notify);
            let key_for_unbind = repo_key.clone();
            let slug_for_msg = display_slug.clone();
            chips = chips.child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .pl_2()
                    .pr_1()
                    .py(px(2.0))
                    .rounded_md()
                    .border_1()
                    .border_color(colors.border.opacity(0.7))
                    .bg(colors.background.opacity(0.7))
                    .child(
                        Icon::new(AssetIconName::GitBranch)
                            .size_3()
                            .text_color(colors.muted_foreground),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.foreground)
                            .child(display_slug),
                    )
                    .child(
                        Button::new(SharedString::from(format!(
                            "forge-page-unbind-{}-{idx}",
                            acc.id
                        )))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(AssetIconName::X).size_3())
                        .tooltip(t!("forge.accounts_page.unbind_repo_tooltip").to_string())
                        .accessibility_label(
                            t!("forge.accounts_page.unbind_repo_tooltip").to_string(),
                        )
                        .on_click(move |_, _, cx| {
                            apply_unbind_repo(&settings, &key_for_unbind);
                            auth_state.update(cx, |s, cx| {
                                s.error = None;
                                s.status = Some(
                                    t!(
                                        "forge.accounts_page.unbind_repo_named_done",
                                        repo = slug_for_msg.as_str()
                                    )
                                    .to_string(),
                                );
                                cx.notify();
                            });
                            notify(cx);
                        }),
                    ),
            );
        }

        v_flex()
            .gap_1p5()
            .pt_2p5()
            .mt_1()
            .border_t_1()
            .border_color(colors.border.opacity(0.55))
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.muted_foreground)
                    .child(
                        t!(
                            "forge.accounts_page.bound_repos",
                            count = bound_repos.len()
                        )
                        .to_string(),
                    ),
            )
            .child(chips)
    });

    v_flex()
        .id(SharedString::from(format!("forge-page-account-card-{}", acc.id)))
        .test_support()
        .p_3p5()
        .gap_2()
        .rounded_lg()
        .border_1()
        .border_color(if is_updating_this {
            colors.warning.opacity(0.65)
        } else if !acc.is_active() {
            status_color.opacity(0.45)
        } else {
            colors.border
        })
        .bg(colors.group_box.opacity(0.65))
        .child(
            h_flex()
                .w_full()
                .items_start()
                .justify_between()
                .gap_3()
                .child(
                    h_flex()
                        .min_w_0()
                        .flex_1()
                        .items_center()
                        .gap_2p5()
                        .when_some(icon_path, |row, path| {
                            row.child(
                                div()
                                    .w_8()
                                    .h_8()
                                    .flex_shrink_0()
                                    .rounded_md()
                                    .bg(colors.muted.opacity(0.7))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        Icon::empty()
                                            .path(SharedString::from(path))
                                            .size_4(),
                                    ),
                            )
                        })
                        .child(
                            v_flex()
                                .min_w_0()
                                .flex_1()
                                .gap_0p5()
                                .child(
                                    h_flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_1p5()
                                        .when_some(display_name, |row, name| {
                                            row.child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(colors.foreground)
                                                    .child(name),
                                            )
                                        })
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(colors.foreground)
                                                .child(format!("@{}", acc.login)),
                                        )
                                        .when(acc.is_default, |row| {
                                            row.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .px_1p5()
                                                    .py(px(1.0))
                                                    .rounded_sm()
                                                    .bg(colors.primary.opacity(0.16))
                                                    .text_xs()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(colors.primary)
                                                    .child(
                                                        t!("forge.account.match_reason.host_default")
                                                            .to_string(),
                                                    ),
                                            )
                                        })
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .px_1p5()
                                                .py(px(1.0))
                                                .rounded_sm()
                                                .bg(status_color.opacity(0.14))
                                                .text_xs()
                                                .text_color(status_color)
                                                .child(status_label),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .truncate()
                                        .text_color(colors.muted_foreground)
                                        .child(format!("{provider_label} · {}", acc.host)),
                                ),
                        ),
                )
                .child(actions_row),
        )
        .when_some(identity_chips, |card, chips| card.child(chips))
        .when_some(bindings_section, |card, section| card.child(section))
        .into_any_element()
}

mod accounts_list;
mod oauth_flows;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_api::{ActiveRepoInfo, PluginSettingsScope};
use githunk_plugin_forge_api::{DeviceCodeChallenge, ForgeProvider, ForgeRegistry};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, FontWeight, SharedString, Window, div, px};

use crate::accounts::{
    default_host_for_provider, load_forge_config, sync_custom_hosts_from_config,
};
use crate::{is_zh_locale, provider_icon_path, tr};

pub(crate) type OnAuthChanged = Rc<dyn Fn(&mut App)>;

#[derive(Clone, Default)]
pub(super) struct ForgeAuthDialogState {
    pub(super) provider_idx: usize,
    pub(super) device_challenge: Option<DeviceCodeChallenge>,
    pub(super) status: Option<String>,
    pub(super) error: Option<String>,
    pub(super) busy: bool,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn open_forge_auth_dialog(
    registry: &ForgeRegistry,
    host: &Arc<dyn githunk_platform::AppHost>,
    settings: PluginSettingsScope,
    ssh_aliases: &BTreeMap<String, String>,
    active_repo: Option<&ActiveRepoInfo>,
    auth_revision: Rc<Cell<u64>>,
    on_changed: Option<OnAuthChanged>,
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
        registry.resolve_remotes_with_ssh_aliases(
            repo.remotes.iter().map(|(n, u)| (n.as_str(), u.as_str())),
            ssh_aliases,
        )
    });
    let initial_provider_idx = active_target
        .as_ref()
        .and_then(|(p, _, _)| providers.iter().position(|cand| cand.id() == p.id()))
        .unwrap_or(0);
    let initial_host = active_target
        .as_ref()
        .map(|(_, repo, _)| repo.host.clone())
        .unwrap_or_else(|| default_host_for_provider(providers[initial_provider_idx].id()));
    let initial_ssh_alias = active_target
        .as_ref()
        .and_then(|(_, _, alias)| alias.clone())
        .unwrap_or_default();

    let host_input = cx.new(|cx| {
        let mut input = InputState::new(window, cx).placeholder("github.com / gitlab.com");
        input.set_value(initial_host.clone(), window, cx);
        input
    });
    let ssh_aliases_input = cx.new(|cx| {
        let mut input = InputState::new(window, cx).placeholder(tr(
            "SSH Host 别名，如 github-work（可选，逗号分隔）",
            "SSH Host aliases, e.g. github-work (optional, comma-separated)",
        ));
        if !initial_ssh_alias.is_empty() {
            input.set_value(initial_ssh_alias, window, cx);
        }
        input
    });
    let pat_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder("Personal Access Token (ghp_... / glpat-...)")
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
        window.open_dialog(cx, move |dialog, _window, cx| {
            let colors = cx.theme().colors;
            let st = state.read(cx).clone();
            let provider = Rc::clone(&providers_rc[st.provider_idx]);
            let current_host = {
                let raw = host_input.read(cx).value().trim().to_owned();
                if raw.is_empty() {
                    default_host_for_provider(provider.id())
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
                    let label = p.display_name().to_owned();
                    let mut btn = Button::new(SharedString::from(format!("forge-auth-prov-{idx}")))
                        .small()
                        .label(label)
                        .aria_selected(selected);
                    if let Some(icon_path) = provider_icon_path(p.id()) {
                        btn =
                            btn.icon(Icon::empty().path(SharedString::from(icon_path)).size_3p5());
                    }
                    let btn = if selected {
                        btn.primary()
                    } else {
                        btn.secondary()
                    };
                    btn.on_click(move |_, window, cx| {
                        let next_host = default_host_for_provider(providers_rc[idx].id());
                        host_input.update(cx, |input, cx| {
                            input.set_value(next_host, window, cx);
                        });
                        state.update(cx, |s, cx| {
                            s.provider_idx = idx;
                            s.device_challenge = None;
                            s.status = None;
                            s.error = None;
                            cx.notify();
                        });
                        window.refresh();
                    })
                })
                .collect();

            let accounts_section = accounts_list::render_accounts_section(
                &config,
                &settings,
                &providers_rc,
                &host_api,
                &state,
                &notify_auth_changed,
                colors,
            );

            let flow_ctx = oauth_flows::OAuthFlowCtx {
                provider: &provider,
                current_host: &current_host,
                state: &state,
                st: &st,
                host_api: &host_api,
                settings: &settings,
                ssh_aliases_input: &ssh_aliases_input,
                pat_input: &pat_input,
                notify_auth_changed: &notify_auth_changed,
                colors,
            };

            let body = div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(accounts_section)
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
                                        .child(tr("添加账号", "Add Account")),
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
                                    if is_zh_locale() {
                                        format!("{host_account_count} 个已登录 ({current_host})")
                                    } else {
                                        format!("{host_account_count} connected ({current_host})")
                                    }
                                } else {
                                    tr("未登录", "Not connected").to_owned()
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
                                .child(tr(
                                    "Host (支持自建 GitHub Enterprise / GitLab 域名)",
                                    "Host (supports self-hosted GitHub Enterprise / GitLab)",
                                )),
                        )
                        .child(Input::new(&host_input).aria_label("Host")),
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
                                .child(tr(
                                    "SSH Host 别名（可选，匹配 ~/.ssh/config Host）",
                                    "SSH Host aliases (optional, matches ~/.ssh/config Host)",
                                )),
                        )
                        .child(
                            Input::new(&ssh_aliases_input)
                                .aria_label(tr("SSH Host 别名", "SSH Host aliases")),
                        ),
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

            dialog
                .width(px(580.0))
                .title(tr(
                    "账号管理（GitHub / GitLab）",
                    "Accounts (GitHub / GitLab)",
                ))
                .child(body)
                .footer(
                    DialogFooter::new()
                        .child(DialogClose::new().trigger(|b| b.label(tr("关闭", "Close")))),
                )
        });
    });
}

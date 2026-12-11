use gpui_kit::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::{ClickEvent, div, relative, rems};

use crate::GitHunk;

pub(crate) fn render(app: &mut GitHunk, cx: &mut gpui_kit::Context<GitHunk>) -> impl IntoElement {
    let Some(tab) = app.active_tab() else {
        return div();
    };
    let id = tab.read(cx).id;
    let can_commit = tab.read(cx).can_commit();
    let no_verify = tab.read(cx).no_verify();
    let amend = tab.read(cx).amend();
    let can_amend = tab.read(cx).can_amend();
    let action = crate::t!(commit_action_key(amend)).to_string();
    let staged = tab
        .read(cx)
        .changes()
        .iter()
        .filter(|change| change.is_staged())
        .count();
    let busy = tab.read(cx).busy.clone();
    let colors = cx.theme().colors;
    let busy_message = busy.as_deref().map(busy_message);

    div()
        .debug_selector(|| "commit-box".into())
        .size_full()
        .min_h_0()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap_2()
        .bg(colors.sidebar)
        .text_color(colors.sidebar_foreground)
        .border_t_1()
        .border_color(colors.sidebar_border)
        .px_3()
        .py_2()
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(crate::t!("commit.title").to_string()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(crate::t!("commit.staged_count", count = staged).to_string()),
                ),
        )
        .child(
            div()
                .id("commit-message")
                .debug_selector(|| "commit-message".into())
                .test_support()
                .flex_1()
                .min_h(rems(3.5))
                .w_full()
                .child(
                    Textarea::new(&app.search_inputs.commit_input)
                        .aria_label(crate::t!("commit.message_label").to_string())
                        .small()
                        .h(relative(1.))
                        .w_full(),
                ),
        )
        .child(
            div()
                .min_h_4()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    Checkbox::new(("no-verify", id))
                        .label(crate::t!("commit.no_verify").to_string())
                        .small()
                        .checked(no_verify)
                        .disabled(busy.is_some())
                        .on_change(cx.listener(move |app, checked: &bool, _, cx| {
                            app.update_tab(
                                id,
                                |tab, cx| {
                                    tab.set_no_verify(*checked);
                                    cx.notify();
                                },
                                cx,
                            );
                        })),
                )
                .child(
                    Checkbox::new(("amend", id))
                        .label(crate::t!("commit.amend").to_string())
                        .small()
                        .checked(amend)
                        .disabled(busy.is_some() || !can_amend)
                        .on_change(cx.listener(move |app, checked: &bool, _, cx| {
                            app.set_amend(id, *checked, cx);
                            cx.notify();
                        })),
                ),
        )
        .when_some(busy_message, |panel, message| {
            panel.child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(colors.warning)
                    .child(message),
            )
        })
        .child(
            Button::new(("commit", id))
                .label(action)
                .primary()
                .disabled(!can_commit)
                .flex_shrink_0()
                .w_full()
                .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.commit_active(cx))),
        )
}

fn commit_action_key(amend: bool) -> &'static str {
    if amend {
        "commit.amend_action"
    } else {
        "commit.action"
    }
}

fn busy_message(message: &str) -> String {
    busy_message_key(message)
        .map(|key| crate::t!(key).to_string())
        .unwrap_or_else(|| message.to_string())
}

fn busy_message_key(message: &str) -> Option<&'static str> {
    match message {
        "Staging…" | "正在暂存…" => Some("commit.staging"),
        "Unstaging…" | "正在取消暂存…" => Some("commit.unstaging"),
        "Committing…" | "正在提交…" => Some("commit.committing"),
        "Amending…" | "正在修改提交…" => Some("commit.amending"),
        "Loading HEAD commit message…" | "正在载入 HEAD 提交信息…" => {
            Some("commit.loading_head_message")
        }
        "Switching branch…" | "正在切换分支…" => Some("commit.switching_branch"),
        "Popping stash…" | "正在恢复 stash…" => Some("commit.popping_stash"),
        "Stashing changes…" | "正在 stash 改动…" => Some("commit.stashing_changes"),
        "Pulling…" | "正在拉取…" => Some("commit.pulling"),
        "Pushing…" | "正在推送…" => Some("commit.pushing"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_action_reflects_amend_mode() {
        assert_eq!(commit_action_key(false), "commit.action");
        assert_eq!(commit_action_key(true), "commit.amend_action");
    }

    #[test]
    fn busy_messages_translate_regardless_of_the_language_used_at_start() {
        for (english, chinese, key) in [
            ("Staging…", "正在暂存…", "commit.staging"),
            ("Unstaging…", "正在取消暂存…", "commit.unstaging"),
            ("Committing…", "正在提交…", "commit.committing"),
            ("Amending…", "正在修改提交…", "commit.amending"),
            (
                "Loading HEAD commit message…",
                "正在载入 HEAD 提交信息…",
                "commit.loading_head_message",
            ),
            (
                "Switching branch…",
                "正在切换分支…",
                "commit.switching_branch",
            ),
            ("Popping stash…", "正在恢复 stash…", "commit.popping_stash"),
            (
                "Stashing changes…",
                "正在 stash 改动…",
                "commit.stashing_changes",
            ),
            ("Pulling…", "正在拉取…", "commit.pulling"),
            ("Pushing…", "正在推送…", "commit.pushing"),
        ] {
            assert_eq!(busy_message_key(english), Some(key));
            assert_eq!(busy_message_key(chinese), Some(key));
        }
        assert_eq!(busy_message_key("Working…"), None);
    }
}

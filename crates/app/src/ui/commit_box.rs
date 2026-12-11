use gpui_kit::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::{App, ClickEvent, Entity, Window, div, relative, rems};

pub(crate) struct CommitBoxProps<'a> {
    pub(crate) tab_id: u64,
    pub(crate) commit_input: &'a Entity<TextareaState>,
    pub(crate) can_commit: bool,
    pub(crate) no_verify: bool,
    pub(crate) amend: bool,
    pub(crate) can_amend: bool,
    pub(crate) staged: usize,
    pub(crate) busy: Option<&'a str>,
}

pub(crate) fn render(
    props: CommitBoxProps<'_>,
    on_no_verify_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    on_amend_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    on_commit: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let id = props.tab_id;
    let action = crate::t!(commit_action_key(props.amend)).to_string();
    let colors = cx.theme().colors;
    let busy_message = props.busy.map(busy_message);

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
                        .child(crate::t!("commit.staged_count", count = props.staged).to_string()),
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
                    Textarea::new(props.commit_input)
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
                        .checked(props.no_verify)
                        .disabled(props.busy.is_some())
                        .on_change(on_no_verify_change),
                )
                .child(
                    Checkbox::new(("amend", id))
                        .label(crate::t!("commit.amend").to_string())
                        .small()
                        .checked(props.amend)
                        .disabled(props.busy.is_some() || !props.can_amend)
                        .on_change(on_amend_change),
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
                .disabled(!props.can_commit)
                .flex_shrink_0()
                .w_full()
                .on_click(on_commit),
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

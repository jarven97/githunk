use gpui_kit::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::{App, ClickEvent, Entity, Window, div, relative, rems};

const SUMMARY_SOFT_LIMIT: usize = 72;

pub(crate) struct CommitBoxProps<'a> {
    pub(crate) tab_id: u64,
    pub(crate) commit_summary_input: &'a Entity<InputState>,
    pub(crate) commit_input: &'a Entity<TextareaState>,
    pub(crate) can_commit: bool,
    pub(crate) no_verify: bool,
    pub(crate) amend: bool,
    pub(crate) can_amend: bool,
    pub(crate) push_after_commit: bool,
    pub(crate) staged: usize,
    pub(crate) busy: Option<&'a str>,
}

pub(crate) fn split_commit_message(message: &str) -> (String, String) {
    let Some((first_line, rest)) = message.split_once('\n') else {
        return (message.trim_end_matches('\r').to_owned(), String::new());
    };
    let summary = first_line.trim_end_matches('\r').to_owned();
    let description = rest
        .strip_prefix("\r\n")
        .or_else(|| rest.strip_prefix('\n'))
        .unwrap_or(rest)
        .to_owned();
    (summary, description)
}

pub(crate) fn join_commit_message(summary: &str, description: &str) -> String {
    let summary = summary.trim_end_matches(&['\r', '\n'][..]);
    if summary.is_empty() {
        return description.to_owned();
    }
    if description.trim().is_empty() {
        return summary.to_owned();
    }
    let description = description.trim_start_matches(&['\r', '\n'][..]);
    format!("{summary}\n\n{description}")
}

pub(crate) fn render(
    props: CommitBoxProps<'_>,
    on_no_verify_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    on_amend_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    on_push_after_commit_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    on_commit: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let id = props.tab_id;
    let action = crate::t!(commit_action_key(props.amend)).to_string();
    let colors = cx.theme().colors;
    let busy_message = props.busy.map(busy_message);
    let summary_len = props.commit_summary_input.read(cx).value().chars().count();
    let remaining = SUMMARY_SOFT_LIMIT as isize - summary_len as isize;
    let counter_color = if remaining < 0 {
        colors.warning
    } else {
        colors.muted_foreground
    };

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
                .id("commit-summary")
                .debug_selector(|| "commit-summary".into())
                .test_support()
                .flex_shrink_0()
                .w_full()
                .child(
                    Input::new(props.commit_summary_input)
                        .aria_label(crate::t!("commit.summary_label").to_string())
                        .xsmall()
                        .w_full()
                        .suffix(
                            div()
                                .text_xs()
                                .text_color(counter_color)
                                .child(remaining.to_string()),
                        ),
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
                        .aria_label(crate::t!("commit.description_label").to_string())
                        .xsmall()
                        .h(relative(1.))
                        .w_full(),
                ),
        )
        .child(
            div()
                .min_h_4()
                .flex_shrink_0()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x_3()
                .gap_y_1()
                .child(
                    Checkbox::new(("no-verify", id))
                        .label(crate::t!("commit.no_verify").to_string())
                        .xsmall()
                        .checked(props.no_verify)
                        .disabled(props.busy.is_some())
                        .on_change(on_no_verify_change),
                )
                .child(
                    Checkbox::new(("amend", id))
                        .label(crate::t!("commit.amend").to_string())
                        .xsmall()
                        .checked(props.amend)
                        .disabled(props.busy.is_some() || !props.can_amend)
                        .on_change(on_amend_change),
                )
                .child(
                    Checkbox::new(("push-after-commit", id))
                        .label(crate::t!("commit.push_after_commit").to_string())
                        .xsmall()
                        .checked(props.push_after_commit)
                        .disabled(props.busy.is_some())
                        .on_change(on_push_after_commit_change),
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
                .xsmall()
                .h_7()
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

    #[test]
    fn split_and_join_commit_message_round_trip() {
        assert_eq!(
            split_commit_message("feat: add summary"),
            ("feat: add summary".to_owned(), String::new())
        );
        assert_eq!(
            split_commit_message("feat: add summary\n\nline 1\nline 2"),
            ("feat: add summary".to_owned(), "line 1\nline 2".to_owned())
        );
        assert_eq!(
            split_commit_message("feat: add summary\nline 1"),
            ("feat: add summary".to_owned(), "line 1".to_owned())
        );
        assert_eq!(
            join_commit_message("feat: add summary", ""),
            "feat: add summary"
        );
        assert_eq!(
            join_commit_message("feat: add summary", "line 1\nline 2"),
            "feat: add summary\n\nline 1\nline 2"
        );
        assert_eq!(
            join_commit_message("", "Subject line\nBody details"),
            "Subject line\nBody details"
        );
    }
}

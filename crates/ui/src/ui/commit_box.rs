use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon};
use gpui_kit::prelude::*;
use gpui_kit::{App, ClickEvent, Entity, Window, div, relative, rems};

const SUMMARY_SOFT_LIMIT: usize = 50;
const SUMMARY_HARD_LIMIT: usize = 72;
const CONVENTIONAL_COMMIT_TYPES: &[&str] = &["feat", "fix", "refactor", "docs", "test", "chore"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SummaryLengthTier {
    Normal,
    SoftExceeded,
    HardExceeded,
}

pub fn summary_length_tier(char_count: usize) -> SummaryLengthTier {
    if char_count <= SUMMARY_SOFT_LIMIT {
        SummaryLengthTier::Normal
    } else if char_count <= SUMMARY_HARD_LIMIT {
        SummaryLengthTier::SoftExceeded
    } else {
        SummaryLengthTier::HardExceeded
    }
}

pub struct CommitSummaryCounterView {
    summary_input: Entity<InputState>,
    _observer: gpui_kit::Subscription,
}

impl CommitSummaryCounterView {
    pub fn new(summary_input: Entity<InputState>, cx: &mut gpui_kit::Context<Self>) -> Self {
        let _observer = cx.observe(&summary_input, |_, _, cx| cx.notify());
        Self {
            summary_input,
            _observer,
        }
    }
}

impl gpui_kit::Render for CommitSummaryCounterView {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        let colors = cx.theme().colors;
        let summary_len = self.summary_input.read(cx).value().chars().count();
        let remaining = SUMMARY_HARD_LIMIT as isize - summary_len as isize;
        let counter_color = match summary_length_tier(summary_len) {
            SummaryLengthTier::Normal => colors.muted_foreground,
            SummaryLengthTier::SoftExceeded => colors.warning,
            SummaryLengthTier::HardExceeded => colors.danger,
        };
        div()
            .debug_selector(|| "commit-summary-counter".into())
            .text_color(counter_color)
            .child(remaining.to_string())
    }
}

pub struct CommitBoxProps<'a> {
    pub tab_id: u64,
    pub commit_summary_input: &'a Entity<InputState>,
    pub commit_summary_counter: &'a Entity<CommitSummaryCounterView>,
    pub commit_input: &'a Entity<TextareaState>,
    pub can_commit: bool,
    pub no_verify: bool,
    pub can_no_verify: bool,
    pub amend: bool,
    pub can_amend: bool,
    pub push_after_commit: bool,
    pub can_push_after_commit: bool,
    pub staged: usize,
    pub busy: bool,
    pub committing: bool,
    pub aborting_merge: bool,
    pub collapsed: bool,
    pub merge_in_progress: bool,
    pub email_mismatch_hint: Option<String>,
}

pub fn split_commit_message(message: &str) -> (String, String) {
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

pub fn join_commit_message(summary: &str, description: &str) -> String {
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

/// If `summary` contains a newline (e.g. from pasting a multi-line commit message
/// into the single-line Summary field), splits the first line into Summary and
/// prepends any remaining lines onto `existing_description`.
pub fn split_pasted_summary(summary: &str, existing_description: &str) -> Option<(String, String)> {
    if !summary.contains('\n') && !summary.contains('\r') {
        return None;
    }
    let normalized = summary.replace("\r\n", "\n").replace('\r', "\n");
    let (first_line, overflow) = split_commit_message(&normalized);
    let merged_description = if overflow.is_empty() {
        existing_description.to_owned()
    } else if existing_description.is_empty() {
        overflow
    } else {
        format!("{overflow}\n{existing_description}")
    };
    Some((first_line, merged_description))
}

/// Applies or replaces a Conventional Commit prefix (`feat:`, `fix(scope):`, etc.)
/// on `current` while preserving any existing scope, `!` breaking marker, and subject.
pub fn apply_conventional_commit_type(current: &str, kind: &str) -> String {
    let trimmed = current.trim_start();
    if let Some((prefix, rest)) = trimmed.split_once(':') {
        let prefix_no_bang = prefix.strip_suffix('!').unwrap_or(prefix);
        let bang = if prefix.ends_with('!') { "!" } else { "" };
        let (existing_type, scope) = match prefix_no_bang.split_once('(') {
            Some((t, s)) if s.ends_with(')') => (t, Some(format!("({s}"))),
            _ => (prefix_no_bang, None),
        };
        if !existing_type.is_empty()
            && existing_type
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            let rest_trimmed = rest.trim_start();
            let scope_str = scope.as_deref().unwrap_or("");
            return if rest_trimmed.is_empty() {
                format!("{kind}{scope_str}{bang}: ")
            } else {
                format!("{kind}{scope_str}{bang}: {rest_trimmed}")
            };
        }
    }
    if trimmed.is_empty() {
        format!("{kind}: ")
    } else {
        format!("{kind}: {trimmed}")
    }
}

pub type CommitClickCallback = std::rc::Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
pub type CommitToggleCallback = std::rc::Rc<dyn Fn(&bool, &mut Window, &mut App)>;
pub type CommitPresetCallback = std::rc::Rc<dyn Fn(&'static str, &mut Window, &mut App)>;
pub type CommitPasteCallback = std::rc::Rc<dyn Fn(String, String, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct CommitBoxCallbacks {
    pub on_toggle_collapsed: CommitClickCallback,
    pub on_no_verify_change: CommitToggleCallback,
    pub on_amend_change: CommitToggleCallback,
    pub on_push_after_commit_change: CommitToggleCallback,
    pub on_apply_preset: CommitPresetCallback,
    pub on_load_template: CommitClickCallback,
    pub on_multiline_paste: CommitPasteCallback,
    pub on_commit: CommitClickCallback,
    pub on_abort_merge: CommitClickCallback,
}

fn commit_action_key(amend: bool) -> &'static str {
    if amend {
        "commit.amend_action"
    } else {
        "commit.action"
    }
}

pub fn render_pane_parts(
    props: CommitBoxProps<'_>,
    callbacks: CommitBoxCallbacks,
    cx: &App,
) -> (gpui_kit::AnyElement, gpui_kit::AnyElement) {
    let id = props.tab_id;
    let action = crate::t!(commit_action_key(props.amend)).to_string();
    let colors = cx.theme().colors;
    let on_toggle_collapsed = callbacks.on_toggle_collapsed;
    let on_no_verify_change = callbacks.on_no_verify_change;
    let on_amend_change = callbacks.on_amend_change;
    let on_push_after_commit_change = callbacks.on_push_after_commit_change;
    let on_apply_preset = callbacks.on_apply_preset;
    let on_load_template = callbacks.on_load_template;
    let on_multiline_paste = callbacks.on_multiline_paste;
    let on_commit = callbacks.on_commit;
    let on_abort_merge = callbacks.on_abort_merge;

    let header = div()
        .id(("commit-box-header", id))
        .debug_selector(|| "commit-box-header".into())
        .h_9()
        .w_full()
        .flex_shrink_0()
        .px_3()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .bg(colors.sidebar)
        .text_color(colors.sidebar_foreground)
        .hover(|style| style.bg(colors.list_hover.opacity(0.45)))
        .on_click(move |event, window, cx| on_toggle_collapsed(event, window, cx))
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .child(
                    Icon::new(if props.collapsed {
                        AssetIconName::ChevronRight
                    } else {
                        AssetIconName::ChevronDown
                    })
                    .size_3p5()
                    .flex_none()
                    .text_color(colors.muted_foreground),
                )
                .child(
                    div()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .truncate()
                        .child(crate::t!("commit.title").to_string()),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_color(colors.muted_foreground)
                .child(crate::t!("commit.staged_count", count = props.staged).to_string()),
        )
        .into_any_element();

    let presets_row = div()
        .debug_selector(|| "commit-presets-row".into())
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_between()
        .gap_1()
        .child(div().flex().flex_wrap().items_center().gap_0p5().children(
            CONVENTIONAL_COMMIT_TYPES.iter().copied().map(|kind| {
                let on_apply = on_apply_preset.clone();
                Button::new(gpui_kit::ElementId::Name(
                    format!("commit-preset-{kind}-{id}").into(),
                ))
                .label(kind)
                .ghost()
                .compact()
                .disabled(props.busy)
                .on_click(move |_, window, cx| on_apply(kind, window, cx))
            }),
        ))
        .child(
            Button::new(("commit-load-template", id))
                .label(crate::t!("commit.template").to_string())
                .tooltip(crate::t!("commit.template_tooltip").to_string())
                .ghost()
                .compact()
                .disabled(props.busy)
                .on_click(move |event, window, cx| on_load_template(event, window, cx)),
        );

    let body = div()
        .id(("commit-box-scroll", id))
        .debug_selector(|| "commit-box".into())
        .flex_1()
        .size_full()
        .min_h_0()
        .flex()
        .flex_col()
        .gap_2()
        .px_3()
        .py_2()
        .bg(colors.sidebar)
        .text_color(colors.sidebar_foreground)
        .child(presets_row)
        .child({
            let summary_input = props.commit_summary_input.clone();
            let description_input = props.commit_input.clone();
            div()
                .id("commit-summary")
                .debug_selector(|| "commit-summary".into())
                .test_support()
                .flex_shrink_0()
                .w_full()
                .capture_action(move |_: &gpui_kit::component::input::Paste, window, cx| {
                    let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) else {
                        return;
                    };
                    let existing_description = description_input.read(cx).value().to_string();
                    let Some((pasted_first_line, merged_description)) =
                        split_pasted_summary(&pasted, &existing_description)
                    else {
                        return;
                    };
                    cx.stop_propagation();
                    let existing_summary = summary_input.read(cx).value().to_string();
                    let next_summary = if existing_summary.is_empty() {
                        pasted_first_line
                    } else {
                        format!("{existing_summary}{pasted_first_line}")
                    };
                    on_multiline_paste(next_summary, merged_description, window, cx);
                })
                .child(
                    Input::new(props.commit_summary_input)
                        .aria_label(crate::t!("commit.summary_label").to_string())
                        .w_full()
                        .suffix(props.commit_summary_counter.clone()),
                )
        })
        .child(
            div()
                .id("commit-message")
                .debug_selector(|| "commit-message".into())
                .test_support()
                .flex_1()
                .min_h(rems(3.0))
                .w_full()
                .child(
                    Textarea::new(props.commit_input)
                        .aria_label(crate::t!("commit.description_label").to_string())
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
                        .checked(props.no_verify)
                        .disabled(props.busy || !props.can_no_verify)
                        .on_change(move |checked, window, cx| {
                            on_no_verify_change(checked, window, cx)
                        }),
                )
                .child(
                    Checkbox::new(("amend", id))
                        .label(crate::t!("commit.amend").to_string())
                        .checked(props.amend)
                        .disabled(props.busy || !props.can_amend)
                        .on_change(move |checked, window, cx| on_amend_change(checked, window, cx)),
                )
                .child(
                    Checkbox::new(("push-after-commit", id))
                        .label(crate::t!("commit.push_after_commit").to_string())
                        .checked(props.push_after_commit)
                        .disabled(props.busy || !props.can_push_after_commit)
                        .on_change(move |checked, window, cx| {
                            on_push_after_commit_change(checked, window, cx)
                        }),
                ),
        )
        .when_some(props.email_mismatch_hint, |el, hint| {
            el.child(
                div()
                    .debug_selector(|| "commit-email-mismatch-hint".into())
                    .flex_shrink_0()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(colors.warning.opacity(0.10))
                    .border_1()
                    .border_color(colors.warning.opacity(0.30))
                    .flex()
                    .items_start()
                    .gap_1p5()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(
                        Icon::new(AssetIconName::Info)
                            .size_3p5()
                            .flex_none()
                            .text_color(colors.warning),
                    )
                    .child(div().min_w_0().flex_1().child(hint)),
            )
        })
        .child(if props.merge_in_progress {
            div()
                .flex_shrink_0()
                .w_full()
                .grid()
                .grid_cols(2)
                .gap_2()
                .child(
                    Button::new(("commit", id))
                        .label(crate::t!("commit.commit_and_merge").to_string())
                        .primary()
                        .loading(props.committing)
                        .disabled(!props.can_commit)
                        .w_full()
                        .on_click(move |event, window, cx| on_commit(event, window, cx)),
                )
                .child(
                    Button::new(("abort-merge", id))
                        .label(crate::t!("conflict.abort_merge").to_string())
                        .danger()
                        .loading(props.aborting_merge)
                        .disabled(props.busy)
                        .w_full()
                        .on_click(move |event, window, cx| on_abort_merge(event, window, cx)),
                )
                .into_any_element()
        } else {
            Button::new(("commit", id))
                .label(action)
                .primary()
                .loading(props.committing)
                .disabled(!props.can_commit)
                .flex_shrink_0()
                .w_full()
                .on_click(move |event, window, cx| on_commit(event, window, cx))
                .into_any_element()
        })
        .into_any_element();

    (header, body)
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

    #[test]
    fn apply_conventional_commit_type_prepends_or_replaces_prefix() {
        assert_eq!(apply_conventional_commit_type("", "feat"), "feat: ");
        assert_eq!(
            apply_conventional_commit_type("add login", "feat"),
            "feat: add login"
        );
        assert_eq!(
            apply_conventional_commit_type("feat: add login", "fix"),
            "fix: add login"
        );
        assert_eq!(
            apply_conventional_commit_type("feat(auth)!: add login", "refactor"),
            "refactor(auth)!: add login"
        );
        assert_eq!(apply_conventional_commit_type("docs: ", "chore"), "chore: ");
    }

    #[test]
    fn summary_length_tier_follows_50_72_guidelines() {
        assert_eq!(summary_length_tier(0), SummaryLengthTier::Normal);
        assert_eq!(summary_length_tier(50), SummaryLengthTier::Normal);
        assert_eq!(summary_length_tier(51), SummaryLengthTier::SoftExceeded);
        assert_eq!(summary_length_tier(72), SummaryLengthTier::SoftExceeded);
        assert_eq!(summary_length_tier(73), SummaryLengthTier::HardExceeded);
    }

    #[test]
    fn split_pasted_summary_splits_multiline_and_preserves_existing_description() {
        assert_eq!(split_pasted_summary("single line", ""), None);
        assert_eq!(
            split_pasted_summary("feat: title\n\nbody line 1\nbody line 2", ""),
            Some((
                "feat: title".to_owned(),
                "body line 1\nbody line 2".to_owned()
            ))
        );
        assert_eq!(
            split_pasted_summary("feat: title\r\nsecond line", "existing"),
            Some(("feat: title".to_owned(), "second line\nexisting".to_owned()))
        );
        assert_eq!(
            split_pasted_summary("feat: title\n", "existing"),
            Some(("feat: title".to_owned(), "existing".to_owned()))
        );
    }
}

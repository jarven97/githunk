use std::collections::HashSet;
use std::rc::Rc;

use githunk_comment_ui::{
    CommentComposerAutocomplete, CommentComposerCallbacks, CommentComposerLabels,
    CommentComposerProps, CommentMarkdownLabels, ComposerMentionItem, ComposerReferenceItem,
    DEFAULT_COMPOSER_MAX_ROWS, DEFAULT_COMPOSER_MIN_ROWS, render_comment_composer,
};
use githunk_plugin_forge_api::{ForgeComment, ForgeProvider, ForgeRepoRef, ForgeUser};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, FontWeight, SharedString, Window, div, px};
use rust_i18n::t;

use crate::accounts::{is_access_denied_error, is_auth_recoverable_error};

use super::avatar::forge_user_profile_url;
use super::detail_panel::render_markdown_body;
use super::{ForgeSidebarPanelView, MAX_SIDEBAR_CACHE_ENTRIES};

pub(super) fn format_quote_reply(body: &str) -> String {
    let trimmed = body.trim_matches(['\r', '\n']);
    if trimmed.trim().is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(trimmed.len() + 32);
    for line in trimmed.lines() {
        if line.is_empty() {
            out.push('>');
        } else {
            out.push_str("> ");
            out.push_str(line);
        }
        out.push('\n');
    }
    out.push('\n');
    out
}

fn is_fence_marker(line: &str) -> Option<(u8, usize)> {
    let trimmed = line.trim_start();
    let first = trimmed.bytes().next()?;
    if first != b'`' && first != b'~' {
        return None;
    }
    let count = trimmed.bytes().take_while(|&b| b == first).count();
    (count >= 3).then_some((first, count))
}

fn is_valid_ref_boundary(prev: Option<char>) -> bool {
    match prev {
        None => true,
        Some(ch) => {
            !ch.is_ascii_alphanumeric() && !matches!(ch, '_' | '.' | '@' | '#' | '!' | '/' | '&')
        }
    }
}

fn mention_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.')
}

fn linkify_inline_segment(segment: &str, repo: &ForgeRepoRef, is_gitlab: bool) -> String {
    let mut out = String::with_capacity(segment.len() + 32);
    let bytes = segment.as_bytes();
    let mut i = 0usize;
    let base_web = format!("https://{}/{}", repo.host, repo.full_name());

    while i < bytes.len() {
        // Skip inline markdown links `[text](url)`.
        if bytes[i] == b'['
            && let Some(close_bracket) = segment[i + 1..].find(']')
        {
            let after_bracket = i + 1 + close_bracket + 1;
            if bytes.get(after_bracket) == Some(&b'(')
                && let Some(close_paren) = segment[after_bracket + 1..].find(')')
            {
                let end = after_bracket + 1 + close_paren + 1;
                out.push_str(&segment[i..end]);
                i = end;
                continue;
            }
        }

        // Skip raw URLs `http://...` / `https://...`.
        let rest = &segment[i..];
        if rest.starts_with("http://") || rest.starts_with("https://") {
            let url_len = rest
                .find(|c: char| c.is_whitespace() || matches!(c, ')' | ']' | '>' | '"' | '\''))
                .unwrap_or(rest.len());
            out.push_str(&rest[..url_len]);
            i += url_len;
            continue;
        }

        let ch = rest.chars().next().expect("non-empty segment");
        let prev = segment[..i].chars().next_back();
        if ch == '@' && is_valid_ref_boundary(prev) {
            let after = &segment[i + 1..];
            let login_len = after
                .char_indices()
                .take_while(|(_, c)| mention_char(*c))
                .last()
                .map_or(0, |(idx, c)| idx + c.len_utf8());
            let login = after[..login_len].trim_end_matches('.');
            if !login.is_empty()
                && login.chars().any(|c| c.is_ascii_alphanumeric())
                && let Some(url) = forge_user_profile_url(repo, login)
            {
                out.push_str(&format!("[@{login}]({url})"));
                i += 1 + login.len();
                continue;
            }
        } else if (ch == '#' || (ch == '!' && is_gitlab)) && is_valid_ref_boundary(prev) {
            let after = &segment[i + 1..];
            let digits_len = after.bytes().take_while(|b| b.is_ascii_digit()).count();
            if digits_len > 0 {
                let num_str = &after[..digits_len];
                let after_char = after[digits_len..].chars().next();
                let valid_end = after_char.is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_');
                if valid_end && !num_str.starts_with('0') {
                    let url = if ch == '!' {
                        format!("{base_web}/-/merge_requests/{num_str}")
                    } else if is_gitlab {
                        format!("{base_web}/-/issues/{num_str}")
                    } else {
                        format!("{base_web}/issues/{num_str}")
                    };
                    out.push_str(&format!("[{ch}{num_str}]({url})"));
                    i += 1 + digits_len;
                    continue;
                }
            }
        }

        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn linkify_line(line: &str, repo: &ForgeRepoRef, is_gitlab: bool) -> String {
    let mut out = String::with_capacity(line.len() + 32);
    let mut i = 0usize;
    let bytes = line.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let tick_len = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            let content_start = i + tick_len;
            let delim = &line[i..content_start];
            if let Some(close_rel) = line[content_start..].find(delim) {
                let end = content_start + close_rel + tick_len;
                out.push_str(&line[i..end]);
                i = end;
                continue;
            }
            out.push_str(&line[i..]);
            break;
        }
        let next_tick = line[i..].find('`').unwrap_or(line.len() - i);
        out.push_str(&linkify_inline_segment(
            &line[i..i + next_tick],
            repo,
            is_gitlab,
        ));
        i += next_tick;
    }
    out
}

/// Converts `@mention`, `#123`, and (on GitLab) `!123` tokens in Markdown text into
/// clickable Forge links while skipping fenced code blocks, inline code, links, and emails.
pub(super) fn linkify_forge_markdown(body: &str, repo: &ForgeRepoRef, is_gitlab: bool) -> String {
    let mut out = String::with_capacity(body.len() + 64);
    let mut open_fence: Option<(u8, usize)> = None;
    for (idx, line) in body.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        if let Some((ch, len)) = is_fence_marker(line) {
            match open_fence {
                None => open_fence = Some((ch, len)),
                Some((open_ch, open_len))
                    if open_ch == ch
                        && len >= open_len
                        && line.trim_start()[len..].trim().is_empty() =>
                {
                    open_fence = None;
                }
                _ => {}
            }
            out.push_str(line);
            continue;
        }
        if open_fence.is_some() {
            out.push_str(line);
        } else {
            out.push_str(&linkify_line(line, repo, is_gitlab));
        }
    }
    out
}

pub(super) fn render_quote_reply_button(
    id: String,
    tooltip: SharedString,
    on_quote: impl Fn(&mut ForgeSidebarPanelView, &mut Window, &mut Context<ForgeSidebarPanelView>)
    + 'static,
    colors: &ThemeColor,
    cx: &mut Context<ForgeSidebarPanelView>,
) -> AnyElement {
    Button::new(SharedString::from(id))
        .ghost()
        .xsmall()
        .tooltip(tooltip)
        .icon(Icon::new(AssetIconName::CornerUpLeft).text_color(colors.muted_foreground))
        .on_click(cx.listener(move |view, _, window, cx| {
            on_quote(view, window, cx);
        }))
        .into_any_element()
}

impl ForgeSidebarPanelView {
    pub(super) fn ensure_mentionable_users_loaded(&mut self, cx: &mut Context<Self>) {
        let Some((provider, repo)) = self.target.clone() else {
            return;
        };
        let cache_key = format!("{}:{}:{}", provider.id(), repo.host, repo.full_name());
        if self.mentionable_users_cache.contains_key(&cache_key) {
            return;
        }
        self.mention_load_gen = self.mention_load_gen.wrapping_add(1);
        let load_gen = self.mention_load_gen;
        cx.spawn(async move |this, cx| {
            let res = provider.list_mentionable_users(&repo).await;
            let _ = this.update(cx, |view, cx| {
                if view.mention_load_gen != load_gen {
                    return;
                }
                if let Ok(users) = res {
                    if view.mentionable_users_cache.len() >= MAX_SIDEBAR_CACHE_ENTRIES
                        && let Some(first_key) = view.mentionable_users_cache.keys().next().cloned()
                    {
                        view.mentionable_users_cache.remove(&first_key);
                    }
                    view.mentionable_users_cache.insert(cache_key, users);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn build_composer_autocomplete(
        &self,
        provider: &Rc<dyn ForgeProvider>,
        repo: &ForgeRepoRef,
    ) -> CommentComposerAutocomplete {
        let is_gitlab = provider.id().eq_ignore_ascii_case("gitlab");
        let mut seen_users = HashSet::<String>::new();
        let mut mentions = Vec::<ComposerMentionItem>::new();

        let mut push_user = |user: &ForgeUser, badge: Option<String>| {
            let login = user.login.trim();
            if login.is_empty() {
                return;
            }
            if seen_users.insert(login.to_ascii_lowercase()) {
                mentions.push(ComposerMentionItem {
                    login: login.to_owned(),
                    display_name: user.display_name.clone(),
                    badge,
                });
            }
        };

        let author_badge = t!("forge.detail.badge_author").to_string();
        let participant_badge = t!("forge.detail.badge_participant").to_string();

        if let Some(detail) = &self.selected_pr_detail {
            push_user(&detail.summary.author, Some(author_badge.clone()));
            for comment in &detail.comments {
                push_user(&comment.author, Some(participant_badge.clone()));
            }
        } else if let Some(detail) = &self.selected_issue_detail {
            push_user(&detail.summary.author, Some(author_badge.clone()));
            for comment in &detail.comments {
                push_user(&comment.author, Some(participant_badge.clone()));
            }
        }

        let cache_key = format!("{}:{}:{}", provider.id(), repo.host, repo.full_name());
        if let Some(remote_users) = self.mentionable_users_cache.get(&cache_key) {
            for user in remote_users {
                push_user(user, None);
            }
        }

        for pr in &self.prs {
            push_user(&pr.author, None);
        }
        for issue in &self.issues {
            push_user(&issue.author, None);
        }
        for acc in &self.host_accounts {
            let user = ForgeUser {
                login: acc.login.clone(),
                display_name: acc.display_name.clone(),
                avatar_url: None,
            };
            push_user(&user, None);
        }

        let mut seen_refs = HashSet::<(char, u64)>::new();
        let mut references = Vec::<ComposerReferenceItem>::new();
        let mut push_ref = |prefix: char, number: u64, title: &str, is_pr: bool| {
            if seen_refs.insert((prefix, number)) {
                references.push(ComposerReferenceItem {
                    prefix,
                    number,
                    title: title.to_owned(),
                    is_pr,
                });
            }
        };

        let pr_prefix = if is_gitlab { '!' } else { '#' };
        if let Some(detail) = &self.selected_pr_detail {
            push_ref(
                pr_prefix,
                detail.summary.number,
                &detail.summary.title,
                true,
            );
        } else if let Some(detail) = &self.selected_issue_detail {
            push_ref('#', detail.summary.number, &detail.summary.title, false);
        }
        for pr in &self.prs {
            push_ref(pr_prefix, pr.number, &pr.title, true);
        }
        for issue in &self.issues {
            push_ref('#', issue.number, &issue.title, false);
        }

        CommentComposerAutocomplete {
            mentions,
            references,
            enable_bang_reference: is_gitlab,
        }
    }

    pub(super) fn quote_into_detail_comment(
        &mut self,
        raw_body: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let quoted = format_quote_reply(raw_body);
        if quoted.is_empty() {
            return;
        }
        self.detail_comment_input.update(cx, |input, cx| {
            let current = input.value().to_string();
            let mut next = current.clone();
            if !next.trim().is_empty() && !next.ends_with('\n') {
                next.push_str("\n\n");
            } else if !next.trim().is_empty() && !next.ends_with("\n\n") {
                next.push('\n');
            }
            next.push_str(&quoted);
            let caret = next.len();
            input.set_value(next, window, cx);
            input.set_selected_range(caret..caret, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    pub(super) fn submit_detail_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.comment_submitting || !self.authenticated {
            return;
        }
        let Some((provider, repo)) = self.target.clone() else {
            return;
        };
        let raw_body = self.detail_comment_input.read(cx).value().to_string();
        let body = raw_body.trim().to_owned();
        if body.is_empty() {
            return;
        }
        let (is_pr, number) = if let Some(detail) = &self.selected_pr_detail {
            (true, detail.summary.number)
        } else if let Some(detail) = &self.selected_issue_detail {
            (false, detail.summary.number)
        } else {
            return;
        };

        self.comment_submitting = true;
        self.comment_submit_gen = self.comment_submit_gen.wrapping_add(1);
        let submit_gen = self.comment_submit_gen;
        let detail_gen = self.detail_gen;
        let window_handle = window.window_handle();
        self.error = None;
        self.error_needs_auth = false;
        self.error_is_access_denied = false;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = if is_pr {
                provider
                    .create_pull_request_comment(&repo, number, &body)
                    .await
            } else {
                provider.create_issue_comment(&repo, number, &body).await
            };
            let _ = window_handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |view, cx| {
                    if view.detail_gen != detail_gen || view.comment_submit_gen != submit_gen {
                        return;
                    }
                    view.comment_submitting = false;
                    match res {
                        Ok(comment) => {
                            if is_pr {
                                if let Some(detail) = view.selected_pr_detail.as_mut() {
                                    detail.comments.push(comment);
                                    detail.summary.comments_count =
                                        detail.summary.comments_count.saturating_add(1);
                                }
                                if let Some(summary) =
                                    view.prs.iter_mut().find(|pr| pr.number == number)
                                {
                                    summary.comments_count =
                                        summary.comments_count.saturating_add(1);
                                }
                            } else {
                                if let Some(detail) = view.selected_issue_detail.as_mut() {
                                    detail.comments.push(comment);
                                    detail.summary.comments_count =
                                        detail.summary.comments_count.saturating_add(1);
                                }
                                if let Some(summary) =
                                    view.issues.iter_mut().find(|issue| issue.number == number)
                                {
                                    summary.comments_count =
                                        summary.comments_count.saturating_add(1);
                                }
                            }
                            view.detail_comment_input.update(cx, |input, cx| {
                                input.set_value(String::new(), window, cx);
                            });
                            view.status = Some(
                                t!("forge.detail.comment_posted", number = number).to_string(),
                            );
                            view.error = None;
                        }
                        Err(err) => {
                            view.error_needs_auth = is_auth_recoverable_error(&err);
                            view.error_is_access_denied = is_access_denied_error(&err);
                            view.error = Some(err.to_string());
                        }
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_detail_comments_and_composer(
        &self,
        prefix: &str,
        kind_slug: &str,
        number: u64,
        comments: &[ForgeComment],
        provider: &Rc<dyn ForgeProvider>,
        repo: &ForgeRepoRef,
        colors: &ThemeColor,
        mono_font: &SharedString,
        md_labels: &CommentMarkdownLabels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_gitlab = provider.id().eq_ignore_ascii_case("gitlab");
        let mut section = div().flex().flex_col().gap_2();

        if !comments.is_empty() {
            section = section.child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.muted_foreground)
                    .child(t!("forge.common.comments_count", count = comments.len()).to_string()),
            );
            for comment in comments {
                let comment_author = self.render_user_chip(
                    format!(
                        "{prefix}-detail-{kind_slug}-{number}-comment-{}-author",
                        comment.id
                    ),
                    repo,
                    &comment.author,
                    px(18.0),
                    true,
                    colors,
                    cx,
                );
                let date_label: String = comment.created_at.chars().take(10).collect();
                let raw_for_quote = comment.body.clone();
                let quote_btn = Button::new(SharedString::from(format!(
                    "{prefix}-detail-{kind_slug}-{number}-comment-{}-quote",
                    comment.id
                )))
                .ghost()
                .xsmall()
                .tooltip(t!("forge.detail.quote_reply").to_string())
                .icon(Icon::new(AssetIconName::CornerUpLeft).text_color(colors.muted_foreground))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.quote_into_detail_comment(&raw_for_quote, window, cx);
                }));
                let linkified = linkify_forge_markdown(&comment.body, repo, is_gitlab);
                let comment_body = render_markdown_body(
                    format!(
                        "{prefix}-detail-{kind_slug}-{number}-comment-{}-body",
                        comment.id
                    ),
                    &linkified,
                    *colors,
                    mono_font,
                    md_labels,
                    window,
                    cx,
                );
                section = section.child(
                    div()
                        .p_2()
                        .rounded_sm()
                        .border_1()
                        .border_color(colors.sidebar_border)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_1p5()
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(comment_author)
                                        .when(!date_label.is_empty(), |row| {
                                            row.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(colors.muted_foreground)
                                                    .child(date_label),
                                            )
                                        }),
                                )
                                .child(quote_btn),
                        )
                        .child(div().cursor_text().child(comment_body)),
                );
            }
        }

        section = section.child(
            div()
                .pt_1()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.muted_foreground)
                .child(t!("forge.detail.add_comment").to_string()),
        );

        if !self.authenticated {
            section = section.child(
                div()
                    .p_2()
                    .rounded_sm()
                    .border_1()
                    .border_color(colors.warning.opacity(0.4))
                    .bg(colors.warning.opacity(0.1))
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
                            .child(t!("forge.detail.comment_not_signed_in").to_string()),
                    )
                    .child(
                        Button::new(SharedString::from(format!(
                            "{prefix}-detail-comment-signin"
                        )))
                        .secondary()
                        .xsmall()
                        .label(t!("forge.common.sign_in").to_string())
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.open_auth(window, cx);
                        })),
                    ),
            );
        }

        let autocomplete = self.build_composer_autocomplete(provider, repo);
        let repo_preview = repo.clone();
        let preview_transform =
            Rc::new(move |raw: &str| linkify_forge_markdown(raw, &repo_preview, is_gitlab));
        let submit_label = if self.comment_submitting {
            t!("forge.detail.commenting").to_string()
        } else {
            t!("forge.detail.comment_submit").to_string()
        };
        let composer_labels = CommentComposerLabels {
            submit: submit_label.into(),
            ..Default::default()
        };
        let weak_submit = cx.weak_entity();
        let submit_disabled = self.comment_submitting
            || !self.authenticated
            || self.detail_comment_input.read(cx).value().trim().is_empty();
        let composer = render_comment_composer(
            CommentComposerProps {
                id_prefix: &format!("{prefix}-detail-comment"),
                input: &self.detail_comment_input,
                suggestion_source: None,
                original_lines: &[],
                mono_font,
                colors: *colors,
                labels: &composer_labels,
                submit_disabled,
                min_rows: DEFAULT_COMPOSER_MIN_ROWS,
                max_rows: DEFAULT_COMPOSER_MAX_ROWS,
                embedded: false,
                input_debug_selector: Some("forge-detail-comment-input"),
                submit_debug_selector: Some("forge-detail-comment-submit"),
                cancel_debug_selector: None,
                autocomplete: Some(&autocomplete),
            },
            &CommentComposerCallbacks {
                on_submit: Some(Rc::new(move |window, cx| {
                    let _ = weak_submit.update(cx, |v, cx| {
                        v.submit_detail_comment(window, cx);
                    });
                })),
                on_cancel: None,
                preview_transform: Some(preview_transform),
            },
            window,
            cx,
        );

        section.child(composer).into_any_element()
    }
}

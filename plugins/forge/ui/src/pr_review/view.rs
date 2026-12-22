use std::rc::Rc;

use githunk_core::DiffMode;
use githunk_plugin_forge_api::ReviewDecision;
use githunk_ui::ui::native_diff::NativeDiff;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::{Context, ElementId, FontWeight, Window, div, px, rems};

use super::state::PrReviewWorkspaceView;
use super::thread_card::build_pr_review_overlay;
use crate::{is_zh_locale, tr};

impl Render for PrReviewWorkspaceView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        let mono_font = cx.theme().mono_font_family.clone();
        let (viewed_count, total_files) = self.viewed_progress();
        let pending_count = self.pending_comments.len();
        let current_mode = self.diff_state.read(cx).mode();
        let overlay = build_pr_review_overlay(self, cx.weak_entity(), colors, cx);

        let finish_label = if pending_count > 0 {
            if is_zh_locale() {
                format!("提交评审 ({pending_count})")
            } else {
                format!("Finish review ({pending_count})")
            }
        } else {
            tr("提交评审", "Finish review").to_owned()
        };

        let toolbar = div()
            .flex_shrink_0()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(colors.border)
            .bg(colors.sidebar.opacity(0.65))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(
                        Button::new("pr-review-toggle-files")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(AssetIconName::PanelLeft).size_3p5())
                            .on_click(cx.listener(|view, _, _, cx| view.toggle_file_tree(cx))),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_family(mono_font.clone())
                            .text_color(colors.muted_foreground)
                            .child(format!(
                                "{} ← {}",
                                self.pr.target_branch, self.pr.source_branch
                            )),
                    )
                    .child(
                        Tag::new()
                            .small()
                            .text_color(if total_files > 0 && viewed_count == total_files {
                                colors.success
                            } else {
                                colors.muted_foreground
                            })
                            .child(if is_zh_locale() {
                                format!("{viewed_count} / {total_files} 已阅")
                            } else {
                                format!("{viewed_count} / {total_files} viewed")
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .flex_shrink_0()
                    .child(
                        Button::new("pr-review-mode-unified")
                            .xsmall()
                            .when(current_mode == DiffMode::Unified, |b| b.secondary())
                            .when(current_mode != DiffMode::Unified, |b| b.ghost())
                            .label(tr("统一", "Unified"))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.set_mode(DiffMode::Unified, cx);
                            })),
                    )
                    .child(
                        Button::new("pr-review-mode-split")
                            .xsmall()
                            .when(current_mode == DiffMode::Split, |b| b.secondary())
                            .when(current_mode != DiffMode::Split, |b| b.ghost())
                            .label(tr("并排", "Split"))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.set_mode(DiffMode::Split, cx);
                            })),
                    )
                    .child(
                        Button::new("pr-review-refresh")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(AssetIconName::RefreshCw).size_3())
                            .disabled(self.loading)
                            .on_click(cx.listener(|view, _, _, cx| view.load_review_data(cx))),
                    )
                    .child(
                        Button::new("pr-review-finish-toggle")
                            .primary()
                            .xsmall()
                            .label(finish_label)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.set_finish_panel_open(!view.finish_panel_open, cx);
                            })),
                    ),
            );

        let finish_drawer = self.finish_panel_open.then(|| {
            let decisions = [
                (ReviewDecision::Comment, tr("评论", "Comment")),
                (ReviewDecision::Approve, tr("批准", "Approve")),
                (
                    ReviewDecision::RequestChanges,
                    tr("请求修改", "Request Changes"),
                ),
            ];
            div()
                .flex_shrink_0()
                .px_3()
                .py_2p5()
                .border_b_1()
                .border_color(colors.border)
                .bg(colors.popover)
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(div().flex().items_center().gap_1p5().children(
                            decisions.into_iter().enumerate().map(|(ix, (dec, label))| {
                                let active = self.decision == dec;
                                Button::new(ElementId::Name(format!("pr-review-dec:{ix}").into()))
                                    .xsmall()
                                    .when(active, |b| b.primary())
                                    .when(!active, |b| b.secondary())
                                    .label(label)
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.set_decision(dec, cx);
                                    }))
                            }),
                        ))
                        .child(div().text_xs().text_color(colors.muted_foreground).child(
                            if is_zh_locale() {
                                format!("将合并提交 {pending_count} 条待提交批注")
                            } else {
                                format!("Submitting {pending_count} pending inline comments")
                            },
                        )),
                )
                .child(div().h(px(76.0)).child(
                    Textarea::new(&self.summary_input).aria_label(tr("评审总结", "Review summary")),
                ))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_1p5()
                        .child(
                            Button::new("pr-review-submit-cancel")
                                .ghost()
                                .xsmall()
                                .label(tr("收起", "Close"))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.set_finish_panel_open(false, cx);
                                })),
                        )
                        .child(
                            Button::new("pr-review-submit-confirm")
                                .primary()
                                .xsmall()
                                .disabled(self.submitting_review || !self.authenticated)
                                .label(if self.submitting_review {
                                    tr("提交中...", "Submitting...")
                                } else {
                                    tr("确认提交评审", "Submit review")
                                })
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.submit_batch_review(cx);
                                })),
                        ),
                )
        });

        let banner = self
            .error
            .clone()
            .map(|msg| {
                let on_auth = Rc::clone(&self.on_open_auth);
                let needs_auth = self.error_needs_auth;
                div()
                    .flex_shrink_0()
                    .px_3()
                    .py_1p5()
                    .bg(colors.danger.opacity(0.12))
                    .border_b_1()
                    .border_color(colors.danger.opacity(0.3))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_xs().text_color(colors.danger).child(msg))
                    .when(needs_auth, |el| {
                        el.child(
                            Button::new("pr-review-err-auth")
                                .secondary()
                                .xsmall()
                                .label(tr("登录账号", "Sign in"))
                                .on_click(move |_, window, cx| (on_auth)(window, cx)),
                        )
                    })
                    .into_any_element()
            })
            .or_else(|| {
                self.status.clone().map(|msg| {
                    div()
                        .flex_shrink_0()
                        .px_3()
                        .py_1p5()
                        .bg(colors.success.opacity(0.12))
                        .border_b_1()
                        .border_color(colors.success.opacity(0.3))
                        .text_xs()
                        .text_color(colors.success)
                        .child(msg)
                        .into_any_element()
                })
            });

        let files_sidebar = self.file_tree_open.then(|| {
            div()
                .w(rems(16.5))
                .flex_shrink_0()
                .h_full()
                .min_h_0()
                .border_r_1()
                .border_color(colors.border)
                .bg(colors.sidebar.opacity(0.45))
                .flex()
                .flex_col()
                .child(
                    div()
                        .px_2p5()
                        .py_1p5()
                        .border_b_1()
                        .border_color(colors.border)
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.muted_foreground)
                        .child(if is_zh_locale() {
                            format!("变更文件 ({total_files})")
                        } else {
                            format!("Changed files ({total_files})")
                        }),
                )
                .child(
                    div()
                        .id("pr-review-files-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .p_1()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .children(self.files.iter().map(|file| {
                            let path = file.path.clone();
                            let active =
                                self.active_file_path.as_deref() == Some(file.path.as_str());
                            let (open_threads, pending_here) = self.file_counts(&file.path);
                            div()
                                .id(ElementId::Name(format!("pr-file:{}", file.path).into()))
                                .w_full()
                                .px_2()
                                .py_1p5()
                                .rounded_sm()
                                .cursor_pointer()
                                .when(active, |d| d.bg(colors.primary.opacity(0.14)))
                                .when(!active, |d| d.hover(|h| h.bg(colors.muted.opacity(0.6))))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.select_file(path.clone(), cx);
                                }))
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            Icon::new(if file.viewed {
                                                AssetIconName::Check
                                            } else {
                                                AssetIconName::File
                                            })
                                            .size_3()
                                            .text_color(if file.viewed {
                                                colors.success
                                            } else {
                                                colors.muted_foreground
                                            }),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_xs()
                                                .font_family(mono_font.clone())
                                                .text_color(colors.foreground)
                                                .child(file.path.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .pl_4()
                                        .text_xs()
                                        .font_family(mono_font.clone())
                                        .child(
                                            div()
                                                .text_color(colors.success)
                                                .child(format!("+{}", file.additions)),
                                        )
                                        .child(
                                            div()
                                                .text_color(colors.danger)
                                                .child(format!("-{}", file.deletions)),
                                        )
                                        .when(open_threads > 0, |r| {
                                            r.child(
                                                div()
                                                    .text_color(colors.primary)
                                                    .child(format!("{open_threads}t")),
                                            )
                                        })
                                        .when(pending_here > 0, |r| {
                                            r.child(
                                                div()
                                                    .text_color(colors.warning)
                                                    .child(format!("{pending_here}p")),
                                            )
                                        }),
                                )
                        })),
                )
        });

        let weak_gutter = cx.weak_entity();
        let weak_viewed = cx.weak_entity();
        let weak_expand = cx.weak_entity();
        let main_pane = if self.loading && self.files.is_empty() {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(colors.muted_foreground)
                .child(tr(
                    "正在加载 PR 变更与讨论...",
                    "Loading PR files and threads...",
                ))
                .into_any_element()
        } else if self.files.is_empty() {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(colors.muted_foreground)
                .child(tr("暂无变更文件", "No changed files"))
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .h_full()
                .child(
                    NativeDiff::new(&self.diff_state)
                        .show_add_comment_gutter(true)
                        .overlay(Some(overlay))
                        .on_gutter_add_comment(Rc::new(move |range, window, cx| {
                            let _ = weak_gutter.update(cx, |v, cx| {
                                v.begin_inline_comment(range, window, cx);
                            });
                        }))
                        .on_file_viewed_toggle(Rc::new(move |path, viewed, _, cx| {
                            let _ = weak_viewed.update(cx, |v, cx| {
                                v.toggle_file_viewed(path, viewed, cx);
                            });
                        }))
                        .on_expand_context(Rc::new(move |file_ix, gap_ix, direction, _, cx| {
                            let _ = weak_expand.update(cx, |v, cx| {
                                v.expand_file_context(file_ix, gap_ix, direction, cx);
                            });
                        })),
                )
                .into_any_element()
        };

        div()
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded_md()
            .border_1()
            .border_color(colors.border)
            .bg(colors.background)
            .child(toolbar)
            .children(finish_drawer)
            .children(banner)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .overflow_hidden()
                    .children(files_sidebar)
                    .child(main_pane),
            )
    }
}

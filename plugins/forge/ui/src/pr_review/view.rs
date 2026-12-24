use std::path::Path;
use std::rc::Rc;

use githunk_diff::{
    DiffToolbarCallbacks, DiffToolbarLabels, DiffToolbarProps, NativeDiff, render_diff_toolbar,
};
use githunk_file_tree::{
    FileTreeLabels, FileTreeRowMeta, FileTreeTone, GenericFileTreeCallbacks, GenericFileTreeProps,
    render_generic_file_tree,
};
use githunk_plugin_forge_api::ReviewDecision;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, Selectable as _, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::{Context, ElementId, FontWeight, Window, div, px, rems};
use rust_i18n::t;

use super::state::PrReviewWorkspaceView;
use super::thread_card::build_pr_review_overlay;

impl Render for PrReviewWorkspaceView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        let mono_font = cx.theme().mono_font_family.clone();
        let (viewed_count, total_files) = self.viewed_progress();
        let pending_count = self.pending_comments.len();
        let current_mode = self.diff_state.read(cx).mode();
        let overlay = build_pr_review_overlay(self, cx.weak_entity(), colors, cx);

        let finish_label = if pending_count > 0 {
            t!("forge.pr_review.finish_count", count = pending_count).to_string()
        } else {
            t!("forge.pr_review.finish").to_string()
        };

        let weak_tree_toggle = cx.weak_entity();
        let weak_refresh = cx.weak_entity();
        let weak_finish = cx.weak_entity();
        let weak_search = cx.weak_entity();
        let weak_mode = cx.weak_entity();
        let weak_ctx = cx.weak_entity();
        let weak_inline = cx.weak_entity();
        let weak_multi = cx.weak_entity();
        let on_close_cb = self.on_close.clone();

        let leading = vec![
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Button::new("pr-review-toggle-files")
                        .ghost()
                        .xsmall()
                        .toggled(self.file_tree_open)
                        .icon(Icon::new(AssetIconName::PanelLeft).size_3p5())
                        .tooltip(t!("forge.pr_review.toggle_files").to_string())
                        .on_click(move |_, _, cx| {
                            let _ = weak_tree_toggle.update(cx, |view, cx| {
                                view.toggle_file_tree(cx);
                            });
                        }),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.foreground)
                        .child(format!("#{} {}", self.pr.number, self.pr.title)),
                )
                .child(
                    div()
                        .flex_shrink_0()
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
                        .child(
                            t!(
                                "forge.pr_review.viewed_progress",
                                viewed = viewed_count,
                                total = total_files
                            )
                            .to_string(),
                        ),
                )
                .into_any_element(),
        ];

        let trailing = vec![
            Button::new("pr-review-refresh")
                .ghost()
                .xsmall()
                .icon(Icon::new(AssetIconName::RefreshCw).size_3p5())
                .tooltip(t!("forge.common.refresh").to_string())
                .disabled(self.loading)
                .on_click(move |_, _, cx| {
                    let _ = weak_refresh.update(cx, |view, cx| view.load_review_data(cx));
                })
                .into_any_element(),
            Button::new("pr-review-finish-toggle")
                .primary()
                .xsmall()
                .label(finish_label)
                .on_click(move |_, _, cx| {
                    let _ = weak_finish.update(cx, |view, cx| {
                        view.set_finish_panel_open(!view.finish_panel_open, cx);
                    });
                })
                .into_any_element(),
        ];

        let has_files = !self.files.is_empty();
        let mut toolbar_props = DiffToolbarProps::new(&self.diff_state, current_mode);
        toolbar_props.inline_unit = self.inline_unit;
        toolbar_props.full_context = self.full_context;
        toolbar_props.search_open = self.diff_search.is_any_open();
        toolbar_props.multi_file = self.multi_file;
        toolbar_props.show_multi_file_toggle = self.files.len() > 1;
        toolbar_props.show_search_toggle = has_files;
        toolbar_props.show_change_nav = has_files;
        toolbar_props.show_context_toggle = has_files;
        toolbar_props.show_inline_unit_toggle = has_files;
        toolbar_props.show_mode_toggle = has_files;
        toolbar_props.show_close = on_close_cb.is_some();
        toolbar_props.labels =
            DiffToolbarLabels::default().close(t!("forge.pr_review.close_review").to_string());
        toolbar_props.leading = leading;
        toolbar_props.trailing = trailing;

        let toolbar = render_diff_toolbar(
            toolbar_props,
            DiffToolbarCallbacks {
                on_set_mode: Some(Rc::new(move |mode, _, cx| {
                    let _ = weak_mode.update(cx, |view, cx| view.set_mode(mode, cx));
                })),
                on_toggle_full_context: Some(Rc::new(move |_, cx| {
                    let _ = weak_ctx.update(cx, |view, cx| view.toggle_full_context(cx));
                })),
                on_set_inline_unit: Some(Rc::new(move |unit, _, cx| {
                    let _ = weak_inline.update(cx, |view, cx| view.set_inline_unit(unit, cx));
                })),
                on_toggle_search: Some(Rc::new(move |_, window, cx| {
                    let _ = weak_search.update(cx, |view, cx| {
                        view.open_or_toggle_search(window, cx);
                    });
                })),
                on_toggle_multi_file: Some(Rc::new(move |_, _, cx| {
                    let _ = weak_multi.update(cx, |view, cx| view.toggle_multi_file(cx));
                })),
                on_close: on_close_cb.map(|cb| {
                    Rc::new(
                        move |_: &gpui_kit::ClickEvent,
                              window: &mut Window,
                              cx: &mut gpui_kit::App| {
                            cb(window, cx);
                        },
                    ) as githunk_diff::toolbar::ToolbarClickCallback
                }),
                ..Default::default()
            },
            cx,
        );

        let finish_drawer = self.finish_panel_open.then(|| {
            let decisions = [
                (
                    ReviewDecision::Comment,
                    "comment",
                    t!("forge.review.decision.comment").to_string(),
                ),
                (
                    ReviewDecision::Approve,
                    "approve",
                    t!("forge.review.decision.approve").to_string(),
                ),
                (
                    ReviewDecision::RequestChanges,
                    "request-changes",
                    t!("forge.review.decision.request_changes").to_string(),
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
                            decisions.into_iter().map(|(dec, key, label)| {
                                let active = self.decision == dec;
                                Button::new(ElementId::Name(format!("pr-review-dec:{key}").into()))
                                    .xsmall()
                                    .when(active, |b| b.secondary().selected(true))
                                    .when(!active, |b| b.ghost())
                                    .label(label)
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.set_decision(dec, cx);
                                    }))
                            }),
                        ))
                        .child(div().text_xs().text_color(colors.muted_foreground).child(
                            t!("forge.pr_review.pending_count", count = pending_count).to_string(),
                        )),
                )
                .child(
                    div().h(px(76.0)).child(
                        Textarea::new(&self.summary_input)
                            .aria_label(t!("forge.pr_review.summary_aria").to_string()),
                    ),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_1p5()
                        .child(
                            Button::new("pr-review-submit-cancel")
                                .ghost()
                                .xsmall()
                                .label(t!("forge.common.close").to_string())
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
                                    t!("forge.review.submitting").to_string()
                                } else {
                                    t!("forge.pr_review.submit_confirm").to_string()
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
                                .label(t!("forge.common.sign_in").to_string())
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
            let entries: Vec<FileTreeRowMeta> = self
                .files
                .iter()
                .map(|file| {
                    let (open_threads, pending_here) = self.file_counts(&file.path);
                    let mut tags = Vec::new();
                    if open_threads > 0 {
                        tags.push((format!("{open_threads}t").into(), FileTreeTone::Primary));
                    }
                    if pending_here > 0 {
                        tags.push((format!("{pending_here}p").into(), FileTreeTone::Warning));
                    }
                    let mut meta = FileTreeRowMeta::new(file.path.clone());
                    if self.file_tree_view == githunk_file_tree::FileTreeView::List
                        && let Some(prev) = file.previous_path.as_deref()
                        && prev != file.path.as_str()
                    {
                        meta.display_label = Some(format!("{prev} → {}", file.path));
                    }
                    meta.additions = Some(file.additions);
                    meta.deletions = Some(file.deletions);
                    meta.checked = file.viewed;
                    meta.secondary_tags = tags;
                    meta
                })
                .collect();
            let labels = FileTreeLabels::default()
                .title(t!("forge.pr_review.changed_files").to_string())
                .empty_label(t!("forge.pr_review.no_changed_files").to_string());
            let weak_select = cx.weak_entity();
            let weak_view = cx.weak_entity();
            let weak_expand = cx.weak_entity();
            div()
                .w(rems(16.5))
                .flex_shrink_0()
                .h_full()
                .min_h_0()
                .border_r_1()
                .border_color(colors.border)
                .child(render_generic_file_tree(
                    GenericFileTreeProps {
                        tree: self.file_tree_state.clone(),
                        entries: &entries,
                        view: self.file_tree_view,
                        all_expanded: self.file_tree_all_expanded(),
                        selected_path: self.active_file_path.as_deref().map(Path::new),
                        labels,
                        show_header: true,
                        extra_header_actions: Vec::new(),
                    },
                    GenericFileTreeCallbacks {
                        on_select_path: Rc::new(move |path, cx| {
                            let path_str = path.to_string_lossy().into_owned();
                            let _ = weak_select.update(cx, |v, cx| v.select_file(path_str, cx));
                        }),
                        on_set_view: Rc::new(move |view, cx| {
                            let _ = weak_view.update(cx, |v, cx| v.set_file_tree_view(view, cx));
                        }),
                        on_set_all_expanded: Rc::new(move |expanded, cx| {
                            let _ = weak_expand
                                .update(cx, |v, cx| v.set_all_files_expanded(expanded, cx));
                        }),
                        icon_renderer: None,
                    },
                    cx,
                ))
        });

        let weak_gutter = cx.weak_entity();
        let weak_viewed = cx.weak_entity();
        let weak_expand = cx.weak_entity();
        let (search_overlays, search_spans, search_decorations) =
            self.build_search_layer(colors, cx);
        let main_pane = if self.loading && self.files.is_empty() {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(colors.muted_foreground)
                .child(t!("forge.pr_review.loading").to_string())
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
                .child(t!("forge.pr_review.no_changed_files").to_string())
                .into_any_element()
        } else {
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .h_full()
                .child(
                    NativeDiff::new(&self.diff_state)
                        .show_add_comment_gutter(true)
                        .overlay(Some(overlay))
                        .span_highlights(search_spans)
                        .decorations(search_decorations)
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
                .children(search_overlays)
                .into_any_element()
        };

        div()
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .overflow_hidden()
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

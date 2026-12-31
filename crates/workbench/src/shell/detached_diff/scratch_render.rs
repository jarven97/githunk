use githunk_core::JsonErrorLocation;
use githunk_diff::{DiffMode, NativeDiff};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Editor;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;


use super::model::ScratchViewState;
use super::window_view::DetachedDiffWindowView;

impl DetachedDiffWindowView {
    pub(super) fn render_scratch_mode(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let tab_strip = self.render_scratch_session_tabs(cx);
        let toolbar = self.render_scratch_toolbar(cx);
        let body = match self.active_session().view_state {
            ScratchViewState::Edit => self.render_scratch_edit_body(window, cx),
            ScratchViewState::Diff => self.render_scratch_diff_body(cx),
        };

        div()
            .id("scratch-compare-root")
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.background)
            .child(tab_strip)
            .child(toolbar)
            .child(div().flex_1().min_h_0().min_w_0().relative().flex().child(body))
            .into_any_element()
    }

    fn render_scratch_session_tabs(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let can_close = self.sessions.len() > 1;
        let new_label = t!("compare.new_session").to_string();

        div()
            .id("scratch-session-tabs")
            .h_8()
            .px_2()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1()
            .bg(colors.muted.opacity(0.4))
            .border_b_1()
            .border_color(colors.border)
            .children(self.sessions.iter().enumerate().map(|(ix, session)| {
                let is_active = ix == self.active_session;
                let close_label = t!("common.close").to_string();
                div()
                    .id(("scratch-tab", session.id))
                    .h_6()
                    .px_2()
                    .rounded_sm()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .cursor_pointer()
                    .when(is_active, |el| {
                        el.bg(colors.background)
                            .text_color(colors.foreground)
                            .border_1()
                            .border_color(colors.border)
                    })
                    .when(!is_active, |el| {
                        el.text_color(colors.muted_foreground)
                            .hover(|h| h.bg(colors.accent.opacity(0.5)))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |view, _, window, cx| {
                            view.select_scratch_session(ix, window, cx);
                        }),
                    )
                    .child(session.title.clone())
                    .when(can_close, |el| {
                        el.child(
                            Button::new(("scratch-tab-close", session.id))
                                .icon(Icon::new(AssetIconName::X).size_3())
                                .ghost()
                                .xsmall()
                                .tooltip(close_label.clone())
                                .accessibility_label(close_label)
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.close_scratch_session(ix, window, cx);
                                })),
                        )
                    })
            }))
            .child(
                Button::new("scratch-new-session")
                    .icon(Icon::new(AssetIconName::Plus))
                    .ghost()
                    .xsmall()
                    .tooltip(new_label.clone())
                    .accessibility_label(new_label)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.new_scratch_session(window, cx);
                    })),
            )
            .into_any_element()
    }

    fn render_scratch_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let session = self.active_session();
        let is_edit = session.view_state == ScratchViewState::Edit;
        let is_diff = session.view_state == ScratchViewState::Diff;
        let format_json = session.options.format_json;
        let sort_keys = session.options.sort_json_keys;
        let ignore_ws = session.options.ignore_whitespace;
        let lang_label = session.language.label();
        let is_split = self.repo_diff_mode == DiffMode::Split;
        let full_context = self.repo_full_context;
        let added = session.added;
        let removed = session.removed;
        let has_patch = !session.diff_patch.is_empty();
        let patch_for_copy = session.diff_patch.clone();

        let swap_label = t!("compare.swap").to_string();
        let copy_label = t!("diff.copy_patch").to_string();
        let search_label = t!("diff.search").to_string();

        div()
            .id("scratch-compare-toolbar")
            .h_9()
            .px_3()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .border_b_1()
            .border_color(colors.border)
            .bg(colors.background)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Button::new("scratch-mode-edit")
                            .label(t!("compare.edit_mode").to_string())
                            .xsmall()
                            .when(is_edit, |b| b.secondary().toggled(true))
                            .when(!is_edit, |b| b.ghost())
                            .tooltip(t!("compare.toggle_mode_tooltip").to_string())
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.set_scratch_view_state(ScratchViewState::Edit, window, cx);
                            })),
                    )
                    .child(
                        Button::new("scratch-mode-diff")
                            .label(t!("compare.diff_mode").to_string())
                            .xsmall()
                            .when(is_diff, |b| b.primary())
                            .when(!is_diff, |b| b.ghost())
                            .tooltip(t!("compare.toggle_mode_tooltip").to_string())
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.set_scratch_view_state(ScratchViewState::Diff, window, cx);
                            })),
                    )
                    .child(div().w(px(1.0)).h_4().bg(colors.border))
                    .child(
                        Button::new("scratch-lang-cycle")
                            .label(format!("{}: {lang_label}", t!("compare.language")))
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.cycle_scratch_language(window, cx);
                            })),
                    )
                    .child(
                        Button::new("scratch-format-json")
                            .label(t!("diff.json_format").to_string())
                            .xsmall()
                            .when(format_json, |b| b.secondary().toggled(true))
                            .when(!format_json, |b| b.ghost())
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.toggle_scratch_format_json(cx);
                            })),
                    )
                    .child(
                        Button::new("scratch-sort-keys")
                            .label(t!("diff.json_sort_keys").to_string())
                            .xsmall()
                            .when(sort_keys, |b| b.secondary().toggled(true))
                            .when(!sort_keys, |b| b.ghost())
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.toggle_scratch_sort_keys(cx);
                            })),
                    )
                    .child(
                        Button::new("scratch-ignore-ws")
                            .label(t!("diff.ignore_whitespace").to_string())
                            .xsmall()
                            .when(ignore_ws, |b| b.secondary().toggled(true))
                            .when(!ignore_ws, |b| b.ghost())
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.toggle_scratch_ignore_whitespace(cx);
                            })),
                    )
                    .child(
                        Button::new("scratch-swap")
                            .icon(Icon::new(AssetIconName::ArrowLeftRight))
                            .ghost()
                            .xsmall()
                            .tooltip(swap_label.clone())
                            .accessibility_label(swap_label)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.swap_scratch_sides(window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .when(is_diff && (added > 0 || removed > 0), |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .child(div().text_color(colors.success).child(format!("+{added}")))
                                .child(div().text_color(colors.danger).child(format!("−{removed}"))),
                        )
                    })
                    .when(is_diff, |el| {
                        el.child(
                            Button::new("scratch-split-unified")
                                .label(if is_split {
                                    t!("diff.split").to_string()
                                } else {
                                    t!("diff.unified").to_string()
                                })
                                .ghost()
                                .xsmall()
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    let next = if is_split {
                                        DiffMode::Unified
                                    } else {
                                        DiffMode::Split
                                    };
                                    view.set_diff_mode(next, cx);
                                })),
                        )
                        .child(
                            Button::new("scratch-full-context")
                                .label(t!("diff.full_context").to_string())
                                .xsmall()
                                .when(full_context, |b| b.secondary().toggled(true))
                                .when(!full_context, |b| b.ghost())
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.toggle_full_context(cx);
                                })),
                        )
                        .child(
                            Button::new("scratch-search-toggle")
                                .icon(Icon::new(AssetIconName::Search))
                                .xsmall()
                                .when(self.search_open, |b| b.secondary().toggled(true))
                                .when(!self.search_open, |b| b.ghost())
                                .tooltip(search_label.clone())
                                .accessibility_label(search_label)
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.toggle_search(window, cx);
                                })),
                        )
                        .when(has_patch, |el| {
                            el.child(
                                Button::new("scratch-copy-patch")
                                    .icon(Icon::new(AssetIconName::Copy))
                                    .ghost()
                                    .xsmall()
                                    .tooltip(copy_label.clone())
                                    .accessibility_label(copy_label)
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            patch_for_copy.as_ref().clone(),
                                        ));
                                    }),
                            )
                        })
                    }),
            )
            .into_any_element()
    }

    fn render_scratch_edit_body(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let session = self.active_session();
        let left_pane = self.render_scratch_editor_pane(
            true,
            &session.left_label,
            session.left_json_error.clone(),
            &self.left_editor,
            cx,
        );
        let right_pane = self.render_scratch_editor_pane(
            false,
            &session.right_label,
            session.right_json_error.clone(),
            &self.right_editor,
            cx,
        );

        div()
            .id("scratch-edit-split")
            .size_full()
            .flex()
            .flex_row()
            .child(left_pane)
            .child(div().w(px(1.0)).h_full().bg(colors.border))
            .child(right_pane)
            .into_any_element()
    }

    fn render_scratch_editor_pane(
        &self,
        is_left: bool,
        label: &str,
        json_err: Option<JsonErrorLocation>,
        editor: &Entity<gpui_kit::component::input::EditorState>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let side_key = if is_left { "left" } else { "right" };
        let open_label = t!("compare.open_file").to_string();
        let paste_label = t!("compare.paste").to_string();
        let clear_label = t!("compare.clear").to_string();

        div()
            .id(format!("scratch-pane-{side_key}"))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .flex()
            .flex_col()
            .on_drop::<ExternalPaths>(cx.listener(move |view, paths: &ExternalPaths, window, cx| {
                view.handle_dropped_paths(paths, is_left, window, cx);
            }))
            .child(
                div()
                    .h_8()
                    .px_2p5()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .bg(colors.muted.opacity(0.3))
                    .border_b_1()
                    .border_color(colors.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(label.to_owned()),
                            )
                            .when_some(json_err, |el, err| {
                                el.child(render_json_error_pill(err, colors))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .when(!cfg!(target_family = "wasm"), |el| {
                                el.child(
                                    Button::new(format!("scratch-open-{side_key}"))
                                        .icon(Icon::new(AssetIconName::FolderOpen))
                                        .ghost()
                                        .xsmall()
                                        .tooltip(open_label.clone())
                                        .accessibility_label(open_label)
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            view.pick_file_for_side(is_left, window, cx);
                                        })),
                                )
                            })
                            .child(
                                Button::new(format!("scratch-paste-{side_key}"))
                                    .icon(Icon::new(AssetIconName::Clipboard))
                                    .ghost()
                                    .xsmall()
                                    .tooltip(paste_label.clone())
                                    .accessibility_label(paste_label)
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        view.paste_scratch_side(is_left, window, cx);
                                    })),
                            )
                            .child(
                                Button::new(format!("scratch-clear-{side_key}"))
                                    .icon(Icon::new(AssetIconName::Trash))
                                    .ghost()
                                    .xsmall()
                                    .tooltip(clear_label.clone())
                                    .accessibility_label(clear_label)
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        view.clear_scratch_side(is_left, window, cx);
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(Editor::new(editor).h_full().w_full()),
            )
            .into_any_element()
    }

    fn render_scratch_diff_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let (has_any_text, identical, left_label, right_label, left_err, right_err) = {
            let session = self.active_session();
            (
                !session.left_text.is_empty() || !session.right_text.is_empty(),
                session.identical,
                session.left_label.clone(),
                session.right_label.clone(),
                session.left_json_error.clone(),
                session.right_json_error.clone(),
            )
        };
        let has_errors = left_err.is_some() || right_err.is_some();

        let error_banner = has_errors.then(|| {
            div()
                .px_3()
                .py_1()
                .flex()
                .items_center()
                .gap_2()
                .bg(colors.warning.opacity(0.1))
                .border_b_1()
                .border_color(colors.border)
                .when_some(left_err, |el, err| {
                    el.child(render_json_error_pill_labeled(&left_label, err, colors))
                })
                .when_some(right_err, |el, err| {
                    el.child(render_json_error_pill_labeled(&right_label, err, colors))
                })
        });

        let content: AnyElement = if !has_any_text {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .text_sm()
                .text_color(colors.muted_foreground)
                .child(t!("compare.empty_hint").to_string())
                .into_any_element()
        } else if identical {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .text_sm()
                .text_color(colors.muted_foreground)
                .child(
                    Icon::new(AssetIconName::Check)
                        .size_5()
                        .text_color(colors.success),
                )
                .child(t!("compare.identical").to_string())
                .into_any_element()
        } else {
            let (span_highlights, decorations) = self.search_state.build_highlights(colors);
            let search_bar = self.build_local_search_bar(cx);
            let diff_el = NativeDiff::new(&self.scratch_diff_state)
                .font_size(githunk_ui::current_code_diff_font_size(cx))
                .span_highlights(span_highlights)
                .decorations(decorations)
                .show_add_comment_gutter(false);
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .size_full()
                .flex()
                .flex_col()
                .child(diff_el)
                .children(search_bar)
                .into_any_element()
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .children(error_banner)
            .child(content)
            .into_any_element()
    }
}

pub(super) fn render_json_error_pill(
    err: JsonErrorLocation,
    colors: gpui_kit::component::ThemeColor,
) -> AnyElement {
    div()
        .px_1p5()
        .py_0p5()
        .rounded_sm()
        .bg(colors.danger.opacity(0.14))
        .text_xs()
        .text_color(colors.danger)
        .child(format!("JSON L{}:{}", err.line, err.column))
        .into_any_element()
}

pub(super) fn render_json_error_pill_labeled(
    label: &str,
    err: JsonErrorLocation,
    colors: gpui_kit::component::ThemeColor,
) -> AnyElement {
    div()
        .px_1p5()
        .py_0p5()
        .rounded_sm()
        .bg(colors.danger.opacity(0.14))
        .text_xs()
        .text_color(colors.danger)
        .child(format!("{label}: JSON L{}:{}", err.line, err.column))
        .into_any_element()
}

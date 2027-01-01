use githunk_core::JsonErrorLocation;
use githunk_diff::{DiffMode, DiffSide, NativeDiff};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::model::CompareLanguage;
use super::scratch_window::ScratchCompareWindowView;

impl ScratchCompareWindowView {
    pub(super) fn render_scratch_body(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let toolbar = self.render_scratch_toolbar(cx);
        let pane_headers = self.render_pane_headers(cx);
        let diff_surface = self.render_live_diff_surface(cx);

        div()
            .id("scratch-compare-root")
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.background)
            .on_drop::<ExternalPaths>(cx.listener(|view, paths: &ExternalPaths, window, cx| {
                view.handle_dropped_paths(paths, true, window, cx);
            }))
            .child(toolbar)
            .child(pane_headers)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .relative()
                    .flex()
                    .child(diff_surface),
            )
            .into_any_element()
    }

    fn render_scratch_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let session = self.active_session();
        let ignore_ws = session.ignore_whitespace;
        let current_lang = session.language;
        let lang_label = current_lang.label();
        let has_any_text = !session.left_text.is_empty() || !session.right_text.is_empty();
        let both_non_empty = !session.left_text.is_empty() && !session.right_text.is_empty();
        let show_identical_badge = both_non_empty && session.identical;

        let swap_label = t!("compare.swap").to_string();
        let view_weak = cx.weak_entity();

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
            .bg(colors.sidebar)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Button::new("scratch-lang-picker")
                            .label(format!("{}: {lang_label}", t!("compare.language")))
                            .small()
                            .ghost()
                            .dropdown_menu(move |mut menu, _, _| {
                                for &lang in CompareLanguage::ALL {
                                    let weak = view_weak.clone();
                                    menu = menu.item(
                                        PopupMenuItem::new(lang.label())
                                            .checked(lang == current_lang)
                                            .on_click(move |_, window, cx| {
                                                let _ = weak.update(cx, |view, cx| {
                                                    view.set_scratch_language(lang, window, cx);
                                                });
                                            }),
                                    );
                                }
                                menu
                            }),
                    )
                    .child(
                        Button::new("scratch-format-json")
                            .label(t!("diff.json_format").to_string())
                            .small()
                            .ghost()
                            .disabled(!has_any_text)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.format_scratch_json(false, cx);
                            })),
                    )
                    .child(
                        Button::new("scratch-sort-keys")
                            .label(t!("diff.json_sort_keys").to_string())
                            .small()
                            .ghost()
                            .disabled(!has_any_text)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.format_scratch_json(true, cx);
                            })),
                    )
                    .child(
                        Button::new("scratch-ignore-ws")
                            .label(t!("diff.ignore_whitespace").to_string())
                            .small()
                            .when(ignore_ws, |b| b.secondary().toggled(true))
                            .when(!ignore_ws, |b| b.ghost())
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.toggle_scratch_ignore_whitespace(cx);
                            })),
                    )
                    .child(
                        Button::new("scratch-swap")
                            .icon(Icon::new(AssetIconName::ArrowLeftRight))
                            .small()
                            .ghost()
                            .disabled(!has_any_text)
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
                    .gap_2()
                    .when(show_identical_badge, |el| {
                        el.child(
                            div()
                                .id("scratch-identical-badge")
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .bg(colors.success.opacity(0.14))
                                .flex()
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .text_color(colors.success)
                                .child(Icon::new(AssetIconName::Check).size_3())
                                .child(t!("compare.identical").to_string()),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_pane_headers(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let session = self.active_session();
        let left_has_text = !session.left_text.is_empty();
        let right_has_text = !session.right_text.is_empty();
        let left_label = session.left_label.clone();
        let right_label = session.right_label.clone();
        let left_err = session.left_json_error.clone();
        let right_err = session.right_json_error.clone();

        if self.diff_mode == DiffMode::Unified {
            return div()
                .id("scratch-unified-pane-header")
                .h_8()
                .px_3()
                .w_full()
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
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(colors.foreground)
                                .child(left_label),
                        )
                        .child("→")
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(colors.foreground)
                                .child(right_label),
                        )
                        .when_some(left_err, |el, err| {
                            el.child(render_json_error_pill(err, colors))
                        })
                        .when_some(right_err, |el, err| {
                            el.child(render_json_error_pill(err, colors))
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            Button::new("scratch-unified-paste-left")
                                .label(format!(
                                    "{} {}",
                                    t!("compare.paste"),
                                    t!("compare.left_pane")
                                ))
                                .ghost()
                                .xsmall()
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.paste_scratch_side(true, window, cx);
                                })),
                        )
                        .child(
                            Button::new("scratch-unified-paste-right")
                                .label(format!(
                                    "{} {}",
                                    t!("compare.paste"),
                                    t!("compare.right_pane")
                                ))
                                .ghost()
                                .xsmall()
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.paste_scratch_side(false, window, cx);
                                })),
                        ),
                )
                .into_any_element();
        }

        let split_ratio = self.diff_state.read(cx).split_ratio();
        div()
            .id("scratch-diff-pane-headers")
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_row()
            .child(
                div()
                    .w(relative(split_ratio))
                    .min_w_0()
                    .child(self.render_scratch_pane_header(
                        true,
                        &left_label,
                        left_has_text,
                        left_err,
                        cx,
                    )),
            )
            .child(div().w(px(1.0)).h_8().flex_shrink_0().bg(colors.border))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.render_scratch_pane_header(
                        false,
                        &right_label,
                        right_has_text,
                        right_err,
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn render_scratch_pane_header(
        &self,
        is_left: bool,
        label: &str,
        has_text: bool,
        json_err: Option<JsonErrorLocation>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let side_key = if is_left { "left" } else { "right" };
        let open_label = t!("compare.open_file").to_string();
        let paste_label = t!("compare.paste").to_string();
        let copy_all_label = t!("compare.copy_all").to_string();
        let save_label = t!("compare.save_file").to_string();
        let clear_label = t!("compare.clear").to_string();

        div()
            .id(format!("scratch-pane-header-{side_key}"))
            .h_8()
            .px_3()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .bg(colors.muted.opacity(0.3))
            .border_b_1()
            .border_color(colors.border)
            .on_drop::<ExternalPaths>(cx.listener(
                move |view, paths: &ExternalPaths, window, cx| {
                    view.handle_dropped_paths(paths, is_left, window, cx);
                },
            ))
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
                    .gap_0p5()
                    .when(!cfg!(target_family = "wasm"), |el| {
                        el.child(
                            Button::new(format!("scratch-pane-open-{side_key}"))
                                .icon(Icon::new(AssetIconName::FolderOpen).size_3p5())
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
                        Button::new(format!("scratch-pane-paste-{side_key}"))
                            .icon(Icon::new(AssetIconName::Clipboard).size_3p5())
                            .ghost()
                            .xsmall()
                            .tooltip(paste_label.clone())
                            .accessibility_label(paste_label)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.paste_scratch_side(is_left, window, cx);
                            })),
                    )
                    .child(
                        Button::new(format!("scratch-pane-copy-{side_key}"))
                            .icon(Icon::new(AssetIconName::Copy).size_3p5())
                            .ghost()
                            .xsmall()
                            .disabled(!has_text)
                            .tooltip(copy_all_label.clone())
                            .accessibility_label(copy_all_label)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.copy_scratch_side(is_left, cx);
                            })),
                    )
                    .when(!cfg!(target_family = "wasm"), |el| {
                        el.child(
                            Button::new(format!("scratch-pane-save-{side_key}"))
                                .icon(Icon::new(AssetIconName::Save).size_3p5())
                                .ghost()
                                .xsmall()
                                .disabled(!has_text)
                                .tooltip(save_label.clone())
                                .accessibility_label(save_label)
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.save_scratch_side(is_left, window, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new(format!("scratch-pane-clear-{side_key}"))
                            .icon(Icon::new(AssetIconName::Trash).size_3p5())
                            .ghost()
                            .xsmall()
                            .disabled(!has_text)
                            .tooltip(clear_label.clone())
                            .accessibility_label(clear_label)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.clear_scratch_side(is_left, window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_live_diff_surface(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let (left_empty, right_empty) = {
            let s = self.active_session();
            (s.left_text.is_empty(), s.right_text.is_empty())
        };
        let split_ratio = self.diff_state.read(cx).split_ratio();
        let is_split = self.diff_mode == DiffMode::Split;
        let (span_highlights, decorations) = self.search.build_highlights(colors);
        let search_bar = self.search.render_overlay(
            "scratch",
            cx,
            |view, _, cx| {
                view.search.step(false, &view.diff_state, cx);
                cx.notify();
            },
            |view, _, cx| {
                view.search.step(true, &view.diff_state, cx);
                cx.notify();
            },
            |view, window, cx| {
                view.close_search(window, cx);
            },
        );
        let view_weak = cx.weak_entity();
        let diff_el = NativeDiff::new(&self.diff_state)
            .font_size(githunk_ui::current_code_diff_font_size(cx))
            .span_highlights(span_highlights)
            .decorations(decorations)
            .show_add_comment_gutter(false);

        let hint_text = t!("compare.drop_or_paste_hint").to_string();

        div()
            .id("scratch-diff-surface")
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .size_full()
            .flex()
            .flex_col()
            .context_menu(move |menu, _window, cx| {
                build_scratch_diff_context_menu(menu, view_weak.clone(), cx)
            })
            .child(diff_el)
            .when(is_split && left_empty, |el| {
                el.child(
                    div()
                        .id("scratch-empty-hint-left")
                        .absolute()
                        .top(px(36.0))
                        .left(px(56.0))
                        .text_xs()
                        .text_color(colors.muted_foreground.opacity(0.65))
                        .cursor_text()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|view, _, window, cx| {
                                cx.stop_propagation();
                                view.focus_pane(DiffSide::Original, window, cx);
                            }),
                        )
                        .child(hint_text.clone()),
                )
            })
            .when(is_split && right_empty, |el| {
                el.child(
                    div()
                        .id("scratch-empty-hint-right")
                        .absolute()
                        .top(px(36.0))
                        .left(relative(split_ratio))
                        .pl(px(56.0))
                        .text_xs()
                        .text_color(colors.muted_foreground.opacity(0.65))
                        .cursor_text()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|view, _, window, cx| {
                                cx.stop_propagation();
                                view.focus_pane(DiffSide::Modified, window, cx);
                            }),
                        )
                        .child(hint_text),
                )
            })
            .children(search_bar)
            .into_any_element()
    }
}

fn build_scratch_diff_context_menu(
    mut menu: PopupMenu,
    view: WeakEntity<ScratchCompareWindowView>,
    cx: &App,
) -> PopupMenu {
    let Some(entity) = view.upgrade() else {
        return menu;
    };
    let (can_copy_patch, patch, mode, ignore_ws) = {
        let v = entity.read(cx);
        let s = v.active_session();
        (
            v.can_copy_scratch_patch(),
            s.diff_patch.as_ref().clone(),
            v.diff_mode,
            s.ignore_whitespace,
        )
    };

    if can_copy_patch {
        menu = menu.item(
            PopupMenuItem::new(t!("diff.copy_patch").to_string()).on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(patch.clone()));
            }),
        );
    }

    let next_mode = if mode == DiffMode::Split {
        DiffMode::Unified
    } else {
        DiffMode::Split
    };
    let mode_label = if mode == DiffMode::Split {
        t!("diff.unified").to_string()
    } else {
        t!("diff.split").to_string()
    };

    menu.item(
        PopupMenuItem::new(t!("compare.swap").to_string()).on_click({
            let view = view.clone();
            move |_, window, cx| {
                view.update(cx, |v, cx| v.swap_scratch_sides(window, cx))
                    .ok();
            }
        }),
    )
    .separator()
    .item(
        PopupMenuItem::new(t!("diff.json_format").to_string()).on_click({
            let view = view.clone();
            move |_, _, cx| {
                view.update(cx, |v, cx| v.format_scratch_json(false, cx))
                    .ok();
            }
        }),
    )
    .item(
        PopupMenuItem::new(t!("diff.json_sort_keys").to_string()).on_click({
            let view = view.clone();
            move |_, _, cx| {
                view.update(cx, |v, cx| v.format_scratch_json(true, cx))
                    .ok();
            }
        }),
    )
    .item(
        PopupMenuItem::new(t!("diff.ignore_whitespace").to_string())
            .checked(ignore_ws)
            .on_click({
                let view = view.clone();
                move |_, _, cx| {
                    view.update(cx, |v, cx| v.toggle_scratch_ignore_whitespace(cx))
                        .ok();
                }
            }),
    )
    .separator()
    .item(PopupMenuItem::new(mode_label).on_click(move |_, _, cx| {
        view.update(cx, |v, cx| v.set_diff_mode(next_mode, cx)).ok();
    }))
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

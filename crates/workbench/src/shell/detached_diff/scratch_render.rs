use githunk_core::JsonErrorLocation;
use githunk_diff::{DiffMode, NativeDiff};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Editor;
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::model::{CompareLanguage, ScratchViewState};
use super::scratch_window::ScratchCompareWindowView;

impl ScratchCompareWindowView {
    pub(super) fn render_scratch_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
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
            .child(toolbar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .relative()
                    .flex()
                    .child(body),
            )
            .into_any_element()
    }

    fn render_scratch_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let session = self.active_session();
        let is_diff = session.view_state == ScratchViewState::Diff;
        let format_json = session.options.format_json;
        let sort_keys = session.options.sort_json_keys;
        let ignore_ws = session.options.ignore_whitespace;
        let current_lang = session.language;
        let lang_label = current_lang.label();
        let is_split = self.diff_mode == DiffMode::Split;
        let full_context = self.full_context;
        let added = session.added;
        let removed = session.removed;
        let has_patch = !session.diff_patch.is_empty();
        let json_transformed = format_json || sort_keys;
        let can_copy_patch = self.can_copy_scratch_patch();
        let patch_for_copy = session.diff_patch.clone();

        let (hunk_count, active_hunk_idx) = if is_diff {
            let state = self.diff_state.read(cx);
            (state.hunk_count(), state.active_hunk_index())
        } else {
            (0, None)
        };

        let swap_label = t!("compare.swap").to_string();
        let copy_label = if json_transformed {
            t!("compare.copy_patch_disabled_json").to_string()
        } else {
            t!("diff.copy_patch").to_string()
        };
        let prev_change_label = t!("compare.prev_change").to_string();
        let next_change_label = t!("compare.next_change").to_string();
        let split_label = t!("diff.split").to_string();
        let unified_label = t!("diff.unified").to_string();
        let full_context_label = t!("diff.full_context").to_string();
        let view_weak = cx.weak_entity();

        div()
            .id("scratch-compare-toolbar")
            .h_11()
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
                    .gap_2()
                    .child(
                        Button::new("scratch-lang-picker")
                            .label(format!("{}: {lang_label}", t!("compare.language")))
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
                            .when(format_json, |b| b.secondary().toggled(true))
                            .when(!format_json, |b| b.ghost())
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.toggle_scratch_format_json(cx);
                            })),
                    )
                    .child(
                        Button::new("scratch-sort-keys")
                            .label(t!("diff.json_sort_keys").to_string())
                            .when(sort_keys, |b| b.secondary().toggled(true))
                            .when(!sort_keys, |b| b.ghost())
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.toggle_scratch_sort_keys(cx);
                            })),
                    )
                    .child(
                        Button::new("scratch-ignore-ws")
                            .label(t!("diff.ignore_whitespace").to_string())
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
                    .when(is_diff && (added > 0 || removed > 0), |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_sm()
                                .child(div().text_color(colors.success).child(format!("+{added}")))
                                .child(
                                    div().text_color(colors.danger).child(format!("−{removed}")),
                                ),
                        )
                    })
                    .when(is_diff && hunk_count > 0, |el| {
                        let current_display = active_hunk_idx.map(|i| i + 1).unwrap_or(0);
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    Button::new("scratch-prev-hunk")
                                        .icon(Icon::new(AssetIconName::ArrowUp))
                                        .ghost()
                                        .tooltip(prev_change_label.clone())
                                        .accessibility_label(prev_change_label)
                                        .on_click(cx.listener(|view, _, _, cx| {
                                            view.step_scratch_hunk(false, cx);
                                        })),
                                )
                                .child(
                                    div()
                                        .px_1()
                                        .text_sm()
                                        .text_color(colors.muted_foreground)
                                        .child(format!("{current_display} / {hunk_count}")),
                                )
                                .child(
                                    Button::new("scratch-next-hunk")
                                        .icon(Icon::new(AssetIconName::ArrowDown))
                                        .ghost()
                                        .tooltip(next_change_label.clone())
                                        .accessibility_label(next_change_label)
                                        .on_click(cx.listener(|view, _, _, cx| {
                                            view.step_scratch_hunk(true, cx);
                                        })),
                                ),
                        )
                    })
                    .when(is_diff, |el| {
                        el.child(
                            Button::new("scratch-mode-split")
                                .icon(Icon::new(AssetIconName::Columns2))
                                .when(is_split, |b| b.secondary().toggled(true))
                                .when(!is_split, |b| b.ghost())
                                .tooltip(split_label.clone())
                                .accessibility_label(split_label)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.set_diff_mode(DiffMode::Split, cx);
                                })),
                        )
                        .child(
                            Button::new("scratch-mode-unified")
                                .icon(Icon::new(AssetIconName::Rows3))
                                .when(!is_split, |b| b.secondary().toggled(true))
                                .when(is_split, |b| b.ghost())
                                .tooltip(unified_label.clone())
                                .accessibility_label(unified_label)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.set_diff_mode(DiffMode::Unified, cx);
                                })),
                        )
                        .child(
                            Button::new("scratch-full-context")
                                .icon(Icon::new(AssetIconName::ChevronsUpDown))
                                .when(full_context, |b| b.secondary().toggled(true))
                                .when(!full_context, |b| b.ghost())
                                .tooltip(full_context_label.clone())
                                .accessibility_label(full_context_label)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.toggle_full_context(cx);
                                })),
                        )
                        .when(has_patch, |el| {
                            el.child(
                                Button::new("scratch-copy-patch")
                                    .icon(Icon::new(AssetIconName::Copy))
                                    .ghost()
                                    .disabled(!can_copy_patch)
                                    .tooltip(copy_label.clone())
                                    .accessibility_label(copy_label)
                                    .on_click(move |_, _, cx| {
                                        if can_copy_patch {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                patch_for_copy.as_ref().clone(),
                                            ));
                                        }
                                    }),
                            )
                        })
                    }),
            )
            .into_any_element()
    }

    fn render_scratch_pane_header(
        &self,
        is_left: bool,
        id_prefix: &'static str,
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
            .id(format!("{id_prefix}-header-{side_key}"))
            .h_9()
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
                            .text_sm()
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
                            Button::new(format!("{id_prefix}-open-{side_key}"))
                                .icon(Icon::new(AssetIconName::FolderOpen))
                                .ghost()
                                .small()
                                .tooltip(open_label.clone())
                                .accessibility_label(open_label)
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.pick_file_for_side(is_left, window, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new(format!("{id_prefix}-paste-{side_key}"))
                            .icon(Icon::new(AssetIconName::Clipboard))
                            .ghost()
                            .small()
                            .tooltip(paste_label.clone())
                            .accessibility_label(paste_label)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.paste_scratch_side(is_left, window, cx);
                            })),
                    )
                    .child(
                        Button::new(format!("{id_prefix}-copy-{side_key}"))
                            .icon(Icon::new(AssetIconName::Copy))
                            .ghost()
                            .small()
                            .disabled(!has_text)
                            .tooltip(copy_all_label.clone())
                            .accessibility_label(copy_all_label)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.copy_scratch_side(is_left, cx);
                            })),
                    )
                    .when(!cfg!(target_family = "wasm"), |el| {
                        el.child(
                            Button::new(format!("{id_prefix}-save-{side_key}"))
                                .icon(Icon::new(AssetIconName::Save))
                                .ghost()
                                .small()
                                .disabled(!has_text)
                                .tooltip(save_label.clone())
                                .accessibility_label(save_label)
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.save_scratch_side(is_left, window, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new(format!("{id_prefix}-clear-{side_key}"))
                            .icon(Icon::new(AssetIconName::Trash))
                            .ghost()
                            .small()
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

    fn render_scratch_edit_body(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let session = self.active_session();
        let left_pane = self.render_scratch_editor_pane(
            true,
            &session.left_label,
            !session.left_text.is_empty(),
            session.left_json_error.clone(),
            &self.left_editor,
            cx,
        );
        let right_pane = self.render_scratch_editor_pane(
            false,
            &session.right_label,
            !session.right_text.is_empty(),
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
        has_text: bool,
        json_err: Option<JsonErrorLocation>,
        editor: &Entity<gpui_kit::component::input::EditorState>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side_key = if is_left { "left" } else { "right" };
        let header =
            self.render_scratch_pane_header(is_left, "scratch-edit", label, has_text, json_err, cx);

        div()
            .id(format!("scratch-pane-{side_key}"))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .flex()
            .flex_col()
            .on_drop::<ExternalPaths>(cx.listener(
                move |view, paths: &ExternalPaths, window, cx| {
                    view.handle_dropped_paths(paths, is_left, window, cx);
                },
            ))
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(Editor::new(editor).appearance(false).h_full().w_full()),
            )
            .into_any_element()
    }

    fn render_scratch_diff_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let (
            left_has_text,
            right_has_text,
            identical,
            left_label,
            right_label,
            left_err,
            right_err,
        ) = {
            let session = self.active_session();
            (
                !session.left_text.is_empty(),
                !session.right_text.is_empty(),
                session.identical,
                session.left_label.clone(),
                session.right_label.clone(),
                session.left_json_error.clone(),
                session.right_json_error.clone(),
            )
        };
        let has_any_text = left_has_text || right_has_text;

        let diff_pane_headers = div()
            .id("scratch-diff-pane-headers")
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_row()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.render_scratch_pane_header(
                        true,
                        "scratch-diff",
                        &left_label,
                        left_has_text,
                        left_err,
                        cx,
                    )),
            )
            .child(div().w(px(1.0)).h_9().bg(colors.border))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.render_scratch_pane_header(
                        false,
                        "scratch-diff",
                        &right_label,
                        right_has_text,
                        right_err,
                        cx,
                    )),
            );

        let content: AnyElement = if !has_any_text {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .text_sm()
                .text_color(colors.muted_foreground)
                .child(t!("compare.drop_or_paste_hint").to_string())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("scratch-empty-paste-left")
                                .icon(Icon::new(AssetIconName::Clipboard))
                                .label(t!("compare.paste").to_string())
                                .secondary()
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.paste_scratch_side(true, window, cx);
                                })),
                        )
                        .when(!cfg!(target_family = "wasm"), |el| {
                            el.child(
                                Button::new("scratch-empty-open-left")
                                    .icon(Icon::new(AssetIconName::FolderOpen))
                                    .label(t!("compare.open_file").to_string())
                                    .secondary()
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.pick_file_for_side(true, window, cx);
                                    })),
                            )
                        })
                        .child(
                            Button::new("scratch-empty-edit")
                                .label(t!("compare.edit_mode").to_string())
                                .ghost()
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.set_scratch_view_state(ScratchViewState::Edit, window, cx);
                                })),
                        ),
                )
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
                .children(search_bar)
                .into_any_element()
        };

        div()
            .id("scratch-diff-body")
            .size_full()
            .flex()
            .flex_col()
            .on_drop::<ExternalPaths>(cx.listener(|view, paths: &ExternalPaths, window, cx| {
                view.handle_dropped_paths(paths, true, window, cx);
            }))
            .child(diff_pane_headers)
            .child(content)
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
    let (can_copy_patch, patch, mode, full_context, format_json, sort_keys) = {
        let v = entity.read(cx);
        let s = v.active_session();
        (
            v.can_copy_scratch_patch(),
            s.diff_patch.as_ref().clone(),
            v.diff_mode,
            v.full_context,
            s.options.format_json,
            s.options.sort_json_keys,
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
        PopupMenuItem::new(t!("diff.json_format").to_string())
            .checked(format_json)
            .on_click({
                let view = view.clone();
                move |_, _, cx| {
                    view.update(cx, |v, cx| v.toggle_scratch_format_json(cx))
                        .ok();
                }
            }),
    )
    .item(
        PopupMenuItem::new(t!("diff.json_sort_keys").to_string())
            .checked(sort_keys)
            .on_click({
                let view = view.clone();
                move |_, _, cx| {
                    view.update(cx, |v, cx| v.toggle_scratch_sort_keys(cx)).ok();
                }
            }),
    )
    .separator()
    .item(PopupMenuItem::new(mode_label).on_click({
        let view = view.clone();
        move |_, _, cx| {
            view.update(cx, |v, cx| v.set_diff_mode(next_mode, cx)).ok();
        }
    }))
    .item(
        PopupMenuItem::new(t!("diff.full_context").to_string())
            .checked(full_context)
            .on_click(move |_, _, cx| {
                view.update(cx, |v, cx| v.toggle_full_context(cx)).ok();
            }),
    )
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

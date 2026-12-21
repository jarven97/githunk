use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::DiffMode;
use gpui_kit::component::{Disableable, Icon, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, div};

use super::DiffViewFlags;
use super::types::{DiffViewerCallbacks, DiffViewerProps};

pub(super) fn render_diff_header(
    props: &DiffViewerProps,
    callbacks: &DiffViewerCallbacks,
    flags: &DiffViewFlags,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    let selected_path = &props.selected_path;
    let old_path = &props.old_path;
    let has_diff = props.has_diff;
    let is_worktree = props.is_worktree;
    let has_change = props.has_change;
    let change_is_staged = props.change_is_staged;
    let added = props.added;
    let removed = props.removed;
    let diff_state = &props.diff_state;
    let busy = props.busy;
    let staging_selected = props.staging_selected;
    let patch = &props.patch;
    let markdown_preview_active = props.markdown_preview_active;
    let full_context = props.full_context;
    let inline_mode = props.inline_mode;
    let search_open = props.search_open;
    let selected_range = &props.selected_range;
    let blame = &props.blame;
    let file_history = &props.file_history;
    let mode = flags.mode;
    let has_markdown = flags.has_markdown;
    let has_image = flags.has_image;
    let showing_structured_conflict = flags.showing_structured_conflict;
    let showing_text_diff = flags.showing_text_diff;
    let showing_blame_view = flags.showing_blame_view;

    let path_label = selected_path
        .as_ref()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| crate::t!("diff.no_file_selected").to_string());
    let action_id = selected_path
        .as_ref()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    let renamed_from = old_path
        .as_ref()
        .filter(|old| selected_path.as_deref() != Some(old.as_path()));

    div()
        .h_11()
        .flex_shrink_0()
        .px_3()
        .flex()
        .items_center()
        .gap_2()
        .border_b_1()
        .border_color(colors.border)
        .bg(colors.sidebar)
        .child(
            if let (Some(old), Some(new)) = (renamed_from, selected_path.as_ref()) {
                let old_display = old.display().to_string();
                let new_display = new.display().to_string();
                let full_rename = format!("{old_display} → {new_display}");
                div()
                    .id("diff-header-rename-path")
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .hoverable_tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(full_rename.clone())
                            .build(window, cx)
                    })
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(colors.muted_foreground)
                            .child(old_display),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(colors.muted_foreground)
                            .child("→"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .child(new_display),
                    )
                    .into_any_element()
            } else {
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .child(path_label)
                    .into_any_element()
            },
        )
        .when(has_diff && has_image, |toolbar| {
            toolbar.child(
                Button::new("diff-image-visual")
                    .label(crate::t!("diff.visual").to_string())
                    .secondary()
                    .toggled(true),
            )
        })
        .when(has_diff && has_markdown, |toolbar| {
            let on_toggle_md = callbacks.on_toggle_markdown_preview.clone();
            toolbar.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new("diff-markdown-diff")
                            .label(crate::t!("diff.diff").to_string())
                            .when(!markdown_preview_active, |b| b.secondary())
                            .when(markdown_preview_active, |b| b.ghost())
                            .toggled(!markdown_preview_active)
                            .on_click({
                                let on_toggle = on_toggle_md.clone();
                                move |event, window, cx| {
                                    if markdown_preview_active {
                                        on_toggle(event, window, cx);
                                    }
                                }
                            }),
                    )
                    .child(
                        Button::new("diff-markdown-preview")
                            .label(crate::t!("diff.preview").to_string())
                            .when(markdown_preview_active, |b| b.secondary())
                            .when(!markdown_preview_active, |b| b.ghost())
                            .toggled(markdown_preview_active)
                            .debug_selector(|| "diff-markdown-preview-btn".into())
                            .on_click(move |event, window, cx| {
                                if !markdown_preview_active {
                                    on_toggle_md(event, window, cx);
                                }
                            }),
                    ),
            )
        })
        .when(has_diff, |toolbar| {
            let on_set_mode_split = callbacks.on_set_mode.clone();
            let on_set_mode_unified = callbacks.on_set_mode.clone();
            let on_toggle_full_context = callbacks.on_toggle_full_context.clone();
            let on_set_inline_mode = callbacks.on_set_inline_mode.clone();
            let on_toggle_search = callbacks.on_toggle_search.clone();
            let on_toggle_search_conflict = callbacks.on_toggle_search.clone();
            let on_copy_patch = callbacks.on_copy_patch.clone();
            toolbar
                .when(!has_image, |toolbar| {
                    toolbar.child(
                        div()
                            .flex()
                            .gap_2()
                            .child(div().text_color(colors.success).child(format!("+{added}")))
                            .child(div().text_color(colors.danger).child(format!("−{removed}"))),
                    )
                })
                .when(showing_structured_conflict, |toolbar| {
                    toolbar.child(
                        Button::new("diff-toggle-search")
                            .icon(Icon::new(AssetIconName::Search))
                            .when(search_open, |b| b.secondary())
                            .when(!search_open, |b| b.ghost())
                            .toggled(search_open)
                            .tooltip(crate::t!("diff.search").to_string())
                            .accessibility_label(crate::t!("diff.search").to_string())
                            .debug_selector(|| "diff-toggle-search".into())
                            .on_click(move |event, window, cx| {
                                on_toggle_search_conflict(event, window, cx);
                            }),
                    )
                })
                .when(showing_text_diff, |toolbar| {
                    let blame_toggle = blame.as_ref().map(|b| (b.enabled, b.on_toggle.clone()));
                    let history_toggle =
                        file_history.as_ref().map(|h| (h.open, h.on_toggle.clone()));
                    let selection_history = (!showing_blame_view)
                        .then(|| {
                            selected_range
                                .clone()
                                .or_else(|| diff_state.read(cx).selected_lines())
                        })
                        .flatten()
                        .and_then(|range| {
                            let lo = range.start().min(range.end());
                            let hi = range.start().max(range.end());
                            file_history
                                .as_ref()
                                .map(|h| (lo, hi, h.on_open_selection.clone()))
                        });
                    toolbar
                        .when_some(selection_history, |toolbar, (lo, hi, on_open_selection)| {
                            toolbar.child(
                                Button::new("diff-selection-history")
                                    .label(
                                        crate::t!("history.selection_button", start = lo, end = hi)
                                            .to_string(),
                                    )
                                    .ghost()
                                    .compact()
                                    .debug_selector(|| "diff-selection-history".into())
                                    .on_click(move |_, window, cx| {
                                        on_open_selection(lo, hi, window, cx);
                                    }),
                            )
                        })
                        .when_some(
                            history_toggle,
                            |toolbar, (history_open, on_toggle_history)| {
                                toolbar.child(
                                    Button::new("diff-toggle-history")
                                        .label(crate::t!("history.toggle").to_string())
                                        .when(history_open, |b| b.secondary())
                                        .when(!history_open, |b| b.ghost())
                                        .toggled(history_open)
                                        .tooltip(crate::t!("history.tooltip").to_string())
                                        .accessibility_label(
                                            crate::t!("history.tooltip").to_string(),
                                        )
                                        .debug_selector(|| "diff-toggle-history".into())
                                        .on_click(move |event, window, cx| {
                                            on_toggle_history(event, window, cx);
                                        }),
                                )
                            },
                        )
                        .when_some(blame_toggle, |toolbar, (blame_enabled, on_toggle_blame)| {
                            toolbar.child(
                                Button::new("diff-toggle-blame")
                                    .label(crate::t!("blame.toggle").to_string())
                                    .when(blame_enabled, |b| b.secondary())
                                    .when(!blame_enabled, |b| b.ghost())
                                    .toggled(blame_enabled)
                                    .tooltip(crate::t!("blame.tooltip").to_string())
                                    .accessibility_label(crate::t!("blame.tooltip").to_string())
                                    .debug_selector(|| "diff-toggle-blame".into())
                                    .on_click(move |event, window, cx| {
                                        on_toggle_blame(event, window, cx);
                                    }),
                            )
                        })
                        .child(
                            Button::new("diff-toggle-search")
                                .icon(Icon::new(AssetIconName::Search))
                                .when(search_open, |b| b.secondary())
                                .when(!search_open, |b| b.ghost())
                                .toggled(search_open)
                                .tooltip(crate::t!("diff.search").to_string())
                                .accessibility_label(crate::t!("diff.search").to_string())
                                .debug_selector(|| "diff-toggle-search".into())
                                .on_click(move |event, window, cx| {
                                    on_toggle_search(event, window, cx);
                                }),
                        )
                        .when(!showing_blame_view, |toolbar| {
                            toolbar
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            Button::new("diff-previous-change")
                                                .icon(Icon::new(AssetIconName::ArrowUp))
                                                .ghost()
                                                .tooltip(
                                                    crate::t!("diff.previous_change").to_string(),
                                                )
                                                .accessibility_label(
                                                    crate::t!("diff.previous_change").to_string(),
                                                )
                                                .debug_selector(|| "diff-previous-change".into())
                                                .on_click({
                                                    let state = diff_state.clone();
                                                    move |_: &ClickEvent, _, cx| {
                                                        state.update(cx, |state, cx| {
                                                            state.previous_change(cx)
                                                        });
                                                    }
                                                }),
                                        )
                                        .child(
                                            Button::new("diff-next-change")
                                                .icon(Icon::new(AssetIconName::ArrowDown))
                                                .ghost()
                                                .tooltip(crate::t!("diff.next_change").to_string())
                                                .accessibility_label(
                                                    crate::t!("diff.next_change").to_string(),
                                                )
                                                .debug_selector(|| "diff-next-change".into())
                                                .on_click({
                                                    let state = diff_state.clone();
                                                    move |_: &ClickEvent, _, cx| {
                                                        state.update(cx, |state, cx| {
                                                            state.next_change(cx)
                                                        });
                                                    }
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            Button::new("diff-toggle-context")
                                                .icon(Icon::new(AssetIconName::ChevronsUpDown))
                                                .when(full_context, |b| b.secondary())
                                                .when(!full_context, |b| b.ghost())
                                                .toggled(full_context)
                                                .tooltip(if full_context {
                                                    crate::t!("diff.collapse_context").to_string()
                                                } else {
                                                    crate::t!("diff.expand_context").to_string()
                                                })
                                                .debug_selector(|| "diff-toggle-context".into())
                                                .on_click({
                                                    let state = diff_state.clone();
                                                    move |_: &ClickEvent, window, cx| {
                                                        on_toggle_full_context(
                                                            state.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    }
                                                }),
                                        )
                                        .child({
                                            use crate::settings::DiffInlineMode;
                                            let on_words = on_set_inline_mode.clone();
                                            let on_chars = on_set_inline_mode.clone();
                                            let on_lines = on_set_inline_mode.clone();
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_0p5()
                                                .child(
                                                    Button::new("diff-inline-words")
                                                        .label("W")
                                                        .when(
                                                            inline_mode == DiffInlineMode::Words,
                                                            |b| b.secondary(),
                                                        )
                                                        .when(
                                                            inline_mode != DiffInlineMode::Words,
                                                            |b| b.ghost(),
                                                        )
                                                        .toggled(
                                                            inline_mode == DiffInlineMode::Words,
                                                        )
                                                        .tooltip(
                                                            crate::t!("diff.inline_word")
                                                                .to_string(),
                                                        )
                                                        .debug_selector(|| {
                                                            "diff-inline-words".into()
                                                        })
                                                        .on_click({
                                                            let state = diff_state.clone();
                                                            move |_: &ClickEvent, window, cx| {
                                                                on_words(
                                                                    state.clone(),
                                                                    DiffInlineMode::Words,
                                                                    window,
                                                                    cx,
                                                                );
                                                            }
                                                        }),
                                                )
                                                .child(
                                                    Button::new("diff-inline-chars")
                                                        .label("Aa")
                                                        .when(
                                                            inline_mode
                                                                == DiffInlineMode::Characters,
                                                            |b| b.secondary(),
                                                        )
                                                        .when(
                                                            inline_mode
                                                                != DiffInlineMode::Characters,
                                                            |b| b.ghost(),
                                                        )
                                                        .toggled(
                                                            inline_mode
                                                                == DiffInlineMode::Characters,
                                                        )
                                                        .tooltip(
                                                            crate::t!("diff.inline_char")
                                                                .to_string(),
                                                        )
                                                        .debug_selector(|| {
                                                            "diff-inline-chars".into()
                                                        })
                                                        .on_click({
                                                            let state = diff_state.clone();
                                                            move |_: &ClickEvent, window, cx| {
                                                                on_chars(
                                                                    state.clone(),
                                                                    DiffInlineMode::Characters,
                                                                    window,
                                                                    cx,
                                                                );
                                                            }
                                                        }),
                                                )
                                                .child(
                                                    Button::new("diff-inline-lines")
                                                        .label("≡")
                                                        .when(
                                                            inline_mode
                                                                == DiffInlineMode::WholeLines,
                                                            |b| b.secondary(),
                                                        )
                                                        .when(
                                                            inline_mode
                                                                != DiffInlineMode::WholeLines,
                                                            |b| b.ghost(),
                                                        )
                                                        .toggled(
                                                            inline_mode
                                                                == DiffInlineMode::WholeLines,
                                                        )
                                                        .tooltip(
                                                            crate::t!("diff.inline_lines")
                                                                .to_string(),
                                                        )
                                                        .debug_selector(|| {
                                                            "diff-inline-lines".into()
                                                        })
                                                        .on_click({
                                                            let state = diff_state.clone();
                                                            move |_: &ClickEvent, window, cx| {
                                                                on_lines(
                                                                    state.clone(),
                                                                    DiffInlineMode::WholeLines,
                                                                    window,
                                                                    cx,
                                                                );
                                                            }
                                                        }),
                                                )
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            Button::new("diff-mode-split")
                                                .icon(Icon::new(AssetIconName::Columns2))
                                                .when(mode == DiffMode::Split, |button| {
                                                    button.secondary()
                                                })
                                                .when(mode != DiffMode::Split, |button| {
                                                    button.ghost()
                                                })
                                                .toggled(mode == DiffMode::Split)
                                                .tooltip(crate::t!("diff.mode_split").to_string())
                                                .accessibility_label(
                                                    crate::t!("diff.mode_split").to_string(),
                                                )
                                                .debug_selector(|| "diff-mode-split".into())
                                                .on_click({
                                                    let state = diff_state.clone();
                                                    move |_: &ClickEvent, window, cx| {
                                                        on_set_mode_split(
                                                            state.clone(),
                                                            DiffMode::Split,
                                                            window,
                                                            cx,
                                                        );
                                                    }
                                                }),
                                        )
                                        .child(
                                            Button::new("diff-mode-unified")
                                                .icon(Icon::new(AssetIconName::Rows3))
                                                .when(mode == DiffMode::Unified, |button| {
                                                    button.secondary()
                                                })
                                                .when(mode != DiffMode::Unified, |button| {
                                                    button.ghost()
                                                })
                                                .toggled(mode == DiffMode::Unified)
                                                .tooltip(crate::t!("diff.mode_unified").to_string())
                                                .accessibility_label(
                                                    crate::t!("diff.mode_unified").to_string(),
                                                )
                                                .debug_selector(|| "diff-mode-unified".into())
                                                .on_click({
                                                    let state = diff_state.clone();
                                                    move |_: &ClickEvent, window, cx| {
                                                        on_set_mode_unified(
                                                            state.clone(),
                                                            DiffMode::Unified,
                                                            window,
                                                            cx,
                                                        );
                                                    }
                                                }),
                                        ),
                                )
                        })
                })
                .when_some(
                    (!has_image).then(|| patch.clone()).flatten(),
                    |toolbar, patch| {
                        toolbar.child(
                            Button::new("diff-copy-patch")
                                .icon(Icon::new(AssetIconName::Copy))
                                .ghost()
                                .tooltip(crate::t!("diff.copy_patch").to_string())
                                .accessibility_label(crate::t!("diff.copy_patch").to_string())
                                .debug_selector(|| "diff-copy-patch".into())
                                .on_click(move |_: &ClickEvent, window, cx| {
                                    on_copy_patch(patch.as_ref().clone(), window, cx);
                                }),
                        )
                    },
                )
        })
        .when(
            is_worktree && selected_path.is_some() && has_change,
            |toolbar| {
                let on_stage_selected = callbacks.on_stage_selected.clone();
                toolbar.child(
                    Button::new(format!("stage:{action_id}"))
                        .label(if change_is_staged {
                            crate::t!("diff.unstage").to_string()
                        } else {
                            crate::t!("diff.stage").to_string()
                        })
                        .primary()
                        .loading(staging_selected)
                        .disabled(busy || !has_change)
                        .on_click(move |event, window, cx| on_stage_selected(event, window, cx)),
                )
            },
        )
        .child(
            Button::new("diff-close")
                .icon(Icon::new(AssetIconName::X))
                .ghost()
                .tooltip(crate::t!("diff.close").to_string())
                .accessibility_label(crate::t!("diff.close").to_string())
                .debug_selector(|| "diff-close".into())
                .on_click({
                    let on_close = callbacks.on_close.clone();
                    move |event, window, cx| on_close(event, window, cx)
                }),
        )
        .into_any_element()
}

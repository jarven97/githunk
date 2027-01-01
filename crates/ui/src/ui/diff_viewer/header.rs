use std::rc::Rc;

use githunk_core::TextEncoding;
use githunk_diff::{DiffInlineUnit, DiffToolbarCallbacks, DiffToolbarProps, render_diff_toolbar};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Disableable, Sizable as _, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, Window, div};

pub(crate) type OnSelectEncoding = Rc<dyn Fn(TextEncoding, &mut Window, &mut App)>;

/// Renders a compact toolbar button with a popup menu for switching file text
/// encoding (Auto Detect, UTF-8, UTF-16, GB18030/GBK, Big5, Shift_JIS, etc.).
pub(crate) fn render_encoding_picker_button(
    id: &'static str,
    current: TextEncoding,
    on_select: OnSelectEncoding,
) -> AnyElement {
    let tooltip = crate::t!("diff.encoding_tooltip").to_string();
    let auto_label = crate::t!("diff.encoding_auto").to_string();
    Button::new(id)
        .label(current.short_label())
        .small()
        .ghost()
        .tooltip(tooltip.clone())
        .accessibility_label(tooltip)
        .debug_selector(move || id.into())
        .dropdown_menu(move |mut menu, _, _| {
            let on_auto = on_select.clone();
            menu = menu
                .item(
                    PopupMenuItem::new(auto_label.clone()).on_click(move |_, w, cx| {
                        on_auto(TextEncoding::Auto, w, cx);
                    }),
                )
                .separator();
            for &enc in TextEncoding::ALL_EXPLICIT {
                let cb = on_select.clone();
                menu = menu.item(
                    PopupMenuItem::new(enc.display_label())
                        .checked(enc == current)
                        .on_click(move |_, w, cx| {
                            cb(enc, w, cx);
                        }),
                );
            }
            menu
        })
        .into_any_element()
}

use super::DiffViewFlags;
use super::types::{DiffViewerCallbacks, DiffViewerProps};

pub(super) fn render_diff_header(
    props: &DiffViewerProps,
    callbacks: &DiffViewerCallbacks,
    flags: &DiffViewFlags,
    toolbar_extras: Vec<AnyElement>,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    let selected_path = &props.selected_path;
    let old_path = &props.old_path;
    let has_diff = props.has_diff;
    let is_working_tree = props.is_working_tree;
    let has_change = props.has_change;
    let change_is_staged = props.change_is_staged;
    let added = props.added;
    let removed = props.removed;
    let diff_state = &props.diff_state;
    let busy = props.busy;
    let staging_selected = props.staging_selected;
    let patch = &props.patch;
    let has_custom_renderer = props.custom_renderer_view.is_some();
    let custom_supports_toggle = props.custom_renderer_supports_source_toggle;
    let custom_active = props.custom_renderer_active;
    let is_visual_only = has_custom_renderer && !custom_supports_toggle;
    let full_context = props.full_context;
    let inline_mode = props.inline_mode;
    let selected_range = &props.selected_range;
    let blame = &props.blame;
    let file_history = &props.file_history;
    let mode = flags.mode;
    let showing_text_diff = flags.showing_text_diff;
    let showing_blame_view = flags.showing_blame_view;
    let is_multi_file = props.multi_file && props.multi_file_count > 1;

    let path_label = if is_multi_file {
        crate::t!("diff.all_files_count", count = props.multi_file_count).to_string()
    } else {
        selected_path
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| crate::t!("diff.no_file_selected").to_string())
    };
    let action_id = selected_path
        .as_ref()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    let renamed_from = (!is_multi_file)
        .then(|| {
            old_path
                .as_ref()
                .filter(|old| selected_path.as_deref() != Some(old.as_path()))
        })
        .flatten();

    let title_el: AnyElement = if let (Some(old), Some(new)) =
        (renamed_from, selected_path.as_ref())
    {
        let old_display = old.display().to_string();
        let new_display = new.display().to_string();
        let full_rename = format!("{old_display} → {new_display}");
        div()
            .id("diff-header-rename-path")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap_1p5()
            .text_sm()
            .hoverable_tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(full_rename.clone()).build(window, cx)
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .line_height(gpui_kit::relative(1.0))
                    .text_color(colors.muted_foreground)
                    .child(old_display),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .line_height(gpui_kit::relative(1.0))
                    .text_color(colors.muted_foreground)
                    .child("→"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .line_height(gpui_kit::relative(1.0))
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .child(new_display),
            )
            .into_any_element()
    } else {
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .text_sm()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .line_height(gpui_kit::relative(1.0))
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .child(path_label),
            )
            .into_any_element()
    };

    let mut leading = vec![title_el];
    let mut extra_controls = Vec::new();
    let mut trailing = Vec::new();

    if has_diff && has_custom_renderer && !is_multi_file && !flags.is_conflict_view {
        if !custom_supports_toggle {
            let label = props
                .custom_renderer_label
                .clone()
                .unwrap_or_else(|| crate::t!("diff.visual").to_string().into());
            extra_controls.push(
                Button::new("diff-image-visual")
                    .label(label)
                    .secondary()
                    .toggled(true)
                    .into_any_element(),
            );
        } else {
            let label = props
                .custom_renderer_label
                .clone()
                .unwrap_or_else(|| crate::t!("diff.preview").to_string().into());
            let on_toggle_md = callbacks.on_toggle_markdown_preview.clone();
            extra_controls.push(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new("diff-markdown-diff")
                            .label(crate::t!("diff.diff").to_string())
                            .when(!custom_active, |b| b.secondary())
                            .when(custom_active, |b| b.ghost())
                            .toggled(!custom_active)
                            .on_click({
                                let on_toggle = on_toggle_md.clone();
                                move |event, window, cx| {
                                    if custom_active {
                                        on_toggle(event, window, cx);
                                    }
                                }
                            }),
                    )
                    .child(
                        Button::new("diff-markdown-preview")
                            .label(label)
                            .when(custom_active, |b| b.secondary())
                            .when(!custom_active, |b| b.ghost())
                            .toggled(custom_active)
                            .debug_selector(|| "diff-markdown-preview-btn".into())
                            .on_click(move |event, window, cx| {
                                if !custom_active {
                                    on_toggle_md(event, window, cx);
                                }
                            }),
                    )
                    .into_any_element(),
            );
        }
    }
    if has_diff && !is_multi_file && !flags.is_conflict_view {
        extra_controls.extend(toolbar_extras);
    }

    if has_diff && (!is_visual_only || is_multi_file) {
        leading.push(
            div()
                .h_full()
                .flex()
                .items_center()
                .gap_2()
                .text_sm()
                .child(
                    div()
                        .line_height(gpui_kit::relative(1.0))
                        .text_color(colors.success)
                        .child(format!("+{added}")),
                )
                .child(
                    div()
                        .line_height(gpui_kit::relative(1.0))
                        .text_color(colors.danger)
                        .child(format!("−{removed}")),
                )
                .into_any_element(),
        );
    }

    if has_diff && showing_text_diff && !is_multi_file {
        if !showing_blame_view
            && let Some(range) = selected_range
                .clone()
                .or_else(|| diff_state.read(cx).selected_lines())
            && let Some(h) = file_history.as_ref()
        {
            let lo = range.start().min(range.end());
            let hi = range.start().max(range.end());
            let on_open_selection = h.on_open_selection.clone();
            extra_controls.push(
                Button::new("diff-selection-history")
                    .label(crate::t!("history.selection_button", start = lo, end = hi).to_string())
                    .ghost()
                    .compact()
                    .debug_selector(|| "diff-selection-history".into())
                    .on_click(move |_, window, cx| {
                        on_open_selection(lo, hi, window, cx);
                    })
                    .into_any_element(),
            );
        }
        if let Some(h) = file_history.as_ref() {
            let history_open = h.open;
            let on_toggle_history = h.on_toggle.clone();
            extra_controls.push(
                Button::new("diff-toggle-history")
                    .label(crate::t!("history.toggle").to_string())
                    .when(history_open, |b| b.secondary())
                    .when(!history_open, |b| b.ghost())
                    .toggled(history_open)
                    .tooltip(crate::t!("history.tooltip").to_string())
                    .accessibility_label(crate::t!("history.tooltip").to_string())
                    .debug_selector(|| "diff-toggle-history".into())
                    .on_click(move |event, window, cx| {
                        on_toggle_history(event, window, cx);
                    })
                    .into_any_element(),
            );
        }
        if let Some(b) = blame.as_ref() {
            let blame_enabled = b.enabled;
            let on_toggle_blame = b.on_toggle.clone();
            extra_controls.push(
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
                    })
                    .into_any_element(),
            );
        }
    }

    if is_working_tree && selected_path.is_some() && has_change && !is_multi_file {
        let on_stage_selected = callbacks.on_stage_selected.clone();
        trailing.push(
            Button::new(format!("stage:{action_id}"))
                .label(if change_is_staged {
                    crate::t!("diff.unstage").to_string()
                } else {
                    crate::t!("diff.stage").to_string()
                })
                .primary()
                .loading(staging_selected)
                .disabled(busy || !has_change)
                .on_click(move |event, window, cx| on_stage_selected(event, window, cx))
                .into_any_element(),
        );
    }

    if has_diff
        && !is_multi_file
        && props.can_switch_encoding
        && let Some(encoding) = props.encoding
        && let Some(on_set_encoding) = callbacks.on_set_encoding.clone()
    {
        trailing.push(render_encoding_picker_button(
            "diff-encoding-picker",
            encoding,
            on_set_encoding,
        ));
    }

    if has_diff && let Some(on_pop_out) = callbacks.on_pop_out.clone() {
        let pop_out_label = crate::t!("diff.pop_out").to_string();
        trailing.push(
            Button::new("diff-pop-out")
                .icon(gpui_kit::component::Icon::new(
                    gpui_kit::assets::IconName::ExternalLink,
                ))
                .ghost()
                .tooltip(pop_out_label.clone())
                .accessibility_label(pop_out_label)
                .debug_selector(|| "diff-pop-out".into())
                .on_click(move |event, window, cx| on_pop_out(event, window, cx))
                .into_any_element(),
        );
    }

    let show_text_controls = has_diff && showing_text_diff && !showing_blame_view;
    let patch_for_copy = (has_diff && (!is_visual_only || is_multi_file))
        .then(|| patch.clone())
        .flatten();
    let mut toolbar_props = DiffToolbarProps::new(diff_state, mode);
    toolbar_props.inline_unit = inline_mode.to_inline_unit();
    toolbar_props.full_context = full_context;
    toolbar_props.multi_file = props.multi_file;
    toolbar_props.loading_progress = if has_diff {
        props.multi_file_loading.map(|(loaded, total)| {
            crate::t!(
                "diff.loading_multi_file_progress",
                loaded = loaded,
                total = total
            )
            .to_string()
            .into()
        })
    } else {
        None
    };
    toolbar_props.show_multi_file_toggle =
        (has_diff || props.multi_file) && props.can_toggle_multi_file;
    toolbar_props.show_search_toggle = false;
    toolbar_props.show_change_nav = show_text_controls;
    toolbar_props.show_context_toggle = show_text_controls;
    toolbar_props.show_inline_unit_toggle = show_text_controls;
    toolbar_props.show_mode_toggle = show_text_controls;
    toolbar_props.show_copy_patch = patch_for_copy.is_some();
    toolbar_props.show_close = true;
    toolbar_props.leading = leading;
    toolbar_props.extra_controls = extra_controls;
    toolbar_props.trailing = trailing;

    let on_set_mode = callbacks.on_set_mode.clone();
    let on_toggle_full_context = callbacks.on_toggle_full_context.clone();
    let on_set_inline_mode = callbacks.on_set_inline_mode.clone();
    let on_toggle_multi_file = callbacks.on_toggle_multi_file.clone();
    let on_copy_patch = callbacks.on_copy_patch.clone();
    let on_close = callbacks.on_close.clone();
    let state_mode = diff_state.clone();
    let state_ctx = diff_state.clone();
    let state_inline = diff_state.clone();

    render_diff_toolbar(
        toolbar_props,
        DiffToolbarCallbacks {
            on_set_mode: Some(Rc::new(move |next_mode, window, cx| {
                on_set_mode(state_mode.clone(), next_mode, window, cx);
            })),
            on_toggle_full_context: Some(Rc::new(move |window, cx| {
                on_toggle_full_context(state_ctx.clone(), window, cx);
            })),
            on_set_inline_unit: Some(Rc::new(move |unit, window, cx| {
                let next = match unit {
                    Some(DiffInlineUnit::Word) => crate::settings::DiffInlineMode::Words,
                    Some(DiffInlineUnit::Character) => crate::settings::DiffInlineMode::Characters,
                    None => crate::settings::DiffInlineMode::WholeLines,
                };
                on_set_inline_mode(state_inline.clone(), next, window, cx);
            })),
            on_toggle_search: None,
            on_toggle_multi_file: Some(Rc::new(move |event: &ClickEvent, window, cx| {
                on_toggle_multi_file(event, window, cx);
            })),
            on_copy_patch: patch_for_copy.map(|p| {
                Rc::new(move |window: &mut gpui_kit::Window, cx: &mut App| {
                    on_copy_patch(p.as_ref().clone(), window, cx);
                }) as Rc<dyn Fn(&mut gpui_kit::Window, &mut App)>
            }),
            on_close: Some(Rc::new(move |event: &ClickEvent, window, cx| {
                on_close(event, window, cx);
            })),
        },
        cx,
    )
}

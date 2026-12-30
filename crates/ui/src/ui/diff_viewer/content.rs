use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::{ActiveTheme, Icon, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, MouseButton, div};

use githunk_diff::NativeDiff;

use super::DiffViewFlags;
use super::blame::render_idea_blame_container;
use super::submodule::render_submodule_diff;
use super::types::{DiffViewerCallbacks, DiffViewerProps};

pub(super) fn render_diff_content(
    props: DiffViewerProps,
    callbacks: DiffViewerCallbacks,
    flags: &DiffViewFlags,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    let DiffViewerProps {
        selected_path,
        has_diff,
        error,
        diff_state,
        busy,
        multi_file_loading,
        submodule,
        submodule_exists,
        custom_renderer_view,
        span_highlights,
        decorations,
        search_overlays,
        annotations: annotation_layer,
        blame,
        mut conflict,
        ..
    } = props;
    let is_submodule_conflict = flags.is_submodule_conflict;
    let showing_structured_conflict = flags.showing_structured_conflict;
    let showing_custom_renderer = flags.showing_custom_renderer;
    let showing_blame_view = flags.showing_blame_view;

    let content: AnyElement = if let Some(sub) = submodule {
        render_submodule_diff(
            selected_path.as_deref(),
            &sub,
            submodule_exists,
            is_submodule_conflict,
            callbacks.on_enter_submodule.clone(),
            colors,
            cx.theme().mono_font_family.clone(),
        )
    } else if showing_custom_renderer && let Some(view) = custom_renderer_view {
        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .size_full()
            .flex()
            .child(view)
            .into_any_element()
    } else if showing_structured_conflict
        && let Some(layer) = conflict.as_mut()
        && let Some(model) = layer.model.as_ref()
    {
        let labels = githunk_diff::ConflictEditorLabels::default();
        githunk_diff::render_conflict_workspace(
            githunk_diff::ConflictWorkspaceProps {
                path: selected_path.as_deref(),
                mode: layer.mode,
                show_base: layer.show_base,
                inline_editing: layer.inline_editing,
                busy,
                model,
                result_textarea: &layer.result_textarea,
                cursor: layer.cursor,
                focus_handle: layer.focus_handle.as_ref(),
                current_scroll: &layer.current_scroll,
                incoming_scroll: &layer.incoming_scroll,
                span_highlights: &span_highlights,
                search_overlays,
                result_search_overlay: layer.result_search_overlay.take(),
                font_size: crate::types::current_code_diff_font_size(cx),
                ui_zoom: crate::types::current_ui_zoom(cx),
                labels: &labels,
                render_line_trailing: layer.render_line_trailing.clone(),
            },
            githunk_diff::ConflictWorkspaceCallbacks {
                on_toggle_side: layer.on_toggle_side.clone(),
                on_set_choice: layer.on_set_choice.clone(),
                on_sync_result_from_choices: layer.on_sync_result_from_choices.clone(),
                on_toggle_inline_editing: layer.on_toggle_inline_editing.clone(),
                on_click_line: layer.on_click_line.clone(),
                on_select_word: layer.on_select_word.clone(),
                on_line_context_menu: layer.on_line_context_menu.clone(),
                on_request_redraw: callbacks.on_request_redraw.clone(),
            },
            colors,
            cx,
        )
    } else if showing_blame_view && let Some(blame_layer) = blame.as_ref() {
        render_idea_blame_container(
            selected_path.as_deref(),
            blame_layer,
            annotation_layer.as_ref(),
            &span_highlights,
            &decorations,
            search_overlays,
            callbacks.on_request_redraw.clone(),
            colors,
            cx,
        )
    } else if has_diff {
        let on_text_hover = callbacks.on_text_hover.clone();
        let on_line_click = callbacks.on_line_click.clone();
        let on_set_split_ratio = callbacks.on_set_split_ratio.clone();
        let pointer = callbacks.pointer.clone();

        let diff_element = NativeDiff::new(&diff_state)
            .font_size(crate::types::current_code_diff_font_size(cx))
            .overlay(annotation_layer)
            .span_highlights(span_highlights)
            .decorations(decorations)
            .show_add_comment_gutter(false)
            .on_text_hover(Rc::new(move |pos, window, cx| {
                if let Some(pos) = pos {
                    on_text_hover(pos, window, cx);
                }
            }))
            .on_line_hover({
                let on_line_hover = pointer.on_line_hover.clone();
                let on_hover_exit = pointer.on_hover_exit.clone();
                Rc::new(move |pos, window, cx| {
                    if pos.is_some() {
                        on_line_hover(pos, window, cx);
                    } else {
                        on_hover_exit(window, cx);
                    }
                })
            })
            .on_line_click(Rc::new(move |pos, window, cx| {
                on_line_click(pos, window, cx);
            }))
            .on_split_ratio_change(Rc::new(move |ratio, committed, window, cx| {
                on_set_split_ratio(ratio, committed, window, cx);
            }));

        let on_hover_exit = pointer.on_hover_exit.clone();
        let on_mouse_down = pointer.on_mouse_down.clone();
        let on_mouse_up = pointer.on_mouse_up.clone();
        let on_mouse_up_out = pointer.on_mouse_up.clone();
        let on_context_menu = pointer.on_context_menu.clone();
        let surface = div()
            .id("diff-code-surface")
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .on_hover(move |hovered, window, cx| {
                if !*hovered {
                    on_hover_exit(window, cx);
                }
            })
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                on_mouse_down(event.modifiers.shift, window, cx);
            })
            .on_mouse_up(MouseButton::Left, move |_, window, cx| {
                on_mouse_up(true, window, cx);
            })
            .on_mouse_up_out(MouseButton::Left, move |_, window, cx| {
                on_mouse_up_out(false, window, cx);
            })
            .child(diff_element)
            .children(search_overlays);
        if let Some(build_menu) = on_context_menu {
            use gpui_kit::component::menu::ContextMenuExt as _;
            surface
                .context_menu(move |menu, window, cx| build_menu(menu, window, cx))
                .occlude(true)
                .into_any_element()
        } else {
            surface.into_any_element()
        }
    } else if selected_path.is_some()
        && let Some(error) = error
    {
        div()
            .debug_selector(|| "diff-error".into())
            .flex_1()
            .p_6()
            .text_sm()
            .text_color(colors.danger)
            .child(crate::t!("diff.load_failed", error = error).to_string())
            .into_any_element()
    } else if selected_path.is_some() {
        let loading_text = match multi_file_loading {
            Some((loaded, total)) => crate::t!(
                "diff.loading_multi_file_progress",
                loaded = loaded,
                total = total
            )
            .to_string(),
            None => crate::t!("diff.loading").to_string(),
        };
        div()
            .debug_selector(|| "diff-loading".into())
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .p_6()
            .text_sm()
            .text_color(colors.muted_foreground)
            .child(
                Icon::new(AssetIconName::Loader)
                    .size_4()
                    .text_color(colors.muted_foreground),
            )
            .child(loading_text)
            .into_any_element()
    } else {
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(colors.muted_foreground)
            .child(crate::t!("diff.select_file_hint").to_string())
            .into_any_element()
    };

    content
}

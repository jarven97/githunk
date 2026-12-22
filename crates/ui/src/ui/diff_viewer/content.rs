use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable, Icon, Sizable as _, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, MouseButton, div};

use crate::ui::image_viewer::render_image_diff_view;
use crate::ui::native_diff::{HunkActionRenderFn, NativeDiff};

use super::DiffViewFlags;
use super::blame::render_idea_blame_container;
use super::overview::{cached_parsed_single_file_patch, render_diff_overview_strip};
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
        is_worktree,
        has_change,
        change_is_staged,
        diff_state,
        busy,
        submodule,
        submodule_exists,
        image,
        markdown_preview,
        markdown_before,
        patch,
        overview_patch,
        span_highlights,
        decorations,
        search_overlays,
        image_view,
        annotations: annotation_layer,
        blame,
        conflict,
        ..
    } = props;
    let is_submodule_conflict = flags.is_submodule_conflict;
    let is_conflict_view = flags.is_conflict_view;
    let showing_structured_conflict = flags.showing_structured_conflict;
    let showing_markdown_preview = flags.showing_markdown_preview;
    let showing_image_visual = flags.showing_image_visual;
    let showing_blame_view = flags.showing_blame_view;

    let content: AnyElement = if let Some(sub) = submodule {
        render_submodule_diff(
            selected_path.as_deref(),
            &sub,
            submodule_exists,
            is_submodule_conflict,
            callbacks.on_enter_submodule.clone(),
            colors,
        )
    } else if showing_image_visual {
        if let Some(image_diff) = image {
            render_image_diff_view(&image_diff, &image_view, callbacks.image_view, colors)
        } else {
            div().into_any_element()
        }
    } else if showing_markdown_preview {
        render_markdown_preview_wrap(
            markdown_before.as_ref(),
            markdown_preview.as_ref(),
            callbacks.on_request_redraw.clone(),
            colors,
        )
    } else if showing_structured_conflict
        && let Some(layer) = conflict.as_ref()
        && let Some(model) = layer.model.as_ref()
    {
        crate::ui::render_conflict_workspace(
            crate::ui::ConflictWorkspaceProps {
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
            },
            crate::ui::ConflictWorkspaceCallbacks {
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
        let active_patch = overview_patch
            .as_deref()
            .or(patch.as_deref())
            .map(String::as_str);
        let overview_strip = active_patch
            .and_then(|source| render_diff_overview_strip(source, &diff_state, colors, cx));

        let mut diff_element = NativeDiff::new(&diff_state)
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

        if is_worktree
            && has_change
            && !is_conflict_view
            && let Some(patch_str) = patch.as_deref()
            && let Some(parsed) = cached_parsed_single_file_patch(patch_str)
        {
            let on_stage = callbacks.on_stage_patch.clone();
            let on_unstage = callbacks.on_unstage_patch.clone();
            let on_discard = callbacks.on_discard_patch.clone();
            let renderer: HunkActionRenderFn = Rc::new(move |_file_ix, hunk_ix, _window, _cx| {
                if hunk_ix >= parsed.hunks.len() {
                    return None;
                }
                let row = div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .flex_shrink_0()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
                if change_is_staged {
                    let hunk_patch = githunk_core::build_hunk_patch(&parsed, hunk_ix)?;
                    let cb = on_unstage.clone();
                    Some(
                        row.child(
                            Button::new(ElementId::Name(format!("nd-unstage-h-{hunk_ix}").into()))
                                .label(crate::t!("diff.unstage_hunk").to_string())
                                .ghost()
                                .xsmall()
                                .disabled(busy)
                                .on_click(move |_, window, cx| {
                                    cb(hunk_patch.clone(), window, cx);
                                }),
                        )
                        .into_any_element(),
                    )
                } else {
                    let stage_patch = githunk_core::build_hunk_patch(&parsed, hunk_ix)?;
                    let discard_patch = stage_patch.clone();
                    let cb_stage = on_stage.clone();
                    let cb_discard = on_discard.clone();
                    Some(
                        row.child(
                            Button::new(ElementId::Name(format!("nd-discard-h-{hunk_ix}").into()))
                                .label(crate::t!("diff.discard_hunk").to_string())
                                .ghost()
                                .xsmall()
                                .disabled(busy)
                                .on_click(move |_, window, cx| {
                                    cb_discard(discard_patch.clone(), window, cx);
                                }),
                        )
                        .child(
                            Button::new(ElementId::Name(format!("nd-stage-h-{hunk_ix}").into()))
                                .label(crate::t!("diff.stage_hunk").to_string())
                                .ghost()
                                .xsmall()
                                .disabled(busy)
                                .on_click(move |_, window, cx| {
                                    cb_stage(stage_patch.clone(), window, cx);
                                }),
                        )
                        .into_any_element(),
                    )
                }
            });
            diff_element = diff_element.render_hunk_actions(renderer);
        }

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
            .children(overview_strip)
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
            .child(crate::t!("diff.loading").to_string())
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

fn render_markdown_preview_wrap(
    before: Option<&std::sync::Arc<String>>,
    after: Option<&std::sync::Arc<String>>,
    on_request_redraw: Option<super::super::RedrawCallback>,
    colors: ThemeColor,
) -> AnyElement {
    super::markdown::render_markdown_preview(before, after, on_request_redraw, colors)
}

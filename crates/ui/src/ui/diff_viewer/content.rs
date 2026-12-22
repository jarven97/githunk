use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::diff::{
    Diff, DiffFileStatus, DiffGutterMarker, DiffHunkSeparator, DiffLinePosition, DiffMode, DiffSide,
};
use gpui_kit::component::{ActiveTheme, Icon, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, ElementId, MouseButton, div, point, px, relative, size};

use crate::ui::image_viewer::render_image_diff_view;

use super::DiffViewFlags;
use super::blame::render_idea_blame_container;
use super::interaction::{
    SplitDividerDrag, selection_auto_scroll, split_divider_overlay, split_divider_pill_appearance,
};
use super::markdown::render_markdown_preview;

use super::overview::render_diff_overview_strip;
use super::submodule::render_submodule_diff;
use super::types::{DiffViewerCallbacks, DiffViewerProps, SplitEmptySide, split_empty_side};
use super::viewport::{
    DIFF_BOTTOM_SPACER_ID, bottom_spacer_annotation, new_bottom_spacer_bounds,
    render_bottom_spacer, render_bottom_spacer_border_mask,
    split_bottom_spacer_empty_opposite_side,
};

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
        submodule,
        submodule_exists,
        image,
        markdown_preview,
        markdown_before,
        patch,
        overview_patch,
        split_ratio,
        span_highlights,
        mut decorations,
        search_overlays,
        image_view,
        annotations: annotation_layer,
        blame,
        conflict,
        ..
    } = props;
    let mode = flags.mode;
    let is_submodule_conflict = flags.is_submodule_conflict;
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
        render_markdown_preview(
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
        let show_file_headers = diff_state.read(cx).files().len() > 1;
        let on_text_hover = callbacks.on_text_hover.clone();
        let on_line_click = callbacks.on_line_click.clone();
        let pointer = callbacks.pointer.clone();
        let active_patch = overview_patch
            .as_deref()
            .or(patch.as_deref())
            .map(String::as_str);
        let overview_strip = active_patch
            .and_then(|source| render_diff_overview_strip(source, &diff_state, colors, cx));
        let split_has_center_divider = mode == DiffMode::Split
            && diff_state.read(cx).files().last().is_some_and(|file| {
                !matches!(
                    file.status(),
                    DiffFileStatus::Unchanged | DiffFileStatus::Conflicted
                )
            });
        let empty_side = (!show_file_headers)
            .then(|| split_empty_side(mode, diff_state.read(cx).files()))
            .flatten();
        let bottom_spacer_opposite_empty_side = empty_side
            .is_none()
            .then(|| {
                split_bottom_spacer_empty_opposite_side(
                    mode,
                    diff_state.read(cx).files(),
                    active_patch,
                )
            })
            .flatten();
        let mut diff_element = Diff::new(&diff_state)
            .size_full()
            .border_0()
            .horizontal_scrollbar_mode(gpui_kit::component::scroll::ScrollbarMode::Scrolling)
            .text_cursor(gpui_kit::CursorStyle::IBeam)
            .split_ratio(split_ratio)
            .header_visible(show_file_headers)
            .hunk_separator(DiffHunkSeparator::LineInfo)
            .span_highlights(span_highlights);

        if let Some(layer) = annotation_layer {
            decorations.extend(
                layer
                    .decorations
                    .iter()
                    .map(super::kit_adapter::to_kit_decoration),
            );
            let mut markers: Vec<DiffGutterMarker> = layer
                .marker_positions
                .iter()
                .map(|pos| {
                    let side_tag = match pos.side() {
                        githunk_core::DiffSide::Original => "orig",
                        githunk_core::DiffSide::Modified => "mod",
                    };
                    let id = ElementId::Name(
                        format!(
                            "diff-gutter-marker:{}:{side_tag}:{}",
                            pos.path(),
                            pos.line()
                        )
                        .into(),
                    );
                    DiffGutterMarker::new(id, super::kit_adapter::to_kit_pos(pos))
                })
                .collect();
            // Reserve a constant marker lane width throughout annotation mode so
            // opening the first comment composer never shifts code horizontally.
            markers.push(DiffGutterMarker::new(
                "__annotation-lane-reserve",
                DiffLinePosition::new("", DiffSide::Modified, 1),
            ));
            let render_marker = layer.render_gutter_marker;
            diff_element = diff_element.gutter_markers(markers).render_gutter_marker(
                move |marker, window, cx| {
                    let row_height =
                        window.rem_size() * (f32::from(cx.theme().mono_font_size) / 16.) * 1.6;
                    let domain_pos = super::kit_adapter::from_kit_pos(marker.position());
                    (render_marker)(&domain_pos, row_height, cx)
                        .unwrap_or_else(|| div().into_any_element())
                },
            );
        }

        let mut annotations = Vec::new();
        if let Some(spacer) = bottom_spacer_annotation(diff_state.read(cx).files()) {
            annotations.push(spacer);
        }
        diff_element = diff_element.decorations(decorations);

        let spacer_bounds = new_bottom_spacer_bounds();
        if !annotations.is_empty() {
            let spacer_id = ElementId::Name(DIFF_BOTTOM_SPACER_ID.into());
            let spacer_bounds_for_ann = spacer_bounds.clone();
            diff_element = diff_element.annotations(annotations).render_annotation(
                move |annotation, window, cx| {
                    if annotation.id() == &spacer_id {
                        return render_bottom_spacer(
                            "diff",
                            cx.theme().colors.background,
                            spacer_bounds_for_ann.clone(),
                            window,
                            cx,
                        );
                    }
                    div().into_any_element()
                },
            );
        }
        let on_line_hover = pointer.on_line_hover.clone();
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
            .child(
                diff_element
                    .on_text_hover(move |pos, _, window, cx| {
                        if let Some(pos) = pos {
                            on_text_hover(pos, window, cx);
                        }
                    })
                    .on_line_hover(move |pos, window, cx| {
                        on_line_hover(pos, window, cx);
                    })
                    .on_line_click(move |pos, _, window, cx| {
                        on_line_click(pos, window, cx);
                    }),
            )
            .when_some(empty_side, |container, side| {
                let bg = colors.background;
                let scrollbar_width = gpui_kit::component::scroll::Scrollbar::width();
                container.child(
                    gpui_kit::canvas(
                        |_, _, _| {},
                        move |clip_bounds, _, window, _| {
                            if clip_bounds.size.width <= px(1.0)
                                || clip_bounds.size.height <= px(0.0)
                            {
                                return;
                            }
                            let divider_x =
                                clip_bounds.left() + clip_bounds.size.width * split_ratio;
                            let (left, right) = match side {
                                SplitEmptySide::Left => (
                                    clip_bounds.left(),
                                    (divider_x - px(1.0)).max(clip_bounds.left()),
                                ),
                                SplitEmptySide::Right => (
                                    divider_x,
                                    (clip_bounds.right() - scrollbar_width).max(divider_x),
                                ),
                            };
                            if right > left {
                                window.paint_quad(gpui_kit::fill(
                                    Bounds::new(
                                        point(left, clip_bounds.top()),
                                        size(right - left, clip_bounds.size.height),
                                    ),
                                    bg,
                                ));
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .child(render_bottom_spacer_border_mask(
                "diff",
                spacer_bounds,
                colors.background,
                split_has_center_divider.then_some((split_ratio, colors.border)),
                !show_file_headers && split_has_center_divider,
                bottom_spacer_opposite_empty_side,
                callbacks.on_request_redraw.clone(),
            ))
            .children(overview_strip)
            .child(selection_auto_scroll(mode == DiffMode::Split, split_ratio))
            .when(mode == DiffMode::Split, |container| {
                let on_set_split_ratio = callbacks.on_set_split_ratio.clone();
                container
                    .child(
                        // Span the borderless Diff viewport so the interactive handle
                        // straddles Diff's built-in split border without painting
                        // a second resting hairline.
                        div().absolute().inset_0().child(
                            div()
                                .id("diff-split-divider")
                                .debug_selector(|| "diff-split-divider".into())
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(relative(split_ratio))
                                .ml(px(-4.5))
                                .w(px(8.0))
                                .flex()
                                .justify_center()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(
                                    gpui_kit::base::resize_handle(
                                        "diff-split-divider-handle",
                                        gpui_kit::Axis::Horizontal,
                                    )
                                    .with_appearance(split_divider_pill_appearance())
                                    .on_drag(
                                        SplitDividerDrag,
                                        |value, _, _, cx| {
                                            cx.stop_propagation();
                                            cx.new(|_| value.clone())
                                        },
                                    ),
                                ),
                        ),
                    )
                    .child(split_divider_overlay(split_ratio, on_set_split_ratio))
            })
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

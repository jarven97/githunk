use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::{
    InteractiveElementExt, ResizeHandleRenderer, ResizeHandleState, Transition, transition,
};
use gpui_kit::component::resizable::resize_handle;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{ActiveTheme, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, DragMoveEvent, Empty, Pixels, div, px, relative, rems};
use std::rc::Rc;

use super::*;

pub(crate) fn format_visibility_names(targets: &[githunk_core::VisibilityTarget]) -> String {
    let names = targets.iter().take(2).map(|target| target.label());
    let head = names.collect::<Vec<_>>().join(", ");
    let extra = targets.len().saturating_sub(2);
    if extra > 0 {
        rust_i18n::t!("graph.visibility_more", names = head, count = extra).to_string()
    } else {
        head
    }
}

pub(crate) fn visibility_banner_content(
    visibility: &githunk_core::HistoryVisibility,
) -> Option<(AssetIconName, String)> {
    if !visibility.solo.is_empty() {
        let names = format_visibility_names(&visibility.solo);
        Some((
            AssetIconName::Eye,
            rust_i18n::t!("graph.solo_banner", name = names).to_string(),
        ))
    } else if !visibility.hidden.is_empty() {
        let names = format_visibility_names(&visibility.hidden);
        Some((
            AssetIconName::EyeOff,
            rust_i18n::t!("graph.hidden_banner", name = names).to_string(),
        ))
    } else {
        None
    }
}

/// Placeholder rows shown while the repository or its history is being read.
///
/// They follow the real row rhythm — a lane dot, a ref chip, a subject and the
/// author/date columns — so the first painted frame already looks like the
/// commit list and nothing jumps when the commits replace it.
pub(crate) fn loading_skeleton() -> AnyElement {
    const ROWS: usize = 26;
    div()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .flex()
        .flex_col()
        .gap_1()
        .overflow_hidden()
        .px_3()
        .py_2()
        .children((0..ROWS).map(|row| {
            let subject = 0.30 + ((row * 7) % 5) as f32 * 0.04;
            let ref_chip = (34.0 + ((row * 5) % 4) as f32 * 12.0) / 16.0;
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_3()
                .h(rems(1.375))
                .child(
                    div().w(rems(1.625)).flex().justify_center().child(
                        Skeleton::new()
                            .w(rems(0.5625))
                            .h(rems(0.5625))
                            .rounded_full()
                            .secondary(),
                    ),
                )
                .child(
                    Skeleton::new()
                        .w(rems(ref_chip))
                        .h(rems(0.6875))
                        .rounded_sm()
                        .secondary(),
                )
                .child(
                    Skeleton::new()
                        .w(relative(subject))
                        .h(rems(0.625))
                        .rounded_sm(),
                )
                .child(div().flex_1())
                .child(
                    Skeleton::new()
                        .w(rems(3.625))
                        .h(rems(0.5625))
                        .rounded_sm()
                        .secondary(),
                )
                .child(
                    Skeleton::new()
                        .w(rems(4.5))
                        .h(rems(0.5625))
                        .rounded_sm()
                        .secondary(),
                )
                .child(
                    Skeleton::new()
                        .w(rems(2.875))
                        .h(rems(0.5625))
                        .rounded_sm()
                        .secondary(),
                )
        }))
        .into_any_element()
}

pub(crate) fn empty_state(message: &str, colors: ThemeColor) -> AnyElement {
    div()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .text_sm()
        .text_color(colors.muted_foreground)
        .child(message.to_owned())
        .into_any_element()
}

pub(crate) fn column_resize_handle(
    left: gpui_kit::Pixels,
    id: &'static str,
    column: CommitGraphColumn,
    show_idle_line: bool,
    on_start_resize: GraphStartResizeFn,
    on_end_resize: GraphActionFn,
    on_reset_column_width: GraphColumnFn,
) -> AnyElement {
    const INDICATOR_THICKNESS: Pixels = px(3.0);
    let appearance: ResizeHandleRenderer = Rc::new(move |handle, window, cx| {
        let colors = cx.theme().colors;
        if show_idle_line {
            let color = match handle.state() {
                ResizeHandleState::Idle => colors.border,
                ResizeHandleState::Hovered => colors.muted_foreground.opacity(0.45),
                ResizeHandleState::Pressed | ResizeHandleState::Dragging => {
                    colors.muted_foreground.opacity(0.8)
                }
            };
            return Some(
                div()
                    .flex_none()
                    .w_px()
                    .h_full()
                    .bg(color)
                    .into_any_element(),
            );
        }

        // Match `gpui_component::resizable::render_resize_handle_with` so body
        // column dividers use the same resting-transparent hairline + centered
        // animated pill indicator as `gpui-kit`'s Resizable handles.
        let (target_length, target_opacity) = match handle.state() {
            ResizeHandleState::Idle => (px(0.0), 0.0),
            ResizeHandleState::Hovered => (px(20.0), 0.35),
            ResizeHandleState::Pressed => (px(28.0), 0.6),
            ResizeHandleState::Dragging => (px(44.0), 0.9),
        };
        let motion = cx.theme().motion_tokens();
        let policy = Transition::new(motion.duration_fast).easing(motion.easing_move.clone());
        let length = transition(
            "resizable-handle-indicator-length",
            target_length,
            policy.clone(),
            window,
            cx,
        );
        let opacity = transition(
            "resizable-handle-indicator-opacity",
            target_opacity,
            policy,
            window,
            cx,
        )
        .clamp(0.0, 1.0);

        Some(
            div()
                .flex_none()
                .flex()
                .w(px(1.0))
                .h_full()
                .items_center()
                .when(length > px(0.5), |line| {
                    line.bg(colors.border.opacity(opacity)).child(
                        div()
                            .flex_none()
                            .rounded(cx.theme().radius_full())
                            .bg(colors.muted_foreground)
                            .opacity(opacity)
                            .w(INDICATOR_THICKNESS)
                            .h(length)
                            .ml((INDICATOR_THICKNESS - px(1.0)) * -0.5),
                    )
                })
                .into_any_element(),
        )
    });

    let on_end_resize_out = on_end_resize.clone();
    div()
        .absolute()
        .left(left)
        .top_0()
        .bottom_0()
        .w_0()
        .debug_selector(|| id.to_string())
        .child(
            resize_handle::<DraggedColumn, Empty>(id, gpui_kit::Axis::Horizontal)
                .with_appearance(appearance)
                .on_mouse_down(
                    gpui_kit::MouseButton::Left,
                    move |event: &gpui_kit::MouseDownEvent, _, cx| {
                        on_start_resize(f32::from(event.position.x), column, cx);
                        cx.stop_propagation();
                    },
                )
                .on_drag(DraggedColumn, |_, _, _, cx| cx.new(|_| Empty))
                .on_mouse_up(gpui_kit::MouseButton::Left, move |_, _, cx| {
                    on_end_resize(cx);
                })
                .on_mouse_up_out(gpui_kit::MouseButton::Left, move |_, _, cx| {
                    on_end_resize_out(cx);
                })
                .on_double_click(move |_, _, cx| {
                    on_reset_column_width(column, cx);
                    cx.stop_propagation();
                })
                .on_click(|_, _, cx| cx.stop_propagation()),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn column_header(
    visible_columns: &[CommitGraphColumn],
    widths: [f32; 6],
    flex_description: bool,
    colors: ThemeColor,
    author_filter: AnyElement,
    rem_size: gpui_kit::Pixels,
    column_drag_indicator: Option<(CommitGraphColumn, DragInsertSide)>,
    on_drag_column_move: GraphColumnDragMoveFn,
    on_drop_column: GraphColumnDropFn,
) -> AnyElement {
    let mut author_filter = Some(author_filter);
    let count = visible_columns.len();
    div()
        .when(flex_description, |this| this.w_full())
        .h(rems(1.75))
        .pt(px(1.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(COLUMN_GAP))
        .text_sm()
        .line_height(rems(1.0))
        .bg(colors.background)
        .border_b_1()
        .border_color(colors.border)
        .id("commit-graph-column-header")
        .debug_selector(|| "commit-graph-column-header".into())
        .test_support()
        .children(
            visible_columns
                .iter()
                .copied()
                .enumerate()
                .map(|(index, column)| {
                    let label_text = column.label();
                    let drag_label = label_text.clone();
                    let on_move = on_drag_column_move.clone();
                    let on_drop = on_drop_column.clone();
                    let visible_order: Vec<CommitGraphColumn> = visible_columns.to_vec();
                    let indicator_side = column_drag_indicator
                        .filter(|&(target, _)| target == column)
                        .map(|(_, side)| side);
                    div()
                        .id(("commit-graph-col-header", column.index()))
                        .relative()
                        .cursor_grab()
                        .map(|this| {
                            if flex_description && column == CommitGraphColumn::Description {
                                this.flex_1()
                                    .min_w(px(CommitGraphColumn::Description.min_width()))
                            } else {
                                this.w(px(widths[column.index()])).flex_shrink_0()
                            }
                        })
                        .h_full()
                        .flex()
                        .items_center()
                        .on_drag(DraggedGraphColumn(column), move |_, _, _, cx| {
                            cx.new(|_| DraggedGraphColumnLabel(drag_label.clone()))
                        })
                        .on_drag_move::<DraggedGraphColumn>(
                            move |event: &DragMoveEvent<DraggedGraphColumn>, _, cx| {
                                let pos = event.event.position;
                                let half_gap = px(COLUMN_GAP / 2.0);
                                let hit = pos.y >= event.bounds.top()
                                    && pos.y <= event.bounds.bottom()
                                    && pos.x >= event.bounds.left() - half_gap
                                    && pos.x <= event.bounds.right() + half_gap;
                                if !hit {
                                    return;
                                }
                                let dragged = event.drag(cx).0;
                                if dragged == column {
                                    on_move(None, cx);
                                    return;
                                }
                                let dragged_index =
                                    visible_order.iter().position(|&c| c == dragged);
                                let side = if dragged_index.is_some_and(|from| from + 1 == index) {
                                    DragInsertSide::After
                                } else if dragged_index.is_some_and(|from| index + 1 == from)
                                    || pos.x < event.bounds.center().x
                                {
                                    DragInsertSide::Before
                                } else {
                                    DragInsertSide::After
                                };
                                on_move(Some((column, side)), cx);
                            },
                        )
                        .on_drop::<DraggedGraphColumn>(
                            move |dragged: &DraggedGraphColumn, _, cx| {
                                on_drop(dragged.0, column, cx);
                            },
                        )
                        .when_some(indicator_side, |this, side| {
                            let bar = div()
                                .absolute()
                                .top_0p5()
                                .bottom_0p5()
                                .w(px(2.0))
                                .rounded_full()
                                .bg(colors.primary);
                            let bar = match side {
                                DragInsertSide::Before => {
                                    if index > 0 {
                                        bar.left(px(-COLUMN_GAP / 2.0 - 1.0))
                                    } else {
                                        bar.left_0()
                                    }
                                }
                                DragInsertSide::After => {
                                    if index + 1 < count {
                                        bar.right(px(-COLUMN_GAP / 2.0 - 1.0))
                                    } else {
                                        bar.right_0()
                                    }
                                }
                            };
                            this.child(bar)
                        })
                        .child({
                            let label = div()
                                .relative()
                                .top(rems(HEADER_LABEL_OPTICAL_OFFSET_REMS))
                                .text_sm()
                                .line_height(rems(1.0))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(colors.muted_foreground)
                                .whitespace_nowrap()
                                .child(label_text);
                            match column {
                                CommitGraphColumn::Ref => label
                                    .pl(refs_inset(rem_size))
                                    .id("commit-graph-ref-header-label")
                                    .debug_selector(|| "commit-graph-ref-header-label".into())
                                    .test_support()
                                    .into_any_element(),
                                CommitGraphColumn::Graph => div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(index > 0, |this| this.pr(px(COLUMN_GAP)))
                                    .child(
                                        label
                                            .id("commit-graph-graph-header-label")
                                            .debug_selector(|| {
                                                "commit-graph-graph-header-label".into()
                                            })
                                            .test_support(),
                                    )
                                    .into_any_element(),
                                CommitGraphColumn::Description => label
                                    .id("commit-graph-description-header-label")
                                    .debug_selector(|| {
                                        "commit-graph-description-header-label".into()
                                    })
                                    .test_support()
                                    .into_any_element(),
                                CommitGraphColumn::Date => label
                                    .id("commit-graph-date-header-label")
                                    .debug_selector(|| "commit-graph-date-header-label".into())
                                    .test_support()
                                    .into_any_element(),
                                CommitGraphColumn::Commit => label
                                    .w(column_text_width(
                                        widths,
                                        CommitGraphColumn::Commit,
                                        rem_size,
                                    ))
                                    .truncate()
                                    .id("commit-graph-commit-header-label")
                                    .debug_selector(|| "commit-graph-commit-header-label".into())
                                    .test_support()
                                    .into_any_element(),
                                CommitGraphColumn::Author => author_filter
                                    .take()
                                    .map(|control| {
                                        div()
                                            .w_full()
                                            .h_full()
                                            .flex()
                                            .items_center()
                                            .child(control)
                                            .into_any_element()
                                    })
                                    .unwrap_or_else(|| label.into_any_element()),
                            }
                        })
                }),
        )
        .into_any_element()
}

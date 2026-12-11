use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::{
    Disableable, InteractiveElementExt, ResizeHandleRenderer, ResizeHandleState, Selectable,
    TooltipPositioner,
};
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::combobox::{Combobox, ComboboxEvent, ComboboxState};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::resizable::resize_handle;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Bounds, Corners, DragMoveEvent, Empty, Focusable, TextAlign, TextRun, canvas,
    deferred, div, fill, point, px, rems, size,
};
use review_model::{GraphLayout, GraphRow, LaneIndex};

use crate::{CommitGraphColumn, GitHunk, state::RepoTab, state::repo_tab::CommitAuthor};

const COLUMN_GAP: f32 = 12.0;
const COLUMN_COUNT: usize = 6;
const COLUMN_GAP_COUNT: usize = COLUMN_COUNT - 1;
const REFS_INSET_REMS: f32 = 0.75;
const TAG_HORIZONTAL_PADDING: f32 = 6.0;
const BASE_ROW_HEIGHT_REMS: f32 = 2.25;
const BASE_LANE_STEP: f32 = 18.0;
/// Horizontal padding inside the graph column: lanes start this far from the
/// column edge and nodes keep the same inset on the right.
const LANE_INSET_LEFT: f32 = 12.0;
const LANE_INSET_RIGHT: f32 = 9.0;
const MIN_GRAPH_ZOOM: f32 = 0.6;
const MAX_GRAPH_ZOOM: f32 = 2.5;
const DEFAULT_COLUMN_WIDTHS: [f32; 6] = [176.0, 120.0, 0.0, 80.0, 100.0, 52.0];
const COMMIT_GRAPH_TOOLTIP_PRIORITY: usize = gpui_kit::base::POPUP_PRIORITY + 100;

#[derive(Clone, Copy)]
struct GraphZoom {
    scale: f32,
}

struct DraggedColumn;

impl Default for GraphZoom {
    fn default() -> Self {
        Self { scale: 1.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CommitHighlight {
    Selected,
    Base,
    Target,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HoveredCommit {
    oid: [u8; 20],
    index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CommitGraphTooltipColumn {
    Ref,
    Subject,
    Date,
    Author,
    Commit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CommitGraphTooltipTarget {
    commit: HoveredCommit,
    column: CommitGraphTooltipColumn,
}

struct CommitGraphTooltip {
    target: CommitGraphTooltipTarget,
    text: String,
    bounds: Bounds<gpui_kit::Pixels>,
}

#[derive(Default)]
struct CommitGraphHover {
    position: Option<gpui_kit::Point<gpui_kit::Pixels>>,
}

impl CommitGraphHover {
    fn hovered_commit(
        &self,
        commits: &git_core::CommitHistory,
        viewport: Bounds<gpui_kit::Pixels>,
        offset_y: f32,
        row_height: gpui_kit::Pixels,
    ) -> Option<HoveredCommit> {
        hovered_commit_at_position(commits, self.position?, viewport, offset_y, row_height)
    }

    fn tooltip_target(
        &self,
        commits: &git_core::CommitHistory,
        viewport: Bounds<gpui_kit::Pixels>,
        offset_y: f32,
        row_height: gpui_kit::Pixels,
        column_widths: [f32; 6],
        rem_size: gpui_kit::Pixels,
    ) -> Option<CommitGraphTooltipTarget> {
        tooltip_target_at_position(
            commits,
            self.position?,
            viewport,
            offset_y,
            row_height,
            column_widths,
            rem_size,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn update_position(
        &mut self,
        position: Option<gpui_kit::Point<gpui_kit::Pixels>>,
        commits: &git_core::CommitHistory,
        viewport: Bounds<gpui_kit::Pixels>,
        offset_y: f32,
        row_height: gpui_kit::Pixels,
        column_widths: [f32; 6],
        rem_size: gpui_kit::Pixels,
    ) -> bool {
        let previous = (
            self.hovered_commit(commits, viewport, offset_y, row_height),
            self.tooltip_target(
                commits,
                viewport,
                offset_y,
                row_height,
                column_widths,
                rem_size,
            ),
        );
        self.position = position;
        let next = (
            self.hovered_commit(commits, viewport, offset_y, row_height),
            self.tooltip_target(
                commits,
                viewport,
                offset_y,
                row_height,
                column_widths,
                rem_size,
            ),
        );
        previous != next
    }
}

#[derive(Clone, Copy)]
struct SelectedCommits {
    selected: [[u8; 20]; 2],
    len: usize,
    active: Option<[u8; 20]>,
}

impl SelectedCommits {
    fn new(selected: &[[u8; 20]], active: Option<[u8; 20]>) -> Self {
        let mut entries = [[0; 20]; 2];
        entries[..selected.len().min(2)].copy_from_slice(&selected[..selected.len().min(2)]);
        Self {
            selected: entries,
            len: selected.len().min(2),
            active,
        }
    }

    fn contains(&self, oid: [u8; 20]) -> bool {
        self.active == Some(oid) || self.selected[..self.len].contains(&oid)
    }
}

pub fn render(
    app: &mut GitHunk,
    cx: &mut gpui_kit::Context<GitHunk>,
    window: &mut gpui_kit::Window,
) -> impl IntoElement {
    let Some(tab) = app.active_tab() else {
        return div();
    };
    let history = tab.read(cx).history().cloned();
    let layout = tab.read(cx).graph_layout().cloned();
    let selected_commits = SelectedCommits::new(
        tab.read(cx).selected_commits(),
        tab.read(cx).selected_commit(),
    );
    let comparison_pair = tab.read(cx).comparison_pair();
    let search_match = tab.read(cx).commit_search_match_oid();
    let search_query_active = !tab.read(cx).commit_search_query().is_empty();
    let search_count = tab.read(cx).commit_search_match_count();
    let search_position = tab.read(cx).commit_search_match_position();
    let author_filter_active = tab.read(cx).commit_author_filter_active();
    let author_filter_matches = tab.read(cx).commit_author_match_oids();
    let loading = tab.read(cx).history_loading();
    let colors = cx.theme().colors;
    let author_filter = author_filter_control(app, cx, window, tab.clone());

    let content: AnyElement = if let (Some(history), Some(layout)) = (history, layout) {
        if history.commits.is_empty() {
            empty_state(&crate::t!("graph.no_commits"), colors)
        } else {
            let commits = history;
            let zoom = window.use_keyed_state("commit-graph-zoom", cx, |_, _| GraphZoom::default());
            let hover =
                window.use_keyed_state(("commit-graph-hover", tab.read(cx).id), cx, |_, _| {
                    CommitGraphHover::default()
                });
            let row_height = px(snap_physical_pixels(
                f32::from(gpui_kit::rems(BASE_ROW_HEIGHT_REMS).to_pixels(window.rem_size()))
                    * zoom.read(cx).scale,
                window.scale_factor(),
            ));
            app.commit_graph_row_height = f32::from(row_height);
            let mut column_widths = app.commit_graph_column_widths;
            let viewport_width = f32::from(app.commit_graph_scroll.bounds().size.width);
            let available_width = if viewport_width > 0.0 {
                available_table_width(viewport_width)
            } else {
                available_table_width(f32::from(window.bounds().size.width))
            };
            column_widths = resolved_column_widths(column_widths, available_width);
            let description_index = CommitGraphColumn::Description.index();
            let graph_viewport_width = px(column_widths[CommitGraphColumn::Graph.index()]);
            let lane_step = px(snap_physical_pixels(
                BASE_LANE_STEP * zoom.read(cx).scale,
                window.scale_factor(),
            ));
            let graph_width = px(
                (layout.lane_count.max(1) as f32 * f32::from(lane_step) + 24.0)
                    .max(f32::from(graph_viewport_width)),
            );
            let ref_width = px(column_widths[CommitGraphColumn::Ref.index()]);
            let subject_width = px(column_widths[description_index]);
            let date_width = px(column_widths[CommitGraphColumn::Date.index()]);
            let author_width = px(column_widths[CommitGraphColumn::Author.index()]);
            let graph_left = ref_width + px(COLUMN_GAP);
            let description_left = graph_left + graph_viewport_width + px(COLUMN_GAP);
            let date_left = description_left + subject_width + px(COLUMN_GAP);
            let author_left = date_left + date_width + px(COLUMN_GAP);
            let commit_left = author_left + author_width + px(COLUMN_GAP);
            let table_right = table_right_from_widths(column_widths);
            let resize_positions = [
                ref_width,
                description_left - px(COLUMN_GAP),
                date_left - px(COLUMN_GAP),
                author_left - px(COLUMN_GAP),
                commit_left - px(COLUMN_GAP),
                table_right,
            ];
            let paint_commits = commits.clone();
            let paint_layout = layout.clone();
            let paint_selected = selected_commits;
            let paint_comparison_pair = comparison_pair;
            let paint_search_match = search_match;
            let paint_author_filter_active = author_filter_active;
            let paint_author_filter_matches = author_filter_matches.clone();
            let paint_colors = colors;
            let viewport = app.commit_graph_scroll.bounds();
            let scroll_offset = app.commit_graph_scroll.offset();
            let paint_offset_y = f32::from((-scroll_offset.y).max(px(0.0)));
            app.commit_graph_offset_y = paint_offset_y;
            let paint_hovered = hover.read(cx).hovered_commit(
                &commits,
                app.commit_graph_scroll.bounds(),
                paint_offset_y,
                row_height,
            );
            let tooltip_target = hover.read(cx).tooltip_target(
                &commits,
                viewport,
                paint_offset_y,
                row_height,
                column_widths,
                window.rem_size(),
            );
            let tooltip_gutter = rems(1.0).to_pixels(window.rem_size());
            let tooltip_viewport_size = size(
                f32::from(viewport.size.width).min(f32::from(window.viewport_size().width)),
                f32::from(viewport.size.height).min(f32::from(window.viewport_size().height)),
            );
            let tooltip_max_width =
                px((tooltip_viewport_size.width - f32::from(tooltip_gutter) * 2.0).max(0.0));
            let tooltip_max_height =
                px((tooltip_viewport_size.height - f32::from(tooltip_gutter) * 2.0).max(0.0));
            let text_tooltip = tooltip_target.and_then(|target| {
                let commit = commits.commits.get(target.commit.index)?;
                let is_selected = selected_commits.contains(commit.oid);
                let is_search_match = search_match == Some(commit.oid);
                let is_dimmed = author_filter_active
                    && !author_filter_matches.contains(&commit.oid)
                    && !is_selected
                    && !is_search_match;
                let content_opacity = if is_dimmed { 0.28 } else { 1.0 };
                let lane_palette = lane_palette(colors);
                let fitted = fitted_commit_text(
                    commit,
                    column_widths,
                    window.rem_size(),
                    lane_color(
                        usize::from(layout.rows[target.commit.index].color),
                        &lane_palette,
                    )
                    .opacity(content_opacity),
                    colors,
                    is_selected,
                    content_opacity,
                    author_filter_active,
                    is_dimmed,
                    window,
                );
                let text = fitted.column(target.column)?.tooltip_text()?.to_owned();
                Some(CommitGraphTooltip {
                    target,
                    text,
                    bounds: tooltip_target_bounds(
                        viewport,
                        target.commit.index,
                        row_height,
                        column_widths,
                        target.column,
                        px(paint_offset_y),
                        window.rem_size(),
                    ),
                })
            });
            let text_tooltip = text_tooltip
                .filter(|_| tooltip_max_width > px(0.0) && tooltip_max_height > px(0.0));
            let paint_horizontal_scroll = app.commit_graph_horizontal_scroll.clone();
            let wheel_viewport_scroll = app.commit_graph_scroll.clone();
            let wheel_horizontal_scroll = app.commit_graph_horizontal_scroll.clone();
            let click_commits = commits.clone();
            let hover_commits = commits.clone();
            let hover_scroll = app.commit_graph_scroll.clone();
            let hover_row_height = row_height;
            let context_app = cx.entity();
            let context_tab = tab.clone();
            let context_scope = crate::ui::commit_menu::CommitMenuScope::new(tab.read(cx));
            let context_commits = commits.clone();
            let context_scroll = app.commit_graph_scroll.clone();
            let context_row_height = row_height;
            let context_hover = hover.clone();
            let hover_rem_size = window.rem_size();
            let update_hover = move |position: gpui_kit::Point<gpui_kit::Pixels>,
                                     hovered: bool,
                                     cx: &mut gpui_kit::App| {
                let viewport = hover_scroll.bounds();
                let offset_y = f32::from((-hover_scroll.offset().y).max(px(0.0)));
                hover.update(cx, |hover, cx| {
                    if hover.update_position(
                        hovered.then_some(position),
                        &hover_commits,
                        viewport,
                        offset_y,
                        hover_row_height,
                        column_widths,
                        hover_rem_size,
                    ) {
                        cx.notify();
                    }
                });
            };
            let row_app = cx.weak_entity();
            let wheel_app = cx.weak_entity();
            let row_height_for_click = row_height;
            let content_height = row_height * commits.commits.len() as f32;

            let scroll_layout = layout.clone();
            let history_scroll_handler =
                move |event: &gpui_kit::ScrollEvent,
                      window: &mut gpui_kit::Window,
                      cx: &mut gpui_kit::App| {
                    let viewport = wheel_viewport_scroll.bounds();
                    let graph_left = viewport.left() + ref_width + px(COLUMN_GAP);
                    let over_graph = event.position.x >= graph_left
                        && event.position.x < graph_left + graph_viewport_width;
                    let zooming = event.modifiers.control || event.modifiers.platform;
                    let delta = event.delta.pixel_delta(window.line_height());
                    if zooming {
                        if !over_graph || delta.y == px(0.0) {
                            return;
                        }
                        let next_zoom = (zoom.read(cx).scale * (-f32::from(delta.y) / 120.0).exp())
                            .clamp(MIN_GRAPH_ZOOM, MAX_GRAPH_ZOOM);
                        zoom.update(cx, |zoom, _| zoom.scale = next_zoom);
                        let next_graph_width = px((scroll_layout.lane_count.max(1) as f32
                            * snap_physical_pixels(
                                BASE_LANE_STEP * next_zoom,
                                window.scale_factor(),
                            )
                            + 24.0)
                            .max(f32::from(graph_viewport_width)));
                        let max_offset = (next_graph_width - graph_viewport_width).max(px(0.0));
                        let next_x = scrolled_graph_offset(
                            wheel_horizontal_scroll.offset().x,
                            px(0.0),
                            max_offset,
                        );
                        wheel_horizontal_scroll.set_offset(point(next_x, px(0.0)));
                        wheel_app.update(cx, |_, cx| cx.notify()).ok();
                    } else if delta.y != px(0.0) {
                        let max_offset = (content_height - viewport.size.height).max(px(0.0));
                        let next_y = scrolled_graph_offset(
                            wheel_viewport_scroll.offset().y,
                            delta.y,
                            max_offset,
                        );
                        if next_y != wheel_viewport_scroll.offset().y {
                            wheel_viewport_scroll
                                .set_offset(point(wheel_viewport_scroll.offset().x, next_y));
                            wheel_app.update(cx, |_, cx| cx.notify()).ok();
                        }
                    } else {
                        if !over_graph || delta.x == px(0.0) {
                            return;
                        }
                        let max_offset = (graph_width - graph_viewport_width).max(px(0.0));
                        let next_x = scrolled_graph_offset(
                            wheel_horizontal_scroll.offset().x,
                            delta.x,
                            max_offset,
                        );
                        if next_x != wheel_horizontal_scroll.offset().x {
                            wheel_horizontal_scroll.set_offset(point(next_x, px(0.0)));
                            wheel_app.update(cx, |_, cx| cx.notify()).ok();
                        }
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                };

            let history_canvas = div()
                .absolute()
                .inset_0()
                .id("commit-history-canvas")
                .debug_selector(|| "commit-history-canvas".into())
                .test_support()
                .child(
                    canvas(
                        move |_, _, _| (),
                        move |bounds, _, window, cx| {
                            window.with_content_mask(
                                Some(gpui_kit::ContentMask { bounds }),
                                |window| {
                                    paint_history(
                                        bounds,
                                        &paint_commits,
                                        &paint_layout,
                                        &paint_selected,
                                        paint_hovered,
                                        paint_comparison_pair,
                                        paint_search_match,
                                        paint_author_filter_active,
                                        &paint_author_filter_matches,
                                        paint_colors,
                                        paint_offset_y,
                                        paint_horizontal_scroll.clone(),
                                        row_height,
                                        column_widths,
                                        graph_viewport_width,
                                        lane_step,
                                        window,
                                        cx,
                                    );
                                },
                            );
                        },
                    )
                    .size_full(),
                )
                .into_any_element();
            let tooltip_trigger = text_tooltip
                .as_ref()
                .map(|tooltip| commit_graph_tooltip_trigger(tooltip, tab.read(cx).id, viewport));
            let tooltip_overlay = text_tooltip.as_ref().map(|tooltip| {
                commit_graph_tooltip_overlay(
                    tooltip,
                    tab.read(cx).id,
                    tooltip_max_width,
                    tooltip_max_height,
                    window,
                    cx,
                )
            });
            let history_scroll = div()
                .relative()
                .size_full()
                .min_h_0()
                .id("commit-history-scroll")
                .debug_selector(|| "commit-history-scroll".into())
                .test_support()
                .track_scroll(&app.commit_graph_scroll)
                .overflow_hidden()
                .cursor_pointer()
                .on_click({
                    let click_commits = click_commits.clone();
                    move |event, _, cx| {
                        row_app
                            .update(cx, |app, cx| {
                                if app.commit_graph_resize_origin.is_some() {
                                    return;
                                }
                                let viewport = app.commit_graph_scroll.bounds();
                                let offset_y =
                                    f32::from((-app.commit_graph_scroll.offset().y).max(px(0.0)));
                                let Some(index) = commit_at_position(
                                    event.position(),
                                    viewport,
                                    offset_y,
                                    row_height_for_click,
                                    click_commits.commits.len(),
                                ) else {
                                    return;
                                };
                                let oid = click_commits.commits[index].oid;
                                let modifiers = event.modifiers();
                                // On macOS `secondary` is Command; also accept the
                                // physical Control key for additive selection.
                                if modifiers.secondary(cx) || modifiers.control {
                                    app.toggle_commit_selection(oid, cx);
                                } else {
                                    app.select_commit(oid, cx);
                                }
                            })
                            .ok();
                    }
                })
                .on_mouse_move({
                    let update_hover = update_hover.clone();
                    move |event, _, cx| update_hover(event.position, true, cx)
                })
                .on_hover({
                    let update_hover = update_hover.clone();
                    move |hovered, window, cx| update_hover(window.mouse_position(), *hovered, cx)
                })
                .on_scroll({
                    let handler = history_scroll_handler.clone();
                    move |event, window, cx| handler(event, window, cx)
                })
                .context_menu(move |menu, window, cx| {
                    context_hover.update(cx, |hover, cx| {
                        hover.position = None;
                        cx.notify();
                    });
                    let viewport = context_scroll.bounds();
                    let offset_y = f32::from((-context_scroll.offset().y).max(px(0.0)));
                    let oid = commit_at_position(
                        window.mouse_position(),
                        viewport,
                        offset_y,
                        context_row_height,
                        context_commits.commits.len(),
                    )
                    .map(|index| context_commits.commits[index].oid);
                    crate::ui::commit_menu::build(
                        menu,
                        context_app.clone(),
                        context_tab.clone(),
                        context_scope.clone(),
                        oid,
                        window,
                        cx,
                    )
                })
                .child(
                    div()
                        .id("commit-history-content")
                        .debug_selector(|| "commit-history-content".into())
                        .test_support()
                        .w_full()
                        .h(content_height),
                );

            let columns = [
                CommitGraphColumn::Ref,
                CommitGraphColumn::Graph,
                CommitGraphColumn::Description,
                CommitGraphColumn::Date,
                CommitGraphColumn::Author,
                CommitGraphColumn::Commit,
            ];
            let header_ids = [
                "commit-ref-resize-header",
                "commit-graph-resize-header",
                "commit-description-resize-header",
                "commit-date-resize-header",
                "commit-author-resize-header",
                "commit-commit-resize-header",
            ];
            let body_ids = [
                "commit-ref-resize-body",
                "commit-graph-resize-body",
                "commit-description-resize-body",
                "commit-date-resize-body",
                "commit-author-resize-body",
                "commit-commit-resize-body",
            ];
            let mut header_resize_handles = Vec::new();
            let mut body_resize_handles = Vec::new();
            for index in 0..columns.len() {
                header_resize_handles.push(column_resize_handle(
                    cx,
                    resize_positions[index],
                    header_ids[index],
                    columns[index],
                ));
                body_resize_handles.push(column_resize_handle(
                    cx,
                    resize_positions[index],
                    body_ids[index],
                    columns[index],
                ));
            }

            div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .relative()
                .child(
                    div()
                        .relative()
                        .flex_shrink_0()
                        .id("commit-graph-column-header")
                        .debug_selector(|| "commit-graph-column-header".into())
                        .test_support()
                        .child(column_header(
                            column_widths,
                            colors,
                            author_filter,
                            window.rem_size(),
                        ))
                        .children(header_resize_handles),
                )
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .id("commit-graph-body")
                        .debug_selector(|| "commit-graph-body".into())
                        .test_support()
                        .child(history_scroll)
                        .child(history_canvas)
                        .when_some(tooltip_trigger, |this, tooltip| this.child(tooltip))
                        .when_some(tooltip_overlay, |this, tooltip| this.child(tooltip))
                        .child(horizontal_scroll_indicator(
                            ref_width + px(COLUMN_GAP),
                            graph_viewport_width,
                            graph_width,
                            app.commit_graph_horizontal_scroll.offset().x,
                            colors.border,
                        ))
                        .vertical_scrollbar(&app.commit_graph_scroll)
                        .children(body_resize_handles),
                )
                .on_drag_move::<DraggedColumn>(cx.listener(
                    |app, event: &DragMoveEvent<DraggedColumn>, _, cx| {
                        if app.commit_graph_resize_origin.is_some() {
                            resize_commit_graph_columns(app, event.event.position.x, cx);
                        }
                    },
                ))
                .on_drop::<DraggedColumn>(cx.listener(|app, _, _, cx| {
                    if app.commit_graph_resize_origin.take().is_some() {
                        cx.notify();
                    }
                }))
                .when(app.commit_graph_resize_origin.is_some(), |this| {
                    this.cursor_col_resize()
                })
                .into_any_element()
        }
    } else if loading {
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(colors.muted_foreground)
            .child(crate::t!("graph.loading_history").to_string())
            .into_any_element()
    } else {
        empty_state(&crate::t!("graph.history_not_loaded"), colors)
    };

    let search_focus_handle = app.commit_search_input.read(cx).focus_handle(cx);
    let search_overlay = div()
        .absolute()
        .top_2()
        .right_3()
        .debug_selector(|| "commit-search-overlay".into())
        .occlude()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_1()
        .bg(colors.popover)
        .text_color(colors.popover_foreground)
        .border_1()
        .border_color(colors.border)
        .rounded_md()
        .shadow_lg()
        .track_focus(&search_focus_handle)
        .key_context("CommitSearch")
        .on_action(cx.listener(|app, _: &crate::NextCommitSearchMatch, _, cx| {
            app.step_commit_search(true, cx);
        }))
        .on_action(
            cx.listener(|app, _: &crate::PreviousCommitSearchMatch, _, cx| {
                app.step_commit_search(false, cx);
            }),
        )
        .on_action(
            cx.listener(|app, _: &crate::ClearCommitSearch, window, cx| {
                app.clear_commit_search(window, cx);
            }),
        )
        .child(
            div()
                .debug_selector(|| "commit-search-control".into())
                .child(
                    Input::new(&app.commit_search_input)
                        .id("commit-search-input")
                        .aria_label(crate::t!("graph.search_commits").to_string())
                        .prefix(Icon::new(AssetIconName::Search))
                        .cleanable(true)
                        .small()
                        .w(rems(12.).to_pixels(window.rem_size())),
                ),
        )
        .when(search_query_active, |controls| {
            controls.child(
                div()
                    .w_10()
                    .text_right()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(search_position.map_or_else(
                        || crate::t!("graph.search_empty", count = 0).to_string(),
                        |position| {
                            crate::t!(
                                "graph.search_position",
                                position = position,
                                count = search_count
                            )
                            .to_string()
                        },
                    )),
            )
        })
        .child(
            div()
                .debug_selector(|| "commit-search-previous".into())
                .child(
                    Button::new("commit-search-previous")
                        .icon(Icon::new(AssetIconName::ChevronUp))
                        .small()
                        .ghost()
                        .w_6()
                        .h_6()
                        .p_0()
                        .disabled(search_count == 0)
                        .accessibility_label(crate::t!("graph.previous_match").to_string())
                        .tooltip(crate::t!("graph.previous_match_tooltip").to_string())
                        .on_click(cx.listener(|app, _: &gpui_kit::ClickEvent, _, cx| {
                            app.step_commit_search(false, cx);
                        })),
                ),
        )
        .child(
            div().debug_selector(|| "commit-search-next".into()).child(
                Button::new("commit-search-next")
                    .icon(Icon::new(AssetIconName::ChevronDown))
                    .small()
                    .ghost()
                    .w_6()
                    .h_6()
                    .p_0()
                    .disabled(search_count == 0)
                    .accessibility_label(crate::t!("graph.next_match").to_string())
                    .tooltip(crate::t!("graph.next_match_tooltip").to_string())
                    .on_click(cx.listener(|app, _: &gpui_kit::ClickEvent, _, cx| {
                        app.step_commit_search(true, cx);
                    })),
            ),
        );

    div()
        .size_full()
        .bg(colors.background)
        .text_color(colors.foreground)
        .flex()
        .flex_col()
        .relative()
        .debug_selector(|| "commit-history-view".into())
        .child(content)
        .when(app.commit_search_open, |this| this.child(search_overlay))
}

fn empty_state(message: &str, colors: ThemeColor) -> AnyElement {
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

fn column_resize_handle(
    cx: &mut gpui_kit::Context<GitHunk>,
    left: gpui_kit::Pixels,
    id: &'static str,
    column: CommitGraphColumn,
) -> AnyElement {
    let appearance: ResizeHandleRenderer = Rc::new(|handle, _, cx| {
        let colors = cx.theme().colors;
        let color = match handle.state() {
            ResizeHandleState::Idle => colors.border,
            ResizeHandleState::Hovered => colors.ring,
            ResizeHandleState::Pressed | ResizeHandleState::Dragging => colors.primary,
        };
        Some(
            div()
                .flex_none()
                .w_px()
                .h_full()
                .bg(color)
                .into_any_element(),
        )
    });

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
                    cx.listener(move |app, event: &gpui_kit::MouseDownEvent, _, cx| {
                        app.commit_graph_resize_origin = Some((
                            f32::from(event.position.x),
                            column,
                            app.commit_graph_column_widths,
                        ));
                        cx.notify();
                        cx.stop_propagation();
                    }),
                )
                .on_drag(DraggedColumn, |_, _, _, cx| cx.new(|_| Empty))
                .on_mouse_up(
                    gpui_kit::MouseButton::Left,
                    cx.listener(|app, _, _, cx| {
                        if app.commit_graph_resize_origin.take().is_some() {
                            cx.notify();
                        }
                    }),
                )
                .on_double_click(cx.listener(move |app, _, _, cx| {
                    let available_width = available_table_width(f32::from(
                        app.commit_graph_scroll.bounds().size.width,
                    ));
                    app.commit_graph_column_widths = reset_column_widths(
                        app.commit_graph_column_widths,
                        column,
                        available_width,
                    );
                    cx.notify();
                    cx.stop_propagation();
                }))
                .on_click(|_, _, cx| cx.stop_propagation()),
        )
        .into_any_element()
}

fn resize_commit_graph_columns(
    app: &mut GitHunk,
    position_x: gpui_kit::Pixels,
    cx: &mut gpui_kit::Context<GitHunk>,
) {
    let Some((start_x, column, start_widths)) = app.commit_graph_resize_origin else {
        return;
    };
    let available_width =
        available_table_width(f32::from(app.commit_graph_scroll.bounds().size.width));
    app.commit_graph_column_widths = resize_column_widths(
        start_widths,
        column,
        f32::from(position_x - px(start_x)),
        available_width,
    );
    cx.notify();
}

fn table_right_from_widths(widths: [f32; 6]) -> gpui_kit::Pixels {
    px(widths.iter().sum::<f32>() + COLUMN_GAP * COLUMN_GAP_COUNT as f32)
}

fn available_table_width(viewport_width: f32) -> f32 {
    viewport_width - COLUMN_GAP * COLUMN_GAP_COUNT as f32
}

fn resolved_column_widths(mut widths: [f32; 6], available_width: f32) -> [f32; 6] {
    let description_index = CommitGraphColumn::Description.index();
    let other_width = widths
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != description_index)
        .map(|(_, width)| *width)
        .sum::<f32>();
    let description_width = if widths[description_index] <= 0.0 {
        available_width - other_width
    } else {
        widths[description_index].min(available_width - other_width)
    }
    .max(CommitGraphColumn::Description.min_width());
    widths[description_index] = description_width;
    widths
}

fn resize_column_widths(
    mut widths: [f32; 6],
    column: CommitGraphColumn,
    delta: f32,
    available_width: f32,
) -> [f32; 6] {
    let automatic_description = widths[CommitGraphColumn::Description.index()] <= 0.0;
    widths = resolved_column_widths(widths, available_width);
    let index = column.index();
    let old_width = widths[index];
    let paired_column = match column {
        CommitGraphColumn::Ref | CommitGraphColumn::Graph => Some(CommitGraphColumn::Description),
        CommitGraphColumn::Description => Some(CommitGraphColumn::Date),
        CommitGraphColumn::Date => Some(CommitGraphColumn::Author),
        CommitGraphColumn::Author => Some(CommitGraphColumn::Commit),
        CommitGraphColumn::Commit => None,
    };
    let mut minimum_delta = column.min_width() - old_width;
    let mut maximum_delta = column.max_width() - old_width;
    if let Some(paired_column) = paired_column {
        let paired_index = paired_column.index();
        let paired_old_width = widths[paired_index];
        minimum_delta = minimum_delta.max(-(paired_column.max_width() - paired_old_width));
        maximum_delta = maximum_delta.min(-(paired_column.min_width() - paired_old_width));
        let applied = delta.clamp(minimum_delta, maximum_delta);
        widths[index] = old_width + applied;
        widths[paired_index] = paired_old_width - applied;
    } else {
        let other_width = widths
            .iter()
            .enumerate()
            .filter(|(other_index, _)| *other_index != index)
            .map(|(_, width)| *width)
            .sum::<f32>();
        maximum_delta = maximum_delta.min(available_width - other_width - old_width);
        maximum_delta = maximum_delta.max(minimum_delta);
        widths[index] = old_width + delta.clamp(minimum_delta, maximum_delta);
    }
    if automatic_description && column != CommitGraphColumn::Description {
        widths[CommitGraphColumn::Description.index()] = 0.0;
    }
    widths
}

fn reset_column_widths(
    widths: [f32; 6],
    column: CommitGraphColumn,
    available_width: f32,
) -> [f32; 6] {
    let automatic_description = widths[CommitGraphColumn::Description.index()] <= 0.0;
    let mut widths = resolved_column_widths(widths, available_width);
    widths = resize_column_widths(widths, column, 0.0, available_width);
    if column == CommitGraphColumn::Description {
        widths[column.index()] = 0.0;
        return widths;
    }

    let index = column.index();
    let target = DEFAULT_COLUMN_WIDTHS[index];
    let current = widths[index];
    if column == CommitGraphColumn::Commit {
        widths = resize_column_widths(widths, column, target - current, available_width);
    } else {
        let paired_column = match column {
            CommitGraphColumn::Ref | CommitGraphColumn::Graph => CommitGraphColumn::Description,
            CommitGraphColumn::Date => CommitGraphColumn::Author,
            CommitGraphColumn::Author => CommitGraphColumn::Commit,
            CommitGraphColumn::Description | CommitGraphColumn::Commit => unreachable!(),
        };
        let paired_index = paired_column.index();
        let paired_current = widths[paired_index];
        let delta = target - current;
        let minimum_delta =
            (column.min_width() - current).max(-(paired_column.max_width() - paired_current));
        let maximum_delta =
            (column.max_width() - current).min(-(paired_column.min_width() - paired_current));
        let applied = delta.clamp(minimum_delta, maximum_delta);
        widths[index] = current + applied;
        widths[paired_index] = paired_current - applied;
    }
    if automatic_description {
        widths[CommitGraphColumn::Description.index()] = 0.0;
    }
    widths
}

#[derive(Clone)]
pub(crate) struct AuthorFilterItem {
    author: CommitAuthor,
}

impl SearchableListItem for AuthorFilterItem {
    type Value = String;

    fn title(&self) -> gpui_kit::SharedString {
        author_filter_label(&self.author).into()
    }

    fn matches(&self, query: &str) -> bool {
        self.author.matches_query(query)
    }

    fn render(
        &self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::App,
    ) -> impl gpui_kit::IntoElement {
        let label = author_filter_label(&self.author);
        div()
            .id(gpui_kit::SharedString::from(format!(
                "commit-author-option:{}",
                self.author.identity
            )))
            .aria_label(label.clone())
            .child(label)
    }

    fn value(&self) -> &Self::Value {
        &self.author.identity
    }
}

pub(crate) type AuthorFilterComboboxState = ComboboxState<SearchableVec<AuthorFilterItem>>;

fn author_filter_label(author: &CommitAuthor) -> String {
    let name = if author.name.is_empty() {
        crate::t!("graph.unknown_author").to_string()
    } else {
        author.name.clone()
    };
    if author.email.is_empty() {
        if author.commit_count == 1 {
            crate::t!("graph.author_one_commit", name = name).to_string()
        } else {
            crate::t!(
                "graph.author_commit_count",
                name = name,
                count = author.commit_count
            )
            .to_string()
        }
    } else if author.commit_count == 1 {
        crate::t!(
            "graph.author_one_commit_detail",
            name = name,
            email = author.email
        )
        .to_string()
    } else {
        crate::t!(
            "graph.author_detail",
            name = name,
            email = author.email,
            count = author.commit_count
        )
        .to_string()
    }
}

pub(crate) fn author_filter_scope_is_active(
    app: &GitHunk,
    cx: &gpui_kit::App,
    scope: &(u64, PathBuf),
) -> bool {
    app.active_tab().is_some_and(|tab| {
        let tab = tab.read(cx);
        tab.id == scope.0 && tab.active_worktree == scope.1
    })
}

fn author_filter_state(
    app: &mut GitHunk,
    cx: &mut gpui_kit::Context<GitHunk>,
    window: &mut gpui_kit::Window,
    tab: &gpui_kit::Entity<RepoTab>,
) -> (gpui_kit::Entity<AuthorFilterComboboxState>, (u64, PathBuf)) {
    let scope = {
        let tab = tab.read(cx);
        (tab.id, tab.active_worktree.clone())
    };
    if let Some(state) = app.commit_author_filter_comboboxes.get(&scope) {
        return (state.clone(), scope);
    }

    let authors = tab.read(cx).commit_authors();
    let items = authors
        .iter()
        .cloned()
        .map(|author| AuthorFilterItem { author })
        .collect::<Vec<_>>();
    let selected = tab.read(cx).selected_commit_author_identities();
    let indices = selected
        .iter()
        .filter_map(|identity| {
            items
                .iter()
                .position(|item| &item.author.identity == identity)
                .map(|index| IndexPath::default().row(index))
        })
        .collect::<Vec<_>>();
    let state = cx.new(|state_cx| {
        ComboboxState::new(SearchableVec::new(items), indices, window, state_cx)
            .multiple(true)
            .searchable(true)
    });
    let subscription_scope = scope.clone();
    let subscription = cx.subscribe(
        &state,
        move |app, _, event: &ComboboxEvent<SearchableVec<AuthorFilterItem>>, cx| {
            if let ComboboxEvent::Change(values) = event {
                app.set_commit_author_filter_for_scope(&subscription_scope, values, cx);
            }
        },
    );
    app.commit_author_filter_comboboxes
        .insert(scope.clone(), state.clone());
    app.commit_author_filter_subscriptions
        .insert(scope.clone(), subscription);
    (state, scope)
}

fn author_filter_control(
    app: &mut GitHunk,
    cx: &mut gpui_kit::Context<GitHunk>,
    window: &mut gpui_kit::Window,
    tab: gpui_kit::Entity<RepoTab>,
) -> AnyElement {
    let (state, scope) = author_filter_state(app, cx, window, &tab);
    let authors = tab.read(cx).commit_authors();
    // `commit_authors` is cached per history, so pointer identity tells us
    // whether the dropdown items are stale without rebuilding a key list on
    // every frame.
    let authors_changed = app
        .commit_author_filter_authors
        .get(&scope)
        .is_none_or(|cached| !Arc::ptr_eq(cached, &authors));
    if authors_changed {
        let items = authors
            .iter()
            .cloned()
            .map(|author| AuthorFilterItem { author })
            .collect::<Vec<_>>();
        state.update(cx, |state, cx| {
            state.set_items(SearchableVec::new(items), window, cx)
        });
        app.commit_author_filter_authors
            .insert(scope.clone(), authors.clone());
    }
    let selected = tab.read(cx).selected_commit_author_identities();
    let current = state.read(cx).selected_values();
    if current != selected {
        state.update(cx, |state, cx| {
            state.set_selected_values(&selected, window, cx)
        });
    }
    let disabled = tab.read(cx).commit_authors().is_empty();
    let trigger_id = format!("commit-author-filter-control:{}", scope.0);
    let clear_state = state.downgrade();
    let clear_id = format!(
        "commit-author-filter-clear:{}:{}",
        scope.0,
        scope.1.display()
    );

    Combobox::new(&state)
        .xsmall()
        .appearance(false)
        .disabled(disabled)
        .menu_width(px(320.))
        .menu_max_h(px(360.))
        .search_placeholder(crate::t!("graph.filter_by_author").to_string())
        .render_trigger(move |trigger, _, _| {
            Button::new(trigger_id.clone())
                .label(crate::t!("graph.author").to_string())
                .icon(Icon::new(AssetIconName::Funnel))
                .dropdown_caret(true)
                .xsmall()
                .ghost()
                .selected(!trigger.selection().is_empty())
                .on_click(|_, _, _| {})
                .into_any_element()
        })
        .footer(move |_, _| {
            let clear_id = clear_id.clone();
            let clear_state = clear_state.clone();
            div()
                .id("commit-author-filter-clear")
                .flex()
                .justify_center()
                .child(
                    Button::new(clear_id)
                        .label(crate::t!("graph.clear_author_filter").to_string())
                        .xsmall()
                        .ghost()
                        .on_click(move |_, _, cx| {
                            if let Some(state) = clear_state.upgrade() {
                                state.update(cx, |state, cx| state.clear_selection(cx));
                            }
                        }),
                )
                .into_any_element()
        })
        .into_any_element()
}

fn column_header(
    widths: [f32; 6],
    colors: ThemeColor,
    author_filter: AnyElement,
    rem_size: gpui_kit::Pixels,
) -> AnyElement {
    let labels = [
        crate::t!("graph.column_ref").to_string(),
        String::new(),
        crate::t!("graph.column_description").to_string(),
        crate::t!("graph.column_date").to_string(),
        crate::t!("graph.column_author").to_string(),
        crate::t!("graph.column_commit").to_string(),
    ];
    let columns = [
        CommitGraphColumn::Ref,
        CommitGraphColumn::Graph,
        CommitGraphColumn::Description,
        CommitGraphColumn::Date,
        CommitGraphColumn::Author,
        CommitGraphColumn::Commit,
    ];
    let mut author_filter = Some(author_filter);
    div()
        .h_8()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(COLUMN_GAP))
        .bg(colors.sidebar)
        .border_b_1()
        .border_color(colors.border)
        .children(columns.into_iter().enumerate().map(|(index, column)| {
            div()
                .w(px(widths[column.index()]))
                .h_full()
                .flex_shrink_0()
                .flex()
                .items_center()
                .when(index + 1 < columns.len(), |this| {
                    this.border_r_1().border_color(colors.border)
                })
                .child({
                    let label = div()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .text_color(colors.muted_foreground)
                        .whitespace_nowrap()
                        .child(labels[index].clone());
                    match column {
                        CommitGraphColumn::Ref => label.pl(refs_inset(rem_size)).into_any_element(),
                        CommitGraphColumn::Commit => label
                            .id("commit-graph-commit-header-label")
                            .test_support()
                            .w(column_text_width(
                                widths,
                                CommitGraphColumn::Commit,
                                rem_size,
                            ))
                            .truncate()
                            .into_any_element(),
                        CommitGraphColumn::Author => {
                            author_filter.take().unwrap_or(label.into_any_element())
                        }
                        _ => label.into_any_element(),
                    }
                })
        }))
        .into_any_element()
}

fn horizontal_scroll_indicator(
    left: gpui_kit::Pixels,
    viewport_width: gpui_kit::Pixels,
    graph_width: gpui_kit::Pixels,
    offset_x: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
) -> AnyElement {
    let (thumb_left, thumb_width) =
        horizontal_scroll_indicator_geometry(viewport_width, graph_width, offset_x);
    div()
        .absolute()
        .left(left)
        .bottom_0()
        .w(viewport_width)
        .h_px()
        .id("commit-graph-horizontal-scroll")
        .debug_selector(|| "commit-graph-horizontal-scroll".into())
        .test_support()
        .child(
            div()
                .absolute()
                .left(thumb_left)
                .bottom_0()
                .h_px()
                .w(thumb_width)
                .bg(color),
        )
        .into_any_element()
}

fn horizontal_scroll_indicator_geometry(
    viewport_width: gpui_kit::Pixels,
    graph_width: gpui_kit::Pixels,
    offset_x: gpui_kit::Pixels,
) -> (gpui_kit::Pixels, gpui_kit::Pixels) {
    if graph_width <= viewport_width {
        return (px(0.0), viewport_width);
    }
    let graph_width = f32::from(graph_width);
    let viewport_width = f32::from(viewport_width);
    let thumb_width = viewport_width * viewport_width / graph_width;
    let max_offset = graph_width - viewport_width;
    let thumb_left = (-f32::from(offset_x) / max_offset) * (viewport_width - thumb_width);
    (px(thumb_left), px(thumb_width))
}

fn history_row_background(
    index: usize,
    highlight: Option<CommitHighlight>,
    is_search_match: bool,
    hovered: bool,
    colors: ThemeColor,
) -> gpui_kit::Hsla {
    if is_search_match {
        colors.list_active
    } else if highlight == Some(CommitHighlight::Base) {
        colors.info.opacity(0.16)
    } else if highlight == Some(CommitHighlight::Target) {
        colors.success.opacity(0.16)
    } else if highlight == Some(CommitHighlight::Selected) {
        colors.accent
    } else if hovered {
        colors.list_hover.opacity(0.45)
    } else if index % 2 == 1 {
        colors.list_even.opacity(0.35)
    } else {
        colors.background
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_history(
    bounds: Bounds<gpui_kit::Pixels>,
    commits: &Arc<git_core::CommitHistory>,
    layout: &Arc<GraphLayout>,
    selected: &SelectedCommits,
    hovered: Option<HoveredCommit>,
    comparison_pair: Option<git_core::CommitPair>,
    search_match: Option<[u8; 20]>,
    author_filter_active: bool,
    author_filter_matches: &HashSet<[u8; 20]>,
    colors: ThemeColor,
    offset_y: f32,
    horizontal_scroll: gpui_kit::ScrollHandle,
    row_height: gpui_kit::Pixels,
    column_widths: [f32; 6],
    graph_viewport_width: gpui_kit::Pixels,
    lane_step: gpui_kit::Pixels,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    let offset_y = px(offset_y);
    // Rows are painted from a manually applied offset, which is fractional
    // while a trackpad scroll is in flight. Landing every row between pixels
    // makes each segment's anti-aliased edges move from frame to frame, so the
    // graph appears to drift; snapping the row grid to physical pixels keeps
    // the lines and nodes still while the list scrolls.
    let offset_y = snapped_row_offset(bounds.origin.y, offset_y, window.scale_factor());
    let offset_x = horizontal_scroll.offset().x;
    let viewport_height = bounds.size.height;
    let visible_rows =
        visible_row_range(offset_y, viewport_height, row_height, commits.commits.len());
    let first_row = visible_rows.start;
    let last_row = visible_rows.end;
    // Glyph culling in `ShapedLine::paint` keys off the line box, so a row that
    // is scrolled past the top edge still needs the clip rect it is drawn into.
    let clip_top = window.content_mask().bounds.top();
    let refs_left = bounds.origin.x + refs_inset(window.rem_size());
    let ref_width = px(column_widths[CommitGraphColumn::Ref.index()]);
    let graph_origin_x = bounds.origin.x + ref_width + px(COLUMN_GAP);
    let graph_left = graph_origin_x + offset_x;
    let details_left = column_text_left(bounds, column_widths, CommitGraphColumn::Description);
    let date_left = column_text_left(bounds, column_widths, CommitGraphColumn::Date);
    let author_left = column_text_left(bounds, column_widths, CommitGraphColumn::Author);
    let table_right = table_right_from_widths(column_widths);
    let oid_left = column_text_left(bounds, column_widths, CommitGraphColumn::Commit);
    let table_width = table_right;

    window.paint_quad(fill(bounds, colors.background));
    let lane_palette = lane_palette(colors);
    let row_radius = cx.theme().radius;
    let graph_metrics = GraphMetrics::new(row_height, lane_step);
    let mut curves = CurveBuffers::new(layout.color_count);
    let scale_factor = window.scale_factor();
    // The rectangle the graph is allowed to paint into: the column's slice of
    // the body. Everything the graph draws is masked to it, so it is also the
    // reference for deciding whether a node's halo would be clipped.
    let graph_viewport = Bounds::new(
        point(graph_origin_x, bounds.top()),
        size(graph_viewport_width, bounds.size.height),
    );
    let lane_step = px(snap_physical_pixels(f32::from(lane_step), scale_factor));
    let lane_origin = snapped_lane_origin(graph_left, scale_factor);
    let lane_x = |lane: LaneIndex| lane_origin + lane_step * f32::from(lane);
    let lane_visible = |lane: LaneIndex| {
        let x = lane_x(lane);
        x >= graph_viewport.left() - px(12.0) && x <= graph_viewport.right() + px(12.0)
    };
    let visuals = |index: usize| -> RowVisuals {
        let commit = &commits.commits[index];
        let is_selected = selected.contains(commit.oid);
        let is_hovered =
            hovered.is_some_and(|hovered| hovered.index == index && hovered.oid == commit.oid);
        let highlight = if comparison_pair.is_some_and(|pair| pair.base == commit.oid) {
            Some(CommitHighlight::Base)
        } else if comparison_pair.is_some_and(|pair| pair.target == commit.oid) {
            Some(CommitHighlight::Target)
        } else if is_selected {
            Some(CommitHighlight::Selected)
        } else {
            None
        };
        let is_search_match = search_match == Some(commit.oid);
        let is_dimmed = author_filter_active
            && !author_filter_matches.contains(&commit.oid)
            && highlight.is_none()
            && !is_search_match;
        RowVisuals {
            highlight,
            is_selected,
            opacity: if is_dimmed { 0.28 } else { 1.0 },
            background: history_row_background(
                index,
                highlight,
                is_search_match,
                is_hovered,
                colors,
            ),
            is_search_match,
        }
    };

    // Row fills first: the lane runs are painted as one pass over every row, so
    // each row has to be filled before that pass starts.
    for index in first_row..last_row {
        let row_bounds = history_row_bounds(bounds, index, row_height, offset_y);
        let row_bounds = Bounds::new(row_bounds.origin, size(table_width, row_height));
        let row_radius = row_radius.min(row_height / 4.0);
        let painted_row_bounds = Bounds::new(
            point(row_bounds.origin.x + px(4.0), row_bounds.origin.y + px(1.0)),
            size(
                (row_bounds.size.width - px(8.0)).max(px(0.0)),
                row_height - px(2.0),
            ),
        );
        let visuals = visuals(index);
        window.paint_quad(
            fill(painted_row_bounds, visuals.background).corner_radii(Corners::all(row_radius)),
        );
        if visuals.is_search_match {
            window.paint_quad(fill(
                Bounds::new(row_bounds.origin, size(px(2.0), row_height)),
                colors.primary,
            ));
        }
    }

    // Straight lane runs, merged across rows. A lane crossing ten rows used to
    // be ten quads whose anti-aliased edges met at every row boundary; the
    // stacked half coverage left a faint seam that travelled with the scroll.
    // Painting the whole span as one quad leaves only the edges where the graph
    // genuinely bends.
    window.with_content_mask(
        Some(graph_column_mask(
            bounds,
            graph_origin_x,
            graph_viewport_width,
        )),
        |window| {
            let mut runs = LaneRuns::new(layout.lane_count);
            let line_width = graph_metrics.line_width;
            let mut out = |run: LaneRun| {
                paint_vertical_line(window, run.x, run.top, run.bottom, run.color, line_width);
            };
            for index in first_row..last_row {
                let row = &layout.rows[index];
                let row_bounds = history_row_bounds(bounds, index, row_height, offset_y);
                let (top, center, bottom) =
                    graph_row_geometry(row_bounds, graph_metrics, scale_factor);
                let opacity = visuals(index).opacity;
                let color_of = |lane: LaneIndex| {
                    lane_color(layout.lane_color(lane), &lane_palette).opacity(opacity)
                };
                for lane in &row.through_lanes {
                    if lane_visible(*lane) {
                        runs.push(
                            &mut out,
                            index,
                            *lane,
                            lane_x(*lane),
                            color_of(*lane),
                            top,
                            bottom,
                        );
                    }
                }
                for lane in &row.incoming_lanes {
                    if *lane == row.lane && (lane_visible(*lane) || lane_visible(row.lane)) {
                        runs.push(
                            &mut out,
                            index,
                            *lane,
                            lane_x(*lane),
                            color_of(*lane),
                            top,
                            center,
                        );
                    }
                }
                for lane in &row.outgoing_lanes {
                    if *lane == row.lane && (lane_visible(*lane) || lane_visible(row.lane)) {
                        runs.push(
                            &mut out,
                            index,
                            *lane,
                            lane_x(*lane),
                            color_of(*lane),
                            center,
                            bottom,
                        );
                    }
                }
                runs.end_row(index, &mut out);
            }
            runs.finish(&mut out);
        },
    );

    for index in first_row..last_row {
        let commit = &commits.commits[index];
        let visuals = visuals(index);
        let row_bounds = history_row_bounds(bounds, index, row_height, offset_y);
        let row_bounds = Bounds::new(row_bounds.origin, size(table_width, row_height));
        let row_radius = row_radius.min(row_height / 4.0);
        let text = fitted_commit_text(
            commit,
            column_widths,
            window.rem_size(),
            lane_color(usize::from(layout.rows[index].color), &lane_palette)
                .opacity(visuals.opacity),
            colors,
            visuals.is_selected,
            visuals.opacity,
            author_filter_active,
            visuals.opacity < 1.0,
            window,
        );
        if let Some(reference) = &text.refs {
            paint_tag(
                reference,
                Bounds::new(
                    point(refs_left, row_bounds.origin.y),
                    size(
                        reference.max_width + px(TAG_HORIZONTAL_PADDING * 2.0),
                        row_height,
                    ),
                ),
                lane_color(usize::from(layout.rows[index].color), &lane_palette)
                    .opacity(visuals.opacity),
                row_radius,
                clip_top,
                window,
                cx,
            );
        }
        let graph_mask = graph_row_mask(bounds, row_bounds, graph_origin_x, graph_viewport_width);
        window.with_content_mask(Some(graph_mask), |window| {
            paint_graph_row(
                row_bounds,
                graph_viewport,
                &layout.rows[index],
                &layout.lane_colors,
                lane_step,
                graph_left,
                visuals.highlight,
                visuals.opacity,
                colors,
                visuals.background,
                &lane_palette,
                graph_metrics,
                &mut curves,
                window,
            );
        });
        paint_text(
            &text.subject,
            point(details_left, row_bounds.origin.y),
            row_height,
            clip_top,
            window,
            cx,
        );
        paint_text(
            &text.date,
            point(date_left, row_bounds.origin.y),
            row_height,
            clip_top,
            window,
            cx,
        );
        paint_text(
            &text.author,
            point(author_left, row_bounds.origin.y),
            row_height,
            clip_top,
            window,
            cx,
        );
        paint_text(
            &text.commit,
            point(oid_left, row_bounds.origin.y),
            row_height,
            clip_top,
            window,
            cx,
        );
    }
}

/// The per-row paint inputs that several passes need to agree on.
#[derive(Clone, Copy)]
struct RowVisuals {
    highlight: Option<CommitHighlight>,
    is_selected: bool,
    opacity: f32,
    background: gpui_kit::Hsla,
    is_search_match: bool,
}

fn graph_column_mask(
    viewport: Bounds<gpui_kit::Pixels>,
    graph_left: gpui_kit::Pixels,
    graph_width: gpui_kit::Pixels,
) -> gpui_kit::ContentMask<gpui_kit::Pixels> {
    gpui_kit::ContentMask {
        bounds: Bounds::new(
            point(graph_left, viewport.top()),
            size(graph_width, viewport.size.height),
        ),
    }
}

fn graph_row_mask(
    viewport: Bounds<gpui_kit::Pixels>,
    row: Bounds<gpui_kit::Pixels>,
    graph_left: gpui_kit::Pixels,
    graph_width: gpui_kit::Pixels,
) -> gpui_kit::ContentMask<gpui_kit::Pixels> {
    let column = graph_column_mask(viewport, graph_left, graph_width);
    gpui_kit::ContentMask {
        bounds: column.bounds.intersect(&row),
    }
}

/// A row's top, node centre and bottom, all on the physical pixel grid.
///
/// The lane runs and the per-row bends both derive their y from this, so the
/// two passes cannot disagree about where a row starts or ends.
fn graph_row_geometry(
    bounds: Bounds<gpui_kit::Pixels>,
    metrics: GraphMetrics,
    scale_factor: f32,
) -> (gpui_kit::Pixels, gpui_kit::Pixels, gpui_kit::Pixels) {
    let top = px(snap_physical_pixels(
        f32::from(bounds.origin.y),
        scale_factor,
    ));
    let bottom = top + metrics.row_height;
    let center = px(snap_physical_pixels(
        f32::from(top) + f32::from(metrics.row_height) / 2.0,
        scale_factor,
    ));
    (top, center, bottom)
}

/// Whether a halo centred at `center` is far enough inside `viewport` to be
/// painted whole.
///
/// Nodes are clipped by the viewport mask all the time — the list scrolls by
/// fractions of a row and the graph column can be scrolled sideways — and a
/// clipped node showing half a disc is correct. A clipped *halo* is not: it is
/// the row's background colour, so its surviving part eats the lane beside the
/// node and leaves a blank segment right at the edge.
fn halo_fits_viewport(
    center: gpui_kit::Point<gpui_kit::Pixels>,
    halo: gpui_kit::Pixels,
    viewport: Bounds<gpui_kit::Pixels>,
) -> bool {
    center.x - halo >= viewport.left()
        && center.x + halo <= viewport.right()
        && center.y - halo >= viewport.top()
        && center.y + halo <= viewport.bottom()
}

/// An open straight run of one lane.
#[derive(Clone, Copy)]
struct LaneRun {
    x: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    top: gpui_kit::Pixels,
    bottom: gpui_kit::Pixels,
}

/// Merges a lane's straight segments across consecutive rows into single quads.
///
/// The graph is painted a row at a time, so a lane that crosses forty rows used
/// to be painted as forty adjacent quads. Their anti-aliased edges only ever met
/// halfway, and the stacked coverage left a faint seam at every row boundary —
/// visible as a line that flickers or steps while the list scrolls. Extending an
/// open run instead paints the whole span once, so the only edges left are the
/// ones where the graph genuinely bends or a node interrupts it.
struct LaneRuns {
    runs: Vec<Option<LaneRun>>,
    /// Row index that last touched each lane, used to drop runs the current row
    /// did not extend.
    last_row: Vec<usize>,
    /// Whether the lane currently has an entry in `open`, so a run that is
    /// flushed and restarted within one row is not queued twice.
    open_flags: Vec<bool>,
    open: Vec<LaneIndex>,
}

impl LaneRuns {
    fn new(lane_count: usize) -> Self {
        Self {
            runs: vec![None; lane_count],
            last_row: vec![usize::MAX; lane_count],
            open_flags: vec![false; lane_count],
            open: Vec::new(),
        }
    }

    /// Records one straight segment of `lane` on `row`, growing the open run
    /// when the segment continues it and handing it to `out` otherwise.
    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        out: &mut impl FnMut(LaneRun),
        row: usize,
        lane: LaneIndex,
        x: gpui_kit::Pixels,
        color: gpui_kit::Hsla,
        top: gpui_kit::Pixels,
        bottom: gpui_kit::Pixels,
    ) {
        if bottom <= top {
            return;
        }
        let index = usize::from(lane);
        if index >= self.runs.len() {
            self.runs.resize(index + 1, None);
            self.last_row.resize(index + 1, usize::MAX);
            self.open_flags.resize(index + 1, false);
        }
        if let Some(run) = self.runs[index].take() {
            // The node's own lane can arrive twice in one row (as a through
            // lane and as the node's connector); the extra segment is already
            // inside the open run.
            if top >= run.top && bottom <= run.bottom {
                self.runs[index] = Some(run);
                return;
            }
            if run.color == color && top <= run.bottom && bottom >= run.bottom {
                self.runs[index] = Some(LaneRun { bottom, ..run });
                self.mark_open(row, index);
                return;
            }
            out(run);
        }
        self.runs[index] = Some(LaneRun {
            x,
            color,
            top,
            bottom,
        });
        self.mark_open(row, index);
    }

    fn mark_open(&mut self, row: usize, index: usize) {
        self.last_row[index] = row;
        if !self.open_flags[index] {
            self.open_flags[index] = true;
            self.open.push(index as LaneIndex);
        }
    }

    /// Closes every run the row did not extend, so lanes that stop at a row
    /// boundary are painted before the next row starts.
    fn end_row(&mut self, row: usize, out: &mut impl FnMut(LaneRun)) {
        let mut kept = 0;
        for cursor in 0..self.open.len() {
            let lane = self.open[cursor];
            if self.last_row[usize::from(lane)] == row {
                self.open[kept] = lane;
                kept += 1;
            } else {
                self.open_flags[usize::from(lane)] = false;
                if let Some(run) = self.runs[usize::from(lane)].take() {
                    out(run);
                }
            }
        }
        self.open.truncate(kept);
    }

    fn finish(&mut self, out: &mut impl FnMut(LaneRun)) {
        for lane in std::mem::take(&mut self.open) {
            self.open_flags[usize::from(lane)] = false;
            if let Some(run) = self.runs[usize::from(lane)].take() {
                out(run);
            }
        }
    }
}

/// Paints the parts of a row that cannot be shared across rows: the bends into
/// and out of the node, and the node itself. The straight lane runs are painted
/// once for the whole viewport by [`LaneRuns`].
///
/// Nodes are only painted when they fit inside `viewport`. Rows scroll
/// continuously, so the first and last visible rows are usually cut in half; a
/// node clipped by the edge becomes a stub, and the surviving sliver of its
/// background-coloured halo erases the lane beside it, which reads as a blank
/// segment in the graph at the edge of the list.
#[allow(clippy::too_many_arguments)]
fn paint_graph_row(
    bounds: Bounds<gpui_kit::Pixels>,
    viewport: Bounds<gpui_kit::Pixels>,
    row: &GraphRow,
    lane_colors: &[usize],
    lane_step: gpui_kit::Pixels,
    left: gpui_kit::Pixels,
    highlight: Option<CommitHighlight>,
    opacity: f32,
    colors: ThemeColor,
    background: gpui_kit::Hsla,
    lane_palette: &[gpui_kit::Hsla; 8],
    metrics: GraphMetrics,
    curves: &mut CurveBuffers,
    window: &mut gpui_kit::Window,
) {
    let scale_factor = window.scale_factor();
    let (row_top, center_y, bottom_y) = graph_row_geometry(bounds, metrics, scale_factor);
    // A lane's x must sit on a physical pixel too, otherwise neighbouring
    // lanes alternate between two and three device pixels wide.
    let lane_step = px(snap_physical_pixels(f32::from(lane_step), scale_factor));
    let lane_origin = snapped_lane_origin(left, scale_factor);
    let lane_x = |lane: LaneIndex| lane_origin + lane_step * f32::from(lane);
    let lane_color = |color: usize| lane_color(color, lane_palette).opacity(opacity);
    let visible = |lane: LaneIndex| {
        let x = lane_x(lane);
        x >= viewport.left() - px(12.0) && x <= viewport.right() + px(12.0)
    };
    // A lane keeps its color for its whole lifetime, so the layout only tracks
    // the lane and the paint pass resolves the color from it.
    let color_of = |lane: LaneIndex| {
        lane_colors
            .get(usize::from(lane))
            .copied()
            .unwrap_or_default()
    };

    for lane in &row.incoming_lanes {
        if *lane == row.lane || (!visible(*lane) && !visible(row.lane)) {
            continue;
        }
        push_incoming_bend(
            curves,
            color_of(*lane),
            lane_x(*lane),
            lane_x(row.lane),
            row_top,
            center_y,
            metrics,
        );
    }
    for lane in &row.outgoing_lanes {
        if *lane == row.lane || (!visible(*lane) && !visible(row.lane)) {
            continue;
        }
        push_outgoing_bend(
            curves,
            color_of(*lane),
            lane_x(row.lane),
            lane_x(*lane),
            center_y,
            bottom_y,
            metrics,
        );
    }

    curves.paint(lane_color, window);

    let node_x = lane_x(row.lane);
    let node_color = lane_color(usize::from(row.color));
    let node = metrics.node_radius;
    let halo = metrics.halo_radius;
    // The node is always painted: the column and row masks clip it, and a
    // clipped node is exactly the half circle the scrolled edges should show.
    // The halo is different — it is painted in the row's background colour, so
    // whatever survives a clip erases the lane it lies on. That is what left a
    // blank segment next to every node the viewport cut in half, so the ring is
    // only painted when it fits inside the viewport whole.
    if let Some(highlight) = highlight {
        let color = match highlight {
            CommitHighlight::Selected => colors.accent_foreground,
            CommitHighlight::Base => colors.info,
            CommitHighlight::Target => colors.success,
        };
        paint_circle(window, node_x, center_y, px(8.0), color.opacity(0.45));
    }
    if halo_fits_viewport(point(node_x, center_y), halo, viewport) {
        paint_circle(window, node_x, center_y, halo, background);
    }
    paint_circle(window, node_x, center_y, node, node_color);
}

fn commit_node_radius(lane_step: gpui_kit::Pixels) -> gpui_kit::Pixels {
    px((f32::from(lane_step) * 0.34).clamp(5.0, 6.0))
}

#[derive(Clone, Copy)]
struct GraphMetrics {
    row_height: gpui_kit::Pixels,
    curve_height: gpui_kit::Pixels,
    curve_width: gpui_kit::Pixels,
    line_width: gpui_kit::Pixels,
    node_radius: gpui_kit::Pixels,
    halo_radius: gpui_kit::Pixels,
}

impl GraphMetrics {
    fn new(row_height: gpui_kit::Pixels, lane_step: gpui_kit::Pixels) -> Self {
        let curve_height = row_height / 3.0;
        let curve_width = (lane_step / 3.0).min(px(6.0));
        let node_radius = commit_node_radius(lane_step);
        Self {
            row_height,
            curve_height,
            curve_width,
            line_width: px(2.0),
            node_radius,
            halo_radius: node_radius + px(2.0),
        }
    }
}

struct CurveBuffers {
    color_count: usize,
    paths: Vec<Option<gpui_kit::PathBuilder>>,
}

impl CurveBuffers {
    fn new(color_count: usize) -> Self {
        Self {
            color_count,
            paths: Vec::new(),
        }
    }

    fn path_mut(&mut self, color: usize) -> &mut Option<gpui_kit::PathBuilder> {
        if self.paths.is_empty() {
            self.paths.extend((0..self.color_count).map(|_| None));
        }
        if color >= self.paths.len() {
            self.paths
                .extend((0..color + 1 - self.paths.len()).map(|_| None));
        }
        &mut self.paths[color]
    }

    fn paint(
        &mut self,
        lane_color: impl Fn(usize) -> gpui_kit::Hsla,
        window: &mut gpui_kit::Window,
    ) {
        for (color, path) in self.paths.iter_mut().enumerate() {
            if let Some(path) = path.take()
                && let Ok(path) = path.build()
            {
                window.paint_path(path, lane_color(color));
            }
        }
    }
}

#[cfg(test)]
#[derive(Default)]
struct FrameDates<'a> {
    entries: Vec<(&'a str, String)>,
}

#[cfg(test)]
impl<'a> FrameDates<'a> {
    fn get(&mut self, value: &'a str) -> &str {
        let key = value.get(..10).unwrap_or(value);
        if let Some(index) = self.entries.iter().position(|(source, _)| *source == key) {
            return &self.entries[index].1;
        }
        let formatted = format_date(value);
        self.entries.push((key, formatted));
        &self.entries.last().expect("date was just inserted").1
    }
}

fn short_oid_text<'a>(oid: &[u8; 20], buffer: &'a mut [u8; 7]) -> &'a str {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for (index, output) in buffer.iter_mut().enumerate() {
        let byte = oid[index / 2];
        *output = HEX[usize::from(if index % 2 == 0 {
            byte >> 4
        } else {
            byte & 0x0f
        })];
    }
    std::str::from_utf8(buffer).expect("short oid contains only ASCII hexadecimal digits")
}

fn format_date(value: &str) -> String {
    if value.len() < 10 {
        return value.to_owned();
    }
    let Some(prefix) = value.get(..10) else {
        return value.to_owned();
    };
    let month = match value.get(5..7) {
        Some("01") => crate::t!("graph.month.jan"),
        Some("02") => crate::t!("graph.month.feb"),
        Some("03") => crate::t!("graph.month.mar"),
        Some("04") => crate::t!("graph.month.apr"),
        Some("05") => crate::t!("graph.month.may"),
        Some("06") => crate::t!("graph.month.jun"),
        Some("07") => crate::t!("graph.month.jul"),
        Some("08") => crate::t!("graph.month.aug"),
        Some("09") => crate::t!("graph.month.sep"),
        Some("10") => crate::t!("graph.month.oct"),
        Some("11") => crate::t!("graph.month.nov"),
        Some("12") => crate::t!("graph.month.dec"),
        _ => return prefix.to_owned(),
    };
    let (Some(year), Some(day)) = (value.get(..4), value.get(8..10)) else {
        return prefix.to_owned();
    };
    crate::t!("graph.date", year = year, month = month, day = day).to_string()
}

fn paint_text(
    fitted: &FittedText,
    origin: gpui_kit::Point<gpui_kit::Pixels>,
    line_height: gpui_kit::Pixels,
    clip_top: gpui_kit::Pixels,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    if fitted.max_width <= px(0.0) || fitted.text.is_empty() {
        return;
    }
    paint_line(
        fitted,
        origin,
        line_height,
        Some(fitted.max_width),
        clip_top,
        window,
        cx,
    );
}

fn paint_tag(
    fitted: &FittedText,
    bounds: Bounds<gpui_kit::Pixels>,
    color: gpui_kit::Hsla,
    radius: gpui_kit::Pixels,
    clip_top: gpui_kit::Pixels,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    let width = fitted.line.width + px(TAG_HORIZONTAL_PADDING * 2.0);
    let height = px(20.0);
    let tag_bounds = Bounds::new(
        point(
            bounds.origin.x,
            bounds.origin.y + (bounds.size.height - height) / 2.0,
        ),
        size(width, height),
    );
    window.paint_quad(fill(tag_bounds, color.opacity(0.12)).corner_radii(Corners::all(radius)));
    paint_line(
        fitted,
        point(
            tag_bounds.origin.x + px(TAG_HORIZONTAL_PADDING),
            tag_bounds.origin.y,
        ),
        height,
        None,
        clip_top,
        window,
        cx,
    );
}

/// How far the paint origin has to move down for `ShapedLine::paint` to keep a
/// line that is scrolled halfway past the top edge.
///
/// The glyphs are centred in `line_height`, so the caller can trade origin for
/// line height without moving the text: subtracting twice the shift keeps every
/// glyph where it was. The result stays below half a line, which is what keeps
/// the remaining line height positive.
fn glyph_cull_shift(
    origin_y: gpui_kit::Pixels,
    line_height: gpui_kit::Pixels,
    clip_top: gpui_kit::Pixels,
) -> gpui_kit::Pixels {
    let hidden = clip_top - origin_y;
    if hidden <= px(0.0) {
        return px(0.0);
    }
    hidden.min(((line_height - px(1.0)) / 2.0).max(px(0.0)))
}

/// Paints shaped text, keeping the part of it that a scroll has not hidden yet.
///
/// Text can only be drawn through `ShapedLine::paint`, which decides per glyph
/// whether to draw it at all by intersecting a box with the clip rectangle —
/// and that box starts at the *line box* top, up to half a line above the first
/// inked pixel and barely as tall as the font. A row scrolled most of the way
/// past the top edge therefore loses every glyph of its text, ref pill label
/// included, while its quads (row fill, pill, node, lanes) survive as cleanly
/// clipped halves. That reads as a row whose description silently vanished, and
/// it is why the list edge used to show half a node but no half a line.
///
/// Moving the origin down by the amount [`glyph_cull_shift`] reports drags that
/// culling box back against the clip edge, and shortening the line by twice as
/// much leaves the baseline untouched, so the glyphs stay exactly where the row
/// put them.
fn paint_line(
    fitted: &FittedText,
    origin: gpui_kit::Point<gpui_kit::Pixels>,
    line_height: gpui_kit::Pixels,
    align_width: Option<gpui_kit::Pixels>,
    clip_top: gpui_kit::Pixels,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    let shift = glyph_cull_shift(origin.y, line_height, clip_top);
    fitted
        .line
        .paint(
            point(origin.x, origin.y + shift),
            line_height - shift * 2.0,
            TextAlign::Left,
            align_width,
            window,
            cx,
        )
        .ok();
}

#[derive(Clone)]
struct FittedText {
    line: gpui_kit::ShapedLine,
    text: String,
    truncated: bool,
    max_width: gpui_kit::Pixels,
}

impl FittedText {
    fn tooltip_text(&self) -> Option<&str> {
        (self.truncated && self.max_width > px(0.0)).then_some(self.text.as_str())
    }
}

struct PreparedCommitText {
    refs: Option<FittedText>,
    subject: FittedText,
    date: FittedText,
    author: FittedText,
    commit: FittedText,
}

impl PreparedCommitText {
    fn column(&self, column: CommitGraphTooltipColumn) -> Option<&FittedText> {
        match column {
            CommitGraphTooltipColumn::Ref => self.refs.as_ref(),
            CommitGraphTooltipColumn::Subject => Some(&self.subject),
            CommitGraphTooltipColumn::Date => Some(&self.date),
            CommitGraphTooltipColumn::Author => Some(&self.author),
            CommitGraphTooltipColumn::Commit => Some(&self.commit),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn fitted_commit_text(
    commit: &git_core::CommitInfo,
    column_widths: [f32; 6],
    rem_size: gpui_kit::Pixels,
    ref_color: gpui_kit::Hsla,
    colors: ThemeColor,
    selected: bool,
    content_opacity: f32,
    author_filter_active: bool,
    is_dimmed: bool,
    window: &mut gpui_kit::Window,
) -> PreparedCommitText {
    let subject = display_subject(&commit.subject);
    let date = format_date(&commit.authored_at);
    let mut short_oid = [0; 7];
    let short_oid = short_oid_text(&commit.oid, &mut short_oid);
    let author_matches = author_filter_active && !is_dimmed;
    PreparedCommitText {
        refs: commit.refs.first().map(|reference| {
            fit_text(
                reference,
                column_text_width(column_widths, CommitGraphColumn::Ref, rem_size),
                px(11.0),
                ref_color,
                gpui_kit::FontWeight::MEDIUM,
                window,
            )
        }),
        subject: fit_text(
            subject,
            column_text_width(column_widths, CommitGraphColumn::Description, rem_size),
            px(14.0),
            if selected {
                colors.accent_foreground
            } else {
                colors.foreground.opacity(content_opacity)
            },
            gpui_kit::FontWeight::MEDIUM,
            window,
        ),
        date: fit_text(
            &date,
            column_text_width(column_widths, CommitGraphColumn::Date, rem_size),
            px(12.0),
            colors.muted_foreground.opacity(content_opacity),
            gpui_kit::FontWeight::NORMAL,
            window,
        ),
        author: fit_text(
            &commit.author_name,
            column_text_width(column_widths, CommitGraphColumn::Author, rem_size),
            px(12.0),
            if author_matches {
                colors.foreground.opacity(content_opacity)
            } else {
                colors.muted_foreground.opacity(content_opacity)
            },
            if author_matches {
                gpui_kit::FontWeight::MEDIUM
            } else {
                gpui_kit::FontWeight::NORMAL
            },
            window,
        ),
        commit: fit_text(
            short_oid,
            column_text_width(column_widths, CommitGraphColumn::Commit, rem_size),
            px(12.0),
            colors.muted_foreground.opacity(content_opacity),
            gpui_kit::FontWeight::NORMAL,
            window,
        ),
    }
}

fn column_text_width(
    column_widths: [f32; 6],
    column: CommitGraphColumn,
    rem_size: gpui_kit::Pixels,
) -> gpui_kit::Pixels {
    let cell_width = px(column_widths[column.index()]);
    match column {
        CommitGraphColumn::Ref => ref_text_width(cell_width, rem_size),
        CommitGraphColumn::Commit => (cell_width - refs_inset(rem_size)).max(px(0.0)),
        _ => cell_width.max(px(0.0)),
    }
}

fn ref_text_width(cell_width: gpui_kit::Pixels, rem_size: gpui_kit::Pixels) -> gpui_kit::Pixels {
    (cell_width - refs_inset(rem_size) - px(COLUMN_GAP + TAG_HORIZONTAL_PADDING * 2.0)).max(px(0.0))
}

fn fit_text(
    text: &str,
    max_width: gpui_kit::Pixels,
    font_size: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    font_weight: gpui_kit::FontWeight,
    window: &mut gpui_kit::Window,
) -> FittedText {
    let run = TextRun {
        len: text.len(),
        font: gpui_kit::Font {
            weight: font_weight,
            ..Default::default()
        },
        color,
        ..Default::default()
    };
    let line =
        window
            .text_system()
            .shape_line(text.into(), font_size, std::slice::from_ref(&run), None);
    if line.width <= max_width || text.is_empty() {
        return FittedText {
            line,
            text: text.to_owned(),
            truncated: false,
            max_width,
        };
    }

    let (truncated_text, truncated_runs) = window
        .text_system()
        .line_wrapper(run.font.clone(), font_size)
        .truncate_line(
            text.into(),
            max_width,
            "…",
            std::slice::from_ref(&run),
            gpui_kit::TruncateFrom::End,
        );
    let line = window
        .text_system()
        .shape_line(truncated_text, font_size, &truncated_runs, None);
    if line.width <= max_width {
        return FittedText {
            line,
            text: text.to_owned(),
            truncated: true,
            max_width,
        };
    }

    if let Some(line) = fit_utf8_prefix(text, max_width, font_size, &run, window) {
        return FittedText {
            line,
            text: text.to_owned(),
            truncated: true,
            max_width,
        };
    }

    let ellipsis_run = TextRun {
        len: "…".len(),
        ..run.clone()
    };
    let ellipsis = window.text_system().shape_line(
        "…".into(),
        font_size,
        std::slice::from_ref(&ellipsis_run),
        None,
    );
    if ellipsis.width > max_width {
        let empty_run = TextRun { len: 0, ..run };
        return FittedText {
            line: window.text_system().shape_line(
                "".into(),
                font_size,
                std::slice::from_ref(&empty_run),
                None,
            ),
            text: text.to_owned(),
            truncated: true,
            max_width,
        };
    }

    FittedText {
        line: ellipsis,
        text: text.to_owned(),
        truncated: true,
        max_width,
    }
}

fn fit_utf8_prefix(
    text: &str,
    max_width: gpui_kit::Pixels,
    font_size: gpui_kit::Pixels,
    run: &TextRun,
    window: &mut gpui_kit::Window,
) -> Option<gpui_kit::ShapedLine> {
    for (end, _) in text.char_indices().rev() {
        if end == 0 {
            continue;
        }
        let candidate = format!("{}…", &text[..end]);
        let candidate_run = TextRun {
            len: candidate.len(),
            ..run.clone()
        };
        let line = window.text_system().shape_line(
            candidate.as_str().into(),
            font_size,
            std::slice::from_ref(&candidate_run),
            None,
        );
        if line.width <= max_width {
            return Some(line);
        }
    }
    None
}

fn paint_vertical_line(
    window: &mut gpui_kit::Window,
    x: gpui_kit::Pixels,
    top_y: gpui_kit::Pixels,
    bottom_y: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    width: gpui_kit::Pixels,
) {
    window.paint_quad(fill(
        Bounds::new(point(x - width / 2.0, top_y), size(width, bottom_y - top_y)),
        color,
    ));
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Bend {
    start: gpui_kit::Point<gpui_kit::Pixels>,
    control: gpui_kit::Point<gpui_kit::Pixels>,
    end: gpui_kit::Point<gpui_kit::Pixels>,
}

fn bend_geometry(
    from: gpui_kit::Point<gpui_kit::Pixels>,
    to: gpui_kit::Point<gpui_kit::Pixels>,
    metrics: GraphMetrics,
    incoming: bool,
) -> Bend {
    let curve_height = metrics.curve_height.min((to.y - from.y).abs());
    let curve_width = metrics.curve_width.min((to.x - from.x).abs());
    let direction = if to.x >= from.x { 1.0 } else { -1.0 };
    let (start, control, end) = if incoming {
        (
            point(from.x, to.y - curve_height),
            point(from.x, to.y),
            point(from.x + curve_width * direction, to.y),
        )
    } else {
        (
            point(to.x - curve_width * direction, from.y),
            point(to.x, from.y),
            point(to.x, from.y + curve_height),
        )
    };
    Bend {
        start,
        control,
        end,
    }
}

#[allow(clippy::too_many_arguments)]
fn push_bend(
    curves: &mut CurveBuffers,
    color: usize,
    from: gpui_kit::Point<gpui_kit::Pixels>,
    to: gpui_kit::Point<gpui_kit::Pixels>,
    metrics: GraphMetrics,
    incoming: bool,
) {
    let bend = bend_geometry(from, to, metrics, incoming);
    let path = curves.path_mut(color);
    let path = path.get_or_insert_with(|| gpui_kit::PathBuilder::stroke(metrics.line_width));
    path.move_to(from);
    path.line_to(bend.start);
    path.curve_to(bend.end, bend.control);
    path.line_to(to);
}

#[allow(clippy::too_many_arguments)]
fn push_incoming_bend(
    curves: &mut CurveBuffers,
    color: usize,
    from_x: gpui_kit::Pixels,
    to_x: gpui_kit::Pixels,
    top_y: gpui_kit::Pixels,
    center_y: gpui_kit::Pixels,
    metrics: GraphMetrics,
) {
    push_bend(
        curves,
        color,
        point(from_x, top_y),
        point(to_x, center_y),
        metrics,
        true,
    );
}

#[allow(clippy::too_many_arguments)]
fn push_outgoing_bend(
    curves: &mut CurveBuffers,
    color: usize,
    from_x: gpui_kit::Pixels,
    to_x: gpui_kit::Pixels,
    center_y: gpui_kit::Pixels,
    bottom_y: gpui_kit::Pixels,
    metrics: GraphMetrics,
) {
    push_bend(
        curves,
        color,
        point(from_x, center_y),
        point(to_x, bottom_y),
        metrics,
        false,
    );
}

fn paint_circle(
    window: &mut gpui_kit::Window,
    x: gpui_kit::Pixels,
    y: gpui_kit::Pixels,
    radius: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
) {
    window.paint_quad(
        fill(
            Bounds::new(
                point(x - radius, y - radius),
                size(radius * 2.0, radius * 2.0),
            ),
            color,
        )
        .corner_radii(Corners::all(radius)),
    );
}

fn display_subject(subject: &str) -> &str {
    ["A: ", "B: ", "[A] ", "[B] "]
        .into_iter()
        .find_map(|prefix| subject.strip_prefix(prefix))
        .unwrap_or(subject)
}

fn refs_inset(rem_size: gpui_kit::Pixels) -> gpui_kit::Pixels {
    rems(REFS_INSET_REMS).to_pixels(rem_size)
}

fn snap_physical_pixels(value: f32, scale_factor: f32) -> f32 {
    if !value.is_finite() || !scale_factor.is_finite() || scale_factor <= 0.0 {
        return value;
    }
    (value * scale_factor).round() / scale_factor
}

/// Offset that puts the first painted row on a physical pixel.
///
/// The scroll offset is fractional while a trackpad gesture is in flight, so
/// rows would otherwise land between pixels and every anti-aliased edge would
/// move from frame to frame. Snapping the grid keeps the graph still, and it
/// only ever nudges the content by less than one device pixel.
fn snapped_row_offset(
    canvas_top: gpui_kit::Pixels,
    offset_y: gpui_kit::Pixels,
    scale_factor: f32,
) -> gpui_kit::Pixels {
    let grid_top = snap_physical_pixels(f32::from(canvas_top) - f32::from(offset_y), scale_factor);
    canvas_top - px(grid_top)
}

/// Horizontal origin of lane 0, snapped so every lane lands on a whole pixel.
fn snapped_lane_origin(left: gpui_kit::Pixels, scale_factor: f32) -> gpui_kit::Pixels {
    px(snap_physical_pixels(
        f32::from(left) + LANE_INSET_LEFT + LANE_INSET_RIGHT,
        scale_factor,
    ))
}

fn history_row_bounds(
    canvas_bounds: Bounds<gpui_kit::Pixels>,
    index: usize,
    row_height: gpui_kit::Pixels,
    offset_y: gpui_kit::Pixels,
) -> Bounds<gpui_kit::Pixels> {
    Bounds::new(
        point(
            canvas_bounds.origin.x,
            canvas_bounds.origin.y + row_height * index as f32 - offset_y,
        ),
        size(canvas_bounds.size.width, row_height),
    )
}

fn visible_row_range(
    offset_y: gpui_kit::Pixels,
    viewport_height: gpui_kit::Pixels,
    row_height: gpui_kit::Pixels,
    commit_count: usize,
) -> std::ops::Range<usize> {
    if row_height <= px(0.0) || commit_count == 0 {
        return 0..0;
    }
    let first_row = (offset_y.max(px(0.0)) / row_height).floor() as usize;
    let last_row = ((offset_y.max(px(0.0)) + viewport_height) / row_height)
        .ceil()
        .min(commit_count as f32) as usize;
    first_row.min(commit_count)..last_row.max(first_row.min(commit_count))
}

fn scrolled_graph_offset(
    current: gpui_kit::Pixels,
    delta: gpui_kit::Pixels,
    max_offset: gpui_kit::Pixels,
) -> gpui_kit::Pixels {
    (current + delta).clamp(-max_offset.max(px(0.0)), px(0.0))
}

fn commit_at_position(
    position: gpui_kit::Point<gpui_kit::Pixels>,
    viewport: Bounds<gpui_kit::Pixels>,
    offset_y: f32,
    row_height: gpui_kit::Pixels,
    commit_count: usize,
) -> Option<usize> {
    if position.x < viewport.left()
        || position.x >= viewport.right()
        || position.y < viewport.top()
        || position.y >= viewport.bottom()
        || row_height <= px(0.0)
        || commit_count == 0
    {
        return None;
    }
    let local_y = f32::from(position.y - viewport.top()) + offset_y.max(0.0);
    let index = (local_y / f32::from(row_height)).floor() as usize;
    (index < commit_count).then_some(index)
}

fn hovered_commit_at_position(
    commits: &git_core::CommitHistory,
    position: gpui_kit::Point<gpui_kit::Pixels>,
    viewport: Bounds<gpui_kit::Pixels>,
    offset_y: f32,
    row_height: gpui_kit::Pixels,
) -> Option<HoveredCommit> {
    let index = commit_at_position(
        position,
        viewport,
        offset_y,
        row_height,
        commits.commits.len(),
    )?;
    Some(HoveredCommit {
        oid: commits.commits.get(index)?.oid,
        index,
    })
}

fn column_text_left(
    viewport: Bounds<gpui_kit::Pixels>,
    column_widths: [f32; 6],
    column: CommitGraphColumn,
) -> gpui_kit::Pixels {
    let index = column.index();
    viewport.left() + px(column_widths[..index].iter().sum::<f32>() + COLUMN_GAP * index as f32)
}

fn commit_graph_tooltip_trigger_id(tab_id: u64, target: CommitGraphTooltipTarget) -> String {
    let column = match target.column {
        CommitGraphTooltipColumn::Ref => "ref",
        CommitGraphTooltipColumn::Subject => "subject",
        CommitGraphTooltipColumn::Date => "date",
        CommitGraphTooltipColumn::Author => "author",
        CommitGraphTooltipColumn::Commit => "commit",
    };
    format!(
        "commit-graph-text-tooltip:{tab_id}:{:?}:{column}",
        target.commit.oid
    )
}

fn commit_graph_tooltip_trigger(
    tooltip: &CommitGraphTooltip,
    tab_id: u64,
    viewport: Bounds<gpui_kit::Pixels>,
) -> AnyElement {
    div()
        .absolute()
        .left(tooltip.bounds.origin.x - viewport.origin.x)
        .top(tooltip.bounds.origin.y - viewport.origin.y)
        .w(tooltip.bounds.size.width)
        .h(tooltip.bounds.size.height)
        .id(commit_graph_tooltip_trigger_id(tab_id, tooltip.target))
        .test_support()
        .debug_selector(|| "commit-graph-text-tooltip".into())
        .into_any_element()
}

fn commit_graph_tooltip_overlay(
    tooltip: &CommitGraphTooltip,
    tab_id: u64,
    max_width: gpui_kit::Pixels,
    max_height: gpui_kit::Pixels,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> AnyElement {
    let content_key = gpui_kit::ElementId::from((
        gpui_kit::ElementId::from(("commit-graph-tooltip-content", tab_id)),
        tooltip.text.clone(),
    ));
    let content_key =
        gpui_kit::ElementId::from((content_key, max_width.as_f32().to_bits().to_string()));
    let content_key =
        gpui_kit::ElementId::from((content_key, max_height.as_f32().to_bits().to_string()));
    let text = tooltip.text.clone();
    let content = window.use_keyed_state(content_key, cx, |_, _| {
        Tooltip::element(move |_, _| {
            div()
                .id("commit-graph-text-tooltip-content")
                .test_support()
                .debug_selector(|| "commit-graph-text-tooltip-content".into())
                .child(text.clone())
        })
        .max_w(max_width)
        .whitespace_normal()
    });
    deferred(
        TooltipPositioner::new(tooltip.bounds).child(
            div()
                .id("commit-graph-text-tooltip-popup")
                .test_support()
                .debug_selector(|| "commit-graph-text-tooltip-popup".into())
                .aria_label(tooltip.text.clone())
                .max_h(max_height)
                .overflow_y_scroll()
                .child(content),
        ),
    )
    .with_priority(COMMIT_GRAPH_TOOLTIP_PRIORITY)
    .into_any_element()
}

fn tooltip_target_bounds(
    viewport: Bounds<gpui_kit::Pixels>,
    index: usize,
    row_height: gpui_kit::Pixels,
    column_widths: [f32; 6],
    column: CommitGraphTooltipColumn,
    offset_y: gpui_kit::Pixels,
    rem_size: gpui_kit::Pixels,
) -> Bounds<gpui_kit::Pixels> {
    let graph_column = match column {
        CommitGraphTooltipColumn::Ref => CommitGraphColumn::Ref,
        CommitGraphTooltipColumn::Subject => CommitGraphColumn::Description,
        CommitGraphTooltipColumn::Date => CommitGraphColumn::Date,
        CommitGraphTooltipColumn::Author => CommitGraphColumn::Author,
        CommitGraphTooltipColumn::Commit => CommitGraphColumn::Commit,
    };
    let text_width = column_text_width(column_widths, graph_column, rem_size);
    let (left, width) = if column == CommitGraphTooltipColumn::Ref {
        (
            column_text_left(viewport, column_widths, graph_column) + refs_inset(rem_size),
            text_width + px(TAG_HORIZONTAL_PADDING * 2.0),
        )
    } else {
        (
            column_text_left(viewport, column_widths, graph_column),
            text_width,
        )
    };
    Bounds::new(
        point(left, viewport.top() + row_height * index as f32 - offset_y),
        size(width, row_height),
    )
}

fn tooltip_target_at_position(
    commits: &git_core::CommitHistory,
    position: gpui_kit::Point<gpui_kit::Pixels>,
    viewport: Bounds<gpui_kit::Pixels>,
    offset_y: f32,
    row_height: gpui_kit::Pixels,
    column_widths: [f32; 6],
    rem_size: gpui_kit::Pixels,
) -> Option<CommitGraphTooltipTarget> {
    let index = commit_at_position(
        position,
        viewport,
        offset_y,
        row_height,
        commits.commits.len(),
    )?;
    let commit = commits.commits.get(index)?;
    [
        CommitGraphTooltipColumn::Ref,
        CommitGraphTooltipColumn::Subject,
        CommitGraphTooltipColumn::Date,
        CommitGraphTooltipColumn::Author,
        CommitGraphTooltipColumn::Commit,
    ]
    .into_iter()
    .find_map(|column| {
        if column == CommitGraphTooltipColumn::Ref && commit.refs.is_empty() {
            return None;
        }
        let bounds = tooltip_target_bounds(
            viewport,
            index,
            row_height,
            column_widths,
            column,
            px(offset_y),
            rem_size,
        );
        (position.x >= bounds.left()
            && position.x < bounds.right()
            && position.y >= bounds.top()
            && position.y < bounds.bottom())
        .then_some(CommitGraphTooltipTarget {
            commit: HoveredCommit {
                oid: commit.oid,
                index,
            },
            column,
        })
    })
}

fn lane_palette(colors: ThemeColor) -> [gpui_kit::Hsla; 8] {
    [
        colors.blue,
        colors.red,
        colors.green,
        colors.yellow,
        colors.magenta,
        colors.cyan,
        colors.chart_1,
        colors.chart_2,
    ]
}

fn lane_color(color: usize, palette: &[gpui_kit::Hsla; 8]) -> gpui_kit::Hsla {
    palette[color % palette.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::InputEvent as _;
    use gpui_kit::test::TestWindowExt as _;

    fn test_history() -> git_core::CommitHistory {
        git_core::CommitHistory {
            commits: [[1; 20], [2; 20], [3; 20]]
                .into_iter()
                .map(|oid| git_core::CommitInfo {
                    oid,
                    parents: Default::default(),
                    author_name: String::new(),
                    author_email: String::new(),
                    authored_at: String::new(),
                    subject: String::new(),
                    refs: Vec::new(),
                })
                .collect(),
            ..Default::default()
        }
    }

    struct ShapingWindow;

    impl Render for ShapingWindow {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            div()
        }
    }

    fn with_shaping_window(
        cx: &mut gpui_kit::TestAppContext,
        test: impl FnOnce(&mut gpui_kit::Window),
    ) {
        cx.update(gpui_kit::init);
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(
                gpui_kit::WindowOptions {
                    window_bounds: Some(gpui_kit::WindowBounds::Windowed(
                        gpui_kit::Bounds::centered(None, size(px(400.0), px(200.0)), cx),
                    )),
                    ..Default::default()
                },
                cx,
                |_, cx| cx.new(|_| ShapingWindow),
            )
            .unwrap()
        });
        handle.update(cx, |_, window, _| test(window)).unwrap();
    }

    fn graph_history(count: usize) -> git_core::CommitHistory {
        git_core::CommitHistory {
            commits: (0..count)
                .map(|index| {
                    let oid = [index as u8; 20];
                    git_core::CommitInfo {
                        oid,
                        parents: if index + 1 < count {
                            vec![[index as u8 + 1; 20]]
                        } else {
                            Vec::new()
                        }
                        .into(),
                        author_name: "A commit author whose complete name must remain available"
                            .into(),
                        author_email: "author@example.com".into(),
                        authored_at: "2026-11-15T12:00:00Z".into(),
                        subject: format!(
                            "Commit {index} with a long subject that must truncate safely"
                        ),
                        refs: if index == 0 {
                            vec!["refs/heads/a-very-long-branch-name".into()]
                        } else {
                            Vec::new()
                        },
                    }
                })
                .collect(),
            ..Default::default()
        }
    }

    pub(super) fn mount_graph(
        cx: &mut gpui_kit::TestAppContext,
    ) -> (gpui_kit::Entity<GitHunk>, &mut gpui_kit::VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        });
        let history = graph_history(80);
        let layout = review_model::layout_graph(history.commits.iter().map(|commit| {
            (
                &commit.oid,
                commit.parents.as_slice(),
                commit.refs.as_slice(),
            )
        }));
        let (app, cx) = cx.add_window_view(move |window, cx| {
            let mut app = GitHunk::new(window, cx);
            let tab = cx.new(|_| RepoTab::new(1, PathBuf::from("/tmp/githunk-graph-test")));
            tab.update(cx, |tab, cx| {
                tab.apply_history(history, layout);
                cx.notify();
            });
            app.tabs.push(crate::AppTab::repository(1, tab));
            app.active_tab = Some(0);
            app
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        (app, cx)
    }

    fn move_graph_pointer(
        cx: &mut gpui_kit::VisualTestContext,
        position: gpui_kit::Point<gpui_kit::Pixels>,
    ) {
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position,
                    pressed_button: None,
                    modifiers: window.modifiers(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }

    fn assert_tooltip_popup_uses_trigger_bounds(
        cx: &mut gpui_kit::VisualTestContext,
        trigger: Bounds<gpui_kit::Pixels>,
    ) -> Bounds<gpui_kit::Pixels> {
        cx.update(|window, _| {
            let popup = window.find("commit-graph-text-tooltip-popup").bounds();
            let viewport = window.viewport_size();
            let margin = px(4.0);
            let expected_x = (trigger.center().x - popup.size.width / 2.0).clamp(
                margin,
                (viewport.width - popup.size.width - margin).max(margin),
            );
            let available_above = (trigger.top() - margin).max(px(0.0));
            let available_below = (viewport.height - margin - trigger.bottom()).max(px(0.0));
            let preferred_top = if popup.size.height <= available_above {
                trigger.top() - popup.size.height
            } else if popup.size.height <= available_below || available_below >= available_above {
                trigger.bottom()
            } else {
                trigger.top() - popup.size.height
            };
            let expected_top = preferred_top.clamp(
                margin,
                (viewport.height - popup.size.height - margin).max(margin),
            );
            let near = |actual: gpui_kit::Pixels, expected: gpui_kit::Pixels| {
                (f32::from(actual) - f32::from(expected)).abs() <= 0.51
            };
            assert!(
                near(popup.left(), expected_x),
                "trigger {trigger:?}, popup {popup:?}, expected x {expected_x:?}"
            );
            assert!(
                near(popup.top(), expected_top),
                "trigger {trigger:?}, popup {popup:?}, expected y {expected_top:?}"
            );
            assert!(popup.left() >= margin);
            assert!(popup.right() <= viewport.width - margin);
            assert!(popup.top() >= margin);
            assert!(popup.bottom() <= viewport.height - margin);
            popup
        })
    }

    fn graph_tooltip_trigger_id(index: usize, column: CommitGraphTooltipColumn) -> String {
        commit_graph_tooltip_trigger_id(
            1,
            CommitGraphTooltipTarget {
                commit: HoveredCommit {
                    oid: [index as u8; 20],
                    index,
                },
                column,
            },
        )
    }

    fn shape_text(
        window: &mut gpui_kit::Window,
        text: &str,
        font_size: gpui_kit::Pixels,
    ) -> gpui_kit::ShapedLine {
        let run = TextRun {
            len: text.len(),
            font: gpui_kit::Font {
                weight: gpui_kit::FontWeight::MEDIUM,
                ..Default::default()
            },
            color: ThemeColor::default().foreground,
            ..Default::default()
        };
        window
            .text_system()
            .shape_line(text.into(), font_size, &[run], None)
    }

    #[test]
    fn selected_commits_include_the_active_single_selection() {
        let first = [1; 20];
        let second = [2; 20];
        let third = [3; 20];

        let single = SelectedCommits::new(&[], Some(first));
        assert!(single.contains(first));
        assert!(!single.contains(second));
        let pair = SelectedCommits::new(&[first, second], Some(second));
        assert!(pair.contains(first));
        assert!(pair.contains(second));
        let with_active = SelectedCommits::new(&[first, second], Some(third));
        assert!(with_active.contains(first));
        assert!(with_active.contains(second));
        assert!(with_active.contains(third));
        assert!(!SelectedCommits::new(&[], None).contains(first));
    }

    #[test]
    fn row_backgrounds_keep_search_comparison_selection_and_hover_priority() {
        let colors = ThemeColor::default();

        assert_eq!(
            history_row_background(1, Some(CommitHighlight::Target), true, true, colors),
            colors.list_active
        );
        assert_eq!(
            history_row_background(0, Some(CommitHighlight::Base), false, true, colors),
            colors.info.opacity(0.16)
        );
        assert_eq!(
            history_row_background(1, Some(CommitHighlight::Target), false, true, colors),
            colors.success.opacity(0.16)
        );
        assert_eq!(
            history_row_background(2, Some(CommitHighlight::Selected), false, true, colors),
            colors.accent
        );
        assert_eq!(
            history_row_background(0, None, false, true, colors),
            colors.list_hover.opacity(0.45)
        );
        assert_eq!(
            history_row_background(1, None, false, false, colors),
            colors.list_even.opacity(0.35)
        );
        assert_eq!(
            history_row_background(0, None, false, false, colors),
            colors.background
        );
    }

    #[test]
    fn lane_colors_wrap_within_the_semantic_palette() {
        let colors = ThemeColor::default();
        let palette = lane_palette(colors);
        assert_eq!(
            palette,
            [
                colors.blue,
                colors.red,
                colors.green,
                colors.yellow,
                colors.magenta,
                colors.cyan,
                colors.chart_1,
                colors.chart_2,
            ]
        );

        for color in [0, 1, 7, 8, 9, 31, usize::MAX] {
            assert_eq!(lane_color(color, &palette), palette[color % palette.len()]);
        }
    }

    #[test]
    fn commit_nodes_are_solid_at_every_zoom_level() {
        for lane_step in [10.8, 18.0, 45.0] {
            let radius = commit_node_radius(px(lane_step));
            assert!(f32::from(radius) >= 5.0);
            assert!(f32::from(radius) <= 6.0);
        }
    }

    struct SolidCommitNode;

    impl Render for SolidCommitNode {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            cx: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            let colors = cx.theme().colors;
            let palette = lane_palette(colors);
            canvas(
                move |_, _, _| (),
                move |bounds, _, window, _| {
                    let metrics = GraphMetrics::new(px(36.0), px(18.0));
                    paint_graph_row(
                        bounds,
                        bounds,
                        &GraphRow::default(),
                        &[],
                        px(18.0),
                        bounds.left(),
                        None,
                        1.0,
                        colors,
                        colors.background,
                        &palette,
                        metrics,
                        &mut CurveBuffers::new(1),
                        window,
                    );
                },
            )
            .w(px(80.0))
            .h(px(36.0))
        }
    }

    #[gpui_kit::test]
    fn commit_node_center_is_painted_with_the_lane_color(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        });
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(
                gpui_kit::WindowOptions {
                    window_bounds: Some(gpui_kit::WindowBounds::Windowed(
                        gpui_kit::Bounds::centered(None, size(px(80.0), px(36.0)), cx),
                    )),
                    ..Default::default()
                },
                cx,
                |_, cx| cx.new(|_| SolidCommitNode),
            )
            .unwrap()
        });
        handle
            .update(cx, |_, window, cx| {
                window.draw(cx).clear(cx);
                let viewport = window.viewport_size();
                let center = point(viewport.width / 2.0 - px(19.0), viewport.height / 2.0)
                    .scale(window.scale_factor());
                let colors = cx.theme().colors;
                let node_color = lane_palette(colors)[0];
                let center_quad = window
                    .painted_quads()
                    .into_iter()
                    .rfind(|quad| {
                        quad.bounds.contains(&center) && quad.content_mask.bounds.contains(&center)
                    })
                    .expect("commit node paints its center");
                assert_eq!(
                    center_quad.background,
                    fill(window.bounds(), node_color).background
                );
                assert_ne!(
                    center_quad.background,
                    fill(window.bounds(), colors.background).background
                );
            })
            .unwrap();
    }

    #[test]
    fn physical_pixel_snapping_handles_fractional_scales() {
        assert_eq!(snap_physical_pixels(36.0, 1.0), 36.0);
        assert_eq!(snap_physical_pixels(36.0, 2.0), 36.0);
        assert_eq!(snap_physical_pixels(35.3, 1.25), 35.2);
        assert_eq!(snap_physical_pixels(35.6, 0.0), 35.6);
    }

    /// Paints one row whose node sits above a viewport that starts mid-row.
    struct RowCutByTheScrollEdge;

    impl Render for RowCutByTheScrollEdge {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            cx: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            let colors = cx.theme().colors;
            let palette = lane_palette(colors);
            canvas(
                move |_, _, _| (),
                move |bounds, _, window, _| {
                    let metrics = GraphMetrics::new(px(36.0), px(18.0));
                    // The row starts above the visible strip, the way the first
                    // row of the list does while the user scrolls: the viewport
                    // edge lands one pixel above the node's centre.
                    let (_, center_y, _) =
                        graph_row_geometry(bounds, metrics, window.scale_factor());
                    let viewport = Bounds::new(
                        point(bounds.left(), center_y - px(1.0)),
                        size(bounds.size.width, bounds.size.height),
                    );
                    paint_graph_row(
                        bounds,
                        viewport,
                        &GraphRow::default(),
                        &[],
                        px(18.0),
                        bounds.left(),
                        None,
                        1.0,
                        colors,
                        // A colour nothing else on the row uses, so the test can
                        // tell the halo apart from the window background.
                        colors.red,
                        &palette,
                        metrics,
                        &mut CurveBuffers::new(1),
                        window,
                    );
                },
            )
            .w(px(80.0))
            .h(px(36.0))
        }
    }

    #[gpui_kit::test]
    fn rows_cut_by_the_scroll_edge_keep_their_node_but_drop_its_halo(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        // The node has to stay: the mask cuts it in half, and half a disc is
        // what a scrolled edge should look like. Its halo must go, otherwise the
        // part of the ring that survives the cut erases the lane under the node
        // and leaves a blank segment in the graph.
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        });
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(
                gpui_kit::WindowOptions {
                    window_bounds: Some(gpui_kit::WindowBounds::Windowed(
                        gpui_kit::Bounds::centered(None, size(px(80.0), px(36.0)), cx),
                    )),
                    ..Default::default()
                },
                cx,
                |_, cx| cx.new(|_| RowCutByTheScrollEdge),
            )
            .unwrap()
        });
        handle
            .update(cx, |_, window, cx| {
                window.draw(cx).clear(cx);
                let colors = cx.theme().colors;
                let viewport = window.viewport_size();
                let center = point(viewport.width / 2.0 - px(19.0), viewport.height / 2.0)
                    .scale(window.scale_factor());
                let quads = window.painted_quads();
                let node = fill(window.bounds(), lane_palette(colors)[0]).background;
                assert!(
                    quads
                        .iter()
                        .any(|quad| quad.background == node && quad.bounds.contains(&center)),
                    "the node cut by the scroll edge was not painted"
                );
                let halo = fill(window.bounds(), colors.red).background;
                assert!(
                    quads.iter().all(|quad| quad.background != halo),
                    "the halo of a node cut by the scroll edge was painted"
                );
            })
            .unwrap();
    }

    #[test]
    fn halos_cut_by_a_scrolled_edge_are_skipped() {
        // Nodes are clipped by the viewport all the time — the list scrolls by
        // fractions of a row, and the graph column can be scrolled sideways. The
        // halo ring is the row's background colour, so a clipped one would erase
        // the lane beside the node; it is only painted when it fits whole.
        let viewport = Bounds::new(point(px(0.0), px(100.0)), size(px(80.0), px(60.0)));
        let halo = px(8.0);
        let inside = point(px(40.0), px(130.0));
        let cut_by_the_top = point(px(40.0), px(103.0));
        let cut_by_the_left = point(px(4.0), px(130.0));
        let cut_by_the_bottom = point(px(40.0), px(157.0));
        assert!(halo_fits_viewport(inside, halo, viewport));
        assert!(!halo_fits_viewport(cut_by_the_top, halo, viewport));
        assert!(!halo_fits_viewport(cut_by_the_left, halo, viewport));
        assert!(!halo_fits_viewport(cut_by_the_bottom, halo, viewport));
        // A ring that only just touches the edge still fits.
        assert!(halo_fits_viewport(
            point(px(40.0), px(108.0)),
            halo,
            viewport
        ));
    }

    #[test]
    fn glyph_cull_shift_leaves_rows_inside_the_viewport_alone() {
        // Nothing to do while the line box already starts below the clip edge.
        assert_eq!(glyph_cull_shift(px(120.0), px(36.0), px(100.0)), px(0.0));
        assert_eq!(glyph_cull_shift(px(100.0), px(36.0), px(100.0)), px(0.0));
    }

    #[test]
    fn glyph_cull_shift_pulls_a_half_scrolled_row_back_into_the_cull_box() {
        // The row is 24px past the top edge and 36px tall. Before the shift the
        // culling box in `ShapedLine::paint` sits entirely above the clip, so
        // every glyph is dropped even though the lower half of the text is on
        // screen. However far the shift reaches, that box — which is a font
        // bounding box tall, not a single pixel — has to reach the clip edge.
        // Only the rows whose text is still partly on screen are listed: a row
        // scrolled past its own glyphs has nothing to rescue.
        for (origin_y, line_height, clip_top) in
            [(76.0, 36.0, 100.0), (88.0, 41.0, 112.0), (25.0, 40.0, 36.0)]
        {
            let shift = glyph_cull_shift(px(origin_y), px(line_height), px(clip_top));
            let cull_box_top = px(origin_y) + shift;
            // A 14px font's bounding box is ~18px tall; allow for a much smaller
            // one so the assertion does not depend on the platform's font metrics.
            assert!(
                cull_box_top + px(12.0) > px(clip_top),
                "line at {origin_y} in a {line_height} row clipped at {clip_top} kept the cull box at {cull_box_top}"
            );
        }
    }

    #[test]
    fn glyph_cull_shift_never_moves_the_baseline() {
        // The glyphs are centred in the line height, so the paint origin and the
        // line height can trade space without the text drifting inside its row.
        for (origin_y, line_height, clip_top) in [
            (76.0, 36.0, 100.0),
            (88.0, 41.0, 112.0),
            (60.0, 52.0, 100.0),
            (99.0, 36.0, 100.0),
            (-24.0, 40.0, 0.0),
        ] {
            let shift = glyph_cull_shift(px(origin_y), px(line_height), px(clip_top));
            let before = px(origin_y) + px(line_height) / 2.0;
            let after = px(origin_y) + shift + (px(line_height) - shift * 2.0) / 2.0;
            assert_eq!(before, after, "text moved for {origin_y} / {line_height}");
            assert!(px(line_height) - shift * 2.0 > px(0.0));
            assert!(shift >= px(0.0));
        }
    }

    #[test]
    fn glyph_cull_shift_is_bounded_by_the_line_height() {
        // A row that is almost entirely above the viewport keeps at least a pixel
        // of line height, so the shift never inverts the centring maths.
        let shift = glyph_cull_shift(px(-400.0), px(40.0), px(0.0));
        assert_eq!(shift, px(19.5));
        assert_eq!(px(40.0) - shift * 2.0, px(1.0));
    }

    fn lane_runs_fixture(rows: &[(usize, bool, bool, f32)]) -> Vec<LaneRun> {
        let mut runs = LaneRuns::new(1);
        let mut painted = Vec::new();
        for (index, (lane, upper, lower, opacity)) in rows.iter().enumerate() {
            let top = px(index as f32 * 20.0);
            let center = top + px(10.0);
            let bottom = top + px(20.0);
            let color = gpui_kit::black().opacity(*opacity);
            let mut out = |run: LaneRun| painted.push(run);
            if *upper {
                runs.push(
                    &mut out,
                    index,
                    *lane as LaneIndex,
                    px(10.0),
                    color,
                    top,
                    center,
                );
            }
            if *lower {
                runs.push(
                    &mut out,
                    index,
                    *lane as LaneIndex,
                    px(10.0),
                    color,
                    center,
                    bottom,
                );
            }
            runs.end_row(index, &mut out);
        }
        runs.finish(&mut |run: LaneRun| painted.push(run));
        painted
    }

    #[test]
    fn lane_runs_merge_across_consecutive_rows() {
        // Ten rows of the same lane must reach the painter as one quad, not ten
        // abutting ones: the seam at each row boundary is exactly what this pass
        // removes.
        let rows = vec![(0, true, true, 1.0); 10];
        let painted = lane_runs_fixture(&rows);
        assert_eq!(painted.len(), 1);
        assert_eq!(painted[0].top, px(0.0));
        assert_eq!(painted[0].bottom, px(200.0));
    }

    #[test]
    fn lane_runs_split_where_the_lane_stops() {
        // A lane that is missing from the middle row cannot be drawn through it.
        let mut rows = vec![(0, true, true, 1.0); 2];
        rows.push((0, false, false, 1.0));
        rows.extend(vec![(0, true, true, 1.0); 2]);
        let painted = lane_runs_fixture(&rows);
        assert_eq!(painted.len(), 2);
        assert_eq!(painted[0].top, px(0.0));
        assert_eq!(painted[0].bottom, px(40.0));
        assert_eq!(painted[1].top, px(60.0));
        assert_eq!(painted[1].bottom, px(100.0));
    }

    #[test]
    fn lane_runs_split_when_the_opacity_changes() {
        // The author filter dims individual rows, so a run crossing a dimmed row
        // has to break: one colour cannot carry two opacities.
        let mut rows = vec![(0, true, true, 1.0); 3];
        rows.push((0, true, true, 0.28));
        rows.extend(vec![(0, true, true, 1.0); 2]);
        let painted = lane_runs_fixture(&rows);
        assert_eq!(painted.len(), 3);
        assert_eq!(painted[1].top, px(60.0));
        assert_eq!(painted[1].bottom, px(80.0));
    }

    #[test]
    fn lane_runs_ignore_the_duplicate_segment_of_the_node_lane() {
        // A node's lane arrives as a full-height through segment and again as
        // the node's own connectors; the second pair must not split the run.
        let mut runs = LaneRuns::new(2);
        let mut painted = Vec::new();
        let mut out = |run: LaneRun| painted.push(run);
        let color = gpui_kit::black();
        for index in 0..3 {
            let top = px(index as f32 * 20.0);
            let center = top + px(10.0);
            let bottom = top + px(20.0);
            runs.push(&mut out, index, 0, px(10.0), color, top, bottom);
            runs.push(&mut out, index, 0, px(10.0), color, top, center);
            runs.push(&mut out, index, 0, px(10.0), color, center, bottom);
            runs.end_row(index, &mut out);
        }
        runs.finish(&mut out);
        assert_eq!(painted.len(), 1);
        assert_eq!(painted[0].bottom, px(60.0));
    }

    #[test]
    fn scrolled_rows_land_on_physical_pixels() {
        for scale_factor in [1.0, 1.25, 2.0] {
            let row_height = px(snap_physical_pixels(19.5, scale_factor));
            for offset in [0.0, 0.37, 7.5, 123.456, 2772.9] {
                // The canvas top is fractional too once the window is not on a
                // whole pixel, and a fractional *offset* is what a trackpad
                // produces mid-gesture.
                let canvas_top = px(68.3);
                let snapped = snapped_row_offset(canvas_top, px(offset), scale_factor);
                let grid_top = canvas_top - snapped;
                for index in [0usize, 1, 7, 40] {
                    let top = grid_top + row_height * index as f32;
                    let device = f32::from(top) * scale_factor;
                    assert!(
                        (device - device.round()).abs() < 0.01,
                        "row {index} at offset {offset} scale {scale_factor} is not on a pixel: {device}"
                    );
                }
                // Snapping only nudges the content by less than a device pixel.
                assert!((f32::from(snapped) - offset).abs() < 1.0 / scale_factor + 0.01);
            }
        }
    }

    #[test]
    fn lane_origins_snap_to_physical_pixels() {
        for scale_factor in [1.0, 1.25, 2.0] {
            let lane_step = px(snap_physical_pixels(BASE_LANE_STEP * 0.57, scale_factor));
            let left = px(517.3);
            let origin = snapped_lane_origin(left, scale_factor);
            for lane in 0..12u16 {
                let x = origin + lane_step * f32::from(lane);
                let device = f32::from(x) * scale_factor;
                assert!(
                    (device - device.round()).abs() < 0.01,
                    "lane {lane} at scale {scale_factor} is not on a pixel: {device}"
                );
            }
        }
    }

    #[test]
    fn graph_bends_keep_tangents_aligned_with_their_straight_segments() {
        let incoming = bend_geometry(
            point(px(10.0), px(0.0)),
            point(px(40.0), px(18.0)),
            GraphMetrics::new(px(36.0), px(36.0)),
            true,
        );
        assert_eq!(incoming.start, point(px(10.0), px(6.0)));
        assert_eq!(incoming.control, point(px(10.0), px(18.0)));
        assert_eq!(incoming.end, point(px(16.0), px(18.0)));

        let outgoing = bend_geometry(
            point(px(10.0), px(18.0)),
            point(px(40.0), px(36.0)),
            GraphMetrics::new(px(36.0), px(36.0)),
            false,
        );
        assert_eq!(outgoing.start, point(px(34.0), px(18.0)));
        assert_eq!(outgoing.control, point(px(40.0), px(18.0)));
        assert_eq!(outgoing.end, point(px(40.0), px(30.0)));
    }

    #[test]
    fn graph_bends_shrink_to_fit_short_connections_in_both_directions() {
        for (from_x, to_x, expected_end_x) in [(10.0, 13.0, 13.0), (13.0, 10.0, 10.0)] {
            let bend = bend_geometry(
                point(px(from_x), px(0.0)),
                point(px(to_x), px(6.0)),
                GraphMetrics::new(px(36.0), px(36.0)),
                true,
            );
            assert_eq!(bend.start, point(px(from_x), px(0.0)));
            assert_eq!(bend.control, point(px(from_x), px(6.0)));
            assert_eq!(bend.end, point(px(expected_end_x), px(6.0)));
        }
    }

    #[test]
    fn commit_hit_testing_uses_the_current_viewport_and_scroll_direction() {
        let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(400.0), px(72.0)));
        assert_eq!(
            commit_at_position(point(px(120.0), px(60.0)), viewport, 0.0, px(36.0), 4),
            Some(0)
        );
        assert_eq!(
            commit_at_position(point(px(120.0), px(85.999)), viewport, 0.0, px(36.0), 4),
            Some(0)
        );
        assert_eq!(
            commit_at_position(point(px(120.0), px(86.0)), viewport, 0.0, px(36.0), 4),
            Some(1)
        );
        assert_eq!(
            commit_at_position(point(px(120.0), px(121.999)), viewport, 0.0, px(36.0), 4),
            Some(1)
        );
        assert_eq!(
            commit_at_position(point(px(120.0), px(122.0)), viewport, 0.0, px(36.0), 4),
            None
        );
        assert_eq!(
            commit_at_position(point(px(500.0), px(60.0)), viewport, 0.0, px(36.0), 4),
            None
        );
        assert_eq!(
            commit_at_position(point(px(120.0), px(50.0)), viewport, 0.0, px(0.0), 4),
            None
        );
        assert_eq!(
            commit_at_position(point(px(120.0), px(60.0)), viewport, 0.0, px(36.0), 0),
            None
        );
        assert_eq!(
            commit_at_position(point(px(120.0), px(80.0)), viewport, 36.0, px(36.0), 4),
            Some(1)
        );
        assert_eq!(
            commit_at_position(point(px(120.0), px(122.0)), viewport, 0.0, px(36.0), 2),
            None
        );
        assert_eq!(
            commit_at_position(point(px(99.0), px(60.0)), viewport, 0.0, px(36.0), 4),
            None
        );
    }

    #[test]
    fn hover_recomputes_the_row_after_scrolling_and_notifies_only_on_row_changes() {
        let commits = test_history();
        let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(400.0), px(72.0)));
        let row_height = px(36.0);
        let column_widths = DEFAULT_COLUMN_WIDTHS;
        let rem_size = px(16.0);
        let position = point(px(120.0), px(60.0));
        let mut hover = CommitGraphHover::default();

        assert!(hover.update_position(
            Some(position),
            &commits,
            viewport,
            0.0,
            row_height,
            column_widths,
            rem_size,
        ));
        assert_eq!(
            hover.hovered_commit(&commits, viewport, 0.0, row_height),
            Some(HoveredCommit {
                oid: commits.commits[0].oid,
                index: 0,
            })
        );
        assert!(!hover.update_position(
            Some(point(px(220.0), px(70.0))),
            &commits,
            viewport,
            0.0,
            row_height,
            column_widths,
            rem_size,
        ));
        assert_eq!(
            hover.hovered_commit(&commits, viewport, 36.0, row_height),
            Some(HoveredCommit {
                oid: commits.commits[1].oid,
                index: 1,
            })
        );
        assert!(!hover.update_position(
            Some(point(px(220.0), px(70.0))),
            &commits,
            viewport,
            36.0,
            row_height,
            column_widths,
            rem_size,
        ));
        assert!(hover.update_position(
            Some(point(px(220.0), px(100.0))),
            &commits,
            viewport,
            36.0,
            row_height,
            column_widths,
            rem_size,
        ));
        assert_eq!(
            hover.hovered_commit(&commits, viewport, 36.0, row_height),
            Some(HoveredCommit {
                oid: commits.commits[2].oid,
                index: 2,
            })
        );
        assert!(hover.update_position(
            None,
            &commits,
            viewport,
            36.0,
            row_height,
            column_widths,
            rem_size,
        ));
        assert!(!hover.update_position(
            None,
            &commits,
            viewport,
            36.0,
            row_height,
            column_widths,
            rem_size,
        ));
    }

    #[test]
    fn hover_notifies_when_moving_between_tooltip_columns() {
        let mut commits = test_history();
        commits.commits[0].refs.push("refs/heads/main".into());
        let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(800.0), px(72.0)));
        let widths = [176.0, 120.0, 300.0, 80.0, 100.0, 52.0];
        let rem_size = px(16.0);
        let mut hover = CommitGraphHover::default();

        assert!(hover.update_position(
            Some(point(px(120.0), px(60.0))),
            &commits,
            viewport,
            0.0,
            px(36.0),
            DEFAULT_COLUMN_WIDTHS,
            rem_size,
        ));
        assert!(hover.update_position(
            Some(point(px(430.0), px(60.0))),
            &commits,
            viewport,
            0.0,
            px(36.0),
            widths,
            rem_size,
        ));
        assert_eq!(
            hover
                .tooltip_target(&commits, viewport, 0.0, px(36.0), widths, rem_size)
                .map(|target| target.column),
            Some(CommitGraphTooltipColumn::Subject)
        );
    }

    #[test]
    fn tooltip_targets_all_five_text_columns_and_follow_scrolling() {
        let mut commits = test_history();
        commits.commits[0]
            .refs
            .push("refs/heads/very-long-branch-name".into());
        commits.commits[1].refs.push("refs/tags/v1.0.0".into());
        let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(888.0), px(72.0)));
        let widths = [176.0, 120.0, 300.0, 80.0, 100.0, 52.0];
        let columns = [
            (CommitGraphTooltipColumn::Ref, CommitGraphColumn::Ref),
            (
                CommitGraphTooltipColumn::Subject,
                CommitGraphColumn::Description,
            ),
            (CommitGraphTooltipColumn::Date, CommitGraphColumn::Date),
            (CommitGraphTooltipColumn::Author, CommitGraphColumn::Author),
            (CommitGraphTooltipColumn::Commit, CommitGraphColumn::Commit),
        ];
        let row_height = px(36.0);
        let rem_size = px(16.0);

        for (tooltip_column, _) in columns {
            let bounds = tooltip_target_bounds(
                viewport,
                1,
                row_height,
                widths,
                tooltip_column,
                px(36.0),
                rem_size,
            );
            let position = point(bounds.center().x, viewport.top() + row_height / 2.0);
            let target = tooltip_target_at_position(
                &commits, position, viewport, 36.0, row_height, widths, rem_size,
            );
            assert_eq!(
                target,
                Some(CommitGraphTooltipTarget {
                    commit: HoveredCommit {
                        oid: commits.commits[1].oid,
                        index: 1,
                    },
                    column: tooltip_column,
                }),
                "{tooltip_column:?}"
            );
            assert_eq!(bounds.top(), viewport.top());
            assert_eq!(bounds.bottom(), viewport.top() + row_height);
        }
        assert_eq!(
            tooltip_target_at_position(
                &commits,
                point(px(300.0), px(60.0)),
                viewport,
                0.0,
                row_height,
                widths,
                rem_size,
            ),
            None
        );
        assert_eq!(
            tooltip_target_at_position(
                &commits,
                point(px(120.0), px(60.0)),
                viewport,
                72.0,
                row_height,
                widths,
                rem_size,
            ),
            None
        );
    }

    #[test]
    fn author_is_left_aligned_and_commit_text_and_header_share_the_right_inset() {
        let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(876.0), px(72.0)));
        let widths = [176.0, 120.0, 300.0, 80.0, 100.0, 52.0];
        let rem_size = px(20.0);
        let inset = refs_inset(rem_size);
        let author_left = column_text_left(viewport, widths, CommitGraphColumn::Author);
        let commit_left = column_text_left(viewport, widths, CommitGraphColumn::Commit);
        let table_right = table_right_from_widths(widths);
        let commit_width = column_text_width(widths, CommitGraphColumn::Commit, rem_size);

        assert_eq!(author_left, px(824.0));
        assert_eq!(commit_left, px(936.0));
        assert_eq!(table_right, px(888.0));
        assert_eq!(commit_width, px(52.0) - inset);
        assert_eq!(
            commit_left + commit_width,
            viewport.left() + table_right - inset
        );
        assert_eq!(
            tooltip_target_bounds(
                viewport,
                0,
                px(36.0),
                widths,
                CommitGraphTooltipColumn::Author,
                px(0.0),
                rem_size,
            )
            .left(),
            author_left
        );
        assert_eq!(
            tooltip_target_bounds(
                viewport,
                0,
                px(36.0),
                widths,
                CommitGraphTooltipColumn::Commit,
                px(0.0),
                rem_size,
            )
            .right(),
            viewport.left() + table_right - inset
        );
    }

    #[test]
    fn five_tooltip_columns_share_the_paint_budget_and_apply_ref_padding_once() {
        let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(876.0), px(72.0)));
        let widths = [176.0, 120.0, 300.0, 80.0, 100.0, 52.0];
        for rem_size in [px(12.0), px(16.0), px(20.0)] {
            for column in [
                CommitGraphTooltipColumn::Ref,
                CommitGraphTooltipColumn::Subject,
                CommitGraphTooltipColumn::Date,
                CommitGraphTooltipColumn::Author,
                CommitGraphTooltipColumn::Commit,
            ] {
                let graph_column = match column {
                    CommitGraphTooltipColumn::Ref => CommitGraphColumn::Ref,
                    CommitGraphTooltipColumn::Subject => CommitGraphColumn::Description,
                    CommitGraphTooltipColumn::Date => CommitGraphColumn::Date,
                    CommitGraphTooltipColumn::Author => CommitGraphColumn::Author,
                    CommitGraphTooltipColumn::Commit => CommitGraphColumn::Commit,
                };
                let text_width = column_text_width(widths, graph_column, rem_size);
                let trigger = tooltip_target_bounds(
                    viewport,
                    2,
                    px(40.0),
                    widths,
                    column,
                    px(76.0),
                    rem_size,
                );
                if column == CommitGraphTooltipColumn::Ref {
                    assert_eq!(
                        trigger.left(),
                        column_text_left(viewport, widths, graph_column) + refs_inset(rem_size)
                    );
                    assert_eq!(
                        trigger.size.width,
                        text_width + px(TAG_HORIZONTAL_PADDING * 2.0)
                    );
                    assert_eq!(
                        trigger.right() + px(COLUMN_GAP),
                        column_text_left(viewport, widths, graph_column)
                            + px(widths[graph_column.index()])
                    );
                } else {
                    assert_eq!(
                        trigger.left(),
                        column_text_left(viewport, widths, graph_column)
                    );
                    assert_eq!(trigger.size.width, text_width);
                }
                assert_eq!(trigger.top(), viewport.top() + px(4.0));
                assert_eq!(trigger.size.height, px(40.0));
            }
        }
    }

    #[test]
    fn fixed_canvas_row_geometry_keeps_first_and_last_rows_at_large_offsets() {
        let viewport = Bounds::new(point(px(40.0), px(80.0)), size(px(600.0), px(108.0)));
        let row_height = px(36.0);
        for offset in [px(0.0), px(54.0), px(108.0), px(1000.0), px(2772.0)] {
            let visible = visible_row_range(offset, viewport.size.height, row_height, 80);
            assert!(!visible.is_empty());
            let first = history_row_bounds(viewport, visible.start, row_height, offset);
            let last = history_row_bounds(viewport, visible.end - 1, row_height, offset);
            assert!(first.top() < viewport.bottom());
            assert!(last.bottom() > viewport.top());
            assert_eq!(first.origin.x, viewport.left());
            assert_eq!(first.size, size(viewport.size.width, row_height));
            assert_eq!(
                last.origin.y - first.origin.y,
                row_height * (visible.end - visible.start - 1) as f32
            );
        }
        let bottom = history_row_bounds(viewport, 79, row_height, px(2772.0));
        assert_eq!(bottom.bottom(), viewport.bottom());
    }

    #[test]
    fn display_subject_removes_comparison_prefixes() {
        for prefix in ["A: ", "B: ", "[A] ", "[B] "] {
            assert_eq!(display_subject(&format!("{prefix}完整信息")), "完整信息");
        }
        assert_eq!(display_subject("完整信息"), "完整信息");
    }

    #[gpui_kit::test]
    fn text_fitting_uses_shaped_candidates_for_chinese_english_and_mixed_text(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        with_shaping_window(cx, |window| {
            let font_size = px(14.0);
            for text in [
                "中文提交信息需要保持一致",
                "English commit messages use the same threshold",
                "中英混合 commit message 应该同步省略",
                "office ﬁ ligature 中文 👩‍💻 cafe\u{301}",
            ] {
                let full = shape_text(window, text, font_size);
                let exact = fit_text(
                    text,
                    full.width,
                    font_size,
                    ThemeColor::default().foreground,
                    gpui_kit::FontWeight::MEDIUM,
                    window,
                );
                assert!(!exact.truncated, "{text:?}");
                assert_eq!(exact.line.text, text);

                let max_width = full.width * 0.6;
                let fitted = fit_text(
                    text,
                    max_width,
                    font_size,
                    ThemeColor::default().foreground,
                    gpui_kit::FontWeight::MEDIUM,
                    window,
                );
                assert!(fitted.truncated, "{text:?}");
                assert!(fitted.line.width <= max_width, "{text:?}");
                assert_ne!(fitted.line.text, text, "{text:?}");
                assert!(fitted.line.text.ends_with('…'), "{text:?}");
            }
        });
    }

    #[gpui_kit::test]
    fn text_fitting_handles_exact_fit_just_overflow_and_cells_narrower_than_ellipsis(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        with_shaping_window(cx, |window| {
            let font_size = px(14.0);
            let text = "刚好放下的提交信息";
            let color = ThemeColor::default().foreground;
            let full = shape_text(window, text, font_size);
            let exact = fit_text(
                text,
                full.width,
                font_size,
                color,
                gpui_kit::FontWeight::MEDIUM,
                window,
            );
            assert!(!exact.truncated);
            assert_eq!(exact.line.text, text);

            let just_overflow = fit_text(
                text,
                full.width - px(0.01),
                font_size,
                color,
                gpui_kit::FontWeight::MEDIUM,
                window,
            );
            assert!(just_overflow.truncated);
            assert!(just_overflow.line.width <= full.width - px(0.01));
            assert_ne!(just_overflow.line.text, text);
            assert!(just_overflow.line.text.ends_with('…'));

            let ellipsis_width = shape_text(window, "…", font_size).width;
            let too_narrow = fit_text(
                text,
                ellipsis_width - px(0.01),
                font_size,
                color,
                gpui_kit::FontWeight::MEDIUM,
                window,
            );
            assert!(too_narrow.truncated);
            assert!(too_narrow.line.text.is_empty());
            assert_eq!(too_narrow.line.width, px(0.0));
            assert_eq!(too_narrow.tooltip_text(), Some(text));
            assert_eq!(
                fit_text(
                    text,
                    px(0.0),
                    font_size,
                    color,
                    gpui_kit::FontWeight::MEDIUM,
                    window,
                )
                .tooltip_text(),
                None
            );
            assert_eq!(exact.tooltip_text(), None);

            let ellipsis_only = fit_text(
                text,
                ellipsis_width,
                font_size,
                color,
                gpui_kit::FontWeight::MEDIUM,
                window,
            );
            assert!(ellipsis_only.truncated);
            assert_eq!(ellipsis_only.line.text, "…");
        });
    }

    #[gpui_kit::test]
    fn text_fitting_tracks_column_width_and_window_rem_size_changes(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        with_shaping_window(cx, |window| {
            let text = "Column width changes must move the truncation boundary";
            let font_size = px(14.0);
            let color = ThemeColor::default().foreground;
            let cell_widths = [60.0, 120.0, 240.0];
            let widths: Vec<_> = cell_widths
                .iter()
                .map(|width| {
                    fit_text(
                        text,
                        column_text_width(
                            [176.0, 120.0, *width, 80.0, 100.0, 52.0],
                            CommitGraphColumn::Description,
                            px(16.0),
                        ),
                        font_size,
                        color,
                        gpui_kit::FontWeight::MEDIUM,
                        window,
                    )
                })
                .collect();
            for (fitted, width) in widths.iter().zip(cell_widths) {
                assert!(fitted.line.width <= px(width));
            }
            assert!(widths[0].line.text.chars().count() <= widths[1].line.text.chars().count());
            assert!(widths[1].line.text.chars().count() <= widths[2].line.text.chars().count());

            window.set_rem_size(px(12.0));
            let small_rem = column_text_width(
                [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
                CommitGraphColumn::Commit,
                window.rem_size(),
            );
            let small_ref = column_text_width(
                [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
                CommitGraphColumn::Ref,
                window.rem_size(),
            );
            window.set_rem_size(px(20.0));
            let large_rem = column_text_width(
                [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
                CommitGraphColumn::Commit,
                window.rem_size(),
            );
            let large_ref = column_text_width(
                [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
                CommitGraphColumn::Ref,
                window.rem_size(),
            );
            assert_eq!(small_rem, px(43.0));
            assert_eq!(large_rem, px(37.0));
            assert_eq!(small_ref, px(143.0));
            assert_eq!(large_ref, px(137.0));
        });
    }

    #[gpui_kit::test]
    fn prepared_text_and_utf8_prefix_fallback_keep_all_five_column_budgets(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        with_shaping_window(cx, |window| {
            let commit = graph_history(1).commits[0].clone();
            let columns = [
                (CommitGraphTooltipColumn::Ref, CommitGraphColumn::Ref),
                (
                    CommitGraphTooltipColumn::Subject,
                    CommitGraphColumn::Description,
                ),
                (CommitGraphTooltipColumn::Date, CommitGraphColumn::Date),
                (CommitGraphTooltipColumn::Author, CommitGraphColumn::Author),
                (CommitGraphTooltipColumn::Commit, CommitGraphColumn::Commit),
            ];
            for rem_size in [px(12.0), px(20.0)] {
                window.set_rem_size(rem_size);
                let widths = [48.0, 120.0, 32.0, 32.0, 32.0, 32.0];
                let prepared = fitted_commit_text(
                    &commit,
                    widths,
                    rem_size,
                    ThemeColor::default().foreground,
                    ThemeColor::default(),
                    false,
                    1.0,
                    false,
                    false,
                    window,
                );
                for (tooltip_column, graph_column) in columns {
                    let fitted = prepared.column(tooltip_column).unwrap();
                    let expected = column_text_width(widths, graph_column, rem_size);
                    assert_eq!(fitted.max_width, expected, "{tooltip_column:?}");
                    assert!(fitted.line.width <= expected, "{tooltip_column:?}");
                    assert!(fitted.truncated, "{tooltip_column:?}");
                    assert_eq!(fitted.tooltip_text(), Some(fitted.text.as_str()));
                }
            }

            let run = TextRun {
                len: "中英混合 👩‍💻 café".len(),
                font: gpui_kit::Font {
                    weight: gpui_kit::FontWeight::MEDIUM,
                    ..Default::default()
                },
                color: ThemeColor::default().foreground,
                ..Default::default()
            };
            let max_width = shape_text(window, "中…", px(14.0)).width;
            let prefix = fit_utf8_prefix("中英混合 👩‍💻 café", max_width, px(14.0), &run, window);
            if let Some(line) = prefix {
                assert!(line.width <= max_width);
                assert!(line.text.ends_with('…'));
            }
            assert!(
                fit_utf8_prefix(
                    "中英混合 👩‍💻 café",
                    shape_text(window, "…", px(14.0)).width - px(0.01),
                    px(14.0),
                    &run,
                    window,
                )
                .is_none()
            );
        });
    }

    #[test]
    fn visible_rows_include_partial_edges_and_clamp_to_history() {
        let viewport_height = px(72.0);
        let row_height = px(36.0);

        assert_eq!(
            visible_row_range(px(0.0), viewport_height, row_height, 4),
            0..2
        );
        assert_eq!(
            visible_row_range(px(18.0), viewport_height, row_height, 4),
            0..3
        );
        assert_eq!(
            visible_row_range(px(72.0), viewport_height, row_height, 4),
            2..4
        );
        assert_eq!(
            visible_row_range(px(144.0), viewport_height, row_height, 4),
            4..4
        );
        assert_eq!(
            visible_row_range(px(-18.0), viewport_height, row_height, 4),
            0..2
        );
        assert_eq!(visible_row_range(px(0.0), px(0.0), row_height, 4), 0..0);
        assert_eq!(
            visible_row_range(px(0.0), viewport_height, px(0.0), 4),
            0..0
        );
        assert_eq!(
            visible_row_range(px(0.0), viewport_height, row_height, 0),
            0..0
        );
    }

    #[test]
    fn horizontal_scroll_indicator_stays_inside_the_graph_viewport() {
        assert_eq!(
            horizontal_scroll_indicator_geometry(px(120.0), px(120.0), px(-40.0)),
            (px(0.0), px(120.0))
        );
        assert_eq!(
            horizontal_scroll_indicator_geometry(px(120.0), px(240.0), px(0.0)),
            (px(0.0), px(60.0))
        );
        assert_eq!(
            horizontal_scroll_indicator_geometry(px(120.0), px(240.0), px(-120.0)),
            (px(60.0), px(60.0))
        );
    }

    #[test]
    fn graph_scrolling_matches_the_vertical_owner_direction_and_clamps() {
        assert_eq!(
            scrolled_graph_offset(px(-40.0), px(15.0), px(100.0)),
            px(-25.0)
        );
        assert_eq!(
            scrolled_graph_offset(px(-40.0), px(-80.0), px(100.0)),
            px(-100.0)
        );
        assert_eq!(
            scrolled_graph_offset(px(-10.0), px(30.0), px(100.0)),
            px(0.0)
        );
        assert_eq!(
            scrolled_graph_offset(px(-10.0), px(-30.0), px(0.0)),
            px(0.0)
        );
    }

    #[gpui_kit::test]
    fn fixed_canvas_paints_visible_rows_once_at_top_middle_bottom_and_beyond_a_viewport(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (app, cx) = mount_graph(cx);
        let (row_height, viewport, table_width) = cx.read(|cx| {
            let app = app.read(cx);
            let viewport = app.commit_graph_scroll.bounds();
            let widths = resolved_column_widths(
                app.commit_graph_column_widths,
                available_table_width(f32::from(viewport.size.width)),
            );
            (
                px(app.commit_graph_row_height),
                viewport,
                table_right_from_widths(widths),
            )
        });
        let max_offset = row_height * 80.0 - viewport.size.height;
        assert!(max_offset > viewport.size.height * 2.0);
        let offsets = [
            px(0.0),
            max_offset / 2.0,
            max_offset,
            viewport.size.height * 1.5 + row_height / 2.0,
        ];

        for offset in offsets {
            app.update(cx, |app, cx| {
                app.commit_graph_scroll.set_offset(point(px(0.0), -offset));
                cx.notify();
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
                let canvas = window.find("commit-history-canvas").bounds();
                let scroll = window.find("commit-history-scroll").bounds();
                let content = window.find("commit-history-content").bounds();
                assert_eq!(canvas, scroll);
                assert_eq!(content.origin.y, scroll.origin.y - offset);
                assert_eq!(content.size.height, row_height * 80.0);
                let visible = visible_row_range(offset, canvas.size.height, row_height, 80);
                let expected: Vec<_> = visible
                    .clone()
                    .map(|index| {
                        history_row_bounds(canvas, index, row_height, offset)
                            .origin
                            .y
                            + px(1.0)
                    })
                    .collect();
                let scale = window.scale_factor();
                let near = |actual: gpui_kit::ScaledPixels, expected: gpui_kit::Pixels| {
                    (actual.as_f32() - f32::from(expected) * scale).abs() < 0.01
                };
                let row_quads: Vec<_> = window
                    .painted_quads()
                    .into_iter()
                    .filter(|quad| {
                        near(quad.bounds.origin.x, canvas.left() + px(4.0))
                            && near(quad.bounds.size.height, row_height - px(2.0))
                            && quad.content_mask.bounds.size.width.as_f32()
                                > quad.bounds.size.width.as_f32() / 2.0
                            && quad.content_mask.bounds.size.height.as_f32() > 2.0
                    })
                    .collect();
                assert_eq!(row_quads.len(), expected.len(), "offset {offset:?}");
                for (quad, expected_y) in row_quads.iter().zip(expected) {
                    assert!(near(quad.bounds.origin.y, expected_y));
                    assert!(near(quad.bounds.size.width, table_width - px(8.0)));
                    assert!(
                        quad.content_mask.bounds.size.width.as_f32() > 0.0
                            && quad.content_mask.bounds.size.height.as_f32() > 0.0
                    );
                }
                assert!(
                    row_quads
                        .iter()
                        .all(|quad| quad.content_mask.bounds.size.width.as_f32() > 0.0)
                );
            });
        }
    }

    #[gpui_kit::test]
    fn fixed_canvas_keeps_click_hover_wheel_and_context_menu_on_the_scroll_owner(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (app, cx) = mount_graph(cx);
        let (row_height, viewport) = cx.read(|cx| {
            let app = app.read(cx);
            (
                px(app.commit_graph_row_height),
                app.commit_graph_scroll.bounds(),
            )
        });
        cx.update(|window, cx| {
            window.click_at(
                "commit-history-scroll",
                point(px(20.0), row_height / 2.0),
                cx,
            );
        });
        cx.run_until_parked();
        assert_eq!(
            cx.read(|cx| {
                app.read(cx)
                    .active_tab()
                    .and_then(|tab| tab.read(cx).selected_commit())
            }),
            Some([0; 20])
        );

        cx.update(|window, cx| window.hover("commit-history-scroll", cx));
        let hovered_index = cx.read(|cx| {
            let app = app.read(cx);
            let viewport = app.commit_graph_scroll.bounds();
            let offset = f32::from((-app.commit_graph_scroll.offset().y).max(px(0.0)));
            commit_at_position(
                viewport.center(),
                viewport,
                offset,
                px(app.commit_graph_row_height),
                80,
            )
            .expect("viewport center is over a commit")
        });
        let hover_y = viewport.top() + row_height * hovered_index as f32
            - px(f32::from(
                (-cx.read(|cx| app.read(cx).commit_graph_scroll.offset().y)).max(px(0.0)),
            ))
            + px(1.0);
        let hover_color = cx.read(|cx| cx.theme().colors.list_hover.opacity(0.45));
        assert!(cx.update(|window, _| {
            let scale = window.scale_factor();
            window.painted_quads().into_iter().any(|quad| {
                (quad.bounds.origin.y.as_f32() - f32::from(hover_y) * scale).abs() < 0.01
                    && quad.background == fill(window.bounds(), hover_color).background
            })
        }));

        cx.update(|window, cx| {
            window.scroll(
                "commit-history-scroll",
                gpui_kit::ScrollDelta::Pixels(point(px(0.0), -row_height)),
                cx,
            );
        });
        assert_eq!(
            cx.read(|cx| app.read(cx).commit_graph_scroll.offset().y),
            -row_height
        );
        assert_eq!(
            cx.update(|window, _| {
                (
                    window.find("commit-history-canvas").bounds(),
                    window.find("commit-history-scroll").bounds(),
                )
            }),
            (viewport, viewport)
        );
        cx.update(|window, cx| {
            window.click_with_options(
                "commit-history-scroll",
                gpui_kit::test::ClickOptions::new()
                    .with_offset(point(px(20.0), row_height * 1.5))
                    .with_button(gpui_kit::MouseButton::Right),
                cx,
            );
        });
        assert!(cx.update(|window, _| window.try_find("popup-menu").is_some()));
        assert_eq!(
            cx.read(|cx| {
                app.read(cx)
                    .active_tab()
                    .and_then(|tab| tab.read(cx).selected_commit())
            }),
            Some([0; 20])
        );
    }

    #[gpui_kit::test]
    fn overflowing_tooltip_trigger_tracks_its_row_and_disappears_when_text_fits(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (app, cx) = mount_graph(cx);
        app.update(cx, |app, cx| {
            app.commit_graph_column_widths = [176.0, 120.0, 120.0, 80.0, 100.0, 52.0];
            cx.notify();
        });
        cx.run_until_parked();
        let (row_height, viewport) = cx.read(|cx| {
            let app = app.read(cx);
            (
                px(app.commit_graph_row_height),
                app.commit_graph_scroll.bounds(),
            )
        });
        let widths = [176.0, 120.0, 120.0, 80.0, 100.0, 52.0];
        let subject_offset = point(
            column_text_left(viewport, widths, CommitGraphColumn::Description) - viewport.left()
                + px(10.0),
            row_height / 2.0,
        );
        let first_id = concat!(
            "commit-graph-text-tooltip:1:",
            "[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]",
            ":subject"
        );
        cx.update(|window, cx| {
            window.click_at("commit-history-scroll", subject_offset, cx);
        });
        let first_bounds = cx.update(|window, _| window.find(first_id).bounds());
        assert_eq!(
            first_bounds,
            tooltip_target_bounds(
                viewport,
                0,
                row_height,
                widths,
                CommitGraphTooltipColumn::Subject,
                px(0.0),
                px(16.0),
            )
        );
        assert_tooltip_popup_uses_trigger_bounds(cx, first_bounds);

        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::ScrollEvent {
                    position: first_bounds.center(),
                    delta: gpui_kit::ScrollDelta::Pixels(point(px(0.0), -row_height)),
                    modifiers: window.modifiers(),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: first_bounds.center(),
                    pressed_button: None,
                    modifiers: window.modifiers(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
        });
        let second_id = concat!(
            "commit-graph-text-tooltip:1:",
            "[1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]",
            ":subject"
        );
        let second_bounds = cx.update(|window, _| window.find(second_id).bounds());
        assert_eq!(
            second_bounds,
            tooltip_target_bounds(
                viewport,
                1,
                row_height,
                widths,
                CommitGraphTooltipColumn::Subject,
                row_height,
                px(16.0),
            )
        );
        assert_tooltip_popup_uses_trigger_bounds(cx, second_bounds);

        app.update(cx, |app, cx| {
            app.commit_graph_column_widths = [176.0, 120.0, 2000.0, 80.0, 100.0, 52.0];
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.click_at(
                "commit-history-scroll",
                point(px(330.0), row_height / 2.0),
                cx,
            );
        });
        assert!(cx.update(|window, _| window.try_find(second_id).is_none()));
        assert!(
            cx.update(|window, _| window.try_find("commit-graph-text-tooltip-popup").is_none())
        );
    }

    #[gpui_kit::test]
    fn overflowing_tooltips_anchor_all_five_columns_to_their_trigger_bounds(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (app, cx) = mount_graph(cx);
        let widths = [96.0, 120.0, 120.0, 64.0, 80.0, 48.0];
        app.update(cx, |app, cx| {
            app.commit_graph_column_widths = widths;
            cx.notify();
        });
        cx.run_until_parked();
        let rem_size = cx.update(|window, _| window.rem_size());
        let (row_height, viewport) = cx.read(|cx| {
            let app = app.read(cx);
            (
                px(app.commit_graph_row_height),
                app.commit_graph_scroll.bounds(),
            )
        });
        let columns = [
            CommitGraphTooltipColumn::Ref,
            CommitGraphTooltipColumn::Subject,
            CommitGraphTooltipColumn::Date,
            CommitGraphTooltipColumn::Author,
            CommitGraphTooltipColumn::Commit,
        ];

        for column in columns {
            let expected =
                tooltip_target_bounds(viewport, 0, row_height, widths, column, px(0.0), rem_size);
            move_graph_pointer(cx, expected.center());
            let trigger =
                cx.update(|window, _| window.find(graph_tooltip_trigger_id(0, column)).bounds());
            assert_eq!(trigger, expected, "{column:?}");
            let popup = assert_tooltip_popup_uses_trigger_bounds(cx, trigger);
            assert!(popup.size.width <= viewport.size.width - rems(2.0).to_pixels(rem_size));
        }

        let commit_bounds = tooltip_target_bounds(
            viewport,
            0,
            row_height,
            widths,
            CommitGraphTooltipColumn::Commit,
            px(0.0),
            rem_size,
        );
        cx.update(|window, cx| {
            window.click_at(
                "commit-history-scroll",
                commit_bounds.center() - viewport.origin,
                cx,
            );
        });
        assert_eq!(
            cx.read(|cx| {
                app.read(cx)
                    .active_tab()
                    .and_then(|tab| tab.read(cx).selected_commit())
            }),
            Some([0; 20])
        );
    }

    #[gpui_kit::test]
    fn overflowing_tooltip_is_height_constrained_and_scrollable_in_a_small_viewport(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (app, cx) = mount_graph(cx);
        let window_handle = cx.windows()[0];
        cx.simulate_window_resize(window_handle, size(px(960.0), px(320.0)));
        cx.run_until_parked();

        let subject = format!(
            "{} complete-subject-tail",
            "Long tooltip subject that must remain complete ".repeat(400)
        );
        let widths = [96.0, 120.0, 120.0, 64.0, 80.0, 48.0];
        app.update(cx, |app, cx| {
            app.commit_graph_column_widths = widths;
            let tab = app
                .active_tab()
                .expect("graph test has an active repository");
            tab.update(cx, |tab, cx| {
                let mut history = (**tab.history().expect("graph history is loaded")).clone();
                history.commits[0].subject = subject.clone();
                let layout = (**tab.graph_layout().expect("graph layout is loaded")).clone();
                tab.apply_history(history, layout);
                cx.notify();
            });
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));

        let (row_height, viewport) = cx.read(|cx| {
            let app = app.read(cx);
            (
                px(app.commit_graph_row_height),
                app.commit_graph_scroll.bounds(),
            )
        });
        let (rem_size, window_viewport_height) =
            cx.update(|window, _| (window.rem_size(), window.viewport_size().height));
        let trigger = tooltip_target_bounds(
            viewport,
            0,
            row_height,
            widths,
            CommitGraphTooltipColumn::Subject,
            px(0.0),
            rem_size,
        );
        move_graph_pointer(cx, trigger.center());

        let (popup, content, label) = cx.update(|window, _| {
            (
                window.find("commit-graph-text-tooltip-popup").bounds(),
                window.find("commit-graph-text-tooltip-content").bounds(),
                window
                    .find("commit-graph-text-tooltip-popup")
                    .label()
                    .map(str::to_owned),
            )
        });
        assert_eq!(label.as_deref(), Some(subject.as_str()));
        let gutter = rems(1.0).to_pixels(rem_size);
        let max_height = px((f32::from(viewport.size.height)
            .min(f32::from(window_viewport_height))
            - f32::from(gutter) * 2.0)
            .max(0.0));
        assert!(popup.size.height <= max_height);
        assert!(content.size.height > popup.size.height);
        assert_tooltip_popup_uses_trigger_bounds(cx, trigger);

        // Scroll where the popup extends past the graph body, so only the tooltip consumes it.
        let scroll_position = point(popup.right() - px(4.0), popup.center().y);
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::ScrollEvent {
                    position: scroll_position,
                    delta: gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-80.0))),
                    modifiers: window.modifiers(),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: trigger.center(),
                    pressed_button: None,
                    modifiers: window.modifiers(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
        });
        let (scrolled_popup, scrolled_content, scrolled_label) = cx.update(|window, _| {
            (
                window.find("commit-graph-text-tooltip-popup").bounds(),
                window.find("commit-graph-text-tooltip-content").bounds(),
                window
                    .find("commit-graph-text-tooltip-popup")
                    .label()
                    .map(str::to_owned),
            )
        });
        assert_eq!(scrolled_popup, popup);
        assert!(scrolled_content.top() < content.top());
        assert!(scrolled_content.bottom() > scrolled_popup.bottom());
        assert_eq!(scrolled_label.as_deref(), Some(subject.as_str()));
        assert_tooltip_popup_uses_trigger_bounds(cx, trigger);
    }

    #[gpui_kit::test]
    fn overflowing_tooltip_anchor_tracks_column_width_rem_and_hover_changes(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (app, cx) = mount_graph(cx);
        let widths = [176.0, 120.0, 120.0, 80.0, 100.0, 48.0];
        app.update(cx, |app, cx| {
            app.commit_graph_column_widths = widths;
            cx.notify();
        });
        cx.run_until_parked();
        let rem_size = cx.update(|window, _| window.rem_size());
        let (row_height, viewport) = cx.read(|cx| {
            let app = app.read(cx);
            (
                px(app.commit_graph_row_height),
                app.commit_graph_scroll.bounds(),
            )
        });
        let pointer = point(
            column_text_left(viewport, widths, CommitGraphColumn::Commit) + px(10.0),
            viewport.center().y,
        );
        let index = commit_at_position(pointer, viewport, 0.0, row_height, 80).unwrap();
        move_graph_pointer(cx, pointer);
        let first_trigger = cx.update(|window, _| {
            window
                .find(graph_tooltip_trigger_id(
                    index,
                    CommitGraphTooltipColumn::Commit,
                ))
                .bounds()
        });
        assert_tooltip_popup_uses_trigger_bounds(cx, first_trigger);

        let expanded_widths = [176.0, 120.0, 120.0, 80.0, 100.0, 52.0];
        app.update(cx, |app, cx| {
            app.commit_graph_column_widths = expanded_widths;
            cx.notify();
        });
        cx.run_until_parked();
        let expanded_trigger = cx.update(|window, _| {
            window
                .find(graph_tooltip_trigger_id(
                    index,
                    CommitGraphTooltipColumn::Commit,
                ))
                .bounds()
        });
        assert_eq!(
            expanded_trigger,
            tooltip_target_bounds(
                viewport,
                index,
                row_height,
                expanded_widths,
                CommitGraphTooltipColumn::Commit,
                px(0.0),
                rem_size,
            )
        );
        assert_ne!(expanded_trigger.size.width, first_trigger.size.width);
        assert_tooltip_popup_uses_trigger_bounds(cx, expanded_trigger);

        cx.update(|window, cx| {
            window.set_rem_size(px(20.0));
            window.render_frame(cx);
        });
        cx.run_until_parked();
        let new_rem_size = cx.update(|window, _| window.rem_size());
        let (new_row_height, new_viewport) = cx.read(|cx| {
            let app = app.read(cx);
            (
                px(app.commit_graph_row_height),
                app.commit_graph_scroll.bounds(),
            )
        });
        let new_pointer = point(
            column_text_left(new_viewport, expanded_widths, CommitGraphColumn::Commit) + px(10.0),
            pointer.y,
        );
        let new_index = commit_at_position(new_pointer, new_viewport, 0.0, new_row_height, 80)
            .expect("pointer remains over the commit graph after rem changes");
        move_graph_pointer(cx, new_pointer);
        let rem_trigger = cx.update(|window, _| {
            window
                .find(graph_tooltip_trigger_id(
                    new_index,
                    CommitGraphTooltipColumn::Commit,
                ))
                .bounds()
        });
        assert_eq!(
            rem_trigger,
            tooltip_target_bounds(
                new_viewport,
                new_index,
                new_row_height,
                expanded_widths,
                CommitGraphTooltipColumn::Commit,
                px(0.0),
                new_rem_size,
            )
        );
        assert_ne!(rem_trigger.size.height, expanded_trigger.size.height);
        assert_tooltip_popup_uses_trigger_bounds(cx, rem_trigger);

        cx.update(|window, cx| window.hover("commit-graph-column-header", cx));
        cx.run_until_parked();
        assert!(
            cx.update(|window, _| window.try_find("commit-graph-text-tooltip-popup").is_none())
        );
    }

    #[test]
    fn graph_bottom_keeps_the_last_row_flush_with_the_viewport() {
        let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(400.0), px(100.0)));
        let row_height = px(36.0);
        let content_height = row_height * 4.0;
        let max_offset = content_height - viewport.size.height;
        let offset = scrolled_graph_offset(px(0.0), px(-1000.0), max_offset);
        assert_eq!(offset, px(-44.0));
        assert_eq!(
            visible_row_range(-offset, viewport.size.height, row_height, 4),
            1..4
        );

        let last_row = history_row_bounds(viewport, 3, row_height, -offset);
        assert_eq!(last_row.bottom(), viewport.bottom());
        let first_row = history_row_bounds(viewport, 1, row_height, -offset);
        assert_eq!(first_row.top(), viewport.top() - px(8.0));
    }

    #[test]
    fn comparison_prefixes_are_not_part_of_the_description() {
        assert_eq!(display_subject("A: first side"), "first side");
        assert_eq!(display_subject("B: second side"), "second side");
        assert_eq!(display_subject("[A] first side"), "first side");
        assert_eq!(display_subject("Add graph lanes"), "Add graph lanes");
        assert_eq!(
            display_subject("A legitimate subject"),
            "A legitimate subject"
        );
    }

    #[test]
    fn table_geometry_fills_the_viewport_without_reserving_an_overlay_scrollbar() {
        let viewport_width = 1000.0;
        let widths =
            resolved_column_widths(DEFAULT_COLUMN_WIDTHS, available_table_width(viewport_width));
        let table_right = table_right_from_widths(widths);

        assert_eq!(widths.iter().sum::<f32>(), 940.0);
        assert_eq!(f32::from(table_right), viewport_width);
    }

    #[test]
    fn partial_first_row_graph_mask_is_clipped_to_the_body_viewport() {
        let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(400.0), px(72.0)));
        let row = Bounds::new(point(px(100.0), px(32.0)), size(px(400.0), px(36.0)));
        let mask = graph_row_mask(viewport, row, px(288.0), px(120.0));

        assert_eq!(
            mask.bounds,
            Bounds::new(point(px(288.0), px(50.0)), size(px(120.0), px(18.0)))
        );
    }

    #[test]
    fn automatic_description_recomputes_with_the_available_width() {
        let widths = resolved_column_widths(DEFAULT_COLUMN_WIDTHS, 1000.0);
        assert_eq!(widths[CommitGraphColumn::Description.index()], 472.0);
        assert_eq!(widths.iter().sum::<f32>(), 1000.0);

        let shrunk = resolved_column_widths(DEFAULT_COLUMN_WIDTHS, 800.0);
        assert_eq!(shrunk[CommitGraphColumn::Description.index()], 272.0);
        assert_eq!(shrunk.iter().sum::<f32>(), 800.0);
    }

    #[test]
    fn manual_description_keeps_its_width_until_the_table_must_shrink() {
        let manual = [176.0, 120.0, 500.0, 80.0, 100.0, 52.0];
        assert_eq!(resolved_column_widths(manual, 1100.0), manual);

        let shrunk = resolved_column_widths(manual, 800.0);
        assert_eq!(shrunk[CommitGraphColumn::Description.index()], 272.0);
        assert_eq!(shrunk.iter().sum::<f32>(), 800.0);
    }

    #[test]
    fn narrow_viewports_keep_minimum_widths_and_overflow() {
        let widths = resolved_column_widths(DEFAULT_COLUMN_WIDTHS, 400.0);
        assert_eq!(widths[CommitGraphColumn::Description.index()], 120.0);
        assert_eq!(
            widths.iter().sum::<f32>() + COLUMN_GAP * COLUMN_GAP_COUNT as f32,
            708.0
        );
        assert_eq!(resolved_column_widths(widths, f32::NEG_INFINITY), widths);
    }

    #[test]
    fn resizing_a_column_preserves_the_automatic_description_marker() {
        for column in [CommitGraphColumn::Ref, CommitGraphColumn::Graph] {
            let resized = resize_column_widths(DEFAULT_COLUMN_WIDTHS, column, 40.0, 900.0);
            assert_eq!(
                resized[column.index()],
                DEFAULT_COLUMN_WIDTHS[column.index()] + 40.0
            );
            assert_eq!(resized[CommitGraphColumn::Description.index()], 0.0);
            assert_eq!(
                resolved_column_widths(resized, 900.0).iter().sum::<f32>(),
                900.0
            );
        }
    }

    #[test]
    fn resetting_a_column_preserves_the_automatic_description_marker() {
        let resized =
            resize_column_widths(DEFAULT_COLUMN_WIDTHS, CommitGraphColumn::Ref, 40.0, 900.0);
        let reset = reset_column_widths(resized, CommitGraphColumn::Ref, 900.0);
        assert_eq!(reset, DEFAULT_COLUMN_WIDTHS);
        assert_eq!(
            resolved_column_widths(reset, 900.0).iter().sum::<f32>(),
            900.0
        );
    }

    #[test]
    fn refs_header_and_tags_share_the_same_rem_inset() {
        for rem_size in [16.0, 20.0] {
            let inset = refs_inset(px(rem_size));
            assert_eq!(inset, px(rem_size * 0.75));
            assert_eq!(rems(REFS_INSET_REMS).to_pixels(px(rem_size)), inset);
        }
    }

    #[gpui_kit::test]
    fn narrow_commit_header_stays_inside_the_body_text_inset(cx: &mut gpui_kit::TestAppContext) {
        let (app, cx) = mount_graph(cx);
        let widths = [96.0, 120.0, 120.0, 64.0, 80.0, 48.0];
        app.update(cx, |app, cx| {
            app.commit_graph_column_widths = widths;
            cx.notify();
        });
        cx.run_until_parked();

        for rem_size in [px(16.0), px(20.0)] {
            cx.update(|window, cx| {
                window.set_rem_size(rem_size);
                window.render_frame(cx);
            });
            cx.run_until_parked();
            let (header, label, actual_rem) = cx.update(|window, _| {
                (
                    window.find("commit-graph-column-header").bounds(),
                    window.find("commit-graph-commit-header-label").bounds(),
                    window.rem_size(),
                )
            });
            assert_eq!(actual_rem, rem_size);
            assert_eq!(
                label.size.width,
                column_text_width(widths, CommitGraphColumn::Commit, actual_rem)
            );
            assert_eq!(
                label.right(),
                header.left() + table_right_from_widths(widths) - refs_inset(actual_rem)
            );
        }
    }

    #[gpui_kit::test]
    fn graph_lanes_stay_inside_the_body_and_never_repaint_the_column_header(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (app, cx) = mount_graph(cx);
        let (row_height, viewport, graph_offset, graph_width) = cx.read(|cx| {
            let app = app.read(cx);
            let viewport = app.commit_graph_scroll.bounds();
            let widths = resolved_column_widths(
                app.commit_graph_column_widths,
                available_table_width(f32::from(viewport.size.width)),
            );
            (
                px(app.commit_graph_row_height),
                viewport,
                px(widths[CommitGraphColumn::Ref.index()] + COLUMN_GAP),
                px(widths[CommitGraphColumn::Graph.index()]),
            )
        });
        let max_offset = row_height * 80.0 - viewport.size.height;
        let mut header_quads: Option<Vec<_>> = None;

        for offset in [px(0.0), row_height / 2.0, max_offset] {
            app.update(cx, |app, cx| {
                app.commit_graph_scroll.set_offset(point(px(0.0), -offset));
                cx.notify();
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
                let header = window.find("commit-graph-column-header").bounds();
                let body = window.find("commit-graph-body").bounds();
                let canvas = window.find("commit-history-canvas").bounds();
                assert!(window.try_find("commit-graph-header-lanes").is_none());
                assert_eq!(header.bottom(), body.top());
                assert_eq!(canvas, body);
                assert_eq!(canvas, window.find("commit-history-scroll").bounds());

                let quads = window.painted_quads();
                let scale = window.scale_factor();
                let to_pixels = |bounds: Bounds<gpui_kit::ScaledPixels>| {
                    Bounds::new(
                        point(
                            px(bounds.origin.x.as_f32() / scale),
                            px(bounds.origin.y.as_f32() / scale),
                        ),
                        size(
                            px(bounds.size.width.as_f32() / scale),
                            px(bounds.size.height.as_f32() / scale),
                        ),
                    )
                };
                let current_header_quads: Vec<_> = quads
                    .iter()
                    .filter(|quad| {
                        let overlap = header.intersect(&to_pixels(quad.content_mask.bounds));
                        overlap.size.width > px(0.0) && overlap.size.height > px(0.0)
                    })
                    .map(|quad| (quad.bounds, quad.background))
                    .collect();
                if let Some(expected) = &header_quads {
                    assert_eq!(&current_header_quads, expected, "offset {offset:?}");
                } else {
                    header_quads = Some(current_header_quads);
                }

                let graph_left = canvas.left() + graph_offset;
                let graph_cell = Bounds::new(
                    point(graph_left, canvas.top()),
                    size(graph_width, canvas.size.height),
                );
                let lane_quads: Vec<_> = quads
                    .iter()
                    .filter(|quad| {
                        let mask = to_pixels(quad.content_mask.bounds);
                        mask.size.width <= graph_width && graph_cell.intersect(&mask) == mask
                    })
                    .collect();
                assert!(!lane_quads.is_empty(), "offset {offset:?}");
                for quad in lane_quads {
                    let mask = to_pixels(quad.content_mask.bounds);
                    assert_eq!(canvas.intersect(&mask), mask, "offset {offset:?}");
                    let header_overlap = header.intersect(&mask);
                    assert!(
                        header_overlap.size.width == px(0.0)
                            || header_overlap.size.height == px(0.0),
                        "offset {offset:?}"
                    );
                }
            });
        }
    }

    #[test]
    fn resizing_handles_viewports_smaller_than_the_minimum_table_width() {
        let widths = [176.0, 120.0, 300.0, 80.0, 100.0, 52.0];

        for available_width in [f32::NEG_INFINITY, -100.0, 0.0, 400.0] {
            for delta in [-1000.0, 1000.0] {
                let resized =
                    resize_column_widths(widths, CommitGraphColumn::Commit, delta, available_width);
                assert_eq!(
                    resized[CommitGraphColumn::Commit.index()],
                    CommitGraphColumn::Commit.min_width()
                );
                assert_eq!(
                    resized[..CommitGraphColumn::Commit.index()],
                    [176.0, 120.0, 120.0, 80.0, 100.0]
                );
            }
        }
    }

    #[test]
    fn resizing_the_last_column_respects_both_viewport_and_column_limits() {
        let widths = [176.0, 120.0, 300.0, 80.0, 100.0, 52.0];
        let expanded = resize_column_widths(widths, CommitGraphColumn::Commit, 1000.0, 900.0);
        let viewport_limited =
            resize_column_widths(widths, CommitGraphColumn::Commit, 1000.0, 880.0);
        let shrunk = resize_column_widths(widths, CommitGraphColumn::Commit, -1000.0, 900.0);

        assert_eq!(expanded[CommitGraphColumn::Commit.index()], 120.0);
        assert_eq!(expanded.iter().sum::<f32>(), 896.0);
        assert_eq!(viewport_limited[CommitGraphColumn::Commit.index()], 104.0);
        assert_eq!(viewport_limited.iter().sum::<f32>(), 880.0);
        assert_eq!(shrunk[CommitGraphColumn::Commit.index()], 48.0);
        assert_eq!(shrunk.iter().sum::<f32>(), 824.0);
    }

    #[test]
    fn frame_dates_reuse_formatted_text_for_repeated_values() {
        rust_i18n::set_locale("en");
        let first_date = String::from("2024-01-01T12:00:00Z");
        let second_date = String::from("2024-01-02T12:00:00Z");
        let mut dates = FrameDates::default();

        let first = dates.get(&first_date);
        assert_eq!(first, "01 Jan 2024");
        let first_ptr = first as *const str;
        let repeated = dates.get(&first_date) as *const str;
        let second = dates.get(&second_date);
        assert_eq!(second, "02 Jan 2024");
        let same_day = dates.get("2024-01-01T23:59:59Z");

        assert_eq!(first_ptr, repeated);
        assert_eq!(first_ptr, same_day as *const str);
        assert_eq!(dates.entries.len(), 2);
    }

    #[test]
    fn short_oids_match_the_full_hex_encoder_without_allocating() {
        let mut oid = [0; 20];
        for (index, byte) in oid.iter_mut().enumerate() {
            *byte = index as u8;
        }
        let mut buffer = [0; 7];
        assert_eq!(short_oid_text(&oid, &mut buffer), "0001020");
        assert_eq!(
            short_oid_text(&oid, &mut buffer),
            &git_core::oid_hex(&oid)[..7]
        );

        let oid = [0xab; 20];
        assert_eq!(short_oid_text(&oid, &mut buffer), "abababa");
        assert_eq!(
            short_oid_text(&oid, &mut buffer),
            &git_core::oid_hex(&oid)[..7]
        );
    }

    #[test]
    fn curve_buffers_reuse_their_storage_between_rows() {
        let metrics = GraphMetrics::new(px(36.0), px(18.0));
        let mut curves = CurveBuffers::new(2);
        assert!(curves.paths.is_empty());

        push_incoming_bend(
            &mut curves,
            1,
            px(0.0),
            px(18.0),
            px(0.0),
            px(18.0),
            metrics,
        );

        let capacity = curves.paths.capacity();
        assert_eq!(curves.paths.len(), 2);
        assert!(curves.path_mut(1).take().is_some());
        assert!(curves.path_mut(1).is_none());
        assert_eq!(curves.paths.capacity(), capacity);
    }

    #[test]
    fn date_formatting_handles_boundaries_without_slicing_inside_utf8() {
        rust_i18n::set_locale("en");
        for value in ["", "2024", "2024-01-1", "not-a-date", "2024-13-01"] {
            assert_eq!(format_date(value), value);
        }
        assert_eq!(format_date("2024-01-01"), "01 Jan 2024");
        assert_eq!(format_date("2024-12-31T23:59:59Z"), "31 Dec 2024");
        assert_eq!(format_date("2024-01-xé"), "2024-01-xé");

        let months = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        for (index, month) in months.into_iter().enumerate() {
            let value = format!("2024-{:02}-02", index + 1);
            assert_eq!(format_date(&value), format!("02 {month} 2024"));
        }
    }

    #[test]
    fn resizing_moves_only_the_adjacent_column() {
        let widths = resize_column_widths(
            [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
            CommitGraphColumn::Date,
            24.0,
            900.0,
        );
        assert_eq!(widths, [176.0, 120.0, 300.0, 100.0, 80.0, 52.0]);
    }

    #[test]
    fn double_click_reset_restores_the_column_and_compensates_its_neighbor() {
        let widths = resize_column_widths(
            [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
            CommitGraphColumn::Date,
            24.0,
            900.0,
        );
        assert_eq!(
            reset_column_widths(widths, CommitGraphColumn::Date, 900.0),
            [176.0, 120.0, 300.0, 80.0, 100.0, 52.0]
        );

        let widths = resize_column_widths(
            [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
            CommitGraphColumn::Commit,
            28.0,
            900.0,
        );
        assert_eq!(
            reset_column_widths(widths, CommitGraphColumn::Commit, 900.0),
            [176.0, 120.0, 300.0, 80.0, 100.0, 52.0]
        );
    }

    #[test]
    fn double_click_reset_restores_automatic_description_width() {
        let widths = resize_column_widths(
            DEFAULT_COLUMN_WIDTHS,
            CommitGraphColumn::Description,
            180.0,
            900.0,
        );
        assert_eq!(
            reset_column_widths(widths, CommitGraphColumn::Description, 900.0),
            [176.0, 120.0, 0.0, 64.0, 100.0, 52.0]
        );
    }

    #[test]
    fn resizing_clamps_both_columns_to_their_limits() {
        let widths = resize_column_widths(
            [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
            CommitGraphColumn::Author,
            -1000.0,
            900.0,
        );
        assert_eq!(widths[CommitGraphColumn::Author.index()], 80.0);
        assert_eq!(widths[CommitGraphColumn::Commit.index()], 72.0);

        let widths = resize_column_widths(widths, CommitGraphColumn::Author, 1000.0, 900.0);
        assert_eq!(widths[CommitGraphColumn::Author.index()], 104.0);
        assert_eq!(widths[CommitGraphColumn::Commit.index()], 48.0);
    }

    #[test]
    fn graph_grows_into_description_without_changing_table_width() {
        let widths = [176.0, 120.0, 0.0, 80.0, 100.0, 52.0];
        let resized = resize_column_widths(widths, CommitGraphColumn::Graph, 36.0, 900.0);
        assert_eq!(resized[CommitGraphColumn::Graph.index()], 156.0);
        assert_eq!(resized[CommitGraphColumn::Description.index()], 0.0);
        assert_eq!(
            resolved_column_widths(resized, 900.0).iter().sum::<f32>(),
            900.0
        );
    }
}

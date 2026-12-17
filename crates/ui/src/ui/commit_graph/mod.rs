mod author_filter;
mod body;
mod geometry;
mod paint;
mod ref_badges;
mod text_cache;
mod tooltip;

use std::cell::RefCell;
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use web_time::Instant;

use lru::LruCache;

use githunk_review_model::{GraphLayout, GraphRow, LaneIndex};
use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::{
    Disableable, InteractiveElementExt, ResizeHandleRenderer, ResizeHandleState, Selectable,
    TooltipPositioner, Transition, transition,
};
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::combobox::{Combobox, ComboboxEvent, ComboboxState};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::resizable::resize_handle;
use gpui_kit::component::scroll::{ScrollableElement as _, Scrollbar};
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, ThemeColor, ThemeMode};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, Context, Corners, DragMoveEvent, Empty, Entity, Focusable, Hsla,
    Pixels, Point, ScrollHandle, SharedString, StyleRefinement, TextAlign, TextRun, TouchPhase,
    Window, canvas, deferred, div, fill, point, px, relative, rems, size,
};

use crate::{CommitGraphColumn, DragInsertSide, state::RepoTab, state::repo_tab::CommitAuthor};

pub use author_filter::{
    AuthorFilterComboboxState, AuthorFilterStore, author_filter_control,
    author_filter_scope_is_active,
};
use geometry::*;
pub use geometry::{available_table_width_for, reset_column_widths_for, resize_column_widths_for};
use ref_badges::*;
pub use ref_badges::{RefSlotMetadata, build_ref_slot_badges, compute_commit_branch_owners};
pub use text_cache::format_date;
use text_cache::*;
use tooltip::*;

pub type GraphStartResizeFn = Rc<dyn Fn(f32, CommitGraphColumn, &mut App)>;
pub type GraphDragResizeFn = Rc<dyn Fn(Pixels, &mut App)>;
pub type GraphColumnFn = Rc<dyn Fn(CommitGraphColumn, &mut App)>;
pub type GraphColumnDragMoveFn = Rc<dyn Fn(Option<(CommitGraphColumn, DragInsertSide)>, &mut App)>;
pub type GraphColumnDropFn = Rc<dyn Fn(CommitGraphColumn, CommitGraphColumn, &mut App)>;
pub type GraphBoolActionFn = Rc<dyn Fn(bool, &mut App)>;
pub type GraphSearchOptionsFn = Rc<dyn Fn(githunk_git_types::SearchOptions, &mut App)>;
pub type GraphWindowActionFn = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct CommitGraphProps<'a> {
    pub tab: Entity<RepoTab>,
    pub body_view: Entity<CommitGraphBodyView>,
    pub scroll_handle: ScrollHandle,
    pub horizontal_scroll: ScrollHandle,
    pub column_widths: [f32; 6],
    pub column_order: [CommitGraphColumn; 6],
    pub hidden_columns: &'a [CommitGraphColumn],
    pub column_drag_indicator: Option<(CommitGraphColumn, DragInsertSide)>,
    pub is_resizing: bool,
    pub row_height: &'a mut f32,
    pub lane_step: &'a mut f32,
    pub offset_y: &'a mut f32,
    pub commit_search_input: &'a Entity<InputState>,
    pub commit_search_open: bool,
    pub highlight_commit_chain: bool,
    pub author_filter: AnyElement,
    pub bisect_banner: Option<AnyElement>,
}

pub struct CommitGraphCallbacks {
    pub body_host: CommitGraphBodyHost,
    pub on_start_resize: GraphStartResizeFn,
    pub on_drag_resize: GraphDragResizeFn,
    pub on_end_resize: GraphActionFn,
    pub on_reset_column_width: GraphColumnFn,
    pub on_drag_column_move: GraphColumnDragMoveFn,
    pub on_drop_column: GraphColumnDropFn,
    pub on_toggle_column_visibility: GraphColumnFn,
    pub on_reset_columns: GraphActionFn,
    pub on_scroll_to_top: GraphActionFn,
    pub on_step_search: GraphBoolActionFn,
    pub on_set_search_options: GraphSearchOptionsFn,
    pub on_clear_search: GraphWindowActionFn,
    pub on_clear_visibility: GraphActionFn,
}

const COLUMN_GAP: f32 = 12.0;
const COLUMN_COUNT: usize = 6;
const REFS_INSET_REMS: f32 = 0.75;
/// Optical downward offset for single-line column header labels: GPUI centers
/// `[ascent, descent]` vertically, which leaves CJK and uppercase glyphs
/// slightly above the visual midpoint of the header bar and adjacent icons.
pub(super) const HEADER_LABEL_OPTICAL_OFFSET_REMS: f32 = 0.0625;
/// Dash length of a stash line. The gap between dashes matches it, so the mark
/// stays readable at the two-pixel lane width.
const DEFAULT_DASH: gpui_kit::Pixels = gpui_kit::px(4.0);
/// Samples used to turn a bend into a dashed curve.
const DASH_CURVE_SAMPLES: usize = 12;
const TAG_HORIZONTAL_PADDING: f32 = 6.0;
const REF_ICON_SIZE: f32 = 11.0;
const REF_ICON_GAP: f32 = 3.0;
const REF_PAIR_GAP: f32 = 2.0;
const REF_COUNT_FONT_SIZE: f32 = 10.0;
const BASE_ROW_HEIGHT_REMS: f32 = 2.25;
const BASE_LANE_STEP: f32 = 22.0;
/// Horizontal padding inside the graph column: lanes start this far from the
/// column edge and nodes keep the same inset on the right.
const LANE_INSET_LEFT: f32 = 12.0;
const LANE_INSET_RIGHT: f32 = 9.0;
pub const DEFAULT_COLUMN_WIDTHS: [f32; 6] = [160.0, 200.0, 0.0, 164.0, 120.0, 76.0];
const COMMIT_GRAPH_TOOLTIP_PRIORITY: usize = gpui_kit::base::POPUP_PRIORITY + 100;
const COMMIT_TEXT_CACHE_CAPACITY: usize = 96;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MergeParentState {
    pub commit_index: usize,
    pub lane: LaneIndex,
    pub color: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WipRowState {
    pub head_commit_index: Option<usize>,
    pub lane: LaneIndex,
    pub head_lane: LaneIndex,
    pub color: usize,
    pub change_count: usize,
    /// True whenever `.git/MERGE_HEAD` is present (even if that commit sits
    /// outside the loaded history window).
    pub is_merging: bool,
    /// Second parent commit from `.git/MERGE_HEAD` during a merge or pull
    /// conflict, drawn with a dashed connector into the WIP node (GitKraken-style).
    pub merge_parent: Option<MergeParentState>,
}

fn pick_unoccupied_wip_lane(
    layout: &GraphLayout,
    head_commit_index: usize,
    head_lane: LaneIndex,
) -> LaneIndex {
    if head_commit_index == 0 || layout.lane_count == 0 {
        return head_lane;
    }
    let lane_count = layout.lane_count;
    let mut occupied = vec![false; lane_count];
    for row in &layout.rows[..head_commit_index] {
        if let Some(slot) = occupied.get_mut(usize::from(row.lane)) {
            *slot = true;
        }
        for &lane in &row.incoming_lanes {
            if let Some(slot) = occupied.get_mut(usize::from(lane)) {
                *slot = true;
            }
        }
        for &lane in &row.outgoing_lanes {
            if let Some(slot) = occupied.get_mut(usize::from(lane)) {
                *slot = true;
            }
        }
    }
    if let Some(head_row) = layout.rows.get(head_commit_index) {
        for &lane in &head_row.incoming_lanes {
            if let Some(slot) = occupied.get_mut(usize::from(lane)) {
                *slot = true;
            }
        }
    }
    let max_lane = (lane_count - 1) as LaneIndex;
    layout.for_each_visible_through_lanes(0..head_commit_index, 0..=max_lane, |_, lanes| {
        for &lane in lanes {
            if let Some(slot) = occupied.get_mut(usize::from(lane)) {
                *slot = true;
            }
        }
    });
    if !occupied
        .get(usize::from(head_lane))
        .copied()
        .unwrap_or(false)
    {
        return head_lane;
    }
    occupied
        .iter()
        .position(|&busy| !busy)
        .map(|ix| ix as LaneIndex)
        .unwrap_or(lane_count as LaneIndex)
}

pub fn wip_row_for(
    history: &githunk_git_types::CommitHistory,
    layout: &GraphLayout,
    working_tree_change_count: usize,
    merge_head: Option<[u8; 20]>,
) -> Option<WipRowState> {
    if working_tree_change_count == 0 && merge_head.is_none() {
        return None;
    }
    if history.commits.is_empty() {
        return None;
    }
    let head = history.head?;
    let head_commit_index = history.commits.iter().position(|commit| commit.oid == head);
    let (lane, head_lane, color) = if let Some(head_index) = head_commit_index {
        let row = layout.rows.get(head_index)?;
        let (lane, color) = if let Some(wip_graph_row) = layout.wip_row.as_ref() {
            (wip_graph_row.lane, usize::from(wip_graph_row.color))
        } else {
            (
                pick_unoccupied_wip_lane(layout, head_index, row.lane),
                usize::from(row.color),
            )
        };
        (lane, row.lane, color)
    } else if history.truncated || layout.wip_row.is_some() {
        if let Some(wip_graph_row) = layout.wip_row.as_ref() {
            (
                wip_graph_row.lane,
                wip_graph_row.lane,
                usize::from(wip_graph_row.color),
            )
        } else {
            let lane = pick_unoccupied_wip_lane(layout, layout.rows.len(), 0);
            (lane, lane, 0)
        }
    } else {
        return None;
    };
    let merge_parent = merge_head.filter(|oid| *oid != head).and_then(|merge_oid| {
        let commit_index = history
            .commits
            .iter()
            .position(|commit| commit.oid == merge_oid)?;
        let merge_row = layout.rows.get(commit_index)?;
        Some(MergeParentState {
            commit_index,
            lane: merge_row.lane,
            color: usize::from(merge_row.color),
        })
    });
    Some(WipRowState {
        head_commit_index,
        lane,
        head_lane,
        color,
        change_count: working_tree_change_count,
        is_merging: merge_head.is_some(),
        merge_parent,
    })
}

pub fn commit_row_offset_for_tab(tab: &RepoTab) -> usize {
    let Some(history) = tab.history() else {
        return 0;
    };
    let Some(layout) = tab.graph_layout() else {
        return 0;
    };
    let (change_count, merge_head) = tab.graph_wip_display();
    usize::from(wip_row_for(history, layout, change_count, merge_head).is_some())
}

pub fn commit_lane_color(tab: &RepoTab, oid: [u8; 20], colors: ThemeColor) -> gpui_kit::Hsla {
    let Some(layout) = tab.graph_layout() else {
        return colors.info;
    };
    let Some(index) = tab.commit_index_by_oid(oid) else {
        return colors.info;
    };
    let Some(row) = layout.rows.get(index) else {
        return colors.info;
    };
    let palette = lane_palette(colors);
    lane_color(usize::from(row.color), &palette)
}

pub fn commit_owner_badges(
    tab: &RepoTab,
    oid: [u8; 20],
    ref_metadata: &RefSlotMetadata,
) -> Option<Vec<RefSlotBadge>> {
    let history = tab.history()?;
    let index = tab.commit_index_by_oid(oid)?;
    let owners = tab.commit_branch_owners()?;
    let tip_index = owners.get(index).copied().flatten()?;
    let tip_commit = history.commits.get(tip_index)?;
    let badges = build_ref_slot_badges(&tip_commit.refs, ref_metadata);
    (!badges.is_empty()).then_some(badges)
}

struct DraggedColumn;

#[derive(Clone, Copy)]
struct DraggedGraphColumn(CommitGraphColumn);

struct DraggedGraphColumnLabel(String);

impl gpui_kit::Render for DraggedGraphColumnLabel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2p5()
            .py_1()
            .rounded_sm()
            .bg(cx.theme().colors.accent)
            .text_color(cx.theme().colors.accent_foreground)
            .text_xs()
            .font_weight(gpui_kit::FontWeight::MEDIUM)
            .child(self.0.clone())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CommitHighlight {
    Selected,
    Base,
    Target,
}

#[derive(Clone, Copy, PartialEq, Eq)]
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

    fn is_empty(&self) -> bool {
        self.active.is_none() && self.len == 0
    }

    fn single_oid(&self) -> Option<[u8; 20]> {
        if self.len > 1 {
            return None;
        }
        if self.len == 1 {
            Some(self.selected[0])
        } else {
            self.active
        }
    }
}

use body::*;
pub use body::{CommitGraphBodyHost, CommitGraphBodyView, reveal_commit_lane};
use paint::*;

pub fn render(
    props: CommitGraphProps<'_>,
    callbacks: CommitGraphCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let tab = props.tab;
    let history = tab.read(cx).history().cloned();
    let layout = tab.read(cx).graph_layout().cloned();
    let selected_commits = SelectedCommits::new(
        tab.read(cx).selected_commits(),
        tab.read(cx).selected_commit(),
    );
    let comparison_pair = tab.read(cx).comparison_pair();
    let search_match = tab.read(cx).commit_search_match_oid();
    let search_query = SharedString::from(tab.read(cx).commit_search_query().trim().to_owned());
    let search_options = tab.read(cx).commit_search_options();
    let search_error = tab.read(cx).commit_search_error().map(ToOwned::to_owned);
    let search_query_active = !search_query.is_empty();
    let search_count = tab.read(cx).commit_search_match_count();
    let search_position = tab.read(cx).commit_search_match_position();
    let author_filter_active = tab.read(cx).commit_author_filter_active();
    let author_filter_matches = tab.read(cx).commit_author_match_oids();
    let loading = tab.read(cx).history_loading();
    let tab_loading = tab.read(cx).loading && tab.read(cx).snapshot.is_none() && history.is_none();
    let colors = cx.theme().colors;
    let author_filter = props.author_filter;

    let content: AnyElement = if tab_loading {
        loading_skeleton()
    } else if let (Some(history), Some(layout)) = (history, layout) {
        if history.commits.is_empty() {
            empty_state(&crate::t!("graph.no_commits"), colors)
        } else {
            let commits = history;
            let visible_columns =
                CommitGraphColumn::visible_columns(props.column_order, props.hidden_columns);
            let raw_column_widths = props.column_widths;
            let viewport_width = f32::from(props.scroll_handle.bounds().size.width);
            let available_width = if viewport_width > 0.0 {
                available_table_width_for(viewport_width, visible_columns.len())
            } else {
                available_table_width_for(
                    f32::from(window.bounds().size.width),
                    visible_columns.len(),
                )
            };
            let column_widths =
                resolved_column_widths_for(raw_column_widths, &visible_columns, available_width);

            let mut resize_positions = Vec::with_capacity(visible_columns.len());
            let mut cursor_x = px(0.0);
            for (idx, column) in visible_columns.iter().enumerate() {
                cursor_x += px(column_widths[column.index()]);
                resize_positions.push(cursor_x);
                if idx + 1 < visible_columns.len() {
                    cursor_x += px(COLUMN_GAP);
                }
            }

            let (
                tab_id,
                worktree,
                ref_metadata,
                working_tree_change_count,
                merge_head,
                working_tree_selected,
            ) = {
                let tab = tab.read(cx);
                let (working_tree_change_count, merge_head) = tab.graph_wip_display();
                (
                    tab.id,
                    tab.active_worktree.clone(),
                    tab.ref_slot_metadata(),
                    working_tree_change_count,
                    merge_head,
                    (tab.selected_commit().is_none() && tab.comparison_target().is_none())
                        || matches!(
                            tab.comparison_target(),
                            Some(crate::state::Comparison::Worktree { .. })
                        ),
                )
            };
            let body_view = props.body_view;
            let body_updated = sync_body(
                &body_view,
                &props.scroll_handle,
                &props.horizontal_scroll,
                props.row_height,
                props.lane_step,
                props.offset_y,
                callbacks.body_host,
                &tab,
                CommitGraphBodyState {
                    tab_id,
                    worktree,
                    commits,
                    layout,
                    selected_commits,
                    comparison_pair,
                    search_match,
                    search_query,
                    search_options,
                    author_filter_active,
                    author_filter_matches,
                    highlight_commit_chain: props.highlight_commit_chain,
                    ref_metadata,
                    working_tree_change_count,
                    merge_head,
                    working_tree_selected,
                    visible_columns: visible_columns.clone(),
                    raw_column_widths,
                    column_widths,
                },
                window,
                cx,
            );
            let body_element = if body_updated {
                body_view.into_any_element()
            } else {
                body_view
                    .cached(StyleRefinement::default().size_full())
                    .into_any_element()
            };

            let resize_header_id = |col: CommitGraphColumn| match col {
                CommitGraphColumn::Ref => "commit-ref-resize-header",
                CommitGraphColumn::Graph => "commit-graph-resize-header",
                CommitGraphColumn::Description => "commit-description-resize-header",
                CommitGraphColumn::Date => "commit-date-resize-header",
                CommitGraphColumn::Author => "commit-author-resize-header",
                CommitGraphColumn::Commit => "commit-commit-resize-header",
            };
            let resize_body_id = |col: CommitGraphColumn| match col {
                CommitGraphColumn::Ref => "commit-ref-resize-body",
                CommitGraphColumn::Graph => "commit-graph-resize-body",
                CommitGraphColumn::Description => "commit-description-resize-body",
                CommitGraphColumn::Date => "commit-date-resize-body",
                CommitGraphColumn::Author => "commit-author-resize-body",
                CommitGraphColumn::Commit => "commit-commit-resize-body",
            };
            let mut header_resize_handles = Vec::new();
            let mut body_resize_handles = Vec::new();
            for (index, &column) in visible_columns.iter().enumerate() {
                let show_idle_line = index + 1 < visible_columns.len();
                header_resize_handles.push(column_resize_handle(
                    resize_positions[index],
                    resize_header_id(column),
                    column,
                    show_idle_line,
                    callbacks.on_start_resize.clone(),
                    callbacks.on_end_resize.clone(),
                    callbacks.on_reset_column_width.clone(),
                ));
                body_resize_handles.push(column_resize_handle(
                    resize_positions[index],
                    resize_body_id(column),
                    column,
                    false,
                    callbacks.on_start_resize.clone(),
                    callbacks.on_end_resize.clone(),
                    callbacks.on_reset_column_width.clone(),
                ));
            }
            let on_drag_resize = callbacks.on_drag_resize;
            let on_end_resize = callbacks.on_end_resize;
            let on_scroll_to_top = callbacks.on_scroll_to_top;
            let menu_hidden = props.hidden_columns.to_vec();
            let on_toggle_column_visibility = callbacks.on_toggle_column_visibility;
            let on_reset_columns = callbacks.on_reset_columns;
            let flex_description = raw_column_widths[CommitGraphColumn::Description.index()] <= 0.0
                && visible_widths_sum(&visible_columns, column_widths) <= available_width + 0.5;

            let on_header_drag_move = callbacks.on_drag_column_move.clone();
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
                        .on_click(move |event, _, cx| {
                            if event.click_count() == 2 {
                                on_scroll_to_top(cx);
                            }
                        })
                        .on_drag_move::<DraggedGraphColumn>(
                            move |event: &DragMoveEvent<DraggedGraphColumn>, _, cx| {
                                if !event.bounds.contains(&event.event.position) {
                                    on_header_drag_move(None, cx);
                                }
                            },
                        )
                        .context_menu(move |mut menu, _, _| {
                            use gpui_kit::component::menu::PopupMenuItem;
                            for column in CommitGraphColumn::DEFAULT_ORDER {
                                let is_visible = column == CommitGraphColumn::Description
                                    || !menu_hidden.contains(&column);
                                let toggle = on_toggle_column_visibility.clone();
                                menu = menu.item(
                                    PopupMenuItem::new(column.label())
                                        .checked(is_visible)
                                        .disabled(column == CommitGraphColumn::Description)
                                        .on_click(move |_, _, cx| {
                                            toggle(column, cx);
                                        }),
                                );
                            }
                            let reset = on_reset_columns.clone();
                            menu.separator().item(
                                PopupMenuItem::new(crate::t!("graph.reset_columns").to_string())
                                    .icon(AssetIconName::RotateCcw)
                                    .on_click(move |_, _, cx| {
                                        reset(cx);
                                    }),
                            )
                        })
                        .occlude(true)
                        .child(column_header(
                            &visible_columns,
                            column_widths,
                            flex_description,
                            colors,
                            author_filter,
                            window.rem_size(),
                            props.column_drag_indicator,
                            callbacks.on_drag_column_move,
                            callbacks.on_drop_column,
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
                        .child(body_element)
                        .children(body_resize_handles),
                )
                .on_drag_move::<DraggedColumn>(
                    move |event: &DragMoveEvent<DraggedColumn>, _, cx| {
                        on_drag_resize(event.event.position.x, cx);
                    },
                )
                .on_drop::<DraggedColumn>(move |_, _, cx| {
                    on_end_resize(cx);
                })
                .when(props.is_resizing, |this| this.cursor_col_resize())
                .into_any_element()
        }
    } else if loading {
        loading_skeleton()
    } else {
        empty_state(&crate::t!("graph.history_not_loaded"), colors)
    };

    let search_focus_handle = props.commit_search_input.read(cx).focus_handle(cx);
    let on_next_action = callbacks.on_step_search.clone();
    let on_prev_action = callbacks.on_step_search.clone();
    let on_prev_click = callbacks.on_step_search.clone();
    let on_next_click = callbacks.on_step_search;
    let on_clear_search = callbacks.on_clear_search;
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
        .border_color(if search_error.is_some() {
            colors.danger
        } else {
            colors.border
        })
        .rounded_md()
        .shadow_lg()
        .track_focus(&search_focus_handle)
        .key_context("CommitSearch")
        .on_action(move |_: &crate::actions::NextCommitSearchMatch, _, cx| {
            on_next_action(true, cx);
        })
        .on_action(
            move |_: &crate::actions::PreviousCommitSearchMatch, _, cx| {
                on_prev_action(false, cx);
            },
        )
        .on_action(move |_: &crate::actions::ClearCommitSearch, window, cx| {
            on_clear_search(window, cx);
        })
        .child(
            div()
                .w(rems(12.5))
                .flex_shrink_0()
                .debug_selector(|| "commit-search-control".into())
                .child(
                    Input::new(props.commit_search_input)
                        .id("commit-search-input")
                        .aria_label(crate::t!("graph.search_commits").to_string())
                        .prefix(Icon::new(AssetIconName::Search))
                        .cleanable(true)
                        .w_full(),
                ),
        )
        .child({
            let on_toggle_case = callbacks.on_set_search_options.clone();
            Button::new("commit-search-case")
                .label("Aa")
                .small()
                .when(search_options.case_sensitive, |b| b.secondary())
                .when(!search_options.case_sensitive, |b| b.ghost())
                .toggled(search_options.case_sensitive)
                .tooltip(crate::t!("diff.search_match_case").to_string())
                .debug_selector(|| "commit-search-case".into())
                .on_click(move |_, _, cx| {
                    let mut next = search_options;
                    next.case_sensitive = !next.case_sensitive;
                    on_toggle_case(next, cx);
                })
        })
        .child({
            let on_toggle_word = callbacks.on_set_search_options.clone();
            Button::new("commit-search-word")
                .label("ab")
                .small()
                .when(search_options.whole_word, |b| b.secondary())
                .when(!search_options.whole_word, |b| b.ghost())
                .toggled(search_options.whole_word)
                .tooltip(crate::t!("diff.search_whole_word").to_string())
                .debug_selector(|| "commit-search-word".into())
                .on_click(move |_, _, cx| {
                    let mut next = search_options;
                    next.whole_word = !next.whole_word;
                    on_toggle_word(next, cx);
                })
        })
        .child({
            let on_toggle_regex = callbacks.on_set_search_options.clone();
            let regex_tooltip = search_error
                .clone()
                .unwrap_or_else(|| crate::t!("diff.search_regex").to_string());
            Button::new("commit-search-regex")
                .label(".*")
                .small()
                .when(search_options.regex, |b| b.secondary())
                .when(!search_options.regex, |b| b.ghost())
                .toggled(search_options.regex)
                .tooltip(regex_tooltip)
                .debug_selector(|| "commit-search-regex".into())
                .on_click(move |_, _, cx| {
                    let mut next = search_options;
                    next.regex = !next.regex;
                    on_toggle_regex(next, cx);
                })
        })
        .child(
            div()
                .w(rems(3.25))
                .flex_shrink_0()
                .text_right()
                .truncate()
                .text_color(if search_error.is_some() {
                    colors.danger
                } else {
                    colors.muted_foreground
                })
                .child(if let Some(err) = search_error {
                    err
                } else if search_query_active {
                    search_position.map_or_else(
                        || crate::t!("graph.search_empty", count = 0).to_string(),
                        |position| {
                            crate::t!(
                                "graph.search_position",
                                position = position,
                                count = search_count
                            )
                            .to_string()
                        },
                    )
                } else {
                    String::new()
                }),
        )
        .child(
            div()
                .debug_selector(|| "commit-search-previous".into())
                .child(
                    Button::new("commit-search-previous")
                        .icon(Icon::new(AssetIconName::ChevronUp))
                        .ghost()
                        .disabled(search_count == 0)
                        .accessibility_label(crate::t!("graph.previous_match").to_string())
                        .tooltip(crate::t!("graph.previous_match_tooltip").to_string())
                        .on_click(move |_: &gpui_kit::ClickEvent, _, cx| {
                            on_prev_click(false, cx);
                        }),
                ),
        )
        .child(
            div().debug_selector(|| "commit-search-next".into()).child(
                Button::new("commit-search-next")
                    .icon(Icon::new(AssetIconName::ChevronDown))
                    .ghost()
                    .disabled(search_count == 0)
                    .accessibility_label(crate::t!("graph.next_match").to_string())
                    .tooltip(crate::t!("graph.next_match_tooltip").to_string())
                    .on_click(move |_: &gpui_kit::ClickEvent, _, cx| {
                        on_next_click(true, cx);
                    }),
            ),
        );

    let visibility = tab.read(cx).history_visibility().clone();
    let is_solo = !visibility.solo.is_empty();
    let on_clear_visibility = callbacks.on_clear_visibility;
    let solo_banner = visibility_banner_content(&visibility).map(|(icon, text)| {
        let accent_color = if is_solo {
            colors.success
        } else {
            colors.warning
        };
        let exit = Button::new("graph-solo-exit")
            .icon(Icon::new(AssetIconName::Close).size_3())
            .xsmall()
            .ghost()
            .compact()
            .rounded_full()
            .accessibility_label(crate::t!("commit_menu.solo_exit").to_string())
            .tooltip(crate::t!("commit_menu.solo_exit").to_string())
            .on_click(move |_: &gpui_kit::ClickEvent, _, cx| {
                on_clear_visibility(cx);
            });
        div()
            .absolute()
            .bottom_3()
            .left_0()
            .right_0()
            .px_3()
            .flex()
            .justify_center()
            .child(
                div()
                    .id("graph-solo-banner")
                    .debug_selector(|| "graph-solo-banner".into())
                    .test_support()
                    .occlude()
                    .max_w(relative(0.85))
                    .flex()
                    .items_center()
                    .gap_2()
                    .h_7()
                    .pl_3()
                    .pr_1p5()
                    .rounded_full()
                    .bg(colors.popover.opacity(0.96))
                    .border_1()
                    .border_color(accent_color.opacity(0.45))
                    .shadow_lg()
                    .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation()
                    })
                    .child(
                        Icon::new(icon)
                            .size_3p5()
                            .flex_shrink_0()
                            .text_color(accent_color),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(colors.popover_foreground)
                            .child(text),
                    )
                    .child(exit.flex_shrink_0()),
            )
            .into_any_element()
    });

    div()
        .size_full()
        .bg(colors.background)
        .text_color(colors.foreground)
        .flex()
        .flex_col()
        .relative()
        .debug_selector(|| "commit-history-view".into())
        .children(props.bisect_banner)
        .child(content)
        .children(solo_banner)
        .when(props.commit_search_open, |this| this.child(search_overlay))
}

fn format_visibility_names(targets: &[githunk_git_types::VisibilityTarget]) -> String {
    let names = targets.iter().take(2).map(|target| target.label());
    let head = names.collect::<Vec<_>>().join(", ");
    let extra = targets.len().saturating_sub(2);
    if extra > 0 {
        crate::t!("graph.visibility_more", names = head, count = extra).to_string()
    } else {
        head
    }
}

fn visibility_banner_content(
    visibility: &githunk_git_types::HistoryVisibility,
) -> Option<(AssetIconName, String)> {
    if !visibility.solo.is_empty() {
        let names = format_visibility_names(&visibility.solo);
        Some((
            AssetIconName::Eye,
            crate::t!("graph.solo_banner", name = names).to_string(),
        ))
    } else if !visibility.hidden.is_empty() {
        let names = format_visibility_names(&visibility.hidden);
        Some((
            AssetIconName::EyeOff,
            crate::t!("graph.hidden_banner", name = names).to_string(),
        ))
    } else {
        None
    }
}

fn stash_reference_for_commit(
    commit: &githunk_git_types::CommitInfo,
    tab: &RepoTab,
) -> Option<String> {
    if let Some(snapshot) = tab.snapshot.as_ref()
        && let Some(stash) = snapshot
            .stashes
            .iter()
            .find(|stash| stash.oid == commit.oid)
    {
        return Some(stash.reference.clone());
    }
    commit.refs.iter().find_map(|reference| {
        if let Some(rest) = reference.strip_prefix("refs/stash@{") {
            Some(format!("stash@{{{rest}"))
        } else if reference.starts_with("stash@{") {
            Some(reference.clone())
        } else if reference == "refs/stash" {
            Some("stash@{0}".to_owned())
        } else {
            None
        }
    })
}

fn working_tree_context_menu(
    menu: gpui_kit::component::menu::PopupMenu,
    on_stash_changes: GraphActionFn,
    on_stage_all: GraphActionFn,
    on_unstage_all: GraphActionFn,
    on_discard_all: GraphWindowActionFn,
    tab: Entity<RepoTab>,
    cx: &gpui_kit::App,
) -> gpui_kit::component::menu::PopupMenu {
    use gpui_kit::component::menu::PopupMenuItem;

    let (busy, has_unstaged, has_staged) = {
        let tab = tab.read(cx);
        let changes = tab.changes();
        (
            tab.busy.is_some(),
            changes.iter().any(|change| change.unstaged.is_some()),
            changes.iter().any(|change| change.staged.is_some()),
        )
    };
    menu.item(
        PopupMenuItem::new(crate::t!("toolbar.stash").to_string())
            .icon(AssetIconName::ArchiveRestore)
            .disabled(busy || (!has_unstaged && !has_staged))
            .on_click(move |_, _, cx| on_stash_changes(cx)),
    )
    .item(
        PopupMenuItem::new(crate::t!("files.stage_all").to_string())
            .icon(AssetIconName::Plus)
            .disabled(busy || !has_unstaged)
            .on_click(move |_, _, cx| on_stage_all(cx)),
    )
    .item(
        PopupMenuItem::new(crate::t!("files.unstage_all").to_string())
            .icon(AssetIconName::Minus)
            .disabled(busy || !has_staged)
            .on_click(move |_, _, cx| on_unstage_all(cx)),
    )
    .separator()
    .item(
        PopupMenuItem::new(crate::t!("files.discard_all").to_string())
            .icon(AssetIconName::Trash)
            .disabled(busy || (!has_unstaged && !has_staged))
            .on_click(move |_, window, cx| on_discard_all(window, cx)),
    )
}

/// Placeholder rows shown while the repository or its history is being read.
///
/// They follow the real row rhythm — a lane dot, a ref chip, a subject and the
/// author/date columns — so the first painted frame already looks like the
/// commit list and nothing jumps when the commits replace it.
fn loading_skeleton() -> AnyElement {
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
            let ref_chip = 34.0 + ((row * 5) % 4) as f32 * 12.0;
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_3()
                .h(px(22.0))
                .child(
                    div().w(px(26.0)).flex().justify_center().child(
                        Skeleton::new()
                            .w(px(9.0))
                            .h(px(9.0))
                            .rounded_full()
                            .secondary(),
                    ),
                )
                .child(
                    Skeleton::new()
                        .w(px(ref_chip))
                        .h(px(11.0))
                        .rounded_sm()
                        .secondary(),
                )
                .child(
                    Skeleton::new()
                        .w(relative(subject))
                        .h(px(10.0))
                        .rounded_sm(),
                )
                .child(div().flex_1())
                .child(
                    Skeleton::new()
                        .w(px(58.0))
                        .h(px(9.0))
                        .rounded_sm()
                        .secondary(),
                )
                .child(
                    Skeleton::new()
                        .w(px(72.0))
                        .h(px(9.0))
                        .rounded_sm()
                        .secondary(),
                )
                .child(
                    Skeleton::new()
                        .w(px(46.0))
                        .h(px(9.0))
                        .rounded_sm()
                        .secondary(),
                )
        }))
        .into_any_element()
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
fn column_header(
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

#[cfg(test)]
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
    cx: &mut gpui_kit::App,
) {
    let scale_factor = window.scale_factor();
    let (row_top, center_y, bottom_y) = graph_row_geometry(bounds, metrics, scale_factor);
    let lane_step = px(snap_physical_pixels(f32::from(lane_step), scale_factor));
    let lane_origin = snapped_lane_origin(left, scale_factor);
    let lane_x = |lane: LaneIndex| lane_origin + lane_step * f32::from(lane);
    let lane_color = |color: usize| lane_color(color, lane_palette).opacity(opacity);
    let visible = |lane: LaneIndex| {
        let x = lane_x(lane);
        x >= viewport.left() - px(12.0) && x <= viewport.right() + px(12.0)
    };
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

    if visible(row.lane) {
        paint_graph_node(
            lane_x(row.lane),
            center_y,
            row,
            highlight,
            false,
            opacity,
            colors,
            background,
            lane_palette,
            metrics,
            None,
            window,
            cx,
        );
    }
}

#[cfg(test)]
mod column_header_tests {
    use super::*;

    #[gpui_kit::test]
    fn column_header_labels_align_vertically_across_all_columns(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::prelude::*;
        use gpui_kit::{Context, Render, Window, div, px, rems};

        struct HeaderHarness;

        impl Render for HeaderHarness {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let colors = cx.theme().colors;
                let author_label = crate::t!("graph.column_author").to_string();
                let author_control = div()
                    .w_full()
                    .flex()
                    .items_center()
                    .child(
                        gpui_kit::component::button::Button::new("test-author-filter")
                            .dropdown_caret(true)
                            .ghost()
                            .small()
                            .px_1()
                            .w_full()
                            .justify_between()
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .child(
                                div()
                                    .relative()
                                    .min_w_0()
                                    .top(rems(HEADER_LABEL_OPTICAL_OFFSET_REMS))
                                    .text_sm()
                                    .line_height(rems(1.0))
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(author_label)
                                    .id("commit-graph-author-header-label")
                                    .debug_selector(|| "commit-graph-author-header-label".into())
                                    .test_support(),
                            )
                            .on_click(|_, _, _| {}),
                    )
                    .into_any_element();

                div().w(px(900.0)).h(px(120.0)).child(column_header(
                    &CommitGraphColumn::DEFAULT_ORDER,
                    DEFAULT_COLUMN_WIDTHS,
                    true,
                    colors,
                    author_control,
                    window.rem_size(),
                    None,
                    Rc::new(|_, _| {}),
                    Rc::new(|_, _, _| {}),
                ))
            }
        }

        cx.update(gpui_kit::init);
        let (_view, vcx) = cx.add_window_view(|_, _| HeaderHarness);
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        let header = vcx
            .debug_bounds("commit-graph-column-header")
            .expect("column header bounds");
        let label_selectors = [
            "commit-graph-ref-header-label",
            "commit-graph-graph-header-label",
            "commit-graph-description-header-label",
            "commit-graph-author-header-label",
            "commit-graph-date-header-label",
            "commit-graph-commit-header-label",
        ];
        let mut centers = Vec::new();
        for selector in label_selectors {
            let bounds = vcx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("missing header label bounds for {selector}"));
            assert!(
                bounds.top() >= header.top() && bounds.bottom() <= header.bottom(),
                "{selector} bounds {bounds:?} overflow header {header:?}"
            );
            centers.push((selector, f32::from(bounds.center().y)));
        }
        let baseline = centers[0].1;
        for (selector, center_y) in &centers {
            assert!(
                (*center_y - baseline).abs() <= 1.0,
                "{selector} vertical center {center_y} diverged from baseline {baseline} ({centers:?})"
            );
        }
    }
}

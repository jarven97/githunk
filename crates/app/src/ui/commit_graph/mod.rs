mod author_filter;
mod geometry;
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
use std::time::{Duration, Instant};

use lru::LruCache;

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
use gpui_kit::component::scroll::{ScrollableElement as _, Scrollbar, ScrollbarMode};
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, ThemeColor, ThemeMode};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Bounds, Context, Corners, DragMoveEvent, Empty, Entity, Focusable, Hsla, Pixels,
    Point, ScrollHandle, SharedString, StyleRefinement, TextAlign, TextRun, TouchPhase, WeakEntity,
    canvas, deferred, div, fill, linear_color_stop, linear_gradient, point, px, relative, rems,
    size,
};
use review_model::{GraphLayout, GraphRow, LaneIndex};

use crate::{CommitGraphColumn, GitHunk, state::RepoTab, state::repo_tab::CommitAuthor};

use author_filter::*;
pub(crate) use author_filter::{AuthorFilterComboboxState, author_filter_scope_is_active};
use geometry::*;
use ref_badges::*;
use text_cache::*;
use tooltip::*;

const COLUMN_GAP: f32 = 12.0;
const COLUMN_COUNT: usize = 6;
const COLUMN_GAP_COUNT: usize = COLUMN_COUNT - 1;
const REFS_INSET_REMS: f32 = 0.75;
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
pub(crate) const DEFAULT_COLUMN_WIDTHS: [f32; 6] = [176.0, 260.0, 0.0, 80.0, 100.0, 52.0];
const COMMIT_GRAPH_TOOLTIP_PRIORITY: usize = gpui_kit::base::POPUP_PRIORITY + 100;
const COMMIT_TEXT_CACHE_CAPACITY: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WipRowState {
    pub(crate) head_commit_index: usize,
    pub(crate) lane: LaneIndex,
    pub(crate) color: usize,
    pub(crate) change_count: usize,
}

pub(crate) fn wip_row_for(
    history: &git_core::CommitHistory,
    layout: &GraphLayout,
    working_tree_change_count: usize,
) -> Option<WipRowState> {
    if working_tree_change_count == 0 {
        return None;
    }
    let head = history.head?;
    let head_commit_index = history
        .commits
        .iter()
        .position(|commit| commit.oid == head)?;
    let row = layout.rows.get(head_commit_index)?;
    Some(WipRowState {
        head_commit_index,
        lane: row.lane,
        color: usize::from(row.color),
        change_count: working_tree_change_count,
    })
}

pub(crate) fn commit_row_offset_for_tab(tab: &RepoTab) -> usize {
    let Some(history) = tab.history() else {
        return 0;
    };
    let Some(layout) = tab.graph_layout() else {
        return 0;
    };
    usize::from(wip_row_for(history, layout, tab.changes().len()).is_some())
}

struct DraggedColumn;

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
}

const SCROLL_GESTURE_TIMEOUT: Duration = Duration::from_millis(120);
const SCROLL_AXIS_UNLOCK_RATIO: f32 = 1.9;
const SCROLL_AXIS_UNLOCK_MIN_DELTA: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GraphScrollAxis {
    Horizontal,
    Vertical,
}

#[derive(Default)]
struct GraphScrollGesture {
    last_event: Option<Instant>,
    axis: Option<GraphScrollAxis>,
}

impl GraphScrollGesture {
    fn resolve(
        &mut self,
        delta: Point<Pixels>,
        precise: bool,
        touch_phase: TouchPhase,
        shift: bool,
        can_scroll_x: bool,
    ) -> Point<Pixels> {
        self.resolve_at(
            delta,
            precise,
            touch_phase,
            shift,
            can_scroll_x,
            Instant::now(),
        )
    }

    fn resolve_at(
        &mut self,
        mut delta: Point<Pixels>,
        precise: bool,
        touch_phase: TouchPhase,
        shift: bool,
        can_scroll_x: bool,
        now: Instant,
    ) -> Point<Pixels> {
        if shift && delta.x == px(0.0) && delta.y != px(0.0) {
            delta = if can_scroll_x {
                point(delta.y, px(0.0))
            } else {
                point(px(0.0), px(0.0))
            };
        } else if !can_scroll_x {
            delta.x = px(0.0);
        }

        let abs_x = f32::from(delta.x).abs();
        let abs_y = f32::from(delta.y).abs();
        let lock = |axis: GraphScrollAxis| match axis {
            GraphScrollAxis::Horizontal => point(delta.x, px(0.0)),
            GraphScrollAxis::Vertical => point(px(0.0), delta.y),
        };
        let dominant = || {
            if abs_x > abs_y {
                GraphScrollAxis::Horizontal
            } else {
                GraphScrollAxis::Vertical
            }
        };

        if matches!(touch_phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            let axis = self.axis.unwrap_or_else(dominant);
            self.last_event = None;
            self.axis = None;
            return if abs_x == 0.0 && abs_y == 0.0 {
                point(px(0.0), px(0.0))
            } else {
                lock(axis)
            };
        }

        if abs_x == 0.0 && abs_y == 0.0 {
            if touch_phase == TouchPhase::Started {
                self.last_event = None;
                self.axis = None;
            }
            return point(px(0.0), px(0.0));
        }

        if !precise {
            self.last_event = None;
            self.axis = None;
            return lock(dominant());
        }

        let starts_new_gesture = touch_phase == TouchPhase::Started
            || self
                .last_event
                .is_none_or(|last| now.duration_since(last) >= SCROLL_GESTURE_TIMEOUT);
        let mut axis = if starts_new_gesture {
            dominant()
        } else {
            self.axis.unwrap_or_else(dominant)
        };
        if !starts_new_gesture && abs_x.max(abs_y) >= SCROLL_AXIS_UNLOCK_MIN_DELTA {
            match axis {
                GraphScrollAxis::Vertical
                    if abs_x > abs_y && abs_x >= abs_y * SCROLL_AXIS_UNLOCK_RATIO =>
                {
                    axis = GraphScrollAxis::Horizontal;
                }
                GraphScrollAxis::Horizontal
                    if abs_y > abs_x && abs_y >= abs_x * SCROLL_AXIS_UNLOCK_RATIO =>
                {
                    axis = GraphScrollAxis::Vertical;
                }
                _ => {}
            }
        }

        self.last_event = Some(now);
        self.axis = Some(axis);
        lock(axis)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CommitGraphThemeKey {
    mode: ThemeMode,
    radius_bits: u32,
    colors_hash: u64,
}

impl CommitGraphThemeKey {
    fn from_app(cx: &gpui_kit::App) -> Self {
        let theme = cx.theme();
        let colors = theme.colors;
        let mut hasher = DefaultHasher::new();
        for color in [
            colors.background,
            colors.foreground,
            colors.accent,
            colors.accent_foreground,
            colors.muted_foreground,
            colors.list_hover,
            colors.list_even,
            colors.list_active,
            colors.info,
            colors.success,
            colors.primary,
            colors.border,
        ] {
            hsla_bits(color).hash(&mut hasher);
        }
        lane_palette_hash(colors).hash(&mut hasher);
        Self {
            mode: theme.mode,
            radius_bits: f32::from(theme.radius).to_bits(),
            colors_hash: hasher.finish(),
        }
    }
}

#[derive(Clone)]
struct CommitGraphBodyState {
    tab_id: u64,
    worktree: PathBuf,
    commits: Arc<git_core::CommitHistory>,
    layout: Arc<GraphLayout>,
    selected_commits: SelectedCommits,
    comparison_pair: Option<git_core::CommitPair>,
    search_match: Option<[u8; 20]>,
    search_query: SharedString,
    author_filter_active: bool,
    author_filter_matches: Arc<HashSet<[u8; 20]>>,
    ref_metadata: Arc<RefSlotMetadata>,
    working_tree_change_count: usize,
    working_tree_selected: bool,
    column_widths: [f32; 6],
}

impl CommitGraphBodyState {
    fn matches(&self, other: &Self) -> bool {
        self.tab_id == other.tab_id
            && self.worktree == other.worktree
            && Arc::ptr_eq(&self.commits, &other.commits)
            && Arc::ptr_eq(&self.layout, &other.layout)
            && self.selected_commits == other.selected_commits
            && self.comparison_pair == other.comparison_pair
            && self.search_match == other.search_match
            && self.search_query == other.search_query
            && self.author_filter_active == other.author_filter_active
            && Arc::ptr_eq(&self.author_filter_matches, &other.author_filter_matches)
            && self.ref_metadata.fingerprint == other.ref_metadata.fingerprint
            && self.working_tree_change_count == other.working_tree_change_count
            && self.working_tree_selected == other.working_tree_selected
            && self.column_widths.map(f32::to_bits) == other.column_widths.map(f32::to_bits)
    }
}

pub(crate) struct CommitGraphBodyView {
    app: Option<WeakEntity<GitHunk>>,
    tab: Option<Entity<RepoTab>>,
    state: Option<CommitGraphBodyState>,
    scroll_handle: ScrollHandle,
    horizontal_scroll: ScrollHandle,
    hover: CommitGraphHover,
    text_cache: CommitTextCacheHandle,
    scroll_gesture: GraphScrollGesture,
    last_scroll_offset: Point<Pixels>,
    last_horizontal_offset: Pixels,
    last_rem_size: Pixels,
    last_scale_factor: f32,
    last_theme_key: Option<CommitGraphThemeKey>,
    last_locale: String,
    #[cfg(test)]
    render_count: usize,
}

impl CommitGraphBodyView {
    pub(crate) fn new(scroll_handle: ScrollHandle, horizontal_scroll: ScrollHandle) -> Self {
        Self {
            app: None,
            tab: None,
            state: None,
            scroll_handle,
            horizontal_scroll,
            hover: CommitGraphHover::default(),
            text_cache: CommitTextCacheHandle::default(),
            scroll_gesture: GraphScrollGesture::default(),
            last_scroll_offset: point(px(0.0), px(0.0)),
            last_horizontal_offset: px(0.0),
            last_rem_size: px(0.0),
            last_scale_factor: 0.0,
            last_theme_key: None,
            last_locale: String::new(),
            #[cfg(test)]
            render_count: 0,
        }
    }
}

fn snapped_row_height(window: &gpui_kit::Window) -> Pixels {
    px(snap_physical_pixels(
        f32::from(gpui_kit::rems(BASE_ROW_HEIGHT_REMS).to_pixels(window.rem_size())),
        window.scale_factor(),
    ))
}

#[allow(clippy::too_many_arguments)]
fn sync_body(
    view: &Entity<CommitGraphBodyView>,
    app: &mut GitHunk,
    tab: &Entity<RepoTab>,
    next_state: CommitGraphBodyState,
    window: &mut gpui_kit::Window,
    cx: &mut Context<GitHunk>,
) -> bool {
    let rem_size = window.rem_size();
    let scale_factor = window.scale_factor();
    let theme_key = CommitGraphThemeKey::from_app(cx);
    let scroll_offset = app.commit_graph_scroll.offset();
    let horizontal_offset = app.commit_graph_horizontal_scroll.offset().x;
    let locale = crate::i18n::current();

    let unchanged = {
        let current = view.read(cx);
        let state_matches = current
            .state
            .as_ref()
            .is_some_and(|state| state.matches(&next_state));
        state_matches
            && current.tab.as_ref().is_some_and(|t| t == tab)
            && current.last_scroll_offset == scroll_offset
            && current.last_horizontal_offset == horizontal_offset
            && current.last_rem_size == rem_size
            && current.last_scale_factor.to_bits() == scale_factor.to_bits()
            && current.last_theme_key == Some(theme_key)
            && current.last_locale == locale
    };

    app.commit_graph_row_height = f32::from(snapped_row_height(window));
    app.commit_graph_lane_step = f32::from(px(snap_physical_pixels(BASE_LANE_STEP, scale_factor)));
    app.commit_graph_offset_y = f32::from((-scroll_offset.y).max(px(0.0)));

    if unchanged {
        return false;
    }

    let app_weak = cx.weak_entity();
    let tab_entity = tab.clone();
    view.update(cx, |view, _| {
        let context_changed = view.state.as_ref().is_none_or(|prev| {
            prev.tab_id != next_state.tab_id || prev.worktree != next_state.worktree
        });
        if context_changed {
            view.hover = CommitGraphHover::default();
            view.scroll_gesture = GraphScrollGesture::default();
        }
        view.app = Some(app_weak);
        view.tab = Some(tab_entity);
        view.state = Some(next_state);
        view.last_scroll_offset = scroll_offset;
        view.last_horizontal_offset = horizontal_offset;
        view.last_rem_size = rem_size;
        view.last_scale_factor = scale_factor;
        view.last_theme_key = Some(theme_key);
        view.last_locale = locale;
    });
    true
}

/// Width of the graph column's scrollable content: every lane plus the insets
/// the paint pass puts around the nodes.
///
/// The scrollbar range and a horizontal reveal both read it, so they cannot
/// disagree about where the content ends.
fn graph_content_width(
    lane_count: usize,
    lane_step: gpui_kit::Pixels,
    viewport_width: gpui_kit::Pixels,
) -> gpui_kit::Pixels {
    let lanes = lane_count.max(1) as f32 * f32::from(lane_step);
    // Three extra pixels past the trailing inset keep the last node's stroke
    // from sitting exactly on the content edge.
    let content = lanes + LANE_INSET_LEFT + LANE_INSET_RIGHT + 3.0;
    px(content.max(f32::from(viewport_width)))
}

/// Scrolls the graph horizontally so `lane`'s node is inside the column.
///
/// Revealing a commit used to stop at its row. A commit can be on screen
/// vertically and still be off to the side: the graph column only shows as
/// many lanes as fit, and the rest need the horizontal scrollbar. The node is
/// centered when it is outside and left alone when it is already visible,
/// mirroring what the vertical reveal does.
pub(crate) fn reveal_commit_lane(app: &mut GitHunk, lane: LaneIndex, lane_count: usize) -> bool {
    let graph_col_width = app.commit_graph_column_widths[CommitGraphColumn::Graph.index()];
    let ref_width = app.commit_graph_column_widths[CommitGraphColumn::Ref.index()];
    let scroll_width = f32::from(app.commit_graph_scroll.bounds().size.width);
    let visible_graph_width = if scroll_width > 0.0 {
        graph_col_width.min((scroll_width - ref_width - COLUMN_GAP).max(0.0))
    } else {
        graph_col_width
    };
    let lane_step = if app.commit_graph_lane_step > 0.0 {
        app.commit_graph_lane_step
    } else {
        BASE_LANE_STEP
    };
    if graph_col_width <= 0.0 || visible_graph_width <= 0.0 || lane_step <= 0.0 {
        return false;
    }
    let content_width = f32::from(graph_content_width(
        lane_count,
        px(lane_step),
        px(graph_col_width),
    ));
    let max_horizontal = (content_width - graph_col_width).max(0.0);
    if max_horizontal <= 0.0 {
        return false;
    }
    // `paint_history` draws lanes at `graph_column_left + COLUMN_GAP + LANE_INSET_LEFT + LANE_INSET_RIGHT + offset_x`.
    let graph_column_width = visible_graph_width + COLUMN_GAP;
    let lane_x_unscrolled =
        COLUMN_GAP + LANE_INSET_LEFT + LANE_INSET_RIGHT + lane_step * f32::from(lane);
    let offset = f32::from(app.commit_graph_horizontal_scroll.offset().x);
    let safe_margin = f32::from(commit_node_radius(px(lane_step))) + GRAPH_NODE_EDGE_GAP + 4.0;
    let on_screen = lane_x_unscrolled + offset;
    if on_screen >= safe_margin && on_screen <= graph_column_width - safe_margin {
        return false;
    }
    let target = (graph_column_width * 0.5 - lane_x_unscrolled).clamp(-max_horizontal, 0.0);
    if (target - offset).abs() < 0.5 {
        return false;
    }
    app.commit_graph_horizontal_scroll.set_offset(point(
        px(target),
        app.commit_graph_horizontal_scroll.offset().y,
    ));
    true
}

impl gpui_kit::Render for CommitGraphBodyView {
    fn render(
        &mut self,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        #[cfg(test)]
        {
            self.render_count += 1;
        }
        let Some(state) = self.state.clone() else {
            return div().size_full().into_any_element();
        };
        if state.commits.commits.is_empty() {
            return div().size_full().into_any_element();
        }
        let Some(app_weak) = self.app.clone() else {
            return div().size_full().into_any_element();
        };
        let Some(tab) = self.tab.clone() else {
            return div().size_full().into_any_element();
        };

        let commits = state.commits;
        let layout = state.layout;
        let selected_commits = state.selected_commits;
        let comparison_pair = state.comparison_pair;
        let search_match = state.search_match;
        let search_query = state.search_query;
        let author_filter_active = state.author_filter_active;
        let author_filter_matches = state.author_filter_matches;
        let column_widths = state.column_widths;
        let colors = cx.theme().colors;

        let row_height = snapped_row_height(window);
        let lane_step = px(snap_physical_pixels(BASE_LANE_STEP, window.scale_factor()));
        let graph_viewport_width = px(column_widths[CommitGraphColumn::Graph.index()]);
        let graph_width = graph_content_width(layout.lane_count, lane_step, graph_viewport_width);
        let max_horizontal = (graph_width - graph_viewport_width).max(px(0.0));
        let clamped_x = self
            .horizontal_scroll
            .offset()
            .x
            .clamp(-max_horizontal, px(0.0));
        if clamped_x != self.horizontal_scroll.offset().x {
            self.horizontal_scroll.set_offset(point(clamped_x, px(0.0)));
        }
        self.last_scroll_offset = self.scroll_handle.offset();
        self.last_horizontal_offset = clamped_x;

        let ref_width = px(column_widths[CommitGraphColumn::Ref.index()]);
        let viewport = self.scroll_handle.bounds();
        let paint_offset_y = f32::from((-self.scroll_handle.offset().y).max(px(0.0)));
        let wip_row = wip_row_for(&commits, &layout, state.working_tree_change_count);
        let wip_offset = usize::from(wip_row.is_some());
        let working_tree_selected = state.working_tree_selected;
        let paint_hovered_wip = self.hover.hovered_wip(
            wip_offset,
            viewport,
            paint_offset_y,
            row_height,
            commits.commits.len(),
        );
        let paint_hovered =
            self.hover
                .hovered_commit(&commits, wip_offset, viewport, paint_offset_y, row_height);
        let tooltip_target = self.hover.tooltip_target(
            &commits,
            wip_offset,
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
            let fitted = self.text_cache.0.borrow_mut().get_or_fit(
                &commits,
                &layout,
                &state.ref_metadata,
                target.commit.index,
                column_widths,
                window.rem_size(),
                lane_color(
                    usize::from(layout.rows[target.commit.index].color),
                    &lane_palette,
                )
                .opacity(content_opacity),
                colors,
                is_selected,
                is_search_match,
                content_opacity,
                author_filter_active,
                is_dimmed,
                &search_query,
                window,
            );
            let text = fitted.tooltip_text(target.column)?.to_owned();
            Some(CommitGraphTooltip {
                target,
                text,
                bounds: tooltip_target_bounds(
                    viewport,
                    target.visual_index,
                    row_height,
                    column_widths,
                    target.column,
                    px(paint_offset_y),
                    window.rem_size(),
                ),
            })
        });
        let text_tooltip =
            text_tooltip.filter(|_| tooltip_max_width > px(0.0) && tooltip_max_height > px(0.0));

        let total_rows = commits.commits.len() + wip_offset;
        let content_height = row_height * total_rows as f32;
        let paint_commits = commits.clone();
        let paint_layout = layout.clone();
        let paint_search_query = search_query.clone();
        let paint_author_filter_matches = author_filter_matches.clone();
        let paint_ref_metadata = state.ref_metadata.clone();
        let paint_horizontal_scroll = self.horizontal_scroll.clone();
        let paint_text_cache = self.text_cache.clone();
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
                                    wip_row,
                                    working_tree_selected,
                                    &selected_commits,
                                    paint_hovered_wip,
                                    paint_hovered,
                                    comparison_pair,
                                    search_match,
                                    &paint_search_query,
                                    author_filter_active,
                                    &paint_author_filter_matches,
                                    &paint_ref_metadata,
                                    colors,
                                    paint_offset_y,
                                    paint_horizontal_scroll.clone(),
                                    row_height,
                                    column_widths,
                                    graph_viewport_width,
                                    lane_step,
                                    &paint_text_cache,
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
            .map(|tooltip| commit_graph_tooltip_trigger(tooltip, state.tab_id, viewport));
        let tooltip_overlay = text_tooltip.as_ref().map(|tooltip| {
            commit_graph_tooltip_overlay(
                tooltip,
                state.tab_id,
                tooltip_max_width,
                tooltip_max_height,
                window,
                cx,
            )
        });

        let click_commits = commits.clone();
        let click_ref_metadata = state.ref_metadata.clone();
        let click_column_widths = column_widths;
        let click_app = app_weak.clone();
        let hover_commits = commits.clone();
        let hover_rem_size = window.rem_size();
        let move_commits = commits.clone();
        let context_commits = commits.clone();
        let context_app = app_weak.clone();
        let context_tab = tab.clone();
        let context_scope = crate::ui::commit_menu::CommitMenuScope::new(tab.read(cx));
        let context_text_cache = self.text_cache.clone();
        let context_view = cx.entity();
        let scroll_app = app_weak;

        let history_scroll = div()
            .relative()
            .size_full()
            .min_h_0()
            .id("commit-history-scroll")
            .debug_selector(|| "commit-history-scroll".into())
            .test_support()
            .track_scroll(&self.scroll_handle)
            .overflow_hidden()
            .cursor_pointer()
            .on_click(move |event, _, cx| {
                let Some(app_entity) = click_app.upgrade() else {
                    return;
                };
                app_entity.update(cx, |app, cx| {
                    if app.commit_graph_resize_origin.is_some() {
                        return;
                    }
                    let viewport = app.commit_graph_scroll.bounds();
                    let offset_y = f32::from((-app.commit_graph_scroll.offset().y).max(px(0.0)));
                    let Some(visual_index) = commit_at_position(
                        event.position(),
                        viewport,
                        offset_y,
                        row_height,
                        click_commits.commits.len() + wip_offset,
                    ) else {
                        return;
                    };
                    if wip_offset > 0 && visual_index == 0 {
                        app.select_working_tree(cx);
                        return;
                    }
                    let commit = &click_commits.commits[visual_index - wip_offset];
                    let oid = commit.oid;
                    let modifiers = event.modifiers();
                    let in_ref_column = event.position().x >= viewport.left()
                        && event.position().x
                            < viewport.left()
                                + px(click_column_widths[CommitGraphColumn::Ref.index()])
                                + px(COLUMN_GAP);
                    if event.click_count() == 2
                        && in_ref_column
                        && !modifiers.secondary(cx)
                        && !modifiers.control
                        && !modifiers.shift
                        && let Some(target) =
                            build_ref_slot_badges(&commit.refs, &click_ref_metadata)
                                .into_iter()
                                .next()
                                .and_then(|badge| badge.checkout_target)
                    {
                        match target {
                            GraphBranchCheckout::Local(branch) => {
                                app.checkout_local_branch_ref(branch, cx);
                            }
                            GraphBranchCheckout::Remote(remote_branch) => {
                                app.checkout_remote_branch_ref(remote_branch, cx);
                            }
                        }
                        return;
                    }
                    // On macOS `secondary` is Command; also accept the
                    // physical Control key for additive selection.
                    if modifiers.secondary(cx) || modifiers.control {
                        app.toggle_commit_selection(oid, cx);
                    } else {
                        app.select_commit(oid, cx);
                    }
                });
            })
            .on_mouse_move(
                cx.listener(move |view, event: &gpui_kit::MouseMoveEvent, _, cx| {
                    let viewport = view.scroll_handle.bounds();
                    let offset_y = f32::from((-view.scroll_handle.offset().y).max(px(0.0)));
                    if view.hover.update_position(
                        Some(event.position),
                        &move_commits,
                        wip_offset,
                        viewport,
                        offset_y,
                        row_height,
                        column_widths,
                        hover_rem_size,
                    ) {
                        cx.notify();
                    }
                }),
            )
            .on_hover(cx.listener(move |view, hovered: &bool, window, cx| {
                let viewport = view.scroll_handle.bounds();
                let offset_y = f32::from((-view.scroll_handle.offset().y).max(px(0.0)));
                if view.hover.update_position(
                    (*hovered).then_some(window.mouse_position()),
                    &hover_commits,
                    wip_offset,
                    viewport,
                    offset_y,
                    row_height,
                    column_widths,
                    hover_rem_size,
                ) {
                    cx.notify();
                }
            }))
            .on_scroll(
                cx.listener(move |view, event: &gpui_kit::ScrollEvent, window, cx| {
                    if event.modifiers.control || event.modifiers.platform {
                        return;
                    }
                    let viewport = view.scroll_handle.bounds();
                    let delta = event.delta.pixel_delta(window.line_height());
                    let can_scroll_x = graph_width > graph_viewport_width;
                    let resolved = view.scroll_gesture.resolve(
                        delta,
                        event.delta.precise(),
                        event.touch_phase,
                        event.modifiers.shift,
                        can_scroll_x,
                    );
                    if resolved.x != px(0.0) {
                        let max_offset = (graph_width - graph_viewport_width).max(px(0.0));
                        let current_x = view.horizontal_scroll.offset().x;
                        let next_x = scrolled_graph_offset(current_x, resolved.x, max_offset);
                        if next_x != current_x {
                            view.horizontal_scroll.set_offset(point(next_x, px(0.0)));
                            view.last_horizontal_offset = next_x;
                            cx.notify();
                        }
                    } else if resolved.y != px(0.0) {
                        let max_offset = (content_height - viewport.size.height).max(px(0.0));
                        let current = view.scroll_handle.offset();
                        let next_y = scrolled_graph_offset(current.y, resolved.y, max_offset);
                        if next_y != current.y {
                            view.scroll_handle.set_offset(point(current.x, next_y));
                            view.last_scroll_offset = view.scroll_handle.offset();
                            let offset_y = f32::from((-next_y).max(px(0.0)));
                            scroll_app
                                .update(cx, |app, _| {
                                    app.commit_graph_offset_y = offset_y;
                                })
                                .ok();
                            cx.notify();
                        }
                    } else {
                        return;
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }),
            )
            .context_menu(move |menu, window, cx| {
                let (viewport, offset_y) = context_view.update(cx, |view, cx| {
                    if view.hover.position.is_some() {
                        view.hover.position = None;
                        cx.notify();
                    }
                    (
                        view.scroll_handle.bounds(),
                        f32::from((-view.scroll_handle.offset().y).max(px(0.0))),
                    )
                });
                let visual_index = commit_at_position(
                    window.mouse_position(),
                    viewport,
                    offset_y,
                    row_height,
                    context_commits.commits.len() + wip_offset,
                );
                let Some(context_app) = context_app.upgrade() else {
                    return menu;
                };
                if wip_offset > 0 && visual_index == Some(0) {
                    return working_tree_context_menu(menu, context_app, context_tab.clone(), cx);
                }
                let commit = visual_index.and_then(|index| {
                    context_commits
                        .commits
                        .get(index.saturating_sub(wip_offset))
                });
                if let Some(commit) = commit
                    && let Some(stash_reference) =
                        stash_reference_for_commit(commit, context_tab.read(cx))
                {
                    let worktree = context_tab.read(cx).active_worktree.clone();
                    return crate::ui::sidebar::build_stash_context_menu(
                        menu,
                        context_app.downgrade(),
                        context_tab.clone(),
                        worktree,
                        stash_reference,
                        window,
                        cx,
                    );
                }
                let commit_index = visual_index.and_then(|index| index.checked_sub(wip_offset));
                let oid = commit.map(|commit| commit.oid);
                let fallback_owner_oid = commit_index.and_then(|index| {
                    context_text_cache.owner_oid_for_commit(index, &context_commits)
                });
                crate::ui::commit_menu::build(
                    menu,
                    context_app,
                    context_tab.clone(),
                    context_scope.clone(),
                    oid,
                    None,
                    fallback_owner_oid,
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
                    .h(content_height)
                    .when(wip_offset > 0, |content| {
                        content.child(
                            div()
                                .id("commit-history-wip-row")
                                .debug_selector(|| "commit-history-wip-row".into())
                                .test_support()
                                .w_full()
                                .h(row_height),
                        )
                    }),
            );

        let (track_left, track_width) = horizontal_scrollbar_track(ref_width, graph_viewport_width);
        let scrollbar_content_width = track_width + max_horizontal;
        let horizontal_scrollbar = div()
            .absolute()
            .left(track_left)
            .bottom_0()
            .w(track_width)
            .h(Scrollbar::width())
            .id("commit-graph-horizontal-scroll")
            .debug_selector(|| "commit-graph-horizontal-scroll".into())
            .test_support()
            .child(
                Scrollbar::horizontal(&self.horizontal_scroll)
                    .id("commit-graph-horizontal-scrollbar")
                    .mode(ScrollbarMode::Always)
                    .scroll_size(size(scrollbar_content_width, px(0.0)))
                    .viewport_from_layout(),
            );

        div()
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .child(history_scroll)
            .child(history_canvas)
            .when_some(tooltip_trigger, |this, tooltip| this.child(tooltip))
            .when_some(tooltip_overlay, |this, tooltip| this.child(tooltip))
            .child(horizontal_scrollbar)
            .vertical_scrollbar(&self.scroll_handle)
            .into_any_element()
    }
}

fn horizontal_scrollbar_track(
    ref_width: gpui_kit::Pixels,
    graph_viewport_width: gpui_kit::Pixels,
) -> (gpui_kit::Pixels, gpui_kit::Pixels) {
    (ref_width, graph_viewport_width + px(COLUMN_GAP))
}

pub(crate) fn render(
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
    let search_query = SharedString::from(tab.read(cx).commit_search_query().trim().to_owned());
    let search_query_active = !search_query.is_empty();
    let search_count = tab.read(cx).commit_search_match_count();
    let search_position = tab.read(cx).commit_search_match_position();
    let author_filter_active = tab.read(cx).commit_author_filter_active();
    let author_filter_matches = tab.read(cx).commit_author_match_oids();
    let loading = tab.read(cx).history_loading();
    let tab_loading = tab.read(cx).loading && tab.read(cx).snapshot.is_none() && history.is_none();
    let colors = cx.theme().colors;
    let author_filter = author_filter_control(app, cx, window, tab.clone());

    let content: AnyElement = if tab_loading {
        loading_skeleton()
    } else if let (Some(history), Some(layout)) = (history, layout) {
        if history.commits.is_empty() {
            empty_state(&crate::t!("graph.no_commits"), colors)
        } else {
            let commits = history;
            let mut column_widths = app.commit_graph_column_widths;
            let viewport_width = f32::from(app.commit_graph_scroll.bounds().size.width);
            let available_width = if viewport_width > 0.0 {
                available_table_width(viewport_width)
            } else {
                available_table_width(f32::from(window.bounds().size.width))
            };
            column_widths = resolved_column_widths(column_widths, available_width);
            let graph_viewport_width = px(column_widths[CommitGraphColumn::Graph.index()]);
            let ref_width = px(column_widths[CommitGraphColumn::Ref.index()]);
            let subject_width = px(column_widths[CommitGraphColumn::Description.index()]);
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

            let (tab_id, worktree, ref_metadata, working_tree_change_count, working_tree_selected) = {
                let tab = tab.read(cx);
                (
                    tab.id,
                    tab.active_worktree.clone(),
                    Arc::new(RefSlotMetadata::from_snapshot(tab.snapshot.as_ref())),
                    tab.changes().len(),
                    tab.selected_commit().is_none() && tab.comparison_target().is_none(),
                )
            };
            let body_view = app.commit_graph_view.clone();
            let body_updated = sync_body(
                &body_view,
                app,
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
                    author_filter_active,
                    author_filter_matches,
                    ref_metadata,
                    working_tree_change_count,
                    working_tree_selected,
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
                        .child(body_element)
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
        loading_skeleton()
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

    let visibility = tab.read(cx).history_visibility().clone();
    let solo_banner = visibility_banner_content(&visibility).map(|(icon, text)| {
        let exit = Button::new("graph-solo-exit")
            .icon(Icon::new(AssetIconName::Close))
            .ghost()
            .small()
            .w_6()
            .h_6()
            .p_0()
            .accessibility_label(crate::t!("commit_menu.solo_exit").to_string())
            .tooltip(crate::t!("commit_menu.solo_exit").to_string())
            .on_click(cx.listener(|app, _: &gpui_kit::ClickEvent, _, cx| {
                if let Some(tab) = app.active_tab() {
                    app.clear_history_visibility(&tab, cx);
                }
            }));
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .h_7()
            .px_3()
            .bg(colors.accent)
            .border_b_1()
            .border_color(colors.border)
            .id("graph-solo-banner")
            .debug_selector(|| "graph-solo-banner".into())
            .test_support()
            .child(
                Icon::new(icon)
                    .xsmall()
                    .text_color(colors.accent_foreground),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(colors.accent_foreground)
                    .child(text),
            )
            .child(div().flex_1())
            .child(exit)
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
        .children(solo_banner)
        .child(content)
        .when(app.commit_search_open, |this| this.child(search_overlay))
}

fn format_visibility_names(targets: &[git_core::VisibilityTarget]) -> String {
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
    visibility: &git_core::HistoryVisibility,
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

fn stash_reference_for_commit(commit: &git_core::CommitInfo, tab: &RepoTab) -> Option<String> {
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
    app: Entity<GitHunk>,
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
    let stash_app = app.clone();
    let stage_app = app.clone();
    let unstage_app = app;
    menu.item(
        PopupMenuItem::new(crate::t!("toolbar.stash").to_string())
            .icon(AssetIconName::ArchiveRestore)
            .disabled(busy || (!has_unstaged && !has_staged))
            .on_click(move |_, _, cx| {
                stash_app.update(cx, |app, cx| app.stash_changes(false, cx));
            }),
    )
    .item(
        PopupMenuItem::new(crate::t!("files.stage_all").to_string())
            .icon(AssetIconName::Plus)
            .disabled(busy || !has_unstaged)
            .on_click(move |_, _, cx| {
                stage_app.update(cx, |app, cx| app.stage_all(cx));
            }),
    )
    .item(
        PopupMenuItem::new(crate::t!("files.unstage_all").to_string())
            .icon(AssetIconName::Minus)
            .disabled(busy || !has_staged)
            .on_click(move |_, _, cx| {
                unstage_app.update(cx, |app, cx| app.unstage_all(cx));
            }),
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

fn blend_head_tint(
    background: gpui_kit::Hsla,
    is_head: bool,
    highlight: Option<CommitHighlight>,
    is_search_match: bool,
    tint: gpui_kit::Hsla,
) -> gpui_kit::Hsla {
    if is_head && highlight.is_none() && !is_search_match {
        background.blend(tint)
    } else {
        background
    }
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
fn paint_wip_connector_line(
    window: &mut gpui_kit::Window,
    bounds: Bounds<gpui_kit::Pixels>,
    wip: WipRowState,
    x: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    offset_y: gpui_kit::Pixels,
    row_height: gpui_kit::Pixels,
    wip_offset: usize,
    graph_metrics: GraphMetrics,
    scale_factor: f32,
) {
    let wip_bounds = history_row_bounds(bounds, 0, row_height, offset_y);
    let (_, wip_center_y, _) = graph_row_geometry(wip_bounds, graph_metrics, scale_factor);
    let head_bounds = history_row_bounds(
        bounds,
        wip.head_commit_index + wip_offset,
        row_height,
        offset_y,
    );
    let (_, head_center_y, _) = graph_row_geometry(head_bounds, graph_metrics, scale_factor);
    let base_top = wip_center_y + graph_metrics.node_radius;
    let period = f32::from(graph_metrics.dash) * 2.0;
    let skip_periods = ((f32::from(bounds.top() - graph_metrics.dash - base_top)) / period)
        .floor()
        .max(0.0);
    let span_top = base_top + px(skip_periods * period);
    let span_bottom = head_center_y.min(bounds.bottom() + graph_metrics.line_width);
    if span_bottom > span_top {
        paint_dashed_vertical_line(
            window,
            x,
            span_top,
            span_bottom,
            color,
            graph_metrics.line_width,
            graph_metrics.dash,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_history(
    bounds: Bounds<gpui_kit::Pixels>,
    commits: &Arc<git_core::CommitHistory>,
    layout: &Arc<GraphLayout>,
    wip_row: Option<WipRowState>,
    working_tree_selected: bool,
    selected: &SelectedCommits,
    hovered_wip: bool,
    hovered: Option<HoveredCommit>,
    comparison_pair: Option<git_core::CommitPair>,
    search_match: Option<[u8; 20]>,
    search_query: &SharedString,
    author_filter_active: bool,
    author_filter_matches: &HashSet<[u8; 20]>,
    ref_metadata: &RefSlotMetadata,
    colors: ThemeColor,
    offset_y: f32,
    horizontal_scroll: gpui_kit::ScrollHandle,
    row_height: gpui_kit::Pixels,
    column_widths: [f32; 6],
    graph_viewport_width: gpui_kit::Pixels,
    lane_step: gpui_kit::Pixels,
    text_cache: &CommitTextCacheHandle,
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
    let wip_offset = usize::from(wip_row.is_some());
    let total_rows = commits.commits.len() + wip_offset;
    let visible_visual_rows = visible_row_range(offset_y, viewport_height, row_height, total_rows);
    let paint_wip_row = wip_row.filter(|_| visible_visual_rows.contains(&0));
    let first_row = visible_visual_rows.start.saturating_sub(wip_offset);
    let last_row = visible_visual_rows
        .end
        .saturating_sub(wip_offset)
        .min(commits.commits.len());
    // Glyph culling in `ShapedLine::paint` keys off the line box, so a row that
    // is scrolled past the top edge still needs the clip rect it is drawn into.
    let clip_top = window.content_mask().bounds.top();
    let refs_left = bounds.origin.x + refs_inset(window.rem_size());
    let ref_width = px(column_widths[CommitGraphColumn::Ref.index()]);
    let graph_origin_x = bounds.origin.x + ref_width + px(COLUMN_GAP);
    let (graph_column_left_offset, graph_column_width) =
        horizontal_scrollbar_track(ref_width, graph_viewport_width);
    let graph_column_left = bounds.origin.x + graph_column_left_offset;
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
    let mut curves_normal = CurveBuffers::new(layout.color_count);
    let mut curves_dimmed = CurveBuffers::new(layout.color_count);
    let scale_factor = window.scale_factor();
    // Span cleanly between the Ref/Graph and Graph/Description dividers so
    // left- and right-clamped nodes sit flush with symmetric margins.
    let graph_viewport = Bounds::new(
        point(graph_column_left, bounds.top()),
        size(graph_column_width, bounds.size.height),
    );
    let lane_step = px(snap_physical_pixels(f32::from(lane_step), scale_factor));
    let lane_origin = snapped_lane_origin(graph_left, scale_factor);
    let lane_x = |lane: LaneIndex| lane_origin + lane_step * f32::from(lane);
    let lane_visible = |lane: LaneIndex| {
        let x = lane_x(lane);
        x >= graph_viewport.left() - px(12.0) && x <= graph_viewport.right() + px(12.0)
    };
    let head_oid = commits.head;
    let visuals = |index: usize| -> RowVisuals {
        let commit = &commits.commits[index];
        let is_selected = selected.contains(commit.oid);
        let is_head = head_oid == Some(commit.oid);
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
        let head_tint = lane_color(usize::from(layout.rows[index].color), &lane_palette)
            .opacity(if is_hovered { 0.16 } else { 0.11 });
        RowVisuals {
            highlight,
            is_selected,
            is_head,
            is_hovered,
            opacity: if is_dimmed { 0.28 } else { 1.0 },
            background: blend_head_tint(
                history_row_background(index, highlight, is_search_match, is_hovered, colors),
                is_head,
                highlight,
                is_search_match,
                head_tint,
            ),
            is_search_match,
        }
    };

    // Row fills first: paint WIP row (if visible) and visible commits cleanly.
    if let Some(wip) = paint_wip_row {
        let row_bounds = history_row_bounds(bounds, 0, row_height, offset_y);
        let row_bounds = Bounds::new(row_bounds.origin, size(table_width, row_height));
        let clipped_radius = row_radius.min(row_height / 4.0);
        let painted_row_bounds = Bounds::new(
            point(row_bounds.origin.x + px(4.0), row_bounds.origin.y + px(1.0)),
            size(
                (row_bounds.size.width - px(8.0)).max(px(0.0)),
                row_height - px(2.0),
            ),
        );
        let wip_lane_color = lane_color(wip.color, &lane_palette);
        let wip_bg = if working_tree_selected {
            colors.accent
        } else if hovered_wip {
            colors
                .background
                .blend(wip_lane_color.opacity(0.14))
                .blend(colors.list_hover.opacity(0.25))
        } else {
            colors.background.blend(wip_lane_color.opacity(0.08))
        };
        window.paint_quad(
            fill(painted_row_bounds, wip_bg).corner_radii(Corners::all(clipped_radius)),
        );
        if working_tree_selected {
            window.paint_quad(fill(
                Bounds::new(row_bounds.origin, size(px(2.0), row_height)),
                wip_lane_color,
            ));
        }
    }

    for (offset, row) in layout.rows[first_row..last_row].iter().enumerate() {
        let index = first_row + offset;
        let visual_index = index + wip_offset;
        let row_bounds = history_row_bounds(bounds, visual_index, row_height, offset_y);
        let row_bounds = Bounds::new(row_bounds.origin, size(table_width, row_height));
        let clipped_radius = row_radius.min(row_height / 4.0);
        let painted_row_bounds = Bounds::new(
            point(row_bounds.origin.x + px(4.0), row_bounds.origin.y + px(1.0)),
            size(
                (row_bounds.size.width - px(8.0)).max(px(0.0)),
                row_height - px(2.0),
            ),
        );
        let visuals = visuals(index);
        window.paint_quad(
            fill(painted_row_bounds, visuals.background).corner_radii(Corners::all(clipped_radius)),
        );
        if visuals.is_search_match {
            window.paint_quad(fill(
                Bounds::new(row_bounds.origin, size(px(2.0), row_height)),
                colors.primary,
            ));
        } else if visuals.is_head {
            window.paint_quad(fill(
                Bounds::new(row_bounds.origin, size(px(2.0), row_height)),
                lane_color(usize::from(row.color), &lane_palette).opacity(visuals.opacity),
            ));
        }
    }

    let rem_size = window.rem_size();
    let mut text_cache = text_cache.0.borrow_mut();
    text_cache.sync_epoch(
        commits,
        layout,
        ref_metadata,
        column_widths,
        rem_size,
        colors,
        author_filter_active,
        search_query,
    );

    // Paint the entire commit graph (merged vertical lane runs, viewport-clipped
    // bends and horizontal bridges, WIP connector, and nodes) under a single column content mask.
    window.with_content_mask(
        Some(graph_column_mask(
            bounds,
            graph_column_left,
            graph_column_width,
        )),
        |window| {
            let line_width = graph_metrics.line_width;
            let wip_rail_placement = wip_row.map(|wip| {
                (
                    wip,
                    clamped_graph_node_placement(
                        lane_x(wip.lane),
                        graph_viewport,
                        graph_metrics.node_radius,
                        lane_step,
                    ),
                )
            });
            if let Some((wip, placement)) = wip_rail_placement
                && placement.edge.is_none()
                && lane_visible(wip.lane)
            {
                let wip_lane_color = lane_color(wip.color, &lane_palette);
                paint_wip_connector_line(
                    window,
                    bounds,
                    wip,
                    lane_x(wip.lane),
                    wip_lane_color,
                    offset_y,
                    row_height,
                    wip_offset,
                    graph_metrics,
                    scale_factor,
                );
            }
            if let Some(visible_lanes) =
                visible_lane_range(layout.lane_count, lane_origin, lane_step, graph_viewport)
            {
                let min_lane = *visible_lanes.start();
                let max_lane = *visible_lanes.end();
                let mut runs = LaneRuns::new_window(min_lane, max_lane);
                let mut out = |run: LaneRun| {
                    if run.dashed {
                        paint_dashed_vertical_line(
                            window,
                            run.x,
                            run.top,
                            run.bottom,
                            run.color,
                            line_width,
                            graph_metrics.dash,
                        );
                    } else {
                        paint_vertical_line(
                            window, run.x, run.top, run.bottom, run.color, line_width,
                        );
                    }
                };
                let lane_range = (min_lane as LaneIndex)..=(max_lane as LaneIndex);
                layout.for_each_visible_through_lanes_with_colors(
                    first_row..last_row,
                    lane_range,
                    |index, through_lanes| {
                        let row = &layout.rows[index];
                        let row_bounds =
                            history_row_bounds(bounds, index + wip_offset, row_height, offset_y);
                        let (top, center, bottom) =
                            graph_row_geometry(row_bounds, graph_metrics, scale_factor);
                        let opacity = visuals(index).opacity;
                        let palette_color =
                            |color: usize| lane_color(color, &lane_palette).opacity(opacity);
                        for &(lane, color) in through_lanes {
                            if lane_visible(lane) {
                                runs.push(
                                    &mut out,
                                    index,
                                    lane,
                                    lane_x(lane),
                                    palette_color(usize::from(color)),
                                    top,
                                    bottom,
                                    row.dashed_lanes.contains(&lane),
                                );
                            }
                        }
                        for &lane in &row.incoming_lanes {
                            if lane == row.lane && lane_visible(lane) {
                                runs.push(
                                    &mut out,
                                    index,
                                    lane,
                                    lane_x(lane),
                                    palette_color(layout.incoming_lane_color(row, lane)),
                                    top,
                                    center,
                                    row.dashed_incoming_lanes.contains(&lane),
                                );
                            }
                        }
                        for &lane in &row.outgoing_lanes {
                            if lane == row.lane && lane_visible(lane) {
                                runs.push(
                                    &mut out,
                                    index,
                                    lane,
                                    lane_x(lane),
                                    palette_color(layout.outgoing_lane_color(row, lane)),
                                    center,
                                    bottom,
                                    row.dashed_outgoing_lanes.contains(&lane),
                                );
                            }
                        }
                        runs.end_row(index, &mut out);
                    },
                );
                runs.finish(&mut out);
            }

            let vis_left = graph_viewport.left() - px(4.0);
            let vis_right = graph_viewport.right() + px(4.0);
            for index in first_row..last_row {
                let row = &layout.rows[index];
                let row_bounds =
                    history_row_bounds(bounds, index + wip_offset, row_height, offset_y);
                let (row_top, center_y, bottom_y) =
                    graph_row_geometry(row_bounds, graph_metrics, scale_factor);
                let opacity = visuals(index).opacity;
                let curves = if opacity < 1.0 {
                    &mut curves_dimmed
                } else {
                    &mut curves_normal
                };
                let to_row_x = lane_x(row.lane);

                for &lane in &row.incoming_lanes {
                    if lane == row.lane {
                        continue;
                    }
                    let color = layout.incoming_lane_color(row, lane);
                    let dashed = row.dashed_incoming_lanes.contains(&lane);
                    let from = point(lane_x(lane), row_top);
                    let to = point(to_row_x, center_y);
                    match plan_bend_draw(from, to, graph_metrics, true, vis_left, vis_right) {
                        BendDraw::Skip => {}
                        BendDraw::HorizontalBridge { left, right, y } => {
                            let bridge_color = lane_color(color, &lane_palette).opacity(opacity);
                            if dashed {
                                paint_dashed_horizontal_line(
                                    window,
                                    left,
                                    right,
                                    y,
                                    bridge_color,
                                    line_width,
                                    graph_metrics.dash,
                                );
                            } else {
                                paint_horizontal_line(
                                    window,
                                    left,
                                    right,
                                    y,
                                    bridge_color,
                                    line_width,
                                );
                            }
                        }
                        BendDraw::ClippedPath { from, bend, to } => {
                            push_planned_bend(curves, color, from, bend, to, graph_metrics, dashed);
                        }
                    }
                }
                for &lane in &row.outgoing_lanes {
                    if lane == row.lane {
                        continue;
                    }
                    let color = layout.outgoing_lane_color(row, lane);
                    let dashed = row.dashed_outgoing_lanes.contains(&lane);
                    let from = point(to_row_x, center_y);
                    let to = point(lane_x(lane), bottom_y);
                    match plan_bend_draw(from, to, graph_metrics, false, vis_left, vis_right) {
                        BendDraw::Skip => {}
                        BendDraw::HorizontalBridge { left, right, y } => {
                            let bridge_color = lane_color(color, &lane_palette).opacity(opacity);
                            if dashed {
                                paint_dashed_horizontal_line(
                                    window,
                                    left,
                                    right,
                                    y,
                                    bridge_color,
                                    line_width,
                                    graph_metrics.dash,
                                );
                            } else {
                                paint_horizontal_line(
                                    window,
                                    left,
                                    right,
                                    y,
                                    bridge_color,
                                    line_width,
                                );
                            }
                        }
                        BendDraw::ClippedPath { from, bend, to } => {
                            push_planned_bend(curves, color, from, bend, to, graph_metrics, dashed);
                        }
                    }
                }
            }
            curves_normal.paint(|color| lane_color(color, &lane_palette), window);
            curves_dimmed.paint(
                |color| lane_color(color, &lane_palette).opacity(0.28),
                window,
            );

            let paint_wip_node = |node_x: gpui_kit::Pixels,
                                  node_opacity: f32,
                                  force_halo: bool,
                                  window: &mut gpui_kit::Window| {
                if let Some(wip) = paint_wip_row {
                    let wip_bounds = history_row_bounds(bounds, 0, row_height, offset_y);
                    let (_, wip_center_y, _) =
                        graph_row_geometry(wip_bounds, graph_metrics, scale_factor);
                    let wip_color = lane_color(wip.color, &lane_palette).opacity(node_opacity);
                    let wip_bg = if working_tree_selected {
                        colors.accent
                    } else {
                        colors.background
                    };
                    if force_halo
                        || halo_fits_viewport(
                            point(node_x, wip_center_y),
                            graph_metrics.halo_radius,
                            graph_viewport,
                        )
                    {
                        paint_circle(
                            window,
                            node_x,
                            wip_center_y,
                            graph_metrics.halo_radius,
                            wip_bg,
                        );
                    }
                    paint_circle(
                        window,
                        node_x,
                        wip_center_y,
                        graph_metrics.node_radius,
                        wip_bg,
                    );
                    paint_dashed_circle(
                        window,
                        node_x,
                        wip_center_y,
                        graph_metrics.node_radius,
                        wip_color,
                        px(1.6),
                    );
                }
            };

            let mut clamped_wip: Option<ClampedNodePlacement> = None;
            if let Some(wip) = paint_wip_row {
                let raw_x = lane_x(wip.lane);
                let placement = clamped_graph_node_placement(
                    raw_x,
                    graph_viewport,
                    graph_metrics.node_radius,
                    lane_step,
                );
                if placement.edge.is_some() {
                    clamped_wip = Some(placement);
                } else {
                    paint_wip_node(placement.x, 1.0, false, window);
                }
            }

            let mut clamped_nodes: Vec<(usize, ClampedNodePlacement)> = Vec::new();
            for index in first_row..last_row {
                let row = &layout.rows[index];
                let raw_x = lane_x(row.lane);
                let placement = clamped_graph_node_placement(
                    raw_x,
                    graph_viewport,
                    graph_metrics.node_radius,
                    lane_step,
                );
                if placement.edge.is_some() {
                    clamped_nodes.push((index, placement));
                    continue;
                }
                let row_bounds =
                    history_row_bounds(bounds, index + wip_offset, row_height, offset_y);
                let (_, center_y, _) = graph_row_geometry(row_bounds, graph_metrics, scale_factor);
                let visuals = visuals(index);
                let node_fill =
                    lane_color(usize::from(row.color), &lane_palette).opacity(visuals.opacity);
                let author_initial = if row.is_stash {
                    None
                } else {
                    Some(text_cache.get_or_shape_author_initial(
                        &commits.commits[index].author_name,
                        node_fill,
                        colors,
                        window,
                    ))
                };
                paint_graph_node(
                    placement.x,
                    center_y,
                    graph_viewport,
                    row,
                    visuals.highlight,
                    visuals.is_head,
                    visuals.opacity,
                    false,
                    colors,
                    visuals.background,
                    &lane_palette,
                    graph_metrics,
                    author_initial,
                    window,
                    cx,
                );
            }

            let edge_padding = graph_metrics.node_radius + px(GRAPH_NODE_EDGE_GAP);
            let any_lane_can_clamp = layout.lane_count > 0
                && (lane_x(0) < graph_viewport.left() + edge_padding
                    || lane_x((layout.lane_count - 1) as LaneIndex)
                        > graph_viewport.right() - edge_padding);
            let (left_rail_runs, right_rail_runs) = if any_lane_can_clamp {
                collect_clamped_edge_rails(
                    layout,
                    first_row..last_row,
                    graph_viewport,
                    graph_metrics,
                    lane_origin,
                    lane_step,
                    |index| {
                        let row_bounds =
                            history_row_bounds(bounds, index + wip_offset, row_height, offset_y);
                        graph_row_geometry(row_bounds, graph_metrics, scale_factor)
                    },
                    |index| visuals(index).opacity,
                    &lane_palette,
                )
            } else {
                (Vec::new(), Vec::new())
            };
            let has_left_clamped = !left_rail_runs.is_empty()
                || wip_rail_placement
                    .is_some_and(|(_, placement)| placement.edge == Some(GraphNodeEdge::Left))
                || clamped_wip.is_some_and(|placement| placement.edge == Some(GraphNodeEdge::Left))
                || clamped_nodes
                    .iter()
                    .any(|(_, placement)| placement.edge == Some(GraphNodeEdge::Left));
            let has_right_clamped = !right_rail_runs.is_empty()
                || wip_rail_placement
                    .is_some_and(|(_, placement)| placement.edge == Some(GraphNodeEdge::Right))
                || clamped_wip
                    .is_some_and(|placement| placement.edge == Some(GraphNodeEdge::Right))
                || clamped_nodes
                    .iter()
                    .any(|(_, placement)| placement.edge == Some(GraphNodeEdge::Right));
            let fade_strip_width =
                (graph_metrics.node_radius + px(GRAPH_NODE_EDGE_GAP)) * 2.0 + px(4.0);
            if has_left_clamped {
                paint_graph_edge_fade_strip(
                    window,
                    graph_viewport,
                    GraphNodeEdge::Left,
                    fade_strip_width,
                    colors.background,
                );
            }
            if has_right_clamped {
                paint_graph_edge_fade_strip(
                    window,
                    graph_viewport,
                    GraphNodeEdge::Right,
                    fade_strip_width,
                    colors.background,
                );
            }
            for run in left_rail_runs.into_iter().chain(right_rail_runs) {
                if run.dashed {
                    paint_dashed_vertical_line(
                        window,
                        run.x,
                        run.top,
                        run.bottom,
                        run.color,
                        line_width,
                        graph_metrics.dash,
                    );
                } else {
                    paint_vertical_line(window, run.x, run.top, run.bottom, run.color, line_width);
                }
            }
            if let Some((wip, placement)) = wip_rail_placement
                && placement.edge.is_some()
            {
                let placeholder_opacity = 1.0 - 0.35 * placement.edge_progress;
                let wip_lane_color =
                    lane_color(wip.color, &lane_palette).opacity(placeholder_opacity);
                paint_wip_connector_line(
                    window,
                    bounds,
                    wip,
                    placement.x,
                    wip_lane_color,
                    offset_y,
                    row_height,
                    wip_offset,
                    graph_metrics,
                    scale_factor,
                );
            }
            if let Some(placement) = clamped_wip {
                let placeholder_opacity = 1.0 - 0.35 * placement.edge_progress;
                paint_wip_node(placement.x, placeholder_opacity, true, window);
            }
            for (index, placement) in clamped_nodes {
                let row = &layout.rows[index];
                let row_bounds =
                    history_row_bounds(bounds, index + wip_offset, row_height, offset_y);
                let (_, center_y, _) = graph_row_geometry(row_bounds, graph_metrics, scale_factor);
                let visuals = visuals(index);
                let placeholder_opacity = visuals.opacity * (1.0 - 0.35 * placement.edge_progress);
                let node_fill =
                    lane_color(usize::from(row.color), &lane_palette).opacity(placeholder_opacity);
                let author_initial = if row.is_stash {
                    None
                } else {
                    Some(text_cache.get_or_shape_author_initial(
                        &commits.commits[index].author_name,
                        node_fill,
                        colors,
                        window,
                    ))
                };
                paint_graph_node(
                    placement.x,
                    center_y,
                    graph_viewport,
                    row,
                    visuals.highlight,
                    visuals.is_head,
                    placeholder_opacity,
                    true,
                    colors,
                    visuals.background,
                    &lane_palette,
                    graph_metrics,
                    author_initial,
                    window,
                    cx,
                );
            }
        },
    );

    if let Some(wip) = paint_wip_row {
        let row_bounds = history_row_bounds(bounds, 0, row_height, offset_y);
        let wip_color = lane_color(wip.color, &lane_palette);
        let wip_label = text_cache.get_or_fit_wip_label(
            wip.change_count,
            column_widths,
            rem_size,
            wip_color,
            window,
        );
        paint_text(
            wip_label,
            point(details_left, row_bounds.origin.y),
            row_height,
            clip_top,
            window,
            cx,
        );
    }

    for (offset, row) in layout.rows[first_row..last_row].iter().enumerate() {
        let index = first_row + offset;
        let visuals = visuals(index);
        let row_bounds = history_row_bounds(bounds, index + wip_offset, row_height, offset_y);
        let row_bounds = Bounds::new(row_bounds.origin, size(table_width, row_height));
        let clipped_radius = row_radius.min(row_height / 4.0);
        let row_lane_color =
            lane_color(usize::from(row.color), &lane_palette).opacity(visuals.opacity);
        let text = text_cache.get_or_fit_synced(
            commits,
            ref_metadata,
            index,
            column_widths,
            rem_size,
            row_lane_color,
            colors,
            visuals.is_selected,
            visuals.is_search_match,
            visuals.opacity,
            author_filter_active,
            visuals.opacity < 1.0,
            search_query.as_ref(),
            window,
        );
        if let Some(slot) = &text.refs {
            let slot_width = slot.total_inner_width + px(TAG_HORIZONTAL_PADDING * 2.0);
            paint_ref_slot(
                slot,
                Bounds::new(
                    point(refs_left, row_bounds.origin.y),
                    size(slot_width, row_height),
                ),
                row_lane_color,
                clipped_radius,
                clip_top,
                window,
                cx,
            );
            if visuals.is_head {
                let head_placement = clamped_graph_node_placement(
                    lane_x(row.lane),
                    graph_viewport,
                    graph_metrics.node_radius,
                    lane_step,
                );
                let conn_left = refs_left + slot_width;
                let conn_right =
                    (head_placement.x - graph_metrics.halo_radius).min(graph_viewport.right());
                if conn_right > conn_left {
                    let (_, center_y, _) =
                        graph_row_geometry(row_bounds, graph_metrics, scale_factor);
                    paint_horizontal_line(
                        window,
                        conn_left,
                        conn_right,
                        center_y,
                        row_lane_color.opacity(0.65),
                        px(1.5),
                    );
                }
            }
        } else if visuals.is_hovered
            && let Some(tip_index) = text_cache.branch_owners.get(index).copied().flatten()
            && let Some(ghost_slot) = text_cache.get_or_fit_ghost_ref(
                commits,
                tip_index,
                ref_metadata,
                column_widths,
                rem_size,
                colors,
                window,
            )
        {
            let ghost_width = ghost_slot.total_inner_width + px(TAG_HORIZONTAL_PADDING * 2.0);
            paint_ref_slot_ghost(
                &ghost_slot,
                Bounds::new(
                    point(refs_left, row_bounds.origin.y),
                    size(ghost_width, row_height),
                ),
                colors,
                clipped_radius,
                clip_top,
                window,
                cx,
            );
        }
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
fn paint_graph_node(
    node_x: gpui_kit::Pixels,
    center_y: gpui_kit::Pixels,
    viewport: Bounds<gpui_kit::Pixels>,
    row: &GraphRow,
    highlight: Option<CommitHighlight>,
    is_head: bool,
    opacity: f32,
    force_halo: bool,
    colors: ThemeColor,
    background: gpui_kit::Hsla,
    lane_palette: &[gpui_kit::Hsla; 8],
    metrics: GraphMetrics,
    author_initial: Option<&gpui_kit::ShapedLine>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    let node_color = lane_color(usize::from(row.color), lane_palette).opacity(opacity);
    let node = metrics.node_radius;
    let halo = metrics.halo_radius;
    if let Some(highlight) = highlight {
        let color = match highlight {
            CommitHighlight::Selected => colors.accent_foreground,
            CommitHighlight::Base => colors.info,
            CommitHighlight::Target => colors.success,
        };
        paint_circle(
            window,
            node_x,
            center_y,
            halo + px(1.5),
            color.opacity(0.45),
        );
    } else if is_head {
        paint_circle(
            window,
            node_x,
            center_y,
            halo + px(1.0),
            node_color.opacity(0.45),
        );
    }
    if row.is_stash {
        let badge_half = node;
        let badge_bounds = Bounds::new(
            point(node_x - badge_half, center_y - badge_half),
            size(badge_half * 2.0, badge_half * 2.0),
        );
        if force_halo || halo_fits_viewport(point(node_x, center_y), halo, viewport) {
            let halo_bounds = Bounds::new(
                point(node_x - halo, center_y - halo),
                size(halo * 2.0, halo * 2.0),
            );
            window.paint_quad(fill(halo_bounds, background).corner_radii(Corners::all(px(5.0))));
        }
        let mut badge_quad = fill(badge_bounds, background).corner_radii(Corners::all(px(4.0)));
        badge_quad.border_widths = gpui_kit::Edges::all(px(1.5));
        badge_quad.border_color = node_color;
        window.paint_quad(badge_quad);
        let icon_size = px(10.0);
        let icon_bounds = Bounds::new(
            point(node_x - icon_size / 2.0, center_y - icon_size / 2.0),
            size(icon_size, icon_size),
        );
        window
            .paint_svg(
                icon_bounds,
                AssetIconName::ArchiveRestore.path(),
                None,
                gpui_kit::TransformationMatrix::unit(),
                node_color,
                cx,
            )
            .ok();
        return;
    }

    // The node is always painted: the column mask clips it, and a clipped node
    // is the half disc the scrolled edges should show. The halo uses the row's
    // background colour, so it is only painted when it fits whole inside the
    // viewport and cannot erase neighbouring lanes at a clipped edge.
    if force_halo || halo_fits_viewport(point(node_x, center_y), halo, viewport) {
        paint_circle(window, node_x, center_y, halo, background);
    }
    paint_circle(window, node_x, center_y, node, node_color);
    if let Some(initial) = author_initial {
        let line_height = initial.font_size * 1.15;
        let _ = initial.paint(
            point(node_x - initial.width / 2.0, center_y - line_height / 2.0),
            line_height,
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }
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
            viewport,
            row,
            highlight,
            false,
            opacity,
            false,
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
mod tests;

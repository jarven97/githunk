mod column;
pub use column::{
    CommitAuthor, CommitGraphColumn, DragInsertSide, commit_author_identity, compute_commit_authors,
};
mod headers;
use headers::*;
#[cfg(test)]
mod tests;

mod author_filter;
mod body;
mod geometry;
mod paint;
mod ref_badges;
mod render;
mod text_cache;
mod tooltip;

rust_i18n::i18n!("locales", fallback = "en");

pub fn set_locale(locale: &str) {
    rust_i18n::set_locale(locale);
}

pub(crate) fn current_locale() -> String {
    rust_i18n::locale().to_string()
}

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

use githunk_core::{GraphLayout, GraphRow, LaneIndex};
use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::{Disableable, Selectable, TooltipPositioner};
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::combobox::{Combobox, ComboboxEvent, ComboboxState};
use gpui_kit::component::input::{
    Input, InputGroup, InputGroupAddon, InputGroupAddonAlignment, InputGroupButton, InputState,
};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::scroll::{ScrollableElement as _, Scrollbar};
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, ThemeColor, ThemeMode};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, Context, Corners, DragMoveEvent, Entity, Focusable, Hsla, Pixels,
    Point, ScrollHandle, SharedString, TextAlign, TextRun, TouchPhase, Window, canvas, deferred,
    div, fill, point, px, relative, rems, size,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubjectTextDecoration {
    pub range: std::ops::Range<usize>,
    pub label: String,
    pub url: Option<String>,
}

pub type SubjectTextDecorator = Rc<dyn Fn(&str, &App) -> Vec<SubjectTextDecoration>>;
pub type OpenUrlCallback = Rc<dyn Fn(String, &mut App)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphRefTarget {
    Tag(String),
    LocalBranch(String),
    RemoteBranch(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphContextMenuTarget {
    Ref {
        oid: [u8; 20],
        target: GraphRefTarget,
    },
    WorkingTree,
    Commit {
        oid: Option<[u8; 20]>,
        commit_index: Option<usize>,
        fallback_owner_oid: Option<[u8; 20]>,
    },
}

pub type GraphContextMenuBuilder = Rc<
    dyn Fn(
        gpui_kit::component::menu::PopupMenu,
        GraphContextMenuTarget,
        &mut Window,
        &mut Context<gpui_kit::component::menu::PopupMenu>,
    ) -> gpui_kit::component::menu::PopupMenu,
>;

pub type SearchOverlayDecorator = Rc<dyn Fn(gpui_kit::Div) -> gpui_kit::Div>;

pub struct CommitGraphData {
    pub tab_id: u64,
    pub worktree: PathBuf,
    pub commits: Option<Arc<githunk_core::CommitHistory>>,
    pub layout: Option<Arc<GraphLayout>>,
    pub selected_commits: SelectedCommits,
    pub comparison_pair: Option<githunk_core::CommitPair>,
    pub search_match: Option<[u8; 20]>,
    pub search_query: SharedString,
    pub search_options: githunk_core::SearchOptions,
    pub search_error: Option<String>,
    pub search_count: usize,
    pub search_position: Option<usize>,
    pub author_filter_active: bool,
    pub author_filter_matches: Arc<HashSet<[u8; 20]>>,
    pub history_loading: bool,
    pub tab_loading: bool,
    pub ref_metadata: Arc<RefSlotMetadata>,
    pub working_tree_change_count: usize,
    pub merge_head: Option<[u8; 20]>,
    pub working_tree_selected: bool,
    pub visibility: githunk_core::HistoryVisibility,
}

pub type GraphStartResizeFn = Rc<dyn Fn(f32, CommitGraphColumn, &mut App)>;
pub type GraphDragResizeFn = Rc<dyn Fn(Pixels, &mut App)>;
pub type GraphColumnFn = Rc<dyn Fn(CommitGraphColumn, &mut App)>;
pub type GraphColumnDragMoveFn = Rc<dyn Fn(Option<(CommitGraphColumn, DragInsertSide)>, &mut App)>;
pub type GraphColumnDropFn = Rc<dyn Fn(CommitGraphColumn, CommitGraphColumn, &mut App)>;
pub type GraphBoolActionFn = Rc<dyn Fn(bool, &mut App)>;
pub type GraphSearchOptionsFn = Rc<dyn Fn(githunk_core::SearchOptions, &mut App)>;
pub type GraphWindowActionFn = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct CommitGraphProps<'a> {
    pub data: CommitGraphData,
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
    pub decorate_search_overlay: Option<SearchOverlayDecorator>,
}

const COLUMN_GAP: f32 = 12.0;
const REFS_INSET_REMS: f32 = 0.75;
/// Optical downward offset for single-line column header labels: GPUI centers
/// `[ascent, descent]` vertically, which leaves CJK and uppercase glyphs
/// slightly above the visual midpoint of the header bar and adjacent icons.
pub(crate) const HEADER_LABEL_OPTICAL_OFFSET_REMS: f32 = 0.0625;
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
    history: &githunk_core::CommitHistory,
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
    let head_commit_index = if history.commits.first().is_some_and(|c| c.oid == head) {
        Some(0)
    } else {
        history.commits.iter().position(|commit| commit.oid == head)
    };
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

pub fn commit_lane_color_for(
    layout: &GraphLayout,
    index: usize,
    colors: ThemeColor,
) -> gpui_kit::Hsla {
    let Some(row) = layout.rows.get(index) else {
        return colors.info;
    };
    let palette = lane_palette(colors);
    lane_color(usize::from(row.color), &palette)
}

pub fn commit_owner_badges_for(
    history: &githunk_core::CommitHistory,
    index: usize,
    owners: &[Option<usize>],
    ref_metadata: &RefSlotMetadata,
) -> Option<Vec<RefSlotBadge>> {
    let tip_index = owners.get(index).copied().flatten()?;
    let tip_commit = history.commits.get(tip_index)?;
    let badges = build_ref_slot_badges(&tip_commit.refs, ref_metadata);
    (!badges.is_empty()).then_some(badges)
}

pub use author_filter::{AuthorFilterComboboxState, AuthorFilterStore, author_filter_control};
use geometry::*;
pub use geometry::{available_table_width_for, reset_column_widths_for, resize_column_widths_for};
use ref_badges::*;
pub use ref_badges::{
    RefSlotBadge, RefSlotMetadata, build_ref_slot_badges, compute_commit_branch_owners,
};
pub use text_cache::format_date;
use text_cache::*;
use tooltip::*;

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
pub struct SelectedCommits {
    selected: [[u8; 20]; 2],
    len: usize,
    active: Option<[u8; 20]>,
}

impl SelectedCommits {
    pub fn new(selected: &[[u8; 20]], active: Option<[u8; 20]>) -> Self {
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
pub use body::{
    CommitAuthorAvatarResolver, CommitGraphBodyHost, CommitGraphBodyView, GraphActionFn,
    GraphBoolQueryFn, GraphBranchFn, GraphOffsetYFn, GraphOidFn, GraphWindowBranchFn,
    GraphWindowOidFn, reveal_commit_lane,
};
use paint::*;
pub use render::render;

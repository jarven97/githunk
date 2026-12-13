use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

use smallvec::SmallVec;

const GRAPH_COLOR_COUNT: usize = 8;
const THROUGH_CHECKPOINT_STRIDE: usize = 256;
/// The decoration `git log --all` reports for the stash reference.
const STASH_REF: &str = "refs/stash";

fn is_stash_ref(reference: &str) -> bool {
    reference == STASH_REF
        || reference.starts_with("stash@{")
        || reference.starts_with("refs/stash@{")
}
type GraphCommit<'a> = (&'a [u8; 20], &'a [[u8; 20]], &'a [String]);

/// Lane and color indexes. Lane counts stay far below `u16::MAX` even on
/// repositories with hundreds of parallel branches.
pub type LaneIndex = u16;

/// Inline storage for lane lists. Four entries cover almost every row's incoming
/// and outgoing edges while keeping `GraphRow` compact on large repositories.
pub type LaneList = SmallVec<[LaneIndex; 4]>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum LaneState {
    Free,
    Active,
    Retired,
}

/// One row of the commit graph.
///
/// Colors are not stored per row: a lane keeps the color it was created with,
/// so `GraphLayout::lane_color` resolves them from `lane_colors` when painting.
/// Through-lanes are reconstructed on demand from periodic checkpoints in
/// `GraphLayout` rather than allocated per row.
/// Out-of-line dashed lane metadata allocated only for rows carrying stash
/// edges (>99.9% of commits in large repositories pay zero bytes beyond `None`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DashedRowLanes {
    pub lanes: LaneList,
    pub incoming: LaneList,
    pub outgoing: LaneList,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GraphRow {
    pub lane: LaneIndex,
    pub color: LaneIndex,
    pub incoming_lanes: LaneList,
    /// Color index for each lane in `incoming_lanes`.
    pub incoming_colors: LaneList,
    pub outgoing_lanes: LaneList,
    /// Color index for each lane in `outgoing_lanes`.
    pub outgoing_colors: LaneList,
    /// Sparse dashed-lane lists (present only on rows touched by a stash line).
    pub dashed: Option<Box<DashedRowLanes>>,
    /// Whether this row represents a stash entry commit.
    pub is_stash: bool,
}

impl GraphRow {
    #[inline]
    pub fn dashed_lanes(&self) -> &[LaneIndex] {
        self.dashed.as_deref().map_or(&[], |d| d.lanes.as_slice())
    }

    #[inline]
    pub fn dashed_incoming_lanes(&self) -> &[LaneIndex] {
        self.dashed
            .as_deref()
            .map_or(&[], |d| d.incoming.as_slice())
    }

    #[inline]
    pub fn dashed_outgoing_lanes(&self) -> &[LaneIndex] {
        self.dashed
            .as_deref()
            .map_or(&[], |d| d.outgoing.as_slice())
    }
}

#[derive(Clone, Debug)]
pub struct GraphLayout {
    /// Rows are stored inline: the paint pass walks them in order, so the
    /// extra indirection of `Arc<GraphRow>` only cost allocations.
    pub rows: Vec<GraphRow>,
    /// Synthetic top row for uncommitted working-tree changes (`// WIP`),
    /// laid out identically to a commit before `rows[0]` and styled dashed.
    pub wip_row: Option<GraphRow>,
    pub lane_colors: Vec<usize>,
    pub lane_count: usize,
    pub color_count: usize,
    /// Sorted active lanes entering every `THROUGH_CHECKPOINT_STRIDE`th row,
    /// packed into one flat buffer and sliced by `checkpoint_offsets`.
    checkpoint_lanes: Vec<LaneIndex>,
    /// Active edge color for each entry in `checkpoint_lanes`.
    checkpoint_lane_colors: Vec<LaneIndex>,
    checkpoint_offsets: Vec<usize>,
}

impl GraphLayout {
    /// Color of `lane`, which never changes for the lifetime of the lane.
    pub fn lane_color(&self, lane: LaneIndex) -> usize {
        self.lane_colors
            .get(usize::from(lane))
            .copied()
            .unwrap_or_default()
    }

    /// Color of `lane` entering `row`.
    pub fn incoming_lane_color(&self, row: &GraphRow, lane: LaneIndex) -> usize {
        row.incoming_lanes
            .iter()
            .position(|&candidate| candidate == lane)
            .and_then(|pos| row.incoming_colors.get(pos).copied())
            .map(usize::from)
            .unwrap_or_else(|| self.lane_color(lane))
    }

    /// Color of `lane` leaving `row`.
    pub fn outgoing_lane_color(&self, row: &GraphRow, lane: LaneIndex) -> usize {
        row.outgoing_lanes
            .iter()
            .position(|&candidate| candidate == lane)
            .and_then(|pos| row.outgoing_colors.get(pos).copied())
            .map(usize::from)
            .unwrap_or_else(|| self.lane_color(lane))
    }

    pub fn checkpoint_heap_bytes(&self) -> usize {
        self.checkpoint_lanes.capacity() * std::mem::size_of::<LaneIndex>()
            + self.checkpoint_lane_colors.capacity() * std::mem::size_of::<LaneIndex>()
            + self.checkpoint_offsets.capacity() * std::mem::size_of::<usize>()
    }

    /// Reconstruct the sorted list of lanes passing straight through `row_index`.
    pub fn through_lanes(&self, row_index: usize) -> Vec<LaneIndex> {
        if row_index >= self.rows.len() || self.lane_count == 0 {
            return Vec::new();
        }
        let cp_idx = row_index / THROUGH_CHECKPOINT_STRIDE;
        let cp_start = cp_idx * THROUGH_CHECKPOINT_STRIDE;
        let mut active = vec![false; self.lane_count];
        for &lane in self.checkpoint_slice(cp_idx) {
            if let Some(slot) = active.get_mut(usize::from(lane)) {
                *slot = true;
            }
        }
        for row in &self.rows[cp_start..row_index] {
            for &lane in &row.incoming_lanes {
                active[usize::from(lane)] = false;
            }
            for &lane in &row.outgoing_lanes {
                active[usize::from(lane)] = true;
            }
        }
        for &lane in &self.rows[row_index].incoming_lanes {
            active[usize::from(lane)] = false;
        }
        active
            .into_iter()
            .enumerate()
            .filter_map(|(lane, is_active)| is_active.then_some(lane as LaneIndex))
            .collect()
    }

    /// Stream visible through-lanes in `[min_lane..=max_lane]` for each row in
    /// `row_range`, avoiding per-row allocation and scanning off-screen lanes.
    pub fn for_each_visible_through_lanes(
        &self,
        row_range: std::ops::Range<usize>,
        lane_range: std::ops::RangeInclusive<LaneIndex>,
        mut visit: impl FnMut(usize, &[LaneIndex]),
    ) {
        let mut lane_buf = Vec::new();
        self.for_each_visible_through_lanes_with_colors(row_range, lane_range, |row_idx, lanes| {
            lane_buf.clear();
            lane_buf.extend(lanes.iter().map(|&(lane, _)| lane));
            visit(row_idx, &lane_buf);
        });
    }

    /// Stream visible through-lanes and their current edge color `(lane, color)`
    /// in `[min_lane..=max_lane]` for each row in `row_range`.
    pub fn for_each_visible_through_lanes_with_colors(
        &self,
        row_range: std::ops::Range<usize>,
        lane_range: std::ops::RangeInclusive<LaneIndex>,
        mut visit: impl FnMut(usize, &[(LaneIndex, LaneIndex)]),
    ) {
        let end_row = row_range.end.min(self.rows.len());
        if row_range.start >= end_row {
            return;
        }
        if self.lane_count == 0 {
            for row_idx in row_range.start..end_row {
                visit(row_idx, &[]);
            }
            return;
        }
        let min_lane = *lane_range.start();
        let max_lane = (*lane_range.end()).min((self.lane_count - 1) as LaneIndex);
        if min_lane > max_lane {
            for row_idx in row_range.start..end_row {
                visit(row_idx, &[]);
            }
            return;
        }

        let cp_idx = row_range.start / THROUGH_CHECKPOINT_STRIDE;
        let cp_start = cp_idx * THROUGH_CHECKPOINT_STRIDE;
        let cp = self.checkpoint_slice(cp_idx);
        let cp_colors = self.checkpoint_color_slice(cp_idx);
        let start_pos = cp.partition_point(|&lane| lane < min_lane);
        let end_pos = cp.partition_point(|&lane| lane <= max_lane);
        let span = usize::from(max_lane - min_lane) + 1;
        let mut visible_active: Vec<Option<LaneIndex>> = vec![None; span];
        for (pos, &lane) in cp.iter().enumerate().take(end_pos).skip(start_pos) {
            let color = cp_colors
                .get(pos)
                .copied()
                .unwrap_or_else(|| self.lane_color(lane) as LaneIndex);
            visible_active[usize::from(lane - min_lane)] = Some(color);
        }

        for row in &self.rows[cp_start..row_range.start] {
            for &lane in &row.incoming_lanes {
                if lane >= min_lane && lane <= max_lane {
                    visible_active[usize::from(lane - min_lane)] = None;
                }
            }
            for (idx, &lane) in row.outgoing_lanes.iter().enumerate() {
                if lane >= min_lane && lane <= max_lane {
                    let color = row
                        .outgoing_colors
                        .get(idx)
                        .copied()
                        .unwrap_or_else(|| self.lane_color(lane) as LaneIndex);
                    visible_active[usize::from(lane - min_lane)] = Some(color);
                }
            }
        }

        let mut active_buf = Vec::with_capacity(span);
        for row_idx in row_range.start..end_row {
            let row = &self.rows[row_idx];
            for &lane in &row.incoming_lanes {
                if lane >= min_lane && lane <= max_lane {
                    visible_active[usize::from(lane - min_lane)] = None;
                }
            }
            active_buf.clear();
            for (offset, active_color) in visible_active.iter().enumerate() {
                if let Some(color) = active_color {
                    active_buf.push((min_lane + offset as LaneIndex, *color));
                }
            }
            visit(row_idx, &active_buf);
            for (idx, &lane) in row.outgoing_lanes.iter().enumerate() {
                if lane >= min_lane && lane <= max_lane {
                    let color = row
                        .outgoing_colors
                        .get(idx)
                        .copied()
                        .unwrap_or_else(|| self.lane_color(lane) as LaneIndex);
                    visible_active[usize::from(lane - min_lane)] = Some(color);
                }
            }
        }
    }

    fn checkpoint_slice(&self, cp_idx: usize) -> &[LaneIndex] {
        let Some(&start) = self.checkpoint_offsets.get(cp_idx) else {
            return &[];
        };
        let end = self
            .checkpoint_offsets
            .get(cp_idx + 1)
            .copied()
            .unwrap_or(self.checkpoint_lanes.len());
        &self.checkpoint_lanes[start..end]
    }

    fn checkpoint_color_slice(&self, cp_idx: usize) -> &[LaneIndex] {
        let Some(&start) = self.checkpoint_offsets.get(cp_idx) else {
            return &[];
        };
        let end = self
            .checkpoint_offsets
            .get(cp_idx + 1)
            .copied()
            .unwrap_or(self.checkpoint_lane_colors.len());
        self.checkpoint_lane_colors.get(start..end).unwrap_or(&[])
    }
}

impl Default for GraphLayout {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            wip_row: None,
            lane_colors: Vec::new(),
            lane_count: 0,
            color_count: GRAPH_COLOR_COUNT,
            checkpoint_lanes: Vec::new(),
            checkpoint_lane_colors: Vec::new(),
            checkpoint_offsets: Vec::new(),
        }
    }
}

pub fn layout_graph<'a>(commits: impl IntoIterator<Item = GraphCommit<'a>>) -> GraphLayout {
    layout_graph_with_options(commits, None, false, false, None, None)
}

/// Lay out a truncated prefix of commit history whose parents may lie beyond
/// the loaded page, keeping outgoing lanes open toward unloaded parents.
pub fn layout_graph_partial<'a>(commits: impl IntoIterator<Item = GraphCommit<'a>>) -> GraphLayout {
    layout_graph_with_options(commits, None, true, false, None, None)
}

/// Lay out commit history while keeping `HEAD` on lane 0 when `HEAD` sits
/// below `// WIP` (`reserve_wip_lane` is true) or a stash directly on `HEAD`.
/// When `reserve_wip_lane` is true, lane 0 above `HEAD` stays empty for the
/// `// WIP` extension; otherwise, if a stash directly on `HEAD` sits above it,
/// the first such stash uses lane 0 so its dashed line drops straight down.
/// When neither WIP nor a `HEAD` stash is present, normal topological lane
/// allocation is used so linear history behind a remote tip stays in one lane.
pub fn layout_graph_with_head<'a>(
    commits: impl IntoIterator<Item = GraphCommit<'a>>,
    head: Option<[u8; 20]>,
    keep_missing_parents: bool,
    reserve_wip_lane: bool,
) -> GraphLayout {
    layout_graph_with_head_and_colors(commits, head, keep_missing_parents, reserve_wip_lane, None)
}

/// Like [`layout_graph_with_head`], while preserving baseline commit and edge
/// colors from `pinned_colors` when commits are filtered (e.g. Solo or Hide).
pub fn layout_graph_with_head_and_colors<'a>(
    commits: impl IntoIterator<Item = GraphCommit<'a>>,
    head: Option<[u8; 20]>,
    keep_missing_parents: bool,
    reserve_wip_lane: bool,
    pinned_colors: Option<&HashMap<[u8; 20], usize>>,
) -> GraphLayout {
    layout_graph_with_options(
        commits,
        head,
        keep_missing_parents,
        reserve_wip_lane,
        None,
        pinned_colors,
    )
}

/// Lay out commit history treating the uncommitted working-tree node (`// WIP`)
/// as a regular commit at row 0 with `wip_parents` (`[HEAD]` or `[HEAD, MERGE_HEAD]`).
/// Its lane and edges are computed by the same topological allocator as every
/// other commit and marked dashed for rendering.
pub fn layout_graph_with_wip_and_colors<'a>(
    commits: impl IntoIterator<Item = GraphCommit<'a>>,
    keep_missing_parents: bool,
    wip_parents: Option<&[[u8; 20]]>,
    pinned_colors: Option<&HashMap<[u8; 20], usize>>,
) -> GraphLayout {
    layout_graph_with_options(
        commits,
        None,
        keep_missing_parents,
        wip_parents.is_some_and(|parents| !parents.is_empty()),
        wip_parents,
        pinned_colors,
    )
}

/// Returns true when `head` sits below row 0 and at least one stash directly
/// based on `head` appears above it.
pub fn head_has_stash_above<'a>(
    commits: impl IntoIterator<Item = GraphCommit<'a>>,
    head: Option<[u8; 20]>,
) -> bool {
    let Some(head_oid) = head else {
        return false;
    };
    let mut saw_head_stash = false;
    for (idx, (oid, parents, refs)) in commits.into_iter().enumerate() {
        if *oid == head_oid {
            return idx > 0 && saw_head_stash;
        }
        if refs.iter().any(|reference| is_stash_ref(reference))
            && parents.first() == Some(&head_oid)
        {
            saw_head_stash = true;
        }
    }
    false
}

fn pop_or_alloc_lane(
    lane_states: &mut Vec<LaneState>,
    free_lanes: &mut BinaryHeap<Reverse<usize>>,
    lane_colors: &mut Vec<usize>,
    active_lane_colors: &mut Vec<usize>,
    next_color: &mut usize,
) -> usize {
    while let Some(Reverse(candidate)) = free_lanes.pop() {
        if lane_states[candidate] == LaneState::Free {
            return candidate;
        }
    }
    let lane = lane_states.len();
    lane_states.push(LaneState::Free);
    let allocated_color = *next_color;
    lane_colors.push(allocated_color);
    active_lane_colors.push(allocated_color);
    *next_color = (*next_color + 1) % GRAPH_COLOR_COUNT;
    lane
}

struct HeadReservation {
    head_row_index: Option<usize>,
    reserve_lane_zero: bool,
    first_head_stash_index: Option<usize>,
}

fn find_head_reservation(
    commits: &[GraphCommit<'_>],
    reserved_head: Option<[u8; 20]>,
    reserve_wip_lane: bool,
) -> HeadReservation {
    let head_row_index =
        reserved_head.and_then(|head_oid| commits.iter().position(|(oid, _, _)| **oid == head_oid));
    let first_head_stash_index = (!reserve_wip_lane)
        .then(|| {
            let head_idx = head_row_index?;
            let head_oid = reserved_head?;
            commits[..head_idx].iter().position(|(_, parents, refs)| {
                refs.iter().any(|reference| is_stash_ref(reference))
                    && parents.first() == Some(&head_oid)
            })
        })
        .flatten();
    let reserve_lane_zero = head_row_index.is_some_and(|idx| idx > 0)
        && (reserve_wip_lane || first_head_stash_index.is_some());
    HeadReservation {
        head_row_index,
        reserve_lane_zero,
        first_head_stash_index,
    }
}

fn record_checkpoint(
    lane_states: &[LaneState],
    active_lane_colors: &[usize],
    checkpoint_lanes: &mut Vec<LaneIndex>,
    checkpoint_lane_colors: &mut Vec<LaneIndex>,
    checkpoint_offsets: &mut Vec<usize>,
) {
    checkpoint_offsets.push(checkpoint_lanes.len());
    for (lane, state) in lane_states.iter().enumerate() {
        if *state == LaneState::Active {
            checkpoint_lanes.push(lane as LaneIndex);
            checkpoint_lane_colors.push(active_lane_colors[lane] as LaneIndex);
        }
    }
}

struct LaneAllocator {
    lane_states: Vec<LaneState>,
    free_lanes: BinaryHeap<Reverse<usize>>,
    lane_colors: Vec<usize>,
    active_lane_colors: Vec<usize>,
    next_color: usize,
}

impl LaneAllocator {
    fn new(reserve_lane_zero: bool) -> Self {
        let mut allocator = Self {
            lane_states: Vec::new(),
            free_lanes: BinaryHeap::new(),
            lane_colors: Vec::new(),
            active_lane_colors: Vec::new(),
            next_color: 0,
        };
        if reserve_lane_zero {
            // Reserve lane 0 for HEAD so branches ahead of HEAD sit on lanes >= 1
            // and the dirty working-tree line (or first stash on HEAD when clean) drops straight down lane 0.
            allocator.lane_states.push(LaneState::Retired);
            allocator.lane_colors.push(0);
            allocator.active_lane_colors.push(0);
            allocator.next_color = 1 % GRAPH_COLOR_COUNT;
        }
        allocator
    }

    fn pop_or_alloc(&mut self) -> usize {
        pop_or_alloc_lane(
            &mut self.lane_states,
            &mut self.free_lanes,
            &mut self.lane_colors,
            &mut self.active_lane_colors,
            &mut self.next_color,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn route_parents(
        &mut self,
        lane: usize,
        lane_color: usize,
        parents: &[[u8; 20]],
        keep_missing_parents: bool,
        known_commits: &HashSet<[u8; 20]>,
        pinned_colors: Option<&HashMap<[u8; 20], usize>>,
        stash_lanes: &HashSet<usize>,
        reserved_head_lane_zero: Option<[u8; 20]>,
        parent_lanes: &mut HashMap<[u8; 20], Vec<(usize, usize)>>,
    ) -> (LaneList, LaneList, LaneList) {
        let mut outgoing_lanes = LaneList::new();
        let mut outgoing_colors = LaneList::new();
        let mut reused_lanes = LaneList::new();
        for (parent_index_in_commit, parent) in parents.iter().enumerate() {
            if !keep_missing_parents && !known_commits.contains(parent) {
                continue;
            }
            // Never merge a secondary parent edge into a stash-only lane so
            // stash history stays visually separate from real merge commits.
            if parent_index_in_commit > 0
                && let Some(&(existing_lane, existing_color)) = parent_lanes
                    .get(parent)
                    .and_then(|entries| {
                        entries
                            .iter()
                            .filter(|&&(candidate, _)| !stash_lanes.contains(&candidate))
                            .min_by_key(|&&(candidate, _)| (candidate.abs_diff(lane), candidate))
                    })
            {
                let existing_lane_idx = existing_lane as LaneIndex;
                if !outgoing_lanes.contains(&existing_lane_idx) {
                    outgoing_lanes.push(existing_lane_idx);
                    outgoing_colors.push(existing_color as LaneIndex);
                    reused_lanes.push(existing_lane_idx);
                }
                continue;
            }
            let parent_lane = if parent_index_in_commit == 0 {
                lane
            } else if reserved_head_lane_zero == Some(*parent)
                && self.lane_states.first() != Some(&LaneState::Active)
            {
                // Route secondary merge edges targeting HEAD straight into HEAD's
                // reserved lane 0 instead of allocating a temporary detour lane.
                0
            } else {
                self.pop_or_alloc()
            };
            let edge_color = if parent_index_in_commit == 0 {
                lane_color
            } else {
                pinned_colors
                    .and_then(|colors| colors.get(parent).copied())
                    .map(|color| color % GRAPH_COLOR_COUNT)
                    .unwrap_or(self.lane_colors[parent_lane])
            };
            self.lane_states[parent_lane] = LaneState::Active;
            self.active_lane_colors[parent_lane] = edge_color;
            parent_lanes
                .entry(*parent)
                .or_default()
                .push((parent_lane, edge_color));
            outgoing_lanes.push(parent_lane as LaneIndex);
            outgoing_colors.push(edge_color as LaneIndex);
        }
        if self.lane_states[lane] != LaneState::Active {
            self.lane_states[lane] = LaneState::Retired;
        }
        (outgoing_lanes, outgoing_colors, reused_lanes)
    }
}

#[allow(clippy::too_many_arguments)]
fn update_dashed_lanes(
    dashed_lanes: &mut HashSet<usize>,
    stash_lanes: &mut HashSet<usize>,
    incoming_entries: &[(usize, usize)],
    outgoing_lanes: &LaneList,
    reused_lanes: &LaneList,
    lane: usize,
    is_dashed_origin: bool,
    is_stash_commit: bool,
) -> Option<Box<DashedRowLanes>> {
    if dashed_lanes.is_empty() && !is_dashed_origin {
        return None;
    }
    // A stash or WIP node is uncommitted/set-aside history, so its line is drawn dashed.
    // The dash starts on its outgoing edges, follows every through-row along those lanes,
    // and stops cleanly when entering the commit it joins or when a real commit joins
    // that lane (e.g., a merge commit joining HEAD's WIP lane).
    let mut row_dashed_lanes = LaneList::new();
    let mut dashed_incoming_lanes = LaneList::new();
    let mut dashed_outgoing_lanes = LaneList::new();
    for &(incoming, _) in incoming_entries {
        if dashed_lanes.contains(&incoming) {
            let incoming_lane = incoming as LaneIndex;
            dashed_incoming_lanes.push(incoming_lane);
            row_dashed_lanes.push(incoming_lane);
        }
    }
    for &(incoming, _) in incoming_entries {
        dashed_lanes.remove(&incoming);
        stash_lanes.remove(&incoming);
    }
    for &active_dashed in dashed_lanes.iter() {
        let active_lane = active_dashed as LaneIndex;
        if !row_dashed_lanes.contains(&active_lane) {
            row_dashed_lanes.push(active_lane);
        }
    }
    if is_dashed_origin {
        if !row_dashed_lanes.contains(&(lane as LaneIndex)) {
            row_dashed_lanes.push(lane as LaneIndex);
        }
        for &outgoing in outgoing_lanes {
            if !dashed_outgoing_lanes.contains(&outgoing) {
                dashed_outgoing_lanes.push(outgoing);
            }
            if !reused_lanes.contains(&outgoing) {
                if !row_dashed_lanes.contains(&outgoing) {
                    row_dashed_lanes.push(outgoing);
                }
                let outgoing_lane = usize::from(outgoing);
                dashed_lanes.insert(outgoing_lane);
                if is_stash_commit {
                    stash_lanes.insert(outgoing_lane);
                }
            }
        }
    } else {
        // Once a real commit emits a solid edge into an active dashed lane
        // (such as a merge commit joining HEAD's WIP lane), the segment from
        // this row downward carries real commit history and must render solid.
        for &outgoing in outgoing_lanes {
            let outgoing_lane = usize::from(outgoing);
            dashed_lanes.remove(&outgoing_lane);
            stash_lanes.remove(&outgoing_lane);
        }
    }
    if row_dashed_lanes.is_empty()
        && dashed_incoming_lanes.is_empty()
        && dashed_outgoing_lanes.is_empty()
    {
        None
    } else {
        Some(Box::new(DashedRowLanes {
            lanes: row_dashed_lanes,
            incoming: dashed_incoming_lanes,
            outgoing: dashed_outgoing_lanes,
        }))
    }
}

fn layout_graph_with_options<'a>(
    commits: impl IntoIterator<Item = GraphCommit<'a>>,
    reserved_head: Option<[u8; 20]>,
    keep_missing_parents: bool,
    reserve_wip_lane: bool,
    wip_parents: Option<&[[u8; 20]]>,
    pinned_colors: Option<&HashMap<[u8; 20], usize>>,
) -> GraphLayout {
    let commits: Vec<_> = commits.into_iter().collect();
    let known_commits: HashSet<[u8; 20]> = if keep_missing_parents {
        HashSet::new()
    } else {
        commits.iter().map(|(oid, _, _)| **oid).collect()
    };
    let reservation = find_head_reservation(&commits, reserved_head, reserve_wip_lane);
    let mut allocator = LaneAllocator::new(reservation.reserve_lane_zero);
    let mut parent_lanes: HashMap<[u8; 20], Vec<(usize, usize)>> = HashMap::new();
    let mut rows = Vec::with_capacity(commits.len());
    let mut checkpoint_lanes = Vec::new();
    let mut checkpoint_lane_colors = Vec::new();
    let mut checkpoint_offsets =
        Vec::with_capacity(commits.len().div_ceil(THROUGH_CHECKPOINT_STRIDE));
    // Lanes currently carrying a line that started at a stash or WIP node. The
    // mark travels down with the lane (across both incoming and through-lanes)
    // until the line reaches the commit it branches from.
    let mut dashed_lanes: HashSet<usize> = HashSet::new();
    // Subset of `dashed_lanes` belonging specifically to stash commits (not WIP),
    // kept separate from non-stash commit lanes.
    let mut stash_lanes: HashSet<usize> = HashSet::new();

    let wip_row = wip_parents
        .filter(|parents| !parents.is_empty())
        .map(|parents| {
            let lane = allocator.pop_or_alloc();
            allocator.free_lanes.push(Reverse(lane));
            let lane_color = pinned_colors
                .and_then(|colors| colors.get(&parents[0]).copied())
                .map(|color| color % GRAPH_COLOR_COUNT)
                .unwrap_or(allocator.lane_colors[lane]);
            let (outgoing_lanes, outgoing_colors, reused_lanes) = allocator.route_parents(
                lane,
                lane_color,
                parents,
                keep_missing_parents,
                &known_commits,
                pinned_colors,
                &stash_lanes,
                None,
                &mut parent_lanes,
            );
            let dashed = update_dashed_lanes(
                &mut dashed_lanes,
                &mut stash_lanes,
                &[],
                &outgoing_lanes,
                &reused_lanes,
                lane,
                true,
                false,
            );
            GraphRow {
                lane: lane as LaneIndex,
                color: lane_color as LaneIndex,
                incoming_lanes: LaneList::new(),
                incoming_colors: LaneList::new(),
                outgoing_lanes,
                outgoing_colors,
                dashed,
                is_stash: false,
            }
        });

    for (row_index, (oid, parents, refs)) in commits.iter().enumerate() {
        if row_index % THROUGH_CHECKPOINT_STRIDE == 0 {
            record_checkpoint(
                &allocator.lane_states,
                &allocator.active_lane_colors,
                &mut checkpoint_lanes,
                &mut checkpoint_lane_colors,
                &mut checkpoint_offsets,
            );
        }

        let incoming_entries = parent_lanes.remove(*oid).unwrap_or_default();
        let force_lane_zero = reservation.reserve_lane_zero
            && (reservation.head_row_index == Some(row_index)
                || (reservation.first_head_stash_index == Some(row_index)
                    && allocator.lane_states.first() != Some(&LaneState::Active)));
        let lane = if force_lane_zero {
            0
        } else if let Some(&(min_incoming, _)) = incoming_entries
            .iter()
            .min_by_key(|&&(lane, _)| (stash_lanes.contains(&lane), lane))
        {
            min_incoming
        } else {
            let allocated = allocator.pop_or_alloc();
            // Keep `allocated` available in `free_lanes` until a first parent
            // actually claims it, matching missing-first-parent merge behavior.
            allocator.free_lanes.push(Reverse(allocated));
            allocated
        };
        let mut incoming_lanes = LaneList::with_capacity(incoming_entries.len());
        let mut incoming_colors = LaneList::with_capacity(incoming_entries.len());
        for &(incoming, incoming_color) in &incoming_entries {
            allocator.lane_states[incoming] = LaneState::Free;
            allocator.free_lanes.push(Reverse(incoming));
            incoming_lanes.push(incoming as LaneIndex);
            incoming_colors.push(incoming_color as LaneIndex);
        }
        // Keep each commit's baseline color when pinned across filtered views.
        let lane_color = pinned_colors
            .and_then(|colors| colors.get(*oid).copied())
            .map(|color| color % GRAPH_COLOR_COUNT)
            .unwrap_or(allocator.lane_colors[lane]);

        let reserved_head_lane_zero = reserved_head
            .filter(|_| reservation.reserve_lane_zero && !reserve_wip_lane);
        let (outgoing_lanes, outgoing_colors, reused_lanes) = allocator.route_parents(
            lane,
            lane_color,
            parents,
            keep_missing_parents,
            &known_commits,
            pinned_colors,
            &stash_lanes,
            reserved_head_lane_zero,
            &mut parent_lanes,
        );

        let is_stash = refs.iter().any(|reference| is_stash_ref(reference));
        // When the first stash on HEAD borrows HEAD's reserved lane 0, keep lane 0
        // eligible for merge commits targeting HEAD (just like WIP on lane 0) so
        // merges route straight down lane 0 instead of allocating a rightward detour.
        let is_private_stash_lane = is_stash && !force_lane_zero;
        let dashed = update_dashed_lanes(
            &mut dashed_lanes,
            &mut stash_lanes,
            &incoming_entries,
            &outgoing_lanes,
            &reused_lanes,
            lane,
            is_stash,
            is_private_stash_lane,
        );

        rows.push(GraphRow {
            lane: lane as LaneIndex,
            color: lane_color as LaneIndex,
            incoming_lanes,
            incoming_colors,
            outgoing_lanes,
            outgoing_colors,
            dashed,
            is_stash,
        });
    }

    rows.shrink_to_fit();
    checkpoint_lanes.shrink_to_fit();
    checkpoint_lane_colors.shrink_to_fit();
    checkpoint_offsets.shrink_to_fit();

    GraphLayout {
        rows,
        wip_row,
        lane_count: allocator.lane_colors.len(),
        color_count: GRAPH_COLOR_COUNT,
        lane_colors: allocator.lane_colors,
        checkpoint_lanes,
        checkpoint_lane_colors,
        checkpoint_offsets,
    }
}

#[cfg(test)]
mod tests;

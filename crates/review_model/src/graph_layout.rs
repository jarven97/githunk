use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

use smallvec::SmallVec;

const GRAPH_COLOR_COUNT: usize = 8;
const THROUGH_CHECKPOINT_STRIDE: usize = 64;
const HEAD_RESERVE_SCAN_LIMIT: usize = 200;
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
    /// Lanes passing through this row or carrying a dashed edge for a stash commit.
    pub dashed_lanes: LaneList,
    /// Incoming lanes into this row whose edge is drawn dashed.
    pub dashed_incoming_lanes: LaneList,
    /// Outgoing lanes leaving this row whose edge is drawn dashed.
    pub dashed_outgoing_lanes: LaneList,
    /// Whether this row represents a stash entry commit.
    pub is_stash: bool,
}

#[derive(Clone, Debug)]
pub struct GraphLayout {
    /// Rows are stored inline: the paint pass walks them in order, so the
    /// extra indirection of `Arc<GraphRow>` only cost allocations.
    pub rows: Vec<GraphRow>,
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
    layout_graph_with_options(commits, None, false, false, None)
}

/// Lay out a truncated prefix of commit history whose parents may lie beyond
/// the loaded page, keeping outgoing lanes open toward unloaded parents.
pub fn layout_graph_partial<'a>(commits: impl IntoIterator<Item = GraphCommit<'a>>) -> GraphLayout {
    layout_graph_with_options(commits, None, true, false, None)
}

/// Lay out commit history while keeping `HEAD` on lane 0 when `HEAD` sits
/// below newer branch tips or stashes. When `reserve_wip_lane` is true, lane 0
/// above `HEAD` stays empty for the `// WIP` extension; otherwise the first
/// stash directly on `HEAD` uses lane 0 so its dashed line drops straight down.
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
        pinned_colors,
    )
}

/// Returns true when `head` sits below row 0 (within the scan window) and at
/// least one stash directly based on `head` appears above it.
pub fn head_has_stash_above<'a>(
    commits: impl IntoIterator<Item = GraphCommit<'a>>,
    head: Option<[u8; 20]>,
) -> bool {
    let Some(head_oid) = head else {
        return false;
    };
    let mut saw_head_stash = false;
    for (idx, (oid, parents, refs)) in commits
        .into_iter()
        .take(HEAD_RESERVE_SCAN_LIMIT)
        .enumerate()
    {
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

fn layout_graph_with_options<'a>(
    commits: impl IntoIterator<Item = GraphCommit<'a>>,
    reserved_head: Option<[u8; 20]>,
    keep_missing_parents: bool,
    reserve_wip_lane: bool,
    pinned_colors: Option<&HashMap<[u8; 20], usize>>,
) -> GraphLayout {
    let commits: Vec<_> = commits.into_iter().collect();
    let known_commits: HashSet<[u8; 20]> = if keep_missing_parents {
        HashSet::new()
    } else {
        commits.iter().map(|(oid, _, _)| **oid).collect()
    };
    let head_row_index = reserved_head.and_then(|head_oid| {
        commits
            .iter()
            .take(HEAD_RESERVE_SCAN_LIMIT)
            .position(|(oid, _, _)| **oid == head_oid)
    });
    let reserve_lane_zero = head_row_index.is_some_and(|idx| idx > 0);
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
    let mut lane_states: Vec<LaneState> = Vec::new();
    let mut free_lanes: BinaryHeap<Reverse<usize>> = BinaryHeap::new();
    let mut parent_lanes: HashMap<[u8; 20], Vec<(usize, usize)>> = HashMap::new();
    let mut lane_colors = Vec::new();
    let mut active_lane_colors = Vec::new();
    let mut next_color = 0;
    if reserve_lane_zero {
        // Reserve lane 0 for HEAD so branches ahead of HEAD sit on lanes >= 1
        // and the dirty working-tree line (or first stash on HEAD when clean) drops straight down lane 0.
        lane_states.push(LaneState::Retired);
        lane_colors.push(0);
        active_lane_colors.push(0);
        next_color = 1 % GRAPH_COLOR_COUNT;
    }
    let mut rows = Vec::with_capacity(commits.len());
    let mut checkpoint_lanes = Vec::new();
    let mut checkpoint_lane_colors = Vec::new();
    let mut checkpoint_offsets =
        Vec::with_capacity(commits.len().div_ceil(THROUGH_CHECKPOINT_STRIDE));
    // Lanes currently carrying a line that started at a stash commit. The mark
    // travels down with the lane (across both incoming and through-lanes) until
    // the line reaches the commit it branches from.
    let mut dashed_lanes: HashSet<usize> = HashSet::new();

    for (row_index, (oid, parents, refs)) in commits.iter().enumerate() {
        if row_index % THROUGH_CHECKPOINT_STRIDE == 0 {
            checkpoint_offsets.push(checkpoint_lanes.len());
            for (lane, state) in lane_states.iter().enumerate() {
                if *state == LaneState::Active {
                    checkpoint_lanes.push(lane as LaneIndex);
                    checkpoint_lane_colors.push(active_lane_colors[lane] as LaneIndex);
                }
            }
        }

        let incoming_entries = parent_lanes.remove(*oid).unwrap_or_default();
        let force_lane_zero = reserve_lane_zero
            && (head_row_index == Some(row_index) || first_head_stash_index == Some(row_index));
        let lane = if force_lane_zero {
            0
        } else if let Some(&(min_incoming, _)) =
            incoming_entries.iter().min_by_key(|(lane, _)| *lane)
        {
            min_incoming
        } else {
            let allocated = pop_or_alloc_lane(
                &mut lane_states,
                &mut free_lanes,
                &mut lane_colors,
                &mut active_lane_colors,
                &mut next_color,
            );
            // Keep `allocated` available in `free_lanes` until a first parent
            // actually claims it, matching missing-first-parent merge behavior.
            free_lanes.push(Reverse(allocated));
            allocated
        };
        let mut incoming_lanes = LaneList::with_capacity(incoming_entries.len());
        let mut incoming_colors = LaneList::with_capacity(incoming_entries.len());
        for &(incoming, incoming_color) in &incoming_entries {
            lane_states[incoming] = LaneState::Free;
            free_lanes.push(Reverse(incoming));
            incoming_lanes.push(incoming as LaneIndex);
            incoming_colors.push(incoming_color as LaneIndex);
        }
        // Keep each commit's baseline color when pinned across filtered views.
        let lane_color = pinned_colors
            .and_then(|colors| colors.get(*oid).copied())
            .map(|color| color % GRAPH_COLOR_COUNT)
            .unwrap_or(lane_colors[lane]);

        let mut outgoing_lanes = LaneList::new();
        let mut outgoing_colors = LaneList::new();
        for (parent_index_in_commit, parent) in parents.iter().enumerate() {
            if !keep_missing_parents && !known_commits.contains(parent) {
                continue;
            }
            let parent_lane = if parent_index_in_commit == 0 {
                lane
            } else {
                pop_or_alloc_lane(
                    &mut lane_states,
                    &mut free_lanes,
                    &mut lane_colors,
                    &mut active_lane_colors,
                    &mut next_color,
                )
            };
            let edge_color = if parent_index_in_commit == 0 {
                lane_color
            } else {
                pinned_colors
                    .and_then(|colors| colors.get(parent).copied())
                    .map(|color| color % GRAPH_COLOR_COUNT)
                    .unwrap_or(lane_colors[parent_lane])
            };
            lane_states[parent_lane] = LaneState::Active;
            active_lane_colors[parent_lane] = edge_color;
            parent_lanes
                .entry(*parent)
                .or_default()
                .push((parent_lane, edge_color));
            outgoing_lanes.push(parent_lane as LaneIndex);
            outgoing_colors.push(edge_color as LaneIndex);
        }
        if lane_states[lane] != LaneState::Active {
            lane_states[lane] = LaneState::Retired;
        }

        // A stash is history the user set aside, so its line is drawn dashed.
        // The dash starts on the stash commit's outgoing edges, follows every
        // through-row along those lanes, and stops cleanly when entering the
        // commit it joins (even if both share the same lane).
        let is_stash = refs.iter().any(|reference| is_stash_ref(reference));
        let mut row_dashed_lanes = LaneList::new();
        let mut dashed_incoming_lanes = LaneList::new();
        let mut dashed_outgoing_lanes = LaneList::new();
        for &(incoming, _) in &incoming_entries {
            if dashed_lanes.contains(&incoming) {
                let incoming_lane = incoming as LaneIndex;
                dashed_incoming_lanes.push(incoming_lane);
                row_dashed_lanes.push(incoming_lane);
            }
        }
        for &(incoming, _) in &incoming_entries {
            dashed_lanes.remove(&incoming);
        }
        for &active_dashed in &dashed_lanes {
            let active_lane = active_dashed as LaneIndex;
            if !row_dashed_lanes.contains(&active_lane) {
                row_dashed_lanes.push(active_lane);
            }
        }
        if is_stash {
            if !row_dashed_lanes.contains(&(lane as LaneIndex)) {
                row_dashed_lanes.push(lane as LaneIndex);
            }
            for &outgoing in &outgoing_lanes {
                if !dashed_outgoing_lanes.contains(&outgoing) {
                    dashed_outgoing_lanes.push(outgoing);
                }
                if !row_dashed_lanes.contains(&outgoing) {
                    row_dashed_lanes.push(outgoing);
                }
                dashed_lanes.insert(usize::from(outgoing));
            }
        }

        rows.push(GraphRow {
            lane: lane as LaneIndex,
            color: lane_color as LaneIndex,
            incoming_lanes,
            incoming_colors,
            outgoing_lanes,
            outgoing_colors,
            dashed_lanes: row_dashed_lanes,
            dashed_incoming_lanes,
            dashed_outgoing_lanes,
            is_stash,
        });
    }

    GraphLayout {
        rows,
        lane_count: lane_colors.len(),
        color_count: GRAPH_COLOR_COUNT,
        lane_colors,
        checkpoint_lanes,
        checkpoint_lane_colors,
        checkpoint_offsets,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oid(value: u8) -> [u8; 20] {
        [value; 20]
    }

    fn lanes(values: &[LaneIndex]) -> LaneList {
        values.iter().copied().collect()
    }

    fn refs(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn marks_only_the_stash_line_as_dashed() {
        // `git log --all` reports the stash tip, which hangs off the commit it
        // was made on. That side branch is history the user set aside, so its
        // lane is dashed down to the commit it rejoins.
        let commits = [
            (oid(1), vec![oid(2)], refs(&[])),
            (oid(3), vec![oid(2)], refs(&["refs/stash"])),
            (oid(2), vec![oid(4)], refs(&[])),
            (oid(4), vec![], refs(&[])),
        ];
        let layout = layout_graph(
            commits
                .iter()
                .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        );

        assert_eq!(layout.rows[1].lane, 1, "the stash gets a lane of its own");
        assert_eq!(layout.rows[0].dashed_lanes, lanes(&[]));
        assert_eq!(layout.rows[1].dashed_lanes, lanes(&[1]));
        assert_eq!(
            layout.rows[2].dashed_lanes,
            lanes(&[1]),
            "the dash follows the stash line into the commit it rejoins"
        );
        assert_eq!(
            layout.rows[3].dashed_lanes,
            lanes(&[]),
            "below the merge the history is ordinary again"
        );
    }

    #[test]
    fn lays_out_a_linear_history_in_one_lane() {
        let commits = [
            (oid(1), vec![oid(2)], refs(&[])),
            (oid(2), vec![oid(3)], refs(&[])),
            (oid(3), vec![], refs(&[])),
        ];
        let layout = layout_graph(
            commits
                .iter()
                .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        );
        assert_eq!(layout.lane_count, 1);
        assert_eq!(layout.lane_colors, [0]);
        assert!(layout.rows.iter().all(|row| row.lane == 0));
        assert!(
            layout
                .rows
                .iter()
                .all(|row| row.outgoing_lanes.iter().all(|lane| *lane == row.lane))
        );
    }

    #[test]
    fn new_lane_nodes_and_first_parent_edges_share_a_color() {
        let commits = [
            (oid(1), vec![oid(2)], refs(&[])),
            (oid(2), vec![oid(3)], refs(&[])),
            (oid(3), vec![], refs(&[])),
        ];
        let layout = layout_graph(
            commits
                .iter()
                .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        );

        for row in &layout.rows[..2] {
            assert_eq!(row.outgoing_lanes, lanes(&[row.lane]));
            assert_eq!(row.color, layout.lane_color(row.lane) as LaneIndex);
        }
        assert_eq!(layout.rows[0].color, layout.rows[1].color);
        assert_eq!(layout.rows[1].incoming_lanes, lanes(&[0]));
        assert_eq!(layout.rows[1].color, layout.rows[2].color);
    }

    #[test]
    fn converging_children_keep_distinct_lanes() {
        let commits = [
            (oid(1), vec![oid(3)], refs(&[])),
            (oid(2), vec![oid(3)], refs(&[])),
            (oid(3), vec![], refs(&[])),
        ];
        let layout = layout_graph(
            commits
                .iter()
                .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        );
        assert_eq!(layout.lane_count, 2);
        assert_eq!(layout.rows[0].lane, 0);
        assert_eq!(layout.rows[0].outgoing_lanes, lanes(&[0]));
        assert_eq!(layout.rows[1].lane, 1);
        assert_eq!(layout.rows[1].outgoing_lanes, lanes(&[1]));
        assert_eq!(layout.rows[2].incoming_lanes, lanes(&[0, 1]));
    }

    #[test]
    fn same_named_branches_get_distinct_lanes_and_converge() {
        let commits = [
            (oid(1), vec![oid(2), oid(3)], refs(&[])),
            (oid(2), vec![oid(4)], refs(&[])),
            (oid(3), vec![oid(4)], refs(&[])),
            (oid(4), vec![], refs(&[])),
        ];
        let layout = layout_graph(
            commits
                .iter()
                .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        );
        assert_eq!(layout.lane_count, 2);
        assert_eq!(layout.rows[0].lane, 0);
        assert_eq!(layout.rows[0].outgoing_lanes, lanes(&[0, 1]));
        assert_eq!(layout.rows[2].lane, 1);
        assert_eq!(layout.rows[3].incoming_lanes, lanes(&[0, 1]));
    }

    #[test]
    fn disconnected_roots_do_not_share_a_lane() {
        let commits = [
            (oid(1), vec![], refs(&[])),
            (oid(2), vec![], refs(&[])),
            (oid(3), vec![], refs(&[])),
        ];
        let layout = layout_graph(
            commits
                .iter()
                .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        );

        assert_eq!(layout.lane_count, commits.len());
        assert_eq!(
            layout.rows.iter().map(|row| row.lane).collect::<Vec<_>>(),
            [0, 1, 2]
        );
    }

    #[test]
    fn merge_parent_lanes_keep_their_own_colors() {
        let commits = [
            (oid(1), vec![oid(2), oid(3)], refs(&["HEAD -> main"])),
            (oid(2), vec![oid(4)], refs(&["feature"])),
            (oid(3), vec![oid(4)], refs(&["origin/main"])),
            (oid(4), vec![], refs(&[])),
        ];
        let layout = layout_graph(
            commits
                .iter()
                .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        );
        assert_eq!(layout.lane_colors, [0, 1]);
        assert_eq!(layout.rows[0].outgoing_lanes, lanes(&[0, 1]));
        assert_eq!(layout.rows[0].color, layout.lane_color(0) as LaneIndex);
        assert_eq!(layout.rows[1].color, layout.lane_color(0) as LaneIndex);
        assert_eq!(layout.rows[2].color, layout.lane_color(1) as LaneIndex);
        assert_ne!(layout.lane_color(0), layout.lane_color(1));
    }

    #[test]
    fn missing_shallow_parents_do_not_create_dangling_lanes() {
        let commits = [
            (oid(1), vec![oid(99)], refs(&["HEAD -> main"])),
            (oid(2), vec![oid(3), oid(98)], refs(&[])),
            (oid(3), vec![oid(97)], refs(&[])),
        ];
        let layout = layout_graph(
            commits
                .iter()
                .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        );

        assert_eq!(layout.lane_count, 2);
        assert_eq!(layout.rows[0].outgoing_lanes, lanes(&[]));
        assert_eq!(layout.rows[1].outgoing_lanes, lanes(&[1]));
        assert_eq!(layout.rows[2].incoming_lanes, lanes(&[1]));
        assert_eq!(layout.rows[2].outgoing_lanes, lanes(&[]));
        for (index, row) in layout.rows.iter().enumerate() {
            assert!(layout.through_lanes(index).is_empty());
            assert!(usize::from(row.color) < layout.color_count);
        }
    }

    #[test]
    fn through_lanes_keep_the_colors_of_the_commits_they_lead_to() {
        let commits = [
            (oid(1), vec![oid(2), oid(3)], refs(&[])),
            (oid(2), vec![oid(4)], refs(&["HEAD -> main"])),
            (oid(3), vec![oid(5)], refs(&["feature"])),
            (oid(4), vec![oid(6)], refs(&[])),
            (oid(5), vec![oid(6)], refs(&[])),
            (oid(6), vec![], refs(&[])),
        ];
        let layout = layout_graph(
            commits
                .iter()
                .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        );

        assert_eq!(layout.through_lanes(1), [1]);
        assert_eq!(layout.lane_color(1), layout.lane_color(layout.rows[2].lane));
        assert_eq!(layout.through_lanes(4), [0]);
        assert_eq!(layout.lane_color(0), layout.lane_color(layout.rows[3].lane));
        for (index, row) in layout.rows.iter().enumerate() {
            assert!(usize::from(row.color) < layout.color_count);
            for lane in row
                .incoming_lanes
                .iter()
                .chain(&row.outgoing_lanes)
                .chain(&layout.through_lanes(index))
            {
                assert!(usize::from(*lane) < layout.lane_count);
                assert!(layout.lane_color(*lane) < layout.color_count);
            }
        }
    }

    #[test]
    fn empty_input_has_no_rows_or_lanes() {
        let commits: [GraphCommit<'_>; 0] = [];
        let layout = layout_graph(commits);

        assert!(layout.rows.is_empty());
        assert_eq!(layout.lane_count, 0);
        assert_eq!(layout.color_count, GRAPH_COLOR_COUNT);
        assert_eq!(GraphLayout::default().color_count, GRAPH_COLOR_COUNT);
    }

    #[test]
    fn merge_parent_lanes_cycle_through_the_palette() {
        let parent_count = GRAPH_COLOR_COUNT * 2 + 1;
        let parents = (1..=parent_count).map(|value| oid(value as u8)).collect();
        let mut commits = vec![(oid(0), parents, refs(&[]))];
        for value in 1..=parent_count {
            commits.push((oid(value as u8), vec![], refs(&[])));
        }
        let layout = layout_graph(
            commits
                .iter()
                .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        );
        let expected_colors: Vec<_> = (0..parent_count)
            .map(|index| index % GRAPH_COLOR_COUNT)
            .collect();

        assert_eq!(layout.rows.len(), parent_count + 1);
        assert_eq!(layout.lane_count, parent_count);
        assert_eq!(layout.color_count, GRAPH_COLOR_COUNT);
        assert_eq!(layout.lane_colors, expected_colors);
        assert_eq!(layout.rows[0].outgoing_lanes.len(), parent_count);
        for (parent_index, lane) in layout.rows[0].outgoing_lanes.iter().enumerate() {
            assert_eq!(layout.lane_color(*lane), expected_colors[parent_index]);
            assert_eq!(
                layout.rows[parent_index + 1].color,
                layout.lane_color(*lane) as LaneIndex
            );
        }
        for (index, row) in layout.rows.iter().enumerate() {
            assert!(usize::from(row.color) < layout.color_count);
            for lane in row
                .incoming_lanes
                .iter()
                .chain(&row.outgoing_lanes)
                .chain(&layout.through_lanes(index))
            {
                assert!(usize::from(*lane) < layout.lane_count);
                assert!(layout.lane_color(*lane) < layout.color_count);
            }
        }
    }

    #[test]
    fn partial_layout_keeps_edges_to_unloaded_parents() {
        let commits = [
            (oid(1), vec![oid(99)], refs(&["HEAD -> main"])),
            (oid(2), vec![oid(3), oid(98)], refs(&["feature"])),
            (oid(3), vec![], refs(&["root-branch"])),
            (oid(4), vec![oid(97)], refs(&["other"])),
        ];
        let layout = layout_graph_partial(
            commits
                .iter()
                .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        );

        assert_eq!(layout.lane_count, 4);
        assert_eq!(layout.rows[0].lane, 0);
        assert_eq!(layout.rows[0].outgoing_lanes, lanes(&[0]));
        assert_eq!(layout.rows[1].lane, 1);
        assert_eq!(layout.through_lanes(1), [0]);
        assert_eq!(layout.rows[1].outgoing_lanes, lanes(&[1, 2]));
        assert_eq!(layout.rows[2].lane, 1);
        assert_eq!(layout.rows[2].incoming_lanes, lanes(&[1]));
        assert_eq!(layout.through_lanes(2), [0, 2]);
        assert_eq!(layout.rows[2].outgoing_lanes, lanes(&[]));
        // Lane 1 belonged to a true root commit, so it stays retired; lane 3 is newly allocated.
        assert_eq!(layout.rows[3].lane, 3);
        assert_eq!(layout.through_lanes(3), [0, 2]);
        assert_eq!(layout.rows[3].outgoing_lanes, lanes(&[3]));
    }

    #[test]
    fn partial_layout_matches_full_layout_prefix() {
        let commits = [
            (oid(1), vec![oid(8)], refs(&["tip-near-end"])),
            (oid(2), vec![oid(3), oid(9)], refs(&["merge-2nd-after"])),
            (oid(3), vec![oid(10)], refs(&[])),
            (oid(4), vec![oid(11), oid(5)], refs(&["merge-1st-after"])),
            (oid(5), vec![oid(12)], refs(&[])),
            (oid(6), vec![oid(13)], refs(&["converge-a"])),
            (oid(7), vec![oid(13)], refs(&["converge-b"])),
            (oid(8), vec![oid(14)], refs(&[])),
            (oid(9), vec![oid(14)], refs(&[])),
            (oid(10), vec![oid(14)], refs(&[])),
            (oid(11), vec![oid(14)], refs(&[])),
            (oid(12), vec![oid(14)], refs(&[])),
            (oid(13), vec![oid(14)], refs(&[])),
            (oid(14), vec![], refs(&[])),
        ];
        let full = layout_graph(
            commits
                .iter()
                .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        );

        for prefix in 1..commits.len() {
            let partial = layout_graph_partial(
                commits[..prefix]
                    .iter()
                    .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
            );
            assert_eq!(partial.rows, full.rows[..prefix], "prefix {prefix} rows");
            assert_eq!(
                partial.lane_colors,
                full.lane_colors[..partial.lane_count],
                "prefix {prefix} colors"
            );
            for row_idx in 0..prefix {
                assert_eq!(
                    partial.through_lanes(row_idx),
                    full.through_lanes(row_idx),
                    "prefix {prefix} row {row_idx} through_lanes"
                );
            }
        }
    }

    #[test]
    fn checkpointed_through_lanes_match_across_stride_boundaries() {
        let mut commits = Vec::new();
        let make_oid = |id: usize| {
            let mut bytes = [0u8; 20];
            bytes[..8].copy_from_slice(&(id as u64).to_be_bytes());
            bytes
        };
        // 160 commits crossing multiple 64-row checkpoint boundaries, with 8
        // parallel branches and periodic merges / forks.
        for index in 0..152 {
            let mut parents = vec![make_oid(index + 8)];
            if index % 17 == 0 && index + 9 < 160 {
                parents.push(make_oid(index + 9));
            }
            commits.push((make_oid(index), parents, Vec::new()));
        }
        for index in 152..160 {
            let parents = if index + 1 < 160 {
                vec![make_oid(index + 1)]
            } else {
                Vec::new()
            };
            commits.push((make_oid(index), parents, Vec::new()));
        }

        let layout = layout_graph(
            commits
                .iter()
                .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        );

        let mut expected_active = vec![false; layout.lane_count];
        for (row_idx, row) in layout.rows.iter().enumerate() {
            for &lane in &row.incoming_lanes {
                expected_active[usize::from(lane)] = false;
            }
            let expected_through: Vec<LaneIndex> = expected_active
                .iter()
                .enumerate()
                .filter_map(|(lane, active)| active.then_some(lane as LaneIndex))
                .collect();
            assert_eq!(layout.through_lanes(row_idx), expected_through);
            for &lane in &row.outgoing_lanes {
                expected_active[usize::from(lane)] = true;
            }
        }

        for start in [0, 63, 64, 65, 127, 128, 130] {
            let range = start..(start + 25).min(layout.rows.len());
            let lane_range = 2..=5;
            let mut visited = Vec::new();
            layout.for_each_visible_through_lanes(
                range.clone(),
                lane_range.clone(),
                |idx, lanes| {
                    visited.push((idx, lanes.to_vec()));
                },
            );
            assert_eq!(visited.len(), range.len());
            for (idx, actual) in visited {
                let expected: Vec<LaneIndex> = layout
                    .through_lanes(idx)
                    .into_iter()
                    .filter(|lane| lane_range.contains(lane))
                    .collect();
                assert_eq!(actual, expected, "row {idx}");
            }
        }
    }

    #[test]
    fn multi_row_stash_keeps_through_lanes_dashed_and_stops_at_base_commit_on_same_lane() {
        let commits = [
            (oid(10), vec![oid(3)], refs(&["refs/stash"])),
            (oid(20), vec![oid(21)], refs(&["main"])),
            (oid(3), vec![oid(4)], refs(&[])),
            (oid(21), vec![oid(4)], refs(&[])),
            (oid(4), vec![], refs(&[])),
        ];
        let layout = layout_graph(
            commits
                .iter()
                .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        );

        assert!(layout.rows[0].is_stash);
        assert_eq!(layout.rows[0].lane, 0);
        assert_eq!(layout.rows[0].dashed_outgoing_lanes, lanes(&[0]));
        assert_eq!(
            layout.rows[1].dashed_lanes,
            lanes(&[0]),
            "through-lane below stash must stay dashed on intermediate rows"
        );
        assert_eq!(layout.rows[2].lane, 0);
        assert_eq!(
            layout.rows[2].dashed_incoming_lanes,
            lanes(&[0]),
            "edge entering the base commit from the stash stays dashed"
        );
        assert!(
            layout.rows[2].dashed_outgoing_lanes.is_empty(),
            "rejoining a non-stash commit on the same lane must NOT keep the outgoing edge dashed"
        );
        assert!(layout.rows[3].dashed_lanes.is_empty());
        assert!(layout.rows[4].dashed_lanes.is_empty());
    }

    #[test]
    fn layout_graph_with_head_reserves_lane_zero_above_head_without_solid_through_lines() {
        let commits = [
            (oid(1), vec![oid(2)], refs(&["feature"])),
            (oid(2), vec![oid(4)], refs(&[])),
            (oid(3), vec![oid(4)], refs(&["HEAD -> main"])),
            (oid(4), vec![], refs(&[])),
        ];
        let layout = layout_graph_with_head(
            commits
                .iter()
                .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
            Some(oid(3)),
            false,
            true,
        );

        assert_ne!(layout.rows[0].lane, 0);
        assert_ne!(layout.rows[1].lane, 0);
        assert!(!layout.through_lanes(0).contains(&0));
        assert!(!layout.through_lanes(1).contains(&0));
        assert_eq!(layout.rows[2].lane, 0);
        assert_eq!(layout.rows[2].outgoing_lanes, lanes(&[0]));
        assert_eq!(layout.rows[3].lane, 0);
    }

    #[test]
    fn first_stash_on_head_drops_straight_down_lane_zero_only_when_clean() {
        let commits = [
            (oid(10), vec![oid(3)], refs(&["refs/stash@{0}"])),
            (oid(11), vec![oid(3)], refs(&["refs/stash@{1}"])),
            (oid(3), vec![oid(4)], refs(&["HEAD -> main"])),
            (oid(4), vec![], refs(&[])),
        ];
        let iter = commits
            .iter()
            .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice()));
        assert!(head_has_stash_above(iter.clone(), Some(oid(3))));

        let clean = layout_graph_with_head(iter.clone(), Some(oid(3)), false, false);
        assert_eq!(clean.rows[0].lane, 0);
        assert_eq!(clean.rows[0].dashed_outgoing_lanes, lanes(&[0]));
        assert_ne!(clean.rows[1].lane, 0);
        assert_eq!(clean.rows[2].lane, 0);
        assert_eq!(clean.rows[2].dashed_incoming_lanes, lanes(&[0, 1]));

        let dirty = layout_graph_with_head(iter, Some(oid(3)), false, true);
        assert_ne!(dirty.rows[0].lane, 0);
        assert_ne!(dirty.rows[1].lane, 0);
        assert!(!dirty.through_lanes(0).contains(&0));
        assert!(!dirty.through_lanes(1).contains(&0));
        assert_eq!(dirty.rows[2].lane, 0);
    }

    #[test]
    fn pinned_colors_preserve_commit_and_edge_colors_across_solo() {
        let full_commits = [
            (oid(1), vec![oid(3)], refs(&["HEAD -> main"])),
            (oid(2), vec![oid(3)], refs(&["refs/stash"])),
            (oid(4), vec![oid(3)], refs(&["feature/side"])),
            (oid(3), vec![], refs(&[])),
        ];
        let full = layout_graph_with_head(
            full_commits
                .iter()
                .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
            Some(oid(1)),
            false,
            false,
        );
        let pinned: HashMap<[u8; 20], usize> = full_commits
            .iter()
            .zip(full.rows.iter())
            .map(|((id, _, _), row)| (*id, usize::from(row.color)))
            .collect();
        let side_color = pinned[&oid(4)];
        let base_color = pinned[&oid(3)];
        assert_ne!(side_color, base_color);

        // When soloing `feature/side` (`oid(4)` + intermediate row `oid(2)` as a
        // parallel passing branch -> base `oid(3)`), `oid(4)` compacts onto lane 0
        // but must retain its original node, outgoing, through-lane, and incoming edge colors.
        let solo_commits = [
            (oid(4), vec![oid(3)], refs(&["feature/side"])),
            (oid(2), vec![oid(3)], refs(&["refs/stash"])),
            (oid(3), vec![], refs(&[])),
        ];
        let solo = layout_graph_with_head_and_colors(
            solo_commits
                .iter()
                .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
            None,
            false,
            false,
            Some(&pinned),
        );

        assert_eq!(solo.rows[0].lane, 0);
        assert_eq!(usize::from(solo.rows[0].color), side_color);
        assert_eq!(solo.outgoing_lane_color(&solo.rows[0], 0), side_color);
        assert_eq!(usize::from(solo.rows[2].color), base_color);
        assert_eq!(solo.incoming_lane_color(&solo.rows[2], 0), side_color);

        let mut through_at_row_1 = Vec::new();
        solo.for_each_visible_through_lanes_with_colors(1..2, 0..=1, |row_idx, entries| {
            assert_eq!(row_idx, 1);
            through_at_row_1.extend_from_slice(entries);
        });
        assert_eq!(through_at_row_1, vec![(0, side_color as LaneIndex)]);
    }
}

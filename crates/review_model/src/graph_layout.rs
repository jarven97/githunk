use std::collections::{BTreeSet, HashMap};

use smallvec::SmallVec;

const GRAPH_COLOR_COUNT: usize = 8;
type GraphCommit<'a> = (&'a [u8; 20], &'a [[u8; 20]], &'a [String]);

/// Lane and color indexes. Lane counts stay far below `u16::MAX` even on
/// repositories with hundreds of parallel branches.
pub type LaneIndex = u16;

/// Inline storage for lane lists. Eight entries cover almost every row, so the
/// layout avoids several heap allocations per commit; wide graphs spill to the
/// heap as before.
pub type LaneList = SmallVec<[LaneIndex; 8]>;

/// One row of the commit graph.
///
/// Colors are not stored per row: a lane keeps the color it was created with,
/// so `GraphLayout::lane_color` resolves them from `lane_colors` when painting.
/// That keeps a row at 3 lane lists instead of 8 with three parallel color
/// lists, which matters on repositories with tens of thousands of commits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GraphRow {
    pub lane: LaneIndex,
    pub color: LaneIndex,
    pub incoming_lanes: LaneList,
    pub outgoing_lanes: LaneList,
    pub through_lanes: LaneList,
}

#[derive(Clone, Debug)]
pub struct GraphLayout {
    /// Rows are stored inline: the paint pass walks them in order, so the
    /// extra indirection of `Arc<GraphRow>` only cost allocations.
    pub rows: Vec<GraphRow>,
    pub lane_colors: Vec<usize>,
    pub lane_count: usize,
    pub color_count: usize,
}

impl GraphLayout {
    /// Color of `lane`, which never changes for the lifetime of the lane.
    pub fn lane_color(&self, lane: LaneIndex) -> usize {
        self.lane_colors
            .get(usize::from(lane))
            .copied()
            .unwrap_or_default()
    }
}

impl Default for GraphLayout {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            lane_colors: Vec::new(),
            lane_count: 0,
            color_count: GRAPH_COLOR_COUNT,
        }
    }
}

pub fn layout_graph<'a>(commits: impl IntoIterator<Item = GraphCommit<'a>>) -> GraphLayout {
    let commits: Vec<_> = commits.into_iter().collect();
    let indexes: HashMap<[u8; 20], usize> = commits
        .iter()
        .enumerate()
        .map(|(index, (oid, _, _))| (**oid, index))
        .collect();
    let mut lane_heads: Vec<Option<usize>> = Vec::new();
    let mut retired_lanes = BTreeSet::new();
    let mut parent_lanes: HashMap<[u8; 20], Vec<usize>> = HashMap::new();
    let mut lane_colors = Vec::new();
    let mut next_color = 0;
    let mut rows = Vec::with_capacity(commits.len());

    for (oid, parents, _) in &commits {
        let incoming_lanes = parent_lanes.remove(*oid).unwrap_or_default();
        let lane = incoming_lanes
            .iter()
            .min()
            .copied()
            .or_else(|| {
                lane_heads.iter().enumerate().find_map(|(lane, head)| {
                    (head.is_none() && !retired_lanes.contains(&lane)).then_some(lane)
                })
            })
            .unwrap_or_else(|| {
                lane_heads.push(None);
                lane_colors.push(next_color);
                next_color = (next_color + 1) % GRAPH_COLOR_COUNT;
                lane_heads.len() - 1
            });
        for incoming in &incoming_lanes {
            lane_heads[*incoming] = None;
        }
        let through_lanes: LaneList = lane_heads
            .iter()
            .enumerate()
            .filter_map(|(lane, head)| head.is_some().then_some(lane as LaneIndex))
            .collect();
        // A lane keeps its color for its entire lifetime.
        let lane_color = lane_colors[lane];

        let mut outgoing_lanes = LaneList::new();
        for (parent_index_in_commit, parent) in parents.iter().enumerate() {
            let Some(parent_index) = indexes.get(parent).copied() else {
                continue;
            };
            let parent_lane = if parent_index_in_commit == 0 {
                lane
            } else {
                lane_heads
                    .iter()
                    .enumerate()
                    .find_map(|(lane, head)| {
                        (head.is_none() && !retired_lanes.contains(&lane)).then_some(lane)
                    })
                    .unwrap_or_else(|| {
                        lane_heads.push(None);
                        lane_colors.push(next_color);
                        next_color = (next_color + 1) % GRAPH_COLOR_COUNT;
                        lane_heads.len() - 1
                    })
            };
            lane_heads[parent_lane] = Some(parent_index);
            parent_lanes.entry(*parent).or_default().push(parent_lane);
            outgoing_lanes.push(parent_lane as LaneIndex);
        }
        if lane_heads[lane].is_none() {
            retired_lanes.insert(lane);
        }
        rows.push(GraphRow {
            lane: lane as LaneIndex,
            color: lane_color as LaneIndex,
            incoming_lanes: incoming_lanes
                .iter()
                .map(|lane| *lane as LaneIndex)
                .collect(),
            outgoing_lanes,
            through_lanes,
        });
    }

    GraphLayout {
        rows,
        lane_count: lane_colors.len(),
        color_count: GRAPH_COLOR_COUNT,
        lane_colors,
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
        for row in &layout.rows {
            assert!(row.through_lanes.is_empty());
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

        assert_eq!(layout.rows[1].through_lanes, lanes(&[1]));
        assert_eq!(layout.lane_color(1), layout.lane_color(layout.rows[2].lane));
        assert_eq!(layout.rows[4].through_lanes, lanes(&[0]));
        assert_eq!(layout.lane_color(0), layout.lane_color(layout.rows[3].lane));
        for row in &layout.rows {
            assert!(usize::from(row.color) < layout.color_count);
            for lane in row
                .incoming_lanes
                .iter()
                .chain(&row.outgoing_lanes)
                .chain(&row.through_lanes)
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
        for row in &layout.rows {
            assert!(usize::from(row.color) < layout.color_count);
            for lane in row
                .incoming_lanes
                .iter()
                .chain(&row.outgoing_lanes)
                .chain(&row.through_lanes)
            {
                assert!(usize::from(*lane) < layout.lane_count);
                assert!(layout.lane_color(*lane) < layout.color_count);
            }
        }
    }
}

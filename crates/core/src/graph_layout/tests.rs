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
    assert_eq!(layout.rows[0].dashed_lanes(), lanes(&[]).as_slice());
    assert_eq!(layout.rows[1].dashed_lanes(), lanes(&[1]).as_slice());
    assert_eq!(
        layout.rows[2].dashed_lanes(),
        lanes(&[1]).as_slice(),
        "the dash follows the stash line into the commit it rejoins"
    );
    assert_eq!(
        layout.rows[3].dashed_lanes(),
        lanes(&[]).as_slice(),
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
    // 600 commits crossing multiple 256-row checkpoint boundaries, with 8
    // parallel branches and periodic merges / forks.
    for index in 0..592 {
        let mut parents = vec![make_oid(index + 8)];
        if index % 17 == 0 && index + 9 < 600 {
            parents.push(make_oid(index + 9));
        }
        commits.push((make_oid(index), parents, Vec::new()));
    }
    for index in 592..600 {
        let parents = if index + 1 < 600 {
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

    for start in [0, 255, 256, 257, 511, 512, 520] {
        let range = start..(start + 25).min(layout.rows.len());
        let lane_range = 2..=5;
        let mut visited = Vec::new();
        layout.for_each_visible_through_lanes(range.clone(), lane_range.clone(), |idx, lanes| {
            visited.push((idx, lanes.to_vec()));
        });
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
    assert_eq!(
        layout.rows[0].dashed_outgoing_lanes(),
        lanes(&[0]).as_slice()
    );
    assert_eq!(
        layout.rows[1].dashed_lanes(),
        lanes(&[0]).as_slice(),
        "through-lane below stash must stay dashed on intermediate rows"
    );
    assert_eq!(layout.rows[2].lane, 0);
    assert_eq!(
        layout.rows[2].dashed_incoming_lanes(),
        lanes(&[0]).as_slice(),
        "edge entering the base commit from the stash stays dashed"
    );
    assert!(
        layout.rows[2].dashed_outgoing_lanes().is_empty(),
        "rejoining a non-stash commit on the same lane must NOT keep the outgoing edge dashed"
    );
    assert!(layout.rows[3].dashed_lanes().is_empty());
    assert!(layout.rows[4].dashed_lanes().is_empty());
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
    assert_eq!(
        clean.rows[0].dashed_outgoing_lanes(),
        lanes(&[0]).as_slice()
    );
    assert_ne!(clean.rows[1].lane, 0);
    assert_eq!(clean.rows[2].lane, 0);
    assert_eq!(
        clean.rows[2].dashed_incoming_lanes(),
        lanes(&[0, 1]).as_slice()
    );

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

#[test]
fn deep_head_beyond_200_rows_still_reserves_clean_lane_zero_for_wip_connector() {
    type TestCommitTuple = ([u8; 20], Vec<[u8; 20]>, Vec<String>);
    let head_oid = [0xAA; 20];
    let mut commits: Vec<TestCommitTuple> = Vec::with_capacity(260);
    // 250 newer commits on another branch sitting above HEAD.
    for i in 0..250u16 {
        let mut id = [0u8; 20];
        id[0] = (i >> 8) as u8;
        id[1] = (i & 0xff) as u8;
        id[19] = 1;
        let parent = if i + 1 < 250 {
            let mut p = [0u8; 20];
            p[0] = ((i + 1) >> 8) as u8;
            p[1] = ((i + 1) & 0xff) as u8;
            p[19] = 1;
            p
        } else {
            head_oid
        };
        commits.push((id, vec![parent], Vec::new()));
    }
    commits.push((head_oid, vec![], refs(&["main"])));

    let layout = layout_graph_with_head(
        commits
            .iter()
            .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        Some(head_oid),
        false,
        true,
    );

    assert_eq!(
        layout.rows[250].lane, 0,
        "HEAD must land on reserved lane 0"
    );
    for (idx, row) in layout.rows[..250].iter().enumerate() {
        assert_ne!(
            row.lane, 0,
            "commit at row {idx} above HEAD must not occupy lane 0"
        );
    }
    layout.for_each_visible_through_lanes_with_colors(0..250, 0..=0, |idx, entries| {
        assert!(
            entries.is_empty(),
            "lane 0 above HEAD at row {idx} must have no solid through-lanes"
        );
    });
}

#[test]
fn wip_commit_goes_straight_up_when_head_is_unobstructed() {
    let commits = [
        (oid(1), vec![oid(3)], refs(&["other"])),
        (oid(2), vec![oid(3)], refs(&["HEAD -> main"])),
        (oid(3), vec![], refs(&[])),
    ];
    let head = [oid(2)];
    let layout = layout_graph_with_wip_and_colors(
        commits
            .iter()
            .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        false,
        Some(&head),
        None,
    );

    let wip = layout.wip_row.as_ref().expect("wip_row must be present");
    assert_eq!(wip.lane, 0);
    assert_eq!(wip.outgoing_lanes.as_slice(), &[0]);
    assert_eq!(wip.dashed_outgoing_lanes(), &[0]);

    // Unrelated commit above HEAD must not occupy lane 0 and carries dashed lane 0 through.
    assert_ne!(layout.rows[0].lane, 0);
    assert!(layout.rows[0].dashed_lanes().contains(&0));

    // HEAD sits directly on lane 0 with a straight dashed incoming edge and solid outgoing edge.
    assert_eq!(layout.rows[1].lane, 0);
    assert!(layout.rows[1].incoming_lanes.contains(&0));
    assert!(layout.rows[1].dashed_incoming_lanes().contains(&0));
    assert!(
        layout.rows[1].dashed_outgoing_lanes().is_empty(),
        "line below HEAD must transition back to solid"
    );
}

#[test]
fn wip_commit_goes_straight_up_even_when_head_has_child_above() {
    // Commit 1 is a child of HEAD (commit 2), sitting above HEAD in the graph.
    let commits = [
        (oid(1), vec![oid(2)], refs(&["feature"])),
        (oid(2), vec![oid(3)], refs(&["HEAD -> main"])),
        (oid(3), vec![], refs(&[])),
    ];
    let head = [oid(2)];
    let layout = layout_graph_with_wip_and_colors(
        commits
            .iter()
            .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        false,
        Some(&head),
        None,
    );

    let wip = layout.wip_row.as_ref().expect("wip_row must be present");
    assert_eq!(wip.lane, 0);
    assert_eq!(
        layout.rows[1].lane, 0,
        "HEAD inherits lane 0 directly from WIP"
    );
    assert_ne!(
        layout.rows[0].lane, 0,
        "child commit above HEAD moves off lane 0 so WIP stays straight"
    );
    assert!(layout.rows[1].dashed_incoming_lanes().contains(&0));
    assert!(
        !layout.rows[1]
            .dashed_incoming_lanes()
            .contains(&layout.rows[0].lane),
        "solid child branch entering HEAD must remain solid"
    );
}

#[test]
fn wip_commit_with_merge_head_marks_both_parent_edges_dashed() {
    let commits = [
        (oid(1), vec![oid(3)], refs(&["incoming"])),
        (oid(2), vec![oid(3)], refs(&["HEAD -> main"])),
        (oid(3), vec![], refs(&[])),
    ];
    let wip_parents = [oid(2), oid(1)];
    let layout = layout_graph_with_wip_and_colors(
        commits
            .iter()
            .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        false,
        Some(&wip_parents),
        None,
    );

    let wip = layout.wip_row.as_ref().expect("wip_row must be present");
    assert_eq!(wip.lane, 0);
    assert_eq!(wip.outgoing_lanes.len(), 2);
    assert_eq!(wip.dashed_outgoing_lanes().len(), 2);
    // Both MERGE_HEAD (row 0) and HEAD (row 1) receive dashed incoming edges that stop there.
    assert!(
        layout.rows[0]
            .dashed_incoming_lanes()
            .contains(&layout.rows[0].lane)
    );
    assert!(layout.rows[0].dashed_outgoing_lanes().is_empty());
    assert_eq!(layout.rows[1].lane, 0);
    assert!(layout.rows[1].dashed_incoming_lanes().contains(&0));
    assert!(layout.rows[1].dashed_outgoing_lanes().is_empty());
}

#[test]
fn merge_second_parent_reuses_existing_active_lane_without_rightward_detour() {
    // Reproduces multiple branches merging the same feature commit (oid 5) that
    // is already tracked on an active lane to the left:
    // - row 0 (lane 0): merge into branch A (first parent oid 10, second parent oid 5 -> lane 1)
    // - row 1 (lane 2): merge into branch B (first parent oid 20, second parent oid 5 -> reuses lane 1!)
    // - row 2 (lane 3): merge into branch C (first parent oid 30, second parent oid 5 -> reuses lane 1!)
    // - row 3 (lane 1): feature commit oid 5
    let commits = [
        (oid(1), vec![oid(10), oid(5)], refs(&["branch-a"])),
        (oid(2), vec![oid(20), oid(5)], refs(&["branch-b"])),
        (oid(3), vec![oid(30), oid(5)], refs(&["branch-c"])),
        (oid(5), vec![oid(99)], refs(&["feature"])),
        (oid(10), vec![oid(99)], refs(&[])),
        (oid(20), vec![oid(99)], refs(&[])),
        (oid(30), vec![oid(99)], refs(&[])),
        (oid(99), vec![], refs(&[])),
    ];
    let layout = layout_graph(
        commits
            .iter()
            .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
    );

    // Only 4 lanes total (0, 1, 2, 3) — no temporary detour lanes allocated on the right.
    assert_eq!(layout.lane_count, 4);
    assert_eq!(layout.rows[0].lane, 0);
    assert_eq!(layout.rows[0].outgoing_lanes, lanes(&[0, 1]));
    assert_eq!(layout.rows[1].lane, 2);
    assert_eq!(layout.rows[1].outgoing_lanes, lanes(&[2, 1]));
    assert_eq!(layout.rows[2].lane, 3);
    assert_eq!(layout.rows[2].outgoing_lanes, lanes(&[3, 1]));
    // Feature commit sits on lane 1 with a single deduplicated incoming lane 1.
    assert_eq!(layout.rows[3].lane, 1);
    assert_eq!(layout.rows[3].incoming_lanes, lanes(&[1]));
}

#[test]
fn stash_and_merge_on_wip_head_keep_stash_dashed_and_turn_head_lane_solid_below_merge() {
    let head = oid(10);
    let commits = [
        (oid(20), vec![head], refs(&["refs/stash"])),
        (oid(30), vec![oid(31), head], refs(&["main"])),
        (oid(40), vec![oid(31)], refs(&["other"])),
        (head, vec![oid(99)], refs(&["HEAD -> feature"])),
        (oid(31), vec![oid(99)], refs(&[])),
        (oid(99), vec![], refs(&[])),
    ];
    let wip_parents = [head];
    let layout = layout_graph_with_wip_and_colors(
        commits
            .iter()
            .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        false,
        Some(&wip_parents),
        None,
    );

    let wip = layout.wip_row.as_ref().expect("WIP row should be present");
    assert_eq!(wip.lane, 0);
    assert_eq!(wip.dashed_outgoing_lanes(), lanes(&[0]).as_slice());

    // Stash gets its own separate dashed lane rather than sharing HEAD's WIP lane.
    let stash_row = &layout.rows[0];
    let stash_lane = stash_row.lane;
    assert!(stash_row.is_stash);
    assert_ne!(stash_lane, 0);
    assert_eq!(
        stash_row.dashed_outgoing_lanes(),
        lanes(&[stash_lane]).as_slice()
    );

    // Merge commit must join HEAD's lane 0 (NOT the stash lane) with a solid edge.
    let merge_row = &layout.rows[1];
    assert!(
        merge_row.outgoing_lanes.contains(&0),
        "merge commit should reuse HEAD's lane 0"
    );
    assert!(
        !merge_row.outgoing_lanes.contains(&stash_lane),
        "merge commit must NOT reuse the stash's dashed lane"
    );
    assert!(merge_row.dashed_outgoing_lanes().is_empty());
    // On the merge row itself, lane 0 still carries the dashed WIP line above the merge
    // and the stash lane passes through dashed.
    assert!(merge_row.dashed_lanes().contains(&0));
    assert!(merge_row.dashed_lanes().contains(&stash_lane));

    // Below the merge commit, lane 0 is now solid while the stash lane stays dashed.
    let intermediate_row = &layout.rows[2];
    assert!(
        !intermediate_row.dashed_lanes().contains(&0),
        "segment on HEAD's lane between merge and HEAD must be solid"
    );
    assert!(
        intermediate_row.dashed_lanes().contains(&stash_lane),
        "stash lane must remain dashed on intermediate rows"
    );

    // HEAD sits on lane 0, receiving solid from lane 0 and dashed from the stash lane.
    let head_row = &layout.rows[3];
    assert_eq!(head_row.lane, 0);
    assert!(head_row.incoming_lanes.contains(&0));
    assert!(head_row.incoming_lanes.contains(&stash_lane));
    assert_eq!(
        head_row.dashed_incoming_lanes(),
        lanes(&[stash_lane]).as_slice(),
        "only the stash incoming edge into HEAD should be dashed"
    );
    assert!(head_row.dashed_outgoing_lanes().is_empty());
}

#[test]
fn stash_and_merge_on_non_head_commit_use_separate_lanes_without_sharing_dashed_segment() {
    let target = oid(10);
    let commits = [
        (oid(20), vec![target], refs(&["refs/stash"])),
        (oid(30), vec![oid(31), target], refs(&["main"])),
        (oid(40), vec![oid(31)], refs(&["other"])),
        (target, vec![oid(99)], refs(&["feature"])),
        (oid(31), vec![oid(99)], refs(&[])),
        (oid(99), vec![], refs(&[])),
    ];
    let layout = layout_graph(
        commits
            .iter()
            .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
    );

    let stash_row = &layout.rows[0];
    let stash_lane = stash_row.lane;
    assert!(stash_row.is_stash);
    assert_eq!(
        stash_row.dashed_outgoing_lanes(),
        lanes(&[stash_lane]).as_slice()
    );

    // Merge commit must allocate its own solid lane instead of merging into the stash lane.
    let merge_row = &layout.rows[1];
    assert!(
        !merge_row.outgoing_lanes.contains(&stash_lane),
        "merge commit must NOT reuse a stash-only lane"
    );
    let merge_target_lane = merge_row.outgoing_lanes[1];
    assert_ne!(merge_target_lane, stash_lane);
    assert!(merge_row.dashed_outgoing_lanes().is_empty());

    // On the intermediate row, stash lane is dashed and merge target lane is solid.
    let intermediate_row = &layout.rows[2];
    assert!(intermediate_row.dashed_lanes().contains(&stash_lane));
    assert!(
        !intermediate_row.dashed_lanes().contains(&merge_target_lane),
        "merge target lane must remain solid down to the merged commit"
    );

    // Target commit sits on the solid merge branch lane, while stash curves dashed into it.
    let target_row = &layout.rows[3];
    assert_eq!(target_row.lane, merge_target_lane);
    assert!(target_row.incoming_lanes.contains(&stash_lane));
    assert!(target_row.incoming_lanes.contains(&merge_target_lane));
    assert_eq!(
        target_row.dashed_incoming_lanes(),
        lanes(&[stash_lane]).as_slice(),
        "only the stash incoming edge should be dashed"
    );
    assert!(target_row.dashed_outgoing_lanes().is_empty());
}

#[test]
fn clean_head_with_stashes_and_merge_routes_merge_straight_to_lane_zero_without_detour_or_overlap()
{
    let head = oid(10);
    let commits = [
        (oid(20), vec![head], refs(&["refs/stash@{0}"])),
        (oid(21), vec![head], refs(&["refs/stash@{1}"])),
        (oid(30), vec![oid(31), head], refs(&["main"])),
        (oid(40), vec![oid(31)], refs(&["other"])),
        (head, vec![oid(99)], refs(&["HEAD -> feature"])),
        (oid(31), vec![oid(99)], refs(&[])),
        (oid(99), vec![], refs(&[])),
    ];
    let layout = layout_graph_with_head(
        commits
            .iter()
            .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        Some(head),
        false,
        false,
    );

    // Newest stash borrows lane 0; second stash keeps its own separate dashed lane.
    assert_eq!(layout.rows[0].lane, 0);
    let second_stash_lane = layout.rows[1].lane;
    assert_ne!(second_stash_lane, 0);

    // Merge commit must route directly into lane 0 (NO rightward detour lane,
    // and NEVER reusing the second stash's private dashed lane).
    let merge_row = &layout.rows[2];
    assert!(
        merge_row.outgoing_lanes.contains(&0),
        "merge targeting HEAD must reuse lane 0 directly without a detour lane"
    );
    assert!(!merge_row.outgoing_lanes.contains(&second_stash_lane));
    assert!(merge_row.dashed_outgoing_lanes().is_empty());

    // Below the merge commit, lane 0 turns solid while the second stash stays dashed.
    let intermediate_row = &layout.rows[3];
    assert!(!intermediate_row.dashed_lanes().contains(&0));
    assert!(intermediate_row.dashed_lanes().contains(&second_stash_lane));

    // HEAD sits on lane 0 with ONLY lane 0 (solid from merge) and second_stash_lane (dashed).
    // No extra horizontal merge lane exists on HEAD's row to overlap with the stash!
    let head_row = &layout.rows[4];
    assert_eq!(head_row.lane, 0);
    assert_eq!(head_row.incoming_lanes.len(), 2);
    assert!(head_row.incoming_lanes.contains(&0));
    assert!(head_row.incoming_lanes.contains(&second_stash_lane));
    assert_eq!(
        head_row.dashed_incoming_lanes(),
        lanes(&[second_stash_lane]).as_slice()
    );
}

#[test]
fn clean_head_behind_linear_remote_stays_in_single_lane() {
    let head = oid(3);
    let commits = [
        (oid(1), vec![oid(2)], refs(&["origin/new-branch"])),
        (oid(2), vec![head], refs(&["origin/master"])),
        (head, vec![oid(4)], refs(&["HEAD -> master"])),
        (oid(4), vec![], refs(&[])),
    ];
    let layout = layout_graph_with_head(
        commits
            .iter()
            .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        Some(head),
        false,
        false,
    );

    assert_eq!(layout.lane_count, 1);
    assert!(
        layout.rows.iter().all(|row| row.lane == 0),
        "clean HEAD behind a linear remote tip must stay in lane 0 without splitting"
    );
}

#[test]
fn clean_head_without_stash_uses_normal_topology_and_ignores_unrelated_stashes() {
    let head = oid(10);
    let other_commit = oid(31);
    let commits = [
        (oid(25), vec![other_commit], refs(&["refs/stash"])),
        (oid(30), vec![other_commit, head], refs(&["main"])),
        (oid(40), vec![other_commit], refs(&["other"])),
        (head, vec![oid(99)], refs(&["HEAD -> feature"])),
        (other_commit, vec![oid(99)], refs(&[])),
        (oid(99), vec![], refs(&[])),
    ];
    let layout = layout_graph_with_head(
        commits
            .iter()
            .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        Some(head),
        false,
        false,
    );

    // Without WIP or a stash directly on HEAD, lane 0 is not reserved for HEAD:
    // the unrelated stash starts on lane 0, `main` starts on lane 1, and HEAD receives lane 2.
    assert_eq!(layout.rows[0].lane, 0);
    assert_eq!(layout.rows[1].lane, 1);
    assert_ne!(layout.rows[3].lane, 0);
}

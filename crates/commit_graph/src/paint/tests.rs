use super::*;

use githunk_core::layout_graph;
use githunk_core::{CommitHistory, CommitInfo};

fn oid(byte: u8) -> [u8; 20] {
    [byte; 20]
}

fn commit(id: u8, parents: &[u8]) -> CommitInfo {
    CommitInfo {
        oid: oid(id),
        parents: parents.iter().copied().map(oid).collect(),
        author: githunk_core::CompactAuthor::new("Alice", "alice@example.com"),
        authored_at: "2026-12-12T00:00:00Z".into(),
        subject: format!("commit {id}").into(),
        body: Default::default(),
        refs: Default::default(),
    }
}

fn build_layout(history: &CommitHistory) -> GraphLayout {
    layout_graph(
        history
            .commits
            .iter()
            .map(|c| (&c.oid, c.parents.as_slice(), c.refs.as_slice())),
    )
}

#[test]
fn highlights_ancestors_and_descendants_while_dimming_unrelated_sibling() {
    let history = CommitHistory {
        commits: vec![
            commit(4, &[3]), // idx 0: tip (descendant of 3)
            commit(5, &[2]), // idx 1: side (unrelated to 3)
            commit(3, &[2]), // idx 2: feat (selected)
            commit(2, &[1]), // idx 3: base (ancestor of 3)
            commit(1, &[]),  // idx 4: root (ancestor of 3)
        ],
        head: Some(oid(4)),
        truncated: false,
        timings: Default::default(),
    };
    let layout = build_layout(&history);
    let chain = RelatedCommitChain::compute(&history, &layout, oid(3));

    assert!(chain.is_row_related(0), "descendant tip must be related");
    assert!(
        !chain.is_row_related(1),
        "unrelated sibling branch must be dimmed"
    );
    assert!(chain.is_row_related(2), "selected commit must be related");
    assert!(chain.is_row_related(3), "ancestor base must be related");
    assert!(chain.is_row_related(4), "ancestor root must be related");

    let side_lane = layout.rows[1].lane;
    assert!(
        !chain.is_outgoing_lane_related(1, side_lane),
        "unrelated sibling outgoing edge must be dimmed"
    );
    if side_lane != layout.rows[3].lane {
        assert!(
            !chain.is_incoming_lane_related(3, side_lane),
            "incoming edge from unrelated sibling into shared ancestor must be dimmed"
        );
    }
}

#[test]
fn merge_descendant_dims_unrelated_second_parent_edge() {
    let history = CommitHistory {
        commits: vec![
            commit(4, &[2, 3]), // idx 0: merge
            commit(3, &[1]),    // idx 1: b (unrelated)
            commit(2, &[1]),    // idx 2: a (selected)
            commit(1, &[]),     // idx 3: root
        ],
        head: Some(oid(4)),
        truncated: false,
        timings: Default::default(),
    };
    let layout = build_layout(&history);
    let chain = RelatedCommitChain::compute(&history, &layout, oid(2));

    assert!(chain.is_row_related(0));
    assert!(!chain.is_row_related(1));
    assert!(chain.is_row_related(2));
    assert!(chain.is_row_related(3));

    let b_lane = layout.rows[1].lane;
    assert!(
        !chain.is_incoming_lane_related(1, b_lane),
        "edge into unrelated commit b must be dimmed"
    );
    assert!(
        !chain.is_outgoing_lane_related(0, b_lane),
        "merge's outgoing edge toward unrelated commit b must be dimmed"
    );
}

#[test]
fn open_ended_ancestor_lane_stays_highlighted() {
    let history = CommitHistory {
        commits: vec![
            commit(3, &[2]), // idx 0: selected
            commit(2, &[9]), // idx 1: ancestor with unloaded parent 9
        ],
        head: Some(oid(3)),
        truncated: true,
        timings: Default::default(),
    };
    let layout = build_layout(&history);
    let chain = RelatedCommitChain::compute(&history, &layout, oid(3));

    assert!(chain.is_row_related(0));
    assert!(chain.is_row_related(1));
    for &lane in &layout.rows[1].outgoing_lanes {
        assert!(
            chain.is_outgoing_lane_related(1, lane),
            "open-ended ancestor outgoing lane must remain highlighted"
        );
    }
}

use super::*;

#[test]
fn review_gutter_markers_cover_every_line_aggregate_overlaps_and_rank_severity() {
    let data = vec![
        make_annotation("a", 2, 4, ReviewSeverity::Note, false),
        make_annotation("b", 3, 5, ReviewSeverity::Blocker, false),
        make_annotation("c", 3, 3, ReviewSeverity::Major, true),
    ];

    let (markers, groups) = build_review_gutter_markers(&data, true, None);
    let lines: Vec<usize> = markers.iter().map(|m| m.position().line()).collect();
    assert_eq!(lines, vec![2, 3, 4, 5]);

    let l3 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 3);
    assert_eq!(groups[&l3].len(), 3);
    let l2 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 2);
    assert_eq!(groups[&l2].len(), 1);
    let l4 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 4);
    assert_eq!(groups[&l4].len(), 2);

    // When hidden and no popover is open, no markers are produced.
    let (hidden_markers, hidden_groups) = build_review_gutter_markers(&data, false, None);
    assert!(hidden_markers.is_empty());
    assert!(hidden_groups.is_empty());

    // An open compose popover on an uncommented line adds a marker anchor there.
    let compose_anchor = ActiveReviewPopover {
        anchor: DiffLinePosition::new("src/app.rs", DiffSide::Modified, 6),
        mode: ReviewPopoverMode::Compose,
    };
    let (compose_markers, compose_groups) =
        build_review_gutter_markers(&data, false, Some(&compose_anchor));
    assert_eq!(compose_markers.len(), 1);
    assert_eq!(compose_markers[0].position(), &compose_anchor.anchor);
    assert!(compose_groups[&compose_anchor.anchor].is_empty());
}

#[test]
fn review_gutter_marker_classification_anchors_start_lines_and_connects_continuations() {
    let pos = |line: usize| DiffLinePosition::new("src/app.rs", DiffSide::Modified, line);

    // 1. Single-line comment renders a standalone anchor without vertical stems.
    let single = vec![make_annotation("s", 5, 5, ReviewSeverity::Note, false)];
    let (_, single_groups) = build_review_gutter_markers(&single, true, None);
    assert_eq!(
        classify_review_gutter_marker(&pos(5), &single_groups[&pos(5)], None),
        ReviewGutterMarkerKind::Anchor {
            count: 1,
            continues_above: false,
            continues_below: false,
        }
    );

    // 2. Multi-line comment (L10..=L13): icon on L10, vertical bar on L11-L12, rounded end on L13.
    let multi = vec![make_annotation("m", 10, 13, ReviewSeverity::Major, false)];
    let (_, multi_groups) = build_review_gutter_markers(&multi, true, None);
    assert_eq!(
        classify_review_gutter_marker(&pos(10), &multi_groups[&pos(10)], None),
        ReviewGutterMarkerKind::Anchor {
            count: 1,
            continues_above: false,
            continues_below: true,
        }
    );
    assert_eq!(
        classify_review_gutter_marker(&pos(11), &multi_groups[&pos(11)], None),
        ReviewGutterMarkerKind::RangeMiddle
    );
    assert_eq!(
        classify_review_gutter_marker(&pos(12), &multi_groups[&pos(12)], None),
        ReviewGutterMarkerKind::RangeMiddle
    );
    assert_eq!(
        classify_review_gutter_marker(&pos(13), &multi_groups[&pos(13)], None),
        ReviewGutterMarkerKind::RangeEnd
    );

    // 3. Overlapping multi-line comments (L10..=L15 and L12..=L14):
    // L10 & L12 are anchors (L12 connects both above and below with count=2),
    // L11/L13/L14 are middle continuations, and L15 terminates the combined span.
    let overlap = vec![
        make_annotation("a", 10, 15, ReviewSeverity::Note, false),
        make_annotation("b", 12, 14, ReviewSeverity::Blocker, false),
    ];
    let (_, overlap_groups) = build_review_gutter_markers(&overlap, true, None);
    assert_eq!(
        classify_review_gutter_marker(&pos(10), &overlap_groups[&pos(10)], None),
        ReviewGutterMarkerKind::Anchor {
            count: 1,
            continues_above: false,
            continues_below: true,
        }
    );
    assert_eq!(
        classify_review_gutter_marker(&pos(11), &overlap_groups[&pos(11)], None),
        ReviewGutterMarkerKind::RangeMiddle
    );
    assert_eq!(
        classify_review_gutter_marker(&pos(12), &overlap_groups[&pos(12)], None),
        ReviewGutterMarkerKind::Anchor {
            count: 2,
            continues_above: true,
            continues_below: true,
        }
    );
    assert_eq!(
        classify_review_gutter_marker(&pos(13), &overlap_groups[&pos(13)], None),
        ReviewGutterMarkerKind::RangeMiddle
    );
    assert_eq!(
        classify_review_gutter_marker(&pos(14), &overlap_groups[&pos(14)], None),
        ReviewGutterMarkerKind::RangeMiddle
    );
    assert_eq!(
        classify_review_gutter_marker(&pos(15), &overlap_groups[&pos(15)], None),
        ReviewGutterMarkerKind::RangeEnd
    );

    // 4. Opening a View popover on a continuation line keeps it as RangeMiddle,
    // while opening a Compose popover promotes that line to an Anchor.
    let view_on_l11 = ActiveReviewPopover {
        anchor: pos(11),
        mode: ReviewPopoverMode::View,
    };
    assert_eq!(
        classify_review_gutter_marker(&pos(11), &multi_groups[&pos(11)], Some(&view_on_l11)),
        ReviewGutterMarkerKind::RangeMiddle
    );

    let compose_on_l11 = ActiveReviewPopover {
        anchor: pos(11),
        mode: ReviewPopoverMode::Compose,
    };
    assert_eq!(
        classify_review_gutter_marker(&pos(11), &multi_groups[&pos(11)], Some(&compose_on_l11)),
        ReviewGutterMarkerKind::Anchor {
            count: 1,
            continues_above: true,
            continues_below: true,
        }
    );

    let compose_on_empty = ActiveReviewPopover {
        anchor: pos(20),
        mode: ReviewPopoverMode::Compose,
    };
    assert_eq!(
        classify_review_gutter_marker(&pos(20), &[], Some(&compose_on_empty)),
        ReviewGutterMarkerKind::Anchor {
            count: 0,
            continues_above: false,
            continues_below: false,
        }
    );
}

#[test]
fn review_decorations_are_empty_at_rest_and_highlight_only_open_popover() {
    let colors = ThemeColor::default();
    let data = vec![
        make_annotation("a", 2, 4, ReviewSeverity::Major, false),
        make_annotation("b", 6, 6, ReviewSeverity::Blocker, false),
    ];

    // Resting state must not tint any code lines.
    assert!(build_review_decorations(&data, None, None, colors).is_empty());

    // View popover on L3 highlights only the comment(s) covering L3 (L2..=L4).
    let active_view = ActiveReviewPopover {
        anchor: DiffLinePosition::new("src/app.rs", DiffSide::Modified, 3),
        mode: ReviewPopoverMode::View,
    };
    let decos = build_review_decorations(&data, Some(&active_view), None, colors);
    assert_eq!(decos.len(), 1);
    assert_eq!(decos[0].range().start(), 2);
    assert_eq!(decos[0].range().end(), 4);
}

use super::*;

fn make_item(id: &str, line: usize, end_line: usize, resolved: bool) -> ReviewAnnotationData {
    ReviewAnnotationData {
        id: id.to_string(),
        path: "src/app.rs".to_string(),
        side: DiffSide::Modified,
        line,
        end_line,
        resolved,
        body: format!("Annotation {id}"),
        original_lines: Vec::new(),
    }
}

#[test]
fn gutter_markers_cover_every_line_and_aggregate_overlaps() {
    let data = vec![
        make_item("a", 2, 4, false),
        make_item("b", 3, 5, false),
        make_item("c", 3, 3, true),
    ];

    let (positions, groups) = build_diff_gutter_markers(&data, true, None);
    let lines: Vec<usize> = positions.iter().map(|p| p.line()).collect();
    assert_eq!(lines, vec![2, 3, 4, 5]);

    let l3 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 3);
    assert_eq!(groups[&l3].len(), 3);
    let l2 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 2);
    assert_eq!(groups[&l2].len(), 1);
    let l4 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 4);
    assert_eq!(groups[&l4].len(), 2);

    // When hidden and no popover is open, no markers are produced.
    let (hidden_positions, hidden_groups) = build_diff_gutter_markers(&data, false, None);
    assert!(hidden_positions.is_empty());
    assert!(hidden_groups.is_empty());

    // An open compose popover on an unannotated line adds a marker anchor there.
    let compose_anchor = ActiveDiffPopover {
        anchor: DiffLinePosition::new("src/app.rs", DiffSide::Modified, 6),
        mode: DiffPopoverMode::Compose,
    };
    let (compose_positions, compose_groups) =
        build_diff_gutter_markers(&data, false, Some(&compose_anchor));
    assert_eq!(compose_positions, vec![compose_anchor.anchor.clone()]);
    assert!(compose_groups[&compose_anchor.anchor].is_empty());
}

#[test]
fn gutter_marker_classification_centers_bubble_with_brackets() {
    let pos = |line: usize| DiffLinePosition::new("src/app.rs", DiffSide::Modified, line);

    // 1. Single-line annotation renders a standalone anchor.
    let single = vec![make_item("s", 5, 5, false)];
    let (_, single_groups) = build_diff_gutter_markers(&single, true, None);
    assert_eq!(
        classify_diff_gutter_marker(&pos(5), &single_groups[&pos(5)], None),
        DiffGutterMarkerKind::SingleAnchor { count: 1 }
    );

    // 2. Two-line annotation (L10..=L11): bubble centered on L10 with top cap, L11 closes bracket.
    let two = vec![make_item("t", 10, 11, false)];
    let (_, two_groups) = build_diff_gutter_markers(&two, true, None);
    assert_eq!(
        classify_diff_gutter_marker(&pos(10), &two_groups[&pos(10)], None),
        DiffGutterMarkerKind::BracketAnchor {
            count: 1,
            continues_above: false,
            continues_below: true,
            cap_top: true,
            cap_bottom: false,
        }
    );
    assert_eq!(
        classify_diff_gutter_marker(&pos(11), &two_groups[&pos(11)], None),
        DiffGutterMarkerKind::BracketBottom
    );

    // 3. Three-line annotation (L10..=L12): top on L10, bubble centered on L11, bottom on L12.
    let three = vec![make_item("m3", 10, 12, false)];
    let (_, three_groups) = build_diff_gutter_markers(&three, true, None);
    assert_eq!(
        classify_diff_gutter_marker(&pos(10), &three_groups[&pos(10)], None),
        DiffGutterMarkerKind::BracketTop
    );
    assert_eq!(
        classify_diff_gutter_marker(&pos(11), &three_groups[&pos(11)], None),
        DiffGutterMarkerKind::BracketAnchor {
            count: 1,
            continues_above: true,
            continues_below: true,
            cap_top: false,
            cap_bottom: false,
        }
    );
    assert_eq!(
        classify_diff_gutter_marker(&pos(12), &three_groups[&pos(12)], None),
        DiffGutterMarkerKind::BracketBottom
    );

    // 4. Five-line annotation (L10..=L14): top, middle, centered anchor on L12, middle, bottom.
    let five = vec![make_item("m5", 10, 14, false)];
    let (_, five_groups) = build_diff_gutter_markers(&five, true, None);
    assert_eq!(
        classify_diff_gutter_marker(&pos(10), &five_groups[&pos(10)], None),
        DiffGutterMarkerKind::BracketTop
    );
    assert_eq!(
        classify_diff_gutter_marker(&pos(11), &five_groups[&pos(11)], None),
        DiffGutterMarkerKind::BracketMiddle
    );
    assert_eq!(
        classify_diff_gutter_marker(&pos(12), &five_groups[&pos(12)], None),
        DiffGutterMarkerKind::BracketAnchor {
            count: 1,
            continues_above: true,
            continues_below: true,
            cap_top: false,
            cap_bottom: false,
        }
    );
    assert_eq!(
        classify_diff_gutter_marker(&pos(13), &five_groups[&pos(13)], None),
        DiffGutterMarkerKind::BracketMiddle
    );
    assert_eq!(
        classify_diff_gutter_marker(&pos(14), &five_groups[&pos(14)], None),
        DiffGutterMarkerKind::BracketBottom
    );

    // 5. Overlapping multi-line annotations (L10..=L15 and L12..=L14): midpoints L12 & L13.
    //    L12 also starts annotation `b`, so `cap_top` is true.
    let overlap = vec![make_item("a", 10, 15, false), make_item("b", 12, 14, false)];
    let (_, overlap_groups) = build_diff_gutter_markers(&overlap, true, None);
    assert_eq!(
        classify_diff_gutter_marker(&pos(12), &overlap_groups[&pos(12)], None),
        DiffGutterMarkerKind::BracketAnchor {
            count: 1,
            continues_above: true,
            continues_below: true,
            cap_top: true,
            cap_bottom: false,
        }
    );
    assert_eq!(
        classify_diff_gutter_marker(&pos(13), &overlap_groups[&pos(13)], None),
        DiffGutterMarkerKind::BracketAnchor {
            count: 1,
            continues_above: true,
            continues_below: true,
            cap_top: false,
            cap_bottom: false,
        }
    );

    // 6. View popover keeps middle line as BracketMiddle; Compose promotes it to BracketAnchor.
    let view_on_l11 = ActiveDiffPopover {
        anchor: pos(11),
        mode: DiffPopoverMode::View,
    };
    assert_eq!(
        classify_diff_gutter_marker(&pos(11), &five_groups[&pos(11)], Some(&view_on_l11)),
        DiffGutterMarkerKind::BracketMiddle
    );

    let compose_on_l11 = ActiveDiffPopover {
        anchor: pos(11),
        mode: DiffPopoverMode::Compose,
    };
    assert_eq!(
        classify_diff_gutter_marker(&pos(11), &five_groups[&pos(11)], Some(&compose_on_l11)),
        DiffGutterMarkerKind::BracketAnchor {
            count: 1,
            continues_above: true,
            continues_below: true,
            cap_top: false,
            cap_bottom: false,
        }
    );

    let compose_on_empty = ActiveDiffPopover {
        anchor: pos(20),
        mode: DiffPopoverMode::Compose,
    };
    assert_eq!(
        classify_diff_gutter_marker(&pos(20), &[], Some(&compose_on_empty)),
        DiffGutterMarkerKind::SingleAnchor { count: 0 }
    );
}

#[test]
fn decorations_are_empty_at_rest_and_highlight_only_open_popover() {
    let colors = ThemeColor::default();
    let data = vec![make_item("a", 2, 4, false), make_item("b", 6, 6, false)];

    assert!(build_diff_decorations(&data, None, None, None, None, colors).is_empty());

    let active_view = ActiveDiffPopover {
        anchor: DiffLinePosition::new("src/app.rs", DiffSide::Modified, 3),
        mode: DiffPopoverMode::View,
    };
    let decos = build_diff_decorations(&data, Some(&active_view), None, None, None, colors);
    assert_eq!(decos.len(), 1);
    assert_eq!(decos[0].range().start_line(), 2);
    assert_eq!(decos[0].range().end_line(), 4);
}

#[test]
fn popover_header_label_formats_shared_range_or_clicked_line() {
    let pos_l3 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 3);
    assert_eq!(
        diff_popover_header_label(&pos_l3, &[make_item("a", 2, 5, false)]),
        "L2–L5"
    );
    assert_eq!(
        diff_popover_header_label(
            &pos_l3,
            &[make_item("a", 2, 5, false), make_item("b", 2, 5, true)]
        ),
        "L2–L5"
    );
    assert_eq!(
        diff_popover_header_label(
            &pos_l3,
            &[make_item("a", 2, 5, false), make_item("b", 3, 4, false)]
        ),
        "L3"
    );
}

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::ThemeColor;
use gpui_kit::component::diff::{
    DiffDecoration, DiffGutterMarker, DiffLinePosition, DiffLineRange, DiffSide,
};
use gpui_kit::{AnyElement, App, ElementId, Hsla, Pixels};

/// Mode of an inline diff gutter popover anchored to a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffPopoverMode {
    View,
    Compose,
}

/// Active inline diff gutter popover state (anchor line + mode).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveDiffPopover {
    pub anchor: DiffLinePosition,
    pub mode: DiffPopoverMode,
}

/// A generic line or range annotation projected onto a Diff or Blame surface.
///
/// Plugin-specific metadata (e.g. code review severity/category or Forge PR
/// thread state) stays inside the owning plugin's renderer context.
#[derive(Clone, Debug, PartialEq)]
pub struct DiffAnnotationItem {
    pub id: String,
    pub path: String,
    pub side: DiffSide,
    pub line: usize,
    pub end_line: usize,
    pub accent: Option<Hsla>,
    pub resolved: bool,
    pub body: String,
}

/// Structural role of a gutter marker cell within single- or multi-line spans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffGutterMarkerKind {
    Anchor {
        count: usize,
        continues_above: bool,
        continues_below: bool,
    },
    RangeMiddle,
    RangeEnd,
}

/// Renderer callback interface provided by a plugin (e.g. Code Review or PR
/// inline comments) to paint gutter markers and inline popovers inside the
/// shared Diff and Blame viewers.
pub trait DiffOverlayRenderer {
    fn render_gutter_popover(
        &self,
        pos: &DiffLinePosition,
        annotations: &[DiffAnnotationItem],
        layer: &Rc<DiffAnnotationLayer>,
        row_height: Pixels,
        colors: ThemeColor,
        cx: &App,
    ) -> AnyElement;
}

/// Generic annotation overlay layer consumed by `githunk-ui`'s Diff and Blame
/// viewers without depending on any specific plugin crate.
#[derive(Clone)]
pub struct DiffAnnotationLayer {
    pub renderer: Rc<dyn DiffOverlayRenderer>,
    pub annotations: Vec<DiffAnnotationItem>,
    pub annotations_visible: bool,
    pub active_popover: Option<ActiveDiffPopover>,
    pub pending_range: Option<DiffLineRange>,
    pub pending_accent: Option<Hsla>,
    pub editing_annotation_id: Option<String>,
}

/// Formats a normalized 1-based line or inclusive line range label (`L3` or `L2–L5`).
pub fn format_diff_line_range_label(start: usize, end: usize) -> String {
    let lo = start.min(end).max(1);
    let hi = start.max(end).max(lo);
    if hi > lo {
        format!("L{lo}–L{hi}")
    } else {
        format!("L{lo}")
    }
}

/// Builds line-range background decorations for the currently open popover only.
///
/// Resting state returns an empty vector so unhovered code stays visually quiet.
pub fn build_diff_decorations(
    data: &[DiffAnnotationItem],
    active_popover: Option<&ActiveDiffPopover>,
    pending_range: Option<&DiffLineRange>,
    pending_accent: Option<Hsla>,
    editing_annotation_id: Option<&str>,
    colors: ThemeColor,
) -> Vec<DiffDecoration> {
    let Some(active) = active_popover else {
        return Vec::new();
    };
    if active.mode == DiffPopoverMode::Compose {
        if let Some(edit_id) = editing_annotation_id {
            let ranges: Vec<DiffDecoration> = data
                .iter()
                .filter(|item| item.id == edit_id)
                .map(|item| {
                    let start = item.line.min(item.end_line).max(1);
                    let end = item.line.max(item.end_line).max(start);
                    let accent = if item.resolved {
                        colors.muted_foreground
                    } else {
                        pending_accent.or(item.accent).unwrap_or(colors.info)
                    };
                    DiffDecoration::new(DiffLineRange::new(
                        item.path.clone(),
                        item.side,
                        start,
                        end,
                    ))
                    .with_background(accent.opacity(0.14))
                })
                .collect();
            if !ranges.is_empty() {
                return ranges;
            }
        }
        return pending_range
            .cloned()
            .map(|range| {
                let accent = pending_accent.unwrap_or(colors.info);
                DiffDecoration::new(range).with_background(accent.opacity(0.14))
            })
            .into_iter()
            .collect();
    }
    let anchor = &active.anchor;
    data.iter()
        .filter(|item| {
            let start = item.line.min(item.end_line).max(1);
            let end = item.line.max(item.end_line).max(start);
            item.path == anchor.path().as_str()
                && item.side == anchor.side()
                && anchor.line() >= start
                && anchor.line() <= end
        })
        .map(|item| {
            let start = item.line.min(item.end_line).max(1);
            let end = item.line.max(item.end_line).max(start);
            let accent = if item.resolved {
                colors.muted_foreground
            } else {
                item.accent.unwrap_or(colors.info)
            };
            DiffDecoration::new(DiffLineRange::new(item.path.clone(), item.side, start, end))
                .with_background(accent.opacity(0.14))
        })
        .collect()
}

/// Projects annotations onto sorted per-line gutter markers and lookup groups.
pub fn build_diff_gutter_markers(
    data: &[DiffAnnotationItem],
    annotations_visible: bool,
    active_popover: Option<&ActiveDiffPopover>,
) -> (
    Vec<DiffGutterMarker>,
    HashMap<DiffLinePosition, Vec<DiffAnnotationItem>>,
) {
    let mut groups: HashMap<DiffLinePosition, Vec<DiffAnnotationItem>> = HashMap::new();
    if annotations_visible {
        for item in data {
            let start = item.line.min(item.end_line).max(1);
            let end = item.line.max(item.end_line).max(start);
            for line in start..=end {
                let pos = DiffLinePosition::new(item.path.clone(), item.side, line);
                groups.entry(pos).or_default().push(item.clone());
            }
        }
    }
    if let Some(active) = active_popover {
        groups.entry(active.anchor.clone()).or_default();
    }
    let mut keys: Vec<DiffLinePosition> = groups.keys().cloned().collect();
    keys.sort_by(|a, b| {
        let side_rank = |side: DiffSide| match side {
            DiffSide::Original => 0u8,
            DiffSide::Modified => 1u8,
        };
        a.path()
            .as_str()
            .cmp(b.path().as_str())
            .then_with(|| side_rank(a.side()).cmp(&side_rank(b.side())))
            .then_with(|| a.line().cmp(&b.line()))
    });
    let markers = keys
        .into_iter()
        .map(|pos| {
            let count = groups.get(&pos).map(Vec::len).unwrap_or(0);
            let side_tag = match pos.side() {
                DiffSide::Original => "orig",
                DiffSide::Modified => "mod",
            };
            let id = ElementId::Name(
                format!("diff-gutter-marker:{}:{side_tag}:{}", pos.path(), pos.line()).into(),
            );
            let label = if count > 0 {
                format!("L{} ({count})", pos.line())
            } else {
                format!("L{}", pos.line())
            };
            DiffGutterMarker::new(id, pos).with_label(label)
        })
        .collect();
    (markers, groups)
}

/// Classifies a gutter marker cell as an anchor, middle continuation, or range end.
pub fn classify_diff_gutter_marker(
    pos: &DiffLinePosition,
    annotations: &[DiffAnnotationItem],
    active_popover: Option<&ActiveDiffPopover>,
) -> DiffGutterMarkerKind {
    let line = pos.line();
    let continues_above = annotations
        .iter()
        .any(|c| c.line.min(c.end_line).max(1) < line);
    let continues_below = annotations.iter().any(|c| {
        let start = c.line.min(c.end_line).max(1);
        let end = c.line.max(c.end_line).max(start);
        end > line
    });
    let is_compose_anchor = annotations.is_empty()
        || active_popover
            .is_some_and(|active| &active.anchor == pos && active.mode == DiffPopoverMode::Compose);
    let has_starting_annotation = annotations
        .iter()
        .any(|c| c.line.min(c.end_line).max(1) == line);

    if is_compose_anchor || has_starting_annotation {
        DiffGutterMarkerKind::Anchor {
            count: annotations.len(),
            continues_above,
            continues_below,
        }
    } else if continues_below {
        DiffGutterMarkerKind::RangeMiddle
    } else {
        DiffGutterMarkerKind::RangeEnd
    }
}

/// Formats the header line label for a view popover (shared range or anchor line).
pub fn diff_popover_header_label(
    pos: &DiffLinePosition,
    annotations: &[DiffAnnotationItem],
) -> String {
    if let Some(first) = annotations.first() {
        let first_lo = first.line.min(first.end_line).max(1);
        let first_hi = first.line.max(first.end_line).max(first_lo);
        let all_same_range = annotations.iter().all(|item| {
            let lo = item.line.min(item.end_line).max(1);
            let hi = item.line.max(item.end_line).max(lo);
            lo == first_lo && hi == first_hi
        });
        if all_same_range {
            return format_diff_line_range_label(first_lo, first_hi);
        }
    }
    format!("L{}", pos.line())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_item(id: &str, line: usize, end_line: usize, resolved: bool) -> DiffAnnotationItem {
        DiffAnnotationItem {
            id: id.to_string(),
            path: "src/app.rs".to_string(),
            side: DiffSide::Modified,
            line,
            end_line,
            accent: None,
            resolved,
            body: format!("Annotation {id}"),
        }
    }

    #[test]
    fn gutter_markers_cover_every_line_and_aggregate_overlaps() {
        let data = vec![
            make_item("a", 2, 4, false),
            make_item("b", 3, 5, false),
            make_item("c", 3, 3, true),
        ];

        let (markers, groups) = build_diff_gutter_markers(&data, true, None);
        let lines: Vec<usize> = markers.iter().map(|m| m.position().line()).collect();
        assert_eq!(lines, vec![2, 3, 4, 5]);

        let l3 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 3);
        assert_eq!(groups[&l3].len(), 3);
        let l2 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 2);
        assert_eq!(groups[&l2].len(), 1);
        let l4 = DiffLinePosition::new("src/app.rs", DiffSide::Modified, 4);
        assert_eq!(groups[&l4].len(), 2);

        // When hidden and no popover is open, no markers are produced.
        let (hidden_markers, hidden_groups) = build_diff_gutter_markers(&data, false, None);
        assert!(hidden_markers.is_empty());
        assert!(hidden_groups.is_empty());

        // An open compose popover on an unannotated line adds a marker anchor there.
        let compose_anchor = ActiveDiffPopover {
            anchor: DiffLinePosition::new("src/app.rs", DiffSide::Modified, 6),
            mode: DiffPopoverMode::Compose,
        };
        let (compose_markers, compose_groups) =
            build_diff_gutter_markers(&data, false, Some(&compose_anchor));
        assert_eq!(compose_markers.len(), 1);
        assert_eq!(compose_markers[0].position(), &compose_anchor.anchor);
        assert!(compose_groups[&compose_anchor.anchor].is_empty());
    }

    #[test]
    fn gutter_marker_classification_anchors_start_lines_and_connects_continuations() {
        let pos = |line: usize| DiffLinePosition::new("src/app.rs", DiffSide::Modified, line);

        // 1. Single-line annotation renders a standalone anchor without vertical stems.
        let single = vec![make_item("s", 5, 5, false)];
        let (_, single_groups) = build_diff_gutter_markers(&single, true, None);
        assert_eq!(
            classify_diff_gutter_marker(&pos(5), &single_groups[&pos(5)], None),
            DiffGutterMarkerKind::Anchor {
                count: 1,
                continues_above: false,
                continues_below: false,
            }
        );

        // 2. Multi-line annotation (L10..=L13): anchor on L10, middle on L11-L12, end on L13.
        let multi = vec![make_item("m", 10, 13, false)];
        let (_, multi_groups) = build_diff_gutter_markers(&multi, true, None);
        assert_eq!(
            classify_diff_gutter_marker(&pos(10), &multi_groups[&pos(10)], None),
            DiffGutterMarkerKind::Anchor {
                count: 1,
                continues_above: false,
                continues_below: true,
            }
        );
        assert_eq!(
            classify_diff_gutter_marker(&pos(11), &multi_groups[&pos(11)], None),
            DiffGutterMarkerKind::RangeMiddle
        );
        assert_eq!(
            classify_diff_gutter_marker(&pos(12), &multi_groups[&pos(12)], None),
            DiffGutterMarkerKind::RangeMiddle
        );
        assert_eq!(
            classify_diff_gutter_marker(&pos(13), &multi_groups[&pos(13)], None),
            DiffGutterMarkerKind::RangeEnd
        );

        // 3. Overlapping multi-line annotations (L10..=L15 and L12..=L14).
        let overlap = vec![
            make_item("a", 10, 15, false),
            make_item("b", 12, 14, false),
        ];
        let (_, overlap_groups) = build_diff_gutter_markers(&overlap, true, None);
        assert_eq!(
            classify_diff_gutter_marker(&pos(10), &overlap_groups[&pos(10)], None),
            DiffGutterMarkerKind::Anchor {
                count: 1,
                continues_above: false,
                continues_below: true,
            }
        );
        assert_eq!(
            classify_diff_gutter_marker(&pos(11), &overlap_groups[&pos(11)], None),
            DiffGutterMarkerKind::RangeMiddle
        );
        assert_eq!(
            classify_diff_gutter_marker(&pos(12), &overlap_groups[&pos(12)], None),
            DiffGutterMarkerKind::Anchor {
                count: 2,
                continues_above: true,
                continues_below: true,
            }
        );
        assert_eq!(
            classify_diff_gutter_marker(&pos(13), &overlap_groups[&pos(13)], None),
            DiffGutterMarkerKind::RangeMiddle
        );
        assert_eq!(
            classify_diff_gutter_marker(&pos(14), &overlap_groups[&pos(14)], None),
            DiffGutterMarkerKind::RangeMiddle
        );
        assert_eq!(
            classify_diff_gutter_marker(&pos(15), &overlap_groups[&pos(15)], None),
            DiffGutterMarkerKind::RangeEnd
        );

        // 4. View popover keeps continuation as RangeMiddle; Compose promotes it to Anchor.
        let view_on_l11 = ActiveDiffPopover {
            anchor: pos(11),
            mode: DiffPopoverMode::View,
        };
        assert_eq!(
            classify_diff_gutter_marker(&pos(11), &multi_groups[&pos(11)], Some(&view_on_l11)),
            DiffGutterMarkerKind::RangeMiddle
        );

        let compose_on_l11 = ActiveDiffPopover {
            anchor: pos(11),
            mode: DiffPopoverMode::Compose,
        };
        assert_eq!(
            classify_diff_gutter_marker(&pos(11), &multi_groups[&pos(11)], Some(&compose_on_l11)),
            DiffGutterMarkerKind::Anchor {
                count: 1,
                continues_above: true,
                continues_below: true,
            }
        );

        let compose_on_empty = ActiveDiffPopover {
            anchor: pos(20),
            mode: DiffPopoverMode::Compose,
        };
        assert_eq!(
            classify_diff_gutter_marker(&pos(20), &[], Some(&compose_on_empty)),
            DiffGutterMarkerKind::Anchor {
                count: 0,
                continues_above: false,
                continues_below: false,
            }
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
        assert_eq!(decos[0].range().start(), 2);
        assert_eq!(decos[0].range().end(), 4);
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
}

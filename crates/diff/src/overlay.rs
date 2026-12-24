use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

use crate::line_render::GutterAddCommentCallback;
use crate::types::{DiffInlineSlotAnchor, DiffLinePosition, DiffLineRange, DiffSide};
use gpui_kit::{
    AnyElement, App, Hsla, IntoElement as _, ParentElement as _, Pixels, SharedString, Styled as _,
    Window, div,
};

/// Single-line byte-range highlight (e.g. search matches) with optional fill color.
#[derive(Clone, Debug, PartialEq)]
pub struct DiffSpanHighlight {
    position: DiffLinePosition,
    span: Range<usize>,
    background: Option<Hsla>,
    underline: bool,
    is_active: bool,
}

impl DiffSpanHighlight {
    pub fn new(position: DiffLinePosition, span: Range<usize>) -> Self {
        Self {
            position,
            span,
            background: None,
            underline: false,
            is_active: false,
        }
    }

    pub fn with_background(mut self, color: Hsla) -> Self {
        self.background = Some(color);
        self
    }

    pub fn with_underline(mut self) -> Self {
        self.underline = true;
        self
    }

    pub fn active(mut self, active: bool) -> Self {
        self.is_active = active;
        self
    }

    pub fn position(&self) -> &DiffLinePosition {
        &self.position
    }

    pub fn span(&self) -> &Range<usize> {
        &self.span
    }

    pub fn background(&self) -> Option<Hsla> {
        self.background
    }

    pub fn has_underline(&self) -> bool {
        self.underline
    }

    pub fn is_active(&self) -> bool {
        self.is_active
    }
}

/// Line-range decoration painted in a diff or blame view.
#[derive(Clone, Debug, PartialEq)]
pub struct DiffDecoration {
    range: DiffLineRange,
    background: Option<Hsla>,
    border: Option<Hsla>,
}

impl DiffDecoration {
    pub fn new(range: DiffLineRange) -> Self {
        Self {
            range,
            background: None,
            border: None,
        }
    }

    pub fn with_background(mut self, color: Hsla) -> Self {
        self.background = Some(color);
        self
    }

    pub fn with_border(mut self, color: Hsla) -> Self {
        self.border = Some(color);
        self
    }

    pub fn range(&self) -> &DiffLineRange {
        &self.range
    }

    pub fn background(&self) -> Option<Hsla> {
        self.background
    }

    pub fn border(&self) -> Option<Hsla> {
        self.border
    }
}

/// Callback invoked by the Diff and Blame viewers to render a gutter marker
/// cell (and any attached inline popover) at `pos`.
///
/// Implementations read theme colors directly from `cx.theme()` instead of
/// receiving them as an extra parameter.
pub type GutterMarkerRenderFn = Rc<dyn Fn(&DiffLinePosition, Pixels, &App) -> Option<AnyElement>>;

/// Callback invoked by the Diff viewer to render a variable-height inline widget
/// anchored at `anchor` (e.g. review comment thread, suggestion diff, composer).
pub type InlineWidgetRenderFn =
    Rc<dyn Fn(&DiffInlineSlotAnchor, &mut Window, &mut App) -> Option<AnyElement>>;

/// Callback invoked by the Diff viewer to render trailing actions inside a file
/// header row for `path` (e.g. Viewed checkbox, file-level comment button).
pub type FileHeaderActionRenderFn = Rc<dyn Fn(&str, &mut Window, &mut App) -> Option<AnyElement>>;

/// Callback invoked by the Diff viewer to render a custom gutter lane cell.
pub type GutterLaneRenderFn =
    Rc<dyn Fn(&DiffLinePosition, Pixels, &mut Window, &mut App) -> Option<AnyElement>>;

/// Callback invoked by the Diff viewer to render inline trailing content after
/// the active cursor line's code text (e.g. GitLens-style inline blame).
pub type LineTrailingRenderFn =
    Rc<dyn Fn(&DiffLinePosition, Pixels, &mut Window, &mut App) -> Option<AnyElement>>;

/// Extensible leading gutter column contributed by a plugin (e.g. Blame,
/// coverage indicators, or hover comment `+` lane).
#[derive(Clone)]
pub struct DiffGutterLane {
    pub id: SharedString,
    pub width: Pixels,
    pub render_cell: GutterLaneRenderFn,
}

fn noop_gutter_marker_renderer() -> GutterMarkerRenderFn {
    Rc::new(|_, _, _| None)
}

/// Generic diff/blame overlay layer consumed by `githunk-ui`'s Diff and Blame
/// viewers without depending on any specific plugin crate.
#[derive(Clone)]
pub struct DiffOverlayLayer {
    pub marker_positions: Vec<DiffLinePosition>,
    pub decorations: Vec<DiffDecoration>,
    pub render_gutter_marker: GutterMarkerRenderFn,
    pub inline_anchors: Vec<DiffInlineSlotAnchor>,
    pub render_inline_widget: Option<InlineWidgetRenderFn>,
    pub render_file_header_action: Option<FileHeaderActionRenderFn>,
    pub gutter_lanes: Vec<DiffGutterLane>,
    pub on_gutter_add_comment: Option<GutterAddCommentCallback>,
    pub render_line_trailing: Option<LineTrailingRenderFn>,
}

impl DiffOverlayLayer {
    /// Creates an empty overlay layer with no contributions.
    pub fn empty() -> Self {
        Self {
            marker_positions: Vec::new(),
            decorations: Vec::new(),
            render_gutter_marker: noop_gutter_marker_renderer(),
            inline_anchors: Vec::new(),
            render_inline_widget: None,
            render_file_header_action: None,
            gutter_lanes: Vec::new(),
            on_gutter_add_comment: None,
            render_line_trailing: None,
        }
    }

    /// Creates a marker/decoration-only overlay layer.
    pub fn new_markers(
        marker_positions: Vec<DiffLinePosition>,
        decorations: Vec<DiffDecoration>,
        render_gutter_marker: GutterMarkerRenderFn,
    ) -> Self {
        Self {
            marker_positions,
            decorations,
            render_gutter_marker,
            inline_anchors: Vec::new(),
            render_inline_widget: None,
            render_file_header_action: None,
            gutter_lanes: Vec::new(),
            on_gutter_add_comment: None,
            render_line_trailing: None,
        }
    }

    pub fn with_inline_widgets(
        mut self,
        anchors: Vec<DiffInlineSlotAnchor>,
        renderer: InlineWidgetRenderFn,
    ) -> Self {
        self.inline_anchors = anchors;
        self.render_inline_widget = Some(renderer);
        self
    }

    pub fn with_file_header_action(mut self, renderer: FileHeaderActionRenderFn) -> Self {
        self.render_file_header_action = Some(renderer);
        self
    }

    pub fn with_gutter_lane(mut self, lane: DiffGutterLane) -> Self {
        self.gutter_lanes.push(lane);
        self
    }

    pub fn with_gutter_add_comment(mut self, callback: GutterAddCommentCallback) -> Self {
        self.on_gutter_add_comment = Some(callback);
        self
    }

    pub fn with_line_trailing(mut self, renderer: LineTrailingRenderFn) -> Self {
        self.render_line_trailing = Some(renderer);
        self
    }

    /// Returns `true` when this layer contributes no markers, decorations,
    /// inline widgets, file-header actions, gutter lanes, trailing renderers,
    /// or gutter add handler.
    pub fn is_empty(&self) -> bool {
        self.marker_positions.is_empty()
            && self.decorations.is_empty()
            && self.inline_anchors.is_empty()
            && self.render_file_header_action.is_none()
            && self.gutter_lanes.is_empty()
            && self.on_gutter_add_comment.is_none()
            && self.render_line_trailing.is_none()
    }

    /// Merges multiple plugin overlay layers into a single composite layer.
    ///
    /// Returns `None` when `layers` is empty, returns the single layer
    /// unchanged when `layers.len() == 1` (preserving active-plugin lane
    /// reservation even when zero markers are currently present), and otherwise
    /// deduplicates/sorts positions and anchors, concatenates decorations,
    /// chains marker and inline widget callbacks (first `Some` wins), composes
    /// file-header actions horizontally, and deduplicates gutter lanes by `id`.
    pub fn merge(mut layers: Vec<DiffOverlayLayer>) -> Option<DiffOverlayLayer> {
        match layers.len() {
            0 => None,
            1 => layers.pop(),
            _ => {
                let mut seen_markers = HashSet::new();
                let mut marker_positions = Vec::new();
                let mut decorations = Vec::new();
                let mut marker_renderers = Vec::with_capacity(layers.len());
                let mut seen_inline_ids = HashSet::new();
                let mut inline_anchors = Vec::new();
                let mut inline_renderers = Vec::new();
                let mut header_renderers = Vec::new();
                let mut seen_lane_ids = HashSet::new();
                let mut gutter_lanes = Vec::new();
                let mut on_gutter_add_comment = None;
                let mut trailing_renderers = Vec::new();

                for layer in layers {
                    for pos in layer.marker_positions {
                        if seen_markers.insert(pos.clone()) {
                            marker_positions.push(pos);
                        }
                    }
                    decorations.extend(layer.decorations);
                    marker_renderers.push(layer.render_gutter_marker);

                    for anchor in layer.inline_anchors {
                        if seen_inline_ids.insert(anchor.id().to_owned()) {
                            inline_anchors.push(anchor);
                        }
                    }
                    if let Some(renderer) = layer.render_inline_widget {
                        inline_renderers.push(renderer);
                    }
                    if let Some(renderer) = layer.render_file_header_action {
                        header_renderers.push(renderer);
                    }
                    for lane in layer.gutter_lanes {
                        if seen_lane_ids.insert(lane.id.clone()) {
                            gutter_lanes.push(lane);
                        }
                    }
                    if on_gutter_add_comment.is_none() {
                        on_gutter_add_comment = layer.on_gutter_add_comment;
                    }
                    if let Some(renderer) = layer.render_line_trailing {
                        trailing_renderers.push(renderer);
                    }
                }

                marker_positions.sort_by(|a, b| {
                    let side_rank = |side: DiffSide| match side {
                        DiffSide::Original => 0u8,
                        DiffSide::Modified => 1u8,
                    };
                    a.path()
                        .cmp(b.path())
                        .then_with(|| side_rank(a.side()).cmp(&side_rank(b.side())))
                        .then_with(|| a.line().cmp(&b.line()))
                });
                inline_anchors.sort();

                let render_gutter_marker: GutterMarkerRenderFn =
                    Rc::new(move |pos, row_height, cx| {
                        for renderer in &marker_renderers {
                            if let Some(el) = renderer(pos, row_height, cx) {
                                return Some(el);
                            }
                        }
                        None
                    });

                let render_inline_widget: Option<InlineWidgetRenderFn> =
                    (!inline_renderers.is_empty()).then(|| -> InlineWidgetRenderFn {
                        Rc::new(move |anchor, window, cx| {
                            for renderer in &inline_renderers {
                                if let Some(el) = renderer(anchor, window, cx) {
                                    return Some(el);
                                }
                            }
                            None
                        })
                    });

                let render_file_header_action: Option<FileHeaderActionRenderFn> =
                    (!header_renderers.is_empty()).then(|| -> FileHeaderActionRenderFn {
                        Rc::new(move |path, window, cx| {
                            let mut elements = Vec::new();
                            for renderer in &header_renderers {
                                if let Some(el) = renderer(path, window, cx) {
                                    elements.push(el);
                                }
                            }
                            if elements.is_empty() {
                                None
                            } else {
                                Some(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .children(elements)
                                        .into_any_element(),
                                )
                            }
                        })
                    });

                let render_line_trailing: Option<LineTrailingRenderFn> =
                    (!trailing_renderers.is_empty()).then(|| -> LineTrailingRenderFn {
                        Rc::new(move |pos, row_height, window, cx| {
                            for renderer in &trailing_renderers {
                                if let Some(el) = renderer(pos, row_height, window, cx) {
                                    return Some(el);
                                }
                            }
                            None
                        })
                    });

                Some(DiffOverlayLayer {
                    marker_positions,
                    decorations,
                    render_gutter_marker,
                    inline_anchors,
                    render_inline_widget,
                    render_file_header_action,
                    gutter_lanes,
                    on_gutter_add_comment,
                    render_line_trailing,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::px;

    fn noop_renderer() -> GutterMarkerRenderFn {
        noop_gutter_marker_renderer()
    }

    #[test]
    fn merge_handles_empty_single_and_multiple_layers() {
        assert!(DiffOverlayLayer::merge(Vec::new()).is_none());
        assert!(DiffOverlayLayer::empty().is_empty());
        assert!(DiffOverlayLayer::merge(vec![DiffOverlayLayer::empty()]).is_some());

        let pos2 = DiffLinePosition::new("src/a.rs", DiffSide::Modified, 2);
        let pos5 = DiffLinePosition::new("src/a.rs", DiffSide::Modified, 5);
        let pos1_orig = DiffLinePosition::new("src/a.rs", DiffSide::Original, 1);

        let single = DiffOverlayLayer::new_markers(vec![pos2.clone()], Vec::new(), noop_renderer());
        let merged_single = DiffOverlayLayer::merge(vec![single]).expect("single layer");
        assert_eq!(merged_single.marker_positions, vec![pos2.clone()]);

        let layer_a = DiffOverlayLayer::new_markers(
            vec![pos5.clone(), pos2.clone()],
            vec![DiffDecoration::new(DiffLineRange::new(
                "src/a.rs",
                DiffSide::Modified,
                2,
                3,
            ))],
            noop_renderer(),
        )
        .with_gutter_add_comment(Rc::new(|_, _, _| {}))
        .with_inline_widgets(
            vec![
                DiffInlineSlotAnchor::line("w-2", pos5.clone()).with_order(2),
                DiffInlineSlotAnchor::file_top("w-top", "src/a.rs"),
            ],
            Rc::new(|_, _, _| None),
        )
        .with_gutter_lane(DiffGutterLane {
            id: "blame".into(),
            width: px(120.0),
            render_cell: Rc::new(|_, _, _, _| None),
        });
        let layer_b = DiffOverlayLayer::new_markers(
            vec![pos2.clone(), pos1_orig.clone()],
            vec![DiffDecoration::new(DiffLineRange::new(
                "src/a.rs",
                DiffSide::Original,
                1,
                1,
            ))],
            noop_renderer(),
        )
        .with_inline_widgets(
            vec![
                DiffInlineSlotAnchor::line("w-2", pos2.clone()),
                DiffInlineSlotAnchor::line("w-1", pos2.clone()).with_order(1),
            ],
            Rc::new(|_, _, _| None),
        )
        .with_gutter_lane(DiffGutterLane {
            id: "blame".into(),
            width: px(80.0),
            render_cell: Rc::new(|_, _, _, _| None),
        })
        .with_gutter_lane(DiffGutterLane {
            id: "review".into(),
            width: px(24.0),
            render_cell: Rc::new(|_, _, _, _| None),
        });

        let merged = DiffOverlayLayer::merge(vec![layer_a, layer_b]).expect("merged layer");
        assert_eq!(merged.marker_positions, vec![pos1_orig, pos2, pos5]);
        assert_eq!(merged.decorations.len(), 2);
        let anchor_ids: Vec<&str> = merged
            .inline_anchors
            .iter()
            .map(DiffInlineSlotAnchor::id)
            .collect();
        assert_eq!(anchor_ids, vec!["w-top", "w-1", "w-2"]);
        let lane_ids: Vec<&str> = merged.gutter_lanes.iter().map(|l| l.id.as_ref()).collect();
        assert_eq!(lane_ids, vec!["blame", "review"]);
        assert_eq!(merged.gutter_lanes[0].width, px(120.0));
        assert!(merged.on_gutter_add_comment.is_some());
    }

    #[gpui_kit::test]
    fn merge_dispatches_inline_widgets_first_some_wins(cx: &mut gpui_kit::TestAppContext) {
        let pos = DiffLinePosition::new("src/a.rs", DiffSide::Modified, 3);
        let a_anchor = DiffInlineSlotAnchor::line("a", pos.clone());
        let b_anchor = DiffInlineSlotAnchor::line("b", pos);

        let calls = Rc::new(std::cell::RefCell::new(Vec::new()));
        let calls_a = Rc::clone(&calls);
        let calls_b = Rc::clone(&calls);

        let layer_a = DiffOverlayLayer::empty().with_inline_widgets(
            vec![a_anchor.clone()],
            Rc::new(move |anchor, _, _| {
                calls_a.borrow_mut().push(format!("a:{}", anchor.id()));
                (anchor.id() == "a").then(|| div().into_any_element())
            }),
        );
        let layer_b = DiffOverlayLayer::empty().with_inline_widgets(
            vec![b_anchor.clone()],
            Rc::new(move |anchor, _, _| {
                calls_b.borrow_mut().push(format!("b:{}", anchor.id()));
                (anchor.id() == "b").then(|| div().into_any_element())
            }),
        );

        let merged = DiffOverlayLayer::merge(vec![layer_a, layer_b]).expect("merged");
        let renderer = merged.render_inline_widget.expect("inline renderer");
        let window = cx.add_empty_window();
        window.update(|window, cx| {
            assert!(renderer(&a_anchor, window, cx).is_some());
            assert!(renderer(&b_anchor, window, cx).is_some());
        });
        assert_eq!(&*calls.borrow(), &["a:a", "a:b", "b:b"]);
    }
}

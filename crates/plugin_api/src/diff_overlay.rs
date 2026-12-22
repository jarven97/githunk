use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::component::diff::{DiffDecoration, DiffLinePosition, DiffSide};
use gpui_kit::{AnyElement, App, Pixels};

/// Callback invoked by the Diff and Blame viewers to render a gutter marker
/// cell (and any attached inline popover) at `pos`.
///
/// Implementations read theme colors directly from `cx.theme()` instead of
/// receiving them as an extra parameter.
pub type GutterMarkerRenderFn = Rc<dyn Fn(&DiffLinePosition, Pixels, &App) -> Option<AnyElement>>;

/// Generic diff/blame overlay layer consumed by `githunk-ui`'s Diff and Blame
/// viewers without depending on any specific plugin crate.
#[derive(Clone)]
pub struct DiffOverlayLayer {
    pub marker_positions: Vec<DiffLinePosition>,
    pub decorations: Vec<DiffDecoration>,
    pub render_gutter_marker: GutterMarkerRenderFn,
}

impl DiffOverlayLayer {
    /// Returns `true` when this layer contributes neither gutter markers nor
    /// line-range decorations.
    pub fn is_empty(&self) -> bool {
        self.marker_positions.is_empty() && self.decorations.is_empty()
    }

    /// Merges multiple plugin overlay layers into a single composite layer.
    ///
    /// Returns `None` when `layers` is empty, returns the single layer
    /// unchanged when `layers.len() == 1`, and otherwise deduplicates/sorts
    /// `marker_positions`, concatenates `decorations`, and chains
    /// `render_gutter_marker` callbacks (first `Some` wins).
    pub fn merge(mut layers: Vec<DiffOverlayLayer>) -> Option<DiffOverlayLayer> {
        match layers.len() {
            0 => None,
            1 => layers.pop(),
            _ => {
                let mut seen = HashSet::new();
                let mut marker_positions = Vec::new();
                let mut decorations = Vec::new();
                let mut renderers = Vec::with_capacity(layers.len());
                for layer in layers {
                    for pos in layer.marker_positions {
                        if seen.insert(pos.clone()) {
                            marker_positions.push(pos);
                        }
                    }
                    decorations.extend(layer.decorations);
                    renderers.push(layer.render_gutter_marker);
                }
                marker_positions.sort_by(|a, b| {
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
                let render_gutter_marker: GutterMarkerRenderFn =
                    Rc::new(move |pos, row_height, cx| {
                        for renderer in &renderers {
                            if let Some(el) = renderer(pos, row_height, cx) {
                                return Some(el);
                            }
                        }
                        None
                    });
                Some(DiffOverlayLayer {
                    marker_positions,
                    decorations,
                    render_gutter_marker,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::component::diff::DiffLineRange;

    fn noop_renderer() -> GutterMarkerRenderFn {
        Rc::new(|_, _, _| None)
    }

    #[test]
    fn merge_handles_empty_single_and_multiple_layers() {
        assert!(DiffOverlayLayer::merge(Vec::new()).is_none());

        let pos2 = DiffLinePosition::new("src/a.rs", DiffSide::Modified, 2);
        let pos5 = DiffLinePosition::new("src/a.rs", DiffSide::Modified, 5);
        let pos1_orig = DiffLinePosition::new("src/a.rs", DiffSide::Original, 1);

        let single = DiffOverlayLayer {
            marker_positions: vec![pos2.clone()],
            decorations: Vec::new(),
            render_gutter_marker: noop_renderer(),
        };
        let merged_single = DiffOverlayLayer::merge(vec![single]).expect("single layer");
        assert_eq!(merged_single.marker_positions, vec![pos2.clone()]);

        let layer_a = DiffOverlayLayer {
            marker_positions: vec![pos5.clone(), pos2.clone()],
            decorations: vec![DiffDecoration::new(DiffLineRange::new(
                "src/a.rs",
                DiffSide::Modified,
                2,
                3,
            ))],
            render_gutter_marker: noop_renderer(),
        };
        let layer_b = DiffOverlayLayer {
            marker_positions: vec![pos2.clone(), pos1_orig.clone()],
            decorations: vec![DiffDecoration::new(DiffLineRange::new(
                "src/a.rs",
                DiffSide::Original,
                1,
                1,
            ))],
            render_gutter_marker: noop_renderer(),
        };

        let merged = DiffOverlayLayer::merge(vec![layer_a, layer_b]).expect("merged layer");
        assert_eq!(merged.marker_positions, vec![pos1_orig, pos2, pos5]);
        assert_eq!(merged.decorations.len(), 2);
    }
}

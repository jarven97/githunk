use std::ops::Range;

use super::DiffDocument;
use crate::diff_types::{DiffLinePosition, DiffLineRange, DiffSide};

/// Character-level anchor inside one side of one diff file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DiffTextAnchor {
    pub path: String,
    pub side: DiffSide,
    pub line: usize,
    pub byte_offset: usize,
}

/// Active selection within a [`DiffDocument`].
///
/// Text selections are strictly locked to a single `(path, side)` so Split mode
/// never mixes Original and Modified columns or inline widget text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffSelection {
    Lines(DiffLineRange),
    Text {
        anchor: DiffTextAnchor,
        focus: DiffTextAnchor,
    },
}

impl DiffSelection {
    /// Creates a text selection clamped to `anchor`'s `(path, side)`.
    pub fn text(anchor: DiffTextAnchor, mut focus: DiffTextAnchor) -> Self {
        if focus.path != anchor.path || focus.side != anchor.side {
            focus.path = anchor.path.clone();
            focus.side = anchor.side;
            focus.byte_offset = 0;
        }
        Self::Text { anchor, focus }
    }

    pub fn side(&self) -> DiffSide {
        match self {
            Self::Lines(range) => range.side(),
            Self::Text { anchor, .. } => anchor.side,
        }
    }

    pub fn path(&self) -> &str {
        match self {
            Self::Lines(range) => range.path(),
            Self::Text { anchor, .. } => &anchor.path,
        }
    }

    pub fn line_range(&self) -> DiffLineRange {
        match self {
            Self::Lines(range) => range.clone(),
            Self::Text { anchor, focus } => {
                DiffLineRange::new(&anchor.path, anchor.side, anchor.line, focus.line)
            }
        }
    }

    fn ordered_text_endpoints(&self) -> Option<(&DiffTextAnchor, &DiffTextAnchor)> {
        let Self::Text { anchor, focus } = self else {
            return None;
        };
        if (anchor.line, anchor.byte_offset) <= (focus.line, focus.byte_offset) {
            Some((anchor, focus))
        } else {
            Some((focus, anchor))
        }
    }

    /// Returns the selected byte range on `pos`, or `None` if `pos` is outside
    /// this selection (or belongs to the opposite Split side).
    pub fn selected_byte_range_for_line(
        &self,
        pos: &DiffLinePosition,
        line_len: usize,
    ) -> Option<Range<usize>> {
        if pos.path() != self.path() || pos.side() != self.side() {
            return None;
        }
        match self {
            Self::Lines(range) => range.contains(pos).then_some(0..line_len),
            Self::Text { .. } => {
                let (start, end) = self.ordered_text_endpoints()?;
                let line = pos.line();
                if line < start.line || line > end.line {
                    return None;
                }
                let lo = if line == start.line {
                    start.byte_offset.min(line_len)
                } else {
                    0
                };
                let hi = if line == end.line {
                    end.byte_offset.min(line_len)
                } else {
                    line_len
                };
                (lo < hi).then_some(lo..hi)
            }
        }
    }
}

fn clamp_char_boundary(text: &str, mut byte_ix: usize) -> usize {
    byte_ix = byte_ix.min(text.len());
    while byte_ix > 0 && !text.is_char_boundary(byte_ix) {
        byte_ix -= 1;
    }
    byte_ix
}

/// Extracts plain text for `selection` strictly from the single selected side
/// of `doc` (never concatenating opposite Split columns or inline widgets).
pub fn extract_selected_text(doc: &DiffDocument, selection: &DiffSelection) -> String {
    let Some(file) = doc.file(selection.path()) else {
        return String::new();
    };
    let side = selection.side();
    let range = selection.line_range();
    let mut lines_out = Vec::new();
    for line_no in range.start_line()..=range.end_line() {
        let Some(text) = file.line_text(side, line_no) else {
            continue;
        };
        let pos = DiffLinePosition::new(file.path.as_str(), side, line_no);
        match selection {
            DiffSelection::Lines(_) => {
                lines_out.push(text.to_owned());
            }
            DiffSelection::Text { .. } => {
                if let Some(byte_range) = selection.selected_byte_range_for_line(&pos, text.len()) {
                    let lo = clamp_char_boundary(text, byte_range.start);
                    let hi = clamp_char_boundary(text, byte_range.end);
                    if lo <= hi {
                        lines_out.push(text[lo..hi].to_owned());
                    }
                }
            }
        }
    }
    lines_out.join("\n")
}

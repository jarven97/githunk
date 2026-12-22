use std::ops::Range;

/// One non-overlapping UTF-8-aligned style interval merged from syntax,
/// intra-line word diff, search highlight, and selection layers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyleLayer {
    pub range: Range<usize>,
    pub syntax_idx: Option<usize>,
    pub word_diff: bool,
    /// `Some(true)` for the active search match, `Some(false)` for other matches.
    pub search: Option<bool>,
    pub selected: bool,
}

fn clamp_boundary(text: &str, mut byte_ix: usize) -> usize {
    byte_ix = byte_ix.min(text.len());
    while byte_ix > 0 && !text.is_char_boundary(byte_ix) {
        byte_ix -= 1;
    }
    byte_ix
}

/// Linearly merges syntax, word-diff, search, and selection byte ranges into
/// strictly ordered, non-overlapping UTF-8-safe [`StyleLayer`] spans.
pub fn merge_line_intervals(
    text: &str,
    syntax_ranges: &[Range<usize>],
    word_ranges: &[Range<usize>],
    search_ranges: &[(Range<usize>, bool)],
    selection_range: Option<Range<usize>>,
) -> Vec<StyleLayer> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut points: Vec<usize> = Vec::with_capacity(
        2 + (syntax_ranges.len() + word_ranges.len() + search_ranges.len() + 1) * 2,
    );
    let mut push_range = |r: &Range<usize>| {
        let lo = clamp_boundary(text, r.start);
        let hi = clamp_boundary(text, r.end);
        if lo < hi {
            points.push(lo);
            points.push(hi);
        }
    };

    for r in syntax_ranges {
        push_range(r);
    }
    for r in word_ranges {
        push_range(r);
    }
    for (r, _) in search_ranges {
        push_range(r);
    }
    if let Some(ref r) = selection_range {
        push_range(r);
    }
    if points.is_empty() {
        return Vec::new();
    }

    points.sort_unstable();
    points.dedup();

    let norm_sel = selection_range.and_then(|r| {
        let lo = clamp_boundary(text, r.start);
        let hi = clamp_boundary(text, r.end);
        (lo < hi).then_some(lo..hi)
    });

    let mut out = Vec::with_capacity(points.len().saturating_sub(1));
    for pair in points.windows(2) {
        let lo = pair[0];
        let hi = pair[1];
        if lo >= hi {
            continue;
        }
        let syntax_idx = syntax_ranges.iter().position(|r| {
            let s = clamp_boundary(text, r.start);
            let e = clamp_boundary(text, r.end);
            s <= lo && hi <= e
        });
        let word_diff = word_ranges.iter().any(|r| {
            let s = clamp_boundary(text, r.start);
            let e = clamp_boundary(text, r.end);
            s <= lo && hi <= e
        });
        let mut search: Option<bool> = None;
        for (r, is_active) in search_ranges {
            let s = clamp_boundary(text, r.start);
            let e = clamp_boundary(text, r.end);
            if s <= lo && hi <= e {
                search = Some(search.unwrap_or(false) || *is_active);
            }
        }
        let selected = norm_sel
            .as_ref()
            .is_some_and(|r| r.start <= lo && hi <= r.end);

        if syntax_idx.is_none() && !word_diff && search.is_none() && !selected {
            continue;
        }
        out.push(StyleLayer {
            range: lo..hi,
            syntax_idx,
            word_diff,
            search,
            selected,
        });
    }
    out
}

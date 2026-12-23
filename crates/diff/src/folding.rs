//! Indentation- and closing-bracket-aware code-block folding shared by
//! `NativeDiff` and the Conflict viewer read panes.

use std::collections::{HashMap, HashSet};

use crate::indent_guides::{detect_tab_size, line_indent_columns};

/// Precomputed foldable block ranges for one side of a file.
#[derive(Debug, Clone, Default)]
pub(crate) struct CodeFoldRanges {
    /// Maps fold-header line number (1-based) -> inclusive last hidden body line number (1-based).
    starts: HashMap<usize, usize>,
}

impl CodeFoldRanges {
    /// Builds fold ranges from `(line_no, line_text)` pairs in display order.
    ///
    /// A line starts a fold when the next non-blank line is indented deeper;
    /// the fold ends at the last deeper non-blank line (leaving a closing `}`,
    /// `]`, or `)` at the header's indent level visible outside the fold).
    pub(crate) fn from_numbered_lines<'a>(
        lines: impl IntoIterator<Item = (usize, &'a str)>,
    ) -> Self {
        let collected: Vec<(usize, &'a str)> = lines.into_iter().collect();
        if collected.len() < 2 {
            return Self::default();
        }
        let tab_size = detect_tab_size(collected.iter().map(|(_, text)| *text));
        let indents: Vec<Option<usize>> = collected
            .iter()
            .map(|(_, text)| line_indent_columns(text, tab_size))
            .collect();

        let mut starts = HashMap::new();
        for i in 0..collected.len() {
            let Some(base_indent) = indents[i] else {
                continue;
            };
            let mut next_ix = None;
            for (j, indent_j) in indents.iter().enumerate().skip(i + 1) {
                if indent_j.is_some() {
                    next_ix = Some(j);
                    break;
                }
            }
            let Some(first_child) = next_ix else {
                continue;
            };
            if indents[first_child].unwrap_or(0) <= base_indent {
                continue;
            }
            let mut last_inside = first_child;
            let mut scan = first_child + 1;
            while scan < collected.len() {
                match indents[scan] {
                    None => scan += 1,
                    Some(ind) if ind > base_indent => {
                        last_inside = scan;
                        scan += 1;
                    }
                    Some(_) => break,
                }
            }
            let start_line = collected[i].0;
            let end_line = collected[last_inside].0;
            if end_line > start_line {
                starts.insert(start_line, end_line);
            }
        }

        Self { starts }
    }

    pub(crate) fn fold_end(&self, line_no: usize) -> Option<usize> {
        self.starts.get(&line_no).copied()
    }

    #[cfg(test)]
    pub(crate) fn folded_line_count(&self, line_no: usize) -> usize {
        self.starts
            .get(&line_no)
            .map_or(0, |&end| end.saturating_sub(line_no))
    }

    pub(crate) fn is_foldable(&self, line_no: usize) -> bool {
        self.starts.contains_key(&line_no)
    }

    /// Returns the set of 1-based line numbers hidden by `folded_starts`.
    pub(crate) fn hidden_lines(&self, folded_starts: &HashSet<usize>) -> HashSet<usize> {
        let mut hidden = HashSet::new();
        for &start in folded_starts {
            if let Some(end) = self.fold_end(start) {
                hidden.extend((start + 1)..=end);
            }
        }
        hidden
    }
}

/// Computes a stable hash of active folded line numbers for row cache keys.
pub(crate) fn folded_lines_hash(folded: &HashSet<usize>) -> u64 {
    use std::hash::{Hash, Hasher};
    if folded.is_empty() {
        return 0;
    }
    let mut sorted: Vec<usize> = folded.iter().copied().collect();
    sorted.sort_unstable();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    sorted.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folds_from(lines: &[&str]) -> CodeFoldRanges {
        CodeFoldRanges::from_numbered_lines(
            lines.iter().copied().enumerate().map(|(i, s)| (i + 1, s)),
        )
    }

    #[test]
    fn folds_brace_blocks_and_keeps_closing_brace_visible() {
        let lines = [
            "fn demo() {",
            "    if true {",
            "        work();",
            "    }",
            "    done();",
            "}",
        ];
        let folds = folds_from(&lines);
        assert_eq!(folds.fold_end(1), Some(5));
        assert_eq!(folds.folded_line_count(1), 4);
        assert_eq!(folds.fold_end(2), Some(3));
        assert!(!folds.is_foldable(3));
        assert!(!folds.is_foldable(4));
        assert!(!folds.is_foldable(6));

        let folded: HashSet<usize> = [1].into_iter().collect();
        let hidden = folds.hidden_lines(&folded);
        assert_eq!(hidden, [2, 3, 4, 5].into_iter().collect());
    }

    #[test]
    fn folds_python_style_indented_blocks_with_blank_lines() {
        let lines = ["def run():", "    a = 1", "", "    return a", "next_fn()"];
        let folds = folds_from(&lines);
        assert_eq!(folds.fold_end(1), Some(4));
        assert_eq!(folds.folded_line_count(1), 3);
        assert!(!folds.is_foldable(5));
    }
}

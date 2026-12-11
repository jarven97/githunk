use std::ops::Range;
use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{
    DiffDecoration, DiffFile, DiffLinePosition, DiffLineRange, DiffMode, DiffSpanHighlight,
};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Disableable, Icon, Sizable, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, ClickEvent, Entity, Window, div, px};
use regex::RegexBuilder;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DiffSearchOptions {
    pub(crate) case_sensitive: bool,
    pub(crate) whole_word: bool,
    pub(crate) regex: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiffSearchMatch {
    pub(crate) position: DiffLinePosition,
    pub(crate) span: Range<usize>,
}

#[derive(Default)]
pub(crate) struct DiffSearchState {
    pub(crate) open: bool,
    pub(crate) query: String,
    pub(crate) options: DiffSearchOptions,
    pub(crate) matches: Vec<DiffSearchMatch>,
    pub(crate) active_index: Option<usize>,
    pub(crate) regex_error: Option<String>,
    pub(crate) selection_term: String,
    pub(crate) selection_matches: Vec<DiffSearchMatch>,
    pub(crate) multi_selected: Vec<usize>,
    pub(crate) multi_cursor: Option<usize>,
    pub(crate) file_fingerprint: u64,
}

impl DiffSearchState {
    pub(crate) fn reset_for_files(&mut self, fingerprint: u64, files: &[DiffFile]) {
        if self.file_fingerprint == fingerprint {
            return;
        }
        self.file_fingerprint = fingerprint;
        self.selection_term.clear();
        self.selection_matches.clear();
        self.multi_selected.clear();
        self.multi_cursor = None;
        if self.open && !self.query.is_empty() {
            self.recompute_search(files);
        } else {
            self.matches.clear();
            self.active_index = None;
            self.regex_error = None;
        }
    }

    pub(crate) fn recompute_search(&mut self, files: &[DiffFile]) {
        if self.query.is_empty() {
            self.matches.clear();
            self.active_index = None;
            self.regex_error = None;
            return;
        }
        let (matches, regex_error) = find_matches_in_files(files, &self.query, self.options);
        self.matches = matches;
        self.regex_error = regex_error;
        self.active_index = if self.matches.is_empty() {
            None
        } else {
            Some(
                self.active_index
                    .unwrap_or(0)
                    .min(self.matches.len().saturating_sub(1)),
            )
        };
    }

    pub(crate) fn active_match_position(&self) -> Option<DiffLinePosition> {
        self.active_index
            .and_then(|ix| self.matches.get(ix))
            .map(|m| m.position.clone())
    }

    pub(crate) fn step_search(&mut self, forward: bool) -> Option<DiffLinePosition> {
        if self.matches.is_empty() {
            self.active_index = None;
            return None;
        }
        let len = self.matches.len();
        let next = match self.active_index {
            Some(ix) if forward => (ix + 1) % len,
            Some(ix) => (ix + len - 1) % len,
            None if forward => 0,
            None => len - 1,
        };
        self.active_index = Some(next);
        Some(self.matches[next].position.clone())
    }

    pub(crate) fn sync_selection_text(&mut self, selected: &str, files: &[DiffFile]) -> bool {
        let normalized = normalize_selection_term(selected);
        match normalized {
            Some(term) => {
                if self.selection_term == term {
                    return false;
                }
                self.selection_term = term.to_owned();
                self.selection_matches =
                    find_selection_matches_in_files(files, &self.selection_term);
                self.multi_selected.clear();
                self.multi_cursor = None;
                true
            }
            None => {
                if !self.multi_selected.is_empty() {
                    return false;
                }
                if self.selection_term.is_empty() {
                    return false;
                }
                self.selection_term.clear();
                self.selection_matches.clear();
                true
            }
        }
    }

    /// VS Code-style `Cmd/Ctrl+D`: adds the next occurrence of the current
    /// selection (or active search term) and returns its line position to scroll to.
    pub(crate) fn select_next_occurrence(
        &mut self,
        selected_now: &str,
        files: &[DiffFile],
    ) -> Option<DiffLinePosition> {
        if let Some(term) = normalize_selection_term(selected_now)
            && term != self.selection_term
        {
            self.selection_term = term.to_owned();
            self.selection_matches = find_selection_matches_in_files(files, &self.selection_term);
            self.multi_selected.clear();
            self.multi_cursor = None;
        }

        if self.selection_term.is_empty() && !self.query.is_empty() {
            self.selection_term = self.query.clone();
            self.selection_matches = find_selection_matches_in_files(files, &self.selection_term);
            self.multi_selected.clear();
            self.multi_cursor = None;
        }

        let len = self.selection_matches.len();
        if len == 0 {
            return None;
        }

        let next_ix = match self.multi_cursor {
            Some(cursor) => (cursor + 1) % len,
            None => 0,
        };
        if !self.multi_selected.contains(&next_ix) {
            self.multi_selected.push(next_ix);
        }
        self.multi_cursor = Some(next_ix);
        Some(self.selection_matches[next_ix].position.clone())
    }

    pub(crate) fn clear_multi_selection(&mut self) -> bool {
        if self.multi_selected.is_empty() && self.multi_cursor.is_none() {
            return false;
        }
        self.multi_selected.clear();
        self.multi_cursor = None;
        true
    }

    pub(crate) fn has_multi_selection(&self) -> bool {
        !self.multi_selected.is_empty()
    }

    pub(crate) fn build_highlights(
        &self,
        _mode: DiffMode,
        colors: ThemeColor,
    ) -> (Vec<DiffSpanHighlight>, Vec<DiffDecoration>) {
        let mut spans = Vec::new();
        let mut decorations = Vec::new();

        // 1. Selection match highlights (VS Code blue/accent tint for matching occurrences).
        if !self.selection_matches.is_empty()
            && (self.selection_matches.len() > 1 || !self.multi_selected.is_empty())
        {
            let passive_bg = colors.primary.opacity(0.22);
            let multi_bg = colors.primary.opacity(0.46);
            let cursor_bg = colors.primary.opacity(0.62);
            for (ix, m) in self.selection_matches.iter().enumerate() {
                let is_cursor = self.multi_cursor == Some(ix);
                let is_multi = self.multi_selected.contains(&ix);
                let bg = if is_cursor {
                    cursor_bg
                } else if is_multi {
                    multi_bg
                } else {
                    passive_bg
                };
                let mut hl =
                    DiffSpanHighlight::new(m.position.clone(), m.span.clone()).with_background(bg);
                if is_multi {
                    hl = hl.with_underline();
                }
                spans.push(hl);
                if is_cursor {
                    decorations.push(
                        DiffDecoration::new(DiffLineRange::new(
                            m.position.path().clone(),
                            m.position.side(),
                            m.position.line(),
                            m.position.line(),
                        ))
                        .with_background(colors.primary.opacity(0.08)),
                    );
                }
            }
        }

        // 2. Search match highlights (VS Code warm amber/orange tint; active match stronger).
        if self.open && !self.matches.is_empty() {
            let match_bg = colors.warning.opacity(0.32);
            let active_bg = colors.warning.opacity(0.72);
            for (ix, m) in self.matches.iter().enumerate() {
                let is_active = self.active_index == Some(ix);
                let bg = if is_active { active_bg } else { match_bg };
                let mut hl =
                    DiffSpanHighlight::new(m.position.clone(), m.span.clone()).with_background(bg);
                if is_active {
                    hl = hl.with_underline();
                }
                spans.push(hl);
                if is_active {
                    decorations.push(
                        DiffDecoration::new(DiffLineRange::new(
                            m.position.path().clone(),
                            m.position.side(),
                            m.position.line(),
                            m.position.line(),
                        ))
                        .with_background(colors.warning.opacity(0.10)),
                    );
                }
            }
        }

        (spans, decorations)
    }
}

pub(crate) fn normalize_selection_term(selected: &str) -> Option<&str> {
    if selected.is_empty()
        || selected.len() > 200
        || selected.contains('\n')
        || selected.contains('\r')
        || selected.trim().is_empty()
    {
        return None;
    }
    Some(selected)
}

pub(crate) fn files_fingerprint(files: &[DiffFile]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    files.len().hash(&mut hasher);
    for file in files {
        file.path().hash(&mut hasher);
        file.additions().hash(&mut hasher);
        file.deletions().hash(&mut hasher);
        file.source_lines().count().hash(&mut hasher);
    }
    hasher.finish()
}

pub(crate) fn find_selection_matches_in_files(
    files: &[DiffFile],
    term: &str,
) -> Vec<DiffSearchMatch> {
    let options = DiffSearchOptions {
        case_sensitive: true,
        whole_word: false,
        regex: false,
    };
    find_matches_in_files(files, term, options).0
}

pub(crate) fn find_matches_in_files(
    files: &[DiffFile],
    query: &str,
    options: DiffSearchOptions,
) -> (Vec<DiffSearchMatch>, Option<String>) {
    if query.is_empty() {
        return (Vec::new(), None);
    }

    let compiled_regex = if options.regex {
        let pattern = if options.whole_word {
            format!(r"\b(?:{query})\b")
        } else {
            query.to_owned()
        };
        match RegexBuilder::new(&pattern)
            .case_insensitive(!options.case_sensitive)
            .build()
        {
            Ok(re) => Some(re),
            Err(err) => return (Vec::new(), Some(err.to_string())),
        }
    } else {
        None
    };

    let mut results = Vec::new();
    for file in files {
        for (pos, line_text) in file.source_lines() {
            for span in
                find_line_matches(line_text.as_str(), query, options, compiled_regex.as_ref())
            {
                results.push(DiffSearchMatch {
                    position: pos.clone(),
                    span,
                });
            }
        }
    }

    (results, None)
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn has_word_boundaries(text: &str, start: usize, end: usize) -> bool {
    let left_ok = text[..start]
        .chars()
        .next_back()
        .is_none_or(|ch| !is_word_char(ch));
    let right_ok = text[end..]
        .chars()
        .next()
        .is_none_or(|ch| !is_word_char(ch));
    left_ok && right_ok
}

fn find_line_matches(
    line: &str,
    query: &str,
    options: DiffSearchOptions,
    compiled_regex: Option<&regex::Regex>,
) -> Vec<Range<usize>> {
    if query.is_empty() || line.is_empty() {
        return Vec::new();
    }
    if let Some(re) = compiled_regex {
        return re
            .find_iter(line)
            .filter(|m| m.start() < m.end())
            .map(|m| m.start()..m.end())
            .collect();
    }

    let mut spans = Vec::new();
    if options.case_sensitive {
        let mut offset = 0;
        while let Some(pos) = line[offset..].find(query) {
            let start = offset + pos;
            let end = start + query.len();
            if !options.whole_word || has_word_boundaries(line, start, end) {
                spans.push(start..end);
            }
            offset = end;
        }
    } else if query.is_ascii() && line.is_ascii() {
        let query_lower = query.to_ascii_lowercase();
        let line_lower = line.to_ascii_lowercase();
        let mut offset = 0;
        while let Some(pos) = line_lower[offset..].find(&query_lower) {
            let start = offset + pos;
            let end = start + query_lower.len();
            if !options.whole_word || has_word_boundaries(line, start, end) {
                spans.push(start..end);
            }
            offset = end;
        }
    } else {
        let query_chars: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
        if query_chars.is_empty() {
            return spans;
        }
        let char_offsets: Vec<(usize, char)> = line.char_indices().collect();
        let lowered_chars: Vec<(usize, usize, char)> = char_offsets
            .iter()
            .enumerate()
            .flat_map(|(ix, &(byte_start, ch))| {
                let byte_end = char_offsets
                    .get(ix + 1)
                    .map_or(line.len(), |&(next, _)| next);
                ch.to_lowercase()
                    .map(move |lc| (byte_start, byte_end, lc))
            })
            .collect();
        let qlen = query_chars.len();
        let mut i = 0;
        while i + qlen <= lowered_chars.len() {
            if lowered_chars[i..i + qlen]
                .iter()
                .zip(&query_chars)
                .all(|(&(_, _, lc), &qc)| lc == qc)
            {
                let start = lowered_chars[i].0;
                let end = lowered_chars[i + qlen - 1].1;
                if line.is_char_boundary(start)
                    && line.is_char_boundary(end)
                    && (!options.whole_word || has_word_boundaries(line, start, end))
                {
                    spans.push(start..end);
                }
                i += qlen;
            } else {
                i += 1;
            }
        }
    }
    spans
}

pub(crate) struct DiffSearchBarProps {
    pub(crate) open: bool,
    pub(crate) input: Entity<InputState>,
    pub(crate) options: DiffSearchOptions,
    pub(crate) match_count: usize,
    pub(crate) active_index: Option<usize>,
    pub(crate) regex_error: Option<String>,
    pub(crate) selection_match_count: usize,
    pub(crate) multi_selected_count: usize,
}

pub(crate) type DiffSearchClickCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut gpui_kit::App)>;
pub(crate) type DiffSearchStepCallback = Rc<dyn Fn(bool, &mut Window, &mut gpui_kit::App)>;

pub(crate) struct DiffSearchBarCallbacks {
    pub(crate) on_toggle_case_sensitive: DiffSearchClickCallback,
    pub(crate) on_toggle_whole_word: DiffSearchClickCallback,
    pub(crate) on_toggle_regex: DiffSearchClickCallback,
    pub(crate) on_step: DiffSearchStepCallback,
    pub(crate) on_close: DiffSearchClickCallback,
    pub(crate) on_select_next_occurrence: DiffSearchClickCallback,
    pub(crate) on_clear_multi_selection: DiffSearchClickCallback,
}

pub(crate) fn render_diff_search_overlay(
    props: DiffSearchBarProps,
    callbacks: DiffSearchBarCallbacks,
    colors: ThemeColor,
) -> Option<AnyElement> {
    if props.open {
        let counter_label = if let Some(err) = &props.regex_error {
            err.clone()
        } else if props.match_count == 0 {
            crate::t!("diff.search_no_results").to_string()
        } else {
            let current = props.active_index.map_or(1, |ix| ix + 1);
            format!("{current} / {}", props.match_count)
        };
        let has_error = props.regex_error.is_some();
        let has_matches = props.match_count > 0;
        let on_step_prev = callbacks.on_step.clone();
        let on_step_next = callbacks.on_step.clone();
        let on_toggle_case = callbacks.on_toggle_case_sensitive.clone();
        let on_toggle_word = callbacks.on_toggle_whole_word.clone();
        let on_toggle_regex = callbacks.on_toggle_regex.clone();
        let on_close = callbacks.on_close.clone();

        return Some(
            div()
                .debug_selector(|| "diff-search-bar".into())
                .key_context("DiffSearch")
                .absolute()
                .top_2()
                .right_4()
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(colors.sidebar)
                .border_1()
                .border_color(if has_error {
                    colors.danger
                } else {
                    colors.border
                })
                .shadow_md()
                .child(
                    div()
                        .w(px(220.0))
                        .child(Input::new(&props.input).small().cleanable(true)),
                )
                .child(
                    Button::new("diff-search-case")
                        .label("Aa")
                        .small()
                        .when(props.options.case_sensitive, |b| b.secondary())
                        .when(!props.options.case_sensitive, |b| b.ghost())
                        .toggled(props.options.case_sensitive)
                        .tooltip(crate::t!("diff.search_match_case").to_string())
                        .debug_selector(|| "diff-search-case".into())
                        .on_click(move |event, window, cx| on_toggle_case(event, window, cx)),
                )
                .child(
                    Button::new("diff-search-word")
                        .label("ab")
                        .small()
                        .when(props.options.whole_word, |b| b.secondary())
                        .when(!props.options.whole_word, |b| b.ghost())
                        .toggled(props.options.whole_word)
                        .tooltip(crate::t!("diff.search_whole_word").to_string())
                        .debug_selector(|| "diff-search-word".into())
                        .on_click(move |event, window, cx| on_toggle_word(event, window, cx)),
                )
                .child(
                    Button::new("diff-search-regex")
                        .label(".*")
                        .small()
                        .when(props.options.regex, |b| b.secondary())
                        .when(!props.options.regex, |b| b.ghost())
                        .toggled(props.options.regex)
                        .tooltip(crate::t!("diff.search_regex").to_string())
                        .debug_selector(|| "diff-search-regex".into())
                        .on_click(move |event, window, cx| on_toggle_regex(event, window, cx)),
                )
                .child(
                    div()
                        .debug_selector(|| "diff-search-count".into())
                        .min_w(px(56.0))
                        .max_w(px(140.0))
                        .px_1p5()
                        .truncate()
                        .text_sm()
                        .text_color(if has_error {
                            colors.danger
                        } else {
                            colors.muted_foreground
                        })
                        .child(counter_label),
                )
                .child(
                    Button::new("diff-search-prev")
                        .icon(Icon::new(AssetIconName::ArrowUp).size_3p5())
                        .small()
                        .ghost()
                        .disabled(!has_matches)
                        .tooltip(crate::t!("diff.search_previous").to_string())
                        .debug_selector(|| "diff-search-prev".into())
                        .on_click(move |_, window, cx| on_step_prev(false, window, cx)),
                )
                .child(
                    Button::new("diff-search-next")
                        .icon(Icon::new(AssetIconName::ArrowDown).size_3p5())
                        .small()
                        .ghost()
                        .disabled(!has_matches)
                        .tooltip(crate::t!("diff.search_next").to_string())
                        .debug_selector(|| "diff-search-next".into())
                        .on_click(move |_, window, cx| on_step_next(true, window, cx)),
                )
                .child(
                    Button::new("diff-search-close")
                        .icon(Icon::new(AssetIconName::X).size_3p5())
                        .small()
                        .ghost()
                        .tooltip(crate::t!("diff.search_close").to_string())
                        .debug_selector(|| "diff-search-close".into())
                        .on_click(move |event, window, cx| on_close(event, window, cx)),
                )
                .into_any_element(),
        );
    }

    if props.multi_selected_count > 0 || props.selection_match_count > 1 {
        let label = if props.multi_selected_count > 0 {
            crate::t!(
                "diff.selection_multi_count",
                selected = props.multi_selected_count,
                total = props.selection_match_count
            )
            .to_string()
        } else {
            crate::t!(
                "diff.selection_match_count",
                total = props.selection_match_count
            )
            .to_string()
        };
        let on_next = callbacks.on_select_next_occurrence.clone();
        let on_clear = callbacks.on_clear_multi_selection.clone();
        return Some(
            div()
                .debug_selector(|| "diff-selection-match-badge".into())
                .absolute()
                .top_2()
                .right_4()
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(colors.sidebar)
                .border_1()
                .border_color(colors.border)
                .shadow_sm()
                .child(
                    div()
                        .text_sm()
                        .text_color(colors.muted_foreground)
                        .child(label),
                )
                .child(
                    Button::new("diff-selection-next-match")
                        .icon(Icon::new(AssetIconName::ArrowDown).size_3p5())
                        .small()
                        .ghost()
                        .tooltip(crate::t!("diff.select_next_match").to_string())
                        .on_click(move |event, window, cx| on_next(event, window, cx)),
                )
                .when(props.multi_selected_count > 0, |row| {
                    row.child(
                        Button::new("diff-selection-clear-multi")
                            .icon(Icon::new(AssetIconName::X).size_3p5())
                            .small()
                            .ghost()
                            .tooltip(crate::t!("diff.clear_selection_matches").to_string())
                            .on_click(move |event, window, cx| on_clear(event, window, cx)),
                    )
                })
                .into_any_element(),
        );
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_files() -> Vec<DiffFile> {
        let patch = concat!(
            "diff --git a/src/lib.rs b/src/lib.rs\n",
            "--- a/src/lib.rs\n",
            "+++ b/src/lib.rs\n",
            "@@ -1,4 +1,4 @@\n",
            " fn foo() { let foo_bar = 1; }\n",
            "-let Foo = old_value;\n",
            "+let Foo = new_value;\n",
            " // 中文测试 foo 与 FOO\n",
            " return foo;\n",
        );
        DiffFile::parse(patch).expect("valid patch")
    }

    #[test]
    fn search_supports_case_whole_word_and_regex() {
        let files = sample_files();

        // Case-insensitive literal: foo, foo_bar, Foo (orig), Foo (mod), foo, FOO, foo = 7
        let (all_ci, err) = find_matches_in_files(&files, "foo", DiffSearchOptions::default());
        assert!(err.is_none());
        assert_eq!(all_ci.len(), 7);

        // Case-sensitive literal: foo, foo_bar, foo, foo = 4
        let (all_cs, _) = find_matches_in_files(
            &files,
            "foo",
            DiffSearchOptions {
                case_sensitive: true,
                whole_word: false,
                regex: false,
            },
        );
        assert_eq!(all_cs.len(), 4);

        // Whole word (case-insensitive): excludes foo_bar -> 6
        let (whole, _) = find_matches_in_files(
            &files,
            "foo",
            DiffSearchOptions {
                case_sensitive: false,
                whole_word: true,
                regex: false,
            },
        );
        assert_eq!(whole.len(), 6);

        // Regex match: `(old|new)_value` -> 2
        let (re_matches, err) = find_matches_in_files(
            &files,
            "(old|new)_value",
            DiffSearchOptions {
                case_sensitive: false,
                whole_word: false,
                regex: true,
            },
        );
        assert!(err.is_none());
        assert_eq!(re_matches.len(), 2);

        // Invalid regex reports error without panicking
        let (bad, err) = find_matches_in_files(
            &files,
            "[unclosed",
            DiffSearchOptions {
                case_sensitive: false,
                whole_word: false,
                regex: true,
            },
        );
        assert!(bad.is_empty());
        assert!(err.is_some());
    }

    #[test]
    fn cmd_d_accumulates_and_wraps_selection_occurrences() {
        let files = sample_files();
        let mut state = DiffSearchState::default();

        assert!(state.sync_selection_text("foo", &files));
        assert_eq!(state.selection_matches.len(), 4);
        assert!(state.multi_selected.is_empty());

        let p1 = state.select_next_occurrence("foo", &files).unwrap();
        assert_eq!(state.multi_selected, vec![0]);
        assert_eq!(p1.line(), 1);

        let p2 = state.select_next_occurrence("foo", &files).unwrap();
        assert_eq!(state.multi_selected, vec![0, 1]);
        assert_eq!(p2.line(), 1);

        let p3 = state.select_next_occurrence("foo", &files).unwrap();
        assert_eq!(state.multi_selected, vec![0, 1, 2]);
        assert_eq!(p3.line(), 3);

        let p4 = state.select_next_occurrence("foo", &files).unwrap();
        assert_eq!(state.multi_selected, vec![0, 1, 2, 3]);
        assert_eq!(p4.line(), 4);

        // Wraps around without duplicating indices
        let p5 = state.select_next_occurrence("foo", &files).unwrap();
        assert_eq!(state.multi_selected, vec![0, 1, 2, 3]);
        assert_eq!(p5.line(), 1);

        assert!(state.clear_multi_selection());
        assert!(state.multi_selected.is_empty());
    }

    #[test]
    fn unicode_case_insensitive_search_preserves_valid_byte_ranges() {
        let files = sample_files();
        let (matches, err) =
            find_matches_in_files(&files, "中文测试", DiffSearchOptions::default());
        assert!(err.is_none());
        assert_eq!(matches.len(), 1);
        let line = files[0]
            .source_lines()
            .find(|(pos, _)| *pos == matches[0].position)
            .map(|(_, text)| text.as_str())
            .unwrap();
        assert_eq!(&line[matches[0].span.clone()], "中文测试");
    }
}

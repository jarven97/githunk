use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Icon, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Entity, KeyDownEvent, MouseButton, Subscription, Window, div, px,
};
use regex::RegexBuilder;

use crate::TerminalView;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TerminalSearchOptions {
    pub case_sensitive: bool,
    pub use_regex: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalSearchMatch {
    /// Grid line index (`< 0` in scrollback history, `0..screen_lines` in active screen).
    pub line: i32,
    pub start_col: usize,
    /// Inclusive end column.
    pub end_col: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ViewportSearchHighlight {
    pub(crate) row: usize,
    pub(crate) start_col: usize,
    pub(crate) end_col: usize,
    pub(crate) is_active: bool,
}

fn char_display_width(ch: char) -> usize {
    if ch.is_control() {
        0
    } else if is_wide_char(ch) {
        2
    } else {
        1
    }
}

fn is_wide_char(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x1100..=0x115F
            | 0x2329..=0x232A
            | 0x2E80..=0x303E
            | 0x3040..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x3FFFD
    )
}

fn byte_offset_to_col(line: &str, byte_idx: usize) -> usize {
    let mut col = 0usize;
    for (idx, ch) in line.char_indices() {
        if idx >= byte_idx {
            break;
        }
        col += char_display_width(ch);
    }
    col
}

pub fn find_matches_in_lines(
    lines: &[(i32, String)],
    query: &str,
    options: TerminalSearchOptions,
) -> Result<Vec<TerminalSearchMatch>, String> {
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let pattern = if options.use_regex {
        query.to_owned()
    } else {
        regex::escape(query)
    };
    let regex = RegexBuilder::new(&pattern)
        .case_insensitive(!options.case_sensitive)
        .build()
        .map_err(|err| err.to_string())?;

    let mut matches = Vec::new();
    for (line_idx, text) in lines {
        if text.is_empty() {
            continue;
        }
        for found in regex.find_iter(text) {
            if found.start() == found.end() {
                continue;
            }
            let start_col = byte_offset_to_col(text, found.start());
            let end_col_exclusive = byte_offset_to_col(text, found.end());
            let end_col = end_col_exclusive.saturating_sub(1).max(start_col);
            matches.push(TerminalSearchMatch {
                line: *line_idx,
                start_col,
                end_col,
            });
        }
    }
    Ok(matches)
}

#[derive(Default)]
pub(crate) struct TerminalSearchState {
    pub(crate) open: bool,
    pub(crate) query: String,
    pub(crate) options: TerminalSearchOptions,
    pub(crate) matches: Vec<TerminalSearchMatch>,
    pub(crate) active_index: Option<usize>,
    pub(crate) regex_error: Option<String>,
    pub(crate) input: Option<Entity<InputState>>,
    pub(crate) _input_sub: Option<Subscription>,
}

impl TerminalSearchState {
    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    pub(crate) fn refresh(&mut self, lines: &[(i32, String)]) {
        if self.query.is_empty() {
            self.matches.clear();
            self.active_index = None;
            self.regex_error = None;
            return;
        }
        match find_matches_in_lines(lines, &self.query, self.options) {
            Ok(matches) => {
                self.regex_error = None;
                let prev_len = self.matches.len();
                self.matches = matches;
                if self.matches.is_empty() {
                    self.active_index = None;
                } else if self.active_index.is_none() || prev_len != self.matches.len() {
                    self.active_index = Some(self.matches.len() - 1);
                } else if let Some(idx) = self.active_index
                    && idx >= self.matches.len()
                {
                    self.active_index = Some(self.matches.len() - 1);
                }
            }
            Err(err) => {
                self.matches.clear();
                self.active_index = None;
                self.regex_error = Some(err);
            }
        }
    }

    pub(crate) fn step(&mut self, delta: isize) -> Option<TerminalSearchMatch> {
        let len = self.matches.len();
        if len == 0 {
            self.active_index = None;
            return None;
        }
        let next = match self.active_index {
            Some(cur) => ((cur as isize + delta).rem_euclid(len as isize)) as usize,
            None => {
                if delta >= 0 {
                    0
                } else {
                    len - 1
                }
            }
        };
        self.active_index = Some(next);
        self.matches.get(next).copied()
    }

    pub(crate) fn active_match(&self) -> Option<TerminalSearchMatch> {
        self.active_index.and_then(|i| self.matches.get(i).copied())
    }

    pub(crate) fn viewport_highlights(
        &self,
        display_offset: usize,
        screen_lines: usize,
    ) -> Vec<ViewportSearchHighlight> {
        if !self.open || self.matches.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (idx, m) in self.matches.iter().enumerate() {
            let row = m.line + display_offset as i32;
            if row >= 0 && (row as usize) < screen_lines {
                out.push(ViewportSearchHighlight {
                    row: row as usize,
                    start_col: m.start_col,
                    end_col: m.end_col,
                    is_active: self.active_index == Some(idx),
                });
            }
        }
        out
    }
}

impl TerminalView {
    pub fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let initial_query = self
            .backend
            .selected_text()
            .filter(|s| !s.is_empty() && !s.contains('\n'))
            .unwrap_or_else(|| self.search.query.clone());
        self.search.open = true;
        self.search.query = initial_query.clone();

        if self.search.input.is_none() {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(rust_i18n::t!("terminal.search_placeholder").to_string())
                    .default_value(initial_query.clone())
            });
            let sub = cx.subscribe_in(
                &input,
                window,
                |view, input, event, window, cx| match event {
                    InputEvent::Change => {
                        view.search.query = input.read(cx).value().to_string();
                        view.refresh_search_matches();
                        if let Some(m) = view.search.active_match() {
                            view.backend.scroll_to_line(m.line);
                        }
                        cx.notify();
                    }
                    InputEvent::PressEnter { secondary, shift } => {
                        view.step_search(if *secondary || *shift { -1 } else { 1 }, cx);
                    }
                    _ => {
                        let _ = window;
                    }
                },
            );
            self.search.input = Some(input);
            self.search._input_sub = Some(sub);
        } else if let Some(input) = self.search.input.clone() {
            input.update(cx, |state, cx| {
                state.set_value(initial_query, window, cx);
            });
        }

        self.refresh_search_matches();
        if let Some(m) = self.search.active_match() {
            self.backend.scroll_to_line(m.line);
        }
        if let Some(input) = self.search.input.clone() {
            input.update(cx, |state, cx| state.focus(window, cx));
        }
        cx.notify();
    }

    pub fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.search.open {
            return;
        }
        self.search.open = false;
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub(crate) fn refresh_search_matches(&mut self) {
        if !self.search.open {
            return;
        }
        let lines = self.backend.searchable_lines();
        self.search.refresh(&lines);
    }

    pub fn step_search(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(found) = self.search.step(delta) {
            self.backend.scroll_to_line(found.line);
        }
        cx.notify();
    }

    pub fn toggle_search_case_sensitive(&mut self, cx: &mut Context<Self>) {
        self.search.options.case_sensitive = !self.search.options.case_sensitive;
        self.refresh_search_matches();
        if let Some(m) = self.search.active_match() {
            self.backend.scroll_to_line(m.line);
        }
        cx.notify();
    }

    pub fn toggle_search_regex(&mut self, cx: &mut Context<Self>) {
        self.search.options.use_regex = !self.search.options.use_regex;
        self.refresh_search_matches();
        if let Some(m) = self.search.active_match() {
            self.backend.scroll_to_line(m.line);
        }
        cx.notify();
    }

    pub(crate) fn render_search_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.search.open {
            return None;
        }
        let input = self.search.input.clone()?;
        let colors = cx.theme().colors;
        let case_sensitive = self.search.options.case_sensitive;
        let use_regex = self.search.options.use_regex;
        let has_error = self.search.regex_error.is_some();
        let count_text = if has_error {
            "!".to_owned()
        } else if self.search.query.is_empty() {
            String::new()
        } else if self.search.matches.is_empty() {
            rust_i18n::t!("terminal.search_no_results").to_string()
        } else {
            let active = self.search.active_index.map_or(0, |i| i + 1);
            format!("{active}/{}", self.search.matches.len())
        };

        Some(
            div()
                .debug_selector(|| "terminal-search-bar".into())
                .absolute()
                .top(px(6.0))
                .right(px(18.0))
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(colors.popover)
                .border_1()
                .border_color(if has_error {
                    colors.danger
                } else {
                    colors.border
                })
                .shadow_md()
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        view.close_search(window, cx);
                        cx.stop_propagation();
                    }
                }))
                .child(div().w(px(180.0)).child(Input::new(&input).xsmall()))
                .when(!count_text.is_empty(), |d| {
                    d.child(
                        div()
                            .text_xs()
                            .px_1()
                            .text_color(if has_error || self.search.matches.is_empty() {
                                colors.danger
                            } else {
                                colors.muted_foreground
                            })
                            .child(count_text),
                    )
                })
                .child(
                    Button::new("terminal-search-case")
                        .label("Aa")
                        .xsmall()
                        .with_variant(if case_sensitive {
                            gpui_kit::component::button::ButtonVariant::Primary
                        } else {
                            gpui_kit::component::button::ButtonVariant::Ghost
                        })
                        .tooltip(rust_i18n::t!("terminal.search_case_sensitive").to_string())
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.toggle_search_case_sensitive(cx);
                        })),
                )
                .child(
                    Button::new("terminal-search-regex")
                        .label(".*")
                        .xsmall()
                        .with_variant(if use_regex {
                            gpui_kit::component::button::ButtonVariant::Primary
                        } else {
                            gpui_kit::component::button::ButtonVariant::Ghost
                        })
                        .tooltip(rust_i18n::t!("terminal.search_regex").to_string())
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.toggle_search_regex(cx);
                        })),
                )
                .child(
                    Button::new("terminal-search-prev")
                        .icon(Icon::new(AssetIconName::ChevronUp).size_3())
                        .xsmall()
                        .ghost()
                        .tooltip(rust_i18n::t!("terminal.search_prev").to_string())
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.step_search(-1, cx);
                        })),
                )
                .child(
                    Button::new("terminal-search-next")
                        .icon(Icon::new(AssetIconName::ChevronDown).size_3())
                        .xsmall()
                        .ghost()
                        .tooltip(rust_i18n::t!("terminal.search_next").to_string())
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.step_search(1, cx);
                        })),
                )
                .child(
                    Button::new("terminal-search-close")
                        .icon(Icon::new(AssetIconName::X).size_3())
                        .xsmall()
                        .ghost()
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.close_search(window, cx);
                        })),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_case_and_regex_search_map_columns_accurately() {
        let lines = vec![
            (-2, "hello World".to_owned()),
            (-1, "你好 world 123".to_owned()),
            (0, "WORLD end".to_owned()),
        ];

        let insensitive = find_matches_in_lines(
            &lines,
            "world",
            TerminalSearchOptions {
                case_sensitive: false,
                use_regex: false,
            },
        )
        .unwrap();
        assert_eq!(insensitive.len(), 3);
        assert_eq!(
            insensitive[0],
            TerminalSearchMatch {
                line: -2,
                start_col: 6,
                end_col: 10
            }
        );
        // "你好 " = 2 + 2 + 1 = 5 display columns before "world"
        assert_eq!(
            insensitive[1],
            TerminalSearchMatch {
                line: -1,
                start_col: 5,
                end_col: 9
            }
        );

        let sensitive = find_matches_in_lines(
            &lines,
            "World",
            TerminalSearchOptions {
                case_sensitive: true,
                use_regex: false,
            },
        )
        .unwrap();
        assert_eq!(sensitive.len(), 1);
        assert_eq!(sensitive[0].line, -2);

        let regex_matches = find_matches_in_lines(
            &lines,
            r"\d+",
            TerminalSearchOptions {
                case_sensitive: false,
                use_regex: true,
            },
        )
        .unwrap();
        assert_eq!(regex_matches.len(), 1);
        assert_eq!(regex_matches[0].line, -1);

        assert!(
            find_matches_in_lines(
                &lines,
                "[invalid",
                TerminalSearchOptions {
                    case_sensitive: false,
                    use_regex: true
                }
            )
            .is_err()
        );
    }

    #[test]
    fn search_state_steps_and_wraps_and_projects_viewport_highlights() {
        let lines = vec![(-10, "foo".to_owned()), (1, "foo bar foo".to_owned())];
        let mut state = TerminalSearchState {
            open: true,
            query: "foo".to_owned(),
            ..Default::default()
        };
        state.refresh(&lines);
        assert_eq!(state.matches.len(), 3);
        assert_eq!(state.active_index, Some(2));

        let next = state.step(1).unwrap();
        assert_eq!(next.line, -10);
        let prev = state.step(-1).unwrap();
        assert_eq!(prev.line, 1);

        let highlights = state.viewport_highlights(0, 10);
        assert_eq!(highlights.len(), 2);
        assert!(highlights[1].is_active);
    }
}

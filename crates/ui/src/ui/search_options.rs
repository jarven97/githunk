use std::rc::Rc;

use githunk_core::SearchOptions;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::InputGroupButton;
use gpui_kit::prelude::*;
use gpui_kit::{App, SharedString};

pub(crate) type SearchOptionsCallback = Rc<dyn Fn(SearchOptions, &mut App)>;

/// Renders the shared `Aa` / `ab` / `.*` search option toggle buttons inside an
/// [`gpui_kit::component::input::InputGroupAddon`].
pub(crate) fn render_search_option_buttons(
    id_prefix: &'static str,
    options: SearchOptions,
    regex_error: Option<String>,
    on_change: SearchOptionsCallback,
    with_debug_selectors: bool,
) -> [InputGroupButton; 3] {
    let on_case = Rc::clone(&on_change);
    let on_word = Rc::clone(&on_change);
    let on_regex = on_change;
    let regex_tooltip = regex_error.unwrap_or_else(|| crate::t!("diff.search_regex").to_string());

    let mut case_btn = InputGroupButton::new(SharedString::from(format!("{id_prefix}-case")))
        .label("Aa")
        .px_1p5()
        .when(options.case_sensitive, |b| b.secondary())
        .when(!options.case_sensitive, |b| b.ghost())
        .selected(options.case_sensitive)
        .tooltip(crate::t!("diff.search_match_case").to_string())
        .on_click(move |_, _, cx| {
            let mut next = options;
            next.case_sensitive = !next.case_sensitive;
            on_case(next, cx);
        });
    let mut word_btn = InputGroupButton::new(SharedString::from(format!("{id_prefix}-word")))
        .label("ab")
        .px_1p5()
        .when(options.whole_word, |b| b.secondary())
        .when(!options.whole_word, |b| b.ghost())
        .selected(options.whole_word)
        .tooltip(crate::t!("diff.search_whole_word").to_string())
        .on_click(move |_, _, cx| {
            let mut next = options;
            next.whole_word = !next.whole_word;
            on_word(next, cx);
        });
    let mut regex_btn = InputGroupButton::new(SharedString::from(format!("{id_prefix}-regex")))
        .label(".*")
        .px_1p5()
        .when(options.regex, |b| b.secondary())
        .when(!options.regex, |b| b.ghost())
        .selected(options.regex)
        .tooltip(regex_tooltip)
        .on_click(move |_, _, cx| {
            let mut next = options;
            next.regex = !next.regex;
            on_regex(next, cx);
        });

    if with_debug_selectors {
        case_btn = case_btn.debug_selector(move || format!("{id_prefix}-case"));
        word_btn = word_btn.debug_selector(move || format!("{id_prefix}-word"));
        regex_btn = regex_btn.debug_selector(move || format!("{id_prefix}-regex"));
    }

    [case_btn, word_btn, regex_btn]
}

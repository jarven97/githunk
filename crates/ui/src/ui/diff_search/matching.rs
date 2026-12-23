use gpui_diff::{DiffDocumentFile as DiffFile, DiffSide};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{
    Input, InputGroup, InputGroupAddon, InputGroupAddonAlignment, InputGroupButton, InputState,
};
use gpui_kit::component::{Disableable, Icon, Selectable as _, Sizable, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Entity, MouseButton, Window, div, px, relative};
use std::rc::Rc;

use super::*;

pub fn normalize_selection_term(selected: &str) -> Option<&str> {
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

pub fn files_fingerprint_fast(files: &[DiffFile], patch: Option<&str>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    files.len().hash(&mut hasher);
    (files.as_ptr() as usize).hash(&mut hasher);
    if let Some(patch) = patch {
        patch.len().hash(&mut hasher);
        (patch.as_ptr() as usize).hash(&mut hasher);
    }
    for file in files {
        file.path().hash(&mut hasher);
        file.additions().hash(&mut hasher);
        file.deletions().hash(&mut hasher);
    }
    hasher.finish()
}

#[cfg(test)]
pub fn files_fingerprint(files: &[DiffFile]) -> u64 {
    files_fingerprint_fast(files, None)
}

pub fn find_selection_matches(
    files: &[DiffFile],
    side_lines: &SideLinesCache,
    term: &str,
    side_filter: Option<DiffSide>,
) -> Vec<DiffSearchMatch> {
    let options = DiffSearchOptions {
        case_sensitive: true,
        whole_word: false,
        regex: false,
    };
    find_matches(files, side_lines, term, options, side_filter).0
}

pub fn find_matches(
    files: &[DiffFile],
    side_lines: &SideLinesCache,
    query: &str,
    options: DiffSearchOptions,
    side_filter: Option<DiffSide>,
) -> (Vec<DiffSearchMatch>, Option<String>) {
    if query.is_empty() {
        return (Vec::new(), None);
    }
    if let Some(side) = side_filter
        && (!side_lines.original.is_empty() || !side_lines.modified.is_empty())
    {
        return gpui_diff::search_lines(
            side_lines
                .lines_for_side(side)
                .iter()
                .map(|(pos, text)| (pos, text.as_str())),
            query,
            options,
        );
    }
    gpui_diff::search_document(files, query, options, side_filter)
}

pub struct DiffSearchPaneProps {
    pub open: bool,
    pub input: Entity<InputState>,
    pub options: DiffSearchOptions,
    pub match_count: usize,
    pub active_index: Option<usize>,
    pub regex_error: Option<String>,
}

pub struct DiffSearchOverlayProps {
    pub split_mode: bool,
    pub has_left: bool,
    pub has_right: bool,
    pub left: DiffSearchPaneProps,
    pub right: DiffSearchPaneProps,
}

pub type DiffSearchSideClickCallback = Rc<dyn Fn(DiffSide, &mut Window, &mut gpui_kit::App)>;
pub type DiffSearchSideStepCallback = Rc<dyn Fn(DiffSide, bool, &mut Window, &mut gpui_kit::App)>;

pub struct DiffSearchBarCallbacks {
    pub on_toggle_case_sensitive: DiffSearchSideClickCallback,
    pub on_toggle_whole_word: DiffSearchSideClickCallback,
    pub on_toggle_regex: DiffSearchSideClickCallback,
    pub on_step: DiffSearchSideStepCallback,
    pub on_close: DiffSearchSideClickCallback,
}

pub(super) fn render_single_search_bar(
    side: DiffSide,
    split_mode: bool,
    pane: DiffSearchPaneProps,
    callbacks: &DiffSearchBarCallbacks,
    colors: ThemeColor,
) -> AnyElement {
    let suffix = match side {
        DiffSide::Original => "left",
        DiffSide::Modified => "right",
    };
    let counter_label = if let Some(err) = &pane.regex_error {
        err.clone()
    } else if pane.match_count == 0 {
        crate::t!("diff.search_no_results").to_string()
    } else {
        let current = pane.active_index.map_or(1, |ix| ix + 1);
        format!("{current} / {}", pane.match_count)
    };
    let has_error = pane.regex_error.is_some();
    let has_matches = pane.match_count > 0;
    let on_step_prev = callbacks.on_step.clone();
    let on_step_next = callbacks.on_step.clone();
    let on_toggle_case = callbacks.on_toggle_case_sensitive.clone();
    let on_toggle_word = callbacks.on_toggle_whole_word.clone();
    let on_toggle_regex = callbacks.on_toggle_regex.clone();
    let on_close = callbacks.on_close.clone();

    let bar = div()
        .debug_selector(move || {
            if split_mode {
                format!("diff-search-bar-{suffix}")
            } else {
                "diff-search-bar".to_string()
            }
        })
        .key_context("DiffSearch")
        .absolute()
        .top_2()
        .when(split_mode && side == DiffSide::Original, |el| {
            el.right(relative(0.5)).mr_3()
        })
        .when(!split_mode || side == DiffSide::Modified, |el| el.right_4())
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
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
                .debug_selector(move || format!("diff-search-input-{suffix}"))
                .w(px(260.0))
                .flex_shrink_0()
                .child(
                    InputGroup::new(format!("diff-search-group-{suffix}"))
                        .invalid(has_error)
                        .input(Input::new(&pane.input).cleanable(true))
                        .addon(
                            InputGroupAddon::new(format!("diff-search-options-{suffix}"))
                                .align(InputGroupAddonAlignment::InlineEnd)
                                .gap_0p5()
                                .child(
                                    InputGroupButton::new(format!("diff-search-case-{suffix}"))
                                        .label("Aa")
                                        .px_1p5()
                                        .when(pane.options.case_sensitive, |b| b.secondary())
                                        .when(!pane.options.case_sensitive, |b| b.ghost())
                                        .selected(pane.options.case_sensitive)
                                        .tooltip(crate::t!("diff.search_match_case").to_string())
                                        .debug_selector(move || {
                                            format!("diff-search-case-{suffix}")
                                        })
                                        .on_click(move |_, window, cx| {
                                            on_toggle_case(side, window, cx)
                                        }),
                                )
                                .child(
                                    InputGroupButton::new(format!("diff-search-word-{suffix}"))
                                        .label("ab")
                                        .px_1p5()
                                        .when(pane.options.whole_word, |b| b.secondary())
                                        .when(!pane.options.whole_word, |b| b.ghost())
                                        .selected(pane.options.whole_word)
                                        .tooltip(crate::t!("diff.search_whole_word").to_string())
                                        .debug_selector(move || {
                                            format!("diff-search-word-{suffix}")
                                        })
                                        .on_click(move |_, window, cx| {
                                            on_toggle_word(side, window, cx)
                                        }),
                                )
                                .child(
                                    InputGroupButton::new(format!("diff-search-regex-{suffix}"))
                                        .label(".*")
                                        .px_1p5()
                                        .when(pane.options.regex, |b| b.secondary())
                                        .when(!pane.options.regex, |b| b.ghost())
                                        .selected(pane.options.regex)
                                        .tooltip(crate::t!("diff.search_regex").to_string())
                                        .debug_selector(move || {
                                            format!("diff-search-regex-{suffix}")
                                        })
                                        .on_click(move |_, window, cx| {
                                            on_toggle_regex(side, window, cx)
                                        }),
                                ),
                        ),
                ),
        )
        .child(
            div()
                .debug_selector(move || format!("diff-search-count-{suffix}"))
                .w(px(64.0))
                .flex_shrink_0()
                .px_1()
                .text_right()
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
            Button::new(format!("diff-search-prev-{suffix}"))
                .icon(Icon::new(AssetIconName::ArrowUp).size_3p5())
                .small()
                .ghost()
                .disabled(!has_matches)
                .tooltip(crate::t!("diff.search_previous").to_string())
                .debug_selector(move || format!("diff-search-prev-{suffix}"))
                .on_click(move |_, window, cx| on_step_prev(side, false, window, cx)),
        )
        .child(
            Button::new(format!("diff-search-next-{suffix}"))
                .icon(Icon::new(AssetIconName::ArrowDown).size_3p5())
                .small()
                .ghost()
                .disabled(!has_matches)
                .tooltip(crate::t!("diff.search_next").to_string())
                .debug_selector(move || format!("diff-search-next-{suffix}"))
                .on_click(move |_, window, cx| on_step_next(side, true, window, cx)),
        )
        .child(
            Button::new(format!("diff-search-close-{suffix}"))
                .icon(Icon::new(AssetIconName::X).size_3p5())
                .small()
                .ghost()
                .tooltip(crate::t!("diff.search_close").to_string())
                .debug_selector(move || format!("diff-search-close-{suffix}"))
                .on_click(move |_, window, cx| on_close(side, window, cx)),
        );

    bar.into_any_element()
}

pub fn render_diff_search_overlays(
    props: DiffSearchOverlayProps,
    callbacks: DiffSearchBarCallbacks,
    colors: ThemeColor,
) -> Vec<AnyElement> {
    let mut overlays = Vec::new();
    let show_left = props.split_mode && props.has_left && props.left.open;
    let show_right = (!props.split_mode || props.has_right) && props.right.open;

    if show_left {
        overlays.push(render_single_search_bar(
            DiffSide::Original,
            props.split_mode,
            props.left,
            &callbacks,
            colors,
        ));
    }
    if show_right {
        overlays.push(render_single_search_bar(
            DiffSide::Modified,
            props.split_mode,
            props.right,
            &callbacks,
            colors,
        ));
    }

    overlays
}

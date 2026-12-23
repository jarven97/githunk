use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{
    Input, InputGroup, InputGroupAddon, InputGroupAddonAlignment, InputGroupButton, InputState,
};
use gpui_kit::component::{Disableable, Icon, Selectable as _, Sizable, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Entity, MouseButton, Window, div, px};
use std::rc::Rc;

pub struct EditorSearchBarProps {
    pub id_prefix: &'static str,
    pub input: Entity<InputState>,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub match_count: usize,
    pub active_index: Option<usize>,
}

pub type EditorSearchClickCallback = Rc<dyn Fn(&mut Window, &mut gpui_kit::App)>;
pub type EditorSearchStepCallback = Rc<dyn Fn(bool, &mut Window, &mut gpui_kit::App)>;

pub struct EditorSearchBarCallbacks {
    pub on_toggle_case_sensitive: EditorSearchClickCallback,
    pub on_toggle_whole_word: EditorSearchClickCallback,
    pub on_step: EditorSearchStepCallback,
    pub on_close: EditorSearchClickCallback,
}

/// Floating search overlay visually aligned with `render_single_search_bar`
/// for `gpui-component` `Editor` panes (Conflict Result and File Preview).
/// Omits the regex toggle because `gpui-base`'s `SearchMatcher` supports
/// literal, case-sensitive, and whole-word matching only.
pub fn render_editor_search_overlay(
    props: EditorSearchBarProps,
    callbacks: EditorSearchBarCallbacks,
    colors: ThemeColor,
) -> AnyElement {
    let prefix = props.id_prefix;
    let counter_label = if props.match_count == 0 {
        crate::t!("search.no_results").to_string()
    } else {
        let current = props.active_index.map_or(1, |ix| ix + 1);
        format!("{current} / {}", props.match_count)
    };
    let has_matches = props.match_count > 0;
    let on_toggle_case = callbacks.on_toggle_case_sensitive;
    let on_toggle_word = callbacks.on_toggle_whole_word;
    let on_step_prev = callbacks.on_step.clone();
    let on_step_next = callbacks.on_step;
    let on_close = callbacks.on_close;

    div()
        .debug_selector(move || format!("{prefix}-search-bar"))
        .key_context("DiffSearch")
        .absolute()
        .top_2()
        .right_4()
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
        .border_color(colors.border)
        .shadow_md()
        .child(
            div()
                .debug_selector(move || format!("{prefix}-search-input"))
                .w(px(260.0))
                .flex_shrink_0()
                .child(
                    InputGroup::new(format!("{prefix}-search-group"))
                        .input(Input::new(&props.input).cleanable(true))
                        .addon(
                            InputGroupAddon::new(format!("{prefix}-search-options"))
                                .align(InputGroupAddonAlignment::InlineEnd)
                                .gap_0p5()
                                .child(
                                    InputGroupButton::new(format!("{prefix}-search-case"))
                                        .label("Aa")
                                        .px_1p5()
                                        .when(props.case_sensitive, |b| b.secondary())
                                        .when(!props.case_sensitive, |b| b.ghost())
                                        .selected(props.case_sensitive)
                                        .tooltip(crate::t!("search.match_case").to_string())
                                        .debug_selector(move || format!("{prefix}-search-case"))
                                        .on_click(move |_, window, cx| on_toggle_case(window, cx)),
                                )
                                .child(
                                    InputGroupButton::new(format!("{prefix}-search-word"))
                                        .label("ab")
                                        .px_1p5()
                                        .when(props.whole_word, |b| b.secondary())
                                        .when(!props.whole_word, |b| b.ghost())
                                        .selected(props.whole_word)
                                        .tooltip(crate::t!("search.whole_word").to_string())
                                        .debug_selector(move || format!("{prefix}-search-word"))
                                        .on_click(move |_, window, cx| on_toggle_word(window, cx)),
                                ),
                        ),
                ),
        )
        .child(
            div()
                .debug_selector(move || format!("{prefix}-search-count"))
                .w(px(64.0))
                .flex_shrink_0()
                .px_1()
                .text_right()
                .truncate()
                .text_sm()
                .text_color(colors.muted_foreground)
                .child(counter_label),
        )
        .child(
            Button::new(format!("{prefix}-search-prev"))
                .icon(Icon::new(AssetIconName::ArrowUp).size_3p5())
                .small()
                .ghost()
                .disabled(!has_matches)
                .tooltip(crate::t!("search.previous").to_string())
                .debug_selector(move || format!("{prefix}-search-prev"))
                .on_click(move |_, window, cx| on_step_prev(false, window, cx)),
        )
        .child(
            Button::new(format!("{prefix}-search-next"))
                .icon(Icon::new(AssetIconName::ArrowDown).size_3p5())
                .small()
                .ghost()
                .disabled(!has_matches)
                .tooltip(crate::t!("search.next").to_string())
                .debug_selector(move || format!("{prefix}-search-next"))
                .on_click(move |_, window, cx| on_step_next(true, window, cx)),
        )
        .child(
            Button::new(format!("{prefix}-search-close"))
                .icon(Icon::new(AssetIconName::X).size_3p5())
                .small()
                .ghost()
                .tooltip(crate::t!("search.close").to_string())
                .debug_selector(move || format!("{prefix}-search-close"))
                .on_click(move |_, window, cx| on_close(window, cx)),
        )
        .into_any_element()
}

//! Generic icon-first diff toolbar shared across local diffs and PR review.

use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, Entity, SharedString, Window, div};

use crate::state::NativeDiffState;
use crate::types::{DiffInlineUnit, DiffMode};

#[derive(Clone, Debug)]
pub struct DiffToolbarLabels {
    pub search: SharedString,
    pub previous_change: SharedString,
    pub next_change: SharedString,
    pub expand_context: SharedString,
    pub collapse_context: SharedString,
    pub inline_words: SharedString,
    pub inline_chars: SharedString,
    pub inline_lines: SharedString,
    pub mode_split: SharedString,
    pub mode_unified: SharedString,
    pub copy_patch: SharedString,
    pub multi_file_on: SharedString,
    pub multi_file_off: SharedString,
    pub close: SharedString,
}

impl Default for DiffToolbarLabels {
    fn default() -> Self {
        Self {
            search: crate::t!("toolbar.search").to_string().into(),
            previous_change: crate::t!("toolbar.previous_change").to_string().into(),
            next_change: crate::t!("toolbar.next_change").to_string().into(),
            expand_context: crate::t!("toolbar.expand_context").to_string().into(),
            collapse_context: crate::t!("toolbar.collapse_context").to_string().into(),
            inline_words: crate::t!("toolbar.inline_word").to_string().into(),
            inline_chars: crate::t!("toolbar.inline_char").to_string().into(),
            inline_lines: crate::t!("toolbar.inline_lines").to_string().into(),
            mode_split: crate::t!("toolbar.mode_split").to_string().into(),
            mode_unified: crate::t!("toolbar.mode_unified").to_string().into(),
            copy_patch: crate::t!("toolbar.copy_patch").to_string().into(),
            multi_file_on: crate::t!("toolbar.multi_file_on").to_string().into(),
            multi_file_off: crate::t!("toolbar.multi_file_off").to_string().into(),
            close: crate::t!("toolbar.close").to_string().into(),
        }
    }
}

impl DiffToolbarLabels {
    pub fn search(mut self, label: impl Into<SharedString>) -> Self {
        self.search = label.into();
        self
    }

    pub fn previous_change(mut self, label: impl Into<SharedString>) -> Self {
        self.previous_change = label.into();
        self
    }

    pub fn next_change(mut self, label: impl Into<SharedString>) -> Self {
        self.next_change = label.into();
        self
    }

    pub fn expand_context(mut self, label: impl Into<SharedString>) -> Self {
        self.expand_context = label.into();
        self
    }

    pub fn collapse_context(mut self, label: impl Into<SharedString>) -> Self {
        self.collapse_context = label.into();
        self
    }

    pub fn inline_words(mut self, label: impl Into<SharedString>) -> Self {
        self.inline_words = label.into();
        self
    }

    pub fn inline_chars(mut self, label: impl Into<SharedString>) -> Self {
        self.inline_chars = label.into();
        self
    }

    pub fn inline_lines(mut self, label: impl Into<SharedString>) -> Self {
        self.inline_lines = label.into();
        self
    }

    pub fn mode_split(mut self, label: impl Into<SharedString>) -> Self {
        self.mode_split = label.into();
        self
    }

    pub fn mode_unified(mut self, label: impl Into<SharedString>) -> Self {
        self.mode_unified = label.into();
        self
    }

    pub fn copy_patch(mut self, label: impl Into<SharedString>) -> Self {
        self.copy_patch = label.into();
        self
    }

    pub fn multi_file_on(mut self, label: impl Into<SharedString>) -> Self {
        self.multi_file_on = label.into();
        self
    }

    pub fn multi_file_off(mut self, label: impl Into<SharedString>) -> Self {
        self.multi_file_off = label.into();
        self
    }

    pub fn close(mut self, label: impl Into<SharedString>) -> Self {
        self.close = label.into();
        self
    }
}

pub struct DiffToolbarProps<'a> {
    pub diff_state: &'a Entity<NativeDiffState>,
    pub mode: DiffMode,
    pub inline_unit: Option<DiffInlineUnit>,
    pub full_context: bool,
    pub search_open: bool,
    pub multi_file: bool,
    pub loading_progress: Option<SharedString>,
    pub show_change_nav: bool,
    pub show_context_toggle: bool,
    pub show_inline_unit_toggle: bool,
    pub show_mode_toggle: bool,
    pub show_multi_file_toggle: bool,
    pub show_search_toggle: bool,
    pub show_copy_patch: bool,
    pub show_close: bool,
    pub labels: DiffToolbarLabels,
    pub leading: Vec<AnyElement>,
    pub extra_controls: Vec<AnyElement>,
    pub trailing: Vec<AnyElement>,
}

impl<'a> DiffToolbarProps<'a> {
    pub fn new(diff_state: &'a Entity<NativeDiffState>, mode: DiffMode) -> Self {
        Self {
            diff_state,
            mode,
            inline_unit: Some(DiffInlineUnit::Word),
            full_context: false,
            search_open: false,
            multi_file: false,
            loading_progress: None,
            show_change_nav: true,
            show_context_toggle: false,
            show_inline_unit_toggle: false,
            show_mode_toggle: true,
            show_multi_file_toggle: false,
            show_search_toggle: false,
            show_copy_patch: false,
            show_close: false,
            labels: DiffToolbarLabels::default(),
            leading: Vec::new(),
            extra_controls: Vec::new(),
            trailing: Vec::new(),
        }
    }
}

pub type ToolbarModeCallback = Rc<dyn Fn(DiffMode, &mut Window, &mut App)>;
pub type ToolbarActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type ToolbarInlineUnitCallback = Rc<dyn Fn(Option<DiffInlineUnit>, &mut Window, &mut App)>;
pub type ToolbarClickCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(Default)]
pub struct DiffToolbarCallbacks {
    pub on_set_mode: Option<ToolbarModeCallback>,
    pub on_toggle_full_context: Option<ToolbarActionCallback>,
    pub on_set_inline_unit: Option<ToolbarInlineUnitCallback>,
    pub on_toggle_search: Option<ToolbarClickCallback>,
    pub on_toggle_multi_file: Option<ToolbarClickCallback>,
    pub on_copy_patch: Option<ToolbarActionCallback>,
    pub on_close: Option<ToolbarClickCallback>,
}

pub fn render_diff_toolbar(
    props: DiffToolbarProps<'_>,
    callbacks: DiffToolbarCallbacks,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let labels = props.labels;
    let state = props.diff_state;
    let mode = props.mode;
    let inline_unit = props.inline_unit;
    let full_context = props.full_context;
    let search_open = props.search_open;
    let multi_file = props.multi_file;

    let mut bar = div()
        .h_11()
        .flex_shrink_0()
        .px_3()
        .flex()
        .items_center()
        .gap_2()
        .border_b_1()
        .border_color(colors.border)
        .bg(colors.sidebar)
        .children(props.leading)
        .children(props.extra_controls);

    if let Some(progress) = props.loading_progress {
        bar = bar.child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_1()
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .bg(colors.muted.opacity(0.6))
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(
                    Icon::new(AssetIconName::Loader)
                        .size_3()
                        .text_color(colors.muted_foreground),
                )
                .child(progress),
        );
    }

    if props.show_search_toggle
        && let Some(on_toggle_search) = callbacks.on_toggle_search.clone()
    {
        bar = bar.child(
            Button::new("diff-toggle-search")
                .icon(Icon::new(AssetIconName::Search))
                .when(search_open, |b| b.secondary())
                .when(!search_open, |b| b.ghost())
                .toggled(search_open)
                .tooltip(labels.search.clone())
                .accessibility_label(labels.search.clone())
                .debug_selector(|| "diff-toggle-search".into())
                .on_click(move |event, window, cx| on_toggle_search(event, window, cx)),
        );
    }

    if props.show_change_nav {
        let state_prev = state.clone();
        let state_next = state.clone();
        bar = bar.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    Button::new("diff-previous-change")
                        .icon(Icon::new(AssetIconName::ArrowUp))
                        .ghost()
                        .tooltip(labels.previous_change.clone())
                        .accessibility_label(labels.previous_change.clone())
                        .debug_selector(|| "diff-previous-change".into())
                        .on_click(move |_: &ClickEvent, _, cx| {
                            state_prev.update(cx, |s, cx| s.previous_change(cx));
                        }),
                )
                .child(
                    Button::new("diff-next-change")
                        .icon(Icon::new(AssetIconName::ArrowDown))
                        .ghost()
                        .tooltip(labels.next_change.clone())
                        .accessibility_label(labels.next_change.clone())
                        .debug_selector(|| "diff-next-change".into())
                        .on_click(move |_: &ClickEvent, _, cx| {
                            state_next.update(cx, |s, cx| s.next_change(cx));
                        }),
                ),
        );
    }

    if props.show_multi_file_toggle || props.show_context_toggle || props.show_inline_unit_toggle {
        let mut group = div().flex().items_center().gap_1();
        if props.show_multi_file_toggle
            && let Some(on_toggle_multi) = callbacks.on_toggle_multi_file.clone()
        {
            let tip = if multi_file {
                labels.multi_file_off.clone()
            } else {
                labels.multi_file_on.clone()
            };
            group = group.child(
                Button::new("diff-toggle-multi-file")
                    .icon(Icon::new(AssetIconName::Files))
                    .when(multi_file, |b| b.secondary())
                    .when(!multi_file, |b| b.ghost())
                    .toggled(multi_file)
                    .tooltip(tip.clone())
                    .accessibility_label(tip)
                    .debug_selector(|| "diff-toggle-multi-file".into())
                    .on_click(move |event, window, cx| on_toggle_multi(event, window, cx)),
            );
        }
        if props.show_context_toggle
            && let Some(on_toggle_ctx) = callbacks.on_toggle_full_context.clone()
        {
            let tip = if full_context {
                labels.collapse_context.clone()
            } else {
                labels.expand_context.clone()
            };
            group = group.child(
                Button::new("diff-toggle-context")
                    .icon(Icon::new(AssetIconName::ChevronsUpDown))
                    .when(full_context, |b| b.secondary())
                    .when(!full_context, |b| b.ghost())
                    .toggled(full_context)
                    .tooltip(tip)
                    .debug_selector(|| "diff-toggle-context".into())
                    .on_click(move |_: &ClickEvent, window, cx| on_toggle_ctx(window, cx)),
            );
        }
        if props.show_inline_unit_toggle
            && let Some(on_set_unit) = callbacks.on_set_inline_unit.clone()
        {
            let on_words = on_set_unit.clone();
            let on_chars = on_set_unit.clone();
            let on_lines = on_set_unit;
            group = group.child(
                div()
                    .flex()
                    .items_center()
                    .gap_0p5()
                    .child(
                        Button::new("diff-inline-words")
                            .icon(Icon::new(AssetIconName::WholeWord))
                            .when(inline_unit == Some(DiffInlineUnit::Word), |b| b.secondary())
                            .when(inline_unit != Some(DiffInlineUnit::Word), |b| b.ghost())
                            .toggled(inline_unit == Some(DiffInlineUnit::Word))
                            .tooltip(labels.inline_words.clone())
                            .accessibility_label(labels.inline_words.clone())
                            .debug_selector(|| "diff-inline-words".into())
                            .on_click(move |_: &ClickEvent, window, cx| {
                                on_words(Some(DiffInlineUnit::Word), window, cx);
                            }),
                    )
                    .child(
                        Button::new("diff-inline-chars")
                            .icon(Icon::new(AssetIconName::CaseSensitive))
                            .when(inline_unit == Some(DiffInlineUnit::Character), |b| {
                                b.secondary()
                            })
                            .when(inline_unit != Some(DiffInlineUnit::Character), |b| {
                                b.ghost()
                            })
                            .toggled(inline_unit == Some(DiffInlineUnit::Character))
                            .tooltip(labels.inline_chars.clone())
                            .accessibility_label(labels.inline_chars.clone())
                            .debug_selector(|| "diff-inline-chars".into())
                            .on_click(move |_: &ClickEvent, window, cx| {
                                on_chars(Some(DiffInlineUnit::Character), window, cx);
                            }),
                    )
                    .child(
                        Button::new("diff-inline-lines")
                            .icon(Icon::new(AssetIconName::TextAlignJustify).size_4())
                            .when(inline_unit.is_none(), |b| b.secondary())
                            .when(inline_unit.is_some(), |b| b.ghost())
                            .toggled(inline_unit.is_none())
                            .tooltip(labels.inline_lines.clone())
                            .accessibility_label(labels.inline_lines.clone())
                            .debug_selector(|| "diff-inline-lines".into())
                            .on_click(move |_: &ClickEvent, window, cx| {
                                on_lines(None, window, cx);
                            }),
                    ),
            );
        }
        bar = bar.child(group);
    }

    if props.show_mode_toggle {
        let on_mode = callbacks.on_set_mode.clone();
        let state_split = state.clone();
        let state_unified = state.clone();
        let on_split = on_mode.clone();
        let on_unified = on_mode;
        bar = bar.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    Button::new("diff-mode-split")
                        .icon(Icon::new(AssetIconName::Columns2))
                        .when(mode == DiffMode::Split, |b| b.secondary())
                        .when(mode != DiffMode::Split, |b| b.ghost())
                        .toggled(mode == DiffMode::Split)
                        .tooltip(labels.mode_split.clone())
                        .accessibility_label(labels.mode_split.clone())
                        .debug_selector(|| "diff-mode-split".into())
                        .on_click(move |_: &ClickEvent, window, cx| {
                            if let Some(cb) = on_split.as_ref() {
                                cb(DiffMode::Split, window, cx);
                            } else {
                                state_split.update(cx, |s, cx| s.set_mode(DiffMode::Split, cx));
                            }
                        }),
                )
                .child(
                    Button::new("diff-mode-unified")
                        .icon(Icon::new(AssetIconName::Rows3))
                        .when(mode == DiffMode::Unified, |b| b.secondary())
                        .when(mode != DiffMode::Unified, |b| b.ghost())
                        .toggled(mode == DiffMode::Unified)
                        .tooltip(labels.mode_unified.clone())
                        .accessibility_label(labels.mode_unified.clone())
                        .debug_selector(|| "diff-mode-unified".into())
                        .on_click(move |_: &ClickEvent, window, cx| {
                            if let Some(cb) = on_unified.as_ref() {
                                cb(DiffMode::Unified, window, cx);
                            } else {
                                state_unified.update(cx, |s, cx| s.set_mode(DiffMode::Unified, cx));
                            }
                        }),
                ),
        );
    }

    if props.show_copy_patch
        && let Some(on_copy) = callbacks.on_copy_patch.clone()
    {
        bar = bar.child(
            Button::new("diff-copy-patch")
                .icon(Icon::new(AssetIconName::Copy))
                .ghost()
                .tooltip(labels.copy_patch.clone())
                .accessibility_label(labels.copy_patch.clone())
                .debug_selector(|| "diff-copy-patch".into())
                .on_click(move |_: &ClickEvent, window, cx| on_copy(window, cx)),
        );
    }

    bar = bar.children(props.trailing);

    if props.show_close
        && let Some(on_close) = callbacks.on_close.clone()
    {
        bar = bar.child(
            Button::new("diff-close")
                .icon(Icon::new(AssetIconName::X))
                .ghost()
                .tooltip(labels.close.clone())
                .accessibility_label(labels.close.clone())
                .debug_selector(|| "diff-close".into())
                .on_click(move |event, window, cx| on_close(event, window, cx)),
        );
    }

    bar.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NativeDiffState;

    #[gpui_kit::test]
    fn diff_toolbar_renders_standard_and_custom_controls(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
        });
        let state = cx.new(|cx| NativeDiffState::new(Vec::new(), cx));
        let (_, cx) = cx.add_window_view(|window, cx| {
            let state = state.clone();
            let view = cx.new(|_| ToolbarHost(state));
            gpui_kit::base::Root::new(view, window, cx)
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("diff-mode-split").is_some());
        assert!(cx.debug_bounds("diff-mode-unified").is_some());
        assert!(cx.debug_bounds("diff-inline-lines").is_some());
        assert!(cx.debug_bounds("diff-toggle-multi-file").is_some());
        assert!(cx.debug_bounds("diff-previous-change").is_some());
        assert!(cx.debug_bounds("diff-next-change").is_some());
        assert!(cx.debug_bounds("diff-toggle-search").is_some());
        assert!(cx.debug_bounds("diff-close").is_some());
    }

    struct ToolbarHost(Entity<NativeDiffState>);
    impl gpui_kit::Render for ToolbarHost {
        fn render(&mut self, _: &mut Window, cx: &mut gpui_kit::Context<Self>) -> impl IntoElement {
            let mut props = DiffToolbarProps::new(&self.0, DiffMode::Split);
            props.show_inline_unit_toggle = true;
            props.show_multi_file_toggle = true;
            props.show_search_toggle = true;
            props.show_close = true;
            props
                .leading
                .push(div().flex_1().child("a.rs").into_any_element());
            render_diff_toolbar(
                props,
                DiffToolbarCallbacks {
                    on_set_inline_unit: Some(Rc::new(|_, _, _| {})),
                    on_toggle_multi_file: Some(Rc::new(|_, _, _| {})),
                    on_toggle_search: Some(Rc::new(|_, _, _| {})),
                    on_close: Some(Rc::new(|_, _, _| {})),
                    ..Default::default()
                },
                cx,
            )
        }
    }
}

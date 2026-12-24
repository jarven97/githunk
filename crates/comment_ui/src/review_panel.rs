use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::TextareaState;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Selectable as _};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, FontWeight, Hsla, SharedString, Window, div};

use crate::{
    CommentComposerCallbacks, CommentComposerLabels, CommentComposerProps,
    DEFAULT_COMPOSER_MAX_ROWS, DEFAULT_COMPOSER_MIN_ROWS, render_comment_composer,
};

pub type ReviewPanelToggleCallback = Rc<dyn Fn(&mut App)>;
pub type ReviewPanelTabCallback = Rc<dyn Fn(bool, &mut App)>;

/// One selectable option in the 3-column Verdict grid.
pub struct ReviewVerdictOption {
    pub id: SharedString,
    pub label: SharedString,
    pub selected: bool,
    pub disabled: bool,
    pub on_select: ReviewPanelToggleCallback,
}

/// Compact counter chip rendered beneath the Verdict grid in the Finish tab.
pub struct ReviewPanelStatChip {
    pub count: usize,
    pub color: Hsla,
    pub label: SharedString,
}

/// Props for the shared collapsible Verdict/Comments accordion header.
pub struct ReviewPanelHeaderProps {
    pub id: SharedString,
    pub debug_selector: Option<&'static str>,
    pub title: SharedString,
    pub collapsed: bool,
    pub total_count: usize,
    pub trailing_actions: Vec<AnyElement>,
    pub on_toggle_collapsed: ReviewPanelToggleCallback,
}

/// Props for the shared `Comments / Finish` segmented tab bar and scroll body.
pub struct ReviewPanelTabsProps {
    pub id: SharedString,
    pub body_id: SharedString,
    pub body_debug_selector: Option<&'static str>,
    pub comments_label: SharedString,
    pub finish_label: SharedString,
    pub finish_tab_active: bool,
    pub context_label: Option<SharedString>,
    pub on_set_finish_tab: ReviewPanelTabCallback,
}

/// Props for the shared `Finish` review tab body (Verdict grid + Markdown summary + footer).
pub struct ReviewFinishBodyProps<'a> {
    pub composer_id_prefix: &'a str,
    pub input_debug_selector: Option<&'a str>,
    pub verdicts: Vec<ReviewVerdictOption>,
    pub stats: Vec<ReviewPanelStatChip>,
    pub summary_input: &'a Entity<TextareaState>,
    pub extra_top: Option<AnyElement>,
    pub footer: AnyElement,
}

/// Renders the collapsible header shared by local Code Review and Forge PR Review inspectors.
pub fn render_review_panel_header(props: ReviewPanelHeaderProps, cx: &App) -> AnyElement {
    let colors = cx.theme().colors;
    let on_toggle = props.on_toggle_collapsed;
    let total_count = props.total_count;

    let mut header = div()
        .id(ElementId::Name(props.id))
        .h_9()
        .w_full()
        .flex_shrink_0()
        .px_3()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .bg(colors.sidebar)
        .text_color(colors.sidebar_foreground)
        .hover(|style| style.bg(colors.list_hover.opacity(0.45)))
        .on_click(move |_, _, cx| on_toggle(cx));

    if let Some(sel) = props.debug_selector {
        header = header.debug_selector(move || sel.into());
    }

    header
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .child(
                    Icon::new(if props.collapsed {
                        AssetIconName::ChevronRight
                    } else {
                        AssetIconName::ChevronDown
                    })
                    .flex_none()
                    .text_color(colors.muted_foreground),
                )
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .child(props.title),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_2()
                .text_color(colors.muted_foreground)
                .children(props.trailing_actions)
                .when(total_count > 0, |row| {
                    row.child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_xs()
                            .bg(colors.info.opacity(0.14))
                            .text_color(colors.info)
                            .child(format!("{total_count}")),
                    )
                }),
        )
        .into_any_element()
}

/// Renders the scrollable Inspector body with segmented `Comments` / `Finish` tabs.
pub fn render_review_panel_body(
    props: ReviewPanelTabsProps,
    inner_body: AnyElement,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let on_tab = props.on_set_finish_tab;
    let tab_bar = div()
        .flex_shrink_0()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            TabBar::new(ElementId::Name(props.id))
                .segmented()
                .selected_index(usize::from(props.finish_tab_active))
                .on_click(move |index, _, cx| on_tab(*index == 1, cx))
                .child(Tab::new().label(props.comments_label))
                .child(Tab::new().label(props.finish_label)),
        )
        .when_some(props.context_label, |row, label| {
            row.child(
                div()
                    .text_color(colors.muted_foreground)
                    .truncate()
                    .child(label),
            )
        });

    let mut body = div()
        .id(ElementId::Name(props.body_id))
        .size_full()
        .min_h_0()
        .overflow_y_scroll()
        .bg(colors.sidebar)
        .text_color(colors.sidebar_foreground)
        .flex()
        .flex_col()
        .gap_2()
        .px_3()
        .py_2();

    if let Some(sel) = props.body_debug_selector {
        body = body.debug_selector(move || sel.into());
    }

    body.child(tab_bar).child(inner_body).into_any_element()
}

/// Renders the shared `Finish` review tab body with a 3-column Verdict grid,
/// optional stat chips, Markdown summary composer, and caller-provided footer.
pub fn render_review_finish_body(
    props: ReviewFinishBodyProps<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let mono_font = cx.theme().mono_font_family.clone();

    let verdict_grid = div()
        .flex_shrink_0()
        .w_full()
        .grid()
        .grid_cols(3)
        .gap_1()
        .children(props.verdicts.into_iter().map(|opt| {
            let on_select = opt.on_select;
            Button::new(ElementId::Name(opt.id))
                .w_full()
                .label(opt.label)
                .selected(opt.selected)
                .disabled(opt.disabled)
                .on_click(move |_, _, cx| on_select(cx))
        }));

    let stats_row = (!props.stats.is_empty()).then(|| {
        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_2()
            .text_color(colors.muted_foreground)
            .children(props.stats.into_iter().map(|chip| {
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .text_color(chip.color)
                            .child(format!("{}", chip.count)),
                    )
                    .child(div().child(chip.label))
            }))
    });

    let composer_labels = CommentComposerLabels::default();
    let summary = div().w_full().child(render_comment_composer(
        CommentComposerProps {
            id_prefix: props.composer_id_prefix,
            input: props.summary_input,
            suggestion_source: None,
            original_lines: &[],
            mono_font: &mono_font,
            colors,
            labels: &composer_labels,
            submit_disabled: false,
            min_rows: DEFAULT_COMPOSER_MIN_ROWS,
            max_rows: DEFAULT_COMPOSER_MAX_ROWS,
            embedded: false,
            input_debug_selector: props.input_debug_selector,
            submit_debug_selector: None,
            cancel_debug_selector: None,
            autocomplete: None,
        },
        &CommentComposerCallbacks::default(),
        window,
        cx,
    ));

    div()
        .flex_1()
        .flex()
        .flex_col()
        .gap_2()
        .children(props.extra_top)
        .child(verdict_grid)
        .children(stats_row)
        .child(summary)
        .child(props.footer)
        .into_any_element()
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use gpui_kit::component::Root;
    use gpui_kit::{TestAppContext, VisualTestContext};

    struct PanelHost {
        summary: Entity<TextareaState>,
        finish: bool,
    }

    impl Render for PanelHost {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let header = render_review_panel_header(
                ReviewPanelHeaderProps {
                    id: "test-panel-header".into(),
                    debug_selector: Some("test-panel-header"),
                    title: "Verdict".into(),
                    collapsed: false,
                    total_count: 2,
                    trailing_actions: Vec::new(),
                    on_toggle_collapsed: Rc::new(|_| {}),
                },
                cx,
            );
            let inner = if self.finish {
                render_review_finish_body(
                    ReviewFinishBodyProps {
                        composer_id_prefix: "test-finish-composer",
                        input_debug_selector: Some("test-finish-input"),
                        verdicts: vec![
                            ReviewVerdictOption {
                                id: "v-ok".into(),
                                label: "Approve".into(),
                                selected: true,
                                disabled: false,
                                on_select: Rc::new(|_| {}),
                            },
                            ReviewVerdictOption {
                                id: "v-c".into(),
                                label: "Comment".into(),
                                selected: false,
                                disabled: false,
                                on_select: Rc::new(|_| {}),
                            },
                            ReviewVerdictOption {
                                id: "v-r".into(),
                                label: "Changes".into(),
                                selected: false,
                                disabled: false,
                                on_select: Rc::new(|_| {}),
                            },
                        ],
                        stats: vec![ReviewPanelStatChip {
                            count: 2,
                            color: cx.theme().colors.primary,
                            label: "Open".into(),
                        }],
                        summary_input: &self.summary,
                        extra_top: None,
                        footer: div().child("submit").into_any_element(),
                    },
                    window,
                    cx,
                )
            } else {
                div().child("comments").into_any_element()
            };
            let body = render_review_panel_body(
                ReviewPanelTabsProps {
                    id: "test-panel-tabs".into(),
                    body_id: "test-panel-body".into(),
                    body_debug_selector: Some("test-panel-body"),
                    comments_label: "Comments (2)".into(),
                    finish_label: "Finish".into(),
                    finish_tab_active: self.finish,
                    context_label: None,
                    on_set_finish_tab: Rc::new(|_, _| {}),
                },
                inner,
                cx,
            );
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(header)
                .child(div().flex_1().min_h_0().child(body))
        }
    }

    #[gpui_kit::test]
    async fn shared_review_panel_renders_header_tabs_and_finish_composer(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (_root, cx) = cx.add_window_view(|window, cx| {
            let summary = cx.new(|cx| TextareaState::new(window, cx));
            let host = cx.new(|_| PanelHost {
                summary,
                finish: true,
            });
            Root::new(host, window, cx)
        });
        let cx: &mut VisualTestContext = cx;
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("test-panel-header").is_some());
        assert!(cx.debug_bounds("test-panel-body").is_some());
        assert!(cx.debug_bounds("test-finish-input").is_some());
    }
}

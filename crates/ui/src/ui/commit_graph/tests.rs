use super::*;

#[gpui_kit::test]
fn column_header_labels_align_vertically_across_all_columns(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::prelude::*;
    use gpui_kit::{Context, Render, Window, div, px, rems};

    struct HeaderHarness;

    impl Render for HeaderHarness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let colors = cx.theme().colors;
            let author_label = crate::t!("graph.column_author").to_string();
            let author_control = div()
                .w_full()
                .flex()
                .items_center()
                .child(
                    gpui_kit::component::button::Button::new("test-author-filter")
                        .dropdown_caret(true)
                        .ghost()
                        .small()
                        .px_1()
                        .w_full()
                        .justify_between()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .child(
                            div()
                                .relative()
                                .min_w_0()
                                .top(rems(HEADER_LABEL_OPTICAL_OFFSET_REMS))
                                .text_sm()
                                .line_height(rems(1.0))
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(author_label)
                                .id("commit-graph-author-header-label")
                                .debug_selector(|| "commit-graph-author-header-label".into())
                                .test_support(),
                        )
                        .on_click(|_, _, _| {}),
                )
                .into_any_element();

            div().w(px(900.0)).h(px(120.0)).child(column_header(
                &CommitGraphColumn::DEFAULT_ORDER,
                DEFAULT_COLUMN_WIDTHS,
                true,
                colors,
                author_control,
                window.rem_size(),
                None,
                Rc::new(|_, _| {}),
                Rc::new(|_, _, _| {}),
            ))
        }
    }

    cx.update(gpui_kit::init);
    let (_view, vcx) = cx.add_window_view(|_, _| HeaderHarness);
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));

    let header = vcx
        .debug_bounds("commit-graph-column-header")
        .expect("column header bounds");
    let label_selectors = [
        "commit-graph-ref-header-label",
        "commit-graph-graph-header-label",
        "commit-graph-description-header-label",
        "commit-graph-author-header-label",
        "commit-graph-date-header-label",
        "commit-graph-commit-header-label",
    ];
    let mut centers = Vec::new();
    for selector in label_selectors {
        let bounds = vcx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing header label bounds for {selector}"));
        assert!(
            bounds.top() >= header.top() && bounds.bottom() <= header.bottom(),
            "{selector} bounds {bounds:?} overflow header {header:?}"
        );
        centers.push((selector, f32::from(bounds.center().y)));
    }
    let baseline = centers[0].1;
    for (selector, center_y) in &centers {
        assert!(
            (*center_y - baseline).abs() <= 1.0,
            "{selector} vertical center {center_y} diverged from baseline {baseline} ({centers:?})"
        );
    }
}

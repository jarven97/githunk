use super::*;

#[test]
fn commit_graph_locales_have_identical_keys() {
    let keys = |source: &str| {
        source
            .lines()
            .filter_map(|line| {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') || line.starts_with("_version:") {
                    return None;
                }
                line.split_once(':').map(|(key, _)| key.to_string())
            })
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(
        keys(include_str!("../locales/en.yml")),
        keys(include_str!("../locales/zh-CN.yml"))
    );
}

#[gpui_kit::test]
fn column_header_labels_align_vertically_across_all_columns(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::prelude::*;
    use gpui_kit::{Context, Render, Window, div, px, rems};

    struct HeaderHarness;

    impl Render for HeaderHarness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let colors = cx.theme().colors;
            let author_label = rust_i18n::t!("graph.column_author").to_string();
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

#[gpui_kit::test]
fn subject_autolinks_split_runs_and_measure_clickable_spans(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::prelude::*;
    use gpui_kit::{Context, Render, Window, div, px};

    struct EmptyHarness;
    impl Render for EmptyHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    cx.update(gpui_kit::init);
    let (_view, vcx) = cx.add_window_view(|_, _| EmptyHarness);
    vcx.run_until_parked();

    let text = "fix: resolve issue #123 and !9";
    let issue_start = text.find("#123").unwrap();
    let mr_start = text.find("!9").unwrap();
    let host = ["github", "com"].join(".");
    let decorations = vec![
        SubjectTextDecoration {
            range: issue_start..issue_start + 4,
            label: "Open #123".into(),
            url: Some(format!("https://{host}/org/repo/issues/123")),
        },
        SubjectTextDecoration {
            range: mr_start..mr_start + 2,
            label: "Open !9".into(),
            url: Some(format!("https://{host}/org/repo/merge_requests/9")),
        },
        // Non-URL decoration must not produce a clickable span or underline.
        SubjectTextDecoration {
            range: 0..3,
            label: "prefix".into(),
            url: None,
        },
    ];

    vcx.update(|window, cx| {
        let colors = cx.theme().colors;
        let (fitted, spans) = text_cache::fit_text_styled(
            text,
            px(600.0),
            px(14.0),
            colors.foreground,
            gpui_kit::FontWeight::MEDIUM,
            &[],
            None,
            &decorations,
            None,
            colors.link,
            window,
        );
        assert!(!fitted.truncated);
        assert_eq!(spans.len(), 2);
        assert!(spans[0].url.ends_with("/issues/123"));
        assert!(spans[1].url.ends_with("/merge_requests/9"));
        assert!(spans[0].x_end > spans[0].x_start);
        assert!(spans[1].x_start > spans[0].x_end);
        assert_eq!(spans[0].range, issue_start..issue_start + 4);
        assert_eq!(spans[1].range, mr_start..mr_start + 2);

        let base_run = gpui_kit::TextRun {
            len: text.len(),
            font: window.text_style().font(),
            color: colors.foreground,
            ..Default::default()
        };
        let rest_runs =
            text_cache::build_styled_runs(text, &base_run, &[], None, None, colors.link);
        assert!(rest_runs.iter().all(|run| run.underline.is_none()));
        assert!(rest_runs.iter().all(|run| run.color == colors.foreground));

        let hover_runs = text_cache::build_styled_runs(
            text,
            &base_run,
            &[],
            None,
            Some(&spans[0].range),
            colors.link,
        );
        assert!(hover_runs.iter().any(|run| {
            run.len == spans[0].range.len() && run.underline.is_some() && run.color == colors.link
        }));
    });
}

#[gpui_kit::test]
fn graph_tooltip_respects_show_delay_and_hoverable_popup_persistence(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::ScrollHandle;

    cx.update(gpui_kit::init);
    let view = cx.new(|_| CommitGraphBodyView::new(ScrollHandle::new(), ScrollHandle::new()));
    let target = CommitGraphTooltipTarget {
        commit: HoveredCommit {
            oid: [7u8; 20],
            index: 0,
        },
        visual_index: 0,
        column: CommitGraphTooltipColumn::Subject,
    };

    // Entering a target schedules delayed display and must not appear immediately.
    view.update(cx, |view, cx| {
        let immediate = view.sync_tooltip_target(Some(target), cx);
        assert!(!immediate);
        assert_eq!(view.tooltip_pending_target, Some(target));
        assert_eq!(view.tooltip_visible_target, None);
    });

    // Advance past GRAPH_TOOLTIP_SHOW_DELAY (500ms) -> tooltip becomes visible.
    cx.executor().advance_clock(Duration::from_millis(550));
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert_eq!(view.tooltip_visible_target, Some(target));
        assert_eq!(view.tooltip_pending_target, None);
    });

    // Leaving the cell starts hide timer, but hovering the popup cancels dismissal.
    view.update(cx, |view, cx| {
        view.sync_tooltip_target(None, cx);
        view.set_tooltip_popup_hovered(true, cx);
    });
    cx.executor().advance_clock(Duration::from_millis(600));
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert_eq!(
            view.tooltip_visible_target,
            Some(target),
            "hovering tooltip popup must keep it visible"
        );
    });

    // Leaving the popup dismisses after GRAPH_TOOLTIP_HIDE_DELAY (500ms).
    view.update(cx, |view, cx| {
        view.set_tooltip_popup_hovered(false, cx);
    });
    cx.executor().advance_clock(Duration::from_millis(550));
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert_eq!(view.tooltip_visible_target, None);
    });
}

#[gpui_kit::test]
fn commit_graph_header_scales_with_rem_size(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::prelude::*;
    use gpui_kit::{Context, Render, Window, div, px};

    struct HeaderHarness;
    impl Render for HeaderHarness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let colors = cx.theme().colors;
            div().w(px(900.0)).h(px(120.0)).child(column_header(
                &CommitGraphColumn::DEFAULT_ORDER,
                DEFAULT_COLUMN_WIDTHS,
                true,
                colors,
                div().into_any_element(),
                window.rem_size(),
                None,
                Rc::new(|_, _| {}),
                Rc::new(|_, _, _| {}),
            ))
        }
    }

    cx.update(gpui_kit::init);
    let (_view, vcx) = cx.add_window_view(|_, _| HeaderHarness);
    vcx.update(|window, cx| {
        window.set_rem_size(px(16.0));
        window.draw(cx).clear(cx);
    });
    let base_h = vcx
        .debug_bounds("commit-graph-column-header")
        .expect("header bounds at 16px rem")
        .size
        .height;

    vcx.update(|window, cx| {
        window.set_rem_size(px(20.0));
        window.draw(cx).clear(cx);
    });
    let zoomed_h = vcx
        .debug_bounds("commit-graph-column-header")
        .expect("header bounds at 20px rem")
        .size
        .height;

    assert!(
        zoomed_h > base_h,
        "expected commit graph header height to scale with rem_size: {base_h:?} -> {zoomed_h:?}"
    );
}

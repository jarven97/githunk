use super::*;

pub fn render(
    props: CommitGraphProps<'_>,
    callbacks: CommitGraphCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let data = props.data;
    let history = data.commits;
    let layout = data.layout;
    let selected_commits = data.selected_commits;
    let comparison_pair = data.comparison_pair;
    let search_match = data.search_match;
    let search_query = data.search_query;
    let search_options = data.search_options;
    let search_error = data.search_error;
    let search_query_active = !search_query.is_empty();
    let search_count = data.search_count;
    let search_position = data.search_position;
    let author_filter_active = data.author_filter_active;
    let author_filter_matches = data.author_filter_matches;
    let loading = data.history_loading;
    let has_commits = history.as_ref().is_some_and(|h| !h.commits.is_empty());
    let tab_loading = data.tab_loading;
    let colors = cx.theme().colors;
    let author_filter = props.author_filter;

    let content: AnyElement = if tab_loading {
        loading_skeleton()
    } else if let (Some(history), Some(layout)) = (history, layout) {
        if history.commits.is_empty() {
            empty_state(&rust_i18n::t!("graph.no_commits"), colors)
        } else {
            let commits = history;
            let visible_columns =
                CommitGraphColumn::visible_columns(props.column_order, props.hidden_columns);
            let raw_column_widths = props.column_widths;
            let viewport_width = f32::from(props.scroll_handle.bounds().size.width);
            let available_width = if viewport_width > 0.0 {
                available_table_width_for(viewport_width, visible_columns.len())
            } else {
                available_table_width_for(
                    f32::from(window.bounds().size.width),
                    visible_columns.len(),
                )
            };
            let column_widths =
                resolved_column_widths_for(raw_column_widths, &visible_columns, available_width);

            let mut resize_positions = Vec::with_capacity(visible_columns.len());
            let mut cursor_x = px(0.0);
            for (idx, column) in visible_columns.iter().enumerate() {
                cursor_x += px(column_widths[column.index()]);
                resize_positions.push(cursor_x);
                if idx + 1 < visible_columns.len() {
                    cursor_x += px(COLUMN_GAP);
                }
            }

            let tab_id = data.tab_id;
            let worktree = data.worktree;
            let ref_metadata = data.ref_metadata;
            let working_tree_change_count = data.working_tree_change_count;
            let merge_head = data.merge_head;
            let working_tree_selected = data.working_tree_selected;
            let body_view = props.body_view;
            let _ = sync_body(
                &body_view,
                &props.scroll_handle,
                &props.horizontal_scroll,
                props.row_height,
                props.lane_step,
                props.offset_y,
                callbacks.body_host,
                CommitGraphBodyState {
                    tab_id,
                    worktree,
                    commits,
                    layout,
                    selected_commits,
                    comparison_pair,
                    search_match,
                    search_query,
                    search_options,
                    author_filter_active,
                    author_filter_matches,
                    highlight_commit_chain: props.highlight_commit_chain,
                    ref_metadata,
                    working_tree_change_count,
                    merge_head,
                    working_tree_selected,
                    visible_columns: visible_columns.clone(),
                    raw_column_widths,
                    column_widths,
                    history_loading: loading,
                },
                window,
                cx,
            );
            let body_element = body_view.into_any_element();

            let resize_header_id = |col: CommitGraphColumn| match col {
                CommitGraphColumn::Ref => "commit-ref-resize-header",
                CommitGraphColumn::Graph => "commit-graph-resize-header",
                CommitGraphColumn::Description => "commit-description-resize-header",
                CommitGraphColumn::Date => "commit-date-resize-header",
                CommitGraphColumn::Author => "commit-author-resize-header",
                CommitGraphColumn::Commit => "commit-commit-resize-header",
            };
            let resize_body_id = |col: CommitGraphColumn| match col {
                CommitGraphColumn::Ref => "commit-ref-resize-body",
                CommitGraphColumn::Graph => "commit-graph-resize-body",
                CommitGraphColumn::Description => "commit-description-resize-body",
                CommitGraphColumn::Date => "commit-date-resize-body",
                CommitGraphColumn::Author => "commit-author-resize-body",
                CommitGraphColumn::Commit => "commit-commit-resize-body",
            };
            let mut header_resize_handles = Vec::new();
            let mut body_resize_handles = Vec::new();
            for (index, &column) in visible_columns.iter().enumerate() {
                let show_idle_line = index + 1 < visible_columns.len();
                header_resize_handles.push(column_resize_handle(
                    resize_positions[index],
                    resize_header_id(column),
                    column,
                    show_idle_line,
                    callbacks.on_start_resize.clone(),
                    callbacks.on_end_resize.clone(),
                    callbacks.on_reset_column_width.clone(),
                ));
                body_resize_handles.push(column_resize_handle(
                    resize_positions[index],
                    resize_body_id(column),
                    column,
                    false,
                    callbacks.on_start_resize.clone(),
                    callbacks.on_end_resize.clone(),
                    callbacks.on_reset_column_width.clone(),
                ));
            }
            let on_drag_resize = callbacks.on_drag_resize;
            let on_end_resize = callbacks.on_end_resize;
            let on_scroll_to_top = callbacks.on_scroll_to_top;
            let menu_hidden = props.hidden_columns.to_vec();
            let on_toggle_column_visibility = callbacks.on_toggle_column_visibility;
            let on_reset_columns = callbacks.on_reset_columns;
            let flex_description = raw_column_widths[CommitGraphColumn::Description.index()] <= 0.0
                && visible_widths_sum(&visible_columns, column_widths) <= available_width + 0.5;

            let on_header_drag_move = callbacks.on_drag_column_move.clone();
            div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .relative()
                .child(
                    div()
                        .relative()
                        .flex_shrink_0()
                        .id("commit-graph-column-header")
                        .debug_selector(|| "commit-graph-column-header".into())
                        .test_support()
                        .on_click(move |event, _, cx| {
                            if event.click_count() == 2 {
                                on_scroll_to_top(cx);
                            }
                        })
                        .on_drag_move::<DraggedGraphColumn>(
                            move |event: &DragMoveEvent<DraggedGraphColumn>, _, cx| {
                                if !event.bounds.contains(&event.event.position) {
                                    on_header_drag_move(None, cx);
                                }
                            },
                        )
                        .context_menu(move |mut menu, _, _| {
                            use gpui_kit::component::menu::PopupMenuItem;
                            for column in CommitGraphColumn::DEFAULT_ORDER {
                                let is_visible = column == CommitGraphColumn::Description
                                    || !menu_hidden.contains(&column);
                                let toggle = on_toggle_column_visibility.clone();
                                menu = menu.item(
                                    PopupMenuItem::new(column.label())
                                        .checked(is_visible)
                                        .disabled(column == CommitGraphColumn::Description)
                                        .on_click(move |_, _, cx| {
                                            toggle(column, cx);
                                        }),
                                );
                            }
                            let reset = on_reset_columns.clone();
                            menu.separator().item(
                                PopupMenuItem::new(
                                    rust_i18n::t!("graph.reset_columns").to_string(),
                                )
                                .icon(AssetIconName::RotateCcw)
                                .on_click(move |_, _, cx| {
                                    reset(cx);
                                }),
                            )
                        })
                        .occlude(true)
                        .child(column_header(
                            &visible_columns,
                            column_widths,
                            flex_description,
                            colors,
                            author_filter,
                            window.rem_size(),
                            props.column_drag_indicator,
                            callbacks.on_drag_column_move,
                            callbacks.on_drop_column,
                        ))
                        .children(header_resize_handles),
                )
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .id("commit-graph-body")
                        .debug_selector(|| "commit-graph-body".into())
                        .test_support()
                        .child(body_element)
                        .children(body_resize_handles),
                )
                .on_drag_move::<DraggedColumn>(
                    move |event: &DragMoveEvent<DraggedColumn>, _, cx| {
                        on_drag_resize(event.event.position.x, cx);
                    },
                )
                .on_drop::<DraggedColumn>(move |_, _, cx| {
                    on_end_resize(cx);
                })
                .when(props.is_resizing, |this| this.cursor_col_resize())
                .into_any_element()
        }
    } else if loading {
        loading_skeleton()
    } else {
        empty_state(&rust_i18n::t!("graph.history_not_loaded"), colors)
    };

    let search_focus_handle = props.commit_search_input.read(cx).focus_handle(cx);
    let on_prev_click = callbacks.on_step_search;
    let on_next_click = on_prev_click.clone();
    let _ = callbacks.on_clear_search;
    let search_overlay_base = div()
        .absolute()
        .top_2()
        .right_3()
        .debug_selector(|| "commit-search-overlay".into())
        .occlude()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_1()
        .bg(colors.popover)
        .text_color(colors.popover_foreground)
        .border_1()
        .border_color(if search_error.is_some() {
            colors.danger
        } else {
            colors.border
        })
        .rounded_md()
        .shadow_lg()
        .track_focus(&search_focus_handle)
        .key_context("CommitSearch");
    let search_overlay = if let Some(decorator) = callbacks.decorate_search_overlay {
        decorator(search_overlay_base)
    } else {
        search_overlay_base
    };
    let search_overlay = search_overlay
        .child({
            let on_toggle_case = callbacks.on_set_search_options.clone();
            let on_toggle_word = callbacks.on_set_search_options.clone();
            let on_toggle_regex = callbacks.on_set_search_options.clone();
            let regex_tooltip = search_error
                .clone()
                .unwrap_or_else(|| rust_i18n::t!("graph.search_regex").to_string());
            div()
                .w(rems(18.0))
                .flex_shrink_0()
                .debug_selector(|| "commit-search-control".into())
                .child(
                    InputGroup::new("commit-search-group")
                        .invalid(search_error.is_some())
                        .addon(
                            InputGroupAddon::new("commit-search-icon")
                                .align(InputGroupAddonAlignment::InlineStart)
                                .child(
                                    Icon::new(AssetIconName::Search)
                                        .size_3p5()
                                        .text_color(colors.muted_foreground),
                                ),
                        )
                        .input(
                            Input::new(props.commit_search_input)
                                .id("commit-search-input")
                                .aria_label(rust_i18n::t!("graph.search_commits").to_string())
                                .cleanable(true),
                        )
                        .addon(
                            InputGroupAddon::new("commit-search-options")
                                .align(InputGroupAddonAlignment::InlineEnd)
                                .gap_0p5()
                                .child(
                                    InputGroupButton::new("commit-search-case")
                                        .label("Aa")
                                        .px_1p5()
                                        .when(search_options.case_sensitive, |b| b.secondary())
                                        .when(!search_options.case_sensitive, |b| b.ghost())
                                        .selected(search_options.case_sensitive)
                                        .tooltip(
                                            rust_i18n::t!("graph.search_match_case").to_string(),
                                        )
                                        .debug_selector(|| "commit-search-case".into())
                                        .on_click(move |_, _, cx| {
                                            let mut next = search_options;
                                            next.case_sensitive = !next.case_sensitive;
                                            on_toggle_case(next, cx);
                                        }),
                                )
                                .child(
                                    InputGroupButton::new("commit-search-word")
                                        .label("ab")
                                        .px_1p5()
                                        .when(search_options.whole_word, |b| b.secondary())
                                        .when(!search_options.whole_word, |b| b.ghost())
                                        .selected(search_options.whole_word)
                                        .tooltip(
                                            rust_i18n::t!("graph.search_whole_word").to_string(),
                                        )
                                        .debug_selector(|| "commit-search-word".into())
                                        .on_click(move |_, _, cx| {
                                            let mut next = search_options;
                                            next.whole_word = !next.whole_word;
                                            on_toggle_word(next, cx);
                                        }),
                                )
                                .child(
                                    InputGroupButton::new("commit-search-regex")
                                        .label(".*")
                                        .px_1p5()
                                        .when(search_options.regex, |b| b.secondary())
                                        .when(!search_options.regex, |b| b.ghost())
                                        .selected(search_options.regex)
                                        .tooltip(regex_tooltip)
                                        .debug_selector(|| "commit-search-regex".into())
                                        .on_click(move |_, _, cx| {
                                            let mut next = search_options;
                                            next.regex = !next.regex;
                                            on_toggle_regex(next, cx);
                                        }),
                                ),
                        ),
                )
        })
        .child(
            div()
                .w(rems(3.25))
                .flex_shrink_0()
                .text_right()
                .truncate()
                .text_color(if search_error.is_some() {
                    colors.danger
                } else {
                    colors.muted_foreground
                })
                .child(if let Some(err) = search_error {
                    err
                } else if search_query_active {
                    search_position.map_or_else(
                        || rust_i18n::t!("graph.search_empty", count = 0).to_string(),
                        |position| {
                            rust_i18n::t!(
                                "graph.search_position",
                                position = position,
                                count = search_count
                            )
                            .to_string()
                        },
                    )
                } else {
                    String::new()
                }),
        )
        .child(
            div()
                .debug_selector(|| "commit-search-previous".into())
                .child(
                    Button::new("commit-search-previous")
                        .icon(Icon::new(AssetIconName::ChevronUp))
                        .ghost()
                        .disabled(search_count == 0)
                        .accessibility_label(rust_i18n::t!("graph.previous_match").to_string())
                        .tooltip(rust_i18n::t!("graph.previous_match_tooltip").to_string())
                        .on_click(move |_: &gpui_kit::ClickEvent, _, cx| {
                            on_prev_click(false, cx);
                        }),
                ),
        )
        .child(
            div().debug_selector(|| "commit-search-next".into()).child(
                Button::new("commit-search-next")
                    .icon(Icon::new(AssetIconName::ChevronDown))
                    .ghost()
                    .disabled(search_count == 0)
                    .accessibility_label(rust_i18n::t!("graph.next_match").to_string())
                    .tooltip(rust_i18n::t!("graph.next_match_tooltip").to_string())
                    .on_click(move |_: &gpui_kit::ClickEvent, _, cx| {
                        on_next_click(true, cx);
                    }),
            ),
        );

    let visibility = data.visibility;
    let is_solo = !visibility.solo.is_empty();
    let on_clear_visibility = callbacks.on_clear_visibility;
    let solo_banner = visibility_banner_content(&visibility).map(|(icon, text)| {
        let accent_color = if is_solo {
            colors.success
        } else {
            colors.warning
        };
        let exit = Button::new("graph-solo-exit")
            .icon(Icon::new(AssetIconName::Close).size_3())
            .xsmall()
            .ghost()
            .compact()
            .rounded_full()
            .accessibility_label(rust_i18n::t!("graph.solo_exit").to_string())
            .tooltip(rust_i18n::t!("graph.solo_exit").to_string())
            .on_click(move |_: &gpui_kit::ClickEvent, _, cx| {
                on_clear_visibility(cx);
            });
        div()
            .id("graph-solo-banner")
            .debug_selector(|| "graph-solo-banner".into())
            .test_support()
            .occlude()
            .max_w(relative(0.85))
            .flex()
            .items_center()
            .gap_2()
            .h_7()
            .pl_3()
            .pr_1p5()
            .rounded_full()
            .bg(colors.popover.opacity(0.96))
            .border_1()
            .border_color(accent_color.opacity(0.45))
            .shadow_lg()
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                cx.stop_propagation()
            })
            .child(
                Icon::new(icon)
                    .size_3p5()
                    .flex_shrink_0()
                    .text_color(accent_color),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .text_color(colors.popover_foreground)
                    .child(text),
            )
            .child(exit.flex_shrink_0())
            .into_any_element()
    });

    let loading_banner = (!tab_loading && has_commits && loading).then(|| {
        div()
            .id("graph-loading-more-banner")
            .debug_selector(|| "graph-loading-more-banner".into())
            .test_support()
            .occlude()
            .flex()
            .items_center()
            .gap_1p5()
            .h_7()
            .px_3()
            .rounded_full()
            .bg(colors.popover.opacity(0.96))
            .border_1()
            .border_color(colors.border.opacity(0.75))
            .shadow_lg()
            .text_xs()
            .font_weight(gpui_kit::FontWeight::MEDIUM)
            .text_color(colors.muted_foreground)
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                cx.stop_propagation()
            })
            .child(rust_i18n::t!("graph.loading_more").to_string())
            .into_any_element()
    });

    let bottom_banners = (solo_banner.is_some() || loading_banner.is_some()).then(|| {
        div()
            .absolute()
            .bottom_3()
            .left_0()
            .right_0()
            .px_3()
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .children(solo_banner)
            .children(loading_banner)
    });

    div()
        .size_full()
        .bg(colors.background)
        .text_color(colors.foreground)
        .flex()
        .flex_col()
        .relative()
        .debug_selector(|| "commit-history-view".into())
        .children(props.bisect_banner)
        .child(content)
        .children(bottom_banners)
        .when(props.commit_search_open, |this| this.child(search_overlay))
}
